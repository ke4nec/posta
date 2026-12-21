use crate::{diagnostics::ARCHIVE, platform::ExportFolder};
use cpui::{FileDialog, IconName, Ui};

const DIALOG: &str = "diagnostic-export";

#[derive(Default)]
pub(super) struct DiagnosticExport {
    folder: ExportFolder,
}

impl DiagnosticExport {
    pub fn row(&mut self, ui: &mut Ui<'_>, busy: bool, privacy: bool) {
        let (title, description, button) = if privacy {
            (
                crate::i18n::label!("local-log"),
                crate::i18n::label!("telemetry-off"),
                crate::i18n::label!("export-package"),
            )
        } else {
            (
                crate::i18n::label!("diagnostics"),
                crate::i18n::label!("log-content"),
                crate::i18n::label!("export-diagnostics"),
            )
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
            .title(crate::i18n::label!("diagnostic-title"))
            .children(|ui| {
                ui.column().w_fill().gap(10).children(|ui| {
                    ui.row().w_fill().gap(10).items_center().children(|ui| {
                        ui.icon(IconName::Shield);
                        ui.column().w_fill().gap(3).children(|ui| {
                            ui.text(ARCHIVE).font_semibold();
                            ui.text(crate::i18n::label!("diagnostic-fields"))
                                .w_fill()
                                .muted()
                                .text_sm();
                        });
                    });
                    ui.alert(crate::i18n::label!("diagnostic-protection"));
                    ui.text(crate::i18n::label!("export-location"))
                        .text_sm()
                        .muted();
                    ui.segmented(&mut self.folder)
                        .aria_label(crate::i18n::label!("export-location"))
                        .w_fill()
                        .children(|s| {
                            s.item(ExportFolder::Desktop, crate::i18n::label!("desktop"));
                            s.item(ExportFolder::Downloads, crate::i18n::label!("downloads"));
                            s.item(ExportFolder::Documents, crate::i18n::label!("documents"));
                        });
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        if ui
                            .button(crate::i18n::label!("custom-folder"))
                            .ghost()
                            .clicked()
                        {
                            ui.close_dialog(DIALOG);
                            ui.show_file_dialog("diagnostic", FileDialog::open_folder());
                        }
                        ui.spacer();
                        if ui.button(crate::i18n::label!("cancel")).clicked() {
                            ui.close_dialog(DIALOG);
                        }
                        if ui
                            .button(crate::i18n::label!("export-diagnostics"))
                            .primary()
                            .clicked()
                        {
                            export = Some(self.folder);
                            ui.close_dialog(DIALOG);
                        }
                    });
                });
            });
        export
    }
}
