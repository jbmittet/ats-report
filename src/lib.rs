pub mod checks;
pub mod cli;
pub mod contact;
pub mod extract;
pub mod job;
pub mod metrics;
pub mod models;
pub mod profiles;
pub mod regexes;
pub mod report;
pub mod scoring;
pub mod sections;
pub mod skills;

use std::path::{Path, PathBuf};
use thiserror::Error;

use crate::checks::{extract_date_ranges, run_checks_with_metrics};
use crate::contact::extract_contact;
use crate::extract::structure::{
    build_analysis_from_extracted, extract_document, ExtractedDocument,
};
use crate::job::job_match_with_taxonomy;
use crate::metrics::DocumentMetrics;
use crate::models::Analysis;
use crate::profiles::Profile;
use crate::scoring::compute_score_with_metrics;
use crate::sections::detect_sections;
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
pub fn analyze_extracted(
    file: String,
    extracted: ExtractedDocument,
    taxonomy: &Taxonomy,
    profile: Option<&Profile>,
    job_description: Option<&str>,
) -> Analysis {
    let mut analysis = build_analysis_from_extracted(file, extracted);

    analysis.contact = extract_contact(&analysis.full_text);
    analysis.sections = detect_sections(&analysis.full_text);
    analysis.date_ranges = extract_date_ranges(&analysis.full_text);
    analysis.skills = taxonomy.detect(&analysis.full_text);

    if let Some(jd) = job_description {
        analysis.job_match = Some(job_match_with_taxonomy(
            jd,
            &analysis.skills,
            &analysis.full_text,
            taxonomy,
        ));
    }

    let metrics = DocumentMetrics::from_analysis(&analysis);
    run_checks_with_metrics(&mut analysis, &metrics, taxonomy, profile);
    compute_score_with_metrics(&mut analysis, &metrics);
    analysis
}
