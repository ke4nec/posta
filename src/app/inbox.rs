use crate::{
    mail::{self, Letter},
    zh,
};
use std::ops::Range;

const SAMPLES: [&[u8]; 7] = [
    include_bytes!("../../assets/mail/ride.eml"),
    include_bytes!("../../assets/mail/quote.eml"),
    include_bytes!("../../assets/mail/invoice.eml"),
    include_bytes!("../../assets/mail/digest.eml"),
    include_bytes!("../../assets/mail/review.eml"),
    include_bytes!("../../assets/mail/trip.eml"),
    include_bytes!("../../assets/mail/code.eml"),
];

pub use crate::components::library::{Filter, Folder};

impl Folder {
    pub fn title(self) -> &'static str {
        match self {
            Self::Inbox => crate::i18n::label!("inbox"),
            Self::Starred => crate::i18n::label!("stars"),
            Self::Account(_) | Self::Server(_) => crate::i18n::label!("mailbox"),
        }
    }
}

pub struct Header {
    pub sample: usize,
    pub account: usize,
    pub time: &'static str,
    pub unread: bool,
    pub starred: bool,
}

pub struct Inbox {
    pub samples: Vec<Letter>,
    pub records: Vec<crate::sync::Record>,
    pub labels: Vec<String>,
    pub folders: Vec<(String, String)>,
    pub headers: Vec<Header>,
    pub visible: Vec<usize>,
    pub selected: Option<usize>,
    pub unread: Vec<usize>,
    pub folder: Folder,
    pub filter: Filter,
    pub query: String,
    pub library: crate::components::library::Library,
    pub pending: usize,
    pub arrivals: std::collections::HashSet<i64>,
}

impl Inbox {
    pub fn live(
        accounts: &[crate::account::Account],
        records: Vec<crate::sync::Record>,
        folders: Vec<(String, String)>,
    ) -> Self {
        let labels = accounts
            .iter()
            .map(|a| a.short_name(accounts).to_owned())
            .collect();
        let mut unread = vec![0; accounts.len()];
        let mut headers = Vec::new();
        for (index, record) in records.iter().enumerate() {
            if let Some(account) = accounts.iter().position(|a| a.id == record.account) {
                if record.unread && record.folder == "INBOX" {
                    unread[account] += 1;
                }
                headers.push(Header {
                    sample: index,
                    account,
                    time: "",
                    unread: record.unread,
                    starred: record.starred,
                });
            }
        }
        let mut inbox = Self {
            records,
            labels,
            folders,
            samples: Vec::new(),
            headers,
            unread,
            visible: Vec::new(),
            selected: None,
            folder: Folder::Inbox,
            filter: Filter::All,
            query: String::new(),
            library: Default::default(),
            pending: 0,
            arrivals: Default::default(),
        };
        inbox.refresh();
        inbox
    }

    pub fn title(&self, accounts: &[crate::account::Account]) -> String {
        if self.library.active() {
            if let Some(id) = self.library.smart
                && let Some((_, name, _)) = self.library.catalog.searches.iter().find(|v| v.0 == id)
            {
                return name.clone();
            }
            if !self.library.criteria.contact.is_empty() {
                return crate::i18n::label!("contact-mail").into();
            }
            return crate::i18n::label!("search-results").into();
        }
        match self.folder {
            Folder::Account(i) => self.labels[i].clone(),
            Folder::Server(i) => {
                let (owner, name) = &self.folders[i];
                zh::folder_name(name, accounts.iter().any(|a| a.id == *owner && a.pop))
            }
            other => other.title().into(),
        }
    }

    pub fn key(&self) -> Option<i64> {
        self.selected
            .and_then(|i| self.records.get(self.headers[i].sample))
            .map(|r| r.key)
    }

    pub fn sample() -> Self {
        let samples: Vec<_> = SAMPLES
            .iter()
            .map(|bytes| mail::parse(bytes).expect("bundled EML"))
            .collect();
        let headers = Self::generate(0..100_000);
        let mut unread = [0; 3];
        for h in &headers {
            unread[h.account] += usize::from(h.unread);
        }
        Self {
            samples,
            records: Vec::new(),
            labels: zh::ACCOUNT_NAMES.iter().map(|s| s.to_string()).collect(),
            folders: Vec::new(),
            visible: (0..headers.len()).collect(),
            headers,
            selected: Some(0),
            unread: unread.to_vec(),
            folder: Folder::Inbox,
            filter: Filter::All,
            query: String::new(),
            library: Default::default(),
            pending: 0,
            arrivals: Default::default(),
        }
    }

    pub(super) fn swap_accounts(&mut self, first: usize, second: usize) {
        self.labels.swap(first, second);
        self.unread.swap(first, second);
        let remap = |index: &mut usize| {
            if *index == first {
                *index = second;
            } else if *index == second {
                *index = first;
            }
        };
        for header in &mut self.headers {
            remap(&mut header.account);
        }
        if let Folder::Account(index) = &mut self.folder {
            remap(index);
        }
    }

    pub fn generate(ids: Range<usize>) -> Vec<Header> {
        ids.map(|id| {
            let sample = id % SAMPLES.len();
            let (account, time) = [
                (0, "10:42"),
                (1, "09:18"),
                (0, "08:56"),
                (2, "08:30"),
                (1, "08:20"),
                (0, "08:05"),
                (1, "07:40"),
            ][sample];
            Header {
                sample,
                account,
                time,
                unread: id == 1 || id == 2 || id.is_multiple_of(13) && id > 0,
                starred: id == 2 || id == 5,
            }
        })
        .collect()
    }

    pub fn append(&mut self, incoming: Vec<Header>) {
        self.pending += incoming.len();
        for item in incoming {
            self.unread[item.account] += usize::from(item.unread);
            self.headers.push(item);
        }
    }

    pub fn row_key(&self, row: usize) -> Option<i64> {
        let id = *self.visible.get(row)?;
        self.records.get(self.headers[id].sample).map(|r| r.key)
    }

    pub fn reveal_new(&mut self) {
        if !self.arrivals.is_empty() {
            for &id in &self.visible {
                self.arrivals
                    .remove(&self.records[self.headers[id].sample].key);
            }
        }
        self.pending = 0;
        self.refresh();
    }

    pub fn refresh(&mut self) {
        let needle = self.query.trim().to_lowercase();
        if self.samples.is_empty() {
            self.visible.clear();
            self.pending = 0;
            self.library.criteria.keyword.clone_from(&self.query);
            let criteria = &self.library.criteria;
            if self.library.invalid {
                self.selected = None;
                return;
            }
            let filter = self.library.active().then(|| {
                let group = self
                    .library
                    .catalog
                    .tags
                    .iter()
                    .filter(|t| Some(t.parent) == criteria.group)
                    .map(|t| t.id)
                    .collect();
                (
                    crate::catalog::Days::new(criteria, &self.library.month),
                    group,
                )
            });
            for (id, h) in self.headers.iter().enumerate() {
                let r = &self.records[h.sample];
                let inside = if let Some((days, group)) = &filter {
                    criteria.matching(r, days, group)
                } else {
                    match self.folder {
                        Folder::Inbox => r.folder == "INBOX",
                        Folder::Account(account) => h.account == account && r.folder == "INBOX",
                        Folder::Starred => h.starred && !r.junk && !r.trash,
                        Folder::Server(i) => self.folders.get(i).is_some_and(|(account, name)| {
                            *account == r.account && *name == r.folder
                        }),
                    }
                };
                if inside
                    && (self.filter != Filter::Unread || h.unread)
                    && (self.filter != Filter::Attachment || r.attachment)
                {
                    self.visible.push(id);
                    if !self.arrivals.is_empty() && self.arrivals.contains(&r.key) {
                        self.pending += 1;
                    }
                }
            }
            match criteria.sort {
                1 => self.visible.sort_by_key(|i| !self.headers[*i].starred),
                2 => self.visible.sort_by_key(|i| {
                    std::cmp::Reverse(self.records[self.headers[*i].sample].priority)
                }),
                _ => {}
            }
            if !self.selected.is_some_and(|i| self.visible.contains(&i)) {
                self.selected = self.visible.first().copied();
            }
            return;
        }
        let matched: Vec<_> = self
            .samples
            .iter()
            .enumerate()
            .map(|(n, mail)| {
                let matches_query = needle.is_empty()
                    || [&mail.name, &mail.subject, &mail.address, &mail.plain]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&needle))
                    || zh::SAMPLE_PREVIEW[n].to_lowercase().contains(&needle);
                matches_query && (self.filter != Filter::Attachment || !mail.attachments.is_empty())
            })
            .collect();
        self.visible.clear();
        let end = self.headers.len() - self.pending;
        let base = end.min(100_000);
        self.visible
            .extend((base..end).rev().chain(0..base).filter(|&id| {
                let h = &self.headers[id];
                let in_folder = match self.folder {
                    Folder::Inbox => true,
                    Folder::Starred => h.starred,
                    Folder::Account(i) => h.account == i,
                    Folder::Server(_) => false,
                };
                in_folder && matched[h.sample] && (self.filter != Filter::Unread || h.unread)
            }));
        if !self.selected.is_some_and(|id| self.visible.contains(&id)) {
            self.selected = self.visible.first().copied();
        }
    }

    pub fn current(&self) -> Option<&Letter> {
        self.selected
            .and_then(|id| self.samples.get(self.headers[id].sample))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrival_keeps_identity_until_explicit_reveal() {
        let mut inbox = Inbox::sample();
        inbox.selected = Some(80_002);
        inbox.append(Inbox::generate(100_000..100_012));
        assert_eq!(inbox.visible[80_002], 80_002);
        inbox.pending = 0;
        inbox.refresh();
        assert_eq!(inbox.visible[0], 100_011);
        assert_eq!(inbox.selected, Some(80_002));
        assert_eq!(inbox.visible[80_014], 80_002);
    }
}
