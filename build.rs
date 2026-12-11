use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use tar::Archive;

// Pin a release so builds are reproducible. Check the latest tag at
// https://github.com/bblanchon/pdfium-binaries/releases and update as needed.
const PDFIUM_RELEASE: &str = "chromium/7543";

struct PdfiumAsset {
    archive: &'static str,
    lib_rel: &'static str,
    lib_name: &'static str,
    /// Optional pinned SHA-256 of the unpacked shared library for integrity verification.
    expected_sha256: Option<&'static str>,
}

/// Returns archive & library metadata for the build target.
fn pdfium_asset() -> Result<PdfiumAsset, String> {
    let os = env::var("CARGO_CFG_TARGET_OS").map_err(|e| e.to_string())?;
    let arch = env::var("CARGO_CFG_TARGET_ARCH").map_err(|e| e.to_string())?;
    match (os.as_str(), arch.as_str()) {
        ("linux", "x86_64") => Ok(PdfiumAsset {
            archive: "pdfium-linux-x64.tgz",
            lib_rel: "lib/libpdfium.so",
            lib_name: "libpdfium.so",
            expected_sha256: None,
        }),
        ("linux", "aarch64") => Ok(PdfiumAsset {
            archive: "pdfium-linux-arm64.tgz",
            lib_rel: "lib/libpdfium.so",
            lib_name: "libpdfium.so",
            expected_sha256: None,
        }),
        ("linux", "arm") => Ok(PdfiumAsset {
            archive: "pdfium-linux-arm.tgz",
            lib_rel: "lib/libpdfium.so",
            lib_name: "libpdfium.so",
            expected_sha256: None,
        }),
        ("macos", "x86_64") => Ok(PdfiumAsset {
            archive: "pdfium-mac-x64.tgz",
            lib_rel: "lib/libpdfium.dylib",
            lib_name: "libpdfium.dylib",
            expected_sha256: None,
        }),
        ("macos", "aarch64") => Ok(PdfiumAsset {
            archive: "pdfium-mac-arm64.tgz",
            lib_rel: "lib/libpdfium.dylib",
            lib_name: "libpdfium.dylib",
            expected_sha256: Some(
                "858f0676a1ac5b666673fc6e56b4401f95907a3fc66fa4635d626097a04c205b",
            ),
        }),
        ("windows", "x86_64") => Ok(PdfiumAsset {
            archive: "pdfium-win-x64.tgz",
            lib_rel: "bin/pdfium.dll",
            lib_name: "pdfium.dll",
            expected_sha256: None,
        }),
        ("windows", "aarch64") => Ok(PdfiumAsset {
            archive: "pdfium-win-arm64.tgz",
            lib_rel: "bin/pdfium.dll",
            lib_name: "pdfium.dll",
            expected_sha256: None,
        }),
        _ => Err(format!("no PDFium binary available for {os}/{arch}")),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn main() {
    let asset = match pdfium_asset() {
        Ok(v) => v,
        Err(e) => panic!("build.rs: {e}"),
    };

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is not set"));
    let pdfium_dir = out_dir.join("pdfium");
    let library = pdfium_dir.join(asset.lib_rel);

    if !library.exists() {
        fs::create_dir_all(&pdfium_dir).expect("create PDFium output directory");
        let bytes = if let Ok(local_archive) = env::var("PDFIUM_ARCHIVE_PATH") {
            fs::read(&local_archive)
                .unwrap_or_else(|e| panic!("read PDFIUM_ARCHIVE_PATH '{local_archive}': {e}"))
        } else {
            let url = format!(
                "https://github.com/bblanchon/pdfium-binaries/releases/download/{PDFIUM_RELEASE}/{}",
                asset.archive
            );
            let response = ureq::get(&url)
                .call()
                .unwrap_or_else(|e| panic!("download PDFium from {url}: {e}"));
            let mut buf = Vec::new();
            response
                .into_reader()
                .read_to_end(&mut buf)
                .expect("read PDFium archive");
            buf
        };
        let mut archive = Archive::new(GzDecoder::new(bytes.as_slice()));
        archive.unpack(&pdfium_dir).expect("unpack PDFium archive");
    }

    if !library.exists() {
        panic!("PDFium archive did not contain {}", library.display());
    }

    let lib_bytes = fs::read(&library).expect("read unpacked PDFium library for checksum");
    let actual_sha = sha256_hex(&lib_bytes);

    let expected_sha = env::var("PDFIUM_EXPECTED_SHA256")
        .ok()
        .or_else(|| asset.expected_sha256.map(str::to_string));
    if let Some(expected) = expected_sha {
        if !actual_sha.eq_ignore_ascii_case(expected.trim()) {
            panic!(
                "PDFium SHA-256 mismatch for {}: expected {}, got {}",
                library.display(),
                expected.trim(),
                actual_sha
            );
        }
    }

    let library = fs::canonicalize(&library).unwrap_or(library);
    println!("cargo:rustc-env=PDFIUM_SO_PATH={}", library.display());
    println!("cargo:rustc-env=PDFIUM_LIB_NAME={}", asset.lib_name);
    println!("cargo:rustc-env=PDFIUM_SHA256={actual_sha}");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PDFIUM_ARCHIVE_PATH");
    println!("cargo:rerun-if-env-changed=PDFIUM_EXPECTED_SHA256");
}
