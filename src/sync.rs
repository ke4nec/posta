use crate::{
    account::{Account, Session},
    outbox::{Error, Result, Store, now},
};
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use chrono::{DateTime, Utc};
use mail_parser::MessageParser;
use rusqlite::{OptionalExtension, params};

pub struct Record {
    pub key: i64,
    pub account: String,
    pub folder: String,
    pub name: String,
    pub address: String,
    pub subject: String,
    pub preview: String,
    pub time: String,
    pub unread: bool,
    pub starred: bool,
    pub attachment: bool,
    pub pending: bool,
    pub junk: bool,
    pub trash: bool,
}

pub fn decode_folder(name: &str) -> String {
    let mut rest = name;
    let mut out = String::new();
    while let Some((text, after)) = rest.split_once('&') {
        out.push_str(text);
        let Some((data, tail)) = after.split_once('-') else {
            return name.into();
        };
        if data.is_empty() {
            out.push('&');
        } else {
            let Ok(bytes) = STANDARD_NO_PAD.decode(data.replace(',', "/")) else {
                return name.into();
            };
            if bytes.len() % 2 != 0 {
                return name.into();
            }
            let units = bytes
                .chunks_exact(2)
                .map(|b| u16::from_be_bytes([b[0], b[1]]))
                .collect::<Vec<_>>();
            let Ok(decoded) = String::from_utf16(&units) else {
                return name.into();
            };
            out.push_str(&decoded);
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

pub fn encode_folder(name: &str) -> String {
    let mut out = String::new();
    let mut bytes = Vec::new();
    let flush = |out: &mut String, bytes: &mut Vec<u8>| {
        if !bytes.is_empty() {
            out.push('&');
            out.push_str(&STANDARD_NO_PAD.encode(&*bytes).replace('/', ","));
            out.push('-');
            bytes.clear();
        }
    };
    for ch in name.chars() {
        if (' '..='~').contains(&ch) {
            flush(&mut out, &mut bytes);
            out.push(ch);
            if ch == '&' {
                out.push('-');
            }
        } else {
            for unit in ch.encode_utf16(&mut [0; 2]) {
                bytes.extend(unit.to_be_bytes());
            }
        }
    }
    flush(&mut out, &mut bytes);
    out
}

impl Store {
    pub fn index(&self) -> Result<Vec<Record>> {
        let mut query=self.0.prepare("SELECT m.key,m.account,m.folder,m.sender,m.address,m.subject,m.preview,
            strftime('%m-%d %H:%M',m.stamp,'unixepoch','localtime'),m.unread,m.starred,m.attachment,
            EXISTS(SELECT 1 FROM actions a WHERE a.message=m.key AND phase NOT IN ('conflict','preview')),
            EXISTS(SELECT 1 FROM roles r WHERE r.account=m.account AND r.role='junk' AND r.name=m.folder),
            EXISTS(SELECT 1 FROM roles r WHERE r.account=m.account AND r.role='trash' AND r.name=m.folder)
            FROM messages m JOIN folders f ON f.account=m.account AND f.name=m.folder AND f.validity=m.validity WHERE NOT EXISTS(SELECT 1 FROM actions a WHERE a.message=m.key AND a.phase='unmapped') ORDER BY stamp DESC,key DESC")?;
        Ok(query
            .query_map([], |row| {
                Ok(Record {
                    key: row.get(0)?,
                    account: row.get(1)?,
                    folder: row.get(2)?,
                    name: row.get(3)?,
                    address: row.get(4)?,
                    subject: row.get(5)?,
                    preview: row.get(6)?,
                    time: row.get(7)?,
                    unread: row.get(8)?,
                    starred: row.get(9)?,
                    attachment: row.get(10)?,
                    pending: row.get(11)?,
                    junk: row.get(12)?,
                    trash: row.get(13)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn folders(&self) -> Result<Vec<(String, String)>> {
        let mut query = self
            .0
            .prepare("SELECT account,name FROM folders WHERE name!='INBOX' ORDER BY name")?;
        Ok(query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn fetch_body(&self, key: i64, profile: &Account, secret: Option<&str>) -> Result<Vec<u8>> {
        let (folder, validity, uid, cached): (String, u32, u32, Option<Vec<u8>>) =
            self.0.query_row(
                "SELECT folder,validity,uid,body FROM messages WHERE key=?1 AND account=?2",
                params![key, profile.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        if let Some(cached) = cached {
            return Ok(cached);
        }
        let mut session = profile.incoming.imap(secret.ok_or(Error::Auth)?)?;
        let selected = session.examine(folder).map_err(|_| Error::Rejected)?;
        if selected.uid_validity != Some(validity) {
            return Err(Error::Conflict);
        }
        let response = session
            .uid_fetch(uid.to_string(), "(UID BODY.PEEK[])")
            .map_err(|_| Error::Network)?;
        let raw = response
            .iter()
            .find(|f| f.uid == Some(uid))
            .and_then(|f| f.body())
            .ok_or(Error::Conflict)?;
        let mail = MessageParser::default().parse(raw).ok_or(Error::Invalid)?;
        let preview = mail
            .body_text(0)
            .unwrap_or_default()
            .split_whitespace()
            .take(60)
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(180)
            .collect::<String>();
        self.0.execute("UPDATE messages SET body=?1,preview=?2,attachment=?3 WHERE key=?4 AND account=?5 AND validity=?6 AND uid=?7",
            params![raw,preview,mail.attachment_count()>0,key,profile.id,validity,uid])?;
        Ok(raw.to_vec())
    }

    pub fn sync(
        &mut self,
        profile: &Account,
        secret: &str,
        mut changed: impl FnMut() -> bool,
    ) -> Result<()> {
        let mut session = profile.incoming.imap(secret)?;
        self.sync_folder(&mut session, profile, "INBOX", &mut changed)?;
        let list = session.list(None, Some("*")).map_err(|_| Error::Network)?;
        let caps = session.capabilities().map_err(|_| Error::Network)?;
        self.0.execute(
            "INSERT OR REPLACE INTO capabilities VALUES(?1,?2)",
            params![
                profile.id,
                caps.has_str("UIDPLUS") || caps.has_str("IMAP4REV2")
            ],
        )?;
        for entry in list.iter() {
            if entry.name().eq_ignore_ascii_case("INBOX")
                || entry
                    .attributes()
                    .contains(&imap_proto::NameAttribute::NoSelect)
            {
                continue;
            }
            self.classify(&profile.id, entry.name(), entry.attributes())?;
            self.sync_folder(&mut session, profile, entry.name(), &mut changed)?;
        }
        let _ = session.logout();
        Ok(())
    }

    fn sync_folder(
        &mut self,
        session: &mut Session,
        profile: &Account,
        folder: &str,
        changed: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        let selected = session.examine(folder).map_err(|_| Error::Rejected)?;
        let validity = selected.uid_validity.ok_or(Error::Rejected)?;
        let first = self
            .0
            .query_row(
                "SELECT key FROM messages WHERE account=?1 AND folder=?2 AND validity=?3 LIMIT 1",
                params![profile.id, folder, validity],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_none();
        self.0.execute("INSERT INTO folders VALUES(?1,?2,?3) ON CONFLICT(account,name) DO UPDATE SET validity=excluded.validity",
            params![profile.id,folder,validity])?;
        self.reconcile_generation(&profile.id, folder, validity)?;
        if selected.exists == 0 {
            self.prune(&profile.id, folder, validity, &Default::default())?;
            return Ok(());
        }
        if !first {
            let present = session.uid_search("ALL").map_err(|_| Error::Network)?;
            self.prune(&profile.id, folder, validity, &present)?;
        }
        let mut initial = std::collections::HashSet::new();
        if first && folder == "INBOX" {
            let seq = format!("{}:*", selected.exists.saturating_sub(49).max(1));
            let messages = session.fetch(seq, HEADERS).map_err(|_| Error::Network)?;
            initial.extend(messages.iter().filter_map(|m| m.uid));
            self.insert_headers(profile, folder, validity, &messages)?;
            if !changed() {
                return Err(Error::Conflict);
            }
        }
        let query = if profile.days == 0 {
            "ALL".to_string()
        } else {
            let cutoff =
                DateTime::<Utc>::from_timestamp(now() - i64::from(profile.days) * 86400, 0)
                    .ok_or(Error::Invalid)?;
            format!("SINCE {}", cutoff.format("%d-%b-%Y"))
        };
        let mut ids: Vec<_> = session
            .uid_search(query)
            .map_err(|_| Error::Network)?
            .into_iter()
            .filter(|uid| !initial.contains(uid))
            .collect();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        for batch in ids.chunks(100) {
            let uids = batch
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let messages = session
                .uid_fetch(uids, HEADERS)
                .map_err(|_| Error::Network)?;
            self.insert_headers(profile, folder, validity, &messages)?;
            if !changed() {
                return Err(Error::Conflict);
            }
        }
        Ok(())
    }

    fn insert_headers(
        &mut self,
        profile: &Account,
        folder: &str,
        validity: u32,
        headers: &imap::types::Fetches,
    ) -> Result<()> {
        let tx = self.0.transaction()?;
        let parser = MessageParser::default();
        for msg in headers.iter() {
            let (Some(uid), Some(header)) = (msg.uid, msg.header()) else {
                continue;
            };
            let Some(mail) = parser.parse_headers(header) else {
                continue;
            };
            let sender = mail.from().and_then(|s| s.first());
            let address = sender.and_then(|s| s.address()).unwrap_or_default();
            let name = sender.and_then(|s| s.name()).unwrap_or(address);
            let stamp = msg
                .internal_date()
                .map(|d| d.timestamp())
                .unwrap_or_else(now);
            let unread = !msg.flags().contains(&imap::types::Flag::Seen);
            let starred = msg.flags().contains(&imap::types::Flag::Flagged);
            let mixed = String::from_utf8_lossy(header)
                .to_ascii_lowercase()
                .contains("multipart/mixed");
            tx.execute("INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
                VALUES((SELECT value+1 FROM message_sequence),?1,?2,?3,?4,?5,?6,?7,?8,'',?9,?10,?11) ON CONFLICT(account,folder,validity,uid) DO UPDATE SET
                unread=CASE WHEN EXISTS(SELECT 1 FROM actions WHERE message=messages.key AND kind='read' AND phase!='conflict') THEN messages.unread ELSE excluded.unread END,
                starred=CASE WHEN EXISTS(SELECT 1 FROM actions WHERE message=messages.key AND kind='star' AND phase!='conflict') THEN messages.starred ELSE excluded.starred END",params![profile.id,folder,validity,uid,stamp,name,address,
                    mail.subject().unwrap_or(crate::zh::UNTITLED),unread,starred,mixed])?;
        }
        tx.commit()?;
        Ok(())
    }
}

const HEADERS: &str = "(UID FLAGS INTERNALDATE BODY.PEEK[HEADER])";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chinese_mailboxes_keep_ampersands_and_surrogate_pairs() {
        assert_eq!(decode_folder("&U,BTFw-"), "台北");
        let name = "旅行 & 工作/发票🚲";
        assert_eq!(decode_folder(&encode_folder(name)), name);
    }
}
