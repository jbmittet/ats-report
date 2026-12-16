use serde::Serialize;

use crate::extract::structure::{ExtractedContent, ExtractedDocument};
use crate::extract::{build_page_info_with_layout, normalize_text};
use crate::metrics::DocumentMetrics;
use crate::models::{ExtractorKind, Finding, PageInfo, Structure};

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
                    build_page_info_with_layout(
                        index + 1,
                        normalize_text(&page.text),
                        page.images,
                        page.layout,
                    )
                })
                .collect(),
            // The backend could not split text by page: all of it is reported as page 1.
            ExtractedContent::WholeDocument { text, .. } => {
                vec![build_page_info_with_layout(
                    1,
                    normalize_text(&text),
                    0,
                    None,
                )]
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

/// Helpers for building real `Document`s in unit tests.
#[cfg(test)]
pub(crate) mod test_support {
    use super::Document;
    use crate::extract::structure::{ExtractedContent, ExtractedDocument};
    use crate::extract::ExtractedPage;
    use crate::models::{ExtractorKind, PageLayout};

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
}
