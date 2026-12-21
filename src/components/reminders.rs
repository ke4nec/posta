use super::{Palette, row::mail_summary, rule};
use crate::{
    account::Account,
    outbox::{Error, Result, Store, now},
    platform::Desktop,
    reminders::Reminder,
    settings::Settings,
    zh,
};
use chrono::{
    DateTime, Datelike, FixedOffset, Local, LocalResult, SubsecRound, TimeZone, Timelike, Utc,
};
use cpui::{Date, IconName, Time, Ui};

const PANEL: &str = "reminders";

#[derive(Default)]
struct ReminderTime {
    date: Option<Date>,
    time: Option<Time>,
    instant: Option<DateTime<Utc>>,
}

impl ReminderTime {
    fn in_one_hour() -> DateTime<Utc> {
        // Use the same precision as stored reminders and the two occurrences in the picker.
        Utc::now().trunc_subsecs(0) + chrono::TimeDelta::hours(1)
    }

    // Project the chosen instant into the current zone even while the dialog is open.
    fn refresh(&mut self, zone: &impl TimeZone) {
        if let Some(instant) = self.instant {
            let local = instant.with_timezone(zone);
            self.date = Date::new(local.year(), local.month() as u8, local.day() as u8);
            self.time = Time::new(local.hour() as u8, local.minute() as u8);
        }
    }

    fn choices(&self, zone: &impl TimeZone) -> LocalResult<DateTime<FixedOffset>> {
        let (Some(date), Some(time)) = (self.date, self.time) else {
            return LocalResult::None;
        };
        // Presets and saved reminders keep their seconds until the user edits a field.
        let second = self.instant.map_or(0, |instant| instant.second());
        zone.with_ymd_and_hms(
            date.year(),
            date.month().into(),
            date.day().into(),
            time.hour().into(),
            time.minute().into(),
            second,
        )
        .map(|value| value.fixed_offset())
    }

    fn edit(&mut self, zone: &impl TimeZone, stamp: i64) {
        let previous = self.instant.take();
        self.instant = match self.choices(zone) {
            LocalResult::Single(value) => Some(value.to_utc()),
            LocalResult::Ambiguous(first, second) => {
                // Preserve the selected occurrence when changing only the minute.
                let keep_second = previous.is_some_and(|instant| {
                    let before = instant.with_timezone(zone).fixed_offset();
                    before.date_naive() == second.date_naive()
                        && before.hour() == second.hour()
                        && before.offset() == second.offset()
                });
                let choice = if first.timestamp() <= stamp || keep_second {
                    second
                } else {
                    first
                };
                Some(choice.to_utc())
            }
            LocalResult::None => None,
        };
    }

    fn show_zone(&mut self, ui: &mut Ui<'_>, zone: &impl TimeZone) -> bool {
        match self.choices(zone) {
            LocalResult::Ambiguous(first, second) => {
                ui.text(crate::i18n::label!("reminder-repeated")).text_sm();
                ui.segmented(&mut self.instant)
                    .aria_label(crate::i18n::label!("reminder-repeated"))
                    .small()
                    .w_fill()
                    .children(|s| {
                        for choice in [first, second] {
                            s.item(Some(choice.to_utc()), format!("UTC{}", choice.offset()));
                        }
                    })
            }
            LocalResult::Single(value) => {
                ui.text(format!(
                    "UTC{}　{}",
                    value.offset(),
                    crate::i18n::label!("reminder-local")
                ))
                .muted()
                .text_sm();
                false
            }
            LocalResult::None => {
                ui.text(crate::i18n::label!("reminder-local"))
                    .muted()
                    .text_sm();
                false
            }
        }
    }
}

struct ReminderEditor {
    key: i64,
    subject: String,
    account: String,
    clock: ReminderTime,
    adjusting: bool,
    to_tray: bool,
    error: Option<&'static str>,
}

impl ReminderEditor {
    fn new(db: &Store, key: i64, previous: Option<&Reminder>, settings: &Settings) -> Result<Self> {
        let (account, subject) = db.reminder_mail(key)?;
        let instant = previous.map_or_else(ReminderTime::in_one_hour, |reminder| reminder.instant);
        Ok(Self {
            key,
            account,
            subject,
            clock: ReminderTime {
                instant: Some(instant),
                ..Default::default()
            },
            adjusting: previous.is_some_and(|r| !r.done),
            to_tray: settings.to_tray,
            error: None,
        })
    }

    fn show(
        &mut self,
        ui: &mut Ui<'_>,
        db: &Store,
        accounts: &[Account],
        settings: &mut Settings,
        zone: &impl TimeZone,
    ) -> Result<bool> {
        self.clock.refresh(zone);
        let local = Utc::now().with_timezone(zone);
        let today = Date::new(local.year(), local.month() as u8, local.day() as u8)
            .ok_or(Error::Invalid)?;
        let title = if self.adjusting {
            crate::i18n::label!("adjust-reminder")
        } else {
            crate::i18n::label!("remind-later")
        };
        let confirm = if self.adjusting {
            crate::i18n::label!("confirm-snooze")
        } else {
            crate::i18n::label!("set-reminder")
        };
        let mut submit = false;
        let mut remove = false;
        let mut hour = false;
        let mut edited = false;
        ui.dialog(PANEL).title(title).children(|ui| {
            ui.column().w_fill().gap(10).children(|ui| {
                ui.row().w_fill().gap(10).items_center().children(|ui| {
                    let accent = Palette::for_theme(ui.theme()).accent;
                    ui.icon(IconName::Bell).size(20).text_color(accent);
                    ui.column().w_fill().gap(3).children(|ui| {
                        let subject = if self.subject.is_empty() {
                            crate::i18n::label!("mail-no-subject")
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
                    hour = ui
                        .button(crate::i18n::label!("reminder-hour"))
                        .icon(IconName::Clock)
                        .clicked();
                    if ui
                        .button(crate::i18n::label!("reminder-tomorrow"))
                        .clicked()
                    {
                        self.clock.date = Some(today.add_days(1));
                        self.clock.time = Time::new(9, 0);
                        edited = true;
                    }
                });
                ui.row().w_fill().gap(10).children(|ui| {
                    ui.column().w_fill().children(|ui| {
                        ui.field(crate::i18n::label!("reminder-date"))
                            .children(|ui| {
                                edited |= ui
                                    .date_picker(&mut self.clock.date)
                                    .min(today)
                                    .w_fill()
                                    .changed();
                            });
                    });
                    ui.column().w(182).children(|ui| {
                        ui.field(crate::i18n::label!("reminder-time"))
                            .children(|ui| {
                                edited |= ui.time_input(&mut self.clock.time).w_fill().changed();
                            });
                    });
                });
                if edited {
                    self.clock.edit(zone, now());
                    self.error = None;
                }
                if self.clock.show_zone(ui, zone) {
                    self.error = None;
                }
                if !settings.reminder_intro {
                    ui.alert(crate::i18n::label!("reminder-intro"));
                    ui.checkbox(&mut self.to_tray, crate::i18n::label!("to-tray"));
                }
                if let Some(error) = self.error {
                    ui.alert(error).danger();
                }
                rule(ui);
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    if self.adjusting {
                        remove = ui
                            .button(crate::i18n::label!("cancel-reminder"))
                            .ghost()
                            .clicked();
                    }
                    ui.spacer();
                    if ui.button(crate::i18n::label!("cancel")).clicked() {
                        ui.close_dialog(PANEL);
                    }
                    submit = ui.button(confirm).primary().clicked();
                });
            });
        });
        if hour {
            self.clock.instant = Some(ReminderTime::in_one_hour());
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
        match self.clock.instant {
            Some(due) if due.timestamp() > stamp => {
                db.schedule(self.key, due.timestamp(), stamp)?;
                if !settings.reminder_intro {
                    settings.to_tray = self.to_tray;
                    settings.reminder_intro = true;
                }
                return Ok(true);
            }
            Some(_) => self.error = Some(crate::i18n::label!("reminder-past")),
            None => self.error = Some(crate::i18n::label!("reminder-invalid")),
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
    // Windows queues clicks independently of removing a toast. Keep the exact
    // deadlines for each notification until one of its members changes.
    notices: std::collections::HashMap<String, Vec<(i64, i64)>>,
    filter: String,
    editor: Option<ReminderEditor>,
}

impl Center {
    fn dismiss_notices(&mut self, desktop: Option<&Desktop>, changed: impl Fn(i64) -> bool) {
        self.notices.retain(|token, members| {
            let valid = members.iter().all(|&(key, due)| {
                !changed(key)
                    && self
                        .due
                        .get(&key)
                        .is_some_and(|r| r.notified && r.due() == due)
            });
            if !valid && let Some(desktop) = desktop {
                desktop.remove_toast(token);
            }
            valid
        });
    }

    pub fn clear_notices(&mut self, desktop: Option<&Desktop>) {
        self.dismiss_notices(desktop, |_| true);
    }

    pub fn remove_account(&mut self, account: &str, desktop: Option<&Desktop>) {
        self.due.retain(|_, reminder| reminder.account != account);
        self.dismiss_notices(desktop, |_| false);
        self.open = false;
        self.focus = None;
        self.filter.clear();
        self.editor = None;
    }

    pub fn notice(&self, token: &str) -> Option<&[(i64, i64)]> {
        self.notices.get(token).map(Vec::as_slice)
    }

    pub fn poll_due(
        &mut self,
        store: &mut Store,
        stamp: i64,
        notify: bool,
        desktop: Option<&Desktop>,
    ) -> Result<Option<(String, Vec<Reminder>)>> {
        let claimed = store.claim_reminders(stamp)?;
        self.load_due(store, stamp)?;
        // A cancelled reminder can be recreated with the same key and deadline.
        let keys: std::collections::HashSet<_> = claimed.iter().map(|r| r.key).collect();
        self.dismiss_notices(desktop, |key| keys.contains(&key));
        if !notify || claimed.is_empty() {
            return Ok(None);
        }
        let token = format!("due/{}", uuid::Uuid::new_v4());
        let members = claimed.iter().map(|r| (r.key, r.due())).collect();
        self.notices.insert(token.clone(), members);
        Ok(Some((token, claimed)))
    }

    fn load_due(&mut self, store: &Store, stamp: i64) -> Result<()> {
        self.due = store
            .reminders()?
            .into_iter()
            .filter(|r| !r.done && !r.paused && r.due() <= stamp)
            .map(|r| (r.key, r))
            .collect();
        Ok(())
    }

    pub fn refresh_due(
        &mut self,
        store: &Store,
        stamp: i64,
        desktop: Option<&Desktop>,
    ) -> Result<()> {
        self.load_due(store, stamp)?;
        self.dismiss_notices(desktop, |_| false);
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
    ) -> Result<(Option<i64>, Option<i64>)> {
        if std::mem::take(&mut self.open) {
            self.filter.clear();
            self.editor = None;
            ui.open_dialog(PANEL);
        }
        if !ui.is_dialog_open(PANEL) {
            self.editor = None;
            return Ok((None, None));
        }
        let reminders = db.reminders()?;
        if let Some(target) = self.focus.take() {
            let previous = reminders.iter().find(|r| r.key == target);
            self.editor = Some(ReminderEditor::new(db, target, previous, settings)?);
        }
        let mut changed = None;
        let mut jump = None;
        if let Some(editor) = &mut self.editor {
            if editor.show(ui, db, accounts, settings, &Local)? {
                changed = Some((editor.key, editor.key));
                self.editor = None;
            }
        } else {
            let stamp = now();
            let day = Local::now().date_naive();
            let mut finish = None;
            let mut link = None;
            let mut edit = None;
            ui.sheet(PANEL)
                .side(cpui::Side::Right)
                .size(438)
                .title(crate::i18n::label!("reminders"))
                .children(|ui| {
                    ui.scroll().fill().gap(6).children(|ui| {
                        if accounts.len() > 1 {
                            if ui
                                .button(crate::i18n::label!("all-accounts"))
                                .ghost()
                                .small()
                                .clicked()
                            {
                                self.filter.clear();
                            }
                            for a in accounts {
                                if ui.button(a.short_name(accounts)).small().ghost().clicked() {
                                    self.filter = a.id.clone();
                                }
                            }
                        }
                        for (index, title) in zh::reminder_groups().iter().enumerate() {
                            let group = |r: &&Reminder| {
                                let section = if r.done {
                                    3
                                } else if r.paused {
                                    4
                                } else if r.due() <= stamp {
                                    0
                                } else if r.instant.with_timezone(&Local).date_naive() == day {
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
                                    mail_summary(
                                        ui,
                                        account_name(accounts, &r.account),
                                        &r.display(),
                                        zh::subject(&r.subject),
                                        r.unread,
                                    );
                                    if r.missing {
                                        ui.text(crate::i18n::label!("missing-mail")).text_sm();
                                        if let Some(target) = key
                                            && ui
                                                .button(crate::i18n::label!("relink-mail"))
                                                .small()
                                                .clicked()
                                        {
                                            link = Some((r.key, target));
                                        }
                                    }
                                    ui.row().w_fill().gap(5).children(|ui| {
                                        if !r.missing
                                            && ui
                                                .button(crate::i18n::label!("locate-mail"))
                                                .ghost()
                                                .small()
                                                .clicked()
                                        {
                                            jump = Some(r.key);
                                        }
                                        if !r.paused
                                            && ui
                                                .button(if r.done {
                                                    crate::i18n::label!("repeat-reminder")
                                                } else {
                                                    crate::i18n::label!("snooze")
                                                })
                                                .small()
                                                .clicked()
                                        {
                                            edit = Some(r.key);
                                        }
                                        if !r.done
                                            && ui
                                                .button(crate::i18n::label!("complete"))
                                                .small()
                                                .clicked()
                                        {
                                            finish = Some((r.key, true));
                                        }
                                        if ui
                                            .button(crate::i18n::label!("cancel-reminder"))
                                            .ghost()
                                            .small()
                                            .clicked()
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
                            ui.text(crate::i18n::label!("empty-reminders"))
                                .text_sm()
                                .muted();
                        }
                    });
                    if ui
                        .button(crate::i18n::label!("close-reminders"))
                        .w_fill()
                        .clicked()
                    {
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
                changed = Some((key, key));
            }
            if let Some((key, target)) = link {
                db.relink(key, target)?;
                changed = Some((key, target));
            }
        }
        let refresh = changed.map(|(notice_key, mail_key)| {
            ui.request_repaint();
            self.dismiss_notices(desktop, |member| member == notice_key);
            mail_key
        });
        Ok((refresh, jump))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::{America::New_York, Asia::Shanghai};

    #[test]
    fn a_custom_time_keeps_its_instant_when_the_time_zone_changes() {
        let mut clock = ReminderTime {
            date: Date::new(2030, 6, 15),
            time: Time::new(9, 15),
            ..Default::default()
        };
        clock.edit(&Shanghai, 0);
        clock.refresh(&New_York);
        assert_eq!(clock.date, Date::new(2030, 6, 14));
        assert_eq!(clock.time, Time::new(21, 15));
        assert_eq!(clock.instant.unwrap().timestamp(), 1_907_716_500);

        clock.time = Time::new(22, 0);
        clock.edit(&New_York, 0);
        clock.refresh(&Shanghai);
        assert_eq!(clock.date, Date::new(2030, 6, 15));
        assert_eq!(clock.time, Time::new(10, 0));
    }

    #[test]
    fn skipped_minutes_clear_the_old_choice_and_repeated_minutes_offer_both_offsets() {
        let mut clock = ReminderTime {
            date: Date::new(2026, 3, 8),
            time: Time::new(2, 30),
            instant: Some(Utc.with_ymd_and_hms(2026, 3, 8, 6, 30, 42).unwrap()),
        };
        clock.edit(&New_York, 0);
        assert!(clock.instant.is_none());

        clock.date = Date::new(2026, 11, 1);
        clock.time = Time::new(1, 30);
        clock.edit(&New_York, 0);
        let LocalResult::Ambiguous(first, second) = clock.choices(&New_York) else {
            panic!("expected both occurrences of 01:30");
        };
        assert_eq!(
            first.to_utc(),
            Utc.with_ymd_and_hms(2026, 11, 1, 5, 30, 0).unwrap()
        );
        assert_eq!(
            second.to_utc(),
            Utc.with_ymd_and_hms(2026, 11, 1, 6, 30, 0).unwrap()
        );
        assert_eq!(clock.instant, Some(first.to_utc()));
        clock.edit(&New_York, first.timestamp());
        assert_eq!(clock.instant, Some(second.to_utc()));
        clock.refresh(&New_York);
        assert_eq!(clock.time, Time::new(1, 30));
        clock.time = Time::new(1, 31);
        clock.edit(&New_York, 0);
        assert_eq!(clock.instant.unwrap().hour(), 6);
        clock.refresh(&Shanghai);
        assert_eq!(clock.time, Time::new(14, 31));
    }

    #[test]
    fn selecting_the_repeated_hour_saves_and_delivers_only_that_instant() {
        use cpui_test::{Harness, Role, Setup};

        struct Dialog {
            db: Store,
            editor: ReminderEditor,
            settings: Settings,
            saved: bool,
        }
        impl cpui::App for Dialog {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if !self.saved {
                    ui.open_dialog(PANEL);
                    self.saved = self
                        .editor
                        .show(ui, &self.db, &[], &mut self.settings, &New_York)
                        .unwrap();
                }
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let db = Store::open(dir.path()).unwrap();
        db.0.execute_batch(
            "INSERT INTO folders VALUES('a','INBOX',1);
             INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
             VALUES('a','INBOX',1,1,1,'A','','发票','',1,0,0);",
        ).unwrap();
        let settings = Settings::default();
        let mut editor = ReminderEditor::new(&db, 1, None, &settings).unwrap();
        assert_eq!(editor.clock.instant.unwrap().nanosecond(), 0);
        let first = Utc.with_ymd_and_hms(2099, 11, 1, 5, 30, 42).unwrap();
        editor.clock.instant = Some(first);
        let mut h = Harness::with(
            Setup::new()
                .size(480, 600)
                .fonts(crate::app::options().fonts)
                .theme(Palette::theme(true)),
            Dialog {
                db,
                editor,
                settings,
                saved: false,
            },
        );
        h.ctx.set_locale(cpui::Locale::zh_cn());
        h.settle();
        for (offset, seconds) in [("UTC-05:00", 3600), ("UTC-04:00", 0), ("UTC-05:00", 3600)] {
            h.click(Role::RadioButton, offset);
            h.settle();
            let chosen = h.app.editor.clock.instant.unwrap();
            assert_eq!(chosen.timestamp(), first.timestamp() + seconds);
            assert_eq!(
                crate::reminders::display_time(chosen, &New_York),
                format!("2099-11-01 01:30 {offset}")
            );
        }
        assert!(h.app.db.reminders().unwrap().is_empty());
        h.click(Role::Button, zh::SET_REMINDER);
        h.settle();
        assert!(h.app.saved);
        drop(h);

        let mut db = Store::open(dir.path()).unwrap();
        assert!(db.claim_reminders(first.timestamp()).unwrap().is_empty());
        let second = first.timestamp() + 3600;
        let due = db.claim_reminders(second).unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].due(), second);
        assert!(db.claim_reminders(second + 1).unwrap().is_empty());
    }
}
