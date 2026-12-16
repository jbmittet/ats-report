//! Bundled PDFium: loading the shared library, and the PDFium extractor.

use pdfium_render::prelude::*;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::layout::{analyze_page_layout, TextBox};
use super::{ExtractedContent, ExtractedPage, Extraction, PdfExtractor};
use crate::models::ExtractorKind;

static PDFIUM_LIB_BYTES: &[u8] = include_bytes!(env!("PDFIUM_SO_PATH"));
const PDFIUM_LIB_NAME: &str = env!("PDFIUM_LIB_NAME");

/// Name prefix of the private per-run folders holding a copy of the library.
const RUN_FOLDER_PREFIX: &str = "ats-inspector-run-";

/// Leftover run folders older than this are deleted. Writing and loading the
/// copy takes milliseconds, so this never removes a copy another instance is
/// about to load; a copy that is still loaded (Windows) cannot be deleted anyway.
const STALE_AFTER: Duration = Duration::from_secs(60);

/// Where [`PdfiumExtractor`] loads the PDFium shared library from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfiumLibrary {
    /// The copy embedded in this binary. Each load writes it to a new folder
    /// inside `dir` that only the current user can open, loads it from there,
    /// and deletes it again.
    Bundled { dir: PathBuf },
    /// An existing PDFium shared library.
    Path(PathBuf),
}

impl PdfiumLibrary {
    /// `PDFIUM_LIB_PATH` if it is set, otherwise the bundled copy, written to
    /// the platform's cache directory. This is the only place the PDFium
    /// backend reads the process environment.
    pub fn from_env() -> Self {
        Self::from_vars(|key| std::env::var_os(key))
    }

    fn from_vars(var: impl Fn(&str) -> Option<OsString>) -> Self {
        // Allow power users / packagers to override the bundled library explicitly.
        if let Some(custom) = var("PDFIUM_LIB_PATH").filter(|v| !v.is_empty()) {
            return Self::Path(PathBuf::from(custom));
        }
        Self::Bundled {
            dir: bundled_dir(&var),
        }
    }
}

/// Directory for the private per-run copies of the bundled library.
///
/// Prefers user cache directories over `/tmp` to avoid `noexec` mounts on
/// hardened Linux hosts. The fallback is the temp directory itself, not a
/// subfolder that another user could create first: `/tmp` is sticky (nobody
/// else can rename or delete our folders) and macOS and Windows temp
/// directories are per user.
fn bundled_dir(var: &impl Fn(&str) -> Option<OsString>) -> PathBuf {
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

    std::env::temp_dir()
}

/// A copy of the library in a folder that this process created and that only
/// the current user can open. Nobody else can replace the file between writing
/// and loading it, so it needs no verification. Dropping it deletes the folder
/// (on Windows that fails while the library is loaded; a later run cleans up).
struct PrivateCopy {
    folder: PathBuf,
    file: PathBuf,
}

impl PrivateCopy {
    fn write(dir: &Path, file_name: &str, bytes: &[u8]) -> io::Result<Self> {
        let folder = create_private_folder(dir)?;
        let copy = Self {
            file: folder.join(file_name),
            folder,
        };
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&copy.file)?;
        file.write_all(bytes)?;
        Ok(copy)
    }
}

impl Drop for PrivateCopy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Create a new, uniquely named folder in `dir`. Creation fails if the name
/// already exists, so nobody can prepare the folder (or a symlink) in advance.
/// On Unix only the owner can open it (mode 0700).
fn create_private_folder(dir: &Path) -> io::Result<PathBuf> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    for _ in 0..16 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let folder = dir.join(format!(
            "{RUN_FOLDER_PREFIX}{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = fs::DirBuilder::new();
            builder.mode(0o700);
            builder
        };
        #[cfg(not(unix))]
        let builder = fs::DirBuilder::new();
        match builder.create(&folder) {
            Ok(()) => return Ok(folder),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not create a unique folder for the PDFium copy",
    ))
}

/// Delete leftover run folders (from Windows runs or crashes) and folders of the
/// earlier shared cache, once they are older than `max_age`. Failures are
/// ignored: a copy that is still loaded stays until a later run.
fn remove_stale_copies(dir: &Path, max_age: Duration) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with(RUN_FOLDER_PREFIX) || is_legacy_cache_folder(&name)) {
            continue;
        }
        // `DirEntry::metadata` does not follow symlinks.
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let stale = meta.is_dir()
            && meta
                .modified()
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age >= max_age);
        if stale {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Folders of the earlier shared cache: `pdfium-` and 16 hex digits of the checksum.
fn is_legacy_cache_folder(name: &str) -> bool {
    name.strip_prefix("pdfium-")
        .is_some_and(|rest| rest.len() == 16 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn bind_bundled(dir: &Path) -> Result<Pdfium, String> {
    fs::create_dir_all(dir)
        .map_err(|e| format!("create PDFium directory '{}': {e}", dir.display()))?;
    remove_stale_copies(dir, STALE_AFTER);
    let copy = PrivateCopy::write(dir, PDFIUM_LIB_NAME, PDFIUM_LIB_BYTES)
        .map_err(|e| format!("write embedded PDFium: {e}"))?;
    let bindings = Pdfium::bind_to_library(&copy.file).map_err(|e| format!("bind PDFium: {e}"))?;
    // The loaded library stays usable after its file is deleted.
    drop(copy);
    Ok(Pdfium::new(bindings))
}

fn bind(library: &PdfiumLibrary) -> Result<Pdfium, String> {
    match library {
        PdfiumLibrary::Path(path) => Pdfium::bind_to_library(path)
            .map(Pdfium::new)
            .map_err(|e| format!("bind PDFium library '{}': {e}", path.display())),
        PdfiumLibrary::Bundled { dir } => bind_bundled(dir),
    }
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

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ats-inspector-pdfium-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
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
                dir: std::env::temp_dir()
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
                dir: "/Users/someone/Library/Caches/ats-inspector".into()
            }
        );
    }

    #[test]
    fn a_private_copy_holds_the_bytes_and_is_deleted_when_dropped() {
        let dir = scratch_dir("copy");
        let copy = PrivateCopy::write(&dir, "libpdfium.test", b"library bytes").unwrap();
        assert_eq!(fs::read(&copy.file).unwrap(), b"library bytes");
        assert!(copy.folder.starts_with(&dir));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&copy.folder).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "folder mode {mode:o}");
        }
        drop(copy);
        assert!(entries(&dir).is_empty(), "{:?}", entries(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_copy_gets_its_own_folder() {
        let dir = scratch_dir("unique");
        let first = PrivateCopy::write(&dir, "lib", b"1").unwrap();
        let second = PrivateCopy::write(&dir, "lib", b"2").unwrap();
        assert_ne!(first.folder, second.folder);
        assert_eq!(fs::read(&first.file).unwrap(), b"1");
        drop((first, second));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_cleanup_removes_only_old_run_and_legacy_cache_folders() {
        let dir = scratch_dir("stale");
        for folder in [
            "ats-inspector-run-1-0-0",
            "pdfium-858f0676a1ac5b66",
            "pdfium-notes",
            "unrelated",
        ] {
            fs::create_dir(dir.join(folder)).unwrap();
        }
        fs::write(dir.join("ats-inspector-run-file"), "not a folder").unwrap();

        remove_stale_copies(&dir, Duration::from_secs(3600));
        assert_eq!(entries(&dir).len(), 5, "fresh folders are kept");

        remove_stale_copies(&dir, Duration::ZERO);
        assert_eq!(
            entries(&dir),
            vec!["ats-inspector-run-file", "pdfium-notes", "unrelated"]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_bundled_library_loads_and_leaves_nothing_behind() {
        let dir = scratch_dir("bind");
        let pdfium = bind(&PdfiumLibrary::Bundled { dir: dir.clone() });
        assert!(pdfium.is_ok(), "{:?}", pdfium.err());
        #[cfg(unix)]
        assert!(entries(&dir).is_empty(), "{:?}", entries(&dir));
        drop(pdfium);
        let _ = fs::remove_dir_all(&dir);
    }
}
