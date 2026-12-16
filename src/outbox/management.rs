use super::*;

pub struct Entry {
    pub id: String,
    pub account: String,
    pub subject: String,
    pub draft: bool,
    pub hold: Option<i64>,
    pub copy: String,
    pub recipients: Vec<(String, String, Option<u16>, u32)>,
}

pub enum Decision {
    Confirm,
    Resend,
    Retry,
    Cancel,
}

impl Entry {
    pub fn pending(&self) -> bool {
        self.recipients
            .iter()
            .any(|r| !matches!(r.1.as_str(), "submitted" | "cancelled"))
    }
}

impl Store {
    pub fn entries(&self) -> Result<Vec<Entry>> {
        let mut query = self.0.prepare(
            "SELECT id,account,json_extract(content,'$.subject'),wire IS NULL,hold_until,copy
            FROM letters ORDER BY updated DESC",
        )?;
        let mut members = self.0.prepare(
            "SELECT address,state,code,attempts FROM recipients WHERE letter=?1 ORDER BY rowid",
        )?;
        let rows = query.query_map([], |row| {
            let id: String = row.get(0)?;
            let recipients = members
                .query_map([&id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Entry {
                id,
                account: row.get(1)?,
                subject: row.get(2)?,
                draft: row.get(3)?,
                hold: row.get(4)?,
                copy: row.get(5)?,
                recipients,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn decide(&mut self, id: &str, address: &str, action: Decision) -> Result<()> {
        let (old, new) = match action {
            Decision::Confirm => ("unknown", "submitted"),
            Decision::Resend => ("unknown", "queued"),
            Decision::Retry => ("failed", "queued"),
            Decision::Cancel => ("failed", "cancelled"),
        };
        let tx = self.0.transaction()?;
        if tx.execute("UPDATE recipients SET state=?1,due=0,attempts=CASE WHEN ?1='queued' THEN 0 ELSE attempts END,
            code=NULL WHERE letter=?2 AND address=?3 AND (state=?4 OR (?1='cancelled' AND state='queued'))",
            params![new,id,address,old])?!=1{return Err(Error::Conflict);}
        if new == "submitted" {
            tx.execute(
                "UPDATE letters SET copy='pending' WHERE id=?1 AND copy='none'",
                [id],
            )?;
        }
        tx.execute("DELETE FROM letters WHERE id=?1 AND NOT EXISTS(SELECT 1 FROM recipients WHERE letter=?1 AND state!='cancelled')",[id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn holds(&self) -> Result<Vec<(String, i64)>> {
        let mut query = self
            .0
            .prepare("SELECT id,hold_until FROM letters WHERE hold_until IS NOT NULL")?;
        Ok(query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn release(&self, id: &str) -> Result<()> {
        self.0
            .execute("UPDATE letters SET hold_until=NULL WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn undo(&mut self, id: &str) -> Result<Draft> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let target = Self::undo_in(&tx, id)?;
        tx.commit()?;
        self.draft(&target)
    }

    // Only this exit prompt owns deadlines below -1. Recovery holds require a separate decision.
    pub fn release_paused(&self) -> Result<()> {
        self.0.execute(
            "UPDATE letters SET hold_until=NULL WHERE hold_until<=-2",
            [],
        )?;
        Ok(())
    }

    pub fn undo_paused(&mut self) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let ids = tx
            .prepare("SELECT id FROM letters WHERE hold_until<=-2 ORDER BY rowid")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            Self::undo_in(&tx, &id)?;
        }
        tx.commit()?;
        Ok(())
    }

    fn undo_in(tx: &rusqlite::Transaction<'_>, id: &str) -> Result<String> {
        let json:String=tx.query_row("SELECT content FROM letters WHERE id=?1 AND wire IS NOT NULL
            AND NOT EXISTS(SELECT 1 FROM recipients WHERE letter=?1 AND state IN ('sending','finishing'))",[id],|row|row.get(0))
            .optional()?.ok_or(Error::Conflict)?;
        let mut content: Content = serde_json::from_str(&json).map_err(|_| Error::Storage)?;
        let keep=tx.prepare("SELECT lower(address) FROM recipients WHERE letter=?1 AND state IN ('queued','failed')")?
            .query_map([id],|row|row.get::<_,String>(0))?.collect::<rusqlite::Result<HashSet<_>>>()?;
        if keep.is_empty() {
            return Err(Error::Conflict);
        }
        let total: i64 = tx.query_row(
            "SELECT count(*) FROM recipients WHERE letter=?1",
            [id],
            |row| row.get(0),
        )?;
        let target = if total == keep.len() as i64 {
            tx.execute(
                "UPDATE letters SET wire=NULL,hold_until=NULL WHERE id=?1",
                [id],
            )?;
            tx.execute("DELETE FROM recipients WHERE letter=?1", [id])?;
            id.to_owned()
        } else {
            // A second draft must not reuse the original Message-ID or include an ambiguous recipient.
            for field in [&mut content.to, &mut content.cc, &mut content.bcc] {
                *field = addresses(field)?
                    .into_iter()
                    .filter(|m| keep.contains(&m.email.to_string().to_ascii_lowercase()))
                    .map(|m| m.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
            }
            let new = Uuid::new_v4().to_string();
            let content = serde_json::to_string(&content).map_err(|_| Error::Storage)?;
            tx.execute("INSERT INTO letters(id,account,content,updated) SELECT ?1,account,?2,?3 FROM letters WHERE id=?4",
                params![new,content,now(),id])?;
            tx.execute(
                "INSERT INTO files SELECT ?1,ordinal,name,data FROM files WHERE letter=?2",
                params![new, id],
            )?;
            tx.execute("UPDATE recipients SET state='cancelled' WHERE letter=?1 AND state IN ('queued','failed')",[id])?;
            tx.execute("UPDATE letters SET hold_until=NULL WHERE id=?1", [id])?;
            new
        };
        Ok(target)
    }

    pub fn sent(&self, id: &str) -> Result<Vec<u8>> {
        Ok(self.0.query_row(
            "SELECT wire FROM letters WHERE id=?1 AND copy!='none'",
            [id],
            |r| r.get(0),
        )?)
    }

    pub fn save_copy(
        &self,
        account: &str,
        append: impl FnOnce(&[u8]) -> Result<()>,
    ) -> Result<bool> {
        let Some(id)=self.0.query_row("SELECT id FROM letters WHERE account=?1 AND copy='pending' AND retry_copy<=?2 LIMIT 1",
            params![account,now()],|r|r.get::<_,String>(0)).optional()? else{return Ok(false);};
        let wire = self.sent(&id)?;
        if self.0.execute(
            "UPDATE letters SET copy='appending' WHERE id=?1 AND copy='pending'",
            [&id],
        )? != 1
        {
            return Ok(false);
        }
        let result = append(&wire);
        let state = match result {
            Ok(()) => "saved",
            Err(Error::Conflict) => "uncertain",
            Err(_) => "pending",
        };
        self.0.execute(
            "UPDATE letters SET copy=?1,retry_copy=?2 WHERE id=?3",
            params![state, now() + 60, id],
        )?;
        result.map(|_| true)
    }
}
