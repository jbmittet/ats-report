pub mod checks;
pub mod contact;
pub mod document;
pub mod extract;
pub mod job;
pub mod metrics;
pub mod models;
pub mod parse;
pub mod profiles;
pub mod regexes;
pub mod report;
pub mod scoring;
pub mod sections;
pub mod skills;
pub mod thresholds;
pub mod vocabulary;

use std::path::{Path, PathBuf};
use thiserror::Error;

use crate::checks::run_checks;
use crate::document::Document;
use crate::extract::{extract_document, ExtractedDocument};
use crate::job::Stopwords;
use crate::models::Analysis;
use crate::parse::Parsed;
use crate::profiles::Profile;
use crate::scoring::compute_score;
use crate::sections::SectionVocabulary;
use crate::skills::Taxonomy;
use crate::vocabulary::Vocabulary;

#[derive(Debug, Error)]
pub enum InspectError {
    #[error("Cannot open PDF: {message}")]
    OpenPdf { message: String },

    #[error("could not read job description '{}': {source}", path.display())]
    ReadJobDescription {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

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

/// Inspect a PDF file on disk and return the complete ATS analysis.
pub fn inspect_file(path: &Path, options: &InspectOptions) -> Result<Analysis, InspectError> {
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
        Some(name) if name.eq_ignore_ascii_case("general") => None,
        Some(name) => Some(
            Profile::named(name).ok_or_else(|| InspectError::UnknownProfile {
                name: name.clone(),
                available: profiles::available_profile_names().join(", "),
            })?,
        ),
        None => None,
    };

    let extracted = extract_document(path).map_err(|message| InspectError::OpenPdf { message })?;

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
