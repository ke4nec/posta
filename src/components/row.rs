use super::{Artwork, Palette, account, transition};
use crate::zh;
use cpui::{IconName, Key, Response, Sizing, Ui, accesskit::Role};

pub struct MailRow<'a> {
    pub name: &'a str,
    pub subject: &'a str,
    pub highlight: &'a str,
    pub preview: &'a str,
    pub time: &'a str,
    pub color: usize,
    pub label: &'a str,
    pub portrait: Option<usize>,
    pub attachment: bool,
    pub selected: bool,
    pub unread: bool,
    pub starred: bool,
    pub priority: i32,
    pub reminder: Option<i64>,
    pub pending: bool,
    pub tags: Vec<&'a str>,
    pub compact: bool,
}

impl MailRow<'_> {
    pub fn show(&self, ui: &mut Ui<'_>, art: &Artwork) -> (Response, bool) {
        let theme = ui.theme();
        let palette = Palette::for_theme(theme);
        let priority = match self.priority {
            1 => "高优先级",
            -1 => "低优先级",
            _ => "",
        };
        let due = self
            .reminder
            .is_some_and(|stamp| stamp <= crate::outbox::now());
        let reminder = if due {
            "提醒已到期"
        } else if self.reminder.is_some() {
            "已设提醒"
        } else {
            ""
        };
        let pending = if self.pending { "待同步" } else { "" };
        let tags = self.tags.join("、");
        let status = [priority, reminder, pending, &tags]
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| format!(" {s}"))
            .collect::<String>();
        ui.stack().fill().mx(8).my(1).children(|ui| {
            let hit = ui
                .canvas(Sizing::Grow(1.0), Sizing::Grow(1.0))
                .keys(&[Key::Up, Key::Down, Key::Enter, Key::Space])
                .aria_role(Role::ListBoxOption)
                .aria_label(format_args!(
                    "{} {} {}{status}",
                    self.name, self.label, self.subject
                ))
                .paint(|_| {});
            let mut toggled = false;
            let over =
                ui.animate_with("hover", if hit.hovered() { 1.0 } else { 0.0 }, transition());
            let bg = if self.selected {
                palette.tint
            } else {
                theme.background.mix(theme.secondary, over)
            };
            ui.row()
                .fill()
                .rounded(9)
                .bg(bg)
                .px(10)
                .gap(8)
                .items_start()
                .when(
                    hit.focus_ring() > 0.0 || (self.selected && palette.tint == theme.background),
                    |r| r.border(2, palette.accent),
                )
                .children(|ui| {
                    ui.column().w(1).children(|ui| {
                        if self.unread {
                            ui.row()
                                .size(7, 7)
                                .mt(24)
                                .offset(-4, 0)
                                .bg(palette.indicator)
                                .rounded_full();
                        }
                    });
                    ui.column()
                        .pt(12)
                        .children(|ui| art.portrait(ui, self.portrait, self.name, 32));
                    ui.column().w_fill().pt(9).gap(2).children(|ui| {
                        ui.row()
                            .w_fill()
                            .h(20)
                            .items_center()
                            .gap(6)
                            .children(|ui| {
                                ui.text(self.name)
                                    .font_semibold()
                                    .when(self.unread, |t| t.font_bold())
                                    .truncate();
                                account(ui, self.color, self.label);
                                ui.spacer();
                                ui.text(self.time).muted().text_size(11.5);
                            });
                        ui.row()
                            .w_fill()
                            .h(20)
                            .items_center()
                            .gap(6)
                            .children(|ui| {
                                ui.text(self.subject)
                                    .text_size(13.5)
                                    .when(self.unread, |t| t.font_bold())
                                    .w_fill()
                                    .truncate();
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
                                if self.starred || self.selected || hit.hovered() || hit.focused() {
                                    let name = if self.starred {
                                        zh::REMOVE_STAR
                                    } else {
                                        zh::ADD_STAR
                                    };
                                    let star_theme = cpui::Theme {
                                        foreground: if self.starred {
                                            palette.star
                                        } else {
                                            theme.muted_foreground
                                        },
                                        control_height_sm: 18.0,
                                        ..theme
                                    };
                                    toggled = ui.with_theme(star_theme, |ui| {
                                        ui.button(name)
                                            .icon(IconName::Star)
                                            .icon_only()
                                            .small()
                                            .ghost()
                                            .tooltip(name)
                                            .clicked()
                                    });
                                }
                            });
                        if !self.compact {
                            if !self.highlight.is_empty()
                                && let Some((before, after)) =
                                    self.preview.split_once(self.highlight)
                            {
                                ui.rich_text::<()>(|rich| {
                                    rich.text(before);
                                    rich.text(self.highlight)
                                        .bg(cpui::Color::hex(0xfff1a6))
                                        .text_color(cpui::Color::hex(0x513a0d));
                                    rich.text(after);
                                })
                                .w_fill()
                                .line_height(18)
                                .text_size(12.5)
                                .truncate();
                            } else {
                                ui.text(self.preview)
                                    .w_fill()
                                    .line_height(18)
                                    .text_size(12.5)
                                    .muted()
                                    .truncate();
                            }
                        }
                    });
                });
            (hit, toggled)
        })
    }
}
