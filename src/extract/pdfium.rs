//! Bundled PDFium: installing and binding the shared library, and the PDFium extractor.

use pdfium_render::prelude::*;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use super::layout::{analyze_page_layout, TextBox};
use super::{ExtractedContent, ExtractedPage, Extraction, PdfExtractor};
use crate::models::ExtractorKind;

static PDFIUM_LIB_BYTES: &[u8] = include_bytes!(env!("PDFIUM_SO_PATH"));
const PDFIUM_LIB_NAME: &str = env!("PDFIUM_LIB_NAME");
const PDFIUM_SHA256: &str = env!("PDFIUM_SHA256");

/// Where [`PdfiumExtractor`] loads the PDFium shared library from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfiumLibrary {
    /// The copy embedded in this binary, installed (and verified) under `cache_dir`.
    Bundled { cache_dir: PathBuf },
    /// An existing PDFium shared library.
    Path(PathBuf),
}

impl PdfiumLibrary {
    /// `PDFIUM_LIB_PATH` if it is set, otherwise the bundled copy in the
    /// platform's cache directory. This is the only place the PDFium backend
    /// reads the process environment.
    pub fn from_env() -> Self {
        Self::from_vars(|key| std::env::var_os(key))
    }

    fn from_vars(var: impl Fn(&str) -> Option<OsString>) -> Self {
        // Allow power users / packagers to override the bundled library explicitly.
        if let Some(custom) = var("PDFIUM_LIB_PATH").filter(|v| !v.is_empty()) {
            return Self::Path(PathBuf::from(custom));
        }
        Self::Bundled {
            cache_dir: cache_root(&var),
        }
    }
}

/// Platform-appropriate cache directory for the unpacked bundled PDFium binary.
/// Prefers user cache directories over `/tmp` to avoid `noexec` mounts on hardened Linux hosts.
fn cache_root(var: &impl Fn(&str) -> Option<OsString>) -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(home) = var("HOME") {
        return PathBuf::from(home).join("Library/Caches/ats-inspector");
    }

    #[cfg(target_os = "windows")]
    if let Some(local) = var("LOCALAPPDATA") {
        return PathBuf::from(local).join("ats-inspector");
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if let Some(xdg) = var("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(xdg).join("ats-inspector");
        }
        if let Some(home) = var("HOME") {
            return PathBuf::from(home).join(".cache/ats-inspector");
        }
    }

    std::env::temp_dir().join("ats-inspector")
}

/// Path of the bundled library inside `cache_dir`, versioned by its checksum.
fn bundled_library_path(cache_dir: &Path) -> PathBuf {
    let sha_prefix = &PDFIUM_SHA256[..PDFIUM_SHA256.len().min(16)];
    cache_dir
        .join(format!("pdfium-{sha_prefix}"))
        .join(PDFIUM_LIB_NAME)
}

/// Make sure the file at `path` holds exactly `bytes`.
///
/// An existing file is trusted only if it matches byte for byte, so a truncated or
/// replaced library is rewritten instead of being loaded. A new copy is written to a
/// temporary name, flushed to disk, and renamed into place, so neither a crash nor a
/// concurrent process can leave a partial library under the final name.
fn install_verified(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if is_intact(path, bytes) {
        return Ok(());
    }

    let dir = path
        .parent()
        .ok_or_else(|| "invalid PDFium library path".to_string())?;
    let file_name = path
        .file_name()
        .ok_or_else(|| "invalid PDFium library path".to_string())?;
    fs::create_dir_all(dir).map_err(|e| format!("create PDFium cache directory: {e}"))?;

    let tmp = dir.join(format!(
        "{}.tmp-{}",
        file_name.to_string_lossy(),
        std::process::id()
    ));
    if let Err(e) = write_synced(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("write embedded PDFium: {e}"));
    }

    // Windows cannot rename over an existing (here: corrupt) file.
    #[cfg(windows)]
    let _ = fs::remove_file(path);

    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        // Another process may have installed an intact copy at the same moment.
        if !is_intact(path, bytes) {
            return Err(format!("install embedded PDFium: {e}"));
        }
    }
    sync_dir(dir);
    Ok(())
}

fn is_intact(path: &Path, bytes: &[u8]) -> bool {
    fs::metadata(path).is_ok_and(|m| m.len() == bytes.len() as u64)
        && fs::read(path).is_ok_and(|on_disk| on_disk == bytes)
}

fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Persist the rename itself (the directory entry) where the platform allows it.
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

fn bind(library: &PdfiumLibrary) -> Result<Pdfium, String> {
    let bindings = match library {
        PdfiumLibrary::Path(path) => Pdfium::bind_to_library(path)
            .map_err(|e| format!("bind PDFium library '{}': {e}", path.display()))?,
        PdfiumLibrary::Bundled { cache_dir } => {
            let path = bundled_library_path(cache_dir);
            install_verified(&path, PDFIUM_LIB_BYTES)?;
            Pdfium::bind_to_library(&path).map_err(|e| format!("bind PDFium: {e}"))?
        }
    };
    Ok(Pdfium::new(bindings))
}

/// Primary extractor backed by PDFium (provides text, images, encryption, and bounding boxes).
#[derive(Debug, Clone)]
pub struct PdfiumExtractor {
    library: PdfiumLibrary,
}

impl PdfiumExtractor {
    pub fn new(library: PdfiumLibrary) -> Self {
        Self { library }
    }

    /// Configured from the environment; see [`PdfiumLibrary::from_env`].
    pub fn from_env() -> Self {
        Self::new(PdfiumLibrary::from_env())
    }
}

impl PdfExtractor for PdfiumExtractor {
    fn kind(&self) -> ExtractorKind {
        ExtractorKind::Pdfium
    }

    fn extract_file(&self, path: &Path) -> Result<Extraction, String> {
        let pdfium = bind(&self.library)?;
        let document = pdfium
            .load_pdf_from_file(path, None)
            .map_err(|e| format!("load with PDFium: {e}"))?;

        let encrypted = !matches!(
            document.permissions().security_handler_revision(),
            Ok(PdfSecurityHandlerRevision::Unprotected)
        );

        let mut pages = Vec::new();
        for page in document.pages().iter() {
            let page_text = page
                .text()
                .map_err(|e| format!("extract PDFium page text: {e}"))?;
            let text = page_text.all();

            let boxes: Vec<TextBox> = page_text
                .segments()
                .iter()
                .map(|seg| {
                    let b = seg.bounds();
                    TextBox {
                        left: b.left().value,
                        right: b.right().value,
                        bottom: b.bottom().value,
                        top: b.top().value,
                        text: seg.text(),
                    }
                })
                .collect();
            let page_layout = analyze_page_layout(&boxes);

            let image_count = page
                .objects()
                .iter()
                .filter(|object| object.object_type() == PdfPageObjectType::Image)
                .count();

            pages.push(ExtractedPage {
                text,
                images: image_count,
                layout: Some(page_layout),
            });
        }

        Ok(Extraction {
            encrypted,
            content: ExtractedContent::Pages(pages),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let pairs: Vec<(String, OsString)> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        move |key| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    #[test]
    fn pdfium_lib_path_selects_an_existing_library() {
        let library = PdfiumLibrary::from_vars(vars(&[("PDFIUM_LIB_PATH", "/opt/libpdfium.so")]));
        assert_eq!(library, PdfiumLibrary::Path("/opt/libpdfium.so".into()));
    }

    #[test]
    fn without_variables_the_bundled_copy_goes_to_the_temp_dir() {
        let library = PdfiumLibrary::from_vars(vars(&[("PDFIUM_LIB_PATH", "")]));
        assert_eq!(
            library,
            PdfiumLibrary::Bundled {
                cache_dir: std::env::temp_dir().join("ats-inspector")
            }
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_bundled_copy_goes_to_the_user_cache() {
        let library = PdfiumLibrary::from_vars(vars(&[("HOME", "/Users/someone")]));
        assert_eq!(
            library,
            PdfiumLibrary::Bundled {
                cache_dir: "/Users/someone/Library/Caches/ats-inspector".into()
            }
        );
    }

    #[test]
    fn library_path_uses_platform_library_name_and_sha_prefix() {
        let path = bundled_library_path(Path::new("cache"));
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some(PDFIUM_LIB_NAME)
        );
        let parent = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("");
        assert!(parent.starts_with("pdfium-"), "parent was {parent}");
    }

    fn scratch_path(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("ats-inspector-pdfium-test-{}", std::process::id()))
            .join(name)
    }

    #[test]
    fn install_verified_writes_a_missing_library() {
        let path = scratch_path("missing.bin");
        let _ = fs::remove_file(&path);
        install_verified(&path, b"library bytes").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"library bytes");
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn install_verified_rewrites_truncated_or_tampered_libraries() {
        for (name, stale) in [
            ("truncated.bin", &b"library"[..]),
            ("tampered.bin", &b"LIBRARY BYTES"[..]),
        ] {
            let path = scratch_path(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, stale).unwrap();
            assert!(!is_intact(&path, b"library bytes"));
            install_verified(&path, b"library bytes").unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"library bytes", "{name}");
            let _ = fs::remove_file(&path);
        }
    }

    #[test]
    fn install_verified_leaves_no_temporary_files_behind() {
        let path = scratch_path("clean.bin");
        let _ = fs::remove_file(&path);
        install_verified(&path, b"library bytes").unwrap();
        let leftovers: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("clean.bin.tmp-")
            })
            .collect();
        assert!(leftovers.is_empty());
        let _ = fs::remove_file(&path);
    }
}
