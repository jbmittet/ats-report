use crate::job::{default_stopwords, Stopwords};
use crate::sections::{default_sections, SectionVocabulary};
use crate::skills::{default_taxonomy, Taxonomy};

/// The data-driven word lists the analysis relies on.
///
/// The built-in lists come from `data/skills.toml`, `data/sections.toml` and
/// `data/stopwords.toml`. Each one can be replaced independently, for example by
/// the CLI's `--skills-file`, `--sections-file` and `--stopwords-file`.
#[derive(Debug, Clone, Copy)]
pub struct Vocabulary<'a> {
    pub skills: &'a Taxonomy,
    pub sections: &'a SectionVocabulary,
    pub stopwords: &'a Stopwords,
}

impl Vocabulary<'static> {
    /// The built-in lists.
    pub fn builtin() -> Self {
        Self {
            skills: default_taxonomy(),
            sections: default_sections(),
            stopwords: default_stopwords(),
        }
    }
}
