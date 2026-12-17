use crate::{mail::attachment::Attachment, platform, zh};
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
    result: Option<Receiver<Result<(), &'static str>>>,
    cancel: Arc<AtomicBool>,
}

impl Transfers {
    pub fn choose(&mut self, ui: &mut Ui<'_>, files: Vec<Attachment>) {
        if self.result.is_some() {
            return;
        }
        self.choosing = files;
        ui.show_file_dialog("save", FileDialog::open_folder().title(zh::FOLDER));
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
        thread::spawn(move || {
            let result = (|| {
                if open {
                    std::fs::create_dir_all(&directory).map_err(|_| zh::SAVE_FAILED)?;
                }
                for file in files {
                    let dest = file.save(&directory, &cancel).map_err(|e| {
                        if e.kind() == std::io::ErrorKind::Interrupted {
                            zh::CANCELED
                        } else {
                            zh::SAVE_FAILED
                        }
                    })?;
                    if open && file.can_open() {
                        platform::open_document(dest)?;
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

    pub fn update(&mut self, ui: &mut Ui<'_>) -> Option<&'static str> {
        if let Some(outcome) = ui.file_dialog_outcome("save") {
            let files = std::mem::take(&mut self.choosing);
            match outcome {
                FileDialogOutcome::Chosen(paths) if !files.is_empty() => {
                    self.start(files, paths[0].clone(), false)
                }
                FileDialogOutcome::Unavailable => return Some(zh::SAVE_FAILED),
                _ => {}
            }
        }
        let result = self.result.as_ref()?.try_recv();
        match result {
            Ok(outcome) => {
                self.result = None;
                Some(outcome.err().unwrap_or(zh::SAVED))
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.result = None;
                Some(zh::SAVE_FAILED)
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

/// Keep the original file name so a refreshed MIME index cannot silently
/// redirect a retry to another part.
#[derive(Clone)]
struct SelectedFile {
    account: String,
    name: String,
}

impl SelectedFile {
    fn save(
        &self,
        bytes: &[u8],
        index: usize,
        directory: &std::path::Path,
        cancel: &AtomicBool,
    ) -> Result<PathBuf, &'static str> {
        use mail_parser::MimeHeaders;
        let mail = mail_parser::MessageParser::default()
            .parse(bytes)
            .ok_or("邮件解析失败")?;
        let part = mail
            .attachments()
            .nth(index)
            .filter(|p| p.attachment_name().unwrap_or(zh::ATTACHMENT) == self.name)
            .ok_or("附件列表已变化，请重新选择")?;
        let file = Attachment::new(&self.name, part.contents().to_owned());
        file.save(directory, cancel).map_err(|error| {
            if error.kind() == std::io::ErrorKind::Interrupted {
                zh::CANCELED
            } else {
                zh::SAVE_FAILED
            }
        })
    }
}

type FileId = (i64, usize);

#[derive(Default)]
struct BatchResult {
    saved: Vec<FileId>,
    feedback: Vec<String>,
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
    feedback: Vec<String>,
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

    pub fn update(&mut self, ui: &mut Ui<'_>) -> Option<(bool, &'static str)> {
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
                    zh::SAVED
                } else if self.cancel.load(Ordering::Relaxed) {
                    zh::CANCELED
                } else {
                    zh::PARTIAL_SAVE
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.feedback = vec![zh::SAVE_FAILED.into()];
                zh::SAVE_FAILED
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
            if ui.button(zh::CANCEL_CONTACT_SAVE).w_fill().clicked() {
                self.cancel();
            }
            return;
        }
        let count = self.selected.len();
        let retry = count > 0
            && self.directory.is_some()
            && ui.button(format!("联网重试 ({count})")).w_fill().clicked();
        if ui
            .button(format!("另存选中附件 ({count})"))
            .w_fill()
            .primary()
            .disabled(count == 0)
            .clicked()
        {
            ui.show_file_dialog("contact-save", FileDialog::open_folder().title(zh::FOLDER));
        }
        let directory = if retry {
            self.directory.clone()
        } else {
            match ui.file_dialog_outcome("contact-save") {
                Some(FileDialogOutcome::Chosen(paths)) if count > 0 => paths.first().cloned(),
                Some(FileDialogOutcome::Unavailable) => {
                    self.feedback = vec![zh::SAVE_FAILED.into()];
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
                    result.feedback.push(zh::CANCELED.into());
                    break;
                }
                let raw = match &db {
                    Err(_) => Err("无法读取本地邮件"),
                    Ok(db) => match sources.get(&selection.account) {
                        Some((account, secret)) => {
                            let body = db.fetch_body(
                                id.0,
                                account,
                                &root,
                                secret.as_ref().map(|s| s.as_str()),
                            );
                            result.refreshed |= body.is_ok();
                            body.map_err(|e| e.message())
                        }
                        None => {
                            db.0.query_row(
                                "SELECT body FROM messages WHERE key=?1 AND account=?2",
                                rusqlite::params![id.0, selection.account],
                                |row| row.get::<_, Option<Vec<u8>>>(0),
                            )
                            .map_err(|_| "无法读取本地邮件")
                            .and_then(|data| data.ok_or("未下载，请联网后重试"))
                        }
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
                                .push(format!("{} · 已保存", name.to_string_lossy()));
                        }
                    }
                    Err(reason) => {
                        let name = crate::mail::attachment::safe_name(&selection.name);
                        result.feedback.push(format!("{name} · {reason}"));
                    }
                }
            }
            let _ = tx.send(result);
        });
    }
}
