use super::*;
fn sample() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    db.0.execute_batch("INSERT INTO folders VALUES('a','INBOX',1),('b','INBOX',0),('a','Archive',9);
        INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES('a','INBOX',1,11,unixepoch(),'林夏','a@example.org','电子发票已开具','',1,0,1),
        ('b','INBOX',0,11,unixepoch()-10,'林夏','b@example.org','电子发票已开具','',0,1,1);").unwrap();
    (dir, db)
}

#[test]
fn smart_search_keeps_identity_and_invalidates_deleted_references() {
    let (_dir, mut db) = sample();
    let group = db.group(None, "财务").unwrap();
    let invoice = db.tag(None, "发票", group, 0).unwrap();
    let todo = db.tag(None, "待报销", group, 1).unwrap();
    db.apply_tag(&[1, 2], invoice, true).unwrap();
    db.apply_tag(&[1], todo, true).unwrap();
    db.priority(&[1], 1).unwrap();
    let month: String =
        db.0.query_row("SELECT strftime('%Y-%m','now','localtime')", [], |r| {
            r.get(0)
        })
        .unwrap();
    let mut c = Criteria {
        keyword: "发票".into(),
        tags: vec![invoice, todo],
        all_tags: true,
        month: true,
        attachment: 1,
        ..Default::default()
    };
    db.save_search(None, "本月待报销", &c).unwrap();
    let keys = |db: &Store, c: &Criteria| {
        db.index()
            .unwrap()
            .iter()
            .filter(|r| c.matching(r, &Days::new(c, &month), &HashSet::new()))
            .map(|r| r.key)
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(&db, &c), [1]);
    c.all_tags = false;
    assert_eq!(keys(&db, &c), [1, 2]);
    db.tag(Some(invoice), "税票", 0, 2).unwrap();
    db.remove_group(group).unwrap();
    db.0.execute(
        "UPDATE messages SET folder='Archive',validity=9,uid=8 WHERE key=1",
        [],
    )
    .unwrap();
    let saved = db.catalog().unwrap().searches.pop().unwrap().2;
    assert_eq!(keys(&db, &saved), [1]);
    assert_eq!(db.index().unwrap()[0].priority, 1);
    db.apply_tag(&[1], todo, false).unwrap();
    assert!(keys(&db, &saved).is_empty());
    db.0.execute("DELETE FROM tags WHERE id=?1", [todo])
        .unwrap();
    assert_ne!(db.tag(None, "待报销", 0, 0).unwrap(), todo);
    assert!(!saved.valid(&db.catalog().unwrap(), &[], &[]));
    assert_eq!(db.index().unwrap().len(), 2);
}

#[test]
fn day_filters_compare_stamps_with_local_midnights() {
    use chrono::{Local, TimeZone};
    let (_dir, db) = sample();
    let midnight = |day: &str| {
        let local =
            chrono::NaiveDateTime::parse_from_str(&format!("{day} 00:00:00"), "%Y-%m-%d %H:%M:%S")
                .unwrap();
        Local
            .from_local_datetime(&local)
            .earliest()
            .unwrap()
            .timestamp()
    };
    let before = midnight("2026-03-05") - 1;
    let after = midnight("2026-03-07");
    for (uid, stamp, subject) in [
        (12, before, "earlier"),
        (13, midnight("2026-03-05"), "first"),
        (14, midnight("2026-03-07") - 1, "last"),
        (15, after, "later"),
        (16, midnight("2026-04-01"), "next month"),
    ] {
        db.0.execute(
            "INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
             VALUES('a','INBOX',1,?1,?2,'林夏','a@example.org',?3,'',1,0,0)",
            rusqlite::params![uid, stamp, subject],
        )
        .unwrap();
    }
    let subjects = |criteria: &Criteria, month: &str| -> Vec<String> {
        db.index()
            .unwrap()
            .iter()
            .filter(|r| criteria.matching(r, &Days::new(criteria, month), &HashSet::new()))
            .map(|r| r.subject.clone())
            .collect()
    };
    let range = Criteria {
        from: "2026-03-05".into(),
        through: "2026-03-06".into(),
        ..Default::default()
    };
    let days = Days::new(&range, "");
    // Both listed days are whole: the range ends where the day after the last one starts.
    assert_eq!(
        (days.from, days.through),
        (Some(midnight("2026-03-05")), Some(after))
    );
    assert_eq!(days.month, None);
    // The index lists the newest first.
    assert_eq!(subjects(&range, ""), ["last", "first"]);
    let month = Criteria {
        month: true,
        ..Default::default()
    };
    let days = Days::new(&month, "2026-03");
    assert_eq!(
        days.month,
        Some((midnight("2026-03-01"), midnight("2026-04-01")))
    );
    // All of these are in March but the last, which is in April.
    assert_eq!(
        subjects(&month, "2026-03"),
        ["later", "last", "first", "earlier"]
    );
    // A date that does not parse limits nothing.
    let open = Criteria {
        from: "yesterday".into(),
        through: "2026-13-40".into(),
        month: true,
        ..Default::default()
    };
    let days = Days::new(&open, "March");
    assert_eq!((days.month, days.from, days.through), (None, None, None));
    assert_eq!(subjects(&open, "").len(), 7);
}

#[test]
fn exact_address_and_body_search_are_independent_of_display_name() {
    let (_dir, db) = sample();
    let raw = "From: a@example.org\r\nTo: Lin <Other@example.org>\r\nCc: Test <cc@example.org>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n电子发票已开具 ABC";
    let mail = mail_parser::MessageParser::default()
        .parse(raw.as_bytes())
        .unwrap();
    index_mail(&db.0, 1, &mail, None, true).unwrap();
    let c = Criteria {
        contact: "OTHER@example.org".into(),
        cc: "Cc@Ex".into(),
        ..Default::default()
    };
    let entries = db.index().unwrap();
    assert!(c.matching(&entries[0], &Default::default(), &HashSet::new()));
    assert!(!c.matching(&entries[1], &Default::default(), &HashSet::new()));
    let hits = db.body_hits("发票", "abc").unwrap();
    assert!(hits.keyword[&1].contains("发票") && hits.field.contains(&1));
    db.pin("a", "Archive", true).unwrap();
    db.0.execute(
        "UPDATE folders SET name='History' WHERE account='a' AND name='Archive'",
        [],
    )
    .unwrap();
    assert_eq!(db.catalog().unwrap().pins[0].1, "History");
}

#[test]
#[ignore = "Release search performance fixture"]
fn indexed_queries() {
    let (_dir, db) = sample();
    db.0.execute_batch("INSERT INTO folders VALUES('c','INBOX',5);
        WITH RECURSIVE n(x) AS (VALUES(3) UNION ALL SELECT x+1 FROM n WHERE x<100000)
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        SELECT x,substr('abc',1+x%3,1),'INBOX',CASE x%3 WHEN 0 THEN 1 WHEN 1 THEN 0 ELSE 5 END,x+100,unixepoch()-x,'测试','mail@example.org','月度账单','',1,0,1 FROM n;
        INSERT INTO search_content(message,body) SELECT key,CASE WHEN key%100=0 THEN '电子发票已开具' ELSE '普通正文' END FROM messages WHERE key<=10000;
        INSERT INTO tags VALUES(1,0,'发票',0,1),(2,0,'待报销',1,2);
        INSERT INTO tagged SELECT key,1 FROM messages WHERE key%10=0;
        INSERT INTO tagged SELECT key,2 FROM messages WHERE key%100=0;").unwrap();
    let mut rows = db.index().unwrap();
    assert_eq!(rows.len(), 100000);
    for smart in [false, true] {
        let mut samples = Vec::new();
        let c = Criteria {
            keyword: "发票".into(),
            tags: if smart { vec![1, 2] } else { vec![] },
            all_tags: true,
            ..Default::default()
        };
        let group = HashSet::new();
        for _ in 0..30 {
            let t = std::time::Instant::now();
            let hits = db.body_hits("发票", "").unwrap();
            for r in &mut rows {
                r.body_hit = hits.keyword.contains_key(&r.key);
            }
            let n = rows
                .iter()
                .filter(|r| c.matching(r, &Days::new(&c, ""), &group))
                .count();
            assert_eq!(n, if smart { 100 } else { 102 });
            samples.push(t.elapsed().as_micros());
        }
        samples.sort();
        eprintln!("smart={smart} p95={}us", samples[28]);
    }
}
#[test]
fn sorting_keeps_the_time_order_within_priority_and_star_groups() {
    let (_dir, mut db) = sample();
    let mut a = crate::account::Account::preset("a@example.org");
    a.id = "a".into();
    let mut b = crate::account::Account::preset("b@example.org");
    b.id = "b".into();
    db.priority(&[2], 1).unwrap();
    db.0.execute("UPDATE messages SET starred=(key=1)", [])
        .unwrap();
    let mut inbox = crate::app::inbox::Inbox::live(&[a, b], db.index().unwrap(), vec![]);
    for (mode, key) in [(0, 1), (1, 1), (2, 2)] {
        inbox.library.criteria.sort = mode;
        inbox.refresh();
        assert_eq!(
            inbox.records[inbox.headers[inbox.visible[0]].sample].key,
            key
        );
    }
}
