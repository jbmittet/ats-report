# ATS-report

A Rust command-line tool that inspects a PDF and shows what an Applicant Tracking System (ATS) is likely to "see": extracted text, reading order, contact fields, section headers, dates, and an overall score with findings.

## Features

- **Primary extraction with PDFium** (the engine behind Chromium's PDF viewer), with `lopdf` and `pdf-extract` fallbacks (PDFium runs first without being gated behind `lopdf`)
- **Geometric layout analysis** via PDFium bounding boxes: detects true multi-column layouts, reading-order jumps, and tiny text segments (falling back to short-line ratios only when bounding boxes are unavailable)
- **Per-page extraction** with word, line, short-line, image, and column statistics
- **Scoring out of 100** across six categories:
  - Text extractability (30)
  - Layout and reading order (20)
  - Contact info (15)
  - Section structure (15)
  - Dates (10)
  - Content and length (10)
- **Contact parsing**: name, email, phone, LinkedIn, GitHub, and URLs
- **Role-agnostic skill detection** from a data-driven TOML taxonomy (`data/skills.toml`), overridable via `--skills-file`, plus optional role coverage profiles (`--profile general|frontend|backend|data|devops`)
- **Job description comparison** (`--job`): skill overlap, missing skills, and frequent non-skill missing keywords
- **Data-driven section headers and stopwords**: the header spellings (`data/sections.toml`) and job-description stopwords (`data/stopwords.toml`) can be replaced with `--sections-file` and `--stopwords-file`, for example for resumes in another language
- **Findings** that flag multi-column layouts, reading-order jumps, odd glyphs (icon fonts or custom bullets), and missing sections
- **JSON export** of the full analysis and library API (`ats_inspector`). Library users who don't need the command line can depend on the crate with `default-features = false`, which leaves out `clap` and `anyhow`

## Requirements

- Rust (stable, 2021 edition or later)
- Internet access on first build: `build.rs` downloads the PDFium binary for your platform

No system libraries need to be installed manually.

## Supported platforms

PDFium binaries are fetched from [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries) based on the target OS and architecture. The release is pinned in `build.rs` (`PDFIUM_RELEASE`) so builds are reproducible, and the SHA-256 of the PDFium library is pinned for every platform below, so a tampered or corrupted download fails the build.

| OS      | Architectures       |
|---------|---------------------|
| Linux   | x64, arm64, arm (32-bit) |
| macOS   | x64, arm64          |
| Windows | x64, arm64          |

## Build and run

```bash
cargo build
cargo run -- path/to/resume.pdf
```

On first build, `build.rs` downloads and unpacks the PDFium library into `OUT_DIR`. Subsequent builds reuse it.

## Usage

```bash
# Human-readable report
cargo run -- resume.pdf

# Include the full extracted text (page by page) or a short per-page preview
cargo run -- resume.pdf --raw
cargo run -- resume.pdf --previews

# Compare against a job description
cargo run -- resume.pdf --job posting.txt

# Enable optional role-specific skill-gap advice or load a custom TOML taxonomy
cargo run -- resume.pdf --profile backend
cargo run -- resume.pdf --skills-file custom-skills.toml

# Replace the section-header spellings or the job-description stopwords
cargo run -- resume.pdf --sections-file french-sections.toml
cargo run -- resume.pdf --job posting.txt --stopwords-file french-stopwords.toml

# Disable ANSI colors (also respects NO_COLOR)
cargo run -- resume.pdf --no-color

# Export the full analysis as JSON (to a file or to stdout)
cargo run -- resume.pdf --json out.json
cargo run -- resume.pdf --json | jq .score

# Print only the extracted text, e.g. for piping
cargo run -- resume.pdf --text-only > resume.txt

# Fail with a non-zero exit code when the score is too low (useful in CI)
cargo run -- resume.pdf --quiet --fail-under 70
```

`--json` with no value (or `-`) and `--text-only` imply `--quiet`, so
machine-readable output on stdout is never mixed with the colored report.
`--json FILE` still prints the human report (and a confirmation line) unless you
also pass `--quiet`. The file is replaced all-or-nothing, so an interrupted run never
leaves a truncated report behind. `--raw` and `--previews` add sections to the human report,
so they conflict with `--quiet`; they also cannot be combined with `--json -`,
and `--text-only` cannot be combined with `--raw`, `--previews`, or `--json -`.

Run `cargo run -- --help` for the complete list of options.

### Custom data files

`--skills-file`, `--sections-file` and `--stopwords-file` each **replace** the
matching built-in list. Copy the file from `data/` as a starting point.

A sections file maps header spellings to the fixed canonical sections
(`Summary`, `Experience`, `Education`, `Skills`, `Projects`, `Certifications`,
`Languages`). Matching ignores case and decorations such as `—` or a trailing
`:`, and each spelling may have at most 4 words:

```toml
[[sections]]
kind = "Experience"
aliases = ["expérience professionnelle", "parcours"]

[[sections]]
kind = "Education"
aliases = ["formation", "diplômes"]
```

A stopwords file lists words to ignore when reporting frequent job-description
keywords missing from the resume:

```toml
words = ["nous", "vous", "avec", "pour", "dans"]
```

## Library usage

The crate is also a library, `ats_inspector`. Without the command line, depend on
it with `default-features = false` (this leaves out `clap`, `anyhow` and `colored`):

```toml
[dependencies]
ats-inspector = { path = "../ats_report", default-features = false }
```

```rust
use ats_inspector::{inspect_file, render_report, InspectOptions, ReportOptions};
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let analysis = inspect_file(Path::new("resume.pdf"), &InspectOptions::default())?;
    println!("score: {}/100", analysis.score().total());
    for finding in analysis.findings() {
        println!("{}: {}", finding.severity, finding.message);
    }

    // Colour is an explicit option (off by default), never global state.
    let options = ReportOptions { color: true, ..ReportOptions::default() };
    render_report(&analysis, &options, &mut std::io::stdout())?;
    Ok(())
}
```

- `inspect_file_with_extractors` takes your own extractor chain: any type that
  implements `extract::PdfExtractor`, or the built-in `PdfiumExtractor`,
  `LopdfExtractor` and `PdfExtractExtractor`.
- `analyze_extracted` runs the analysis on an `ExtractedDocument` you already have.
- `Vocabulary`, `Taxonomy`, `SectionVocabulary` and `Stopwords` load custom word
  lists (the library equivalents of the `--*-file` flags); `Profile::named` selects
  a role profile.
- `PdfiumExtractor::new(PdfiumLibrary::Path(..))` uses an existing PDFium library;
  the default (`PdfiumExtractor::from_env`) honours `PDFIUM_LIB_PATH` and otherwise
  loads the library embedded in the binary. Nothing is downloaded at runtime: each run
  writes the embedded library to a new private folder in your user cache directory,
  loads it from there and deletes it right away (on Windows, where a loaded library
  can't be deleted, a later run removes it).

The result types are in `ats_inspector::models`; everything not listed here is
internal.

## Example output

```
SCORE: 100/100  A: ATS-friendly
  Text extractability      ████████████████████ 30/30  Text extracted cleanly
  Layout & reading order   ████████████████████ 20/20  Linear, clean reading order
  Contact info             ████████████████████ 15/15  All contact fields found
  Section structure        ████████████████████ 15/15  Key sections recognized
  Dates                    ████████████████████ 10/10  5 date ranges found
  Content & length         ████████████████████ 10/10  22 skills across 6 categories
```

## Test samples

Sample PDFs at three quality levels can be generated with the Python script in `tools/make_samples.py` (requires `reportlab`). They cover low, middle, and high scores.
Create a virtual environment from the tools folder with `python3 -m venv .venv` and activate it with `source .venv/bin/activate` and then finally do a `pip install -r requirements.txt`
Finally generate samples with `python3 make_samples.py`, three files (low_score.pdf, middle_score.pdf and high_score.pdf) will be generated in the root folder of the project.

## Continuous integration

GitHub Actions (`.github/workflows/ci.yml`) runs on every push and pull request. Clippy and the tests run on Linux, macOS and Windows; the other checks run on Linux only, since their result is the same on every OS. Each check is a separate job, so a failed run shows which one broke. To run the same checks locally before pushing:

```bash
cargo fmt --all --check                          # formatting
cargo clippy --all-targets -- -D warnings        # lints, warnings are errors
cargo test --locked                              # all tests; fails if Cargo.lock is out of date
cargo build --lib --no-default-features          # the library builds without the CLI dependencies
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --lib   # docs build without warnings (e.g. broken links)
```

CI caches the build output, including the PDFium library, so most runs skip the PDFium download. On Windows, CI checks out files with LF line endings, as committed, so the test fixtures match the other platforms.

## Troubleshooting

- **`PDFium archive did not contain ...`**: the archive layout differs from what `pdfium_asset()` expects. List the archive contents with `tar tz` and update the path in `build.rs`.
- **`undefined symbol` or `LoadLibraryError`**: the `chromium/` tag in `build.rs` does not match the `pdfium-render` version. Keep them aligned (`pdfium-render` 0.8.x defaults to `pdfium_7543`).
- **Falls back to `lopdf`**: PDFium failed to load. The report includes the reason under Findings. To use a PDFium library you already have, set `PDFIUM_LIB_PATH` to its path.
- **`PDFium SHA-256 mismatch` build error**: the unpacked library does not match the checksum pinned in `build.rs` for your platform. This happens after changing `PDFIUM_RELEASE` without updating the pins, or with a `PDFIUM_ARCHIVE_PATH` archive from another release. Update the pins as the comment above `PDFIUM_RELEASE` describes, or set `PDFIUM_EXPECTED_SHA256` to the library's SHA-256.

## Limitations

- Scoring is heuristic. It approximates common ATS behavior but does not replicate any specific vendor's parser.
- When PDFium is unavailable and the `lopdf`/`pdf-extract` fallback is used, multi-column detection falls back to short-line ratios rather than bounding-box geometry.
- Scanned PDFs without a text layer will score as having no extractable text.

## License

This project is licensed under the MIT License — see [LICENSE](LICENSE).