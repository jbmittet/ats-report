use serde::{Deserialize, Serialize};
use std::fmt;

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

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Analysis {
    pub file: String,
    pub structure: Structure,
    pub pages: Vec<PageInfo>,
    pub contact: Contact,
    pub sections: Vec<SectionInfo>,
    pub date_ranges: Vec<String>,
    pub skills: SkillsReport,
    pub job_match: Option<JobMatch>,
    pub findings: Vec<Finding>,
    pub score: Score,
    pub full_text: String,
    pub extractor: ExtractorKind,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Structure {
    pub page_count: usize,
    pub encrypted: bool,
    pub image_count: usize,
    pub total_words: usize,
    pub total_chars: usize,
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

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct SkillsReport {
    pub total: usize,
    pub categories: Vec<SkillCategory>,
    /// Flat list of canonical names, handy for JSON consumers.
    pub all: Vec<String>,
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

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Score {
    pub total: u32,
    pub grade: String,
    pub breakdown: Vec<ScoreItem>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ScoreItem {
    pub category: String,
    pub earned: u32,
    pub max: u32,
    pub reason: String,
}

impl Analysis {
    pub fn error(&mut self, m: impl Into<String>) {
        self.findings.push(Finding {
            severity: Severity::Error,
            message: m.into(),
        });
    }
    pub fn warn(&mut self, m: impl Into<String>) {
        self.findings.push(Finding {
            severity: Severity::Warning,
            message: m.into(),
        });
    }
    pub fn info(&mut self, m: impl Into<String>) {
        self.findings.push(Finding {
            severity: Severity::Info,
            message: m.into(),
        });
    }
}
