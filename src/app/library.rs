use super::{
    Inbox, Posta,
    inbox::{Filter, Folder},
};
use crate::{account::Account, catalog::Criteria, components::reader::Reader};
use cpui::Ui;

impl Inbox {
    pub fn view_id(&self, accounts: &[Account]) -> String {
        if let Some(id) = self.library.smart {
            return format!("search:{id}");
        }
        match self.folder {
            Folder::Inbox => "inbox".into(),
            Folder::Starred => "starred".into(),
            Folder::Account(i) => format!("account:{}", accounts[i].id),
            Folder::Server(i) => format!("folder:{}:{}", self.folders[i].0, self.folders[i].1),
        }
    }
    pub fn scope_current(&mut self, accounts: &[Account]) {
        let c = &mut self.library.criteria;
        match self.folder {
            Folder::Inbox => c.folder = Some("INBOX".into()),
            Folder::Account(i) => {
                c.folder = Some("INBOX".into());
                c.accounts = vec![accounts[i].id.clone()];
            }
            Folder::Server(i) => {
                c.folder = Some(self.folders[i].1.clone());
                c.accounts = vec![self.folders[i].0.clone()];
            }
            Folder::Starred => c.star = 1,
        }
    }
    fn unread_from(&self, start: usize) -> Option<usize> {
        self.visible
            .iter()
            .enumerate()
            .skip(start)
            .find(|(_, id)| self.headers[**id].unread)
            .map(|(row, _)| row)
    }
}
impl Posta {
    pub(super) fn library(&mut self, ui: &mut Ui<'_>) {
        let (Some(live), Some(inbox)) = (&mut self.live, &mut self.inbox) else {
            return;
        };
        if live.queue.is_some() || self.local.is_some() || live.accounts.is_empty() {
            return;
        }
        let key = inbox.key();
        let mut refresh = false;
        let mut jump = None;
        let mut show_tags = false;
        let mut contact = None;
        let mut choose_contact = false;
        let selected = inbox
            .selected
            .map(|i| &inbox.records[inbox.headers[i].sample]);
        let palette = crate::components::Palette::new(ui.theme().is_dark());
        let lib = &mut inbox.library;
        lib.schedule_unread(ui);
        ui.row()
            .w_fill()
            .px(12)
            .gap(4)
            .items_center()
            .children(|ui| {
                if ui.button("标签与优先级").ghost().small().clicked() {
                    show_tags = true;
                }
                if let Some(r) = selected {
                    if !r.trash && !r.junk && ui.button("稍后提醒").ghost().small().clicked() {
                        self.center.focus = Some(r.key);
                        self.center.open = true;
                        ui.request_repaint();
                    }
                    if ui.button("往来邮件").ghost().small().clicked() {
                        choose_contact = true;
                    }
                    let pinned = lib
                        .catalog
                        .pins
                        .iter()
                        .any(|(a, n)| *a == r.account && *n == r.folder);
                    if ui
                        .button(if pinned {
                            "取消固定"
                        } else {
                            "固定文件夹"
                        })
                        .small()
                        .ghost()
                        .clicked()
                    {
                        if let Err(e) = live.store.pin(&r.account, &r.folder, !pinned) {
                            self.message = Some(e.message());
                        } else {
                            live.reload = true;
                        }
                    }
                    if pinned && ui.button("置顶").small().ghost().clicked() {
                        if let Err(e) = live.store.reorder(None, Some((&r.account, &r.folder))) {
                            self.message = Some(e.message());
                        } else {
                            live.reload = true;
                        }
                    }
                    for t in lib
                        .catalog
                        .tags
                        .iter()
                        .filter(|t| r.tags.contains(&t.id))
                        .take(3)
                    {
                        ui.text(&t.name)
                            .text_sm()
                            .text_color(palette.accounts[t.color % 3]);
                    }
                    if r.priority != 0 {
                        ui.text(if r.priority > 0 {
                            "高优先级"
                        } else {
                            "低优先级"
                        })
                        .text_sm();
                    }
                }
            });
        if choose_contact {
            ui.open_dialog("choose-contact");
        }
        if let Some(r) = selected {
            ui.sheet("choose-contact")
                .side(cpui::Side::Right)
                .size(385)
                .title("往来邮件")
                .children(|ui| {
                    ui.scroll().fill().gap(6).children(|ui| {
                        let mut seen = std::collections::HashSet::new();
                        for address in [&r.address, &r.to, &r.cc]
                            .into_iter()
                            .flat_map(|line| line.split(','))
                            .map(str::trim)
                        {
                            if !address.is_empty()
                                && seen.insert(address.to_lowercase())
                                && ui.button(address).ghost().w_fill().clicked()
                            {
                                contact = Some((r.account.clone(), address.to_owned()));
                                ui.close_dialog("choose-contact");
                            }
                        }
                    });
                });
        }
        if let Some((id, address)) = contact {
            lib.return_to = Some((key, self.top));
            lib.start(
                Criteria {
                    accounts: vec![id],
                    contact: address,
                    ..Default::default()
                },
                &mut inbox.query,
            );
            refresh = true;
        }
        if show_tags {
            lib.tags_open = true;
            ui.open_dialog("tags");
        }
        if lib.tags_open {
            let keys = if live.actions.selecting {
                live.actions.keys.clone()
            } else {
                key.into_iter().collect()
            };
            if let Err(e) = lib.tags(ui, &mut live.store, &inbox.records, &keys) {
                self.message = Some(e.message());
            }
            lib.tags_open = ui.is_dialog_open("tags");
            live.reload |= std::mem::take(&mut lib.needs_reload);
        }
        if lib.active() || !inbox.query.is_empty() {
            ui.row()
                .w_fill()
                .items_center()
                .px(12)
                .gap(5)
                .children(|ui| {
                    if ui.button("返回列表").small().ghost().clicked() {
                        lib.restore = true;
                    }
                    if ui
                        .button(if lib.smart.is_some() {
                            "编辑条件"
                        } else {
                            "保存搜索"
                        })
                        .small()
                        .clicked()
                    {
                        lib.advanced = true;
                    }
                    if !lib.criteria.contact.is_empty() {
                        if ui.button("全部账户").small().clicked() {
                            lib.criteria.accounts.clear();
                            refresh = true;
                        }
                        if ui.button("往来附件").small().clicked() {
                            lib.files_open = true;
                            lib.chosen.clear();
                            ui.open_dialog("contact-files");
                        }
                    }
                    if lib.invalid {
                        ui.text("条件已失效，请编辑范围或标签").text_sm();
                    } else {
                        let cached = inbox.records.iter().filter(|r| r.cached).count();
                        let incomplete = cached < inbox.records.len()
                            || live.accounts.iter().any(|a| !a.pop && a.days != 0);
                        if incomplete && inbox.visible.is_empty() {
                            ui.text("本机无匹配，正文或历史尚未补齐").muted().text_sm();
                        }
                        ui.text(format!(
                            "本机索引 · {} 封 · 正文 {cached}/{}",
                            inbox.visible.len(),
                            inbox.records.len()
                        ))
                        .w_fill()
                        .truncate()
                        .text_sm()
                        .muted();
                        if ui.button("补同步").small().ghost().clicked() {
                            lib.backfill = true;
                        }
                    }
                });
        }
        if lib.active() {
            let c = &mut lib.criteria;
            ui.row()
                .w_fill()
                .px(12)
                .gap(4)
                .items_center()
                .children(|ui| {
                    if c.month && ui.button("本月 ×").small().ghost().clicked() {
                        c.month = false;
                        refresh = true;
                    }
                    if c.attachment != 0
                        && ui
                            .button(if c.attachment == 1 {
                                "有附件 ×"
                            } else {
                                "无附件 ×"
                            })
                            .small()
                            .ghost()
                            .clicked()
                    {
                        c.attachment = 0;
                        refresh = true;
                    }
                    let mut remove = None;
                    for tag in &lib.catalog.tags {
                        if c.tags.contains(&tag.id)
                            && ui
                                .button(format!("{} ×", tag.name))
                                .small()
                                .ghost()
                                .clicked()
                        {
                            remove = Some(tag.id);
                        }
                    }
                    if let Some(id) = remove {
                        c.tags.retain(|t| *t != id);
                        refresh = true;
                    }
                });
        }
        if lib.files_open {
            jump = lib.files(ui, &live.root, &inbox.records, &live.accounts);
            lib.files_open = ui.is_dialog_open("contact-files");
        }
        if lib.advanced {
            lib.advanced = false;
            lib.editing = lib.criteria.clone();
            if !lib.active() {
                match inbox.folder {
                    Folder::Inbox => lib.editing.folder = Some("INBOX".into()),
                    Folder::Account(i) => {
                        lib.editing.accounts = vec![live.accounts[i].id.clone()];
                        lib.editing.folder = Some("INBOX".into());
                    }
                    Folder::Server(i) => {
                        lib.editing.accounts = vec![inbox.folders[i].0.clone()];
                        lib.editing.folder = Some(inbox.folders[i].1.clone());
                    }
                    Folder::Starred => lib.editing.star = 1,
                }
                if inbox.filter == Filter::Unread {
                    lib.editing.read = -1;
                }
                if inbox.filter == Filter::Attachment {
                    lib.editing.attachment = 1;
                }
            }
            lib.editing.keyword.clone_from(&inbox.query);
            ui.open_dialog("advanced");
        }
        if ui.is_dialog_open("advanced") {
            match lib.advanced(ui, &live.store, &live.accounts, &mut inbox.query) {
                Ok(true) => {
                    lib.return_to.get_or_insert((key, self.top));
                    inbox.filter = Filter::All;
                    refresh = true;
                }
                Err(e) => self.message = Some(e.message()),
                _ => {}
            }
        }
        if std::mem::take(&mut lib.backfill) {
            for a in &live.accounts {
                if !a.pop
                    && !a.paused
                    && (lib.criteria.accounts.is_empty() || lib.criteria.accounts.contains(&a.id))
                    && let Some(worker) = live.workers.get_mut(&a.id)
                {
                    worker.backfill = true;
                    worker.refresh();
                }
            }
        }
        if lib.restore {
            lib.restore = false;
            lib.reset();
            inbox.query.clear();
            if let Some((k, top)) = lib.return_to.take() {
                jump = k;
                self.top = top;
                self.restore_list = true;
                self.jump = None;
            }
            refresh = true;
        }
        if refresh {
            lib.validate(&live.accounts, &inbox.folders);
        }
        if !lib.notice.is_empty() && !ui.is_dialog_open("advanced") {
            ui.text(&lib.notice).text_sm().muted();
        }
        match lib.body_search(ui, &live.root, &mut inbox.records) {
            Ok(changed) => refresh |= changed,
            Err(e) => self.message = Some(e.message()),
        }
        if refresh {
            inbox.refresh();
        }
        if let Some(key) = jump
            && let Some(i) = inbox
                .visible
                .iter()
                .position(|i| inbox.records[inbox.headers[*i].sample].key == key)
        {
            inbox.selected = Some(inbox.visible[i]);
            self.focus_row = Some(i);
            if !self.restore_list {
                self.jump = Some(i);
            }
            self.reader = Reader::new(self.settings.zoom);
        }
        let next = std::mem::take(&mut inbox.library.next_unread);
        let wrap = ui
            .alert_dialog("wrap", "已到列表末尾")
            .description("从头继续查找未读邮件？")
            .cancel("取消")
            .confirm("从头查找")
            .confirmed();
        if next || wrap {
            let start = if wrap {
                0
            } else {
                inbox
                    .visible
                    .iter()
                    .position(|id| Some(*id) == inbox.selected)
                    .map_or(0, |i| i + 1)
            };
            if let Some(row) = inbox.unread_from(start) {
                inbox.selected = Some(inbox.visible[row]);
                self.jump = Some(row);
                self.focus_row = Some(row);
                self.reader = Reader::new(self.settings.zoom);
                self.reading = true;
            } else if inbox.unread_from(0).is_some() {
                ui.open_dialog("wrap");
            } else {
                self.message = Some("当前范围内没有未读邮件");
            }
        }
    }
}
