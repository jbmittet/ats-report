//! Test support: generates tiny but real PDFs, so the CLI tests exercise the
//! actual extraction pipeline (PDFium included) instead of a mock.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// The lines of [`SAMPLE_RESUME_TEXT`], one PDF text line each.
pub fn sample_resume() -> Vec<&'static str> {
    SAMPLE_RESUME_TEXT.lines().collect()
}

/// A realistic, ATS-friendly resume, one line per PDF text line. The unit tests
/// in `src/` use the same file.
pub const SAMPLE_RESUME_TEXT: &str = include_str!("../fixtures/sample_resume.txt");

pub const TINY_RESUME: &[&str] = &["Jane Doe", "jane@example.com"];

fn unique_path(extension: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "ats-inspector-test-{}-{}.{}",
        std::process::id(),
        n,
        extension
    ))
}

/// Removes its file when the test ends.
pub struct TempFile {
    pub path: PathBuf,
}

impl TempFile {
    pub fn with_text(contents: &str, extension: &str) -> Self {
        let path = unique_path(extension);
        std::fs::write(&path, contents).expect("write temp file");
        Self { path }
    }

    pub fn empty_named(extension: &str) -> Self {
        let path = unique_path(extension);
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub struct TempPdf {
    pub path: PathBuf,
}

impl TempPdf {
    pub fn from_pages(pages: &[&[&str]]) -> Self {
        let path = unique_path("pdf");
        std::fs::write(&path, text_pdf(pages)).expect("write temp pdf");
        Self { path }
    }

    pub fn sample() -> Self {
        Self::from_pages(&[&sample_resume()])
    }

    pub fn tiny() -> Self {
        Self::from_pages(&[TINY_RESUME])
    }

    /// Generates a real 2-column PDF with distinct left & right X-columns sharing Y coordinates.
    pub fn two_column() -> Self {
        let path = unique_path("pdf");
        std::fs::write(&path, two_column_pdf()).expect("write two-column temp pdf");
        Self { path }
    }

    /// Generates a 1-page PDF with no text operators at all.
    pub fn empty_text() -> Self {
        Self::from_pages(&[&[]])
    }

    /// Generates a 2-page PDF where page 1 is a normal resume and page 2 is blank.
    pub fn multi_page_with_blank() -> Self {
        Self::from_pages(&[&sample_resume(), &[]])
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempPdf {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn escape_pdf_string(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)")
}

/// Builds a minimal, standards-compliant PDF with one text line per entry.
pub fn text_pdf(pages: &[&[&str]]) -> Vec<u8> {
    let contents: Vec<String> = pages
        .iter()
        .map(|lines| {
            lines
                .iter()
                .enumerate()
                .map(|(line_no, line)| text_op(12, 72, 760 - 16 * line_no as i32, line))
                .collect()
        })
        .collect();
    pdf_from_page_contents(&contents)
}

/// Builds a real 1-page PDF with two distinct vertical columns sharing Y coordinates.
pub fn two_column_pdf() -> Vec<u8> {
    let left_col = [
        "Jane Doe",
        "jane@example.com",
        "+1 555 010-9999",
        "SKILLS",
        "Rust, Python, Go",
        "Docker, Kubernetes",
        "PostgreSQL, Redis",
        "AWS, Terraform",
    ];
    let right_col = [
        "EXPERIENCE",
        "Senior Engineer at Acme Corp",
        "Jan 2020 - Present",
        "Led migration of backend services",
        "Improved latency across endpoints",
        "EDUCATION",
        "BSc Computer Science",
        "Sept 2014 - Jun 2017",
    ];

    let mut content = String::new();
    for (x, column) in [(40, left_col), (260, right_col)] {
        for (i, line) in column.iter().enumerate() {
            content.push_str(&text_op(11, x, 740 - 20 * i as i32, line));
        }
    }
    pdf_from_page_contents(&[content])
}

/// One Helvetica text-showing operation at (`x`, `y`).
fn text_op(size: u32, x: i32, y: i32, line: &str) -> String {
    format!(
        "BT /F1 {size} Tf {x} {y} Td ({}) Tj ET\n",
        escape_pdf_string(line)
    )
}

/// A PDF with one page per content stream, all sharing one Helvetica font.
/// Object 1 = catalog, 2 = pages, 3 = font, then page/content pairs.
fn pdf_from_page_contents(contents: &[String]) -> Vec<u8> {
    assert!(!contents.is_empty(), "a PDF needs at least one page");

    let mut objects: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut kids = String::new();

    for (index, content) in contents.iter().enumerate() {
        let page_id = 4 + 2 * index as u32;
        let content_id = page_id + 1;
        kids.push_str(&format!("{page_id} 0 R "));

        objects.push((
            page_id,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
                 /Resources << /Font << /F1 3 0 R >> >> /Contents {content_id} 0 R >>"
            )
            .into_bytes(),
        ));

        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.extend_from_slice(content.as_bytes());
        stream.extend_from_slice(b"endstream");
        objects.push((content_id, stream));
    }

    objects.push((1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()));
    objects.push((
        2,
        format!(
            "<< /Type /Pages /Kids [{kids}] /Count {} >>",
            contents.len()
        )
        .into_bytes(),
    ));
    objects.push((
        3,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ));
    serialize_pdf(objects)
}

/// Serialise numbered objects into a PDF file: header, objects, xref table, trailer.
fn serialize_pdf(mut objects: Vec<(u32, Vec<u8>)>) -> Vec<u8> {
    objects.sort_by_key(|(id, _)| *id);

    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    for (id, body) in &objects {
        offsets.push((*id, out.len()));
        out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }

    let startxref = out.len();
    let max_id = objects
        .iter()
        .map(|(id, _)| *id)
        .max()
        .expect("at least one object");

    out.extend_from_slice(format!("xref\n0 {}\n", max_id + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for id in 1..=max_id {
        let offset = offsets
            .iter()
            .find(|(object_id, _)| *object_id == id)
            .map(|(_, offset)| *offset)
            .unwrap_or(0);
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{startxref}\n%%EOF\n",
            max_id + 1
        )
        .as_bytes(),
    );

    out
}
