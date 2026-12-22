use crate::{
    account::Account,
    outbox::{Error, Result, Store},
    sync::encode_folder,
};
use rusqlite::{OptionalExtension, params};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FolderTask {
    pub(crate) id: i64,
    pub account: String,
    pub folder: String,
    pub(crate) validity: u32,
    pub target: String,
    pub operation: String,
    pub state: String,
    pub count: i64,
}

impl FolderTask {
    fn load(db: &rusqlite::Connection, account: &str) -> Result<Option<Self>> {
        Ok(db
            .query_row(
                "SELECT o.rowid, o.folder, o.validity, o.operation, o.state, o.target,
                    (SELECT count(*) FROM actions a
                     WHERE a.account=o.account AND a.folder=o.folder AND a.validity=o.validity
                       AND a.phase='preview' AND a.kind='delete')
                 FROM folder_ops o WHERE o.account=?1",
                [account],
                |row| {
                    Ok(Self {
                        id: row.get(0)?,
                        account: account.to_owned(),
                        folder: row.get(1)?,
                        validity: row.get(2)?,
                        operation: row.get(3)?,
                        state: row.get(4)?,
                        target: row.get(5)?,
                        count: row.get(6)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn awaits_decision(&self) -> bool {
        matches!(self.state.as_str(), "preview" | "failed")
    }
}

fn special(db: &rusqlite::Connection, account: &str, name: &str) -> Result<bool> {
    Ok(name.eq_ignore_ascii_case("INBOX")
        || db.query_row(
            "SELECT EXISTS(SELECT 1 FROM roles WHERE account=?1 AND name=?2)",
            params![account, name],
            |r| r.get::<_, bool>(0),
        )?)
}

fn can_map(db: &rusqlite::Connection, account: &str, name: &str) -> Result<bool> {
    Ok(!special(db, account, name)?
        && !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM folder_ops WHERE account=?1 AND folder=?2
         AND operation IN ('rename','remove','delete_empty') AND state!='failed')",
            params![account, name],
            |r| r.get::<_, bool>(0),
        )?)
}

fn remove_folder(
    tx: &rusqlite::Transaction<'_>,
    account: &str,
    folder: &str,
    validity: u32,
) -> Result<()> {
    if tx.execute(
        "DELETE FROM folders WHERE account=?1 AND name=?2 AND validity=?3",
        params![account, folder, validity],
    )? != 1
    {
        return Err(Error::Conflict);
    }
    tx.execute(
        "DELETE FROM roles WHERE account=?1 AND name=?2",
        params![account, folder],
    )?;
    tx.execute(
        "DELETE FROM rights WHERE account=?1 AND folder=?2",
        params![account, folder],
    )?;
    tx.execute(
        "DELETE FROM sorts WHERE view=?1",
        [format!("folder:{account}:{folder}")],
    )?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderRun {
    Idle,
    /// Local `folders` rows changed (`create` with UIDVALIDITY, `rename`, or `delete_empty`).
    Changed,
    /// Server scan populated preview actions for confirmation.
    Scanned,
    /// `CREATE` succeeded on the server, but `STATUS` returned no nonzero UIDVALIDITY.
    NeedsSync,
}

impl Store {
    pub fn precise(&self, account: &str) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM capabilities WHERE account=?1 AND precise)
            OR EXISTS(SELECT 1 FROM folders WHERE account=?1 AND validity=0)",
            [account],
            |r| r.get(0),
        )?)
    }

    pub fn special(&self, account: &str, name: &str) -> Result<bool> {
        special(&self.0, account, name)
    }

    pub fn can_map(&self, account: &str, name: &str) -> Result<bool> {
        can_map(&self.0, account, name)
    }

    pub fn map_role(&mut self, account: &str, name: &str, role: &str) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if !can_map(&tx, account, name)? {
            return Err(Error::Invalid);
        }
        if tx.execute(
            "INSERT INTO roles SELECT account,?3,name FROM selectable_folders WHERE account=?1 AND name=?2
            ON CONFLICT(account,role) DO NOTHING",
            params![account, name, role],
        )? != 1
        {
            return Err(Error::Rejected);
        }
        tx.commit()?;
        Ok(())
    }

    pub fn folder_task(&self, account: &str) -> Result<Option<FolderTask>> {
        FolderTask::load(&self.0, account)
    }

    pub fn pending_folder(&self, account: &str) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM folder_ops WHERE account=?1 AND state IN ('scan','ready'))",
            [account],
            |r| r.get(0),
        )?)
    }

    pub fn request_folder(
        &mut self,
        account: &str,
        folder: &str,
        operation: &str,
        input: &str,
    ) -> Result<()> {
        let name = input.trim();
        if matches!(operation, "create" | "rename")
            && (name.is_empty()
                || name.chars().any(char::is_control)
                || name.eq_ignore_ascii_case("INBOX"))
        {
            return Err(Error::Invalid);
        }
        let target = encode_folder(name);
        let scan = matches!(operation, "clear" | "remove");
        if scan && !self.precise(account)? {
            return Err(Error::Rejected);
        }
        if operation == "clear"
            && !["trash", "junk"]
                .iter()
                .any(|role| self.role(account, role).is_ok_and(|f| f == folder))
        {
            return Err(Error::Invalid);
        }
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let validity: u32 = if operation == "create" {
            0
        } else {
            tx.query_row(
                "SELECT validity FROM selectable_folders WHERE account=?1 AND name=?2",
                params![account, folder],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::Rejected)?
        };
        if matches!(operation, "create" | "rename")
            && tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM folders WHERE account=?1 AND name=?2)",
                params![account, target],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(Error::Conflict);
        }
        if matches!(operation, "rename" | "remove") && special(&tx, account, folder)? {
            return Err(Error::Rejected);
        }
        if operation != "create"
            && tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM actions WHERE account=?1
                AND (folder=?2 OR (kind IN ('move','copy') AND target=?2)))",
                params![account, folder],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(Error::FolderActionsPending);
        }
        let state = if scan && validity == 0 {
            "preview"
        } else if scan {
            "scan"
        } else {
            "ready"
        };
        // SQLite can reuse the last deleted rowid. Give each scan a fresh identity even
        // when a second request has the same folder, UIDVALIDITY and message count.
        tx.execute(
            "INSERT INTO folder_ops(rowid,account,folder,validity,operation,target,state)
             VALUES(random(),?1,?2,?3,?4,?5,?6)",
            params![account, folder, validity, operation, target, state],
        )?;
        if state == "preview" {
            tx.execute("INSERT INTO actions(message,account,folder,validity,uid,subject,kind,target,phase,due)
                SELECT key,account,folder,validity,uid,subject,'delete','','preview',0 FROM messages WHERE account=?1 AND folder=?2 AND validity=0",params![account,folder])?;
        }
        tx.commit()?;
        Ok(())
    }

    fn claim_folder(&mut self, account: &str) -> Result<Option<FolderTask>> {
        let tx = self.0.transaction()?;
        if tx.execute(
            "UPDATE folder_ops SET state='running' WHERE account=?1 AND state IN ('scan','ready')",
            [account],
        )? == 0
        {
            return Ok(None);
        }
        let task = FolderTask::load(&tx, account)?;
        tx.commit()?;
        Ok(task)
    }

    fn snapshot(&mut self, task: &FolderTask, uids: std::collections::HashSet<u32>) -> Result<()> {
        let tx = self.0.transaction()?;
        if tx.execute(
            "UPDATE folder_ops SET state='preview' WHERE account=?1 AND rowid=?2 AND state='running'",
            params![task.account, task.id],
        )? != 1 {
            return Err(Error::Conflict);
        }
        {
            // A UID outside the local history window has no local key yet.
            let mut insert=tx.prepare("INSERT INTO actions(message,account,folder,validity,uid,subject,kind,target,phase,due)
                SELECT coalesce(m.key,0),?1,?2,?3,?4,coalesce(m.subject,?2),'delete','','preview',0
                FROM (SELECT 1) LEFT JOIN messages m ON m.account=?1 AND m.folder=?2 AND m.validity=?3 AND m.uid=?4")?;
            for uid in uids {
                insert.execute(params![task.account, task.folder, task.validity, uid])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn confirm_folder(&mut self, task: &FolderTask, accept: bool) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if !task.awaits_decision() || FolderTask::load(&tx, &task.account)?.as_ref() != Some(task) {
            return Err(Error::Conflict);
        }
        let scope = params![task.account, task.folder, task.validity];
        if accept && task.state != "preview" {
            return Err(Error::Conflict);
        }
        let expired = accept && (!tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM selectable_folders WHERE account=?1 AND name=?2 AND validity=?3)",
            scope,
            |row| row.get::<_, bool>(0),
        )? || (task.operation == "remove" && special(&tx, &task.account, &task.folder)?));
        // A stale preview still owns its frozen UIDs. Discard it just like a cancellation.
        let confirmed = accept && !expired;
        if confirmed {
            if task.validity == 0 {
                tx.execute(
                    "DELETE FROM messages WHERE account=?1 AND folder=?2 AND validity=?3
                     AND EXISTS(SELECT 1 FROM actions a WHERE a.phase='preview' AND a.kind='delete'
                         AND a.account=?1 AND a.folder=?2 AND a.validity=?3
                         AND a.message=messages.key AND a.uid=messages.uid)",
                    scope,
                )?;
            } else if task.operation == "clear" {
                tx.execute(
                    "UPDATE actions SET phase='ready' WHERE account=?1 AND folder=?2
                     AND validity=?3 AND phase='preview' AND kind='delete'",
                    scope,
                )?;
            }
        }
        // Keep the frozen UIDs private to the folder worker. Ordinary replay must never
        // delete them after a failed folder removal has been acknowledged.
        if !confirmed || task.validity == 0 {
            tx.execute(
                "DELETE FROM actions WHERE account=?1 AND folder=?2 AND validity=?3
                 AND phase='preview' AND kind='delete'",
                scope,
            )?;
        }
        if confirmed && task.operation == "remove" {
            tx.execute(
                "UPDATE folder_ops SET state='ready',operation='delete_empty' WHERE rowid=?1",
                [task.id],
            )?;
        } else {
            tx.execute("DELETE FROM folder_ops WHERE rowid=?1", [task.id])?;
        }
        tx.commit()?;
        if expired {
            return Err(Error::FolderPreviewExpired);
        }
        Ok(())
    }

    pub fn process_folders(&mut self, profile: &Account, password: &str) -> Result<FolderRun> {
        let account = &profile.id;
        let Some(task) = self.claim_folder(account)? else {
            return Ok(FolderRun::Idle);
        };
        let folder = task.folder.as_str();
        let validity = task.validity;
        let operation = task.operation.as_str();
        let target = task.target.as_str();
        let result = (|| -> Result<FolderRun> {
            if matches!(operation, "rename" | "remove" | "delete_empty")
                && self.special(account, folder)?
            {
                return Err(Error::Rejected);
            }
            let mut session = profile.incoming.imap(&profile.id, password)?;
            if operation == "delete_empty" && task.count > 0 {
                self.delete_folder_contents(&task, &mut session)?;
                // Leave the selected mailbox without CLOSE (which expunges unrelated
                // messages). Check emptiness from an unselected connection.
                let _ = session.logout();
                drop(session);
                session = profile.incoming.imap(account, password)?;
            }
            let mut created_validity = None;
            if operation == "create" {
                session.create(target).map_err(|_| Error::Rejected)?;
                // Query UIDVALIDITY on the same connection so the new folder appears locally
                // without waiting for a full sync. Never record 0, which marks local POP3 folders.
                created_validity = session
                    .status(target, "(UIDVALIDITY)")
                    .ok()
                    .and_then(|mailbox| mailbox.uid_validity)
                    .filter(|&v| v > 0);
                let _ = session.logout();
            } else if operation == "clear" || operation == "remove" {
                let selected = session.examine(folder).map_err(|_| Error::Rejected)?;
                if selected.uid_validity != Some(validity) {
                    return Err(Error::Conflict);
                }
                let uids = session.uid_search("ALL").map_err(|_| Error::Network)?;
                let _ = session.logout();
                self.snapshot(&task, uids)?;
                return Ok(FolderRun::Scanned);
            } else {
                // STATUS checks UIDVALIDITY and message count without selecting the mailbox,
                // avoiding a second login before RENAME or DELETE.
                let status = session
                    .status(folder, "(UIDVALIDITY MESSAGES)")
                    .map_err(|_| Error::Rejected)?;
                if status.uid_validity != Some(validity) {
                    return Err(Error::Conflict);
                }
                match operation {
                    "rename" => session
                        .rename(folder, target)
                        .map_err(|_| Error::Rejected)?,
                    "delete_empty" if status.exists == 0 => {
                        session.delete(folder).map_err(|_| Error::Rejected)?
                    }
                    _ => return Err(Error::Conflict),
                }
                let _ = session.logout();
            }
            let tx = self.0.transaction()?;
            if tx.execute(
                "DELETE FROM folder_ops WHERE account=?1 AND rowid=?2 AND state='running'",
                params![account, task.id],
            )? != 1
            {
                return Err(Error::Conflict);
            }
            let outcome = if operation == "create" {
                if let Some(validity) = created_validity {
                    tx.execute(
                        "INSERT OR REPLACE INTO folders VALUES(?1,?2,?3)",
                        params![account, target, validity],
                    )?;
                    FolderRun::Changed
                } else {
                    FolderRun::NeedsSync
                }
            } else if operation == "rename" {
                let source = params![account, folder, target, validity];
                if tx.execute(
                    "UPDATE folders SET name=?3 WHERE account=?1 AND name=?2 AND validity=?4",
                    source,
                )? != 1
                {
                    return Err(Error::Conflict);
                }
                tx.execute(
                    "UPDATE messages SET folder=?3 WHERE account=?1 AND folder=?2 AND validity=?4",
                    source,
                )?;
                // A completed RENAME can be followed by a disconnect before the next SELECT.
                tx.execute(
                    "DELETE FROM rights WHERE account=?1 AND folder=?2",
                    params![account, target],
                )?;
                tx.execute(
                    "UPDATE rights SET folder=?3 WHERE account=?1 AND folder=?2 AND validity=?4",
                    source,
                )?;
                let old_view = format!("folder:{account}:{folder}");
                let new_view = format!("folder:{account}:{target}");
                tx.execute("DELETE FROM sorts WHERE view=?1", [&new_view])?;
                tx.execute(
                    "UPDATE sorts SET view=?2 WHERE view=?1",
                    params![old_view, new_view],
                )?;
                FolderRun::Changed
            } else if operation == "delete_empty" {
                remove_folder(&tx, account, folder, validity)?;
                FolderRun::Changed
            } else {
                FolderRun::Idle
            };
            tx.commit()?;
            Ok(outcome)
        })();
        if result.is_err() {
            self.0.execute(
                "UPDATE folder_ops SET state='failed' WHERE account=?1 AND rowid=?2 AND state='running'",
                params![account, task.id],
            )?;
        }
        result
    }

    /// Only a completed IMAP sync can retire a missing folder. Keep cached messages
    /// keyed by their UIDVALIDITY and let an outstanding folder task finish first.
    pub(crate) fn reconcile_folders(
        &mut self,
        account: &str,
        listed: &std::collections::HashSet<&str>,
        noselect: &[&str],
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        // LIST can leave a parent as a non-selectable placeholder. Keep its local
        // identity and settings until the name actually disappears.
        tx.execute(
            "DELETE FROM rights WHERE account=?1 AND kind='noselect'",
            [account],
        )?;
        for name in noselect {
            tx.execute(
                "INSERT OR IGNORE INTO rights SELECT account,name,validity,'noselect'
                 FROM folders WHERE account=?1 AND name=?2",
                params![account, name],
            )?;
        }
        let known = tx.prepare(
            "SELECT name,validity FROM folders f WHERE account=?1 AND validity>0 AND name!='INBOX'
             AND NOT EXISTS(SELECT 1 FROM folder_ops o WHERE o.account=f.account AND o.folder=f.name)",
        )?.query_map([account], |row| Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (name, validity) in known {
            if listed.contains(name.as_str()) {
                continue;
            }
            tx.execute(
                "UPDATE actions SET phase='conflict' WHERE account=?1
                 AND (folder=?2 OR (kind IN ('move','copy') AND target=?2))
                 AND phase IN ('ready','transferring','copied','copy_only')",
                params![account, name],
            )?;
            remove_folder(&tx, account, &name, validity)?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::organize::Change;

    #[test]
    fn pending_folder_removal_and_special_roles_exclude_each_other() {
        let root = tempfile::tempdir().unwrap();
        let mut db = Store::open(root.path()).unwrap();
        db.0.execute_batch(
            "INSERT INTO folders VALUES('a','Trips',3),('a','Notes',4);
             INSERT INTO capabilities VALUES('a',1);",
        )
        .unwrap();
        db.request_folder("a", "Trips", "remove", "").unwrap();
        assert!(!db.can_map("a", "Trips").unwrap());
        assert_eq!(db.map_role("a", "Trips", "archive"), Err(Error::Invalid));
        db.map_role("a", "Notes", "sent").unwrap();
        let task = db.claim_folder("a").unwrap().unwrap();
        db.snapshot(&task, [11].into()).unwrap();
        let preview = db.folder_task("a").unwrap().unwrap();
        db.classify("a", "Trips", &[imap_proto::NameAttribute::Archive])
            .unwrap();
        assert_eq!(
            db.confirm_folder(&preview, true),
            Err(Error::FolderPreviewExpired)
        );
        assert!(db.folder_task("a").unwrap().is_none());
        assert_eq!(
            db.0.query_row("SELECT count(*) FROM actions", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.request_folder("a", "Trips", "remove", ""),
            Err(Error::Rejected)
        );
    }

    #[test]
    fn stale_folder_decisions_cannot_affect_a_new_scan_of_the_same_size() {
        let root = tempfile::tempdir().unwrap();
        let mut db = Store::open(root.path()).unwrap();
        db.0.execute_batch(
            "INSERT INTO folders VALUES('a','Trash',3);
             INSERT INTO roles VALUES('a','trash','Trash');
             INSERT INTO capabilities VALUES('a',1);",
        )
        .unwrap();
        let scan = |db: &mut Store, uid| {
            db.request_folder("a", "Trash", "clear", "").unwrap();
            let task = db.claim_folder("a").unwrap().unwrap();
            db.snapshot(&task, [uid].into()).unwrap();
            db.folder_task("a").unwrap().unwrap()
        };
        let old = scan(&mut db, 11);
        db.confirm_folder(&old, false).unwrap();
        let current = scan(&mut db, 12);
        assert_eq!(db.confirm_folder(&old, true), Err(Error::Conflict));
        assert_eq!(db.confirm_folder(&old, false), Err(Error::Conflict));
        assert_eq!(db.folder_task("a").unwrap().as_ref(), Some(&current));
        db.confirm_folder(&current, true).unwrap();
        let uid: u32 =
            db.0.query_row("SELECT uid FROM actions WHERE phase='ready'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(uid, 12);
    }

    #[test]
    fn clearing_freezes_all_uids_including_uncached_and_excludes_arrivals() {
        let root = tempfile::tempdir().unwrap();
        let mut db = Store::open(root.path()).unwrap();
        db.0.execute_batch("INSERT INTO folders VALUES('a','Trash',3),('b','Trash',3);
            INSERT INTO roles VALUES('a','trash','Trash'),('b','trash','Trash');
            INSERT INTO capabilities VALUES('a',1),('b',0);
            INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
            VALUES('a','Trash',3,11,0,'A','','same','',1,0,0),('b','Trash',3,11,0,'A','','same','',1,0,0)").unwrap();
        assert!(db.request_folder("b", "Trash", "clear", "").is_err());
        assert!(db.request_folder("a", "Trash", "remove", "").is_err());
        assert_eq!(
            db.request_folder("a", "", "create", "Trash"),
            Err(Error::Conflict)
        );
        let original = db.locate(1).unwrap();
        db.request_folder("a", "Trash", "clear", "").unwrap();
        let task = db.claim_folder("a").unwrap().unwrap();
        db.snapshot(&task, [2, 11].into()).unwrap();
        let task = db.folder_task("a").unwrap().unwrap();
        assert_eq!(task.count, 2);
        db.0.execute("INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
            VALUES('a','Trash',3,12,0,'A','','same','',1,0,0)",[]).unwrap();
        db.confirm_folder(&task, true).unwrap();
        let uids:String=db.0.query_row("SELECT group_concat(uid,',') FROM (SELECT uid FROM actions WHERE account='a' AND phase='ready' ORDER BY uid)",[],|r|r.get(0)).unwrap();
        assert_eq!(uids, "2,11");
        assert!(db.folder_task("a").unwrap().is_none());
        db.0.execute_batch("DELETE FROM actions;UPDATE messages SET folder='INBOX' WHERE key=1;")
            .unwrap();
        assert!(db.change(1, Change::Delete(original)).is_err());
        assert_eq!(db.index().unwrap().len(), 2);
    }
}
