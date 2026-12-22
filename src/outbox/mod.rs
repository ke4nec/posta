pub mod smtp;
#[cfg(test)]
pub(crate) mod tests;

use crate::mail::attachment::Attachment;
use lettre::message::{Mailbox, Message, MultiPart, SinglePart, header::ContentType};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Error {
    Storage,
    Invalid,
    Network,
    Paused,
    LowSpace,
    SignIn,
    Auth,
    Tls,
    OAuth,
    Vault,
    Proxy,
    Uidl,
    Rejected,
    TooLarge,
    Conflict,
    FolderActionsPending,
    FolderPreviewExpired,
    Canceled,
}

// A text shown only through `Error` is named `error-<cause>` after its variant. `uidl-short`
// is also a label of the wizard, so it keeps that name.
impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::Uidl => crate::i18n::label!("uidl-short"),
            Self::Paused => crate::i18n::label!("error-paused"),
            Self::LowSpace => crate::i18n::label!("error-low-space"),
            Self::SignIn => crate::i18n::label!("error-sign-in"),
            Self::Auth => crate::i18n::label!("error-auth"),
            Self::Tls => crate::i18n::label!("error-tls"),
            Self::Network => crate::i18n::label!("error-network"),
            Self::Proxy => crate::i18n::label!("error-proxy"),
            Self::OAuth => crate::i18n::label!("error-oauth"),
            Self::Vault => crate::i18n::label!("error-vault"),
            Self::Rejected => crate::i18n::label!("error-rejected"),
            Self::Storage => crate::i18n::label!("error-storage"),
            Self::Invalid => crate::i18n::label!("error-invalid"),
            Self::TooLarge => crate::i18n::label!("error-too-large"),
            Self::Conflict => crate::i18n::label!("error-conflict"),
            Self::FolderActionsPending => crate::i18n::label!("error-folder-actions-pending"),
            Self::FolderPreviewExpired => crate::i18n::label!("error-folder-preview-expired"),
            Self::Canceled => crate::i18n::label!("canceled"),
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self::Storage
    }
}

impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Network
    }
}

pub fn millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
pub struct Content {
    pub account: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub body: String,
    pub signature: String,
    pub original_account: Option<String>,
    pub reply_to: Option<String>,
    pub references: Vec<String>,
}

#[derive(Clone)]
pub struct Draft {
    pub id: String,
    pub content: Content,
    pub files: Vec<Attachment>,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            content: Content::default(),
            files: Vec::new(),
        }
    }
}

/// Keep the original spelling (including quoted display names) when editing a list.
pub(crate) fn address_parts(value: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    let mut escaped = false;
    value
        .split(move |ch| {
            if ch == '"' && !escaped {
                quoted = !quoted;
            }
            escaped = ch == '\\' && !escaped;
            !quoted && matches!(ch, '\r' | '\n' | ',' | ';' | '，' | '；')
        })
        .map(str::trim)
        .filter(|part| !part.is_empty())
}

pub fn addresses(value: &str) -> Result<Vec<Mailbox>> {
    let mut recipients = Vec::new();
    for part in address_parts(value) {
        // A newline inside a quoted name cannot be copied to an outgoing header.
        if part.contains(['\r', '\n']) {
            return Err(Error::Invalid);
        }
        recipients.push(part.parse::<Mailbox>().map_err(|_| Error::Invalid)?);
    }
    if recipients.is_empty() && !value.trim().is_empty() {
        return Err(Error::Invalid);
    }
    Ok(recipients)
}

impl Draft {
    pub fn export(&self, folder: &Path) -> std::io::Result<()> {
        let staging = tempfile::Builder::new()
            .prefix("Posta-")
            .tempdir_in(folder)?;
        let draft = &self.content;
        let text = format!(
            "发件人：{}\r\n收件人：{}\r\n抄送：{}\r\n密送：{}\r\n主题：{}\r\n\r\n{}\r\n\r\n{}",
            draft.from, draft.to, draft.cc, draft.bcc, draft.subject, draft.body, draft.signature
        );
        std::fs::write(staging.path().join("草稿.txt"), text)?;
        for file in &self.files {
            file.save(staging.path(), &std::sync::atomic::AtomicBool::new(false))?;
        }
        std::fs::rename(
            staging.path(),
            folder.join(format!("草稿-{}", Uuid::new_v4())),
        )?;
        Ok(())
    }

    pub fn eml(&self) -> Result<Vec<u8>> {
        // Drafts can contain incomplete recipient chips, which are not a valid SMTP envelope.
        let c = &self.content;
        let mut text = c.body.clone();
        if !c.signature.is_empty() {
            text.push_str(&format!("\r\n-- \r\n{}", c.signature));
        }
        let mut builder = Message::builder()
            .subject(c.subject.replace(['\r', '\n'], " "))
            .message_id(Some(format!("<{}@posta.local>", self.id)));
        let from: Mailbox = c.from.parse().map_err(|_| Error::Invalid)?;
        builder = builder.from(from);
        let envelope = lettre::address::Envelope::new(
            None,
            vec!["draft@posta.invalid".parse().map_err(|_| Error::Invalid)?],
        )
        .map_err(|_| Error::Invalid)?;
        for (kind, field) in [("To", &c.to), ("Cc", &c.cc), ("Bcc", &c.bcc)] {
            match addresses(field) {
                Ok(values) => {
                    for mailbox in values {
                        builder = match kind {
                            "To" => builder.to(mailbox),
                            "Cc" => builder.cc(mailbox),
                            _ => builder.bcc(mailbox),
                        };
                    }
                }
                Err(_) => text.push_str(&format!("\r\n{kind}: {field}")),
            }
        }
        let mut parts = MultiPart::mixed().singlepart(SinglePart::plain(text));
        for file in &self.files {
            let mime =
                ContentType::parse("application/octet-stream").map_err(|_| Error::Invalid)?;
            parts = parts.singlepart(
                lettre::message::Attachment::new(file.name.clone()).body(file.data.to_vec(), mime),
            );
        }
        let message = builder
            .keep_bcc()
            .envelope(envelope)
            .multipart(parts)
            .map_err(|_| Error::Invalid)?;
        Ok(message.formatted())
    }

    pub fn prepare(&self) -> Result<(Vec<String>, Vec<u8>)> {
        let c = &self.content;
        if c.subject.contains(['\r', '\n']) || c.account.is_empty() {
            return Err(Error::Invalid);
        }
        let sender: Mailbox = c.from.parse().map_err(|_| Error::Invalid)?;
        let mut builder = Message::builder()
            .from(sender)
            .subject(&c.subject)
            .message_id(Some(format!("<{}@posta.local>", self.id)));
        let mut seen = HashSet::new();
        let mut envelope = Vec::new();
        for (index, values) in [&c.to, &c.cc, &c.bcc].iter().enumerate() {
            for mailbox in addresses(values)? {
                let address = mailbox.email.to_string();
                if !seen.insert(address.to_ascii_lowercase()) {
                    continue;
                }
                envelope.push(address);
                builder = match index {
                    0 => builder.to(mailbox),
                    1 => builder.cc(mailbox),
                    _ => builder.bcc(mailbox),
                };
            }
        }
        if envelope.is_empty() {
            return Err(Error::Invalid);
        }
        if let Some(parent) = &c.reply_to {
            let safe = |id: &str| id.contains('@') && !id.contains(['\r', '\n', '<', '>', ' ']);
            if safe(parent) {
                let mut refs = c
                    .references
                    .iter()
                    .filter(|s| safe(s))
                    .map(|s| format!("<{s}>"))
                    .collect::<Vec<_>>();
                let id = format!("<{parent}>");
                if refs.last() != Some(&id) {
                    refs.push(id.clone());
                }
                builder = builder.in_reply_to(id).references(refs.join(" "));
            }
        }
        let text = if c.signature.is_empty() {
            c.body.clone()
        } else {
            format!("{}\n\n-- \n{}", c.body, c.signature)
        };
        let body = SinglePart::plain(text);
        let message = if self.files.is_empty() {
            builder.singlepart(body)
        } else {
            let mut all = MultiPart::mixed().singlepart(body);
            for file in &self.files {
                let mime =
                    ContentType::parse("application/octet-stream").map_err(|_| Error::Invalid)?;
                let part = lettre::message::Attachment::new(file.name.clone())
                    .body(file.data.to_vec(), mime);
                all = all.singlepart(part);
            }
            builder.multipart(all)
        }
        .map_err(|_| Error::Invalid)?;
        Ok((envelope, message.formatted()))
    }
}

pub struct Store(pub(crate) Connection, std::path::PathBuf);
mod management;
pub use management::{Decision, Entry, Recipient};

// Keep the user_version written by the first versioned build. Future changes to existing
// objects need an explicit migration from this version, even when the creation SQL changes.
const SCHEMA_VERSION: i32 = 752_551_539;

const SCHEMA: &str = "
            CREATE TABLE IF NOT EXISTS vault_cleanup(key TEXT PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS profiles(id TEXT PRIMARY KEY, config TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS onboarding(completed INTEGER PRIMARY KEY CHECK(completed=1));
            CREATE TABLE IF NOT EXISTS inbox_progress(
                account TEXT PRIMARY KEY REFERENCES profiles(id) ON DELETE CASCADE,
                validity INTEGER NOT NULL, uid INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS messages(
                key INTEGER PRIMARY KEY, account TEXT NOT NULL, folder TEXT NOT NULL, validity INTEGER NOT NULL,
                uid INTEGER NOT NULL, stamp INTEGER NOT NULL, sender TEXT NOT NULL, address TEXT NOT NULL,
                subject TEXT NOT NULL, preview TEXT NOT NULL, unread INTEGER NOT NULL, starred INTEGER NOT NULL,
                attachment INTEGER NOT NULL, body BLOB, UNIQUE(account,folder,validity,uid)
            );
            CREATE TABLE IF NOT EXISTS message_sequence(value INTEGER NOT NULL);
            INSERT INTO message_sequence SELECT coalesce((SELECT max(key) FROM messages),0) WHERE NOT EXISTS(SELECT 1 FROM message_sequence);
            CREATE TRIGGER IF NOT EXISTS advance_message_key AFTER INSERT ON messages BEGIN
                UPDATE message_sequence SET value=max(value,NEW.key);
            END;
            CREATE INDEX IF NOT EXISTS recent ON messages(account,folder,stamp DESC);
            CREATE TABLE IF NOT EXISTS folders(account TEXT, name TEXT, validity INTEGER, PRIMARY KEY(account,name));
            CREATE TABLE IF NOT EXISTS capabilities(account TEXT PRIMARY KEY,precise INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS folder_ops(account TEXT PRIMARY KEY,folder TEXT,validity INTEGER,operation TEXT,target TEXT,state TEXT);
            CREATE TABLE IF NOT EXISTS rights(account TEXT,folder TEXT,validity INTEGER,kind TEXT, PRIMARY KEY(account,folder,validity,kind));
            CREATE TABLE IF NOT EXISTS roles(account TEXT,role TEXT,name TEXT,PRIMARY KEY(account,role));
            CREATE TABLE IF NOT EXISTS actions(
                id INTEGER PRIMARY KEY, message INTEGER NOT NULL, account TEXT NOT NULL, folder TEXT NOT NULL,
                validity INTEGER NOT NULL, uid INTEGER NOT NULL, subject TEXT NOT NULL, kind TEXT NOT NULL,
                target TEXT NOT NULL, phase TEXT NOT NULL, due INTEGER NOT NULL, dest_validity INTEGER, dest_uid INTEGER
            );
            CREATE INDEX IF NOT EXISTS by_message ON actions(message,kind);
            CREATE INDEX IF NOT EXISTS pending_actions ON actions(account,phase,due);
            CREATE TABLE IF NOT EXISTS pop_ids(
                id INTEGER PRIMARY KEY, account TEXT NOT NULL, uidl TEXT NOT NULL, UNIQUE(account,uidl)
            );
            CREATE TABLE IF NOT EXISTS letters(
                id TEXT PRIMARY KEY, account TEXT NOT NULL, content TEXT NOT NULL,
                wire BLOB, updated INTEGER NOT NULL, hold_until INTEGER,
                copy TEXT NOT NULL DEFAULT 'none', retry_copy INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS files(
                letter TEXT REFERENCES letters ON DELETE CASCADE, ordinal INTEGER,
                name TEXT NOT NULL, data BLOB NOT NULL, PRIMARY KEY(letter,ordinal)
            );
            CREATE TABLE IF NOT EXISTS recipients(
                letter TEXT REFERENCES letters ON DELETE CASCADE, address TEXT NOT NULL,
                state TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, due INTEGER NOT NULL DEFAULT 0,
                code INTEGER, PRIMARY KEY(letter,address)
            );
            CREATE INDEX IF NOT EXISTS ready ON recipients(state,due);
        ";

impl Store {
    pub fn root(&self) -> &Path {
        &self.1
    }

    pub fn open(root: &Path) -> Result<Self> {
        let directory = root.join("protected");
        std::fs::create_dir_all(&directory).map_err(|_| Error::Storage)?;
        let mut conn = Connection::open(directory.join("mail.sqlite3"))?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch(
            "
            PRAGMA journal_mode=WAL;
            PRAGMA synchronous=FULL;
            PRAGMA foreign_keys=ON;
        ",
        )?;
        let version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        match version {
            SCHEMA_VERSION => {}
            0 => {
                // New and unversioned mailboxes share the same initial schema.
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                tx.execute_batch(SCHEMA)?;
                tx.execute_batch(crate::catalog::TABLES)?;
                tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
                tx.commit()?;
            }
            _ => return Err(Error::Storage),
        }
        crate::catalog::views(&conn)?;
        Ok(Self(conn, root.to_owned()))
    }

    // Only called once on process startup before any workers can claim an envelope.
    pub fn recover(&mut self) -> Result<()> {
        self.0.execute_batch(
            "
            BEGIN IMMEDIATE;
            UPDATE actions SET phase='conflict' WHERE phase='transferring';
            UPDATE folder_ops SET state='failed' WHERE state='running';
            -- Older removals queued the frozen UIDs for ordinary replay. Keep them with
            -- the original task, including interrupted removals awaiting acknowledgement.
            UPDATE actions SET phase='preview' WHERE kind='delete' AND phase='ready' AND due=0
                AND EXISTS(SELECT 1 FROM folder_ops o WHERE o.account=actions.account
                    AND o.folder=actions.folder AND o.validity=actions.validity AND o.operation='delete_empty');
            DELETE FROM actions WHERE phase='preview' AND NOT EXISTS(
                SELECT 1 FROM folder_ops o WHERE o.account=actions.account AND o.folder=actions.folder
                    AND o.validity=actions.validity AND o.operation='delete_empty' AND o.state IN ('ready','failed'));
            DELETE FROM folder_ops WHERE state IN ('preview','scan');
            UPDATE recipients SET state='unknown' WHERE state='finishing';
            UPDATE recipients SET state='queued' WHERE state='sending';
            UPDATE letters SET hold_until=-1 WHERE hold_until IS NOT NULL;
            UPDATE letters SET copy='uncertain' WHERE copy='appending';
            COMMIT;
        ",
        )?;
        Ok(())
    }

    pub fn save(&mut self, draft: &Draft, enqueue: Option<u8>) -> Result<()> {
        let prepared = enqueue.map(|_| draft.prepare()).transpose()?;
        let c = &draft.content;
        let json = serde_json::to_string(c).map_err(|_| Error::Storage)?;
        let stamp = now();
        let until = match enqueue {
            Some(seconds @ 1..=60) => Some(millis() + i64::from(seconds) * 1000),
            Some(0) | None => None,
            _ => return Err(Error::Invalid),
        };
        let tx = self.0.transaction()?;
        let changed=tx.execute("INSERT INTO letters(id,account,content,wire,updated,hold_until) VALUES(?1,?2,?3,?4,?5,?6)
            ON CONFLICT(id) DO UPDATE SET account=excluded.account,content=excluded.content,
            wire=excluded.wire,updated=excluded.updated,hold_until=excluded.hold_until WHERE letters.wire IS NULL",
            params![draft.id,c.account,json,prepared.as_ref().map(|(_,w)|w),stamp,until])?;
        if changed != 1 {
            return Err(Error::Conflict);
        }
        tx.execute("DELETE FROM files WHERE letter=?1", [&draft.id])?;
        for (i, file) in draft.files.iter().enumerate() {
            tx.execute(
                "INSERT INTO files VALUES(?1,?2,?3,?4)",
                params![draft.id, i as i64, file.draft_name(), file.data.as_ref()],
            )?;
        }
        if let Some((recipients, _)) = prepared {
            for address in recipients {
                tx.execute(
                    "INSERT INTO recipients(letter,address,state) VALUES(?1,?2,'queued')",
                    params![draft.id, address],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn draft(&self, id: &str) -> Result<Draft> {
        let json: String = self.0.query_row(
            "SELECT content FROM letters WHERE id=?1 AND wire IS NULL",
            [id],
            |row| row.get(0),
        )?;
        let content = serde_json::from_str(&json).map_err(|_| Error::Storage)?;
        let mut q = self
            .0
            .prepare("SELECT name,data FROM files WHERE letter=?1 ORDER BY ordinal")?;
        let files = q
            .query_map([id], |r| {
                Ok(Attachment::from_draft(
                    &r.get::<_, String>(0)?,
                    r.get::<_, Vec<u8>>(1)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Draft {
            id: id.to_owned(),
            content,
            files,
        })
    }

    pub fn discard(&self, id: &str) -> Result<()> {
        self.0
            .execute("DELETE FROM letters WHERE id=?1 AND wire IS NULL", [id])?;
        Ok(())
    }

    pub fn ready(&self, account: &str, at: i64) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row(
                "SELECT l.id FROM letters l JOIN recipients r ON l.id=r.letter
            WHERE l.account=?1 AND (l.hold_until IS NULL OR l.hold_until BETWEEN 0 AND ?3)
            AND r.state='queued' AND r.due<=?2 ORDER BY updated LIMIT 1",
                params![account, at, millis()],
                |r| r.get(0),
            )
            .optional()?)
    }
}
