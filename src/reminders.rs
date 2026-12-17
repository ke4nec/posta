use crate::outbox::{Error, Result, Store};
use rusqlite::{OptionalExtension, TransactionBehavior, params};

pub struct Reminder {
    pub key: i64,
    pub account: String,
    pub subject: String,
    pub due: i64,
    pub display: String,
    pub done: bool,
    pub paused: bool,
    pub missing: bool,
    pub notified: bool,
}

impl Reminder {
    pub fn token(&self) -> String {
        format!("due/{}/{}", self.key, self.due)
    }
}

impl Store {
    // Positive keys identify mailbox records. Local sent copies have a separate, durable namespace.
    pub fn sent_target(&self, letter: &str) -> Result<i64> {
        self.0.execute("INSERT OR IGNORE INTO sent_targets(letter) SELECT id FROM letters WHERE id=?1 AND copy!='none' AND wire IS NOT NULL",[letter])?;
        Ok(self.0.query_row(
            "SELECT -id FROM sent_targets WHERE letter=?1",
            [letter],
            |row| row.get(0),
        )?)
    }
    pub fn sent_source(&self, key: i64) -> Result<(String, Vec<u8>)> {
        Ok(self.0.query_row(
            "SELECT l.account,l.wire FROM sent_targets t JOIN letters l ON l.id=t.letter
             WHERE t.id=-?1 AND l.copy!='none' AND l.wire IS NOT NULL",
            [key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?)
    }
    pub fn schedule(&self, key: i64, due: i64, stamp: i64) -> Result<()> {
        if due <= stamp {
            return Err(Error::Invalid);
        }

        // Archive the previous delivery before replacing it, including notifications
        // from older databases where only the current deadline had a notified flag.
        let tx = self.0.unchecked_transaction()?;
        let changed = if key < 0 {
            tx.execute(
                "INSERT OR IGNORE INTO sent_reminder_deliveries(target,due)
                 SELECT target,due FROM sent_reminders WHERE target=-?1 AND notified=1",
                [key],
            )?;
            tx.execute(
                "INSERT INTO sent_reminders(target,due) VALUES(-?1,?2)
                 ON CONFLICT(target) DO UPDATE SET due=excluded.due,done=0,
                 notified=EXISTS(SELECT 1 FROM sent_reminder_deliveries WHERE target=-?1 AND due=?2)",
                params![key, due],
            )?
        } else {
            tx.execute(
                "INSERT OR IGNORE INTO reminder_deliveries(message,due)
                 SELECT message,due FROM reminders WHERE message=?1 AND notified=1",
                [key],
            )?;
            tx.execute(
                "INSERT INTO reminders(message,due,done,notified)
                 SELECT key,?2,0,0 FROM messages m WHERE key=?1 AND NOT EXISTS(
                     SELECT 1 FROM roles r WHERE r.account=m.account AND r.name=m.folder
                     AND role IN ('junk','trash'))
                 ON CONFLICT(message) DO UPDATE SET due=excluded.due,done=0,
                 notified=EXISTS(SELECT 1 FROM reminder_deliveries WHERE message=?1 AND due=?2)",
                params![key, due],
            )?
        };
        if changed != 1 {
            return Err(Error::Conflict);
        }
        tx.commit()?;
        Ok(())
    }

    pub fn complete_due(&self, key: i64, due: i64) -> Result<()> {
        let changed = self.0.execute(
            "UPDATE reminders SET done=1 WHERE message=?1 AND due=?2 AND done=0
             AND due<=unixepoch() AND NOT EXISTS (
                SELECT 1 FROM messages m JOIN roles r ON r.account=m.account AND r.name=m.folder
                WHERE m.key=?1 AND r.role IN ('junk','trash'))",
            params![key, due],
        )?;
        if changed != 1 {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    pub fn finish_reminder(&self, key: i64, done: bool) -> Result<()> {
        let sql = if key < 0 && done {
            "UPDATE sent_reminders SET done=1 WHERE target=-?1"
        } else if key < 0 {
            "DELETE FROM sent_reminders WHERE target=-?1"
        } else if done {
            "UPDATE reminders SET done=1 WHERE message=?1"
        } else {
            "DELETE FROM reminders WHERE message=?1"
        };
        self.0.execute(sql, [key])?;
        Ok(())
    }

    pub fn reminders(&self) -> Result<Vec<Reminder>> {
        let mut stmt=self.0.prepare("SELECT m.key,m.account,m.subject,r.due,strftime('%Y-%m-%d %H:%M',r.due,'unixepoch','localtime'),r.done,
            EXISTS(SELECT 1 FROM roles WHERE account=m.account AND name=m.folder AND role IN ('trash','junk')),
            f.name IS NULL OR EXISTS(SELECT 1 FROM missing WHERE message=m.key) OR EXISTS(SELECT 1 FROM actions WHERE message=m.key AND phase='unmapped'),r.notified
            FROM reminders r JOIN messages m ON m.key=r.message LEFT JOIN folders f ON f.account=m.account AND f.name=m.folder AND f.validity=m.validity
            UNION ALL SELECT -t.id,l.account,coalesce(json_extract(l.content,'$.subject'),''),s.due,
                strftime('%Y-%m-%d %H:%M',s.due,'unixepoch','localtime'),s.done,0,0,s.notified
                FROM sent_reminders s JOIN sent_targets t ON t.id=s.target JOIN letters l ON l.id=t.letter
            ORDER BY 6,4,1")?;
        Ok(stmt
            .query_map([], |r| {
                Ok(Reminder {
                    key: r.get(0)?,
                    account: r.get(1)?,
                    subject: r.get(2)?,
                    due: r.get(3)?,
                    display: r.get(4)?,
                    done: r.get(5)?,
                    paused: r.get(6)?,
                    missing: r.get(7)?,
                    notified: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn claim_reminders(&mut self, stamp: i64) -> Result<Vec<Reminder>> {
        let mut due = self.reminders()?;
        due.retain(|r| !r.paused && !r.done && !r.notified && r.due <= stamp);
        if due.is_empty() {
            return Ok(due);
        }
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut claimed = Vec::new();
        for r in due {
            let sql = if r.key < 0 {
                "UPDATE sent_reminders SET notified=1 WHERE target=-?1 AND due=?2 AND done=0 AND notified=0"
            } else {
                "UPDATE reminders SET notified=1 WHERE message=?1 AND due=?2 AND done=0 AND notified=0 AND NOT EXISTS(
                SELECT 1 FROM messages m JOIN roles f ON f.account=m.account AND f.name=m.folder WHERE m.key=?1 AND f.role IN ('junk','trash'))"
            };
            if tx.execute(sql, params![r.key, r.due])? == 1 {
                claimed.push(r);
            }
        }
        tx.commit()?;
        Ok(claimed)
    }

    pub fn reminder_mail(&self, key: i64) -> Result<(String, String)> {
        let sql = if key < 0 {
            "SELECT l.account, coalesce(json_extract(l.content,'$.subject'),'')
             FROM sent_targets t JOIN letters l ON l.id=t.letter
             WHERE t.id=-?1 AND l.copy!='none' AND l.wire IS NOT NULL"
        } else {
            "SELECT account,subject FROM messages WHERE key=?1 AND NOT EXISTS (
                SELECT 1 FROM roles r WHERE r.account=messages.account
                AND r.name=messages.folder AND r.role IN ('junk','trash'))"
        };
        self.0
            .query_row(sql, [key], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?
            .ok_or(Error::Conflict)
    }

    pub fn reminder_local_time(&self, stamp: i64) -> Result<chrono::NaiveDateTime> {
        let local: i64 = self.0.query_row(
            "SELECT unixepoch(?1,'unixepoch','localtime')",
            [stamp],
            |r| r.get(0),
        )?;
        chrono::DateTime::from_timestamp(local, 0)
            .map(|date| date.naive_utc())
            .ok_or(Error::Invalid)
    }

    pub fn when_local(&self, value: &str) -> Result<i64> {
        self.0
            .query_row(
                "SELECT unixepoch(?1,'utc')
                 WHERE strftime('%Y-%m-%d %H:%M',?1,'utc','localtime')=?1",
                [value],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Error::Invalid)
    }

    pub fn relink(&mut self, key: i64, target: i64) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let allowed:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM messages old JOIN messages new ON new.account=old.account
            JOIN folders f ON f.account=new.account AND f.name=new.folder AND f.validity=new.validity
            WHERE old.key=?1 AND new.key=?2 AND old.key!=new.key
            AND (EXISTS(SELECT 1 FROM missing WHERE message=old.key) OR EXISTS(SELECT 1 FROM actions WHERE message=old.key AND phase='unmapped')
                OR NOT EXISTS(SELECT 1 FROM folders WHERE account=old.account AND name=old.folder AND validity=old.validity))
            AND NOT EXISTS(SELECT 1 FROM missing WHERE message=new.key)
            AND NOT EXISTS(SELECT 1 FROM reminders WHERE message=new.key))",params![key,target],|r|r.get(0))?;
        if !allowed {
            return Err(Error::Conflict);
        }
        tx.execute(
            "INSERT OR IGNORE INTO tagged SELECT ?2,tag FROM tagged WHERE message=?1",
            params![key, target],
        )?;
        tx.execute(
            "UPDATE priorities SET message=?2 WHERE message=?1",
            params![key, target],
        )?;
        tx.execute(
            "UPDATE reminders SET message=?2 WHERE message=?1",
            params![key, target],
        )?;
        tx.execute(
            "DELETE FROM actions WHERE message=?1 AND phase='unmapped'",
            [key],
        )?;
        tx.execute("DELETE FROM messages WHERE key=?1", [key])?;
        tx.commit()?;
        Ok(())
    }

    pub fn pending_letters(&self) -> Result<i64> {
        Ok(self.0.query_row("SELECT count(DISTINCT letter) FROM recipients WHERE state IN ('sending','finishing','queued','unknown','failed')",[],|r|r.get(0))?)
    }

    pub fn pause_holds(&self, stamp: i64) -> Result<usize> {
        // -1 belongs to crash recovery. Lower values encode the remaining milliseconds.
        let tx = self.0.unchecked_transaction()?;
        // Offline letters may have reached their deadline before a worker claimed them.
        // A clean exit must leave them queued, not waiting for crash recovery.
        tx.execute(
            "UPDATE letters SET hold_until=NULL WHERE hold_until BETWEEN 0 AND ?1",
            [stamp],
        )?;
        let paused = tx.execute(
            "UPDATE letters SET hold_until=-2-(hold_until-?1) WHERE hold_until>?1",
            [stamp],
        )?;
        tx.commit()?;
        Ok(paused)
    }

    pub fn resume_holds(&self, stamp: i64) -> Result<()> {
        self.0.execute(
            "UPDATE letters SET hold_until=?1-hold_until-2 WHERE hold_until<=-2",
            [stamp],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_rollback_does_not_repeat_a_previously_delivered_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Store::open(dir.path()).unwrap();
        db.0.execute_batch(
            "INSERT INTO folders VALUES('a','INBOX',1);
             INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
             VALUES(1,'a','INBOX',1,1,1,'A','','test','',1,0,0),
                   (2,'a','INBOX',1,2,1,'A','','test','',1,0,0);
             INSERT INTO letters(id,account,content,updated,wire,copy)
             VALUES('sent','a','{}',1,X'6162','pending');",
        )
        .unwrap();
        let sent = db.sent_target("sent").unwrap();
        for key in [1, sent] {
            db.schedule(key, 100, 10).unwrap();
        }
        assert_eq!(db.claim_reminders(120).unwrap().len(), 2);

        // A clock correction makes the delivered deadline selectable again.
        assert!(db.claim_reminders(80).unwrap().is_empty());
        for key in [1, sent] {
            db.schedule(key, 200, 80).unwrap();
        }
        db.0.execute("INSERT INTO missing(message) VALUES(1)", [])
            .unwrap();
        db.relink(1, 2).unwrap();
        for key in [2, sent] {
            db.schedule(key, 100, 85).unwrap();
        }
        drop(db);
        let mut db = Store::open(dir.path()).unwrap();
        assert!(db.claim_reminders(110).unwrap().is_empty());
        for key in [2, sent] {
            db.schedule(key, 200, 110).unwrap();
        }
        assert_eq!(db.claim_reminders(200).unwrap().len(), 2);
        assert!(db.claim_reminders(210).unwrap().is_empty());

        // Cancellation ends this reminder's lifetime. A new one is independent.
        for key in [2, sent] {
            db.finish_reminder(key, false).unwrap();
            db.schedule(key, 300, 80).unwrap();
            db.schedule(key, 100, 85).unwrap();
        }
        assert_eq!(db.claim_reminders(110).unwrap().len(), 2);
    }

    #[test]
    fn due_once_after_archive_restore_restart_and_reassignment() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Store::open(dir.path()).unwrap();
        db.0.execute_batch("INSERT INTO folders VALUES('a','INBOX',1),('b','INBOX',1),('a','Trash',2),('a','Archive',5);
        INSERT INTO roles VALUES('a','trash','Trash');
        INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES('a','INBOX',1,1,1,'A','','same','',1,1,1),('b','INBOX',1,1,1,'A','','same','',1,1,1),('a','INBOX',1,2,1,'A','','same','',1,1,1);").unwrap();
        let tag = db.tag(None, "发票", 0, 0).unwrap();
        db.apply_tag(&[1], tag, true).unwrap();
        db.priority(&[1], 1).unwrap();
        db.schedule(1, 100, 10).unwrap();
        assert!(db.schedule(1, 5, 10).is_err());
        db.0.execute(
            "UPDATE messages SET folder='Trash',validity=2 WHERE key=1",
            [],
        )
        .unwrap();
        assert!(db.claim_reminders(110).unwrap().is_empty());
        db.0.execute(
            "UPDATE messages SET folder='Archive',validity=5 WHERE key=1",
            [],
        )
        .unwrap();
        drop(db);
        let mut db = Store::open(dir.path()).unwrap();
        assert_eq!(db.claim_reminders(200).unwrap()[0].key, 1);
        drop(db);
        let mut db = Store::open(dir.path()).unwrap();
        assert!(db.claim_reminders(200).unwrap().is_empty());
        db.schedule(1, 300, 250).unwrap();
        db.prune("a", "Archive", 5, &Default::default()).unwrap();
        assert!(db.claim_reminders(310).unwrap()[0].missing);
        assert!(db.relink(1, 2).is_err());
        db.relink(1, 3).unwrap();
        db.finish_reminder(3, true).unwrap();
        let row = db
            .index()
            .unwrap()
            .into_iter()
            .find(|r| r.key == 3)
            .unwrap();
        assert_eq!(row.tags, [tag]);
        assert_eq!(row.priority, 1);
        assert!(db.claim_reminders(400).unwrap().is_empty());
        db.finish_reminder(3, false).unwrap();
        assert!(db.reminders().unwrap().is_empty());
    }
    #[test]
    fn local_sent_reminder_survives_restart_and_excludes_drafts() {
        let root = tempfile::tempdir().unwrap();
        let db = Store::open(root.path()).unwrap();
        db.0.execute_batch("INSERT INTO letters(id,account,content,updated,wire,copy) VALUES('sent','a','{}',1,X'6162','pending'),('draft','a','{}',1,NULL,'none');").unwrap();
        assert!(db.sent_target("draft").is_err());
        let target = db.sent_target("sent").unwrap();
        db.schedule(target, 10, 0).unwrap();
        drop(db);
        let mut db = Store::open(root.path()).unwrap();
        assert_eq!(db.claim_reminders(15).unwrap()[0].key, target);
        assert_eq!(
            db.sent_source(target).unwrap(),
            ("a".into(), b"ab".to_vec())
        );
        assert!(db.claim_reminders(16).unwrap().is_empty());
        db.finish_reminder(target, true).unwrap();
        assert_eq!(db.usage("a").unwrap().reminders, 0);
        db.finish_reminder(target, false).unwrap();
        assert!(db.reminders().unwrap().is_empty());
    }

    #[test]
    fn cancelled_exit_preserves_remaining_time_and_recovery_hold() {
        let dir = tempfile::tempdir().unwrap();
        let db = Store::open(dir.path()).unwrap();
        db.0.execute_batch("INSERT INTO letters(id,account,content,updated,hold_until) VALUES('a','x','{}',0,10000),('b','x','{}',0,-1);").unwrap();
        db.pause_holds(3000).unwrap();
        db.pause_holds(5000).unwrap();
        db.resume_holds(20000).unwrap();
        let holds = db.holds().unwrap();
        assert!(holds.contains(&("a".into(), 27000)));
        assert!(holds.contains(&("b".into(), -1)));
    }
}
