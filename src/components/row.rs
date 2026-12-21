use super::{Artwork, Palette, account};
use cpui::{IconName, Key, Response, Sizing, Ui, accesskit::Role};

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

fn result_line(ui: &mut Ui<'_>, text: &str, query: &str, subject: bool, bold: bool) {
    let size = if subject { 13.0 } else { 12.0 };
    let line_height = if subject { 18.0 } else { 17.0 };
    let find = |text: &str| {
        if query.is_empty() {
            return None;
        }
        // ASCII case folding preserves byte offsets even for a mixed Chinese/Latin query.
        text.as_bytes()
            .windows(query.len())
            .position(|part| part.eq_ignore_ascii_case(query.as_bytes()))
    };
    if let Some(start) = find(text) {
        let palette = Palette::for_theme(ui.theme());
        ui.rich_text::<()>(|rich| {
            let mut append = |part: &str, marked: bool| {
                let run = if bold {
                    rich.bold(part)
                } else {
                    rich.text(part)
                };
                if marked {
                    run.bg(palette.mark).text_color(palette.mark_ink);
                } else if !subject {
                    run.muted();
                }
            };
            let mut remaining = text;
            let mut next = Some(start);
            while let Some(offset) = next {
                let (before, rest) = remaining.split_at(offset);
                let (hit, after) = rest.split_at(query.len());
                append(before, false);
                append(hit, true);
                remaining = after;
                next = find(remaining);
            }
            append(remaining, false);
        })
        .w_fill()
        .line_height(line_height)
        .text_size(size)
        .truncate();
    } else {
        ui.text(text)
            .w_fill()
            .line_height(line_height)
            .text_size(size)
            .when(bold, |t| t.font_bold())
            .when(!subject, |t| t.muted())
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
            theme.background
        };
        let stack = ui
            .stack()
            .w_fill()
            .mx(6)
            .my(1)
            .rounded(9)
            .bg(background)
            .when(!self.selected, |row| row.hover(|s| s.bg(theme.secondary)));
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
                .px(10)
                .gap(8)
                .items_start()
                .when(self.selected && palette.tint == theme.background, |r| {
                    r.border(2, palette.accent)
                })
                .children(|ui| {
                    ui.column().w(1).children(|ui| {
                        if self.unread {
                            ui.row()
                                .size(7, 7)
                                .mt(12)
                                .offset(-4, 0)
                                .bg(palette.indicator)
                                .rounded_full();
                        }
                    });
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
                                    .font_semibold()
                                    .when(self.unread, |t| t.font_bold())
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
                                ui.text(self.time).muted().text_size(11);
                            });
                        ui.row()
                            .w_fill()
                            .h(18)
                            .items_center()
                            .gap(5)
                            .children(|ui| {
                                result_line(ui, self.subject, self.highlight, true, self.unread);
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
                                        ui.icon(IconName::Star)
                                            .size(16)
                                            .text_color(palette.star)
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
                            result_line(ui, self.preview, self.highlight, false, false);
                        }
                    });
                });
            let over_account = account_tip
                .zip(ui.pointer())
                .is_some_and(|(rect, (x, y))| rect.contains(x, y));
            if !tags.is_empty() && hit.focused() && !over_account {
                ui.tooltip(&hit, &tags);
            } else if account_tip.is_some() && (over_account || !hit.hovered()) {
                // CPUI also needs the pointer-leave frame to reset a dismissed tooltip.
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
    use cpui_test::{Harness, Role};

    struct RowFixture {
        preview: &'static str,
        compact: bool,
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
                selected: false,
                request_focus: None,
                selecting: false,
                unread: false,
                starred: false,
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
        let mut h = Harness::new(RowFixture { preview, compact });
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
}
