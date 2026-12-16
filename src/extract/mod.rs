//! PDF text extraction: one module per backend plus the fallback chain that picks between them.

mod chain;
mod layout;
mod lopdf_backend;
mod pdf_extract_backend;
mod pdfium;

pub use chain::{
    extract_document, extract_with_chain, ExtractedContent, ExtractedDocument, Extraction,
    PdfExtractor,
};
pub use lopdf_backend::LopdfExtractor;
pub use pdf_extract_backend::PdfExtractExtractor;
pub use pdfium::{PdfiumExtractor, PdfiumLibrary};

use crate::models::PageLayout;

/// Text and objects recovered from one PDF page.
#[derive(Debug, Clone)]
pub struct ExtractedPage {
    pub text: String,
    pub images: usize,
    pub layout: Option<PageLayout>,
}

/// Normalise backend text: drop carriage returns, turn non-breaking spaces into spaces,
/// and trim trailing whitespace on every line.
pub(crate) fn normalize_text(s: &str) -> String {
    s.replace('\r', "")
        .replace('\u{00A0}', " ")
        .lines()
        .map(|l| l.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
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
}
