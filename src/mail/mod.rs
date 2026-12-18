pub mod attachment;
pub mod document;
use attachment::Attachment;
use std::sync::Arc;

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
    pub html_text: String,
    pub images: HashMap<String, Bitmap>,
    pub attachments: Vec<Attachment>,
    pub raw: Arc<[u8]>,
    pub missing: Option<crate::cache::Missing>,
    pub cc: String,
    pub reply_to: String,
    pub message_id: Option<String>,
    pub references: Vec<String>,
    pub suspicious_sender: bool,
}

pub fn open(path: &Path) -> Result<Letter, &'static str> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("eml"))
    {
        return Err(zh::BAD_MAIL);
    }
    let raw = std::fs::read(path).map_err(|_| zh::READ_FAILED)?;
    parse_owned(raw.into())
}

pub fn parse(raw: &[u8]) -> Result<Letter, &'static str> {
    parse_owned(raw.into())
}

pub fn addresses(value: Option<&mail_parser::Address<'_>>) -> String {
    value
        .into_iter()
        .flat_map(|a| a.iter())
        .filter_map(|a| a.address())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn decode_image(bytes: &[u8]) -> Option<Bitmap> {
    if bytes.starts_with(b"\x89PNG") {
        Bitmap::from_png(bytes).ok()
    } else if bytes.starts_with(b"\xff\xd8") {
        Bitmap::from_jpeg(bytes).ok()
    } else if bytes.starts_with(b"RIFF") {
        Bitmap::from_webp(bytes).ok()
    } else {
        None
    }
}

pub(crate) fn embedded_parts(message: &mail_parser::Message<'_>) -> Vec<usize> {
    let Some(document) = html_document(message) else {
        return Vec::new();
    };
    let embedded = embedded_ids(&document);
    message
        .attachments()
        .enumerate()
        .filter_map(|(index, part)| {
            let id = part.content_id()?;
            (embedded.contains(id) && decode_image(part.contents()).is_some()).then_some(index)
        })
        .collect()
}

fn html_document(message: &mail_parser::Message<'_>) -> Option<Document> {
    message.html_bodies().find_map(|part| match &part.body {
        PartType::Html(body) => Some(Document::html(body)),
        _ => None,
    })
}

fn embedded_ids(document: &Document) -> std::collections::HashSet<&str> {
    document
        .0
        .iter()
        .filter_map(|paragraph| match &paragraph.block {
            Block::Picture {
                source: Image::Embedded(key),
                ..
            } => Some(key.as_str()),
            _ => None,
        })
        .collect()
}

fn parse_owned(raw: Arc<[u8]>) -> Result<Letter, &'static str> {
    let message = MessageParser::default()
        .parse(raw.as_ref())
        .ok_or(zh::BAD_MAIL)?;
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
    let mut document = html_document(&message).unwrap_or_default();
    if document.0.is_empty() {
        document = Document::plain(plain.unwrap_or_default());
    }
    let embedded = embedded_ids(&document);
    let mut images = HashMap::new();
    let mut attachments = Vec::new();
    for part in message.attachments() {
        if let Some(id) = part.content_id()
            && embedded.contains(id)
            && let Some(image) = decode_image(part.contents())
        {
            images.insert(id.to_owned(), image);
            continue;
        }
        let fallback = if matches!(part.body, PartType::Message(_)) {
            zh::NESTED
        } else {
            zh::ATTACHMENT
        };
        let name = part.attachment_name().unwrap_or(fallback);
        attachments.push(Attachment::new(name, part.contents()));
    }
    Ok(Letter {
        name: name.into(),
        address: address.into(),
        recipient: addresses(message.to()),
        cc: addresses(message.cc()),
        raw: raw.clone(),
        missing: None,
        reply_to: addresses(message.reply_to()),
        message_id: message.message_id().map(str::to_owned),
        references: message
            .references()
            .as_text_list()
            // Without References, only a single In-Reply-To identifies an unambiguous ancestor.
            .or_else(|| {
                message
                    .in_reply_to()
                    .as_text_list()
                    .filter(|ids| ids.len() == 1)
            })
            .unwrap_or_default()
            .iter()
            .map(|s| s.to_string())
            .collect(),
        suspicious_sender: (name.contains('@') && !name.eq_ignore_ascii_case(address))
            || message.reply_to().is_some_and(|r| {
                r.iter().filter_map(|a| a.address()).any(|reply| {
                    let sender_domain = address
                        .rsplit_once('@')
                        .map(|(_, domain)| domain)
                        .unwrap_or_default();
                    reply
                        .rsplit_once('@')
                        .is_none_or(|(_, domain)| !sender_domain.eq_ignore_ascii_case(domain))
                })
            }),
        date: message
            .date()
            .map(|date| date.to_rfc822())
            .unwrap_or_default(),
        subject: message.subject().unwrap_or(zh::UNTITLED).into(),
        html_text: document.text(|_| true),
        plain: plain
            .map(str::to_owned)
            .unwrap_or_else(|| document.text(|_| true)),
        document,
        images,
        attachments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_header_and_legacy_body_are_decoded_before_layout() {
        let msg=parse(b"From: a@example.org\r\nSubject: =?UTF-8?B?5Y+R56Wo?=\r\nContent-Type: text/plain; charset=gb2312\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n=D6=D0=CE=C4").unwrap();
        assert_eq!(msg.subject, "发票");
        assert_eq!(msg.plain, "中文");
    }

    #[test]
    fn parses_inline_and_attached_content_and_keeps_original_bytes() {
        let raw = include_bytes!("../../assets/mail/ride.eml");
        let mail = parse(raw).unwrap();
        assert_eq!(mail.raw.as_ref(), raw);
        assert_eq!(mail.images["lake"].size(), (1600, 420));
        assert_eq!(mail.attachments.len(), 1);
        assert_eq!(mail.attachments[0].name, "环湖骑行路线.pdf");
        assert!(mail.attachments[0].data.starts_with(b"%PDF-"));
        let spoofed=parse(b"From: \"other@example.com\" <sender@example.org>\r\nReply-To: someone@other.example\r\nSubject: notice\r\n\r\nnotice").unwrap();
        assert!(spoofed.suspicious_sender);
    }

    #[test]
    fn extracts_values_and_distinct_cells_in_reading_order() {
        let bill = parse(include_bytes!("../../assets/mail/invoice.eml")).unwrap();
        assert!(bill.plain.contains("2026-12-15    ¥128.60"));
        assert!(bill.plain.ends_with("核对发票"));
        let trip = parse(include_bytes!("../../assets/mail/trip.eml")).unwrap();
        assert!(
            trip.document
                .0
                .iter()
                .any(|p| matches!(p.block, Block::Table(_)))
        );
        assert!(trip.plain.contains("06:40    北门"));
        assert!(trip.plain.ends_with("¥99.00"));
        let code = parse(include_bytes!("../../assets/mail/code.eml")).unwrap();
        assert!(code.plain.contains("083421"));
        let quote = parse(include_bytes!("../../assets/mail/quote.eml")).unwrap();
        assert!(quote.plain.contains("评审记录 45"));
        assert!(
            !quote
                .document
                .text(|p| p.quotes.is_empty())
                .contains("评审记录")
        );
    }

    #[test]
    fn retains_visible_text_and_only_web_targets() {
        let doc = Document::html(
            r#"<script>hidden</script><form><div>private</div></form>
        <p><a href="file:///tmp/x">local</a><a href="https://example.org/path">open</a></p>
        <img src="https://example.org/pixel" alt="image">"#,
        );
        assert_eq!(doc.text(|_| true), "localopen\nimage");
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
