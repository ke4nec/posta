use crate::{components::MailLayout, platform};
use cpui::{Appearance, Options, Ui};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Write},
    path::Path,
};

#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq)]
pub enum Mode {
    #[default]
    System,
    Light,
    Dark,
}

impl Mode {
    pub fn appearance(self) -> Appearance {
        match self {
            Self::System => Appearance::System,
            Self::Light => Appearance::Light,
            Self::Dark => Appearance::Dark,
        }
    }
}

#[derive(Serialize, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    #[default]
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "en")]
    English,
}

impl<'de> Deserialize<'de> for Language {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(match value.as_str() {
            Some("en") => Self::English,
            _ => Self::Chinese,
        })
    }
}

impl Language {
    pub fn from_system_tag(tag: &str) -> Self {
        let mut parts = tag.trim().split(['-', '_']).filter(|part| !part.is_empty());
        let Some(primary) = parts.next() else {
            return Self::English;
        };
        if !primary.eq_ignore_ascii_case("zh") {
            return Self::English;
        }
        let mut simplified_region = false;
        for part in parts {
            if part.eq_ignore_ascii_case("hans") {
                return Self::Chinese;
            }
            if part.eq_ignore_ascii_case("hant") {
                return Self::English;
            }
            if part.eq_ignore_ascii_case("cn")
                || part.eq_ignore_ascii_case("sg")
                || part.eq_ignore_ascii_case("chs")
            {
                simplified_region = true;
            }
        }
        if simplified_region {
            Self::Chinese
        } else {
            Self::English
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::Chinese => "zh-CN",
            Self::English => "en",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Chinese => "简体中文",
            Self::English => "English",
        }
    }
}

#[derive(Serialize, Debug, Default, Clone, PartialEq, Eq)]
#[serde(tag = "kind", content = "family")]
pub enum FontChoice {
    #[default]
    Recommended,
    System,
    Family(String),
}

impl FontChoice {
    pub fn sanitized(self) -> Self {
        match self {
            Self::Recommended => Self::Recommended,
            Self::System => Self::System,
            Self::Family(name) => {
                crate::fonts::sanitize_family(&name).map_or(Self::Recommended, Self::Family)
            }
        }
    }
}

impl<'de> Deserialize<'de> for FontChoice {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let Some(map) = value.as_object() else {
            return Ok(Self::Recommended);
        };
        Ok(match map.get("kind").and_then(|v| v.as_str()) {
            Some("System") => Self::System,
            Some("Family") => map
                .get("family")
                .and_then(|v| v.as_str())
                .and_then(crate::fonts::sanitize_family)
                .map_or(Self::Recommended, Self::Family),
            _ => Self::Recommended,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Choice {
    Theme(Mode),
    Language(Language),
}

impl Choice {
    pub fn apply(self, settings: &mut Settings) {
        match self {
            Self::Theme(mode) => settings.mode = mode,
            Self::Language(language) => settings.language = language,
        }
    }
}

/// Keep the last successful snapshot separate from session-only and pending edits.
#[derive(Default)]
pub struct SavedSettings {
    last: Settings,
    exit_failed: bool,
}

impl SavedSettings {
    pub fn new(settings: &Settings) -> Self {
        Self {
            last: settings.clone(),
            exit_failed: false,
        }
    }

    pub fn select(&mut self, root: &Path, choice: Choice) -> io::Result<()> {
        let mut next = self.last.clone();
        choice.apply(&mut next);
        self.write(root, next)
    }

    pub fn save_form(&mut self, root: &Path, form: &Settings) -> io::Result<()> {
        let mut next = form.clone();
        next.font = next.font.sanitized();
        next.mode = self.last.mode;
        next.language = self.last.language;
        self.write(root, next)
    }

    pub fn save_on_exit(&mut self, root: &Path, form: &Settings) -> io::Result<()> {
        let result = self.save_form(root, form);
        // Report the first failed close, but allow a second attempt to exit.
        if self.exit_failed {
            return Ok(());
        }
        self.exit_failed = result.is_err();
        result
    }

    fn write(&mut self, root: &Path, next: Settings) -> io::Result<()> {
        next.save(root)?;
        self.last = next;
        self.exit_failed = false;
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub position: Option<(f32, f32)>,
    pub size: (f32, f32),
    pub maximized: bool,
    pub nav: f32,
    pub list: Option<f32>,
    pub collapsed: bool,
    pub compact: bool,
    pub mode: Mode,
    pub language: Language,
    pub font: FontChoice,
    pub zoom: i32,
    pub prefer_plain: bool,
    pub block_remote: bool,
    pub auto_read: u16,
    pub to_tray: bool,
    pub notify: bool,
    pub due_notify: bool,
    pub reminder_intro: bool,
    #[serde(skip)]
    pub autostart: bool,
    #[serde(skip)]
    pub startup_issue: Option<crate::i18n::Notice>,
    pub silent: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            position: None,
            size: (1280.0, 800.0),
            maximized: false,
            nav: 213.5,
            list: None,
            collapsed: false,
            compact: false,
            mode: Mode::System,
            language: Language::Chinese,
            font: FontChoice::Recommended,
            zoom: 0,
            prefer_plain: false,
            block_remote: true,
            auto_read: Self::AUTO_READ_DEFAULT_MS,
            to_tray: false,
            notify: true,
            due_notify: true,
            reminder_intro: false,
            autostart: false,
            startup_issue: None,
            silent: false,
        }
    }
}

impl Settings {
    pub fn load(default_language: Language) -> io::Result<Self> {
        let Some(root) = platform::data_root() else {
            return Err(io::ErrorKind::NotFound.into());
        };
        let mut settings = Self::load_from_with(&root, default_language)?;
        settings.apply_startup(platform::startup::current());
        Ok(settings)
    }

    pub fn apply_startup(&mut self, state: io::Result<platform::startup::Startup>) {
        use platform::startup::Startup;
        self.autostart = matches!(state, Ok(Startup::Window | Startup::Tray));
        self.startup_issue = match state {
            Ok(Startup::Off) => None,
            Ok(mode) => {
                self.silent = mode == Startup::Tray;
                None
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Some(crate::i18n::Notice::StartupConflict)
            }
            Err(_) => Some(crate::i18n::Notice::StartupReadFailed),
        };
    }

    pub const AUTO_READ_IMMEDIATE: u16 = 0;
    pub const AUTO_READ_DEFAULT_MS: u16 = 300;
    pub const AUTO_READ_OFF: u16 = u16::MAX;

    pub(crate) fn auto_read_delay(value: u16) -> Option<std::time::Duration> {
        (value != Self::AUTO_READ_OFF).then(|| std::time::Duration::from_millis(u64::from(value)))
    }

    #[cfg(test)]
    pub(crate) fn load_from(root: &Path) -> io::Result<Self> {
        Self::load_from_with(root, Language::Chinese)
    }

    pub(crate) fn load_from_with(root: &Path, default_language: Language) -> io::Result<Self> {
        match std::fs::read(root.join("config").join("window.json")) {
            Ok(bytes) => {
                let mut s: Self = serde_json::from_slice(&bytes)?;
                s.font = s.font.sanitized();
                s.zoom = s.zoom.clamp(-2, 6);
                // Migrate legacy second/sentinel encodings (2s -> 300ms, 255 -> off).
                s.auto_read = match s.auto_read {
                    Self::AUTO_READ_IMMEDIATE => Self::AUTO_READ_IMMEDIATE,
                    2 | Self::AUTO_READ_DEFAULT_MS => Self::AUTO_READ_DEFAULT_MS,
                    255 | Self::AUTO_READ_OFF => Self::AUTO_READ_OFF,
                    _ => Self::default().auto_read,
                };
                s.nav = s.nav.clamp(180.0, 290.0);
                s.list = s.list.map(|w| w.clamp(290.0, 510.0));
                s.size.0 = s.size.0.clamp(480.0, 16384.0);
                s.size.1 = s.size.1.clamp(600.0, 16384.0);
                Ok(s)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self {
                language: default_language,
                ..Self::default()
            }),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, root: &Path) -> io::Result<()> {
        let directory = root.join("config");
        std::fs::create_dir_all(&directory)?;
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        let sanitized = self.font.clone().sanitized();
        if sanitized == self.font {
            serde_json::to_writer(&mut file, self)?;
        } else {
            let mut clean = self.clone();
            clean.font = sanitized;
            serde_json::to_writer(&mut file, &clean)?;
        }
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(directory.join("window.json"))?;
        Ok(())
    }

    #[cfg(test)]
    pub fn window(&self, options: Options) -> Options {
        self.window_with(options, &crate::fonts::resolve_current(&self.font))
    }

    pub fn window_with(&self, options: Options, fonts: &crate::fonts::ResolvedFonts) -> Options {
        let options = options
            .size(self.size.0, self.size.1)
            .appearance(self.mode.appearance())
            .locale(
                cpui::Locale::for_language(self.language.tag()).unwrap_or_else(cpui::Locale::zh_cn),
            )
            .fonts(fonts.font_set())
            .maximized(self.maximized);
        if let Some((x, y)) = self.position {
            options.position(x, y)
        } else {
            options.centered()
        }
    }

    pub fn track(&mut self, ui: &mut Ui<'_>) {
        self.maximized = ui.window_maximized();
        if !self.maximized
            && let Some((x, y)) = ui.window_position()
        {
            let (w, h) = ui.window_size();
            if w < 480.0 || h < 600.0 {
                return;
            }
            let current = cpui::Rect::new(x, y, w, h);
            let screens = ui.monitors().iter().map(|m| (m.work_area, m.primary));
            let bounds = visible_bounds(current, self.collapsed, screens);
            if bounds != current {
                ui.set_window_position(bounds.x, bounds.y);
                ui.set_window_size(bounds.w, bounds.h);
            }
            self.position = Some((bounds.x, bounds.y));
            self.size = (bounds.w, bounds.h);
        }
    }
}

fn visible_bounds(
    window: cpui::Rect,
    collapsed: bool,
    screens: impl Iterator<Item = (cpui::Rect, bool)>,
) -> cpui::Rect {
    // A collapsed sidebar puts the navigation buttons and search field at the
    // leading edge. Use exactly the same control widths as the rendered bar.
    let bar = MailLayout::new(window.w, collapsed);
    let drag_left = window.x + bar.drag_start();
    let drag_right = window.right() - MailLayout::RIGHT_CONTROLS;
    // A title bar straddling two work areas can have its drag strip split in half.
    let required = 64.0_f32.min((drag_right - drag_left) * 0.5);

    let mut main = None;
    for (area, primary) in screens {
        let left = drag_left.max(area.x);
        let right = drag_right.min(area.right());
        if right - left >= required && window.y >= area.y - 16.0 && window.y < area.bottom() - 36.0
        {
            return window;
        }
        if primary {
            main = Some(area);
        }
    }
    let Some(area) = main else {
        return window;
    };
    let width = window.w.min(area.w);
    let height = window.h.min(area.h);
    cpui::Rect::new(
        area.x + (area.w - width) / 2.0,
        area.y + (area.h - height) / 2.0,
        width,
        height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac29_settings_keep_old_fields_and_retry_only_explicit_choices() {
        for field in ["", r#","language":"unknown""#, r#","language":123"#] {
            let json = format!(r#"{{"mode":"Dark","nav":244,"compact":true{field}}}"#);
            let settings: Settings = serde_json::from_str(&json).unwrap();
            assert_eq!(settings.language, Language::Chinese);
            assert_eq!(
                (settings.mode, settings.nav, settings.compact),
                (Mode::Dark, 244., true)
            );
        }
        let language = Choice::Language(Language::English);
        let theme = Choice::Theme(Mode::Dark);
        for (failed, successful) in [(language, theme), (theme, language)] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let mut saved = SavedSettings::default();
            let mut form = Settings {
                compact: true,
                zoom: 1,
                ..Settings::default()
            };
            failed.apply(&mut form);
            std::fs::write(root.join("config"), b"occupied").unwrap();
            assert!(saved.select(root, failed).is_err());
            std::fs::remove_file(root.join("config")).unwrap();
            successful.apply(&mut form);
            saved.select(root, successful).unwrap();
            let mut expected = Settings::default();
            successful.apply(&mut expected);
            assert_eq!(Settings::load_from(root).unwrap(), expected);
            saved.save_form(root, &form).unwrap();
            expected.compact = true;
            expected.zoom = 1;
            assert_eq!(Settings::load_from(root).unwrap(), expected);
            saved.select(root, failed).unwrap();
            assert_eq!(Settings::load_from(root).unwrap(), form);
        }
    }

    #[test]
    fn window_controls_alone_do_not_keep_a_disconnected_window_offscreen() {
        use cpui::Rect;
        let primary = (Rect::new(0., 0., 1920., 1032.), true);
        let left = (Rect::new(-1920., 0., 1920., 1032.), false);
        let right = (Rect::new(1920., 0., 1920., 1032.), false);
        for (x, secondary, collapsed) in [
            (-1208., left, false),
            (-1120., left, false),
            (1848., right, true),
        ] {
            let window = Rect::new(x, 100., 1280., 800.);
            assert_eq!(
                visible_bounds(window, collapsed, [primary, secondary].into_iter()),
                window
            );
            assert_eq!(
                visible_bounds(window, collapsed, [primary].into_iter()),
                Rect::new(320., 116., 1280., 800.),
            );
        }
        // With the sidebar open its logo and title remain draggable at the left edge.
        for x in [-966., 1650., 1848.] {
            let partial = Rect::new(x, 100., 1280., 800.);
            assert_eq!(
                visible_bounds(partial, false, [primary].into_iter()),
                partial
            );
        }
    }

    #[test]
    fn search_box_alone_does_not_count_as_a_drag_handle() {
        use cpui::Rect;
        let primary = (Rect::new(0., 0., 1920., 1032.), true);
        let right = (Rect::new(1920., 0., 1920., 1032.), false);
        let wide = Rect::new(1650., 100., 1280., 800.);
        assert_eq!(visible_bounds(wide, false, [primary].into_iter()), wide);
        assert_eq!(
            visible_bounds(wide, true, [primary].into_iter()),
            Rect::new(320., 116., 1280., 800.)
        );
        let narrow = Rect::new(1710., 100., 480., 600.);
        assert_eq!(
            visible_bounds(narrow, false, [primary].into_iter()),
            Rect::new(720., 216., 480., 600.)
        );
        let across = Rect::new(1691., 100., 480., 600.);
        for screens in [[primary, right], [right, primary]] {
            assert_eq!(visible_bounds(across, false, screens.into_iter()), across);
        }
    }

    #[test]
    fn disconnecting_the_left_monitor_centers_the_window_on_the_primary_work_area() {
        use cpui::Rect;
        let main = (Rect::new(0., 40., 1920., 1040.), true);
        let left = (Rect::new(-1600., 0., 1600., 900.), false);
        let saved = Rect::new(-1400., 25., 1280., 800.);
        assert_eq!(
            visible_bounds(saved, false, [main, left].into_iter()),
            saved
        );
        assert_eq!(
            visible_bounds(saved, false, [main].into_iter()),
            Rect::new(320., 160., 1280., 800.),
        );
        let small = (Rect::new(40., 0., 1024., 720.), true);
        assert_eq!(visible_bounds(saved, false, [small].into_iter()), small.0);
        assert_eq!(visible_bounds(saved, false, std::iter::empty()), saved);
    }

    #[test]
    fn retained_preferences_cannot_reenable_a_removed_login_entry() {
        use platform::startup::Startup;
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        std::fs::create_dir(&config).unwrap();
        std::fs::write(
            config.join("window.json"),
            br#"{"autostart":true,"silent":true,"compact":true}"#,
        )
        .unwrap();
        let mut settings = Settings::load_from(dir.path()).unwrap();
        settings.apply_startup(Ok(Startup::Off));
        assert!(!settings.autostart && settings.silent && settings.compact);
        settings.apply_startup(Ok(Startup::Window));
        assert!(settings.autostart && !settings.silent);
        settings.apply_startup(Ok(Startup::Tray));
        assert!(settings.autostart && settings.silent);
        settings.apply_startup(Err(io::ErrorKind::AlreadyExists.into()));
        assert!(!settings.autostart);
        assert_eq!(
            settings.startup_issue.map(crate::i18n::Notice::text),
            Some(crate::zh::STARTUP_CONFLICT)
        );
        settings.save(dir.path()).unwrap();
        let reopened = Settings::load_from(dir.path()).unwrap();
        assert!(reopened.startup_issue.is_none() && reopened.compact);
    }

    #[test]
    fn settings_roundtrip_without_message_content() {
        let dir = tempfile::tempdir().unwrap();
        let defaults = Settings::load_from(dir.path()).unwrap();
        assert!(defaults.block_remote && defaults.notify && defaults.due_notify);
        assert_eq!(defaults.auto_read, Settings::AUTO_READ_DEFAULT_MS);
        assert_eq!(defaults.mode, Mode::System);
        assert!(
            !defaults.compact && !defaults.prefer_plain && !defaults.autostart && !defaults.to_tray
        );
        let mut prefs = Settings {
            mode: Mode::Dark,
            compact: true,
            zoom: 4,
            prefer_plain: true,
            block_remote: false,
            auto_read: Settings::AUTO_READ_OFF,
            notify: false,
            due_notify: false,
            to_tray: true,
            position: Some((-1400.0, 25.0)),
            ..Settings::default()
        };
        prefs.save(dir.path()).unwrap();
        prefs.list = Some(380.0);
        prefs.save(dir.path()).unwrap();
        assert_eq!(Settings::load_from(dir.path()).unwrap(), prefs);
        std::fs::write(
            dir.path().join("config/window.json"),
            br#"{"zoom":-2,"compact":true,"nav":400,"list":32,"size":[300,240],"auto_read":7}"#,
        )
        .unwrap();
        let previous = Settings::load_from(dir.path()).unwrap();
        assert!(previous.block_remote && previous.compact && !previous.prefer_plain);
        assert_eq!(previous.zoom, -2);
        assert_eq!(previous.size, (480., 600.));
        assert_eq!((previous.nav, previous.list), (290., Some(290.)));
        assert_eq!(previous.auto_read, Settings::AUTO_READ_DEFAULT_MS);
        for (raw, expected) in [
            (0, Settings::AUTO_READ_IMMEDIATE),
            (2, Settings::AUTO_READ_DEFAULT_MS),
            (255, Settings::AUTO_READ_OFF),
            (300, Settings::AUTO_READ_DEFAULT_MS),
        ] {
            std::fs::write(
                dir.path().join("config/window.json"),
                format!(r#"{{"auto_read":{raw}}}"#),
            )
            .unwrap();
            assert_eq!(Settings::load_from(dir.path()).unwrap().auto_read, expected);
        }
    }

    #[test]
    fn f06_font_choice_tolerates_missing_or_invalid_values_and_isolates_quick_saves() {
        let overlong = "A".repeat(crate::fonts::MAX_FAMILY_CHARS + 1);
        let overlong_json = format!(r#","font":{{"kind":"Family","family":"{overlong}"}}"#);
        let invalid_cases = [
            "",
            r#","font":null"#,
            r#","font":123"#,
            r#","font":"Inter""#,
            r#","font":{"kind":"FutureMode"}"#,
            r#","font":{"kind":"Family"}"#,
            r#","font":{"kind":"Family","family":""}"#,
            r#","font":{"kind":"Family","family":"   "}"#,
            r#","font":{"kind":"Family","family":".Internal"}"#,
            r#","font":{"kind":"Family","family":"@SimSun"}"#,
            r#","font":{"kind":"Family","family":"Bad\nName"}"#,
            overlong_json.as_str(),
        ];
        for extra in invalid_cases {
            let json = format!(r#"{{"mode":"Dark","zoom":2{extra}}}"#);
            let parsed: Settings = serde_json::from_str(&json).unwrap();
            assert_eq!(parsed.font, FontChoice::Recommended, "case: {extra}");
            assert_eq!((parsed.mode, parsed.zoom), (Mode::Dark, 2));
        }

        // Valid roundtrip with trimming on load and save.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut settings = Settings {
            font: FontChoice::Family("  SimSun  ".into()),
            ..Settings::default()
        };
        settings.save(root).unwrap();
        let reloaded = Settings::load_from(root).unwrap();
        assert_eq!(reloaded.font, FontChoice::Family("SimSun".into()));

        // System choice roundtrip.
        settings.font = FontChoice::System;
        settings.save(root).unwrap();
        assert_eq!(Settings::load_from(root).unwrap().font, FontChoice::System);

        // Quick-saving Theme or Language must not prematurely persist pending font form edits.
        let mut saved = SavedSettings::new(&settings);
        let mut form = settings.clone();
        form.font = FontChoice::Family("Consolas".into());
        saved.select(root, Choice::Theme(Mode::Dark)).unwrap();
        let after_quick = Settings::load_from(root).unwrap();
        assert_eq!(after_quick.mode, Mode::Dark);
        assert_eq!(after_quick.font, FontChoice::System);

        // Saving the form commits the pending font choice while keeping last saved Theme/Language.
        saved.save_form(root, &form).unwrap();
        let after_form = Settings::load_from(root).unwrap();
        assert_eq!(after_form.mode, Mode::Dark);
        assert_eq!(after_form.font, FontChoice::Family("Consolas".into()));
    }

    #[test]
    fn first_launch_language_follows_simplified_chinese_system_tag() {
        for tag in [
            "zh-CN",
            "zh-Hans",
            "zh-Hans-CN",
            "zh-Hans-SG",
            "zh-Hans-HK",
            "zh-SG",
            "zh-CHS",
            "zh_cn",
            "  zh-hans-cn  ",
        ] {
            assert_eq!(
                Language::from_system_tag(tag),
                Language::Chinese,
                "tag: {tag}"
            );
        }
        for tag in [
            "zh-TW",
            "zh-HK",
            "zh-MO",
            "zh-Hant",
            "zh-Hant-TW",
            "zh-Hant-HK",
            "zh-Hant-CN",
            "zh-CHT",
            "zh",
            "en-US",
            "en-GB",
            "ja-JP",
            "ko-KR",
            "",
        ] {
            assert_eq!(
                Language::from_system_tag(tag),
                Language::English,
                "tag: {tag}"
            );
        }

        // First launch (no window.json) adopts the detected system language.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let first_en = Settings::load_from_with(root, Language::English).unwrap();
        assert_eq!(first_en.language, Language::English);
        let first_zh = Settings::load_from_with(root, Language::Chinese).unwrap();
        assert_eq!(first_zh.language, Language::Chinese);
        assert_eq!(
            first_en.window(crate::app::base_options()).locale,
            cpui::Locale::for_language("en").unwrap()
        );

        // Changing only the theme on first launch preserves the detected first-launch language.
        let mut saved = SavedSettings::new(&first_en);
        saved.select(root, Choice::Theme(Mode::Dark)).unwrap();
        let reloaded = Settings::load_from_with(root, Language::Chinese).unwrap();
        assert_eq!(reloaded.mode, Mode::Dark);
        assert_eq!(reloaded.language, Language::English);

        // Explicit saved language overrides the system language on subsequent launches.
        saved
            .select(root, Choice::Language(Language::Chinese))
            .unwrap();
        assert_eq!(
            Settings::load_from_with(root, Language::English)
                .unwrap()
                .language,
            Language::Chinese
        );

        // Legacy config missing `language` keeps the Chinese fallback even on English Windows.
        std::fs::write(root.join("config/window.json"), br#"{"mode":"Dark"}"#).unwrap();
        assert_eq!(
            Settings::load_from_with(root, Language::English)
                .unwrap()
                .language,
            Language::Chinese
        );

        // Exercise the live Windows display-language query without panicking.
        let _ = platform::system_language();
    }
}
