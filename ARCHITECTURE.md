# Architecture

`ats-inspector` is structured as a Rust library (`src/lib.rs`) paired with a thin CLI frontend (`src/main.rs`). Analysis flows through a staged pipeline from PDF extraction to geometric layout evaluation, content parsing, rule checks, scoring, and output rendering.

## Before & After Refactoring

```mermaid
flowchart TD
    subgraph BEFORE["Before: Monolithic Binary Pipeline"]
        direction TB
        B_MAIN["src/main.rs (CLI + pipeline + manual exit calls)"]
        B_ACC["Mutable Analysis::default() god-struct"]
        B_LOPDF["lopdf::Document::load() runs unconditionally first"]
        B_PDFIUM["Bundled PDFium unpacked to /tmp/libpdfium.so"]
        B_PARSE["extract_contact / detect_sections / extract_dates / detect_skills"]
        B_SKILLS["Hardcoded frontend-heavy taxonomy (O(aliases x text) scans)"]
        B_JOB["job_match (duplicates skills into other_missing_keywords)"]
        B_CHK["run_checks(&mut a) (re-scans lines, glyphs, headers + auto FE advice)"]
        B_SCR["compute_score(&mut a) (re-scans again; short-line heuristic only)"]
        B_REP["print_report (hardcoded println! + stringly-typed status/severity)"]

        B_MAIN --> B_ACC
        B_ACC --> B_LOPDF
        B_LOPDF -->|blocks PDFium on failure| B_PDFIUM
        B_PDFIUM --> B_PARSE
        B_SKILLS -.-> B_PARSE
        B_PARSE --> B_JOB
        B_JOB --> B_CHK
        B_CHK --> B_SCR
        B_SCR --> B_REP
    end

    subgraph AFTER["After: Library-First, Role-Agnostic, Typed-Stage Pipeline"]
        direction TB
        A_CLI["src/main.rs + src/cli.rs (binary only, `cli` feature: clap Args, validate, colour choice, atomic --json write, ExitCode)"]
        A_LIB["src/lib.rs (small public API: inspect_file[_with_extractors] / analyze_extracted / InspectError; internal modules private)"]

        subgraph EXT["src/extract/ (chain.rs + one module per backend)"]
            A_PDFIUM["1. PdfiumExtractor (primary; PdfiumLibrary config; embedded library loaded from a private per-run copy)"]
            A_LAY["src/extract/layout.rs (bounding-box columns, jumps, tiny text)"]
            A_FALL["2. LopdfExtractor -> 3. PdfExtractExtractor (tried until one yields text)"]
            A_PDFIUM --> A_LAY
            A_PDFIUM -.->|failure or no text| A_FALL
        end

        A_EXDOC["ExtractedDocument (ExtractedContent: Pages | WholeDocument, encryption, notices)"]
        A_DOC["src/document.rs Document (page classification, Structure, full_text, DocumentMetrics; built once)"]
        A_THR["src/thresholds.rs (every threshold named once)"]

        subgraph CFG["Data-Driven Config (TOML)"]
            A_TOML["data/skills.toml (role-agnostic + --skills-file override)"]
            A_PROF["data/profiles.toml (opt-in --profile frontend/backend/data/devops)"]
            A_SEC["data/sections.toml (header spellings + --sections-file override)"]
            A_STOP["data/stopwords.toml (job-description stopwords + --stopwords-file override)"]
        end

        A_PAR["src/parse.rs Parsed (contact, sections, DATE_RANGE_RE, AhoCorasick skills, job match)"]
        A_CHK["src/checks.rs run_checks: CHECKS list of small rule fns -> Vec<Finding>"]
        A_SCR["src/scoring.rs compute_score: CATEGORIES list of fns -> Score"]
        A_ANA["Analysis::new (assembled once; private fields, derived totals)"]
        A_OUT["Output: render_report (library, impl Write, colour via ReportOptions) | JSON | --text-only (binary)"]

        A_CLI --> A_LIB
        A_LIB --> EXT
        EXT --> A_EXDOC
        A_EXDOC --> A_DOC
        A_DOC --> A_PAR
        A_TOML -.-> A_PAR
        A_SEC -.-> A_PAR
        A_STOP -.-> A_PAR
        A_DOC --> A_CHK
        A_PAR --> A_CHK
        A_PROF -.-> A_CHK
        A_DOC --> A_SCR
        A_PAR --> A_SCR
        A_THR -.-> A_DOC
        A_THR -.-> A_CHK
        A_THR -.-> A_SCR
        A_CHK --> A_ANA
        A_SCR --> A_ANA
        A_ANA --> A_OUT
    end
```

## Module Overview

| Module / File | Responsibility |
|---|---|
| `build.rs` | Downloads (or loads via `PDFIUM_ARCHIVE_PATH`) the pinned PDFium release, unpacks it into a staging directory and moves it into place only once complete, verifies the library against the SHA-256 pinned for every supported platform (`PDFIUM_EXPECTED_SHA256` can replace the pin, for example for an archive from another release), and exposes `PDFIUM_SO_PATH`, `PDFIUM_LIB_NAME`, and `PDFIUM_SHA256` at compile time. |
| `src/lib.rs` | Public library API, kept deliberately small: `inspect_file`, `inspect_file_with_extractors` (the caller supplies the extractor chain), `analyze_extracted`, `InspectOptions` and `InspectError`, plus the re-exported `Vocabulary`, `Taxonomy`, `SectionVocabulary`, `Stopwords`, `Profile`, `render_report` and `ReportOptions`. Only `models` (result types) and `extract` (extractor contract and backends) are public modules; every other module is private, so internals are not a semver promise. Wires the typed stages: `Document` → `Parsed` → findings + `Score` → `Analysis`. Each stage takes the previous stage's output by type, so they cannot run out of order. |
| `src/main.rs` & `src/cli.rs` | Binary only, built with the default `cli` feature (which pulls in `clap`, `anyhow` and `colored`): argument parsing, flag validation (`Args::validate`), reading the job-description file, deciding colour once (`--no-color`, `NO_COLOR`, terminal detection) and passing it to `render_report`, stdout/JSON/`--text-only` output, and `ExitCode` mapping. `--json FILE` is written all-or-nothing (temporary file, flush, rename). Library users can depend on the crate with `default-features = false`. |
| `src/extract/` | `chain.rs`: the `PdfExtractor` contract, `ExtractedContent` (per-page `Pages` or `WholeDocument` text) and the fallback chain. `extract_document` runs the default chain `PdfiumExtractor` → `LopdfExtractor` → `PdfExtractExtractor`; `extract_with_chain` runs any chain. A backend returns `Err` when it cannot read the file; the chain keeps the first result that contains text, or else the first successful empty result (so scanned PDFs keep their page and image counts). One module per backend: `pdfium.rs`, `lopdf_backend.rs`, `pdf_extract_backend.rs`. `PdfiumExtractor` takes a `PdfiumLibrary` (the library embedded in the binary, or an existing library path); `PdfiumLibrary::from_env` is the only place that reads `PDFIUM_LIB_PATH` and the cache-directory variables. The embedded library is loaded through a private per-run copy: each load writes it to a newly created folder that only the current user can open (mode 0700 on Unix), loads it from there and deletes the folder. Since nobody else can replace that file between writing and loading, it needs no verification. Leftover folders (Windows, where a loaded library can't be deleted, or a crash) and the earlier shared cache are removed by a later run once they are a minute old. |
| `src/extract/layout.rs` | Pure geometric layout analyzer over PDFium text segment bounding boxes (`estimated_columns`, `reading_order_jumps`, `tiny_text_segments`). Private to `extract`. |
| `src/document.rs` | `Document`: per-page info (including classifying each page as empty, suspicious or ok), `Structure` totals, `full_text`, extraction notices and `DocumentMetrics`, all built once from an `ExtractedDocument`. Private fields keep them consistent. |
| `src/metrics.rs` | `LineStats` (the single definition of words, short lines, odd glyphs and letter-spaced headers, used per page and per document), `DocumentMetrics`, and the shared rule conditions (`flags_*`, `short_lines`) that both `checks` and `scoring` call. |
| `src/vocabulary.rs` | `Vocabulary`: the skills taxonomy, section headers and stopwords the analysis uses. `Vocabulary::builtin()` uses the `data/*.toml` defaults; `inspect_file` replaces any of them from `--skills-file`, `--sections-file` or `--stopwords-file`. |
| `src/thresholds.rs` | Every heuristic threshold, plus the required and bonus section lists, named once. This includes the header area (`HEADER_AREA_LINES`) and the wider phone-number search window (`PHONE_SEARCH_LINES`). |
| `src/parse.rs` | `Parsed`: contact, sections, date ranges (`extract_date_ranges`), skills and the optional job match, parsed from a `Document`. `missing_required_sections` is shared by checks and scoring. |
| `src/models.rs` | Public result types (`Analysis`, `Structure`, `PageInfo`, `PageLayout`, `PageStatus`, `Severity`, `ExtractorKind`, `SectionKind`, `SkillsReport`, `JobMatch`, `Finding`, `Score`). The `named_enum!` macro gives each enum variant one text name, from which `as_str`, `Display` and serde are generated. The crate-internal `Grade` is the only definition of the score bands; the grade label and the report colour derive from it. `Analysis`, `SkillsReport` and `Score` are built by crate-internal constructors that derive their totals; their fields are private. |
| `src/contact.rs`, `src/sections.rs` & `data/sections.toml`, `src/regexes.rs` | Contact extraction; `SectionVocabulary`, which maps normalized header spellings from `data/sections.toml` (overridable via `--sections-file`) to the canonical `SectionKind` sections; `LazyLock`-backed regexes. |
| `src/skills.rs` & `data/skills.toml` | Role-agnostic, single-pass `AhoCorasick` (`LeftmostLongest`) skill matcher loaded from TOML (overridable via `--skills-file`). `words()` is the single tokeniser for skill tokens and job-description keywords. |
| `src/profiles.rs` & `data/profiles.toml` | Opt-in role coverage profiles (`--profile general|frontend|backend|data|devops`). `general` (no profile) is defined once (`GENERAL_PROFILE`); a profile of that name in the TOML would take precedence. |
| `src/job.rs` & `data/stopwords.toml` | Job description skill overlap and non-skill keyword comparison (deduplicated against taxonomy skills with basic plural normalization), ignoring `Stopwords` loaded from `data/stopwords.toml` (overridable via `--stopwords-file`). |
| `src/checks.rs` & `src/scoring.rs` | `run_checks(&Document, &Parsed, …) -> Vec<Finding>` and `compute_score(&Document, &Parsed) -> Score`. Each runs a list of small functions (`CHECKS`, `CATEGORIES`), so adding a rule or score category means writing one function and listing it. Both read the same shared conditions, so a rule never produces a warning without a score penalty, or the reverse. |
| `src/report.rs` | `Write`-generic human report renderer (`render_report`). Colour depends only on `ReportOptions::color` (off by default), never on process-wide state; a small built-in painter writes the ANSI codes. |
| `tests/` | `cli.rs` runs the real binary on PDFs generated by `tests/common/mod.rs` (one shared PDF serialiser). `tests/fixtures/sample_resume.txt` is the sample resume shared by these tests and the unit tests in `src/`. |
| `.github/workflows/ci.yml` | CI on every push and pull request, one job per check. Clippy (warnings as errors) and `cargo test --locked` run on Linux, macOS and Windows, since each OS compiles its own platform-specific code; formatting, the library build without the `cli` feature, and `cargo doc` (warnings as errors) run on Linux only. Windows checkouts keep LF line endings. |
