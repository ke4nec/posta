use crate::settings::Language;
use cpui::i18n::Translations;
use std::sync::{
    Once,
    atomic::{AtomicBool, Ordering},
};

fn resources() -> Translations {
    Translations::new()
        .add("zh-CN", include_str!("../locales/zh-CN.ftl"))
        .add("en", include_str!("../locales/en.ftl"))
}

static INSTALL: Once = Once::new();
static ENGLISH: AtomicBool = AtomicBool::new(false);

fn install() {
    INSTALL.call_once(|| {
        resources().install();
        cpui::i18n::set_language("zh-CN");
    });
}

pub fn init(language: Language) {
    install();
    cpui::i18n::set_language(language.tag());
    ENGLISH.store(language == Language::English, Ordering::Relaxed);
}

pub fn change(ui: &mut cpui::Ui<'_>, language: Language) {
    ui.set_language(language.tag());
    ENGLISH.store(language == Language::English, Ordering::Relaxed);
}

pub fn english() -> bool {
    if !INSTALL.is_completed() {
        install();
    }
    ENGLISH.load(Ordering::Relaxed)
}

pub fn message<'a>(id: &'a str) -> cpui::i18n::Message<'a> {
    #[cfg(test)]
    install();
    cpui::i18n::Message::new(id)
}

// Static labels are shared by widgets taking borrowed text. Only cache messages
// without arguments, separately for each installed language.
macro_rules! label {
    ($id:literal) => {{
        static VALUES: [std::sync::OnceLock<String>; 2] = [const { std::sync::OnceLock::new() }; 2];
        VALUES[crate::i18n::english() as usize]
            .get_or_init(|| cpui::i18n::Message::new($id).to_string())
            .as_str()
    }};
}

pub(crate) use label;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notice {
    Error(crate::outbox::Error),
    LocalMail,
    Synced,
    Paused,
    UpdateCredentials,
    Syncing,
    NotifyFailed,
    SettingsFailed,
    ReadFailed,
    BadMail,
    Conflict,
    Saving,
    Canceled,
    PartialSave,
    Saved,
    SaveFailed,
    FailedOpen,
    BadLink,
    StarLocked,
    NeedComplete,
    NoSender,
    MissingMail,
    ReminderFailed,
    NoUnread,
    AttachmentRead,
    ExportedDraft,
    DraftSaveFailed,
    StartupReadFailed,
    StartupWriteFailed,
    StartupConflict,
    TrayFailed,
    CloseEditor,
    PickFailed,
    Interrupted,
    Completed,
    ParseFailed,
    AttachmentsChanged,
    LocalFailed,
    Offline,
    InvalidDates,
    UniqueName,
    TagName,
}

impl Notice {
    pub fn text(self) -> &'static str {
        match self {
            Self::Error(error) => error.message(),
            Self::LocalMail => label!("local-mail"),
            Self::Synced => label!("synced"),
            Self::Paused => label!("paused"),
            Self::UpdateCredentials => label!("update-your-authorization-code"),
            Self::Syncing => label!("ui-syncing"),
            Self::NotifyFailed => label!("notify-failed"),
            Self::SettingsFailed => label!("settings-failed"),
            Self::ReadFailed => label!("read-failed"),
            Self::BadMail => label!("bad-mail"),
            Self::Conflict => label!("conflict"),
            Self::Saving => label!("saving"),
            Self::Canceled => label!("canceled"),
            Self::PartialSave => label!("partial-save"),
            Self::Saved => label!("saved"),
            Self::SaveFailed => label!("save-failed"),
            Self::FailedOpen => label!("failed-open"),
            Self::BadLink => label!("bad-link"),
            Self::StarLocked => label!("star-locked"),
            Self::NeedComplete => label!("need-complete"),
            Self::NoSender => label!("original-sender-unavailable-check-account"),
            Self::MissingMail => label!("missing-mail"),
            Self::ReminderFailed => label!("system-notifications-unavailable-check-reminders"),
            Self::NoUnread => label!("no-unread-messages-in-this"),
            Self::AttachmentRead => label!("could-not-read-attachment-choose"),
            Self::ExportedDraft => label!("draft-and-attachments-saved"),
            Self::DraftSaveFailed => label!("save-failed-check-disk-space"),
            Self::StartupReadFailed => label!("startup-read-failed"),
            Self::StartupWriteFailed => label!("startup-write-failed"),
            Self::StartupConflict => label!("startup-conflict"),
            Self::TrayFailed => label!("tray-failed"),
            Self::CloseEditor => label!("close-the-editor-and-wait"),
            Self::PickFailed => label!("pick-failed"),
            Self::Interrupted => label!("operation-interrupted-check-local-data"),
            Self::Completed => label!("completed"),
            Self::ParseFailed => label!("could-not-parse-message"),
            Self::AttachmentsChanged => label!("attachments-changed-select-again"),
            Self::LocalFailed => label!("could-not-read-local-mail"),
            Self::Offline => label!("go-online-to-download-and"),
            Self::InvalidDates => label!("check-date-and-size-ranges"),
            Self::UniqueName => label!("enter-a-unique-folder-name"),
            Self::TagName => label!("check-for-an-empty-name"),
        }
    }
}

impl std::fmt::Display for Notice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.text())
    }
}

#[cfg(test)]
#[test]
fn ac29_fluent_resources_match() {
    let errors = resources().check();
    assert!(errors.is_empty(), "{errors:#?}");
}
