use crate::models::{Analysis, ExtractorKind, Finding, Severity};
use lopdf::{Document, Object};
use std::path::Path;

use super::{build_page_info_with_layout, extract, normalize_text, ExtractedPage};

/// Result of extracting pages, structure, and extractor notices from a PDF.
#[derive(Debug, Clone)]
pub struct ExtractedDocument {
    pub page_count: usize,
    pub encrypted: bool,
    pub extractor: ExtractorKind,
    pub pages: Vec<ExtractedPage>,
    pub notices: Vec<Finding>,
}

/// Pluggable PDF extraction backend.
pub trait PdfExtractor {
    fn kind(&self) -> ExtractorKind;
    fn extract_file(&self, path: &Path) -> Result<ExtractedDocument, String>;
}

/// Primary extractor backed by bundled PDFium (provides text, images, encryption, and bounding boxes).
pub struct PdfiumExtractor;

impl PdfExtractor for PdfiumExtractor {
    fn kind(&self) -> ExtractorKind {
        ExtractorKind::Pdfium
    }

    fn extract_file(&self, path: &Path) -> Result<ExtractedDocument, String> {
        let out = extract(path)?;
        Ok(ExtractedDocument {
            page_count: out.pages.len(),
            encrypted: out.encrypted,
            extractor: ExtractorKind::Pdfium,
            pages: out.pages,
            notices: Vec::new(),
        })
    }
}

/// Pure-Rust fallback extractor using `lopdf` (with `pdf-extract` whole-document fallback).
pub struct LopdfFallbackExtractor;

impl PdfExtractor for LopdfFallbackExtractor {
    fn kind(&self) -> ExtractorKind {
        ExtractorKind::Lopdf
    }

    fn extract_file(&self, path: &Path) -> Result<ExtractedDocument, String> {
        let doc = Document::load(path).map_err(|e| e.to_string())?;
        let encrypted = doc.is_encrypted();
        let pages_map = doc.get_pages();
        let page_count = pages_map.len();

        let mut pages = Vec::with_capacity(page_count);
        for (&page_no, &page_id) in pages_map.iter() {
            let text = doc.extract_text(&[page_no]).unwrap_or_default();
            let images = count_page_images(&doc, page_id);
            pages.push(ExtractedPage {
                text,
                images,
                layout: None,
            });
        }

        if pages.iter().any(|p| !p.text.trim().is_empty()) {
            return Ok(ExtractedDocument {
                page_count,
                encrypted,
                extractor: ExtractorKind::Lopdf,
                pages,
                notices: Vec::new(),
            });
        }

        // Whole-document fallback via `pdf-extract` when per-page `lopdf` yields no text.
        let mut notices = Vec::new();
        match pdf_extract::extract_text(path) {
            Ok(full) if !full.trim().is_empty() => {
                notices.push(Finding {
                    severity: Severity::Info,
                    message: "Per-page extraction returned no text; used whole-document extractor as fallback (per-page text unavailable).".into(),
                });
                Ok(ExtractedDocument {
                    page_count,
                    encrypted,
                    extractor: ExtractorKind::PdfExtract,
                    pages: vec![ExtractedPage {
                        text: full,
                        images: 0,
                        layout: None,
                    }],
                    notices,
                })
            }
            Ok(_) => Ok(ExtractedDocument {
                page_count,
                encrypted,
                extractor: ExtractorKind::Lopdf,
                pages,
                notices,
            }),
            Err(e) => {
                notices.push(Finding {
                    severity: Severity::Error,
                    message: format!("Text extraction failed: {e}"),
                });
                Ok(ExtractedDocument {
                    page_count,
                    encrypted,
                    extractor: ExtractorKind::Lopdf,
                    pages,
                    notices,
                })
            }
        }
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

/// Run an ordered chain of extractors, falling back when an earlier backend fails.
pub fn extract_with_chain(
    path: &Path,
    extractors: &[&dyn PdfExtractor],
) -> Result<ExtractedDocument, String> {
    if let Err(e) = std::fs::metadata(path) {
        return Err(e.to_string());
    }

    let mut prior_failures: Vec<(ExtractorKind, String)> = Vec::new();

    for extractor in extractors {
        match extractor.extract_file(path) {
            Ok(mut doc) => {
                let mut notices = Vec::new();
                for (failed_kind, err) in prior_failures {
                    notices.push(Finding {
                        severity: Severity::Info,
                        message: format!(
                            "{failed_kind} extraction unavailable; falling back: {err}"
                        ),
                    });
                }
                notices.append(&mut doc.notices);
                doc.notices = notices;
                return Ok(doc);
            }
            Err(err) => {
                prior_failures.push((extractor.kind(), err));
            }
        }
    }

    let summary = prior_failures
        .into_iter()
        .map(|(k, e)| format!("{k}: {e}"))
        .collect::<Vec<_>>()
        .join("; ");
    Err(if summary.is_empty() {
        "no PDF extractors configured".to_string()
    } else {
        summary
    })
}

/// Extract a PDF using PDFium first, falling back to `lopdf` / `pdf-extract` only if PDFium fails.
pub fn extract_document(path: &Path) -> Result<ExtractedDocument, String> {
    let primary = PdfiumExtractor;
    let fallback = LopdfFallbackExtractor;
    extract_with_chain(path, &[&primary, &fallback])
}

/// Populate the extraction portion of an `Analysis` from an `ExtractedDocument`.
pub fn build_analysis_from_extracted(file: String, extracted: ExtractedDocument) -> Analysis {
    let mut a = Analysis {
        file,
        extractor: extracted.extractor,
        findings: extracted.notices,
        ..Default::default()
    };

    a.structure.encrypted = extracted.encrypted;
    a.structure.page_count = extracted.page_count;

    let mut total_images = 0usize;
    for (index, page) in extracted.pages.into_iter().enumerate() {
        let page_no = if extracted.extractor == ExtractorKind::PdfExtract {
            1
        } else {
            index + 1
        };
        total_images += page.images;
        a.pages.push(build_page_info_with_layout(
            page_no,
            normalize_text(&page.text),
            page.images,
            page.layout,
        ));
    }

    a.structure.image_count = total_images;
    a.full_text = a
        .pages
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    a.structure.total_chars = a.full_text.chars().count();
    a.structure.total_words = a.full_text.split_whitespace().count();
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingExtractor;
    impl PdfExtractor for FailingExtractor {
        fn kind(&self) -> ExtractorKind {
            ExtractorKind::Pdfium
        }
        fn extract_file(&self, _path: &Path) -> Result<ExtractedDocument, String> {
            Err("simulated pdfium failure".into())
        }
    }

    struct StubExtractor;
    impl PdfExtractor for StubExtractor {
        fn kind(&self) -> ExtractorKind {
            ExtractorKind::Lopdf
        }
        fn extract_file(&self, _path: &Path) -> Result<ExtractedDocument, String> {
            Ok(ExtractedDocument {
                page_count: 1,
                encrypted: false,
                extractor: ExtractorKind::Lopdf,
                pages: vec![ExtractedPage {
                    text: "Jane Doe\njane@example.com\nExperience\n".into(),
                    images: 0,
                    layout: None,
                }],
                notices: Vec::new(),
            })
        }
    }

    #[test]
    fn fallback_chain_recovers_and_records_info_notice() {
        // Point at any existing file (Cargo.toml) since stub extractors don't parse it.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let doc = extract_with_chain(&path, &[&FailingExtractor, &StubExtractor])
            .expect("fallback should succeed");
        assert_eq!(doc.extractor, ExtractorKind::Lopdf);
        assert_eq!(doc.pages.len(), 1);
        assert!(doc
            .notices
            .iter()
            .any(|n| n.severity == Severity::Info && n.message.contains("falling back")));
    }

    #[test]
    fn fallback_chain_fails_on_missing_file() {
        let missing = Path::new("/nonexistent/path/to/resume.pdf");
        let err = extract_with_chain(missing, &[&StubExtractor]).unwrap_err();
        assert!(!err.is_empty());
    }
}
