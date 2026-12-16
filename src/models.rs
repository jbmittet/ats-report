use serde::{Deserialize, Serialize};
use std::fmt;

use crate::document::Document;
use crate::parse::Parsed;
use crate::thresholds::{
    MAX_ACCEPTABLE_PAGES, MAX_GOOD_PAGES, MIN_COLUMNS_FOR_MULTI_COLUMN, MIN_READING_ORDER_JUMPS,
    MIN_USABLE_WORDS,
};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PageStatus {
    #[default]
    Ok,
    Empty,
    Suspicious,
}

impl PageStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            PageStatus::Ok => "ok",
            PageStatus::Empty => "empty",
            PageStatus::Suspicious => "suspicious",
        }
    }
}

impl fmt::Display for PageStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExtractorKind {
    #[default]
    #[serde(rename = "PDFium")]
    Pdfium,
    #[serde(rename = "lopdf")]
    Lopdf,
    #[serde(rename = "pdf-extract")]
    PdfExtract,
}

impl ExtractorKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ExtractorKind::Pdfium => "PDFium",
            ExtractorKind::Lopdf => "lopdf",
            ExtractorKind::PdfExtract => "pdf-extract",
        }
    }
}

impl fmt::Display for ExtractorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The complete result of inspecting one PDF.
///
/// It is assembled exactly once, from the outputs of every pipeline stage, by
/// [`Analysis::new`]. Its fields are private, so the values derived from one
/// another (word counts, skill totals, score total, ...) cannot drift apart.
/// The JSON form is flat: the document and parsed fields sit at the top level.
#[derive(Serialize, Debug, Clone)]
pub struct Analysis {
    #[serde(flatten)]
    document: Document,
    #[serde(flatten)]
    parsed: Parsed,
    findings: Vec<Finding>,
    score: Score,
}

impl Analysis {
    /// Assemble the final analysis. `findings` are appended after the extraction notices.
    pub fn new(document: Document, parsed: Parsed, findings: Vec<Finding>, score: Score) -> Self {
        let findings = document.notices().iter().cloned().chain(findings).collect();
        Self {
            document,
            parsed,
            findings,
            score,
        }
    }

    pub fn document(&self) -> &Document {
        &self.document
    }
    pub fn parsed(&self) -> &Parsed {
        &self.parsed
    }
    pub fn file(&self) -> &str {
        self.document.file()
    }
    pub fn extractor(&self) -> ExtractorKind {
        self.document.extractor()
    }
    pub fn structure(&self) -> &Structure {
        self.document.structure()
    }
    pub fn pages(&self) -> &[PageInfo] {
        self.document.pages()
    }
    pub fn full_text(&self) -> &str {
        self.document.full_text()
    }
    pub fn contact(&self) -> &Contact {
        &self.parsed.contact
    }
    pub fn sections(&self) -> &[SectionInfo] {
        &self.parsed.sections
    }
    pub fn date_ranges(&self) -> &[String] {
        &self.parsed.date_ranges
    }
    pub fn skills(&self) -> &SkillsReport {
        &self.parsed.skills
    }
    pub fn job_match(&self) -> Option<&JobMatch> {
        self.parsed.job_match.as_ref()
    }
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }
    pub fn score(&self) -> &Score {
        &self.score
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Structure {
    pub page_count: usize,
    pub encrypted: bool,
    pub image_count: usize,
    pub total_words: usize,
    pub total_chars: usize,
}

/// How a resume's page count compares with the recommended length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentLength {
    NoPages,
    Good,
    Long,
    TooLong,
}

impl Structure {
    /// True when enough text was extracted for an ATS to work with.
    pub fn has_usable_text(&self) -> bool {
        self.total_words >= MIN_USABLE_WORDS
    }

    pub fn length(&self) -> DocumentLength {
        match self.page_count {
            0 => DocumentLength::NoPages,
            n if n <= MAX_GOOD_PAGES => DocumentLength::Good,
            n if n <= MAX_ACCEPTABLE_PAGES => DocumentLength::Long,
            _ => DocumentLength::TooLong,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct PageLayout {
    /// Estimated number of horizontal text columns on this page (1 = single column).
    pub estimated_columns: usize,
    /// Number of significant upward jumps in extracted reading order.
    pub reading_order_jumps: usize,
    /// Number of text segments with suspiciously tiny height (< 5pt).
    pub tiny_text_segments: usize,
}

impl PageLayout {
    pub fn is_multi_column(&self) -> bool {
        self.estimated_columns >= MIN_COLUMNS_FOR_MULTI_COLUMN
    }

    pub fn has_reading_order_jumps(&self) -> bool {
        self.reading_order_jumps >= MIN_READING_ORDER_JUMPS
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PageInfo {
    pub page: usize,
    pub words: usize,
    pub lines: usize,
    pub short_line_ratio: f32,
    pub weird_glyphs: usize,
    pub images: usize,
    pub status: PageStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<PageLayout>,
    pub text: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Contact {
    pub name_guess: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub linkedin: Option<String>,
    pub github: Option<String>,
    pub urls: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SectionInfo {
    pub name: String,
    pub found: bool,
    pub line_count: usize,
}

/// Skills found in a text, grouped by category.
///
/// `total` and `all` are derived from `categories` by [`SkillsReport::from_categories`];
/// the fields are private so the three can never disagree.
#[derive(Serialize, Debug, Clone, Default)]
pub struct SkillsReport {
    total: usize,
    categories: Vec<SkillCategory>,
    /// Flat list of canonical names, handy for JSON consumers.
    all: Vec<String>,
}

impl SkillsReport {
    /// Build a report from its categories; empty categories are dropped.
    pub fn from_categories(categories: Vec<SkillCategory>) -> Self {
        let categories: Vec<SkillCategory> = categories
            .into_iter()
            .filter(|c| !c.skills.is_empty())
            .collect();
        let all: Vec<String> = categories
            .iter()
            .flat_map(|c| c.skills.iter().map(|h| h.name.clone()))
            .collect();
        Self {
            total: all.len(),
            categories,
            all,
        }
    }

    pub fn total(&self) -> usize {
        self.total
    }
    pub fn categories(&self) -> &[SkillCategory] {
        &self.categories
    }
    pub fn all(&self) -> &[String] {
        &self.all
    }
    pub fn contains(&self, skill_name: &str) -> bool {
        self.all.iter().any(|s| s == skill_name)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SkillCategory {
    pub category: String,
    pub skills: Vec<SkillHit>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SkillHit {
    pub name: String,
    /// First spelling in the resume that triggered the match.
    pub matched_as: String,
    /// All distinct spellings of this skill found in the resume.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matched_aliases: Vec<String>,
    pub mentions: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct JobMatch {
    /// Skills the job description asks for (per taxonomy).
    pub required_skills: Vec<String>,
    pub matched: Vec<String>,
    pub missing: Vec<String>,
    pub match_percent: u32,
    /// Frequent non-skill words from the JD that are absent from the resume.
    pub other_missing_keywords: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Finding {
    pub severity: Severity,
    pub message: String,
}

impl Finding {
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            message: message.into(),
        }
    }
    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            message: message.into(),
        }
    }
    pub fn info(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Info,
            message: message.into(),
        }
    }
}

/// The 0-100 ATS score.
///
/// `total` and `grade` are derived from `breakdown` by [`Score::from_breakdown`];
/// the fields are private so they can never disagree.
#[derive(Serialize, Debug, Clone)]
pub struct Score {
    total: u32,
    grade: String,
    breakdown: Vec<ScoreItem>,
}

impl Score {
    pub fn from_breakdown(breakdown: Vec<ScoreItem>) -> Self {
        let total = breakdown.iter().map(|i| i.earned).sum();
        Self {
            total,
            grade: crate::scoring::grade_for(total).to_string(),
            breakdown,
        }
    }

    pub fn total(&self) -> u32 {
        self.total
    }
    pub fn grade(&self) -> &str {
        &self.grade
    }
    pub fn breakdown(&self) -> &[ScoreItem] {
        &self.breakdown
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ScoreItem {
    pub category: String,
    pub earned: u32,
    pub max: u32,
    pub reason: String,
}

impl ScoreItem {
    /// `earned` is capped at `max`.
    pub fn new(category: &str, earned: u32, max: u32, reason: impl Into<String>) -> Self {
        Self {
            category: category.to_string(),
            earned: earned.min(max),
            max,
            reason: reason.into(),
        }
    }
}
