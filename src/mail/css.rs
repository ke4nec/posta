use std::collections::HashMap;

use scraper::{ElementRef, Html, Selector};

use super::document::{BoxStyle, ImageSize, Style, TextAlign};

const MAX_STYLESHEET_BYTES: usize = 128 * 1024;
const MAX_RULES: usize = 512;
const MAX_SELECTOR_BYTES: usize = 256;
const MAX_DECLARATIONS_PER_RULE: usize = 64;
const DEFAULT_BORDER_COLOR: u32 = 0xd0d7de;

#[derive(Clone, Copy, Debug)]
enum FontSizeValue {
    Px(f32),
    Scale(f32),
}

#[derive(Clone, Copy, Debug)]
enum Declaration {
    Color(Option<u32>),
    BackgroundColor(Option<u32>),
    FontWeight(bool),
    FontStyle(bool),
    FontSize(FontSizeValue),
    Mono(bool),
    Underline(bool),
    Strikethrough(bool),
    TextAlign(TextAlign),
    Border(Option<u32>),
    BorderColor(Option<u32>),
    BorderStyle(bool),
    BorderRadius(f32),
    PaddingSide(usize, f32),
    Width(f32),
    MaxWidth(f32),
    Height(f32),
    MaxHeight(f32),
    DisplayNone(bool),
    Visible(bool),
}

struct Rule {
    selector: Selector,
    specificity: (u16, u16, u16),
    order: usize,
    declarations: Vec<(Declaration, bool)>,
}

type Priority = (bool, u8, (u16, u16, u16), usize);

pub(super) struct CascadedStyle {
    pub display_none: bool,
    pub visible: bool,
    declarations: Vec<(Priority, Declaration)>,
}

impl CascadedStyle {
    pub(super) fn apply(
        &self,
        tag: &str,
        is_block: bool,
        allow_box: bool,
        style: &mut Style,
        block: &mut BoxStyle,
    ) {
        let parent_font_size = block.font_size.unwrap_or(16.0);
        let allow_max_width = is_block && !matches!(tag, "html" | "body");
        let mut border_color: Option<Option<u32>> = None;
        let mut border_visible: Option<bool> = None;
        for &(_, decl) in &self.declarations {
            match decl {
                Declaration::Color(Some(rgb)) => style.color = Some(rgb),
                Declaration::Color(None) => style.color = None,
                Declaration::BackgroundColor(color) => {
                    if is_block {
                        if allow_box {
                            block.bg = color;
                        }
                    } else {
                        style.bg = color;
                    }
                }
                Declaration::FontWeight(bold) => style.bold = bold,
                Declaration::FontStyle(italic) => style.italic = italic,
                Declaration::FontSize(FontSizeValue::Px(px)) => {
                    block.font_size = Some(px.clamp(11.0, 32.0));
                }
                Declaration::FontSize(FontSizeValue::Scale(factor)) => {
                    block.font_size = Some((parent_font_size * factor).clamp(11.0, 32.0));
                }
                Declaration::Mono(mono) => style.mono = mono,
                Declaration::Underline(on) => style.underline = on,
                Declaration::Strikethrough(on) => style.strikethrough = on,
                Declaration::TextAlign(align) => block.align = align,
                Declaration::Border(color) => {
                    if is_block && allow_box {
                        border_color = Some(color);
                        border_visible = Some(color.is_some());
                    }
                }
                Declaration::BorderColor(color) => {
                    if is_block && allow_box {
                        border_color = Some(color);
                    }
                }
                Declaration::BorderStyle(visible) => {
                    if is_block && allow_box {
                        border_visible = Some(visible);
                    }
                }
                Declaration::BorderRadius(radius) => {
                    if is_block && allow_box {
                        block.radius = Some(radius);
                    }
                }
                Declaration::PaddingSide(side, px) => {
                    if is_block && allow_box {
                        let pad = block.padding.get_or_insert([0.0; 4]);
                        pad[side] = px;
                    }
                }
                Declaration::Width(px) | Declaration::MaxWidth(px) if allow_max_width => {
                    block.max_width = Some(block.max_width.map_or(px, |cur| cur.min(px)));
                }
                Declaration::Width(_)
                | Declaration::MaxWidth(_)
                | Declaration::Height(_)
                | Declaration::MaxHeight(_)
                | Declaration::DisplayNone(_)
                | Declaration::Visible(_) => {}
            }
        }
        if is_block && allow_box {
            match (border_visible, border_color) {
                (Some(true), Some(Some(color))) => block.border = Some(color),
                (Some(true), None) => {
                    block.border.get_or_insert(DEFAULT_BORDER_COLOR);
                }
                (Some(false), _) | (Some(true), Some(None)) => block.border = None,
                (None, _) => {}
            }
        }
    }

    pub(super) fn apply_image_size(&self, size: &mut ImageSize) {
        for &(_, decl) in &self.declarations {
            match decl {
                Declaration::Width(px) => size.width = Some(px),
                Declaration::MaxWidth(px) => size.max_width = Some(px),
                Declaration::Height(px) => size.height = Some(px),
                Declaration::MaxHeight(px) => size.max_height = Some(px),
                _ => {}
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Stylesheet {
    rules: Vec<Rule>,
    by_id: HashMap<String, Vec<usize>>,
    by_class: HashMap<String, Vec<usize>>,
    by_tag: HashMap<String, Vec<usize>>,
    other: Vec<usize>,
}

impl Stylesheet {
    pub(super) fn from_html(parsed: &Html) -> Self {
        let Ok(style_selector) = Selector::parse("style") else {
            return Self::default();
        };
        let mut sheet = Self::default();
        let mut budget = MAX_STYLESHEET_BYTES;
        for el in parsed.select(&style_selector) {
            if budget == 0 || sheet.rules.len() >= MAX_RULES {
                break;
            }
            if let Some(media) = el.value().attr("media")
                && !is_screen_media(media)
            {
                continue;
            }
            let text: String = el.text().collect();
            let slice = truncate_utf8(&text, budget);
            budget = budget.saturating_sub(slice.len());
            sheet.parse_css(slice);
        }
        sheet
    }

    pub(super) fn cascade(&self, el: ElementRef<'_>, parent_visible: bool) -> CascadedStyle {
        let mut result = CascadedStyle {
            display_none: false,
            visible: parent_visible,
            declarations: Vec::new(),
        };
        let inline = el.value().attr("style");
        if self.rules.is_empty() && inline.is_none() {
            return result;
        }
        let matched = &mut result.declarations;
        self.for_each_candidate(el, |rule| {
            if rule.selector.matches(&el) {
                for &(decl, important) in &rule.declarations {
                    matched.push(((important, 0, rule.specificity, rule.order), decl));
                }
            }
        });
        if let Some(css) = inline {
            for (index, (decl, important)) in parse_declarations(css).into_iter().enumerate() {
                matched.push(((important, 1, (0, 0, 0), index), decl));
            }
        }
        matched.sort_by_key(|(priority, _)| *priority);
        // Display suppresses a whole subtree. Visibility is inherited and can be
        // restored by a descendant, so these properties must cascade independently.
        for &(_, decl) in matched.iter() {
            match decl {
                Declaration::DisplayNone(none) => result.display_none = none,
                Declaration::Visible(visible) => result.visible = visible,
                _ => {}
            }
        }
        result
    }

    fn for_each_candidate(&self, el: ElementRef<'_>, mut f: impl FnMut(&Rule)) {
        for &idx in &self.other {
            f(&self.rules[idx]);
        }
        if let Some(indices) = self.by_tag.get(&el.value().name().to_ascii_lowercase()) {
            for &idx in indices {
                f(&self.rules[idx]);
            }
        }
        for class in el.value().classes() {
            if let Some(indices) = self.by_class.get(class) {
                for &idx in indices {
                    f(&self.rules[idx]);
                }
            }
        }
        if let Some(id) = el.value().id()
            && let Some(indices) = self.by_id.get(id)
        {
            for &idx in indices {
                f(&self.rules[idx]);
            }
        }
    }

    fn parse_css(&mut self, input: &str) {
        let stripped = strip_comments(input);
        let bytes = stripped.as_bytes();
        let mut i = 0;
        while i < bytes.len() && self.rules.len() < MAX_RULES {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            if bytes[i] == b'@' {
                i = skip_at_rule(&stripped, i);
                continue;
            }
            let sel_start = i;
            let Some(open) = find_char_outside_quotes(&stripped[i..], '{') else {
                break;
            };
            let selectors_raw = stripped[sel_start..i + open].trim();
            i += open + 1;
            let Some(close) = find_matching_brace(&stripped[i..]) else {
                break;
            };
            let body = &stripped[i..i + close];
            i += close + 1;
            if selectors_raw.is_empty() {
                continue;
            }
            let declarations = parse_declarations(body);
            if declarations.is_empty() {
                continue;
            }
            for raw_sel in split_top_level(selectors_raw, ',') {
                if self.rules.len() >= MAX_RULES {
                    break;
                }
                let sel = raw_sel.trim();
                if sel.is_empty() || sel.len() > MAX_SELECTOR_BYTES || sel.contains("::") {
                    continue;
                }
                // Ignore dynamic/pseudo-state rules so static rendering never applies `:hover` etc.
                if contains_dynamic_pseudo(sel) {
                    continue;
                }
                let Ok(selector) = Selector::parse(sel) else {
                    continue;
                };
                let specificity = compute_specificity(sel);
                let order = self.rules.len();
                self.rules.push(Rule {
                    selector,
                    specificity,
                    order,
                    declarations: declarations.clone(),
                });
                match bucket_key(sel) {
                    BucketKey::Id(id) => self.by_id.entry(id).or_default().push(order),
                    BucketKey::Class(class) => self.by_class.entry(class).or_default().push(order),
                    BucketKey::Tag(tag) => self.by_tag.entry(tag).or_default().push(order),
                    BucketKey::Other => self.other.push(order),
                }
            }
        }
    }
}

/// Applies legacy HTML presentational attributes (`color`, `bgcolor`, `align`, `size`).
pub(super) fn apply_html_attrs(
    el: &scraper::node::Element,
    is_block: bool,
    allow_box: bool,
    style: &mut Style,
    block: &mut BoxStyle,
) {
    if let Some(color) = el.attr("color").and_then(parse_color) {
        style.color = Some(color);
    }
    if el.name() == "font"
        && let Some(size) = el.attr("size").and_then(parse_legacy_font_size)
    {
        block.font_size = Some(size);
    }
    if allow_box
        && is_block
        && let Some(bg) = el.attr("bgcolor").and_then(parse_color)
    {
        block.bg = Some(bg);
    }
    if let Some(align) = el.attr("align").and_then(parse_align) {
        block.align = align;
    }
    if matches!(el.name(), "table" | "td" | "th" | "div")
        && let Some(width) = el.attr("width").and_then(parse_size_attr)
    {
        block.max_width = Some(block.max_width.map_or(width, |cur| cur.min(width)));
    }
}

pub(super) fn apply_image_attrs(el: &scraper::node::Element, size: &mut ImageSize) {
    if let Some(w) = el.attr("width").and_then(parse_size_attr) {
        size.width = Some(w);
    }
    if let Some(h) = el.attr("height").and_then(parse_size_attr) {
        size.height = Some(h);
    }
}

fn parse_size_attr(value: &str) -> Option<f32> {
    let s = value.trim().to_ascii_lowercase();
    if s.is_empty() || s.ends_with('%') || s == "auto" || s == "none" {
        return None;
    }
    let px = parse_length_px(&s).or_else(|| s.parse::<f32>().ok())?;
    (px.is_finite() && px > 0.0).then_some(px)
}

enum BucketKey {
    Id(String),
    Class(String),
    Tag(String),
    Other,
}

fn bucket_key(sel: &str) -> BucketKey {
    // Take the rightmost compound selector outside `[...]` and `(...)`.
    let bytes = sel.as_bytes();
    let mut start = 0;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'+' | b'~' if paren == 0 && bracket == 0 => {
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let tail = &sel[start..];
    let tb = tail.as_bytes();
    let mut id: Option<&str> = None;
    let mut class: Option<&str> = None;
    let mut tag: Option<&str> = None;
    let mut j = 0;
    let mut in_attr = false;
    let mut in_paren = 0usize;
    while j < tb.len() {
        let b = tb[j];
        if in_attr {
            if b == b']' {
                in_attr = false;
            }
            j += 1;
            continue;
        }
        if in_paren > 0 {
            match b {
                b'(' => in_paren += 1,
                b')' => in_paren -= 1,
                _ => {}
            }
            j += 1;
            continue;
        }
        match b {
            b'#' => {
                let end = skip_ident(tb, j + 1);
                if end > j + 1 {
                    id = Some(&tail[j + 1..end]);
                }
                j = end;
            }
            b'.' => {
                let end = skip_ident(tb, j + 1);
                if end > j + 1 {
                    class = Some(&tail[j + 1..end]);
                }
                j = end;
            }
            b'[' => {
                in_attr = true;
                j += 1;
            }
            b':' => {
                let end = skip_ident(tb, j + 1);
                j = end;
                if j < tb.len() && tb[j] == b'(' {
                    in_paren = 1;
                    j += 1;
                }
            }
            b if b.is_ascii_alphabetic() => {
                let end = skip_ident(tb, j);
                if tag.is_none() && j == 0 {
                    tag = Some(&tail[j..end]);
                }
                j = end;
            }
            _ => j += 1,
        }
    }
    if let Some(id) = id {
        BucketKey::Id(id.to_owned())
    } else if let Some(class) = class {
        BucketKey::Class(class.to_owned())
    } else if let Some(tag) = tag {
        BucketKey::Tag(tag.to_ascii_lowercase())
    } else {
        BucketKey::Other
    }
}

fn is_screen_media(media: &str) -> bool {
    let lower = media.trim().to_ascii_lowercase();
    lower.is_empty() || lower.contains("all") || lower.contains("screen")
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn strip_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("*/") {
            rest = &after[end + 2..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn skip_at_rule(input: &str, start: usize) -> usize {
    let bytes = input.as_bytes();
    let mut i = start;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b';' => return i + 1,
            b'{' => {
                let offset = i + 1;
                return match find_matching_brace(&input[offset..]) {
                    Some(close) => offset + close + 1,
                    None => bytes.len(),
                };
            }
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

fn find_char_outside_quotes(input: &str, target: char) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (idx, ch) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == target {
            return Some(idx);
        }
    }
    None
}

fn find_matching_brace(input: &str) -> Option<usize> {
    let mut depth = 1usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (idx, ch) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

fn split_top_level(input: &str, sep: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (idx, ch) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            _ if ch == sep && paren == 0 && bracket == 0 => {
                parts.push(&input[start..idx]);
                start = idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&input[start..]);
    parts
}

fn contains_dynamic_pseudo(sel: &str) -> bool {
    let lower = sel.to_ascii_lowercase();
    [
        ":hover",
        ":active",
        ":focus",
        ":visited",
        ":focus-visible",
        ":focus-within",
        ":target",
    ]
    .iter()
    .any(|p| lower.contains(p))
}

fn compute_specificity(sel: &str) -> (u16, u16, u16) {
    let mut ids = 0u16;
    let mut classes = 0u16;
    let mut types = 0u16;
    let bytes = sel.as_bytes();
    let mut i = 0;
    let mut in_attr = false;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if in_attr {
            match b {
                b'"' | b'\'' => quote = Some(b),
                b']' => in_attr = false,
                _ => {}
            }
            i += 1;
            continue;
        }
        match b {
            b'#' => {
                ids = ids.saturating_add(1);
                i = skip_ident(bytes, i + 1);
            }
            b'.' => {
                classes = classes.saturating_add(1);
                i = skip_ident(bytes, i + 1);
            }
            b'[' => {
                classes = classes.saturating_add(1);
                in_attr = true;
                i += 1;
            }
            b':' => {
                classes = classes.saturating_add(1);
                i = skip_ident(bytes, i + 1);
                if i < bytes.len() && bytes[i] == b'(' {
                    i += 1;
                }
            }
            b if b.is_ascii_alphabetic() => {
                types = types.saturating_add(1);
                i = skip_ident(bytes, i);
            }
            _ => i += 1,
        }
    }
    (ids, classes, types)
}

fn skip_ident(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            i += 1;
        } else {
            break;
        }
    }
    i
}

fn parse_declarations(css: &str) -> Vec<(Declaration, bool)> {
    let mut out = Vec::new();
    for raw in split_top_level(css, ';') {
        if out.len() >= MAX_DECLARATIONS_PER_RULE {
            break;
        }
        let Some((name_raw, value_raw)) = raw.split_once(':') else {
            continue;
        };
        let name = name_raw.trim().to_ascii_lowercase();
        let (value, important) = strip_important(value_raw.trim());
        if value.is_empty() {
            continue;
        }
        push_property(&mut out, &name, value, important);
    }
    out
}

fn strip_important(value: &str) -> (&str, bool) {
    let trimmed = value.trim_end();
    if let Some(pos) = trimmed.rfind('!') {
        let flag = trimmed[pos + 1..].trim();
        if flag.eq_ignore_ascii_case("important") {
            return (trimmed[..pos].trim_end(), true);
        }
    }
    (trimmed, false)
}

fn push_property(out: &mut Vec<(Declaration, bool)>, name: &str, value: &str, important: bool) {
    let lower = value.to_ascii_lowercase();
    match name {
        "color" => {
            if let Some(color) = parse_color_opt(value) {
                out.push((Declaration::Color(color), important));
            }
        }
        "background-color" => {
            if let Some(color) = parse_color_opt(value) {
                out.push((Declaration::BackgroundColor(color), important));
            }
        }
        "background" => {
            if let Some(color) = parse_background(value) {
                out.push((Declaration::BackgroundColor(color), important));
            }
        }
        "font-weight" => match lower.as_str() {
            "bold" | "bolder" | "600" | "700" | "800" | "900" => {
                out.push((Declaration::FontWeight(true), important));
            }
            "normal" | "lighter" | "100" | "200" | "300" | "400" | "500" => {
                out.push((Declaration::FontWeight(false), important));
            }
            _ => {}
        },
        "font-style" => match lower.as_str() {
            "italic" | "oblique" => out.push((Declaration::FontStyle(true), important)),
            "normal" => out.push((Declaration::FontStyle(false), important)),
            _ => {}
        },
        "font-size" => {
            if let Some(size) = parse_font_size(&lower) {
                out.push((Declaration::FontSize(size), important));
            }
        }
        "font-family" => {
            if is_monospace_family(&lower) {
                out.push((Declaration::Mono(true), important));
            }
        }
        "text-decoration" | "text-decoration-line" => {
            if lower.contains("none") {
                out.push((Declaration::Underline(false), important));
                out.push((Declaration::Strikethrough(false), important));
            } else {
                if lower.contains("underline") {
                    out.push((Declaration::Underline(true), important));
                }
                if lower.contains("line-through") {
                    out.push((Declaration::Strikethrough(true), important));
                }
            }
        }
        "text-align" => {
            if let Some(align) = parse_align(&lower) {
                out.push((Declaration::TextAlign(align), important));
            }
        }
        "border" => {
            if let Some(color) = parse_border(&lower) {
                out.push((Declaration::Border(color), important));
            }
        }
        "border-color" => {
            if let Some(color) = parse_color_opt(value) {
                out.push((Declaration::BorderColor(color), important));
            }
        }
        "border-style" => {
            if matches!(lower.as_str(), "none" | "hidden") {
                out.push((Declaration::BorderStyle(false), important));
            } else if matches!(
                lower.as_str(),
                "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset"
            ) {
                out.push((Declaration::BorderStyle(true), important));
            }
        }
        "border-radius" => {
            if let Some(first) = lower.split_ascii_whitespace().next()
                && let Some(px) = parse_length_px(first)
            {
                out.push((Declaration::BorderRadius(px.clamp(0.0, 24.0)), important));
            }
        }
        "padding" => {
            if let Some(sides) = parse_padding(&lower) {
                for (idx, px) in sides.into_iter().enumerate() {
                    out.push((Declaration::PaddingSide(idx, px), important));
                }
            }
        }
        "padding-top" => {
            if let Some(px) = parse_length_px(&lower) {
                out.push((Declaration::PaddingSide(0, px.clamp(0.0, 32.0)), important));
            }
        }
        "padding-right" => {
            if let Some(px) = parse_length_px(&lower) {
                out.push((Declaration::PaddingSide(1, px.clamp(0.0, 32.0)), important));
            }
        }
        "padding-bottom" => {
            if let Some(px) = parse_length_px(&lower) {
                out.push((Declaration::PaddingSide(2, px.clamp(0.0, 32.0)), important));
            }
        }
        "padding-left" => {
            if let Some(px) = parse_length_px(&lower) {
                out.push((Declaration::PaddingSide(3, px.clamp(0.0, 32.0)), important));
            }
        }
        "width" => {
            if let Some(px) = parse_positive_length_px(&lower) {
                out.push((Declaration::Width(px), important));
            }
        }
        "max-width" => {
            if let Some(px) = parse_positive_length_px(&lower) {
                out.push((Declaration::MaxWidth(px), important));
            }
        }
        "height" => {
            if let Some(px) = parse_positive_length_px(&lower) {
                out.push((Declaration::Height(px), important));
            }
        }
        "max-height" => {
            if let Some(px) = parse_positive_length_px(&lower) {
                out.push((Declaration::MaxHeight(px), important));
            }
        }
        "display" => out.push((Declaration::DisplayNone(lower == "none"), important)),
        "visibility" => match lower.as_str() {
            "hidden" | "collapse" => out.push((Declaration::Visible(false), important)),
            "visible" => out.push((Declaration::Visible(true), important)),
            _ => {}
        },
        _ => {}
    }
}

fn parse_align(value: &str) -> Option<TextAlign> {
    match value.trim().to_ascii_lowercase().as_str() {
        "left" | "start" => Some(TextAlign::Start),
        "center" | "middle" => Some(TextAlign::Center),
        "right" | "end" => Some(TextAlign::End),
        _ => None,
    }
}

fn is_monospace_family(value: &str) -> bool {
    let first = value
        .split(',')
        .next()
        .unwrap_or(value)
        .trim()
        .trim_matches(['"', '\'']);
    matches!(
        first,
        "monospace"
            | "ui-monospace"
            | "consolas"
            | "courier"
            | "courier new"
            | "menlo"
            | "monaco"
            | "cascadia code"
            | "cascadia mono"
            | "fira code"
            | "jetbrains mono"
            | "source code pro"
            | "sf mono"
            | "sfmono-regular"
            | "dejavu sans mono"
            | "liberation mono"
    )
}

fn parse_legacy_font_size(value: &str) -> Option<f32> {
    match value.trim() {
        "1" => Some(11.0),
        "2" => Some(13.0),
        "3" => Some(16.0),
        "4" => Some(18.0),
        "5" => Some(21.0),
        "6" => Some(24.0),
        "7" => Some(28.0),
        _ => None,
    }
}

fn parse_font_size(value: &str) -> Option<FontSizeValue> {
    match value.trim() {
        "xx-small" => Some(FontSizeValue::Px(11.0)),
        "x-small" => Some(FontSizeValue::Px(12.0)),
        "small" | "smaller" => Some(FontSizeValue::Px(14.0)),
        "medium" => Some(FontSizeValue::Px(16.0)),
        "large" | "larger" => Some(FontSizeValue::Px(18.0)),
        "x-large" => Some(FontSizeValue::Px(22.0)),
        "xx-large" => Some(FontSizeValue::Px(26.0)),
        other => {
            if let Some(pct) = other.strip_suffix('%') {
                let n = pct.trim().parse::<f32>().ok()?;
                (n.is_finite() && n > 0.0).then_some(FontSizeValue::Scale(n / 100.0))
            } else if let Some(em) = other.strip_suffix("em").filter(|_| !other.ends_with("rem")) {
                let n = em.trim().parse::<f32>().ok()?;
                (n.is_finite() && n > 0.0).then_some(FontSizeValue::Scale(n))
            } else {
                let px = parse_length_px(other)?;
                (px > 0.0).then_some(FontSizeValue::Px(px))
            }
        }
    }
}

fn parse_positive_length_px(value: &str) -> Option<f32> {
    let px = parse_length_px(value)?;
    (px > 0.0).then_some(px)
}

fn parse_length_px(value: &str) -> Option<f32> {
    let s = value.trim();
    if s == "0" {
        return Some(0.0);
    }
    let (num, scale) = if let Some(v) = s.strip_suffix("px") {
        (v, 1.0)
    } else if let Some(v) = s.strip_suffix("pt") {
        (v, 4.0 / 3.0)
    } else {
        let v = s.strip_suffix("rem").or_else(|| s.strip_suffix("em"))?;
        (v, 16.0)
    };
    let parsed = num.trim().parse::<f32>().ok()?;
    parsed.is_finite().then_some((parsed * scale).max(0.0))
}

fn parse_padding(value: &str) -> Option<[f32; 4]> {
    let mut vals = Vec::new();
    for part in value.split_ascii_whitespace() {
        vals.push(parse_length_px(part)?.clamp(0.0, 32.0));
        if vals.len() > 4 {
            return None;
        }
    }
    match vals.as_slice() {
        [a] => Some([*a, *a, *a, *a]),
        [v, h] => Some([*v, *h, *v, *h]),
        [t, h, b] => Some([*t, *h, *b, *h]),
        [t, r, b, l] => Some([*t, *r, *b, *l]),
        _ => None,
    }
}

fn parse_border(value: &str) -> Option<Option<u32>> {
    if matches!(value, "none" | "hidden" | "0" | "0px") {
        return Some(None);
    }
    let tokens: Vec<&str> = split_ws_parens(value);
    let mut has_visible_style = false;
    let mut zero_width = false;
    let mut color = None;
    for token in tokens {
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "none" | "hidden" => return Some(None),
            "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset" => {
                has_visible_style = true;
            }
            _ => {
                if let Some(px) = parse_length_px(&lower) {
                    if px == 0.0 {
                        zero_width = true;
                    }
                } else if let Some(parsed) = parse_color_opt(token) {
                    color = Some(parsed);
                }
            }
        }
    }
    if zero_width {
        return Some(None);
    }
    if let Some(c) = color {
        Some(c)
    } else if has_visible_style {
        Some(Some(DEFAULT_BORDER_COLOR))
    } else {
        None
    }
}

fn parse_background(value: &str) -> Option<Option<u32>> {
    let lower = value.to_ascii_lowercase();
    if lower == "none" || lower == "transparent" {
        return Some(None);
    }
    if lower.contains("gradient(") || lower.contains("url(") {
        return None;
    }
    for token in split_ws_parens(value) {
        if let Some(color) = parse_color_opt(token) {
            return Some(color);
        }
    }
    None
}

fn split_ws_parens(input: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start: Option<usize> = None;
    let mut paren = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' => {
                start.get_or_insert(idx);
                paren += 1;
            }
            ')' => paren = paren.saturating_sub(1),
            _ if ch.is_ascii_whitespace() && paren == 0 => {
                if let Some(s) = start.take() {
                    tokens.push(&input[s..idx]);
                }
            }
            _ => {
                start.get_or_insert(idx);
            }
        }
    }
    if let Some(s) = start {
        tokens.push(&input[s..]);
    }
    tokens
}

fn parse_color_opt(value: &str) -> Option<Option<u32>> {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("transparent") {
        return Some(None);
    }
    parse_color(trimmed).map(Some)
}

pub(super) fn parse_color(value: &str) -> Option<u32> {
    let s = value.trim();
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() > 8 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        return match hex.len() {
            3 => {
                let expanded: String = hex.chars().flat_map(|c| [c, c]).collect();
                u32::from_str_radix(&expanded, 16).ok()
            }
            4 => {
                let mut chars = hex.chars();
                let r = chars.next()?;
                let g = chars.next()?;
                let b = chars.next()?;
                let a = chars.next()?;
                let alpha = a.to_digit(16)? as f32 / 15.0;
                if alpha < 0.85 {
                    return None;
                }
                let rgb: String = [r, r, g, g, b, b].into_iter().collect();
                u32::from_str_radix(&rgb, 16).ok()
            }
            6 => u32::from_str_radix(hex, 16).ok(),
            8 => {
                let alpha = u8::from_str_radix(&hex[6..8], 16).ok()? as f32 / 255.0;
                if alpha < 0.85 {
                    return None;
                }
                u32::from_str_radix(&hex[..6], 16).ok()
            }
            _ => None,
        };
    }
    let lower = s.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgb(")
        .or_else(|| lower.strip_prefix("rgba("))
        .and_then(|v| v.strip_suffix(')'))
    {
        return parse_rgb_fn(inner);
    }
    named_color(&lower)
}

fn parse_rgb_fn(inner: &str) -> Option<u32> {
    let (channels, alpha) = if let Some((rgb, a)) = inner.split_once('/') {
        (rgb, Some(a.trim()))
    } else {
        (inner, None)
    };
    let parts: Vec<&str> = channels
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    let (r, g, b, a_opt) = match (parts.as_slice(), alpha) {
        ([r, g, b], a) => (*r, *g, *b, a),
        ([r, g, b, a], None) => (*r, *g, *b, Some(*a)),
        _ => return None,
    };
    if let Some(a) = a_opt {
        let alpha_val = if let Some(pct) = a.strip_suffix('%') {
            pct.trim().parse::<f32>().ok()? / 100.0
        } else {
            a.parse::<f32>().ok()?
        };
        if !alpha_val.is_finite() || alpha_val < 0.85 {
            return None;
        }
    }
    let parse_chan = |c: &str| -> Option<u8> {
        if let Some(pct) = c.strip_suffix('%') {
            let v = pct.trim().parse::<f32>().ok()?;
            v.is_finite()
                .then_some((v.clamp(0.0, 100.0) * 2.55).round() as u8)
        } else {
            let v = c.trim().parse::<f32>().ok()?;
            v.is_finite().then_some(v.clamp(0.0, 255.0).round() as u8)
        }
    };
    let r = parse_chan(r)? as u32;
    let g = parse_chan(g)? as u32;
    let b = parse_chan(b)? as u32;
    Some((r << 16) | (g << 8) | b)
}

fn named_color(name: &str) -> Option<u32> {
    Some(match name {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x008000,
        "lime" => 0x00ff00,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "cyan" | "aqua" => 0x00ffff,
        "magenta" | "fuchsia" => 0xff00ff,
        "silver" => 0xc0c0c0,
        "gray" | "grey" => 0x808080,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "dimgray" | "dimgrey" => 0x696969,
        "maroon" => 0x800000,
        "olive" => 0x808000,
        "purple" => 0x800080,
        "teal" => 0x008080,
        "navy" => 0x000080,
        "orange" => 0xffa500,
        "orangered" => 0xff4500,
        "tomato" => 0xff6347,
        "crimson" => 0xdc143c,
        "brown" => 0xa52a2a,
        "pink" => 0xffc0cb,
        "gold" => 0xffd700,
        "royalblue" => 0x4169e1,
        "dodgerblue" => 0x1e90ff,
        "steelblue" => 0x4682b4,
        "forestgreen" => 0x228b22,
        "seagreen" => 0x2e8b57,
        "darkgreen" => 0x006400,
        "darkblue" => 0x00008b,
        "darkred" => 0x8b0000,
        "whitesmoke" => 0xf5f5f5,
        "aliceblue" => 0xf0f8ff,
        "ivory" => 0xfffff0,
        "beige" => 0xf5f5dc,
        "wheat" => 0xf5deb3,
        "indigo" => 0x4b0082,
        "violet" => 0xee82ee,
        "coral" => 0xff7f50,
        "chocolate" => 0xd2691e,
        "slategray" | "slategrey" => 0x708090,
        "darkslategray" | "darkslategrey" => 0x2f4f4f,
        _ => return None,
    })
}
