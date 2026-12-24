use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Extend ordered, non-overlapping, non-empty matches to whole graphemes for painting.
/// Matches sharing a grapheme share its highlight but still count separately for navigation.
pub(super) fn highlights(
    text: &str,
    matches: impl Iterator<Item = Range<usize>>,
) -> impl Iterator<Item = (Range<usize>, usize)> {
    let mut matches = matches.peekable();
    let mut graphemes = text
        .grapheme_indices(true)
        .map(|(start, grapheme)| start..start + grapheme.len());
    std::iter::from_fn(move || {
        let start = matches.peek()?.start;
        let mut span = graphemes.find(|g| g.end > start)?;
        let mut count = 0;
        while let Some(hit) = matches.next_if(|hit| hit.start < span.end) {
            count += 1;
            if hit.end > span.end {
                span.end = graphemes.find(|g| g.end >= hit.end)?.end;
            }
        }
        Some((span, count))
    })
}

#[cfg(test)]
mod tests {
    use super::highlights;

    fn collect<'a>(text: &'a str, query: &str) -> Vec<(&'a str, usize)> {
        let hits = text
            .match_indices(query)
            .map(|(start, part)| start..start + part.len());
        highlights(text, hits)
            .map(|(span, count)| (&text[span], count))
            .collect()
    }

    #[test]
    fn extends_partial_and_spanning_matches_to_whole_graphemes() {
        assert!(highlights("", std::iter::empty()).next().is_none());
        assert_eq!(collect("👩‍👩‍👧 👩", "👩"), [("👩‍👩‍👧", 2), ("👩", 1)]);
        assert_eq!(collect("前👩‍💻👩‍💻后", "💻👩"), [("👩‍💻👩‍💻", 1)]);
        assert_eq!(collect("cafe\u{0301}", "e"), [("e\u{0301}", 1)]);
        assert_eq!(collect("aa", "a"), [("a", 1), ("a", 1)]);
    }
}
