use super::*;
use crate::{account::Account, catalog::Criteria, outbox::Store};
use std::time::Instant;

fn mailbox() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    dir
}

/// Fills the data `root` with the synthetic mailbox the Release profiles read.
fn seed(root: &std::path::Path) {
    let db = Store::open(root).unwrap();
    for id in ["a", "b", "c"] {
        let mut profile = Account::preset(&format!("{id}@example.org"));
        profile.id = id.to_string();
        profile.paused = true;
        profile.primary = id == "a";
        profile.save(&db, None).unwrap();
    }
    db.0.execute_batch("
        INSERT INTO folders VALUES('a','INBOX',1),('b','INBOX',1),('c','INBOX',1);
        WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<100000)
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        SELECT x,substr('abc',1+x%3,1),'INBOX',1,x,unixepoch()-x,'测试','sender@example.org','月度账单','',0,0,0 FROM n;
        INSERT INTO search_content(message,body)
            SELECT key,CASE WHEN key%100=0 THEN '电子发票已开具 invoice' ELSE '普通正文' END FROM messages WHERE key<=10000;
        INSERT INTO tags VALUES(1,0,'发票',0,1),(2,0,'待报销',1,2);
        INSERT INTO tagged SELECT key,1 FROM messages WHERE key%10=0;
        INSERT INTO tagged SELECT key,2 FROM messages WHERE key%100=0;
        INSERT INTO priorities SELECT key,1 FROM messages WHERE key%200=0;
    ").unwrap();
    db.0.execute(
        "UPDATE messages SET body=?1 WHERE key<=10000",
        [include_bytes!("../../../assets/mail/invoice.eml").as_slice()],
    )
    .unwrap();
    db.save_search(
        None,
        "本月待报销",
        &Criteria {
            tags: vec![1, 2],
            all_tags: true,
            priorities: vec![1],
            ..Default::default()
        },
    )
    .unwrap();
}

fn desktop(dir: &tempfile::TempDir) -> Harness<Posta> {
    let mut app = Posta::default();
    app.setup(Some(dir.path().to_owned()));
    assert_eq!(app.inbox.as_ref().unwrap().visible.len(), 100000);
    Harness::with(
        Setup::new()
            .size(1280, 800)
            .fonts(options().fonts)
            .theme(Palette::theme(false)),
        app,
    )
}

fn report(name: &str, mut samples: Vec<u128>) {
    samples.sort_unstable();
    let p95 = samples[(samples.len() * 95).div_ceil(100) - 1];
    eprintln!(
        "{name} n={} p95={p95}us max={}us",
        samples.len(),
        samples.last().unwrap()
    );
}

pub(super) fn wait_until(h: &mut Harness<Posta>, ready: impl Fn(&Posta) -> bool) {
    let start = Instant::now();
    loop {
        h.frame();
        if ready(&h.app) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "timeout, visible={}",
            h.app.inbox.as_ref().map_or(0, |inbox| inbox.visible.len())
        );
        thread::sleep(Duration::from_millis(2));
    }
}

/// Waits for the mailbox a thread reads at the interface's request: a snapshot after a change
/// that reindexes, or the one after a retry. A frame after the click shows it, and a test
/// harness's waker asks for none.
pub(super) fn snapshot(h: &mut Harness<Posta>) {
    wait_until(h, |app| {
        app.opening.is_none() && app.live.as_ref().is_none_or(|live| !live.reading())
    });
}

#[test]
#[ignore = "Release, synthetic offline profiles and rendered frames"]
fn offline_first_frame_and_queries() {
    let dir = mailbox();
    let mut startup = Vec::new();
    for _ in 0..30 {
        let start = Instant::now();
        let mut h = desktop(&dir);
        h.frame();
        assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
        startup.push(start.elapsed().as_micros());
    }
    report("library-to-frame", startup);
    let mut h = desktop(&dir);
    wait_until(&mut h, |app| {
        app.live
            .as_ref()
            .is_some_and(|live| !live.reading_body() && live.body.is_some())
    });
    let mut rows: Vec<_> = h
        .all(Role::ListBoxOption)
        .into_iter()
        .map(|row| row.center())
        .collect();
    rows.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut opens = Vec::new();
    for i in 0..30 {
        let key = if i % 2 == 0 { 2 } else { 1 };
        let start = Instant::now();
        h.click_at(rows[if key == 2 { 1 } else { 0 }]);
        wait_until(&mut h, |app| {
            app.live
                .as_ref()
                .is_some_and(|l| l.loaded == Some(key) && l.body.is_some())
        });
        opens.push(start.elapsed().as_micros());
    }
    report("cached-open", opens);
    for query in ["发票", "INVOICE", "本月待报销"] {
        let mut times = Vec::new();
        for _ in 0..30 {
            let start = Instant::now();
            let expected = if query == "本月待报销" {
                h.click(Role::Button, query);
                500
            } else {
                h.click(Role::TextInput, zh::SEARCH);
                h.type_text(query);
                100
            };
            wait_until(&mut h, |app| {
                app.inbox.as_ref().unwrap().visible.len() == expected
            });
            times.push(start.elapsed().as_micros());
            h.click(Role::Button, zh::EXIT_SEARCH);
            wait_until(&mut h, |app| {
                app.inbox.as_ref().unwrap().visible.len() == 100000
            });
        }
        report(query, times);
    }
}

/// The frames between a start and the mailbox: the window shows at once, and none of them
/// waits for the index.
#[test]
#[ignore = "Release: the frames drawn while the mailbox opens on its thread"]
fn opening_profile() {
    let dir = mailbox();
    let (mut ready, mut worst) = (Vec::new(), Vec::new());
    for _ in 0..5 {
        let mut h = Harness::with(
            Setup::new()
                .size(1280, 800)
                .fonts(options().fonts)
                .theme(Palette::theme(false)),
            Posta::default(),
        );
        h.app.open(Some(dir.path().to_owned()));
        let start = Instant::now();
        let mut slowest = 0;
        let mut drawn = 0;
        while h.app.live.is_none() {
            let at = Instant::now();
            h.frame();
            slowest = slowest.max(at.elapsed().as_micros());
            drawn += 1;
            assert!(start.elapsed() < Duration::from_secs(12));
            thread::sleep(Duration::from_millis(1));
        }
        eprintln!("frames drawn while opening: {drawn}");
        ready.push(start.elapsed().as_micros());
        worst.push(slowest);
    }
    report("open-to-inbox", ready);
    report("open-worst-frame", worst);
}

fn frames(h: &mut Harness<Posta>, count: usize) -> Vec<u128> {
    (0..count)
        .map(|_| {
            let start = Instant::now();
            h.frame();
            start.elapsed().as_micros()
        })
        .collect()
}

#[test]
#[ignore = "Release home page profile. With POSTA_PERF_PROFILE=<dir> it only seeds that directory."]
fn home_profile() {
    use base64::Engine as _;

    let owned = tempfile::tempdir().unwrap();
    let dir = owned.path();
    if let Some(root) = std::env::var_os("POSTA_PERF_PROFILE") {
        seed(std::path::Path::new(&root));
        return;
    }
    seed(dir);

    // The work startup does before the first frame.
    let (mut open, mut inbox, mut index) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..10 {
        let start = Instant::now();
        let live = live::Live::open(dir.to_owned()).unwrap();
        open.push(start.elapsed().as_micros());
        let start = Instant::now();
        let _ = live.inbox().unwrap();
        inbox.push(start.elapsed().as_micros());
        let start = Instant::now();
        let _ = live.store.index().unwrap();
        index.push(start.elapsed().as_micros());
    }
    report("live-open", open);
    report("store-index", index);
    report("inbox-snapshot", inbox);

    let mut h = desktop(&owned);
    wait_until(&mut h, |app| {
        app.live
            .as_ref()
            .is_some_and(|live| !live.reading_body() && live.body.is_some())
    });
    h.settle();
    report("inbox-idle-frame", frames(&mut h, 60));
    // A local change shows in the frame that follows it, without indexing the mailbox.
    let touches = (0..10)
        .map(|n| {
            let live = h.app.live.as_mut().unwrap();
            let (key, header) = {
                let inbox = h.app.inbox.as_ref().unwrap();
                let id = inbox.selected.unwrap();
                (inbox.records[inbox.headers[id].sample].key, id)
            };
            live.store
                .change(key, crate::organize::Change::Star(n % 2 == 0))
                .unwrap();
            live.touch([key]);
            let start = Instant::now();
            h.frame();
            assert_eq!(
                h.app.inbox.as_ref().unwrap().headers[header].starred,
                n % 2 == 0
            );
            start.elapsed().as_micros()
        })
        .collect();
    report("local-touch-frame", touches);
    // A snapshot of everything loads on a thread; the frames it takes are drawn meanwhile.
    h.app.live.as_mut().unwrap().reload = true;
    let start = Instant::now();
    let mut worst = 0;
    while start.elapsed() < Duration::from_millis(1500) {
        let at = Instant::now();
        h.frame();
        worst = worst.max(at.elapsed().as_micros());
        thread::sleep(Duration::from_millis(1));
    }
    eprintln!("snapshot-worst-frame p95={worst}us max={worst}us");
    let scrolls = (0..300)
        .map(|_| {
            let start = Instant::now();
            h.scroll_at((365., 460.), 0., 45.);
            start.elapsed().as_micros()
        })
        .collect();
    report("list-scroll", scrolls);

    let html: String = (0..400)
        .map(|i| {
            format!(
                "<p>段落 {i} 这是一段用于测量的正文，包含 <b>粗体</b> 与 <a href=\"https://example.org/{i}\">链接</a>。</p>"
            )
        })
        .collect();
    let mail = format!(
        "From: Lin <lin@example.org>\r\nTo: me@example.org\r\nSubject: 长邮件\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}",
        base64::engine::general_purpose::STANDARD.encode(html.as_bytes())
    );
    let db = Store::open(dir).unwrap();
    db.0.execute("UPDATE messages SET body=?1 WHERE key=1", [mail.as_bytes()])
        .unwrap();
    drop(db);
    h.app.live.as_mut().unwrap().invalidate_mail();
    h.app.jump = Some(0);
    wait_until(&mut h, |app| {
        app.live.as_ref().is_some_and(|live| {
            !live.reading_body() && live.loaded == Some(1) && live.body.is_some()
        })
    });
    h.settle();
    let body = h.app.live.as_ref().unwrap().body.as_ref().unwrap();
    assert!(body.document.0.len() > 300, "{}", body.document.0.len());
    report("reader-idle-frame", frames(&mut h, 60));
    let top = h.app.top;
    let scrolls = (0..200)
        .map(|_| {
            let start = Instant::now();
            h.scroll_at((800., 460.), 0., 45.);
            start.elapsed().as_micros()
        })
        .collect();
    report("reader-scroll", scrolls);
    assert_eq!(h.app.top, top);
}

#[test]
fn offline_invoice_search_returns_to_the_same_filtered_result() {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("invoices@example.org");
    account.paused = true;
    account.id = "billing".into();
    account.interval = u32::MAX;
    account.save(&db, None).unwrap();
    db.0.execute_batch("
        INSERT INTO folders VALUES('billing','INBOX',1);
        WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<44)
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        SELECT x,'billing','INBOX',1,x,unixepoch('2026-12-16 12:00','utc')+x,
               '测试','billing@example.org','电子发票已开具','',1,0,1 FROM n;
        UPDATE messages SET stamp=unixepoch('2026-12-15 23:59:59','utc') WHERE key=41;
        UPDATE messages SET stamp=unixepoch('2026-12-17 00:00:00','utc') WHERE key=42;
        UPDATE messages SET attachment=0 WHERE key=43;
        UPDATE messages SET unread=0 WHERE key=1;
        UPDATE messages SET subject='出行通知' WHERE key=44;
    ").unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let inbox = live.inbox().unwrap();
    let mut h = window(600);
    h.app.live = Some(live);
    h.app.inbox = Some(inbox);
    h.settle();
    h.click(Role::TextInput, zh::SEARCH);
    h.type_text("发票");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 43);
    h.click(Role::Button, "高级搜索");
    h.settle();
    h.scroll_at((411., 512.), 0., 316.);
    h.settle();
    h.click(Role::RadioButton, zh::WITH_FILES);
    for label in ["起始日期 YYYY-MM-DD", "截止日期 YYYY-MM-DD"] {
        h.click(Role::TextInput, label);
        h.type_text("2026-12-16");
        h.settle();
    }
    capture(&h, "invoice-criteria");
    h.click(Role::Button, "搜索");
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    let keys: Vec<_> = (0..inbox.visible.len())
        .map(|i| inbox.row_key(i).unwrap())
        .collect();
    assert_eq!(keys, (1..=40).rev().collect::<Vec<_>>());
    h.scroll_at((290., 430.), 0., 857.);
    h.settle();
    let top = h.app.top;
    assert!(top.0 > 0);
    h.click_at((296., 425.));
    wait_until(&mut h, |app| {
        app.live.as_ref().unwrap().body_error.is_some()
    });
    h.settle();
    assert!(
        h.find(Role::Label, crate::outbox::Error::Paused.message())
            .is_some()
    );
    let selected = h.app.inbox.as_ref().unwrap().key().unwrap();
    capture(&h, "invoice-offline");
    h.click(Role::Button, zh::BACK);
    h.settle();
    assert!(!h.app.reading);
    let inbox = h.app.inbox.as_ref().unwrap();
    assert_eq!(inbox.query, "发票");
    assert_eq!(inbox.library.criteria.attachment, 1);
    assert_eq!(inbox.library.criteria.from, "2026-12-16");
    assert_eq!(inbox.library.criteria.through, "2026-12-16");
    assert_eq!(inbox.visible.len(), 40);
    assert_eq!(inbox.key(), Some(selected));
    assert_eq!(h.app.top.0, top.0);
    assert!((h.app.top.1 - top.1).abs() < 1.);
    h.key(Key::Down);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(selected - 1));
    capture(&h, "invoice-results");
    let live = h.app.live.as_mut().unwrap();
    let profile = &mut live.accounts[0];
    profile.paused = false;
    profile.incoming.host = "127.0.0.1".into();
    profile.incoming.proxy.clear();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    profile.incoming.port = listener.local_addr().unwrap().port();
    drop(listener);
    live.workers.get_mut(&profile.id).unwrap().passwords = Some("test".into());
    h.key(Key::Enter);
    wait_until(&mut h, |app| {
        app.live.as_ref().unwrap().body_error == Some(crate::outbox::Error::Network)
    });
    h.settle();
    assert!(h.find(Role::Label, zh::BODY_OFFLINE).is_some());
    capture(&h, "invoice-network");
    h.key(Key::Escape);
    h.settle();
    assert!(!h.app.reading);
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(selected - 1));
    for (condition, count) in [
        ("起始 2026-12-16 ×", 41),
        ("截止 2026-12-16 ×", 42),
        ("有附件 ×", 43),
    ] {
        h.click(Role::Button, condition);
        h.settle();
        assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), count);
    }
    h.click(Role::Button, zh::EXIT_SEARCH);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 44);
    assert_eq!(h.app.top.0, 0);
    h.click(Role::RadioButton, zh::UNREAD);
    h.click(Role::Button, "排序方式 · 时间倒序");
    h.settle();
    h.click(Role::MenuItemCheckBox, "星标优先");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 43);
    h.click(Role::TextInput, zh::SEARCH);
    h.type_text("发票");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 42);
    h.click(Role::Button, "高级搜索");
    h.settle();
    h.click(Role::Button, "搜索");
    h.settle();
    assert!(h.find(Role::Button, "未读 ×").is_some());
    h.click(Role::Button, "排序方式 · 星标优先");
    h.settle();
    h.click(Role::MenuItemCheckBox, "优先级从高到低");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().library.criteria.sort, 2);
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 42);
    h.click(Role::Button, zh::EXIT_SEARCH);
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    assert!(inbox.filter == inbox::Filter::Unread);
    assert_eq!(inbox.visible.len(), 43);
    assert_eq!(inbox.library.criteria.sort, 1);
    assert_eq!(db.view_sort("inbox").unwrap(), 1);
}

#[test]
fn archived_invoice_reminder_opens_the_same_copy_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("claims@example.org");
    account.id = "claims".into();
    account.paused = true;
    account.pop = true;
    account.save(&db, None).unwrap();
    db.0.execute_batch(
        "
        INSERT INTO folders VALUES('claims','INBOX',0),('claims','Archive',0);
        INSERT INTO roles VALUES('claims','archive','Archive');
    ",
    )
    .unwrap();
    let wire = include_bytes!("../../../assets/mail/invoice.eml");
    for uid in [1, 2] {
        db.0.execute(
            "INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
             VALUES('claims','INBOX',0,?1,unixepoch()+?1,'云行出行','bill@trip.example','电子发票已开具','',0,0,1,?2)",
            rusqlite::params![uid, wire.as_slice()],
        ).unwrap();
    }
    let key = db.0.last_insert_rowid();
    let invoice = db.tag(None, "发票", 0, 0).unwrap();
    let pending = db.tag(None, "待报销", 0, 1).unwrap();
    for tag in [invoice, pending] {
        db.apply_tag(&[key], tag, true).unwrap();
    }
    db.priority(&[key], 1).unwrap();
    let open = || {
        let live = live::Live::open(dir.path().to_owned()).unwrap();
        let mut h = window(1280);
        h.app.inbox = Some(live.inbox().unwrap());
        h.app.live = Some(live);
        wait_until(&mut h, |app| app.live.as_ref().unwrap().body.is_some());
        h.settle();
        h
    };
    let mut h = open();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(key));
    let star = h
        .all(Role::Button)
        .into_iter()
        .find(|button| button.name() == Some(zh::ADD_STAR) && button.center().0 > 680.)
        .unwrap();
    h.click_at(star.center());
    h.settle();
    h.click(Role::Button, "稍后提醒");
    h.settle();
    capture(&h, "reminder-create");
    let start = crate::outbox::now();
    h.click(Role::Button, zh::REMINDER_HOUR);
    h.settle();
    assert!(db.reminders().unwrap().is_empty());
    h.click(Role::Button, "设置提醒");
    h.settle();
    let scheduled = db.reminders().unwrap().pop().unwrap();
    assert!((start + 3600..=crate::outbox::now() + 3600).contains(&scheduled.due()));
    h.click(Role::Button, zh::CLOSE_REMINDERS);
    h.settle();
    assert_eq!(scheduled.key, key);
    assert!(scheduled.due() > crate::outbox::now());
    h.click(Role::Button, "归档");
    h.settle();
    assert_eq!(db.locate(key).unwrap().folder, "Archive");
    drop(h);

    // Simulate the deadline passing while the application is closed.
    let now = crate::outbox::now();
    db.schedule(key, now - 60, now - 120).unwrap();
    drop(db);
    let mut db = Store::open(dir.path()).unwrap();
    let mut h = open();
    let (token, due) = due_notice(&mut h, &mut db, now);
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].key, key);
    let other = h.app.inbox.as_ref().unwrap().key().unwrap();
    assert_ne!(other, key);
    for (role, name) in [
        (Role::Button, "发票"),
        (Role::Button, "待报销"),
        (Role::Link, zh::STARS),
    ] {
        h.click(role, name);
        h.settle();
        let inbox = h.app.inbox.as_ref().unwrap();
        assert_eq!(inbox.visible.len(), 1, "{name}");
        assert_eq!(inbox.row_key(0), Some(key), "{name}");
    }
    h.click(Role::Link, zh::INBOX);
    h.settle();
    h.click(Role::Button, "高级搜索");
    h.settle();
    h.click(Role::Button, "全部账户");
    h.settle();
    h.click(Role::Button, "高");
    h.settle();
    h.click(Role::Button, "搜索");
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    assert_eq!(inbox.visible.len(), 1);
    assert_eq!(inbox.row_key(0), Some(key));
    assert_eq!(inbox.library.criteria.priorities, [1]);
    h.click(Role::Link, zh::INBOX);
    h.settle();
    let actions = &mut h.app.live.as_mut().unwrap().actions;
    actions.selecting = true;
    actions.keys.insert(other);
    actions.anchor = Some(other);
    let (pending_file, incoming) = mpsc::channel();
    h.app.loading = Some(incoming);
    h.app.activate_reminder(&token);
    assert!(
        pending_file
            .send(mail::parse(include_bytes!("../../../assets/mail/code.eml")))
            .is_err()
    );
    wait_until(&mut h, |app| {
        let live = app.live.as_ref().unwrap();
        live.loaded == Some(key) && live.body.is_some()
    });
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    assert_eq!(inbox.key(), Some(key));
    assert_eq!(
        inbox.title(&h.app.live.as_ref().unwrap().accounts),
        "Archive"
    );
    assert!(h.app.reading);
    let actions = &h.app.live.as_ref().unwrap().actions;
    assert!(!actions.selecting && actions.keys.is_empty() && actions.anchor.is_none());
    assert!(db.claim_reminders(now).unwrap().is_empty());
    assert!(!db.reminders().unwrap()[0].done);
    h.app.center.open = true;
    h.settle();
    assert!(h.find(Role::Label, "已到期").is_some());
    assert!(h.find(Role::Button, "设置提醒").is_none());
    h.click(Role::Button, "关闭提醒");
    h.settle();
    let label = format!("{} · {}", zh::REMINDER_DUE, due[0].display());
    capture(&h, "invoice-due");
    click_banner(&mut h, &label, zh::SNOOZE);
    assert!(h.find(Role::Button, zh::CONFIRM_SNOOZE).is_some());
    h.click(Role::Button, zh::REMINDER_TOMORROW);
    h.settle();
    h.key(Key::Escape);
    h.settle();
    assert_eq!(db.reminders().unwrap()[0].due(), due[0].due());
    h.resize(480, 600);
    h.settle();
    capture(&h, "invoice-due-narrow");
    click_banner(&mut h, &label, zh::COMPLETE);
    h.settle();
    assert!(db.reminders().unwrap()[0].done);
    assert!(h.find(Role::Label, &label).is_none());
    assert!(!h.app.activate_reminder(&token));
    assert!(!h.app.center.open && h.app.center.due.is_empty());
    let records = db.index().unwrap();
    let original = records.iter().find(|r| r.key == key).unwrap();
    assert!(original.starred && original.reminder.is_none());
    assert_eq!(original.priority, 1);
    assert!(original.tags.contains(&pending) && original.tags.contains(&invoice));
    let copy = records.iter().find(|r| r.key == other).unwrap();
    assert!(copy.tags.is_empty() && !copy.starred && copy.reminder.is_none());
    assert_eq!(copy.priority, 0);

    // A delayed click on the previous schedule must not finish a replacement.
    db.schedule(key, now + 3600, now).unwrap();
    assert!(db.complete_due(key, due[0].due()).is_err());
    h.app.activate_reminder(&token);
    assert!(!h.app.center.open);
    let replacement = db.reminders().unwrap().pop().unwrap();
    assert_eq!(replacement.due(), now + 3600);
    assert!(!replacement.done);

    db.schedule(other, now - 60, now - 120).unwrap();
    db.0.execute("INSERT INTO missing(message) VALUES(?1)", [other])
        .unwrap();
    let (notice, missing) = due_notice(&mut h, &mut db, now);
    assert!(missing[0].missing);
    h.app.activate_reminder(&notice);
    h.settle();
    assert!(h.find(Role::Label, "原邮件待定位").is_some());
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(key));
}

fn mixed_mailbox_copies() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    for (id, pop) in [("work", false), ("home", true)] {
        let mut account = Account::preset(&format!("{id}@example.org"));
        account.id = id.into();
        account.paused = true;
        account.pop = pop;
        account.save(&db, None).unwrap();
    }
    db.0.execute_batch("
        INSERT INTO folders VALUES('work','INBOX',1), ('home','INBOX',0);
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES(1,'work','INBOX',1,10,unixepoch(),'测试','a@example.org','发票副本','',1,0,0),
              (2,'home','INBOX',0,10,unixepoch()-10,'测试','a@example.org','发票副本','',1,0,0);
    ").unwrap();
    (dir, db)
}

fn tab_to(h: &mut Harness<Posta>, role: Role, name: &str) {
    let start = h.focused().map(|e| e.id);
    for _ in 0..64 {
        h.key(Key::Tab);
        h.settle();
        if let Some(element) = h.focused() {
            if element.node.role() == role && element.name().is_some_and(|n| n.contains(name)) {
                return;
            }
            if Some(element.id) == start {
                break;
            }
        }
    }
    panic!("Tab could not reach {name}");
}

#[test]
fn crowded_draft_keeps_body_and_footer_accessible() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("work@example.org");
    account.paused = true;
    account.save(&store, None).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = Harness::with(
        Setup::new()
            .size(960, 516)
            .scale(2.)
            .fonts(options().fonts)
            .theme(Palette::theme(false)),
        Posta {
            inbox: Some(live.inbox().unwrap()),
            live: Some(live),
            ..Posta::default()
        },
    );
    h.ctx.set_locale(cpui::Locale::zh_cn());
    h.settle();
    h.shortcut(Shortcut::command('n'));
    h.settle();
    let editor = h.app.editor.as_mut().unwrap();
    let group = "test.one@example.org, test.two@example.org, test.three@example.org, test.four@example.org, test.five@example.org";
    editor.to = group.into();
    editor.cc = group.into();
    editor.bcc = group.into();
    editor.signature = "项目组".into();
    let png = include_bytes!("../../../assets/logo.png").as_slice();
    for _ in 0..3 {
        editor.attach_screenshot(cpui::ClipboardImage::from_png(png).unwrap());
    }
    h.settle();
    for (width, height) in [(960, 516), (480, 600), (1280, 800)] {
        h.resize(width, height);
        h.settle();
        let send = h.get(Role::Button, zh::SEND).rect();
        let body = h.get(Role::MultilineTextInput, zh::BODY).rect();
        let discard = h.get(Role::Button, zh::DISCARD).rect();
        assert!(discard.y >= 52.);
        // Keep ~6 lines of body visible inside the 552px compose panel even when crowded with To/Cc/Bcc and attachments (editor min_h 132).
        assert!(body.h >= 132.);
        assert!(send.bottom() <= height as f32);
        assert!(h.get(Role::Button, zh::ATTACH).rect().bottom() <= height as f32);
    }
    h.resize(960, 516);
    h.settle();
    h.click(Role::TextInput, zh::SUBJECT);
    h.settle();
    h.key(Key::Tab);
    h.settle();
    let body = h.get(Role::MultilineTextInput, zh::BODY).rect();
    capture(&h, "short-compose-body");
    assert_eq!(h.focused().unwrap().name(), Some(zh::BODY));
    assert!(body.bottom() <= h.get(Role::Button, zh::SEND).rect().y);
    h.type_text("请查收附件。");
    h.settle();
    tab_to(&mut h, Role::Button, zh::REMOVE);
    let remove = h.focused().unwrap().rect();
    capture(&h, "short-compose-files");
    assert!(remove.bottom() <= h.get(Role::Button, zh::SEND).rect().y);
    h.key(Key::Enter);
    h.settle();
    assert_eq!(h.app.editor.as_ref().unwrap().draft.files.len(), 2);
    h.click(Role::Button, zh::DISCARD);
    h.settle();
    let keep = h.get(Role::Button, zh::KEEP).rect();
    assert!(keep.y >= 52. && keep.bottom() <= 516.);
    h.click(Role::Button, zh::KEEP);
    h.settle();
    h.click(Role::Button, "存草稿");
    h.settle();
    let id = &h.app.editor.as_ref().unwrap().draft.id;
    let saved = store.draft(id).unwrap();
    assert_eq!(saved.files.len(), 2);
    assert_eq!(saved.content.body, "请查收附件。");
    assert_eq!(saved.content.bcc, group);
}

fn assert_default_focus(h: &Harness<Posta>, scale: usize) {
    let rect = h.focused().unwrap().rect();
    let frame = h.snapshot();
    let x = ((rect.x + rect.w / 2.) * scale as f32) as usize;
    let top = (rect.y * scale as f32).round() as usize;
    let pixel = |y: usize| frame.pixels[y * frame.width as usize + x] & 0xffffff;
    // CPUI moves the ring inside a control at the edge of a scroll area.
    let theme = h.ctx.theme();
    let base = if theme.is_dark() {
        cpui::Theme::dark()
    } else {
        cpui::Theme::light()
    };
    let (width, ring) = cpui::Style::default().focus_ring(&base, 1.).ring.unwrap();
    assert_eq!(theme.ring, base.ring);
    // Allow for rounding during alpha compositing in the renderer.
    let matches = |color: u32, bg: u32| {
        let channels = [ring.r, ring.g, ring.b];
        channels.into_iter().zip([16, 8, 0]).all(|(value, shift)| {
            let component = |rgb: u32| ((rgb >> shift) & 255u32) as f32;
            let expected = component(bg) * (1. - ring.a) + value * 255. * ring.a;
            (component(color) - expected).abs() <= 1.5
        })
    };
    let width = width as usize * scale;
    let outside = (top - width..top).all(|y| matches(pixel(y), pixel(top - width - 1)));
    let inside = (top..top + width).all(|y| matches(pixel(y), pixel(top + width)));
    assert!(inside ^ outside, "expected one CPUI focus ring at {rect:?}");
}

fn assert_pointer_row_focus(h: &Harness<Posta>) {
    let focused = h.focused().expect("restored list focus");
    assert_eq!(focused.node.role(), Role::ListBoxOption);
    let row = focused.rect();
    let frame = h.snapshot();
    let x = (row.x + row.w / 2.) as usize;
    let top = row.y as usize;
    let pixel = |y: usize| frame.pixels[y * frame.width as usize + x];
    assert_eq!(pixel(top - 2), pixel(top - 5), "pointer return drew a ring");
    assert_eq!(
        pixel(top + 1),
        pixel(top + 4),
        "pointer return drew an inset ring"
    );
}

#[test]
fn closing_find_restores_the_list_ring_only_for_keyboard_input() {
    for width in [760, 1280] {
        let mut h = window(width);
        h.settle();
        let row = h.all(Role::ListBoxOption).into_iter().next().unwrap();
        let id = row.id;
        h.click_at(row.center());
        h.settle();
        h.shortcut(Shortcut::command('f'));
        h.settle();
        let find_y = h.get(Role::TextInput, zh::FIND).center().1;
        let close = h
            .all(Role::Button)
            .into_iter()
            .find(|button| {
                button.name() == Some(zh::CLOSE) && (button.center().1 - find_y).abs() < 1.
            })
            .expect("close button in the find bar");
        h.click_at(close.center());
        h.settle();
        assert!(h.find(Role::TextInput, zh::FIND).is_none());
        assert_eq!(h.focused().unwrap().id, id);
        assert_pointer_row_focus(&h);
        capture(&h, &format!("find-pointer-{width}"));

        // An open tooltip on the close button gets Escape first.
        h.move_to(row.center());
        h.shortcut(Shortcut::command('f'));
        h.settle();
        assert_eq!(h.focused().unwrap().name(), Some(zh::FIND));
        h.key(Key::Escape);
        h.settle();
        assert!(h.find(Role::TextInput, zh::FIND).is_none());
        assert_eq!(h.focused().unwrap().id, id);
        assert_default_focus(&h, 1);
        capture(&h, &format!("find-escape-{width}"));

        h.shortcut(Shortcut::command('f'));
        h.settle();
        h.click(Role::Button, zh::MORE);
        h.settle();
        h.click(Role::MenuItem, zh::RAW);
        h.settle();
        assert!(h.find(Role::TextInput, zh::FIND).is_none());
        assert_eq!(h.focused().unwrap().id, id);
        assert_pointer_row_focus(&h);
    }
}

#[test]
fn enter_focuses_the_reader_and_escape_returns_to_the_selected_row() {
    for width in [1280, 900, 480] {
        let mut h = window(width);
        h.shortcut(Shortcut::command('k'));
        h.settle();
        h.type_text("骑行");
        h.settle();
        tab_to(&mut h, Role::ListBoxOption, "骑行路线");
        assert_default_focus(&h, 1);
        h.key(Key::Enter);
        h.settle();
        let focused = h.focused().expect("reader keyboard focus");
        assert_eq!(
            focused.name(),
            Some(zh::DETAILS),
            "reader focus at width {width}"
        );
        assert_default_focus(&h, 1);
        if width == 480 {
            capture(&h, "reader-enter-focus");
        }
        h.key(Key::Enter);
        h.settle();
        h.key(Key::Escape);
        h.settle();
        assert_eq!(h.focused().unwrap().name(), Some(zh::DETAILS));
        h.key(Key::Escape);
        h.settle();
        assert!(
            h.focused().is_some_and(|item| {
                item.name().is_some_and(|name| name.contains("骑行路线"))
            }),
            "list focus at width {width}"
        );
        let inbox = h.app.inbox.as_ref().unwrap();
        assert_eq!(inbox.query, "骑行");
        let row = inbox
            .visible
            .iter()
            .position(|&id| Some(id) == inbox.selected)
            .unwrap();
        let next = inbox.visible[row + 1];
        h.key(Key::Down);
        h.settle();
        assert_eq!(h.app.inbox.as_ref().unwrap().selected, Some(next));
        assert_default_focus(&h, 1);
        if width == 480 {
            h.key(Key::Enter);
            h.settle();
            h.click(Role::Button, zh::BACK);
            h.settle();
            assert_pointer_row_focus(&h);
        }
    }
}

#[test]
fn keyboard_search_pages_to_attachment_and_replies_above_quote() {
    let (dir, db) = mixed_mailbox_copies();
    db.0.execute(
        "UPDATE messages SET body=?1,subject='周六的骑行路线',attachment=1,unread=0 WHERE key=2",
        [include_bytes!("../../../assets/mail/ride.eml").as_slice()],
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let inbox = live.inbox().unwrap();
    let mut h = Harness::with(
        Setup::new()
            .size(480, 600)
            .scale(2.)
            .fonts(options().fonts)
            .theme(Palette::theme(true)),
        Posta {
            live: Some(live),
            inbox: Some(inbox),
            ..Posta::default()
        },
    );
    h.ctx.set_locale(cpui::Locale::zh_cn());
    h.settle();
    h.shortcut(Shortcut::command('k'));
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some(zh::SEARCH));
    h.compose("qi xing");
    h.type_text("骑行");
    h.settle();
    tab_to(&mut h, Role::ListBoxOption, "骑行路线");
    h.key(Key::Enter);
    h.settle();
    wait_until(&mut h, |app| {
        let live = app.live.as_ref().unwrap();
        live.loaded == Some(2) && live.body.is_some()
    });
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some(zh::DETAILS));
    assert_default_focus(&h, 2);

    h.shortcut(Shortcut::command('f'));
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some(zh::FIND));
    let header = h.get(Role::Button, zh::DETAILS).rect();
    h.key(Key::PageDown);
    h.settle();
    assert_eq!(h.get(Role::Button, zh::DETAILS).rect(), header);
    h.type_text("东门");
    h.settle();
    assert!(h.find(Role::Label, "1 / 1").is_some());
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::TextInput, zh::FIND).is_none());

    h.key(Key::PageUp);
    h.settle();
    let before = h.get(Role::Button, zh::SAVE).rect();
    h.compose("pin");
    h.key(Key::PageDown);
    h.settle();
    assert_eq!(h.get(Role::Button, zh::SAVE).rect(), before);
    h.compose("");
    assert!(
        before.y > 600.,
        "expected attachment below fold: {before:?}"
    );
    h.key(Key::PageDown);
    h.settle();
    h.key(Key::PageUp);
    h.settle();
    let after = h.get(Role::Button, zh::SAVE).rect();
    assert!((before.y - after.y).abs() < 1., "{before:?} {after:?}");
    h.key(Key::PageDown);
    h.settle();
    let attachment = h.get(Role::Button, zh::SAVE).rect();
    assert!(
        attachment.y >= 0. && attachment.y + attachment.h <= 600.,
        "{attachment:?}"
    );
    tab_to(&mut h, Role::Button, zh::SAVE);

    let output = tempfile::tempdir().unwrap();
    let (dialog, _) = h.key(Key::Enter).file_dialog.expect("save attachment");
    h.ctx.input.file_dialog = Some((dialog, vec![output.path().to_owned()]));
    wait_until(&mut h, |app| !app.transfers.busy());
    let pdf = std::fs::read(output.path().join("环湖骑行路线.pdf")).unwrap();
    let mail = h.app.live.as_ref().unwrap().body.as_ref().unwrap();
    assert_eq!(pdf.as_slice(), mail.attachments[0].data.as_ref());

    h.shortcut(Shortcut::command('r'));
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some(zh::BODY));
    h.compose("zhou liu");
    h.key(Key::Escape);
    h.settle();
    assert!(!h.app.editor.as_ref().unwrap().collapsed);
    assert_eq!(
        h.focused().unwrap().name(),
        Some(zh::BODY),
        "lost body on Escape"
    );
    h.compose("zhou liu");
    h.shortcut(Shortcut::command(Key::Enter));
    h.settle();
    assert!(h.find(Role::Button, "确认发送").is_none());
    assert_eq!(
        h.focused().unwrap().name(),
        Some(zh::BODY),
        "lost body on Ctrl+Enter"
    );
    h.type_text("周六 8:30 见 🚲");
    h.settle();
    h.shortcut(Shortcut::command('s'));
    h.settle();
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.to, "linxia@ride.example");
    let draft = db.draft(&editor.draft.id).unwrap();
    assert_eq!(draft.content.account, "home");
    assert!(draft.content.body.starts_with("周六 8:30 见 🚲\n\n> "));
    assert!(db.entries().unwrap().iter().all(|e| e.draft.is_some()));
}

#[test]
fn undo_trash_only_cancels_the_last_accepted_batch() {
    let (dir, db) = mixed_mailbox_copies();
    db.0.execute_batch(
        "
        INSERT INTO folders VALUES ('work','Trash',1),('home','Trash',0);
        INSERT INTO roles VALUES ('work','trash','Trash'),('home','trash','Trash');
    ",
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    let pending = || {
        db.0.prepare("SELECT message FROM actions WHERE kind='move' ORDER BY message")
            .unwrap()
            .query_map([], |row| row.get::<_, i64>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    for key in [1, 2] {
        h.app.live.as_mut().unwrap().actions.request =
            Some((key, crate::components::mail_actions::MailAction::Trash));
        h.settle();
    }
    assert_eq!(pending(), [1, 2]);
    let undo = h.get(Role::Button, zh::UNDO_TRASH_LABEL);
    assert!(undo.center().1 > 710.);
    capture(&h, "trash-undo");
    h.click_at(undo.center());
    h.settle();
    assert_eq!(pending(), [1], "undo also cancelled the earlier batch");
    h.resize(480, 600);
    h.ctx.set_themes(Palette::theme(true), Palette::theme(true));
    h.settle();
    let undo = h.get(Role::Button, zh::UNDO_TRASH_LABEL);
    assert!(undo.center().1 > 520.);
    capture(&h, "trash-undo-dark");
    h.click_at(undo.center());
    h.settle();
    assert!(pending().is_empty());
    db.0.execute("INSERT INTO rights VALUES ('work','INBOX',1,'move')", [])
        .unwrap();
    h.app.live.as_mut().unwrap().actions.request =
        Some((1, crate::components::mail_actions::MailAction::Trash));
    h.settle();
    assert!(h.find(Role::Button, zh::UNDO_TRASH_LABEL).is_none());
    assert!(pending().is_empty());
    h.app.live.as_mut().unwrap().actions.request =
        Some((2, crate::components::mail_actions::MailAction::Trash));
    h.settle();
    h.click(Role::Button, zh::DISMISS_TRASH);
    h.settle();
    assert!(h.find(Role::Button, zh::UNDO_TRASH_LABEL).is_none());
    assert_eq!(pending(), [2]);
    db.0.execute("DELETE FROM rights WHERE account='work'", [])
        .unwrap();
    h.app.live.as_mut().unwrap().actions.request =
        Some((1, crate::components::mail_actions::MailAction::Trash));
    h.settle();
    h.click(Role::Button, zh::UNDO_TRASH_LABEL);
    h.settle();
    assert_eq!(pending(), [2]);
    assert!(
        h.find(Role::Button, zh::UNDO_TRASH_LABEL).is_none(),
        "dismissed notice came back"
    );
    db.0.execute("UPDATE actions SET due=0 WHERE message=2", [])
        .unwrap();
    assert!(h.app.live.as_mut().unwrap().store.local_trash().unwrap());
    assert_eq!(db.locate(2).unwrap().folder, "Trash");
}

#[test]
fn inbox_notification_switches_account_without_losing_settings() {
    use crate::components::queue::{Folder, Queue};

    let (dir, db) = mixed_mailbox_copies();
    db.0.execute(
        "UPDATE messages SET body=?1 WHERE key=2",
        [include_bytes!("../../../assets/mail/ride.eml").as_slice()],
    )
    .unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    let mut inbox = live.inbox().unwrap();
    inbox.query = "其他主题".into();
    inbox.refresh();
    live.queue = Some(Queue::new(Folder::Outbox));
    live.actions.selecting = true;
    live.actions.keys.insert(1);
    h.app.preferences.enter(inbox.library.criteria.sort);
    h.app.inbox = Some(inbox);
    h.app.live = Some(live);
    h.settle();
    h.click(Role::Link, zh::NETWORK_DATA);
    h.settle();
    h.click(Role::ComboBox, zh::CONNECTION_MODE);
    h.settle();
    h.click(Role::ListBoxOption, zh::PROXY_HTTP);
    h.settle();
    h.click(Role::TextInput, zh::PROXY_PORT);
    h.type_text("8080");
    h.settle();

    h.app.activate_inbox(Some("removed"));
    assert!(h.app.preferences.open);
    assert!(h.app.live.as_ref().unwrap().queue.is_some());
    assert_eq!(h.app.inbox.as_ref().unwrap().query, "其他主题");
    h.app.activate_inbox(Some("home"));
    wait_until(&mut h, |app| {
        let live = app.live.as_ref().unwrap();
        live.loaded == Some(2) && live.body.is_some()
    });
    h.settle();
    assert!(h.find(Role::Label, "周六的骑行路线").is_some());
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 1);
    let live = h.app.live.as_ref().unwrap();
    assert!(live.queue.is_none() && !live.actions.selecting);
    assert!(live.actions.keys.is_empty());
    h.app
        .preferences
        .enter(h.app.inbox.as_ref().unwrap().library.criteria.sort);
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, zh::PROXY_PORT).node.value(),
        Some("8080")
    );
    h.app.activate_inbox(None);
    h.settle();
    assert!(!h.app.preferences.open);
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 2);
}

fn due_notice(
    h: &mut Harness<Posta>,
    db: &mut Store,
    stamp: i64,
) -> (String, Vec<crate::reminders::Reminder>) {
    h.app
        .center
        .poll_due(db, stamp, true, None)
        .unwrap()
        .unwrap()
}

fn due_trip(width: u32) -> (tempfile::TempDir, Harness<Posta>, String) {
    let (dir, mut db) = mixed_mailbox_copies();
    db.0.execute(
        "UPDATE messages SET body=?1 WHERE key=2",
        [include_bytes!("../../../assets/mail/trip.eml").as_slice()],
    )
    .unwrap();
    let now = crate::outbox::now();
    db.schedule(2, now - 60, now - 120).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(width);
    let (token, _) = due_notice(&mut h, &mut db, now);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    (dir, h, token)
}

#[test]
fn reminder_summary_tracks_the_read_state_of_its_mail_copy() {
    let (dir, mut h, _) = due_trip(480);
    let db = Store::open(dir.path()).unwrap();
    h.app.center.open = true;
    h.settle();
    capture(&h, "reminder-unread");
    let bg = |h: &Harness<Posta>, rect: cpui::Rect| {
        let frame = h.snapshot();
        let x = (rect.right() - 4.) as usize;
        let y = (rect.y + rect.h / 2.) as usize;
        frame.pixels[y * frame.width as usize + x] & 0xffffff
    };
    let summary = h.get(Role::Label, "发票副本");
    assert_eq!(summary.node.description(), Some("未读"));
    let rect = summary.rect();
    let unread_bg = bg(&h, rect);
    h.move_to((rect.x + 20., rect.y + rect.h / 2.));
    h.settle();
    assert_eq!(bg(&h, rect), unread_bg);
    db.0.execute("UPDATE messages SET unread=0 WHERE key=2", [])
        .unwrap();
    h.settle();
    let summary = h.get(Role::Label, "发票副本");
    assert_eq!(summary.node.description(), Some("已读"));
    let rect = summary.rect();
    assert_eq!(bg(&h, rect), 0xffffff);
    h.move_to((rect.x + 20., rect.y + rect.h / 2.));
    h.settle();
    assert_eq!(bg(&h, rect), 0xffffff);
}

#[test]
fn reminder_editor_requires_confirmation_and_preserves_the_old_deadline() {
    let (dir, mut h, token) = due_trip(480);
    let db = Store::open(dir.path()).unwrap();
    let original = db.reminders().unwrap().pop().unwrap();
    h.resize(480, 600);
    h.ctx.set_themes(Palette::theme(true), Palette::theme(true));
    h.app.center.open = true;
    h.settle();
    h.click(Role::Button, zh::SNOOZE);
    h.settle();
    assert!(h.find(Role::Label, "发票副本").is_some());
    assert!(h.find(Role::Label, "home@example.org").is_some());
    h.click(Role::Button, zh::CONFIRM_SNOOZE);
    h.settle();
    capture(&h, "reminder-past");
    assert!(
        h.all(Role::Alert)
            .iter()
            .any(|alert| alert.node.value() == Some(zh::REMINDER_PAST))
    );
    assert_eq!(db.reminders().unwrap()[0].due(), original.due());
    h.click(Role::Button, zh::REMINDER_TOMORROW);
    h.settle();
    capture(&h, "reminder-adjust-dark");
    h.click(Role::CheckBox, zh::TO_TRAY);
    h.settle();
    h.click(Role::Button, zh::CANCEL);
    h.settle();
    assert!(!h.app.settings.to_tray && !h.app.settings.reminder_intro);
    assert_eq!(db.reminders().unwrap()[0].due(), original.due());
    h.app.center.open = true;
    h.settle();
    h.click(Role::Button, zh::SNOOZE);
    h.settle();
    h.click(Role::Button, zh::REMINDER_TOMORROW);
    h.settle();
    h.click(Role::Button, zh::CONFIRM_SNOOZE);
    h.settle();
    let tomorrow = chrono::Local::now().date_naive().succ_opt().unwrap();
    let updated = db.reminders().unwrap().pop().unwrap();
    assert_eq!(updated.display(), format!("{tomorrow} 09:00"));
    assert!(!updated.done && !updated.notified);
    h.click(Role::Button, zh::CLOSE_REMINDERS);
    h.settle();
    h.app.activate_reminder(&token);
    assert!(h.app.center.due.is_empty() && !h.app.center.open);
}

#[test]
fn relinking_a_missing_reminder_refreshes_the_selected_mail_and_dismisses_the_old_notice() {
    let (dir, mut db) = mixed_mailbox_copies();
    db.0.execute(
        "UPDATE messages SET account='work', validity=1, uid=11 WHERE key=2",
        [],
    )
    .unwrap();
    let tag = db.tag(None, "待报销", 0, 0).unwrap();
    db.apply_tag(&[2], tag, true).unwrap();
    db.priority(&[2], 1).unwrap();
    let now = crate::outbox::now();
    db.schedule(2, now - 60, now - 120).unwrap();
    db.prune("work", "INBOX", 1, &[10].into()).unwrap();

    let mut h = window(480);
    h.app.setup(Some(dir.path().to_owned()));
    let (token, _) = due_notice(&mut h, &mut db, now);
    assert!(h.app.activate_reminder(&token));
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
    h.click(Role::Button, "关联到当前选中的同账户邮件");
    h.frame();

    assert!(h.app.center.notice(&token).is_none());
    let target = &h.app.inbox.as_ref().unwrap().records[0];
    assert_eq!(target.key, 1);
    assert_eq!(target.reminder, Some(now - 60));
    assert_eq!(target.tags, [tag]);
    assert_eq!(target.priority, 1);
    assert!(!h.app.live.as_ref().unwrap().reading());
}

#[test]
fn notification_dismisses_search_and_previous_reminders_before_reading() {
    let (_dir, mut h, token) = due_trip(1280);
    h.settle();
    h.click(Role::Button, "高级搜索");
    h.settle();
    assert!(h.find(Role::Button, "全部账户").is_some());
    h.app.activate_inbox(Some("home"));
    h.settle();
    assert!(h.find(Role::Button, "全部账户").is_none());
    h.app.center.open = true;
    h.settle();
    assert!(h.find(Role::Label, "已到期").is_some());
    h.app.activate_reminder(&token);
    h.settle();
    assert!(h.find(Role::Button, "关闭提醒").is_none());
    wait_until(&mut h, |app| {
        let live = app.live.as_ref().unwrap();
        live.loaded == Some(2) && live.body.is_some()
    });
    h.settle();
    assert!(h.find(Role::Label, "冬日徒步活动报名成功").is_some());
}

#[test]
fn removing_an_account_keeps_the_other_accounts_notification_active() {
    let (dir, mut h, home) = due_trip(480);
    let mut db = Store::open(dir.path()).unwrap();
    let stamp = crate::outbox::now();
    db.schedule(1, stamp - 1, stamp - 10).unwrap();
    let (work, _) = due_notice(&mut h, &mut db, stamp);
    let live = h.app.live.as_ref().unwrap();
    let profile = live.accounts.iter().find(|a| a.id == "work").unwrap();
    db.remove_account(profile, &db.usage("work").unwrap())
        .unwrap();
    h.app.center.remove_account("work", None);
    assert_eq!(h.app.center.due.len(), 1);
    assert!(!h.app.activate_reminder(&work));
    assert!(h.app.activate_reminder(&home));
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(2));
}

#[test]
fn muted_notifications_leave_due_mail_available_after_two_restarts() {
    let (dir, mut db) = mixed_mailbox_copies();
    db.schedule(1, 100, 10).unwrap();
    let mut center = crate::components::reminders::Center::default();
    assert!(
        center
            .poll_due(&mut db, 120, false, None)
            .unwrap()
            .is_none()
    );
    assert_eq!(center.due.len(), 1);
    drop(db);
    for stamp in [130, 140] {
        let mut db = Store::open(dir.path()).unwrap();
        let mut center = crate::components::reminders::Center::default();
        assert!(
            center
                .poll_due(&mut db, stamp, true, None)
                .unwrap()
                .is_none()
        );
        assert_eq!(center.due[&1].due(), 100);
    }
}

#[test]
fn stale_notification_cannot_open_a_recreated_reminder_at_the_same_deadline() {
    let (dir, mut h, old_token) = due_trip(480);
    let mut db = Store::open(dir.path()).unwrap();
    let deadline = db.reminders().unwrap()[0].due();
    db.finish_reminder(2, false).unwrap();
    db.schedule(2, deadline, deadline - 60).unwrap();
    let (current, _) = due_notice(&mut h, &mut db, deadline);

    assert!(!h.app.activate_reminder(&old_token));
    assert!(!h.app.reading);
    assert!(h.app.activate_reminder(&current));
    assert!(h.app.reading);
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(2));
}

#[test]
fn stale_group_notification_cannot_open_an_unrelated_batch() {
    let (dir, mut db) = mixed_mailbox_copies();
    let stamp = crate::outbox::now();
    for key in [1, 2] {
        db.schedule(key, stamp - 60, stamp - 120).unwrap();
    }
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(480);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    let (first, due) = due_notice(&mut h, &mut db, stamp);
    assert_eq!(due.len(), 2);
    h.app
        .preferences
        .enter(h.app.inbox.as_ref().unwrap().library.criteria.sort);
    h.settle();
    assert!(h.app.activate_reminder(&first));
    assert!(!h.app.preferences.open);
    h.settle();
    assert!(h.find(Role::Label, "已到期").is_some());
    h.click(Role::Button, zh::CLOSE_REMINDERS);
    h.settle();

    for key in [1, 2] {
        db.finish_reminder(key, true).unwrap();
        db.schedule(key, stamp - 10, stamp - 30).unwrap();
    }
    let (next, due) = due_notice(&mut h, &mut db, stamp);
    assert_eq!(due.len(), 2);
    assert!(!h.app.activate_reminder(&first));
    assert!(!h.app.center.open);
    assert!(h.app.activate_reminder(&next));
    h.settle();
    assert!(h.find(Role::Label, "已到期").is_some());
}

#[test]
fn group_notification_keeps_a_failed_draft_visible_for_retry() {
    let (dir, mut h, _) = due_trip(480);
    let mut db = Store::open(dir.path()).unwrap();
    let stamp = crate::outbox::now();
    db.finish_reminder(2, false).unwrap();
    for key in [1, 2] {
        db.schedule(key, stamp - 1, stamp - 10).unwrap();
    }
    let (group, _) = due_notice(&mut h, &mut db, stamp);
    let live = h.app.live.as_ref().unwrap();
    live.store
        .0
        .execute_batch(
            "CREATE TEMP TRIGGER reject_draft BEFORE INSERT ON letters
         BEGIN SELECT RAISE(ABORT,'simulated write failure'); END;",
        )
        .unwrap();
    let mut draft = Editor::default();
    draft.bind(&live.accounts[0]);
    let id = draft.draft.id.clone();
    h.app.editor = Some(draft);
    h.settle();
    h.click(Role::MultilineTextInput, zh::BODY);
    h.type_text("等待重试的正文");
    assert!(h.app.activate_reminder(&group));
    h.settle();
    assert!(!h.app.editor.as_ref().unwrap().collapsed);
    assert_eq!(h.app.editor.as_ref().unwrap().body, "等待重试的正文");
    assert!(h.find(Role::Button, zh::CLOSE_REMINDERS).is_none());
    assert!(h.find(Role::Button, "另存本地").is_some());
    h.app
        .live
        .as_ref()
        .unwrap()
        .store
        .0
        .execute_batch("DROP TRIGGER reject_draft")
        .unwrap();
    h.click(Role::Button, "重试保存");
    h.settle();
    assert_eq!(db.draft(&id).unwrap().content.body, "等待重试的正文");
    assert!(h.app.activate_reminder(&group));
    h.settle();
    assert!(h.app.editor.as_ref().unwrap().collapsed);
    assert!(h.find(Role::Label, "已到期").is_some());
}

#[test]
fn notification_saves_the_draft_before_collapsing_the_editor() {
    let (dir, mut h, token) = due_trip(480);
    let db = Store::open(dir.path()).unwrap();
    let mut draft = Editor::default();
    draft.bind(&h.app.live.as_ref().unwrap().accounts[0]);
    let id = draft.draft.id.clone();
    h.app.editor = Some(draft);
    h.settle();
    h.click(Role::MultilineTextInput, zh::BODY);
    h.type_text("周六会面");
    h.key(Key::Left);
    assert!(h.app.activate_reminder(&token));
    assert!(h.app.editor.as_ref().unwrap().collapsed);
    assert_eq!(db.draft(&id).unwrap().content.body, "周六会面");
    wait_until(&mut h, |app| {
        let live = app.live.as_ref().unwrap();
        live.loaded == Some(2) && live.body.is_some()
    });
    h.settle();
    assert!(h.find(Role::Label, "冬日徒步活动报名成功").is_some());
    capture(&h, "draft-notification-narrow");
    let discard = h.get(Role::Button, zh::DISCARD).rect();
    assert!(discard.right() <= 480. - 18., "{discard:?}");
    h.click(Role::Button, zh::RESUME);
    h.settle();
    h.type_text("见");
    assert_eq!(h.app.editor.as_ref().unwrap().body, "周六会见面");
}

#[test]
fn reminder_notification_reveals_the_original_mail_and_preserves_input() {
    use crate::components::queue::{Folder, Queue};

    let (_dir, mut h, token) = due_trip(480);
    let live = h.app.live.as_mut().unwrap();
    let mut draft = Editor::default();
    draft.bind(&live.accounts[0]);
    draft.body = "保留输入的正文".into();
    h.app.editor = Some(draft);
    live.queue = Some(Queue::new(Folder::Outbox));
    h.settle();
    h.app.activate_reminder("expired");
    assert!(!h.app.editor.as_ref().unwrap().collapsed);
    assert!(h.app.live.as_ref().unwrap().queue.is_some());
    h.app.activate_reminder(&token);
    h.settle();
    assert!(h.app.editor.as_ref().unwrap().collapsed);
    assert_eq!(h.app.editor.as_ref().unwrap().body, "保留输入的正文");
    wait_until(&mut h, |app| {
        let live = app.live.as_ref().unwrap();
        live.loaded == Some(2) && live.body.is_some()
    });
    h.settle();
    assert!(h.find(Role::Label, "冬日徒步活动报名成功").is_some());
    h.key(Key::Escape);
    h.settle();
    assert!(!h.app.reading);
    h.app
        .preferences
        .enter(h.app.inbox.as_ref().unwrap().library.criteria.sort);
    h.settle();
    h.app.activate_reminder("expired");
    assert!(h.app.preferences.open);
    h.app.activate_reminder(&token);
    h.settle();
    assert!(!h.app.preferences.open);
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(2));
    assert!(h.find(Role::Label, "冬日徒步活动报名成功").is_some());
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_exported_mail_reopens_with_its_original_subject_and_bytes() {
    use crate::settings::Language;
    for (header, filename, language) in [
        ("", "message.eml", Language::Chinese),
        ("Subject:\r\n", "message.eml", Language::English),
        ("Subject: 无主题\r\n", "无主题.eml", Language::English),
    ] {
        crate::i18n::init(language);
        let raw = format!("From: user@example.org\r\n{header}\r\nBody");
        let output = tempfile::tempdir().unwrap();
        let mut h = window(1280);
        h.app.local = Some(LocalMail::file(mail::parse(raw.as_bytes()).unwrap()));
        h.app.reading = true;
        h.settle();
        let export = if language == Language::Chinese {
            h.click(Role::Button, zh::EXPORT)
        } else {
            h.click(Role::Button, crate::i18n::label!("more"));
            h.settle();
            h.click(Role::MenuItem, "Save as EML")
        };
        let (dialog, _) = export.file_dialog.unwrap();
        h.ctx.input.file_dialog = Some((dialog, vec![output.path().to_owned()]));
        h.settle();
        wait_until(&mut h, |app| !app.transfers.busy());
        let path = output.path().join(filename);
        let reopened = mail::open(&path).unwrap();
        assert_eq!(reopened.raw.as_ref(), raw.as_bytes());
    }
    crate::i18n::init(Language::Chinese);
}

#[test]
fn external_eml_opens_above_settings_and_the_outbox_without_losing_a_draft() {
    use crate::components::queue::{Folder, Queue};

    let (dir, _db) = mixed_mailbox_copies();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(480);
    h.app.inbox = Some(live.inbox().unwrap());
    let mut draft = Editor::default();
    draft.bind(&live.accounts[0]);
    draft.body = "保留输入的正文".into();
    h.app.editor = Some(draft);
    live.queue = Some(Queue::new(Folder::Outbox));
    h.app.live = Some(live);
    h.settle();
    h.app.load("assets/mail/trip.eml".into());
    wait_until(&mut h, |app| app.local.is_some());
    h.settle();
    assert!(
        h.find(Role::Label, "冬日徒步活动报名成功").is_some(),
        "outbox covered external EML"
    );
    let draft = h.app.editor.as_ref().unwrap();
    assert!(draft.collapsed);
    assert_eq!(draft.body, "保留输入的正文");
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.local.is_none());
    assert!(
        h.app
            .live
            .as_ref()
            .unwrap()
            .queue
            .as_ref()
            .is_some_and(|queue| queue.folder == Folder::Outbox)
    );
    h.app
        .preferences
        .enter(h.app.inbox.as_ref().unwrap().library.criteria.sort);
    h.settle();
    h.app.load(dir.path().join("missing.eml"));
    wait_until(&mut h, |app| app.loading.is_none());
    h.settle();
    assert!(h.app.preferences.open);
    assert!(h.app.editor.is_some());
    assert!(h.find(Role::Label, zh::READ_FAILED).is_some());
    h.app.load("assets/mail/ride.eml".into());
    wait_until(&mut h, |app| app.local.is_some());
    h.settle();
    assert!(
        h.find(Role::Label, "周六的骑行路线").is_some(),
        "settings covered external EML"
    );
    h.key(Key::Escape);
    h.settle();
    assert!(
        h.app.preferences.open,
        "leaving the local EML lost the settings page"
    );
}

#[test]
fn mailto_sender_picker_can_open_from_settings_without_submitting_mail() {
    let (dir, db) = mixed_mailbox_copies();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    Account::set_default_sender(&mut live.accounts, &db, None).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.app
        .preferences
        .enter(h.app.inbox.as_ref().unwrap().library.criteria.sort);
    h.settle();
    h.click(Role::Link, zh::NETWORK_DATA);
    h.settle();
    h.click(Role::ComboBox, zh::CONNECTION_MODE);
    h.settle();
    h.click(Role::ListBoxOption, zh::PROXY_HTTP);
    h.settle();
    h.click(Role::TextInput, zh::PROXY_PORT);
    h.type_text("8080");
    h.settle();
    let open_link = |h: &mut Harness<Posta>| {
        h.app.compose(Editor::mailto(
            "m+tag@example.org".into(),
            "咨询活动日程".into(),
            "请告知时间".into(),
        ));
        h.settle();
    };
    open_link(&mut h);
    assert!(
        h.find(Role::Button, "使用 work@example.org").is_some(),
        "settings covered sender picker"
    );
    h.click(Role::Button, "取消");
    h.settle();
    assert!(h.app.preferences.open);
    assert_eq!(
        h.get(Role::TextInput, zh::PROXY_PORT).node.value(),
        Some("8080")
    );
    assert!(h.app.sender_picker.is_none() && h.app.editor.is_none());
    assert!(db.entries().unwrap().is_empty());
    open_link(&mut h);
    h.click(Role::Button, "使用 work@example.org");
    h.settle();
    assert!(!h.app.preferences.open);
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.to, "m+tag@example.org");
    assert_eq!(editor.subject, "咨询活动日程");
    assert_eq!(editor.body, "请告知时间");
    assert!(h.find(Role::Label, zh::MAILTO_NOTICE).is_some());
    capture(&h, "mailto-compose");
    h.resize(480, 600);
    h.ctx.set_themes(Palette::theme(true), Palette::theme(true));
    h.settle();
    assert!(h.find(Role::Label, zh::MAILTO_NOTICE).is_some());
    let send = h.get(Role::Button, zh::SEND).rect();
    assert!(send.y >= 0. && send.y + send.h <= 600., "{send:?}");
    capture(&h, "mailto-compose-dark");
    h.resize(1280, 800);
    h.settle();
    assert!(db.entries().unwrap().is_empty());
    h.click(Role::Button, "保存并关闭");
    h.settle();
    assert!(
        h.app.preferences.open,
        "closing the mailto draft lost the settings page"
    );
    assert_eq!(
        h.get(Role::TextInput, zh::PROXY_PORT).node.value(),
        Some("8080")
    );
}

#[test]
fn opening_a_local_mail_supersedes_narrow_batch_actions() {
    let (dir, _db) = mixed_mailbox_copies();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(480);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    for label in [zh::SELECT_MAIL, zh::SELECT_ALL, zh::BATCH_ACTIONS] {
        h.click(Role::Button, label);
        h.settle();
    }
    h.app.load("assets/mail/ride.eml".into());
    wait_until(&mut h, |app| app.local.is_some());
    h.settle();
    assert!(
        h.find(Role::Label, "周六的骑行路线").is_some(),
        "batch selection hid local mail"
    );
    assert!(!h.app.live.as_ref().unwrap().actions.selecting);
    h.move_to((300., 387.));
    h.settle();
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::Button, zh::SELECT_MAIL).is_some());
}

#[test]
fn narrow_batch_keeps_only_checked_messages_after_returning_from_the_panel() {
    let (dir, db) = mixed_mailbox_copies();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(480);
    h.resize(480, 600);
    h.app.settings.auto_read = 0;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    let click = |h: &mut Harness<Posta>, label: &str| {
        h.click(Role::Button, label);
        h.settle();
    };
    click(&mut h, zh::SELECT_MAIL);
    assert!(h.get(Role::Button, zh::BATCH_ACTIONS).node.is_disabled());
    click(&mut h, zh::SELECT_ALL);
    capture(&h, "batch-list-narrow");
    assert_eq!(h.all(Role::CheckBox).len(), 2);
    click(&mut h, zh::BATCH_ACTIONS);
    capture(&h, "batch-panel-narrow");
    h.ctx.set_themes(Palette::theme(true), Palette::theme(true));
    h.resize(760, 600);
    h.settle();
    capture(&h, "batch-panel-dark");
    assert!(h.get(Role::Button, zh::TARGET_FOLDER).node.is_disabled());
    h.resize(480, 600);
    h.settle();
    assert!(h.get(Role::Button, zh::TARGET_FOLDER).node.is_disabled());
    assert!(h.find(Role::Label, zh::MIXED_MOVE).is_some());
    assert_eq!(
        h.all(Role::Button)
            .iter()
            .filter(|b| b.name() == Some(zh::ADD_STAR))
            .count(),
        1
    );
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::Label, &zh::selected_count(2)).is_some());
    h.click(
        Role::CheckBox,
        &zh::select_message("work@example.org", "发票副本"),
    );
    h.settle();
    assert_eq!(h.app.live.as_ref().unwrap().actions.keys, [2].into());
    click(&mut h, zh::BATCH_ACTIONS);
    assert!(!h.get(Role::Button, zh::TARGET_FOLDER).node.is_disabled());
    click(&mut h, zh::BACK);
    assert!(h.find(Role::Label, &zh::selected_count(1)).is_some());
    click(&mut h, zh::BATCH_ACTIONS);
    click(&mut h, zh::MARK_READ);
    assert!(h.find(Role::Button, zh::SELECT_MAIL).is_some());
    let rows = db.index().unwrap();
    assert!(rows[0].unread && !rows[1].unread);
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_pop_folders_translate_without_renaming_imap_or_move_targets() {
    use crate::settings::Language;
    crate::i18n::init(Language::Chinese);
    let (dir, db) = mixed_mailbox_copies();
    db.0.execute_batch("
        INSERT INTO folders VALUES ('home','归档',0),('home','回收站',0),('home','垃圾邮件',0),('work','归档',1);
    ").unwrap();
    db.pin("home", "归档", true).unwrap();
    db.pin("work", "归档", true).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.get(Role::Link, "归档 · home@example.org");
    h.click(Role::Button, "切换语言");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    h.get(Role::Link, "归档 · work@example.org");
    h.get(Role::Link, "Archive · home@example.org");
    let actions = &mut h.app.live.as_mut().unwrap().actions;
    actions.selecting = true;
    actions.keys.insert(2);
    h.settle();
    h.click(Role::Button, "Move to folder");
    h.settle();
    h.get(Role::MenuItem, "Move to Trash");
    h.get(Role::MenuItem, "Move to Junk");
    h.click(Role::MenuItem, "Move to Archive");
    h.settle();
    assert_eq!(db.locate(2).unwrap().folder, "归档");
    h.click(Role::Link, "Archive · home@example.org");
    h.settle();
    h.get(Role::Label, "Archive");
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(2));
    db.0.execute("INSERT INTO roles VALUES('home','junk','垃圾邮件')", [])
        .unwrap();
    h.secondary_click_at(h.get(Role::Link, "Junk").center());
    h.settle();
    h.get(Role::MenuItem, "Empty Junk");
    h.click(Role::MenuItem, "Add to favorites");
    snapshot(&mut h);
    h.settle();
    h.click(Role::Link, "Junk · home@example.org");
    h.settle();
    h.click(Role::Button, "Folder actions");
    h.settle();
    h.get(Role::MenuItem, "Empty Junk");
    h.click(Role::MenuItem, "Unpin");
    snapshot(&mut h);
    h.settle();
    h.click(Role::Button, "List actions");
    h.settle();
    h.click(Role::MenuItem, "Empty Junk");
    h.settle();
    h.get(Role::Heading, "Empty “Junk”?");
    assert!(h.all(Role::Label).iter().any(|label| {
        label
            .name()
            .is_some_and(|text| text.starts_with("home@example.org · 0 messages"))
    }));
    h.click(Role::Button, "Cancel");
    h.settle();
    crate::i18n::init(Language::Chinese);
}

#[test]
fn batch_move_uses_the_checked_mailbox_even_with_another_preview() {
    let (dir, db) = mixed_mailbox_copies();
    db.0.execute_batch(
        "
        INSERT INTO folders VALUES ('home','Receipts',0),('work','Reports',1);
    ",
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
    h.click(Role::Button, "列表操作");
    h.settle();
    h.click(Role::MenuItem, "移动与批量操作");
    h.settle();
    h.click(Role::Button, "多选");
    h.settle();
    let home = h
        .all(Role::ListBoxOption)
        .into_iter()
        .find(|row| row.name().is_some_and(|s| s.contains("home@example.org")))
        .unwrap();
    h.click_at(home.center());
    h.settle();
    assert_eq!(h.app.live.as_ref().unwrap().actions.keys, [2].into());
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
    h.click(Role::Button, zh::TARGET_FOLDER);
    h.settle();
    assert!(h.find(Role::MenuItem, "移至 Reports").is_none());
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::MenuItem, "移至 Receipts").is_none());
    assert_eq!(
        h.app.live.as_ref().unwrap().actions.keys,
        [2].into(),
        "closing a folder menu lost the selection"
    );
    h.click(Role::Button, zh::TARGET_FOLDER);
    h.settle();
    h.click(Role::MenuItem, "移至 Receipts");
    h.settle();
    assert_eq!(db.locate(2).unwrap().folder, "Receipts");
    assert_eq!(db.locate(1).unwrap().folder, "INBOX");
}

#[test]
fn batch_restore_routes_each_copy_to_its_own_inbox() {
    let (dir, db) = mixed_mailbox_copies();
    db.0.execute_batch(
        "
        INSERT INTO folders VALUES ('home','Junk',0),('work','Trash',1);
        INSERT INTO roles VALUES ('home','junk','Junk'),('work','trash','Trash');
        UPDATE messages SET folder=CASE account WHEN 'home' THEN 'Junk' ELSE 'Trash' END;
    ",
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut inbox = live.inbox().unwrap();
    inbox.library.start(
        Criteria {
            include_deleted: true,
            keyword: "发票".into(),
            ..Default::default()
        },
        &mut inbox.query,
    );
    inbox.refresh();
    assert_eq!(inbox.visible.len(), 2);
    let mut h = window(1280);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(inbox);
    h.app.live = Some(live);
    h.settle();
    let first = h.all(Role::ListBoxOption)[0].center();
    h.click_at(first);
    h.settle();
    h.shortcut(Shortcut::command('a'));
    h.settle();
    assert_eq!(h.app.live.as_ref().unwrap().actions.keys, [1, 2].into());
    h.click(Role::Button, "移回收件箱");
    h.settle();
    assert_eq!(db.locate(2).unwrap().folder, "INBOX");
    let target: String =
        db.0.query_row(
            "SELECT target FROM actions WHERE message=1 AND kind='move'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(target, "INBOX");
    assert!(db.index().unwrap().iter().all(|r| r.unread));
}

#[test]
fn keyboard_ranges_restart_at_the_new_selection_after_exiting_multiselect() {
    let (dir, db) = mixed_mailbox_copies();
    db.0.execute_batch("
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES(3,'home','INBOX',0,11,unixepoch()-30,'测试','a@example.org','第三封','',1,0,0),
              (4,'home','INBOX',0,12,unixepoch()-40,'测试','a@example.org','第四封','',1,0,0);
    ").unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click_at((351., 177.));
    h.settle();
    h.shortcut(Shortcut::new(Key::Down).shift());
    h.settle();
    let selection = |h: &Harness<Posta>| h.app.live.as_ref().unwrap().actions.keys.clone();
    assert_eq!(selection(&h), [1, 2].into());
    capture(&h, "keyboard-batch");
    h.click_at(
        h.all(Role::Button)
            .into_iter()
            .find(|b| b.name() == Some(zh::CANCEL_SELECTION))
            .unwrap()
            .center(),
    );
    h.settle();
    let third = h.get(Role::Label, "第三封").center();
    h.click_at(third);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(3));
    h.shortcut(Shortcut::new(Key::Down).shift());
    h.settle();
    assert_eq!(
        selection(&h),
        [3, 4].into(),
        "previous range leaked into the new selection"
    );
    h.shortcut(Shortcut::command('q'));
    h.settle();
    let unread: Vec<_> = db
        .index()
        .unwrap()
        .into_iter()
        .filter(|r| r.unread)
        .map(|r| r.key)
        .collect();
    assert_eq!(unread, [1, 2]);
}

#[test]
fn star_controls_respect_read_only_mail_and_local_copies() {
    let (dir, db) = mixed_mailbox_copies();
    db.0.execute("INSERT INTO rights VALUES('work','INBOX',1,'star')", [])
        .unwrap();
    db.0.execute(
        "UPDATE messages SET subject='电子发票已开具',sender='云行出行',address='bill@trip.example',body=?1",
        [include_bytes!("../../../assets/mail/invoice.eml").as_slice()],
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    wait_until(&mut h, |app| app.live.as_ref().unwrap().body.is_some());
    h.settle();
    let locked: Vec<_> = h
        .all(Role::Button)
        .into_iter()
        .filter(|b| b.name() == Some(zh::STAR_LOCKED))
        .collect();
    assert_eq!(locked.len(), 2);
    assert!(locked.iter().all(|b| b.node.is_disabled()));
    h.click_at((351., 177.));
    h.settle();
    h.key(Key::Space);
    h.settle();
    assert!(!db.index().unwrap()[0].starred);
    assert_eq!(
        h.app.message.map(crate::i18n::Notice::text),
        Some(zh::STAR_LOCKED)
    );
    h.app.message = None;
    h.settle();
    h.secondary_click_at((351., 177.));
    h.settle();
    capture(&h, "star-readonly");
    assert!(h.get(Role::MenuItem, zh::STAR_LOCKED).node.is_disabled());
    h.key(Key::Escape);
    h.settle();
    let click = |h: &mut Harness<Posta>, name: &str| {
        h.click(Role::Button, name);
        h.settle();
    };
    click(&mut h, "列表操作");
    h.click(Role::MenuItem, "移动与批量操作");
    h.settle();
    let batch_star = |h: &Harness<Posta>| {
        let y = h.get(Role::Button, zh::REMOVE_STAR).center().1;
        h.all(Role::Button)
            .into_iter()
            .find(|b| b.name() == Some(zh::ADD_STAR) && (b.center().1 - y).abs() < 5.)
            .unwrap()
    };
    assert!(batch_star(&h).node.is_disabled());
    click(&mut h, "多选");
    click(&mut h, "全选");
    capture(&h, "star-mixed");
    assert!(h.find(Role::Label, zh::STAR_SELECTION_LOCKED).is_some());
    let button = batch_star(&h);
    assert!(!button.node.is_disabled());
    h.click_at(button.center());
    h.settle();
    let summary = h
        .app
        .live
        .as_ref()
        .unwrap()
        .actions
        .summary
        .as_ref()
        .unwrap()
        .to_string();
    assert!(
        summary.contains("已受理 1 封，失败 0 封") && summary.contains("已受理 0 封，失败 1 封"),
        "{summary}"
    );
    let records = db.index().unwrap();
    assert!(!records[0].starred && !records[0].pending);
    assert!(records[1].starred && !records[1].pending);
    assert!(records.iter().all(|r| r.unread));
}

#[test]
fn single_read_and_star_updates_skip_the_top_summary_banner() {
    let (dir, db) = mixed_mailbox_copies();
    db.0.execute(
        "UPDATE messages SET body=?1",
        [include_bytes!("../../../assets/mail/invoice.eml").as_slice()],
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    wait_until(&mut h, |app| app.live.as_ref().unwrap().body.is_some());
    h.settle();
    let row_rect = h.all(Role::ListBoxOption)[0].rect();
    let row_center = (row_rect.x + row_rect.w * 0.5, row_rect.y + row_rect.h * 0.5);
    let initial_y = row_rect.y;

    // Mark the single unread message as read via context menu.
    h.secondary_click_at(row_center);
    h.settle();
    h.click(Role::MenuItem, crate::i18n::label!("mark-as-read"));
    h.settle();
    assert!(h.app.live.as_ref().unwrap().actions.summary.is_none());
    assert_eq!(h.all(Role::ListBoxOption)[0].rect().y, initial_y);
    assert!(!db.index().unwrap()[0].unread);

    // Mark the single read message back as unread via context menu.
    h.secondary_click_at(row_center);
    h.settle();
    h.click(Role::MenuItem, crate::i18n::label!("mark-as-unread"));
    h.settle();
    assert!(h.app.live.as_ref().unwrap().actions.summary.is_none());
    assert_eq!(h.all(Role::ListBoxOption)[0].rect().y, initial_y);
    assert!(db.index().unwrap()[0].unread);

    // Star the single message via context menu.
    h.secondary_click_at(row_center);
    h.settle();
    h.click(Role::MenuItem, crate::i18n::label!("add-star"));
    h.settle();
    assert!(h.app.live.as_ref().unwrap().actions.summary.is_none());
    assert_eq!(h.all(Role::ListBoxOption)[0].rect().y, initial_y);
    assert!(db.index().unwrap()[0].starred);

    // If a single-message Read fails (e.g. server right denied), the summary still reports it.
    db.0.execute("INSERT INTO rights VALUES('work','INBOX',1,'read')", [])
        .unwrap();
    h.secondary_click_at(row_center);
    h.settle();
    h.click(Role::MenuItem, crate::i18n::label!("mark-as-read"));
    h.settle();
    let summary = h
        .app
        .live
        .as_ref()
        .unwrap()
        .actions
        .summary
        .as_ref()
        .expect("single-message failure must still report summary")
        .to_string();
    assert!(summary.contains("已受理 0 封，失败 1 封"), "{summary}");
    assert!(db.index().unwrap()[0].unread);
}

#[test]
fn mail_row_star_keeps_keyboard_focus_on_an_unselected_message() {
    let mut h = window(1280);
    h.settle();
    let row = h.all(Role::ListBoxOption)[1].name().unwrap().to_owned();
    tab_to(&mut h, Role::ListBoxOption, &row);
    h.key(Key::Tab);
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some(zh::ADD_STAR));
    capture(&h, "mail-row-star-focus");
    h.key(Key::Enter);
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    assert!(inbox.headers[1].starred);
    assert_eq!(inbox.selected, Some(0));
}

#[test]
fn mail_row_keyboard_focus_shows_all_tags_and_escape_keeps_the_row() {
    let (dir, mut db) = mixed_mailbox_copies();
    for label in ["发票", "待报销"] {
        let tag = db.tag(None, label, 0, 0).unwrap();
        db.apply_tag(&[1, 2], tag, true).unwrap();
    }
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    let first = h.all(Role::ListBoxOption)[0].name().unwrap().to_owned();
    tab_to(&mut h, Role::ListBoxOption, &first);
    h.settle();
    let focused = h.focused().unwrap().id;
    assert!(first.contains("发票") && first.contains("待报销"));
    assert_eq!(h.all(Role::Tooltip).len(), 1);
    capture(&h, "mail-row-tags");
    h.key(Key::Escape);
    h.settle();
    assert!(h.all(Role::Tooltip).is_empty());
    assert_eq!(h.focused().unwrap().id, focused);
    h.key(Key::Down);
    h.settle();
    assert_ne!(h.focused().unwrap().id, focused);
}

#[test]
fn mixed_mailboxes_keep_distinct_tags_when_a_group_is_removed() {
    let (dir, mut db) = mixed_mailbox_copies();
    let finance = db.group(None, "财务").unwrap();
    let invoice = db.tag(None, "发票", finance, 0).unwrap();
    let personal = db.tag(None, "发票", 0, 1).unwrap();
    let travel = db.tag(None, "差旅", 0, 2).unwrap();
    db.apply_tag(&[1], invoice, true).unwrap();
    db.apply_tag(&[2], personal, true).unwrap();
    assert!(db.remove_group(finance).is_err());

    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    let click = |h: &mut Harness<Posta>, name: &str| {
        h.click(Role::Button, name);
        h.settle();
    };
    let panel = |h: &mut Harness<Posta>| {
        click(h, "列表操作");
        h.click(Role::MenuItem, "标签与优先级");
        h.settle();
    };
    let tag_action = |h: &mut Harness<Posta>, tag: &str, action: &str| {
        let y = h.get(Role::Label, tag).center().1;
        let item = h
            .all(Role::Button)
            .into_iter()
            .find(|b| b.name() == Some(action) && (b.center().1 - y).abs() < 15.)
            .unwrap();
        h.click_at(item.center());
        h.settle();
    };
    click(&mut h, "列表操作");
    h.click(Role::MenuItem, "移动与批量操作");
    h.settle();
    click(&mut h, "多选");
    click(&mut h, "全选");
    click(&mut h, zh::BATCH_TAGS);
    capture(&h, "tag-mixed");
    assert_eq!(
        h.all(Role::Label)
            .into_iter()
            .filter(|l| l.name() == Some("部分选中 · 1/2 封"))
            .count(),
        2
    );
    assert!(h.find(Role::Label, "未选中 · 0/2 封").is_some());
    tag_action(&mut h, "财务 · 发票", "添加");
    assert!(h.find(Role::Label, "全部选中 · 2/2 封").is_some());
    click(&mut h, "编辑组");
    click(&mut h, zh::DELETE_GROUP);
    assert!(h.find(Role::Label, &zh::group_conflict("发票")).is_some());
    assert_eq!(db.catalog().unwrap().groups.len(), 1);
    capture(&h, "tag-name-conflict");

    tag_action(&mut h, "财务 · 发票", "编辑");
    h.click(Role::TextInput, "标签名称");
    h.shortcut(Shortcut::command('a'));
    h.type_text("税票");
    click(&mut h, "保存标签");
    tag_action(&mut h, "差旅", "编辑");
    click(&mut h, "财务");
    click(&mut h, "保存标签");
    tag_action(&mut h, "财务 · 差旅", "添加");
    click(&mut h, "完成");
    h.key(Key::Escape);
    h.settle();
    click(&mut h, "财务");
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 2);
    click(&mut h, "发票");
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(2));
    panel(&mut h);
    click(&mut h, zh::DELETE_GROUP);
    capture(&h, "tag-remove-group");
    click(&mut h, zh::CANCEL);
    assert_eq!(db.catalog().unwrap().groups.len(), 1);
    click(&mut h, zh::DELETE_GROUP);
    click(&mut h, zh::DELETE_GROUP);
    let catalog = db.catalog().unwrap();
    assert!(catalog.groups.is_empty());
    assert_eq!(catalog.tags.len(), 3);
    assert!(catalog.tags.iter().all(|t| t.parent == 0));
    assert!(
        catalog
            .tags
            .iter()
            .any(|t| t.id == invoice && t.name == "税票" && t.count == 2)
    );
    tag_action(&mut h, "税票", "编辑");
    click(&mut h, "删除标签");
    assert!(
        h.find(Role::Label, "解除 2 封邮件的标签关联，保留邮件。")
            .is_some()
    );
    click(&mut h, "删除标签");
    click(&mut h, "完成");
    let rows = db.index().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert!(row.tags.contains(&travel));
        assert!(!row.tags.contains(&invoice));
        assert_eq!(row.tags.contains(&personal), row.account == "home");
    }
}

#[test]
fn repairing_a_smart_folder_keeps_valid_scope_and_deleting_it_preserves_mail() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("claims@example.org");
    account.paused = true;
    account.id = "claims".into();
    account.save(&db, None).unwrap();
    db.0.execute_batch("
        INSERT INTO folders VALUES('claims','INBOX',1),('claims','Archive',1);
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES (1,'claims','INBOX',1,1,unixepoch(),'出行','a@example.org','本月电子发票','',0,0,1),
               (2,'claims','INBOX',1,2,unixepoch(),'出行','a@example.org','发票副本','',0,0,1),
               (3,'claims','Archive',1,3,unixepoch(),'出行','a@example.org','已归档发票','',0,0,1);
    ").unwrap();
    let group = db.group(None, "财务").unwrap();
    let invoice = db.tag(None, "发票", group, 0).unwrap();
    let claim = db.tag(None, "待报销", group, 1).unwrap();
    db.apply_tag(&[1, 2, 3], invoice, true).unwrap();
    db.apply_tag(&[1, 3], claim, true).unwrap();
    let criteria = Criteria {
        accounts: vec![account.id.clone()],
        folder: Some("INBOX".into()),
        group: Some(group),
        month: true,
        tags: vec![invoice, claim],
        all_tags: true,
        ..Default::default()
    };
    let id = db.save_search(None, "本月待报销", &criteria).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let inbox = live.inbox().unwrap();
    let mut h = window(1280);
    h.app.live = Some(live);
    h.app.inbox = Some(inbox);
    h.settle();
    h.click(Role::Button, "本月待报销");
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    assert_eq!(inbox.visible.len(), 1);
    assert_eq!(inbox.key(), Some(1));
    db.apply_tag(&[1], claim, false).unwrap();
    h.app.live.as_mut().unwrap().reload = true;
    wait_until(&mut h, |app| app.inbox.as_ref().unwrap().visible.is_empty());
    db.0.execute("DELETE FROM tags WHERE id=?1", [claim])
        .unwrap();
    h.app.live.as_mut().unwrap().reload = true;
    wait_until(&mut h, |app| app.inbox.as_ref().unwrap().library.invalid);
    h.settle();
    assert!(
        h.find(Role::Label, "条件已失效，请编辑范围或标签")
            .is_some()
    );
    capture(&h, "smart-invalid");
    h.click(Role::Button, "编辑条件");
    h.settle();
    h.scroll_at((1060., 512.), 0., 900.);
    h.settle();
    capture(&h, "smart-repair");
    h.click(Role::Button, "移除失效条件");
    h.settle();
    let draft = &h.app.inbox.as_ref().unwrap().library.editing;
    assert_eq!(draft.folder, criteria.folder);
    assert_eq!(draft.group, Some(group));
    assert_eq!(draft.accounts, criteria.accounts);
    assert_eq!(draft.tags, vec![invoice]);
    h.click(Role::Button, "更新智能文件夹");
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    assert!(!inbox.library.invalid);
    assert_eq!(inbox.visible.len(), 2);
    assert_eq!(inbox.library.smart, Some(id));
    let saved = db.catalog().unwrap().searches.remove(0).2;
    assert_eq!(saved.folder, criteria.folder);
    assert_eq!(saved.group, Some(group));
    assert_eq!(saved.tags, vec![invoice]);
    h.click(Role::Button, zh::EXIT_SEARCH);
    h.settle();
    h.click(Role::Button, "本月待报销");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 2);
    h.click(Role::Button, "排序方式 · 时间倒序");
    h.settle();
    h.click(Role::MenuItemCheckBox, "星标优先");
    h.settle();
    let scope = format!("search:{id}");
    assert_eq!(db.view_sort(&scope).unwrap(), 1);
    capture(&h, "smart-restored");
    h.click(Role::Button, "编辑条件");
    h.settle();
    h.scroll_at((1060., 512.), 0., 900.);
    h.settle();
    h.click(Role::Button, "删除智能文件夹");
    h.settle();
    assert!(db.catalog().unwrap().searches.is_empty());
    assert_eq!(db.view_sort(&scope).unwrap(), 0);
    assert!(h.find(Role::Button, "本月待报销").is_none());
    assert!(h.app.inbox.as_ref().unwrap().library.smart.is_none());
    let records = db.index().unwrap();
    assert_eq!(records.len(), 3);
    assert!(records.iter().all(|r| r.tags == vec![invoice]));
}

#[test]
fn pinned_folders_keep_account_identity_and_unread_navigation_stays_in_scope() {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    for (id, label) in [("work", "工作"), ("home", "个人")] {
        let mut account = Account::preset(&format!("{id}@example.org"));
        account.id = id.into();
        account.label = label.into();
        account.paused = true;
        account.primary = id == "work";
        account.save(&db, None).unwrap();
    }
    db.0.execute_batch("
        INSERT INTO folders VALUES('work','INBOX',1),('home','INBOX',1),
                                  ('work','Trips',1),('home','Trips',1),('work','Tasks',1);
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES (1,'work','Trips',1,1,110,'出行','a@example.org','出差','',1,0,0),
               (2,'home','Trips',1,1,108,'出行','a@example.org','度假','',1,0,0),
               (3,'work','Tasks',1,1,109,'工作','b@example.org','新任务','',1,0,0),
               (4,'work','Tasks',1,2,107,'工作','b@example.org','已读任务','',0,0,0),
               (5,'work','Tasks',1,3,106,'工作','b@example.org','星标任务','',1,1,0),
               (6,'work','Tasks',1,4,105,'工作','b@example.org','旧任务','',1,0,0),
               (7,'home','INBOX',1,1,104,'个人','c@example.org','已读通知','',0,0,0);
    ").unwrap();
    db.0.execute(
        "UPDATE messages SET body=?1",
        [include_bytes!("../../../assets/mail/ride.eml").as_slice()],
    )
    .unwrap();
    db.pin("work", "Trips", true).unwrap();
    db.pin("home", "Trips", true).unwrap();
    db.pin("work", "Tasks", true).unwrap();
    db.pin("home", "INBOX", true).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let work = "Trips · 工作";
    let home = "Trips · 个人";
    let tasks = "Tasks · 工作";
    let inbox = live.inbox().unwrap();
    let mut h = window(1280);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(inbox);
    h.app.live = Some(live);
    h.settle();
    h.click(Role::Link, home);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(2));
    let wait_for_body = |h: &mut Harness<Posta>, key| {
        wait_until(h, |app| {
            app.live
                .as_ref()
                .is_some_and(|live| live.loaded == Some(key) && live.body.is_some())
        });
    };
    wait_for_body(&mut h, 2);
    h.settle();
    capture(&h, "pins-home");
    h.click(Role::Button, "整理");
    h.settle();
    capture(&h, "pins-menu");
    h.click(Role::MenuItem, "置顶");
    h.settle();
    let pins = db.catalog().unwrap().pins;
    assert_eq!(pins[0], ("home".into(), "Trips".into()));
    assert_eq!(pins[1], ("work".into(), "Trips".into()));
    h.click(Role::Button, "整理");
    h.settle();
    h.click(Role::MenuItem, "取消固定");
    snapshot(&mut h);
    h.settle();
    assert!(h.find(Role::Link, home).is_none());
    assert!(h.find(Role::Link, work).is_some());
    assert!(
        db.folders()
            .unwrap()
            .contains(&("home".into(), "Trips".into()))
    );
    assert!(db.index().unwrap().iter().any(|r| r.key == 2));
    h.click(Role::Link, tasks);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 4);
    h.click(Role::RadioButton, zh::UNREAD);
    h.click(Role::Button, "排序方式 · 时间倒序");
    h.settle();
    h.click(Role::MenuItemCheckBox, "星标优先");
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    assert_eq!(inbox.visible.len(), 3);
    assert_eq!(
        [inbox.row_key(0), inbox.row_key(1), inbox.row_key(2)],
        [Some(5), Some(3), Some(6)]
    );
    assert_eq!(db.view_sort("folder:work:Tasks").unwrap(), 1);
    h.click(Role::Link, work);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
    h.click(Role::Link, tasks);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(5));
    assert!(h.find(Role::Button, zh::EXIT_SEARCH).is_none());
    h.click_at((350., 176.));
    h.settle();
    wait_for_body(&mut h, 5);
    h.settle();
    capture(&h, "pins-tasks");
    for key in [3, 6] {
        h.key(Key::F8);
        h.settle();
        assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(key));
        wait_for_body(&mut h, key);
    }
    h.key(Key::F8);
    h.settle();
    capture(&h, "pins-wrap");
    h.click(Role::Button, "取消");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(6));
    h.key(Key::F8);
    h.settle();
    h.click(Role::Button, "从头查找");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(5));
    h.key(Key::F8);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(3));
    assert_eq!(db.index().unwrap().iter().filter(|r| r.unread).count(), 5);

    h.click(Role::RadioButton, zh::ALL);
    h.click(Role::Link, "收件箱 · 个人");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(7));
    h.click_at((350., 176.));
    h.key(Key::F8);
    h.settle();
    capture(&h, "pins-read");
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(7));
    assert!(h.find(Role::Label, "当前范围内没有未读邮件").is_some());
}

#[test]
fn contact_files_retry_only_missing_attachments_across_accounts() {
    let dir = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    std::fs::write(output.path().join("work.pdf"), b"existing").unwrap();
    let db = Store::open(dir.path()).unwrap();
    for id in ["work", "home"] {
        let mut profile = Account::preset(&format!("{id}@example.org"));
        profile.id = id.into();
        profile.paused = true;
        profile.primary = id == "work";
        profile.save(&db, None).unwrap();
    }
    db.0.execute_batch("
        INSERT INTO folders VALUES('work','INBOX',1),('home','INBOX',1);
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES (1,'work','INBOX',1,1,110,'陈晨','chen@example.org','工作行程','',0,0,1),
               (2,'home','INBOX',1,1,109,'陈晨','chen@example.org','个人行程','',0,0,1),
               (3,'home','INBOX',1,2,108,'陈晨','other@example.org','其他行程','',0,0,1);
    ").unwrap();
    let mail = |file: &str| {
        format!(
        "From: Chen <chen@example.org>\r\nTo: me@example.org\r\nSubject: Plan\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=test\r\n\r\n--test\r\nContent-Type: text/plain\r\n\r\nPlan\r\n--test\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{file}\"\r\n\r\n{file}\r\n--test--\r\n"
    ).into_bytes()
    };
    for (key, name) in [(1, "work.pdf"), (2, "home.pdf"), (3, "other.pdf")] {
        let raw = mail(name);
        let message = mail_parser::MessageParser::default().parse(&raw).unwrap();
        crate::catalog::index_mail(&db.0, key, &message, None, true).unwrap();
        if key != 2 {
            db.0.execute(
                "UPDATE messages SET body=?1 WHERE key=?2",
                rusqlite::params![raw, key],
            )
            .unwrap();
        }
    }
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    wait_until(&mut h, |app| app.live.as_ref().unwrap().body.is_some());
    h.settle();
    h.click(Role::Button, "联系人菜单");
    h.settle();
    h.click(Role::MenuItem, "往来邮件");
    h.settle();
    h.click(Role::Button, "chen@example.org");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 1);
    h.click(Role::Button, "往来附件");
    h.settle();
    h.click(Role::CheckBox, "work.pdf");
    h.settle();
    assert!(h.find(Role::Button, "另存选中附件 (1)").is_some());
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, "全部账户");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 2);
    h.click(Role::Button, "往来附件");
    h.settle();
    assert!(h.find(Role::Button, "另存选中附件 (0)").is_some());
    h.click(Role::RadioButton, "当前账户");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 1);
    assert!(h.find(Role::CheckBox, "home.pdf").is_none());
    h.resize(480, 600);
    let original = {
        let records = &mut h.app.inbox.as_mut().unwrap().records;
        let file = &mut records.iter_mut().find(|r| r.key == 1).unwrap().files[0];
        std::mem::replace(&mut file.name, format!("{}.pdf", "往来附件测试".repeat(15)))
    };
    h.settle();
    capture(&h, "contact-long");
    let full_name = format!("{}.pdf", "往来附件测试".repeat(15));
    assert!(h.find(Role::CheckBox, &full_name).is_some());
    let locate = h.get(Role::Button, zh::LOCATE).rect();
    assert!(locate.x + locate.w <= 480., "{locate:?}");
    let records = &mut h.app.inbox.as_mut().unwrap().records;
    records.iter_mut().find(|r| r.key == 1).unwrap().files[0].name = original;
    h.resize(1280, 800);
    h.settle();
    h.click(Role::RadioButton, "全部账户");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().visible.len(), 2);
    h.click(Role::RadioButton, "图片");
    h.settle();
    assert!(h.find(Role::CheckBox, "work.pdf").is_none());
    h.click(Role::RadioButton, "PDF");
    h.settle();
    assert!(h.find(Role::CheckBox, "work.pdf").is_some());
    h.click(Role::RadioButton, "近 90 天");
    h.settle();
    assert!(h.find(Role::CheckBox, "work.pdf").is_none());
    h.click(Role::RadioButton, "自定义");
    h.settle();
    h.click(Role::TextInput, zh::START_DATE);
    h.type_text("2025-02-29");
    h.settle();
    assert!(h.find(Role::Label, zh::INVALID_DATES).is_some());
    h.click(Role::RadioButton, "不限");
    h.settle();
    h.resize(480, 600);
    h.settle();
    capture(&h, "contact-narrow");
    h.resize(1280, 800);
    h.settle();
    capture(&h, "contact-files");
    let inbox = h.app.inbox.as_ref().unwrap();
    let item = inbox.records.iter().find(|r| r.key == 2).unwrap();
    let source = format!(
        "home@example.org · {} {} · 个人行程 · 8 B · 未下载",
        item.day(),
        item.time()
    );
    assert!(h.find(Role::Label, &source).is_some());
    assert!(h.find(Role::CheckBox, "other.pdf").is_none());
    h.click(Role::CheckBox, "work.pdf");
    h.click(Role::CheckBox, "home.pdf");
    h.settle();
    let dialog = h
        .click(Role::Button, "另存选中附件 (2)")
        .file_dialog
        .unwrap()
        .0;
    h.ctx.input.file_dialog = Some((dialog, vec![output.path().to_owned()]));
    h.frame();
    assert!(!h.app.close_requested(Window::MAIN));
    assert_eq!(
        h.app.message.map(crate::i18n::Notice::text),
        Some(zh::SAVING)
    );
    let wait_for_save = |h: &mut Harness<Posta>, label: &str| {
        let start = Instant::now();
        while h.find(Role::Label, label).is_none() {
            assert!(start.elapsed() < Duration::from_secs(8), "missing {label}");
            h.frame();
            thread::sleep(Duration::from_millis(5));
        }
        h.settle();
    };
    h.key(Key::Escape);
    h.settle();
    wait_until(&mut h, |app| !app.contact_transfers.busy());
    assert_ne!(
        h.app.message.map(crate::i18n::Notice::text),
        Some(zh::SAVING)
    );
    assert!(!h.app.inbox.as_ref().unwrap().library.files_open);
    // 快速磁盘上结果可能早于 Esc 到达。复现面板关闭后才收到的提示。
    h.app.message = Some(crate::i18n::Notice::PartialSave);
    // Render the completion notice and re-enabled button before sending the next click.
    h.settle();
    assert_eq!(
        h.app.message.map(crate::i18n::Notice::text),
        Some(zh::PARTIAL_SAVE)
    );
    h.click(Role::Button, "往来附件");
    h.settle();
    assert!(h.app.inbox.as_ref().unwrap().library.files_open);
    assert_ne!(
        h.app.message.map(crate::i18n::Notice::text),
        Some(zh::PARTIAL_SAVE)
    );
    wait_for_save(&mut h, "work (1).pdf · 已保存");
    capture(&h, "contact-offline");
    assert_eq!(
        std::fs::read(output.path().join("work.pdf")).unwrap(),
        b"existing"
    );
    assert!(!output.path().join("home.pdf").exists());
    assert!(h.find(Role::Button, "联网重试 (1)").is_some());
    h.click(Role::Button, "联网重试 (1)");
    wait_for_save(&mut h, "home.pdf · 此邮件尚未缓存，请恢复账户同步后重试");
    assert!(h.find(Role::Button, "联网重试 (1)").is_some());
    assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 2);
    db.0.execute(
        "UPDATE messages SET body=?1 WHERE key=2",
        [mail("home.pdf")],
    )
    .unwrap();
    h.click(Role::Button, "联网重试 (1)");
    wait_for_save(&mut h, "home.pdf · 已保存");
    assert_ne!(
        h.app.message.map(crate::i18n::Notice::text),
        Some(zh::PARTIAL_SAVE)
    );
    capture(&h, "contact-retry");
    assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 3);
    for (file, expected) in [("work (1).pdf", "work.pdf"), ("home.pdf", "home.pdf")] {
        assert_eq!(
            std::fs::read(output.path().join(file)).unwrap(),
            expected.as_bytes()
        );
        let zone =
            std::fs::read_to_string(output.path().join(format!("{file}:Zone.Identifier"))).unwrap();
        assert!(zone.contains("ZoneId=3"));
    }
    assert!(h.find(Role::Button, "联网重试 (1)").is_none());
    h.click(Role::TextInput, zh::FILE_NAME);
    h.type_text("HOME");
    h.settle();
    assert!(h.find(Role::CheckBox, "work.pdf").is_none());
    assert!(h.find(Role::CheckBox, "home.pdf").is_some());
    h.resize(480, 600);
    h.settle();
    h.click(Role::Button, zh::LOCATE);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(2));
    assert!(h.app.reading);
    wait_until(&mut h, |app| app.live.as_ref().unwrap().body.is_some());
    h.settle();
    capture(&h, "contact-source");
    h.click(Role::Button, zh::BACK);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(2));
    h.resize(1280, 800);
    h.settle();
    h.click(Role::Button, zh::EXIT_SEARCH);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
    assert!(h.app.close_requested(Window::MAIN));
}

#[test]
fn arrivals_follow_the_view_and_preserve_scroll_and_selection() {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("local@example.org");
    account.paused = true;
    account.save(&db, None).unwrap();
    db.0.execute("INSERT INTO folders VALUES(?1,'INBOX',1)", [&account.id])
        .unwrap();
    db.0.execute("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<32)
        INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        SELECT ?1,'INBOX',1,x,unixepoch()+x,'测试','mail@example.org','原信','',0,0,0 FROM n",[&account.id]).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let inbox = live.inbox().unwrap();
    let mut h = Harness::with(
        Setup::new().size(1280, 800).fonts(options().fonts),
        Posta {
            live: Some(live),
            inbox: Some(inbox),
            ..Default::default()
        },
    );
    wait_until(&mut h, |app| {
        app.live.as_ref().unwrap().body_error.is_some()
    });
    assert_eq!(
        h.app.live.as_ref().unwrap().body_error,
        Some(crate::outbox::Error::Paused)
    );
    h.settle();
    db.0.execute(
        "UPDATE messages SET body=?1 WHERE uid=32",
        [include_bytes!("../../../assets/mail/ride.eml").as_slice()],
    )
    .unwrap();
    h.click(Role::Button, "重试读取正文");
    wait_until(&mut h, |app| app.live.as_ref().unwrap().body.is_some());
    h.settle();
    h.scroll_at((365., 460.), 0., 820.);
    h.settle();
    let before = h.app.inbox.as_ref().unwrap();
    let selected = before.key();
    let top = before.row_key(h.app.top.0);
    let offset = h.app.top.1;
    assert!(h.app.top.0 > 0);
    db.0.execute("INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES(?1,'INBOX',1,33,unixepoch()+33,'测试','mail@example.org','新信','',1,0,0)",[&account.id]).unwrap();
    assert!(db.arrivals(&account.id, None, 1, 33).unwrap().is_empty());
    assert!(
        db.arrivals(&account.id, Some((2, 32)), 1, 33)
            .unwrap()
            .is_empty()
    );
    let live = h.app.live.as_mut().unwrap();
    live.arrivals
        .extend(db.arrivals(&account.id, Some((1, 32)), 1, 33).unwrap());
    live.snapshot = true;
    wait_until(&mut h, |app| app.inbox.as_ref().unwrap().pending == 1);
    h.settle();
    let after = h.app.inbox.as_ref().unwrap();
    assert_eq!(after.key(), selected);
    assert_eq!(after.row_key(h.app.top.0), top);
    assert!((h.app.top.1 - offset).abs() < 1.);
    capture(&h, "arrival");
    let inbox = h.app.inbox.as_mut().unwrap();
    inbox.filter = super::super::inbox::Filter::Attachment;
    inbox.refresh();
    assert_eq!(inbox.pending, 0);
    inbox.filter = super::super::inbox::Filter::All;
    inbox.refresh();
    assert_eq!(inbox.pending, 1);
    inbox.selected = inbox
        .headers
        .iter()
        .position(|header| Some(inbox.records[header.sample].key) == selected);
    h.settle();
    h.click(Role::Button, "1 封新邮件");
    h.settle();
    assert_eq!(h.app.top.0, 0);
    assert_eq!(h.app.inbox.as_ref().unwrap().pending, 0);
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), selected);
}

#[test]
#[ignore = "Two 60-second scrolling runs with SQLite writes"]
fn scrolling_with_incremental_delivery() {
    let dir = mailbox();
    let mut h = desktop(&dir);
    wait_until(&mut h, |app| {
        app.live
            .as_ref()
            .is_some_and(|live| !live.reading_body() && live.body.is_some())
    });
    for sync in [false, true] {
        let start = Instant::now();
        let mut times = Vec::new();
        let root = dir.path().to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        let writer = sync.then(|| {
            thread::spawn(move || {
                let db = Store::open(&root).unwrap();
                for n in 1..=12 {
                    thread::sleep(Duration::from_secs(5));
                    db.0.execute(
                        "INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
                         VALUES('a','INBOX',1,100000+?1,unixepoch(),'测试','mail@example.org','新信','',1,0,0)",
                        [n],
                    ).unwrap();
                    if tx.send(()).is_err() {
                        break;
                    }
                }
            })
        });
        while start.elapsed() < Duration::from_secs(60) {
            let t = Instant::now();
            if rx.try_iter().count() > 0 {
                h.app.live.as_mut().unwrap().snapshot = true;
            }
            h.scroll_at((365., 460.), 0., 45.);
            times.push(t.elapsed().as_micros());
            thread::sleep(Duration::from_micros(16667).saturating_sub(t.elapsed()));
        }
        report(if sync { "sync-scroll" } else { "idle-scroll" }, times);
        assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
        if let Some(writer) = writer {
            writer.join().unwrap();
            assert!(h.app.inbox.as_ref().unwrap().records.len() > 100000);
        }
    }
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_reminders_keep_due_time_delivery_and_target() {
    use crate::settings::Language;
    crate::i18n::init(Language::Chinese);
    let (dir, mut h, token) = due_trip(1280);
    let mut db = Store::open(dir.path()).unwrap();
    h.settle();
    let due = db.reminders().unwrap();
    let deadline = due[0].due();
    let (label, before) =
        super::system::reminder_text(&h.app.live.as_ref().unwrap().accounts, &due);
    assert_eq!(label, "example.org");
    h.click(Role::Button, "切换语言");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    let accounts = &mut h.app.live.as_mut().unwrap().accounts;
    assert_ne!(before, "1 message reminder due");
    assert_eq!(
        super::system::reminder_text(accounts, &due),
        ("example.org", "1 message reminder due".into())
    );
    accounts
        .iter_mut()
        .find(|a| a.id == "home")
        .unwrap()
        .preview = true;
    assert_eq!(super::system::reminder_text(accounts, &due).1, "发票副本");
    assert!(
        h.app
            .center
            .poll_due(&mut db, crate::outbox::now(), true, None)
            .unwrap()
            .is_none()
    );
    assert_eq!(db.reminders().unwrap()[0].due(), deadline);
    h.app.center.open = true;
    h.settle();
    h.click(Role::Button, "Snooze");
    h.settle();
    h.get(Role::Button, "Tomorrow at 09:00");
    assert_eq!(h.ctx.locale().next_month, "Next month");
    let picker = h.all(Role::ComboBox);
    assert_eq!(picker.len(), 1);
    let date = picker[0].center();
    h.click_at(date);
    h.settle();
    h.get(Role::Button, "Next month");
    h.get(Role::Button, "Previous month");
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, "Snooze");
    h.settle();
    assert!(
        h.all(Role::Alert)
            .iter()
            .any(|alert| alert.node.value() == Some("Choose a time in the future"))
    );
    h.click(Role::Button, "Cancel");
    h.settle();
    h.app.activate_reminder(&token);
    wait_until(&mut h, |app| {
        let live = app.live.as_ref().unwrap();
        live.loaded == Some(2) && live.body.is_some()
    });
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(2));
    h.get(Role::Label, "冬日徒步活动报名成功");
    crate::i18n::init(Language::Chinese);
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_legacy_index_and_user_labels_survive_language_change_and_reopen() {
    use crate::settings::Language;
    crate::i18n::init(Language::Chinese);
    let (dir, mut db) = mixed_mailbox_copies();
    let tag = db.tag(None, "设置", 0, 0).unwrap();
    db.apply_tag(&[1], tag, true).unwrap();
    db.0.execute(
        "UPDATE messages SET subject='无主题', attachment=1 WHERE key=1",
        [],
    )
    .unwrap();
    // Pre-localization indexes have no flag recording where the file name came from.
    let files = r#"[{"name":"附件","bytes":5}]"#;
    db.0.execute(
        "INSERT INTO search_content(message,files) VALUES(1,?1)",
        [files],
    )
    .unwrap();
    let filter = Criteria {
        subject: "无主题".into(),
        filename: "附件".into(),
        ..Default::default()
    };
    db.save_search(None, "归档", &filter).unwrap();
    drop(db);

    for language in [Language::Chinese, Language::English] {
        let live = live::Live::open(dir.path().to_owned()).unwrap();
        let mut h = window(1280);
        h.app.inbox = Some(live.inbox().unwrap());
        h.app.live = Some(live);
        h.app.settings.language = language;
        h.settle();
        let check = |h: &Harness<Posta>| {
            let inbox = h.app.inbox.as_ref().unwrap();
            let hits = inbox
                .records
                .iter()
                .filter(|row| filter.matching(row, &Default::default(), &Default::default()))
                .collect::<Vec<_>>();
            assert_eq!(hits.len(), 1);
            let row = hits[0];
            assert_eq!(row.key, 1);
            assert_eq!(row.subject, "无主题");
            assert_eq!(row.files[0].name, "附件");
            assert!(!row.files[0].original_name);
            assert!(row.tags.contains(&tag));
            let catalog = h.app.live.as_ref().unwrap().store.catalog().unwrap();
            assert!(catalog.tags.iter().any(|t| t.id == tag && t.name == "设置"));
            assert!(catalog.searches.iter().any(|(_, name, _)| name == "归档"));
            assert!(h.all(Role::ListBoxOption).iter().any(|r| {
                r.name()
                    .is_some_and(|s| s.contains("设置") && s.contains("无主题"))
            }));
        };
        check(&h);
        let (button, name) = if language == Language::Chinese {
            ("切换语言", "English")
        } else {
            ("Switch language", "简体中文")
        };
        h.click(Role::Button, button);
        h.settle();
        h.click(Role::MenuItemCheckBox, name);
        h.settle();
        check(&h);
    }
}

/// An IMAP account with two custom folders and a trash, next to a POP account. The first custom
/// folder is pinned, and the window lists it, so the folder menus act on it until another is.
fn folder_mailbox() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    for (id, pop) in [("work", false), ("home", true)] {
        let mut account = Account::preset(&format!("{id}@example.org"));
        account.id = id.into();
        account.paused = true;
        account.pop = pop;
        account.save(&db, None).unwrap();
    }
    db.0.execute_batch("
        INSERT INTO folders VALUES('work','INBOX',1),('work','Trips',1),('work','Reports',1),
                                  ('work','Trash',1),('home','INBOX',0);
        INSERT INTO roles VALUES('work','trash','Trash');
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES(1,'work','Trips',1,10,unixepoch(),'测试','a@example.org','发票副本','',1,0,0),
              (2,'home','INBOX',0,10,unixepoch()-10,'测试','a@example.org','发票副本','',1,0,0);
    ")
    .unwrap();
    db.0.execute(
        "UPDATE messages SET body=?1 WHERE key=1",
        [include_bytes!("../../../assets/mail/ride.eml").as_slice()],
    )
    .unwrap();
    db.pin("work", "Trips", true).unwrap();
    (dir, db)
}

fn folder_window(dir: &tempfile::TempDir) -> Harness<Posta> {
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click(Role::Link, "Trips · work@example.org");
    h.settle();
    h
}

/// The operation the IMAP account has queued: its kind, state and target name.
fn queued_folder_operation(db: &Store) -> Option<(String, String, String)> {
    db.0.query_row(
        "SELECT operation,state,target FROM folder_ops WHERE account='work'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .ok()
}

#[test]
fn folder_menu_lists_the_design_items_and_leaves_the_content_clear() {
    let (dir, db) = folder_mailbox();
    let mut h = folder_window(&dir);
    assert!(h.find(Role::Button, "收起文件夹").is_none());
    // Account-level menu hangs off the account row and lists only account actions.
    h.click(Role::Button, "管理文件夹 · work@example.org");
    h.settle();
    let items: Vec<_> = h
        .all(Role::MenuItem)
        .into_iter()
        .map(|item| item.name().unwrap().to_owned())
        .collect();
    assert_eq!(
        items,
        ["立即同步", "新建文件夹", "指定映射", "重命名系统文件夹"]
    );
    let first_item = h.get(Role::MenuItem, "立即同步").rect();
    assert!(
        h.all(Role::Label).iter().any(|label| {
            label.name() == Some("work@example.org")
                && label.rect().y < first_item.y
                && (label.rect().x - first_item.x).abs() < 12.
        }),
        "the heading names the account"
    );
    assert!(h.get(Role::MenuItem, "立即同步").node.is_disabled());
    assert!(!h.get(Role::MenuItem, "新建文件夹").node.is_disabled());
    assert!(h.get(Role::MenuItem, "重命名系统文件夹").node.is_disabled());
    let menu = h.get(Role::MenuItem, "指定映射").rect();
    let trigger = h.get(Role::Button, "管理文件夹 · work@example.org").rect();
    assert!(
        menu.right() > trigger.x && menu.x < trigger.right() && menu.right() <= 1280.,
        "the menu should float beside its trigger: {menu:?} vs {trigger:?}"
    );
    h.key(Key::Escape);
    h.settle();
    assert!(h.all(Role::MenuItem).is_empty());
    // Folder-level menu lists only actions for the current folder.
    h.click(Role::Button, "文件夹操作");
    h.settle();
    let items: Vec<_> = h
        .all(Role::MenuItem)
        .into_iter()
        .map(|item| item.name().unwrap().to_owned())
        .collect();
    assert_eq!(items, ["取消固定", "置顶", "重命名", "删除文件夹"]);
    assert!(
        h.find(Role::Label, "Trips · work@example.org").is_some(),
        "the heading names the folder and its account"
    );
    assert!(!h.get(Role::MenuItem, "重命名").node.is_disabled());
    assert!(
        h.get(Role::MenuItem, "删除文件夹").node.is_disabled(),
        "the server has not shown that it can expunge precisely"
    );
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, "列表操作");
    h.settle();
    assert!(h.find(Role::MenuItem, "管理文件夹").is_none());
    h.key(Key::Escape);
    h.settle();
    assert!(db.folder_task("work").unwrap().is_none());
}

#[test]
fn sync_details_are_reachable_in_the_drawer_and_title_bar() {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    let mut profile = Account::preset("reader@example.org");
    profile.interval = u32::MAX;
    profile.save(&db, None).unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    let worker = live.workers.get_mut(&profile.id).unwrap();
    worker.passwords = Some("test".into());
    worker.status = crate::i18n::Notice::Syncing;
    worker.progress = Some(crate::sync::SyncProgress {
        folder: "INBOX".into(),
        processed: 50,
        total: None,
    });
    let mut h = window(480);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    let status = crate::i18n::label!("sync-status");
    for width in [480, 760, 820] {
        h.resize(width, 600);
        h.settle();
        h.click(Role::Button, zh::SHOW_NAV);
        h.settle();
        let details = h.get(Role::Button, status).rect();
        let close = h.get(Role::Button, crate::i18n::label!("close-nav")).rect();
        assert!(
            details.right() <= close.x && close.right() <= 250.,
            "{width}: {details:?} {close:?}"
        );
        if width == 480 {
            h.click(Role::Button, status);
            h.advance(Duration::from_millis(50));
            h.get(Role::Label, "已读取 50 封");
            let live = h.app.live.as_mut().unwrap();
            let worker = live.workers.get_mut(&profile.id).unwrap();
            worker.progress.as_mut().unwrap().total = Some(120);
        } else {
            tab_to(&mut h, Role::Button, status);
            h.key(Key::Enter);
        }
        h.settle();
        h.get(Role::Label, "42%");
        h.key(Key::Escape);
        h.settle();
        assert!(h.find(Role::Label, "42%").is_none());
        assert_eq!(h.focused().unwrap().name(), Some(zh::SHOW_NAV));
    }
    h.resize(821, 600);
    h.settle();
    h.click(Role::Button, "正在同步…");
    h.settle();
    h.get(Role::Label, "42%");
}

#[test]
fn folder_menu_opens_in_the_drawer_and_leaves_it_for_a_dialog() {
    let (dir, db) = folder_mailbox();
    let mut h = folder_window(&dir);
    db.pin("work", "Trips", false).unwrap();
    h.resize(480, 600);
    h.settle();
    h.click(Role::Button, zh::SHOW_NAV);
    h.settle();
    // Even in a 480x600 short drawer, the account row menu trigger stays inside the drawer and above the footer.
    let short_trigger = h.get(Role::Button, "管理文件夹 · work@example.org").rect();
    assert!(
        short_trigger.right() <= 250.
            && short_trigger.bottom() <= h.get(Role::Button, "设置").rect().y,
        "{short_trigger:?}"
    );
    h.resize(480, 800);
    h.settle();
    // The drawer body scrolls above its footer, which covers what lies below it.
    let trigger = h.get(Role::Button, "管理文件夹 · work@example.org").rect();
    assert!(
        trigger.bottom() <= h.get(Role::Button, "设置").rect().y,
        "{trigger:?}"
    );
    let trips_center = h.get(Role::Link, "Trips").center();
    h.secondary_click_at(trips_center);
    h.settle();
    assert!(
        h.find(Role::Button, "关闭导航").is_some(),
        "the drawer stays while its menu is open"
    );
    assert!(h.find(Role::Button, "收起文件夹").is_none());
    h.click(Role::MenuItem, "固定到常用");
    h.settle();
    assert_eq!(
        db.catalog().unwrap().pins,
        [("work".into(), "Trips".into())]
    );
    h.click(Role::Button, "管理文件夹 · work@example.org");
    h.settle();
    h.click(Role::MenuItem, "新建文件夹");
    h.settle();
    assert!(
        h.find(Role::Button, "关闭导航").is_none(),
        "the drawer closes behind a dialog"
    );
    assert!(h.find(Role::TextInput, "文件夹名称").is_some());
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::TextInput, "文件夹名称").is_none());
    assert!(db.folder_task("work").unwrap().is_none());
}

#[test]
fn new_folder_dialog_refuses_a_taken_name_and_queues_the_creation() {
    let (dir, db) = folder_mailbox();
    let mut h = folder_window(&dir);
    h.click(Role::Button, "管理文件夹 · work@example.org");
    h.settle();
    h.click(Role::MenuItem, "新建文件夹");
    h.settle();
    assert!(h.get(Role::Button, "保存").node.is_disabled());
    h.click(Role::TextInput, "文件夹名称");
    h.type_text("Trips");
    h.settle();
    h.click(Role::Button, "保存");
    h.settle();
    assert!(
        h.find(Role::Label, "同一账户下已有同名文件夹").is_some(),
        "a name the account already has is refused before the server is asked"
    );
    assert!(db.folder_task("work").unwrap().is_none());
    h.click(Role::TextInput, "文件夹名称");
    h.shortcut(Shortcut::command('a'));
    h.type_text("Receipts");
    h.key(Key::Enter);
    h.settle();
    assert!(h.find(Role::TextInput, "文件夹名称").is_none());
    assert_eq!(
        queued_folder_operation(&db),
        Some(("create".into(), "ready".into(), "Receipts".into()))
    );
    // Server operations wait, but local favorites can still be edited.
    h.click(Role::Button, "管理文件夹 · work@example.org");
    h.settle();
    assert!(h.get(Role::MenuItem, "新建文件夹").node.is_disabled());
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, "文件夹操作");
    h.settle();
    assert!(!h.get(Role::MenuItem, "置顶").node.is_disabled());
    assert!(!h.get(Role::MenuItem, "取消固定").node.is_disabled());
    assert!(h.get(Role::MenuItem, "重命名").node.is_disabled());
    h.click(Role::MenuItem, "取消固定");
    snapshot(&mut h);
    h.settle();
    assert!(db.catalog().unwrap().pins.is_empty());
    h.click(Role::Button, "文件夹操作");
    h.settle();
    h.click(Role::MenuItem, "固定到常用");
    snapshot(&mut h);
    h.settle();
    assert_eq!(
        db.catalog().unwrap().pins,
        [("work".into(), "Trips".into())]
    );
}

#[test]
fn folder_menu_lives_under_its_account_and_explains_disabled_items() {
    let (dir, db) = folder_mailbox();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    // On the unified inbox, no account folder tree or global folder button clutters the sidebar.
    assert!(h.find(Role::Button, "管理文件夹").is_none());
    assert!(h.find(Role::Button, "打开本地邮件").is_none());
    assert!(h.find(Role::Button, "添加邮箱").is_some());
    h.click(Role::Button, "新建");
    h.settle();
    assert!(h.find(Role::MenuItem, "添加邮箱").is_some());
    assert!(h.find(Role::MenuItem, "打开本地邮件").is_some());
    h.click(Role::MenuItem, "添加邮箱");
    h.settle();
    assert!(h.find(Role::Button, "取消").is_some());
    h.click(Role::Button, "取消");
    h.settle();
    assert!(h.find(Role::Button, "取消").is_none());
    // At the 180px minimum sidebar width, the account row's menu trigger stays inside the sidebar.
    h.app.nav = 180.;
    h.settle();
    assert!(
        h.get(Role::Button, "管理文件夹 · work@example.org")
            .rect()
            .right()
            <= 180.
    );
    h.app.nav = 220.;
    h.settle();
    // Selecting Drafts keeps the queue open and account trees collapsed.
    h.click(Role::Link, "草稿箱");
    h.settle();
    assert!(h.app.live.as_ref().unwrap().queue.is_some());
    assert!(h.find(Role::Button, "管理文件夹").is_none());
    // Selecting a POP3 account expands its folder tree without any standalone manage-folders row.
    h.click(Role::Link, "home@example.org");
    h.settle();
    assert!(h.find(Role::Button, "管理文件夹").is_none());
    h.click(Role::Button, "管理文件夹 · home@example.org");
    h.settle();
    for item in ["立即同步", "新建文件夹", "指定映射"] {
        assert!(
            h.get(Role::MenuItem, item).node.is_disabled(),
            "{item} should be disabled for paused POP3"
        );
    }
    h.key(Key::Escape);
    h.settle();
    // Unpaused POP3 and IMAP allow manual sync, and syncing one account leaves the other alone.
    {
        let live = h.app.live.as_mut().unwrap();
        for account in &mut live.accounts {
            account.paused = false;
        }
        for id in ["work", "home"] {
            live.workers.get_mut(id).unwrap().postpone_sync();
        }
    }
    h.click(Role::Button, "管理文件夹 · home@example.org");
    h.settle();
    assert!(!h.get(Role::MenuItem, "立即同步").node.is_disabled());
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, "管理文件夹 · work@example.org");
    h.settle();
    assert!(!h.get(Role::MenuItem, "立即同步").node.is_disabled());
    h.click(Role::MenuItem, "立即同步");
    h.settle();
    {
        let live = h.app.live.as_mut().unwrap();
        assert!(live.workers["work"].sync_requested());
        assert!(!live.workers["home"].sync_requested());
        for account in &mut live.accounts {
            account.paused = true;
        }
    }
    h.key(Key::Escape);
    h.settle();
    // Selecting an IMAP account expands only its folders; account actions live on its row button.
    h.click(Role::Link, "work@example.org");
    h.settle();
    let work = h.get(Role::Link, "work@example.org").rect();
    let trips = h.get(Role::Link, "Trips").rect();
    assert!(trips.x > work.x);
    assert!(h.find(Role::Button, "管理文件夹").is_none());
    h.click(Role::Button, "管理文件夹 · work@example.org");
    h.settle();
    assert!(!h.get(Role::MenuItem, "新建文件夹").node.is_disabled());
    h.key(Key::Escape);
    h.settle();
    // Right-clicking a custom server folder opens its folder menu.
    let trips_center = h.get(Role::Link, "Trips").center();
    h.secondary_click_at(trips_center);
    h.settle();
    assert!(h.find(Role::Label, "Trips · work@example.org").is_some());
    assert!(!h.get(Role::MenuItem, "重命名").node.is_disabled());
    assert!(h.find(Role::MenuItem, "新建文件夹").is_none());
    h.key(Key::Escape);
    h.settle();
    // Right-clicking Trash exposes emptying directly in the folder menu.
    let trash_center = h.get(Role::Link, "Trash").center();
    h.secondary_click_at(trash_center);
    h.settle();
    assert!(h.find(Role::Label, "Trash · work@example.org").is_some());
    assert!(h.find(Role::MenuItem, "清空回收站").is_some());
    h.key(Key::Escape);
    h.settle();
    // Right-clicking a junk-mapped folder exposes emptying junk directly.
    db.0.execute_batch(
        "INSERT INTO folders VALUES('work','Junk',1);
         INSERT INTO roles VALUES('work','junk','Junk');
         INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
         VALUES(9,'work','Trash',1,99,unixepoch(),'测试','a@example.org','已删邮件','',0,0,0);",
    )
    .unwrap();
    h.app.live.as_mut().unwrap().reload = true;
    snapshot(&mut h);
    h.settle();
    let junk_center = h.get(Role::Link, "Junk").center();
    h.secondary_click_at(junk_center);
    h.settle();
    assert!(h.find(Role::MenuItem, "清空垃圾邮件").is_some());
    h.key(Key::Escape);
    h.settle();
    // Clicking the expanded account collapses it back to the unified inbox.
    h.click(Role::Link, "work@example.org");
    h.settle();
    assert!(matches!(
        h.app.inbox.as_ref().unwrap().folder,
        crate::components::library::Folder::Inbox
    ));
    assert!(h.find(Role::Link, "Trips").is_none());
    // Right-clicking a collapsed account opens its account menu.
    let work_center = h.get(Role::Link, "work@example.org").center();
    h.secondary_click_at(work_center);
    h.settle();
    assert!(h.find(Role::MenuItem, "新建文件夹").is_some());
    assert!(h.find(Role::MenuItem, "指定映射").is_some());
    assert!(h.find(Role::MenuItem, "重命名").is_none());
    h.key(Key::Escape);
    h.settle();
    // On a search including deleted mail (not a server folder view), neither list menu offers
    // clearing the selected trashed mail's folder.
    let inbox = h.app.inbox.as_mut().unwrap();
    inbox.library.start(
        Criteria {
            include_deleted: true,
            keyword: "已删邮件".into(),
            ..Default::default()
        },
        &mut inbox.query,
    );
    inbox.refresh();
    h.settle();
    h.click(Role::Label, "已删邮件");
    h.settle();
    for trigger in ["文件夹操作", "列表操作"] {
        h.click(Role::Button, trigger);
        h.settle();
        if trigger == "文件夹操作" {
            assert!(h.find(Role::Label, "Trash · work@example.org").is_some());
        }
        assert!(h.find(Role::MenuItem, "清空回收站").is_none());
        h.key(Key::Escape);
        h.settle();
    }
    assert!(db.folder_task("work").unwrap().is_none());
}

#[test]
fn search_menus_follow_the_result_instead_of_the_previous_folder() {
    let (dir, db) = folder_mailbox();
    db.pin("work", "Trash", true).unwrap();
    let mut h = folder_window(&dir);
    for folder in ["Trash", "Trips"] {
        h.click(Role::Link, &format!("{folder} · work@example.org"));
        h.settle();
        let inbox = h.app.inbox.as_mut().unwrap();
        inbox.library.start(
            Criteria {
                accounts: vec!["home".into()],
                ..Default::default()
            },
            &mut inbox.query,
        );
        inbox.refresh();
        h.settle();
        assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(2));
        for trigger in ["文件夹操作", "列表操作"] {
            h.click(Role::Button, trigger);
            h.settle();
            if trigger == "文件夹操作" {
                h.get(Role::Label, "收件箱 · home@example.org");
            }
            assert!(h.find(Role::MenuItem, "清空回收站").is_none());
            h.key(Key::Escape);
            h.settle();
        }
    }
}

#[test]
fn pop_folder_menus_pin_and_clear_the_local_storage_name() {
    let (dir, db) = folder_mailbox();
    db.0.execute_batch(
        "INSERT INTO folders VALUES('home','回收站',0);
         INSERT INTO roles VALUES('home','trash','回收站');
         UPDATE messages SET folder='回收站' WHERE account='home';",
    )
    .unwrap();
    let mut h = folder_window(&dir);
    h.click(Role::Link, "home@example.org");
    h.settle();
    h.secondary_click_at(h.get(Role::Link, "回收站").center());
    h.settle();
    h.get(Role::MenuItem, "清空回收站");
    h.click(Role::MenuItem, "固定到常用");
    snapshot(&mut h);
    h.settle();
    h.click(Role::Link, "回收站 · home@example.org");
    h.settle();
    h.click(Role::Button, "文件夹操作");
    h.settle();
    h.get(Role::MenuItem, "清空回收站");
    h.click(Role::MenuItem, "取消固定");
    snapshot(&mut h);
    h.settle();
    assert_eq!(
        db.catalog().unwrap().pins,
        [("work".into(), "Trips".into())]
    );
    h.click(Role::Button, "列表操作");
    h.settle();
    h.click(Role::MenuItem, "清空回收站");
    h.settle();
    h.get(Role::Heading, "清空“回收站”？");
    assert_eq!(db.folder_task("home").unwrap().unwrap().count, 1);
    h.click(Role::Button, "永久删除");
    snapshot(&mut h);
    assert!(db.locate(2).is_err());
    assert_eq!(db.locate(1).unwrap().folder, "Trips");
}

#[test]
fn rename_folder_dialog_starts_from_the_current_name() {
    let (dir, db) = folder_mailbox();
    let mut h = folder_window(&dir);
    h.click(Role::Button, "文件夹操作");
    h.settle();
    assert!(!h.get(Role::MenuItem, "重命名").node.is_disabled());
    h.click(Role::MenuItem, "重命名");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, "文件夹名称").node.value(),
        Some("Trips")
    );
    h.click(Role::Button, "保存");
    h.settle();
    assert!(
        h.find(Role::TextInput, "文件夹名称").is_none(),
        "an unchanged name only closes the dialog"
    );
    assert!(db.folder_task("work").unwrap().is_none());
    h.click(Role::Button, "文件夹操作");
    h.settle();
    h.click(Role::MenuItem, "重命名");
    h.settle();
    h.click(Role::TextInput, "文件夹名称");
    h.shortcut(Shortcut::command('a'));
    h.type_text("Tours");
    h.click(Role::Button, "保存");
    h.settle();
    let task = db.folder_task("work").unwrap().unwrap();
    assert_eq!(
        (task.folder.as_str(), task.operation.as_str()),
        ("Trips", "rename")
    );
    assert_eq!(
        queued_folder_operation(&db).map(|(_, _, target)| target),
        Some("Tours".into())
    );
}

#[test]
fn a_changed_folder_version_dismisses_the_preview_without_deleting_mail() {
    let (dir, mut db) = folder_mailbox();
    let mut h = folder_window(&dir);
    db.0.execute("INSERT INTO capabilities VALUES('work',1)", [])
        .unwrap();
    db.request_folder("work", "Trips", "remove", "").unwrap();
    db.0.execute_batch(
        "UPDATE folder_ops SET state='preview';
         INSERT INTO actions(message,account,folder,validity,uid,subject,kind,target,phase,due)
         VALUES(1,'work','Trips',1,10,'Trips','delete','','preview',0);",
    )
    .unwrap();
    h.app.live.as_mut().unwrap().refresh_entries();
    h.settle();
    h.get(Role::Button, "删除文件夹");
    db.0.execute(
        "UPDATE folders SET validity=2 WHERE account='work' AND name='Trips'",
        [],
    )
    .unwrap();
    h.click(Role::Button, "删除文件夹");
    h.settle();
    assert!(h.find(Role::Button, "删除文件夹").is_none());
    assert_eq!(
        h.app.message.map(crate::i18n::Notice::text),
        Some("文件夹状态已变化，请重新核对后再操作")
    );
    assert!(db.folder_task("work").unwrap().is_none());
    assert_eq!(
        db.0.query_row("SELECT count(*) FROM actions", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(db.locate(1).unwrap().folder, "Trips");
}

#[test]
fn rename_folder_explains_pending_mail_actions() {
    let (dir, mut db) = folder_mailbox();
    let mut h = folder_window(&dir);
    db.change(1, crate::organize::Change::Star(true)).unwrap();
    h.click(Role::Button, "文件夹操作");
    h.settle();
    h.click(Role::MenuItem, "重命名");
    h.settle();
    h.click(Role::TextInput, "文件夹名称");
    h.shortcut(Shortcut::command('a'));
    h.type_text("Tours");
    h.click(Role::Button, "保存");
    h.settle();
    h.get(Role::Label, "请先同步此文件夹的邮件操作或处理冲突");
    assert!(db.folder_task("work").unwrap().is_none());
}

#[test]
fn folder_confirmation_stays_with_the_scan_shown_on_pointer_down() {
    let (dir, mut db) = folder_mailbox();
    let mut second = Account::preset("other@example.org");
    second.id = "other".into();
    second.paused = true;
    second.save(&db, None).unwrap();
    db.0.execute_batch(
        "INSERT INTO folders VALUES('other','Trash',1);
         INSERT INTO roles VALUES('other','trash','Trash');
         INSERT INTO capabilities VALUES('work',1),('other',1);",
    )
    .unwrap();
    let mut h = folder_window(&dir);
    for account in ["work", "other"] {
        db.request_folder(account, "Trash", "clear", "").unwrap();
    }
    let finish_scan = |account: &str| {
        db.0.execute(
            "UPDATE folder_ops SET state='preview' WHERE account=?1",
            [account],
        )
        .unwrap();
        db.0.execute(
            "INSERT INTO actions(message,account,folder,validity,uid,subject,kind,target,phase,due)
             VALUES(0,?1,'Trash',1,10,'Trash','delete','','preview',0)",
            [account],
        )
        .unwrap();
    };
    finish_scan("other");
    h.app.live.as_mut().unwrap().refresh_entries();
    h.settle();
    h.get(Role::Heading, "清空“Trash”？");
    assert!(h.all(Role::Label).iter().any(|label| {
        label
            .name()
            .is_some_and(|text| text.starts_with("other@example.org · 1 封"))
    }));
    let confirm = h.get(Role::Button, "永久删除").center();
    h.press_at(confirm);
    // The account listed first finishes between pressing and releasing the same button.
    finish_scan("work");
    h.app.live.as_mut().unwrap().refresh_entries();
    h.release_at(confirm);
    h.settle();
    let ready: String =
        db.0.query_row(
            "SELECT account FROM actions WHERE phase='ready'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(ready, "other");
    assert!(db.folder_task("other").unwrap().is_none());
    assert_eq!(db.folder_task("work").unwrap().unwrap().count, 1);
    assert!(h.all(Role::Label).iter().any(|label| {
        label
            .name()
            .is_some_and(|text| text.starts_with("work@example.org · 1 封"))
    }));
    h.click(Role::Button, "取消");
    h.settle();
    assert!(db.folder_task("work").unwrap().is_none());
}

#[test]
fn deleting_and_clearing_ask_before_the_server_is_touched() {
    let (dir, db) = folder_mailbox();
    db.0.execute_batch("
        INSERT INTO folders VALUES('work','Drafts',0);
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES(3,'work','Drafts',0,1,unixepoch(),'测试','a@example.org','草稿一','',1,0,0),
              (4,'work','Drafts',0,2,unixepoch(),'测试','a@example.org','草稿二','',1,0,0);
    ")
    .unwrap();
    db.0.execute("INSERT INTO capabilities VALUES('work',1)", [])
        .unwrap();
    db.pin("work", "Drafts", true).unwrap();
    db.pin("work", "Trash", true).unwrap();
    let mut h = folder_window(&dir);
    h.click(Role::Link, "Drafts · work@example.org");
    h.settle();
    h.click(Role::Button, "文件夹操作");
    h.settle();
    assert!(!h.get(Role::MenuItem, "删除文件夹").node.is_disabled());
    h.click(Role::MenuItem, "删除文件夹");
    snapshot(&mut h);
    h.settle();
    assert!(
        h.find(Role::Heading, "删除“Drafts”？").is_some(),
        "a local folder is counted at once and asks first"
    );
    assert!(
        h.find(
            Role::Label,
            "work@example.org的这个文件夹含 2 封邮件。删除将同步到服务器，并移除常用入口。"
        )
        .is_some()
    );
    h.click(Role::Button, "取消");
    h.settle();
    assert!(db.folder_task("work").unwrap().is_none());
    assert!(
        db.folders()
            .unwrap()
            .contains(&("work".into(), "Drafts".into()))
    );
    h.click(Role::Button, "文件夹操作");
    h.settle();
    h.click(Role::MenuItem, "删除文件夹");
    snapshot(&mut h);
    h.settle();
    h.click(Role::Button, "删除文件夹");
    h.settle();
    let task = db.folder_task("work").unwrap().unwrap();
    assert_eq!(
        (task.operation.as_str(), task.state.as_str()),
        ("delete_empty", "ready")
    );
    // Emptying sits with the list of the trash, and the server is scanned before anything is asked.
    db.0.execute("DELETE FROM folder_ops", []).unwrap();
    h.click(Role::Link, "Trash · work@example.org");
    h.settle();
    h.click(Role::Button, "列表操作");
    h.settle();
    h.click(Role::MenuItem, "清空回收站");
    snapshot(&mut h);
    h.settle();
    assert_eq!(
        queued_folder_operation(&db).map(|(operation, _, _)| operation),
        Some("clear".into())
    );
    assert!(h.find(Role::Button, "永久删除").is_none());
    db.0.execute_batch(
        "
        UPDATE folder_ops SET state='preview';
        INSERT INTO actions(message,account,folder,validity,uid,subject,kind,target,phase,due)
            VALUES(1,'work','Trash',1,10,'发票副本','delete','','preview',0);
    ",
    )
    .unwrap();
    h.app.live.as_mut().unwrap().refresh();
    h.settle();
    assert!(h.find(Role::Heading, "清空“Trash”？").is_some());
    assert!(h.find(Role::Button, "永久删除").is_some());
    assert!(
        h.find(
            Role::Label,
            "work@example.org · 1 封 · 只清除当前确认的邮件，保留之后收到的新信。 相关标签关联和提醒将被清除，操作无法撤销。"
        )
        .is_some()
    );
    h.click(Role::Button, "取消");
    h.settle();
    assert!(db.folder_task("work").unwrap().is_none());
    // Deleting an empty local folder uses the dedicated empty wording.
    db.0.execute_batch("INSERT INTO folders VALUES('work','Empty',0);")
        .unwrap();
    db.pin("work", "Empty", true).unwrap();
    h.app.live.as_mut().unwrap().reload = true;
    snapshot(&mut h);
    h.settle();
    h.click(Role::Link, "Empty · work@example.org");
    h.settle();
    h.click(Role::Button, "文件夹操作");
    h.settle();
    h.click(Role::MenuItem, "删除文件夹");
    snapshot(&mut h);
    h.settle();
    assert!(h.find(Role::Heading, "删除“Empty”？").is_some());
    assert!(
        h.find(
            Role::Label,
            "work@example.org的这个文件夹是空的。删除将同步到服务器，并移除常用入口。"
        )
        .is_some()
    );
    h.click(Role::Button, "取消");
    h.settle();
    assert!(db.folder_task("work").unwrap().is_none());
}

#[test]
fn mapping_dialog_assigns_a_special_folder_that_is_missing() {
    let (dir, db) = folder_mailbox();
    let mut h = folder_window(&dir);
    h.click(Role::Button, "管理文件夹 · work@example.org");
    h.settle();
    h.click(Role::MenuItem, "指定映射");
    h.settle();
    assert!(
        h.find(Role::Label, "work@example.org").is_some(),
        "the mapping dialog names its account even when there is only one IMAP account"
    );
    let unassigned: Vec<_> = h
        .all(Role::Button)
        .into_iter()
        .filter(|button| button.name() == Some("未指定"))
        .collect();
    assert_eq!(
        unassigned.len(),
        4,
        "only the unmapped roles offer a choice"
    );
    // The roles are listed in the order of the design; archive comes second.
    h.click_at(unassigned[1].center());
    h.settle();
    h.click(Role::MenuItem, "Trips");
    h.settle();
    assert_eq!(db.role("work", "archive").unwrap(), "Trips");
    assert!(h.find(Role::Label, "Trips").is_some());
    let unassigned = h
        .all(Role::Button)
        .into_iter()
        .filter(|button| button.name() == Some("未指定"))
        .count();
    assert_eq!(unassigned, 3);
    // A folder that became special is no longer a candidate for the other roles.
    let next = h
        .all(Role::Button)
        .into_iter()
        .find(|button| button.name() == Some("未指定"))
        .unwrap();
    h.click_at(next.center());
    h.settle();
    assert!(h.find(Role::MenuItem, "Trips").is_none());
    assert!(h.find(Role::MenuItem, "Reports").is_some());
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, "完成");
    h.settle();
    assert!(h.find(Role::Button, "完成").is_none());
}

#[test]
fn a_move_without_its_folder_offers_to_choose_it() {
    let (dir, db) = folder_mailbox();
    let mut h = folder_window(&dir);
    wait_until(&mut h, |app| {
        app.live
            .as_ref()
            .is_some_and(|live| live.body.is_some() && !live.reading())
    });
    h.settle();
    h.click(Role::Button, "归档");
    h.settle();
    assert!(h.find(Role::Button, "指定文件夹").is_some());
    assert!(h.find(Role::Button, "收起文件夹").is_none());
    h.click(Role::Button, "指定文件夹");
    h.settle();
    assert!(h.find(Role::Button, "完成").is_some());
    let unassigned = h
        .all(Role::Button)
        .into_iter()
        .filter(|button| button.name() == Some("未指定"))
        .count();
    assert_eq!(unassigned, 4);
    h.click(Role::Button, "完成");
    h.settle();
    assert_eq!(db.locate(1).unwrap().folder, "Trips");
}

#[test]
fn a_stopped_folder_operation_is_reported_until_acknowledged() {
    let (dir, db) = folder_mailbox();
    db.0.execute(
        "INSERT INTO folder_ops VALUES('work','Trips',1,'rename','Tours','failed')",
        [],
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    assert!(h.find(Role::Button, "知道了").is_some());
    h.click(Role::Button, "知道了");
    h.settle();
    assert!(db.folder_task("work").unwrap().is_none());
    assert!(h.find(Role::Button, "知道了").is_none());
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_folder_and_account_menus_in_english() {
    use crate::settings::Language;
    crate::i18n::init(Language::Chinese);
    let (dir, _db) = folder_mailbox();
    let mut h = folder_window(&dir);
    h.click(Role::Button, "切换语言");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    // Account-level menu in English.
    h.click(Role::Button, "Manage folders · work@example.org");
    h.settle();
    let account_items: Vec<_> = h
        .all(Role::MenuItem)
        .into_iter()
        .map(|item| item.name().unwrap().to_owned())
        .collect();
    assert_eq!(
        account_items,
        [
            "Sync now",
            "New folder",
            "Map folder",
            "Rename system folder"
        ]
    );
    assert!(
        h.get(Role::MenuItem, "Rename system folder")
            .node
            .is_disabled()
    );
    assert!(h.get(Role::MenuItem, "Rename system folder").rect().right() <= 1280.);
    h.key(Key::Escape);
    h.settle();
    // Folder-level menu in English.
    h.click(Role::Button, "Folder actions");
    h.settle();
    let folder_items: Vec<_> = h
        .all(Role::MenuItem)
        .into_iter()
        .map(|item| item.name().unwrap().to_owned())
        .collect();
    assert_eq!(
        folder_items,
        ["Unpin", "Pin to top", "Rename", "Delete folder"]
    );
    assert!(h.get(Role::MenuItem, "Delete folder").rect().right() <= 1280.);
    h.key(Key::Escape);
    h.settle();
    // Right-clicking Trash under the expanded account exposes Empty Trash in English.
    let trash_center = h.get(Role::Link, "Trash").center();
    h.secondary_click_at(trash_center);
    h.settle();
    assert!(h.find(Role::MenuItem, "Empty Trash").is_some());
    assert!(h.get(Role::MenuItem, "Empty Trash").rect().right() <= 1280.);
    h.key(Key::Escape);
    h.settle();
    // Narrow 480x600 drawer keeps the English account menu inside the viewport.
    h.resize(480, 600);
    h.settle();
    h.click(Role::Button, "Show sidebar");
    h.settle();
    h.click(Role::Button, "Manage folders · work@example.org");
    h.settle();
    let menu_item = h.get(Role::MenuItem, "Rename system folder").rect();
    assert!(
        menu_item.x >= 0. && menu_item.right() <= 480.,
        "{menu_item:?}"
    );
    h.key(Key::Escape);
    h.settle();
    crate::i18n::init(Language::Chinese);
}

#[test]
fn reminder_allows_new_folder_decisions_while_the_same_mail_is_open() {
    let (dir, mut db) = folder_mailbox();
    db.0.execute_batch(
        "INSERT INTO folders VALUES('home','回收站',0);
         INSERT INTO roles VALUES('home','trash','回收站');
         UPDATE messages SET folder='回收站' WHERE account='home';",
    )
    .unwrap();
    let mut h = folder_window(&dir);
    let now = crate::outbox::now();
    db.schedule(1, now - 10, now - 20).unwrap();
    let (token, _) = due_notice(&mut h, &mut db, now);
    assert!(h.app.activate_reminder(&token));
    h.settle();
    h.click(Role::Button, "文件夹操作");
    h.settle();
    h.click(Role::MenuItem, "重命名");
    h.settle();
    h.click(Role::TextInput, "文件夹名称");
    h.shortcut(Shortcut::command('a'));
    h.type_text("Tours");
    h.click(Role::Button, "保存");
    h.settle();
    assert_eq!(db.folder_task("work").unwrap().unwrap().state, "ready");
    db.0.execute(
        "UPDATE folder_ops SET state='failed' WHERE account='work'",
        [],
    )
    .unwrap();
    h.app.live.as_mut().unwrap().refresh_entries();
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
    h.click(Role::Button, "知道了");
    h.settle();
    assert!(db.folder_task("work").unwrap().is_none());
    db.request_folder("home", "回收站", "clear", "").unwrap();
    h.app.live.as_mut().unwrap().refresh_entries();
    h.settle();
    h.get(Role::Heading, "清空“回收站”？");
    h.click(Role::Button, "取消");
    h.settle();
    assert!(db.folder_task("home").unwrap().is_none());
    assert_eq!(db.locate(2).unwrap().folder, "回收站");
}

#[test]
fn reminder_defers_only_the_interrupted_folder_decision() {
    let (dir, mut db) = folder_mailbox();
    let mut h = folder_window(&dir);
    db.request_folder("work", "", "create", "New").unwrap();
    db.0.execute(
        "UPDATE folder_ops SET state='failed' WHERE account='work'",
        [],
    )
    .unwrap();
    h.app.live.as_mut().unwrap().refresh_entries();
    h.settle();
    h.get(Role::Button, "知道了");
    h.app.locate_mail(1);
    h.settle();
    assert!(h.find(Role::Button, "知道了").is_none());
    db.0.execute_batch(
        "INSERT INTO folders VALUES('home','回收站',0);
         INSERT INTO roles VALUES('home','trash','回收站');",
    )
    .unwrap();
    db.request_folder("home", "回收站", "clear", "").unwrap();
    h.app.live.as_mut().unwrap().refresh_entries();
    h.settle();
    h.get(Role::Heading, "清空“回收站”？");
    h.click(Role::Button, "取消");
    h.settle();
    assert!(h.find(Role::Button, "知道了").is_none());
    h.click(Role::Button, "管理文件夹 · work@example.org");
    h.settle();
    h.get(Role::Button, "知道了");
    h.click(Role::Button, "知道了");
    h.settle();
    assert!(db.folder_task("work").unwrap().is_none());
}

#[test]
fn folder_storage_keys_restore_unambiguous_saved_scopes_and_sorting() {
    let (dir, db) = folder_mailbox();
    db.0.execute_batch(
        r#"
        INSERT INTO folders VALUES('work','&U,BTFw-',9),('work','R&D',11),('work','R&-D',12);
        INSERT INTO sorts VALUES('folder:work:台北',2);
        INSERT INTO searches(name,criteria) VALUES
            ('Travel','{"accounts":["work"],"folder":"台北"}'),
            ('Ambiguous','{"accounts":["work"],"folder":"R&D"}');
        UPDATE messages SET folder='&U,BTFw-',validity=9 WHERE key=1;
    "#,
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut inbox = live.inbox().unwrap();
    let travel = inbox.library.catalog.searches[0].2.clone();
    let ambiguous = &inbox.library.catalog.searches[1].2;
    assert!(travel.valid(&inbox.library.catalog, &live.accounts, &inbox.folders));
    assert!(!ambiguous.valid(&inbox.library.catalog, &live.accounts, &inbox.folders));
    let folder = crate::components::library::Folder::resolve(
        &live.accounts,
        &inbox.folders,
        "work",
        "&U,BTFw-",
    )
    .unwrap();
    inbox.enter_folder(folder, Some(&live));
    assert_eq!(inbox.library.criteria.sort, 2);
    assert_eq!(inbox.title(&live.accounts), "台北");
    inbox.change_sort(&live, 0).unwrap();
    inbox.enter_folder(folder, Some(&live));
    assert_eq!(inbox.library.criteria.sort, 0);
    inbox.scope_current(&live.accounts);
    assert_eq!(inbox.library.criteria.folder, travel.folder);
    inbox.refresh();
    assert_eq!(inbox.key(), Some(1));
}

#[test]
fn folder_storage_keys_distinguish_identical_labels_in_navigation_and_actions() {
    let (dir, db) = folder_mailbox();
    db.0.execute_batch(
        "INSERT INTO folders VALUES('work','R&D',9),('work','R&-D',12);
         INSERT INTO capabilities VALUES('work',1);
         INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
         VALUES(3,'work','R&D',9,1,100,'A','','First','',0,0,0),
               (4,'work','R&-D',12,1,100,'A','','Second','',0,0,0);",
    ).unwrap();
    let mut h = folder_window(&dir);
    h.app.locate_mail(3);
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    assert_eq!(inbox.visible.len(), 1);
    assert_eq!(inbox.key(), Some(3));
    h.click(Role::Button, "文件夹操作");
    h.settle();
    h.click(Role::MenuItem, "固定到常用");
    snapshot(&mut h);
    h.settle();
    assert!(
        db.catalog()
            .unwrap()
            .pins
            .contains(&("work".into(), "R&D".into()))
    );
    h.app.locate_mail(4);
    h.settle();
    let inbox = h.app.inbox.as_mut().unwrap();
    assert_eq!(inbox.visible.len(), 1);
    assert_eq!(inbox.key(), Some(4));
    inbox.scope_current(&h.app.live.as_ref().unwrap().accounts);
    db.save_search(None, "Second folder", &inbox.library.criteria)
        .unwrap();
    let saved = db.catalog().unwrap().searches.pop().unwrap().2;
    inbox.library.criteria = saved;
    inbox.refresh();
    assert_eq!(inbox.visible.len(), 1);
    assert_eq!(inbox.key(), Some(4));
    h.click(Role::Link, "R&D · work@example.org");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(3));
    h.click(Role::Button, "文件夹操作");
    h.settle();
    h.click(Role::MenuItem, "重命名");
    h.settle();
    h.click(Role::Button, "保存");
    h.settle();
    assert!(db.folder_task("work").unwrap().is_none());
    h.click(Role::Button, "文件夹操作");
    h.settle();
    h.click(Role::MenuItem, "删除文件夹");
    h.settle();
    let task = db.folder_task("work").unwrap().unwrap();
    assert_eq!((task.folder.as_str(), task.validity), ("R&D", 9));
}

#[test]
fn external_mail_and_reminder_activation_keep_folder_dialogs_closed() {
    let (dir, mut db) = folder_mailbox();
    let mut h = folder_window(&dir);
    h.click(Role::Button, "管理文件夹 · work@example.org");
    h.settle();
    h.click(Role::MenuItem, "新建文件夹");
    h.settle();
    assert!(h.find(Role::TextInput, "文件夹名称").is_some());
    h.app.load("assets/mail/trip.eml".into());
    wait_until(&mut h, |app| app.local.is_some());
    h.settle();
    assert!(h.find(Role::TextInput, "文件夹名称").is_none());
    assert!(h.find(Role::Label, "冬日徒步活动报名成功").is_some());
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::TextInput, "文件夹名称").is_none());

    h.click(Role::Button, "管理文件夹 · work@example.org");
    h.settle();
    h.click(Role::MenuItem, "指定映射");
    h.settle();
    assert!(h.find(Role::Button, "完成").is_some());
    h.app.load("assets/mail/ride.eml".into());
    wait_until(&mut h, |app| app.local.is_some());
    h.settle();
    assert!(h.find(Role::Button, "完成").is_none());
    assert!(h.find(Role::Label, "周六的骑行路线").is_some());

    let now = crate::outbox::now();
    db.schedule(1, now - 10, now - 20).unwrap();
    let (token, _) = due_notice(&mut h, &mut db, now);
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, "管理文件夹 · work@example.org");
    h.settle();
    h.click(Role::MenuItem, "指定映射");
    h.settle();
    assert!(h.find(Role::Button, "完成").is_some());
    assert!(h.app.activate_reminder(&token));
    h.settle();
    assert!(h.find(Role::Button, "完成").is_none());
    assert!(h.app.reading);
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
}

#[test]
fn an_external_mail_hides_a_folder_decision_until_the_mailbox_returns() {
    let (dir, mut db) = folder_mailbox();
    let mut h = folder_window(&dir);
    db.0.execute("INSERT INTO capabilities VALUES('work',1)", [])
        .unwrap();
    db.request_folder("work", "Trash", "clear", "").unwrap();
    db.0.execute_batch(
        "UPDATE folder_ops SET state='preview';
         INSERT INTO actions(message,account,folder,validity,uid,subject,kind,target,phase,due)
         VALUES(0,'work','Trash',1,23,'Trash','delete','','preview',0);",
    )
    .unwrap();
    h.app.live.as_mut().unwrap().refresh_entries();
    h.settle();
    assert!(h.find(Role::Button, "永久删除").is_some());
    h.app.load("assets/mail/trip.eml".into());
    wait_until(&mut h, |app| app.local.is_some());
    h.settle();
    assert!(h.find(Role::Button, "永久删除").is_none());
    let task = db.folder_task("work").unwrap().unwrap();
    assert_eq!(task.count, 1);
    h.move_to((900., 395.));
    h.settle();
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.local.is_none());
    assert_eq!(db.folder_task("work").unwrap(), Some(task.clone()));
    assert!(h.find(Role::Button, "永久删除").is_some());
    let now = crate::outbox::now();
    db.schedule(1, now - 10, now - 20).unwrap();
    let (token, _) = due_notice(&mut h, &mut db, now);
    assert!(h.app.activate_reminder(&token));
    h.settle();
    assert!(h.find(Role::Button, "永久删除").is_none());
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
    h.key(Key::Escape);
    h.settle();
    assert_eq!(db.folder_task("work").unwrap(), Some(task));
    assert!(h.find(Role::Button, "永久删除").is_some());
    h.click(Role::Button, "取消");
    h.settle();
    assert!(db.folder_task("work").unwrap().is_none());
}

#[test]
fn flag_updates_queue_lightweight_replay_for_only_the_affected_account() {
    let (dir, db) = mixed_mailbox_copies();
    db.0.execute(
        "UPDATE messages SET body=?1",
        [include_bytes!("../../../assets/mail/invoice.eml").as_slice()],
    )
    .unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    for account in &mut live.accounts {
        account.paused = true;
    }
    for worker in live.workers.values_mut() {
        worker.postpone_sync();
    }
    let mut h = window(1280);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    wait_until(&mut h, |app| app.live.as_ref().unwrap().body.is_some());
    h.settle();

    let row_rect = h.all(Role::ListBoxOption)[0].rect();
    let row_center = (row_rect.x + row_rect.w * 0.5, row_rect.y + row_rect.h * 0.5);
    h.secondary_click_at(row_center);
    h.settle();
    h.click(Role::MenuItem, crate::i18n::label!("add-star"));
    h.settle();

    let live = h.app.live.as_ref().unwrap();
    assert!(live.workers["work"].replay_requested());
    assert!(!live.workers["work"].sync_requested());
    assert!(!live.workers["home"].replay_requested());
    assert!(!live.workers["home"].sync_requested());
}

#[test]
fn organizer_auto_read_matches_preferences_and_keeps_disabled_mail_unread() {
    use crate::settings::Settings;

    let (dir, db) = mixed_mailbox_copies();
    db.0.execute(
        "UPDATE messages SET body=?1",
        [include_bytes!("../../../assets/mail/invoice.eml").as_slice()],
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click(Role::Button, "列表操作");
    h.settle();
    h.click(Role::MenuItem, "移动与批量操作");
    h.settle();
    h.click(Role::RadioButton, "关闭");
    h.settle();
    assert_eq!(h.app.settings.auto_read, Settings::AUTO_READ_OFF);

    h.click_at(h.all(Role::ListBoxOption)[1].center());
    wait_until(&mut h, |app| {
        let live = app.live.as_ref().unwrap();
        live.loaded == Some(2) && live.body.is_some()
    });
    h.settle();
    thread::sleep(Duration::from_millis(360));
    h.settle();
    assert!(db.record(2).unwrap().unwrap().unread);

    h.click(Role::Button, "设置");
    h.settle();
    h.click(Role::Link, zh::READING_PRIVACY);
    h.settle();
    assert_eq!(
        h.get(Role::ComboBox, crate::i18n::label!("auto-read"))
            .node
            .value(),
        Some("关闭")
    );
    h.click(Role::Button, "返回邮箱");
    h.settle();
    h.click(Role::RadioButton, crate::i18n::label!("after-300-ms"));
    h.settle();
    assert_eq!(h.app.settings.auto_read, Settings::AUTO_READ_DEFAULT_MS);
}

#[test]
fn default_auto_read_marks_rendered_mail_read_after_300ms() {
    let (dir, db) = mixed_mailbox_copies();
    db.0.execute(
        "UPDATE messages SET body=?1",
        [include_bytes!("../../../assets/mail/invoice.eml").as_slice()],
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    assert_eq!(
        h.app.settings.auto_read,
        crate::settings::Settings::AUTO_READ_DEFAULT_MS
    );
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    wait_until(&mut h, |app| app.live.as_ref().unwrap().body.is_some());
    h.settle();
    assert!(db.index().unwrap()[0].unread);

    h.app.settings.auto_read = crate::settings::Settings::default().auto_read;
    h.frame();
    assert!(db.index().unwrap()[0].unread);
    std::thread::sleep(Duration::from_millis(360));
    h.settle();
    assert!(!db.index().unwrap()[0].unread);
}

#[test]
fn mail_list_context_menu_groups_actions_with_separators() {
    let (dir, db) = mixed_mailbox_copies();
    db.0.execute(
        "UPDATE messages SET body=?1",
        [include_bytes!("../../../assets/mail/invoice.eml").as_slice()],
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    wait_until(&mut h, |app| app.live.as_ref().unwrap().body.is_some());
    h.settle();

    let row_rect = h.all(Role::ListBoxOption)[0].rect();
    let row_center = (row_rect.x + row_rect.w * 0.5, row_rect.y + row_rect.h * 0.5);
    h.secondary_click_at(row_center);
    h.settle();
    capture(&h, "mail-context-menu");

    let items: Vec<_> = h.all(Role::MenuItem);
    let labels: Vec<_> = items
        .iter()
        .map(|item| item.name().unwrap().to_owned())
        .collect();
    assert_eq!(
        labels,
        [
            crate::i18n::label!("reply"),
            crate::i18n::label!("reply-all"),
            crate::i18n::label!("forward"),
            crate::i18n::label!("mark-as-read"),
            crate::i18n::label!("add-star"),
            crate::i18n::label!("remind-later"),
            crate::i18n::label!("tags-priority"),
            crate::i18n::label!("move-bulk-actions"),
            crate::i18n::label!("contact-mail"),
            crate::i18n::label!("contact-files"),
            crate::i18n::label!("archive"),
            crate::i18n::label!("move-to-trash"),
        ]
    );
    let gap = |i: usize| items[i + 1].rect().y - items[i].rect().bottom();
    let intra = [0, 1, 3, 4, 6, 8, 10]
        .into_iter()
        .map(gap)
        .fold(f32::NEG_INFINITY, f32::max);
    for boundary in [2, 5, 7, 9] {
        assert!(
            gap(boundary) > intra + 2.0,
            "expected separator gap after item {boundary}: {} vs intra max {intra}",
            gap(boundary)
        );
    }
    h.key(Key::Escape);
    h.settle();

    // Verify Shift+F10 keyboard menu dialog applies the same functional separators.
    h.click_at(row_center);
    h.settle();
    h.shortcut(Shortcut::new(Key::F10).shift());
    h.settle();
    let buttons: Vec<_> = [
        crate::i18n::label!("forward"),
        crate::i18n::label!("mark-as-read"),
        crate::i18n::label!("remind-later"),
        crate::i18n::label!("tags-priority"),
        crate::i18n::label!("move-bulk-actions"),
        crate::i18n::label!("contact-mail"),
        crate::i18n::label!("contact-files"),
        crate::i18n::label!("archive"),
    ]
    .into_iter()
    .map(|label| h.get(Role::Button, label).rect())
    .collect();
    let intra_dialog = (buttons[4].y - buttons[3].bottom()).max(buttons[6].y - buttons[5].bottom());
    for (prev, next) in [(0, 1), (2, 3), (4, 5), (6, 7)] {
        let boundary_gap = buttons[next].y - buttons[prev].bottom();
        assert!(
            boundary_gap > intra_dialog + 2.0,
            "expected keyboard dialog separator gap between {prev} and {next}: {boundary_gap} vs intra {intra_dialog}"
        );
    }
}
