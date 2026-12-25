pub fn clipboard_files() -> Vec<std::path::PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::{System::DataExchange::*, UI::Shell::DragQueryFileW};
    const CF_HDROP: u32 = 15;
    // GetClipboardData owns the handle until CloseClipboard. Copy paths before closing it.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Vec::new();
        }
        let files = GetClipboardData(CF_HDROP);
        let mut paths = Vec::new();
        if !files.is_null() {
            let count = DragQueryFileW(files, u32::MAX, std::ptr::null_mut(), 0);
            for i in 0..count {
                let length = DragQueryFileW(files, i, std::ptr::null_mut(), 0);
                let mut path = vec![0; length as usize + 1];
                if DragQueryFileW(files, i, path.as_mut_ptr(), length + 1) == length {
                    paths.push(OsString::from_wide(&path[..length as usize]).into());
                }
            }
        }
        CloseClipboard();
        paths
    }
}

pub mod startup;
pub mod transport;
pub mod uninstall;
pub mod vault;
use crate::{
    components::tray::TrayStatus,
    settings::{Language, Settings},
    zh,
};
use cpui::{AppControl, Bitmap, Waker, Window};
use cpui_desktop::{Acquired, SingleInstance, Tray, TrayEvent};
use cpui_notify::{Notification, Notifications};
use std::ffi::OsString;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use url::Url;

const ID: &str = "Posta.Desktop";

#[cfg(not(feature = "e2e-test"))]
pub(crate) fn app_id() -> &'static str {
    ID
}

#[cfg(feature = "e2e-test")]
pub(crate) fn app_id() -> &'static str {
    static APP_ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    APP_ID.get_or_init(|| {
        std::env::var("POSTA_E2E_APP_ID")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| ID.to_owned())
    })
}

/// Detects the active Windows display language for first-launch defaults:
/// Simplified Chinese maps to Chinese, all other display languages map to English.
pub fn system_language() -> Language {
    use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let mut count = 0u32;
    let mut len = 0u32;
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            std::ptr::null_mut(),
            &mut len,
        )
    };
    if ok == 0 || len == 0 {
        return Language::English;
    }
    let mut buf = vec![0u16; len as usize];
    let ok = unsafe {
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, buf.as_mut_ptr(), &mut len)
    };
    if ok == 0 {
        return Language::English;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let primary = String::from_utf16_lossy(&buf[..end]);
    Language::from_system_tag(&primary)
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct VisualPreferences {
    pub reduce_motion: bool,
    pub contrast: Option<ContrastColors>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct ContrastColors {
    pub background: cpui::Color,
    pub text: cpui::Color,
    pub highlight: cpui::Color,
    pub highlighted_text: cpui::Color,
}

pub fn visual_preferences() -> VisualPreferences {
    use windows_sys::Win32::{
        Graphics::Gdi::{
            COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor,
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{
                SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SystemParametersInfoW,
            },
        },
    };

    let mut animation = 1i32;
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        dwFlags: 0,
        lpszDefaultScheme: std::ptr::null_mut(),
    };
    // Both GET actions write to the caller's buffer. Only HIGHCONTRASTW needs its byte count.
    let reduce_motion = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&raw mut animation).cast(),
            0,
        ) != 0
            && animation == 0
    };
    let high_contrast = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&raw mut contrast).cast(),
            0,
        ) != 0
            && contrast.dwFlags & HCF_HIGHCONTRASTON != 0
    };
    let color = |index| {
        // COLORREF stores red in the low byte.
        let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
        cpui::Color::hex(u32::from_be_bytes([0, r, g, b]))
    };
    VisualPreferences {
        reduce_motion,
        contrast: high_contrast.then(|| ContrastColors {
            background: color(COLOR_WINDOW),
            text: color(COLOR_WINDOWTEXT),
            highlight: color(COLOR_HIGHLIGHT),
            highlighted_text: color(COLOR_HIGHLIGHTTEXT),
        }),
    }
}

/// Decodes the high-resolution logo used for the native window and tray icons.
///
/// CPUI hands Windows one RGBA bitmap and scales it for the tray, while the custom title
/// bars draw `components::logo` as vector art instead.
pub fn logo() -> Bitmap {
    Bitmap::from_png(include_bytes!("../assets/logo.png")).expect("design logo")
}

#[derive(Debug, PartialEq)]
pub struct Mailto {
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub body: String,
}

#[derive(Debug, PartialEq)]
pub enum Activation {
    Open(PathBuf),
    NewMessage,
    Compose(Mailto),
    Inbox,
    Reminder(String),
    Sync,
    Pause(bool),
    Quit,
    Account(String),
}

fn activation(arg: OsString) -> Option<Activation> {
    if let Some(s) = arg.to_str()
        && let Ok(uri) = Url::parse(s)
        && uri.scheme() == "mailto"
    {
        let mut subject = String::new();
        let mut cc = String::new();
        let mut bcc = String::new();
        let mut extra = Vec::new();
        let mut body = String::new();
        let encoded_query = uri.query().unwrap_or_default().replace('+', "%2B");
        for (key, value) in url::form_urlencoded::parse(encoded_query.as_bytes()) {
            let key = key.to_lowercase();
            if matches!(key.as_str(), "to" | "cc" | "bcc") && value.contains(['\r', '\n', '\0']) {
                return None;
            }
            match key.as_str() {
                "to" => extra.push(value.into_owned()),
                "cc" => cc = value.into_owned(),
                "bcc" => bcc = value.into_owned(),
                "subject" => subject = value.replace(['\r', '\n'], " "),
                "body" => body = value.into_owned(),
                _ => {}
            }
        }
        let encoded = format!("to={}", uri.path().replace('+', "%2B").replace('&', "%26"));
        let (_, to) = url::form_urlencoded::parse(encoded.as_bytes()).next()?;
        if to.contains(['\r', '\n', '\0']) {
            return None;
        }
        return Some(Activation::Compose(Mailto {
            to: std::iter::once(to.into_owned())
                .chain(extra)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", "),
            cc,
            bcc,
            subject,
            body,
        }));
    }
    let path = PathBuf::from(arg);
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("eml"))
        .then_some(Activation::Open(path))
}

// Setup.cs can create the mutex only while no desktop process holds a handle.
// Only setup retains ownership. App launches share handles so CPUI can forward
// to the primary, but must detect maintenance before connecting to the pipe.
fn reserve_session(id: &str) -> std::io::Result<Option<OwnedHandle>> {
    use windows_sys::Win32::{
        Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    };

    let name: Vec<u16> = format!("Local\\{id}\0").encode_utf16().collect();
    // SAFETY: the name is terminated, and default security requires no attributes.
    let raw = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: this process owns the returned handle even when opening an existing mutex.
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    // Allow concurrent launches to finish their brief ownership checks.
    // SAFETY: handle keeps the mutex live throughout the wait and release.
    match unsafe { WaitForSingleObject(raw, 500) } {
        WAIT_TIMEOUT => Ok(None),
        WAIT_OBJECT_0 | WAIT_ABANDONED => {
            // SAFETY: either result gives the calling thread ownership.
            if unsafe { ReleaseMutex(raw) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Some(handle))
        }
        _ => Err(std::io::Error::last_os_error()),
    }
}

fn setup_notice_language(root: Option<&Path>, system: Language) -> Language {
    root.and_then(|root| Settings::load_from_with(root, system).ok())
        .map_or(system, |settings| settings.language)
}

fn show_setup_notice() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
    let language = setup_notice_language(data_root().as_deref(), system_language());
    crate::i18n::init(language);
    let title: Vec<_> = zh::APP.encode_utf16().chain([0]).collect();
    let message: Vec<_> = crate::i18n::label!("setup-busy")
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: both terminated strings remain valid for the synchronous call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

pub struct Desktop {
    instance: SingleInstance,
    tray: Option<Tray>,
    /// Whether the tray was asked for once: a desktop without a tray is not asked again.
    tray_tried: bool,
    tray_status: TrayStatus,
    notifications: Option<Notifications>,
    initial: Vec<Activation>,
    _session: OwnedHandle,
}

impl Desktop {
    pub fn acquire() -> Result<Option<Self>, cpui_desktop::Error> {
        let id = app_id();
        let Some(session) =
            reserve_session(id).map_err(|e| cpui_desktop::Error::Unavailable(e.to_string()))?
        else {
            show_setup_notice();
            return Ok(None);
        };
        let instance = match SingleInstance::acquire(id)? {
            Acquired::Held(instance) => instance,
            Acquired::Forwarded => return Ok(None),
        };
        Ok(Some(Self {
            instance,
            _session: session,
            tray: None,
            tray_tried: false,
            tray_status: TrayStatus::default(),
            notifications: None,
            initial: std::env::args_os().skip(1).filter_map(activation).collect(),
        }))
    }

    pub fn start_tray(&mut self) {
        self.tray_tried = true;
        self.tray = Tray::new(app_id(), &logo()).ok();
        self.refresh_tray_text();
    }

    /// Shows the tray icon once the window does; asking Explorer for it is not worth a late start.
    pub fn ensure_tray(&mut self) {
        if !self.tray_tried {
            self.start_tray();
        }
    }

    pub fn refresh_tray_text(&self) {
        if let Some(tray) = &self.tray {
            tray.set_menu(&self.tray_status.menu());
            tray.set_tooltip(&self.tray_status.tooltip());
        }
    }

    pub fn notify(&mut self, waker: Waker) -> Result<(), &'static str> {
        self.toast(waker, "inbox", zh::APP, crate::i18n::label!("notified"))
    }

    pub fn toast(
        &mut self,
        waker: Waker,
        id: &str,
        title: &str,
        body: &str,
    ) -> Result<(), &'static str> {
        if self.notifications.is_none() {
            let notify_id = if app_id() == ID { zh::APP } else { app_id() };
            self.notifications = Some(
                Notifications::new(notify_id, waker)
                    .map_err(|_| crate::i18n::label!("notify-failed"))?,
            );
        }
        self.notifications
            .as_ref()
            .unwrap()
            .send(id, Notification::new(title).body(body).show_in_front(true))
            .map_err(|_| crate::i18n::label!("notify-failed"))
    }

    pub fn remove_toast(&self, key: &str) {
        if let Some(n) = &self.notifications {
            n.remove(key);
        }
    }
    pub fn status(&mut self, next: TrayStatus) {
        let Some(tray) = &self.tray else { return };
        let previous = self.tray_status;
        if next == previous {
            return;
        }
        if next.unread != previous.unread || next.sync != previous.sync {
            tray.set_menu(&next.menu());
        }
        let badge = next.badge();
        if badge != previous.badge() {
            let icon = logo();
            let icon = match badge {
                Some(mark) => mark.draw(&icon),
                None => icon,
            };
            tray.set_icon(&icon);
        }
        tray.set_tooltip(&next.tooltip());
        self.tray_status = next;
    }

    pub fn has_tray(&self) -> bool {
        self.tray.is_some()
    }

    pub fn poll(&mut self, app: &mut AppControl<'_>) -> Vec<Activation> {
        self.instance.wake_with(app.waker());
        let mut events = std::mem::take(&mut self.initial);
        let mut focus = !events.is_empty();
        for launch in self.instance.activations() {
            focus = true;
            events.extend(
                launch
                    .args()
                    .iter()
                    .cloned()
                    .filter_map(activation)
                    .map(|event| match event {
                        Activation::Open(path) => Activation::Open(launch.cwd().join(path)),
                        event => event,
                    }),
            );
        }
        if let Some(tray) = &self.tray {
            tray.wake_with(app.waker());
            for event in tray.events() {
                match event {
                    TrayEvent::Menu(key) if key == "quit" => {
                        events.push(Activation::Quit);
                        focus = true;
                    }
                    TrayEvent::Menu(key) if key == "sync" => events.push(Activation::Sync),
                    TrayEvent::Menu(key) if key == "pause" => events.push(Activation::Pause(true)),
                    TrayEvent::Menu(key) if key == "resume" => {
                        events.push(Activation::Pause(false))
                    }
                    TrayEvent::Menu(key) if key == "compose" => {
                        focus = true;
                        events.push(Activation::NewMessage);
                    }
                    _ => focus = true,
                }
            }
        }
        if let Some(notifications) = &self.notifications {
            for key in notifications.clicked() {
                if key.starts_with("due/") {
                    events.push(Activation::Reminder(key));
                } else {
                    events.push(if key == "inbox" {
                        Activation::Inbox
                    } else {
                        Activation::Account(key)
                    });
                    focus = true;
                }
            }
        }
        if focus {
            app.show_window(Window::MAIN);
            app.focus_window(Window::MAIN);
        }
        events
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ExportFolder {
    #[default]
    Desktop,
    Downloads,
    Documents,
}

impl ExportFolder {
    pub fn path(self) -> Option<PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::{
            System::Com::CoTaskMemFree,
            UI::Shell::{
                FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, SHGetKnownFolderPath,
            },
        };
        let folder = match self {
            Self::Desktop => FOLDERID_Desktop,
            Self::Downloads => FOLDERID_Downloads,
            Self::Documents => FOLDERID_Documents,
        };
        // The shell resolves redirected folders for the current user. It owns the
        // allocation protocol even when the call fails.
        let mut raw = std::ptr::null_mut();
        unsafe {
            let hr = SHGetKnownFolderPath(&folder, 0, std::ptr::null_mut(), &mut raw);
            let result = if hr >= 0 && !raw.is_null() {
                let mut len = 0;
                while *raw.add(len) != 0 {
                    len += 1;
                }
                Some(PathBuf::from(OsString::from_wide(
                    std::slice::from_raw_parts(raw, len),
                )))
            } else {
                None
            };
            CoTaskMemFree(raw.cast());
            result
        }
    }
}

pub fn data_root() -> Option<PathBuf> {
    #[cfg(feature = "e2e-test")]
    if let Some(dir) = std::env::var_os("POSTA_E2E_DATA_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Posta"))
}

pub fn open_document(path: PathBuf) -> Result<(), &'static str> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    open_with_shell(&wide).map_err(|_| crate::i18n::label!("failed-open"))
}

pub fn browse(url: &Url) -> Result<(), &'static str> {
    let wide: Vec<_> = url.as_str().encode_utf16().chain([0]).collect();
    open_with_shell(&wide)
}

pub fn open_default_apps() -> Result<(), &'static str> {
    let wide: Vec<_> = "ms-settings:defaultapps"
        .encode_utf16()
        .chain([0])
        .collect();
    open_with_shell(&wide).map_err(|_| crate::i18n::label!("default-apps-failed"))
}

fn open_with_shell(wide: &[u16]) -> Result<(), &'static str> {
    use std::ptr::null;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    // Callers keep their NUL-terminated UTF-16 buffer alive through ShellExecuteW.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            null(),
            wide.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        Err(crate::i18n::label!("bad-link"))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_notice_follows_the_saved_language_until_settings_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let language = |system| setup_notice_language(Some(root), system);
        assert_eq!(language(Language::English), Language::English);

        let settings = Settings {
            language: Language::English,
            ..Settings::default()
        };
        settings.save(root).unwrap();
        assert_eq!(language(Language::Chinese), Language::English);

        let config = root.join("config/window.json");
        std::fs::write(&config, b"{}").unwrap();
        assert_eq!(language(Language::English), Language::Chinese);
        std::fs::write(&config, b"{").unwrap();
        assert_eq!(language(Language::English), Language::English);
        std::fs::remove_file(config).unwrap();
        assert_eq!(language(Language::Chinese), Language::Chinese);
    }

    #[test]
    fn setup_blocks_launches_while_desktop_handles_allow_forwarding() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::{
            Foundation::WAIT_OBJECT_0,
            System::Threading::{ReleaseMutex, WaitForSingleObject},
        };

        let id = format!("Posta.Test.{}", std::process::id());
        let primary = reserve_session(&id).unwrap().unwrap();
        let secondary = reserve_session(&id).unwrap().unwrap();
        drop(secondary);

        // Simulate setup owning the mutex on a different thread from the launcher.
        let raw = primary.as_raw_handle();
        // SAFETY: primary retains the handle until after the matching release.
        assert_eq!(unsafe { WaitForSingleObject(raw, 0) }, WAIT_OBJECT_0);
        std::thread::scope(|scope| {
            scope.spawn(|| assert!(reserve_session(&id).unwrap().is_none()));
        });
        // SAFETY: the wait above acquired this mutex on the current thread.
        assert_ne!(unsafe { ReleaseMutex(raw) }, 0);
        drop(primary);
        assert!(reserve_session(&id).unwrap().is_some());
    }

    #[test]
    fn mailto_preserves_plus_and_rejects_header_breaks() {
        assert_eq!(
            activation(
                "mailto:a+tag%40example.org?cc=copy%40example.org&bcc=hidden%40example.org&subject=%E8%AF%95&body=line%0A2&attach=file".into()
            ),
            Some(Activation::Compose(Mailto {
                to: "a+tag@example.org".into(),
                cc: "copy@example.org".into(),
                bcc: "hidden@example.org".into(),
                subject: "试".into(),
                body: "line\n2".into()
            }))
        );
        assert!(activation("mailto:a@x.test%0abcc:b@x.test".into()).is_none());
    }

    #[test]
    #[ignore = "writes a process-specific, session-only synthetic Windows credential"]
    fn credential_roundtrip() {
        use windows_sys::Win32::Security::Credentials::*;
        let target: Vec<_> = format!("Posta.M0.{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let mut dummy = *b"synthetic-probe";
        // The target and blob live until CredWriteW returns. Read allocations belong to CredFree.
        unsafe {
            let mut item: CREDENTIALW = std::mem::zeroed();
            item.Type = CRED_TYPE_GENERIC;
            item.TargetName = target.as_ptr().cast_mut();
            item.Persist = CRED_PERSIST_SESSION;
            item.CredentialBlob = dummy.as_mut_ptr();
            item.CredentialBlobSize = dummy.len() as u32;
            assert_ne!(CredWriteW(&item, 0), 0);
            let mut read = std::ptr::null_mut();
            let found = CredReadW(target.as_ptr(), item.Type, 0, &mut read) != 0;
            let matches = found
                && (*read).CredentialBlobSize as usize == dummy.len()
                && std::slice::from_raw_parts((*read).CredentialBlob, dummy.len()) == dummy;
            if found {
                CredFree(read.cast());
            }
            assert_ne!(CredDeleteW(target.as_ptr(), item.Type, 0), 0);
            assert!(matches);
        }
    }
}
