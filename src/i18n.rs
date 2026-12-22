use crate::settings::Language;
use cpui::i18n::Translations;
use std::sync::{
    Once,
    atomic::{AtomicUsize, Ordering},
};

/// Every language with its Fluent file, the source language first. The position of a
/// language is the index of its cached labels.
const RESOURCES: &[(Language, &str)] = &[
    (Language::Chinese, include_str!("../locales/zh-CN.ftl")),
    (Language::English, include_str!("../locales/en.ftl")),
];

/// The number of installed languages.
pub const LANGUAGE_COUNT: usize = RESOURCES.len();

fn resources() -> Translations {
    RESOURCES
        .iter()
        .fold(Translations::new(), |all, &(language, file)| {
            all.add(language.tag(), file)
        })
}

fn index(language: Language) -> usize {
    RESOURCES
        .iter()
        .position(|&(installed, _)| installed == language)
        .unwrap_or(0)
}

static INSTALL: Once = Once::new();
/// The index in `RESOURCES` of the language shown.
static CURRENT: AtomicUsize = AtomicUsize::new(0);

fn install() {
    INSTALL.call_once(|| {
        resources().install();
        cpui::i18n::set_language(RESOURCES[0].0.tag());
    });
}

pub fn init(language: Language) {
    install();
    cpui::i18n::set_language(language.tag());
    CURRENT.store(index(language), Ordering::Relaxed);
}

pub fn change(ui: &mut cpui::Ui<'_>, language: Language) {
    ui.set_language(language.tag());
    CURRENT.store(index(language), Ordering::Relaxed);
}

pub fn english() -> bool {
    if !INSTALL.is_completed() {
        install();
    }
    RESOURCES[CURRENT.load(Ordering::Relaxed)].0 == Language::English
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
        static VALUES: [std::sync::OnceLock<String>; crate::i18n::LANGUAGE_COUNT] =
            [const { std::sync::OnceLock::new() }; crate::i18n::LANGUAGE_COUNT];
        crate::i18n::cached($id, &VALUES)
    }};
}

pub(crate) use label;

/// The text of the message `id` without arguments in the language shown, read from `values`
/// once it is cached for that language.
pub(crate) fn cached<'a>(id: &str, values: &'a [std::sync::OnceLock<String>]) -> &'a str {
    if !INSTALL.is_completed() {
        install();
    }
    if let Some(text) = values[CURRENT.load(Ordering::Relaxed)].get() {
        return text;
    }
    loop {
        // Another thread may switch the language while the text is resolved. Cache it only
        // when the language shown is still the one it was resolved in, so that the labels of
        // a language never hold the text of another.
        let index = shown();
        let text = cpui::i18n::Message::new(id).to_string();
        if shown() == index {
            return values[index].get_or_init(|| text);
        }
    }
}

/// The index in `RESOURCES` of the language CPUI shows.
fn shown() -> usize {
    let shown = cpui::i18n::language();
    RESOURCES
        .iter()
        .position(|&(language, _)| shown.as_deref() == Some(language.tag()))
        .unwrap_or(0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notice {
    Error(crate::outbox::Error),
    LocalMail,
    ReopenMailto,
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

// A text shown only through `Notice` is named `notice-<state>` after its variant. A label
// shared with the rest of the interface, such as `saved`, keeps that label's name.
impl Notice {
    pub fn text(self) -> &'static str {
        match self {
            Self::Error(error) => error.message(),
            Self::LocalMail => label!("local-mail"),
            Self::ReopenMailto => label!("mailto-reopen"),
            Self::Synced => label!("synced"),
            Self::Paused => label!("paused"),
            Self::UpdateCredentials => label!("notice-update-credentials"),
            Self::Syncing => label!("notice-syncing"),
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
            Self::NoSender => label!("notice-no-sender"),
            Self::MissingMail => label!("missing-mail"),
            Self::ReminderFailed => label!("notice-reminder-failed"),
            Self::NoUnread => label!("notice-no-unread"),
            Self::AttachmentRead => label!("notice-attachment-unreadable"),
            Self::ExportedDraft => label!("notice-exported-draft"),
            Self::DraftSaveFailed => label!("notice-draft-save-failed"),
            Self::StartupReadFailed => label!("startup-read-failed"),
            Self::StartupWriteFailed => label!("startup-write-failed"),
            Self::StartupConflict => label!("startup-conflict"),
            Self::TrayFailed => label!("tray-failed"),
            Self::CloseEditor => label!("notice-close-editor"),
            Self::PickFailed => label!("pick-failed"),
            Self::Interrupted => label!("notice-interrupted"),
            Self::Completed => label!("completed"),
            Self::ParseFailed => label!("notice-parse-failed"),
            Self::AttachmentsChanged => label!("notice-attachments-changed"),
            Self::LocalFailed => label!("notice-local-failed"),
            Self::Offline => label!("notice-offline"),
            Self::InvalidDates => label!("notice-invalid-dates"),
            Self::UniqueName => label!("notice-unique-name"),
            Self::TagName => label!("notice-tag-name-invalid"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_is_referenced_by_the_interface() {
        let mut source = String::new();
        read_sources(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut source,
        );
        for &(_, file) in RESOURCES {
            for id in ids(file) {
                assert!(
                    source.contains(&format!("\"{id}\"")),
                    "{id} is not referenced"
                );
            }
        }
    }

    fn read_sources(folder: &std::path::Path, source: &mut String) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.file_name().is_none_or(|name| name != "tests") {
                    read_sources(&path, source);
                }
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                if path.file_name().is_some_and(|name| name == "tests.rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                let lines: Vec<_> = text.lines().collect();
                let mut index = 0;
                while index < lines.len() {
                    let line = lines[index];
                    let next = lines.get(index + 1).map_or("", |line| line.trim_start());
                    if line.trim() == "#[cfg(test)]" && next.contains("mod tests") {
                        index += 1;
                        if next.ends_with(';') {
                            index += 1;
                            continue;
                        }
                        let mut depth = 0i32;
                        let mut opened = false;
                        while index < lines.len() {
                            for ch in lines[index].chars() {
                                match ch {
                                    '{' => {
                                        depth += 1;
                                        opened = true;
                                    }
                                    '}' => depth -= 1,
                                    _ => {}
                                }
                            }
                            index += 1;
                            if opened && depth <= 0 {
                                break;
                            }
                        }
                        continue;
                    }
                    source.push_str(line);
                    source.push('\n');
                    index += 1;
                }
            }
        }
    }

    /// The ids of the messages a Fluent file defines.
    fn ids(file: &str) -> impl Iterator<Item = &str> {
        file.lines().filter_map(|line| {
            let (id, _) = line.split_once(" = ")?;
            let is_id = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            (!id.is_empty() && id.chars().all(is_id)).then_some(id)
        })
    }

    #[test]
    #[ignore = "AC-29 changes process-wide CPUI language. Run in an isolated test process."]
    fn ac29_static_labels_are_cached_per_language() {
        // Twice, so that the second round reads the slots the first round filled.
        let mut rounds = Vec::new();
        for language in [
            Language::English,
            Language::Chinese,
            Language::English,
            Language::Chinese,
        ] {
            init(language);
            let shown =
                [label!("settings"), label!("yesterday"), label!("continue")].map(str::to_owned);
            let expected = ["settings", "yesterday", "continue"]
                .map(|id| cpui::i18n::Message::new(id).to_string());
            assert_eq!(shown, expected, "{language:?}");
            rounds.push(shown);
        }
        assert_ne!(rounds[0], rounds[1]);
        init(Language::Chinese);
    }

    #[test]
    #[ignore = "AC-29 changes process-wide CPUI language. Run in an isolated test process."]
    fn ac29_english_names_a_single_item_in_the_singular() {
        init(Language::English);
        for (id, one, two) in [
            (
                "delete-folder-count",
                "Home: this folder holds 1 message. Deleting it syncs to the server and removes the favorite.",
                "Home: this folder holds 2 messages. Deleting it syncs to the server and removes the favorite.",
            ),
            (
                "clear-folder-count",
                "Home · 1 message · Only the messages listed now are deleted. Mail that arrives later is kept.",
                "Home · 2 messages · Only the messages listed now are deleted. Mail that arrives later is kept.",
            ),
            (
                "unlink-tag-count",
                "Remove the tag link from 1 message and keep the message.",
                "Remove tag links from 2 messages and keep the messages.",
            ),
        ] {
            let single = message(id).arg("account", "Home").arg("count", 1);
            let plural = message(id).arg("account", "Home").arg("count", 2);
            assert_eq!(single.to_string(), one, "{id}");
            assert_eq!(plural.to_string(), two, "{id}");
        }
        init(Language::Chinese);
    }

    #[test]
    #[ignore = "AC-29 changes process-wide CPUI language. Run in an isolated test process."]
    fn ac29_queue_status_separates_code_timing_and_attempt() {
        fn status(language: Language, code: u16, seconds: i64) -> String {
            init(language);
            let timing = if seconds > 0 {
                message("retry-delay").arg("seconds", seconds).to_string()
            } else {
                label!("waiting").into()
            };
            message("retry-count")
                .arg("code", code)
                .arg("timing", timing)
                .arg("attempt", 1)
                .to_string()
        }
        assert_eq!(
            status(Language::English, 421, 3),
            "421 · Temporarily rejected · In 3s · Retry 1/3"
        );
        assert_eq!(status(Language::English, 0, 0), "Waiting · Retry 1/3");
        assert_eq!(
            status(Language::Chinese, 421, 3),
            "421 · 临时拒绝 · 3 秒后第 1/3 次重试"
        );
        assert_eq!(status(Language::Chinese, 0, 0), "等待第 1/3 次重试");
        init(Language::Chinese);
    }

    #[test]
    #[ignore = "AC-29 changes process-wide CPUI language. Run in an isolated test process."]
    fn ac29_exported_file_names_follow_the_language() {
        for (language, draft, sent) in [
            (Language::Chinese, "草稿-a1.eml", "已发送-a1.eml"),
            (Language::English, "Draft-a1.eml", "Sent-a1.eml"),
        ] {
            init(language);
            assert_eq!(
                message("export-draft-file").arg("key", "a1").to_string(),
                draft
            );
            assert_eq!(
                message("export-sent-file").arg("key", "a1").to_string(),
                sent
            );
        }
        init(Language::Chinese);
    }
}
