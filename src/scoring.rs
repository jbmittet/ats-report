use crate::document::Document;
use crate::metrics::ShortLines;
use crate::models::{DocumentLength, Score, ScoreItem};
use crate::parse::Parsed;
use crate::thresholds::{MAX_IMAGES_WITHOUT_PENALTY, REQUIRED_SECTIONS, THIN_TEXT_WORDS};

/// One score category: reads the document and parsed data, returns its points.
type Category = fn(&Document, &Parsed) -> ScoreItem;

/// Every score category, in report order. To add a category, write a [`Category`]
/// and list it here; no existing category needs to change.
const CATEGORIES: &[Category] = &[
    score_extractability,
    score_layout,
    score_contact,
    score_sections,
    score_dates,
    score_content_and_length,
];

/// Compute the 0-100 ATS score of a parsed document.
///
/// Conditions shared with `checks` come from the same methods
/// (`DocumentMetrics::flags_*`, `short_lines`, `Structure::has_usable_text`/`length`,
/// `Parsed::missing_required_sections`), so findings and points always agree.
pub fn compute_score(doc: &Document, parsed: &Parsed) -> Score {
    Score::from_breakdown(
        CATEGORIES
            .iter()
            .map(|category| category(doc, parsed))
            .collect(),
    )
}

/// Text extractability (30 points).
fn score_extractability(doc: &Document, _parsed: &Parsed) -> ScoreItem {
    let structure = doc.structure();
    let metrics = doc.metrics();
    let words = structure.total_words;
    let (base_pts, mut reason) = if !structure.has_usable_text() {
        (
            0,
            "No usable text extracted (scanned/image PDF?)".to_string(),
        )
    } else if words < THIN_TEXT_WORDS {
        (12, format!("Only {words} words extracted (very thin)"))
    } else if metrics.empty_pages > 0 {
        (
            22,
            format!(
                "{words} words, but {} page(s) yielded no text",
                metrics.empty_pages
            ),
        )
    } else {
        (30, "Text extracted cleanly".to_string())
    };
    let mut pts: u32 = base_pts;
    if structure.encrypted {
        pts = pts.saturating_sub(5);
        if base_pts > 0 {
            reason.push_str("; PDF is encrypted (-5)");
        }
    }
    ScoreItem::new("Text extractability", pts, 30, reason)
}

/// Layout and reading order (20 points).
fn score_layout(doc: &Document, _parsed: &Parsed) -> ScoreItem {
    let structure = doc.structure();
    let metrics = doc.metrics();
    if !structure.has_usable_text() || metrics.non_empty_lines == 0 {
        ScoreItem::new(
            "Layout & reading order",
            0,
            20,
            "No readable text to evaluate layout",
        )
    } else {
        let mut pts: i32 = 20;
        let mut notes = vec![];

        if metrics.flags_multi_column() {
            pts -= 8;
            notes.push(format!(
                "multi-column layout on {} page(s)",
                metrics.multi_column_pages
            ));
        }
        if metrics.flags_reading_order_jumps() {
            pts -= 4;
            notes.push(format!(
                "{} reading-order jump(s)",
                metrics.total_reading_order_jumps
            ));
        }
        if metrics.flags_tiny_text() {
            pts -= 2;
            notes.push(format!(
                "{} tiny text segment(s)",
                metrics.total_tiny_text_segments
            ));
        }
        match metrics.short_lines() {
            Some(ShortLines::High) => {
                pts -= 10;
                notes.push(format!(
                    "{:.0}% very short lines (columns/tables?)",
                    metrics.short_line_ratio * 100.0
                ));
            }
            Some(ShortLines::Elevated) => {
                pts -= 6;
                notes.push(format!(
                    "{:.0}% short lines",
                    metrics.short_line_ratio * 100.0
                ));
            }
            None => {}
        }

        if metrics.flags_odd_glyphs() {
            pts -= 5;
            notes.push(format!("{} odd glyphs", metrics.weird_glyph_count));
        }
        if metrics.flags_spaced_headers() {
            pts -= 3;
            notes.push("letter-spaced headers".into());
        }
        if metrics.suspicious_pages > 0 {
            pts -= 2 * metrics.suspicious_pages as i32;
            notes.push(format!("{} suspicious page(s)", metrics.suspicious_pages));
        }
        if structure.image_count > MAX_IMAGES_WITHOUT_PENALTY {
            pts -= 2;
            notes.push(format!("{} images", structure.image_count));
        }

        let reason = if notes.is_empty() {
            "Linear, clean reading order".into()
        } else {
            notes.join("; ")
        };
        ScoreItem::new("Layout & reading order", pts.max(0) as u32, 20, reason)
    }
}

/// Contact info (15 points).
fn score_contact(_doc: &Document, parsed: &Parsed) -> ScoreItem {
    let contact = &parsed.contact;
    let mut pts = 0;
    let mut notes = vec![];
    if contact.email.is_some() {
        pts += 6
    } else {
        notes.push("no email")
    }
    if contact.phone.is_some() {
        pts += 4
    } else {
        notes.push("no phone")
    }
    if contact.name_guess.is_some() {
        pts += 3
    } else {
        notes.push("name not identified")
    }
    if contact.linkedin.is_some() || contact.github.is_some() {
        pts += 2
    } else {
        notes.push("no LinkedIn/GitHub")
    }
    let reason = if notes.is_empty() {
        "All contact fields found".to_string()
    } else {
        format!("Missing: {}", notes.join(", "))
    };
    ScoreItem::new("Contact info", pts, 15, reason)
}

/// Section structure (15 points).
fn score_sections(_doc: &Document, parsed: &Parsed) -> ScoreItem {
    let missing = parsed.missing_required_sections();
    let mut pts: u32 = REQUIRED_SECTIONS
        .iter()
        .filter(|(name, _)| !missing.contains(name))
        .map(|(_, points)| points)
        .sum();
    let has_extra = parsed.has_bonus_section();
    if has_extra {
        pts += 1
    }
    let reason = if missing.is_empty() && has_extra {
        "Key sections recognized".to_string()
    } else if missing.is_empty() {
        "Key sections recognized (no Summary/Projects)".to_string()
    } else {
        let names: Vec<&str> = missing.iter().map(|kind| kind.as_str()).collect();
        format!("Missing headers: {}", names.join(", "))
    };
    ScoreItem::new("Section structure", pts, 15, reason)
}

/// Dates (10 points).
fn score_dates(_doc: &Document, parsed: &Parsed) -> ScoreItem {
    let n = parsed.date_ranges.len();
    let (pts, reason) = match n {
        0 => (0, "No date ranges found".to_string()),
        1 => (4, "Only 1 date range found".to_string()),
        2 => (7, "2 date ranges found".to_string()),
        _ => (10, format!("{n} date ranges found")),
    };
    ScoreItem::new("Dates", pts, 10, reason)
}

/// Content and length (10 points).
fn score_content_and_length(doc: &Document, parsed: &Parsed) -> ScoreItem {
    let structure = doc.structure();
    let mut pts: u32 = 0;
    let mut notes = vec![];
    let n = parsed.skills.total();
    let cats = parsed.skills.categories().len();

    match n {
        0 => notes.push("no known skill keywords".to_string()),
        1..=4 => {
            pts += 3;
            notes.push(format!("{n} skills (few)"))
        }
        5..=9 => {
            pts += 4;
            notes.push(format!("{n} skills"))
        }
        10..=19 => {
            pts += 5;
            notes.push(format!("{n} skills across {cats} categories"))
        }
        _ => {
            pts += 6;
            notes.push(format!("{n} skills across {cats} categories"))
        }
    }
    match structure.length() {
        DocumentLength::NoPages => notes.push("no pages".into()),
        DocumentLength::Good => {
            pts += 4;
            notes.push("good length".into())
        }
        DocumentLength::Long => {
            pts += 2;
            notes.push(format!("{} pages (long)", structure.page_count))
        }
        DocumentLength::TooLong => notes.push("too long".into()),
    }
    ScoreItem::new("Content & length", pts, 10, notes.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::test_support::*;
    use crate::models::{Grade, PageLayout};
    use crate::vocabulary::Vocabulary;

    const PERFECT_RESUME: &str = "\
    John Doe
    john.doe@example.com | +1 555 010-9999 | linkedin.com/in/johndoe

    SUMMARY
    Senior software engineer with ten years of experience building web applications and distributed systems for large teams across many industries and regions.

    EXPERIENCE
    Senior Software Engineer, Acme Corp, Jan 2020 - Present
    Led migration of twelve services to Kubernetes, reducing deployment time by sixty percent and improving reliability across the platform.
    Mentored four engineers and introduced code review standards that raised overall code quality and reduced production incidents.
    Software Engineer, Beta Inc, Mar 2018 - Dec 2019
    Built REST APIs in Python and Go serving two million requests per day for customers around the world.
    Designed and implemented a caching layer with Redis that cut response times significantly for the most popular endpoints.

    EDUCATION
    BSc Computer Science, University of Somewhere, Sept 2014 - Jun 2017

    SKILLS
    HTML, CSS, JavaScript, TypeScript, React, Next.js, Vue, Node.js, Express, Python, Django, Go, Rust, PostgreSQL, MySQL, MongoDB, Redis, Docker, Kubernetes, AWS, Terraform, Git, CI/CD, Jest, Playwright, Agile, Leadership, Communication
    ";

    /// Runs the real pipeline stages on a document and scores it.
    fn score_doc(doc: &Document) -> Score {
        let parsed = Parsed::from_document(doc, &Vocabulary::builtin(), None);
        compute_score(doc, &parsed)
    }

    fn score_text(text: &str) -> Score {
        score_doc(&document_from_text(text))
    }

    #[test]
    fn a_clean_resume_scores_one_hundred() {
        let score = score_text(PERFECT_RESUME);
        assert_eq!(score.total(), 100, "breakdown: {:?}", score.breakdown());
        assert_eq!(score.grade(), "A: ATS-friendly");
        assert_eq!(score.breakdown().len(), 6);
        assert_eq!(
            score
                .breakdown()
                .iter()
                .map(|i| i.category.as_str())
                .collect::<Vec<_>>(),
            vec![
                "Text extractability",
                "Layout & reading order",
                "Contact info",
                "Section structure",
                "Dates",
                "Content & length",
            ]
        );
        let sum: u32 = score.breakdown().iter().map(|i| i.earned).sum();
        assert_eq!(sum, score.total());
        for item in score.breakdown() {
            assert!(item.earned <= item.max, "{item:?}");
        }
    }

    #[test]
    fn thin_text_earns_partial_extractability_points() {
        let score = score_text(&"word ".repeat(100));
        assert_eq!(score.breakdown()[0].earned, 12);
        assert!(score.breakdown()[0].reason.contains("Only 100 words"));
    }

    #[test]
    fn no_text_at_all_earns_zero_extractability() {
        let score = score_text("short text only");
        assert_eq!(score.breakdown()[0].earned, 0);
        assert!(score.breakdown()[0].reason.contains("No usable text"));
    }

    #[test]
    fn empty_document_stays_at_the_floor() {
        let score = score_doc(&document(vec![]));
        assert_eq!(score.total(), 0);
        assert_eq!(score.grade(), "F: ATS will likely fail to parse this");
        assert!(score.breakdown()[5].reason.contains("no pages"));
    }

    #[test]
    fn encryption_costs_five_extractability_points() {
        let score = score_doc(&encrypted_document(vec![page(PERFECT_RESUME)]));
        assert_eq!(score.breakdown()[0].earned, 25);
        assert_eq!(score.total(), 95);
        assert!(score.breakdown()[0].reason.contains("encrypted"));
    }

    #[test]
    fn a_page_without_text_costs_eight_extractability_points() {
        let score = score_doc(&document(vec![page(PERFECT_RESUME), page("")]));
        assert_eq!(score.breakdown()[0].earned, 22);
        assert!(score.breakdown()[0]
            .reason
            .contains("1 page(s) yielded no text"));
    }

    #[test]
    fn suspicious_pages_and_images_reduce_the_layout_score() {
        // Page 2 is suspicious (2 of 3 lines are short) without pushing the
        // document-wide short-line ratio over its own threshold.
        let doc = document(vec![
            page_with_images(PERFECT_RESUME, 4),
            page("a b\nc d\nthis is a longer line"),
        ]);
        let score = score_doc(&doc);
        assert_eq!(
            score.breakdown()[1].earned,
            16,
            "{:?}",
            score.breakdown()[1]
        );
        assert!(score.breakdown()[1].reason.contains("1 suspicious page(s)"));
        assert!(score.breakdown()[1].reason.contains("4 images"));
    }

    #[test]
    fn geometric_multi_column_reduces_layout_score() {
        let layout = PageLayout {
            estimated_columns: 2,
            reading_order_jumps: 3,
            tiny_text_segments: 0,
        };
        let score = score_doc(&document(vec![page_with_layout(PERFECT_RESUME, layout)]));
        // -8 multi-column, -4 reading-order jumps, -2 because a multi-column page
        // is always classified as suspicious.
        assert_eq!(score.breakdown()[1].earned, 6, "{:?}", score.breakdown()[1]);
        assert!(score.breakdown()[1].reason.contains("multi-column"));
    }

    #[test]
    fn missing_summary_and_projects_explains_fourteen_of_fifteen() {
        let score = score_text("EXPERIENCE\nDid work\nEDUCATION\nBSc\nSKILLS\nRust\n");
        assert_eq!(score.breakdown()[3].earned, 14);
        assert!(score.breakdown()[3].reason.contains("no Summary/Projects"));
    }

    #[test]
    fn total_and_grade_are_derived_from_the_breakdown() {
        let score = Score::from_breakdown(vec![
            ScoreItem::new("a", 50, 60, "x"),
            ScoreItem::new("b", 99, 30, "capped at max"),
        ]);
        assert_eq!(score.breakdown()[1].earned, 30);
        assert_eq!(score.total(), 80);
        assert_eq!(score.grade(), Grade::from_total(80).label());
    }

    #[test]
    fn grades_follow_the_documented_boundaries() {
        assert_eq!(Grade::from_total(100).label(), "A: ATS-friendly");
        assert_eq!(Grade::from_total(90).label(), "A: ATS-friendly");
        assert_eq!(
            Grade::from_total(89).label(),
            "B: Mostly fine, minor issues"
        );
        assert_eq!(
            Grade::from_total(75).label(),
            "B: Mostly fine, minor issues"
        );
        assert_eq!(Grade::from_total(74).label(), "C: Risky, several problems");
        assert_eq!(Grade::from_total(60).label(), "C: Risky, several problems");
        assert_eq!(
            Grade::from_total(59).label(),
            "D: Poor, significant content may be lost"
        );
        assert_eq!(
            Grade::from_total(40).label(),
            "D: Poor, significant content may be lost"
        );
        assert_eq!(
            Grade::from_total(39).label(),
            "F: ATS will likely fail to parse this"
        );
        assert_eq!(
            Grade::from_total(0).label(),
            "F: ATS will likely fail to parse this"
        );
    }
}
