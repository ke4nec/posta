pub mod attachment;
mod css;
pub mod document;
use attachment::Attachment;
use std::sync::Arc;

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

pub fn open(path: &Path) -> Result<Letter, crate::i18n::Notice> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("eml"))
    {
        return Err(crate::i18n::Notice::BadMail);
    }
    let raw = std::fs::read(path).map_err(|_| crate::i18n::Notice::ReadFailed)?;
    parse_owned(raw.into())
}

pub fn parse(raw: &[u8]) -> Result<Letter, crate::i18n::Notice> {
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

fn parse_owned(raw: Arc<[u8]>) -> Result<Letter, crate::i18n::Notice> {
    let message = MessageParser::default()
        .parse(raw.as_ref())
        .ok_or(crate::i18n::Notice::BadMail)?;
    if message.headers().is_empty() {
        return Err(crate::i18n::Notice::BadMail);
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
        attachments.push(Attachment::from_part(part));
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
        subject: message.subject().unwrap_or_default().into(),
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

    #[test]
    fn applies_restricted_css_subset_and_cascade() {
        let doc = Document::html(
            r#"<html><head><style>
                /* comment */
                @media (prefers-color-scheme: dark) { p { color: #123456; } }
                @import url("https://example.org/a.css");
                body { background-color: #ffffff; padding: 20px; }
                .preheader { display: none; }
                p { color: red; font-size: 14px; }
                p.card { color: rgb(16, 32, 48); background-color: #f5f5f5; border: 1px solid #d0d7de; border-radius: 8px; padding: 12px 16px; }
                .card a:hover { color: #ff0000; }
                .muted::before { content: "x"; }
                .force { color: navy !important; }
                .mono { font-family: Consolas, monospace; text-decoration: underline line-through; }
            </style></head>
            <body>
                <span class="preheader">hidden preview</span>
                <p style="visibility:hidden">also hidden</p>
                <p class="card" style="color: green">hello</p>
                <p class="force" style="color: orange">important</p>
                <p><span class="mono">code</span></p>
                <p style="background: url(https://example.org/bg.png)">plain bg</p>
                <p style="font-size: 0px">clamped</p>
                /* unterminated comment safety check
            </body></html>"#,
        );
        assert_eq!(
            doc.text(|_| true),
            "hello\nimportant\ncode\nplain bg\nclamped\n/* unterminated comment safety check"
        );
        let Block::Text { layout, runs, .. } = &doc.0[0].block else {
            panic!("expected card paragraph");
        };
        assert_eq!(runs[0].style.color, Some(0x008000));
        assert_eq!(layout.bg, Some(0xf5f5f5));
        assert_eq!(layout.border, Some(0xd0d7de));
        assert_eq!(layout.radius, Some(8.0));
        assert_eq!(layout.padding, Some([12.0, 16.0, 12.0, 16.0]));
        assert_eq!(layout.font_size, Some(14.0));

        let Block::Text { runs, .. } = &doc.0[1].block else {
            panic!("expected important paragraph");
        };
        assert_eq!(runs[0].style.color, Some(0x000080));

        let Block::Text { runs, .. } = &doc.0[2].block else {
            panic!("expected mono paragraph");
        };
        assert!(runs[0].style.mono);
        assert!(runs[0].style.underline);
        assert!(runs[0].style.strikethrough);

        let Block::Text { layout, .. } = &doc.0[3].block else {
            panic!("expected plain bg paragraph");
        };
        assert_eq!(layout.bg, None);

        let Block::Text { layout, .. } = &doc.0[4].block else {
            panic!("expected font-size paragraph");
        };
        assert_eq!(layout.font_size, Some(14.0));
    }

    #[test]
    fn preserves_styled_elements_pre_lists_rules_and_breaks() {
        let doc = Document::html(
            r#"<div style="background:#eef4ff;border:1px solid #c6dafc;border-radius:6px;padding:10px">
                <p><b><u>粗下划线</u></b> <del>删除</del> <code>x=1</code> <mark>高亮</mark></p>
            </div>
            <pre>line 1
  indented</pre>
            <hr>
            <center>居中标题</center>
            <ol start="3"><li>第一项</li><li>第二项</li></ol>
            <p>第一行<br>第二行<br><br>新段落</p>"#,
        );
        assert!(doc.0.iter().any(|p| matches!(p.block, Block::Rule)));
        assert!(!doc.text(|_| true).contains("\n\n"));

        let Block::Text { layout, runs, .. } = &doc.0[0].block else {
            panic!("expected callout paragraph");
        };
        assert_eq!(layout.bg, Some(0xeef4ff));
        assert_eq!(layout.border, Some(0xc6dafc));
        assert_eq!(layout.padding, Some([10.0, 10.0, 10.0, 10.0]));
        assert!(runs.iter().any(|r| r.style.bold && r.style.underline));
        assert!(runs.iter().any(|r| r.style.strikethrough));
        assert!(runs.iter().any(|r| r.style.code && r.style.mono));
        assert!(runs.iter().any(|r| r.style.bg == Some(0xfff3a3)));

        let Block::Text { layout, runs, .. } = &doc.0[1].block else {
            panic!("expected pre block");
        };
        assert!(layout.pre);
        assert!(runs[0].style.mono);
        assert_eq!(runs[0].text, "line 1\n  indented");

        let Block::Text { layout, .. } = &doc.0[3].block else {
            panic!("expected centered block");
        };
        assert_eq!(layout.align, document::TextAlign::Center);

        let text = doc.text(|_| true);
        assert!(text.contains("3.  第一项"));
        assert!(text.contains("4.  第二项"));
        assert!(text.contains("第一行\n第二行"));
        assert!(text.contains("新段落"));
    }

    #[test]
    fn malformed_hex_colors_leave_the_email_readable() {
        let raw = concat!(
            "Content-Type: text/html; charset=utf-8\r\n\r\n",
            r##"<p style="color:#12345红">甲</p><p><font color="#12345红">乙</font></p>"##,
            r##"<p style="color:#123456d8">丙</p><p style="color:#123456d9">丁</p>"##,
        );
        let mail = parse(raw.as_bytes()).unwrap();
        assert_eq!(mail.html_text, "甲\n乙\n丙\n丁");
        let colors: Vec<_> = mail
            .document
            .0
            .iter()
            .map(|paragraph| match &paragraph.block {
                Block::Text { runs, .. } => runs[0].style.color,
                _ => panic!("expected text"),
            })
            .collect();
        assert_eq!(colors, [None, None, None, Some(0x123456)]);
    }

    #[test]
    fn visibility_can_be_restored_only_inside_displayed_subtrees() {
        let doc = Document::html(
            r#"<style>
                .removed { display:none !important }
                .hidden { visibility:hidden }
                .visible { visibility:visible }
            </style>
            <div class="removed" style="display:block; visibility:visible">
                <span class="visible">removed</span>
            </div>
            <div class="hidden" style="display:block">before
                <span>inherited</span><span class="visible">shown</span>after
                <img src="cid:photo" alt="hidden image"><hr>still hidden
            </div>
            <div style="visibility:hidden; visibility:visible">restored</div>
            <div style="display:none; display:block">included</div>"#,
        );
        assert_eq!(doc.text(|_| true), "shown\nrestored\nincluded");
    }

    #[test]
    fn grid_and_fallback_respect_both_visibility_properties() {
        let doc = Document::html(
            r#"<style>.hidden { visibility:collapse } .gone { display:none }</style>
            <table>
                <tr><td>A</td><td>B</td></tr>
                <tr><td class="gone" style="visibility:visible">removed</td>
                    <td class="hidden" style="display:table-cell">hidden</td></tr>
            </table>
            <table style="visibility:hidden">
                <tr><td>hidden</td><td style="visibility:visible">C</td></tr>
                <tr><td>hidden</td><td>hidden</td></tr>
                <tr><td style="visibility:visible">D</td>
                    <td>hidden<span style="visibility:visible">E</span></td><td>hidden</td></tr>
            </table>"#,
        );
        assert_eq!(doc.text(|_| true), "A    B\nC\nD    E");
    }

    #[test]
    fn breaks_respect_visibility_and_preserve_the_parent_style() {
        let doc = Document::html(
            r#"<div style="color:navy">A<br style="display:none">B<hr>C<hr style="visibility:hidden">D</div>"#,
        );
        assert_eq!(doc.text(|_| true), "AB\nCD");
        assert_eq!(doc.0.len(), 3);
        assert!(matches!(doc.0[1].block, Block::Rule));
        let Block::Text { runs, .. } = &doc.0[2].block else {
            panic!("expected text after the rule");
        };
        assert_eq!(runs[0].style.color, Some(0x000080));
    }

    #[test]
    fn hides_css_hidden_cells_from_grid_tables() {
        let doc = Document::html(
            r#"<style>.secret { display: none; } table.gone { display: none; }</style>
            <table class="gone"><tr><th>X</th><th>Y</th></tr><tr><td>1</td><td>2</td></tr></table>
            <table>
                <tr><th>A</th><th>B</th></tr>
                <tr><td>1</td><td class="secret">hidden-by-class</td></tr>
            </table>
            <table>
                <tr><th>C</th><th>D</th></tr>
                <tr><td>1</td><td style="display:none">hidden-inline</td></tr>
            </table>"#,
        );
        assert!(!doc.0.iter().any(|p| matches!(p.block, Block::Table(_))));
        let text = doc.text(|_| true);
        assert!(!text.contains("hidden-by-class"));
        assert!(!text.contains("hidden-inline"));
        assert!(!text.contains('X'));
    }

    #[test]
    fn css_overrides_tag_defaults_handles_alpha_border_and_wrappers() {
        let doc = Document::html(
            r#"<style>
                .plain { font-weight: normal; font-style: normal; text-decoration: none; }
                .solid { border-style: solid; }
                .tint { background-color: rgba(0, 0, 0, 0.06); }
                .hex-alpha { background-color: #00000010; }
                .wrap { background-color: #f4f4f4; padding: 20px; }
            </style>
            <p><b class="plain">b</b> <i class="plain">i</i> <u class="plain">u</u> <del class="plain">d</del></p>
            <p class="tint">no-black</p>
            <p class="hex-alpha">no-hex-black</p>
            <p style="border-color: #ff0000">no-border</p>
            <p class="solid" style="border-color: #ff0000">with-border</p>
            <p>line<br></p>
            <div class="wrap"><p>1</p><p>2</p><p>3</p></div>"#,
        );
        let Block::Text { runs, .. } = &doc.0[0].block else {
            panic!("expected overrides paragraph");
        };
        assert!(runs.iter().all(|r| !r.style.bold
            && !r.style.italic
            && !r.style.underline
            && !r.style.strikethrough));

        let Block::Text { layout, .. } = &doc.0[1].block else {
            panic!("expected rgba tint paragraph");
        };
        assert_eq!(layout.bg, None);

        let Block::Text { layout, .. } = &doc.0[2].block else {
            panic!("expected hex alpha paragraph");
        };
        assert_eq!(layout.bg, None);

        let Block::Text { layout, .. } = &doc.0[3].block else {
            panic!("expected border-color only paragraph");
        };
        assert_eq!(layout.border, None);

        let Block::Text { layout, .. } = &doc.0[4].block else {
            panic!("expected solid border paragraph");
        };
        assert_eq!(layout.border, Some(0xff0000));

        assert!(!doc.text(|_| true).contains("\n\n"));

        let Block::Text { layout, .. } = &doc.0[6].block else {
            panic!("expected wrapped paragraph");
        };
        assert_eq!(layout.bg, None);
        assert_eq!(layout.padding, None);
    }

    #[test]
    fn parses_image_dimensions_container_max_width_and_relative_font_sizes() {
        let doc = Document::html(
            r#"<style>
                .icon { width: 28px; max-height: 28px; }
                .hero { max-width: 360px; }
                .small-body { font-size: 12px; }
            </style>
            <center><img src="https://example.org/banner.png" width="420" height="210" alt="banner"></center>
            <div class="hero"><img src="https://example.org/card.png" style="width: 100%" alt="card"></div>
            <table width="320"><tr><td><img src="https://example.org/btn.png" width="100%" alt="btn"></td></tr></table>
            <img class="icon" src="https://example.org/icon.png" width="96" alt="icon">
            <div class="small-body">
                <p style="font-size: 1.5em">relative em</p>
                <p style="font-size: 100%">relative pct</p>
            </div>"#,
        );
        let Block::Picture { size, align, .. } = &doc.0[0].block else {
            panic!("expected centered banner image");
        };
        assert_eq!(size.width, Some(420.0));
        assert_eq!(size.height, Some(210.0));
        assert_eq!(*align, document::TextAlign::Center);

        let Block::Picture { size, .. } = &doc.0[1].block else {
            panic!("expected hero-constrained image");
        };
        assert_eq!(size.width, None);
        assert_eq!(size.max_width, Some(360.0));

        let Block::Picture { size, .. } = &doc.0[2].block else {
            panic!("expected table-constrained image");
        };
        assert_eq!(size.max_width, Some(320.0));

        let Block::Picture { size, .. } = &doc.0[3].block else {
            panic!("expected css-overridden icon image");
        };
        assert_eq!(size.width, Some(28.0));
        assert_eq!(size.max_height, Some(28.0));

        let Block::Text { layout, .. } = &doc.0[4].block else {
            panic!("expected relative em paragraph");
        };
        assert_eq!(layout.font_size, Some(18.0));

        let Block::Text { layout, .. } = &doc.0[5].block else {
            panic!("expected relative pct paragraph");
        };
        assert_eq!(layout.font_size, Some(12.0));
    }

    #[test]
    fn rejects_unterminated_css_comment_without_leaking_rules() {
        let doc = Document::html(r#"<style>/* unclosed p { color: red; }</style><p>safe</p>"#);
        let Block::Text { runs, .. } = &doc.0[0].block else {
            panic!("expected paragraph");
        };
        assert_eq!(runs[0].style.color, None);
    }
}
