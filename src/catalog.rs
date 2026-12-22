use crate::{
    outbox::{Error, Result, Store},
    sync::Record,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Part of the initial mailbox schema installed by `Store::open`.
pub(crate) const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS search_content(message INTEGER PRIMARY KEY REFERENCES messages(key) ON DELETE CASCADE,
        recipients TEXT DEFAULT '',cc TEXT DEFAULT '',body TEXT,files TEXT DEFAULT '[]',bytes INTEGER);
    CREATE TABLE IF NOT EXISTS groups_local(id INTEGER PRIMARY KEY AUTOINCREMENT,name TEXT NOT NULL UNIQUE COLLATE NOCASE);
    CREATE TABLE IF NOT EXISTS tags(id INTEGER PRIMARY KEY AUTOINCREMENT,parent INTEGER NOT NULL,name TEXT NOT NULL COLLATE NOCASE,
        color INTEGER NOT NULL,position INTEGER NOT NULL,UNIQUE(parent,name));
    CREATE TABLE IF NOT EXISTS tagged(message INTEGER REFERENCES messages(key) ON DELETE CASCADE,
        tag INTEGER REFERENCES tags(id) ON DELETE CASCADE,PRIMARY KEY(message,tag));
    CREATE INDEX IF NOT EXISTS members ON tagged(tag,message);
    CREATE TABLE IF NOT EXISTS priorities(message INTEGER PRIMARY KEY REFERENCES messages(key) ON DELETE CASCADE,value INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS searches(id INTEGER PRIMARY KEY AUTOINCREMENT,name TEXT UNIQUE COLLATE NOCASE,criteria TEXT);
    CREATE TABLE IF NOT EXISTS pins(account TEXT,name TEXT,position INTEGER,PRIMARY KEY(account,name),
        FOREIGN KEY(account,name) REFERENCES folders(account,name) ON DELETE CASCADE ON UPDATE CASCADE);
    CREATE TABLE IF NOT EXISTS sorts(view TEXT PRIMARY KEY,mode INTEGER);
    CREATE TABLE IF NOT EXISTS missing(message INTEGER PRIMARY KEY REFERENCES messages(key) ON DELETE CASCADE);
    CREATE TABLE IF NOT EXISTS partial_cache(
        message INTEGER PRIMARY KEY REFERENCES messages(key) ON DELETE CASCADE,
        body_only INTEGER NOT NULL CHECK(body_only IN (0,1)), mime BLOB NOT NULL,
        embedded TEXT NOT NULL);
    CREATE TRIGGER IF NOT EXISTS restored_mime AFTER UPDATE OF body ON messages
        WHEN NEW.body IS NOT NULL BEGIN DELETE FROM partial_cache WHERE message=NEW.key; END;
    CREATE TABLE IF NOT EXISTS sent_targets(id INTEGER PRIMARY KEY AUTOINCREMENT,letter TEXT NOT NULL UNIQUE REFERENCES letters(id) ON DELETE CASCADE);
    CREATE TABLE IF NOT EXISTS sent_reminders(target INTEGER PRIMARY KEY REFERENCES sent_targets(id) ON DELETE CASCADE,
        due INTEGER NOT NULL,done INTEGER DEFAULT 0,notified INTEGER DEFAULT 0);
    CREATE TABLE IF NOT EXISTS reminders(message INTEGER PRIMARY KEY REFERENCES messages(key) ON DELETE CASCADE,
        due INTEGER,done INTEGER DEFAULT 0,notified INTEGER DEFAULT 0);
    CREATE TABLE IF NOT EXISTS reminder_deliveries(
        message INTEGER NOT NULL REFERENCES reminders(message) ON UPDATE CASCADE ON DELETE CASCADE,
        due INTEGER NOT NULL, PRIMARY KEY(message,due)) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS sent_reminder_deliveries(
        target INTEGER NOT NULL REFERENCES sent_reminders(target) ON DELETE CASCADE,
        due INTEGER NOT NULL, PRIMARY KEY(target,due)) WITHOUT ROWID;
    ";

/// The views every connection has for its own over the tables.
pub(crate) fn views(db: &Connection) -> Result<()> {
    db.execute_batch(
        "
    CREATE TEMP VIEW IF NOT EXISTS selectable_folders AS
        SELECT f.account, f.name, f.validity FROM folders f
        WHERE NOT EXISTS(SELECT 1 FROM rights r WHERE r.account=f.account AND r.folder=f.name
            AND r.validity=f.validity AND r.kind='noselect');
    CREATE TEMP VIEW IF NOT EXISTS local_sent AS
        SELECT l.id,l.account FROM letters l JOIN profiles p ON p.id=l.account
        WHERE l.copy!='none' AND (l.copy!='saved' OR json_extract(p.config,'$.pop'));
    CREATE TEMP VIEW IF NOT EXISTS recoverable_imap AS
        SELECT m.key, m.account, coalesce(length(m.body),length(p.mime)) AS bytes
        FROM messages m JOIN selectable_folders f
            ON f.account=m.account AND f.name=m.folder AND f.validity=m.validity
        LEFT JOIN partial_cache p ON p.message=m.key
        WHERE (m.body IS NOT NULL OR p.message IS NOT NULL) AND m.validity>0 AND m.uid>0
            AND NOT EXISTS(SELECT 1 FROM missing WHERE message=m.key)
            AND NOT EXISTS(SELECT 1 FROM actions WHERE message=m.key)
            AND NOT EXISTS(SELECT 1 FROM folder_ops WHERE account=m.account AND folder=m.folder);
    ",
    )?;
    Ok(())
}

/// Older saved searches held a display label. A new search stores the server key
/// so two folders with the same label can be searched independently.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub enum FolderScope {
    Key(String),
    #[serde(untagged)]
    Label(String),
}

impl From<&str> for FolderScope {
    fn from(name: &str) -> Self {
        Self::Key(name.into())
    }
}

impl FolderScope {
    pub fn name(&self) -> &str {
        match self {
            Self::Key(name) | Self::Label(name) => name,
        }
    }
}

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Criteria {
    pub keyword: String,
    pub sender: String,
    pub to: String,
    pub cc: String,
    pub subject: String,
    pub body: String,
    pub filename: String,
    pub contact: String,
    pub accounts: Vec<String>,
    pub folder: Option<FolderScope>,
    pub include_deleted: bool,
    pub read: i32,
    pub star: i32,
    pub attachment: i32,
    pub reminder: i32,
    pub priorities: Vec<i32>,
    pub tags: Vec<i64>,
    pub group: Option<i64>,
    pub all_tags: bool,
    pub month: bool,
    pub from: String,
    pub through: String,
    pub min_kb: String,
    pub max_kb: String,
    pub sort: i32,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    // Older indexes substituted a display label for a missing name.
    #[serde(default)]
    pub original_name: bool,
    pub bytes: usize,
}

#[derive(Default)]
pub struct Tag {
    pub id: i64,
    pub parent: i64,
    pub name: String,
    pub label: String,
    pub color: usize,
    pub count: i64,
}

#[derive(Default)]
pub struct Catalog {
    pub tags: Vec<Tag>,
    pub groups: Vec<(i64, String)>,
    pub searches: Vec<(i64, String, Criteria)>,
    pub pins: Vec<(String, String)>,
}

fn check(value: &str) -> Result<&str> {
    let name = value.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    Ok(name)
}

impl Store {
    pub fn catalog(&self) -> Result<Catalog> {
        let db = &self.0;
        let tags = db
            .prepare(
                "SELECT t.id,t.parent,t.name,t.color,
                    (SELECT count(*) FROM tagged WHERE tag=t.id),g.name
             FROM tags t LEFT JOIN groups_local g ON t.parent=g.id ORDER BY t.position,t.id",
            )?
            .query_map([], |r| {
                let name: String = r.get(2)?;
                let label = match r.get::<_, Option<String>>(5)? {
                    Some(group) => format!("{group} · {name}"),
                    None => name.clone(),
                };
                Ok(Tag {
                    id: r.get(0)?,
                    parent: r.get(1)?,
                    name,
                    label,
                    color: r.get::<_, u32>(3)? as usize,
                    count: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let groups = db
            .prepare("SELECT id,name FROM groups_local ORDER BY id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let pins = db
            .prepare("SELECT account,name FROM pins ORDER BY position")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut searches = Vec::new();
        let mut stmt = db.prepare("SELECT id,name,criteria FROM searches ORDER BY id")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let criteria =
                serde_json::from_str(&r.get::<_, String>(2)?).map_err(|_| Error::Storage)?;
            searches.push((r.get(0)?, r.get(1)?, criteria));
        }
        Ok(Catalog {
            tags,
            groups,
            searches,
            pins,
        })
    }

    pub fn group(&self, id: Option<i64>, name: &str) -> Result<i64> {
        let name = check(name)?;
        Ok(self.0.query_row("INSERT INTO groups_local(id,name) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET name=excluded.name RETURNING id",params![id,name],|r|r.get(0))?)
    }
    pub fn group_conflict(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row(
                "SELECT grouped.name FROM tags grouped JOIN tags root
             ON root.parent=0 AND root.name=grouped.name
             WHERE grouped.parent=?1 ORDER BY grouped.position,grouped.id LIMIT 1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn remove_group(&mut self, id: i64) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute("UPDATE tags SET parent=0 WHERE parent=?1", [id])
            .map_err(|_| Error::Conflict)?;
        tx.execute("DELETE FROM groups_local WHERE id=?1", [id])?;
        tx.commit()?;
        Ok(())
    }
    pub fn tag(&self, id: Option<i64>, name: &str, parent: i64, color: i32) -> Result<i64> {
        let name = check(name)?;
        if parent != 0
            && !self.0.query_row(
                "SELECT EXISTS(SELECT 1 FROM groups_local WHERE id=?1)",
                [parent],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(Error::Invalid);
        }
        self.0.query_row("INSERT INTO tags(id,name,parent,color,position) VALUES(?1,?2,?3,?4,coalesce((SELECT max(position)+1 FROM tags),1))
            ON CONFLICT(id) DO UPDATE SET name=excluded.name,color=excluded.color,parent=excluded.parent RETURNING id",params![id,name,parent,color],|r|r.get(0)).map_err(|_|Error::Conflict)
    }
    pub fn apply_tag(&mut self, keys: &[i64], tag: i64, add: bool) -> Result<()> {
        let tx = self.0.transaction()?;
        let sql = if add {
            "INSERT OR IGNORE INTO tagged VALUES(?1,?2)"
        } else {
            "DELETE FROM tagged WHERE message=?1 AND tag=?2"
        };
        {
            let mut statement = tx.prepare(sql)?;
            for key in keys {
                statement.execute(params![key, tag])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn priority(&mut self, keys: &[i64], value: i32) -> Result<()> {
        let tx = self.0.transaction()?;
        for key in keys {
            if value == 0 {
                tx.execute("DELETE FROM priorities WHERE message=?1", [key])?;
            } else {
                tx.execute(
                    "INSERT OR REPLACE INTO priorities VALUES(?1,?2)",
                    params![key, value],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn save_search(&self, id: Option<i64>, name: &str, criteria: &Criteria) -> Result<i64> {
        let name = check(name)?;
        let data = serde_json::to_string(criteria).map_err(|_| Error::Invalid)?;
        Ok(self.0.query_row("INSERT INTO searches(id,name,criteria) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET name=excluded.name,criteria=excluded.criteria RETURNING id",params![id,name,data],|r|r.get(0))?)
    }
    pub fn delete_search(&mut self, id: i64) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute("DELETE FROM sorts WHERE view=?1", [format!("search:{id}")])?;
        tx.execute("DELETE FROM searches WHERE id=?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn pin(&self, account: &str, folder: &str, pin: bool) -> Result<()> {
        let sql = if pin {
            "INSERT OR IGNORE INTO pins VALUES(?1,?2,coalesce((SELECT max(position)+1 FROM pins),1))"
        } else {
            "DELETE FROM pins WHERE account=?1 AND name=?2"
        };
        self.0.execute(sql, params![account, folder])?;
        Ok(())
    }
    pub fn reorder(&mut self, tag: Option<i64>, pin: Option<(&str, &str)>) -> Result<()> {
        if let Some(id) = tag {
            self.0.execute(
                "UPDATE tags SET position=(SELECT min(position)-1 FROM tags) WHERE id=?1",
                [id],
            )?;
        } else if let Some((account, folder)) = pin {
            self.0.execute("UPDATE pins SET position=(SELECT min(position)-1 FROM pins) WHERE account=?1 AND name=?2",params![account,folder])?;
        }
        Ok(())
    }
    pub fn view_sort(&self, view: &str) -> Result<i32> {
        Ok(self.saved_sort(view)?.unwrap_or_default())
    }

    pub fn saved_sort(&self, view: &str) -> Result<Option<i32>> {
        Ok(self
            .0
            .query_row("SELECT mode FROM sorts WHERE view=?1", [view], |r| r.get(0))
            .optional()?)
    }

    pub fn reindex(&self, account: Option<&str>) -> Result<()> {
        let mut statement = self.0.prepare(
            "SELECT m.key,coalesce(m.body,p.mime),p.body_only
            FROM messages m LEFT JOIN search_content s ON s.message=m.key
            LEFT JOIN partial_cache p ON p.message=m.key
            WHERE (m.body IS NOT NULL OR p.body_only=1)
            AND ((?1 IS NULL AND s.body IS NULL) OR m.account=?1)",
        )?;
        let mut rows = statement.query([account])?;
        while let Some(r) = rows.next()? {
            let raw = r.get::<_, Vec<u8>>(1)?;
            if let Some(mail) = mail_parser::MessageParser::default().parse(&raw) {
                let key: i64 = r.get(0)?;
                if r.get::<_, Option<bool>>(2)?.is_some() {
                    let body = mail.body_text(0).unwrap_or_default().to_lowercase();
                    self.0.execute(
                        "UPDATE search_content SET body=?2 WHERE message=?1",
                        params![key, body],
                    )?;
                } else {
                    index_mail(&self.0, key, &mail, Some(raw.len() as u64), true)?;
                }
            }
        }
        Ok(())
    }
}

/// A missing disposition is common on unnamed documents and attached messages.
pub fn is_indexed_file(named: bool, disposition: Option<&str>, media_type: &str) -> bool {
    named
        || match disposition {
            Some(kind) => kind.eq_ignore_ascii_case("attachment"),
            None => {
                media_type.eq_ignore_ascii_case("application")
                    || media_type.eq_ignore_ascii_case("message")
            }
        }
}

/// BODYSTRUCTURE and the downloaded message must use the same attachment order.
/// In particular, mail-parser also counts unnamed inline images as attachments.
pub fn indexed_attachments<'a>(
    mail: &'a mail_parser::Message<'_>,
) -> impl Iterator<Item = &'a mail_parser::MessagePart<'a>> {
    use mail_parser::MimeHeaders;
    mail.attachments().filter(|part| {
        is_indexed_file(
            part.attachment_name().is_some(),
            part.content_disposition().map(|d| d.ctype()),
            part.content_type().map_or("", |ty| ty.ctype()),
        )
    })
}

pub fn index_mail(
    db: &Connection,
    key: i64,
    mail: &mail_parser::Message<'_>,
    bytes: Option<u64>,
    complete: bool,
) -> Result<()> {
    use mail_parser::MimeHeaders;
    let to = crate::mail::addresses(mail.to());
    let cc = crate::mail::addresses(mail.cc());
    let body = complete.then(|| mail.body_text(0).unwrap_or_default().to_lowercase());
    let files = indexed_attachments(mail)
        .map(|p| FileInfo {
            name: p.attachment_name().unwrap_or_default().to_owned(),
            original_name: true,
            bytes: p.contents().len(),
        })
        .collect::<Vec<_>>();
    let json = serde_json::to_string(&files).map_err(|_| Error::Invalid)?;
    db.execute("INSERT INTO search_content(message,recipients,cc,body,files,bytes) VALUES(?1,?2,?3,?4,?5,?6)
        ON CONFLICT(message) DO UPDATE SET recipients=excluded.recipients,cc=excluded.cc,body=coalesce(excluded.body,body),
        files=CASE WHEN excluded.body IS NULL THEN files ELSE excluded.files END,bytes=coalesce(excluded.bytes,bytes)",params![key,to,cc,body,json,bytes.map(|n|n as i64)])?;
    Ok(())
}

pub fn valid_dates(from: &str, through: &str) -> bool {
    let valid_day = |s: &str| {
        s.is_empty() || s.len() == 10 && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
    };
    valid_day(from) && valid_day(through) && (through.is_empty() || from <= through)
}

/// The local days a filter names, as UTC seconds. A record's stamp compares with them directly,
/// which keeps a refresh from formatting the day of every message.
#[derive(Default)]
pub struct Days {
    /// The month's first day, and the day after its last.
    pub month: Option<(i64, i64)>,
    /// The first listed day.
    pub from: Option<i64>,
    /// The day after the last listed day.
    pub through: Option<i64>,
}

impl Days {
    /// The days `criteria` lists within the month `month` (`YYYY-MM`); a date that does not
    /// parse limits nothing.
    pub fn new(criteria: &Criteria, month: &str) -> Self {
        use chrono::{Datelike, Local, TimeZone};
        let date = |text: &str| chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok();
        // The first instant of a local day. Where daylight saving skips midnight, it is the jump.
        let start = |day: chrono::NaiveDate| -> Option<i64> {
            let midnight = day.and_hms_opt(0, 0, 0)?;
            (0..=2)
                .find_map(|hours| {
                    let local = midnight.checked_add_signed(chrono::Duration::hours(hours))?;
                    Local.from_local_datetime(&local).earliest()
                })
                .map(|local| local.timestamp())
        };
        let whole_month = || -> Option<(i64, i64)> {
            let first = date(&format!("{}-01", month.get(..7)?))?;
            let (year, nth) = (first.year(), first.month());
            let after =
                chrono::NaiveDate::from_ymd_opt(year + i32::from(nth == 12), nth % 12 + 1, 1)?;
            Some((start(first)?, start(after)?))
        };
        Self {
            month: criteria.month.then(whole_month).flatten(),
            from: date(&criteria.from).and_then(start),
            through: date(&criteria.through)
                .and_then(|day| day.succ_opt())
                .and_then(start),
        }
    }
}

pub fn unique_folder<'a>(
    folders: &'a [(String, String)],
    account: &str,
    label: &str,
) -> Option<&'a str> {
    let mut matches = folders
        .iter()
        .filter(|(owner, name)| owner == account && crate::sync::decode_folder(name) == label);
    let (_, name) = matches.next()?;
    matches.next().is_none().then_some(name)
}

impl Criteria {
    pub fn valid(
        &self,
        catalog: &Catalog,
        accounts: &[crate::account::Account],
        folders: &[(String, String)],
    ) -> bool {
        self.tags
            .iter()
            .all(|id| catalog.tags.iter().any(|t| t.id == *id))
            && self
                .group
                .is_none_or(|id| catalog.groups.iter().any(|g| g.0 == id))
            && self
                .accounts
                .iter()
                .all(|id| accounts.iter().any(|a| a.id == *id))
            && self.folder_valid(folders)
    }

    pub fn resolve_folder(&mut self, folders: &[(String, String)]) {
        let Some(FolderScope::Label(label)) = &self.folder else {
            return;
        };
        if label == "INBOX" {
            self.folder = Some("INBOX".into());
        } else if let [owner] = self.accounts.as_slice()
            && let Some(name) = unique_folder(folders, owner, label)
        {
            self.folder = Some(name.into());
        }
    }

    fn folder_valid(&self, folders: &[(String, String)]) -> bool {
        match &self.folder {
            None => true,
            Some(FolderScope::Label(_)) => false,
            Some(FolderScope::Key(name)) => {
                name == "INBOX"
                    || self.accounts.len() == 1
                        && folders
                            .iter()
                            .any(|(a, n)| a == &self.accounts[0] && n == name)
            }
        }
    }

    pub fn remove_invalid(
        &mut self,
        catalog: &Catalog,
        accounts: &[crate::account::Account],
        folders: &[(String, String)],
    ) {
        self.tags
            .retain(|id| catalog.tags.iter().any(|t| t.id == *id));
        self.group = self
            .group
            .filter(|id| catalog.groups.iter().any(|g| g.0 == *id));
        self.accounts
            .retain(|id| accounts.iter().any(|a| a.id == *id));
        if !self.folder_valid(folders) {
            self.folder = None;
        }
    }
    pub fn validate_input(&self) -> bool {
        let number = |s: &str| s.is_empty() || s.parse::<u64>().is_ok();
        valid_dates(&self.from, &self.through)
            && number(&self.min_kb)
            && number(&self.max_kb)
            && self.min_kb.parse::<u64>().unwrap_or_default()
                <= self.max_kb.parse::<u64>().unwrap_or(u64::MAX)
    }
    pub fn matching(&self, r: &Record, days: &Days, group: &HashSet<i64>) -> bool {
        let flag = |mode: i32, v: bool| mode == 0 || (mode == 1) == v;
        let contains = |s: &str, q: &str| {
            if q.is_empty() {
                return true;
            }
            if s.is_empty() {
                return false;
            }
            if q.chars()
                .all(|c| matches!(c,'\u{3400}'..='\u{9fff}'|'0'..='9'))
            {
                return s.contains(q);
            }
            if s.is_ascii() && q.is_ascii() {
                return s
                    .as_bytes()
                    .windows(q.len())
                    .any(|part| part.eq_ignore_ascii_case(q.as_bytes()));
            }
            s.to_lowercase().contains(&q.to_lowercase())
        };
        let contact = |s: &str| {
            s.split(',')
                .any(|a| a.trim().eq_ignore_ascii_case(self.contact.trim()))
        };
        if (!self.include_deleted && (r.trash || r.junk))
            || (!self.accounts.is_empty() && !self.accounts.contains(&r.account))
            || self
                .folder
                .as_ref()
                .is_some_and(|scope| !matches!(scope, FolderScope::Key(name) if *name == r.folder))
            || !flag(self.read, !r.unread)
            || !flag(self.star, r.starred)
            || !flag(self.attachment, r.attachment)
            || !flag(self.reminder, r.reminder.is_some())
            || (!self.priorities.is_empty() && !self.priorities.contains(&r.priority))
            || days
                .month
                .is_some_and(|(first, after)| r.stamp < first || r.stamp >= after)
            || days.from.is_some_and(|first| r.stamp < first)
            || days.through.is_some_and(|after| r.stamp >= after)
            || (!self.min_kb.is_empty()
                && r.bytes.is_none_or(|n| {
                    n < self
                        .min_kb
                        .parse::<u64>()
                        .unwrap_or_default()
                        .saturating_mul(1024)
                }))
            || (!self.max_kb.is_empty()
                && r.bytes.is_none_or(|n| {
                    n > self
                        .max_kb
                        .parse::<u64>()
                        .unwrap_or_default()
                        .saturating_mul(1024)
                }))
            || (!self.contact.is_empty()
                && !contact(&r.address)
                && !contact(&r.to)
                && !contact(&r.cc))
            || (self.group.is_some() && !r.tags.iter().any(|t| group.contains(t)))
            || (!self.tags.is_empty()
                && if self.all_tags {
                    !self.tags.iter().all(|t| r.tags.contains(t))
                } else {
                    !self.tags.iter().any(|t| r.tags.contains(t))
                })
        {
            return false;
        }
        let filename = |q: &str| r.files.iter().any(|f| contains(&f.name, q));
        let sender = |q: &str| contains(&r.name, q) || contains(&r.address, q);
        let keyword = self.keyword.trim();
        (keyword.is_empty()
            || sender(keyword)
            || contains(&r.to, keyword)
            || contains(&r.cc, keyword)
            || contains(&r.subject, keyword)
            || contains(&r.preview, keyword)
            || filename(keyword)
            || r.body_hit)
            && sender(&self.sender)
            && contains(&r.to, &self.to)
            && contains(&r.cc, &self.cc)
            && contains(&r.subject, &self.subject)
            && (self.body.is_empty() || r.body_field_hit)
            && (self.filename.is_empty() || filename(&self.filename))
    }
}

#[derive(Default)]
pub struct BodyHits {
    pub keyword: std::collections::HashMap<i64, String>,
    pub field: HashSet<i64>,
}
impl Store {
    pub fn body_hits(&self, keyword: &str, field: &str) -> Result<BodyHits> {
        let mut hits = BodyHits::default();
        let mut stmt=self.0.prepare("SELECT message,substr(body,max(1,instr(body,?1)-14),65),instr(body,?1),instr(body,?2)
            FROM search_content WHERE body IS NOT NULL AND ((?1!='' AND instr(body,?1)>0) OR (?2!='' AND instr(body,?2)>0))")?;
        let mut rows = stmt.query(params![
            keyword.trim().to_lowercase(),
            field.trim().to_lowercase()
        ])?;
        while let Some(row) = rows.next()? {
            let key = row.get(0)?;
            if !keyword.is_empty() && row.get::<_, i64>(2)? > 0 {
                hits.keyword.insert(key, row.get(1)?);
            }
            if !field.is_empty() && row.get::<_, i64>(3)? > 0 {
                hits.field.insert(key);
            }
        }
        Ok(hits)
    }
}
#[cfg(test)]
mod tests;
