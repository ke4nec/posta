use super::*;
use crate::outbox::{Draft, Store};
use rustls::{ServerConfig, ServerConnection, StreamOwned, pki_types::PrivatePkcs8KeyDer};

struct TlsAcceptor(std::sync::Arc<ServerConfig>);

impl TlsAcceptor {
    fn accept(
        &self,
        mut socket: TcpStream,
    ) -> std::io::Result<StreamOwned<ServerConnection, TcpStream>> {
        let mut session = ServerConnection::new(self.0.clone()).unwrap();
        session.complete_io(&mut socket)?;
        Ok(StreamOwned::new(session, socket))
    }
}
use std::{net::TcpListener, thread, time::Duration};

fn fixture(domain: &str, starttls: bool) -> (Endpoint, TcpListener, TlsAcceptor) {
    let cert = rcgen::generate_simple_self_signed(vec![domain.into()]).unwrap();
    let key = PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
    // This loopback-only peer must negotiate the same algorithms as Windows 10 Schannel.
    #[allow(deprecated)]
    let config =
        ServerConfig::builder_with_provider(rustls::crypto::ring::default_provider().into())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.cert.der().clone()], key.into())
            .unwrap();
    let acceptor = TlsAcceptor(std::sync::Arc::new(config));
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut endpoint = Endpoint::new(
        "localhost",
        server.local_addr().unwrap().port(),
        "me@example.org",
    );
    endpoint.starttls = starttls;
    endpoint.proxy.clear();
    endpoint.test_root = Some(cert.cert.der().to_vec());
    (endpoint, server, acceptor)
}

fn accept(server: TcpListener) -> TcpStream {
    let socket = server.accept().unwrap().0;
    socket
        .set_read_timeout(Some(Duration::from_secs(6)))
        .unwrap();
    socket
}

fn command<S: Read + Write>(stream: &mut BufReader<S>, prefix: &str, reply: &str) {
    let mut line = String::new();
    stream.read_line(&mut line).unwrap();
    assert!(line.starts_with(prefix), "expected {prefix}");
    stream.get_mut().write_all(reply.as_bytes()).unwrap();
    stream.get_mut().flush().unwrap();
}

#[test]
fn body_download_logs_login_rejection_but_not_interrupted_login() {
    use crate::diagnostics;
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    let mut profile = Account::preset("reader@example.org");
    db.0.execute(
        "INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
         VALUES(1,?1,'INBOX',1,1,1,'','','','',0,0,0)",
        [&profile.id],
    ).unwrap();
    for interrupt in [true, false] {
        let (endpoint, server, acceptor) = fixture("localhost", false);
        profile.incoming = endpoint;
        let cancel = SocketCancel::default();
        let stop = cancel.clone();
        let peer = thread::spawn(move || {
            let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
            stream.get_mut().write_all(b"* OK ready\r\n").unwrap();
            command(
                &mut stream,
                "P3 CAPABILITY",
                "* CAPABILITY IMAP4rev1\r\nP3 OK done\r\n",
            );
            let (tag, _) = imap_request(&mut stream, "LOGIN ");
            if interrupt {
                stop.cancel();
            } else {
                write!(stream.get_mut(), "{tag} NO rejected\r\n").unwrap();
            }
        });
        let result = db.fetch_body_cancelable(1, &profile, Some("synthetic"), Some(&cancel));
        peer.join().unwrap();
        if interrupt {
            assert_eq!(result, Err(Error::Canceled));
            assert_eq!(diagnostics::log_bytes(dir.path()).unwrap(), 0);
        } else {
            assert_eq!(result, Err(Error::Auth));
            cancel.cancel();
            assert_eq!(cancel.classify(Error::Auth), Error::Auth);
            let line = std::fs::read(dir.path().join("cache").join(diagnostics::LOGS[0])).unwrap();
            let event: serde_json::Value = serde_json::from_slice(&line).unwrap();
            assert_eq!(event["phase"], "FetchBody");
            assert_eq!(event["error"], "Auth");
        }
    }
}

#[test]
fn body_download_preserves_uid_conflicts_and_caches_the_matching_response() {
    use crate::diagnostics;

    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    let mut profile = Account::preset("reader@example.org");
    let (endpoint, server, acceptor) = fixture("localhost", false);
    profile.incoming = endpoint;
    db.0.execute(
        "INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
         VALUES(1,?1,'INBOX',1,1,1,'','','','',0,0,0)",
        [&profile.id],
    ).unwrap();
    let message = "From: reader@example.org\r\nSubject: test\r\n\r\nbody";
    let peer = thread::spawn(move || {
        for validity in [2, 1] {
            let mut stream = BufReader::new(
                acceptor
                    .accept(accept(server.try_clone().unwrap()))
                    .unwrap(),
            );
            stream.get_mut().write_all(b"* OK ready\r\n").unwrap();
            command(
                &mut stream,
                "P3 CAPABILITY",
                "* CAPABILITY IMAP4rev1\r\nP3 OK done\r\n",
            );
            imap_reply(&mut stream, "LOGIN ", "");
            imap_reply(
                &mut stream,
                "EXAMINE ",
                &format!("* 1 EXISTS\r\n* OK [UIDVALIDITY {validity}] valid\r\n"),
            );
            if validity == 1 {
                let reply = format!(
                    "* 1 FETCH (UID 1 BODY[] {{{}}}\r\n{message})\r\n",
                    message.len()
                );
                imap_reply(&mut stream, "UID FETCH 1 ", &reply);
            }
        }
    });
    let fetch = || {
        db.fetch_body_cancelable(
            1,
            &profile,
            Some("synthetic"),
            Some(&SocketCancel::default()),
        )
    };
    assert_eq!(fetch(), Err(Error::Conflict));
    let line = std::fs::read(dir.path().join("cache").join(diagnostics::LOGS[0])).unwrap();
    let event: serde_json::Value = serde_json::from_slice(&line).unwrap();
    assert_eq!(event["error"], "Conflict");
    assert_eq!(fetch().unwrap(), message.as_bytes());
    peer.join().unwrap();
    assert_eq!(
        db.fetch_body(1, &profile, None).unwrap(),
        message.as_bytes()
    );
}

#[test]
fn encrypted_submission_recovers_attachment_and_checks_final_reply() {
    for upgrade in [true, false] {
        let (endpoint, server, acceptor) = fixture("localhost", upgrade);
        let worker = thread::spawn(move || {
            let mut socket = accept(server);
            if upgrade {
                socket.write_all(b"220 hello\r\n").unwrap();
                let mut plain = BufReader::new(socket);
                command(&mut plain, "EHLO ", "250-local\r\n250 STARTTLS\r\n");
                command(&mut plain, "STARTTLS", "220 go\r\n");
                socket = plain.into_inner();
            }
            let mut stream = BufReader::new(acceptor.accept(socket).unwrap());
            if !upgrade {
                stream.get_mut().write_all(b"220 ready\r\n").unwrap();
            }
            command(
                &mut stream,
                "EHLO ",
                "250-local\r\n250-SIZE 3000000\r\n250 AUTH PLAIN\r\n",
            );
            command(&mut stream, "AUTH PLAIN ", "235 ready\r\n");
            command(&mut stream, "MAIL FROM:<me@example.org>", "250 sender\r\n");
            command(
                &mut stream,
                "RCPT TO:<recipient@example.org>",
                "250 accepted\r\n",
            );
            command(&mut stream, "DATA", "354 continue\r\n");
            let mut wire = Vec::new();
            loop {
                let mut line = Vec::new();
                assert!(stream.read_until(b'\n', &mut line).unwrap() > 0);
                if line == b".\r\n" {
                    break;
                }
                if line.starts_with(b"..") {
                    line.remove(0);
                }
                wire.extend_from_slice(&line);
            }
            stream.get_mut().write_all(b"250 accepted\r\n").unwrap();
            let message = crate::mail::parse(&wire).unwrap();
            assert_eq!(&*message.attachments[0].data, b"hello");
            assert!(message.plain.contains(".line"));
        });
        let dir = tempfile::tempdir().unwrap();
        let mut draft = Draft::default();
        draft.content.account = "work".into();
        draft.content.from = "me@example.org".into();
        draft.content.to = "recipient@example.org".into();
        draft.content.body = ".line".into();
        draft.files.push(crate::mail::attachment::Attachment::new(
            "a.txt",
            b"hello".as_slice(),
        ));
        Store::open(dir.path())
            .unwrap()
            .save(&draft, Some(0))
            .unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        store.recover().unwrap();
        let (mut smtp, limit) = endpoint.smtp(&endpoint.port.to_string(), "test").unwrap();
        assert_eq!(limit, Some(3000000));
        store
            .submit(&mut smtp, &draft.id, "work", 0, limit)
            .unwrap();
        worker.join().unwrap();
        assert_eq!(store.entries().unwrap()[0].recipients[0].state, "submitted");
    }
}

#[test]
fn oauth_only_accounts_show_guidance_for_both_protocols() {
    for mechanism in ["XOAUTH2", "OAuthBearer"] {
        for incoming in [true, false] {
            let (endpoint, server, acceptor) = fixture("localhost", false);
            let worker = thread::spawn(move || {
                let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
                if incoming {
                    stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
                    command(
                        &mut stream,
                        "P3 CAPABILITY",
                        &format!(
                            "* CAPABILITY IMAP4rev1 LOGINDISABLED AUTH={mechanism}\r\nP3 OK done\r\n"
                        ),
                    );
                } else {
                    stream.get_mut().write_all(b"220 ready\r\n").unwrap();
                    command(
                        &mut stream,
                        "EHLO ",
                        &format!("250-local\r\n250 AUTH {mechanism}\r\n"),
                    );
                }
                let mut unexpected = String::new();
                let _ = stream.read_line(&mut unexpected);
                assert!(unexpected.is_empty());
            });
            let result = if incoming {
                endpoint
                    .imap(&endpoint.port.to_string(), "test")
                    .map(|_| ())
            } else {
                endpoint
                    .smtp(&endpoint.port.to_string(), "test")
                    .map(|_| ())
            };
            worker.join().unwrap();
            assert_eq!(
                result,
                Err(Error::OAuth),
                "{mechanism}, incoming={incoming}"
            );
        }
    }
}

pub(crate) fn ac29_attachment_mailbox(message: String) -> (Endpoint, thread::JoinHandle<()>) {
    let (endpoint, server, acceptor) = fixture("localhost", false);
    let worker = thread::spawn(move || {
        let mut stream = BufReader::new(
            acceptor
                .accept(accept(server.try_clone().unwrap()))
                .unwrap(),
        );
        stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
        command(
            &mut stream,
            "P3 CAPABILITY",
            "* CAPABILITY IMAP4rev1 ID\r\nP3 OK done\r\n",
        );
        command(&mut stream, "P4 ID ", "* ID NIL\r\nP4 OK done\r\n");
        let (headers, _) = message.split_once("\r\n\r\n").unwrap();
        let raw = format!("{headers}\r\n\r\n");
        let parts = concat!(
            "((\"TEXT\" \"PLAIN\" NIL NIL NIL \"7BIT\" 2 1)",
            "(\"IMAGE\" \"PNG\" NIL \"<logo>\" NIL \"7BIT\" 4 NIL (\"INLINE\" NIL))",
            "(\"APPLICATION\" \"OCTET-STREAM\" NIL NIL NIL \"7BIT\" 5 NIL (\"ATTACHMENT\" NIL))",
            "(\"APPLICATION\" \"OCTET-STREAM\" NIL NIL NIL \"7BIT\" 6 NIL (\"ATTACHMENT\" (\"FILENAME*\" \"UTF-8''%E9%99%84%E4%BB%B6\")))",
            "(\"APPLICATION\" \"PDF\" (\"NAME\" \"fallback.pdf\") NIL NIL \"7BIT\" 5 NIL (\"ATTACHMENT\" (\"FILENAME*0*\" \"UTF-8''%E6%B5%8B\" \"FILENAME*1*\" \"%E8%AF%95.pdf\")))",
            "(\"APPLICATION\" \"PDF\" (\"NAME\" \"=?UTF-8?B?5Y+R56WoLnBkZg==?=\") NIL NIL \"7BIT\" 6)",
            " \"MIXED\")"
        );
        let headers = format!(
            "* 1 FETCH (UID 1 FLAGS () BODYSTRUCTURE {parts} BODY[HEADER] {{{}}}\r\n{raw})\r\n",
            raw.len()
        );
        for (cmd, response) in [
            ("LOGIN ", ""),
            ("SELECT ", "* 1 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n"),
            ("FETCH 1:*", headers.as_str()),
            ("UID SEARCH SINCE ", "* SEARCH 1\r\n"),
            ("LIST ", "* LIST () \"/\" \"INBOX\"\r\n"),
            ("CAPABILITY", "* CAPABILITY IMAP4rev1 UIDPLUS\r\n"),
            ("LOGOUT", "* BYE closing\r\n"),
        ] {
            imap_reply(&mut stream, cmd, response);
        }
        drop(stream);
        let mut body = BufReader::new(acceptor.accept(accept(server)).unwrap());
        body.get_mut().write_all(b"* OK hello\r\n").unwrap();
        command(
            &mut body,
            "P3 CAPABILITY",
            "* CAPABILITY IMAP4rev1 ID\r\nP3 OK done\r\n",
        );
        command(&mut body, "P4 ID ", "* ID NIL\r\nP4 OK done\r\n");
        imap_reply(&mut body, "LOGIN ", "");
        imap_reply(
            &mut body,
            "EXAMINE ",
            "* 1 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n",
        );
        let reply = format!(
            "* 1 FETCH (UID 1 BODY[] {{{}}}\r\n{message})\r\n",
            message.len()
        );
        imap_reply(&mut body, "UID FETCH 1 ", &reply);
    });
    (endpoint, worker)
}

#[test]
#[ignore = "AC-29 uses isolated language settings and loopback mailboxes."]
fn ac29_subjects_through_imap_pop_and_local_search() {
    use crate::{catalog::Criteria, settings::Language};
    let samples = ["", "Subject:\r\n", "Subject: 无主题\r\n"]
        .map(|subject| format!("From: Lin <lin@example.org>\r\n{subject}\r\n"));
    for pop in [false, true] {
        let (endpoint, server, acceptor) = fixture("localhost", false);
        let mail = samples.clone();
        let worker = thread::spawn(move || {
            let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
            if pop {
                stream.get_mut().write_all(b"+OK hello\r\n").unwrap();
                command(&mut stream, "USER ", "+OK\r\n");
                command(&mut stream, "PASS ", "+OK\r\n");
                command(
                    &mut stream,
                    "UIDL",
                    "+OK\r\n1 first\r\n2 second\r\n3 third\r\n.\r\n",
                );
                for (i, raw) in mail.iter().enumerate().rev() {
                    command(
                        &mut stream,
                        &format!("RETR {}\r\n", i + 1),
                        &format!("+OK\r\n{raw}Test\r\n.\r\n"),
                    );
                }
                command(&mut stream, "QUIT", "+OK\r\n");
            } else {
                stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
                command(
                    &mut stream,
                    "P3 CAPABILITY",
                    "* CAPABILITY IMAP4rev1 ID\r\nP3 OK done\r\n",
                );
                command(&mut stream, "P4 ID ", "* ID NIL\r\nP4 OK done\r\n");
                let headers = mail
                    .iter()
                    .enumerate()
                    .map(|(index, raw)| {
                        let uid = index + 1;
                        format!(
                            "* {uid} FETCH (UID {uid} FLAGS () BODY[HEADER] {{{}}}\r\n{raw})\r\n",
                            raw.len()
                        )
                    })
                    .collect::<String>();
                for (cmd, response) in [
                    ("LOGIN ", ""),
                    ("SELECT ", "* 3 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n"),
                    ("FETCH 1:*", headers.as_str()),
                    ("UID SEARCH SINCE ", "* SEARCH 1 2 3\r\n"),
                    ("LIST ", "* LIST () \"/\" \"INBOX\"\r\n"),
                    ("CAPABILITY", "* CAPABILITY IMAP4rev1 UIDPLUS\r\n"),
                    ("LOGOUT", "* BYE closing\r\n"),
                ] {
                    imap_reply(&mut stream, cmd, response);
                }
            }
        });
        let mut profile = Account::preset("me@example.org");
        profile.incoming = endpoint;
        profile.pop = pop;
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        if pop {
            store.sync_pop(&profile, "test", |_| true).unwrap();
        } else {
            store.sync(&profile, "test", |_| true).unwrap();
        }
        worker.join().unwrap();
        for language in [Language::English, Language::Chinese] {
            crate::i18n::init(language);
            let rows = store.index().unwrap();
            assert_eq!(rows.len(), 3);
            assert_eq!(rows.iter().filter(|r| r.subject.is_empty()).count(), 2);
            let criteria = Criteria {
                subject: "无主题".into(),
                ..Default::default()
            };
            let hits = rows
                .iter()
                .filter(|r| criteria.matching(r, &Default::default(), &Default::default()))
                .collect::<Vec<_>>();
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].subject, "无主题");
        }
    }
}

#[test]
fn certificate_name_mismatch_aborts_before_authentication() {
    let (endpoint, server, acceptor) = fixture("mismatch.invalid", false);
    let worker = thread::spawn(move || {
        if let Ok(mut secure) = acceptor.accept(accept(server)) {
            let mut buf = [0u8; 256];
            assert_eq!(secure.read(&mut buf).unwrap_or_default(), 0);
        }
    });
    assert!(matches!(
        endpoint.smtp(&endpoint.port.to_string(), "test"),
        Err(Error::Tls)
    ));
    worker.join().unwrap();
}

#[test]
fn outbox_append_distinguishes_server_rejection_from_lost_confirmation() {
    for (final_reply, sent_role) in [
        (Some("NO full"), None),
        (Some("OK stored"), None),
        (Some("OK stored"), Some("Sent Items")),
        (None, None),
    ] {
        let (endpoint, server, acceptor) = fixture("localhost", false);
        let mut profile = Account::preset("me@example.org");
        profile.incoming = endpoint;
        profile.auto_sent = false;
        let dir = tempfile::tempdir().unwrap();
        let mut db = Store::open(dir.path()).unwrap();
        db.classify("other", "Other Sent", &[imap_proto::NameAttribute::Sent])
            .unwrap();
        let mapped = if let Some(folder) = sent_role {
            db.classify(&profile.id, folder, &[imap_proto::NameAttribute::Sent])
                .unwrap();
            folder.to_owned()
        } else {
            profile.sent = "已发送".into();
            crate::sync::encode_folder(&profile.sent)
        };
        let mut draft = Draft::default();
        draft.content.account = profile.id.clone();
        draft.content.from = profile.email.clone();
        draft.content.to = "lin@example.org".into();
        draft.content.bcc = "hidden@example.org".into();
        draft.content.body = "工作安排".into();
        db.save(&draft, Some(0)).unwrap();
        db.0.execute_batch(
            "UPDATE recipients SET state='submitted'; UPDATE letters SET copy='pending';",
        )
        .unwrap();
        let expected = db.sent(&draft.id).unwrap();
        let worker = thread::spawn(move || {
            let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
            stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
            command(
                &mut stream,
                "P3 CAPABILITY",
                "* CAPABILITY IMAP4rev1\r\nP3 OK done\r\n",
            );
            let mut line = String::new();
            stream.read_line(&mut line).unwrap();
            let (tag, login) = line.split_once(' ').unwrap();
            assert!(login.starts_with("LOGIN "));
            write!(stream.get_mut(), "{tag} OK logged in\r\n").unwrap();
            line.clear();
            stream.read_line(&mut line).unwrap();
            let (tag, append) = line.split_once(' ').unwrap();
            assert!(append.starts_with("APPEND ") && append.contains(&mapped));
            assert!(append.contains(&format!("{{{}}}", expected.len())));
            stream.get_mut().write_all(b"+ continue\r\n").unwrap();
            let mut wire = vec![0; expected.len() + 2];
            stream.read_exact(&mut wire).unwrap();
            assert_eq!(&wire[..expected.len()], expected);
            assert!(!String::from_utf8_lossy(&wire).contains("hidden@example.org"));
            if let Some(reply) = final_reply {
                write!(stream.get_mut(), "{tag} {reply}\r\n").unwrap();
            }
        });
        let result = db.save_copy(&profile.id, |wire| profile.save_sent(&db, "test", wire));
        worker.join().unwrap();
        db.recover().unwrap();
        assert!(db.ready(&profile.id, i64::MAX).unwrap().is_none());
        let entry = db.entries().unwrap().pop().unwrap();
        match final_reply {
            Some("NO full") => {
                assert_eq!(result, Err(Error::Rejected));
                assert_eq!(entry.copy, "pending");
                assert!(!db.copy_due(&profile.id, crate::outbox::now()).unwrap());
                db.retry_copy(&draft.id).unwrap();
                assert!(db.copy_due(&profile.id, crate::outbox::now()).unwrap());
            }
            Some(_) => {
                assert_eq!(result, Ok(true));
                assert_eq!(entry.copy, "saved");
            }
            None => {
                assert_eq!(result, Err(Error::Conflict));
                assert_eq!(entry.copy, "uncertain");
                assert_eq!(db.retry_copy(&draft.id), Err(Error::Conflict));
                assert!(!db.copy_due(&profile.id, i64::MAX).unwrap());
            }
        }
    }
}

#[test]
fn imap_id_before_login_and_chinese_folder_sync() {
    let (endpoint, server, acceptor) = fixture("localhost", false);
    let worker = thread::spawn(move || {
        let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
        stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
        command(
            &mut stream,
            "P3 CAPABILITY",
            "* CAPABILITY IMAP4rev1 ID\r\nP3 OK done\r\n",
        );
        command(&mut stream, "P4 ID ", "* ID NIL\r\nP4 OK done\r\n");
        let raw = "From: Lin <lin@example.org>\r\nSubject: hello\r\n\r\n";
        let headers = format!(
            "* 1 FETCH (UID 12 FLAGS () BODY[HEADER] {{{}}}\r\n{raw})\r\n",
            raw.len()
        );
        for (expected, response) in [
            ("LOGIN ", ""),
            ("SELECT ", "* 1 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n"),
            ("FETCH 1:*", headers.as_str()),
            ("UID SEARCH SINCE ", "* SEARCH 12\r\n"),
            (
                "LIST ",
                "* LIST () \"/\" \"INBOX\"\r\n* LIST () \"/\" \"&U,BTFw-\"\r\n",
            ),
            ("CAPABILITY", "* CAPABILITY IMAP4rev1 UIDPLUS\r\n"),
            ("SELECT ", "* 0 EXISTS\r\n* OK [UIDVALIDITY 7] valid\r\n"),
            ("LOGOUT", "* BYE closing\r\n"),
        ] {
            imap_reply(&mut stream, expected, response);
        }
    });
    let mut profile = Account::preset("me@example.org");
    profile.incoming = endpoint;
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let started = std::time::Instant::now();
    store
        .sync(&profile, "test", |_| {
            println!("first batch {:?}", started.elapsed());
            true
        })
        .unwrap();
    worker.join().unwrap();
    assert_eq!(store.index().unwrap()[0].subject, "hello");
    assert_eq!(
        crate::sync::decode_folder(&store.folders().unwrap()[0].1),
        "台北"
    );
}

#[test]
fn noselect_parent_keeps_its_settings_until_it_is_selectable_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("work@example.org");
    account.id = "work".into();
    db.0.execute_batch(
        "INSERT INTO folders VALUES('work','Trips',9);
         INSERT INTO roles VALUES('work','archive','Trips');
         INSERT INTO sorts VALUES('folder:work:Trips',2);
         INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
         VALUES('work','Trips',9,12,100,'A','','Saved trip','',0,0,0);",
    ).unwrap();
    db.pin("work", "Trips", true).unwrap();
    db.change(1, crate::organize::Change::Star(true)).unwrap();
    let (endpoint, login) = folder_peer();
    account.incoming = endpoint;
    let peer = thread::spawn(move || {
        for attributes in ["\\Noselect", ""] {
            let mut stream = login();
            imap_reply(
                &mut stream,
                "SELECT \"INBOX\"",
                "* 0 EXISTS\r\n* OK [UIDVALIDITY 12] valid\r\n",
            );
            imap_reply(
                &mut stream,
                "LIST ",
                &format!(
                    "* LIST ({attributes}) \"/\" \"Trips\"\r\n* LIST () \"/\" \"Trips/2026\"\r\n"
                ),
            );
            imap_reply(
                &mut stream,
                "CAPABILITY",
                "* CAPABILITY IMAP4rev1 UIDPLUS\r\n",
            );
            if attributes.is_empty() {
                imap_reply(
                    &mut stream,
                    "SELECT \"Trips\"",
                    "* 0 EXISTS\r\n* OK [UIDVALIDITY 15] valid\r\n",
                );
            }
            imap_reply(
                &mut stream,
                "SELECT \"Trips/2026\"",
                "* 0 EXISTS\r\n* OK [UIDVALIDITY 14] valid\r\n",
            );
            imap_reply(&mut stream, "LOGOUT", "* BYE bye\r\n");
        }
    });
    db.sync(&account, "test", |_| true).unwrap();
    let parent = ("work".to_owned(), "Trips".to_owned());
    assert_eq!(
        db.folders().unwrap(),
        [("work".to_owned(), "Trips/2026".to_owned())]
    );
    assert!(db.index().unwrap().is_empty());
    assert!(db.issues().unwrap().is_empty());
    assert!(db.change(1, crate::organize::Change::Read(true)).is_err());
    assert_eq!(
        db.request_folder("work", "Trips", "rename", "Tours"),
        Err(crate::outbox::Error::Rejected)
    );
    db.replay(&account, "test").unwrap();
    db.sync(&account, "test", |_| true).unwrap();
    peer.join().unwrap();
    assert!(db.folders().unwrap().contains(&parent));
    assert_eq!(db.catalog().unwrap().pins, [parent]);
    assert_eq!(db.role("work", "archive").unwrap(), "Trips");
    assert_eq!(db.view_sort("folder:work:Trips").unwrap(), 2);
    assert!(db.index().unwrap().is_empty());
    assert_eq!(db.issues().unwrap().len(), 1);
}

#[test]
fn a_server_removed_folder_name_is_available_after_sync_reconciles_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("work@example.org");
    account.id = "work".into();
    db.0.execute_batch(
        "INSERT INTO folders VALUES('work','Trips',9),('home','Trips',9);
         INSERT INTO roles VALUES('work','archive','Trips');
         INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
         VALUES('work','Trips',9,12,100,'A','','Saved trip','',0,0,0);",
    ).unwrap();
    db.pin("work", "Trips", true).unwrap();
    let (endpoint, login) = folder_peer();
    account.incoming = endpoint;
    let peer = thread::spawn(move || {
        let mut stream = login();
        imap_reply(
            &mut stream,
            "SELECT \"INBOX\"",
            "* 0 EXISTS\r\n* OK [UIDVALIDITY 12] valid\r\n",
        );
        imap_reply(
            &mut stream,
            "LIST ",
            "* LIST () \"/\" \"INBOX\"\r\n* LIST () \"/\" \"Receipts\"\r\n",
        );
        imap_reply(
            &mut stream,
            "CAPABILITY",
            "* CAPABILITY IMAP4rev1 UIDPLUS\r\n",
        );
        imap_reply(
            &mut stream,
            "SELECT \"Receipts\"",
            "* 0 EXISTS\r\n* OK [UIDVALIDITY 14] valid\r\n",
        );
        imap_reply(&mut stream, "LOGOUT", "* BYE bye\r\n");
        let mut create = login();
        imap_reply(&mut create, "CREATE \"Trips\"", "");
        imap_reply(
            &mut create,
            "STATUS \"Trips\"",
            "* STATUS \"Trips\" (UIDVALIDITY 15)\r\n",
        );
        imap_reply(&mut create, "LOGOUT", "* BYE bye\r\n");
    });
    db.sync(&account, "test", |_| true).unwrap();
    let folders = db.folders().unwrap();
    assert!(!folders.contains(&("work".into(), "Trips".into())));
    assert!(folders.contains(&("home".into(), "Trips".into())));
    assert!(folders.contains(&("work".into(), "Receipts".into())));
    assert!(db.catalog().unwrap().pins.is_empty());
    assert!(!db.special("work", "Trips").unwrap());
    db.request_folder("work", "", "create", "Trips").unwrap();
    assert_eq!(
        db.process_folders(&account, "test"),
        Ok(crate::folders::FolderRun::Changed)
    );
    peer.join().unwrap();
    assert!(
        db.folders()
            .unwrap()
            .contains(&("work".into(), "Trips".into()))
    );
    assert!(db.index().unwrap().is_empty());
    assert_eq!(
        db.0.query_row(
            "SELECT count(*) FROM messages WHERE folder='Trips'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}

fn imap_request<S: Read + Write>(stream: &mut BufReader<S>, expected: &str) -> (String, String) {
    let mut request = String::new();
    stream.read_line(&mut request).unwrap();
    let (tag, command) = request.trim_end().split_once(' ').unwrap();
    assert!(command.starts_with(expected), "expected {expected}");
    (tag.into(), command.into())
}

pub(crate) fn imap_reply<S: Read + Write>(
    stream: &mut BufReader<S>,
    expected: &str,
    response: &str,
) {
    let (tag, _) = imap_request(stream, expected);
    write!(stream.get_mut(), "{response}{tag} OK done\r\n").unwrap();
}

fn headers(ids: impl IntoIterator<Item = u32>) -> String {
    let mut text = String::new();
    for uid in ids {
        let raw = format!("From: Lin <lin@example.org>\r\nSubject: message {uid}\r\n\r\n");
        text.push_str(&format!(
            "* {uid} FETCH (UID {uid} FLAGS () BODY[HEADER] {{{}}}\r\n{raw})\r\n",
            raw.len()
        ));
    }
    text
}

// Interrupt between two commits to exercise the same cursor a foreground poll observes.
pub(crate) fn serve_inbox(
    total: u32,
    first: bool,
    disconnect: bool,
) -> (Endpoint, thread::JoinHandle<()>) {
    let (endpoint, server, acceptor) = fixture("localhost", false);
    let worker = thread::spawn(move || {
        let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
        stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
        command(
            &mut stream,
            "P3 CAPABILITY",
            "* CAPABILITY IMAP4rev1\r\nP3 OK done\r\n",
        );
        imap_reply(&mut stream, "LOGIN ", "");
        imap_reply(
            &mut stream,
            "SELECT ",
            &format!("* {total} EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n"),
        );
        let search = format!(
            "* SEARCH {}\r\n",
            (1..=total)
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join(" ")
        );
        if first {
            let start = total - 49;
            if disconnect {
                imap_request(&mut stream, &format!("FETCH {start}:* "));
                return;
            }
            imap_reply(
                &mut stream,
                &format!("FETCH {start}:* "),
                &headers(start..=total),
            );
        } else {
            imap_reply(&mut stream, "UID SEARCH ALL", &search);
        }
        let (tag, query) = imap_request(&mut stream, "UID SEARCH SINCE ");
        let cutoff = chrono::DateTime::from_timestamp(crate::outbox::now(), 0).unwrap()
            - chrono::Duration::days(90);
        let since = chrono::NaiveDate::parse_from_str(
            query.trim_start_matches("UID SEARCH SINCE "),
            "%d-%b-%Y",
        )
        .unwrap();
        assert!((since - cutoff.date_naive()).num_days().abs() <= 1);
        write!(stream.get_mut(), "{search}{tag} OK done\r\n").unwrap();
        let mut expected: std::collections::HashSet<_> =
            (1..=if first { total - 50 } else { total }).collect();
        let mut batches = 0;
        while !expected.is_empty() {
            let (tag, cmd) = imap_request(&mut stream, "UID FETCH ");
            if disconnect && batches == 1 {
                return;
            }
            let ids: Vec<_> = cmd
                .split_whitespace()
                .nth(2)
                .unwrap()
                .split(',')
                .map(|s| s.parse::<u32>().unwrap())
                .collect();
            assert!(ids.len() <= 100);
            for id in &ids {
                assert!(expected.remove(id), "unexpected or duplicate UID {id}");
            }
            assert!(cmd.contains("BODY.PEEK[HEADER]"));
            write!(stream.get_mut(), "{}{tag} OK done\r\n", headers(ids)).unwrap();
            batches += 1;
        }
        imap_reply(&mut stream, "LIST ", "* LIST () \"/\" \"INBOX\"\r\n");
        imap_reply(&mut stream, "CAPABILITY", "* CAPABILITY IMAP4rev1\r\n");
        imap_reply(&mut stream, "LOGOUT", "* BYE closing\r\n");
    });
    (endpoint, worker)
}

pub(crate) fn reject_uidl() -> (Endpoint, thread::JoinHandle<()>) {
    let (endpoint, server, acceptor) = fixture("localhost", false);
    let worker = thread::spawn(move || {
        let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
        stream.get_mut().write_all(b"+OK hello\r\n").unwrap();
        command(&mut stream, "USER ", "+OK\r\n");
        command(&mut stream, "PASS ", "+OK\r\n");
        command(&mut stream, "UIDL", "-ERR unsupported\r\n");
    });
    (endpoint, worker)
}

pub(crate) fn serve_pop(first_uid: u32, total: u32) -> (Endpoint, thread::JoinHandle<()>) {
    let (endpoint, server, acceptor) = fixture("localhost", false);
    let worker = thread::spawn(move || {
        let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
        stream.get_mut().write_all(b"+OK hello\r\n").unwrap();
        command(&mut stream, "USER ", "+OK\r\n");
        command(&mut stream, "PASS ", "+OK\r\n");
        let mut ids = String::from("+OK\r\n");
        for i in 1..=total {
            ids.push_str(&format!("{i} sample-{i}\r\n"));
        }
        ids.push_str(".\r\n");
        command(&mut stream, "UIDL", &ids);
        for i in (first_uid..=total).rev() {
            command(
                &mut stream,
                &format!("RETR {i}\r\n"),
                &format!(
                    "+OK\r\nFrom: Lin <lin@example.org>\r\nSubject: message {i}\r\n\r\nTest\r\n.\r\n"
                ),
            );
        }
        command(&mut stream, "QUIT", "+OK\r\n");
    });
    (endpoint, worker)
}

pub(crate) fn probe_imap() -> (Endpoint, thread::JoinHandle<()>) {
    let (endpoint, server, acceptor) = fixture("localhost", false);
    let worker = thread::spawn(move || {
        let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
        stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
        imap_reply(&mut stream, "CAPABILITY", "* CAPABILITY IMAP4rev1\r\n");
        let (tag, login) = imap_request(&mut stream, "LOGIN ");
        assert!(login.ends_with("\"synthetic\"") || login.ends_with(" synthetic"));
        write!(stream.get_mut(), "{tag} OK done\r\n").unwrap();
        imap_reply(&mut stream, "LOGOUT", "* BYE bye\r\n");
    });
    (endpoint, worker)
}

pub(crate) fn probe_smtp(
    success: bool,
    expected: &'static str,
) -> (Endpoint, thread::JoinHandle<()>) {
    let (endpoint, server, acceptor) = fixture("localhost", false);
    let worker = thread::spawn(move || {
        let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
        stream.get_mut().write_all(b"220 ready\r\n").unwrap();
        command(
            &mut stream,
            "EHLO ",
            "250-local\r\n250-SIZE 900000\r\n250 AUTH PLAIN\r\n",
        );
        let mut auth = String::new();
        stream.read_line(&mut auth).unwrap();
        let token = STANDARD.encode(format!("\0me@example.org\0{expected}"));
        assert!(auth.trim_end() == format!("AUTH PLAIN {token}"));
        if success {
            stream.get_mut().write_all(b"235 ready\r\n").unwrap();
            command(&mut stream, "QUIT", "221 bye\r\n");
        } else {
            stream
                .get_mut()
                .write_all(b"535 authentication failed\r\n")
                .unwrap();
        }
    });
    (endpoint, worker)
}

pub(crate) fn failing_inbox(timeout: bool) -> (Endpoint, thread::JoinHandle<()>) {
    let (endpoint, server, acceptor) = fixture("localhost", false);
    let worker = thread::spawn(move || {
        let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
        if timeout {
            // Leave the TLS connection open until Posta times out waiting for the greeting.
            stream
                .get_mut()
                .sock
                .set_read_timeout(Some(Duration::from_secs(38)))
                .unwrap();
            let result = stream.read(&mut [0u8; 1]);
            assert!(
                matches!(result, Ok(0))
                    || result.is_err_and(|e| matches!(
                        e.kind(),
                        std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset
                    ))
            );
            return;
        }
        stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
        command(
            &mut stream,
            "P3 CAPABILITY",
            "* CAPABILITY IMAP4rev1\r\nP3 OK done\r\n",
        );
        let (tag, _) = imap_request(&mut stream, "LOGIN ");
        write!(stream.get_mut(), "{tag} NO authentication failed\r\n").unwrap();
    });
    (endpoint, worker)
}

#[test]
fn imap_first_fifty_and_interrupted_incremental_sync_count_each_arrival_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let reader = Store::open(dir.path()).unwrap();
    let mut profile = Account::preset("me@example.org");
    assert_eq!(profile.days, 90);
    let (endpoint, worker) = serve_inbox(157, true, true);
    profile.incoming = endpoint;
    let failed = db.sync(&profile, "test", |_| panic!("incomplete batch published"));
    worker.join().unwrap();
    assert!(matches!(failed, Err(crate::outbox::Error::Network)));
    assert!(reader.folders().unwrap().is_empty());

    let (endpoint, worker) = serve_inbox(157, true, false);
    profile.incoming = endpoint;
    let start = std::time::Instant::now();
    profile.save(&db, None).unwrap();
    let mut sizes = Vec::new();
    db.sync(&profile, "test", |progress| {
        assert_eq!(progress.folder, "INBOX");
        assert_eq!(
            progress.total,
            if sizes.is_empty() { None } else { Some(157) }
        );
        let rows = reader.index().unwrap();
        if sizes.is_empty() {
            assert_eq!(rows.len(), 50);
            assert!(
                rows.iter()
                    .all(|r| !r.cached && reader.locate(r.key).unwrap().uid >= 108)
            );
            println!(
                "first 50 headers readable after {}ms",
                start.elapsed().as_millis()
            );
        }
        assert_eq!(progress.processed, rows.len());
        sizes.push(rows.len());
        true
    })
    .unwrap();
    worker.join().unwrap();
    assert_eq!(sizes, [50, 150, 157]);
    let mut previous: i64 = 157;
    let mut received = Vec::new();
    for disconnect in [true, false] {
        let (endpoint, worker) = serve_inbox(389, false, disconnect);
        profile.incoming = endpoint;
        let result = db.sync(&profile, "test", |_| {
            let latest: i64 = reader
                .0
                .query_row("SELECT MAX(uid) FROM messages", [], |row| row.get(0))
                .unwrap();
            received.extend(
                reader
                    .arrivals(&profile.id, Some((9, previous)), 9, latest)
                    .unwrap(),
            );
            previous = latest;
            true
        });
        worker.join().unwrap();
        if disconnect {
            assert!(matches!(result, Err(crate::outbox::Error::Network)));
        } else {
            result.unwrap();
        }
    }
    assert_eq!(reader.index().unwrap().len(), 389);
    assert_eq!(received.len(), 232);
    received.sort_unstable();
    received.dedup();
    assert_eq!(received.len(), 232);
}

#[test]
fn empty_inbox_receives_a_large_burst_as_new_mail() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let reader = Store::open(dir.path()).unwrap();
    let mut profile = Account::preset("new@example.org");
    db.0.execute("INSERT INTO folders VALUES(?1,'INBOX',9)", [&profile.id])
        .unwrap();
    let (endpoint, worker) = serve_inbox(120, false, false);
    profile.incoming = endpoint;
    let mut previous = 0;
    let mut counts = Vec::new();
    db.sync(&profile, "test", |_| {
        let latest: i64 = reader
            .0
            .query_row("SELECT MAX(uid) FROM messages", [], |row| row.get(0))
            .unwrap();
        counts.push(
            reader
                .arrivals(&profile.id, Some((9, previous)), 9, latest)
                .unwrap()
                .len(),
        );
        previous = latest;
        true
    })
    .unwrap();
    worker.join().unwrap();
    assert_eq!(counts, [100, 20]);
}

#[test]
fn imap_idle_observes_exists_and_terminates_with_done() {
    let (endpoint, server, acceptor) = fixture("localhost", false);
    let worker = thread::spawn(move || {
        let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
        stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
        command(
            &mut stream,
            "P3 CAPABILITY",
            "* CAPABILITY IMAP4rev1 IDLE\r\nP3 OK done\r\n",
        );
        for (expected, response) in [
            ("LOGIN ", ""),
            ("CAPABILITY", "* CAPABILITY IMAP4rev1 IDLE\r\n"),
            ("EXAMINE ", "* 0 EXISTS\r\n* OK [UIDVALIDITY 10] valid\r\n"),
            ("IDLE", "+ idling\r\n* 1 EXISTS\r\n"),
        ] {
            let mut line = String::new();
            stream.read_line(&mut line).unwrap();
            let (tag, cmd) = line.split_once(' ').unwrap();
            assert!(cmd.starts_with(expected));
            if expected == "IDLE" {
                stream.get_mut().write_all(response.as_bytes()).unwrap();
                command(&mut stream, "DONE", &format!("{tag} OK end\r\n"));
            } else {
                write!(stream.get_mut(), "{response}{tag} OK done\r\n").unwrap();
            }
        }
    });
    let mut session = endpoint.imap(&endpoint.port.to_string(), "test").unwrap();
    assert!(session.capabilities().unwrap().has_str("IDLE"));
    session.examine("INBOX").unwrap();
    let result = session
        .idle()
        .timeout(Duration::from_secs(3))
        .keepalive(false)
        .wait_while(imap::extensions::idle::stop_on_any)
        .unwrap();
    assert_eq!(result, imap::extensions::idle::WaitOutcome::MailboxChanged);
    worker.join().unwrap();
}

#[test]
fn star_permissions_are_rechecked_on_reconnect_without_affecting_pop() {
    use crate::organize::Change;
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("work@example.org");
    account.id = "work".into();
    store.0.execute_batch("
        INSERT INTO folders VALUES('work','INBOX',9), ('local','INBOX',0);
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES(1,'work','INBOX',9,12,100,'A','a@example.org','same','',1,1,0),
              (2,'local','INBOX',0,12,100,'A','a@example.org','same','',1,1,0);
    ").unwrap();
    store.priority(&[1, 2], 1).unwrap();
    store.schedule(1, 300, 100).unwrap();
    store.change(1, Change::Star(false)).unwrap();
    store.change(2, Change::Star(false)).unwrap();
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    let (endpoint, server, acceptor) = fixture("localhost", false);
    account.incoming = endpoint;
    let worker = thread::spawn(move || {
        let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
        stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
        imap_reply(&mut stream, "CAPABILITY", "* CAPABILITY IMAP4rev1\r\n");
        imap_reply(&mut stream, "LOGIN ", "");
        imap_reply(
            &mut stream,
            "SELECT ",
            "* 1 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n* OK [PERMANENTFLAGS (\\Seen \\Flagged)] flags\r\n",
        );
        imap_reply(
            &mut stream,
            "UID STORE 12 -FLAGS (\\Flagged)",
            "* 1 FETCH (UID 12 FLAGS ())\r\n",
        );
    });
    store.replay(&account, "test").unwrap();
    worker.join().unwrap();
    let records = store.index().unwrap();
    assert_eq!(records.len(), 2);
    assert!(
        records
            .iter()
            .all(|r| !r.starred && !r.pending && r.unread && r.priority == 1)
    );
    assert_eq!(
        records.iter().find(|r| r.key == 1).unwrap().reminder,
        Some(300)
    );

    for (mode, flags, writable) in [
        ("READ-ONLY", Some("\\Seen \\Flagged"), false),
        ("READ-WRITE", Some("\\Seen \\*"), false),
        ("READ-WRITE", Some(""), false),
        ("READ-WRITE", Some("\\Seen \\flagged"), true),
        ("READ-ONLY", None, false),
        ("READ-WRITE", None, true),
    ] {
        let (endpoint, server, acceptor) = fixture("localhost", false);
        account.incoming = endpoint;
        let worker = thread::spawn(move || {
            let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
            stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
            imap_reply(&mut stream, "CAPABILITY", "* CAPABILITY IMAP4rev1\r\n");
            imap_reply(&mut stream, "LOGIN ", "");
            let (tag, _) = imap_request(&mut stream, "SELECT \"INBOX\"");
            let permissions = flags
                .map(|f| format!("* OK [PERMANENTFLAGS ({f})] flags\r\n"))
                .unwrap_or_default();
            write!(stream.get_mut(), "* 1 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n{permissions}{tag} OK [{mode}] done\r\n").unwrap();
            imap_reply(&mut stream, "UID SEARCH ALL", "* SEARCH 12\r\n");
            imap_reply(&mut stream, "UID SEARCH SINCE ", "* SEARCH 12\r\n");
            imap_reply(&mut stream, "UID FETCH 12 ", &headers([12]));
            imap_reply(&mut stream, "LIST ", "* LIST () \"/\" \"INBOX\"\r\n");
            imap_reply(&mut stream, "CAPABILITY", "* CAPABILITY IMAP4rev1\r\n");
            imap_reply(&mut stream, "LOGOUT", "* BYE closing\r\n");
        });
        store.sync(&account, "test", |_| true).unwrap();
        worker.join().unwrap();
        let records = store.index().unwrap();
        let remote = records.iter().find(|r| r.key == 1).unwrap();
        assert_eq!(remote.star_writable, writable, "{mode} {flags:?}");
        assert!(remote.unread && !remote.starred && !remote.pending);
        assert_eq!((remote.priority, remote.reminder), (1, Some(300)));
        assert!(records.iter().find(|r| r.key == 2).unwrap().star_writable);
        if !writable {
            assert!(matches!(
                store.change(1, Change::Star(true)),
                Err(crate::outbox::Error::Rejected)
            ));
        }
    }
    store.change(1, Change::Star(true)).unwrap();
    store.change(2, Change::Star(true)).unwrap();
    assert!(
        store
            .index()
            .unwrap()
            .iter()
            .all(|r| r.starred && r.pending == (r.key == 1))
    );
}

pub(crate) fn folder_peer() -> (
    Endpoint,
    impl Fn() -> BufReader<StreamOwned<ServerConnection, TcpStream>>,
) {
    let (endpoint, server, acceptor) = fixture("localhost", false);
    let login = move || {
        let mut stream = BufReader::new(
            acceptor
                .accept(accept(server.try_clone().unwrap()))
                .unwrap(),
        );
        stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
        imap_reply(&mut stream, "CAPABILITY", "* CAPABILITY IMAP4rev1\r\n");
        imap_reply(&mut stream, "LOGIN ", "");
        stream
    };
    (endpoint, login)
}

#[test]
fn removing_a_nonempty_folder_drains_only_confirmed_uids_before_delete() {
    use crate::folders::FolderRun;
    for outcome in ["empty", "arrival", "read_only"] {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Store::open(dir.path()).unwrap();
        let mut account = Account::preset("work@example.org");
        account.id = "work".into();
        account.interval = u32::MAX;
        db.0.execute_batch(
            "INSERT INTO folders VALUES('work','Trips',9);
             INSERT INTO capabilities VALUES('work',1);
             INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
             VALUES('work','Trips',9,12,100,'A','','Trip','',1,0,0);",
        ).unwrap();
        let (endpoint, login) = folder_peer();
        account.incoming = endpoint;
        let peer = thread::spawn(move || {
            let mut scan = login();
            let selected = "* 1 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n";
            imap_reply(&mut scan, "EXAMINE \"Trips\"", selected);
            imap_reply(&mut scan, "UID SEARCH ALL", "* SEARCH 12\r\n");
            imap_reply(&mut scan, "LOGOUT", "* BYE bye\r\n");
            let mut expunge = login();
            imap_reply(
                &mut expunge,
                "CAPABILITY",
                "* CAPABILITY IMAP4rev1 UIDPLUS\r\n",
            );
            if outcome == "read_only" {
                imap_reply(
                    &mut expunge,
                    "SELECT \"Trips\"",
                    &format!("{selected}* OK [READ-ONLY] locked\r\n"),
                );
                return;
            }
            imap_reply(&mut expunge, "SELECT \"Trips\"", selected);
            imap_reply(&mut expunge, "UID SEARCH UID 12", "* SEARCH 12\r\n");
            imap_reply(
                &mut expunge,
                "UID STORE 12 +FLAGS (\\Deleted)",
                "* 1 FETCH (UID 12 FLAGS (\\Deleted))\r\n",
            );
            imap_reply(&mut expunge, "UID EXPUNGE 12", "* 1 EXPUNGE\r\n");
            imap_reply(&mut expunge, "UID SEARCH UID 12", "* SEARCH\r\n");
            imap_reply(&mut expunge, "LOGOUT", "* BYE bye\r\n");
            let mut remove = login();
            let remaining = u32::from(outcome == "arrival");
            imap_reply(
                &mut remove,
                "STATUS \"Trips\" (UIDVALIDITY MESSAGES)",
                &format!("* STATUS \"Trips\" (UIDVALIDITY 9 MESSAGES {remaining})\r\n"),
            );
            if remaining == 0 {
                imap_reply(&mut remove, "DELETE \"Trips\"", "");
                imap_reply(&mut remove, "LOGOUT", "* BYE bye\r\n");
            }
        });
        db.request_folder("work", "Trips", "remove", "").unwrap();
        assert_eq!(db.process_folders(&account, "test"), Ok(FolderRun::Scanned));
        let task = db.folder_task("work").unwrap().unwrap();
        assert_eq!(task.count, 1);
        db.confirm_folder(&task, true).unwrap();
        db.recover().unwrap();
        let result = db.process_folders(&account, "test");
        peer.join().unwrap();
        assert_eq!(
            db.index().unwrap().len(),
            usize::from(outcome == "read_only")
        );
        if outcome == "empty" {
            assert_eq!(result, Ok(FolderRun::Changed));
            assert!(db.folders().unwrap().is_empty());
        } else {
            assert_eq!(
                result,
                Err(if outcome == "arrival" {
                    Error::Conflict
                } else {
                    Error::Rejected
                })
            );
            let failed = db.folder_task("work").unwrap().unwrap();
            assert_eq!(failed.state, "failed");
            assert_eq!(failed.count, i64::from(outcome == "read_only"));
            assert_eq!(db.folders().unwrap().len(), 1);
            db.confirm_folder(&failed, false).unwrap();
        }
        db.replay(&account, "test").unwrap();
        assert_eq!(
            db.0.query_row("SELECT count(*) FROM actions", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

#[test]
fn renamed_folder_keeps_permissions_and_sort_until_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("work@example.org");
    account.id = "work".into();
    store.0.execute_batch("
        INSERT INTO folders VALUES('work','Trips',9),('home','Trips',9);
        INSERT INTO capabilities VALUES('work',1);
        INSERT INTO rights VALUES('work','Trips',9,'star'),('home','Trips',9,'read');
        INSERT INTO sorts VALUES('folder:work:Trips',2),('folder:home:Trips',1);
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES(1,'work','Trips',9,12,100,'A','a@example.org','copy','',1,0,0),
              (2,'home','Trips',9,12,100,'A','a@example.org','copy','',1,0,0);
    ").unwrap();
    store.pin("work", "Trips", true).unwrap();
    store.pin("home", "Trips", true).unwrap();
    assert!(matches!(
        store.request_folder("work", "Trips", "rename", "Trips"),
        Err(crate::outbox::Error::Conflict)
    ));
    store
        .0
        .execute("INSERT INTO folders VALUES('work','Taken',10)", [])
        .unwrap();
    assert!(matches!(
        store.request_folder("work", "Trips", "rename", "Taken"),
        Err(crate::outbox::Error::Conflict)
    ));
    assert!(store.folder_task("work").unwrap().is_none());

    let (endpoint, login) = folder_peer();
    account.incoming = endpoint;
    let worker = thread::spawn(move || {
        let mut create = login();
        imap_reply(&mut create, "CREATE \"Notes\"", "");
        imap_reply(
            &mut create,
            "STATUS \"Notes\" (UIDVALIDITY)",
            "* STATUS \"Notes\" (UIDVALIDITY 11)\r\n",
        );
        imap_reply(&mut create, "LOGOUT", "* BYE bye\r\n");
        let mut rename = login();
        imap_reply(
            &mut rename,
            "STATUS \"Trips\" (UIDVALIDITY MESSAGES)",
            "* STATUS \"Trips\" (UIDVALIDITY 9 MESSAGES 1)\r\n",
        );
        imap_reply(&mut rename, "RENAME \"Trips\" \"Past\"", "");
        imap_reply(&mut rename, "LOGOUT", "* BYE bye\r\n");
        let empty = "* 0 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n";
        let mut scan = login();
        imap_reply(&mut scan, "EXAMINE \"Past\"", empty);
        imap_reply(&mut scan, "UID SEARCH ALL", "* SEARCH\r\n");
        imap_reply(&mut scan, "LOGOUT", "* BYE bye\r\n");
        let mut remove = login();
        imap_reply(
            &mut remove,
            "STATUS \"Past\" (UIDVALIDITY MESSAGES)",
            "* STATUS \"Past\" (UIDVALIDITY 9 MESSAGES 0)\r\n",
        );
        imap_reply(&mut remove, "DELETE \"Past\"", "");
        imap_reply(&mut remove, "LOGOUT", "* BYE bye\r\n");
    });
    store.request_folder("work", "", "create", "Notes").unwrap();
    assert_eq!(
        store.process_folders(&account, "test").unwrap(),
        crate::folders::FolderRun::Changed
    );
    assert_eq!(
        store
            .0
            .query_row(
                "SELECT validity FROM folders WHERE account='work' AND name='Notes'",
                [],
                |row| row.get::<_, u32>(0),
            )
            .unwrap(),
        11
    );
    store
        .request_folder("work", "Trips", "rename", "Past")
        .unwrap();
    assert_eq!(
        store.process_folders(&account, "test").unwrap(),
        crate::folders::FolderRun::Changed
    );
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(
        store.catalog().unwrap().pins,
        [
            ("work".into(), "Past".into()),
            ("home".into(), "Trips".into())
        ]
    );
    assert_eq!(store.view_sort("folder:work:Past").unwrap(), 2);
    assert_eq!(store.view_sort("folder:work:Trips").unwrap(), 0);
    assert_eq!(store.view_sort("folder:home:Trips").unwrap(), 1);
    let copies = store.index().unwrap();
    assert_eq!(copies.len(), 2);
    assert!(
        copies
            .iter()
            .any(|r| r.key == 1 && r.folder == "Past" && !r.star_writable)
    );
    assert!(
        copies
            .iter()
            .any(|r| r.key == 2 && r.folder == "Trips" && r.star_writable)
    );

    store.prune("work", "Past", 9, &Default::default()).unwrap();
    store.request_folder("work", "Past", "remove", "").unwrap();
    assert_eq!(
        store.process_folders(&account, "test").unwrap(),
        crate::folders::FolderRun::Scanned
    );
    let task = store.folder_task("work").unwrap().unwrap();
    store.confirm_folder(&task, true).unwrap();
    assert_eq!(
        store.process_folders(&account, "test").unwrap(),
        crate::folders::FolderRun::Changed
    );
    worker.join().unwrap();
    assert_eq!(
        store.catalog().unwrap().pins,
        [("home".into(), "Trips".into())]
    );
    assert_eq!(store.view_sort("folder:work:Past").unwrap(), 0);
    let rights: String = store
        .0
        .query_row("SELECT group_concat(account) FROM rights", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(rights, "home");
    store.0.execute_batch("
        INSERT INTO folders VALUES('work','Past',10);
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES(3,'work','Past',10,12,90,'A','a@example.org','new','',1,0,0);
    ").unwrap();
    let copies = store.index().unwrap();
    assert_eq!(copies.len(), 2);
    assert!(copies.iter().any(|r| r.key == 3 && r.star_writable));
    assert_eq!(store.view_sort("folder:work:Past").unwrap(), 0);
    assert_eq!(store.index().unwrap()[0].key, 2);
}

#[test]
fn moving_one_message_never_expunges_a_previously_deleted_neighbor() {
    for mode in ["MOVE UIDPLUS", "UIDPLUS", "IMAP4rev1"] {
        let (endpoint, server, acceptor) = fixture("localhost", false);
        let worker = thread::spawn(move || {
            let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
            stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
            command(
                &mut stream,
                "P3 CAPABILITY",
                "* CAPABILITY IMAP4rev1\r\nP3 OK done\r\n",
            );
            let mut steps = vec![
                ("LOGIN ", String::new(), ""),
                (
                    "CAPABILITY",
                    format!("* CAPABILITY IMAP4rev1 {mode}\r\n"),
                    "",
                ),
                (
                    "SELECT ",
                    "* 2 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n* 2 FETCH (UID 13 FLAGS (\\Deleted))\r\n".into(),
                    "",
                ),
                ("UID SEARCH UID 12\r\n", "* SEARCH 12\r\n".into(), ""),
            ];
            match mode {
                "MOVE UIDPLUS" => steps.push((
                    "UID MOVE 12 \"Archive\"\r\n",
                    "* 1 EXPUNGE\r\n".into(),
                    "[COPYUID 7 12 99] ",
                )),
                "UIDPLUS" => {
                    steps.push((
                        "UID COPY 12 \"Archive\"\r\n",
                        String::new(),
                        "[COPYUID 7 12 99] ",
                    ));
                    steps.push((
                        "UID STORE 12 +FLAGS (\\Deleted)\r\n",
                        "* 1 FETCH (UID 12 FLAGS (\\Deleted))\r\n".into(),
                        "",
                    ));
                    steps.push(("UID EXPUNGE 12\r\n", "* 1 EXPUNGE\r\n".into(), ""));
                }
                _ => {}
            }
            if mode != "IMAP4rev1" {
                steps.push(("UID SEARCH UID 12\r\n", "* SEARCH\r\n".into(), ""));
            }
            for (expected, response, code) in steps {
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                let (tag, cmd) = line.split_once(' ').unwrap();
                assert!(cmd.starts_with(expected), "expected {expected}");
                write!(stream.get_mut(), "{response}{tag} OK {code}done\r\n").unwrap();
            }
            let mut trailing = String::new();
            let _ = stream.read_line(&mut trailing);
            assert!(trailing.is_empty());
        });
        let mut account = Account::preset("me@example.org");
        account.incoming = endpoint;
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        for (folder, generation) in [("INBOX", 9), ("Archive", 7)] {
            store
                .0
                .execute(
                    "INSERT INTO folders VALUES(?1,?2,?3)",
                    rusqlite::params![account.id, folder, generation],
                )
                .unwrap();
        }
        for uid in [12, 13] {
            store.0.execute("INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
                VALUES(?1,'INBOX',9,?2,100,'A','a@example.org','same','',1,0,0)",rusqlite::params![account.id,uid]).unwrap();
        }
        store
            .change(1, crate::organize::Change::Move("Archive".into()))
            .unwrap();
        store.replay(&account, "test").unwrap();
        worker.join().unwrap();
        let records = store.index().unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records.iter().find(|r| r.key == 2).unwrap().folder, "INBOX");
        if mode == "IMAP4rev1" {
            assert_eq!(store.issues().unwrap()[0].2, "copy_only");
        } else {
            let moved = records.iter().find(|r| r.key == 1).unwrap();
            assert_eq!(moved.folder, "Archive");
            assert!(!moved.pending);
            let location = store.locate(1).unwrap();
            assert_eq!((location.validity, location.uid), (7, 99));
        }
    }
}

#[test]
fn replay_flags_reuses_selection_skips_capability_and_search_and_respects_prior_move() {
    use crate::organize::Change;
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("work@example.org");
    account.id = "work".into();
    store
        .0
        .execute_batch(
            "INSERT INTO folders VALUES('work','INBOX',9),('work','Archive',7);
             INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
             VALUES('work','INBOX',9,12,100,'A','a@example.org','one','',1,0,0),
                   ('work','INBOX',9,13,101,'B','b@example.org','two','',1,0,0);",
        )
        .unwrap();
    store.change(1, Change::Star(true)).unwrap();
    store.change(1, Change::Read(true)).unwrap();
    store.change(2, Change::Move("Archive".into())).unwrap();
    store.change(2, Change::Star(true)).unwrap();

    let (endpoint, server, acceptor) = fixture("localhost", false);
    account.incoming = endpoint;
    let peer = thread::spawn(move || {
        let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
        stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
        imap_reply(&mut stream, "CAPABILITY", "* CAPABILITY IMAP4rev1\r\n");
        imap_reply(&mut stream, "LOGIN ", "");
        imap_reply(
            &mut stream,
            "SELECT \"INBOX\"",
            "* 2 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n* OK [PERMANENTFLAGS (\\Seen \\Flagged)] flags\r\n",
        );
        imap_reply(
            &mut stream,
            "UID STORE 12 +FLAGS (\\Flagged)",
            "* 1 FETCH (UID 12 FLAGS (\\Flagged))\r\n",
        );
        imap_reply(
            &mut stream,
            "UID STORE 12 +FLAGS (\\Seen)",
            "* 1 FETCH (UID 12 FLAGS (\\Flagged \\Seen))\r\n",
        );
        let mut trailing = String::new();
        let _ = stream.read_line(&mut trailing);
        assert!(trailing.is_empty(), "unexpected command: {trailing}");
    });

    let summary = store.replay_flags(&account, "test").unwrap();
    peer.join().unwrap();
    assert_eq!(summary.touched, [1, 1]);
    assert!(!summary.reload);
    let records = store.index().unwrap();
    let first = records.iter().find(|r| r.key == 1).unwrap();
    let second = records.iter().find(|r| r.key == 2).unwrap();
    assert!(!first.pending && first.starred && !first.unread);
    assert!(second.pending);
    let remaining: i64 = store
        .0
        .query_row("SELECT count(*) FROM actions WHERE message=2", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(remaining, 2);
}

#[test]
fn replay_flags_reselects_after_an_incomplete_folder_response() {
    use crate::organize::Change;

    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("work@example.org");
    account.id = "work".into();
    store.0.execute_batch(
        "INSERT INTO folders VALUES('work','INBOX',9),('work','Archive',7);
         INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
         VALUES('work','INBOX',9,12,100,'A','a@example.org','one','',1,0,0),
               ('work','Archive',7,12,101,'B','b@example.org','two','',1,0,0);",
    ).unwrap();
    store.change(1, Change::Star(true)).unwrap();
    store.change(2, Change::Star(true)).unwrap();
    store.change(1, Change::Read(true)).unwrap();

    let (endpoint, login) = folder_peer();
    account.incoming = endpoint;
    let peer = thread::spawn(move || {
        let mut stream = login();
        let inbox = "* 1 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n";
        imap_reply(&mut stream, "SELECT \"INBOX\"", inbox);
        imap_reply(
            &mut stream,
            "UID STORE 12 +FLAGS (\\Flagged)",
            "* 1 FETCH (UID 12 FLAGS (\\Flagged))\r\n",
        );
        imap_reply(&mut stream, "SELECT \"Archive\"", "* 1 EXISTS\r\n");
        imap_reply(&mut stream, "SELECT \"INBOX\"", inbox);
        imap_reply(
            &mut stream,
            "UID STORE 12 +FLAGS (\\Seen)",
            "* 1 FETCH (UID 12 FLAGS (\\Seen \\Flagged))\r\n",
        );
    });
    let result = store.replay_flags(&account, "test");
    peer.join().unwrap();
    let summary = result.unwrap();
    assert_eq!(summary.touched, [1, 1]);
    assert!(summary.reload);
    assert_eq!(store.issues().unwrap()[0].1, "two");
}

#[test]
fn replay_flags_marks_missing_uid_conflict_without_uid_search() {
    use crate::organize::Change;
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("work@example.org");
    account.id = "work".into();
    store
        .0
        .execute_batch(
            "INSERT INTO folders VALUES('work','INBOX',9);
             INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
             VALUES('work','INBOX',9,12,100,'A','a@example.org','one','',1,0,0);",
        )
        .unwrap();
    store.change(1, Change::Read(true)).unwrap();

    let (endpoint, server, acceptor) = fixture("localhost", false);
    account.incoming = endpoint;
    let peer = thread::spawn(move || {
        let mut stream = BufReader::new(acceptor.accept(accept(server)).unwrap());
        stream.get_mut().write_all(b"* OK hello\r\n").unwrap();
        imap_reply(&mut stream, "CAPABILITY", "* CAPABILITY IMAP4rev1\r\n");
        imap_reply(&mut stream, "LOGIN ", "");
        imap_reply(
            &mut stream,
            "SELECT \"INBOX\"",
            "* 1 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n* OK [PERMANENTFLAGS (\\Seen \\Flagged)] flags\r\n",
        );
        imap_reply(&mut stream, "UID STORE 12 +FLAGS (\\Seen)", "");
    });

    let summary = store.replay_flags(&account, "test").unwrap();
    peer.join().unwrap();
    assert!(summary.touched.is_empty());
    assert!(summary.reload);
    assert_eq!(store.issues().unwrap()[0].2, "conflict");
}
