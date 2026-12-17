use super::{
    Palette,
    preferences::{DataAction, data_size, group, section},
    rule,
};
use crate::{
    account::Account,
    outbox::{Error, Result, Store},
    storage::Space,
    zh,
};
use cpui::{IconName, Ui};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver},
    time::Duration,
};

#[derive(Default)]
pub(super) struct SpacePanel {
    pub details: bool,
    pub target: String,
    loading: Option<Receiver<Result<Space>>>,
    data: Option<Result<Space>>,
}

impl SpacePanel {
    pub fn refresh(&mut self) {
        self.data = None;
        self.loading = None;
    }

    pub fn update(&mut self, ui: &mut Ui<'_>, root: &Path) {
        if self.data.is_some() {
            return;
        }
        let rx = self.loading.get_or_insert_with(|| {
            let root = root.to_owned();
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(Store::open(&root).and_then(|mut db| db.space()));
            });
            rx
        });
        match rx.try_recv() {
            Ok(result) => self.data = Some(result),
            Err(mpsc::TryRecvError::Disconnected) => self.data = Some(Err(Error::Storage)),
            Err(mpsc::TryRecvError::Empty) => {
                ui.request_repaint_after(Duration::from_millis(40));
                return;
            }
        }
        self.loading = None;
    }

    pub fn summary(
        &mut self,
        ui: &mut Ui<'_>,
        root: &Path,
        id: &str,
        busy: bool,
    ) -> Option<DataAction> {
        let mut action = None;
        let data = self.data.as_ref().and_then(|v| v.as_ref().ok());
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.column().w_fill().gap(3).children(|ui| {
                ui.text(zh::MAIL_CACHE).font_semibold();
                let size = match &self.data {
                    Some(Ok(space)) => data_size(space.total()),
                    Some(Err(_)) => zh::SPACE_FAILED.to_owned(),
                    None => zh::COUNTING_SPACE.to_owned(),
                };
                ui.text(format!("{} · {size}", root.display()))
                    .text_sm()
                    .muted()
                    .w_fill()
                    .truncate()
                    .tooltip(root.display().to_string());
            });
            if ui.button(zh::VIEW_SPACE).ghost().clicked() {
                self.details = true;
                self.target = id.to_owned();
                ui.request_repaint();
            }
        });
        rule(ui);
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.column().w_fill().gap(3).children(|ui| {
                ui.text(zh::FULL_TEXT_INDEX).font_semibold();
                if let Some(mailbox) = data.and_then(|s| s.accounts.get(id)) {
                    ui.text(data_size(mailbox.index)).text_sm().muted();
                }
            });
            if ui
                .button(zh::REINDEX)
                .ghost()
                .disabled(busy || id.is_empty())
                .clicked()
            {
                action = Some(DataAction::Reindex);
            }
        });
        action
    }

    pub fn breakdown(&mut self, ui: &mut Ui<'_>, accounts: &[Account]) {
        if ui
            .button(zh::BACK_TO_DATA)
            .icon(IconName::ArrowLeft)
            .ghost()
            .clicked()
        {
            self.details = false;
            ui.request_repaint();
        }
        let space = match &self.data {
            None => {
                ui.text(zh::COUNTING_SPACE).muted();
                return;
            }
            Some(Err(error)) => {
                ui.alert(error.message()).danger();
                if ui.button(zh::RETRY_SPACE).clicked() {
                    self.refresh();
                    ui.request_repaint();
                }
                return;
            }
            Some(Ok(space)) => space,
        };
        let total = space.total();
        let palette = Palette::for_theme(ui.theme());
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            section(ui, &format!("{} · {}", zh::USED_SPACE, data_size(total)));
            ui.text(zh::SPACE_ESTIMATE).muted().text_sm();
        });
        group(ui, |ui| {
            for (index, account) in accounts.iter().enumerate() {
                let Some(mailbox) = space.accounts.get(&account.id) else {
                    continue;
                };
                if index > 0 {
                    rule(ui);
                }
                let color = account.color.unwrap_or(index) % palette.accounts.len();
                let size = mailbox.total();
                ui.row().w_fill().items_center().gap(12).children(|ui| {
                    ui.row()
                        .size(8, 8)
                        .rounded_full()
                        .bg(palette.accounts[color]);
                    ui.column().w_fill().gap(4).children(|ui| {
                        ui.text(&account.label)
                            .font_semibold()
                            .truncate()
                            .tooltip(&account.label);
                        ui.text(&account.email)
                            .text_sm()
                            .muted()
                            .truncate()
                            .tooltip(&account.email);
                        ui.progress(size as f64 / total.max(1) as f64).w_fill();
                    });
                    ui.text(data_size(size));
                });
            }
            let shared = space.shared + space.logs;
            if shared > 0 {
                rule(ui);
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    description(ui, zh::SHARED_DATA, zh::SHARED_HELP);
                    ui.text(data_size(shared));
                });
            }
        });
        section(ui, zh::DATA_TYPES);
        let rebuildable = space.rebuildable();
        group(ui, |ui| {
            description(
                ui,
                &format!("{} · {}", zh::REBUILDABLE, data_size(rebuildable)),
                zh::REBUILDABLE_HELP,
            );
            rule(ui);
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                description(
                    ui,
                    &format!("{} · {}", zh::LOCAL_ONLY, data_size(total - rebuildable)),
                    zh::LOCAL_HELP,
                );
                ui.icon(IconName::Shield);
            });
        });
    }

    pub fn actions(
        &mut self,
        ui: &mut Ui<'_>,
        accounts: &[Account],
        busy: bool,
    ) -> Option<DataAction> {
        let space = self.data.as_ref()?.as_ref().ok()?;
        if accounts.is_empty() {
            return None;
        }
        let choices: Vec<_> = accounts
            .iter()
            .map(|a| (a.id.clone(), a.sender_label()))
            .collect();
        ui.select(&mut self.target, &choices)
            .aria_label(zh::STORAGE_ACCOUNT)
            .w_fill()
            .disabled(busy);
        let u = &space.accounts.get(&self.target)?.usage;
        let mut action = None;
        group(ui, |ui| {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                description(
                    ui,
                    &zh::cache_scope(&data_size(u.cache), &data_size(space.logs)),
                    &zh::mail_counts(u),
                );
                if ui
                    .button(zh::CLEAN_CACHE)
                    .disabled(busy || u.cache + space.logs == 0)
                    .clicked()
                {
                    action = Some(DataAction::Clean);
                }
            });
            rule(ui);
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                ui.text(zh::EXPORT_LOCAL_HELP).text_sm().muted().w_fill();
                if ui
                    .button(zh::EXPORT_LOCAL)
                    .ghost()
                    .disabled(busy || u.local + u.drafts + u.sent == 0)
                    .clicked()
                {
                    action = Some(DataAction::Export);
                }
            });
        });
        action
    }
}

fn description(ui: &mut Ui<'_>, title: &str, help: &str) {
    ui.column().w_fill().gap(3).children(|ui| {
        ui.text(title).font_semibold().w_fill();
        ui.text(help).muted().text_sm().w_fill();
    });
}
