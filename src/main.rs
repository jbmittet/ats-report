mod cli;

use anyhow::{Context, Result};
use ats_inspector::report::{render_report, ReportOptions};
use ats_inspector::{inspect_file, InspectError, InspectOptions};
use clap::Parser;
use cli::Args;
use colored::Colorize;
use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args = Args::parse();

    if args.no_color || std::env::var_os("NO_COLOR").is_some() {
        colored::control::set_override(false);
    }

    if let Err(msg) = args.validate() {
        eprintln!("{} {msg}", "error:".red().bold());
        return ExitCode::from(2);
    }

    match run(&args) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{} {err}", "error:".red().bold());
            ExitCode::FAILURE
        }
    }
}

fn run(args: &Args) -> Result<ExitCode> {
    let job_description = match &args.job {
        Some(jd_path) => Some(std::fs::read_to_string(jd_path).map_err(|source| {
            InspectError::ReadJobDescription {
                path: jd_path.clone(),
                source,
            }
        })?),
        None => None,
    };

    let options = InspectOptions {
        job_description,
        profile: args.profile.clone(),
        skills_file: args.skills_file.clone(),
    };

    let analysis = inspect_file(&args.pdf, &options)?;

    if args.text_only {
        let private: BTreeSet<String> = analysis
            .full_text()
            .chars()
            .filter(|c| ('\u{E000}'..='\u{F8FF}').contains(c))
            .map(|c| format!("U+{:04X}", c as u32))
            .collect();
        let mut out = std::io::stdout().lock();
        writeln!(out, "{}", analysis.full_text()).ok();
        if !private.is_empty() {
            eprintln!(
                "Private-use characters found: {}",
                private.into_iter().collect::<Vec<_>>().join(", ")
            );
        }
    }

    let quiet = args.is_quiet();
    if !quiet {
        // Like `println!`, a failed write to stdout (e.g. a closed pipe) is not an analysis error.
        let _ = render_report(
            &analysis,
            &ReportOptions::from(args),
            &mut std::io::stdout().lock(),
        );
    }

    if let Some(target) = &args.json {
        let json = serde_json::to_string_pretty(&analysis).context("could not serialize JSON")?;
        if target == Path::new("-") {
            println!("{json}");
        } else {
            std::fs::write(target, json)
                .with_context(|| format!("could not write JSON to '{}'", target.display()))?;
            if !quiet {
                println!("JSON report written to {}", target.display());
            }
        }
    }

    if let Some(min) = args.fail_under {
        if analysis.score().total() < u32::from(min) {
            eprintln!(
                "{} score {} is below the required minimum of {}",
                "error:".red().bold(),
                analysis.score().total(),
                min
            );
            return Ok(ExitCode::FAILURE);
        }
    }

    Ok(ExitCode::SUCCESS)
}
