use crate::{
    mail::attachment::Attachment,
    outbox::{Error, Result, Store},
    storage::enough_space,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub const ARCHIVE: &str = "Posta-diagnostics.zip";
pub const LOGS: [&str; 3] = [
    "diagnostics.jsonl",
    "diagnostics.1.jsonl",
    "diagnostics.2.jsonl",
];
const MAX_BYTES: u64 = 128 * 1024;
static FILES: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Phase {
    ImapTest,
    PopTest,
    SmtpTest,
    ImapSync,
    PopSync,
    FetchBody,
    SmtpConnect,
    MailFrom,
    RcptTo,
    Data,
    FinalReply,
    SaveSent,
}

// Both the writer and the exporter use this closed schema. Never accept server text.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    phase: Phase,
    error: Error,
    account: u32,
    status: Option<u16>,
}

pub fn record(root: &Path, account_id: &str, phase: Phase, error: Error, status: Option<u16>) {
    let mut hash = DefaultHasher::new();
    account_id.hash(&mut hash);
    let event = Event {
        phase,
        error,
        account: hash.finish() as u32,
        status: status.filter(|n| (100..=599).contains(n)),
    };
    // A full or read-only cache must never change the delivery result.
    let _ = append(root, &event);
}

fn append(root: &Path, event: &Event) -> io::Result<()> {
    let mut line = serde_json::to_vec(event)?;
    line.push(b'\n');
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let cache = root.join("cache");
    fs::create_dir_all(&cache)?;
    let paths = LOGS.map(|name| cache.join(name));
    if paths[0].try_exists()? && fs::metadata(&paths[0])?.len() + line.len() as u64 > MAX_BYTES {
        for pair in paths.windows(2).rev() {
            if pair[0].try_exists()? {
                fs::rename(&pair[0], &pair[1])?;
            }
        }
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&paths[0])?
        .write_all(&line)
}

pub fn log_bytes(root: &Path) -> Result<i64> {
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let mut bytes = 0;
    for name in LOGS {
        match fs::symlink_metadata(root.join("cache").join(name)) {
            Ok(meta) if meta.is_file() => bytes += meta.len() as i64,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            _ => return Err(Error::Storage),
        }
    }
    Ok(bytes)
}

pub fn clear_logs(root: &Path) -> Result<()> {
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    for name in LOGS {
        match fs::remove_file(root.join("cache").join(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(Error::Storage),
        }
    }
    Ok(())
}

fn events(root: &Path) -> io::Result<Vec<u8>> {
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let mut output = Vec::new();
    for name in LOGS.iter().rev() {
        let path = root.join("cache").join(name);
        if !path.try_exists()? {
            continue;
        }
        let mut bytes = Vec::new();
        File::open(path)?.take(MAX_BYTES).read_to_end(&mut bytes)?;
        for line in bytes.split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
            if let Ok(event) = serde_json::from_slice::<Event>(line)
                && event.status.is_none_or(|n| (100..=599).contains(&n))
            {
                serde_json::to_writer(&mut output, &event)?;
                output.push(b'\n');
            }
        }
    }
    Ok(output)
}

pub fn export(db: &Store, directory: &Path) -> Result<PathBuf> {
    let root = db.root();
    let accounts: i64 =
        db.0.query_row("SELECT count(*) FROM profiles", [], |r| r.get(0))?;
    let summary = format!(
        "Posta {}\r\naccounts={accounts}\r\npending={}\r\nconflicts={}\r\nstorage_ok={}\r\n",
        env!("CARGO_PKG_VERSION"),
        db.pending_letters()?,
        db.issues()?.len(),
        enough_space(root)
    );
    let log = events(root).map_err(|_| Error::Storage)?;
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, data) in [
        ("summary.txt", summary.as_bytes()),
        ("events.jsonl", log.as_slice()),
    ] {
        zip.start_file(name, options).map_err(|_| Error::Storage)?;
        zip.write_all(data).map_err(|_| Error::Storage)?;
    }
    let bytes = zip.finish().map_err(|_| Error::Storage)?.into_inner();
    Attachment::new(ARCHIVE, bytes)
        .save(directory, &Default::default())
        .map_err(|_| Error::Storage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_filters_damaged_and_unexpected_fields_and_keeps_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let db = Store::open(root).unwrap();
        let address = "sensitive@example.org";
        let mut account = crate::account::Account::preset(address);
        account.id = address.into();
        account.signature = "private body".into();
        account.paused = true;
        account.save(&db, "", false).unwrap();
        record(root, &account.id, Phase::RcptTo, Error::Rejected, Some(550));
        let path = root.join("cache").join(LOGS[0]);
        let logged = fs::read_to_string(&path).unwrap();
        assert!(!logged.contains(address));
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(
            br#"secret password
{"phase":"ImapSync","error":"Auth","account":1,"status":null,"subject":"private subject"}
{"phase":"ImapSync","error":"Auth","account":2,"status":12345}
{"phase":"ImapSync","error":"private attachment","account":3,"status":null}
"#,
        )
        .unwrap();
        drop(file);
        let first = root.join(ARCHIVE);
        fs::write(&first, b"existing").unwrap();
        let saved = export(&db, root).unwrap();
        assert_eq!(fs::read(first).unwrap(), b"existing");
        assert_eq!(saved.file_name().unwrap(), "Posta-diagnostics (1).zip");
        let mut zip = zip::ZipArchive::new(File::open(saved).unwrap()).unwrap();
        assert_eq!(zip.len(), 2);
        let summary = io::read_to_string(zip.by_name("summary.txt").unwrap()).unwrap();
        assert!(summary.contains("accounts=1"));
        assert!(!summary.contains(address) && !summary.contains("private"));
        let records = io::read_to_string(zip.by_name("events.jsonl").unwrap()).unwrap();
        assert_eq!(records, logged);
        assert!(records.contains("550"));
    }

    #[test]
    fn concurrent_writers_rotate_in_order_with_bounded_retention() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let cache = root.join("cache");
        fs::create_dir(&cache).unwrap();
        for (index, name) in LOGS.iter().enumerate() {
            let line = format!(
                "{{\"phase\":\"Data\",\"error\":\"Rejected\",\"account\":{index},\"status\":451}}\n"
            );
            let mut bytes = line.into_bytes();
            bytes.resize(MAX_BYTES as usize, b'\n');
            fs::write(cache.join(name), bytes).unwrap();
        }
        std::thread::scope(|scope| {
            for id in ["first", "second"] {
                scope.spawn(move || {
                    for _ in 0..16 {
                        record(root, id, Phase::ImapSync, Error::Tls, None);
                    }
                });
            }
        });
        let bytes = events(root).unwrap();
        let entries: Vec<Event> = bytes
            .split(|&b| b == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| serde_json::from_slice(line).unwrap())
            .collect();
        assert_eq!(entries.len(), 34);
        assert_eq!((entries[0].account, entries[1].account), (1, 0));
        assert_eq!(
            entries[2..]
                .iter()
                .filter(|e| e.account == entries[2].account)
                .count(),
            16
        );
        assert_eq!(fs::read_dir(&cache).unwrap().count(), LOGS.len());
        for name in LOGS {
            assert!(fs::metadata(cache.join(name)).unwrap().len() <= MAX_BYTES);
        }
    }
}
