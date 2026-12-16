use crate::models::{PageInfo, PageLayout, PageStatus};
use crate::regexes::WEIRD_GLYPH_RE;
use crate::thresholds::{
    MAX_ODD_GLYPHS, MIN_WORDS_PER_PAGE, SHORT_LINE_MAX_WORDS, SHORT_LINE_RATIO_HIGH,
    SHORT_LINE_RATIO_WITH_GEOMETRY,
};
use std::path::Path;

pub mod layout;
pub(super) mod pdfium;
pub mod structure;

use layout::{analyze_page_layout, TextBox};
use pdfium::bind_pdfium;
use pdfium_render::prelude::{PdfPageObjectType, PdfPageObjectsCommon, PdfSecurityHandlerRevision};

#[derive(Debug, Clone)]
pub struct ExtractedPage {
    pub text: String,
    pub images: usize,
    pub layout: Option<PageLayout>,
}

#[derive(Debug, Clone)]
pub struct PdfiumOutput {
    pub pages: Vec<ExtractedPage>,
    pub encrypted: bool,
}

pub fn extract(path: &Path) -> Result<PdfiumOutput, String> {
    let pdfium = bind_pdfium()?;
    let document = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|e| format!("load with PDFium: {e}"))?;

    let encrypted = !matches!(
        document.permissions().security_handler_revision(),
        Ok(PdfSecurityHandlerRevision::Unprotected)
    );

    let mut pages = Vec::new();
    for page in document.pages().iter() {
        let page_text = page
            .text()
            .map_err(|e| format!("extract PDFium page text: {e}"))?;
        let text = page_text.all();

        let boxes: Vec<TextBox> = page_text
            .segments()
            .iter()
            .map(|seg| {
                let b = seg.bounds();
                TextBox {
                    left: b.left().value,
                    right: b.right().value,
                    bottom: b.bottom().value,
                    top: b.top().value,
                    text: seg.text(),
                }
            })
            .collect();
        let page_layout = analyze_page_layout(&boxes);

        let image_count = page
            .objects()
            .iter()
            .filter(|object| object.object_type() == PdfPageObjectType::Image)
            .count();

        pages.push(ExtractedPage {
            text,
            images: image_count,
            layout: Some(page_layout),
        });
    }

    Ok(PdfiumOutput { pages, encrypted })
}

pub(crate) fn normalize_text(s: &str) -> String {
    s.replace('\r', "")
        .replace('\u{00A0}', " ")
        .lines()
        .map(|l| l.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
pub(crate) fn build_page_info(page: usize, text: String, images: usize) -> PageInfo {
    build_page_info_with_layout(page, text, images, None)
}

pub(crate) fn build_page_info_with_layout(
    page: usize,
    text: String,
    images: usize,
    layout: Option<PageLayout>,
) -> PageInfo {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let words = text.split_whitespace().count();
    let short = lines
        .iter()
        .filter(|l| l.split_whitespace().count() <= SHORT_LINE_MAX_WORDS)
        .count();
    let ratio = if lines.is_empty() {
        0.0
    } else {
        short as f32 / lines.len() as f32
    };
    let weird = WEIRD_GLYPH_RE.find_iter(&text).count();

    let status = if words < MIN_WORDS_PER_PAGE {
        PageStatus::Empty
    } else if let Some(ref l) = layout {
        if l.is_multi_column()
            || l.has_reading_order_jumps()
            || weird > MAX_ODD_GLYPHS
            || ratio > SHORT_LINE_RATIO_WITH_GEOMETRY
        {
            PageStatus::Suspicious
        } else {
            PageStatus::Ok
        }
    } else if ratio > SHORT_LINE_RATIO_HIGH || weird > MAX_ODD_GLYPHS {
        PageStatus::Suspicious
    } else {
        PageStatus::Ok
    };

    PageInfo {
        page,
        words,
        lines: lines.len(),
        short_line_ratio: (ratio * 100.0).round() / 100.0,
        weird_glyphs: weird,
        images,
        status,
        layout,
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_removes_carriage_returns_and_nbsp() {
        assert_eq!(normalize_text("a\r\nb\r\n"), "a\nb");
        assert_eq!(normalize_text("a\u{00A0}b"), "a b");
    }

    #[test]
    fn normalize_trims_trailing_whitespace_but_keeps_leading() {
        assert_eq!(normalize_text("a   \nb  \n  indented"), "a\nb\n  indented");
        assert_eq!(normalize_text(""), "");
    }

    #[test]
    fn build_page_info_counts_words_and_lines() {
        let p = build_page_info(7, "a b\n\nc d e f g".into(), 3);
        assert_eq!(p.page, 7);
        assert_eq!(p.words, 7);
        assert_eq!(p.lines, 2);
        assert_eq!(p.images, 3);
        assert_eq!(p.status, PageStatus::Ok);
        assert_eq!(p.text, "a b\n\nc d e f g");
    }

    #[test]
    fn pages_with_fewer_than_five_words_are_empty() {
        let p = build_page_info(1, "one two three four".into(), 0);
        assert_eq!(p.status, PageStatus::Empty);
        assert_eq!(build_page_info(1, "".into(), 0).status, PageStatus::Empty);
    }

    #[test]
    fn mostly_short_lines_mark_a_page_suspicious() {
        let p = build_page_info(1, "a b\nc d\ne f\nlong line here".into(), 0);
        assert_eq!(p.words, 9);
        assert_eq!(p.short_line_ratio, 0.75);
        assert_eq!(p.status, PageStatus::Suspicious);
    }

    #[test]
    fn many_weird_glyphs_mark_a_page_suspicious() {
        let text = "one two three four five \u{E000}\u{E001}\u{E002}\u{E003}\u{E004}\u{E005}";
        let p = build_page_info(1, text.into(), 0);
        assert_eq!(p.weird_glyphs, 6);
        assert_eq!(p.status, PageStatus::Suspicious);
    }

    #[test]
    fn short_line_ratio_is_rounded_to_two_decimals() {
        let p = build_page_info(1, "one two three four\nfive six seven eight\na b".into(), 0);
        assert_eq!(p.short_line_ratio, 0.33);
        assert_eq!(p.status, PageStatus::Ok);
    }

    #[test]
    fn exactly_half_short_lines_is_not_suspicious() {
        let p = build_page_info(1, "one two three\na b".into(), 0);
        assert_eq!(p.short_line_ratio, 0.5);
        assert_eq!(p.status, PageStatus::Ok);
    }

    #[test]
    fn geometric_two_column_layout_marks_page_suspicious() {
        let layout = PageLayout {
            estimated_columns: 2,
            reading_order_jumps: 1,
            tiny_text_segments: 0,
        };
        let p = build_page_info_with_layout(
            1,
            "This is a long sentence with plenty of words on each line".into(),
            0,
            Some(layout),
        );
        assert_eq!(p.status, PageStatus::Suspicious);
    }

    #[test]
    fn clean_single_column_geometry_avoids_short_line_false_positive() {
        let layout = PageLayout {
            estimated_columns: 1,
            reading_order_jumps: 0,
            tiny_text_segments: 0,
        };
        // 60% short lines (e.g. a clean bullet/skills list) with proven 1-column geometry
        let text = "Rust\nDocker\nKubernetes\nBuilt distributed systems at scale\nMentored four engineers on the team";
        let p = build_page_info_with_layout(1, text.into(), 0, Some(layout));
        assert_eq!(p.status, PageStatus::Ok);
    }
}
