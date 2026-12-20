use crate::{mail::attachment::Attachment, platform};
use cpui::{FileDialog, FileDialogOutcome, Ui};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
};

#[derive(Default)]
pub struct Transfers {
    choosing: Vec<Attachment>,
    result: Option<Receiver<Result<(), crate::i18n::Notice>>>,
    cancel: Arc<AtomicBool>,
    preview_cleanup: Option<thread::JoinHandle<()>>,
}

impl Transfers {
    pub fn start_preview_cleanup(&mut self, root: PathBuf) {
        self.preview_cleanup = Some(thread::spawn(move || crate::cache::clear_preview(&root)));
    }

    pub fn choose(&mut self, ui: &mut Ui<'_>, files: Vec<Attachment>) {
        if self.result.is_some() {
            return;
        }
        self.choosing = files;
        ui.show_file_dialog(
            "save",
            FileDialog::open_folder().title(crate::i18n::label!("folder")),
        );
    }

    pub fn open(&mut self, file: Attachment) {
        if !file.can_open() || self.result.is_some() {
            return;
        }
        if let Some(dir) = platform::data_root() {
            self.start(vec![file], dir.join("cache").join("preview"), true);
        }
    }

    fn start(&mut self, files: Vec<Attachment>, directory: PathBuf, open: bool) {
        let (tx, rx) = mpsc::channel();
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        self.result = Some(rx);
        // Transfers run one at a time. Only the first preview needs to wait for startup cleanup.
        let cleanup = if open {
            self.preview_cleanup.take()
        } else {
            None
        };
        thread::spawn(move || {
            let result = (|| {
                if let Some(cleanup) = cleanup {
                    let _ = cleanup.join();
                }
                if open {
                    std::fs::create_dir_all(&directory)
                        .map_err(|_| crate::i18n::Notice::SaveFailed)?;
                }
                for file in files {
                    let dest = file.save(&directory, &cancel).map_err(|e| {
                        if e.kind() == std::io::ErrorKind::Interrupted {
                            crate::i18n::Notice::Canceled
                        } else {
                            crate::i18n::Notice::SaveFailed
                        }
                    })?;
                    if open && file.can_open() {
                        platform::open_document(dest)
                            .map_err(|_| crate::i18n::Notice::FailedOpen)?;
                    }
                }
                Ok(())
            })();
            let _ = tx.send(result);
        });
    }

    pub fn busy(&self) -> bool {
        self.result.is_some()
    }

    pub fn update(&mut self, ui: &mut Ui<'_>) -> Option<crate::i18n::Notice> {
        if let Some(outcome) = ui.file_dialog_outcome("save") {
            let files = std::mem::take(&mut self.choosing);
            match outcome {
                FileDialogOutcome::Chosen(paths) if !files.is_empty() => {
                    self.start(files, paths[0].clone(), false)
                }
                FileDialogOutcome::Unavailable => return Some(crate::i18n::Notice::SaveFailed),
                _ => {}
            }
        }
        let result = self.result.as_ref()?.try_recv();
        match result {
            Ok(outcome) => {
                self.result = None;
                Some(outcome.err().unwrap_or(crate::i18n::Notice::Saved))
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.result = None;
                Some(crate::i18n::Notice::SaveFailed)
            }
            Err(mpsc::TryRecvError::Empty) => {
                ui.request_repaint_after(Duration::from_millis(40));
                None
            }
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[test]
fn only_preview_writes_wait_for_startup_cleanup() {
    use std::fs;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let preview = root.join("cache/preview");
    fs::create_dir_all(&preview).unwrap();
    let old = preview.join("report.bin");
    fs::write(&old, b"old").unwrap();
    let (resume, paused) = mpsc::channel();
    let timeout = Duration::from_secs(3);
    let mut transfers = Transfers {
        preview_cleanup: Some(thread::spawn(move || {
            paused.recv_timeout(timeout).unwrap();
            crate::cache::clear_preview(&root);
        })),
        ..Default::default()
    };

    // Exercise the write step without launching an external viewer.
    let file = Attachment::new("report.bin", b"new".as_slice());
    assert!(!file.can_open());
    transfers.start(vec![file.clone()], dir.path().to_owned(), false);
    let save = transfers.result.take().unwrap();
    assert_eq!(save.recv_timeout(timeout).unwrap(), Ok(()));
    transfers.start(vec![file], preview, true);
    let opening = transfers.result.take().unwrap();
    assert_eq!(
        opening.recv_timeout(Duration::from_millis(100)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
    resume.send(()).unwrap();
    assert_eq!(opening.recv_timeout(timeout).unwrap(), Ok(()));
    assert_eq!(fs::read(old).unwrap(), b"new");
    assert_eq!(fs::read(dir.path().join("report.bin")).unwrap(), b"new");
}

/// Keep the original file name so a refreshed MIME index cannot silently
/// redirect a retry to another part.
#[derive(Clone)]
struct SelectedFile {
    account: String,
    file_count: usize,
    original_name: bool,
    name: String,
}

impl SelectedFile {
    fn save(
        &self,
        bytes: &[u8],
        index: usize,
        directory: &std::path::Path,
        cancel: &AtomicBool,
    ) -> Result<PathBuf, crate::i18n::Notice> {
        use mail_parser::MimeHeaders;
        let mail = mail_parser::MessageParser::default()
            .parse(bytes)
            .ok_or(crate::i18n::Notice::ParseFailed)?;
        // Older full indexes included inline images. Preserve their original ordinals
        // even when adjacent files have identical names.
        let part = if !self.original_name && self.file_count == mail.attachment_count() {
            mail.attachments().nth(index)
        } else {
            let parts: Vec<_> = crate::catalog::indexed_attachments(&mail).collect();
            if parts.len() != self.file_count {
                return Err(crate::i18n::Notice::AttachmentsChanged);
            }
            parts.get(index).copied()
        };
        let part = part
            .filter(|part| {
                let raw = part.attachment_name().unwrap_or_default();
                raw == self.name || (!self.original_name && raw.is_empty() && self.name == "附件")
            })
            .ok_or(crate::i18n::Notice::AttachmentsChanged)?;
        let file = Attachment::from_part(part);
        file.save(directory, cancel).map_err(|error| {
            if error.kind() == std::io::ErrorKind::Interrupted {
                crate::i18n::Notice::Canceled
            } else {
                crate::i18n::Notice::SaveFailed
            }
        })
    }
}

type FileId = (i64, usize);

enum Feedback {
    Notice(crate::i18n::Notice),
    Saved(String),
    Failed(String, crate::i18n::Notice),
}

impl std::fmt::Display for Feedback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Notice(notice) => write!(f, "{notice}"),
            Self::Saved(name) => write!(
                f,
                "{}",
                crate::i18n::message("file-saved").arg("name", name)
            ),
            Self::Failed(name, error) => {
                write!(f, "{} · {error}", crate::zh::attachment_name(name))
            }
        }
    }
}

#[derive(Default)]
struct BatchResult {
    saved: Vec<FileId>,
    feedback: Vec<Feedback>,
    refreshed: bool,
}

#[derive(Default)]
pub struct ContactTransfers {
    contact: String,
    accounts: Vec<String>,
    selected: std::collections::BTreeMap<FileId, SelectedFile>,
    directory: Option<PathBuf>,
    pending: Option<Receiver<BatchResult>>,
    cancel: Arc<AtomicBool>,
    feedback: Vec<Feedback>,
}

impl Drop for ContactTransfers {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl ContactTransfers {
    pub fn prepare(&mut self, contact: &str, accounts: &[String]) {
        if self.contact != contact || self.accounts != accounts {
            *self = Self::default();
            self.contact = contact.to_owned();
            self.accounts = accounts.to_vec();
        }
    }

    pub fn selected(&self, key: i64, index: usize) -> bool {
        self.selected.contains_key(&(key, index))
    }

    pub fn toggle(&mut self, record: &crate::sync::Record, index: usize) {
        if self.pending.is_some() {
            return;
        }
        self.directory = None;
        self.feedback.clear();
        let id = (record.key, index);
        if self.selected.remove(&id).is_none() {
            self.selected.insert(
                id,
                SelectedFile {
                    account: record.account.clone(),
                    file_count: record.files.len(),
                    original_name: record.files[index].original_name,
                    name: record.files[index].name.clone(),
                },
            );
        }
    }

    pub fn feedback(&self, ui: &mut Ui<'_>) {
        for line in &self.feedback {
            ui.text(line).text_sm();
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn update(&mut self, ui: &mut Ui<'_>) -> Option<(bool, crate::i18n::Notice)> {
        let outcome = self.pending.as_ref()?.try_recv();
        let mut refreshed = false;
        let message = match outcome {
            Ok(result) => {
                for id in result.saved {
                    self.selected.remove(&id);
                }
                self.feedback = result.feedback;
                refreshed = result.refreshed;
                if self.selected.is_empty() {
                    crate::i18n::Notice::Saved
                } else if self.cancel.load(Ordering::Relaxed) {
                    crate::i18n::Notice::Canceled
                } else {
                    crate::i18n::Notice::PartialSave
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.feedback = vec![Feedback::Notice(crate::i18n::Notice::SaveFailed)];
                crate::i18n::Notice::SaveFailed
            }
            Err(mpsc::TryRecvError::Empty) => {
                ui.request_repaint_after(Duration::from_millis(40));
                return None;
            }
        };
        self.pending = None;
        Some((refreshed, message))
    }

    pub fn controls(
        &mut self,
        ui: &mut Ui<'_>,
        root: &std::path::Path,
        accounts: &[crate::account::Account],
        secret: impl Fn(&str) -> Option<zeroize::Zeroizing<String>>,
    ) {
        if self.busy() {
            if ui
                .button(crate::i18n::label!("cancel-contact-save"))
                .w_fill()
                .clicked()
            {
                self.cancel();
            }
            return;
        }
        let count = self.selected.len();
        let retry = count > 0
            && self.directory.is_some()
            && ui
                .button(
                    crate::i18n::message("retry-online")
                        .arg("count", count)
                        .to_string(),
                )
                .w_fill()
                .clicked();
        if ui
            .button(
                crate::i18n::message("save-selected-files")
                    .arg("count", count)
                    .to_string(),
            )
            .w_fill()
            .primary()
            .disabled(count == 0)
            .clicked()
        {
            ui.show_file_dialog(
                "contact-save",
                FileDialog::open_folder().title(crate::i18n::label!("folder")),
            );
        }
        let directory = if retry {
            self.directory.clone()
        } else {
            match ui.file_dialog_outcome("contact-save") {
                Some(FileDialogOutcome::Chosen(paths)) if count > 0 => paths.first().cloned(),
                Some(FileDialogOutcome::Unavailable) => {
                    self.feedback = vec![Feedback::Notice(crate::i18n::Notice::SaveFailed)];
                    ui.request_repaint();
                    None
                }
                _ => None,
            }
        };
        if let Some(directory) = directory {
            self.start(root, directory, accounts, retry, secret);
            ui.request_repaint();
        }
    }

    fn start(
        &mut self,
        root: &std::path::Path,
        directory: PathBuf,
        accounts: &[crate::account::Account],
        retry: bool,
        secret: impl Fn(&str) -> Option<zeroize::Zeroizing<String>>,
    ) {
        let root = root.to_owned();
        let mut sources = std::collections::HashMap::new();
        if retry {
            for profile in accounts {
                if self.selected.values().any(|f| f.account == profile.id) {
                    sources.insert(profile.id.clone(), (profile.clone(), secret(&profile.id)));
                }
            }
        }
        self.directory = Some(directory.clone());
        self.feedback.clear();
        let selected = self.selected.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        thread::spawn(move || {
            let mut result = BatchResult::default();
            let db = crate::outbox::Store::open(&root);
            for (id, selection) in selected {
                if cancel.load(Ordering::Relaxed) {
                    result
                        .feedback
                        .push(Feedback::Notice(crate::i18n::Notice::Canceled));
                    break;
                }
                let raw = match &db {
                    Err(_) => Err(crate::i18n::Notice::LocalFailed),
                    Ok(db) => match db.cached_files(id.0, &selection.account) {
                        Ok(Some(raw)) => Ok(raw),
                        Err(error) => Err(crate::i18n::Notice::Error(error)),
                        Ok(None) => match sources.get(&selection.account) {
                            Some((account, secret)) => {
                                let body = db.fetch_body(
                                    id.0,
                                    account,
                                    secret.as_ref().map(|s| s.as_str()),
                                );
                                result.refreshed |= body.is_ok();
                                body.map_err(crate::i18n::Notice::Error)
                            }
                            None => Err(crate::i18n::Notice::Offline),
                        },
                    },
                };
                let outcome =
                    raw.and_then(|bytes| selection.save(&bytes, id.1, &directory, &cancel));
                match outcome {
                    Ok(path) => {
                        result.saved.push(id);
                        if let Some(name) = path.file_name() {
                            result
                                .feedback
                                .push(Feedback::Saved(name.to_string_lossy().into_owned()));
                        }
                    }
                    Err(reason) => {
                        let name = if selection.name.is_empty() {
                            String::new()
                        } else {
                            crate::mail::attachment::safe_name(&selection.name)
                        };
                        result.feedback.push(Feedback::Failed(name, reason));
                    }
                }
            }
            let _ = tx.send(result);
        });
    }
}

#[cfg(test)]
mod ac29 {
    use super::*;

    const PARTS: &str = concat!(
        "From: sender@example.org\r\nMIME-Version: 1.0\r\n",
        "Content-Type: multipart/mixed; boundary=parts\r\n\r\n",
        "--parts\r\nContent-Type: text/plain\r\n\r\nHi\r\n",
        "--parts\r\nContent-Type: image/png\r\nContent-ID: <logo>\r\n",
        "Content-Disposition: inline\r\n\r\nlogo\r\n",
        "--parts\r\nContent-Type: application/octet-stream\r\n",
        "Content-Disposition: attachment\r\n\r\nfirst\r\n",
        "--parts\r\nContent-Type: application/octet-stream\r\n",
        "Content-Disposition: attachment; filename=\"附件\"\r\n\r\nsecond\r\n",
        "--parts--\r\n"
    );

    #[test]
    #[ignore = "AC-29 changes process-wide CPUI language."]
    fn imap_header_selections_keep_identity_after_mime_indexing() {
        use crate::{
            account::{Account, loopback},
            catalog::Criteria,
            outbox::Store,
            settings::Language,
        };
        crate::i18n::init(Language::Chinese);
        let dir = tempfile::tempdir().unwrap();
        let message = PARTS.replace("filename=\"附件\"", "filename*=UTF-8''%E9%99%84%E4%BB%B6")
            .replace("--parts--\r\n", concat!(
                "--parts\r\nContent-Type: application/pdf; name=fallback.pdf\r\n",
                "Content-Disposition: attachment; filename*0*=UTF-8''%E6%B5%8B; filename*1*=%E8%AF%95.pdf\r\n\r\nthird\r\n",
                "--parts\r\nContent-Type: application/pdf; name=\"=?UTF-8?B?5Y+R56WoLnBkZg==?=\"\r\n\r\nfourth\r\n",
                "--parts--\r\n"
            ));
        let (endpoint, server) = loopback::ac29_attachment_mailbox(message.clone());
        let mut account = Account::preset("me@example.org");
        account.incoming = endpoint;
        let mut store = Store::open(dir.path()).unwrap();
        store.sync(&account, "test", |_| true).unwrap();
        let check_files = |row: &crate::sync::Record| {
            let names: Vec<_> = row.files.iter().map(|file| file.name.as_str()).collect();
            assert_eq!(names, ["", "附件", "测试.pdf", "发票.pdf"]);
            for name in &names[1..] {
                let criteria = Criteria {
                    filename: (*name).into(),
                    ..Default::default()
                };
                assert!(criteria.matching(row, &Default::default(), &Default::default()));
            }
            assert!(row.files.iter().all(|file| file.original_name));
        };
        let row = store.index().unwrap().remove(0);
        check_files(&row);
        let mut transfer = ContactTransfers::default();
        for index in 0..row.files.len() {
            transfer.toggle(&row, index);
        }
        crate::i18n::init(Language::English);
        let raw = store.fetch_body(row.key, &account, Some("test")).unwrap();
        server.join().unwrap();
        assert_eq!(raw, message.as_bytes());
        let cancel = AtomicBool::new(false);
        for (index, expected) in ["first", "second", "third", "fourth"]
            .into_iter()
            .enumerate()
        {
            let choice = &transfer.selected[&(row.key, index)];
            let path = choice.save(&raw, index, dir.path(), &cancel).unwrap();
            assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
        }
        let updated = store.index().unwrap().remove(0);
        check_files(&updated);
        assert_eq!(updated.key, row.key);
        crate::i18n::init(Language::Chinese);
    }

    #[test]
    fn unnamed_documents_and_attached_messages_survive_inline_filtering() {
        let raw = concat!(
            "Content-Type: multipart/mixed; boundary=parts\r\n\r\n",
            "--parts\r\nContent-Type: text/plain\r\n\r\nbody\r\n",
            "--parts\r\nContent-Type: image/png\r\nContent-ID: <logo>\r\n\r\nlogo\r\n",
            "--parts\r\nContent-Type: application/pdf\r\n\r\npdf bytes\r\n",
            "--parts\r\nContent-Type: message/rfc822\r\n\r\nSubject: nested\r\n\r\nmail\r\n",
            "--parts--\r\n"
        );
        let mail = mail_parser::MessageParser::default()
            .parse(raw.as_bytes())
            .unwrap();
        let parts: Vec<_> = crate::catalog::indexed_attachments(&mail).collect();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].contents(), b"pdf bytes");
        assert!(parts[1].contents().starts_with(b"Subject: nested"));

        let dir = tempfile::tempdir().unwrap();
        let selection = SelectedFile {
            account: "test".into(),
            original_name: true,
            file_count: parts.len(),
            name: String::new(),
        };
        let path = selection
            .save(raw.as_bytes(), 1, dir.path(), &AtomicBool::new(false))
            .unwrap();
        assert_eq!(path, dir.path().join("attachment.eml"));
        let reopened = crate::mail::open(&path).unwrap();
        assert_eq!(reopened.subject, "nested");
        assert_eq!(reopened.raw.as_ref(), parts[1].contents());
    }

    #[test]
    fn legacy_index_keeps_the_first_of_two_identically_named_files() {
        let raw = PARTS
            .replace(
                "attachment\r\n\r\nfirst",
                "attachment; filename=invoice.pdf\r\n\r\nfirst",
            )
            .replace("filename=\"附件\"", "filename=invoice.pdf");
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let mut file = SelectedFile {
            account: "test".into(),
            original_name: false,
            file_count: 3,
            name: "invoice.pdf".into(),
        };
        let save =
            |file: &SelectedFile, index| file.save(raw.as_bytes(), index, dir.path(), &cancel);
        for (index, expected) in [(1, "first"), (2, "second")] {
            assert_eq!(
                std::fs::read_to_string(save(&file, index).unwrap()).unwrap(),
                expected
            );
        }
        file.file_count = 2;
        assert_eq!(
            std::fs::read_to_string(save(&file, 0).unwrap()).unwrap(),
            "first"
        );
        file.file_count = 1;
        assert_eq!(save(&file, 0), Err(crate::i18n::Notice::AttachmentsChanged));
    }

    #[test]
    fn saves_distinct_unnamed_and_named_parts_and_can_retry_legacy_selections() {
        let raw = PARTS.as_bytes();
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(true);
        let mut selected = SelectedFile {
            account: "test".into(),
            file_count: 2,
            name: String::new(),
            original_name: true,
        };
        assert!(selected.save(raw, 0, dir.path(), &cancel).is_err());
        cancel.store(false, Ordering::Relaxed);
        let save = |s: &SelectedFile, index| s.save(raw, index, dir.path(), &cancel);
        assert_eq!(
            std::fs::read(save(&selected, 0).unwrap()).unwrap(),
            b"first"
        );
        assert!(save(&selected, 1).is_err());
        selected.name = "附件".into();
        assert!(save(&selected, 0).is_err());
        assert_eq!(
            std::fs::read(save(&selected, 1).unwrap()).unwrap(),
            b"second"
        );
        selected.original_name = false;
        assert_eq!(
            std::fs::read(save(&selected, 0).unwrap()).unwrap(),
            b"first"
        );
    }
}
