use crate::{
    account::Account,
    outbox::{Result, Store, now},
    platform::Desktop,
    reminders::Reminder,
    settings::Settings,
};
use cpui::Ui;

#[derive(Default)]
pub struct Center {
    pub open: bool,
    pub focus: Option<i64>,
    pub due: std::collections::HashMap<i64, Reminder>,
    date: String,
    filter: String,
    error: String,
    target: Option<i64>,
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
        let opening = self.open;
        if opening {
            ui.open_dialog("reminders");
            self.open = false;
            self.target = self.focus.take();
            self.error.clear();
            self.date.clear();
        }
        if !ui.is_dialog_open("reminders") {
            return Ok((false, None));
        }
        let stamp = now();
        let tomorrow = db.tomorrow()?;
        let day: String =
            db.0.query_row("SELECT date('now','localtime')", [], |r| r.get(0))?;
        let reminders = db.reminders()?;
        if opening {
            self.filter.clear();
            if let Some(key) = self.target
                && let Some(reminder) = reminders.iter().find(|r| r.key == key)
            {
                self.date.clone_from(&reminder.display);
            }
        }
        let mut schedule = None;
        let mut finish = None;
        let mut link = None;
        let mut jump = None;
        ui.sheet("reminders")
            .side(cpui::Side::Right)
            .size(438)
            .title("提醒")
            .children(|ui| {
                ui.scroll().fill().gap(8).children(|ui| {
                    if let Some(target) = self.target {
                        ui.text("稍后提醒").font_semibold();
                        if !settings.reminder_intro {
                            ui.text("彻底退出后，错过的提醒会在下次启动时补发。")
                                .text_sm()
                                .muted();
                            ui.checkbox(&mut settings.to_tray, "关闭窗口时驻留托盘");
                        }
                        ui.row().w_fill().gap(6).children(|ui| {
                            if ui.button("1 小时后").small().clicked() {
                                schedule = Some((target, stamp + 3600));
                            }
                            if ui.button("明天 09:00").small().clicked() {
                                schedule = Some((target, tomorrow));
                            }
                        });
                        ui.row().w_fill().gap(6).children(|ui| {
                            ui.text_input(&mut self.date)
                                .aria_label("提醒时间")
                                .placeholder("YYYY-MM-DD HH:MM")
                                .w_fill();
                            if ui.button("设置提醒").primary().clicked() {
                                match db.when_local(self.date.trim()) {
                                    Ok(t) => schedule = Some((target, t)),
                                    Err(_) => self.error = "请填写有效的本地日期和时间".into(),
                                }
                            }
                        });
                    }
                    if !self.error.is_empty() {
                        ui.text(&self.error).text_sm();
                    }
                    if accounts.len() > 1 {
                        if ui.button("全部账户").ghost().small().clicked() {
                            self.filter.clear();
                        }
                        for a in accounts {
                            if ui.button(a.short_name(accounts)).small().ghost().clicked() {
                                self.filter = a.id.clone();
                            }
                        }
                    }
                    for (index, title) in ["已到期", "今日稍后", "以后", "已完成", "已暂停"]
                        .iter()
                        .enumerate()
                    {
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
                            (self.filter.is_empty() || self.filter == r.account) && section == index
                        };
                        if !reminders.iter().any(|r| group(&r)) {
                            continue;
                        }
                        ui.text(title).font_semibold();
                        for r in reminders.iter().filter(group) {
                            ui.key(r.key, |ui| {
                                let label = accounts
                                    .iter()
                                    .find(|a| a.id == r.account)
                                    .map(|a| a.short_name(accounts))
                                    .unwrap_or_default();
                                ui.text(format!("{} · {}", label, r.display))
                                    .muted()
                                    .text_sm();
                                ui.text(&r.subject).w_fill().truncate();
                                if r.missing {
                                    ui.text("原邮件待定位").text_sm();
                                    if let Some(target) = key
                                        && ui.button("关联到当前选中的同账户邮件").small().clicked()
                                    {
                                        link = Some((r.key, target));
                                    }
                                }
                                ui.row().w_fill().gap(5).children(|ui| {
                                    if !r.missing && ui.button("定位原信").ghost().small().clicked()
                                    {
                                        jump = Some(r.key);
                                    }
                                    if !r.paused
                                        && ui
                                            .button(if r.done {
                                                "重新提醒"
                                            } else {
                                                crate::zh::SNOOZE
                                            })
                                            .small()
                                            .clicked()
                                    {
                                        self.target = Some(r.key);
                                        self.date.clone_from(&r.display);
                                    }
                                    if !r.done && ui.button(crate::zh::COMPLETE).small().clicked() {
                                        finish = Some((r.key, true));
                                    }
                                    if ui.button("取消提醒").ghost().small().clicked() {
                                        finish = Some((r.key, false));
                                    }
                                });
                            });
                        }
                    }
                    if reminders.is_empty() {
                        ui.text("暂无提醒").text_sm().muted();
                    }
                });
                if ui.button("关闭提醒").w_fill().clicked() {
                    ui.close_dialog("reminders");
                }
            });
        if jump.is_some() {
            ui.close_dialog("reminders");
        }
        let mut changed = None;
        if let Some((key, due)) = schedule {
            if due <= stamp {
                self.error = "提醒时间必须晚于现在".into();
            } else {
                db.schedule(key, due, stamp)?;
                self.target = None;
                settings.reminder_intro = true;
                changed = Some(key);
            }
        }
        if let Some((key, done)) = finish {
            db.finish_reminder(key, done)?;
            changed = Some(key);
            self.target = None;
        }
        if let Some((key, target)) = link {
            db.relink(key, target)?;
            changed = Some(key);
        }
        if let Some(key) = changed {
            self.error.clear();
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
