use pdfium_render::prelude::*;
use std::fs;
use std::path::PathBuf;

static PDFIUM_LIB_BYTES: &[u8] = include_bytes!(env!("PDFIUM_SO_PATH"));
const PDFIUM_LIB_NAME: &str = env!("PDFIUM_LIB_NAME");
const PDFIUM_SHA256: &str = env!("PDFIUM_SHA256");

/// Platform-appropriate cache directory for the unpacked bundled PDFium binary.
/// Prefers user cache directories over `/tmp` to avoid `noexec` mounts on hardened Linux hosts.
fn cache_root() -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join("Library/Caches/ats-inspector");
    }

    #[cfg(target_os = "windows")]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("ats-inspector");
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(xdg).join("ats-inspector");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".cache/ats-inspector");
        }
    }

    std::env::temp_dir().join("ats-inspector")
}

pub fn library_path() -> PathBuf {
    let sha_prefix = &PDFIUM_SHA256[..PDFIUM_SHA256.len().min(16)];
    cache_root()
        .join(format!("pdfium-{sha_prefix}"))
        .join(PDFIUM_LIB_NAME)
}

fn ensure_bundled_library() -> Result<PathBuf, String> {
    let path = library_path();
    if path.exists() {
        return Ok(path);
    }

    let dir = path
        .parent()
        .ok_or_else(|| "invalid PDFium library path".to_string())?;
    fs::create_dir_all(dir).map_err(|e| format!("create PDFium cache directory: {e}"))?;

    let tmp = dir.join(format!("{PDFIUM_LIB_NAME}.tmp-{}", std::process::id()));
    fs::write(&tmp, PDFIUM_LIB_BYTES).map_err(|e| format!("write embedded PDFium: {e}"))?;
    if let Err(e) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        if !path.exists() {
            return Err(format!("install embedded PDFium: {e}"));
        }
    }
    Ok(path)
}

pub fn bind_pdfium() -> Result<Pdfium, String> {
    // Allow power users / packagers to override the bundled library explicitly.
    if let Some(custom) = std::env::var_os("PDFIUM_LIB_PATH").filter(|v| !v.is_empty()) {
        let custom_path = PathBuf::from(custom);
        let bindings = Pdfium::bind_to_library(&custom_path)
            .map_err(|e| format!("bind PDFIUM_LIB_PATH '{}': {e}", custom_path.display()))?;
        return Ok(Pdfium::new(bindings));
    }

    let path = ensure_bundled_library()?;
    let bindings = Pdfium::bind_to_library(&path).map_err(|e| format!("bind PDFium: {e}"))?;
    Ok(Pdfium::new(bindings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_path_uses_platform_library_name_and_sha_prefix() {
        let path = library_path();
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
}
