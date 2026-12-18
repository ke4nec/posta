use crate::mail::{
    decode_image,
    document::{Block, Document, Image},
};
use cpui::{Bitmap, Ui};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
};
use url::Url;

#[derive(Default)]
pub struct RemoteImages {
    pub loaded: HashMap<Url, Bitmap>,
    pub failed: bool,
    receiving: Option<Receiver<(Url, Option<Bitmap>)>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for RemoteImages {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl RemoteImages {
    pub fn pending(&self) -> bool {
        self.receiving.is_some()
    }

    fn unloaded<'a>(
        &'a self,
        doc: &'a Document,
        expanded: &'a HashSet<usize>,
    ) -> impl Iterator<Item = &'a Url> {
        doc.0.iter().filter_map(move |p| match &p.block {
            Block::Picture {
                source: Image::Remote(url),
                ..
            } if p.visible(expanded) && !self.loaded.contains_key(url) => Some(url),
            _ => None,
        })
    }

    pub fn has_unloaded(&self, doc: &Document, expanded: &HashSet<usize>) -> bool {
        self.unloaded(doc, expanded).next().is_some()
    }

    pub fn allow(&mut self, doc: &Document, expanded: &HashSet<usize>) {
        if self.pending() {
            return;
        }
        let urls: HashSet<_> = self.unloaded(doc, expanded).cloned().collect();
        if urls.is_empty() {
            return;
        }
        let cancel = self.cancel.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        self.receiving = Some(rx);
        self.failed = false;
        thread::spawn(move || {
            let client = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build();
            for url in urls {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let image = client.as_ref().ok().and_then(|c| download(c, &url));
                if tx.send((url, image)).is_err() {
                    break;
                }
            }
        });
    }

    pub fn update(&mut self, ui: &mut Ui<'_>) {
        if let Some(rx) = &self.receiving {
            loop {
                match rx.try_recv() {
                    Ok((url, Some(image))) => {
                        self.loaded.insert(url, image);
                    }
                    Ok((_, None)) => self.failed = true,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.receiving = None;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        ui.request_repaint_after(Duration::from_millis(50));
                        break;
                    }
                }
            }
        }
    }
}

fn download(client: &reqwest::blocking::Client, url: &Url) -> Option<Bitmap> {
    const LIMIT: u64 = 12 * 1024 * 1024;
    let response = client.get(url.clone()).send().ok()?;
    if !response.status().is_success() || response.content_length().is_some_and(|n| n > LIMIT) {
        return None;
    }
    let mut bytes = Vec::new();
    response.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    decode_image(&bytes)
}
