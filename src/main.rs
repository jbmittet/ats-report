mod cli;

use anyhow::{anyhow, Context, Result};
use ats_inspector::{inspect_file, render_report, InspectOptions};
use clap::Parser;
use cli::Args;
use colored::Colorize;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args = Args::parse();

    if args.no_color || std::env::var_os("NO_COLOR").is_some() {
        colored::control::set_override(false);
    }
    // The binary decides once (flags, NO_COLOR, terminal detection) and passes the
    // choice to the library explicitly.
    let color = colored::control::SHOULD_COLORIZE.should_colorize();

    if let Err(msg) = args.validate() {
        eprintln!("{} {msg}", "error:".red().bold());
        return ExitCode::from(2);
    }

    match run(&args, color) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{} {err}", "error:".red().bold());
            ExitCode::FAILURE
        }
    }
}

fn run(args: &Args, color: bool) -> Result<ExitCode> {
    let job_description = match &args.job {
        Some(jd_path) => Some(std::fs::read_to_string(jd_path).map_err(|e| {
            anyhow!(
                "could not read job description '{}': {e}",
                jd_path.display()
            )
        })?),
        None => None,
    };

    let options = InspectOptions {
        job_description,
        profile: args.profile.clone(),
        skills_file: args.skills_file.clone(),
        sections_file: args.sections_file.clone(),
        stopwords_file: args.stopwords_file.clone(),
    };

    let analysis = inspect_file(&args.pdf, &options)?;

    if args.text_only {
        let odd_glyphs = analysis.weird_glyph_code_points();
        let mut out = std::io::stdout().lock();
        writeln!(out, "{}", analysis.full_text()).ok();
        if !odd_glyphs.is_empty() {
            eprintln!(
                "Private-use/unknown glyphs found: {}",
                odd_glyphs.join(", ")
            );
        }
    }

    let quiet = args.is_quiet();
    if !quiet {
        // Like `println!`, a failed write to stdout (e.g. a closed pipe) is not an analysis error.
        let _ = render_report(
            &analysis,
            &args.report_options(color),
            &mut std::io::stdout().lock(),
        );
    }

    if let Some(target) = &args.json {
        let json = serde_json::to_string_pretty(&analysis).context("could not serialize JSON")?;
        if target == Path::new("-") {
            println!("{json}");
        } else {
            write_atomic(target, json.as_bytes())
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

/// Write `contents` to `path` all-or-nothing: the data goes to a temporary file
/// next to `path`, is flushed to disk, and is then renamed over `path`. An
/// interrupted run therefore leaves either the previous file or the complete new
/// one, never a truncated report.
///
/// Paths that are not regular files (such as `/dev/stdout`, a pipe, or a symlink)
/// are written directly, because they cannot be replaced by a rename.
fn write_atomic(path: &Path, contents: &[u8]) -> io::Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        return fs::write(path, contents);
    }
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file path"))?;
    let tmp = dir.join(format!(
        ".{}.tmp-{}",
        name.to_string_lossy(),
        std::process::id()
    ));

    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(contents)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::write_atomic;
    use std::fs;
    use std::path::PathBuf;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ats-inspector-write-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_atomic_replaces_the_file_and_leaves_no_temporary_file() {
        let dir = scratch_dir("replace");
        let target = dir.join("report.json");
        fs::write(&target, "old report that is longer than the new one").unwrap();

        write_atomic(&target, b"{}").unwrap();

        assert_eq!(fs::read_to_string(&target).unwrap(), "{}");
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["report.json"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_write_keeps_the_previous_file() {
        let dir = scratch_dir("missing-dir");
        let target = dir.join("no-such-dir").join("report.json");
        assert!(write_atomic(&target, b"{}").is_err());
        assert!(!target.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn special_files_are_written_directly() {
        write_atomic(std::path::Path::new("/dev/null"), b"{}").unwrap();
    }
}
