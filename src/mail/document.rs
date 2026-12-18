use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use ego_tree::iter::Edge;
use scraper::{ElementRef, Html, Node};
use url::Url;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub color: Option<u32>,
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
pub struct Table {
    pub rows: Vec<Vec<TableCell>>,
    pub content_key: u64,
}

#[derive(Debug, Hash)]
pub struct TableCell {
    pub text: String,
    pub header: bool,
}

#[derive(Debug)]
pub enum Block {
    Text { heading: u8, runs: Vec<Run> },
    Picture { source: Image, alt: String },
    Table(Table),
}

#[derive(Debug)]
pub struct Paragraph {
    pub quotes: Box<[usize]>,
    pub block: Block,
}

impl Paragraph {
    pub fn visible(&self, expanded: &HashSet<usize>) -> bool {
        self.quotes.iter().all(|id| expanded.contains(id))
    }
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
    quotes: Vec<usize>,
    next_quote: usize,
    heading: u8,
    runs: Vec<Run>,
    space: bool,
}

impl Builder {
    fn open_quote(&mut self) {
        self.quotes.push(self.next_quote);
        self.next_quote += 1;
    }

    fn append(&mut self, block: Block) {
        // Limit indentation and UI recursion for deeply nested mail. The full
        // text of deeper replies stays inside the fourth disclosure.
        self.doc.0.push(Paragraph {
            quotes: self.quotes[..self.quotes.len().min(4)].into(),
            block,
        });
    }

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
            let runs = std::mem::take(&mut self.runs);
            self.append(Block::Text {
                heading: self.heading,
                runs,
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
        self.append(Block::Picture {
            source,
            alt: alt.to_owned(),
        });
    }
}

// Keep simple data grids together. Nested layouts and cells containing links or
// pictures pass through the normal traversal so that no content is flattened away.
fn grid(table: ElementRef<'_>) -> Option<Table> {
    let mut rows = Vec::new();
    for el in table.descendent_elements().skip(1) {
        if el.value().attr("hidden").is_some() {
            return None;
        }
        match el.value().name() {
            "thead" | "tbody" | "tfoot" | "td" | "th" | "b" | "strong" | "span" | "i" | "em" => {}
            "tr" => {
                let row: Vec<_> = el
                    .child_elements()
                    .filter(|cell| matches!(cell.value().name(), "td" | "th"))
                    .map(|cell| TableCell {
                        text: cell
                            .text()
                            .collect::<String>()
                            .split_ascii_whitespace()
                            .collect::<Vec<_>>()
                            .join(" "),
                        header: cell.value().name() == "th",
                    })
                    .collect();
                if !row.is_empty() {
                    rows.push(row);
                }
            }
            _ => return None,
        }
    }
    if rows.len() < 2 || rows[0].len() < 2 || rows.iter().any(|r| r.len() != rows[0].len()) {
        return None;
    }
    // Compute the key once while parsing so scrolling never hashes every cell again.
    let mut key = DefaultHasher::new();
    rows.hash(&mut key);
    Some(Table {
        rows,
        content_key: key.finish(),
    })
}

fn inline_style(style: &mut Style, el: &scraper::node::Element) {
    let mut color = el.attr("color");
    if let Some(css) = el.attr("style") {
        for declaration in css.split(';') {
            if let Some((k, v)) = declaration.split_once(':') {
                let value = v.trim();
                match k.trim().to_ascii_lowercase().as_str() {
                    "color" => color = Some(value),
                    "font-weight" => {
                        style.bold = matches!(value, "bold" | "600" | "700" | "800" | "900")
                    }
                    "font-style" => style.italic = value == "italic",
                    _ => {}
                }
            }
        }
    }
    if let Some(value) = color.and_then(|v| v.strip_prefix('#')) {
        let hex = if value.len() == 3 {
            value.chars().flat_map(|c| [c, c]).collect()
        } else {
            value.to_owned()
        };
        if hex.len() == 6
            && let Ok(rgb) = u32::from_str_radix(&hex, 16)
        {
            style.color = Some(rgb);
        }
    }
}

impl Document {
    pub fn plain(value: &str) -> Self {
        let mut builder = Builder::default();
        for line in value.lines() {
            let content = line.trim_start_matches('>');
            let depth = (line.len() - content.len()).min(4);
            builder.quotes.truncate(depth);
            while builder.quotes.len() < depth {
                builder.open_quote();
            }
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
                    builder.quotes.pop();
                }
                if let Some((prior, heading)) = parents.pop() {
                    style = prior;
                    builder.heading = heading;
                }
                continue;
            }
            if name == "table"
                && let Some(table) = ElementRef::wrap(node).and_then(grid)
            {
                builder.append(Block::Table(table));
                hidden = 1;
                continue;
            }
            parents.push((style.clone(), builder.heading));
            inline_style(&mut style, element);
            match name {
                "blockquote" => builder.open_quote(),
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

    pub fn text(&self, include: impl Fn(&Paragraph) -> bool) -> String {
        self.0
            .iter()
            .filter(|p| include(p))
            .map(|p| match &p.block {
                Block::Text { runs, .. } => runs.iter().map(|r| r.text.as_str()).collect(),
                Block::Picture { alt, .. } => alt.clone(),
                Block::Table(table) => table
                    .rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|cell| cell.text.as_str())
                            .collect::<Vec<_>>()
                            .join("    ")
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            })
            .collect::<Vec<String>>()
            .join("\n")
    }
}
