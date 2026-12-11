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

    subgraph AFTER["After: Library-First, Role-Agnostic Pipeline"]
        direction TB
        A_CLI["src/main.rs (thin CLI, Args::validate, NO_COLOR, ExitCode)"]
        A_LIB["src/lib.rs (inspect_file / analyze_extracted / InspectError)"]

        subgraph EXT["src/extract/ (PdfExtractor Trait Chain)"]
            A_PDFIUM["1. PdfiumExtractor (primary, SHA-256 verified, OS cache dir)"]
            A_LAY["src/extract/layout.rs (bounding-box columns, jumps, tiny text)"]
            A_FALL["2. LopdfFallbackExtractor -> 3. pdf-extract (only on PDFium failure)"]
            A_PDFIUM --> A_LAY
            A_PDFIUM -.->|fallback| A_FALL
        end

        A_DOC["ExtractedDocument (pages, PageLayout, images, encryption)"]
        A_MET["src/metrics.rs (DocumentMetrics computed once)"]

        subgraph CFG["Data-Driven Config (TOML)"]
            A_TOML["data/skills.toml (role-agnostic + --skills-file override)"]
            A_PROF["data/profiles.toml (opt-in --profile frontend/backend/data/devops)"]
        end

        A_PAR["Parsers (contact, sections, fixed DATE_RANGE_RE, AhoCorasick skills)"]
        A_JOB["src/job.rs (deduped against taxonomy skills + plural matching)"]
        A_CHK["src/checks.rs (typed Severity/PageStatus + geometric layout + alias tips)"]
        A_SCR["src/scoring.rs (typed breakdown, 0 floor, geometric layout scoring)"]
        A_OUT["Output: render_report (impl Write) | JSON | --text-only"]

        A_CLI --> A_LIB
        A_LIB --> EXT
        EXT --> A_DOC
        A_DOC --> A_MET
        A_DOC --> A_PAR
        A_TOML -.-> A_PAR
        A_PAR --> A_JOB
        A_MET --> A_CHK
        A_PAR --> A_CHK
        A_PROF -.-> A_CHK
        A_MET --> A_SCR
        A_PAR --> A_SCR
        A_JOB --> A_CHK
        A_CHK --> A_SCR
        A_SCR --> A_OUT
    end
```

## Module Overview

| Module / File | Responsibility |
|---|---|
| `build.rs` | Downloads (or loads via `PDFIUM_ARCHIVE_PATH`) the pinned PDFium binary, verifies its SHA-256 checksum, and exposes `PDFIUM_SO_PATH`, `PDFIUM_LIB_NAME`, and `PDFIUM_SHA256` at compile time. |
| `src/lib.rs` | Public library API (`inspect_file`, `analyze_extracted`, `InspectOptions`, `InspectError`) orchestrating the full pipeline. |
| `src/main.rs` & `src/cli.rs` | Thin CLI entrypoint, `clap` argument parsing, flag validation (`Args::validate`), `NO_COLOR`/`--no-color` handling, and `ExitCode` mapping. |
| `src/extract/` | Pluggable `PdfExtractor` chain: `PdfiumExtractor` (primary, with OS-specific cache unpacking and `PDFIUM_LIB_PATH` override) -> `LopdfFallbackExtractor` -> `pdf-extract`. |
| `src/extract/layout.rs` | Pure geometric layout analyzer over PDFium text segment bounding boxes (`estimated_columns`, `reading_order_jumps`, `tiny_text_segments`). |
| `src/models.rs` | Strongly-typed domain models (`Analysis`, `PageInfo`, `PageLayout`, `PageStatus`, `Severity`, `ExtractorKind`, `SkillsReport`, `JobMatch`, `Score`). |
| `src/metrics.rs` | Single-pass `DocumentMetrics` computed once from extracted pages/text and shared by `checks` and `scoring`. |
| `src/contact.rs`, `src/sections.rs`, `src/regexes.rs` | Contact extraction, normalized section header detection, and `LazyLock`-backed regexes. |
| `src/skills.rs` & `data/skills.toml` | Role-agnostic, single-pass `AhoCorasick` (`LeftmostLongest`) skill matcher loaded from TOML (overridable via `--skills-file`). |
| `src/profiles.rs` & `data/profiles.toml` | Opt-in role coverage profiles (`--profile general|frontend|backend|data|devops`). |
| `src/job.rs` | Job description skill overlap and non-skill keyword comparison (deduplicated against taxonomy skills with basic plural normalization). |
| `src/checks.rs` & `src/scoring.rs` | Findings generation and 0–100 ATS score calculation using precomputed `DocumentMetrics` and geometric layout signals. |
| `src/report.rs` | `Write`-generic human report renderer (`render_report`) alongside JSON and `--text-only` output modes. |
