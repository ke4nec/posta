use crate::{diagnostics::ARCHIVE, platform::ExportFolder, zh};
use cpui::{FileDialog, IconName, Ui};

const DIALOG: &str = "diagnostic-export";

#[derive(Default)]
pub(super) struct DiagnosticExport {
    folder: ExportFolder,
}

impl DiagnosticExport {
    pub fn row(&mut self, ui: &mut Ui<'_>, busy: bool, privacy: bool) {
        let (title, description, button) = if privacy {
            (zh::LOCAL_LOG, zh::TELEMETRY_OFF, zh::EXPORT_PACKAGE)
        } else {
            (zh::DIAGNOSTICS, zh::LOG_CONTENT, zh::EXPORT_DIAGNOSTICS)
        };
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.column().w_fill().gap(3).children(|ui| {
                ui.text(title).font_semibold();
                ui.text(description).w_fill().muted().text_sm();
            });
            if ui.button(button).ghost().disabled(busy).clicked() {
                self.folder = ExportFolder::default();
                ui.open_dialog(DIALOG);
            }
        });
    }

    pub fn is_open(&self, ui: &Ui<'_>) -> bool {
        ui.is_dialog_open(DIALOG)
    }

    pub fn show(&mut self, ui: &mut Ui<'_>) -> Option<ExportFolder> {
        let mut export = None;
        ui.dialog(DIALOG)
            .title(zh::DIAGNOSTIC_TITLE)
            .children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    ui.row().w_fill().gap(10).items_center().children(|ui| {
                        ui.icon(IconName::Shield);
                        ui.column().w_fill().gap(3).children(|ui| {
                            ui.text(ARCHIVE).font_semibold();
                            ui.text(zh::DIAGNOSTIC_FIELDS).w_fill().muted().text_sm();
                        });
                    });
                    ui.alert(zh::DIAGNOSTIC_PROTECTION);
                    ui.text(zh::EXPORT_LOCATION).text_sm().muted();
                    ui.segmented(&mut self.folder)
                        .aria_label(zh::EXPORT_LOCATION)
                        .w_fill()
                        .children(|s| {
                            s.item(ExportFolder::Desktop, zh::DESKTOP);
                            s.item(ExportFolder::Downloads, zh::DOWNLOADS);
                            s.item(ExportFolder::Documents, zh::DOCUMENTS);
                        });
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        if ui.button(zh::CUSTOM_FOLDER).ghost().clicked() {
                            ui.close_dialog(DIALOG);
                            ui.show_file_dialog("diagnostic", FileDialog::open_folder());
                        }
                        ui.spacer();
                        if ui.button(zh::CANCEL).clicked() {
                            ui.close_dialog(DIALOG);
                        }
                        if ui.button(zh::EXPORT_DIAGNOSTICS).primary().clicked() {
                            export = Some(self.folder);
                            ui.close_dialog(DIALOG);
                        }
                    });
                });
            });
        export
    }
}
