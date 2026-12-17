use crate::{
    account::Account,
    outbox::{Error, Result, Store},
    sync::encode_folder,
};
use rusqlite::{OptionalExtension, params};

pub struct FolderTask {
    pub folder: String,
    pub operation: String,
    pub state: String,
    pub count: i64,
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
        Ok(name.eq_ignore_ascii_case("INBOX")
            || self.0.query_row(
                "SELECT EXISTS(SELECT 1 FROM roles WHERE account=?1 AND name=?2)",
                params![account, name],
                |r| r.get::<_, bool>(0),
            )?)
    }

    pub fn map_role(&self, account: &str, name: &str, role: &str) -> Result<()> {
        if self.special(account, name)? {
            return Err(Error::Invalid);
        }
        if self.0.execute(
            "INSERT INTO roles SELECT account,?3,name FROM folders WHERE account=?1 AND name=?2
            ON CONFLICT(account,role) DO NOTHING",
            params![account, name, role],
        )? != 1
        {
            return Err(Error::Rejected);
        }
        Ok(())
    }

    pub fn folder_task(&self, account: &str) -> Result<Option<FolderTask>> {
        Ok(self.0.query_row("SELECT folder,operation,state,(SELECT count(*) FROM actions WHERE account=?1 AND phase='preview')
            FROM folder_ops WHERE account=?1",[account],|r| Ok(FolderTask{folder:r.get(0)?,operation:r.get(1)?,state:r.get(2)?,count:r.get(3)?})).optional()?)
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
        if matches!(operation, "rename" | "remove") && self.special(account, folder)? {
            return Err(Error::Rejected);
        }
        let target = encode_folder(name);
        if operation == "rename"
            && (target == folder
                || self.0.query_row(
                    "SELECT EXISTS(SELECT 1 FROM folders WHERE account=?1 AND name=?2)",
                    params![account, target],
                    |r| r.get::<_, bool>(0),
                )?)
        {
            return Err(Error::Conflict);
        }
        let validity: u32 = if operation == "create" {
            0
        } else {
            self.0.query_row(
                "SELECT validity FROM folders WHERE account=?1 AND name=?2",
                params![account, folder],
                |r| r.get(0),
            )?
        };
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
        let tx = self.0.transaction()?;
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM actions WHERE account=?1 AND (folder=?2 OR target=?2))",
            params![account, folder],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(Error::Conflict);
        }
        let state = if scan && validity == 0 {
            "preview"
        } else if scan {
            "scan"
        } else {
            "ready"
        };
        tx.execute(
            "INSERT INTO folder_ops VALUES(?1,?2,?3,?4,?5,?6)",
            params![account, folder, validity, operation, target, state],
        )?;
        if state == "preview" {
            tx.execute("INSERT INTO actions(message,account,folder,validity,uid,subject,kind,target,phase,due)
                SELECT key,account,folder,validity,uid,subject,'delete','','preview',0 FROM messages WHERE account=?1 AND folder=?2 AND validity=0",params![account,folder])?;
        }
        tx.commit()?;
        Ok(())
    }

    fn snapshot(
        &mut self,
        account: &str,
        folder: &str,
        validity: u32,
        uids: std::collections::HashSet<u32>,
    ) -> Result<()> {
        let tx = self.0.transaction()?;
        if tx.execute("UPDATE folder_ops SET state='preview' WHERE account=?1 AND folder=?2 AND validity=?3 AND state='running'",params![account,folder,validity])?!=1{return Err(Error::Conflict);}
        {
            // A UID outside the local history window has no local key yet.
            let mut insert=tx.prepare("INSERT INTO actions(message,account,folder,validity,uid,subject,kind,target,phase,due)
                SELECT coalesce(m.key,0),?1,?2,?3,?4,coalesce(m.subject,?2),'delete','','preview',0
                FROM (SELECT 1) LEFT JOIN messages m ON m.account=?1 AND m.folder=?2 AND m.validity=?3 AND m.uid=?4")?;
            for uid in uids {
                insert.execute(params![account, folder, validity, uid])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn confirm_folder(&mut self, account: &str, accept: bool) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (state, operation, validity): (String, String, u32) = tx.query_row(
            "SELECT state,operation,validity FROM folder_ops WHERE account=?1",
            [account],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if accept {
            let unchanged:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM folder_ops o JOIN folders f ON f.account=o.account AND f.name=o.folder AND f.validity=o.validity WHERE o.account=?1)",[account],|r|r.get(0))?;
            if !unchanged || state != "preview" {
                return Err(Error::Conflict);
            }
            if validity == 0 {
                tx.execute("DELETE FROM messages WHERE account=?1 AND validity=0 AND EXISTS(SELECT 1 FROM actions a WHERE a.phase='preview' AND a.account=?1 AND a.message=messages.key AND a.folder=messages.folder AND a.uid=messages.uid)",[account])?;
            } else {
                tx.execute(
                    "UPDATE actions SET phase='ready' WHERE account=?1 AND phase='preview'",
                    [account],
                )?;
            }
        }
        tx.execute(
            "DELETE FROM actions WHERE account=?1 AND phase='preview'",
            [account],
        )?;
        if accept && operation == "remove" {
            tx.execute(
                "UPDATE folder_ops SET state='ready',operation='delete_empty' WHERE account=?1",
                [account],
            )?;
        } else {
            tx.execute(
                "DELETE FROM folder_ops WHERE account=?1 AND state IN ('preview','failed')",
                [account],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn process_folders(&mut self, profile: &Account, password: &str) -> Result<()> {
        let account = &profile.id;
        let Some((folder,validity,operation,target))=self.0.query_row("UPDATE folder_ops SET state='running' WHERE account=?1 AND state IN ('scan','ready')
            RETURNING folder,validity,operation,target",[account],|r|Ok((r.get::<_,String>(0)?,r.get::<_,u32>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).optional()? else{return Ok(());};
        let result = (|| -> Result<()> {
            let mut session = profile.incoming.imap(&profile.id, password)?;
            if operation == "create" {
                session.create(&target).map_err(|_| Error::Rejected)?;
            } else {
                let selected = session.examine(&folder).map_err(|_| Error::Rejected)?;
                if selected.uid_validity != Some(validity) {
                    return Err(Error::Conflict);
                }
                if operation == "clear" || operation == "remove" {
                    let uids = session.uid_search("ALL").map_err(|_| Error::Network)?;
                    return self.snapshot(account, &folder, validity, uids);
                }
                if self.special(account, &folder)? {
                    return Err(Error::Rejected);
                }
                // Use a fresh authenticated session to avoid CLOSE on the selected mailbox.
                drop(session);
                let mut session = profile.incoming.imap(&profile.id, password)?;
                match operation.as_str() {
                    "rename" => session
                        .rename(&folder, &target)
                        .map_err(|_| Error::Rejected)?,
                    "delete_empty" if selected.exists == 0 => {
                        session.delete(&folder).map_err(|_| Error::Rejected)?
                    }
                    _ => return Err(Error::Conflict),
                }
            }
            let tx = self.0.transaction()?;
            if operation == "rename" {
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
            } else if operation == "delete_empty" {
                if tx.execute(
                    "DELETE FROM folders WHERE account=?1 AND name=?2 AND validity=?3",
                    params![account, folder, validity],
                )? != 1
                {
                    return Err(Error::Conflict);
                }
                tx.execute(
                    "DELETE FROM rights WHERE account=?1 AND folder=?2",
                    params![account, folder],
                )?;
                tx.execute(
                    "DELETE FROM sorts WHERE view=?1",
                    [format!("folder:{account}:{folder}")],
                )?;
            }
            tx.execute("DELETE FROM folder_ops WHERE account=?1", [account])?;
            tx.commit()?;
            Ok(())
        })();
        if result.is_err() {
            self.0.execute(
                "UPDATE folder_ops SET state='failed' WHERE account=?1",
                [account],
            )?;
        }
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::organize::Change;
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
        let original = db.locate(1).unwrap();
        db.request_folder("a", "Trash", "clear", "").unwrap();
        db.0.execute("UPDATE folder_ops SET state='running'", [])
            .unwrap();
        db.snapshot("a", "Trash", 3, [2, 11].into()).unwrap();
        assert_eq!(db.folder_task("a").unwrap().unwrap().count, 2);
        db.0.execute("INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
            VALUES('a','Trash',3,12,0,'A','','same','',1,0,0)",[]).unwrap();
        db.confirm_folder("a", true).unwrap();
        let uids:String=db.0.query_row("SELECT group_concat(uid,',') FROM (SELECT uid FROM actions WHERE account='a' AND phase='ready' ORDER BY uid)",[],|r|r.get(0)).unwrap();
        assert_eq!(uids, "2,11");
        assert!(db.folder_task("a").unwrap().is_none());
        db.0.execute_batch("DELETE FROM actions;UPDATE messages SET folder='INBOX' WHERE key=1;")
            .unwrap();
        assert!(db.change(1, Change::Delete(original)).is_err());
        assert_eq!(db.index().unwrap().len(), 2);
    }
}
