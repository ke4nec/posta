use crate::{
    diagnostics,
    outbox::{Error, Result, Store},
};
use mail_parser::{Message, MessageParser, PartType};
use rusqlite::{TransactionBehavior, params};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    Body,
    Attachments,
}

#[derive(Clone, Copy, Default)]
pub struct Selection {
    pub body: bool,
    pub attachments: bool,
    pub logs: bool,
}

#[derive(Default)]
pub struct Sizes {
    pub body: i64,
    pub attachments: i64,
    pub logs: i64,
}

// Keep all boundaries and MIME headers so retained parts still decode with their
// original charset, transfer encoding and attachment order.
fn remove_payload(raw: &[u8], mail: &Message<'_>, remove: Missing) -> Result<Vec<u8>> {
    let mut file_parts = vec![false; mail.parts.len()];
    for &index in &mail.attachments {
        file_parts[index as usize] = true;
    }
    let mut kept = Vec::new();
    let mut start = 0;
    for (index, part) in mail.parts.iter().enumerate() {
        if matches!(part.body, PartType::Multipart(_)) {
            continue;
        }
        let is_file = file_parts[index];
        if is_file != (remove == Missing::Attachments) {
            continue;
        }
        let from = part.offset_body as usize;
        let to = part.offset_end as usize;
        if from < start || to < from || to > raw.len() {
            return Err(Error::Invalid);
        }
        kept.extend_from_slice(&raw[start..from]);
        start = to;
    }
    kept.extend_from_slice(&raw[start..]);
    let check = MessageParser::default()
        .parse(&kept)
        .ok_or(Error::Invalid)?;
    if check.parts.len() != mail.parts.len() || check.attachments != mail.attachments {
        return Err(Error::Invalid);
    }
    for (index, (before, after)) in mail.parts.iter().zip(&check.parts).enumerate() {
        if matches!(before.body, PartType::Multipart(_)) {
            continue;
        }
        let removed = file_parts[index] == (remove == Missing::Attachments);
        if (removed && !after.contents().is_empty())
            || (!removed && before.contents() != after.contents())
        {
            return Err(Error::Invalid);
        }
    }
    Ok(kept)
}

impl Store {
    #[cfg(test)]
    pub fn read_mail(
        &self,
        key: i64,
        profile: &crate::account::Account,
        secret: Option<&str>,
        complete: bool,
    ) -> Result<crate::mail::Letter> {
        self.read_mail_cancelable(key, profile, secret, complete, None)
    }

    pub(crate) fn read_mail_cancelable(
        &self,
        key: i64,
        profile: &crate::account::Account,
        secret: Option<&str>,
        complete: bool,
        cancel: Option<&crate::account::SocketCancel>,
    ) -> Result<crate::mail::Letter> {
        use rusqlite::OptionalExtension;
        if cancel.is_some_and(crate::account::SocketCancel::is_cancelled) {
            return Err(Error::Canceled);
        }
        if !complete {
            let cached: Option<(Vec<u8>, bool, String)> = self.0.query_row(
                "SELECT p.mime,p.body_only,p.embedded FROM partial_cache p JOIN messages m ON m.key=p.message
                 WHERE m.key=?1 AND m.account=?2",
                params![key,profile.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            ).optional()?;
            if let Some((mime, body_only, embedded)) = cached {
                let mut letter = crate::mail::parse(&mime).map_err(|_| Error::Invalid)?;
                // The HTML references are gone after removing the body. Keep the
                // original attachment positions for contact downloads.
                if !body_only {
                    let hidden: std::collections::HashSet<usize> =
                        serde_json::from_str(&embedded).map_err(|_| Error::Storage)?;
                    letter.attachments = letter
                        .attachments
                        .into_iter()
                        .enumerate()
                        .filter_map(|(index, file)| (!hidden.contains(&index)).then_some(file))
                        .collect();
                }
                letter.raw = Default::default();
                letter.missing = Some(if body_only {
                    letter.attachments.clear();
                    Missing::Attachments
                } else {
                    Missing::Body
                });
                return Ok(letter);
            }
        }
        let raw = self.fetch_body_cancelable(key, profile, secret, cancel)?;
        crate::mail::parse(&raw).map_err(|_| Error::Invalid)
    }

    pub fn cached_files(&self, key: i64, account: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.0.query_row(
            "SELECT coalesce(m.body,p.mime) FROM messages m
             LEFT JOIN partial_cache p ON p.message=m.key AND p.body_only=0
             WHERE m.key=?1 AND m.account=?2",
            params![key, account],
            |r| r.get(0),
        )?)
    }

    pub fn cache_sizes(&self, account: &str) -> Result<Sizes> {
        let mut sizes = Sizes {
            logs: diagnostics::log_bytes(self.root())?,
            ..Default::default()
        };
        let mut query = self.0.prepare(
            "SELECT m.body,p.body_only,r.bytes FROM recoverable_imap r JOIN messages m ON m.key=r.key
             LEFT JOIN partial_cache p ON p.message=m.key WHERE r.account=?1"
        )?;
        let mut rows = query.query([account])?;
        while let Some(row) = rows.next()? {
            let bytes: i64 = row.get(2)?;
            match row.get::<_, Option<bool>>(1)? {
                Some(true) => sizes.body += bytes,
                Some(false) => sizes.attachments += bytes,
                None => {
                    let raw = row.get_ref(0)?.as_blob().map_err(|_| Error::Storage)?;
                    let files = MessageParser::default()
                        .parse(raw)
                        .map(|mail| {
                            mail.attachments()
                                .map(|part| {
                                    i64::from(part.offset_end.saturating_sub(part.offset_body))
                                })
                                .sum::<i64>()
                        })
                        .unwrap_or(0)
                        .min(bytes);
                    sizes.attachments += files;
                    sizes.body += bytes - files;
                }
            }
        }
        Ok(sizes)
    }

    pub fn clear_cache(&mut self, account: &str, selected: Selection) -> Result<()> {
        if selected.body || selected.attachments {
            self.clear_mail_cache(account, selected)?;
        }
        if selected.logs {
            diagnostics::clear_logs(self.root())?;
        }
        Ok(())
    }

    fn clear_mail_cache(&mut self, account: &str, selected: Selection) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Snapshot just the keys. Re-evaluating the view after clearing a body
        // would lose the record before its partial replacement was inserted.
        let keys = tx
            .prepare("SELECT key FROM recoverable_imap WHERE account=?1")?
            .query_map([account], |row| row.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut changed = false;
        for key in keys {
            let mut retained = None;
            let mut embedded = Vec::new();
            if !selected.body || !selected.attachments {
                let (raw, body_only): (Option<Vec<u8>>, Option<bool>) = tx.query_row(
                    "SELECT m.body,p.body_only FROM messages m LEFT JOIN partial_cache p ON p.message=m.key WHERE m.key=?1",
                    [key], |row| Ok((row.get(0)?, row.get(1)?)))?;
                if let Some(body_only) = body_only {
                    if body_only != selected.body {
                        continue;
                    }
                } else if let Some(raw) = raw {
                    let mail = MessageParser::default().parse(&raw).ok_or(Error::Invalid)?;
                    if mail.attachments.is_empty() {
                        if !selected.body {
                            continue;
                        }
                    } else {
                        let remove = if selected.body {
                            Missing::Body
                        } else {
                            Missing::Attachments
                        };
                        if selected.body {
                            embedded = crate::mail::embedded_parts(&mail);
                        }
                        retained = Some(remove_payload(&raw, &mail, remove)?);
                    }
                }
            }
            if selected.body {
                tx.execute(
                    "UPDATE search_content SET body=NULL WHERE message=?1",
                    [key],
                )?;
            }
            tx.execute("UPDATE messages SET body=NULL,preview=CASE WHEN ?2 THEN '' ELSE preview END WHERE key=?1",
                params![key, selected.body])?;
            tx.execute("DELETE FROM partial_cache WHERE message=?1", [key])?;
            if let Some(mime) = retained {
                tx.execute(
                    "INSERT INTO partial_cache(message,body_only,mime,embedded) VALUES(?1,?2,?3,?4)",
                    params![key, !selected.body, mime, serde_json::to_string(&embedded).map_err(|_| Error::Storage)?],
                )?;
            }
            changed = true;
        }
        tx.commit()?;
        if changed {
            self.0
                .execute_batch("PRAGMA wal_checkpoint(PASSIVE); VACUUM;")?;
        }
        Ok(())
    }
}

/// The preview directory is shared by all accounts. Clean it at startup, outside account cleanup.
/// Files currently locked open by an external viewer are skipped.
pub fn clear_preview(root: &Path) {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    let cache = root.join("cache");
    let dir = cache.join("preview");
    for path in [&cache, &dir] {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return;
        };
        if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return;
        }
    }
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(meta) = std::fs::symlink_metadata(&path)
            && meta.is_file()
            && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selective_cleanup_reopens_offline_and_preserves_file_metadata_and_search() {
        for body in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let mut db = Store::open(root).unwrap();
            let mut account = crate::account::Account::preset("a@example.org");
            account.id = "a".into();
            account.paused = true;
            let raw = include_bytes!("../assets/mail/ride.eml").as_slice();
            let source = crate::mail::parse(raw).unwrap();
            db.0.execute_batch("INSERT INTO folders VALUES ('a','INBOX',1);")
                .unwrap();
            db.0.execute("INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
                VALUES (1,'a','INBOX',1,1,1,'','','subject','preview',0,1,1,?1)", [raw]).unwrap();
            db.reindex(Some("a")).unwrap();
            let before = db.cache_sizes("a").unwrap();
            assert!(before.body > 0 && before.attachments > 0);
            assert_eq!(before.body + before.attachments, raw.len() as i64);
            let selected = Selection {
                body,
                attachments: !body,
                logs: false,
            };
            db.clear_cache("a", selected).unwrap();
            drop(db);
            let mut db = Store::open(root).unwrap();
            db.clear_cache("a", selected).unwrap();
            db.reindex(Some("a")).unwrap();
            let mail = db.read_mail(1, &account, None, false).unwrap();
            assert!(mail.raw.is_empty());
            let record = db.index().unwrap().pop().unwrap();
            assert_eq!(record.cached, !body);
            assert_eq!(record.files_cached, body);
            assert_eq!(
                record.files.last().unwrap().bytes,
                source.attachments[0].data.len()
            );
            assert_eq!(record.bytes, Some(raw.len() as u64));
            let text: Option<String> =
                db.0.query_row("SELECT body FROM search_content WHERE message=1", [], |r| {
                    r.get(0)
                })
                .unwrap();
            let available = db.cached_files(1, "a").unwrap();
            if body {
                assert!(text.is_none() && record.preview.is_empty());
                assert_eq!(mail.missing, Some(Missing::Body));
                assert_eq!(
                    mail.attachments.last().unwrap().data,
                    source.attachments[0].data
                );
                let files = crate::mail::parse(&available.unwrap()).unwrap();
                let pdf = files.attachments.last().unwrap();
                let saved = pdf.save(root, &Default::default()).unwrap();
                assert_eq!(
                    std::fs::read(saved).unwrap(),
                    source.attachments[0].data.as_ref()
                );
            } else {
                assert!(!text.unwrap().is_empty());
                assert_eq!(mail.missing, Some(Missing::Attachments));
                assert_eq!(mail.plain, source.plain);
                assert!(mail.attachments.is_empty() && available.is_none());
            }
            assert!(matches!(
                db.read_mail(1, &account, None, true),
                Err(Error::Paused)
            ));
            assert!(db.usage("a").unwrap().cache > 0);
            db.0.execute("UPDATE messages SET body=?1 WHERE key=1", [raw])
                .unwrap();
            assert_eq!(
                db.read_mail(1, &account, None, false).unwrap().raw.as_ref(),
                raw
            );
            db.clear_cache("a", selected).unwrap();
            db.clear_cache(
                "a",
                Selection {
                    body: !body,
                    attachments: body,
                    logs: false,
                },
            )
            .unwrap();
            assert_eq!(db.usage("a").unwrap().cache, 0);
        }
    }

    #[test]
    fn retained_mime_preserves_unselected_parts_and_attachment_order() {
        for raw in [include_bytes!("../assets/mail/ride.eml").as_slice(),
            b"From: A <a@example.org>\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nprivate body\r\n--x\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=note.txt\r\n\r\nfile contents\r\n--x--\r\n"] {
            let mail = MessageParser::default().parse(raw).unwrap();
            assert!(mail.attachment_count() > 0);
            let body = remove_payload(raw, &mail, Missing::Attachments).unwrap();
            let files = remove_payload(raw, &mail, Missing::Body).unwrap();
            assert!(body.len() < raw.len() && files.len() < raw.len());
            let body = MessageParser::default().parse(&body).unwrap();
            let files = MessageParser::default().parse(&files).unwrap();
            assert_eq!(body.body_text(0), mail.body_text(0));
            assert!(body.attachments().all(|part| part.contents().is_empty()));
            assert!(files.body_text(0).is_none_or(|s| s.trim().is_empty()));
            assert!(files.attachments().zip(mail.attachments()).all(|(a,b)| a.contents()==b.contents()));
        }
    }

    #[test]
    fn account_cache_clear_preserves_shared_previews_until_startup_cleanup() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        clear_preview(root);

        let preview = root.join("cache").join("preview");
        std::fs::create_dir_all(&preview).unwrap();
        let first = preview.join("report.pdf");
        let second = preview.join("report (1).pdf");
        let sibling = root.join("cache").join("keep.txt");
        std::fs::write(&first, b"one").unwrap();
        std::fs::write(&second, b"two").unwrap();
        std::fs::write(&sibling, b"keep").unwrap();

        let mut db = Store::open(root).unwrap();
        db.clear_cache(
            "a",
            Selection {
                body: true,
                attachments: false,
                logs: false,
            },
        )
        .unwrap();
        assert!(first.exists() && second.exists());

        db.clear_cache(
            "a",
            Selection {
                body: false,
                attachments: true,
                logs: false,
            },
        )
        .unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(std::fs::read(&second).unwrap(), b"two");

        let viewer = std::fs::File::options()
            .read(true)
            .share_mode(0)
            .open(&first)
            .unwrap();
        clear_preview(root);
        assert!(first.exists() && !second.exists() && sibling.exists());
        drop(viewer);
        clear_preview(root);
        assert!(!first.exists() && sibling.exists());
    }
}
