//! The extractor contract and the fallback chain that picks between backends.

use crate::models::{ExtractorKind, Finding};
use std::path::Path;

use super::{ExtractedPage, LopdfExtractor, PdfExtractExtractor, PdfiumExtractor};

/// The text an extractor recovered from a PDF.
#[derive(Debug, Clone)]
pub enum ExtractedContent {
    /// One entry per PDF page, in page order.
    Pages(Vec<ExtractedPage>),
    /// Text of the whole document, for backends that cannot attribute text to pages.
    WholeDocument { page_count: usize, text: String },
}

impl ExtractedContent {
    /// Number of pages in the PDF (not the number of text entries).
    pub fn page_count(&self) -> usize {
        match self {
            ExtractedContent::Pages(pages) => pages.len(),
            ExtractedContent::WholeDocument { page_count, .. } => *page_count,
        }
    }

    pub fn has_text(&self) -> bool {
        match self {
            ExtractedContent::Pages(pages) => pages.iter().any(|p| !p.text.trim().is_empty()),
            ExtractedContent::WholeDocument { text, .. } => !text.trim().is_empty(),
        }
    }
}

/// What a single [`PdfExtractor`] returns.
#[derive(Debug, Clone)]
pub struct Extraction {
    pub encrypted: bool,
    pub content: ExtractedContent,
}

/// Result of running the extractor chain: the chosen extraction, which backend
/// produced it, and notices about the backends that were tried before it.
#[derive(Debug, Clone)]
pub struct ExtractedDocument {
    pub extractor: ExtractorKind,
    pub encrypted: bool,
    pub content: ExtractedContent,
    pub notices: Vec<Finding>,
}

/// Pluggable PDF extraction backend.
///
/// Contract:
/// - `kind()` names the backend that produced every `Ok` result of `extract_file`.
/// - `Err` means this backend could not read the file; the chain then tries the next one.
/// - `Ok` with no text is a valid result (for example a scanned PDF). The chain keeps it
///   as a last resort and still asks later backends for text.
/// - `ExtractedContent::Pages` holds exactly one entry per PDF page.
pub trait PdfExtractor {
    fn kind(&self) -> ExtractorKind;
    fn extract_file(&self, path: &Path) -> Result<Extraction, String>;
}

/// Run an ordered chain of extractors.
///
/// The first extraction that contains text wins. If no backend finds any text, the
/// first successful (empty) extraction is returned, so a scanned PDF still yields
/// its page and image counts. Notices describe only the backends tried before the
/// chosen one.
pub fn extract_with_chain(
    path: &Path,
    extractors: &[&dyn PdfExtractor],
) -> Result<ExtractedDocument, String> {
    if let Err(e) = std::fs::metadata(path) {
        return Err(e.to_string());
    }

    let mut notices: Vec<Finding> = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    // First empty-but-successful extraction, with the number of notices recorded before it.
    let mut first_empty: Option<(ExtractorKind, Extraction, usize)> = None;

    for extractor in extractors {
        let kind = extractor.kind();
        match extractor.extract_file(path) {
            Ok(extraction) if extraction.content.has_text() => {
                return Ok(finish(kind, extraction, notices));
            }
            Ok(extraction) => {
                if first_empty.is_none() {
                    first_empty = Some((kind, extraction, notices.len()));
                }
                notices.push(Finding::info(format!(
                    "{kind} extracted no text; falling back to the next extractor."
                )));
            }
            Err(err) => {
                notices.push(Finding::info(format!(
                    "{kind} extraction unavailable; falling back: {err}"
                )));
                failures.push(format!("{kind}: {err}"));
            }
        }
    }

    if let Some((kind, extraction, notices_before)) = first_empty {
        notices.truncate(notices_before);
        return Ok(finish(kind, extraction, notices));
    }

    Err(if failures.is_empty() {
        "no PDF extractors configured".to_string()
    } else {
        failures.join("; ")
    })
}

fn finish(
    kind: ExtractorKind,
    extraction: Extraction,
    mut notices: Vec<Finding>,
) -> ExtractedDocument {
    if matches!(extraction.content, ExtractedContent::WholeDocument { .. }) {
        notices.push(Finding::info(format!(
            "{kind} extracted the document as a whole; per-page text is unavailable."
        )));
    }
    ExtractedDocument {
        extractor: kind,
        encrypted: extraction.encrypted,
        content: extraction.content,
        notices,
    }
}

/// Extract a PDF with the default chain: PDFium (configured from the environment,
/// see [`PdfiumLibrary::from_env`](super::PdfiumLibrary::from_env)), then `lopdf`,
/// then `pdf-extract`.
pub fn extract_document(path: &Path) -> Result<ExtractedDocument, String> {
    let pdfium = PdfiumExtractor::from_env();
    extract_with_chain(path, &[&pdfium, &LopdfExtractor, &PdfExtractExtractor])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Severity;

    /// Stub backend returning a fixed outcome.
    struct Stub {
        kind: ExtractorKind,
        outcome: Result<&'static str, &'static str>,
    }

    impl PdfExtractor for Stub {
        fn kind(&self) -> ExtractorKind {
            self.kind
        }
        fn extract_file(&self, _path: &Path) -> Result<Extraction, String> {
            let text = self.outcome.map_err(str::to_string)?;
            Ok(Extraction {
                encrypted: false,
                content: ExtractedContent::Pages(vec![ExtractedPage {
                    text: text.into(),
                    images: 0,
                    layout: None,
                }]),
            })
        }
    }

    const FAILS: Stub = Stub {
        kind: ExtractorKind::Pdfium,
        outcome: Err("simulated pdfium failure"),
    };
    const EMPTY: Stub = Stub {
        kind: ExtractorKind::Pdfium,
        outcome: Ok("   "),
    };
    const TEXT: Stub = Stub {
        kind: ExtractorKind::Lopdf,
        outcome: Ok("Jane Doe\njane@example.com\nExperience\n"),
    };

    fn existing_file() -> std::path::PathBuf {
        // Any existing file works: stub extractors don't parse it.
        Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")
    }

    #[test]
    fn fallback_chain_recovers_and_records_info_notice() {
        let doc = extract_with_chain(&existing_file(), &[&FAILS, &TEXT])
            .expect("fallback should succeed");
        assert_eq!(doc.extractor, ExtractorKind::Lopdf);
        assert_eq!(doc.content.page_count(), 1);
        assert!(doc
            .notices
            .iter()
            .any(|n| n.severity == Severity::Info && n.message.contains("falling back")));
    }

    #[test]
    fn an_empty_extraction_falls_through_to_a_backend_with_text() {
        let doc = extract_with_chain(&existing_file(), &[&EMPTY, &TEXT]).unwrap();
        assert_eq!(doc.extractor, ExtractorKind::Lopdf);
        assert!(doc.content.has_text());
        assert!(doc.notices[0].message.contains("extracted no text"));
    }

    #[test]
    fn when_no_backend_finds_text_the_first_successful_one_is_kept_without_notices() {
        let doc = extract_with_chain(&existing_file(), &[&EMPTY, &FAILS]).unwrap();
        assert_eq!(doc.extractor, ExtractorKind::Pdfium);
        assert!(!doc.content.has_text());
        assert!(doc.notices.is_empty(), "{:?}", doc.notices);
    }

    #[test]
    fn the_chain_fails_when_every_backend_fails() {
        let err = extract_with_chain(&existing_file(), &[&FAILS]).unwrap_err();
        assert!(err.contains("simulated pdfium failure"));
    }

    #[test]
    fn fallback_chain_fails_on_missing_file() {
        let missing = Path::new("/nonexistent/path/to/resume.pdf");
        let err = extract_with_chain(missing, &[&TEXT]).unwrap_err();
        assert!(!err.is_empty());
    }

    #[test]
    fn whole_document_page_count_comes_from_the_content() {
        let content = ExtractedContent::WholeDocument {
            page_count: 3,
            text: "x".into(),
        };
        assert_eq!(content.page_count(), 3);
    }
}
