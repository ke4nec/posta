use ego_tree::iter::Edge;
use scraper::{Html, Node};
use url::Url;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub link: Option<Url>,
}

#[derive(Debug)]
pub struct Run {
    pub text: String,
    pub style: Style,
}

#[derive(Debug)]
pub enum Image {
    Embedded(String),
    Remote(Url),
}

#[derive(Debug)]
pub enum Block {
    Text { heading: u8, runs: Vec<Run> },
    Picture { source: Image, alt: String },
}

#[derive(Debug)]
pub struct Paragraph {
    pub quote: usize,
    pub block: Block,
}

#[derive(Default, Debug)]
pub struct Document(pub Vec<Paragraph>);

pub fn web_url(value: &str) -> Option<Url> {
    Url::parse(value.trim()).ok().filter(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
    })
}

#[derive(Default)]
struct Builder {
    doc: Document,
    quote: usize,
    heading: u8,
    runs: Vec<Run>,
    space: bool,
}

impl Builder {
    fn push(&mut self, text: &str, style: &Style) {
        if text.is_empty() {
            return;
        }
        if let Some(last) = self.runs.last_mut().filter(|r| r.style == *style) {
            last.text.push_str(text);
        } else {
            self.runs.push(Run {
                text: text.into(),
                style: style.clone(),
            });
        }
    }

    fn inline(&mut self, text: &str, style: &Style) {
        for part in text.split_inclusive(|c: char| c.is_ascii_whitespace()) {
            let word = part.trim_ascii_end();
            if !word.is_empty() {
                if self.space && !self.runs.is_empty() {
                    self.push(" ", style);
                }
                self.push(word, style);
            }
            self.space = part.len() != word.len();
        }
    }

    fn finish(&mut self) {
        if !self.runs.is_empty() {
            self.doc.0.push(Paragraph {
                quote: self.quote,
                block: Block::Text {
                    heading: self.heading,
                    runs: std::mem::take(&mut self.runs),
                },
            });
        }
        self.space = false;
    }

    fn picture(&mut self, src: &str, alt: &str, style: &Style) {
        let source = if let Some(id) = src.strip_prefix("cid:") {
            Image::Embedded(id.to_owned())
        } else if let Some(url) = web_url(src) {
            Image::Remote(url)
        } else {
            self.inline(alt, style);
            return;
        };
        self.finish();
        self.doc.0.push(Paragraph {
            quote: self.quote,
            block: Block::Picture {
                source,
                alt: alt.to_owned(),
            },
        });
    }
}

impl Document {
    pub fn plain(value: &str) -> Self {
        let mut builder = Builder::default();
        for line in value.lines() {
            let content = line.trim_start_matches('>');
            builder.quote = line.len() - content.len();
            builder.push(
                if content.is_empty() { " " } else { content },
                &Style::default(),
            );
            builder.finish();
        }
        builder.doc
    }

    pub fn html(value: &str) -> Self {
        let parsed = Html::parse_document(value);
        let mut builder = Builder::default();
        let mut style = Style::default();
        let mut parents = Vec::new();
        let mut hidden = 0usize;
        // Iterative traversal preserves nested table order without recursing on untrusted depth.
        for edge in parsed.tree.root().traverse() {
            let (node, opening) = match edge {
                Edge::Open(node) => (node, true),
                Edge::Close(node) => (node, false),
            };
            let Node::Element(element) = node.value() else {
                if hidden == 0
                    && opening
                    && let Node::Text(text) = node.value()
                {
                    builder.inline(text, &style);
                }
                continue;
            };
            let name = element.name();
            if opening
                && (hidden > 0
                    || element.attr("hidden").is_some()
                    || matches!(
                        name,
                        "head"
                            | "style"
                            | "script"
                            | "form"
                            | "iframe"
                            | "object"
                            | "embed"
                            | "svg"
                            | "math"
                            | "template"
                            | "noscript"
                            | "audio"
                            | "video"
                            | "button"
                            | "textarea"
                    ))
            {
                hidden += 1;
                continue;
            }
            if hidden > 0 {
                hidden -= 1;
                continue;
            }
            if matches!(
                name,
                "p" | "div"
                    | "section"
                    | "article"
                    | "header"
                    | "footer"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "li"
                    | "blockquote"
                    | "table"
                    | "tr"
                    | "pre"
                    | "br"
                    | "hr"
            ) {
                builder.finish();
            }
            if !opening {
                if name == "blockquote" {
                    builder.quote -= 1;
                }
                if let Some((prior, heading)) = parents.pop() {
                    style = prior;
                    builder.heading = heading;
                }
                continue;
            }
            parents.push((style.clone(), builder.heading));
            match name {
                "blockquote" => builder.quote += 1,
                "strong" | "b" => style.bold = true,
                "i" | "em" => style.italic = true,
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    builder.heading = name.as_bytes()[1] - b'0';
                    style.bold = true;
                }
                "a" => style.link = element.attr("href").and_then(web_url),
                "li" => builder.push("•  ", &style),
                "td" | "th" => {
                    if !builder.runs.is_empty() {
                        builder.push("    ", &style);
                    }
                    style.bold |= name == "th";
                }
                "img" => builder.picture(
                    element.attr("src").unwrap_or(""),
                    element.attr("alt").unwrap_or(""),
                    &style,
                ),
                _ => {}
            }
        }
        builder.finish();
        builder.doc
    }

    pub fn text(&self, include_quotes: bool) -> String {
        self.0
            .iter()
            .filter(|p| include_quotes || p.quote == 0)
            .map(|p| match &p.block {
                Block::Text { runs, .. } => runs.iter().map(|r| r.text.as_str()).collect(),
                Block::Picture { alt, .. } => alt.clone(),
            })
            .collect::<Vec<String>>()
            .join("\n")
    }
}
