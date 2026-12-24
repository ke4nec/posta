use super::{Artwork, Palette, account};
use cpui::{Color, FontWeight, IconName, Key, Response, Sizing, Theme, Ui, accesskit::Role};

pub struct MailRow<'a> {
    pub name: &'a str,
    pub subject: &'a str,
    pub highlight: &'a str,
    pub preview: &'a str,
    pub time: &'a str,
    pub color: usize,
    pub label: &'a str,
    pub max_account: f32,
    pub portrait: Option<usize>,
    pub attachment: bool,
    pub selected: bool,
    pub request_focus: Option<super::FocusSource>,
    pub selecting: bool,
    pub unread: bool,
    pub starred: bool,
    pub star_writable: bool,
    pub priority: i32,
    pub reminder: Option<i64>,
    pub pending: bool,
    pub tags: Vec<&'a str>,
    pub compact: bool,
}

struct MailStyle {
    background: Color,
    hover: Color,
    sender: Color,
    subject: Color,
    time: Color,
    weight: FontWeight,
    time_weight: FontWeight,
    indicator: Option<Color>,
    description: &'static str,
}

impl MailStyle {
    fn new(theme: Theme, palette: &Palette, unread: bool) -> Self {
        let ink = theme.foreground;
        let muted = theme.muted_foreground;
        if !unread {
            return Self {
                background: theme.surface,
                hover: theme.secondary,
                sender: ink.mix(muted, 0.24),
                subject: muted.mix(ink, 0.28),
                time: muted,
                weight: FontWeight::NORMAL,
                time_weight: FontWeight::NORMAL,
                indicator: None,
                description: crate::i18n::label!("read"),
            };
        }
        // Windows contrast themes use the system text color for the unread mark as well.
        let (background, hover, accent, indicator) = if ink == muted {
            (theme.surface, theme.secondary, ink, ink)
        } else {
            let (rest, hover) = if theme.is_dark() {
                (0.08, 0.13)
            } else {
                (0.05, 0.09)
            };
            (
                theme.surface.mix(palette.accent, rest),
                theme.surface.mix(palette.accent, hover),
                palette.accent,
                palette.indicator,
            )
        };
        Self {
            background,
            hover,
            sender: accent,
            subject: ink,
            time: accent,
            weight: FontWeight::BOLD,
            time_weight: FontWeight::SEMIBOLD,
            indicator: Some(indicator),
            description: crate::i18n::label!("unread"),
        }
    }

    fn unread_mark(&self, ui: &mut Ui<'_>) {
        if let Some(color) = self.indicator {
            ui.row()
                .absolute()
                .left(4)
                .top(20)
                .size(8, 8)
                .rounded_full()
                .bg(color);
        }
    }

    fn show_time(&self, ui: &mut Ui<'_>, time: &str) {
        ui.text(time)
            .text_size(11)
            .font_weight(self.time_weight)
            .text_color(self.time);
    }
}

pub(super) fn mail_summary(
    ui: &mut Ui<'_>,
    account: &str,
    time: &str,
    subject: &str,
    unread: bool,
) {
    let theme = ui.theme();
    let style = MailStyle::new(theme, &Palette::for_theme(theme), unread);
    ui.column()
        .w_fill()
        .pl(16)
        .pr(10)
        .py(6)
        .gap(1)
        .rounded(9)
        .bg(style.background)
        .children(|ui| {
            style.unread_mark(ui);
            ui.row().w_fill().items_center().gap(5).children(|ui| {
                ui.text(account)
                    .text_sm()
                    .muted()
                    .w_fill()
                    .truncate()
                    .tooltip(account);
                style.show_time(ui, time);
            });
            ui.text(subject)
                .w_fill()
                .text_size(13)
                .line_height(18)
                .text_color(style.subject)
                .font_weight(style.weight)
                .aria_description(style.description)
                .truncate();
        });
}

fn result_line(ui: &mut Ui<'_>, text: &str, query: &str, subject: Option<&MailStyle>) {
    let (size, line_height, color, weight) = match subject {
        Some(style) => (13.0, 18.0, style.subject, style.weight),
        None => (12.0, 17.0, ui.theme().muted_foreground, FontWeight::NORMAL),
    };
    let mut cursor = 0;
    let hits = std::iter::from_fn(|| {
        if query.is_empty() {
            return None;
        }
        // ASCII case folding preserves byte offsets even for a mixed Chinese/Latin query.
        let offset = text.as_bytes()[cursor..]
            .windows(query.len())
            .position(|part| part.eq_ignore_ascii_case(query.as_bytes()))?;
        let start = cursor + offset;
        cursor = start + query.len();
        Some(start..cursor)
    });
    let mut highlights = super::highlight::highlights(text, hits).peekable();
    if highlights.peek().is_some() {
        let palette = Palette::for_theme(ui.theme());
        ui.rich_text::<()>(|rich| {
            let mut last = 0;
            for (span, _) in highlights {
                if last < span.start {
                    rich.text(&text[last..span.start]).font_weight(weight);
                }
                last = span.end;
                rich.text(&text[span])
                    .font_weight(weight)
                    .bg(palette.mark)
                    .text_color(palette.mark_ink);
            }
            if last < text.len() {
                rich.text(&text[last..]).font_weight(weight);
            }
        })
        .w_fill()
        .line_height(line_height)
        .text_size(size)
        .text_color(color)
        .truncate();
    } else {
        ui.text(text)
            .w_fill()
            .line_height(line_height)
            .text_size(size)
            .font_weight(weight)
            .text_color(color)
            .truncate();
    }
}

impl MailRow<'_> {
    pub fn show(
        &self,
        ui: &mut Ui<'_>,
        art: &Artwork,
        previous_plain: &mut bool,
    ) -> (Response, Option<RowAction>) {
        let theme = ui.theme();
        let palette = Palette::for_theme(theme);
        let style = MailStyle::new(theme, &palette, self.unread);
        let priority = match self.priority {
            1 => crate::i18n::label!("high-priority"),
            -1 => crate::i18n::label!("low-priority"),
            _ => "",
        };
        let due = self
            .reminder
            .is_some_and(|stamp| stamp <= crate::outbox::now());
        let reminder = if due {
            crate::i18n::label!("reminder-due")
        } else if self.reminder.is_some() {
            crate::i18n::label!("reminder-set")
        } else {
            ""
        };
        let pending = if self.pending {
            crate::i18n::label!("pending-sync")
        } else {
            ""
        };
        let tags = self.tags.join("、");
        let status = [priority, reminder, pending, &tags]
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| format!(" {s}"))
            .collect::<String>();
        // CPUI draws the canvas ring inside the row at the scroll edge. Keep
        // the fill behind the canvas so it cannot cover the keyboard focus.
        let background = if self.selected {
            palette.tint
        } else {
            style.background
        };
        let stack = ui
            .stack()
            .w_fill()
            .mx(6)
            .my(1)
            .rounded(9)
            .bg(background)
            .when(!self.selected, |row| row.hover(|s| s.bg(style.hover)));
        stack.children(|ui| {
            let hit = super::keyboard_target(
                ui,
                cpui::Style::row().fill().rounded(9),
                self.request_focus,
                |ui| {
                    ui.canvas(Sizing::Grow(1.0), Sizing::Grow(1.0))
                        .rounded(9)
                        .keys(&[Key::Up, Key::Down, Key::Enter, Key::Space])
                        .aria_role(Role::ListBoxOption)
                        .aria_label(format_args!(
                            "{} {} {}{status}",
                            self.name, self.label, self.subject
                        ))
                        .aria_description(style.description)
                        .paint(|_| {})
                },
            );
            // Moving onto the star or checkbox transfers CPUI's pointer target to the child.
            let hovered = ui.pointer().is_some_and(|(x, y)| hit.rect().contains(x, y));
            let mut action = None;
            let mut account_tip = None;
            ui.row()
                .w_fill()
                .py(if !self.compact && self.preview.is_empty() {
                    9
                } else {
                    8
                })
                .rounded(9)
                .pl(16)
                .pr(10)
                .gap(8)
                .items_start()
                .when(self.selected && palette.tint == theme.background, |r| {
                    r.border(2, palette.accent)
                })
                .children(|ui| {
                    if self.selecting {
                        let mut checked = self.selected;
                        ui.column().pt(6).children(|ui| {
                            if ui
                                .checkbox(&mut checked, "")
                                .aria_label(crate::zh::select_message(self.label, self.subject))
                                .changed()
                            {
                                action = Some(RowAction::Select);
                            }
                        });
                    } else {
                        ui.column()
                            .pt(1)
                            .children(|ui| art.portrait(ui, self.portrait, self.name, 30));
                    }
                    ui.column().w_fill().gap(1).children(|ui| {
                        ui.row()
                            .w_fill()
                            .h(19)
                            .items_center()
                            .gap(5)
                            .children(|ui| {
                                ui.text(self.name)
                                    .text_size(13.5)
                                    .font_weight(style.weight)
                                    .text_color(style.sender)
                                    .truncate();
                                account_tip = account(
                                    ui,
                                    self.color,
                                    self.label,
                                    self.max_account,
                                    10.5,
                                    Some(hovered),
                                );
                                ui.spacer();
                                style.show_time(ui, self.time);
                            });
                        ui.row()
                            .w_fill()
                            .h(18)
                            .items_center()
                            .gap(5)
                            .children(|ui| {
                                result_line(ui, self.subject, self.highlight, Some(&style));
                                if let Some(tag) = self.tags.first() {
                                    let count = self.tags.len() - 1;
                                    let suffix = if count > 0 {
                                        format!(" +{count}")
                                    } else {
                                        String::new()
                                    };
                                    ui.text(format!("{tag}{suffix}"))
                                        .text_size(11)
                                        .text_color(palette.accent)
                                        .w(58)
                                        .truncate()
                                        .tooltip(&tags);
                                }
                                if !priority.is_empty() {
                                    ui.text(if self.priority > 0 { "↑" } else { "↓" })
                                        .text_color(palette.accent)
                                        .tooltip(priority);
                                }
                                if !reminder.is_empty() {
                                    ui.icon(IconName::Bell)
                                        .size(14)
                                        .text_color(if due {
                                            palette.accent
                                        } else {
                                            theme.muted_foreground
                                        })
                                        .tooltip(reminder);
                                }
                                if self.pending {
                                    ui.icon(IconName::Refresh)
                                        .size(13)
                                        .text_color(theme.muted_foreground)
                                        .tooltip(pending);
                                }
                                if self.attachment {
                                    ui.icon(IconName::Paperclip)
                                        .size(14)
                                        .text_color(theme.muted_foreground);
                                }
                                if self.selecting {
                                    if self.starred {
                                        let star = super::mail_actions::filled_star(
                                            palette.star,
                                            palette.star_stroke,
                                        );
                                        ui.image(&star)
                                            .size(16, 16)
                                            .alt(crate::i18n::label!("stars"))
                                            .tooltip(crate::i18n::label!("stars"));
                                    }
                                } else {
                                    let visible =
                                        self.starred || self.selected || hovered || hit.focused();
                                    ui.row()
                                        .opacity(if visible { 1. } else { 0. })
                                        .focus_within(|s| s.opacity(1.))
                                        .children(|ui| {
                                            if super::mail_actions::star_button(
                                                ui,
                                                None,
                                                self.starred,
                                                self.star_writable,
                                                true,
                                            ) {
                                                action = Some(RowAction::Star);
                                            }
                                        });
                                }
                            });
                        if !self.compact && !self.preview.is_empty() {
                            result_line(ui, self.preview, self.highlight, None);
                        }
                    });
                });
            style.unread_mark(ui);
            let over_account = account_tip
                .zip(ui.pointer())
                .is_some_and(|(rect, (x, y))| rect.contains(x, y));
            if !tags.is_empty() && hit.focused() && !over_account {
                ui.tooltip(&hit, &tags);
            } else if account_tip.is_some() && (over_account || !hit.hovered()) {
                // CPUI resets a dismissed row tooltip once the pointer leaves the row (`!hit.hovered()`).
                super::full_name_tooltip(ui, &hit, self.label);
            }
            let plain = !self.selected && !hovered;
            if *previous_plain && plain {
                ui.row()
                    .absolute()
                    .top(-1)
                    .left(60)
                    .right(12)
                    .h(1)
                    .bg(palette.line);
            }
            *previous_plain = plain;
            (hit, action)
        })
    }
}

#[derive(PartialEq)]
pub enum RowAction {
    Star,
    Select,
}
#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Ui};
    use cpui_test::{Harness, Role, Setup};

    #[derive(Default)]
    struct RowFixture {
        preview: &'static str,
        compact: bool,
        unread: bool,
        selected: bool,
        selecting: bool,
        starred: bool,
    }

    impl App for RowFixture {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let art = Artwork::default();
            let mut previous_plain = false;
            MailRow {
                name: "Sender",
                subject: "Subject",
                highlight: "",
                preview: self.preview,
                time: "10:42",
                color: 0,
                label: "work@example.org",
                max_account: 160.0,
                portrait: None,
                attachment: false,
                selected: self.selected,
                request_focus: None,
                selecting: self.selecting,
                unread: self.unread,
                starred: self.starred,
                star_writable: true,
                priority: 0,
                reminder: None,
                pending: false,
                tags: Vec::new(),
                compact: self.compact,
            }
            .show(ui, &art, &mut previous_plain);
        }
    }

    fn row_height(preview: &'static str, compact: bool) -> f32 {
        let mut h = Harness::new(RowFixture {
            preview,
            compact,
            ..Default::default()
        });
        h.settle();
        h.get(Role::ListBoxOption, "Sender work@example.org Subject")
            .rect()
            .h
    }

    #[test]
    fn empty_preview_folds_the_row_and_compact_hides_previews() {
        let with_preview = row_height("Preview text", false);
        let without_preview = row_height("", false);
        assert!(
            with_preview - without_preview >= 16.0,
            "preview line should occupy its own line: {with_preview} vs {without_preview}"
        );
        assert!(without_preview > row_height("", true));
        assert_eq!(row_height("", true), row_height("Preview text", true));
    }

    #[test]
    fn selection_overrides_hover_and_keeps_the_unread_mark() {
        for (dark, unread, hover, selected, mark) in [
            (false, 0xf2f7fc, 0xe8f1fa, 0xedf5ff, 0x0a7cff),
            (true, 0x262c35, 0x2a3440, 0x1d334c, 0x58adff),
        ] {
            let mut h = Harness::with(
                Setup::new().size(380, 100).theme(Palette::theme(dark)),
                RowFixture {
                    unread: true,
                    ..Default::default()
                },
            );
            h.settle();
            let row = h.only(Role::ListBoxOption);
            assert_eq!(row.node.description(), Some(crate::i18n::label!("unread")));
            let rect = row.rect();
            let colors = |h: &Harness<RowFixture>| {
                let frame = h.snapshot();
                let pixel = |x, y| {
                    let pos = (rect.y as usize + y) * frame.width as usize + rect.x as usize + x;
                    frame.pixels[pos] & 0xffffff
                };
                (pixel(30, 4), pixel(8, 24))
            };
            assert_eq!(colors(&h), (unread, mark));
            h.move_to((rect.x + 80., rect.y + 24.));
            h.settle();
            assert_eq!(colors(&h), (hover, mark));
            h.app.selected = true;
            h.settle();
            assert_eq!(colors(&h), (selected, mark));
            h.app.unread = false;
            h.settle();
            assert_eq!(colors(&h), (selected, selected));
            assert_eq!(
                h.only(Role::ListBoxOption).node.description(),
                Some(crate::i18n::label!("read"))
            );
        }
    }

    #[test]
    fn selecting_mode_renders_filled_star_with_palette_colors() {
        for (dark, fill) in [(false, 0xf5c518), (true, 0xffd43b)] {
            let mut h = Harness::with(
                Setup::new().size(380, 100).theme(Palette::theme(dark)),
                RowFixture {
                    selecting: true,
                    starred: true,
                    ..Default::default()
                },
            );
            h.settle();
            let rect = h.get(Role::Image, crate::i18n::label!("stars")).rect();
            let frame = h.snapshot();
            let mut pixels = Vec::new();
            for y in rect.y.floor() as usize..rect.bottom().ceil() as usize {
                for x in rect.x.floor() as usize..rect.right().ceil() as usize {
                    pixels.push(frame.pixels[y * frame.width as usize + x] & 0xffffff);
                }
            }
            assert!(
                pixels.contains(&fill),
                "expected filled star color {fill:#06x} in rect {rect:?}"
            );
            if dark {
                // Dark mode draws #ffd43b over #1f2023 with no dark rim, so blue never drops below
                // the background's 0x23 (minus rounding).
                assert!(
                    pixels.iter().all(|&p| (p & 0xff) >= 0x22),
                    "unexpected dark rim pixel in dark mode"
                );
            } else {
                // A blend of #f5c518 and #ffffff stays at least as bright as #f5c518; pixels
                // darker than both come from the #b47b00 rim.
                let has_rim = pixels.iter().any(|&p| {
                    let (r, g, b) = ((p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff);
                    r < 0xe8 && g < 0xb8 && b < 0x35
                });
                assert!(has_rim, "expected darkened #b47b00 rim in light mode");
            }
        }
    }
}
