use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use ego_tree::iter::Edge;
use scraper::{ElementRef, Html, Node};
use url::Url;

use super::css;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlign {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoxStyle {
    pub align: TextAlign,
    pub bg: Option<u32>,
    pub border: Option<u32>,
    pub radius: Option<f32>,
    pub padding: Option<[f32; 4]>,
    pub font_size: Option<f32>,
    pub max_width: Option<f32>,
    pub pre: bool,
}

impl BoxStyle {
    fn inherited(&self) -> Self {
        Self {
            align: self.align,
            font_size: self.font_size,
            max_width: self.max_width,
            pre: self.pre,
            ..Self::default()
        }
    }

    pub fn has_box(&self) -> bool {
        self.bg.is_some()
            || self.border.is_some()
            || self.padding.is_some_and(|p| p.iter().any(|&v| v > 0.0))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub mono: bool,
    pub code: bool,
    pub color: Option<u32>,
    pub bg: Option<u32>,
    pub link: Option<Url>,
}

#[derive(Debug)]
pub struct Run {
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImageSize {
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub max_width: Option<f32>,
    pub max_height: Option<f32>,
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
    Text {
        heading: u8,
        layout: BoxStyle,
        runs: Vec<Run>,
    },
    Picture {
        source: Image,
        alt: String,
        size: ImageSize,
        align: TextAlign,
    },
    Table(Table),
    Rule,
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
    layout: BoxStyle,
    runs: Vec<Run>,
    space: bool,
    pending_cell_gap: bool,
    list_stack: Vec<Option<usize>>,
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
        if self.pending_cell_gap {
            self.pending_cell_gap = false;
            self.runs.push(Run {
                text: "    ".into(),
                style: Style::default(),
            });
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

    fn line_break(&mut self, style: &Style) {
        if self.runs.is_empty() {
            return;
        }
        if self.runs.last().is_some_and(|run| run.text.ends_with('\n')) {
            self.finish();
            return;
        }
        self.push("\n", style);
        self.space = false;
    }

    fn finish(&mut self) {
        self.pending_cell_gap = false;
        if !self.layout.pre
            && let Some(last) = self.runs.last_mut()
        {
            let trimmed = last.text.trim_end_matches('\n').len();
            if trimmed != last.text.len() {
                last.text.truncate(trimmed);
                if last.text.is_empty() {
                    self.runs.pop();
                }
            }
        }
        if !self.runs.is_empty() {
            let runs = std::mem::take(&mut self.runs);
            self.append(Block::Text {
                heading: self.heading,
                layout: self.layout.clone(),
                runs,
            });
        }
        self.space = false;
    }

    fn picture(&mut self, src: &str, alt: &str, size: ImageSize, style: &Style) {
        let source = if let Some(id) = src.strip_prefix("cid:") {
            Image::Embedded(id.to_owned())
        } else if let Some(url) = web_url(src) {
            Image::Remote(url)
        } else {
            self.inline(alt, style);
            return;
        };
        let align = self.layout.align;
        self.finish();
        self.append(Block::Picture {
            source,
            alt: alt.to_owned(),
            size,
            align,
        });
    }
}

// Keep simple data grids together. Nested layouts and cells containing links or
// pictures pass through the normal traversal so that no content is flattened away.
fn grid(table: ElementRef<'_>, stylesheet: &css::Stylesheet) -> Option<Table> {
    let mut rows = Vec::new();
    for el in table.descendent_elements().skip(1) {
        // A grid flattens cell text. Fall back to traversal as soon as any
        // descendant is hidden so a visible child can still be recovered.
        let cascade = stylesheet.cascade(el, true);
        if el.value().attr("hidden").is_some() || cascade.display_none || !cascade.visible {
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

fn is_block_tag(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "section"
            | "article"
            | "aside"
            | "main"
            | "header"
            | "footer"
            | "center"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "li"
            | "ul"
            | "ol"
            | "blockquote"
            | "table"
            | "tr"
            | "td"
            | "th"
            | "pre"
            | "hr"
    )
}

fn is_break_tag(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "section"
            | "article"
            | "aside"
            | "main"
            | "header"
            | "footer"
            | "center"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "li"
            | "ul"
            | "ol"
            | "blockquote"
            | "table"
            | "tr"
            | "pre"
            | "hr"
    )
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
        let stylesheet = css::Stylesheet::from_html(&parsed);
        let mut builder = Builder::default();
        let mut style = Style::default();
        let mut visible = true;
        let mut parents = Vec::new();
        let mut skip_depth = 0usize;
        let mut pre_depth = 0usize;
        // Iterative traversal preserves nested table order without recursing on untrusted depth.
        for edge in parsed.tree.root().traverse() {
            let (node, opening) = match edge {
                Edge::Open(node) => (node, true),
                Edge::Close(node) => (node, false),
            };
            let Some(el) = ElementRef::wrap(node) else {
                if skip_depth == 0
                    && visible
                    && opening
                    && let Node::Text(text) = node.value()
                {
                    if pre_depth > 0 {
                        builder.push(text, &style);
                    } else {
                        builder.inline(text, &style);
                    }
                }
                continue;
            };
            let element = el.value();
            let name = element.name();
            if opening
                && (skip_depth > 0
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
                skip_depth += 1;
                continue;
            }
            if skip_depth > 0 {
                skip_depth -= 1;
                continue;
            }
            if !opening {
                if is_break_tag(name) {
                    builder.finish();
                }
                match name {
                    "blockquote" => {
                        builder.quotes.pop();
                    }
                    "pre" => pre_depth = pre_depth.saturating_sub(1),
                    "ul" | "ol" => {
                        builder.list_stack.pop();
                    }
                    "td" | "th" => builder.pending_cell_gap = false,
                    _ => {}
                }
                if let Some((prior, heading, layout, parent_visible)) = parents.pop() {
                    style = prior;
                    builder.heading = heading;
                    builder.layout = layout;
                    visible = parent_visible;
                }
                continue;
            }
            let cascade = stylesheet.cascade(el, visible);
            if cascade.display_none {
                skip_depth = 1;
                continue;
            }
            if matches!(name, "br" | "hr") {
                if cascade.visible {
                    if name == "br" {
                        builder.line_break(&style);
                    } else {
                        builder.finish();
                        builder.append(Block::Rule);
                    }
                }
                // These elements emit content without pushing a parent frame.
                skip_depth = 1;
                continue;
            }
            if is_break_tag(name) {
                builder.finish();
            }
            let is_block = is_block_tag(name);
            let allow_box = !matches!(
                name,
                "html" | "body" | "table" | "thead" | "tbody" | "tfoot" | "tr" | "ul" | "ol"
            );
            let mut next_layout = if is_block {
                builder.layout.inherited()
            } else {
                builder.layout.clone()
            };
            let mut next_style = style.clone();
            let mut next_heading = builder.heading;
            if is_block
                && allow_box
                && matches!(name, "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
                && node
                    .parent()
                    .is_some_and(|p| p.children().filter(|c| c.value().is_element()).count() <= 2)
            {
                // Preserve a surrounding card box for small callout wrappers, not full-mail divs.
                next_layout.bg = builder.layout.bg;
                next_layout.border = builder.layout.border;
                next_layout.radius = builder.layout.radius;
                next_layout.padding = builder.layout.padding;
            }
            // Apply tag semantic defaults before CSS so stylesheet/inline rules can override them.
            match name {
                "strong" | "b" => next_style.bold = true,
                "i" | "em" => next_style.italic = true,
                "u" | "ins" => next_style.underline = true,
                "s" | "strike" | "del" => next_style.strikethrough = true,
                "code" | "kbd" | "samp" | "tt" => {
                    next_style.mono = true;
                    next_style.code = pre_depth == 0;
                }
                "mark" => {
                    next_style.bg.get_or_insert(0xfff3a3);
                }
                "pre" => {
                    next_style.mono = true;
                    next_style.code = false;
                    next_layout.pre = true;
                }
                "center" => next_layout.align = TextAlign::Center,
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    next_heading = name.as_bytes()[1] - b'0';
                    next_style.bold = true;
                }
                "a" => next_style.link = element.attr("href").and_then(web_url),
                "th" => next_style.bold = true,
                _ => {}
            }
            css::apply_html_attrs(
                element,
                is_block,
                allow_box,
                &mut next_style,
                &mut next_layout,
            );
            cascade.apply(name, is_block, allow_box, &mut next_style, &mut next_layout);
            if name == "table"
                && cascade.visible
                && let Some(table) = grid(el, &stylesheet)
            {
                builder.append(Block::Table(table));
                skip_depth = 1;
                continue;
            }
            parents.push((style, builder.heading, builder.layout, visible));
            visible = cascade.visible;
            style = next_style;
            builder.heading = next_heading;
            builder.layout = next_layout;
            match name {
                "blockquote" => builder.open_quote(),
                "pre" => pre_depth += 1,
                "ul" => builder.list_stack.push(None),
                "ol" => {
                    let start = element
                        .attr("start")
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(1);
                    builder.list_stack.push(Some(start));
                }
                "li" => {
                    let marker = match builder.list_stack.last_mut() {
                        Some(Some(index)) => {
                            let label = format!("{index}.  ");
                            *index += 1;
                            label
                        }
                        _ => "•  ".to_owned(),
                    };
                    if visible {
                        builder.push(&marker, &style);
                    }
                }
                "td" | "th" if !builder.runs.is_empty() => {
                    if visible {
                        builder.push("    ", &style);
                    } else {
                        // Only separate this cell if a descendant restores visibility.
                        builder.pending_cell_gap = true;
                        builder.space = false;
                    }
                }
                "img" if visible => {
                    let mut size = ImageSize::default();
                    css::apply_image_attrs(element, &mut size);
                    cascade.apply_image_size(&mut size);
                    // Cap unsized / percentage images to an explicit enclosing container width.
                    if let Some(parent_max) = builder.layout.max_width {
                        size.max_width =
                            Some(size.max_width.map_or(parent_max, |w| w.min(parent_max)));
                    }
                    builder.picture(
                        element.attr("src").unwrap_or(""),
                        element.attr("alt").unwrap_or(""),
                        size,
                        &style,
                    );
                }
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
            .filter_map(|p| match &p.block {
                Block::Text { runs, .. } => Some(runs.iter().map(|r| r.text.as_str()).collect()),
                Block::Picture { alt, .. } => Some(alt.clone()),
                Block::Table(table) => Some(
                    table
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
                ),
                Block::Rule => None,
            })
            .collect::<Vec<String>>()
            .join("\n")
    }
}
