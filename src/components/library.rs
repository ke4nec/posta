use crate::{
    account::Account,
    catalog::{BodyHits, Catalog, Criteria},
    outbox::{Error, Result, Store},
    sync::Record,
    zh,
};
use cpui::Ui;
use std::{
    collections::HashSet,
    path::Path,
    sync::mpsc::{self, Receiver},
    time::Duration,
};

fn scope_folder(criteria: &Criteria, accounts: &[Account]) -> Option<String> {
    let folder = criteria.folder.as_ref()?.name();
    let pop = matches!(criteria.accounts.as_slice(), [id] if accounts.iter().any(|a| a.id == *id && a.pop));
    Some(zh::folder_name(folder, pop))
}

pub fn count_label(count: usize) -> String {
    if count == 0 {
        String::new()
    } else {
        count.to_string()
    }
}

pub enum NavigationAction {
    Settings,
    Folder,
    Tags,
    SmartFolder,
    AddAccount,
    OpenLocal,
}

pub fn navigation_footer(ui: &mut Ui<'_>) -> Option<NavigationAction> {
    use cpui::IconName;
    let mut theme = ui.theme();
    theme.foreground = theme.muted_foreground;
    ui.with_theme(theme, |ui| {
        if ui
            .button(crate::i18n::label!("settings"))
            .ghost()
            .icon(IconName::Gear)
            .clicked()
        {
            return Some(NavigationAction::Settings);
        }
        ui.spacer();
        let trigger = ui
            .button(crate::i18n::label!("create"))
            .ghost()
            .icon(IconName::Plus)
            .icon_only()
            .tooltip(crate::i18n::label!("create-hint"))
            .response();
        ui.dropdown_menu(&trigger)
            .children(|ui| {
                if ui
                    .menu_item(crate::i18n::label!("create-folder"))
                    .icon(IconName::Folder)
                    .clicked()
                {
                    return Some(NavigationAction::Folder);
                }
                if ui
                    .menu_item(crate::i18n::label!("create-tag"))
                    .icon(IconName::Tag)
                    .clicked()
                {
                    return Some(NavigationAction::Tags);
                }
                if ui
                    .menu_item(crate::i18n::label!("create-smart"))
                    .icon(IconName::Search)
                    .clicked()
                {
                    return Some(NavigationAction::SmartFolder);
                }
                ui.menu_separator();
                if ui
                    .menu_item(crate::i18n::label!("add-account"))
                    .icon(IconName::Plus)
                    .clicked()
                {
                    return Some(NavigationAction::AddAccount);
                }
                if ui
                    .menu_item(crate::i18n::label!("files"))
                    .icon(IconName::FolderOpen)
                    .clicked()
                {
                    return Some(NavigationAction::OpenLocal);
                }
                None
            })
            .flatten()
    })
}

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
        folders
            .iter()
            .position(|(id, name)| id == owner && name == folder)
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
    recent: String,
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
    tag_notice: Option<TagNotice>,
    group_name: String,
    edit_tag: Option<i64>,
    edit_group: Option<i64>,
    parent: i64,
    color: i32,
    deleting: Option<i64>,
    pending: Option<Receiver<Result<BodyHits>>>,
    last: Option<(String, String)>,
    file_filters: FileFilters,
    pub notice: Option<crate::i18n::Notice>,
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
        self.file_filters = FileFilters::default();
        self.last = None;
        self.pending = None;
        self.notice = None;
    }

    pub fn start(&mut self, criteria: Criteria, query: &mut String) {
        self.clear_search();
        if !criteria.contact.is_empty()
            && let [account] = criteria.accounts.as_slice()
        {
            self.file_filters.account = Some(account.clone());
        }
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
        for (_, _, criteria) in &mut self.catalog.searches {
            criteria.resolve_folder(folders);
        }
        self.update_calendar(db)?;
        self.validate(accounts, folders);
        self.last = None;
        self.pending = None;
        Ok(())
    }
    pub fn update_calendar(&mut self, db: &Store) -> Result<bool> {
        let (today, yesterday, recent): (String, String, String) = db.0.query_row(
            "SELECT date('now','localtime'),date('now','localtime','-1 day'),date('now','localtime','-89 days')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        self.recent = recent;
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
            crate::i18n::label!("yesterday")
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
                if c.month && remove(crate::i18n::label!("this-month")) {
                    c.month = false;
                }
                for (label, field) in [
                    (crate::i18n::label!("date-start"), &mut c.from),
                    (crate::i18n::label!("date-end"), &mut c.through),
                    (crate::i18n::label!("from"), &mut c.sender),
                    (crate::i18n::label!("to"), &mut c.to),
                    (crate::i18n::label!("cc"), &mut c.cc),
                    (crate::i18n::label!("compose-subject"), &mut c.subject),
                    (crate::i18n::label!("body"), &mut c.body),
                    (crate::i18n::label!("file-name"), &mut c.filename),
                    (crate::i18n::label!("contact"), &mut c.contact),
                    (crate::i18n::label!("min-kb"), &mut c.min_kb),
                    (crate::i18n::label!("max-kb"), &mut c.max_kb),
                ] {
                    if !field.is_empty() && remove(&format!("{label} {field}")) {
                        field.clear();
                    }
                }
                for (value, yes, no) in [
                    (
                        &mut c.attachment,
                        crate::i18n::label!("with-files"),
                        crate::i18n::label!("no-attachments"),
                    ),
                    (
                        &mut c.read,
                        crate::i18n::label!("read"),
                        crate::i18n::label!("unread"),
                    ),
                    (
                        &mut c.star,
                        crate::i18n::label!("stars"),
                        crate::i18n::label!("unstarred"),
                    ),
                    (
                        &mut c.reminder,
                        crate::i18n::label!("has-reminder"),
                        crate::i18n::label!("no-reminder"),
                    ),
                ] {
                    if *value != 0 && remove(if *value == 1 { yes } else { no }) {
                        *value = 0;
                    }
                }
                c.priorities.retain(|priority| {
                    !remove(match priority {
                        1 => crate::i18n::label!("high-priority"),
                        -1 => crate::i18n::label!("low-priority"),
                        _ => crate::i18n::label!("normal-priority"),
                    })
                });
                c.tags.retain(|id| {
                    let name = self
                        .catalog
                        .tags
                        .iter()
                        .find(|tag| tag.id == *id)
                        .map_or(crate::i18n::label!("missing-tag"), |tag| tag.label.as_str());
                    !remove(
                        &crate::i18n::message("filter-tag")
                            .arg("name", name)
                            .to_string(),
                    )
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
                        .map_or(crate::i18n::label!("missing-group"), |group| {
                            group.1.as_str()
                        });
                    if remove(
                        &crate::i18n::message("filter-group")
                            .arg("group", group)
                            .to_string(),
                    ) {
                        c.group = None;
                    }
                }
                if c.include_deleted && remove(crate::i18n::label!("include-spam-and-trash")) {
                    c.include_deleted = false;
                }
                if let Some(name) = scope_folder(c, accounts)
                    && remove(
                        &crate::i18n::message("filter-folder")
                            .arg("name", name)
                            .to_string(),
                    )
                {
                    c.folder = None;
                }
                let previous_accounts = c.accounts.len();
                c.accounts.retain(|id| {
                    let name = accounts
                        .iter()
                        .find(|a| a.id == *id)
                        .map_or(crate::i18n::label!("missing-account"), |a| {
                            a.short_name(accounts)
                        });
                    !remove(
                        &crate::i18n::message("filter-account")
                            .arg("name", name)
                            .to_string(),
                    )
                });
                if previous_accounts != c.accounts.len()
                    && c.folder.as_ref().is_some_and(|f| f.name() != "INBOX")
                {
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
            ui.collapsible(crate::i18n::label!("favorites"))
                .default_open(true)
                .children(|ui| {
                    for (id, folder) in &self.catalog.pins {
                        let Some(account) = accounts.iter().find(|a| a.id == *id) else {
                            continue;
                        };
                        let Some(target) = Folder::resolve(accounts, folders, id, folder) else {
                            continue;
                        };
                        let name = zh::folder_name(folder, account.pop);
                        let label = account.short_name(accounts);
                        let item = format!("{name} · {label}");
                        ui.key((id, folder), |ui| {
                            ui.sidebar_item(current, Some(target), &item)
                                .icon(cpui::IconName::FolderOpen)
                                .tooltip(&item);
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
                ui.collapsible(crate::i18n::label!("tags"))
                    .default_open(true)
                    .children(|ui| {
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
                                    if ui.button(&tag.label).ghost().w_fill().clicked() {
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
                ui.collapsible(crate::i18n::label!("smart-folders"))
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
                crate::i18n::label!("create-smart")
            } else {
                crate::i18n::label!("advanced-search")
            })
            .children(|ui| {
                ui.scroll().fill().gap(6).children(|ui| {
                    if self.create_search {
                        ui.text_input(name)
                            .placeholder(crate::i18n::label!("smart-folder-name"))
                            .aria_label(crate::i18n::label!("smart-folder-name"))
                            .w_fill();
                        if ui
                            .button(crate::i18n::label!("save-smart-folder"))
                            .primary()
                            .w_fill()
                            .clicked()
                        {
                            save = true;
                        }
                    }
                    ui.text(crate::i18n::label!("search-in")).font_semibold();
                    if choice(
                        ui,
                        crate::i18n::label!("all-accounts"),
                        c.accounts.is_empty(),
                    ) {
                        c.accounts.clear();
                        c.folder = None;
                    }
                    for a in accounts {
                        if choice(ui, a.short_name(accounts), c.accounts.contains(&a.id)) {
                            toggle(&mut c.accounts, a.id.clone());
                            c.folder = None;
                        }
                    }
                    if let Some(f) = scope_folder(c, accounts)
                        && ui.button(format!("{f} ×")).small().clicked()
                    {
                        c.folder = None;
                    }
                    for (label, value) in [
                        (crate::i18n::label!("keywords"), &mut c.keyword),
                        (crate::i18n::label!("from"), &mut c.sender),
                        (crate::i18n::label!("to"), &mut c.to),
                        (crate::i18n::label!("cc"), &mut c.cc),
                        (crate::i18n::label!("compose-subject"), &mut c.subject),
                        (crate::i18n::label!("body"), &mut c.body),
                        (crate::i18n::label!("attachment-name"), &mut c.filename),
                        (crate::i18n::label!("contact-address"), &mut c.contact),
                    ] {
                        ui.text_input(value)
                            .placeholder(label)
                            .aria_label(label)
                            .clearable()
                            .w_fill();
                    }
                    for (value, yes, no) in [
                        (
                            &mut c.read,
                            crate::i18n::label!("read"),
                            crate::i18n::label!("unread"),
                        ),
                        (
                            &mut c.star,
                            crate::i18n::label!("stars"),
                            crate::i18n::label!("unstarred"),
                        ),
                        (
                            &mut c.attachment,
                            crate::i18n::label!("with-files"),
                            crate::i18n::label!("no-attachments"),
                        ),
                        (
                            &mut c.reminder,
                            crate::i18n::label!("has-reminder"),
                            crate::i18n::label!("no-reminder"),
                        ),
                    ] {
                        ui.segmented(value).w_fill().small().children(|s| {
                            s.item(0, crate::i18n::label!("any-date"));
                            s.item(1, yes);
                            s.item(2, no);
                        });
                    }
                    ui.row().w_fill().items_center().gap(4).children(|ui| {
                        ui.text(crate::i18n::label!("mail-priority"));
                        for (v, name) in [
                            (1, crate::i18n::label!("high")),
                            (0, crate::i18n::label!("normal")),
                            (-1, crate::i18n::label!("low")),
                        ] {
                            if choice(ui, name, c.priorities.contains(&v)) {
                                toggle(&mut c.priorities, v);
                            }
                        }
                    });
                    ui.checkbox(&mut c.month, crate::i18n::label!("this-month"));
                    if !c.month {
                        for (label, value) in [
                            (crate::i18n::label!("start-date"), &mut c.from),
                            (crate::i18n::label!("end-date"), &mut c.through),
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
                            .placeholder(crate::i18n::label!("min-kb"))
                            .w_fill()
                            .clearable();
                        ui.text_input(&mut c.max_kb)
                            .placeholder(crate::i18n::label!("max-kb"))
                            .w_fill()
                            .clearable();
                    });
                    ui.checkbox(
                        &mut c.include_deleted,
                        crate::i18n::label!("include-spam-and-trash"),
                    );
                    ui.segmented(&mut c.all_tags)
                        .small()
                        .w_fill()
                        .children(|s| {
                            s.item(false, crate::i18n::label!("match-any"));
                            s.item(true, crate::i18n::label!("match-all"));
                        });
                    for t in &self.catalog.tags {
                        if choice(ui, &t.label, c.tags.contains(&t.id)) {
                            toggle(&mut c.tags, t.id);
                        }
                    }
                    if !c.valid(&self.catalog, accounts, folders)
                        && ui
                            .button(crate::i18n::label!("remove-invalid-conditions"))
                            .small()
                            .clicked()
                    {
                        c.remove_invalid(&self.catalog, accounts, folders);
                    }
                    if !self.create_search {
                        ui.text_input(name)
                            .placeholder(crate::i18n::label!("smart-folder-name"))
                            .w_fill();
                        if ui
                            .button(if editing_id.is_some() {
                                crate::i18n::label!("update-smart-folder")
                            } else {
                                crate::i18n::label!("save-search")
                            })
                            .w_fill()
                            .clicked()
                        {
                            save = true;
                        }
                        if editing_id.is_some()
                            && ui
                                .button(crate::i18n::label!("delete-smart-folder"))
                                .danger()
                                .w_fill()
                                .clicked()
                        {
                            remove = true;
                        }
                    }
                    if let Some(notice) = self.notice {
                        ui.text(notice).text_sm();
                    }
                });
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    if ui
                        .button(crate::i18n::label!("clear-filters"))
                        .ghost()
                        .clicked()
                    {
                        *c = Default::default();
                    }
                    if ui.button(crate::i18n::label!("cancel")).clicked() {
                        close = true;
                    }
                    if !self.create_search
                        && ui
                            .button(crate::i18n::label!("run-search"))
                            .primary()
                            .clicked()
                    {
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
                self.notice = Some(crate::i18n::Notice::InvalidDates);
                return Ok(false);
            }
            if save {
                match db.save_search(editing_id, name, c) {
                    Ok(id) => self.smart = Some(id),
                    Err(_) => {
                        self.notice = Some(crate::i18n::Notice::UniqueName);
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
            self.notice = None;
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
            .title(crate::i18n::label!("tags-and-groups"))
            .children(|ui| {
                ui.scroll().fill().gap(6).children(|ui| {
                    ui.text(
                        crate::i18n::message("library-selected")
                            .arg("count", keys.len())
                            .to_string(),
                    )
                    .muted()
                    .text_sm();
                    ui.row().w_fill().items_center().gap(5).children(|ui| {
                        ui.text(crate::i18n::label!("mail-priority"));
                        for (v, label) in [
                            (1, crate::i18n::label!("high")),
                            (0, crate::i18n::label!("normal")),
                            (-1, crate::i18n::label!("low")),
                        ] {
                            if ui.button(label).small().disabled(keys.is_empty()).clicked() {
                                result = db.priority(&keys_vec, v);
                                changed = true;
                            }
                        }
                    });
                    for t in &self.catalog.tags {
                        let n = counts.get(&t.id).copied().unwrap_or_default();
                        let state = if n == 0 {
                            crate::i18n::label!("none-tagged")
                        } else if n == keys.len() {
                            crate::i18n::label!("all-tagged")
                        } else {
                            crate::i18n::label!("some-tagged")
                        };
                        ui.row().w_fill().gap(4).items_center().children(|ui| {
                            ui.column().w_fill().children(|ui| {
                                ui.text(&t.label).w_fill().truncate();
                                let count = if keys.is_empty() {
                                    crate::i18n::message("message-count")
                                        .arg("count", t.count)
                                        .to_string()
                                } else {
                                    crate::i18n::message("tagged-count")
                                        .arg("state", state)
                                        .arg("n", n)
                                        .arg("total", keys.len())
                                        .to_string()
                                };
                                ui.text(count).text_sm().muted();
                            });
                            if ui
                                .button(crate::i18n::label!("add"))
                                .small()
                                .disabled(n == keys.len())
                                .clicked()
                            {
                                result = db.apply_tag(&keys_vec, t.id, true);
                                changed = true;
                            }
                            if ui
                                .button(crate::i18n::label!("remove-tag"))
                                .small()
                                .disabled(n == 0)
                                .clicked()
                            {
                                result = db.apply_tag(&keys_vec, t.id, false);
                                changed = true;
                            }
                            if ui
                                .button(crate::i18n::label!("edit"))
                                .small()
                                .ghost()
                                .clicked()
                            {
                                edit = Some(t.id);
                            }
                        });
                    }
                    ui.text(if self.edit_tag.is_some() {
                        crate::i18n::label!("edit-tag")
                    } else {
                        crate::i18n::label!("new-tag")
                    })
                    .font_semibold();
                    ui.text_input(&mut self.tag_name)
                        .placeholder(crate::i18n::label!("tag-name"))
                        .aria_label(crate::i18n::label!("tag-name"))
                        .w_fill();
                    ui.segmented(&mut self.color)
                        .small()
                        .w_fill()
                        .children(|s| {
                            s.item(0, crate::i18n::label!("green"));
                            s.item(1, crate::i18n::label!("blue"));
                            s.item(2, crate::i18n::label!("orange"));
                        });
                    if choice(ui, crate::i18n::label!("ungrouped"), self.parent == 0) {
                        self.parent = 0;
                    }
                    for (id, name) in &self.catalog.groups {
                        ui.row().w_fill().gap(6).children(|ui| {
                            if choice(ui, name, self.parent == *id) {
                                self.parent = *id;
                            }
                            if ui
                                .button(crate::i18n::label!("edit-group"))
                                .small()
                                .ghost()
                                .clicked()
                            {
                                self.group_name = name.clone();
                                self.edit_group = Some(*id);
                            }
                        });
                    }
                    ui.row().w_fill().gap(5).children(|ui| {
                        if ui
                            .button(crate::i18n::label!("save-tag"))
                            .small()
                            .primary()
                            .clicked()
                        {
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
                            if ui
                                .button(crate::i18n::label!("pin-to-top"))
                                .small()
                                .clicked()
                            {
                                result = db.reorder(Some(id), None);
                                changed = true;
                            }
                            if ui
                                .button(crate::i18n::label!("delete-tag"))
                                .danger()
                                .small()
                                .clicked()
                            {
                                self.deleting = Some(id);
                                ui.open_dialog("drop-tag");
                            }
                            if ui
                                .button(crate::i18n::label!("cancel"))
                                .ghost()
                                .small()
                                .clicked()
                            {
                                self.edit_tag = None;
                                self.tag_name.clear();
                            }
                        }
                    });
                    ui.text(crate::i18n::label!("group")).font_semibold();
                    ui.text_input(&mut self.group_name)
                        .aria_label(crate::i18n::label!("group-name"))
                        .placeholder(crate::i18n::label!("group-name"))
                        .w_fill();
                    ui.row().w_fill().gap(6).children(|ui| {
                        if ui
                            .button(crate::i18n::label!("save-group"))
                            .small()
                            .clicked()
                        {
                            result = db.group(self.edit_group, &self.group_name).map(|_| ());
                            if result.is_ok() {
                                self.group_name.clear();
                                self.edit_group = None;
                            }
                            changed = true;
                        }
                        if let Some(id) = self.edit_group {
                            if ui
                                .button(crate::i18n::label!("delete-group"))
                                .small()
                                .danger()
                                .clicked()
                            {
                                match db.group_conflict(id) {
                                    Ok(Some(name)) => {
                                        self.tag_notice = Some(TagNotice::Conflict(name))
                                    }
                                    Ok(None) => ui.open_dialog("drop-group"),
                                    Err(error) => {
                                        self.tag_notice = Some(TagNotice::Status(
                                            crate::i18n::Notice::Error(error),
                                        ))
                                    }
                                }
                            }
                            if ui
                                .button(crate::i18n::label!("cancel"))
                                .small()
                                .ghost()
                                .clicked()
                            {
                                self.edit_group = None;
                                self.group_name.clear();
                                self.tag_notice = None;
                            }
                        }
                    });
                    if let Some(notice) = &self.tag_notice {
                        let text = match notice {
                            TagNotice::Conflict(name) => zh::group_conflict(name),
                            TagNotice::Status(status) => status.to_string(),
                        };
                        super::Banner::Warning.show(ui, &text, None);
                    }
                });
                if ui
                    .button(crate::i18n::label!("complete"))
                    .primary()
                    .w_fill()
                    .clicked()
                {
                    ui.close_dialog("tags");
                }
            });
        if !ui.is_dialog_open("tags") {
            self.tag_notice = None;
        }
        if let Some(id) = edit
            && let Some(t) = self.catalog.tags.iter().find(|t| t.id == id)
        {
            self.edit_tag = Some(id);
            self.tag_name = t.name.clone();
            self.parent = t.parent;
            self.color = t.color as i32;
        }
        if let Some(id) = self.edit_group
            && let Some((_, name)) = self.catalog.groups.iter().find(|(group, _)| *group == id)
            && ui
                .alert_dialog("drop-group", zh::delete_group_title(name))
                .description(crate::i18n::label!("group-delete-help"))
                .cancel(crate::i18n::label!("cancel"))
                .confirm(crate::i18n::label!("delete-group"))
                .danger()
                .confirmed()
        {
            db.remove_group(id)?;
            self.group_name.clear();
            self.edit_group = None;
            if self.parent == id {
                self.parent = 0;
            }
            changed = true;
        }
        if let Some(id) = self.deleting
            && let Some(t) = self.catalog.tags.iter().find(|t| t.id == id)
            && ui
                .alert_dialog(
                    "drop-tag",
                    crate::i18n::message("delete-tag-confirm")
                        .arg("name", &t.label)
                        .to_string(),
                )
                .description(
                    crate::i18n::message("unlink-tag-count")
                        .arg("count", t.count)
                        .to_string(),
                )
                .cancel(crate::i18n::label!("cancel"))
                .confirm(crate::i18n::label!("delete-tag"))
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
                self.tag_notice = None;
            } else {
                self.tag_notice = Some(TagNotice::Status(crate::i18n::Notice::TagName));
            }
        }
        Ok(())
    }

    pub fn files<'a>(
        &mut self,
        ui: &mut Ui<'_>,
        root: &Path,
        records: impl Iterator<Item = &'a Record>,
        accounts: &[Account],
        transfers: &mut super::transfer::ContactTransfers,
        secret: impl Fn(&str) -> Option<zeroize::Zeroizing<String>>,
    ) -> Option<i64> {
        let mut open = None;
        ui.sheet("contact-files")
            .side(cpui::Side::Right)
            .size(460)
            .title(crate::i18n::label!("contact-files"))
            .children(|ui| {
                ui.column().w_fill().gap(6).children(|ui| {
                    ui.text(&self.criteria.contact)
                        .w_fill()
                        .truncate()
                        .tooltip(&self.criteria.contact)
                        .muted();
                    let mut files = true;
                    if ui.segmented(&mut files).w_fill().children(|s| {
                        s.item(false, crate::i18n::label!("contact-mail"));
                        s.item(true, crate::i18n::label!("contact-files"));
                    }) && !files
                    {
                        ui.close_dialog("contact-files");
                    }
                    self.file_filters.show(ui);
                });
                if !transfers.busy()
                    && let Some(account) = &self.file_filters.account
                    && (self.criteria.accounts.is_empty()
                        || self.criteria.accounts.as_slice() == std::slice::from_ref(account))
                {
                    let mut all = self.criteria.accounts.is_empty();
                    if ui
                        .segmented(&mut all)
                        .aria_label(crate::i18n::label!("accounts"))
                        .small()
                        .w_fill()
                        .children(|s| {
                            s.item(false, crate::i18n::label!("current-account"));
                            s.item(true, crate::i18n::label!("all-accounts"));
                        })
                    {
                        self.criteria.accounts.clear();
                        if !all {
                            self.criteria.accounts.push(account.clone());
                        }
                        transfers.prepare(&self.criteria.contact, &self.criteria.accounts);
                        return;
                    }
                }
                super::rule(ui);
                ui.scroll().fill().gap(6).children(|ui| {
                    let filters = &self.file_filters;
                    if filters.period == Period::Custom
                        && !crate::catalog::valid_dates(&filters.from, &filters.through)
                    {
                        ui.text(crate::i18n::label!("invalid-dates")).text_sm();
                        return;
                    }
                    let needle = filters.name.trim().to_lowercase();
                    let mut found = false;
                    for r in records {
                        if !r.attachment {
                            continue;
                        }
                        let day = r.day();
                        if !filters.matches_day(&day, self) {
                            continue;
                        }
                        let account_name = accounts
                            .iter()
                            .find(|p| p.id == r.account)
                            .map(|p| p.short_name(accounts))
                            .unwrap_or_default();
                        if r.files.is_empty() {
                            found = true;
                            ui.text(
                                crate::i18n::message("files-pending")
                                    .arg("account", account_name)
                                    .arg("subject", crate::zh::subject(&r.subject))
                                    .to_string(),
                            )
                            .text_sm();
                            if ui
                                .button(crate::i18n::label!("locate-retry"))
                                .small()
                                .clicked()
                            {
                                open = Some(r.key);
                            }
                        }
                        let time = r.time();
                        for (n, f) in r.files.iter().enumerate() {
                            if !filters.matches_name(&f.name, &needle) {
                                continue;
                            }
                            found = true;
                            ui.key((r.key, n), |ui| {
                                let name = crate::mail::attachment::safe_name(
                                    crate::zh::attachment_name(&f.name),
                                );
                                let mut checked = transfers.selected(r.key, n);
                                ui.row().w_fill().gap(8).items_center().children(|ui| {
                                    let label = if name.chars().count() <= 18 {
                                        name.clone()
                                    } else {
                                        // Keep the extension and leave room for the action in the narrow sheet.
                                        let head: String = name.chars().take(10).collect();
                                        let tail = name.char_indices().rev().nth(6).unwrap().0;
                                        format!("{head}…{}", &name[tail..])
                                    };
                                    if ui
                                        .checkbox(&mut checked, label)
                                        .aria_label(&name)
                                        .tooltip(&name)
                                        .disabled(transfers.busy())
                                        .changed()
                                    {
                                        transfers.toggle(r, n);
                                    }
                                    ui.spacer();
                                    if ui
                                        .button(crate::i18n::label!("locate"))
                                        .small()
                                        .ghost()
                                        .clicked()
                                    {
                                        open = Some(r.key);
                                    }
                                });
                                if let Some(warning) =
                                    crate::mail::attachment::name_warning(&f.name)
                                {
                                    ui.text(warning).text_sm();
                                }
                                ui.text(format!(
                                    "{} · {} {} · {} · {} · {}",
                                    account_name,
                                    day,
                                    time,
                                    crate::zh::subject(&r.subject),
                                    super::file_size(f.bytes),
                                    if r.files_cached {
                                        crate::i18n::label!("cached")
                                    } else {
                                        crate::i18n::label!("not-downloaded")
                                    }
                                ))
                                .text_sm()
                                .muted();
                                super::rule(ui);
                            });
                        }
                    }
                    if !found {
                        ui.text(crate::i18n::label!("no-matching-files"))
                            .muted()
                            .text_sm();
                    }
                    transfers.feedback(ui);
                });
                transfers.controls(ui, root, accounts, secret);
            });
        if open.is_some() {
            ui.close_dialog("contact-files");
        }
        open
    }
}

#[derive(Default, PartialEq)]
enum FileKind {
    #[default]
    All,
    Pdf,
    Image,
    Extension,
}

#[derive(Default, PartialEq)]
enum Period {
    #[default]
    All,
    Recent,
    Month,
    Custom,
}

#[derive(Default)]
struct FileFilters {
    account: Option<String>,
    name: String,
    kind: FileKind,
    extension: String,
    period: Period,
    from: String,
    through: String,
}

impl FileFilters {
    fn show(&mut self, ui: &mut Ui<'_>) {
        ui.text_input(&mut self.name)
            .aria_label(crate::i18n::label!("file-name"))
            .placeholder(crate::i18n::label!("file-name"))
            .w_fill()
            .clearable();
        ui.segmented(&mut self.kind)
            .aria_label(crate::i18n::label!("file-kind"))
            .w_fill()
            .small()
            .children(|s| {
                s.item(FileKind::All, crate::i18n::label!("all"));
                s.item(FileKind::Pdf, "PDF");
                s.item(FileKind::Image, crate::i18n::label!("images"));
                s.item(FileKind::Extension, crate::i18n::label!("extension"));
            });
        if self.kind == FileKind::Extension {
            ui.text_input(&mut self.extension)
                .aria_label(crate::i18n::label!("extension"))
                .placeholder(crate::i18n::label!("extension-hint"))
                .w_fill()
                .clearable();
        }
        ui.segmented(&mut self.period)
            .aria_label(crate::i18n::label!("file-period"))
            .w_fill()
            .small()
            .children(|s| {
                s.item(Period::All, crate::i18n::label!("any-date"));
                s.item(Period::Recent, crate::i18n::label!("recent-days"));
                s.item(Period::Month, crate::i18n::label!("this-month"));
                s.item(Period::Custom, crate::i18n::label!("custom-dates"));
            });
        if self.period == Period::Custom {
            ui.row().w_fill().gap(6).children(|ui| {
                for (value, label) in [
                    (&mut self.from, crate::i18n::label!("start-date")),
                    (&mut self.through, crate::i18n::label!("end-date")),
                ] {
                    ui.text_input(value)
                        .aria_label(label)
                        .placeholder(label)
                        .w_fill()
                        .clearable();
                }
            });
        }
    }

    fn matches_day(&self, day: &str, library: &Library) -> bool {
        match self.period {
            Period::All => true,
            Period::Recent => library.recent.as_str() <= day && day <= library.today.as_str(),
            Period::Month => day.starts_with(&library.month),
            Period::Custom => {
                self.from.as_str() <= day
                    && (self.through.is_empty() || day <= self.through.as_str())
            }
        }
    }

    fn matches_name(&self, name: &str, needle: &str) -> bool {
        if !needle.is_empty() && !name.to_lowercase().contains(needle) {
            return false;
        }
        let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
        match self.kind {
            FileKind::All => true,
            FileKind::Pdf => ext.eq_ignore_ascii_case("pdf"),
            FileKind::Image => [
                "png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "heic", "avif", "svg",
            ]
            .iter()
            .any(|kind| ext.eq_ignore_ascii_case(kind)),
            FileKind::Extension => {
                let query = self.extension.trim().trim_start_matches('.');
                query.is_empty() || ext.eq_ignore_ascii_case(query)
            }
        }
    }
}

enum TagNotice {
    Conflict(String),
    Status(crate::i18n::Notice),
}
