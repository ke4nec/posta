use super::{Palette, rule};
use crate::{
    account::Account,
    outbox::{Error, Result, Store, now},
    platform::Desktop,
    reminders::Reminder,
    settings::Settings,
    zh,
};
use chrono::{Datelike, Timelike};
use cpui::{Date, IconName, Time, Ui};

const PANEL: &str = "reminders";

struct ReminderEditor {
    key: i64,
    subject: String,
    account: String,
    date: Option<Date>,
    time: Option<Time>,
    // Preserve seconds and the exact instant across a clock change until a field is edited.
    preset: Option<i64>,
    adjusting: bool,
    to_tray: bool,
    error: Option<&'static str>,
}

impl ReminderEditor {
    fn new(db: &Store, key: i64, previous: Option<&Reminder>, settings: &Settings) -> Result<Self> {
        let (account, subject) = db.reminder_mail(key)?;
        let stamp = previous.map_or_else(|| now() + 3600, |r| r.due);
        Ok(Self {
            key,
            account,
            subject,
            date: None,
            time: None,
            preset: Some(stamp),
            adjusting: previous.is_some_and(|r| !r.done),
            to_tray: settings.to_tray,
            error: None,
        })
    }

    fn update_clock(&mut self, db: &Store) -> Result<String> {
        let stamp = match self.trigger(db) {
            Ok(stamp) => stamp,
            Err(Error::Invalid) => {
                return Ok(zh::REMINDER_LOCAL.to_owned());
            }
            Err(error) => return Err(error),
        };
        let local = db.reminder_local_time(stamp)?;
        if self.preset.is_some() {
            self.date = Date::new(local.year(), local.month() as u8, local.day() as u8);
            self.time = Time::new(local.hour() as u8, local.minute() as u8);
        }
        let offset = (local.and_utc().timestamp() - stamp) / 60;
        let sign = if offset < 0 { '-' } else { '+' };
        Ok(format!(
            "UTC{sign}{:02}:{:02}　{}",
            offset.abs() / 60,
            offset.abs() % 60,
            zh::REMINDER_LOCAL
        ))
    }

    fn trigger(&self, db: &Store) -> Result<i64> {
        if let Some(stamp) = self.preset {
            return Ok(stamp);
        }
        let (Some(date), Some(time)) = (self.date, self.time) else {
            return Err(Error::Invalid);
        };
        db.when_local(&format!("{date} {time}"))
    }

    fn show(
        &mut self,
        ui: &mut Ui<'_>,
        db: &Store,
        accounts: &[Account],
        settings: &mut Settings,
    ) -> Result<bool> {
        let zone = self.update_clock(db)?;
        let today = db.reminder_local_time(now())?;
        let today = Date::new(today.year(), today.month() as u8, today.day() as u8)
            .ok_or(Error::Invalid)?;
        let title = if self.adjusting {
            zh::ADJUST_REMINDER
        } else {
            zh::REMIND_LATER
        };
        let confirm = if self.adjusting {
            zh::CONFIRM_SNOOZE
        } else {
            zh::SET_REMINDER
        };
        let mut submit = false;
        let mut remove = false;
        let mut hour = false;
        let mut edited = false;
        ui.dialog(PANEL).title(title).children(|ui| {
            ui.column().w_fill().gap(12).children(|ui| {
                ui.row().w_fill().gap(10).items_center().children(|ui| {
                    let accent = Palette::for_theme(ui.theme()).accent;
                    ui.icon(IconName::Bell).size(20).text_color(accent);
                    ui.column().w_fill().gap(3).children(|ui| {
                        let subject = if self.subject.is_empty() {
                            zh::UNTITLED
                        } else {
                            &self.subject
                        };
                        ui.text(subject).font_semibold().w_fill().truncate();
                        ui.text(account_name(accounts, &self.account))
                            .w_fill()
                            .truncate()
                            .muted()
                            .text_sm();
                    });
                });
                ui.row().w_fill().gap(6).children(|ui| {
                    hour = ui.button(zh::REMINDER_HOUR).icon(IconName::Clock).clicked();
                    if ui.button(zh::REMINDER_TOMORROW).clicked() {
                        self.date = Some(today.add_days(1));
                        self.time = Time::new(9, 0);
                        edited = true;
                    }
                });
                ui.row().w_fill().gap(12).children(|ui| {
                    ui.column().w_fill().children(|ui| {
                        ui.field(zh::REMINDER_DATE).children(|ui| {
                            edited |= ui.date_picker(&mut self.date).min(today).w_fill().changed();
                        });
                    });
                    ui.column().w(182).children(|ui| {
                        ui.field(zh::REMINDER_TIME).children(|ui| {
                            edited |= ui.time_input(&mut self.time).w_fill().changed();
                        });
                    });
                });
                if edited {
                    self.preset = None;
                    self.error = None;
                }
                ui.text(zone).muted().text_sm();
                if !settings.reminder_intro {
                    ui.alert(zh::REMINDER_INTRO);
                    ui.checkbox(&mut self.to_tray, zh::TO_TRAY);
                }
                if let Some(error) = self.error {
                    ui.alert(error).danger();
                }
                rule(ui);
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    if self.adjusting {
                        remove = ui.button(zh::CANCEL_REMINDER).ghost().clicked();
                    }
                    ui.spacer();
                    if ui.button(zh::CANCEL).clicked() {
                        ui.close_dialog(PANEL);
                    }
                    submit = ui.button(confirm).primary().clicked();
                });
            });
        });
        if hour {
            self.preset = Some(now() + 3600);
            self.error = None;
            ui.request_repaint();
        }
        if remove {
            db.finish_reminder(self.key, false)?;
            return Ok(true);
        }
        if !submit {
            return Ok(false);
        }
        let stamp = now();
        match self.trigger(db) {
            Ok(due) if due > stamp => {
                db.schedule(self.key, due, stamp)?;
                if !settings.reminder_intro {
                    settings.to_tray = self.to_tray;
                    settings.reminder_intro = true;
                }
                return Ok(true);
            }
            Ok(_) => self.error = Some(zh::REMINDER_PAST),
            Err(Error::Invalid) => self.error = Some(zh::REMINDER_INVALID),
            Err(error) => return Err(error),
        }
        ui.request_repaint();
        Ok(false)
    }
}

fn account_name<'a>(accounts: &'a [Account], id: &str) -> &'a str {
    accounts
        .iter()
        .find(|a| a.id == id)
        .map(|a| a.short_name(accounts))
        .unwrap_or_default()
}

#[derive(Default)]
pub struct Center {
    pub open: bool,
    pub focus: Option<i64>,
    pub due: std::collections::HashMap<i64, Reminder>,
    filter: String,
    editor: Option<ReminderEditor>,
}

impl Center {
    pub fn refresh_due(
        &mut self,
        store: &Store,
        stamp: i64,
        desktop: Option<&Desktop>,
    ) -> Result<()> {
        let active = store
            .reminders()?
            .into_iter()
            .filter(|r| !r.done && !r.paused && r.due <= stamp)
            .map(|r| (r.key, r))
            .collect::<std::collections::HashMap<_, _>>();
        if let Some(desktop) = desktop {
            let mut stale = self
                .due
                .values()
                .filter(|old| active.get(&old.key).is_none_or(|r| r.due != old.due))
                .peekable();
            if stale.peek().is_some() {
                desktop.remove_toast("due");
            }
            for reminder in stale {
                desktop.remove_toast(&reminder.token());
            }
        }
        self.due = active;
        Ok(())
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        db: &mut Store,
        accounts: &[Account],
        key: Option<i64>,
        settings: &mut Settings,
        desktop: Option<&Desktop>,
    ) -> Result<(bool, Option<i64>)> {
        if std::mem::take(&mut self.open) {
            self.filter.clear();
            self.editor = None;
            ui.open_dialog(PANEL);
        }
        if !ui.is_dialog_open(PANEL) {
            self.editor = None;
            return Ok((false, None));
        }
        let reminders = db.reminders()?;
        if let Some(target) = self.focus.take() {
            let previous = reminders.iter().find(|r| r.key == target);
            self.editor = Some(ReminderEditor::new(db, target, previous, settings)?);
        }
        let mut changed = None;
        let mut jump = None;
        if let Some(editor) = &mut self.editor {
            if editor.show(ui, db, accounts, settings)? {
                changed = Some(editor.key);
                self.editor = None;
            }
        } else {
            let stamp = now();
            let day = db.reminder_local_time(stamp)?.date().to_string();
            let mut finish = None;
            let mut link = None;
            let mut edit = None;
            ui.sheet(PANEL)
                .side(cpui::Side::Right)
                .size(438)
                .title(zh::REMINDERS)
                .children(|ui| {
                    ui.scroll().fill().gap(8).children(|ui| {
                        if accounts.len() > 1 {
                            if ui.button(zh::ALL_ACCOUNTS).ghost().small().clicked() {
                                self.filter.clear();
                            }
                            for a in accounts {
                                if ui.button(a.short_name(accounts)).small().ghost().clicked() {
                                    self.filter = a.id.clone();
                                }
                            }
                        }
                        for (index, title) in zh::REMINDER_GROUPS.iter().enumerate() {
                            let group = |r: &&Reminder| {
                                let section = if r.done {
                                    3
                                } else if r.paused {
                                    4
                                } else if r.due <= stamp {
                                    0
                                } else if r.display.starts_with(&day) {
                                    1
                                } else {
                                    2
                                };
                                (self.filter.is_empty() || self.filter == r.account)
                                    && section == index
                            };
                            if !reminders.iter().any(|r| group(&r)) {
                                continue;
                            }
                            ui.text(title).font_semibold();
                            for r in reminders.iter().filter(group) {
                                ui.key(r.key, |ui| {
                                    let label = account_name(accounts, &r.account);
                                    ui.text(format!("{} · {}", label, r.display))
                                        .muted()
                                        .text_sm();
                                    ui.text(&r.subject).w_fill().truncate();
                                    if r.missing {
                                        ui.text(zh::MISSING_MAIL).text_sm();
                                        if let Some(target) = key
                                            && ui.button(zh::RELINK_MAIL).small().clicked()
                                        {
                                            link = Some((r.key, target));
                                        }
                                    }
                                    ui.row().w_fill().gap(5).children(|ui| {
                                        if !r.missing
                                            && ui.button(zh::LOCATE_MAIL).ghost().small().clicked()
                                        {
                                            jump = Some(r.key);
                                        }
                                        if !r.paused
                                            && ui
                                                .button(if r.done {
                                                    zh::REPEAT_REMINDER
                                                } else {
                                                    zh::SNOOZE
                                                })
                                                .small()
                                                .clicked()
                                        {
                                            edit = Some(r.key);
                                        }
                                        if !r.done && ui.button(zh::COMPLETE).small().clicked() {
                                            finish = Some((r.key, true));
                                        }
                                        if ui.button(zh::CANCEL_REMINDER).ghost().small().clicked()
                                        {
                                            finish = Some((r.key, false));
                                        }
                                    });
                                });
                            }
                        }
                        if !reminders
                            .iter()
                            .any(|r| self.filter.is_empty() || r.account == self.filter)
                        {
                            ui.text(zh::EMPTY_REMINDERS).text_sm().muted();
                        }
                    });
                    if ui.button(zh::CLOSE_REMINDERS).w_fill().clicked() {
                        ui.close_dialog(PANEL);
                    }
                });
            if jump.is_some() {
                ui.close_dialog(PANEL);
            }
            if let Some(target) = edit {
                self.focus = Some(target);
                ui.request_repaint();
            }
            if let Some((key, done)) = finish {
                db.finish_reminder(key, done)?;
                changed = Some(key);
            }
            if let Some((key, target)) = link {
                db.relink(key, target)?;
                changed = Some(key);
            }
        }
        if let Some(key) = changed {
            ui.request_repaint();
            if let Some(desktop) = desktop
                && let Some(r) = reminders.iter().find(|r| r.key == key)
            {
                desktop.remove_toast(&r.token());
                desktop.remove_toast("due");
            }
        }
        Ok((changed.is_some(), jump))
    }
}
