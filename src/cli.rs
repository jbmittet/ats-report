//! Command-line interface of the `ats-inspector` binary.
//! It belongs to the binary, not to the library: library users never need `clap`.

use ats_inspector::ReportOptions;
use clap::Parser;
use std::path::{Path, PathBuf};

#[derive(Parser, Debug)]
#[command(
    name = "ats-inspector",
    version,
    about = "See your PDF resume the way an ATS does",
    after_help = "EXAMPLES:\n  ats-inspector resume.pdf\n  ats-inspector resume.pdf --job posting.txt --json report.json\n  ats-inspector resume.pdf --profile backend\n  ats-inspector resume.pdf --skills-file custom-skills.toml\n  ats-inspector resume.pdf --sections-file french-sections.toml\n  ats-inspector resume.pdf --json | jq .score\n  ats-inspector resume.pdf --text-only > resume.txt"
)]
pub struct Args {
    /// Path to the PDF file
    pub pdf: PathBuf,

    /// Include the full extracted text, page by page, in the report
    #[arg(short, long, conflicts_with = "quiet")]
    pub raw: bool,

    /// Include a short preview of each page in the report
    #[arg(long, conflicts_with = "quiet")]
    pub previews: bool,

    /// Optional job description file (plain text) to compute keyword match
    #[arg(short, long)]
    pub job: Option<PathBuf>,

    /// Optional role profile for targeted skill-gap tips (e.g. general, frontend, backend, data, devops)
    #[arg(long, value_name = "PROFILE")]
    pub profile: Option<String>,

    /// Optional custom TOML skill taxonomy file (replaces the built-in taxonomy)
    #[arg(long, value_name = "FILE")]
    pub skills_file: Option<PathBuf>,

    /// Optional custom TOML section-header file (replaces the built-in header spellings)
    #[arg(long, value_name = "FILE")]
    pub sections_file: Option<PathBuf>,

    /// Optional custom TOML stopwords file for job-description keywords (replaces the built-in list)
    #[arg(long, value_name = "FILE")]
    pub stopwords_file: Option<PathBuf>,

    /// Write JSON report to FILE ("-" or no value = stdout, which implies --quiet)
    #[arg(long, value_name = "FILE", num_args = 0..=1, default_missing_value = "-")]
    pub json: Option<PathBuf>,

    /// Print the extracted text only, nothing else (implies --quiet)
    #[arg(long = "text-only", conflicts_with_all = ["raw", "previews"])]
    pub text_only: bool,

    /// Suppress the human-readable report
    #[arg(short, long)]
    pub quiet: bool,

    /// Disable ANSI color output (also respects the NO_COLOR environment variable)
    #[arg(long)]
    pub no_color: bool,

    /// Exit non-zero if the score is below this
    #[arg(
        long,
        value_name = "SCORE",
        value_parser = clap::value_parser!(u8).range(0..=100)
    )]
    pub fail_under: Option<u8>,
}

impl Args {
    pub fn json_to_stdout(&self) -> bool {
        self.json.as_deref() == Some(Path::new("-"))
    }

    pub fn is_quiet(&self) -> bool {
        self.quiet || self.text_only || self.json_to_stdout()
    }

    /// Validate flag combinations that depend on option values (such as `--json -`).
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.text_only && self.json_to_stdout() {
            return Err(
                "--text-only and --json - both write to stdout; send the JSON to a file instead",
            );
        }
        if self.json_to_stdout() && (self.raw || self.previews) {
            return Err(
                "--raw/--previews are part of the human-readable report, which --json - suppresses",
            );
        }
        Ok(())
    }
}

impl Args {
    /// Report options for these flags; `color` is decided by the caller.
    pub fn report_options(&self, color: bool) -> ReportOptions {
        ReportOptions {
            raw: self.raw,
            previews: self.previews,
            color,
        }
    }
}
