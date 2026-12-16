use crate::models::{ExtractorKind, Finding};
use lopdf::{Document, Object};
use std::path::Path;

use super::{extract, ExtractedPage};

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

/// Primary extractor backed by bundled PDFium (provides text, images, encryption, and bounding boxes).
pub struct PdfiumExtractor;

impl PdfExtractor for PdfiumExtractor {
    fn kind(&self) -> ExtractorKind {
        ExtractorKind::Pdfium
    }

    fn extract_file(&self, path: &Path) -> Result<Extraction, String> {
        let out = extract(path)?;
        Ok(Extraction {
            encrypted: out.encrypted,
            content: ExtractedContent::Pages(out.pages),
        })
    }
}

/// Pure-Rust per-page extractor using `lopdf`.
pub struct LopdfExtractor;

impl PdfExtractor for LopdfExtractor {
    fn kind(&self) -> ExtractorKind {
        ExtractorKind::Lopdf
    }

    fn extract_file(&self, path: &Path) -> Result<Extraction, String> {
        let doc = Document::load(path).map_err(|e| e.to_string())?;
        let pages = doc
            .get_pages()
            .iter()
            .map(|(&page_no, &page_id)| ExtractedPage {
                text: doc.extract_text(&[page_no]).unwrap_or_default(),
                images: count_page_images(&doc, page_id),
                layout: None,
            })
            .collect();
        Ok(Extraction {
            encrypted: doc.is_encrypted(),
            content: ExtractedContent::Pages(pages),
        })
    }
}

/// Whole-document extractor using `pdf-extract` (no per-page text).
pub struct PdfExtractExtractor;

impl PdfExtractor for PdfExtractExtractor {
    fn kind(&self) -> ExtractorKind {
        ExtractorKind::PdfExtract
    }

    fn extract_file(&self, path: &Path) -> Result<Extraction, String> {
        // `lopdf` supplies the page count and encryption flag that `pdf-extract` does not report.
        let doc = Document::load(path).map_err(|e| e.to_string())?;
        let text = pdf_extract::extract_text(path).map_err(|e| e.to_string())?;
        Ok(Extraction {
            encrypted: doc.is_encrypted(),
            content: ExtractedContent::WholeDocument {
                page_count: doc.get_pages().len(),
                text,
            },
        })
    }
}

/// Count image XObjects referenced by a page's resources.
fn count_page_images(doc: &Document, page_id: lopdf::ObjectId) -> usize {
    let mut count = 0;

    let Ok((resource_dict, resource_ids)) = doc.get_page_resources(page_id) else {
        return 0;
    };

    let mut dicts: Vec<&lopdf::Dictionary> = Vec::new();
    if let Some(d) = resource_dict {
        dicts.push(d);
    }
    for id in resource_ids {
        if let Ok(d) = doc.get_dictionary(id) {
            dicts.push(d);
        }
    }

    for res in dicts {
        let xobjects = match res.get(b"XObject") {
            Ok(Object::Dictionary(d)) => Some(d),
            Ok(Object::Reference(id)) => doc.get_dictionary(*id).ok(),
            _ => None,
        };
        if let Some(xobjs) = xobjects {
            for (_, obj) in xobjs.iter() {
                if let Object::Reference(id) = obj {
                    if let Ok(Object::Stream(stream)) = doc.get_object(*id) {
                        if let Ok(Object::Name(subtype)) = stream.dict.get(b"Subtype") {
                            if subtype.as_slice() == b"Image" {
                                count += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    count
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

/// Extract a PDF with PDFium, falling back to `lopdf`, then `pdf-extract`.
pub fn extract_document(path: &Path) -> Result<ExtractedDocument, String> {
    extract_with_chain(
        path,
        &[&PdfiumExtractor, &LopdfExtractor, &PdfExtractExtractor],
    )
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
