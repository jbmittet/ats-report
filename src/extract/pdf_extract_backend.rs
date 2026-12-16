//! Whole-document extraction with `pdf-extract` (no per-page text).

use lopdf::Document;
use std::path::Path;

use super::{ExtractedContent, Extraction, PdfExtractor};
use crate::models::ExtractorKind;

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
