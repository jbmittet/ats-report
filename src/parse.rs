use serde::Serialize;

use crate::checks::extract_date_ranges;
use crate::contact::extract_contact;
use crate::document::Document;
use crate::job::job_match;
use crate::models::{Contact, JobMatch, SectionInfo, SectionKind, SkillsReport};
use crate::thresholds::{BONUS_SECTIONS, REQUIRED_SECTIONS};
use crate::vocabulary::Vocabulary;

/// Second pipeline stage: everything parsed out of a [`Document`]'s text.
///
/// Checks and scoring take a `&Parsed`, so they cannot run before parsing has
/// happened. Because the type has no `Default`, "not parsed yet" can never be
/// mistaken for "parsed and found nothing".
#[derive(Serialize, Debug, Clone)]
pub struct Parsed {
    pub contact: Contact,
    pub sections: Vec<SectionInfo>,
    pub date_ranges: Vec<String>,
    pub skills: SkillsReport,
    pub job_match: Option<JobMatch>,
}

impl Parsed {
    pub fn from_document(
        document: &Document,
        vocabulary: &Vocabulary,
        job_description: Option<&str>,
    ) -> Self {
        let text = document.full_text();
        let skills = vocabulary.skills.detect(text);
        let job_match = job_description
            .map(|jd| job_match(jd, &skills, text, vocabulary.skills, vocabulary.stopwords));
        Self {
            contact: extract_contact(text, vocabulary.sections),
            sections: vocabulary.sections.detect_sections(text),
            date_ranges: extract_date_ranges(text),
            skills,
            job_match,
        }
    }

    /// True when a header for `kind` was found.
    pub fn has_section(&self, kind: SectionKind) -> bool {
        self.sections.iter().any(|s| s.name == kind && s.found)
    }

    /// Required sections with no recognised header, in canonical order.
    pub fn missing_required_sections(&self) -> Vec<SectionKind> {
        REQUIRED_SECTIONS
            .iter()
            .map(|&(kind, _)| kind)
            .filter(|&kind| !self.has_section(kind))
            .collect()
    }

    /// True when at least one optional bonus section (Summary, Projects) was found.
    pub fn has_bonus_section(&self) -> bool {
        BONUS_SECTIONS.iter().any(|&kind| self.has_section(kind))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::test_support::document_from_text;

    #[test]
    fn missing_sections_are_reported_the_same_way_whether_absent_or_never_listed() {
        let doc = document_from_text("SKILLS\nRust\n");
        let mut parsed = Parsed::from_document(&doc, &Vocabulary::builtin(), None);
        assert_eq!(
            parsed.missing_required_sections(),
            vec![SectionKind::Experience, SectionKind::Education]
        );

        // An empty section list (e.g. built by hand) means every required section is missing.
        parsed.sections.clear();
        assert_eq!(
            parsed.missing_required_sections(),
            vec![
                SectionKind::Experience,
                SectionKind::Education,
                SectionKind::Skills
            ]
        );
    }
}
