use crate::document::Document;
use crate::models::{DocumentLength, Finding, PageStatus};
use crate::parse::Parsed;
use crate::profiles::Profile;
use crate::regexes::DATE_RANGE_RE;
use crate::skills::Taxonomy;

/// Everything a check may read. Checks never modify it; they report by pushing findings.
struct CheckContext<'a> {
    doc: &'a Document,
    parsed: &'a Parsed,
    taxonomy: &'a Taxonomy,
    profile: Option<&'a Profile>,
}

/// One rule (or a small group of closely related rules).
type Check = fn(&CheckContext, &mut Vec<Finding>);

/// Every check, in report order. To add a rule, write a [`Check`] and list it here;
/// no existing check needs to change.
const CHECKS: &[Check] = &[
    check_extractability,
    check_pages,
    check_layout,
    check_contact,
    check_sections,
    check_dates,
    check_length,
    check_literal_alias_tips,
    check_profile_coverage,
];

/// Produce every finding for a parsed document.
///
/// Every rule that also affects the score reads its condition from the same
/// method that `scoring` uses (`DocumentMetrics::flags_*`, `short_lines`,
/// `Structure::has_usable_text`/`length`, `Parsed::missing_required_sections`).
pub fn run_checks(
    doc: &Document,
    parsed: &Parsed,
    taxonomy: &Taxonomy,
    profile: Option<&Profile>,
) -> Vec<Finding> {
    let ctx = CheckContext {
        doc,
        parsed,
        taxonomy,
        profile,
    };
    let mut out = Vec::new();
    for check in CHECKS {
        check(&ctx, &mut out);
    }
    out
}

/// Encryption, (almost) no extractable text, and embedded images.
fn check_extractability(ctx: &CheckContext, out: &mut Vec<Finding>) {
    let structure = ctx.doc.structure();
    if structure.encrypted {
        out.push(Finding::warning(
            "PDF is encrypted/protected; some ATS parsers fail on protected files.",
        ));
    }
    if !structure.has_usable_text() {
        if structure.image_count > 0 {
            out.push(Finding::error("Almost no text extracted but images are present: likely a scanned/image-only PDF. An ATS will see an empty resume."));
        } else {
            out.push(Finding::error(
                "Almost no text could be extracted. An ATS will likely see an empty resume.",
            ));
        }
    } else if structure.image_count > 0 {
        out.push(Finding::info(format!(
            "{} embedded image(s) found. ATS ignores image content (logos, skill bars, icons, charts).",
            structure.image_count
        )));
    }
}

/// Pages classified as empty or suspicious.
fn check_pages(ctx: &CheckContext, out: &mut Vec<Finding>) {
    for p in ctx.doc.pages() {
        let page = p.page;
        match p.status {
            PageStatus::Empty => out.push(Finding::warning(format!(
                "Page {page} yielded (almost) no text."
            ))),
            PageStatus::Suspicious => {
                let geometric_cause = p
                    .layout
                    .as_ref()
                    .filter(|l| l.is_multi_column() || l.has_reading_order_jumps());
                if let Some(l) = geometric_cause {
                    out.push(Finding::warning(format!(
                        "Page {page} looks suspicious: {}-column layout detected ({} reading-order jump(s)), {} odd glyphs. ATS parsers often scramble multi-column/table layouts.",
                        l.estimated_columns, l.reading_order_jumps, p.weird_glyphs
                    )));
                } else {
                    out.push(Finding::warning(format!(
                        "Page {page} looks suspicious: {:.0}% very short lines, {} odd glyphs. Possible multi-column/table layout read out of order.",
                        p.short_line_ratio * 100.0,
                        p.weird_glyphs
                    )));
                }
            }
            PageStatus::Ok => {}
        }
    }
}

/// Document-wide layout signals: columns, reading order, tiny text, short lines,
/// letter-spaced headers and odd glyphs.
fn check_layout(ctx: &CheckContext, out: &mut Vec<Finding>) {
    let metrics = ctx.doc.metrics();
    if metrics.flags_multi_column() {
        out.push(Finding::warning(format!(
            "Multi-column layout detected on {} page(s) via PDF geometry; ATS parsers may interleave columns out of order.",
            metrics.multi_column_pages
        )));
    }
    if metrics.flags_reading_order_jumps() {
        out.push(Finding::warning(format!(
            "{} upward reading-order jump(s) detected across text blocks; extracted text order may not match visual order.",
            metrics.total_reading_order_jumps
        )));
    }
    if metrics.flags_tiny_text() {
        out.push(Finding::warning(format!(
            "{} tiny text segment(s) (< 5pt) detected; avoid microscopic or hidden text.",
            metrics.total_tiny_text_segments
        )));
    }
    if metrics.short_lines().is_some() {
        out.push(Finding::warning(format!(
            "{:.0}% of lines have 2 words or fewer: suggests multi-column/table layout being read out of order.",
            metrics.short_line_ratio * 100.0
        )));
    }
    if metrics.flags_spaced_headers() {
        out.push(Finding::warning(format!(
            "{} letter-spaced header(s) detected (e.g. 'E X P E R I E N C E'). ATS won't recognize these as section titles.",
            metrics.spaced_header_count
        )));
    }
    if metrics.flags_odd_glyphs() {
        out.push(Finding::warning(format!(
            "{} private-use/unknown glyphs found (icon fonts or failed decoding). They appear as garbage to an ATS.",
            metrics.weird_glyph_count
        )));
    }
}

/// Missing contact fields, and an email placed too deep in the document.
fn check_contact(ctx: &CheckContext, out: &mut Vec<Finding>) {
    let contact = &ctx.parsed.contact;
    if contact.email.is_none() {
        out.push(Finding::error(
            "No email address found. An ATS may be unable to create a candidate profile.",
        ));
    }
    if contact.phone.is_none() {
        out.push(Finding::warning(
            "No phone number found in the header area.",
        ));
    }
    if contact.name_guess.is_none() {
        out.push(Finding::warning(
            "Could not identify a name in the first lines. Put your name alone on the first line.",
        ));
    }
    if let Some(email) = &contact.email {
        let head: String = ctx
            .doc
            .full_text()
            .lines()
            .take(12)
            .collect::<Vec<_>>()
            .join("\n");
        if !head.contains(email.as_str()) {
            out.push(Finding::warning("Email is not in the first lines of the document; some parsers only scan the header area."));
        }
    }
}

/// Required section headers that were not found.
fn check_sections(ctx: &CheckContext, out: &mut Vec<Finding>) {
    for name in ctx.parsed.missing_required_sections() {
        out.push(Finding::warning(format!(
            "No standard '{name}' header found; the ATS may not categorize that content."
        )));
    }
}

fn check_dates(ctx: &CheckContext, out: &mut Vec<Finding>) {
    if ctx.parsed.date_ranges.is_empty() {
        out.push(Finding::warning("No date ranges (e.g. 'Jan 2020 - Present') found; ATS can't compute years of experience."));
    }
}

fn check_length(ctx: &CheckContext, out: &mut Vec<Finding>) {
    let structure = ctx.doc.structure();
    if structure.length() == DocumentLength::TooLong {
        out.push(Finding::warning(format!(
            "{} pages: unusually long for a resume.",
            structure.page_count
        )));
    }
}

/// Role-agnostic literal-matching tip, for any skill configured with `alias_tip = true`
/// where only a single spelling appears in the resume.
fn check_literal_alias_tips(ctx: &CheckContext, out: &mut Vec<Finding>) {
    let aliased: Vec<&str> = ctx
        .parsed
        .skills
        .categories()
        .iter()
        .flat_map(|c| c.skills.iter())
        .filter(|h| ctx.taxonomy.has_alias_tip(&h.name) && h.matched_aliases.len() <= 1)
        .map(|h| h.name.as_str())
        .collect();

    if !aliased.is_empty() {
        out.push(Finding::info(format!(
            "Tip: ATS matching is literal. Consider listing both spellings once (e.g. 'Kubernetes / K8s', 'Next.js / NextJS') for: {}.",
            aliased.join(", ")
        )));
    }
}

/// Optional role-specific coverage advice (opt-in via `--profile <name>`).
fn check_profile_coverage(ctx: &CheckContext, out: &mut Vec<Finding>) {
    let Some(profile) = ctx.profile else {
        return;
    };
    let skills = &ctx.parsed.skills;
    let matched_in_profile: usize = skills
        .categories()
        .iter()
        .flat_map(|c| c.skills.iter())
        .filter(|h| profile.matches_skill(&h.name))
        .count();

    let mut gaps = Vec::new();
    for req in &profile.requirements {
        let satisfied_by_skill = req.any_skill.iter().any(|s| skills.contains(s));
        let satisfied_by_cat = req
            .any_category
            .iter()
            .any(|cat| skills.categories().iter().any(|c| c.category == *cat));
        if !(satisfied_by_skill || satisfied_by_cat) {
            gaps.push(req.label.as_str());
        }
    }

    if !gaps.is_empty() {
        out.push(Finding::info(format!(
            "{} profile detected ({matched_in_profile} matching skills) but no mention of: {}. ATS keyword filters often look for these explicitly.",
            profile.display_name,
            gaps.join(", ")
        )));
    }
}

pub fn extract_date_ranges(text: &str) -> Vec<String> {
    DATE_RANGE_RE
        .find_iter(text)
        .map(|m| m.as_str().trim().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::test_support::*;
    use crate::models::{Contact, PageLayout};
    use crate::scoring::compute_score;
    use crate::sections::default_sections;
    use crate::skills::{default_taxonomy, detect_skills};
    use crate::vocabulary::Vocabulary;

    /// A resume that should trigger no findings at all.
    const CLEAN: &str = "\
John Doe
john@example.com | +1 555 010 9999 | linkedin.com/in/john
SUMMARY
Senior engineer with many years of experience building reliable backend services.
EXPERIENCE
Senior Engineer, Acme Corp, Jan 2020 - Present
Led the migration of twelve services and mentored four engineers across two teams.
Designed a caching layer that cut response times for the most popular endpoints.
EDUCATION
BSc Computer Science, University of Somewhere, Sept 2014 - Jun 2017
SKILLS
Rust, Python, Docker, Redis
Strong written and verbal communication with distributed teams.";

    fn parse(doc: &Document) -> Parsed {
        Parsed::from_document(doc, &Vocabulary::builtin(), None)
    }

    fn check(doc: &Document, parsed: &Parsed) -> Vec<Finding> {
        run_checks(doc, parsed, default_taxonomy(), None)
    }

    fn check_doc(doc: &Document) -> Vec<Finding> {
        check(doc, &parse(doc))
    }

    fn check_text(text: &str) -> Vec<Finding> {
        check_doc(&document_from_text(text))
    }

    fn has(findings: &[Finding], needle: &str) -> bool {
        findings.iter().any(|f| f.message.contains(needle))
    }

    fn severity<'a>(findings: &'a [Finding], needle: &str) -> Option<&'a str> {
        findings
            .iter()
            .find(|f| f.message.contains(needle))
            .map(|f| f.severity.as_str())
    }

    #[test]
    fn clean_resume_produces_no_findings() {
        let findings = check_text(CLEAN);
        assert!(findings.is_empty(), "unexpected findings: {findings:?}");
    }

    #[test]
    fn encrypted_pdf_warns() {
        let findings = check_doc(&encrypted_document(vec![page(CLEAN)]));
        assert_eq!(severity(&findings, "encrypted/protected"), Some("warning"));
    }

    #[test]
    fn image_only_pdf_is_an_error() {
        let doc = document(vec![page_with_images("Jane Doe\njane@example.com", 2)]);
        let findings = check_doc(&doc);
        assert_eq!(severity(&findings, "scanned/image-only"), Some("error"));
    }

    #[test]
    fn almost_no_text_without_images_is_an_error() {
        let findings = check_text("Jane Doe\njane@example.com");
        assert_eq!(
            severity(&findings, "Almost no text could be extracted"),
            Some("error")
        );
    }

    #[test]
    fn embedded_images_are_reported_as_info() {
        let findings = check_doc(&document(vec![page_with_images(CLEAN, 2)]));
        assert_eq!(severity(&findings, "embedded image(s)"), Some("info"));
    }

    #[test]
    fn empty_and_suspicious_pages_warn() {
        let doc = document(vec![
            page(CLEAN),
            page(""),
            page("a b\nc d\ne f\ng h\nthis line has several words"),
        ]);
        let findings = check_doc(&doc);
        assert!(has(&findings, "Page 2 yielded"));
        assert!(has(&findings, "Page 3 looks suspicious"));
    }

    #[test]
    fn short_lines_suggest_a_column_layout() {
        let text: String = (0..10).map(|_| "one two\n").collect();
        assert!(has(&check_text(&text), "2 words or fewer"));
    }

    #[test]
    fn too_few_lines_for_the_short_line_rule_neither_warn_nor_cost_points() {
        // 8 lines, half of them short: below the minimum line count for the ratio to count.
        let text = "\
Built and operated large distributed payment systems for many customers
Alpha beta
Mentored engineers and improved the reliability of the whole platform
Gamma
Designed caching layers that cut latency for the most popular endpoints
Delta
Wrote extensive documentation and runbooks for the operations team
Epsilon";
        let doc = document_from_text(text);
        let parsed = parse(&doc);
        assert!(!has(&check(&doc, &parsed), "2 words or fewer"));
        let score = compute_score(&doc, &parsed);
        assert_eq!(
            score.breakdown()[1].earned,
            20,
            "{:?}",
            score.breakdown()[1]
        );
    }

    #[test]
    fn geometric_multi_column_and_tiny_text_warn() {
        let layout = PageLayout {
            estimated_columns: 2,
            reading_order_jumps: 3,
            tiny_text_segments: 2,
        };
        let findings = check_doc(&document(vec![page_with_layout(CLEAN, layout)]));
        assert!(has(&findings, "Multi-column layout detected"));
        assert!(has(&findings, "reading-order jump(s)"));
        assert!(has(&findings, "tiny text segment(s)"));
    }

    #[test]
    fn letter_spaced_headers_warn() {
        let findings = check_text("E X P E R I E N C E\nsome text\n");
        assert!(has(&findings, "letter-spaced header(s)"));
    }

    #[test]
    fn many_private_use_glyphs_warn() {
        let text = format!("{CLEAN}\n\u{E000}\u{E001}\u{E002}\u{E003}\u{E004}\u{E005} text");
        assert!(has(&check_text(&text), "private-use/unknown glyphs"));
    }

    #[test]
    fn missing_contact_fields_are_flagged() {
        let doc = document_from_text(CLEAN);
        let mut parsed = parse(&doc);
        parsed.contact = Contact::default();
        let findings = check(&doc, &parsed);
        assert_eq!(severity(&findings, "No email address"), Some("error"));
        assert_eq!(severity(&findings, "No phone number"), Some("warning"));
        assert_eq!(
            severity(&findings, "Could not identify a name"),
            Some("warning")
        );
    }

    #[test]
    fn email_deep_in_the_document_warns() {
        let mut text = String::new();
        for _ in 0..12 {
            text.push_str("some filler text here\n");
        }
        text.push_str("john@example.com\n");
        assert!(has(&check_text(&text), "Email is not in the first lines"));
    }

    #[test]
    fn missing_key_sections_warn() {
        let doc = document_from_text(CLEAN);
        let mut parsed = parse(&doc);
        parsed.sections = default_sections().detect_sections("SKILLS\nRust\n");
        let findings = check(&doc, &parsed);
        assert!(has(&findings, "No standard 'Experience' header"));
        assert!(has(&findings, "No standard 'Education' header"));
        assert!(!has(&findings, "No standard 'Skills' header"));
    }

    #[test]
    fn an_empty_section_list_warns_and_costs_points_consistently() {
        let doc = document_from_text(CLEAN);
        let mut parsed = parse(&doc);
        parsed.sections.clear();
        let findings = check(&doc, &parsed);
        for name in ["Experience", "Education", "Skills"] {
            assert!(has(&findings, &format!("No standard '{name}' header")));
        }
        let score = compute_score(&doc, &parsed);
        assert_eq!(score.breakdown()[3].earned, 0);
    }

    #[test]
    fn no_dates_and_long_documents_warn() {
        let doc = document(vec![page(CLEAN), page(CLEAN), page(CLEAN), page(CLEAN)]);
        let mut parsed = parse(&doc);
        parsed.date_ranges.clear();
        let findings = check(&doc, &parsed);
        assert!(has(&findings, "No date ranges"));
        assert!(has(&findings, "unusually long"));
    }

    #[test]
    fn checks_are_idempotent() {
        let doc = document_from_text("Jane Doe\njane@example.com");
        let parsed = parse(&doc);
        assert_eq!(check(&doc, &parsed).len(), check(&doc, &parsed).len());
    }

    fn with_skills(skills_text: &str) -> (Document, Parsed) {
        let doc = document_from_text(CLEAN);
        let mut parsed = parse(&doc);
        parsed.skills = detect_skills(skills_text);
        (doc, parsed)
    }

    #[test]
    fn default_checks_are_role_agnostic() {
        let (doc, parsed) = with_skills("Skills: React, JavaScript, CSS");
        assert!(!has(&check(&doc, &parsed), "Frontend profile detected"));
    }

    #[test]
    fn frontend_profiles_get_gap_advice() {
        let (doc, parsed) = with_skills("Skills: React, JavaScript, CSS");
        let profile = Profile::named("frontend").expect("frontend profile");
        let findings = run_checks(&doc, &parsed, default_taxonomy(), Some(&profile));
        assert!(has(&findings, "Frontend profile detected"));
        assert!(has(&findings, "HTML"));
        assert!(has(&findings, "frontend testing tools"));
    }

    #[test]
    fn aliased_frontend_spellings_get_a_literal_matching_tip() {
        let (doc, parsed) = with_skills("Skills: Next.js, React, Jest");
        assert!(has(
            &check(&doc, &parsed),
            "Consider listing both spellings"
        ));
    }

    #[test]
    fn listing_both_spellings_suppresses_literal_matching_tip() {
        let (doc, parsed) = with_skills("Skills: Next.js / NextJS, Jest");
        assert!(!has(
            &check(&doc, &parsed),
            "Consider listing both spellings"
        ));
    }

    #[test]
    fn extract_date_ranges_handles_common_formats() {
        let dates =
            extract_date_ranges("Jan 2020 - Present\nMar 2018 – Dec 2019\nSept 2014 to Jun 2017\n");
        assert_eq!(
            dates,
            vec![
                "Jan 2020 - Present",
                "Mar 2018 – Dec 2019",
                "Sept 2014 to Jun 2017"
            ]
        );
        assert!(extract_date_ranges("no dates here").is_empty());
    }
}
