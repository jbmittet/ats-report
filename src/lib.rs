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

use std::path::{Path, PathBuf};
use thiserror::Error;

use crate::checks::run_checks;
use crate::document::Document;
use crate::extract::structure::{extract_document, ExtractedDocument};
use crate::models::Analysis;
use crate::parse::Parsed;
use crate::profiles::Profile;
use crate::scoring::compute_score;
use crate::skills::{default_taxonomy, Taxonomy};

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

    #[error("could not load skills taxonomy '{}': {message}", path.display())]
    LoadTaxonomy { path: PathBuf, message: String },

    #[error("unknown profile '{name}' (available: {available})")]
    UnknownProfile { name: String, available: String },
}

#[derive(Debug, Clone, Default)]
pub struct InspectOptions {
    pub job_description: Option<String>,
    pub profile: Option<String>,
    pub skills_file: Option<PathBuf>,
}

/// Inspect a PDF file on disk and return the complete ATS analysis.
pub fn inspect_file(path: &Path, options: &InspectOptions) -> Result<Analysis, InspectError> {
    let taxonomy_owned = match &options.skills_file {
        Some(skills_path) => {
            let raw =
                std::fs::read_to_string(skills_path).map_err(|e| InspectError::LoadTaxonomy {
                    path: skills_path.clone(),
                    message: e.to_string(),
                })?;
            let tax = Taxonomy::from_toml(&raw).map_err(|e| InspectError::LoadTaxonomy {
                path: skills_path.clone(),
                message: e,
            })?;
            Some(tax)
        }
        None => None,
    };
    let taxonomy: &Taxonomy = taxonomy_owned
        .as_ref()
        .unwrap_or_else(|| default_taxonomy());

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
        taxonomy,
        profile.as_ref(),
        options.job_description.as_deref(),
    ))
}

/// Run the pure analysis pipeline on an already-extracted document.
///
/// Each stage takes the previous stage's output by type, so the stages cannot
/// run out of order and `Analysis` is assembled exactly once at the end.
pub fn analyze_extracted(
    file: String,
    extracted: ExtractedDocument,
    taxonomy: &Taxonomy,
    profile: Option<&Profile>,
    job_description: Option<&str>,
) -> Analysis {
    let document = Document::from_extracted(file, extracted);
    let parsed = Parsed::from_document(&document, taxonomy, job_description);
    let findings = run_checks(&document, &parsed, taxonomy, profile);
    let score = compute_score(&document, &parsed);
    Analysis::new(document, parsed, findings, score)
}
