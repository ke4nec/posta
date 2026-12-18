use std::{
    fs::OpenOptions,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone)]
pub struct Attachment {
    pub name: String,
    pub data: Arc<[u8]>,
    pub disguised: bool,
    unnamed: bool,
}

fn directional(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{061c}')
}

fn truncate_utf16(s: &str, limit: usize) -> &str {
    let mut length = 0;
    for (i, ch) in s.char_indices() {
        length += ch.len_utf16();
        if length > limit {
            return &s[..i];
        }
    }
    s
}

pub fn safe_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|&c| !directional(c))
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut name = clean.trim_matches([' ', '.']).to_owned();
    if name.is_empty() {
        return "attachment".into();
    }
    let first = name.split('.').next().unwrap().trim_end().to_uppercase();
    let numbered = first
        .strip_prefix("COM")
        .or_else(|| first.strip_prefix("LPT"));
    if matches!(
        first.as_str(),
        "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$"
    ) || numbered.is_some_and(|n| {
        matches!(
            n,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        )
    }) {
        name.insert(0, '_');
    }
    let (stem, suffix) = split_name(&name);
    format!(
        "{}{}",
        truncate_utf16(stem, 160),
        truncate_utf16(suffix, 36)
    )
}

fn split_name(name: &str) -> (&str, &str) {
    name.rfind('.').map_or((name, ""), |i| name.split_at(i))
}

pub fn name_warning(name: &str) -> Option<&'static str> {
    if name.chars().any(directional) {
        Some(crate::i18n::label!("file-name-direction-controls-removed"))
    } else if !supported_document(name) {
        Some(crate::i18n::label!("risk"))
    } else {
        None
    }
}

fn supported_document(name: &str) -> bool {
    let (_, ext) = split_name(name);
    matches!(
        ext.to_ascii_lowercase().as_str(),
        ".pdf"
            | ".txt"
            | ".jpg"
            | ".jpeg"
            | ".png"
            | ".gif"
            | ".webp"
            | ".mp3"
            | ".mp4"
            | ".wav"
            | ".docx"
            | ".xlsx"
            | ".pptx"
    )
}

impl Attachment {
    pub fn new(name: &str, data: impl Into<Arc<[u8]>>) -> Self {
        Self {
            name: safe_name(name),
            unnamed: name.is_empty(),
            data: data.into(),
            disguised: name.chars().any(directional),
        }
    }

    pub fn from_part(part: &mail_parser::MessagePart<'_>) -> Self {
        use mail_parser::{MimeHeaders, PartType};

        match part.attachment_name() {
            None if matches!(part.body, PartType::Message(_)) => Self::unnamed_eml(part.contents()),
            name => Self::new(name.unwrap_or_default(), part.contents()),
        }
    }

    fn unnamed_eml(data: impl Into<Arc<[u8]>>) -> Self {
        Self {
            name: "attachment.eml".into(),
            unnamed: true,
            data: data.into(),
            disguised: false,
        }
    }

    /// `safe_name` trims leading dots and replaces empty input, so `""` and `".eml"`
    /// preserve unnamed draft attachments without colliding with named or legacy rows.
    pub fn draft_name(&self) -> &str {
        if !self.unnamed {
            &self.name
        } else if self.name == "attachment.eml" {
            ".eml"
        } else {
            ""
        }
    }

    pub fn from_draft(name: &str, data: impl Into<Arc<[u8]>>) -> Self {
        if name == ".eml" {
            Self::unnamed_eml(data)
        } else {
            Self::new(name, data)
        }
    }

    pub fn eml(subject: &str, raw: Arc<[u8]>) -> Self {
        let mut file = Self::new(&format!("{subject}.eml"), raw);
        // An empty or all-dot subject leaves only the extension after name cleanup.
        if !file.name.ends_with(".eml") {
            file.name = "message.eml".into();
        }
        file
    }

    pub fn display_name(&self) -> &str {
        if self.unnamed {
            crate::i18n::label!("mail-attachment")
        } else {
            &self.name
        }
    }

    pub fn can_open(&self) -> bool {
        !self.disguised && supported_document(&self.name)
    }

    pub fn save(&self, folder: &Path, cancel: &AtomicBool) -> io::Result<PathBuf> {
        let mut temp = tempfile::NamedTempFile::new_in(folder)?;
        for chunk in self.data.chunks(64 * 1024) {
            if cancel.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            temp.write_all(chunk)?;
        }
        temp.as_file().sync_all()?;
        let mut zone = temp.path().as_os_str().to_owned();
        zone.push(":Zone.Identifier");
        let mut stream = OpenOptions::new().write(true).create_new(true).open(zone)?;
        stream.write_all(b"[ZoneTransfer]\r\nZoneId=3\r\n")?;
        stream.sync_all()?;
        drop(stream);
        let (stem, suffix) = split_name(&self.name);
        for i in 0..=9999 {
            if cancel.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let filename = if i == 0 {
                self.name.clone()
            } else {
                format!("{stem} ({i}){suffix}")
            };
            let dest = folder.join(filename);
            match temp.persist_noclobber(&dest) {
                Ok(_) => return Ok(dest),
                Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => temp = e.file,
                Err(e) => return Err(e.error),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_extension_and_removes_direction_overrides() {
        assert_eq!(safe_name("CON.txt"), "_CON.txt");
        assert_eq!(safe_name("lpt9 .log "), "_lpt9 .log");
        let name = format!("..\\{}{}\u{202e}fdp.exe. ", "文".repeat(280), "x");
        let a = Attachment::new(&name, b"x".as_slice());
        assert!(a.disguised && !a.can_open());
        assert!(a.name.ends_with(".exe"));
        assert!(!a.name.contains(['\\', '\u{202e}']));
        assert!(a.name.encode_utf16().count() <= 200);
        for name in ["test.Ps1", "test.pdf.exe", "image.lnk", "app.cpl", "a.bat"] {
            assert!(!Attachment::new(name, Vec::new()).can_open());
        }
    }

    #[test]
    fn collision_and_cancellation_preserve_both_content_and_zone() {
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let a = Attachment::new("发票.pdf", b"one".as_slice());
        let first = a.save(dir.path(), &stop).unwrap();
        let b = Attachment::new("发票.pdf", b"two".as_slice());
        let next = b.save(dir.path(), &stop).unwrap();
        assert_eq!(std::fs::read(first).unwrap(), b"one");
        assert_eq!(std::fs::read(&next).unwrap(), b"two");
        let mut zone = next.into_os_string();
        zone.push(":Zone.Identifier");
        assert!(std::fs::read_to_string(zone).unwrap().contains("ZoneId=3"));
        stop.store(true, Ordering::Relaxed);
        assert_eq!(
            b.save(dir.path(), &stop).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
