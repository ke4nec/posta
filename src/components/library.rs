use crate::{
    account::Account,
    catalog::{BodyHits, Catalog, Criteria},
    outbox::{Error, Result, Store},
    sync::Record,
};
use cpui::Ui;
use std::{
    collections::HashSet,
    path::Path,
    sync::mpsc::{self, Receiver},
    time::Duration,
};

#[derive(Default, PartialEq, Copy, Clone)]
pub enum Folder {
    #[default]
    Inbox,
    Starred,
    Account(usize),
    Server(usize),
}

impl Folder {
    pub fn resolve(
        accounts: &[Account],
        folders: &[(String, String)],
        owner: &str,
        folder: &str,
    ) -> Option<Self> {
        if folder == "INBOX" {
            return accounts
                .iter()
                .position(|a| a.id == owner)
                .map(Self::Account);
        }
        let name = crate::sync::decode_folder(folder);
        folders
            .iter()
            .position(|(id, label)| id == owner && *label == name)
            .map(Self::Server)
    }
}

#[derive(Default, PartialEq, Copy, Clone)]
pub enum Filter {
    #[default]
    All,
    Unread,
    Attachment,
}

#[derive(Clone, Copy)]
pub struct SearchOrigin {
    pub key: Option<i64>,
    pub top: (usize, f32),
    pub filter: Filter,
    pub sort: i32,
}

#[derive(Default)]
pub struct Library {
    pub catalog: Catalog,
    pub criteria: Criteria,
    pub month: String,
    today: String,
    yesterday: String,
    pub invalid: bool,
    pub smart: Option<i64>,
    pub advanced: bool,
    pub create_search: bool,
    pub create_tags: bool,
    new_search_name: String,
    pub tags_open: bool,
    pub files_open: bool,
    pub contact_files: bool,
    pub editing: Criteria,
    pub return_to: Option<SearchOrigin>,
    pub restore: bool,
    pub backfill: bool,
    pub next_unread: bool,

    pub needs_reload: bool,
    search_name: String,
    tag_name: String,
    group_name: String,
    edit_tag: Option<i64>,
    edit_group: Option<i64>,
    parent: i64,
    color: i32,
    deleting: Option<i64>,
    pending: Option<Receiver<Result<BodyHits>>>,
    last: Option<(String, String)>,
    file_from: String,
    file_through: String,
    file_filter: String,
    file_type: String,
    pub chosen: HashSet<(i64, usize)>,
    saving: Option<Receiver<Vec<String>>>,
    feedback: Vec<String>,
    pub notice: String,
}

fn toggle<T: PartialEq>(items: &mut Vec<T>, item: T) {
    if let Some(i) = items.iter().position(|t| t == &item) {
        items.remove(i);
    } else {
        items.push(item);
    }
}

#[test]
fn list_time_uses_the_local_calendar_across_new_year() {
    let library = Library {
        today: "2026-01-01".into(),
        yesterday: "2025-12-31".into(),
        ..Default::default()
    };
    assert_eq!(library.list_time("2026-01-01", "10:42"), "10:42");
    assert_eq!(library.list_time("2025-12-31", "23:50"), "昨天");
    assert_eq!(library.list_time("2025-12-30", "23:50"), "2025-12-30");
    let later = Library {
        today: "2026-05-04".into(),
        yesterday: "2026-05-03".into(),
        ..Default::default()
    };
    assert_eq!(later.list_time("2026-01-01", "10:42"), "01-01");
}

fn choice(ui: &mut Ui<'_>, label: &str, on: bool) -> bool {
    if on {
        ui.button(label).small().primary().clicked()
    } else {
        ui.button(label).small().ghost().clicked()
    }
}

impl Library {
    pub fn reset(&mut self) {
        self.return_to = None;
        self.clear_search();
    }

    fn clear_search(&mut self) {
        self.criteria = Criteria::default();
        self.smart = None;
        self.search_name.clear();
        self.invalid = false;
        self.files_open = false;
        self.last = None;
        self.pending = None;
        self.notice.clear();
    }

    pub fn start(&mut self, criteria: Criteria, query: &mut String) {
        self.clear_search();
        query.clone_from(&criteria.keyword);
        self.criteria = criteria;
    }

    pub fn load(
        &mut self,
        db: &Store,
        accounts: &[Account],
        folders: &[(String, String)],
    ) -> Result<()> {
        self.catalog = db.catalog()?;
        self.update_calendar(db)?;
        self.validate(accounts, folders);
        self.last = None;
        self.pending = None;
        Ok(())
    }
    pub fn update_calendar(&mut self, db: &Store) -> Result<bool> {
        let (today, yesterday): (String, String) = db.0.query_row(
            "SELECT date('now','localtime'),date('now','localtime','-1 day')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let month_changed = self.month != today[..7];
        self.month = today[..7].into();
        self.today = today;
        self.yesterday = yesterday;
        Ok(month_changed && self.criteria.month)
    }

    pub fn list_time<'a>(&self, day: &'a str, time: &'a str) -> &'a str {
        if day == self.today {
            time
        } else if day == self.yesterday {
            "昨天"
        } else if let Some((year, date)) = day.split_once('-')
            && self.today.starts_with(year)
        {
            date
        } else {
            day
        }
    }

    pub fn validate(&mut self, accounts: &[Account], folders: &[(String, String)]) {
        self.invalid = !self.criteria.valid(&self.catalog, accounts, folders);
    }
    pub fn active(&self) -> bool {
        self.smart.is_some()
            || self.criteria
                != Criteria {
                    sort: self.criteria.sort,
                    ..Default::default()
                }
    }
    pub fn filters(&mut self, ui: &mut Ui<'_>, accounts: &[Account]) -> bool {
        let c = &mut self.criteria;
        let mut changed = false;
        ui.scroll().w_fill().h(32).both_axes().children(|ui| {
            ui.row().px(12).gap(4).items_center().children(|ui| {
                let mut remove = |label: &str| {
                    let clicked = ui.button(format!("{label} ×")).small().ghost().clicked();
                    changed |= clicked;
                    clicked
                };
                if c.month && remove("本月") {
                    c.month = false;
                }
                for (label, field) in [
                    ("起始", &mut c.from),
                    ("截止", &mut c.through),
                    ("发件人", &mut c.sender),
                    ("收件人", &mut c.to),
                    ("抄送", &mut c.cc),
                    ("主题", &mut c.subject),
                    ("正文", &mut c.body),
                    ("附件名", &mut c.filename),
                    ("往来", &mut c.contact),
                    ("最小 KB", &mut c.min_kb),
                    ("最大 KB", &mut c.max_kb),
                ] {
                    if !field.is_empty() && remove(&format!("{label} {field}")) {
                        field.clear();
                    }
                }
                for (value, yes, no) in [
                    (&mut c.attachment, "有附件", "无附件"),
                    (&mut c.read, "已读", "未读"),
                    (&mut c.star, "星标", "未加星"),
                    (&mut c.reminder, "有提醒", "无提醒"),
                ] {
                    if *value != 0 && remove(if *value == 1 { yes } else { no }) {
                        *value = 0;
                    }
                }
                c.priorities.retain(|priority| {
                    !remove(match priority {
                        1 => "高优先级",
                        -1 => "低优先级",
                        _ => "普通优先级",
                    })
                });
                c.tags.retain(|id| {
                    let name = self
                        .catalog
                        .tags
                        .iter()
                        .find(|tag| tag.id == *id)
                        .map_or("失效标签", |tag| tag.name.as_str());
                    !remove(&format!("标签 {name}"))
                });
                if c.tags.is_empty() {
                    c.all_tags = false;
                }
                if let Some(id) = c.group {
                    let group = self
                        .catalog
                        .groups
                        .iter()
                        .find(|group| group.0 == id)
                        .map_or("失效分组", |group| group.1.as_str());
                    if remove(&format!("分组 {group}")) {
                        c.group = None;
                    }
                }
                if c.include_deleted && remove("包含垃圾邮件和回收站") {
                    c.include_deleted = false;
                }
                if let Some(folder) = &c.folder {
                    let name = if folder == "INBOX" {
                        "收件箱"
                    } else {
                        folder
                    };
                    if remove(&format!("文件夹 {name}")) {
                        c.folder = None;
                    }
                }
                let previous_accounts = c.accounts.len();
                c.accounts.retain(|id| {
                    let name = accounts
                        .iter()
                        .find(|a| a.id == *id)
                        .map_or("失效账户", |a| a.short_name(accounts));
                    !remove(&format!("账户 {name}"))
                });
                if previous_accounts != c.accounts.len() && c.folder.as_deref() != Some("INBOX") {
                    c.folder = None;
                }
            });
        });
        changed
    }

    pub fn body_search(
        &mut self,
        ui: &mut Ui<'_>,
        root: &Path,
        records: &mut [Record],
    ) -> Result<bool> {
        let wanted = (self.criteria.keyword.clone(), self.criteria.body.clone());
        let mut changed = false;
        if self.last.as_ref() != Some(&wanted) {
            self.pending = None;
            for r in records.iter_mut() {
                r.body_hit = false;
                r.body_field_hit = false;
                r.snippet.clear();
            }
            self.last = Some(wanted.clone());
            changed = true;
            if !wanted.0.trim().is_empty() || !wanted.1.trim().is_empty() {
                let (tx, rx) = mpsc::channel();
                let root = root.to_owned();
                self.pending = Some(rx);
                std::thread::spawn(move || {
                    let _ = tx
                        .send(Store::open(&root).and_then(|db| db.body_hits(&wanted.0, &wanted.1)));
                });
            }
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    let mut hits = result?;
                    for r in records {
                        r.body_field_hit = hits.field.contains(&r.key);
                        if let Some(snippet) = hits.keyword.remove(&r.key) {
                            r.body_hit = true;
                            r.snippet = snippet;
                        }
                    }
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.request_repaint_after(Duration::from_millis(40))
                }
                Err(_) => {
                    self.pending = None;
                    return Err(Error::Storage);
                }
            }
        }
        Ok(changed)
    }
    pub fn pinned_folders(
        &self,
        ui: &mut Ui<'_>,
        accounts: &[Account],
        folders: &[(String, String)],
        current: &mut Option<Folder>,
    ) {
        if self.catalog.pins.is_empty() {
            return;
        }
        ui.key("pins", |ui| {
            ui.collapsible("常用文件夹")
                .default_open(true)
                .children(|ui| {
                    for (id, folder) in &self.catalog.pins {
                        let Some(account) = accounts.iter().find(|a| a.id == *id) else {
                            continue;
                        };
                        let Some(target) = Folder::resolve(accounts, folders, id, folder) else {
                            continue;
                        };
                        let name = match target {
                            Folder::Server(i) => &folders[i].1,
                            _ => "收件箱",
                        };
                        let label = account.short_name(accounts);
                        ui.key((id, folder), |ui| {
                            ui.sidebar_item(
                                current,
                                Some(target),
                                format_args!("{label} · {name}"),
                            )
                            .icon(cpui::IconName::FolderOpen);
                        });
                    }
                });
        });
    }

    pub fn navigation(&mut self, ui: &mut Ui<'_>, query: &mut String) -> bool {
        let mut selected = None;
        let mut smart = None;
        if !self.catalog.tags.is_empty() || !self.catalog.groups.is_empty() {
            ui.key("tags-group", |ui| {
                ui.collapsible("标签").default_open(true).children(|ui| {
                    let palette = super::Palette::for_theme(ui.theme());
                    for (id, name) in &self.catalog.groups {
                        if ui.button(name).ghost().w_fill().clicked() {
                            selected = Some(Criteria {
                                group: Some(*id),
                                ..Default::default()
                            });
                        }
                    }
                    for tag in &self.catalog.tags {
                        ui.row()
                            .w_fill()
                            .gap(5)
                            .px(8)
                            .items_center()
                            .children(|ui| {
                                ui.text("●").text_color(palette.accounts[tag.color % 3]);
                                if ui.button(&tag.name).ghost().w_fill().clicked() {
                                    selected = Some(Criteria {
                                        tags: vec![tag.id],
                                        ..Default::default()
                                    });
                                }
                            });
                    }
                })
            });
        }
        if !self.catalog.searches.is_empty() {
            ui.key("smart", |ui| {
                ui.collapsible("智能文件夹")
                    .default_open(true)
                    .children(|ui| {
                        for (id, name, query) in &self.catalog.searches {
                            if ui.button(name).ghost().w_fill().clicked() {
                                selected = Some(query.clone());
                                smart = Some((*id, name.clone()));
                            }
                        }
                    })
            });
        }
        if let Some(criteria) = selected {
            self.start(criteria, query);
            if let Some((id, name)) = smart {
                self.smart = Some(id);
                self.search_name = name;
            }
            return true;
        }
        false
    }

    pub fn new_search(&mut self) {
        self.create_search = true;
        self.new_search_name.clear();
        self.advanced = true;
    }

    pub fn advanced(
        &mut self,
        ui: &mut Ui<'_>,
        db: &mut Store,
        accounts: &[Account],
        folders: &[(String, String)],
        query: &mut String,
    ) -> Result<bool> {
        let mut apply = false;
        let mut save = false;
        let mut remove = false;
        let mut close = false;
        let c = &mut self.editing;
        let editing_id = self.smart.filter(|_| !self.create_search);
        let name = if self.create_search {
            &mut self.new_search_name
        } else {
            &mut self.search_name
        };
        ui.sheet("advanced")
            .side(cpui::Side::Right)
            .size(414)
            .title(if self.create_search {
                "新建智能文件夹"
            } else {
                "高级搜索"
            })
            .children(|ui| {
                ui.scroll().fill().gap(8).children(|ui| {
                    if self.create_search {
                        ui.text_input(name)
                            .placeholder("智能文件夹名称")
                            .aria_label("智能文件夹名称")
                            .w_fill();
                        if ui.button("保存智能文件夹").primary().w_fill().clicked() {
                            save = true;
                        }
                    }
                    ui.text("搜索范围").font_semibold();
                    if choice(ui, "全部账户", c.accounts.is_empty()) {
                        c.accounts.clear();
                        c.folder = None;
                    }
                    for a in accounts {
                        if choice(ui, a.short_name(accounts), c.accounts.contains(&a.id)) {
                            toggle(&mut c.accounts, a.id.clone());
                            c.folder = None;
                        }
                    }
                    if let Some(f) = c.folder.clone().map(|f| {
                        if f == "INBOX" {
                            "收件箱".to_owned()
                        } else {
                            f
                        }
                    }) && ui.button(format!("{f} ×")).small().clicked()
                    {
                        c.folder = None;
                    }
                    for (label, value) in [
                        ("关键词", &mut c.keyword),
                        ("发件人", &mut c.sender),
                        ("收件人", &mut c.to),
                        ("抄送", &mut c.cc),
                        ("主题", &mut c.subject),
                        ("正文", &mut c.body),
                        ("附件名称", &mut c.filename),
                        ("往来地址", &mut c.contact),
                    ] {
                        ui.text_input(value)
                            .placeholder(label)
                            .aria_label(label)
                            .clearable()
                            .w_fill();
                    }
                    for (value, yes, no) in [
                        (&mut c.read, "已读", "未读"),
                        (&mut c.star, "星标", "未加星"),
                        (&mut c.attachment, "有附件", "无附件"),
                        (&mut c.reminder, "有提醒", "无提醒"),
                    ] {
                        ui.segmented(value).w_fill().small().children(|s| {
                            s.item(0, "不限");
                            s.item(1, yes);
                            s.item(2, no);
                        });
                    }
                    ui.row().w_fill().items_center().gap(4).children(|ui| {
                        ui.text("优先级");
                        for (v, name) in [(1, "高"), (0, "普通"), (-1, "低")] {
                            if choice(ui, name, c.priorities.contains(&v)) {
                                toggle(&mut c.priorities, v);
                            }
                        }
                    });
                    ui.checkbox(&mut c.month, "本月");
                    if !c.month {
                        for (label, value) in [
                            ("起始日期 YYYY-MM-DD", &mut c.from),
                            ("截止日期 YYYY-MM-DD", &mut c.through),
                        ] {
                            ui.text_input(value)
                                .placeholder(label)
                                .aria_label(label)
                                .w_fill()
                                .clearable();
                        }
                    }
                    ui.row().w_fill().gap(6).children(|ui| {
                        ui.text_input(&mut c.min_kb)
                            .placeholder("最小 KB")
                            .w_fill()
                            .clearable();
                        ui.text_input(&mut c.max_kb)
                            .placeholder("最大 KB")
                            .w_fill()
                            .clearable();
                    });
                    ui.checkbox(&mut c.include_deleted, "包含垃圾邮件和回收站");
                    ui.segmented(&mut c.all_tags)
                        .small()
                        .w_fill()
                        .children(|s| {
                            s.item(false, "包含任一");
                            s.item(true, "同时包含");
                        });
                    for t in &self.catalog.tags {
                        if choice(ui, &t.name, c.tags.contains(&t.id)) {
                            toggle(&mut c.tags, t.id);
                        }
                    }
                    if !c.valid(&self.catalog, accounts, folders)
                        && ui.button("移除失效条件").small().clicked()
                    {
                        c.remove_invalid(&self.catalog, accounts, folders);
                    }
                    if !self.create_search {
                        ui.text_input(name).placeholder("智能文件夹名称").w_fill();
                        if ui
                            .button(if editing_id.is_some() {
                                "更新智能文件夹"
                            } else {
                                "保存搜索"
                            })
                            .w_fill()
                            .clicked()
                        {
                            save = true;
                        }
                        if editing_id.is_some()
                            && ui.button("删除智能文件夹").danger().w_fill().clicked()
                        {
                            remove = true;
                        }
                    }
                    if !self.notice.is_empty() {
                        ui.text(&self.notice).text_sm();
                    }
                });
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    if ui.button("清空条件").ghost().clicked() {
                        *c = Default::default();
                    }
                    if ui.button("取消").clicked() {
                        close = true;
                    }
                    if !self.create_search && ui.button("搜索").primary().clicked() {
                        apply = true;
                    }
                });
            });
        if remove && let Some(id) = editing_id {
            db.delete_search(id)?;
            self.restore = true;
            query.clear();
            self.catalog = db.catalog()?;
            ui.close_dialog("advanced");
            return Ok(true);
        }
        if apply || save {
            if c.month {
                c.from.clear();
                c.through.clear();
            }
            if !c.validate_input() {
                self.notice = "请检查日期和大小区间".into();
                return Ok(false);
            }
            if save {
                match db.save_search(editing_id, name, c) {
                    Ok(id) => self.smart = Some(id),
                    Err(_) => {
                        self.notice = "请填写唯一的文件夹名称".into();
                        return Ok(false);
                    }
                }
                if self.create_search {
                    self.search_name = std::mem::take(&mut self.new_search_name);
                }
                self.catalog = db.catalog()?;
            }
            self.criteria = c.clone();
            query.clone_from(&self.criteria.keyword);
            self.notice.clear();
            close = true;
        }
        if close {
            ui.close_dialog("advanced");
        }
        Ok(apply || save)
    }

    pub fn tags(
        &mut self,
        ui: &mut Ui<'_>,
        db: &mut Store,
        records: &[Record],
        keys: &HashSet<i64>,
    ) -> Result<()> {
        let mut edit = None;
        let mut result = Ok(());
        let mut changed = false;
        let keys_vec = keys.iter().copied().collect::<Vec<_>>();
        let mut counts = std::collections::HashMap::new();
        for r in records.iter().filter(|r| keys.contains(&r.key)) {
            for tag in &r.tags {
                *counts.entry(*tag).or_insert(0usize) += 1;
            }
        }
        ui.sheet("tags")
            .side(cpui::Side::Right)
            .size(414)
            .title("标签与分组")
            .children(|ui| {
                ui.scroll().fill().gap(8).children(|ui| {
                    ui.text(format!("已选择 {} 封", keys.len()))
                        .muted()
                        .text_sm();
                    ui.row().w_fill().items_center().gap(5).children(|ui| {
                        ui.text("优先级");
                        for (v, label) in [(1, "高"), (0, "普通"), (-1, "低")] {
                            if ui.button(label).small().disabled(keys.is_empty()).clicked() {
                                result = db.priority(&keys_vec, v);
                                changed = true;
                            }
                        }
                    });
                    for t in &self.catalog.tags {
                        let n = counts.get(&t.id).copied().unwrap_or_default();
                        let state = if n == 0 {
                            "○"
                        } else if n == keys.len() {
                            "✓"
                        } else {
                            "−"
                        };
                        ui.row().w_fill().gap(4).items_center().children(|ui| {
                            ui.text(format!("{state} {}", t.name)).w_fill().truncate();
                            if ui
                                .button("添加")
                                .small()
                                .disabled(n == keys.len())
                                .clicked()
                            {
                                result = db.apply_tag(&keys_vec, t.id, true);
                                changed = true;
                            }
                            if ui.button("移除").small().disabled(n == 0).clicked() {
                                result = db.apply_tag(&keys_vec, t.id, false);
                                changed = true;
                            }
                            if ui.button("编辑").small().ghost().clicked() {
                                edit = Some(t.id);
                            }
                        });
                    }
                    ui.text(if self.edit_tag.is_some() {
                        "编辑标签"
                    } else {
                        "新建标签"
                    })
                    .font_semibold();
                    ui.text_input(&mut self.tag_name)
                        .placeholder("标签名称")
                        .aria_label("标签名称")
                        .w_fill();
                    ui.segmented(&mut self.color)
                        .small()
                        .w_fill()
                        .children(|s| {
                            s.item(0, "绿色");
                            s.item(1, "蓝色");
                            s.item(2, "橙色");
                        });
                    if choice(ui, "未分组", self.parent == 0) {
                        self.parent = 0;
                    }
                    for (id, name) in &self.catalog.groups {
                        ui.row().w_fill().gap(6).children(|ui| {
                            if choice(ui, name, self.parent == *id) {
                                self.parent = *id;
                            }
                            if ui.button("编辑组").small().ghost().clicked() {
                                self.group_name = name.clone();
                                self.edit_group = Some(*id);
                            }
                        });
                    }
                    ui.row().w_fill().gap(5).children(|ui| {
                        if ui.button("保存标签").small().primary().clicked() {
                            result = db
                                .tag(self.edit_tag, &self.tag_name, self.parent, self.color)
                                .map(|_| ());
                            if result.is_ok() {
                                self.tag_name.clear();
                                self.edit_tag = None;
                            }
                            changed = true;
                        }
                        if let Some(id) = self.edit_tag {
                            if ui.button("置顶").small().clicked() {
                                result = db.reorder(Some(id), None);
                                changed = true;
                            }
                            if ui.button("删除标签").danger().small().clicked() {
                                self.deleting = Some(id);
                                ui.open_dialog("drop-tag");
                            }
                            if ui.button("取消").ghost().small().clicked() {
                                self.edit_tag = None;
                                self.tag_name.clear();
                            }
                        }
                    });
                    ui.text("分组").font_semibold();
                    ui.text_input(&mut self.group_name)
                        .placeholder("分组名称")
                        .w_fill();
                    ui.row().w_fill().gap(6).children(|ui| {
                        if ui.button("保存分组").small().clicked() {
                            result = db.group(self.edit_group, &self.group_name).map(|_| ());
                            if result.is_ok() {
                                self.group_name.clear();
                                self.edit_group = None;
                            }
                            changed = true;
                        }
                        if let Some(id) = self.edit_group
                            && ui.button("删除组并保留标签").small().clicked()
                        {
                            result = db.remove_group(id);
                            if result.is_ok() {
                                self.group_name.clear();
                                self.edit_group = None;
                                self.parent = 0;
                            }
                            changed = true;
                        }
                    });
                    ui.text(&self.notice).text_sm();
                });
                if ui.button("完成").primary().w_fill().clicked() {
                    ui.close_dialog("tags");
                }
            });
        if let Some(id) = edit
            && let Some(t) = self.catalog.tags.iter().find(|t| t.id == id)
        {
            self.edit_tag = Some(id);
            self.tag_name = t.name.clone();
            self.parent = t.parent;
            self.color = t.color as i32;
        }
        if let Some(id) = self.deleting
            && let Some(t) = self.catalog.tags.iter().find(|t| t.id == id)
            && ui
                .alert_dialog("drop-tag", format!("删除标签“{}”？", t.name))
                .description(format!("解除 {} 封邮件的标签关联，保留邮件。", t.count))
                .cancel("取消")
                .confirm("删除标签")
                .danger()
                .confirmed()
        {
            db.0.execute("DELETE FROM tags WHERE id=?1", [id])?;
            self.deleting = None;
            self.edit_tag = None;
            self.tag_name.clear();
            changed = true;
        }
        if changed {
            if result.is_ok() {
                self.needs_reload = true;
                self.notice.clear();
            } else {
                self.notice = "请检查名称是否为空或与同组标签重名".into();
            }
        }
        Ok(())
    }

    pub fn files(
        &mut self,
        ui: &mut Ui<'_>,
        root: &Path,
        records: &[Record],
        accounts: &[Account],
    ) -> Option<i64> {
        let mut open = None;
        let mut save = false;
        ui.sheet("contact-files")
            .side(cpui::Side::Right)
            .size(414)
            .title("往来附件")
            .children(|ui| {
                ui.row().w_fill().gap(6).children(|ui| {
                    ui.text_input(&mut self.file_from)
                        .placeholder("起始 YYYY-MM-DD")
                        .clearable()
                        .w_fill();
                    ui.text_input(&mut self.file_through)
                        .placeholder("截止 YYYY-MM-DD")
                        .clearable()
                        .w_fill();
                });
                ui.text_input(&mut self.file_filter)
                    .placeholder("文件名")
                    .w_fill()
                    .clearable();
                ui.text_input(&mut self.file_type)
                    .placeholder("类型，例如 pdf")
                    .w_fill()
                    .clearable();
                ui.scroll().fill().gap(8).children(|ui| {
                    for r in records {
                        if (!self.file_from.is_empty() && r.day < self.file_from)
                            || (!self.file_through.is_empty() && r.day > self.file_through)
                            || !self.criteria.matching(r, &self.month, &HashSet::new())
                        {
                            continue;
                        }
                        let name = accounts
                            .iter()
                            .find(|p| p.id == r.account)
                            .map(|p| p.short_name(accounts))
                            .unwrap_or_default();
                        if r.attachment && r.files.is_empty() {
                            ui.text(format!("{} · {} · 附件详情待下载", name, r.subject))
                                .text_sm();
                            if ui.button("定位原信并重试").small().clicked() {
                                open = Some(r.key);
                            }
                        }
                        for (n, f) in r.files.iter().enumerate() {
                            if !f
                                .name
                                .to_lowercase()
                                .contains(&self.file_filter.to_lowercase())
                                || !self.file_type.is_empty()
                                    && !f
                                        .name
                                        .to_lowercase()
                                        .ends_with(&format!(".{}", self.file_type.to_lowercase()))
                            {
                                continue;
                            }
                            let id = (r.key, n);
                            if choice(ui, &f.name, self.chosen.contains(&id))
                                && !self.chosen.remove(&id)
                            {
                                self.chosen.insert(id);
                            }
                            ui.text(format!(
                                "{} · {} · {} · {} B · {}",
                                name,
                                r.day,
                                r.subject,
                                f.bytes,
                                if r.cached { "已缓存" } else { "未下载" }
                            ))
                            .text_sm()
                            .muted();
                            if ui.button("定位原信").small().ghost().clicked() {
                                open = Some(r.key);
                            }
                        }
                    }
                    for line in &self.feedback {
                        ui.text(line).text_sm();
                    }
                });
                if ui
                    .button(format!("另存选中附件 ({})", self.chosen.len()))
                    .w_fill()
                    .primary()
                    .disabled(self.chosen.is_empty() || self.saving.is_some())
                    .clicked()
                {
                    save = true;
                }
            });
        if open.is_some() {
            ui.close_dialog("contact-files");
        }
        if save {
            ui.show_file_dialog("contact-save", cpui::FileDialog::open_folder());
        }
        if let Some(directory) = ui
            .file_dialog_result("contact-save")
            .and_then(|v| v.first().cloned())
        {
            let chosen = self.chosen.clone();
            let root = root.to_owned();
            let (tx, rx) = mpsc::channel();
            self.saving = Some(rx);
            std::thread::spawn(move || {
                let mut feedback = Vec::new();
                if let Ok(db) = Store::open(&root) {
                    for (key, n) in chosen {
                        let data =
                            db.0.query_row("SELECT body FROM messages WHERE key=?1", [key], |r| {
                                r.get::<_, Vec<u8>>(0)
                            });
                        let Ok(raw) = data else {
                            feedback.push(format!("邮件 {key} 未缓存，请联网后重试"));
                            continue;
                        };
                        let Some(mail) = mail_parser::MessageParser::default().parse(&raw) else {
                            feedback.push("邮件解析失败".into());
                            continue;
                        };
                        if let Some(part) = mail.attachments().nth(n) {
                            use mail_parser::MimeHeaders;
                            let file = crate::mail::attachment::Attachment::new(
                                part.attachment_name().unwrap_or(crate::zh::ATTACHMENT),
                                part.contents().to_owned(),
                            );
                            let ok = file.save(&directory, &Default::default()).is_ok();
                            feedback.push(format!(
                                "{} · {}",
                                file.name,
                                if ok { "已保存" } else { "保存失败" }
                            ));
                        }
                    }
                } else {
                    feedback.push("无法读取本地邮件".into());
                }
                let _ = tx.send(feedback);
            });
        }
        if let Some(rx) = &self.saving
            && let Ok(lines) = rx.try_recv()
        {
            self.feedback = lines;
            self.saving = None;
        }
        open
    }
}
