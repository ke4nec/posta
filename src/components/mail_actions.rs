use super::{Palette, action};
use crate::sync::Record;
use cpui::{IconName as Icon, Key, Response, Shortcut, Ui};

#[derive(Clone, Copy, PartialEq)]
pub enum MailAction {
    Reply,
    ReplyAll,
    Forward,
    Read(bool),
    Star(bool),
    Remind,
    CompleteReminder(i64),
    Tags,
    Organize,
    Contacts,
    Files,
    Pin(bool),
    PinFirst,
    Archive,
    Restore,
    Trash,
    Delete,
    Junk,
}

#[derive(Clone, Copy)]
pub struct MailActions<'a> {
    pub record: &'a Record,
    pub pinned: bool,
    pub due: Option<&'a crate::reminders::Reminder>,
}

fn filled_star(color: cpui::Color) -> cpui::Bitmap {
    thread_local! {
        static CACHE: std::cell::RefCell<Option<(cpui::Color, cpui::Bitmap)>> = const { std::cell::RefCell::new(None) };
    }
    CACHE.with_borrow_mut(|cached| {
        if let Some((ink, bitmap)) = cached
            && *ink == color
        {
            return bitmap.clone();
        }
        // Sample the 24-unit star from the design at 2x, once per palette.
        let points = [
            (12., 2.),
            (15.1, 8.4),
            (22.2, 9.4),
            (17.1, 14.4),
            (18.3, 21.4),
            (12., 18.),
            (5.7, 21.4),
            (6.9, 14.4),
            (1.8, 9.4),
            (8.9, 8.4),
            (12., 2.),
        ];
        let rgb = [color.r, color.g, color.b].map(|c| (c * 255.).round() as u8);
        let mut pixels = Vec::with_capacity(48 * 48 * 4);
        for row in 0..48 {
            let y = (f64::from(row) + 0.5) / 2.;
            let mut crossings = Vec::new();
            for edge in points.windows(2) {
                let (x1, y1) = edge[0];
                let (x2, y2) = edge[1];
                if (y1 > y) != (y2 > y) {
                    crossings.push(2. * (x1 + (x2 - x1) * (y - y1) / (y2 - y1)));
                }
            }
            crossings.sort_by(f64::total_cmp);
            for column in 0..48 {
                let x = f64::from(column);
                let coverage: f64 = crossings
                    .chunks_exact(2)
                    .map(|pair| (pair[1].min(x + 1.) - pair[0].max(x)).max(0.))
                    .sum();
                pixels.extend_from_slice(&rgb);
                pixels.push((coverage * 255.).round() as u8);
            }
        }
        let bitmap = cpui::Bitmap::from_rgba(48, 48, pixels).expect("48 by 48 RGBA");
        *cached = Some((color, bitmap.clone()));
        bitmap
    })
}

pub(super) fn star_button(ui: &mut Ui<'_>, starred: bool, writable: bool, small: bool) -> bool {
    let mut theme = ui.theme();
    let icon = if starred {
        cpui::IconSource::Bitmap(filled_star(Palette::for_theme(theme).star))
    } else {
        theme.foreground = theme.muted_foreground;
        Icon::Star.into()
    };
    // CPUI sizes the icon two logical pixels above the button font.
    if small {
        theme.control_height_sm = 18.;
        theme.font_size_sm = 14.;
    } else {
        theme.control_height = 30.;
        theme.font_size = 19.;
    }
    let label = if !writable {
        crate::i18n::label!("star-locked")
    } else if starred {
        crate::i18n::label!("remove-star")
    } else {
        crate::i18n::label!("add-star")
    };
    ui.with_theme(theme, |ui| {
        let button = ui
            .button(label)
            .icon(icon)
            .icon_only()
            .ghost()
            .disabled(!writable)
            .tooltip(label);
        let button = if small { button.small() } else { button };
        button.clicked()
    })
}

impl MailActions<'_> {
    pub fn headline(self, ui: &mut Ui<'_>) -> Option<MailAction> {
        let r = self.record;
        let palette = Palette::for_theme(ui.theme());
        if star_button(ui, r.starred, r.star_writable, false) {
            return Some(MailAction::Star(!r.starred));
        }
        if !r.junk && !r.trash {
            let mut theme = ui.theme();
            if r.reminder.is_some() {
                theme.foreground = palette.accent;
            }
            if ui.with_theme(theme, |ui| {
                action(ui, Icon::Bell, crate::i18n::label!("remind-later"))
            }) {
                return Some(MailAction::Remind);
            }
        }
        None
    }

    pub fn filing(self, ui: &mut Ui<'_>) -> Option<MailAction> {
        let r = self.record;
        let restore = r.junk || r.trash;
        let (icon, label) = if restore {
            (
                Icon::Inbox,
                if r.junk {
                    crate::i18n::label!("not-junk")
                } else {
                    crate::i18n::label!("restore-mail")
                },
            )
        } else {
            (Icon::Archive, crate::i18n::label!("archive"))
        };
        let mut chosen = None;
        if !(restore && r.restoring) && action(ui, icon, label) {
            chosen = Some(if restore {
                MailAction::Restore
            } else {
                MailAction::Archive
            });
        }
        if action(
            ui,
            Icon::Trash,
            if r.trash {
                crate::i18n::label!("delete-permanently")
            } else {
                crate::i18n::label!("move-to-trash")
            },
        ) {
            chosen = Some(if r.trash {
                MailAction::Delete
            } else {
                MailAction::Trash
            });
        }
        chosen
    }

    pub fn organize(self, ui: &mut Ui<'_>) -> Option<MailAction> {
        let trigger = ui
            .button(crate::i18n::label!("organize"))
            .ghost()
            .icon(Icon::Tag)
            .icon_only()
            .tooltip(crate::i18n::label!("organize"))
            .response();
        ui.dropdown_menu(&trigger)
            .children(|ui| self.items(ui, false, false))
            .flatten()
    }

    pub fn context(self, ui: &mut Ui<'_>, row: &Response) -> Option<MailAction> {
        let popup = ("mail-actions", self.record.key);
        if row.focused()
            && ui.input().preedit.is_empty()
            && ui.shortcut_pressed(Shortcut::new(Key::F10).shift())
        {
            ui.open_dialog(popup);
        }
        if ui.is_dialog_open(popup) {
            return ui
                .dialog(popup)
                .title(crate::i18n::label!("message-actions"))
                .children(|ui| {
                    let selected = ui
                        .scroll()
                        .w_fill()
                        .max_h(390)
                        .gap(2)
                        .children(|ui| self.items(ui, true, true));
                    if selected.is_some() {
                        ui.close_dialog(popup);
                    }
                    selected
                })
                .flatten();
        }
        ui.context_menu(row)
            .children(|ui| self.items(ui, true, false))
            .flatten()
    }

    fn items(self, ui: &mut Ui<'_>, context: bool, keyboard: bool) -> Option<MailAction> {
        use MailAction::*;
        let mut selected = None;
        let r = self.record;
        let mut item = |label: &str, act| {
            let locked = matches!(act, Star(_)) && !r.star_writable;
            let label = if locked {
                crate::i18n::label!("star-locked")
            } else {
                label
            };
            let clicked = if keyboard {
                ui.button(label)
                    .small()
                    .ghost()
                    .w_fill()
                    .disabled(locked)
                    .clicked()
            } else {
                ui.menu_item(label).disabled(locked).clicked()
            };
            if clicked {
                selected = Some(act);
            }
        };
        if context {
            item(crate::i18n::label!("reply"), Reply);
            item(crate::i18n::label!("reply-all"), ReplyAll);
            item(crate::i18n::label!("forward"), Forward);
            item(
                if r.unread {
                    crate::i18n::label!("mark-as-read")
                } else {
                    crate::i18n::label!("mark-as-unread")
                },
                Read(r.unread),
            );
            item(
                if r.starred {
                    crate::i18n::label!("remove-star")
                } else {
                    crate::i18n::label!("add-star")
                },
                Star(!r.starred),
            );
            if !r.junk && !r.trash {
                item(crate::i18n::label!("remind-later"), Remind);
            }
        }
        item(crate::i18n::label!("tags-priority"), Tags);
        item(crate::i18n::label!("move-bulk-actions"), Organize);
        item(crate::i18n::label!("contact-mail"), Contacts);
        item(crate::i18n::label!("contact-files"), Files);
        if !context {
            item(
                if self.pinned {
                    crate::i18n::label!("unpin")
                } else {
                    crate::i18n::label!("pin-favorite")
                },
                Pin(!self.pinned),
            );
            if self.pinned {
                item(crate::i18n::label!("pin-to-top"), PinFirst);
            }
        } else {
            if !r.trash && !r.junk {
                item(crate::i18n::label!("archive"), Archive);
            } else if !r.restoring {
                item(crate::i18n::label!("move-to-inbox"), Restore);
            }
            if r.trash {
                item(crate::i18n::label!("delete-permanently"), Delete);
            } else {
                item(crate::i18n::label!("move-to-trash"), Trash);
            }
        }
        selected
    }
}
