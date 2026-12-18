use super::preferences::data_size;
use crate::{
    cache::{Selection, Sizes},
    outbox::{Error, Result, Store},
};
use cpui::Ui;
use std::{
    path::Path,
    sync::mpsc::{self, Receiver},
    time::Duration,
};

#[derive(Default)]
pub(super) struct CacheDialog {
    loading: Option<Receiver<Result<Sizes>>>,
    sizes: Option<Result<Sizes>>,
    pub selected: Selection,
}

impl CacheDialog {
    pub fn start(&mut self, root: &Path, account: String) {
        let root = root.to_owned();
        let (tx, rx) = mpsc::channel();
        self.loading = Some(rx);
        self.sizes = None;
        self.selected = Selection::default();
        std::thread::spawn(move || {
            let result = Store::open(&root).and_then(|db| db.cache_sizes(&account));
            let _ = tx.send(result);
        });
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, dialog: &'static str, account: &str) -> bool {
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(result) => {
                    if let Ok(sizes) = &result {
                        self.selected.body = sizes.body > 0;
                        self.selected.attachments = sizes.attachments > 0;
                    }
                    self.sizes = Some(result);
                    self.loading = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.sizes = Some(Err(Error::Storage));
                    self.loading = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.request_repaint_after(Duration::from_millis(40))
                }
            }
        }
        let mut confirmed = false;
        ui.dialog(dialog)
            .title(crate::i18n::label!("clean-title"))
            .children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    ui.text(account).w_fill().font_semibold();
                    match &self.sizes {
                        None => {
                            ui.text(crate::i18n::label!("counting-cache")).muted();
                        }
                        Some(Err(error)) => {
                            ui.alert(error.message()).danger();
                        }
                        Some(Ok(sizes)) => {
                            for (label, size, selected) in [
                                (
                                    crate::i18n::label!("cache-body"),
                                    sizes.body,
                                    &mut self.selected.body,
                                ),
                                (
                                    crate::i18n::label!("cache-files"),
                                    sizes.attachments,
                                    &mut self.selected.attachments,
                                ),
                                (
                                    crate::i18n::label!("cache-logs"),
                                    sizes.logs,
                                    &mut self.selected.logs,
                                ),
                            ] {
                                ui.row().w_fill().items_center().gap(8).children(|ui| {
                                    ui.checkbox(selected, label).disabled(size == 0);
                                    ui.spacer();
                                    ui.text(data_size(size)).muted().text_sm();
                                });
                            }
                            ui.alert(crate::i18n::label!("clean-protected"));
                        }
                    }
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.spacer();
                        if ui.button(crate::i18n::label!("cancel")).clicked() {
                            ui.close_dialog(dialog);
                        }
                        let can_clean =
                            self.selected.body || self.selected.attachments || self.selected.logs;
                        if ui
                            .button(crate::i18n::label!("clean-confirm"))
                            .danger()
                            .disabled(!can_clean)
                            .clicked()
                        {
                            confirmed = true;
                            ui.close_dialog(dialog);
                        }
                    });
                });
            });
        confirmed
    }
}
