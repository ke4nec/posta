use super::{Palette, action};
use crate::{sync::Record, zh};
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

impl MailActions<'_> {
    pub fn headline(self, ui: &mut Ui<'_>) -> Option<MailAction> {
        let r = self.record;
        let palette = Palette::for_theme(ui.theme());
        let mut theme = ui.theme();
        if r.starred {
            theme.foreground = palette.star;
        }
        let star = if r.starred {
            zh::REMOVE_STAR
        } else {
            zh::ADD_STAR
        };
        if ui.with_theme(theme, |ui| action(ui, Icon::Star, star)) {
            return Some(MailAction::Star(!r.starred));
        }
        if !r.junk && !r.trash {
            let mut theme = ui.theme();
            if r.reminder.is_some() {
                theme.foreground = palette.accent;
            }
            if ui.with_theme(theme, |ui| action(ui, Icon::Bell, "稍后提醒")) {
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
                    zh::NOT_JUNK
                } else {
                    zh::RESTORE_MAIL
                },
            )
        } else {
            (Icon::Archive, "归档")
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
                "永久删除"
            } else {
                "移至回收站"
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
            .button("整理")
            .ghost()
            .icon(Icon::Tag)
            .icon_only()
            .tooltip("整理")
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
                .title("邮件操作")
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
            let clicked = if keyboard {
                ui.button(label).small().ghost().w_fill().clicked()
            } else {
                ui.menu_item(label).clicked()
            };
            if clicked {
                selected = Some(act);
            }
        };
        if context {
            item(zh::REPLY, Reply);
            item("全部回复", ReplyAll);
            item(zh::FORWARD, Forward);
            item(
                if r.unread {
                    "标记为已读"
                } else {
                    "标记为未读"
                },
                Read(r.unread),
            );
            item(
                if r.starred {
                    zh::REMOVE_STAR
                } else {
                    zh::ADD_STAR
                },
                Star(!r.starred),
            );
            if !r.junk && !r.trash {
                item("稍后提醒", Remind);
            }
        }
        item("标签与优先级", Tags);
        item("移动与批量操作", Organize);
        item("往来邮件", Contacts);
        item("往来附件", Files);
        if !context {
            item(
                if self.pinned {
                    "取消固定"
                } else {
                    "固定文件夹"
                },
                Pin(!self.pinned),
            );
            if self.pinned {
                item("置顶", PinFirst);
            }
        } else {
            if !r.trash && !r.junk {
                item("归档", Archive);
            } else if !r.restoring {
                item("移回收件箱", Restore);
            }
            if r.trash {
                item("永久删除", Delete);
            } else {
                item("移至回收站", Trash);
            }
        }
        selected
    }
}
