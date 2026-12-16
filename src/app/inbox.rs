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

#[derive(Default, PartialEq, Copy, Clone)]
pub enum Folder {
    #[default]
    Inbox,
    Starred,
    Account(usize),
}

impl Folder {
    pub fn title(self) -> &'static str {
        match self {
            Self::Inbox => zh::INBOX,
            Self::Starred => zh::STARS,
            Self::Account(id) => zh::ACCOUNT_NAMES[id],
        }
    }
}

#[derive(Default, PartialEq, Copy, Clone)]
pub enum Filter {
    #[default]
    All,
    Unread,
    Attachment,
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
    pub headers: Vec<Header>,
    pub visible: Vec<usize>,
    pub selected: Option<usize>,
    pub unread: [usize; 3],
    pub folder: Folder,
    pub filter: Filter,
    pub query: String,
    pub pending: usize,
}

impl Inbox {
    pub fn sample() -> Self {
        let mut samples: Vec<_> = SAMPLES
            .iter()
            .map(|bytes| mail::parse(bytes).expect("bundled EML"))
            .collect();
        let lake = cpui::Bitmap::from_png(include_bytes!("../../assets/lake.png"))
            .expect("design illustration");
        samples[0].images.insert("lake".to_owned(), lake);
        samples[0].attachments.push(zh::ROUTE.into());
        let headers = Self::generate(0..100_000);
        let mut unread = [0; 3];
        for h in &headers {
            unread[h.account] += usize::from(h.unread);
        }
        Self {
            samples,
            visible: (0..headers.len()).collect(),
            headers,
            selected: Some(0),
            unread,
            folder: Folder::Inbox,
            filter: Filter::All,
            query: String::new(),
            pending: 0,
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

    pub fn refresh(&mut self) {
        let needle = self.query.trim().to_lowercase();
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
                };
                in_folder && matched[h.sample] && (self.filter != Filter::Unread || h.unread)
            }));
        if !self.selected.is_some_and(|id| self.visible.contains(&id)) {
            self.selected = self.visible.first().copied();
        }
    }

    pub fn current(&self) -> Option<&Letter> {
        self.selected
            .map(|id| &self.samples[self.headers[id].sample])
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
