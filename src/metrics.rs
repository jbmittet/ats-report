use crate::models::{PageInfo, PageStatus};
use crate::regexes::{SPACED_HEADER_RE, WEIRD_GLYPH_RE};
use crate::thresholds::{
    MAX_ODD_GLYPHS, MIN_LINES_FOR_SHORT_LINE_RATIO, MIN_READING_ORDER_JUMPS, SHORT_LINE_MAX_WORDS,
    SHORT_LINE_RATIO_ELEVATED, SHORT_LINE_RATIO_HIGH,
};

/// Line-level statistics of a text. This is the single definition of a
/// "short line", used for every page and for the whole document.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LineStats {
    pub words: usize,
    pub non_empty_lines: usize,
    pub short_lines: usize,
    pub weird_glyphs: usize,
    pub spaced_headers: usize,
}

impl LineStats {
    pub fn of(text: &str) -> Self {
        let mut stats = Self {
            words: text.split_whitespace().count(),
            weird_glyphs: WEIRD_GLYPH_RE.find_iter(text).count(),
            ..Self::default()
        };
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            stats.non_empty_lines += 1;
            if line.split_whitespace().count() <= SHORT_LINE_MAX_WORDS {
                stats.short_lines += 1;
            }
            if SPACED_HEADER_RE.is_match(line.trim()) {
                stats.spaced_headers += 1;
            }
        }
        stats
    }

    /// Share of non-empty lines that are short; `0.0` when there are no lines.
    pub fn short_line_ratio(&self) -> f32 {
        if self.non_empty_lines == 0 {
            0.0
        } else {
            self.short_lines as f32 / self.non_empty_lines as f32
        }
    }
}

/// Document-level metrics, computed once by [`crate::document::Document`].
///
/// The `flags_*` and [`DocumentMetrics::short_lines`] methods are the single
/// definition of each layout rule: checks (findings) and scoring (points) both
/// call them, so a rule can never warn without costing points or the reverse.
#[derive(Debug, Clone, Default)]
pub struct DocumentMetrics {
    pub non_empty_lines: usize,
    pub short_lines: usize,
    pub short_line_ratio: f32,
    pub weird_glyph_count: usize,
    pub spaced_header_count: usize,
    pub empty_pages: usize,
    pub suspicious_pages: usize,
    /// True if at least one non-empty page carries geometric bounding-box layout info.
    pub has_geometric_layout: bool,
    pub multi_column_pages: usize,
    pub total_reading_order_jumps: usize,
    pub total_tiny_text_segments: usize,
}

/// How strongly the short-line heuristic suggests a scrambled layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortLines {
    Elevated,
    High,
}

impl DocumentMetrics {
    pub(crate) fn compute(pages: &[PageInfo], full_text: &str) -> Self {
        let stats = LineStats::of(full_text);

        let empty_pages = pages
            .iter()
            .filter(|p| p.status == PageStatus::Empty)
            .count();
        let suspicious_pages = pages
            .iter()
            .filter(|p| p.status == PageStatus::Suspicious)
            .count();

        let mut has_geometric_layout = false;
        let mut multi_column_pages = 0;
        let mut total_reading_order_jumps = 0;
        let mut total_tiny_text_segments = 0;

        for page in pages {
            if let Some(layout) = &page.layout {
                if page.status != PageStatus::Empty {
                    has_geometric_layout = true;
                }
                if layout.is_multi_column() {
                    multi_column_pages += 1;
                }
                total_reading_order_jumps += layout.reading_order_jumps;
                total_tiny_text_segments += layout.tiny_text_segments;
            }
        }

        Self {
            non_empty_lines: stats.non_empty_lines,
            short_lines: stats.short_lines,
            short_line_ratio: stats.short_line_ratio(),
            weird_glyph_count: stats.weird_glyphs,
            spaced_header_count: stats.spaced_headers,
            empty_pages,
            suspicious_pages,
            has_geometric_layout,
            multi_column_pages,
            total_reading_order_jumps,
            total_tiny_text_segments,
        }
    }

    /// Geometry shows at least one multi-column page.
    pub fn flags_multi_column(&self) -> bool {
        self.has_geometric_layout && self.multi_column_pages > 0
    }

    /// Geometry shows enough upward jumps that extracted order may not match visual order.
    pub fn flags_reading_order_jumps(&self) -> bool {
        self.has_geometric_layout && self.total_reading_order_jumps >= MIN_READING_ORDER_JUMPS
    }

    /// Geometry shows tiny (possibly hidden) text.
    pub fn flags_tiny_text(&self) -> bool {
        self.has_geometric_layout && self.total_tiny_text_segments > 0
    }

    /// Without geometry, a high share of very short lines suggests columns or tables.
    /// Returns `None` when geometry is available or there are too few lines to judge.
    pub fn short_lines(&self) -> Option<ShortLines> {
        if self.has_geometric_layout || self.non_empty_lines < MIN_LINES_FOR_SHORT_LINE_RATIO {
            None
        } else if self.short_line_ratio > SHORT_LINE_RATIO_HIGH {
            Some(ShortLines::High)
        } else if self.short_line_ratio > SHORT_LINE_RATIO_ELEVATED {
            Some(ShortLines::Elevated)
        } else {
            None
        }
    }

    /// Too many private-use/unknown glyphs (icon fonts or failed decoding).
    pub fn flags_odd_glyphs(&self) -> bool {
        self.weird_glyph_count > MAX_ODD_GLYPHS
    }

    /// Letter-spaced headers such as "E X P E R I E N C E".
    pub fn flags_spaced_headers(&self) -> bool {
        self.spaced_header_count > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_stats_count_words_lines_short_lines_and_glyphs() {
        let stats = LineStats::of("one two three\n\na b\nE X P E R I E N C E\n\u{E000}x");
        assert_eq!(stats.non_empty_lines, 4);
        assert_eq!(stats.short_lines, 2); // "a b" and "\u{E000}x"
        assert_eq!(stats.spaced_headers, 1);
        assert_eq!(stats.weird_glyphs, 1);
        assert_eq!(stats.short_line_ratio(), 0.5);
    }

    #[test]
    fn empty_text_has_a_zero_short_line_ratio() {
        assert_eq!(LineStats::of("").short_line_ratio(), 0.0);
        assert_eq!(DocumentMetrics::compute(&[], "").short_line_ratio, 0.0);
    }
}
