use crate::{
    account::{Account, Session},
    outbox::{Error, Result, Store, now},
    sync::decode_folder,
};
use rusqlite::{OptionalExtension, params};
use std::collections::HashSet;

#[derive(Clone)]
pub enum Change {
    Read(bool),
    Star(bool),
    Move(String),
    Trash,
    Delete(Location),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Location {
    pub account: String,
    pub folder: String,
    pub validity: u32,
    pub uid: u32,
}

pub struct TrashBatch {
    pub deadline_ms: i64,
    pub missing_mapping: bool,
    operations: std::collections::HashMap<i64, i64>,
}

impl TrashBatch {
    pub fn contains(&self, key: i64) -> bool {
        self.operations.contains_key(&key)
    }

    pub fn len(&self) -> usize {
        self.operations.len()
    }

    /// The messages the batch trashed.
    pub fn keys(&self) -> impl Iterator<Item = i64> + '_ {
        self.operations.keys().copied()
    }

    pub fn due(&self) -> i64 {
        // The durable queue stores seconds. Never let a worker start inside the undo window.
        (self.deadline_ms + 999) / 1000
    }
}

struct Job {
    id: i64,
    key: i64,
    folder: String,
    validity: u32,
    uid: u32,
    kind: String,
    target: String,
    phase: String,
    destination: Option<(u32, u32)>,
}

impl Job {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            key: row.get(1)?,
            folder: row.get(2)?,
            validity: row.get(3)?,
            uid: row.get(4)?,
            kind: row.get(5)?,
            target: row.get(6)?,
            phase: row.get(7)?,
            destination: row.get::<_, Option<u32>>(8)?.zip(row.get(9)?),
        })
    }
}

#[derive(Clone, Copy, Default)]
struct Capabilities {
    movement: bool,
    precise: bool,
}

fn capabilities(session: &mut Session) -> Result<Capabilities> {
    let caps = session.capabilities().map_err(|_| Error::Network)?;
    let rev2 = caps.has_str("IMAP4REV2");
    Ok(Capabilities {
        movement: rev2 || caps.has_str("MOVE"),
        precise: rev2 || caps.has_str("UIDPLUS"),
    })
}

pub(crate) struct SelectedFolder {
    pub validity: u32,
    pub exists: u32,
    read_only: bool,
    permanent: Option<Vec<String>>,
}

impl SelectedFolder {
    fn allows(&self, kind: &str) -> bool {
        if self.read_only {
            return false;
        }
        let flag = match kind {
            "read" => "\\Seen",
            "star" => "\\Flagged",
            "delete" => "\\Deleted",
            _ => return true,
        };
        // RFC 3501 §6.3.1: omission permits all flags, an empty list permits none.
        self.permanent
            .as_ref()
            .is_none_or(|flags| flags.iter().any(|item| item.eq_ignore_ascii_case(flag)))
    }
}

pub(crate) fn select_folder(session: &mut Session, folder: &str) -> Result<SelectedFolder> {
    use imap_proto::{MailboxDatum, Response, ResponseCode};
    if folder.contains(['\0', '\r', '\n']) {
        return Err(Error::Invalid);
    }
    let folder = folder.replace('\\', "\\\\").replace('"', "\\\"");
    let (bytes, _) = session
        .run(format!("SELECT \"{folder}\""))
        .map_err(|_| Error::Network)?;
    let mut rest = bytes.as_slice();
    let mut validity = None;
    let mut exists = None;
    let mut read_only = false;
    let mut permanent = None;
    while !rest.is_empty() {
        let (tail, response) =
            imap_proto::parser::parse_response(rest).map_err(|_| Error::Rejected)?;
        rest = tail;
        let code = match response {
            Response::Done { code, .. } | Response::Data { code, .. } => code,
            Response::MailboxData(MailboxDatum::Exists(count)) => {
                exists = Some(count);
                continue;
            }
            _ => continue,
        };
        match code {
            Some(ResponseCode::UidValidity(generation)) => validity = Some(generation),
            Some(ResponseCode::ReadOnly) => read_only = true,
            Some(ResponseCode::PermanentFlags(flags)) => {
                permanent = Some(flags.into_iter().map(|flag| flag.to_string()).collect());
            }
            _ => {}
        }
    }
    Ok(SelectedFolder {
        validity: validity.filter(|id| *id != 0).ok_or(Error::Rejected)?,
        exists: exists.ok_or(Error::Rejected)?,
        read_only,
        permanent,
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ReplaySummary {
    pub touched: Vec<i64>,
    pub reload: bool,
}

fn ensure_selected(
    session: &mut Session,
    job: &Job,
    selected: &mut Option<(String, SelectedFolder)>,
) -> Result<()> {
    if !selected
        .as_ref()
        .is_some_and(|(name, _)| name == &job.folder)
    {
        // SELECT can switch mailboxes even if its response lacks required metadata.
        *selected = None;
        let info = select_folder(session, &job.folder)?;
        *selected = Some((job.folder.clone(), info));
    }
    let info = &selected.as_ref().expect("folder just selected").1;
    if info.validity != job.validity {
        return Err(Error::Conflict);
    }
    if !info.allows(&job.kind) {
        return Err(Error::Rejected);
    }
    Ok(())
}

fn select_source(session: &mut Session, job: &Job) -> Result<()> {
    let selected = select_folder(session, &job.folder)?;
    if selected.validity != job.validity {
        return Err(Error::Conflict);
    }
    if !selected.allows(&job.kind) {
        return Err(Error::Rejected);
    }
    Ok(())
}

fn destination(response: &[u8], source: u32) -> Option<(u32, u32)> {
    let text = String::from_utf8_lossy(response).to_ascii_uppercase();
    let (_, mapping) = text.split_once("[COPYUID ")?;
    let mut fields = mapping.split_once(']')?.0.split_ascii_whitespace();
    let validity = fields.next()?.parse().ok()?;
    if fields.next()?.parse::<u32>().ok()? != source {
        return None;
    }
    let uid = fields.next()?.parse().ok()?;
    if fields.next().is_some() || uid == 0 || validity == 0 {
        return None;
    }
    Some((validity, uid))
}

fn transfer(kind: &str, caps: Capabilities) -> Option<&'static str> {
    match kind {
        "copy" => Some("COPY"),
        "move" if caps.movement => Some("MOVE"),
        "move" if caps.precise => Some("COPY"),
        _ => None,
    }
}

impl Store {
    pub fn classify(
        &self,
        account: &str,
        name: &str,
        attributes: &[imap_proto::NameAttribute<'_>],
    ) -> Result<()> {
        use imap_proto::NameAttribute::*;
        let hint = match decode_folder(name).to_lowercase().as_str() {
            "垃圾邮件" | "垃圾箱" | "spam" | "junk" | "junk e-mail" => Some("junk"),
            "已删除" | "已删除邮件" | "回收站" | "trash" | "deleted items" => {
                Some("trash")
            }
            "归档" | "存档" | "archive" | "archives" => Some("archive"),
            "已发送" | "sent" | "sent items" => Some("sent"),
            "草稿箱" | "drafts" => Some("drafts"),
            _ => None,
        };
        let role = attributes.iter().find_map(|a| match a {
            Junk => Some("junk"),
            Trash => Some("trash"),
            Archive => Some("archive"),
            Sent => Some("sent"),
            Drafts => Some("drafts"),
            _ => None,
        });
        if let Some(label) = role.or(hint) {
            if role.is_some() {
                self.0.execute(
                    "INSERT OR REPLACE INTO roles VALUES(?1,?2,?3)",
                    params![account, label, name],
                )?;
            } else {
                self.0.execute(
                    "INSERT OR IGNORE INTO roles VALUES(?1,?2,?3)",
                    params![account, label, name],
                )?;
            }
        }
        Ok(())
    }

    pub fn role(&self, account: &str, role: &str) -> Result<String> {
        self.0
            .query_row(
                "SELECT name FROM roles WHERE account=?1 AND role=?2",
                params![account, role],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::Rejected)
    }

    pub(crate) fn update_star_rights(
        &self,
        account: &str,
        folder: &str,
        selected: &SelectedFolder,
    ) -> Result<()> {
        let scope = params![account, folder, selected.validity];
        if selected.allows("star") {
            self.0.execute(
                "DELETE FROM rights WHERE account=?1 AND folder=?2 AND validity=?3 AND kind='star'",
                scope,
            )?;
        } else {
            self.0.execute(
                "INSERT OR IGNORE INTO rights VALUES(?1,?2,?3,'star')",
                scope,
            )?;
        }
        Ok(())
    }

    pub fn reconcile_generation(&self, account: &str, folder: &str, validity: u32) -> Result<()> {
        self.0.execute(
            "UPDATE actions SET phase='conflict' WHERE account=?1 AND folder=?2 AND validity!=?3 AND phase NOT IN ('preview','unmapped')",
            params![account, folder, validity],
        )?;
        Ok(())
    }

    pub fn prune(
        &mut self,
        account: &str,
        folder: &str,
        validity: u32,
        present: &HashSet<u32>,
    ) -> Result<()> {
        let tx = self.0.transaction()?;
        let known = tx
            .prepare("SELECT key,uid FROM messages WHERE account=?1 AND folder=?2 AND validity=?3")?
            .query_map(params![account, folder, validity], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, u32>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (key, uid) in known {
            if !present.contains(&uid) {
                tx.execute(
                    "UPDATE actions SET phase='conflict' WHERE message=?1 AND phase NOT IN ('copied','unmapped','preview')",
                    [key],
                )?;
                tx.execute("INSERT OR IGNORE INTO missing SELECT key FROM messages WHERE key=?1
                    AND (starred OR EXISTS(SELECT 1 FROM tagged WHERE message=?1) OR EXISTS(SELECT 1 FROM priorities WHERE message=?1)
                    OR EXISTS(SELECT 1 FROM reminders WHERE message=?1)) AND NOT EXISTS(SELECT 1 FROM actions WHERE message=?1 AND phase='copied')",[key])?;
                tx.execute("DELETE FROM messages WHERE key=?1 AND NOT EXISTS(SELECT 1 FROM missing WHERE message=?1) AND NOT EXISTS(SELECT 1 FROM actions WHERE message=?1 AND phase IN ('copied','unmapped','preview'))",[key])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn locate(&self, key: i64) -> Result<Location> {
        Ok(self.0.query_row(
            "SELECT account,folder,validity,uid FROM messages WHERE key=?1",
            [key],
            |r| {
                Ok(Location {
                    account: r.get(0)?,
                    folder: r.get(1)?,
                    validity: r.get(2)?,
                    uid: r.get(3)?,
                })
            },
        )?)
    }

    pub fn change(&mut self, key: i64, change: Change) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::change_in(&tx, key, change)?;
        tx.commit()?;
        Ok(())
    }

    fn change_in(tx: &rusqlite::Transaction<'_>, key: i64, change: Change) -> Result<()> {
        let (account, folder, validity, uid, subject): (String, String, u32, u32, String) = tx
            .query_row(
                "SELECT account,folder,validity,uid,subject FROM messages WHERE key=?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
        let (kind, target, delay) = match change {
            Change::Read(value) => ("read", value.to_string(), 0),
            Change::Star(value) => ("star", value.to_string(), 0),
            Change::Move(ref name) => ("move", name.clone(), 0),
            Change::Trash => (
                "move",
                tx.query_row(
                    "SELECT name FROM roles WHERE account=?1 AND role='trash'",
                    [&account],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or(Error::Rejected)?,
                8,
            ),
            Change::Delete(ref snapshot) => {
                if snapshot.account != account
                    || snapshot.folder != folder
                    || snapshot.validity != validity
                    || snapshot.uid != uid
                {
                    return Err(Error::Conflict);
                }
                if validity != 0
                    && !tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM capabilities WHERE account=?1 AND precise)",
                        [&account],
                        |r| r.get::<_, bool>(0),
                    )?
                {
                    return Err(Error::Rejected);
                }
                ("delete", String::new(), 0)
            }
        };
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM rights WHERE account=?1 AND folder=?2 AND validity=?3 AND kind IN ('all','noselect',?4))
            OR EXISTS(SELECT 1 FROM roles WHERE account=?1 AND name=?2 AND role='drafts')
            OR EXISTS(SELECT 1 FROM folder_ops WHERE account=?1 AND folder=?2 AND state!='failed')",params![account,folder,validity,kind],|r|r.get::<_,bool>(0))?{return Err(Error::Rejected);}
        if kind == "move" {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM selectable_folders WHERE account=?1 AND name=?2)",
                params![account, target],
                |r| r.get(0),
            )?;
            if !exists || target == folder {
                return Err(Error::Rejected);
            }
        }
        if matches!(kind,"move"|"delete") && tx.query_row("SELECT EXISTS(SELECT 1 FROM actions WHERE message=?1 AND kind IN ('move','delete','copy'))",
            [key],|r|r.get::<_,bool>(0))?{return Err(Error::Conflict);}
        match change {
            Change::Read(read) => {
                tx.execute(
                    "UPDATE messages SET unread=?1 WHERE key=?2",
                    params![!read, key],
                )?;
            }
            Change::Star(starred) => {
                tx.execute(
                    "UPDATE messages SET starred=?1 WHERE key=?2",
                    params![starred, key],
                )?;
            }
            _ => {}
        }
        if validity == 0 && delay == 0 {
            match kind {
                "delete" => {
                    tx.execute("DELETE FROM messages WHERE key=?1", [key])?;
                }
                "move" => {
                    tx.execute(
                        "UPDATE messages SET folder=?1 WHERE key=?2",
                        params![target, key],
                    )?;
                }
                _ => {}
            }
        } else {
            tx.execute("INSERT INTO actions(message,account,folder,validity,uid,subject,kind,target,phase,due)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'ready',?9)",params![key,account,folder,validity,uid,subject,kind,target,now()+delay])?;
        }
        Ok(())
    }

    /// Whether a held trash action ran out of time. A read comes first: the write lock is taken
    /// only when a move is due, so the interface thread never waits behind a sync that writes.
    pub fn local_trash(&mut self) -> Result<bool> {
        let stamp = now();
        let due: bool = self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM actions WHERE validity=0 AND kind='move' AND phase='ready'
                AND due<=?1 AND message IN (SELECT key FROM messages WHERE validity=0))",
            [stamp],
            |r| r.get(0),
        )?;
        if !due {
            return Ok(false);
        }
        let tx = self.0.transaction()?;
        let count=tx.execute("UPDATE messages SET folder=(SELECT target FROM actions WHERE message=messages.key AND kind='move')
            WHERE validity=0 AND key IN (SELECT message FROM actions WHERE validity=0 AND kind='move' AND phase='ready' AND due<=?1)",[stamp])?;
        tx.execute(
            "DELETE FROM actions WHERE validity=0 AND kind='move' AND phase='ready' AND due<=?1",
            [stamp],
        )?;
        tx.commit()?;
        Ok(count > 0)
    }

    pub fn trash_batch(&mut self, targets: &[(i64, Location)]) -> Result<TrashBatch> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut batch = TrashBatch {
            deadline_ms: 0,
            missing_mapping: false,
            operations: std::collections::HashMap::with_capacity(targets.len()),
        };
        for (key, location) in targets {
            match Self::change_in(&tx, *key, Change::Trash) {
                Ok(()) => {
                    batch.operations.insert(*key, tx.last_insert_rowid());
                }
                Err(Error::Rejected) => {
                    batch.missing_mapping |= !tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM roles WHERE account=?1 AND role='trash')",
                        [&location.account],
                        |row| row.get::<_, bool>(0),
                    )?;
                }
                Err(Error::Conflict) => {}
                Err(error) => return Err(error),
            }
        }
        if !batch.operations.is_empty() {
            batch.deadline_ms = crate::outbox::millis() + 8000;
            let mut defer = tx.prepare("UPDATE actions SET due=?1 WHERE id=?2")?;
            for id in batch.operations.values() {
                defer.execute(params![batch.due(), id])?;
            }
        }
        tx.commit()?;
        Ok(batch)
    }

    pub fn undo_trash(&mut self, batch: &TrashBatch) -> Result<usize> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if crate::outbox::millis() >= batch.deadline_ms {
            return Ok(0);
        }
        let mut removed = 0;
        {
            let mut cancel = tx.prepare(
                "DELETE FROM actions WHERE id=?1 AND message=?2 AND due=?3 AND kind='move' AND phase='ready'"
            )?;
            for (key, id) in &batch.operations {
                removed += cancel.execute(params![id, key, batch.due()])?;
            }
        }
        tx.commit()?;
        Ok(removed)
    }

    pub fn issues(&self) -> Result<Vec<(i64, String, String)>> {
        let mut q=self.0.prepare("SELECT id,subject,phase FROM actions WHERE phase IN ('conflict','copy_only','unsupported','copied','unmapped') ORDER BY id")?;
        Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn reapply(&mut self, id: i64, key: i64) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (kind, target): (String, String) = tx
            .query_row(
                "SELECT a.kind,a.target FROM actions a
                 JOIN messages m ON m.account=a.account
                 JOIN selectable_folders f ON f.account=m.account AND f.name=m.folder AND f.validity=m.validity
                 WHERE a.id=?1 AND a.phase='conflict' AND m.key=?2
                   AND NOT EXISTS(SELECT 1 FROM missing WHERE message=m.key)
                   AND NOT EXISTS(SELECT 1 FROM actions WHERE message=m.key AND phase='unmapped')",
                params![id, key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(Error::Conflict)?;
        let change = match kind.as_str() {
            "read" => Change::Read(target == "true"),
            "star" => Change::Star(target == "true"),
            _ => return Err(Error::Conflict),
        };
        Self::change_in(&tx, key, change)?;
        tx.execute("DELETE FROM actions WHERE id=?1 AND phase='conflict'", [id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn resolve(&self, id: i64, copy: bool) -> Result<()> {
        if !copy {
            self.0.execute("INSERT OR IGNORE INTO missing SELECT message FROM actions WHERE id=?1 AND phase='unmapped'",[id])?;
            self.0
                .execute("DELETE FROM actions WHERE id=?1 AND phase='unmapped'", [id])?;
        }
        if copy {
            self.0.execute(
                "UPDATE actions SET kind='copy',phase='ready' WHERE phase='copy_only' AND id=?1",
                [id],
            )?;
        } else {
            self.0.execute("DELETE FROM actions WHERE phase IN ('conflict','copy_only','unsupported') AND id=?1",[id])?;
        }
        Ok(())
    }

    pub(crate) fn action_accounts(&self, keys: &[i64]) -> Result<Vec<(String, bool)>> {
        let mut seen = std::collections::HashSet::new();
        let mut accounts = Vec::new();
        let mut owner = self
            .0
            .prepare_cached("SELECT account FROM messages WHERE key=?1")?;
        let mut pending = self.0.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM actions
              WHERE account=?1 AND phase IN ('ready','copied')
                AND kind NOT IN ('read','star') AND due<=?2)",
        )?;
        let stamp = now();
        for key in keys {
            let Some(account) = owner
                .query_row([key], |row| row.get::<_, String>(0))
                .optional()?
            else {
                continue;
            };
            if seen.insert(account.clone()) {
                let needs_sync: bool =
                    pending.query_row(params![account, stamp], |row| row.get(0))?;
                accounts.push((account, needs_sync));
            }
        }
        Ok(accounts)
    }

    fn flag_job_list(&self, account: &str) -> Result<Vec<Job>> {
        let mut q = self.0.prepare(
            "SELECT id,message,folder,validity,uid,kind,target,phase,dest_validity,dest_uid FROM actions a
             WHERE account=?1 AND kind IN ('read','star') AND phase='ready' AND due<=?2
               AND NOT EXISTS(SELECT 1 FROM actions p
                   WHERE p.message=a.message AND p.id<a.id
                     AND p.phase IN ('ready','copied')
                     AND p.kind NOT IN ('read','star'))
               AND NOT EXISTS(SELECT 1 FROM rights r
                   WHERE r.account=a.account AND r.kind='noselect' AND r.folder=a.folder)
             ORDER BY id",
        )?;
        Ok(q.query_map(params![account, now()], Job::from_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn job_list(&self, account: &str) -> Result<Vec<Job>> {
        let mut q = self.0.prepare(
            "SELECT id,message,folder,validity,uid,kind,target,phase,dest_validity,dest_uid FROM actions a
             WHERE account=?1 AND phase IN ('ready','copied') AND due<=?2
               AND NOT EXISTS(SELECT 1 FROM rights r WHERE r.account=a.account AND r.kind='noselect'
                   AND (r.folder=a.folder OR (a.kind IN ('move','copy') AND r.folder=a.target)))
             ORDER BY id",
        )?;
        Ok(q.query_map(params![account, now()], Job::from_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn delete_folder_contents(
        &mut self,
        task: &crate::folders::FolderTask,
        session: &mut Session,
    ) -> Result<()> {
        let caps = capabilities(session)?;
        if !caps.precise {
            return Err(Error::Rejected);
        }
        let jobs = self
            .0
            .prepare(
                "SELECT id,message,folder,validity,uid,kind,target,phase,dest_validity,dest_uid
             FROM actions WHERE account=?1 AND folder=?2 AND validity=?3
             AND kind='delete' AND phase='preview'
             AND EXISTS(SELECT 1 FROM folder_ops WHERE account=?1 AND rowid=?4
                AND operation='delete_empty' AND state='running')
             ORDER BY id",
            )?
            .query_map(
                params![task.account, task.folder, task.validity, task.id],
                Job::from_row,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if jobs.len() as i64 != task.count || self.special(&task.account, &task.folder)? {
            return Err(Error::Conflict);
        }
        let mut selected = None;
        for mut job in jobs {
            self.apply(session, &mut job, caps, &mut selected)?;
        }
        Ok(())
    }

    pub(crate) fn replay_flags(
        &mut self,
        account: &Account,
        password: &str,
    ) -> Result<ReplaySummary> {
        self.replay_jobs(account, password, true)
    }

    pub fn replay(&mut self, account: &Account, password: &str) -> Result<()> {
        self.replay_jobs(account, password, false).map(|_| ())
    }

    fn replay_jobs(
        &mut self,
        account: &Account,
        password: &str,
        flags_only: bool,
    ) -> Result<ReplaySummary> {
        let mut summary = ReplaySummary::default();
        let jobs = if flags_only {
            self.flag_job_list(&account.id)?
        } else {
            self.job_list(&account.id)?
        };
        if jobs.is_empty() {
            return Ok(summary);
        }
        if account.pop {
            if !flags_only {
                self.local_trash()?;
            }
            return Ok(summary);
        }
        let mut session = account.incoming.imap(&account.id, password)?;
        let caps = if jobs
            .iter()
            .any(|job| !matches!(job.kind.as_str(), "read" | "star"))
        {
            capabilities(&mut session)?
        } else {
            Capabilities::default()
        };
        let mut selected = None;
        for mut job in jobs {
            let current:bool=self.0.query_row("SELECT EXISTS(SELECT 1 FROM messages m JOIN actions a ON a.message=m.key
                WHERE a.id=?1 AND m.account=?2 AND m.folder=?3 AND m.validity=?4 AND m.uid=?5 AND a.phase=?6)",
                params![job.id,account.id,job.folder,job.validity,job.uid,job.phase],|r|r.get(0))?;
            if !current && !(job.key == 0 && job.kind == "delete") {
                continue;
            }
            let is_flag = matches!(job.kind.as_str(), "read" | "star");
            let result = self.apply(&mut session, &mut job, caps, &mut selected);
            if !is_flag {
                selected = None;
            }
            match result {
                Ok(()) => {
                    if is_flag && job.key != 0 {
                        summary.touched.push(job.key);
                    } else {
                        summary.reload = true;
                    }
                }
                Err(e) => {
                    if matches!(e, Error::Rejected) {
                        self.0.execute(
                            "INSERT OR IGNORE INTO rights VALUES(?1,?2,?3,?4)",
                            params![account.id, job.folder, job.validity, job.kind],
                        )?;
                    }
                    if matches!(e, Error::Conflict | Error::Rejected) {
                        self.phase(&job, "conflict")?;
                        summary.reload = true;
                    } else {
                        return Err(e);
                    }
                }
            }
        }
        Ok(summary)
    }

    fn phase(&self, job: &Job, phase: &str) -> Result<()> {
        self.0.execute(
            "UPDATE actions SET phase=?1 WHERE id=?2",
            params![phase, job.id],
        )?;
        Ok(())
    }

    fn apply(
        &mut self,
        session: &mut Session,
        job: &mut Job,
        caps: Capabilities,
        selected: &mut Option<(String, SelectedFolder)>,
    ) -> Result<()> {
        ensure_selected(session, job, selected)?;
        let uid = job.uid.to_string();
        if matches!(job.kind.as_str(), "read" | "star") {
            let flag = if job.kind == "read" {
                "\\Seen"
            } else {
                "\\Flagged"
            };
            let sign = if job.target == "true" { '+' } else { '-' };
            let responses = session
                .uid_store(&uid, format!("{sign}FLAGS ({flag})"))
                .map_err(|_| Error::Network)?;
            let expected = if job.kind == "read" {
                imap::types::Flag::Seen
            } else {
                imap::types::Flag::Flagged
            };
            // UID STORE omits FETCH when the UID no longer exists, matching the conflict check.
            if !responses.iter().any(|f| {
                f.uid == Some(job.uid) && f.flags().contains(&expected) == (job.target == "true")
            }) {
                return Err(Error::Conflict);
            }
            return self.complete(job, None);
        }
        let exists = |session: &mut Session| {
            session
                .uid_search(format!("UID {uid}"))
                .map(|s| s.contains(&job.uid))
                .map_err(|_| Error::Network)
        };
        if !exists(session)? {
            if job.phase == "copied" || job.kind == "delete" {
                return self.complete(job, job.destination);
            }
            return Err(Error::Conflict);
        }
        if job.kind != "delete" && job.phase != "copied" {
            let Some(verb) = transfer(&job.kind, caps) else {
                return self.phase(job, "copy_only");
            };
            if job.target.contains(['\0', '\n', '\r']) {
                return Err(Error::Rejected);
            }
            let destination_name = job.target.replace('\\', "\\\\").replace('"', "\\\"");
            // Mark an ambiguous network boundary before sending COPY or MOVE.
            if self.0.execute(
                "UPDATE actions SET phase='transferring' WHERE id=?1 AND phase='ready'",
                [job.id],
            )? != 1
            {
                return Err(Error::Conflict);
            }
            let (response, _) = session
                .run(format!("UID {verb} {uid} \"{destination_name}\""))
                .map_err(|_| Error::Conflict)?;
            let mapping = destination(&response, job.uid);
            if job.kind == "copy" {
                return self.complete(job, None);
            }
            if verb == "MOVE" {
                if exists(session).map_err(|_| Error::Conflict)? {
                    return Err(Error::Conflict);
                }
                if mapping.is_none() {
                    return self.phase(job, "unmapped");
                }
                return self.complete(job, mapping);
            }
            let Some((generation, target_uid)) = mapping else {
                return Err(Error::Conflict);
            };
            self.0.execute(
                "UPDATE actions SET phase='copied',dest_validity=?1,dest_uid=?2 WHERE id=?3",
                params![generation, target_uid, job.id],
            )?;
            job.destination = mapping;
        }
        if job.phase == "copied" {
            let Some((validity, uid)) = job.destination else {
                return Err(Error::Conflict);
            };
            let target = session.examine(&job.target).map_err(|_| Error::Network)?;
            if target.uid_validity != Some(validity)
                || !session
                    .uid_search(format!("UID {uid}"))
                    .map_err(|_| Error::Network)?
                    .contains(&uid)
            {
                return Err(Error::Conflict);
            }
            *selected = None;
            select_source(session, job)?;
        }
        if !caps.precise {
            return self.phase(job, "unsupported");
        }
        let flags = session
            .uid_store(&uid, "+FLAGS (\\Deleted)")
            .map_err(|_| Error::Network)?;
        if !flags
            .iter()
            .any(|f| f.uid == Some(job.uid) && f.flags().contains(&imap::types::Flag::Deleted))
        {
            return Err(Error::Conflict);
        }
        session.uid_expunge(&uid).map_err(|_| Error::Network)?;
        if exists(session)? {
            return Err(Error::Network);
        }
        self.complete(job, job.destination)
    }

    fn complete(&mut self, job: &Job, mapping: Option<(u32, u32)>) -> Result<()> {
        let tx = self.0.transaction()?;
        if job.kind == "move"
            && let Some((validity, uid)) = mapping
        {
            if tx.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE account=(SELECT account FROM messages WHERE key=?1) AND folder=?2 AND validity=?3 AND uid=?4 AND key!=?1)",
                params![job.key,job.target,validity,uid],|r|r.get::<_,bool>(0))?{
                tx.execute("UPDATE actions SET phase='unmapped' WHERE id=?1",[job.id])?;
                tx.commit()?;
                return Ok(());
            }
            tx.execute("UPDATE messages SET folder=?1,validity=?2,uid=?3 WHERE key=?4 AND folder=?5 AND validity=?6 AND uid=?7",
                params![job.target,validity,uid,job.key,job.folder,job.validity,job.uid])?;
            tx.execute(
                "UPDATE actions SET folder=?1,validity=?2,uid=?3 WHERE message=?4 AND id>?5 AND kind IN ('star','read') AND phase='ready'",
                params![job.target, validity, uid, job.key, job.id],
            )?;
        } else if matches!(job.kind.as_str(), "delete" | "move") {
            tx.execute(
                "DELETE FROM messages WHERE key=?1 AND folder=?2 AND validity=?3 AND uid=?4",
                params![job.key, job.folder, job.validity, job.uid],
            )?;
        }
        if job.key != 0 && job.kind == "delete" {
            tx.execute(
                "UPDATE actions SET phase='conflict' WHERE message=?1 AND id!=?2",
                params![job.key, job.id],
            )?;
        }
        if job.key == 0 && job.kind == "delete" {
            tx.execute("DELETE FROM messages WHERE account=(SELECT account FROM actions WHERE id=?1) AND folder=?2 AND validity=?3 AND uid=?4",params![job.id,job.folder,job.validity,job.uid])?;
        }
        tx.execute("DELETE FROM actions WHERE id=?1", [job.id])?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pop_trash_can_be_undone_and_uses_the_local_key_only() {
        let root = tempfile::tempdir().unwrap();
        let mut db = Store::open(root.path()).unwrap();
        db.0.execute_batch("INSERT INTO folders VALUES('a','INBOX',0),('a','Trash',0);
            INSERT INTO roles VALUES('a','trash','Trash');
            INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
            VALUES('a','INBOX',0,4,0,'A','','same','',1,0,0);").unwrap();
        let location = db.locate(1).unwrap();
        let batch = db.trash_batch(&[(1, location.clone())]).unwrap();
        assert_eq!(db.undo_trash(&batch).unwrap(), 1);
        assert_eq!(db.undo_trash(&batch).unwrap(), 0);
        assert!(db.job_list("a").unwrap().is_empty());
        assert_eq!(db.locate(1).unwrap().folder, "INBOX");
        db.trash_batch(&[(1, location)]).unwrap();
        db.0.execute("UPDATE actions SET due=0", []).unwrap();
        assert!(db.local_trash().unwrap());
        assert_eq!(db.locate(1).unwrap().folder, "Trash");
        assert!(db.job_list("a").unwrap().is_empty());
    }
    #[test]
    fn local_trash_takes_no_write_lock_before_a_move_is_due() {
        let root = tempfile::tempdir().unwrap();
        let mut db = Store::open(root.path()).unwrap();
        db.0.execute_batch("INSERT INTO folders VALUES('a','INBOX',0),('a','Trash',0);
            INSERT INTO roles VALUES('a','trash','Trash');
            INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
            VALUES('a','INBOX',0,4,0,'A','','same','',1,0,0);").unwrap();
        let location = db.locate(1).unwrap();
        db.trash_batch(&[(1, location)]).unwrap();
        // Checked every second from the interface thread, also while a sync holds the
        // write lock: a wait for it there is a frozen window.
        let mut rival = Store::open(root.path()).unwrap();
        let held = rival
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        db.0.busy_timeout(std::time::Duration::from_millis(50))
            .unwrap();
        assert!(!db.local_trash().unwrap());
        assert_eq!(db.locate(1).unwrap().folder, "INBOX");
        drop(held);
    }
    #[test]
    fn trash_batch_excludes_refused_moves_and_never_retracts_expired_or_changed_actions() {
        let root = tempfile::tempdir().unwrap();
        let mut db = Store::open(root.path()).unwrap();
        db.0.execute_batch("
            INSERT INTO folders VALUES ('a','INBOX',1),('a','Trash',1),('b','INBOX',0);
            INSERT INTO roles VALUES ('a','trash','Trash');
            INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
            VALUES (1,'a','INBOX',1,1,0,'A','','first','',1,0,0),
                   (2,'b','INBOX',0,1,0,'B','','unmapped','',1,0,0),
                   (3,'a','INBOX',1,3,0,'A','','other','',1,0,0);
        ").unwrap();
        let targets = [1, 2, 3].map(|key| (key, db.locate(key).unwrap()));
        let mut batch = db.trash_batch(&targets).unwrap();
        assert!(batch.missing_mapping);
        assert_eq!(batch.len(), 2);
        assert!(!batch.contains(2));
        assert!(db.job_list("a").unwrap().is_empty());
        db.0.execute("UPDATE actions SET phase='conflict' WHERE message=3", [])
            .unwrap();
        assert_eq!(db.undo_trash(&batch).unwrap(), 1);
        assert_eq!(db.issues().unwrap().len(), 1);
        batch = db.trash_batch(&targets[..1]).unwrap();
        batch.deadline_ms = crate::outbox::millis() - 1_000;
        db.0.execute("UPDATE actions SET due=?1 WHERE message=1", [batch.due()])
            .unwrap();
        assert_eq!(db.undo_trash(&batch).unwrap(), 0);
        assert_eq!(db.job_list("a").unwrap().len(), 1);
    }

    #[test]
    fn reapplying_a_conflict_commits_the_selected_mail_and_queue_together() {
        let root = tempfile::tempdir().unwrap();
        let mut db = Store::open(root.path()).unwrap();
        db.0.execute_batch("
            INSERT INTO folders VALUES('a','INBOX',3),('a','Archive',6),('b','Archive',6);
            INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
            VALUES(1,'a','INBOX',3,4,0,'A','','same','',1,0,0),
                  (2,'a','Archive',6,4,0,'A','','same','',1,0,0),
                  (3,'b','Archive',6,4,0,'A','','same','',1,0,0),
                  (4,'a','INBOX',3,5,0,'A','','same','',1,0,0);
        ").unwrap();
        db.change(1, Change::Star(true)).unwrap();
        db.prune("a", "INBOX", 3, &HashSet::from([5])).unwrap();
        let issues = db.issues().unwrap();
        assert_eq!(issues.len(), 1);
        let id = issues[0].0;
        assert!(db.reapply(id, 3).is_err());
        db.0.execute_batch(
            "
            CREATE TEMP TRIGGER fail_cleanup BEFORE DELETE ON actions WHEN OLD.phase='conflict'
            BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;
        ",
        )
        .unwrap();
        assert!(db.reapply(id, 2).is_err());
        drop(db);
        let mut db = Store::open(root.path()).unwrap();
        assert_eq!(db.issues().unwrap(), issues);
        assert!(db.job_list("a").unwrap().is_empty());
        assert!(db.index().unwrap().iter().all(|r| !r.starred && !r.pending));
        assert!(db.reapply(id, 1).is_err());
        db.reapply(id, 2).unwrap();
        assert!(db.reapply(id, 2).is_err());
        assert!(db.issues().unwrap().is_empty());
        let jobs = db.job_list("a").unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(
            (jobs[0].key, jobs[0].folder.as_str(), jobs[0].uid),
            (2, "Archive", 4)
        );
        let copies = db.index().unwrap();
        assert_eq!(copies.len(), 3);
        assert!(
            copies
                .iter()
                .all(|r| r.unread && r.starred == (r.key == 2) && r.pending == r.starred)
        );
    }

    #[test]
    fn stale_actions_and_lost_copy_results_survive_restart_without_repeating() {
        let root = tempfile::tempdir().unwrap();
        let mut db = Store::open(root.path()).unwrap();
        db.0.execute_batch("INSERT INTO folders VALUES('a','INBOX',3),('a','Archive',6);
            INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
            VALUES('a','INBOX',3,4,0,'A','a@example.org','same','',1,0,0),('a','INBOX',3,5,0,'A','a@example.org','same','',1,0,0),
            ('a','INBOX',3,6,0,'A','a@example.org','same','',1,0,0);").unwrap();
        db.change(1, Change::Star(true)).unwrap();
        db.change(2, Change::Move("Archive".into())).unwrap();
        db.change(3, Change::Move("Archive".into())).unwrap();
        db.0.execute_batch(
            "UPDATE actions SET phase='transferring' WHERE message=2;
            UPDATE actions SET phase='copied',dest_validity=6,dest_uid=42 WHERE message=3;",
        )
        .unwrap();
        drop(db);
        let mut db = Store::open(root.path()).unwrap();
        db.recover().unwrap();
        db.prune("a", "INBOX", 3, &HashSet::from([5, 6])).unwrap();
        let jobs = db.job_list("a").unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].phase, "copied");
        assert_eq!(jobs[0].destination, Some((6, 42)));
        assert_eq!(
            db.issues()
                .unwrap()
                .iter()
                .filter(|i| i.2 == "conflict")
                .count(),
            2
        );
        db.reconcile_generation("a", "INBOX", 4).unwrap();
        assert!(db.job_list("a").unwrap().is_empty());
    }
}
