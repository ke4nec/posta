use crate::{
    account::Account,
    mail::attachment::Attachment,
    outbox::{Error, Result, Store},
};
use rusqlite::{TransactionBehavior, params};
use std::{path::Path, sync::atomic::AtomicBool};

#[derive(Debug, PartialEq, Default, Clone)]
pub struct Usage {
    pub cache: i64,
    pub local: i64,
    pub drafts: i64,
    pub sent: i64,
    pub pending: i64,
    pub tags: i64,
    pub reminders: i64,
    pub protected: i64,
}

impl Store {
    pub fn usage(&self, id: &str) -> Result<Usage> {
        usage(&self.0, id)
    }
    pub fn clear_cache(&mut self, id: &str) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Both updates see the same recoverable set until the original MIME data is cleared.
        tx.execute(
            "UPDATE search_content SET body=NULL
             WHERE message IN (SELECT key FROM recoverable_imap WHERE account=?1)",
            [id],
        )?;
        let removed = tx.execute(
            "UPDATE messages SET body=NULL,preview=''
             WHERE key IN (SELECT key FROM recoverable_imap WHERE account=?1)",
            [id],
        )?;
        tx.commit()?;
        if removed > 0 {
            self.0
                .execute_batch("PRAGMA wal_checkpoint(PASSIVE); VACUUM;")?;
        }
        Ok(())
    }

    pub fn remove_account(&mut self, profile: &Account, confirmed: &Usage) -> Result<()> {
        let id = &profile.id;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if confirmed.pending > 0 || usage(&tx, id)? != *confirmed {
            return Err(Error::Conflict);
        }
        if let Some(vault) = &profile.vault {
            tx.execute("INSERT OR IGNORE INTO vault_cleanup VALUES(?1)", [vault])?;
        }
        for table in [
            "actions",
            "folder_ops",
            "letters",
            "messages",
            "pop_ids",
            "folders",
            "roles",
            "rights",
            "capabilities",
            "pins",
        ] {
            tx.execute(&format!("DELETE FROM {table} WHERE account=?1"), [id])?;
        }
        tx.execute(
            "DELETE FROM sorts WHERE view=?1 OR substr(view,1,length(?2))=?2",
            params![format!("account:{id}"), format!("folder:{id}:")],
        )?;
        if tx.execute("DELETE FROM profiles WHERE id=?1", [id])? != 1 {
            return Err(Error::Conflict);
        }
        if profile.primary {
            tx.execute("UPDATE profiles SET config=json_set(config,'$.primary',json('true')) WHERE rowid=(SELECT min(rowid) FROM profiles)
                AND NOT EXISTS(SELECT 1 FROM profiles WHERE json_extract(config,'$.primary'))",[])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn clean_vault(&self) -> Result<()> {
        let mut q = self.0.prepare("SELECT key FROM vault_cleanup")?;
        let keys = q
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(q);
        for key in keys {
            if !crate::platform::vault::remove(&key) {
                return Err(Error::Vault);
            }
            self.0
                .execute("DELETE FROM vault_cleanup WHERE key=?1", [key])?;
        }
        Ok(())
    }

    pub fn export_account(&self, id: &str, path: &Path) -> Result<()> {
        let staging = tempfile::Builder::new().prefix("Posta-").tempdir_in(path)?;
        let save = |name: &str, data: Vec<u8>| -> Result<()> {
            Attachment::new(name, data).save(staging.path(), &AtomicBool::new(false))?;
            Ok(())
        };
        let mut pop = self
            .0
            .prepare("SELECT key,body FROM messages WHERE account=?1 AND validity=0")?;
        let mut rows = pop.query([id])?;
        while let Some(r) = rows.next()? {
            save(&format!("POP3-{}.eml", r.get::<_, i64>(0)?), r.get(1)?)?;
        }
        for entry in self.entries()?.into_iter().filter(|e| e.account == id) {
            if entry.draft.is_some() {
                let draft = self.draft(&entry.id)?;
                save(&format!("草稿-{}.eml", entry.id), draft.eml()?)?;
            } else if entry.copy != "none" {
                save(&format!("已发送-{}.eml", entry.id), self.sent(&entry.id)?)?;
            }
        }
        std::fs::rename(
            staging.path(),
            path.join(format!("Posta-{}", uuid::Uuid::new_v4())),
        )?;
        Ok(())
    }
}

fn usage(db: &rusqlite::Connection, id: &str) -> Result<Usage> {
    db.query_row(
        "WITH mail AS (
            SELECT coalesce(sum(length(body)),0) AS total,
                   count(*) FILTER (WHERE validity=0) AS local
            FROM messages WHERE account=?1
        ), cache AS (
            SELECT coalesce(sum(bytes),0) AS bytes FROM recoverable_imap WHERE account=?1
        )
        SELECT cache.bytes, mail.local,
            (SELECT count(*) FROM letters WHERE account=?1 AND wire IS NULL),
            (SELECT count(*) FROM letters WHERE account=?1 AND copy!='none'),
            (SELECT count(DISTINCT l.id) FROM letters l JOIN recipients r ON r.letter=l.id
             WHERE l.account=?1 AND state NOT IN ('submitted','cancelled')),
            (SELECT count(*) FROM tagged t JOIN messages m ON m.key=t.message WHERE m.account=?1),
            (SELECT count(*) FROM reminders r JOIN messages m ON m.key=r.message WHERE m.account=?1 AND done=0)
            +(SELECT count(*) FROM sent_reminders r JOIN sent_targets t ON t.id=r.target
              JOIN letters l ON l.id=t.letter WHERE l.account=?1 AND r.done=0),
            mail.total - cache.bytes
            +(SELECT coalesce(sum(length(CAST(content AS BLOB))+coalesce(length(wire),0)),0)
              FROM letters WHERE account=?1)
            +(SELECT coalesce(sum(length(data)),0) FROM files f JOIN letters l ON f.letter=l.id
              WHERE l.account=?1)
        FROM mail, cache",
        [id],
        |r| Ok(Usage {
            cache: r.get(0)?,
            local: r.get(1)?,
            drafts: r.get(2)?,
            sent: r.get(3)?,
            pending: r.get(4)?,
            tags: r.get(5)?,
            reminders: r.get(6)?,
            protected: r.get(7)?,
        }),
    ).map_err(Into::into)
}

pub fn enough_space(root: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    let path: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // The path is NUL terminated. Only the current user's available bytes are requested.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    ok != 0 && available >= 200 * 1024 * 1024
}

pub fn diagnostic(root: &Path, directory: &Path) -> Result<()> {
    let db = Store::open(root)?;
    let accounts: i64 =
        db.0.query_row("SELECT count(*) FROM profiles", [], |r| r.get(0))?;
    let content = format!(
        "Posta {}\r\naccounts={accounts}\r\npending={}\r\nconflicts={}\r\nstorage_ok={}\r\n",
        env!("CARGO_PKG_VERSION"),
        db.pending_letters()?,
        db.issues()?.len(),
        enough_space(root)
    );
    Attachment::new("Posta-diagnostic.txt", content.into_bytes())
        .save(directory, &Default::default())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_cleanup_preserves_unrecoverable_mail_and_its_search_content() {
        let root = tempfile::tempdir().unwrap();
        let mut db = Store::open(root.path()).unwrap();
        db.0.execute_batch(
            "INSERT INTO folders VALUES ('a','INBOX',2), ('a','Archive',7), ('a','Local',0), ('b','INBOX',2);
             INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
             VALUES
                (1,'a','INBOX',2,1,1,'','','online','preview',0,1,0,X'6162'),
                (2,'a','INBOX',2,2,1,'','','missing','preview',0,0,0,X'6162'),
                (3,'a','Archive',6,3,1,'','','stale','preview',0,0,0,X'6162'),
                (4,'a','Gone',2,4,1,'','','detached','preview',0,0,0,X'6162'),
                (5,'a','INBOX',2,5,1,'','','unmapped','preview',0,0,0,X'6162'),
                (6,'a','Local',0,6,1,'','','local','preview',0,0,0,X'6162'),
                (7,'b','INBOX',2,7,1,'','','other','preview',0,0,0,X'6162');
             INSERT INTO missing VALUES (2);
             INSERT INTO actions(message,account,folder,validity,uid,subject,kind,target,phase,due)
             VALUES (5,'a','INBOX',2,5,'unmapped','move','Other','unmapped',0);
             INSERT INTO search_content(message,body) SELECT key,'indexed' FROM messages;",
        ).unwrap();
        let before = db.usage("a").unwrap();
        assert_eq!((before.cache, before.protected), (2, 10));
        db.clear_cache("a").unwrap();
        db.clear_cache("a").unwrap();
        let after = db.usage("a").unwrap();
        assert_eq!((after.cache, after.protected), (0, 10));
        let retained: i64 =
            db.0.query_row(
                "SELECT count(*) FROM messages m JOIN search_content s ON m.key=s.message
             WHERE m.key<>1 AND m.body=X'6162' AND m.preview='preview' AND s.body='indexed'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(retained, 6);
        let cleared: bool =
            db.0.query_row(
                "SELECT m.body IS NULL AND m.preview='' AND m.starred AND s.body IS NULL
             FROM messages m JOIN search_content s ON m.key=s.message WHERE m.key=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(cleared);
    }

    #[test]
    fn clearing_rebuilding_and_removing_preserve_local_sources_and_other_accounts() {
        let root = tempfile::tempdir().unwrap();
        let mut db = Store::open(root.path()).unwrap();
        let mut a = Account::preset("first@example.org");
        a.id = "a".into();
        a.save(&db, "synthetic", false).unwrap();
        let mut b = Account::preset("second@example.org");
        b.id = "b".into();
        b.save(&db, "synthetic", false).unwrap();
        db.0.execute_batch("INSERT INTO folders VALUES('a','INBOX',1),('b','INBOX',0);
        INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
        VALUES('a','INBOX',1,1,1,'','','a','',0,1,0,X'6162'),('b','INBOX',0,1,1,'','','b','',0,1,0,X'6364');").unwrap();
        let tag = db.tag(None, "共用", 0, 1).unwrap();
        db.apply_tag(&[1, 2], tag, true).unwrap();
        db.schedule(1, 99, 0).unwrap();
        db.schedule(2, 99, 0).unwrap();
        let mut draft = crate::outbox::Draft::default();
        draft.content.account = "a".into();
        draft.content.from = a.email.clone();
        draft.content.body = "未填收件人".into();
        draft.files.push(Attachment::new("报销.pdf", vec![1, 2, 3]));
        db.save(&draft, None).unwrap();
        db.clear_cache("b").unwrap();
        db.clear_cache("a").unwrap();
        db.reindex(Some("a")).unwrap();
        assert_eq!(db.usage("a").unwrap().cache, 0);
        assert_eq!(db.usage("b").unwrap().protected, 2);
        assert_eq!(db.reminders().unwrap().len(), 2);
        assert_eq!(db.draft(&draft.id).unwrap().files.len(), 1);
        let wire = db.draft(&draft.id).unwrap().eml().unwrap();
        let mail = mail_parser::MessageParser::default().parse(&wire).unwrap();
        assert_eq!(mail.attachments().next().unwrap().contents(), [1, 2, 3]);
        let exports = tempfile::tempdir().unwrap();
        db.export_account("a", exports.path()).unwrap();
        db.export_account("b", exports.path()).unwrap();
        let files: Vec<_> = std::fs::read_dir(exports.path())
            .unwrap()
            .flat_map(|folder| std::fs::read_dir(folder.unwrap().path()).unwrap())
            .map(|f| f.unwrap().path())
            .collect();
        assert_eq!(files.len(), 2);
        assert!(files.iter().any(|f| std::fs::read(f).unwrap() == b"cd"));
        let original = db.usage("a").unwrap();
        draft.content.to = "to@example.org".into();
        db.save(&draft, Some(5)).unwrap();
        assert!(db.remove_account(&a, &original).is_err());
        assert!(db.remove_account(&a, &db.usage("a").unwrap()).is_err());
        db.undo(&draft.id).unwrap();
        db.remove_account(&a, &db.usage("a").unwrap()).unwrap();
        assert_eq!(db.reminders().unwrap()[0].account, "b");
        assert_eq!(db.catalog().unwrap().tags[0].count, 1);
        assert_eq!(db.index().unwrap().len(), 1);
    }
}
