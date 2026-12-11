use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::models::{SkillCategory, SkillHit, SkillsReport};
use crate::regexes::{GITHUB_RE, LINKEDIN_RE, URL_RE};

const DEFAULT_SKILLS_TOML: &str = include_str!("../data/skills.toml");

#[derive(Debug, Deserialize)]
struct TaxonomyFile {
    categories: Vec<CategoryDef>,
}

#[derive(Debug, Deserialize)]
struct CategoryDef {
    name: String,
    skills: Vec<SkillEntryDef>,
}

#[derive(Debug, Deserialize)]
struct SkillEntryDef {
    name: String,
    aliases: Vec<String>,
    #[serde(default)]
    ambiguous: Vec<String>,
    #[serde(default)]
    alias_tip: bool,
}

#[derive(Debug, Clone)]
struct PatternMeta {
    category_idx: usize,
    skill_idx: usize,
    alias: String,
    is_ambiguous: bool,
    contains_dot: bool,
}

#[derive(Debug, Clone)]
struct CompiledCategory {
    name: String,
    skills: Vec<CompiledSkill>,
}

#[derive(Debug, Clone)]
struct CompiledSkill {
    name: String,
    aliases: Vec<String>,
    alias_tip: bool,
}

/// Compiled, single-pass skill taxonomy backed by an `AhoCorasick` automaton.
pub struct Taxonomy {
    categories: Vec<CompiledCategory>,
    patterns: Vec<PatternMeta>,
    automaton: AhoCorasick,
    alias_tip_names: HashSet<String>,
    skill_tokens_by_name: HashMap<String, Vec<String>>,
}

static DEFAULT_TAXONOMY: LazyLock<Taxonomy> = LazyLock::new(|| {
    Taxonomy::from_toml(DEFAULT_SKILLS_TOML).expect("built-in data/skills.toml must be valid TOML")
});

pub fn default_taxonomy() -> &'static Taxonomy {
    &DEFAULT_TAXONOMY
}

impl Taxonomy {
    pub fn from_toml(toml_str: &str) -> Result<Self, String> {
        let parsed: TaxonomyFile =
            toml::from_str(toml_str).map_err(|e| format!("invalid skills TOML: {e}"))?;

        let mut categories = Vec::with_capacity(parsed.categories.len());
        let mut patterns = Vec::new();
        let mut raw_patterns = Vec::new();
        let mut alias_tip_names = HashSet::new();
        let mut skill_tokens_by_name: HashMap<String, Vec<String>> = HashMap::new();

        for (cat_idx, cat) in parsed.categories.into_iter().enumerate() {
            let mut compiled_skills = Vec::with_capacity(cat.skills.len());
            for (skill_idx, skill) in cat.skills.into_iter().enumerate() {
                let ambig_set: HashSet<String> = skill
                    .ambiguous
                    .into_iter()
                    .map(|a| a.to_lowercase())
                    .collect();

                if skill.alias_tip {
                    alias_tip_names.insert(skill.name.clone());
                }

                let mut tokens = Vec::new();
                for tok in skill
                    .name
                    .to_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| !w.is_empty())
                {
                    tokens.push(tok.to_string());
                }

                let mut lower_aliases = Vec::with_capacity(skill.aliases.len());
                for alias in skill.aliases {
                    let alias_lower = alias.to_lowercase();
                    if alias_lower.is_empty() {
                        continue;
                    }
                    for tok in alias_lower
                        .split(|c: char| !c.is_alphanumeric())
                        .filter(|w| !w.is_empty())
                    {
                        tokens.push(tok.to_string());
                    }
                    let is_ambiguous = ambig_set.contains(&alias_lower);
                    let contains_dot = alias_lower.contains('.');
                    raw_patterns.push(alias_lower.clone());
                    patterns.push(PatternMeta {
                        category_idx: cat_idx,
                        skill_idx,
                        alias: alias_lower.clone(),
                        is_ambiguous,
                        contains_dot,
                    });
                    lower_aliases.push(alias_lower);
                }

                skill_tokens_by_name.insert(skill.name.clone(), tokens);
                compiled_skills.push(CompiledSkill {
                    name: skill.name,
                    aliases: lower_aliases,
                    alias_tip: skill.alias_tip,
                });
            }
            categories.push(CompiledCategory {
                name: cat.name,
                skills: compiled_skills,
            });
        }

        let automaton = AhoCorasickBuilder::new()
            .ascii_case_insensitive(true)
            .match_kind(MatchKind::LeftmostLongest)
            .build(&raw_patterns)
            .map_err(|e| format!("compile skill automaton: {e}"))?;

        Ok(Self {
            categories,
            patterns,
            automaton,
            alias_tip_names,
            skill_tokens_by_name,
        })
    }

    pub fn has_alias_tip(&self, canonical_name: &str) -> bool {
        self.alias_tip_names.contains(canonical_name)
    }

    /// Returns all lowercase alphanumeric tokens associated with the given canonical skill names.
    pub fn tokens_for_skills(&self, skill_names: &[String]) -> HashSet<String> {
        let mut out = HashSet::new();
        for name in skill_names {
            if let Some(tokens) = self.skill_tokens_by_name.get(name) {
                for tok in tokens {
                    out.insert(tok.clone());
                }
            }
        }
        out
    }

    /// Detect skills in `text` in a single linear pass per line using `AhoCorasick`.
    pub fn detect(&self, text: &str) -> SkillsReport {
        // Mask contact/profile URLs so e.g. `github.com/username` doesn't falsely award "Git".
        let sanitized = mask_urls(text);

        #[derive(Clone, Default)]
        struct SkillAcc {
            mentions: usize,
            first_alias: Option<String>,
            matched_aliases: Vec<String>,
        }

        let mut counts: Vec<Vec<SkillAcc>> = self
            .categories
            .iter()
            .map(|c| vec![SkillAcc::default(); c.skills.len()])
            .collect();

        for line in sanitized.lines() {
            let line_listlike = is_listlike(line);
            for mat in self.automaton.find_iter(line) {
                let meta = &self.patterns[mat.pattern().as_usize()];
                if meta.is_ambiguous && !line_listlike {
                    continue;
                }
                if !valid_token_boundaries(line, mat.start(), mat.end(), meta.contains_dot) {
                    continue;
                }

                let slot = &mut counts[meta.category_idx][meta.skill_idx];
                slot.mentions += 1;
                if slot.first_alias.is_none() {
                    slot.first_alias = Some(meta.alias.clone());
                }
                if !slot.matched_aliases.contains(&meta.alias) {
                    slot.matched_aliases.push(meta.alias.clone());
                }
            }
        }

        let mut report = SkillsReport::default();
        for (cat_idx, cat) in self.categories.iter().enumerate() {
            let mut hits = Vec::new();
            for (skill_idx, skill) in cat.skills.iter().enumerate() {
                let acc = &counts[cat_idx][skill_idx];
                if acc.mentions > 0 {
                    hits.push(SkillHit {
                        name: skill.name.clone(),
                        matched_as: acc.first_alias.clone().unwrap_or_default(),
                        matched_aliases: acc.matched_aliases.clone(),
                        mentions: acc.mentions,
                    });
                }
            }
            if !hits.is_empty() {
                report.total += hits.len();
                report.all.extend(hits.iter().map(|h| h.name.clone()));
                report.categories.push(SkillCategory {
                    category: cat.name.clone(),
                    skills: hits,
                });
            }
        }

        // Keep compiled_skill fields used cleanly.
        let _ = self
            .categories
            .first()
            .and_then(|c| c.skills.first())
            .map(|s| (&s.aliases, s.alias_tip));

        report
    }
}

fn mask_urls(text: &str) -> String {
    let s = URL_RE.replace_all(text, " ");
    let s = GITHUB_RE.replace_all(&s, " ");
    LINKEDIN_RE.replace_all(&s, " ").into_owned()
}

fn is_tok(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '#')
}

fn valid_token_boundaries(haystack: &str, start: usize, end: usize, term_has_dot: bool) -> bool {
    let before = haystack[..start].chars().next_back();
    let after = haystack[end..].chars().next();

    if before.is_some_and(is_tok) || after.is_some_and(is_tok) {
        return false;
    }

    // Prevent dotted suffixes like `next.js` or `node.js` from matching dotless aliases like `js`.
    if !term_has_dot && before == Some('.') {
        let before_dot = haystack[..start.saturating_sub(1)].chars().next_back();
        if before_dot.is_some_and(|c| c.is_ascii_alphanumeric()) {
            return false;
        }
    }

    true
}

/// Count whole-term occurrences of `term` in `haystack` (both lowercase).
/// A boundary is any char that can't be part of a skill token.
pub fn count_term(haystack: &str, term: &str) -> usize {
    if term.is_empty() {
        return 0;
    }
    let term_has_dot = term.contains('.');
    let mut count = 0;
    let mut start = 0;

    while let Some(pos) = haystack[start..].find(term) {
        let s = start + pos;
        let e = s + term.len();

        if valid_token_boundaries(haystack, s, e, term_has_dot) {
            count += 1;
        }
        start = e;
    }
    count
}

fn is_listlike(line: &str) -> bool {
    line.matches(',').count() >= 2
        || line.contains('|')
        || line.contains('•')
        || line.contains('·')
        || line.contains('/')
        || line.contains(';')
}

pub fn detect_skills(text: &str) -> SkillsReport {
    default_taxonomy().detect(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(report: &SkillsReport, name: &str) -> bool {
        report.all.iter().any(|s| s == name)
    }

    fn hit<'a>(report: &'a SkillsReport, name: &str) -> &'a SkillHit {
        report
            .categories
            .iter()
            .flat_map(|c| c.skills.iter())
            .find(|h| h.name == name)
            .unwrap_or_else(|| panic!("skill {name} missing"))
    }

    #[test]
    fn count_term_respects_token_boundaries() {
        assert_eq!(count_term("rust and rust-lang", "rust"), 2);
        assert_eq!(count_term("trust the rust", "rust"), 1);
        assert_eq!(count_term("rust.", "rust"), 1);
        assert_eq!(count_term("aRust", "rust"), 0);
        assert_eq!(count_term("rusty", "rust"), 0);
        assert_eq!(count_term("x rust y rust", "rust"), 2);
    }

    #[test]
    fn count_term_handles_symbols_and_empty_input() {
        assert_eq!(count_term("c++ and c#", "c++"), 1);
        assert_eq!(count_term("c++", "c"), 0); // '+' keeps the 'c' token going
        assert_eq!(count_term("", "rust"), 0);
        assert_eq!(count_term("rust", ""), 0);
    }

    #[test]
    fn detects_skills_and_their_categories() {
        let r = detect_skills("Skills: React, TypeScript, CSS, HTML, JavaScript");
        assert_eq!(r.total, 5);
        assert!(has(&r, "React"));
        assert!(has(&r, "TypeScript"));
        assert!(has(&r, "CSS"));
        assert!(has(&r, "HTML"));
        assert!(has(&r, "JavaScript"));

        let cats: Vec<&str> = r.categories.iter().map(|c| c.category.as_str()).collect();
        assert_eq!(cats, vec!["Web & UI", "Programming Languages"]);
    }

    #[test]
    fn records_the_alias_that_matched_and_the_mention_count() {
        let r = detect_skills("We use ReactJS and reactjs again");
        let h = hit(&r, "React");
        assert_eq!(h.matched_as, "reactjs");
        assert_eq!(h.mentions, 2);
    }

    #[test]
    fn ambiguous_words_only_count_on_list_like_lines() {
        // "git" and "express" are common English words: prose must not trigger them.
        let prose = detect_skills("I use git every day and I express my ideas in code");
        assert!(!has(&prose, "Git"));
        assert!(!has(&prose, "Express"));

        let list = detect_skills("Tools: Git, Docker, Express, Rust, Python");
        assert!(has(&list, "Git"));
        assert!(has(&list, "Express"));
        assert!(has(&list, "Rust"));
        assert!(has(&list, "Python"));
    }

    #[test]
    fn matches_language_names_case_insensitively() {
        let r = detect_skills("RUST and Postgresql and KUBERNETES");
        assert!(has(&r, "Rust"));
        assert!(has(&r, "PostgreSQL"));
        assert!(has(&r, "Kubernetes"));
    }

    #[test]
    fn detects_go_on_list_lines_but_not_in_prose() {
        let prose = detect_skills("I want to go further in my career");
        assert!(!has(&prose, "Go"));

        let list = detect_skills("Skills: Python, Go, Rust, Docker");
        assert!(has(&list, "Go"));
    }

    #[test]
    fn dotted_framework_names_do_not_falsely_match_javascript() {
        let r = detect_skills("Skills: Next.js, Node.js, Vue.js");
        assert!(has(&r, "Next.js"));
        assert!(has(&r, "Node.js"));
        assert!(has(&r, "Vue"));
        assert!(
            !has(&r, "JavaScript"),
            "Next.js/Node.js must not match 'js'"
        );
    }

    #[test]
    fn compound_skills_do_not_double_count_prefix_skills() {
        let r = detect_skills("Built mobile apps with React Native and React Testing Library.");
        assert!(has(&r, "React Native"));
        assert!(has(&r, "React Testing Library"));
        assert!(!has(&r, "React"));
    }

    #[test]
    fn profile_urls_do_not_falsely_award_git() {
        let r = detect_skills("Jane Doe\nhttps://github.com/janedoe | linkedin.com/in/janedoe\n");
        assert!(!has(&r, "Git"));
    }

    #[test]
    fn custom_toml_taxonomy_works_for_non_software_roles() {
        let custom = r#"
            [[categories]]
            name = "Clinical"
            [[categories.skills]]
            name = "Patient Triage"
            aliases = ["triage", "patient triage"]
            [[categories.skills]]
            name = "EHR Systems"
            aliases = ["epic", "cerner", "ehr"]
        "#;
        let tax = Taxonomy::from_toml(custom).expect("valid custom taxonomy");
        let r = tax.detect("Managed emergency patient triage using Epic EHR.");
        assert_eq!(r.total, 2);
        assert!(has(&r, "Patient Triage"));
        assert!(has(&r, "EHR Systems"));
    }

    #[test]
    fn unknown_text_yields_an_empty_report() {
        let r = detect_skills("I enjoy hiking and cooking on weekends.");
        assert_eq!(r.total, 0);
        assert!(r.categories.is_empty());
    }
}
