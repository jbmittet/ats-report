//! See a PDF resume the way an Applicant Tracking System does.
//!
//! The public API is deliberately small:
//! - [`inspect_file`] (or [`inspect_file_with_extractors`]) runs the whole analysis;
//!   [`analyze_extracted`] runs it on text you extracted yourself.
//! - [`Vocabulary`] ([`Taxonomy`], [`SectionVocabulary`], [`Stopwords`]) and
//!   [`Profile`] configure it.
//! - [`models`] holds the result types, and [`render_report`] prints them.
//! - [`extract`] holds the extractor contract and the built-in backends.
//!
//! Everything else is an implementation detail.

mod checks;
mod contact;
mod document;
pub mod extract;
mod job;
mod metrics;
pub mod models;
mod parse;
mod profiles;
mod regexes;
mod report;
mod scoring;
mod sections;
mod skills;
mod thresholds;
mod vocabulary;

pub use job::Stopwords;
pub use profiles::Profile;
pub use report::{render_report, ReportOptions};
pub use sections::SectionVocabulary;
pub use skills::Taxonomy;
pub use vocabulary::Vocabulary;

use std::path::{Path, PathBuf};
use thiserror::Error;

use crate::checks::run_checks;
use crate::document::Document;
use crate::extract::{
    extract_with_chain, ExtractedDocument, LopdfExtractor, PdfExtractExtractor, PdfExtractor,
    PdfiumExtractor,
};
use crate::models::Analysis;
use crate::parse::Parsed;
use crate::profiles::resolve_profile;
use crate::scoring::compute_score;

#[derive(Debug, Error)]
pub enum InspectError {
    #[error("Cannot open PDF: {message}")]
    OpenPdf { message: String },

    #[error("could not load {what} '{}': {message}", path.display())]
    LoadData {
        what: &'static str,
        path: PathBuf,
        message: String,
    },

    #[error("unknown profile '{name}' (available: {available})")]
    UnknownProfile { name: String, available: String },
}

#[derive(Debug, Clone, Default)]
pub struct InspectOptions {
    pub job_description: Option<String>,
    pub profile: Option<String>,
    pub skills_file: Option<PathBuf>,
    pub sections_file: Option<PathBuf>,
    pub stopwords_file: Option<PathBuf>,
}

/// Inspect a PDF file on disk and return the complete ATS analysis, using the
/// default extractor chain (see [`extract::extract_document`]).
pub fn inspect_file(path: &Path, options: &InspectOptions) -> Result<Analysis, InspectError> {
    let pdfium = PdfiumExtractor::from_env();
    inspect_file_with_extractors(
        path,
        options,
        &[&pdfium, &LopdfExtractor, &PdfExtractExtractor],
    )
}

/// Like [`inspect_file`], with the caller's own ordered extractor chain
/// (see [`extract::extract_with_chain`] for how the chain picks a result).
pub fn inspect_file_with_extractors(
    path: &Path,
    options: &InspectOptions,
    extractors: &[&dyn PdfExtractor],
) -> Result<Analysis, InspectError> {
    let skills = load_data_file(
        options.skills_file.as_deref(),
        "skills taxonomy",
        Taxonomy::from_toml,
    )?;
    let sections = load_data_file(
        options.sections_file.as_deref(),
        "section headers",
        SectionVocabulary::from_toml,
    )?;
    let stopwords = load_data_file(
        options.stopwords_file.as_deref(),
        "stopwords",
        Stopwords::from_toml,
    )?;
    let builtin = Vocabulary::builtin();
    let vocabulary = Vocabulary {
        skills: skills.as_ref().unwrap_or(builtin.skills),
        sections: sections.as_ref().unwrap_or(builtin.sections),
        stopwords: stopwords.as_ref().unwrap_or(builtin.stopwords),
    };

    let profile: Option<Profile> = match &options.profile {
        Some(name) => resolve_profile(name).map_err(|available| InspectError::UnknownProfile {
            name: name.clone(),
            available,
        })?,
        None => None,
    };

    let extracted = extract_with_chain(path, extractors)
        .map_err(|message| InspectError::OpenPdf { message })?;

    Ok(analyze_extracted(
        path.display().to_string(),
        extracted,
        &vocabulary,
        profile.as_ref(),
        options.job_description.as_deref(),
    ))
}

/// Load and parse an optional data file that replaces a built-in word list.
fn load_data_file<T>(
    path: Option<&Path>,
    what: &'static str,
    parse: impl Fn(&str) -> Result<T, String>,
) -> Result<Option<T>, InspectError> {
    let Some(path) = path else {
        return Ok(None);
    };
    let error = |message: String| InspectError::LoadData {
        what,
        path: path.to_path_buf(),
        message,
    };
    let raw = std::fs::read_to_string(path).map_err(|e| error(e.to_string()))?;
    parse(&raw).map(Some).map_err(error)
}

/// Run the pure analysis pipeline on an already-extracted document.
///
/// Each stage takes the previous stage's output by type, so the stages cannot
/// run out of order and `Analysis` is assembled exactly once at the end.
pub fn analyze_extracted(
    file: String,
    extracted: ExtractedDocument,
    vocabulary: &Vocabulary,
    profile: Option<&Profile>,
    job_description: Option<&str>,
) -> Analysis {
    let document = Document::from_extracted(file, extracted);
    let parsed = Parsed::from_document(&document, vocabulary, job_description);
    let findings = run_checks(&document, &parsed, vocabulary.skills, profile);
    let score = compute_score(&document, &parsed);
    Analysis::new(document, parsed, findings, score)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::{ExtractedContent, ExtractedPage, Extraction};
    use crate::models::ExtractorKind;

    /// A backend that returns fixed text for any file.
    struct FixedText(&'static str);

    impl PdfExtractor for FixedText {
        fn kind(&self) -> ExtractorKind {
            ExtractorKind::Lopdf
        }
        fn extract_file(&self, _path: &Path) -> Result<Extraction, String> {
            Ok(Extraction {
                encrypted: false,
                content: ExtractedContent::Pages(vec![ExtractedPage {
                    text: self.0.into(),
                    images: 0,
                    layout: None,
                }]),
            })
        }
    }

    #[test]
    fn callers_can_inject_their_own_extractor_chain() {
        // Any existing file works: the injected backend doesn't read it.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let analysis = inspect_file_with_extractors(
            &path,
            &InspectOptions::default(),
            &[&FixedText(
                "Jane Doe\njane@example.com\nSKILLS\nRust, Docker\n",
            )],
        )
        .unwrap();
        assert_eq!(analysis.extractor(), ExtractorKind::Lopdf);
        assert_eq!(
            analysis.contact().email.as_deref(),
            Some("jane@example.com")
        );
        assert!(analysis.skills().contains("Rust"));
    }

    #[test]
    fn an_empty_extractor_chain_is_an_open_error() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let err = inspect_file_with_extractors(&path, &InspectOptions::default(), &[]).unwrap_err();
        assert!(matches!(err, InspectError::OpenPdf { .. }), "{err}");
    }
}
