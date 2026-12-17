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
            zh::EXPORT_LOCAL
        } else if self.usage.pending > 0 {
            zh::BEFORE_REMOVE
        } else {
            zh::CONFIRM_REMOVE
        };
        ui.dialog(DIALOG).title(title).children(|ui| {
            ui.column().w_fill().gap(12).children(|ui| {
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
            ui.alert(zh::HANDLE_PENDING).warning();
            if ui.button(zh::GO_OUTBOX).ghost().clicked() {
                action = Some(Action::Outbox);
            }
        } else {
            ui.alert(zh::REMOVAL_EFFECTS).danger();
        }
        ui.text(zh::EML_SCOPE).muted().text_sm().w_fill();
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            if ui
                .button(zh::EXPORT_EML)
                .ghost()
                .disabled(usage.local + usage.drafts + usage.sent == 0)
                .clicked()
            {
                self.exporting = true;
                ui.request_repaint();
            }
            ui.spacer();
            if ui.button(zh::CANCEL).clicked() {
                ui.close_dialog(DIALOG);
            }
            if ui
                .button(zh::REMOVE_ACCOUNT)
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
            (zh::POP_MAIL, self.usage.local, &mut self.selected.pop),
            (
                zh::LOCAL_DRAFTS,
                self.usage.drafts,
                &mut self.selected.drafts,
            ),
            (zh::SENT_COPIES, self.usage.sent, &mut self.selected.sent),
        ] {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                ui.checkbox(enabled, title).disabled(count == 0);
                ui.spacer();
                ui.text(zh::message_count(count)).text_sm().muted();
            });
        }
        ui.text(zh::EXPORT_LOCATION).muted().text_sm();
        ui.segmented(&mut self.folder)
            .w_fill()
            .aria_label(zh::EXPORT_LOCATION)
            .children(|s| {
                s.item(ExportFolder::Documents, zh::DOCUMENTS);
                s.item(ExportFolder::Desktop, zh::DESKTOP);
                s.item(ExportFolder::Downloads, zh::DOWNLOADS);
            });
        ui.alert(zh::EML_SCOPE);
        let count = self.selected.count(&self.usage);
        let mut action = None;
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            if ui
                .button(zh::CUSTOM_FOLDER)
                .ghost()
                .disabled(count == 0)
                .clicked()
            {
                ui.show_file_dialog(PICKER, FileDialog::open_folder());
                action = Some(Action::Pick);
            }
            ui.spacer();
            if ui.button(zh::CANCEL).clicked() {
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
