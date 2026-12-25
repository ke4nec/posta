mod cache;
mod diagnostic;
pub mod editor;
pub mod font_picker;
mod highlight;
pub mod library;
pub mod logo;
pub mod mail_actions;
mod mail_table;
pub mod organizer;
pub mod preferences;
mod proxy;
pub mod queue;
pub mod quick;
mod quotes;
pub mod reader;
mod recipients;
pub mod reminders;
mod remote;
mod removal;
pub mod row;
pub mod send_buffer;
mod space;
pub mod transfer;
pub mod tray;
pub mod wizard;

use crate::platform;
use cpui::{Bitmap, Color, IconName, Motion, Theme, Ui};

pub struct Palette {
    pub side: Color,
    pub tint: Color,
    pub accent: Color,
    pub nav: Color,
    pub star: Color,
    pub star_stroke: Color,
    pub tray_dot: Color,
    pub tray_error: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub line: Color,
    pub indicator: Color,
    pub mark: Color,
    pub mark_ink: Color,
    pub current_mark: Color,
    pub current_ink: Color,
    pub accounts: [Color; 3],
}

impl Palette {
    pub fn for_theme(theme: Theme) -> Self {
        // Windows contrast themes give secondary text the same ink as primary text.
        if theme.muted_foreground != theme.foreground {
            return Self::new(theme.is_dark());
        }
        Self {
            side: theme.background,
            tint: theme.background,
            accent: theme.ring,
            nav: theme.secondary,
            star: theme.foreground,
            star_stroke: theme.foreground,
            tray_dot: theme.ring,
            tray_error: theme.ring,
            success: theme.foreground,
            warning: theme.foreground,
            danger: theme.foreground,
            line: theme.border,
            indicator: theme.ring,
            mark: theme.foreground,
            mark_ink: theme.background,
            current_mark: theme.accent,
            current_ink: theme.accent_foreground,
            accounts: [theme.foreground; 3],
        }
    }

    pub fn themes(prefs: platform::VisualPreferences) -> (Theme, Theme) {
        let theme = |dark| {
            let mut theme = Self::theme(dark);
            if prefs.reduce_motion || prefs.contrast.is_some() {
                theme.motion = 0.;
            }
            if let Some(colors) = prefs.contrast {
                return Theme {
                    background: colors.background,
                    surface: colors.background,
                    foreground: colors.text,
                    muted: colors.background.mix(colors.text, 0.30),
                    muted_foreground: colors.text,
                    border: colors.text,
                    border_strong: colors.text,
                    secondary: colors.background.mix(colors.text, 0.26),
                    secondary_foreground: colors.text,
                    accent: colors.highlight,
                    accent_hover: colors.highlight,
                    accent_active: colors.highlight,
                    accent_foreground: colors.highlighted_text,
                    danger: colors.highlight,
                    danger_hover: colors.highlight,
                    danger_active: colors.highlight,
                    danger_foreground: colors.highlighted_text,
                    ring: colors.highlight,
                    tooltip: colors.text,
                    tooltip_foreground: colors.background,
                    selection: colors.background.mix(colors.text, 0.25),
                    ..theme
                };
            }
            theme
        };
        (theme(false), theme(true))
    }

    fn new(dark: bool) -> Self {
        let pair = |light, night| Color::hex(if dark { night } else { light });
        let mark_ink = pair(0x513a0d, 0xfff3c5);
        Self {
            side: pair(0xf7f7f9, 0x18191b),
            tint: pair(0xedf5ff, 0x1d334c),
            accent: pair(0x005fc5, 0x73b6ff),
            nav: pair(0xe7e8ec, 0x2e3035),
            star: pair(0xf5c518, 0xffd43b),
            star_stroke: pair(0xb47b00, 0xffd43b),
            tray_dot: Color::hex(0xe03131),
            tray_error: Color::hex(0xb32a2a),
            success: pair(0x197141, 0x65da8c),
            warning: pair(0x9b5000, 0xffbd68),
            danger: pair(0xb32a2a, 0xff9390),
            line: pair(0xeff0f3, 0x292b30),
            indicator: pair(0x0a7cff, 0x58adff),
            mark: pair(0xfff1a6, 0x5b4b26),
            mark_ink,
            current_mark: pair(0xffc65c, 0x874615),
            current_ink: mark_ink,
            accounts: [
                pair(0x16834f, 0x58cf87),
                pair(0x246bce, 0x7db8ff),
                pair(0xb65d0b, 0xffb15f),
            ],
        }
    }

    pub fn theme(dark: bool) -> Theme {
        let pair = |light, night| Color::hex(if dark { night } else { light });
        let base = if dark { Theme::dark() } else { Theme::light() };
        let button = pair(0x0068d6, 0x0c73db);
        let hover = button.mix(Color::hex(0), 0.12);
        Theme {
            background: pair(0xffffff, 0x1f2023),
            surface: pair(0xffffff, 0x1f2023),
            foreground: pair(0x1c1d20, 0xf2f3f5),
            muted_foreground: pair(0x63656c, 0xa6a8b0),
            muted: pair(0xf3f4f6, 0x28292d),
            border: pair(0xe9eaee, 0x313338),
            secondary: pair(0xf3f4f7, 0x2b2d31),
            accent: button,
            accent_hover: hover,
            accent_active: hover,
            accent_foreground: Color::hex(0xffffff),
            danger: Color::hex(0xc03944),
            danger_hover: Color::hex(0xa62f3a),
            danger_active: Color::hex(0xa62f3a),
            danger_foreground: Color::hex(0xffffff),
            font_size: 14.0,
            font_size_sm: 12.0,
            font_size_heading: 17.0,
            font_size_title: 22.0,
            radius_sm: 6.0,
            radius: 8.0,
            radius_lg: 13.0,
            control_height: 32.0,
            control_height_sm: 26.0,
            control_height_lg: 34.0,
            row_height: 30.0,
            spacing: 8.0,
            motion: 0.14,
            ..base
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum FocusSource {
    Keyboard,
    Pointer,
}

impl FocusSource {
    pub fn current(ui: &Ui<'_>) -> Self {
        if ui.input().pressed || ui.input().released {
            Self::Pointer
        } else {
            Self::Keyboard
        }
    }
}

// CPUI derives focus visibility from the current frame's input. A virtual
// row or the reader can first appear after the key that requested focus.
pub(super) fn keyboard_target(
    ui: &mut Ui<'_>,
    style: cpui::Style,
    request: Option<FocusSource>,
    widget: impl FnOnce(&mut Ui<'_>) -> cpui::Response,
) -> cpui::Response {
    let theme = ui.theme();
    let delayed = ui.local("delayed-focus", || false);
    let response = ui
        .container(style)
        .when(delayed, |c| c.focus_within(|s| s.focus_ring(&theme, 1.0)))
        .children(widget);
    let input = ui.input();
    let keep = if let Some(source) = request
        && !response.focused()
    {
        let after_key =
            source == FocusSource::Keyboard && input.keys.is_empty() && input.shortcuts.is_empty();
        ui.focus(&response);
        after_key
    } else {
        delayed && response.focused() && !input.pressed
    };
    if keep != delayed {
        ui.local_mut("delayed-focus", || false, |value| *value = keep);
    }
    response
}

pub fn compose_button(ui: &mut Ui<'_>, palette: &Palette) -> bool {
    let theme = ui.theme();
    let dark = theme.is_dark();
    let contrast = theme.muted_foreground == theme.foreground;
    let (surface, hover, border, over_border) = if contrast {
        (theme.background, theme.secondary, theme.border, theme.ring)
    } else if dark {
        (
            palette.side.mix(palette.accent, 0.13),
            palette.side.mix(palette.accent, 0.21),
            palette.side.mix(palette.accent, 0.26),
            palette.side.mix(palette.accent, 0.38),
        )
    } else {
        (
            theme.surface,
            palette.tint,
            theme.border.mix(palette.accent, 0.18),
            theme.border.mix(palette.accent, 0.30),
        )
    };
    // CPUI animates the fill of an outline button but reads its border before
    // returning the hover response. Repaint once to update the border target.
    let hovered = ui.local("compose-hover", || false);
    let progress = ui.animate_with(
        "compose-border",
        if hovered { 1. } else { 0. },
        transition(),
    );
    let style = Theme {
        surface,
        muted: hover,
        foreground: if contrast {
            theme.foreground
        } else {
            palette.accent
        },
        border_strong: border.mix(over_border, progress),
        radius: 9.,
        ..theme
    };
    let response = ui.with_theme(style, |ui| {
        ui.button(crate::i18n::label!("compose-new"))
            .outline()
            .icon(IconName::Edit)
            .large()
            .w_fill()
            .response()
    });
    if hovered != response.hovered() {
        ui.local_mut(
            "compose-hover",
            || false,
            |value| *value = response.hovered(),
        );
        ui.request_repaint();
    }
    response.clicked()
}

pub fn transition() -> Motion {
    Motion::new(0.14).cubic_bezier(0.25, 0.1, 0.25, 1.0)
}

pub(super) enum Banner {
    Info,
    Warning,
}

impl Banner {
    pub(super) fn show(self, ui: &mut Ui<'_>, message: &str, action: Option<&str>) -> bool {
        self.with_actions(ui, message, |ui| {
            action.is_some_and(|label| ui.button(label).small().ghost().clicked())
        })
    }

    pub(super) fn with_actions<R>(
        self,
        ui: &mut Ui<'_>,
        message: &str,
        actions: impl FnOnce(&mut Ui<'_>) -> R,
    ) -> R {
        let mut theme = ui.theme();
        let palette = Palette::for_theme(theme);
        let contrast = theme.foreground == theme.muted_foreground;
        let (icon, background, ink) = match self {
            Self::Info => (IconName::Info, palette.tint, palette.accent),
            Self::Warning => (
                IconName::Warning,
                theme.surface.mix(Color::hex(0xf5a943), 0.13),
                palette.warning,
            ),
        };
        if !contrast {
            theme.foreground = ink;
        }
        ui.with_theme(theme, |ui| {
            ui.row()
                .w_fill()
                .rounded(8)
                .px(11)
                .py(9)
                .my(7)
                .gap(8)
                .items_center()
                .bg(if contrast { theme.surface } else { background })
                .when(contrast, |row| row.border(1, theme.foreground))
                .children(|ui| {
                    ui.icon(icon).size(17);
                    ui.text(message).text_size(13).line_height(20.8).w_fill();
                    actions(ui)
                })
        })
    }
}

pub(crate) struct MailLayout {
    pub sidebar: bool,
    pub narrow: bool,
    pub search_width: f32,
}

impl MailLayout {
    pub const TWO_PANE_WIDTH: f32 = 760.0;
    pub const SIDEBAR_WIDTH: f32 = 1080.0;
    pub const TITLE_BAR_HEIGHT: f32 = 48.0;
    pub const LEFT_PADDING: f32 = 14.0;
    pub const RIGHT_PADDING: f32 = 8.0;
    pub const GAP: f32 = 8.0;
    pub const NARROW_LEFT_PADDING: f32 = 8.0;
    pub const NARROW_RIGHT_PADDING: f32 = 6.0;
    pub const NARROW_GAP: f32 = 2.0;
    const BUTTON: f32 = 32.0;
    const RIGHT_CONTROLS: f32 = Self::RIGHT_PADDING + 6.0 * Self::BUTTON + 6.0 * Self::GAP + 1.0;
    const NARROW_RIGHT_CONTROLS: f32 =
        Self::NARROW_RIGHT_PADDING + 6.0 * Self::BUTTON + 6.0 * Self::NARROW_GAP + 1.0;
    const LEFT_CONTROLS: f32 = Self::LEFT_PADDING + 2.0 * (Self::BUTTON + Self::GAP);
    const NARROW_LEFT_CONTROLS: f32 =
        Self::NARROW_LEFT_PADDING + 2.0 * (Self::BUTTON + Self::NARROW_GAP);
    pub const DRAG_WIDTH: f32 = 32.0;

    pub fn new(width: f32, collapsed: bool) -> Self {
        let narrow = width < Self::TWO_PANE_WIDTH;
        let left = if narrow {
            Self::NARROW_LEFT_CONTROLS
        } else {
            Self::LEFT_CONTROLS
        };
        let right = if narrow {
            Self::NARROW_RIGHT_CONTROLS
        } else {
            Self::RIGHT_CONTROLS
        };
        Self {
            sidebar: width >= Self::SIDEBAR_WIDTH && !collapsed,
            narrow,
            search_width: (width * 0.38)
                .clamp(360.0, 620.0)
                .min(width - right - left - Self::DRAG_WIDTH),
        }
    }

    pub fn default_list_width(width: f32) -> f32 {
        if width < Self::SIDEBAR_WIDTH {
            (width * 0.37).clamp(300.0, 350.0)
        } else {
            (width * 0.28).clamp(336.0, 410.0)
        }
    }

    pub fn right_controls(&self) -> f32 {
        if self.narrow {
            Self::NARROW_RIGHT_CONTROLS
        } else {
            Self::RIGHT_CONTROLS
        }
    }

    pub fn drag_start(&self) -> f32 {
        if self.sidebar {
            0.0
        } else if self.narrow {
            Self::NARROW_LEFT_CONTROLS + self.search_width
        } else {
            Self::LEFT_CONTROLS + self.search_width
        }
    }
}

pub fn text_tooltip(ui: &mut Ui<'_>, target: &cpui::Response, text: &str) {
    if !text.contains('·') {
        ui.tooltip(target, text);
        return;
    }
    let _ = ui.tooltip_with(target, text).children(|ui| {
        let tip = ui.theme();
        let max_line = 320.0 * tip.text_scale.max(1.0) - 16.0;
        let single_line = ui
            .font_system()
            .measure(cpui::Font::ui(tip.font_size_sm), text)
            <= max_line;
        // CPUI's wrapped tooltip measures each break unit separately, which undersizes
        // contextual CJK middle dots (`·`). Keep short labels on one whole-measured line.
        ui.text(text)
            .text_sm()
            .text_color(tip.tooltip_foreground)
            .when(single_line, |text| text.truncate());
    });
}

pub fn icon_button(ui: &mut Ui<'_>, icon: IconName, name: &str) -> cpui::Response {
    if !name.contains('·') {
        return ui
            .button(name)
            .ghost()
            .icon(icon)
            .icon_only()
            .tooltip(name)
            .response();
    }
    let theme = ui.theme();
    let icon_only = Theme {
        spacing: 0.0,
        ..theme
    };
    let response = ui.with_theme(icon_only, |ui| {
        ui.button("")
            .ghost()
            .icon(icon)
            .w(theme.control_height)
            .aria_label(name)
            .response()
    });
    text_tooltip(ui, &response, name);
    response
}

pub fn action(ui: &mut Ui<'_>, icon: IconName, name: &str) -> bool {
    icon_button(ui, icon, name).clicked()
}

pub fn window_controls(ui: &mut Ui<'_>) {
    if action(ui, IconName::Minus, crate::i18n::label!("min")) {
        ui.minimize_window();
    }
    let maximized = ui.window_maximized();
    if ui
        .button(crate::i18n::label!("expand"))
        .icon(if maximized {
            IconName::WindowRestore
        } else {
            IconName::WindowMaximize
        })
        .icon_only()
        .tooltip(crate::i18n::label!("expand"))
        .ghost()
        .maximize_button()
        .clicked()
    {
        ui.set_window_maximized(!maximized);
    }
    if action(ui, IconName::Close, crate::i18n::label!("close")) {
        ui.request_close();
    }
}

pub fn sync_progress(ui: &mut Ui<'_>, progress: &crate::sync::SyncProgress) {
    let palette = Palette::for_theme(ui.theme());
    let folder = if progress.folder == "INBOX" {
        crate::i18n::label!("folder-inbox").to_owned()
    } else {
        crate::sync::decode_folder(&progress.folder)
    };
    ui.column().w_fill().gap(3).px(8).pb(4).children(|ui| {
        let fraction = progress
            .total
            .map(|total| progress.processed as f64 / total as f64);
        ui.row().w_fill().gap(4).items_center().children(|ui| {
            ui.text(&folder)
                .text_sm()
                .muted()
                .w_fill()
                .truncate()
                .tooltip(&folder);
            if let Some(fraction) = fraction {
                ui.text(format_args!("{:.0}%", fraction * 100.))
                    .text_sm()
                    .text_color(palette.accent);
            } else {
                ui.text(
                    crate::i18n::message("sync-processed")
                        .arg("count", progress.processed)
                        .to_string(),
                )
                .text_sm()
                .text_color(palette.accent);
            }
        });
        ui.progress(fraction).w_fill();
    });
}

fn file_size(bytes: usize) -> String {
    match bytes {
        0..=1023 => format!("{bytes} B"),
        1024..=1048575 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

pub fn rule(ui: &mut Ui<'_>) {
    let line = Palette::for_theme(ui.theme()).line;
    ui.row().w_fill().h(1).bg(line);
}

pub struct Artwork {
    portraits: [Bitmap; 2],
}

impl Default for Artwork {
    fn default() -> Self {
        Self {
            portraits: [
                Bitmap::from_png(include_bytes!("../../assets/lin.png")).expect("portrait"),
                Bitmap::from_png(include_bytes!("../../assets/chen.png")).expect("portrait"),
            ],
        }
    }
}

impl Artwork {
    pub fn portrait(&self, ui: &mut Ui<'_>, sample: Option<usize>, name: &str, size: u32) {
        if let Some(bitmap) = sample.and_then(|i| self.portraits.get(i)) {
            ui.image(bitmap).size(size, size).alt(name);
        } else {
            ui.avatar(name.chars().next().unwrap_or('?').to_string())
                .size(size);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct ScrollTextState {
    hovered: bool,
    start: f32,
    width: f32,
    height: f32,
    shift: f32,
}

/// One line of text that shortens with an ellipsis, and on hover scrolls to show its end.
///
/// `hovered` overrides the text's own hover state when a surrounding row already owns the
/// pointer, as a sidebar item does. Returns the text region and whether it overflows.
pub(crate) fn scroll_text(
    ui: &mut Ui<'_>,
    text: &str,
    style: cpui::Style,
    size: f32,
    color: Color,
    weight: cpui::FontWeight,
    hovered: Option<bool>,
) -> (cpui::Response, bool) {
    let theme = ui.theme();
    let natural = ui
        .font_system()
        .measure(cpui::Font::ui(theme.text_size(size)).weight(weight), text)
        .ceil();
    let now = ui.elapsed().as_secs_f32();
    let state: ScrollTextState = ui.local("scroll-text", ScrollTextState::default);
    let active = hovered.unwrap_or(state.hovered);
    let start = if active && !state.hovered {
        now
    } else {
        state.start
    };
    let animate = theme.motion > 0.0;
    let scrolling = active && animate && state.shift > 0.5 && state.width > 0.0;
    let offset = if scrolling {
        let duration = (0.8 + state.shift / 35.0).max(1.6);
        let cycle = ((now - start) / duration).rem_euclid(2.0);
        let phase = if cycle < 1.0 { cycle } else { 2.0 - cycle };
        let progress = if phase <= 0.12 {
            0.0
        } else if phase >= 0.88 {
            1.0
        } else {
            let t = (phase - 0.12) / 0.76;
            t * t * (3.0 - 2.0 * t)
        };
        state.shift * progress
    } else {
        0.0
    };
    let (response, new_hovered) = if let Some(active) = hovered {
        let probe = ui
            .container(style.overflow_hidden().items_center())
            .children(|ui| {
                ui.stack().w_fill().children(|ui| {
                    if scrolling {
                        // Keep the container's resting width/height in flow while the full label
                        // slides inside the clip box, so hovering never widens fit-sized badges.
                        ui.row().w(state.width).h(state.height);
                        ui.text(text)
                            .text_size(size)
                            .text_color(color)
                            .font_weight(weight)
                            .w(natural)
                            .truncate()
                            .absolute()
                            .left(0)
                            .top(0)
                            .offset(-offset, 0.0);
                    } else {
                        ui.text(text)
                            .text_size(size)
                            .text_color(color)
                            .font_weight(weight)
                            .w_fill()
                            .truncate();
                    }
                    ui.canvas(cpui::Sizing::FILL, cpui::Sizing::FILL)
                        .pointer_events_none()
                        .paint(|_| {})
                })
            });
        (probe, active)
    } else {
        let (_, response) = ui
            .container(style.overflow_hidden().items_center())
            .children_with_response(|ui| {
                if scrolling {
                    // Keep the container's resting width/height in flow while the full label
                    // slides inside the clip box, so hovering never widens fit-sized badges.
                    ui.row().w(state.width).h(state.height);
                    ui.text(text)
                        .text_size(size)
                        .text_color(color)
                        .font_weight(weight)
                        .w(natural)
                        .truncate()
                        .absolute()
                        .left(0)
                        .top(0)
                        .offset(-offset, 0.0)
                        .response()
                } else {
                    ui.text(text)
                        .text_size(size)
                        .text_color(color)
                        .font_weight(weight)
                        .w_fill()
                        .truncate()
                        .response()
                }
            });
        (response, response.hovered())
    };
    let rect = response.rect();
    let (width, height, shift) = if rect.w > 0.0 {
        (rect.w, rect.h, (natural - rect.w).max(0.0))
    } else {
        (state.width, state.height, state.shift)
    };
    let changed = new_hovered != state.hovered;
    let start = if changed { now } else { start };
    ui.local_mut("scroll-text", ScrollTextState::default, |slot| {
        *slot = ScrollTextState {
            hovered: new_hovered,
            start,
            width,
            height,
            shift,
        };
    });
    let overflow = shift > 0.5;
    if changed && animate && overflow {
        ui.request_repaint();
    } else if new_hovered && animate && overflow {
        ui.request_repaint_after(std::time::Duration::from_millis(16));
    }
    (response, overflow)
}

fn full_name_tooltip(ui: &mut Ui<'_>, target: &cpui::Response, name: &str) {
    ui.tooltip_with(target, name).children(|ui| {
        // An explicit line width lets CPUI wrap names even without spaces.
        let font = cpui::Font::ui(ui.theme().font_size_sm);
        let width = ui.font_system().measure(font, name).ceil().min(300.);
        ui.text(name).w(width);
    });
}

/// Returns the area needing a tooltip when the surrounding row owns the pointer.
pub fn account(
    ui: &mut Ui<'_>,
    index: usize,
    name: &str,
    max_width: f32,
    size: f32,
    hovered: Option<bool>,
) -> Option<cpui::Rect> {
    let theme = ui.theme();
    let color = Palette::for_theme(theme).accounts[index % 3];
    let text_style = cpui::Style::row().max_w((max_width - 9.0).max(0.0));
    let over = hovered.unwrap_or_else(|| ui.local("account-hover", || false));
    let badge = |ui: &mut Ui<'_>| {
        ui.row().size(6, 6).rounded_full().bg(color);
        let (text, overflow) = scroll_text(
            ui,
            name,
            text_style,
            size,
            theme.muted_foreground,
            cpui::FontWeight::NORMAL,
            Some(over),
        );
        let rect = text.rect();
        // Include the 6x6 dot and 3px gap ahead of the truncated text.
        (overflow && theme.motion == 0. && rect.w > 0.0).then_some(cpui::Rect {
            x: rect.x - 9.0,
            y: rect.y,
            w: rect.w + 9.0,
            h: rect.h,
        })
    };
    let row = ui.row().max_w(max_width).items_center().gap(3);
    if hovered.is_some() {
        // The mail row owns the pointer. Only measure the text inside it.
        return row.children(badge);
    }
    let (_, response) = row.children_with_response(badge);
    if response.hovered() != over {
        ui.local_mut("account-hover", || false, |slot| *slot = response.hovered());
        ui.request_repaint();
    }
    full_name_tooltip(ui, &response, name);
    None
}
