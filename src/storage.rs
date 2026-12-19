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

#[derive(Default, Clone, Copy)]
pub struct ExportSelection {
    pub pop: bool,
    pub drafts: bool,
    pub sent: bool,
}

impl ExportSelection {
    pub fn available(usage: &Usage) -> Self {
        Self {
            pop: usage.local > 0,
            drafts: usage.drafts > 0,
            sent: usage.sent > 0,
        }
    }

    pub fn count(self, usage: &Usage) -> i64 {
        i64::from(self.pop) * usage.local
            + i64::from(self.drafts) * usage.drafts
            + i64::from(self.sent) * usage.sent
    }
}

#[derive(Default)]
pub struct MailboxSpace {
    pub usage: Usage,
    pub index: i64,
    local: i64,
}

impl MailboxSpace {
    pub fn total(&self) -> i64 {
        self.usage.cache + self.index + self.usage.protected + self.local
    }
}

#[derive(Default)]
pub struct Space {
    pub accounts: std::collections::HashMap<String, MailboxSpace>,
    pub logs: i64,
    pub shared: i64,
}

impl Space {
    pub fn total(&self) -> i64 {
        self.accounts.values().map(MailboxSpace::total).sum::<i64>() + self.logs + self.shared
    }

    pub fn rebuildable(&self) -> i64 {
        self.accounts
            .values()
            .map(|a| a.usage.cache + a.index)
            .sum::<i64>()
            + self.logs
    }
}

pub(crate) fn complete_onboarding(db: &rusqlite::Connection) -> Result<()> {
    db.execute("INSERT OR IGNORE INTO onboarding(completed) VALUES(1)", [])?;
    Ok(())
}

impl Store {
    pub fn onboarding_complete(&self) -> Result<bool> {
        Ok(self
            .0
            .query_row("SELECT EXISTS(SELECT 1 FROM onboarding)", [], |row| {
                row.get(0)
            })?)
    }

    // Count content bytes, independent of SQLite pages, free space and WAL copies.
    pub fn space(&mut self) -> Result<Space> {
        let mut space = Space {
            logs: crate::diagnostics::log_bytes(self.root())?,
            ..Default::default()
        };
        let tx = self.0.transaction()?;
        space.shared = tx.query_row(
            "SELECT coalesce((SELECT sum(octet_length(name)) FROM groups_local),0)
                 +coalesce((SELECT sum(octet_length(name)+16) FROM tags),0)
                 +coalesce((SELECT sum(octet_length(name)+octet_length(criteria)) FROM searches),0)
                 +coalesce((SELECT sum(octet_length(view)+8) FROM sorts),0)",
            [],
            |r| r.get(0),
        )?;
        let mut profiles = tx.prepare("SELECT id,octet_length(config) FROM profiles")?;
        let mut rows = profiles.query([])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let config: i64 = row.get(1)?;
            let (index, metadata): (i64, i64) = tx.query_row(
                "SELECT coalesce(sum(coalesce(octet_length(s.body),0)
                    + coalesce(octet_length(s.recipients),0) + coalesce(octet_length(s.cc),0)
                    + coalesce(octet_length(s.files),0)),0),
                    coalesce(sum(octet_length(m.sender)+octet_length(m.address)
                        +octet_length(m.subject)+octet_length(m.preview)),0)
                    +coalesce((SELECT sum(octet_length(name)+8) FROM pins WHERE account=?1),0)
                    +coalesce((SELECT sum(octet_length(uidl)) FROM pop_ids WHERE account=?1),0)
                    +8*(SELECT count(*) FROM priorities p JOIN messages m ON m.key=p.message WHERE m.account=?1)
                FROM messages m LEFT JOIN search_content s ON m.key=s.message WHERE m.account=?1",
                [&id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let usage = usage(&tx, &id)?;
            let local = metadata + config + 16 * (usage.tags + usage.reminders);
            space.accounts.insert(
                id,
                MailboxSpace {
                    usage,
                    index,
                    local,
                },
            );
        }
        Ok(space)
    }
    pub fn usage(&self, id: &str) -> Result<Usage> {
        usage(&self.0, id)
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
        // Older profiles may predate the onboarding record.
        complete_onboarding(&tx)?;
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

    pub fn export_account(
        &self,
        id: &str,
        path: &Path,
        selected: ExportSelection,
        expected: i64,
    ) -> Result<std::path::PathBuf> {
        if expected <= 0 {
            return Err(Error::Invalid);
        }
        // Pin draft content and attachment rows to the same read snapshot.
        let tx = self.0.unchecked_transaction()?;
        let staging = tempfile::Builder::new().prefix("Posta-").tempdir_in(path)?;
        let mut written = 0;
        let mut save = |name: &str, data: Vec<u8>| -> Result<()> {
            Attachment::new(name, data).save(staging.path(), &AtomicBool::new(false))?;
            written += 1;
            Ok(())
        };
        if selected.pop {
            let mut pop =
                tx.prepare("SELECT key,body FROM messages WHERE account=?1 AND validity=0")?;
            let mut rows = pop.query([id])?;
            while let Some(r) = rows.next()? {
                save(&format!("POP3-{}.eml", r.get::<_, i64>(0)?), r.get(1)?)?;
            }
        }
        if selected.drafts || selected.sent {
            let mut letters = tx.prepare(
                "SELECT id,wire IS NULL FROM letters WHERE account=?1 AND
                  ((?2 AND wire IS NULL) OR (?3 AND wire IS NOT NULL AND id IN (SELECT id FROM local_sent WHERE account=?1)))",
            )?;
            let mut rows = letters.query(params![id, selected.drafts, selected.sent])?;
            while let Some(row) = rows.next()? {
                let key: String = row.get(0)?;
                let name = |id: &str| crate::i18n::message(id).arg("key", &key).to_string();
                if row.get::<_, bool>(1)? {
                    save(&name("export-draft-file"), self.draft(&key)?.eml()?)?;
                } else {
                    save(&name("export-sent-file"), self.sent(&key)?)?;
                }
            }
        }
        if written != expected {
            return Err(Error::Conflict);
        }
        tx.commit()?;
        let destination = path.join(format!("Posta-{}", uuid::Uuid::new_v4()));
        std::fs::rename(staging.path(), &destination)?;
        Ok(destination)
    }
}

fn usage(db: &rusqlite::Connection, id: &str) -> Result<Usage> {
    db.query_row(
        "WITH mail AS (
            SELECT coalesce(sum(coalesce(length(body),length(p.mime))),0) AS total,
                   count(*) FILTER (WHERE validity=0) AS local
            FROM messages m LEFT JOIN partial_cache p ON p.message=m.key WHERE m.account=?1
        ), cache AS (
            SELECT coalesce(sum(bytes),0) AS bytes FROM recoverable_imap WHERE account=?1
        )
        SELECT cache.bytes, mail.local,
            (SELECT count(*) FROM letters WHERE account=?1 AND wire IS NULL),
            (SELECT count(*) FROM local_sent WHERE account=?1),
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

#[cfg(test)]
mod tests {
    use super::*;
    const MAIL: crate::cache::Selection = crate::cache::Selection {
        body: true,
        attachments: true,
        logs: false,
    };

    #[test]
    fn space_counts_each_mailbox_and_shared_logs_once() {
        let root = tempfile::tempdir().unwrap();
        let mut db = Store::open(root.path()).unwrap();
        assert_eq!(db.space().unwrap().total(), 0);
        db.0.execute_batch(
            "INSERT INTO profiles VALUES ('a','{}'),('b','{}');
             INSERT INTO folders VALUES ('a','INBOX',1);
             INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
             VALUES (1,'a','INBOX',1,1,1,'','','','',0,0,0,X'6162'),
                    (2,'b','Local',0,2,1,'','','','',0,0,0,X'41424344');
             INSERT INTO search_content(message,body,files) VALUES (1,'中文','[]');
             INSERT INTO groups_local(name) VALUES ('项目');",
        ).unwrap();
        crate::diagnostics::record(
            root.path(),
            "a",
            crate::diagnostics::Phase::ImapSync,
            Error::Network,
            None,
        );
        let space = db.space().unwrap();
        assert!(space.logs > 0);
        assert_eq!(space.shared, 6);
        assert_eq!(space.accounts["a"].index, 8);
        assert_eq!(space.accounts["a"].total(), 12);
        assert_eq!(space.accounts["b"].total(), 6);
        assert_eq!(space.total(), 24 + space.logs);
        assert_eq!(space.rebuildable(), 10 + space.logs);
        db.clear_cache("a", MAIL).unwrap();
        let after = db.space().unwrap();
        assert_eq!(space.total() - after.total(), 8);
        assert_eq!(after.accounts["b"].total(), 6);
        assert_eq!(after.logs, space.logs);
    }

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
        db.clear_cache("a", MAIL).unwrap();
        db.clear_cache("a", MAIL).unwrap();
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
        a.save(&db, None).unwrap();
        let mut b = Account::preset("second@example.org");
        b.id = "b".into();
        b.save(&db, None).unwrap();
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
        db.clear_cache("b", MAIL).unwrap();
        db.clear_cache("a", MAIL).unwrap();
        db.reindex(Some("a")).unwrap();
        assert_eq!(db.usage("a").unwrap().cache, 0);
        assert_eq!(db.usage("b").unwrap().protected, 2);
        assert_eq!(db.reminders().unwrap().len(), 2);
        assert_eq!(db.draft(&draft.id).unwrap().files.len(), 1);
        let wire = db.draft(&draft.id).unwrap().eml().unwrap();
        let mail = mail_parser::MessageParser::default().parse(&wire).unwrap();
        assert_eq!(mail.attachments().next().unwrap().contents(), [1, 2, 3]);
        let exports = tempfile::tempdir().unwrap();
        for id in ["a", "b"] {
            let usage = db.usage(id).unwrap();
            let selection = ExportSelection::available(&usage);
            db.export_account(id, exports.path(), selection, selection.count(&usage))
                .unwrap();
        }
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
