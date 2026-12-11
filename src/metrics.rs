use crate::models::{Analysis, PageInfo, PageStatus};
use crate::regexes::{SPACED_HEADER_RE, WEIRD_GLYPH_RE};

/// Document-level metrics computed once and shared across checks and scoring.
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

impl DocumentMetrics {
    pub fn from_analysis(a: &Analysis) -> Self {
        Self::compute(&a.pages, &a.full_text)
    }

    pub fn compute(pages: &[PageInfo], full_text: &str) -> Self {
        let lines: Vec<&str> = full_text.lines().filter(|l| !l.trim().is_empty()).collect();
        let non_empty_lines = lines.len();
        let short_lines = lines
            .iter()
            .filter(|l| l.split_whitespace().count() <= 2)
            .count();
        let short_line_ratio = if non_empty_lines == 0 {
            1.0
        } else {
            short_lines as f32 / non_empty_lines as f32
        };
        let weird_glyph_count = WEIRD_GLYPH_RE.find_iter(full_text).count();
        let spaced_header_count = lines
            .iter()
            .filter(|l| SPACED_HEADER_RE.is_match(l.trim()))
            .count();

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
                if page.words >= 5 {
                    has_geometric_layout = true;
                }
                if layout.estimated_columns >= 2 {
                    multi_column_pages += 1;
                }
                total_reading_order_jumps += layout.reading_order_jumps;
                total_tiny_text_segments += layout.tiny_text_segments;
            }
        }

        Self {
            non_empty_lines,
            short_lines,
            short_line_ratio,
            weird_glyph_count,
            spaced_header_count,
            empty_pages,
            suspicious_pages,
            has_geometric_layout,
            multi_column_pages,
            total_reading_order_jumps,
            total_tiny_text_segments,
        }
    }
}
