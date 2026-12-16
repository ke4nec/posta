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
