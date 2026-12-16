use serde::Serialize;

use crate::extract::{normalize_text, ExtractedContent, ExtractedDocument};
use crate::metrics::{DocumentMetrics, LineStats};
use crate::models::{ExtractorKind, Finding, PageInfo, PageLayout, PageStatus, Structure};
use crate::thresholds::{
    MAX_ODD_GLYPHS, MIN_WORDS_PER_PAGE, SHORT_LINE_RATIO_HIGH, SHORT_LINE_RATIO_WITH_GEOMETRY,
};

/// First pipeline stage: the extracted text of a PDF, its per-page statistics,
/// and the document-wide metrics derived from them.
///
/// Built once by [`Document::from_extracted`]. Its fields are private, so
/// `structure`, `full_text` and `metrics` always describe the same `pages`.
#[derive(Serialize, Debug, Clone)]
pub struct Document {
    file: String,
    extractor: ExtractorKind,
    structure: Structure,
    pages: Vec<PageInfo>,
    full_text: String,
    /// Extraction notices; `Analysis` reports them as findings.
    #[serde(skip)]
    notices: Vec<Finding>,
    #[serde(skip)]
    metrics: DocumentMetrics,
}

impl Document {
    pub fn from_extracted(file: String, extracted: ExtractedDocument) -> Self {
        let page_count = extracted.content.page_count();

        let pages: Vec<PageInfo> = match extracted.content {
            ExtractedContent::Pages(pages) => pages
                .into_iter()
                .enumerate()
                .map(|(index, page)| {
                    page_info(
                        index + 1,
                        normalize_text(&page.text),
                        page.images,
                        page.layout,
                    )
                })
                .collect(),
            // The backend could not split text by page: all of it is reported as page 1.
            ExtractedContent::WholeDocument { text, .. } => {
                vec![page_info(1, normalize_text(&text), 0, None)]
            }
        };

        let full_text = pages
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");

        let structure = Structure {
            page_count,
            encrypted: extracted.encrypted,
            image_count: pages.iter().map(|p| p.images).sum(),
            total_words: full_text.split_whitespace().count(),
            total_chars: full_text.chars().count(),
        };
        let metrics = DocumentMetrics::compute(&pages, &full_text);

        Self {
            file,
            extractor: extracted.extractor,
            structure,
            pages,
            full_text,
            notices: extracted.notices,
            metrics,
        }
    }

    pub fn file(&self) -> &str {
        &self.file
    }
    pub fn extractor(&self) -> ExtractorKind {
        self.extractor
    }
    pub fn structure(&self) -> &Structure {
        &self.structure
    }
    pub fn pages(&self) -> &[PageInfo] {
        &self.pages
    }
    pub fn full_text(&self) -> &str {
        &self.full_text
    }
    pub fn notices(&self) -> &[Finding] {
        &self.notices
    }
    pub fn metrics(&self) -> &DocumentMetrics {
        &self.metrics
    }
}

/// Per-page statistics and the page's status (empty, suspicious or ok).
fn page_info(page: usize, text: String, images: usize, layout: Option<PageLayout>) -> PageInfo {
    let stats = LineStats::of(&text);
    PageInfo {
        page,
        words: stats.words,
        lines: stats.non_empty_lines,
        short_line_ratio: (stats.short_line_ratio() * 100.0).round() / 100.0,
        weird_glyphs: stats.weird_glyphs,
        images,
        status: classify_page(&stats, layout.as_ref()),
        layout,
        text,
    }
}

/// Decide whether a page is empty, suspicious or ok. With geometry proving a single
/// column, many short lines (e.g. a skills list) are tolerated up to a higher ratio.
fn classify_page(stats: &LineStats, layout: Option<&PageLayout>) -> PageStatus {
    if stats.words < MIN_WORDS_PER_PAGE {
        return PageStatus::Empty;
    }
    let ratio = stats.short_line_ratio();
    let odd_glyphs = stats.weird_glyphs > MAX_ODD_GLYPHS;
    let suspicious = match layout {
        Some(l) => {
            l.is_multi_column()
                || l.has_reading_order_jumps()
                || odd_glyphs
                || ratio > SHORT_LINE_RATIO_WITH_GEOMETRY
        }
        None => odd_glyphs || ratio > SHORT_LINE_RATIO_HIGH,
    };
    if suspicious {
        PageStatus::Suspicious
    } else {
        PageStatus::Ok
    }
}

/// Helpers for building real `Document`s in unit tests.
#[cfg(test)]
pub(crate) mod test_support {
    use super::Document;
    use crate::extract::{ExtractedContent, ExtractedDocument, ExtractedPage};
    use crate::models::{ExtractorKind, PageLayout};

    /// A realistic, ATS-friendly resume; the CLI tests use the same file.
    pub const SAMPLE_RESUME: &str = include_str!("../tests/fixtures/sample_resume.txt");

    pub fn page(text: &str) -> ExtractedPage {
        ExtractedPage {
            text: text.to_string(),
            images: 0,
            layout: None,
        }
    }

    pub fn page_with_images(text: &str, images: usize) -> ExtractedPage {
        ExtractedPage {
            images,
            ..page(text)
        }
    }

    pub fn page_with_layout(text: &str, layout: PageLayout) -> ExtractedPage {
        ExtractedPage {
            layout: Some(layout),
            ..page(text)
        }
    }

    pub fn extracted(pages: Vec<ExtractedPage>, encrypted: bool) -> ExtractedDocument {
        ExtractedDocument {
            extractor: ExtractorKind::Pdfium,
            encrypted,
            content: ExtractedContent::Pages(pages),
            notices: Vec::new(),
        }
    }

    pub fn document(pages: Vec<ExtractedPage>) -> Document {
        Document::from_extracted("test.pdf".into(), extracted(pages, false))
    }

    pub fn encrypted_document(pages: Vec<ExtractedPage>) -> Document {
        Document::from_extracted("test.pdf".into(), extracted(pages, true))
    }

    pub fn document_from_text(text: &str) -> Document {
        document(vec![page(text)])
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    #[test]
    fn structure_totals_are_derived_from_the_pages() {
        let doc = document(vec![
            page_with_images("one two three four five", 2),
            page_with_images("six seven eight nine ten", 1),
        ]);
        assert_eq!(doc.structure().page_count, 2);
        assert_eq!(doc.structure().image_count, 3);
        assert_eq!(doc.structure().total_words, 10);
        assert_eq!(
            doc.full_text(),
            "one two three four five\n\nsix seven eight nine ten"
        );
        assert_eq!(doc.structure().total_chars, doc.full_text().chars().count());
    }

    #[test]
    fn whole_document_text_keeps_the_real_page_count_but_one_page_entry() {
        let extracted = ExtractedDocument {
            extractor: ExtractorKind::PdfExtract,
            encrypted: false,
            content: ExtractedContent::WholeDocument {
                page_count: 3,
                text: "all the text of three pages".into(),
            },
            notices: Vec::new(),
        };
        let doc = Document::from_extracted("x.pdf".into(), extracted);
        assert_eq!(doc.structure().page_count, 3);
        assert_eq!(doc.pages().len(), 1);
        assert_eq!(doc.pages()[0].page, 1);
    }

    #[test]
    fn page_info_counts_words_and_lines() {
        let p = page_info(7, "a b\n\nc d e f g".into(), 3, None);
        assert_eq!(p.page, 7);
        assert_eq!(p.words, 7);
        assert_eq!(p.lines, 2);
        assert_eq!(p.images, 3);
        assert_eq!(p.status, PageStatus::Ok);
        assert_eq!(p.text, "a b\n\nc d e f g");
    }

    #[test]
    fn pages_with_fewer_than_five_words_are_empty() {
        let p = page_info(1, "one two three four".into(), 0, None);
        assert_eq!(p.status, PageStatus::Empty);
        assert_eq!(page_info(1, "".into(), 0, None).status, PageStatus::Empty);
    }

    #[test]
    fn mostly_short_lines_mark_a_page_suspicious() {
        let p = page_info(1, "a b\nc d\ne f\nlong line here".into(), 0, None);
        assert_eq!(p.words, 9);
        assert_eq!(p.short_line_ratio, 0.75);
        assert_eq!(p.status, PageStatus::Suspicious);
    }

    #[test]
    fn many_weird_glyphs_mark_a_page_suspicious() {
        let text = "one two three four five \u{E000}\u{E001}\u{E002}\u{E003}\u{E004}\u{E005}";
        let p = page_info(1, text.into(), 0, None);
        assert_eq!(p.weird_glyphs, 6);
        assert_eq!(p.status, PageStatus::Suspicious);
    }

    #[test]
    fn short_line_ratio_is_rounded_to_two_decimals() {
        let p = page_info(
            1,
            "one two three four\nfive six seven eight\na b".into(),
            0,
            None,
        );
        assert_eq!(p.short_line_ratio, 0.33);
        assert_eq!(p.status, PageStatus::Ok);
    }

    #[test]
    fn exactly_half_short_lines_is_not_suspicious() {
        let p = page_info(1, "one two three\na b".into(), 0, None);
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
        let p = page_info(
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
        let p = page_info(1, text.into(), 0, Some(layout));
        assert_eq!(p.status, PageStatus::Ok);
    }
}
