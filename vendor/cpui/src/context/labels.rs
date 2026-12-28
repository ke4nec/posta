//! Labels and paragraphs of runs kept from the last pass: measuring their text and breaking or
//! cutting it into lines costs more than the rest of their layout, and few of them change from
//! one pass to the next.

use std::hash::{Hash, Hasher};
use std::ops::Range;

use cpui_render::Font;

use crate::id::{Id, IdMap};
use crate::rich::{Run, RunKind};

/// Labels by what their lines depend on: those that read the same share one.
#[derive(Default)]
pub(crate) struct Labels {
    /// Of the font system they were measured with.
    revision: u64,
    pass: u64,
    kept: IdMap<Id, Label>,
}

/// What the lines of a label depend on, besides the room they are given.
#[derive(Clone, Copy)]
pub(crate) struct Source<'a> {
    pub(crate) font: Font,
    pub(crate) text: &'a str,
    /// The runs of a paragraph, in order and end to end, or none for text in one font.
    pub(crate) runs: &'a [Run],
}

/// What the lines of a paragraph depend on in one of its runs.
#[derive(PartialEq)]
struct RunShape {
    /// The length of its text in bytes.
    len: u32,
    tag: bool,
    font: Font,
    pad: f32,
}

struct Label {
    font: Font,
    text: String,
    runs: Vec<RunShape>,
    /// The widest line and the widest unit that cannot break, as `wrap::measure` returns them,
    /// or `None` for text on one line.
    widths: Option<(f32, f32)>,
    /// The lines for each width and fit it was laid out at.
    lines: Vec<Lines>,
    /// The last pass that declared it.
    seen: u64,
}

/// How text is fitted to a width.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Fit {
    /// Broken into lines, at most so many.
    Wrap(Option<u32>),
    /// Cut to one line.
    Cut,
}

struct Lines {
    /// The width's bits, and the fit.
    at: (u32, Fit),
    ranges: Vec<Range<usize>>,
    /// The last line is cut, to end with an ellipsis.
    cut: bool,
    seen: u64,
}

/// The longest text whose cut is kept, in bytes. Cutting reads only what fits, while finding a
/// kept cut reads all of the text.
const CUT_LIMIT: usize = 1024;

impl Labels {
    /// Starts pass `pass` with the fonts at `revision`: labels and lines the last pass did not lay
    /// out are dropped, and all of them once the fonts change.
    pub(crate) fn begin(&mut self, revision: u64, pass: u64) {
        if revision != self.revision {
            (self.revision, self.kept) = (revision, IdMap::default());
        }
        let last = self.pass;
        self.kept.retain(|_, label| {
            label.lines.retain(|lines| lines.seen == last);
            label.seen == last
        });
        self.pass = pass;
    }

    /// The widths of `source`, from `measure` when not kept.
    pub(crate) fn widths(
        &mut self,
        source: Source<'_>,
        measure: impl FnOnce() -> (f32, f32),
    ) -> (f32, f32) {
        *self.label(source).widths.get_or_insert_with(measure)
    }

    /// The lines of `source` fitted to `width` by `fit`, and whether the last is cut. `wrap` finds
    /// them when not kept, and returns whether it cut the last.
    pub(crate) fn lines(
        &mut self,
        source: Source<'_>,
        (width, fit): (f32, Fit),
        wrap: impl FnOnce(&mut Vec<Range<usize>>) -> bool,
    ) -> (&[Range<usize>], bool) {
        let (at, pass) = ((width.to_bits(), fit), self.pass);
        let label = self.label(source);
        let index = match label.lines.iter().position(|lines| lines.at == at) {
            Some(index) => index,
            None => {
                let mut ranges = Vec::new();
                let cut = wrap(&mut ranges);
                let seen = pass;
                // Most labels are laid out at one width.
                label.lines.reserve_exact(1);
                label.lines.push(Lines {
                    at,
                    ranges,
                    cut,
                    seen,
                });
                label.lines.len() - 1
            }
        };
        let lines = &mut label.lines[index];
        lines.seen = pass;
        (&lines.ranges, lines.cut)
    }

    /// The end of `source` cut to one line of `width`, from `truncate` when not kept.
    pub(crate) fn cut(
        &mut self,
        source: Source<'_>,
        width: f32,
        truncate: impl FnOnce() -> usize,
    ) -> usize {
        if source.text.len() > CUT_LIMIT {
            return truncate();
        }
        let (lines, _) = self.lines(source, (width, Fit::Cut), |lines| {
            lines.push(0..truncate());
            true
        });
        lines[0].end
    }

    /// The label kept for `source`, a new one when there is none.
    fn label(&mut self, source: Source<'_>) -> &mut Label {
        let (id, pass) = (Id::ROOT.with(("label", source)), self.pass);
        let label = self.kept.entry(id).or_insert_with(|| source.label());
        if !source.is(label) {
            *label = source.label();
        }
        label.seen = pass;
        label
    }
}

impl Source<'_> {
    fn shapes(&self) -> impl Iterator<Item = RunShape> + '_ {
        self.runs.iter().map(|run| RunShape {
            len: run.text.1 - run.text.0,
            tag: run.kind == RunKind::Tag,
            font: run.look.font,
            pad: run.look.pad,
        })
    }

    fn is(&self, label: &Label) -> bool {
        label.font == self.font
            && label.text == self.text
            && label.runs.len() == self.runs.len()
            && self.shapes().zip(&label.runs).all(|(shape, kept)| shape == *kept)
    }

    fn label(&self) -> Label {
        Label {
            font: self.font,
            text: self.text.into(),
            runs: self.shapes().collect(),
            widths: None,
            lines: Vec::new(),
            seen: 0,
        }
    }
}

impl Hash for Source<'_> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        hash_font(self.font, h);
        self.text.hash(h);
        for shape in self.shapes() {
            (shape.len, shape.tag, shape.pad.to_bits()).hash(h);
            hash_font(shape.font, h);
        }
    }
}

fn hash_font(font: Font, h: &mut impl Hasher) {
    let font = (
        font.kind,
        font.size.to_bits(),
        font.weight,
        font.italic,
        font.tabular_nums,
        font.letter_spacing.to_bits(),
    );
    font.hash(h);
}
