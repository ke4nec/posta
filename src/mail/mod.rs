pub mod document;

use crate::zh;
use cpui::Bitmap;
use document::{Block, Document, Image};
use mail_parser::{MessageParser, MimeHeaders, PartType};
use std::collections::HashMap;
use std::path::Path;

pub struct Letter {
    pub name: String,
    pub address: String,
    pub recipient: String,
    pub date: String,
    pub subject: String,
    pub document: Document,
    pub plain: String,
    pub images: HashMap<String, Bitmap>,
    pub attachments: Vec<String>,
}

pub fn open(path: &Path) -> Result<Letter, &'static str> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("eml"))
    {
        return Err(zh::BAD_MAIL);
    }
    let raw = std::fs::read(path).map_err(|_| zh::READ_FAILED)?;
    parse(&raw)
}

pub fn parse(raw: &[u8]) -> Result<Letter, &'static str> {
    let message = MessageParser::default().parse(raw).ok_or(zh::BAD_MAIL)?;
    if message.headers().is_empty() {
        return Err(zh::BAD_MAIL);
    }
    let sender = message.from().and_then(|a| a.first());
    let address = sender.and_then(|a| a.address()).unwrap_or("");
    let name = sender.and_then(|a| a.name()).unwrap_or(address);
    let plain = message.text_bodies().find_map(|part| match &part.body {
        PartType::Text(body) => Some(body.as_ref()),
        _ => None,
    });
    let mut document = message
        .html_bodies()
        .find_map(|part| match &part.body {
            PartType::Html(body) => Some(Document::html(body)),
            _ => None,
        })
        .unwrap_or_default();
    if document.0.is_empty() {
        document = Document::plain(plain.unwrap_or_default());
    }
    let mut images = HashMap::new();
    let mut attachments = Vec::new();
    for part in message.attachments() {
        if let Some(id) = part.content_id()
            && document.0.iter().any(|p| matches!(&p.block, Block::Picture { source: Image::Embedded(key), .. } if key == id))
            && let Ok(image) = Bitmap::from_png(part.contents())
        {
            images.insert(id.to_owned(), image);
        } else {
            attachments.push(part.attachment_name().unwrap_or(zh::ATTACHMENT).to_owned());
        }
    }
    Ok(Letter {
        name: name.into(),
        address: address.into(),
        recipient: message
            .to()
            .and_then(|a| a.first())
            .and_then(|a| a.address())
            .unwrap_or("")
            .into(),
        date: message
            .date()
            .map(|date| date.to_rfc822())
            .unwrap_or_default(),
        subject: message.subject().unwrap_or(zh::UNTITLED).into(),
        plain: plain
            .map(str::to_owned)
            .unwrap_or_else(|| document.text(true)),
        document,
        images,
        attachments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_values_and_distinct_cells_in_reading_order() {
        let bill = parse(include_bytes!("../../assets/mail/invoice.eml")).unwrap();
        assert!(bill.plain.contains("2026-12-15    ¥128.60"));
        assert!(bill.plain.ends_with("核对发票"));
        let trip = parse(include_bytes!("../../assets/mail/trip.eml")).unwrap();
        assert!(trip.plain.contains("06:40    北门"));
        assert!(trip.plain.ends_with("¥99.00"));
        let code = parse(include_bytes!("../../assets/mail/code.eml")).unwrap();
        assert!(code.plain.contains("083421"));
        let quote = parse(include_bytes!("../../assets/mail/quote.eml")).unwrap();
        assert!(quote.plain.contains("评审记录 45"));
        assert!(!quote.document.text(false).contains("评审记录"));
    }

    #[test]
    fn retains_visible_text_and_only_web_targets() {
        let doc = Document::html(
            r#"<script>hidden</script><form><div>private</div></form>
        <p><a href="file:///tmp/x">local</a><a href="https://example.org/path">open</a></p>
        <img src="https://example.org/pixel" alt="image">"#,
        );
        assert_eq!(doc.text(true), "localopen\nimage");
        let Block::Text { runs, .. } = &doc.0[0].block else {
            panic!()
        };
        assert!(runs[0].style.link.is_none());
        assert_eq!(
            runs[1].style.link.as_ref().unwrap().host_str(),
            Some("example.org")
        );
        assert!(matches!(
            doc.0[1].block,
            Block::Picture {
                source: Image::Remote(_),
                ..
            }
        ));
    }
}
