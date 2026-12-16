use crate::models::{Analysis, Grade, PageStatus, Severity};
use std::fmt::{self, Display};
use std::io::{self, Write};

#[derive(Debug, Clone, Copy, Default)]
pub struct ReportOptions {
    pub raw: bool,
    pub previews: bool,
    /// Emit ANSI colour codes. Off by default. The report's colours depend on
    /// this field alone, never on process-wide state, so callers in one process
    /// can each choose.
    pub color: bool,
}

/// A text style: optional bold/dimmed attributes and an optional foreground colour.
#[derive(Debug, Clone, Copy)]
struct Style {
    bold: bool,
    dimmed: bool,
    /// ANSI foreground colour code (31 red, 32 green, ...).
    fg: Option<u8>,
}

const PLAIN: Style = Style {
    bold: false,
    dimmed: false,
    fg: None,
};
const BOLD: Style = Style {
    bold: true,
    ..PLAIN
};
const DIMMED: Style = Style {
    dimmed: true,
    ..PLAIN
};
const RED: Style = Style {
    fg: Some(31),
    ..PLAIN
};
const GREEN: Style = Style {
    fg: Some(32),
    ..PLAIN
};
const YELLOW: Style = Style {
    fg: Some(33),
    ..PLAIN
};
const BLUE: Style = Style {
    fg: Some(34),
    ..PLAIN
};
const CYAN: Style = Style {
    fg: Some(36),
    ..PLAIN
};

impl Style {
    const fn bold(self) -> Self {
        Self { bold: true, ..self }
    }

    /// The ANSI escape that switches this style on, e.g. `ESC[1;32m`.
    fn escape(self) -> String {
        let mut codes: Vec<String> = Vec::new();
        if self.bold {
            codes.push("1".into());
        }
        if self.dimmed {
            codes.push("2".into());
        }
        if let Some(fg) = self.fg {
            codes.push(fg.to_string());
        }
        format!("\x1b[{}m", codes.join(";"))
    }

    fn is_plain(self) -> bool {
        !self.bold && !self.dimmed && self.fg.is_none()
    }
}

/// Applies styles when colour is enabled, and leaves text untouched otherwise.
#[derive(Debug, Clone, Copy)]
struct Pen {
    color: bool,
}

impl Pen {
    fn paint<T: Display>(self, style: Style, text: T) -> Painted<T> {
        Painted {
            text,
            style: if self.color { Some(style) } else { None },
        }
    }
}

/// Text with an optional style. Width and alignment (e.g. `{:<16}`) apply to the
/// text itself, not to the escape codes around it.
struct Painted<T> {
    text: T,
    style: Option<Style>,
}

impl<T: Display> Display for Painted<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.style {
            Some(style) if !style.is_plain() => {
                f.write_str(&style.escape())?;
                self.text.fmt(f)?;
                f.write_str("\x1b[0m")
            }
            _ => self.text.fmt(f),
        }
    }
}

fn bar(earned: u32, max: u32) -> String {
    let width = 20usize;
    let filled = if max == 0 {
        0
    } else {
        (earned as usize * width) / max as usize
    };
    format!("{}{}", "█".repeat(filled), "░".repeat(width - filled))
}

pub fn render_report(a: &Analysis, opts: &ReportOptions, w: &mut impl Write) -> io::Result<()> {
    let pen = Pen { color: opts.color };
    let line = "═".repeat(64);
    writeln!(w, "{}", pen.paint(BLUE, &line))?;
    writeln!(
        w,
        "{}",
        pen.paint(BOLD, format!(" ATS VIEW OF: {}", a.file()))
    )?;
    writeln!(w, "{}", pen.paint(BLUE, &line))?;

    // ---- Score headline ----
    let score_str = format!("{}/100  {}", a.score().total(), a.score().grade());
    let score_style = match a.score().grade_level() {
        Grade::A | Grade::B => GREEN,
        Grade::C => YELLOW,
        Grade::D | Grade::F => RED,
    };
    writeln!(
        w,
        "\n{} {}",
        pen.paint(BOLD, "SCORE:"),
        pen.paint(score_style.bold(), score_str)
    )?;
    for item in a.score().breakdown() {
        writeln!(
            w,
            "  {:<24} {} {:>2}/{:<2}  {}",
            item.category,
            bar(item.earned, item.max),
            item.earned,
            item.max,
            pen.paint(DIMMED, &item.reason)
        )?;
    }

    // ---- Structure ----
    writeln!(w, "\n{}", pen.paint(BOLD, "── DOCUMENT ──"))?;
    writeln!(
        w,
        "  Pages: {}   Words: {}   Chars: {}   Images: {}   Encrypted: {}",
        a.structure().page_count,
        a.structure().total_words,
        a.structure().total_chars,
        a.structure().image_count,
        if a.structure().encrypted {
            pen.paint(RED, "yes")
        } else {
            pen.paint(GREEN, "no")
        }
    )?;
    writeln!(w, "  Extractor: {}", a.extractor())?;

    // ---- Pages ----
    writeln!(w, "\n{}", pen.paint(BOLD, "── PER-PAGE EXTRACTION ──"))?;
    if a.pages().is_empty() {
        writeln!(w, "  (no per-page data available)")?;
    }
    for p in a.pages() {
        let status_style = match p.status {
            PageStatus::Ok => GREEN,
            PageStatus::Empty => RED,
            PageStatus::Suspicious => YELLOW,
        };
        let layout_note = match &p.layout {
            Some(l) if l.is_multi_column() => {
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
            pen.paint(status_style, p.status)
        )?;
        if opts.previews {
            let preview: Vec<&str> = p
                .text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .take(8)
                .collect();
            for l in preview {
                writeln!(w, "      {}", pen.paint(DIMMED, l))?;
            }
            writeln!(w)?;
        }
    }

    // ---- Contact ----
    writeln!(w, "\n{}", pen.paint(BOLD, "── CONTACT ──"))?;
    let mut show = |label: &str, v: &Option<String>| -> io::Result<()> {
        match v {
            Some(s) => writeln!(w, "  {:<10} {}", label, pen.paint(GREEN, s)),
            None => writeln!(w, "  {:<10} {}", label, pen.paint(RED, "NOT FOUND")),
        }
    };
    let contact = a.contact();
    show("Name:", &contact.name_guess)?;
    show("Email:", &contact.email)?;
    show("Phone:", &contact.phone)?;
    show("LinkedIn:", &contact.linkedin)?;
    show("GitHub:", &contact.github)?;
    if !contact.urls.is_empty() {
        writeln!(w, "  URLs:      {}", contact.urls.join(", "))?;
    }

    // ---- Sections ----
    writeln!(w, "\n{}", pen.paint(BOLD, "── SECTIONS ──"))?;
    for s in a.sections() {
        if s.found {
            writeln!(
                w,
                "  {} {:<16} ({} lines)",
                pen.paint(GREEN, "✓"),
                s.name,
                s.line_count
            )?;
        } else {
            writeln!(
                w,
                "  {} {:<16}",
                pen.paint(DIMMED, "✗"),
                pen.paint(DIMMED, s.name)
            )?;
        }
    }

    // ---- Dates ----
    writeln!(w, "\n{}", pen.paint(BOLD, "── DATE RANGES ──"))?;
    if a.date_ranges().is_empty() {
        writeln!(w, "  {}", pen.paint(RED, "none found"))?;
    } else {
        for d in a.date_ranges() {
            writeln!(w, "  {}", d)?;
        }
    }

    // ---- Skills ----
    writeln!(w, "\n{}", pen.paint(BOLD, "── SKILLS DETECTED ──"))?;
    if a.skills().categories().is_empty() {
        writeln!(w, "  {}", pen.paint(RED, "no known skill keywords found"))?;
    } else {
        writeln!(
            w,
            "  {} skills across {} categories",
            a.skills().total(),
            a.skills().categories().len()
        )?;
        for cat in a.skills().categories() {
            writeln!(w, "  {}", pen.paint(CYAN, &cat.category))?;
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
    if let Some(j) = a.job_match() {
        writeln!(w, "\n{}", pen.paint(BOLD, "── JOB DESCRIPTION MATCH ──"))?;
        let pct_style = match j.match_percent {
            70..=100 => GREEN,
            40..=69 => YELLOW,
            _ => RED,
        };
        writeln!(
            w,
            "  Skill match: {} ({} of {} required skills)",
            pen.paint(pct_style.bold(), format!("{}%", j.match_percent)),
            j.matched.len(),
            j.required_skills.len()
        )?;
        if !j.matched.is_empty() {
            writeln!(
                w,
                "  {} {}",
                pen.paint(GREEN, "Matched:"),
                j.matched.join(", ")
            )?;
        }
        if !j.missing.is_empty() {
            writeln!(
                w,
                "  {} {}",
                pen.paint(RED, "Missing:"),
                j.missing.join(", ")
            )?;
        }
        if !j.other_missing_keywords.is_empty() {
            writeln!(
                w,
                "  {} {}",
                pen.paint(YELLOW, "Other JD keywords not in resume:"),
                j.other_missing_keywords.join(", ")
            )?;
        }
    }

    // ---- Findings ----
    writeln!(w, "\n{}", pen.paint(BOLD, "── FINDINGS ──"))?;
    if a.findings().is_empty() {
        writeln!(w, "  {}", pen.paint(GREEN, "No issues detected."))?;
    }
    for f in a.findings() {
        match f.severity {
            Severity::Error => writeln!(
                w,
                "  {} {}",
                pen.paint(RED.bold(), "✗"),
                pen.paint(RED, &f.message)
            )?,
            Severity::Warning => writeln!(
                w,
                "  {} {}",
                pen.paint(YELLOW.bold(), "⚠"),
                pen.paint(YELLOW, &f.message)
            )?,
            Severity::Info => writeln!(w, "  {} {}", pen.paint(CYAN, "ℹ"), f.message)?,
        }
    }

    // ---- Raw text ----
    if opts.raw {
        writeln!(
            w,
            "\n{}",
            pen.paint(BOLD, "── RAW EXTRACTED TEXT (what the ATS ingests) ──")
        )?;
        for p in a.pages() {
            writeln!(w, "{}", pen.paint(DIMMED, format!("[page {}]", p.page)))?;
            writeln!(w, "{}", p.text)?;
            writeln!(w)?;
        }
        if a.pages().iter().all(|p| p.text.trim().is_empty()) && !a.full_text().is_empty() {
            writeln!(w, "{}", a.full_text())?;
        }
    }

    writeln!(w, "\n{}", pen.paint(BLUE, &line))
}

#[cfg(test)]
mod tests {
    use super::{bar, render_report, Pen, ReportOptions, GREEN};
    use crate::analyze_extracted;
    use crate::document::test_support::{extracted, page_with_layout};
    use crate::models::PageLayout;
    use crate::vocabulary::Vocabulary;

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
        let layout = PageLayout {
            estimated_columns: 2,
            reading_order_jumps: 1,
            tiny_text_segments: 0,
        };
        let page = page_with_layout("Skills: Rust, Docker, PostgreSQL", layout);
        let a = analyze_extracted(
            "sample.pdf".into(),
            extracted(vec![page], false),
            &Vocabulary::builtin(),
            None,
            None,
        );

        let mut buf = Vec::new();
        render_report(&a, &ReportOptions::default(), &mut buf).unwrap();
        let output = String::from_utf8(buf).unwrap();
        assert!(output.contains("3 skills across 3 categories"));
        assert!(!output.contains("frontend"));
        assert!(output.contains("2 columns"));
        assert!(!output.contains('\x1b'), "colour is off by default");
    }

    #[test]
    fn colour_is_chosen_by_the_options_alone() {
        let a = analyze_extracted(
            "sample.pdf".into(),
            extracted(
                vec![page_with_layout("Skills: Rust", PageLayout::default())],
                false,
            ),
            &Vocabulary::builtin(),
            None,
            None,
        );
        let render = |color: bool| {
            let mut buf = Vec::new();
            let opts = ReportOptions {
                color,
                ..ReportOptions::default()
            };
            render_report(&a, &opts, &mut buf).unwrap();
            String::from_utf8(buf).unwrap()
        };
        let colored = render(true);
        assert!(colored.contains("\x1b[1mSCORE:\x1b[0m"), "{colored}");
        assert!(colored.contains("\x1b[2m✗\x1b[0m"));
        assert!(!render(false).contains('\x1b'));
    }

    #[test]
    fn padding_applies_to_the_text_inside_the_colour_codes() {
        let pen = Pen { color: true };
        assert_eq!(
            format!("[{:<6}]", pen.paint(GREEN.bold(), "ok")),
            "[\x1b[1;32mok    \x1b[0m]"
        );
        let plain = Pen { color: false };
        assert_eq!(format!("[{:<6}]", plain.paint(GREEN, "ok")), "[ok    ]");
    }
}
