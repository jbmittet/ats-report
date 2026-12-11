use crate::cli::Args;
use crate::models::{Analysis, PageStatus, Severity};
use colored::Colorize;
use std::io::{self, Write};

#[derive(Debug, Clone, Copy, Default)]
pub struct ReportOptions {
    pub raw: bool,
    pub previews: bool,
}

impl From<&Args> for ReportOptions {
    fn from(args: &Args) -> Self {
        Self {
            raw: args.raw,
            previews: args.previews,
        }
    }
}

pub fn bar(earned: u32, max: u32) -> String {
    let width = 20usize;
    let filled = if max == 0 {
        0
    } else {
        (earned as usize * width) / max as usize
    };
    format!("{}{}", "█".repeat(filled), "░".repeat(width - filled))
}

pub fn print_report(a: &Analysis, args: &Args) {
    let opts = ReportOptions::from(args);
    let stdout = io::stdout();
    let mut handle = stdout.lock();
    let _ = render_report(a, &opts, &mut handle);
}

pub fn render_report(a: &Analysis, opts: &ReportOptions, w: &mut impl Write) -> io::Result<()> {
    let line = "═".repeat(64);
    writeln!(w, "{}", line.blue())?;
    writeln!(w, "{}", format!(" ATS VIEW OF: {}", a.file).bold())?;
    writeln!(w, "{}", line.blue())?;

    // ---- Score headline ----
    let score_str = format!("{}/100  {}", a.score.total, a.score.grade);
    let colored_score = match a.score.total {
        75..=100 => score_str.green().bold(),
        50..=74 => score_str.yellow().bold(),
        _ => score_str.red().bold(),
    };
    writeln!(w, "\n{} {}", "SCORE:".bold(), colored_score)?;
    for item in &a.score.breakdown {
        writeln!(
            w,
            "  {:<24} {} {:>2}/{:<2}  {}",
            item.category,
            bar(item.earned, item.max),
            item.earned,
            item.max,
            item.reason.dimmed()
        )?;
    }

    // ---- Structure ----
    writeln!(w, "\n{}", "── DOCUMENT ──".bold())?;
    writeln!(
        w,
        "  Pages: {}   Words: {}   Chars: {}   Images: {}   Encrypted: {}",
        a.structure.page_count,
        a.structure.total_words,
        a.structure.total_chars,
        a.structure.image_count,
        if a.structure.encrypted {
            "yes".red()
        } else {
            "no".green()
        }
    )?;
    writeln!(w, "  Extractor: {}", a.extractor)?;

    // ---- Pages ----
    writeln!(w, "\n{}", "── PER-PAGE EXTRACTION ──".bold())?;
    if a.pages.is_empty() {
        writeln!(w, "  (no per-page data available)")?;
    }
    for p in &a.pages {
        let status = match p.status {
            PageStatus::Ok => "ok".green(),
            PageStatus::Empty => "empty".red(),
            PageStatus::Suspicious => "suspicious".yellow(),
        };
        let layout_note = match &p.layout {
            Some(l) if l.estimated_columns >= 2 => {
                format!(", {} columns", l.estimated_columns)
            }
            _ => String::new(),
        };
        writeln!(
            w,
            "  Page {}: {} words, {} lines, {:.0}% short lines, {} odd glyphs, {} image(s){} [{}]",
            p.page,
            p.words,
            p.lines,
            p.short_line_ratio * 100.0,
            p.weird_glyphs,
            p.images,
            layout_note,
            status
        )?;
        if opts.previews {
            let preview: Vec<&str> = p
                .text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .take(8)
                .collect();
            for l in preview {
                writeln!(w, "      {}", l.dimmed())?;
            }
            writeln!(w)?;
        }
    }

    // ---- Contact ----
    writeln!(w, "\n{}", "── CONTACT ──".bold())?;
    let mut show = |label: &str, v: &Option<String>| -> io::Result<()> {
        match v {
            Some(s) => writeln!(w, "  {:<10} {}", label, s.green()),
            None => writeln!(w, "  {:<10} {}", label, "NOT FOUND".red()),
        }
    };
    show("Name:", &a.contact.name_guess)?;
    show("Email:", &a.contact.email)?;
    show("Phone:", &a.contact.phone)?;
    show("LinkedIn:", &a.contact.linkedin)?;
    show("GitHub:", &a.contact.github)?;
    if !a.contact.urls.is_empty() {
        writeln!(w, "  URLs:      {}", a.contact.urls.join(", "))?;
    }

    // ---- Sections ----
    writeln!(w, "\n{}", "── SECTIONS ──".bold())?;
    for s in &a.sections {
        if s.found {
            writeln!(
                w,
                "  {} {:<16} ({} lines)",
                "✓".green(),
                s.name,
                s.line_count
            )?;
        } else {
            writeln!(w, "  {} {:<16}", "✗".dimmed(), s.name.dimmed())?;
        }
    }

    // ---- Dates ----
    writeln!(w, "\n{}", "── DATE RANGES ──".bold())?;
    if a.date_ranges.is_empty() {
        writeln!(w, "  {}", "none found".red())?;
    } else {
        for d in &a.date_ranges {
            writeln!(w, "  {}", d)?;
        }
    }

    // ---- Skills ----
    writeln!(w, "\n{}", "── SKILLS DETECTED ──".bold())?;
    if a.skills.categories.is_empty() {
        writeln!(w, "  {}", "no known skill keywords found".red())?;
    } else {
        writeln!(
            w,
            "  {} skills across {} categories",
            a.skills.total,
            a.skills.categories.len()
        )?;
        for cat in &a.skills.categories {
            writeln!(w, "  {}", cat.category.cyan())?;
            let list: Vec<String> = cat
                .skills
                .iter()
                .map(|h| {
                    if h.mentions > 1 {
                        format!("{} (×{})", h.name, h.mentions)
                    } else {
                        h.name.clone()
                    }
                })
                .collect();
            writeln!(w, "    {}", list.join(", "))?;
        }
    }

    // ---- Job match ----
    if let Some(j) = &a.job_match {
        writeln!(w, "\n{}", "── JOB DESCRIPTION MATCH ──".bold())?;
        let pct = format!("{}%", j.match_percent);
        let pct = match j.match_percent {
            70..=100 => pct.green().bold(),
            40..=69 => pct.yellow().bold(),
            _ => pct.red().bold(),
        };
        writeln!(
            w,
            "  Skill match: {} ({} of {} required skills)",
            pct,
            j.matched.len(),
            j.required_skills.len()
        )?;
        if !j.matched.is_empty() {
            writeln!(w, "  {} {}", "Matched:".green(), j.matched.join(", "))?;
        }
        if !j.missing.is_empty() {
            writeln!(w, "  {} {}", "Missing:".red(), j.missing.join(", "))?;
        }
        if !j.other_missing_keywords.is_empty() {
            writeln!(
                w,
                "  {} {}",
                "Other JD keywords not in resume:".yellow(),
                j.other_missing_keywords.join(", ")
            )?;
        }
    }

    // ---- Findings ----
    writeln!(w, "\n{}", "── FINDINGS ──".bold())?;
    if a.findings.is_empty() {
        writeln!(w, "  {}", "No issues detected.".green())?;
    }
    for f in &a.findings {
        match f.severity {
            Severity::Error => writeln!(w, "  {} {}", "✗".red().bold(), f.message.red())?,
            Severity::Warning => writeln!(w, "  {} {}", "⚠".yellow().bold(), f.message.yellow())?,
            Severity::Info => writeln!(w, "  {} {}", "ℹ".cyan(), f.message)?,
        }
    }

    // ---- Raw text ----
    if opts.raw {
        writeln!(
            w,
            "\n{}",
            "── RAW EXTRACTED TEXT (what the ATS ingests) ──".bold()
        )?;
        for p in &a.pages {
            writeln!(w, "{}", format!("[page {}]", p.page).dimmed())?;
            writeln!(w, "{}", p.text)?;
            writeln!(w)?;
        }
        if a.pages.iter().all(|p| p.text.trim().is_empty()) && !a.full_text.is_empty() {
            writeln!(w, "{}", a.full_text)?;
        }
    }

    writeln!(w, "\n{}", line.blue())
}

#[cfg(test)]
mod tests {
    use super::{bar, render_report, ReportOptions};
    use crate::models::{Analysis, PageInfo, PageLayout, PageStatus};
    use crate::scoring::compute_score;
    use crate::skills::detect_skills;

    fn filled(bar: &str) -> usize {
        bar.chars().filter(|c| *c == '█').count()
    }

    #[test]
    fn bar_scales_to_twenty_columns() {
        assert_eq!(filled(&bar(0, 20)), 0);
        assert_eq!(filled(&bar(10, 20)), 10);
        assert_eq!(filled(&bar(20, 20)), 20);
        assert_eq!(filled(&bar(24, 30)), 16);
        assert_eq!(bar(0, 20).chars().count(), 20);
    }

    #[test]
    fn bar_with_zero_max_is_empty() {
        assert_eq!(filled(&bar(5, 0)), 0);
    }

    #[test]
    fn render_report_writes_role_agnostic_skills_and_column_info() {
        let mut a = Analysis {
            file: "sample.pdf".into(),
            skills: detect_skills("Skills: Rust, Docker, PostgreSQL"),
            pages: vec![PageInfo {
                page: 1,
                words: 50,
                lines: 10,
                short_line_ratio: 0.2,
                weird_glyphs: 0,
                images: 0,
                status: PageStatus::Suspicious,
                layout: Some(PageLayout {
                    estimated_columns: 2,
                    reading_order_jumps: 1,
                    tiny_text_segments: 0,
                }),
                text: "Hello world".into(),
            }],
            ..Default::default()
        };
        compute_score(&mut a);

        let mut buf = Vec::new();
        render_report(&a, &ReportOptions::default(), &mut buf).unwrap();
        let output = String::from_utf8(buf).unwrap();
        assert!(output.contains("3 skills across 3 categories"));
        assert!(!output.contains("frontend"));
        assert!(output.contains("2 columns"));
    }
}
