use crate::{
    account::{Account, Session},
    outbox::{Error, Result, Store, now},
};
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use chrono::{DateTime, Local, TimeZone, Utc};
use mail_parser::MessageParser;
use rusqlite::params;

pub struct SyncProgress {
    pub folder: String,
    pub processed: usize,
    pub total: Option<usize>,
}

pub struct Record {
    pub tags: Vec<i64>,
    pub priority: i32,
    pub reminder: Option<i64>,
    /// Receive time in UTC seconds. The local day and clock time are formatted on demand.
    pub stamp: i64,
    pub bytes: Option<u64>,
    pub files: Vec<crate::catalog::FileInfo>,
    pub to: String,
    pub cc: String,
    pub cached: bool,
    pub files_cached: bool,
    pub body_hit: bool,
    pub body_field_hit: bool,
    pub snippet: String,
    pub key: i64,
    pub account: String,
    pub folder: String,
    pub name: String,
    pub address: String,
    pub subject: String,
    pub preview: String,
    pub unread: bool,
    pub starred: bool,
    pub star_writable: bool,
    pub attachment: bool,
    pub pending: bool,
    pub restoring: bool,
    pub junk: bool,
    pub trash: bool,
}

impl Record {
    /// The local calendar day, as the list and the date filters name it.
    pub fn day(&self) -> String {
        self.local().format("%Y-%m-%d").to_string()
    }

    /// The local clock time.
    pub fn time(&self) -> String {
        self.local().format("%H:%M").to_string()
    }

    /// The local day and clock time, converted from the stamp once.
    pub fn day_time(&self) -> (String, String) {
        let local = self.local();
        (
            local.format("%Y-%m-%d").to_string(),
            local.format("%H:%M").to_string(),
        )
    }

    fn local(&self) -> DateTime<Local> {
        Local
            .timestamp_opt(self.stamp, 0)
            .earliest()
            .unwrap_or_default()
    }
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

/// Every record a view can list, unordered. `Store::index` sorts them and `Store::record` keeps
/// one, so a local change rereads its own rows instead of the whole mailbox.
const INDEX: &str = "WITH folder_state AS MATERIALIZED (
        SELECT f.account, f.name, f.validity,
            EXISTS(SELECT 1 FROM roles WHERE account=f.account AND name=f.name AND role='junk') AS junk,
            EXISTS(SELECT 1 FROM roles WHERE account=f.account AND name=f.name AND role='trash') AS trash,
            NOT EXISTS(SELECT 1 FROM rights WHERE account=f.account AND folder=f.name AND validity=f.validity AND kind IN ('all','star'))
            AND NOT EXISTS(SELECT 1 FROM roles WHERE account=f.account AND name=f.name AND role='drafts')
            AND NOT EXISTS(SELECT 1 FROM folder_ops WHERE account=f.account AND folder=f.name AND state!='failed') AS star_writable
        FROM selectable_folders f
    )
    SELECT m.key,m.account,m.folder,m.sender,m.address,m.subject,m.preview,m.stamp,
    m.unread,m.starred,m.attachment,
    EXISTS(SELECT 1 FROM actions a WHERE a.message=m.key AND phase NOT IN ('conflict','preview')),
    f.junk, f.trash,
    (SELECT group_concat(tag) FROM tagged WHERE message=m.key),coalesce(p.value,0),
    s.recipients,s.cc,s.files,s.bytes,(m.body IS NOT NULL OR c.body_only IS 1),(SELECT due FROM reminders WHERE message=m.key AND done=0),
    (m.body IS NOT NULL OR c.body_only IS 0),
    CASE WHEN m.folder != 'INBOX' THEN EXISTS(
        SELECT 1 FROM actions a WHERE a.message=m.key AND a.kind='move'
        AND a.target='INBOX' AND a.phase IN ('ready','transferring','copied')
    ) ELSE 0 END,
    f.star_writable
    FROM messages m
    JOIN folder_state f ON f.account=m.account AND f.name=m.folder AND f.validity=m.validity
    LEFT JOIN partial_cache c ON c.message=m.key
    LEFT JOIN search_content s ON s.message=m.key
    LEFT JOIN priorities p ON p.message=m.key
    WHERE NOT EXISTS(SELECT 1 FROM missing WHERE message=m.key)
      AND NOT EXISTS(SELECT 1 FROM actions a WHERE a.message=m.key AND a.phase='unmapped')";

impl Store {
    pub fn collect_arrivals(&self, account: &str, completed: bool) -> Result<Vec<i64>> {
        use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};

        // Read the same committed batch for the list and the per-account notification cursor.
        let tx = Transaction::new_unchecked(&self.0, TransactionBehavior::Immediate)?;
        let before: Option<(i64, i64)> = tx
            .query_row(
                "SELECT validity,uid FROM inbox_progress WHERE account=?1",
                [account],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (validity, latest): (i64, i64) = tx
            .query_row(
                "SELECT f.validity, coalesce((SELECT max(m.uid) FROM messages m
              WHERE m.account=f.account AND m.folder=f.name AND m.validity=f.validity),0)
             FROM folders f WHERE f.account=?1 AND f.name='INBOX'",
                [account],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .unwrap_or((0, 0));
        let arrivals = self.arrivals(account, before, validity, latest)?;
        // Only a complete import can establish a baseline, including an empty POP3 inbox.
        // Removing or moving the newest local copy must never lower an existing cursor.
        let advance = match before {
            Some((generation, uid)) if generation == validity => latest > uid,
            _ => completed,
        };
        if advance {
            tx.execute(
                "INSERT INTO inbox_progress(account, validity, uid) VALUES(?1, ?2, ?3)
                 ON CONFLICT(account) DO UPDATE SET validity=excluded.validity, uid=excluded.uid",
                params![account, validity, latest],
            )?;
        }
        tx.commit()?;
        Ok(arrivals)
    }

    pub fn arrivals(
        &self,
        account: &str,
        before: Option<(i64, i64)>,
        validity: i64,
        latest: i64,
    ) -> Result<Vec<i64>> {
        let Some((generation, uid)) = before else {
            return Ok(Vec::new());
        };
        if generation != validity || latest <= uid {
            return Ok(Vec::new());
        }
        let mut query=self.0.prepare("SELECT key FROM messages WHERE account=?1 AND folder='INBOX' AND validity=?2 AND uid>?3 AND uid<=?4")?;
        Ok(query
            .query_map(params![account, validity, uid, latest], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn index(&self) -> Result<Vec<Record>> {
        self.indexed(&format!("{INDEX} ORDER BY stamp DESC,key DESC"), [])
    }

    /// The indexed record of `key`, or `None` when no view lists it.
    pub fn record(&self, key: i64) -> Result<Option<Record>> {
        Ok(self.indexed(&format!("{INDEX} AND m.key=?1"), [key])?.pop())
    }

    fn indexed(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<Record>> {
        let mut query = self.0.prepare_cached(sql)?;
        Ok(query
            .query_map(params, |row| {
                Ok(Record {
                    key: row.get(0)?,
                    account: row.get(1)?,
                    folder: row.get(2)?,
                    name: row.get(3)?,
                    address: row.get(4)?,
                    subject: row.get(5)?,
                    preview: row.get(6)?,
                    stamp: row.get(7)?,
                    unread: row.get(8)?,
                    starred: row.get(9)?,
                    star_writable: row.get(24)?,
                    attachment: row.get(10)?,
                    pending: row.get(11)?,
                    restoring: row.get(23)?,
                    junk: row.get(12)?,
                    trash: row.get(13)?,
                    tags: row
                        .get::<_, Option<String>>(14)?
                        .unwrap_or_default()
                        .split(',')
                        .filter_map(|s| s.parse().ok())
                        .collect(),
                    priority: row.get(15)?,
                    to: row.get::<_, Option<_>>(16)?.unwrap_or_default(),
                    cc: row.get::<_, Option<_>>(17)?.unwrap_or_default(),
                    // Most mail has no indexed file, and its stored list is this exact text.
                    files: row
                        .get::<_, Option<String>>(18)?
                        .filter(|s| s != "[]")
                        .and_then(|s| serde_json::from_str(&s).ok())
                        .unwrap_or_default(),
                    bytes: row.get::<_, Option<i64>>(19)?.map(|n| n as u64),
                    cached: row.get(20)?,
                    reminder: row.get(21)?,
                    files_cached: row.get(22)?,
                    body_hit: false,
                    body_field_hit: false,
                    snippet: String::new(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn folders(&self) -> Result<Vec<(String, String)>> {
        let mut query = self.0.prepare(
            "SELECT account,name FROM selectable_folders WHERE name!='INBOX' ORDER BY name",
        )?;
        Ok(query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn fetch_body(&self, key: i64, profile: &Account, secret: Option<&str>) -> Result<Vec<u8>> {
        self.fetch_body_cancelable(key, profile, secret, None)
    }

    pub(crate) fn fetch_body_cancelable(
        &self,
        key: i64,
        profile: &Account,
        secret: Option<&str>,
        cancel: Option<&crate::account::SocketCancel>,
    ) -> Result<Vec<u8>> {
        if cancel.is_some_and(crate::account::SocketCancel::is_cancelled) {
            return Err(Error::Canceled);
        }
        let (folder, validity, uid, cached): (String, u32, u32, Option<Vec<u8>>) =
            self.0.query_row(
                "SELECT folder,validity,uid,body FROM messages WHERE key=?1 AND account=?2",
                params![key, profile.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        if let Some(cached) = cached {
            return Ok(cached);
        }
        if profile.pop {
            return Err(Error::Storage);
        }
        if profile.paused {
            return Err(Error::Paused);
        }
        if !crate::storage::enough_space(self.root()) {
            return Err(Error::LowSpace);
        }
        let secret = secret.ok_or(Error::SignIn)?;
        self.download_body(key, profile, &folder, validity, uid, secret, cancel)
            .map_err(|error| cancel.map_or(error, |c| c.classify(error)))
            .inspect_err(|&error| {
                if error != Error::Canceled {
                    crate::diagnostics::record(
                        self.root(),
                        &profile.id,
                        crate::diagnostics::Phase::FetchBody,
                        error,
                        None,
                    );
                }
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn download_body(
        &self,
        key: i64,
        profile: &Account,
        folder: &str,
        validity: u32,
        uid: u32,
        secret: &str,
        cancel: Option<&crate::account::SocketCancel>,
    ) -> Result<Vec<u8>> {
        let socket = profile.incoming.connect_cancelable(&profile.id, cancel)?;
        let mut session = profile.incoming.imap_socket(secret, socket)?;
        let selected = session.examine(folder).map_err(|_| Error::Rejected)?;
        if selected.uid_validity != Some(validity) {
            return Err(Error::Conflict);
        }
        let response = session
            .uid_fetch(uid.to_string(), "(UID BODY.PEEK[])")
            .map_err(|_| Error::Network)?;
        if cancel.is_some_and(crate::account::SocketCancel::is_cancelled) {
            return Err(Error::Canceled);
        }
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
        let tx = self.0.unchecked_transaction()?;
        if tx.execute("UPDATE messages SET body=?1,preview=?2,attachment=?3 WHERE key=?4 AND account=?5 AND validity=?6 AND uid=?7 AND folder=?8",
            params![raw,preview,crate::catalog::indexed_attachments(&mail).next().is_some(),key,profile.id,validity,uid,folder])?!=1{return Err(Error::Conflict);}
        crate::catalog::index_mail(&tx, key, &mail, Some(raw.len() as u64), true)?;
        tx.commit()?;
        Ok(raw.to_vec())
    }

    /// Returns whether the authenticated server advertised IDLE during this sync.
    pub fn sync(
        &mut self,
        profile: &Account,
        secret: &str,
        mut changed: impl FnMut(SyncProgress) -> bool,
    ) -> Result<bool> {
        let mut session = profile.incoming.imap(&profile.id, secret)?;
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
        let mut listed = std::collections::HashSet::new();
        let mut noselect = Vec::new();
        for entry in list.iter() {
            if entry.name().eq_ignore_ascii_case("INBOX") {
                continue;
            }
            listed.insert(entry.name());
            if entry
                .attributes()
                .contains(&imap_proto::NameAttribute::NoSelect)
            {
                noselect.push(entry.name());
                continue;
            }
            self.classify(&profile.id, entry.name(), entry.attributes())?;
            self.sync_folder(&mut session, profile, entry.name(), &mut changed)?;
        }
        self.reconcile_folders(&profile.id, &listed, &noselect)?;
        let _ = session.logout();
        Ok(caps.has_str("IDLE"))
    }

    fn sync_folder(
        &mut self,
        session: &mut Session,
        profile: &Account,
        folder: &str,
        changed: &mut impl FnMut(SyncProgress) -> bool,
    ) -> Result<()> {
        // EXAMINE always opens read-only. SELECT reports actual rights, and HEADERS uses BODY.PEEK.
        let selected = crate::organize::select_folder(session, folder)?;
        let validity = selected.validity;
        self.update_star_rights(&profile.id, folder, &selected)?;
        let (known, latest): (bool, u32) = self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM folders WHERE account=?1 AND name=?2 AND validity=?3),
                    coalesce(max(uid),0) FROM messages WHERE account=?1 AND folder=?2 AND validity=?3",
            params![profile.id, folder, validity],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        // A failed initial fetch must leave the newest 50 eligible for the next attempt.
        let initial = if !known && folder == "INBOX" && selected.exists > 0 {
            let seq = format!("{}:*", selected.exists.saturating_sub(49).max(1));
            Some(session.fetch(seq, HEADERS).map_err(|_| Error::Network)?)
        } else {
            None
        };
        self.0.execute(
            "INSERT INTO folders VALUES(?1,?2,?3)
             ON CONFLICT(account,name) DO UPDATE SET validity=excluded.validity",
            params![profile.id, folder, validity],
        )?;
        self.reconcile_generation(&profile.id, folder, validity)?;
        if selected.exists == 0 {
            self.prune(&profile.id, folder, validity, &Default::default())?;
            return Ok(());
        }
        if known {
            let present = session.uid_search("ALL").map_err(|_| Error::Network)?;
            self.prune(&profile.id, folder, validity, &present)?;
        }
        let mut first_uids = std::collections::HashSet::new();
        if let Some(messages) = initial {
            first_uids.extend(messages.iter().filter_map(|m| m.uid));
            self.insert_headers(profile, folder, validity, &messages)?;
            if !changed(SyncProgress {
                folder: "INBOX".into(),
                processed: first_uids.len(),
                total: None,
            }) {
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
            .filter(|uid| !first_uids.contains(uid))
            .collect();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        if folder == "INBOX" && known {
            // The UI advances its notification cursor after each committed batch.
            // Fetch all newer UIDs in ascending order before refreshing older flags.
            let incoming = ids.partition_point(|uid| *uid > latest);
            ids[..incoming].reverse();
        }
        let mut processed = first_uids.len();
        let total = processed + ids.len();
        let name = folder.to_owned();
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
            processed += batch.len();
            if !changed(SyncProgress {
                folder: name.clone(),
                processed,
                total: Some(total),
            }) {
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
            let mut names = Vec::new();
            if let Some(structure) = msg.bodystructure() {
                collect_files(structure, &mut names);
            }
            let mixed = !names.is_empty()
                || String::from_utf8_lossy(header)
                    .to_ascii_lowercase()
                    .contains("multipart/mixed");
            tx.execute("INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
                VALUES((SELECT value+1 FROM message_sequence),?1,?2,?3,?4,?5,?6,?7,?8,'',?9,?10,?11) ON CONFLICT(account,folder,validity,uid) DO UPDATE SET
                unread=CASE WHEN EXISTS(SELECT 1 FROM actions WHERE message=messages.key AND kind='read' AND phase!='conflict') THEN messages.unread ELSE excluded.unread END,
                starred=CASE WHEN EXISTS(SELECT 1 FROM actions WHERE message=messages.key AND kind='star' AND phase!='conflict') THEN messages.starred ELSE excluded.starred END",params![profile.id,folder,validity,uid,stamp,name,address,
                    mail.subject().unwrap_or_default(),unread,starred,mixed])?;
            let key=tx.query_row("SELECT key FROM messages WHERE account=?1 AND folder=?2 AND validity=?3 AND uid=?4",params![profile.id,folder,validity,uid],|r|r.get(0))?;
            crate::catalog::index_mail(&tx, key, &mail, msg.size.map(u64::from), false)?;
            if !names.is_empty() {
                let files = serde_json::to_string(&names).map_err(|_| Error::Invalid)?;
                tx.execute(
                    "UPDATE search_content SET files=?2 WHERE message=?1 AND body IS NULL AND NOT EXISTS(SELECT 1 FROM partial_cache WHERE message=?1)",
                    params![key, files],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

// BODYSTRUCTURE carries separate MIME parameters. Use the same decoder and
// filename precedence as the full message, including numbered continuations.
fn attachment_name(common: &imap_proto::BodyContentCommon<'_>) -> Option<String> {
    use mail_parser::MimeHeaders;

    let disposition = common
        .disposition
        .as_ref()
        .and_then(|d| d.params.as_deref());
    let mut headers = String::new();
    for (header, field, params) in [
        ("Content-Disposition: attachment", "filename", disposition),
        (
            "Content-Type: application/octet-stream",
            "name",
            common.ty.params.as_deref(),
        ),
    ] {
        let Some(params) = params else { continue };
        let mut started = false;
        for (key, value) in params {
            let key = key.to_ascii_lowercase();
            if key.split('*').next() != Some(field)
                || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '*')
                || value.contains(['\r', '\n'])
            {
                continue;
            }
            if !started {
                headers.push_str(header);
                started = true;
            }
            headers.push_str("; ");
            headers.push_str(&key);
            headers.push_str("=\"");
            headers.push_str(&value.replace('\\', "\\\\").replace('"', "\\\""));
            headers.push('"');
        }
        if started {
            headers.push_str("\r\n");
        }
    }
    if headers.is_empty() {
        return None;
    }
    headers.push_str("\r\n");
    MessageParser::default()
        .parse_headers(headers.as_bytes())?
        .attachment_name()
        .map(str::to_owned)
}

fn collect_files(
    structure: &imap_proto::BodyStructure<'_>,
    files: &mut Vec<crate::catalog::FileInfo>,
) {
    use imap_proto::BodyStructure::*;
    let (common, other) = match structure {
        Multipart { bodies, .. } => {
            for part in bodies {
                collect_files(part, files);
            }
            return;
        }
        Basic { common, other, .. }
        | Message { common, other, .. }
        | Text { common, other, .. } => (common, other),
    };
    let name = attachment_name(common);
    if crate::catalog::is_indexed_file(
        name.is_some(),
        common.disposition.as_ref().map(|d| d.ty.as_ref()),
        &common.ty.ty,
    ) {
        files.push(crate::catalog::FileInfo {
            name: name.unwrap_or_default(),
            original_name: true,
            bytes: other.octets as usize,
        });
    }
}

const HEADERS: &str = "(UID FLAGS INTERNALDATE RFC822.SIZE BODYSTRUCTURE BODY.PEEK[HEADER])";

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
