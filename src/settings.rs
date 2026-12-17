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
    pub zoom: i32,
    pub prefer_plain: bool,
    pub block_remote: bool,
    pub auto_read: u8,
    pub to_tray: bool,
    pub notify: bool,
    pub due_notify: bool,
    pub reminder_intro: bool,
    #[serde(skip)]
    pub autostart: bool,
    #[serde(skip)]
    pub startup_issue: Option<&'static str>,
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
            zoom: 0,
            prefer_plain: false,
            block_remote: true,
            auto_read: 2,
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
    pub fn load() -> io::Result<Self> {
        let Some(root) = platform::data_root() else {
            return Err(io::ErrorKind::NotFound.into());
        };
        let mut settings = Self::load_from(&root)?;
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
                Some(crate::zh::STARTUP_CONFLICT)
            }
            Err(_) => Some(crate::zh::STARTUP_READ_FAILED),
        };
    }

    pub(crate) fn load_from(root: &Path) -> io::Result<Self> {
        match std::fs::read(root.join("config").join("window.json")) {
            Ok(bytes) => {
                let mut s: Self = serde_json::from_slice(&bytes)?;
                s.zoom = s.zoom.clamp(-2, 6);
                if !matches!(s.auto_read, 0 | 2 | 255) {
                    s.auto_read = Self::default().auto_read;
                }
                s.nav = s.nav.clamp(180.0, 290.0);
                s.list = s.list.map(|w| w.clamp(290.0, 510.0));
                s.size.0 = s.size.0.clamp(480.0, 16384.0);
                s.size.1 = s.size.1.clamp(600.0, 16384.0);
                Ok(s)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, root: &Path) -> io::Result<()> {
        let directory = root.join("config");
        std::fs::create_dir_all(&directory)?;
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        serde_json::to_writer(&mut file, self)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(directory.join("window.json"))?;
        Ok(())
    }

    pub fn window(&self, options: Options) -> Options {
        let options = options
            .size(self.size.0, self.size.1)
            .appearance(self.mode.appearance())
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
    // leading edge. At minimum width only 27 logical pixels remain for dragging.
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
        for x in [-980., 1650., 1848.] {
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
        let narrow = Rect::new(1660., 100., 480., 600.);
        assert_eq!(
            visible_bounds(narrow, false, [primary].into_iter()),
            Rect::new(720., 216., 480., 600.)
        );
        let across = Rect::new(1608., 100., 480., 600.);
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
        assert_eq!(settings.startup_issue, Some(crate::zh::STARTUP_CONFLICT));
        settings.save(dir.path()).unwrap();
        let reopened = Settings::load_from(dir.path()).unwrap();
        assert!(reopened.startup_issue.is_none() && reopened.compact);
    }

    #[test]
    fn settings_roundtrip_without_message_content() {
        let dir = tempfile::tempdir().unwrap();
        let defaults = Settings::load_from(dir.path()).unwrap();
        assert!(defaults.block_remote && defaults.notify && defaults.due_notify);
        assert_eq!(defaults.auto_read, 2);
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
            auto_read: 255,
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
        assert_eq!(previous.auto_read, 2);
    }
}
