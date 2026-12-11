use crate::models::{JobMatch, SkillsReport};
use crate::skills::{count_term, default_taxonomy, Taxonomy};
use std::collections::{BTreeMap, HashSet};

const STOPWORDS: &[&str] = &[
    "the",
    "and",
    "for",
    "with",
    "you",
    "your",
    "our",
    "are",
    "will",
    "have",
    "has",
    "that",
    "this",
    "from",
    "they",
    "their",
    "about",
    "who",
    "can",
    "all",
    "any",
    "not",
    "but",
    "was",
    "were",
    "been",
    "being",
    "into",
    "out",
    "over",
    "such",
    "than",
    "then",
    "them",
    "these",
    "those",
    "what",
    "when",
    "where",
    "which",
    "while",
    "also",
    "etc",
    "per",
    "use",
    "using",
    "work",
    "working",
    "team",
    "teams",
    "role",
    "job",
    "years",
    "year",
    "experience",
    "strong",
    "ability",
    "skills",
    "skill",
    "knowledge",
    "including",
    "responsibilities",
    "requirements",
    "preferred",
    "required",
    "plus",
    "new",
    "more",
    "must",
    "should",
    "would",
    "able",
    "well",
    "build",
    "building",
    "help",
    "join",
    "company",
    "looking",
    "candidate",
    "position",
];

pub fn job_match(jd_text: &str, resume_skills: &SkillsReport, resume_text: &str) -> JobMatch {
    job_match_with_taxonomy(jd_text, resume_skills, resume_text, default_taxonomy())
}

pub fn job_match_with_taxonomy(
    jd_text: &str,
    resume_skills: &SkillsReport,
    resume_text: &str,
    taxonomy: &Taxonomy,
) -> JobMatch {
    let jd_skills = taxonomy.detect(jd_text);
    let required: Vec<String> = jd_skills.all.clone();

    let (matched, missing): (Vec<String>, Vec<String>) = required
        .iter()
        .cloned()
        .partition(|s| resume_skills.all.contains(s));

    let match_percent = if required.is_empty() {
        0
    } else {
        ((matched.len() as f32 / required.len() as f32) * 100.0).round() as u32
    };

    // Collect tokens belonging to skills already tracked in `required_skills`
    // so they are not duplicated in `other_missing_keywords`.
    let skill_tokens: HashSet<String> = taxonomy.tokens_for_skills(&required);

    // Other frequent JD words (non-skill, non-stopword) missing from the resume.
    let resume_lower = resume_text.to_lowercase();
    let mut freq: BTreeMap<String, usize> = BTreeMap::new();
    for w in jd_text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 4 && !STOPWORDS.contains(w) && !skill_tokens.contains(*w))
    {
        *freq.entry(w.to_string()).or_insert(0) += 1;
    }
    let mut candidates: Vec<(String, usize)> = freq
        .into_iter()
        .filter(|(w, n)| *n >= 2 && !contains_word_or_plural(&resume_lower, w))
        .collect();
    candidates.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let other_missing: Vec<String> = candidates.into_iter().take(15).map(|(w, _)| w).collect();

    JobMatch {
        required_skills: required,
        matched,
        missing,
        match_percent,
        other_missing_keywords: other_missing,
    }
}

fn contains_word_or_plural(haystack_lower: &str, word: &str) -> bool {
    if count_term(haystack_lower, word) > 0 {
        return true;
    }
    if let Some(singular) = word.strip_suffix('s') {
        if singular.len() >= 4 && count_term(haystack_lower, singular) > 0 {
            return true;
        }
    } else {
        let plural = format!("{word}s");
        if count_term(haystack_lower, &plural) > 0 {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skills::detect_skills;

    const RESUME: &str =
        "Skills: Rust, Docker, PostgreSQL, React\nI know Rust, Docker, PostgreSQL and React";

    #[test]
    fn computes_skill_match_percentage() {
        let resume = detect_skills(RESUME);
        let jd = "We need Rust, Kubernetes, Docker, PostgreSQL and GraphQL.";
        let m = job_match(jd, &resume, RESUME);

        // Order follows the skill taxonomy, not the order in the job description.
        assert_eq!(
            m.required_skills,
            vec!["GraphQL", "Rust", "PostgreSQL", "Docker", "Kubernetes"]
        );
        assert_eq!(m.matched, vec!["Rust", "PostgreSQL", "Docker"]);
        assert_eq!(m.missing, vec!["GraphQL", "Kubernetes"]);
        assert_eq!(m.match_percent, 60);
    }

    #[test]
    fn empty_jd_has_zero_match_and_no_keywords() {
        let resume = detect_skills(RESUME);
        let m = job_match("We are looking for a great person.", &resume, RESUME);
        assert!(m.required_skills.is_empty());
        assert_eq!(m.match_percent, 0);
        assert!(m.other_missing_keywords.is_empty());
    }

    #[test]
    fn reports_frequent_jd_words_missing_from_the_resume() {
        let resume = detect_skills("Rust only");
        let jd = "Rust, Kubernetes, GraphQL. Payments and telemetry again. Payments, telemetry, payments.";
        let m = job_match(jd, &resume, "I write Rust");
        assert_eq!(m.missing, vec!["GraphQL", "Kubernetes"]);
        assert_eq!(m.other_missing_keywords, vec!["payments", "telemetry"]);
    }

    #[test]
    fn matches_simple_singular_plural_variants_in_other_keywords() {
        let resume = detect_skills("Rust");
        let jd = "Own payment pipelines and payment reliability.";
        let m = job_match(
            jd,
            &resume,
            "Built high-throughput payments infrastructure in Rust.",
        );
        assert!(
            !m.other_missing_keywords.contains(&"payment".to_string()),
            "plural 'payments' in resume should satisfy singular 'payment': {:?}",
            m.other_missing_keywords
        );
    }

    #[test]
    fn caps_other_missing_keywords_at_fifteen() {
        let words = [
            "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india",
            "juliet", "kilo", "lima", "mike", "november", "oscar", "papa", "quebec", "romeo",
            "sierra", "tango",
        ];
        let jd = words
            .iter()
            .chain(words.iter())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let resume = detect_skills("");
        let m = job_match(&jd, &resume, "");
        assert_eq!(m.other_missing_keywords.len(), 15);
    }
}
