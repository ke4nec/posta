use crate::{
    account::Account,
    platform::ExportFolder,
    storage::{ExportSelection, Usage},
    zh,
};
use cpui::{FileDialog, Ui};

pub(super) const DIALOG: &str = "local-mail";
pub(super) const PICKER: &str = "export-account";

pub(super) enum Action {
    Outbox,
    Remove,
    Export(ExportFolder),
    Pick,
}

pub(super) struct LocalMail {
    pub account: String,
    pub usage: Usage,
    pub selected: ExportSelection,
    folder: ExportFolder,
    removal: bool,
    exporting: bool,
}

impl LocalMail {
    pub fn new(account: String, usage: Usage, removal: bool) -> Self {
        Self {
            account,
            selected: ExportSelection::available(&usage),
            usage,
            folder: ExportFolder::Documents,
            removal,
            exporting: !removal,
        }
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, account: &Account) -> Option<Action> {
        let mut action = None;
        let title = if self.exporting {
            crate::i18n::label!("export-local")
        } else if self.usage.pending > 0 {
            crate::i18n::label!("before-remove")
        } else {
            crate::i18n::label!("confirm-remove")
        };
        ui.dialog(DIALOG).title(title).children(|ui| {
            ui.column().w_fill().gap(10).children(|ui| {
                ui.text(account.sender_label()).font_semibold().w_fill();
                action = if self.exporting {
                    self.export(ui)
                } else {
                    self.check(ui)
                };
            });
        });
        if action.is_some() {
            ui.close_dialog(DIALOG);
        }
        action
    }

    fn check(&mut self, ui: &mut Ui<'_>) -> Option<Action> {
        let mut action = None;
        let usage = &self.usage;
        ui.text(zh::mail_counts(usage)).w_fill();
        if usage.pending > 0 {
            ui.alert(crate::i18n::label!("handle-pending")).warning();
            if ui
                .button(crate::i18n::label!("go-outbox"))
                .ghost()
                .clicked()
            {
                action = Some(Action::Outbox);
            }
        } else {
            ui.alert(crate::i18n::label!("removal-effects")).danger();
        }
        ui.text(crate::i18n::label!("eml-scope"))
            .muted()
            .text_sm()
            .w_fill();
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            if ui
                .button(crate::i18n::label!("export-eml"))
                .ghost()
                .disabled(usage.local + usage.drafts + usage.sent == 0)
                .clicked()
            {
                self.exporting = true;
                ui.request_repaint();
            }
            ui.spacer();
            if ui.button(crate::i18n::label!("cancel")).clicked() {
                ui.close_dialog(DIALOG);
            }
            if ui
                .button(crate::i18n::label!("remove-account"))
                .danger()
                .disabled(usage.pending > 0)
                .clicked()
            {
                action = Some(Action::Remove);
            }
        });
        action
    }

    fn export(&mut self, ui: &mut Ui<'_>) -> Option<Action> {
        for (title, count, enabled) in [
            (
                crate::i18n::label!("pop-mail"),
                self.usage.local,
                &mut self.selected.pop,
            ),
            (
                crate::i18n::label!("local-drafts"),
                self.usage.drafts,
                &mut self.selected.drafts,
            ),
            (
                crate::i18n::label!("sent-copies"),
                self.usage.sent,
                &mut self.selected.sent,
            ),
        ] {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                ui.checkbox(enabled, title).disabled(count == 0);
                ui.spacer();
                ui.text(zh::message_count(count)).text_sm().muted();
            });
        }
        ui.text(crate::i18n::label!("export-location"))
            .muted()
            .text_sm();
        ui.segmented(&mut self.folder)
            .w_fill()
            .aria_label(crate::i18n::label!("export-location"))
            .children(|s| {
                s.item(ExportFolder::Documents, crate::i18n::label!("documents"));
                s.item(ExportFolder::Desktop, crate::i18n::label!("desktop"));
                s.item(ExportFolder::Downloads, crate::i18n::label!("downloads"));
            });
        ui.alert(crate::i18n::label!("eml-scope"));
        let count = self.selected.count(&self.usage);
        let mut action = None;
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            if ui
                .button(crate::i18n::label!("custom-folder"))
                .ghost()
                .disabled(count == 0)
                .clicked()
            {
                ui.show_file_dialog(PICKER, FileDialog::open_folder());
                action = Some(Action::Pick);
            }
            ui.spacer();
            if ui.button(crate::i18n::label!("cancel")).clicked() {
                if self.removal {
                    self.exporting = false;
                    ui.request_repaint();
                } else {
                    ui.close_dialog(DIALOG);
                }
            }
            if ui
                .button(zh::export_count(count))
                .primary()
                .disabled(count == 0)
                .clicked()
            {
                action = Some(Action::Export(self.folder));
            }
        });
        action
    }
}
