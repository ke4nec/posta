use super::*;
use crate::{account::Account, catalog::Criteria, outbox::Store};
use std::time::Instant;

fn mailbox() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    for id in ["a", "b", "c"] {
        let mut profile = Account::preset(&format!("{id}@example.org"));
        profile.id = id.to_string();
        profile.paused = true;
        profile.primary = id == "a";
        profile.save(&db, "", false).unwrap();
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
    dir
}

fn desktop(dir: &tempfile::TempDir) -> Harness<Posta> {
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let inbox = live.inbox().unwrap();
    assert_eq!(inbox.visible.len(), 100000);
    Harness::with(
        Setup::new()
            .size(1280, 800)
            .fonts(options().fonts)
            .theme(Palette::theme(false)),
        Posta {
            live: Some(live),
            inbox: Some(inbox),
            ..Posta::default()
        },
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
            h.app.inbox.as_ref().unwrap().visible.len()
        );
        thread::sleep(Duration::from_millis(2));
    }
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
    let mut opens = Vec::new();
    for i in 0..30 {
        let key = if i % 2 == 0 { 2 } else { 1 };
        let start = Instant::now();
        h.click_at((348., if key == 2 { 255. } else { 175. }));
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
            h.click(Role::Button, "返回列表");
            wait_until(&mut h, |app| {
                app.inbox.as_ref().unwrap().visible.len() == 100000
            });
        }
        report(query, times);
    }
}

#[test]
fn arrivals_follow_the_view_and_preserve_scroll_and_selection() {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("local@example.org");
    account.paused = true;
    account.save(&db, "test", false).unwrap();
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
    live.sync_changed = true;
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
    h.click(Role::Button, "有 1 封新邮件");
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
                h.app.live.as_mut().unwrap().sync_changed = true;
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
