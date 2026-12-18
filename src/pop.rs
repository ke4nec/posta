use crate::{
    account::{Account, Endpoint, MailSocket, Secure},
    outbox::{Error, Result, Store, now},
};
use mail_parser::MessageParser;
use rusqlite::params;
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Read, Write},
};
use zeroize::Zeroizing;

struct Pop<S>(BufReader<S>);

impl<S: Read + Write> Pop<S> {
    fn line(&mut self) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        (&mut self.0)
            .take(1024 * 1024)
            .read_until(b'\n', &mut bytes)?;
        if !bytes.ends_with(b"\r\n") {
            return Err(Error::Network);
        }
        Ok(bytes)
    }

    fn response(&mut self) -> Result<()> {
        let line = self.line()?;
        if line.starts_with(b"+OK ") || line == b"+OK\r\n" {
            Ok(())
        } else {
            Err(Error::Rejected)
        }
    }

    fn send(&mut self, command: &str) -> Result<()> {
        if command.contains(['\n', '\r', '\0']) {
            return Err(Error::Invalid);
        }
        let writer = self.0.get_mut();
        write!(writer, "{command}\r\n")?;
        writer.flush()?;
        self.response()
    }

    fn list(&mut self) -> Result<Vec<(u32, String)>> {
        self.send("UIDL")
            .map_err(|e| if e == Error::Rejected { Error::Uidl } else { e })?;
        let mut out = Vec::new();
        let mut positions = HashSet::new();
        let mut ids = HashSet::new();
        loop {
            let line = self.line()?;
            if line == b".\r\n" {
                return Ok(out);
            }
            let mut fields = std::str::from_utf8(&line)
                .map_err(|_| Error::Uidl)?
                .split_ascii_whitespace();
            let position = fields
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|n| *n > 0)
                .ok_or(Error::Uidl)?;
            let uidl = fields
                .next()
                .filter(|s| s.len() <= 70 && s.bytes().all(|b| b.is_ascii_graphic()))
                .ok_or(Error::Uidl)?;
            if fields.next().is_some()
                || !positions.insert(position)
                || !ids.insert(uidl.to_owned())
            {
                return Err(Error::Uidl);
            }
            out.push((position, uidl.to_owned()));
        }
    }

    fn retrieve(&mut self, position: u32) -> Result<Vec<u8>> {
        self.send(&format!("RETR {position}"))?;
        let mut mail = Vec::new();
        loop {
            let line = self.line()?;
            if line == b".\r\n" {
                return Ok(mail);
            }
            mail.extend_from_slice(line.strip_prefix(b".").unwrap_or(&line));
        }
    }

    fn receive(
        &mut self,
        store: &mut Store,
        id: &str,
        mut progress: impl FnMut(crate::sync::SyncProgress) -> bool,
    ) -> Result<()> {
        let mut pending = self.list()?;
        pending.sort_unstable_by_key(|item| std::cmp::Reverse(item.0));
        let total = pending.len();
        let mut added = 0;
        for (index, (number, uidl)) in pending.into_iter().enumerate() {
            let known: bool = store.0.query_row(
                "SELECT EXISTS(SELECT 1 FROM pop_ids WHERE account=?1 AND uidl=?2)",
                params![id, uidl],
                |r| r.get(0),
            )?;
            if known {
                continue;
            }
            let raw = self.retrieve(number)?;
            store.import_pop(id, &uidl, &raw)?;
            added += 1;
            if (added == 1 || added % 25 == 0)
                && !progress(crate::sync::SyncProgress {
                    folder: "INBOX".into(),
                    processed: index + 1,
                    total: Some(total),
                })
            {
                return Err(Error::Conflict);
            }
        }
        let _ = self.send("QUIT");
        Ok(())
    }
}

fn login(server: &Endpoint, password: &str, mut socket: MailSocket) -> Result<Pop<Secure>> {
    if server.starttls {
        let mut plain = Pop(BufReader::new(socket));
        plain.response()?;
        plain.send("STLS").map_err(|_| Error::Tls)?;
        if !plain.0.buffer().is_empty() {
            return Err(Error::Tls);
        }
        socket = plain.0.into_inner();
    }
    let mut session = Pop(BufReader::new(server.tls(socket)?));
    if !server.starttls {
        session.response()?;
    }
    for command in [
        Zeroizing::new(format!("USER {}", server.user)),
        Zeroizing::new(format!("PASS {password}")),
    ] {
        session
            .send(&command)
            .map_err(|e| if e == Error::Rejected { Error::Auth } else { e })?;
    }
    Ok(session)
}

pub fn probe(server: &Endpoint, password: &str, socket: MailSocket) -> Result<usize> {
    let mut session = login(server, password, socket)?;
    let count = session.list()?.len();
    let _ = session.send("QUIT");
    Ok(count)
}

impl Store {
    pub fn sync_pop(
        &mut self,
        account: &Account,
        secret: &str,
        progress: impl FnMut(crate::sync::SyncProgress) -> bool,
    ) -> Result<()> {
        login(
            &account.incoming,
            secret,
            account.incoming.connect(&account.id)?,
        )?
        .receive(self, &account.id, progress)
    }

    fn import_pop(&mut self, id: &str, uidl: &str, raw: &[u8]) -> Result<()> {
        let mail = MessageParser::default().parse(raw).ok_or(Error::Invalid)?;
        let sender = mail.from().and_then(|v| v.first());
        let address = sender.and_then(|v| v.address()).unwrap_or_default();
        let name = sender.and_then(|v| v.name()).unwrap_or(address);
        let preview = mail
            .body_text(0)
            .unwrap_or_default()
            .chars()
            .take(180)
            .collect::<String>();
        let stamp = mail.date().map(|d| d.to_timestamp()).unwrap_or_else(now);
        let tx = self.0.transaction()?;
        // The UIDL survives local deletion. Its insertion and the complete message commit together.
        if tx.execute(
            "INSERT OR IGNORE INTO pop_ids(account,uidl) VALUES(?1,?2)",
            params![id, uidl],
        )? == 0
        {
            return Ok(());
        }
        let uid = tx.last_insert_rowid();
        for (role, name) in [
            ("archive", "归档"),
            ("trash", "回收站"),
            ("junk", "垃圾邮件"),
        ] {
            tx.execute(
                "INSERT OR IGNORE INTO folders VALUES(?1,?2,0)",
                params![id, name],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO roles VALUES(?1,?2,?3)",
                params![id, role, name],
            )?;
        }
        tx.execute("INSERT OR IGNORE INTO folders VALUES(?1,'INBOX',0)", [id])?;
        tx.execute("INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
            VALUES((SELECT value+1 FROM message_sequence),?1,'INBOX',0,?2,?3,?4,?5,?6,?7,1,0,?8,?9)",params![id,uid,stamp,name,address,
            mail.subject().unwrap_or_default(),preview,crate::catalog::indexed_attachments(&mail).next().is_some(),raw])?;
        crate::catalog::index_mail(
            &tx,
            tx.last_insert_rowid(),
            &mail,
            Some(raw.len() as u64),
            true,
        )?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct Peer(Cursor<Vec<u8>>, Vec<u8>);
    impl Write for Peer {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.1.extend(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Read for Peer {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buf)
        }
    }

    fn session(data: &str) -> Pop<Peer> {
        Pop(BufReader::new(Peer(
            Cursor::new(data.as_bytes().to_vec()),
            Vec::new(),
        )))
    }

    #[test]
    fn uidl_persists_after_restart_and_local_delete_and_is_scoped_by_account() {
        let dir = tempfile::tempdir().unwrap();
        let list = "+OK list\r\n1 same\r\n.\r\n";
        let first = format!(
            "{list}+OK body\r\nFrom: a@example.org\r\nSubject: title\r\n\r\n..dot\r\n.\r\n+OK bye\r\n"
        );
        for round in 0..5 {
            let mut db = Store::open(dir.path()).unwrap();
            let mut peer = session(if round == 0 { &first } else { list });
            peer.receive(&mut db, "a", |_| true).unwrap();
            assert_eq!(db.index().unwrap().len(), usize::from(round < 4));
            assert!(!String::from_utf8_lossy(&peer.0.get_ref().1).contains("DELE"));
            if round == 3 {
                db.0.execute("DELETE FROM messages WHERE account='a'", [])
                    .unwrap();
            }
        }
        let mut db = Store::open(dir.path()).unwrap();
        session(&first).receive(&mut db, "b", |_| true).unwrap();
        assert_eq!(db.index().unwrap()[0].account, "b");
    }

    #[test]
    fn missing_or_ambiguous_uidls_stop_before_retrieval() {
        for data in ["-ERR no UIDL\r\n", "+OK list\r\n1 a\r\n2 a\r\n.\r\n"] {
            let mut peer = session(data);
            assert_eq!(peer.list(), Err(Error::Uidl));
            assert_eq!(peer.0.get_ref().1, b"UIDL\r\n");
        }
    }
}
