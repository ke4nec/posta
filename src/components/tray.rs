use super::Palette;
use crate::{platform::ContrastColors, zh};
use cpui::{Bitmap, Color};
use cpui_desktop::{TrayItem, TrayMenu};

#[derive(Clone, Copy, Default, PartialEq)]
pub enum SyncMode {
    #[default]
    NoAccounts,
    Running,
    Paused,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct TrayStatus {
    pub unread: usize,
    pub due: usize,
    pub failed: usize,
    pub sync: SyncMode,
    pub contrast: Option<ContrastColors>,
}

impl TrayStatus {
    pub fn menu(self) -> TrayMenu {
        let (key, label) = match self.sync {
            SyncMode::Paused => ("resume", crate::i18n::label!("tray-resume")),
            _ => ("pause", crate::i18n::label!("tray-pause")),
        };
        TrayMenu::new()
            .item(TrayItem::new("summary", zh::tray_summary(self.unread)).disabled(true))
            .item(TrayItem::new("open", crate::i18n::label!("open")))
            .item(
                TrayItem::new("compose", crate::i18n::label!("compose-new"))
                    .disabled(self.sync == SyncMode::NoAccounts),
            )
            .item(
                TrayItem::new("sync", crate::i18n::label!("tray-sync"))
                    .disabled(self.sync != SyncMode::Running),
            )
            .item(TrayItem::new(key, label).disabled(self.sync == SyncMode::NoAccounts))
            .separator()
            .item(TrayItem::new("quit", crate::i18n::label!("tray-quit")))
    }

    pub fn tooltip(self) -> String {
        zh::tray_tooltip(self.unread, self.due, self.failed)
    }

    pub fn badge(self) -> Option<Badge> {
        let error = self.failed != 0;
        if !error && self.unread == 0 {
            return None;
        }
        let palette = Palette::new(false);
        let (fill, ink) = match self.contrast {
            Some(colors) => (colors.highlight, colors.highlighted_text),
            None => (
                if error {
                    palette.danger
                } else {
                    palette.indicator
                },
                Color::hex(0xffffff),
            ),
        };
        Some(Badge { error, fill, ink })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Badge {
    error: bool,
    fill: Color,
    ink: Color,
}

impl Badge {
    // Draw at the logo's original resolution. CPUI resizes the bitmap for the taskbar DPI.
    pub fn draw(self, logo: &Bitmap) -> Bitmap {
        let (width, height) = logo.size();
        let mut pixels = logo.rgba().to_vec();
        let rgba = |c: Color| [c.r, c.g, c.b, c.a].map(|v| (v * 255.).round() as u8);
        let fill = rgba(self.fill);
        let ink = rgba(self.ink);
        let radius = width.min(height) as f32 * if self.error { 0.28 } else { 0.21 };
        for (index, pixel) in pixels.chunks_exact_mut(4).enumerate() {
            let x = (index as u32 % width) as f32 + 0.5 - (width as f32 - radius);
            let y = (index as u32 / width) as f32 + 0.5 - radius;
            let distance = x * x + y * y;
            if distance > radius * radius {
                continue;
            }
            let punctuation = self.error
                && x.abs() <= radius * 0.13
                && ((-0.56..=0.12).contains(&(y / radius))
                    || (0.30..=0.56).contains(&(y / radius)));
            let border = distance >= (radius * 0.80).powi(2);
            pixel.copy_from_slice(if border || punctuation { &ink } else { &fill });
        }
        Bitmap::from_rgba(width, height, pixels)
            .expect("badge preserves the source bitmap dimensions")
    }
}
