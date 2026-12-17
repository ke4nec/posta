use super::{Error, Result, Store};
use crate::diagnostics::{self, Phase};
use rusqlite::params;
use std::io::{BufRead, BufReader, Read, Write};

pub struct Smtp<S>(pub BufReader<S>);

impl<S: Read + Write> Smtp<S> {
    pub fn reply(&mut self) -> Result<(u16, String)> {
        let mut text = String::new();
        let mut expected = None;
        for _ in 0..100 {
            let mut line = String::new();
            (&mut self.0).take(4096).read_line(&mut line)?;
            if !line.ends_with('\n') {
                return Err(Error::Network);
            }
            let code: u16 = line
                .get(..3)
                .and_then(|s| s.parse().ok())
                .ok_or(Error::Network)?;
            if expected.is_some_and(|n| n != code) {
                return Err(Error::Network);
            }
            expected = Some(code);
            text.push_str(line.get(4..).unwrap_or(""));
            match line.as_bytes().get(3) {
                Some(b'-') => continue,
                Some(b' ' | b'\r' | b'\n') => return Ok((code, text)),
                _ => return Err(Error::Network),
            }
        }
        Err(Error::Network)
    }

    pub fn command(&mut self, line: &str) -> Result<(u16, String)> {
        if line.contains(['\r', '\n']) {
            return Err(Error::Invalid);
        }
        let writer = self.0.get_mut();
        write!(writer, "{line}\r\n")?;
        writer.flush()?;
        self.reply()
    }

    fn send_body(&mut self, wire: &[u8]) -> Result<u16> {
        let out = self.0.get_mut();
        for line in wire.split_inclusive(|byte| *byte == b'\n') {
            if line.starts_with(b".") {
                out.write_all(b".")?;
            }
            out.write_all(line)?;
        }
        if !wire.ends_with(b"\r\n") {
            out.write_all(b"\r\n")?;
        }
        out.write_all(b".\r\n")?;
        out.flush()?;
        Ok(self.reply()?.0)
    }
}

fn status(code: u16, attempts: u32) -> &'static str {
    match code {
        250..=252 => "submitted",
        400..=499 if attempts < 4 => "queued",
        _ => "failed",
    }
}

impl Store {
    fn finish_recipient(&self, id: &str, address: &str, code: u16, at: i64) -> Result<()> {
        let attempts: u32 = self.0.query_row(
            "SELECT attempts FROM recipients WHERE letter=?1 AND address=?2",
            params![id, address],
            |r| r.get(0),
        )?;
        let due = at + 10 * (1_i64 << attempts.saturating_sub(1).min(3));
        self.0.execute("UPDATE recipients SET state=?1,code=?2,due=?3 WHERE letter=?4 AND address=?5 AND state IN ('sending','finishing')",
            params![status(code,attempts),code,due,id,address])?;
        Ok(())
    }

    pub fn submit<S: Read + Write>(
        &mut self,
        session: &mut Smtp<S>,
        id: &str,
        account: &str,
        at: i64,
        limit: Option<usize>,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (content, wire): (String, Vec<u8>) = tx.query_row(
            "SELECT content,wire FROM letters WHERE id=?1 AND account=?2 AND wire IS NOT NULL
            AND (hold_until IS NULL OR hold_until BETWEEN 1 AND ?3)",
            params![id, account, super::millis()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let body: super::Content = serde_json::from_str(&content).map_err(|_| Error::Storage)?;
        let sender: lettre::message::Mailbox = body.from.parse().map_err(|_| Error::Invalid)?;
        let recipients=tx.prepare("SELECT address FROM recipients WHERE letter=?1 AND state='queued' AND due<=?2 ORDER BY rowid")?
            .query_map(params![id,at],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        if recipients.is_empty() {
            return Err(Error::Conflict);
        }
        if limit.is_some_and(|max| wire.len() > max) {
            tx.execute(
                "UPDATE recipients SET state='failed',code=552 WHERE letter=?1 AND state='queued'",
                [id],
            )?;
            tx.commit()?;
            return Err(Error::TooLarge);
        }
        tx.execute("UPDATE letters SET hold_until=NULL WHERE id=?1", [id])?;
        tx.execute("UPDATE recipients SET state='sending', attempts=attempts+1 WHERE letter=?1 AND state='queued' AND due<=?2",params![id,at])?;
        tx.commit()?;

        let observe = |phase: Phase, response: Result<u16>| {
            match response {
                Ok(status @ 400..=599) => {
                    diagnostics::record(self.root(), account, phase, Error::Rejected, Some(status))
                }
                Err(error) => diagnostics::record(self.root(), account, phase, error, None),
                _ => {}
            }
            response
        };
        let mut accepted = Vec::new();
        let envelope = (|| -> Result<u16> {
            let reply = session.command(&format!("MAIL FROM:<{}>", sender.email));
            let code = observe(Phase::MailFrom, reply.map(|r| r.0))?;
            if code != 250 {
                return if (400..=599).contains(&code) {
                    Ok(code)
                } else {
                    Err(Error::Rejected)
                };
            }
            for addr in &recipients {
                let reply = session.command(&format!("RCPT TO:<{addr}>"));
                let code = observe(Phase::RcptTo, reply.map(|r| r.0))?;
                if matches!(code, 250..=252) {
                    accepted.push(addr);
                } else if (400..=599).contains(&code) {
                    self.finish_recipient(id, addr, code, at)?;
                } else {
                    return Err(Error::Rejected);
                }
            }
            if accepted.is_empty() {
                return Ok(0);
            }
            match observe(Phase::Data, session.command("DATA").map(|r| r.0))? {
                code @ (354 | 400..=599) => Ok(code),
                _ => Err(Error::Rejected),
            }
        })();
        let code = match envelope {
            Ok(0) => return Ok(()),
            Ok(354) => 354,
            Ok(code @ 400..=599) => code,
            Err(Error::Storage) => return Err(Error::Storage),
            _ => 451,
        };
        if code != 354 {
            for addr in recipients {
                self.finish_recipient(id, &addr, code, at)?;
            }
            return Err(Error::Rejected);
        }
        // The durable boundary must precede any possible delivery of the terminating dot.
        let count = self.0.execute(
            "UPDATE recipients SET state='finishing' WHERE letter=?1 AND state='sending'",
            [id],
        )?;
        if count != accepted.len() {
            return Err(Error::Conflict);
        }
        let final_response = observe(Phase::FinalReply, session.send_body(&wire));
        let tx = self.0.unchecked_transaction()?;
        match final_response {
            Ok(code @ (250 | 400..=599)) => {
                for addr in accepted {
                    self.finish_recipient(id, addr, code, at)?;
                }
                if code == 250 {
                    tx.execute(
                        "UPDATE letters SET copy='pending' WHERE id=?1 AND copy='none'",
                        [id],
                    )?;
                }
            }
            _ => {
                tx.execute(
                    "UPDATE recipients SET state='unknown' WHERE letter=?1 AND state='finishing'",
                    [id],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}
