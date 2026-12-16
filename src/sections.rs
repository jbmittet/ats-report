use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use crate::models::{SectionInfo, SectionKind};

const DEFAULT_SECTIONS_TOML: &str = include_str!("../data/sections.toml");

/// A header line with more words than this is never treated as a section header.
const MAX_HEADER_WORDS: usize = 4;

#[derive(Debug, Deserialize)]
struct SectionsFile {
    sections: Vec<SectionDef>,
}

#[derive(Debug, Deserialize)]
struct SectionDef {
    kind: SectionKind,
    aliases: Vec<String>,
}

/// Which header spellings map to which canonical section.
///
/// The built-in vocabulary comes from `data/sections.toml`; another one can be
/// loaded with [`SectionVocabulary::from_toml`] (the CLI's `--sections-file`).
#[derive(Debug, Clone)]
pub struct SectionVocabulary {
    by_alias: HashMap<String, SectionKind>,
}

static DEFAULT_SECTIONS: LazyLock<SectionVocabulary> = LazyLock::new(|| {
    SectionVocabulary::from_toml(DEFAULT_SECTIONS_TOML)
        .expect("built-in data/sections.toml must be valid")
});

pub(crate) fn default_sections() -> &'static SectionVocabulary {
    &DEFAULT_SECTIONS
}

impl SectionVocabulary {
    pub fn from_toml(toml_str: &str) -> Result<Self, String> {
        let parsed: SectionsFile =
            toml::from_str(toml_str).map_err(|e| format!("invalid sections TOML: {e}"))?;
        let mut by_alias = HashMap::new();
        for def in parsed.sections {
            for alias in def.aliases {
                let key = normalize_header(&alias)
                    .ok_or_else(|| format!("section alias '{alias}' is empty or has more than {MAX_HEADER_WORDS} words"))?;
                if let Some(previous) = by_alias.insert(key, def.kind) {
                    if previous != def.kind {
                        return Err(format!(
                            "section alias '{alias}' is listed for both {previous} and {}",
                            def.kind
                        ));
                    }
                }
            }
        }
        Ok(Self { by_alias })
    }

    /// Returns the canonical section if the line looks like a section header.
    pub(crate) fn detect_header(&self, line: &str) -> Option<SectionKind> {
        self.by_alias.get(&normalize_header(line)?).copied()
    }

    /// Every canonical section, in canonical order, with whether a header was found
    /// and how many non-empty lines follow it (until the next header).
    pub(crate) fn detect_sections(&self, text: &str) -> Vec<SectionInfo> {
        let mut counts: BTreeMap<SectionKind, usize> = BTreeMap::new();
        let mut current: Option<SectionKind> = None;

        for line in text.lines() {
            if let Some(sec) = self.detect_header(line) {
                current = Some(sec);
                counts.entry(sec).or_insert(0);
                continue;
            }
            if let Some(sec) = current {
                if !line.trim().is_empty() {
                    *counts.entry(sec).or_insert(0) += 1;
                }
            }
        }

        SectionKind::ALL
            .iter()
            .map(|&kind| SectionInfo {
                name: kind,
                found: counts.contains_key(&kind),
                line_count: counts.get(&kind).copied().unwrap_or(0),
            })
            .collect()
    }
}

fn is_decorative(c: char) -> bool {
    matches!(
        c,
        ':' | '-' | '–' | '—' | '•' | '·' | '▪' | '■' | '●' | '|' | '*' | '_' | '═' | '─'
    )
}

/// Lowercase a candidate header, strip decorations and collapse inner whitespace.
/// Returns `None` for empty lines and lines too long to be a header.
fn normalize_header(line: &str) -> Option<String> {
    let trimmed = line.trim().trim_matches(is_decorative).trim();
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.is_empty() || words.len() > MAX_HEADER_WORDS {
        return None;
    }
    Some(words.join(" ").to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detect_section_header(line: &str) -> Option<SectionKind> {
        default_sections().detect_header(line)
    }

    fn detect_sections(text: &str) -> Vec<SectionInfo> {
        default_sections().detect_sections(text)
    }

    fn section<'a>(sections: &'a [SectionInfo], name: &str) -> &'a SectionInfo {
        sections
            .iter()
            .find(|s| s.name.as_str() == name)
            .unwrap_or_else(|| panic!("section {name} missing"))
    }

    #[test]
    fn detects_headers_case_insensitively_and_ignores_colon() {
        assert_eq!(
            detect_section_header("EXPERIENCE"),
            Some(SectionKind::Experience)
        );
        assert_eq!(
            detect_section_header("Experience:"),
            Some(SectionKind::Experience)
        );
        assert_eq!(
            detect_section_header("  Work History  "),
            Some(SectionKind::Experience)
        );
        assert_eq!(
            detect_section_header("education & training"),
            Some(SectionKind::Education)
        );
        assert_eq!(
            detect_section_header("TECH STACK"),
            Some(SectionKind::Skills)
        );
        assert_eq!(
            detect_section_header("Licenses & Certifications"),
            Some(SectionKind::Certifications)
        );
    }

    #[test]
    fn detects_decorated_and_multi_space_headers() {
        assert_eq!(
            detect_section_header("— EXPERIENCE —"),
            Some(SectionKind::Experience)
        );
        assert_eq!(
            detect_section_header("■ WORK   HISTORY"),
            Some(SectionKind::Experience)
        );
        assert_eq!(
            detect_section_header("• Core   Competencies:"),
            Some(SectionKind::Skills)
        );
    }

    #[test]
    fn rejects_lines_that_are_not_headers() {
        assert_eq!(detect_section_header(""), None);
        assert_eq!(detect_section_header("   "), None);
        assert_eq!(detect_section_header("John Doe"), None);
        assert_eq!(
            detect_section_header("Senior Software Engineer at Acme"),
            None
        );
        assert_eq!(
            detect_section_header("A very long line that is not a header"),
            None
        );
    }

    #[test]
    fn counts_non_empty_content_lines_until_the_next_header() {
        let text = "John Doe\nExperienced engineer\n\nEXPERIENCE\nAcme 2020 - 2021\nDid things\n\nEDUCATION\nBSc CS\nSKILLS\nRust, Go\n";
        let sections = detect_sections(text);

        assert!(section(&sections, "Experience").found);
        assert_eq!(section(&sections, "Experience").line_count, 2);
        assert!(section(&sections, "Education").found);
        assert_eq!(section(&sections, "Education").line_count, 1);
        assert!(section(&sections, "Skills").found);
        assert_eq!(section(&sections, "Skills").line_count, 1);
    }

    #[test]
    fn content_before_the_first_header_is_ignored() {
        let sections = detect_sections("John Doe\nSome preamble text\nEXPERIENCE\nAcme\n");
        assert_eq!(section(&sections, "Experience").line_count, 1);
        assert!(!section(&sections, "Summary").found);
    }

    #[test]
    fn header_without_body_is_found_with_zero_lines() {
        let sections = detect_sections("SKILLS\n\nCERTIFICATIONS\n");
        assert!(section(&sections, "Skills").found);
        assert_eq!(section(&sections, "Skills").line_count, 0);
        assert!(section(&sections, "Certifications").found);
        assert_eq!(section(&sections, "Certifications").line_count, 0);
    }

    #[test]
    fn reports_every_known_section_in_canonical_order() {
        let names: Vec<&str> = detect_sections("")
            .into_iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(
            names,
            vec![
                "Summary",
                "Experience",
                "Education",
                "Skills",
                "Projects",
                "Certifications",
                "Languages"
            ]
        );
    }

    #[test]
    fn custom_vocabularies_can_recognise_other_languages() {
        let custom = SectionVocabulary::from_toml(
            r#"
            [[sections]]
            kind = "Experience"
            aliases = ["Expérience professionnelle", "parcours"]
            "#,
        )
        .expect("valid custom sections");
        assert_eq!(
            custom.detect_header("EXPÉRIENCE   PROFESSIONNELLE :"),
            Some(SectionKind::Experience)
        );
        assert_eq!(custom.detect_header("Experience"), None);
        assert_eq!(custom.detect_sections("").len(), SectionKind::ALL.len());
    }

    #[test]
    fn invalid_vocabularies_are_rejected() {
        let unknown_kind = "[[sections]]\nkind = \"Hobbies\"\naliases = [\"hobbies\"]\n";
        assert!(SectionVocabulary::from_toml(unknown_kind).is_err());

        let too_long = "[[sections]]\nkind = \"Skills\"\naliases = [\"one two three four five\"]\n";
        assert!(SectionVocabulary::from_toml(too_long)
            .unwrap_err()
            .contains("more than 4 words"));

        let conflicting = "[[sections]]\nkind = \"Skills\"\naliases = [\"stack\"]\n\
                           [[sections]]\nkind = \"Projects\"\naliases = [\"Stack\"]\n";
        assert!(SectionVocabulary::from_toml(conflicting)
            .unwrap_err()
            .contains("both"));
    }
}
