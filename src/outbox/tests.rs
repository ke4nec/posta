use super::{smtp::Smtp, *};
use std::io::{BufReader, Cursor, Read, Write};

pub(crate) struct Server {
    responses: Cursor<Vec<u8>>,
    pub(crate) wire: Vec<u8>,
}

impl Read for Server {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.responses.read(buf)
    }
}

impl Write for Server {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.wire.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(crate) fn smtp(responses: &[u16]) -> Smtp<Server> {
    let replies: String = responses
        .iter()
        .map(|status| format!("{status} test\r\n"))
        .collect();
    Smtp(BufReader::new(Server {
        responses: Cursor::new(replies.into_bytes()),
        wire: Vec::new(),
    }))
}

fn draft() -> Draft {
    Draft {
        content: Content {
            account: "work".into(),
            from: "me@example.com".into(),
            to: "A <a@example.com>; b@example.com".into(),
            bcc: "c@example.com".into(),
            body: "hello\r\n.test".into(),
            subject: "发票".into(),
            ..Content::default()
        },
        ..Draft::default()
    }
}

#[test]
fn quoted_recipient_separators_and_invalid_parts_survive_draft_editing() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let mut letter = draft();
    letter.content.to =
        "\"陈, 霞\" <chen@example.org>；\"A\\\"; B\" <b@example.org>\r\nc@example.org".into();
    letter.content.cc = "other@example.org".into();
    letter.content.bcc = "secret@example.org".into();
    let (recipients, wire) = letter.prepare().unwrap();
    assert_eq!(
        recipients,
        [
            "chen@example.org",
            "b@example.org",
            "c@example.org",
            "other@example.org",
            "secret@example.org",
        ]
    );
    let message = String::from_utf8_lossy(&wire);
    let headers = message.split_once("\r\n\r\n").unwrap().0.to_lowercase();
    assert!(!headers.contains("secret@example.org"));
    assert!(!headers.contains("\nbcc:"));
    db.save(&letter, None).unwrap();
    for invalid in [
        "good@example.org, broken@, other@example.org",
        "\"open, good@example.org",
        "\"line\nbreak\" <user@example.org>",
        "good@example.org trailing",
        "; ， ;",
    ] {
        letter.content.cc = invalid.into();
        assert!(
            matches!(db.save(&letter, Some(0)), Err(Error::Invalid)),
            "{invalid:?}"
        );
        assert_eq!(
            db.draft(&letter.id).unwrap().content.cc,
            "other@example.org"
        );
    }
}

#[test]
fn unwritable_diagnostics_do_not_change_recipient_results() {
    let dir = tempfile::tempdir().unwrap();
    let draft = draft();
    let mut store = Store::open(dir.path()).unwrap();
    store.save(&draft, Some(0)).unwrap();
    std::fs::write(dir.path().join("cache"), b"unavailable").unwrap();
    let mut server = smtp(&[250, 550, 451, 250, 354, 250]);
    store
        .submit(&mut server, &draft.id, "work", 100, None)
        .unwrap();
    let states = store
        .0
        .prepare("SELECT state FROM recipients ORDER BY rowid")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(states, ["failed", "queued", "submitted"]);
}

#[test]
fn mixed_results_survive_restart_and_only_retry_definite_failures() {
    for (last, expected) in [
        (Some(250), "submitted"),
        (Some(451), "queued"),
        (Some(550), "failed"),
        (None, "unknown"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let draft = draft();
        let mut store = Store::open(dir.path()).unwrap();
        store.save(&draft, Some(0)).unwrap();
        assert_eq!(store.save(&draft, Some(0)), Err(Error::Conflict));
        let mut codes = vec![250, 250, 451, 550, 354];
        codes.extend(last);
        let mut server = smtp(&codes);
        store
            .submit(&mut server, &draft.id, "work", 100, None)
            .unwrap();
        let log =
            std::fs::read_to_string(dir.path().join("cache").join(crate::diagnostics::LOGS[0]))
                .unwrap();
        let rows: Vec<serde_json::Value> = log
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(rows[0]["phase"], "RcptTo");
        assert_eq!(rows[0]["status"], 451);
        assert_eq!(rows[1]["status"], 550);
        assert!(!log.contains("example.com") && !log.contains("发票"));
        if last == Some(250) {
            assert_eq!(rows.len(), 2);
        } else {
            assert_eq!(rows[2]["phase"], "FinalReply");
            assert_eq!(rows[2]["status"], serde_json::json!(last));
        }
        let data = String::from_utf8_lossy(&server.0.get_ref().wire);
        assert!(data.contains("RCPT TO:<c@example.com>"));
        assert!(
            !data
                .split("DATA\r\n")
                .nth(1)
                .unwrap()
                .contains("c@example.com")
        );
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        store.recover().unwrap();
        let states = store
            .0
            .prepare("SELECT state FROM recipients ORDER BY rowid")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(states, [expected, "queued", "failed"]);
        assert!(store.ready("work", 102).unwrap().is_none());
        assert!(store.ready("personal", 200).unwrap().is_none());
        let mut server = smtp(&[250, 550, 550]);
        store
            .submit(&mut server, &draft.id, "work", 200, None)
            .unwrap();
        let sent = String::from_utf8_lossy(&server.0.get_ref().wire);
        assert_eq!(
            sent.contains("RCPT TO:<a@example.com>"),
            expected == "queued"
        );
        assert!(sent.contains("RCPT TO:<b@example.com>"));
        assert!(!sent.contains("RCPT TO:<c@example.com>"));
        assert!(!sent.contains("DATA"));
    }
}

#[test]
fn attachments_reopen_after_source_removal_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let mut d = draft();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, b"report").unwrap();
    d.files
        .push(Attachment::new("a.txt", std::fs::read(&path).unwrap()));
    let mut store = Store::open(dir.path()).unwrap();
    store.save(&d, None).unwrap();
    std::fs::remove_file(path).unwrap();
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    let restored = store.draft(&d.id).unwrap();
    assert_eq!(&*restored.files[0].data, b"report");
    store.save(&restored, Some(10)).unwrap();
    assert!(store.ready("work", now()).unwrap().is_none());
    store.recover().unwrap();
    assert!(store.ready("work", now() + 60).unwrap().is_none());
    let undone = store.undo(&d.id).unwrap();
    assert_eq!(&*undone.files[0].data, b"report");
    store.discard(&d.id).unwrap();
    assert!(store.draft(&d.id).is_err());
}

#[test]
fn retry_budget_survives_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let d = draft();
    Store::open(dir.path()).unwrap().save(&d, Some(0)).unwrap();
    for i in 0..4 {
        let mut store = Store::open(dir.path()).unwrap();
        store.recover().unwrap();
        let at = i * 100;
        assert!(store.ready("work", at).unwrap().is_some());
        store
            .submit(&mut smtp(&[250, 451, 451, 451]), &d.id, "work", at, None)
            .unwrap();
    }
    let mut store = Store::open(dir.path()).unwrap();
    store.recover().unwrap();
    assert!(store.ready("work", 10000).unwrap().is_none());
}

#[test]
fn invalid_mail_response_never_starts_data() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let draft = draft();
    store.save(&draft, Some(0)).unwrap();
    let mut server = smtp(&[354]);
    assert_eq!(
        store.submit(&mut server, &draft.id, "work", 100, None),
        Err(Error::Rejected)
    );
    assert!(!String::from_utf8_lossy(&server.0.get_ref().wire).contains("Subject:"));
    assert!(store.ready("work", 200).unwrap().is_some());
}

#[test]
fn partial_undo_and_copy_failure_never_requeue_confirmed_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let draft = draft();
    store.save(&draft, Some(0)).unwrap();
    store
        .submit(
            &mut smtp(&[250, 250, 451, 550, 354]),
            &draft.id,
            "work",
            100,
            None,
        )
        .unwrap();
    assert_eq!(
        store.decide(&draft.id, "a@example.com", Decision::Retry),
        Err(Error::Conflict)
    );
    let returned = store.undo(&draft.id).unwrap();
    assert_ne!(returned.id, draft.id);
    assert_eq!(returned.content.to, "b@example.com");
    assert_eq!(returned.content.bcc, "c@example.com");
    store
        .decide(&draft.id, "a@example.com", Decision::Confirm)
        .unwrap();
    assert_eq!(
        store.save_copy("work", |wire| {
            assert!(!wire.is_empty());
            Err(Error::Network)
        }),
        Err(Error::Network)
    );
    store.recover().unwrap();
    assert!(store.ready("work", i64::MAX).unwrap().is_none());
    store.retry_copy(&draft.id).unwrap();
    assert_eq!(store.retry_copy(&draft.id), Err(Error::Conflict));
    assert!(store.ready("work", i64::MAX).unwrap().is_none());
    assert!(store.save_copy("work", |_| Ok(())).unwrap());
    assert!(!store.save_copy("work", |_| panic!()).unwrap());
}

#[test]
fn crash_before_and_after_data_boundary_only_holds_accepted_addresses() {
    let dir = tempfile::tempdir().unwrap();
    let d = draft();
    {
        let mut store = Store::open(dir.path()).unwrap();
        store.save(&d, Some(0)).unwrap();
        store.0.execute("UPDATE recipients SET state=CASE address WHEN 'a@example.com' THEN 'finishing' WHEN 'b@example.com' THEN 'sending' ELSE 'failed' END",[]).unwrap();
    }
    let mut store = Store::open(dir.path()).unwrap();
    store.recover().unwrap();
    let entry = store.entries().unwrap().pop().unwrap();
    assert_eq!(
        entry
            .recipients
            .iter()
            .map(|r| r.state.as_str())
            .collect::<Vec<_>>(),
        ["unknown", "queued", "failed"]
    );
    let mut server = smtp(&[250, 250, 354, 250]);
    store.submit(&mut server, &d.id, "work", 100, None).unwrap();
    let commands = String::from_utf8_lossy(&server.0.get_ref().wire);
    assert_eq!(commands.matches("RCPT TO").count(), 1);
    assert!(commands.contains("RCPT TO:<b@example.com>"));
}

#[test]
fn outbox_changes_only_definite_failures_and_rechecks_in_flight_addresses() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let draft = draft();
    db.save(&draft, Some(0)).unwrap();
    db.submit(
        &mut smtp(&[250, 250, 451, 550, 354, 250]),
        &draft.id,
        "work",
        100,
        None,
    )
    .unwrap();
    db.retry_failed(&draft.id).unwrap();
    let mut next = smtp(&[250, 250, 354]);
    db.submit(&mut next, &draft.id, "work", 101, None).unwrap();
    let commands = String::from_utf8_lossy(&next.0.get_ref().wire);
    assert_eq!(commands.matches("RCPT TO:").count(), 1);
    assert!(commands.contains("RCPT TO:<c@example.com>"));
    assert!(
        !commands
            .split("DATA\r\n")
            .nth(1)
            .unwrap()
            .contains("c@example.com")
    );
    db.0.execute(
        "UPDATE recipients SET state='sending' WHERE address='b@example.com'",
        [],
    )
    .unwrap();
    assert_eq!(db.cancel_pending(&draft.id, None), Err(Error::Conflict));
    assert_eq!(db.retry_failed(&draft.id), Err(Error::Conflict));
    db.recover().unwrap();
    db.cancel_pending(&draft.id, None).unwrap();
    let task = db.entries().unwrap().pop().unwrap();
    assert_eq!(task.recipients[0].state, "submitted");
    assert_eq!(task.recipients[1].state, "cancelled");
    assert_eq!(task.recipients[2].state, "unknown");
    assert_eq!(db.pending_letters().unwrap(), 1);
    db.decide(&draft.id, "c@example.com", Decision::Confirm)
        .unwrap();
    assert_eq!(db.pending_letters().unwrap(), 0);
    assert!(db.sent(&draft.id).is_ok());
    assert!(db.ready("work", i64::MAX).unwrap().is_none());
}

#[test]
fn outbox_undo_after_single_cancellation_retains_only_the_filtered_draft() {
    let root = tempfile::tempdir().unwrap();
    let mut db = Store::open(root.path()).unwrap();
    let mut d = draft();
    d.files
        .push(Attachment::new("work.txt", b"report".to_vec()));
    db.save(&d, Some(60)).unwrap();
    db.cancel_pending(&d.id, Some("b@example.com")).unwrap();
    assert_eq!(
        db.cancel_pending(&d.id, Some("b@example.com")),
        Err(Error::Conflict)
    );
    let filtered = db.undo(&d.id).unwrap();
    assert_eq!(filtered.content.to, "A <a@example.com>");
    assert_eq!(filtered.content.bcc, "c@example.com");
    assert_eq!(&*filtered.files[0].data, b"report");
    assert_eq!(db.entries().unwrap().len(), 1);
    assert_eq!(
        db.0.query_row("SELECT count(*) FROM files", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert!(db.holds().unwrap().is_empty());
}

#[test]
fn clean_exit_keeps_expired_offline_letters_ready_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let mut db = Store::open(root.path()).unwrap();
    let expired = draft();
    let active = draft();
    db.save(&expired, Some(1)).unwrap();
    let deadline = db.holds().unwrap()[0].1;
    db.save(&active, Some(60)).unwrap();
    assert_eq!(db.pause_holds(deadline).unwrap(), 1);
    assert_eq!(db.ready("work", now()).unwrap(), Some(expired.id.clone()));
    assert_eq!(db.holds().unwrap().len(), 1);
    drop(db);
    let mut reopened = Store::open(root.path()).unwrap();
    reopened.recover().unwrap();
    assert_eq!(reopened.ready("work", now()).unwrap(), Some(expired.id));
    assert_eq!(reopened.holds().unwrap(), vec![(active.id, -1)]);
}

#[test]
fn exit_batch_rolls_back_together_and_skips_the_recovery_queue() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let old = draft();
    db.save(&old, Some(60)).unwrap();
    db.recover().unwrap();
    let first = draft();
    let second = draft();
    db.save(&first, Some(60)).unwrap();
    db.save(&second, Some(60)).unwrap();
    db.pause_holds(millis()).unwrap();
    let before = db.holds().unwrap();
    assert_eq!(before.len(), 3);
    db.0.execute_batch(
        "CREATE TEMP TRIGGER interrupt_undo BEFORE UPDATE OF wire ON letters
        WHEN OLD.rowid=(SELECT max(rowid) FROM letters)
        BEGIN SELECT RAISE(ABORT,'interrupted'); END;",
    )
    .unwrap();
    assert!(db.undo_paused().is_err());
    assert_eq!(db.holds().unwrap(), before);
    assert!(
        db.entries()
            .unwrap()
            .iter()
            .all(|e| e.draft.is_none() && e.pending())
    );
    db.0.execute_batch("DROP TRIGGER interrupt_undo").unwrap();
    db.undo_paused().unwrap();
    assert_eq!(db.holds().unwrap(), vec![(old.id.clone(), -1)]);
    for d in [&first, &second] {
        assert!(db.draft(&d.id).unwrap().content == d.content);
    }
    db.save(&first, Some(60)).unwrap();
    db.pause_holds(millis()).unwrap();
    db.release_paused().unwrap();
    assert_eq!(db.holds().unwrap(), vec![(old.id, -1)]);
}

#[test]
fn buffer_deadline_uses_configured_milliseconds_and_manual_release() {
    let root = tempfile::tempdir().unwrap();
    let mut store = Store::open(root.path()).unwrap();
    for length in [1, 60] {
        let d = draft();
        let before = millis();
        store.save(&d, Some(length)).unwrap();
        let expiry = store.holds().unwrap()[0].1;
        let start = expiry - i64::from(length) * 1000;
        assert!(start >= before && start <= millis());
        assert!(store.ready("work", now()).unwrap().is_none());
        store.release(&d.id).unwrap();
        assert_eq!(store.ready("work", now()).unwrap(), Some(d.id.clone()));
        store.undo(&d.id).unwrap();
    }
    assert_eq!(store.save(&draft(), Some(61)), Err(Error::Invalid));
}

#[test]
fn process_termination_keeps_last_committed_draft_and_isolates_final_delivery() {
    const CHILD: &str = "POSTA_TEST_CRASH_ROOT";
    if let Some(root) = std::env::var_os(CHILD) {
        let mut store = Store::open(Path::new(&root)).unwrap();
        let mut draft = draft();
        draft.content.subject = "saved".into();
        store.save(&draft, None).unwrap();
        draft.id = Uuid::new_v4().to_string();
        store.save(&draft, Some(0)).unwrap();
        store
            .0
            .execute_batch(
                "
            UPDATE recipients SET state=CASE address
              WHEN 'a@example.com' THEN 'finishing'
              WHEN 'b@example.com' THEN 'queued' ELSE 'failed' END;
            BEGIN IMMEDIATE;
            UPDATE letters SET content='{}' WHERE wire IS NULL;
            UPDATE recipients SET state='submitted' WHERE state='finishing';
        ",
            )
            .unwrap();
        // Exit with a live connection and an uncommitted WAL transaction.
        std::process::exit(42);
    }
    let root = tempfile::tempdir().unwrap();
    let status=std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact","outbox::tests::process_termination_keeps_last_committed_draft_and_isolates_final_delivery"])
        .env(CHILD,root.path()).status().unwrap();
    assert_eq!(status.code(), Some(42));
    let mut store = Store::open(root.path()).unwrap();
    store.recover().unwrap();
    let entries = store.entries().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        entries.iter().find(|e| e.draft.is_some()).unwrap().subject,
        "saved"
    );
    let task = entries.iter().find(|e| e.draft.is_none()).unwrap();
    assert_eq!(
        task.recipients
            .iter()
            .map(|r| r.state.as_str())
            .collect::<Vec<_>>(),
        ["unknown", "queued", "failed"]
    );
    let mut smtp = smtp(&[250, 250, 354, 250]);
    store.submit(&mut smtp, &task.id, "work", 0, None).unwrap();
    let wire = String::from_utf8_lossy(&smtp.0.get_ref().wire);
    assert_eq!(wire.matches("RCPT TO:").count(), 1);
    assert!(wire.contains("RCPT TO:<b@example.com>"));
}

const FORWARD_PARTS: &[u8] = concat!(
    "From: sender@example.org\r\nSubject: forward\r\nMIME-Version: 1.0\r\n",
    "Content-Type: multipart/mixed; boundary=fwd\r\n\r\n",
    "--fwd\r\nContent-Type: text/plain\r\n\r\nbody\r\n",
    "--fwd\r\nContent-Type: application/octet-stream\r\n",
    "Content-Disposition: attachment\r\n\r\nunnamed-bin\r\n",
    "--fwd\r\nContent-Type: message/rfc822\r\n\r\nFrom: nested@example.org\r\nSubject: nested\r\n\r\nhi\r\n",
    "--fwd\r\nContent-Type: application/octet-stream\r\n",
    "Content-Disposition: attachment; filename=\"attachment\"\r\n\r\nliteral-bin\r\n",
    "--fwd\r\nContent-Type: application/octet-stream\r\n",
    "Content-Disposition: attachment; filename=\"attachment.eml\"\r\n\r\nliteral-eml\r\n",
    "--fwd\r\nContent-Type: application/octet-stream\r\n",
    "Content-Disposition: attachment; filename=\".eml\"\r\n\r\ndot-eml\r\n",
    "--fwd--\r\n"
)
.as_bytes();

#[test]
fn reopened_forwarded_draft_preserves_unnamed_attachments_and_legacy_rows() {
    let letter = crate::mail::parse(FORWARD_PARTS).unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut db = Store::open(root.path()).unwrap();
    let mut d = draft();
    d.files = letter.attachments.clone();
    db.save(&d, None).unwrap();

    let reopened = db.draft(&d.id).unwrap();
    assert_eq!(reopened.files.len(), 5);
    let safe_names: Vec<_> = reopened.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        safe_names,
        [
            "attachment",
            "attachment.eml",
            "attachment",
            "attachment.eml",
            "eml"
        ]
    );
    let stored_names: Vec<_> = reopened.files.iter().map(Attachment::draft_name).collect();
    assert_eq!(
        stored_names,
        ["", ".eml", "attachment", "attachment.eml", "eml"]
    );
    assert_eq!(
        reopened.files[0].display_name(),
        crate::i18n::label!("mail-attachment")
    );
    assert_eq!(
        reopened.files[1].display_name(),
        crate::i18n::label!("mail-attachment")
    );
    assert_eq!(reopened.files[2].display_name(), "attachment");
    assert_eq!(reopened.files[3].display_name(), "attachment.eml");
    assert_eq!(reopened.files[4].display_name(), "eml");

    let (_, wire) = reopened.prepare().unwrap();
    let sent = mail_parser::MessageParser::default().parse(&wire).unwrap();
    let sent_names: Vec<_> = sent
        .attachments()
        .map(|part| mail_parser::MimeHeaders::attachment_name(part).unwrap_or_default())
        .collect();
    assert_eq!(
        sent_names,
        [
            "attachment",
            "attachment.eml",
            "attachment",
            "attachment.eml",
            "eml"
        ]
    );

    // Legacy draft rows stored literal "attachment" / "attachment.eml" and keep those values.
    db.0.execute(
        "UPDATE files SET name='attachment' WHERE letter=?1 AND ordinal=0",
        [&d.id],
    )
    .unwrap();
    db.0.execute(
        "UPDATE files SET name='attachment.eml' WHERE letter=?1 AND ordinal=1",
        [&d.id],
    )
    .unwrap();
    let legacy = db.draft(&d.id).unwrap();
    assert_eq!(legacy.files[0].display_name(), "attachment");
    assert_eq!(legacy.files[1].display_name(), "attachment.eml");
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_reopened_forwarded_draft_localizes_only_unnamed_attachments() {
    use crate::settings::Language;
    crate::i18n::init(Language::Chinese);
    let letter = crate::mail::parse(FORWARD_PARTS).unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut db = Store::open(root.path()).unwrap();
    let mut d = draft();
    d.files = letter.attachments;
    db.save(&d, None).unwrap();

    crate::i18n::init(Language::English);
    let reopened = db.draft(&d.id).unwrap();
    assert_eq!(reopened.files[0].display_name(), "Attachment");
    assert_eq!(reopened.files[1].display_name(), "Attachment");
    assert_eq!(reopened.files[2].display_name(), "attachment");
    assert_eq!(reopened.files[3].display_name(), "attachment.eml");

    crate::i18n::init(Language::Chinese);
    assert_eq!(reopened.files[0].display_name(), "附件");
    assert_eq!(reopened.files[1].display_name(), "附件");
    assert_eq!(reopened.files[2].display_name(), "attachment");
    assert_eq!(reopened.files[3].display_name(), "attachment.eml");
}

#[test]
fn opening_migrates_unversioned_schema_without_locking_current_opens() {
    let root = tempfile::tempdir().unwrap();
    let version_of = |db: &Store| -> i32 {
        db.0.query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap()
    };
    let first = Store::open(root.path()).unwrap();
    let version = version_of(&first);
    assert_eq!(version, SCHEMA_VERSION);
    drop(first);
    // Opening a mailbox as it was left takes no write lock, which a sync may hold.
    let mut rival = Store::open(root.path()).unwrap();
    let held = rival
        .0
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    let again = Store::open(root.path()).unwrap();
    assert_eq!(version_of(&again), version);
    drop(held);
    drop(again);
    // An unversioned mailbox gets the current tables and migration mark.
    rival
        .0
        .execute_batch("DROP TABLE onboarding; PRAGMA user_version=0;")
        .unwrap();
    drop(rival);
    let upgraded = Store::open(root.path()).unwrap();
    assert!(!upgraded.onboarding_complete().unwrap());
    assert_eq!(version_of(&upgraded), version);

    // A newer database must not be downgraded by an older binary.
    upgraded
        .0
        .pragma_update(None, "user_version", version + 1)
        .unwrap();
    assert!(Store::open(root.path()).is_err());
    assert_eq!(version_of(&upgraded), version + 1);
}
