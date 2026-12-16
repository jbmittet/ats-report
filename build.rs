use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use tar::Archive;

// Pin a release so builds are reproducible. Check the latest tag at
// https://github.com/bblanchon/pdfium-binaries/releases and update as needed.
//
// When changing the release, update every `sha256` below: download each archive
// from the release, check it against the SHA-256 digest GitHub lists for the
// asset, and hash the shared library inside it (`lib_rel`). Until then, builds
// fail with a checksum mismatch instead of using an unverified library.
const PDFIUM_RELEASE: &str = "chromium/7543";

struct PdfiumAsset {
    archive: &'static str,
    lib_rel: &'static str,
    lib_name: &'static str,
    /// Pinned SHA-256 of the unpacked shared library (`lib_rel`) in this release.
    sha256: &'static str,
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
            sha256: "2383a414050dd21ae5300b119ad8a72360ef92cff820b4c685c047dc272c2794",
        }),
        ("linux", "aarch64") => Ok(PdfiumAsset {
            archive: "pdfium-linux-arm64.tgz",
            lib_rel: "lib/libpdfium.so",
            lib_name: "libpdfium.so",
            sha256: "deab139b06cba02552d0d695eb4789600da41a2df9d9176f3ec5ce477bff53a8",
        }),
        ("linux", "arm") => Ok(PdfiumAsset {
            archive: "pdfium-linux-arm.tgz",
            lib_rel: "lib/libpdfium.so",
            lib_name: "libpdfium.so",
            sha256: "bb857d7f42c2bb1a3d48939fe6d41a5077abbb4ff662b66c4ea8390ef19b9ca5",
        }),
        ("macos", "x86_64") => Ok(PdfiumAsset {
            archive: "pdfium-mac-x64.tgz",
            lib_rel: "lib/libpdfium.dylib",
            lib_name: "libpdfium.dylib",
            sha256: "c4ae7ca1583e04449d07f1985ce258a3f935583279fd46fa89f528106301b929",
        }),
        ("macos", "aarch64") => Ok(PdfiumAsset {
            archive: "pdfium-mac-arm64.tgz",
            lib_rel: "lib/libpdfium.dylib",
            lib_name: "libpdfium.dylib",
            sha256: "858f0676a1ac5b666673fc6e56b4401f95907a3fc66fa4635d626097a04c205b",
        }),
        ("windows", "x86_64") => Ok(PdfiumAsset {
            archive: "pdfium-win-x64.tgz",
            lib_rel: "bin/pdfium.dll",
            lib_name: "pdfium.dll",
            sha256: "6b963c2be9cacbaa0c0c7f4bf6d20d2fd16729ebdaa9989978b0f7b119c1c1cb",
        }),
        ("windows", "aarch64") => Ok(PdfiumAsset {
            archive: "pdfium-win-arm64.tgz",
            lib_rel: "bin/pdfium.dll",
            lib_name: "pdfium.dll",
            sha256: "368986d82c11a22e0c53728873899cf864dbd7b32a42214a660ac30fe8ba37f4",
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
        // Unpack into a staging directory and move it into place only once complete,
        // so an interrupted build never leaves a partial library under `pdfium_dir`
        // (which later builds would otherwise trust because the file exists).
        let staging = out_dir.join("pdfium.partial");
        let _ = fs::remove_dir_all(&staging);
        fs::create_dir_all(&staging).expect("create PDFium staging directory");
        Archive::new(GzDecoder::new(bytes.as_slice()))
            .unpack(&staging)
            .expect("unpack PDFium archive");
        if !staging.join(asset.lib_rel).exists() {
            panic!("PDFium archive did not contain {}", asset.lib_rel);
        }
        let _ = fs::remove_dir_all(&pdfium_dir);
        fs::rename(&staging, &pdfium_dir).expect("move unpacked PDFium into place");
    }

    if !library.exists() {
        panic!("PDFium archive did not contain {}", library.display());
    }

    let lib_bytes = fs::read(&library).expect("read unpacked PDFium library for checksum");
    let actual_sha = sha256_hex(&lib_bytes);

    // `PDFIUM_EXPECTED_SHA256` replaces the pin, e.g. for a `PDFIUM_ARCHIVE_PATH`
    // archive from another release.
    let expected_sha =
        env::var("PDFIUM_EXPECTED_SHA256").unwrap_or_else(|_| asset.sha256.to_string());
    if !actual_sha.eq_ignore_ascii_case(expected_sha.trim()) {
        panic!(
            "PDFium SHA-256 mismatch for {}: expected {}, got {}",
            library.display(),
            expected_sha.trim(),
            actual_sha
        );
    }

    let library = fs::canonicalize(&library).unwrap_or(library);
    println!("cargo:rustc-env=PDFIUM_SO_PATH={}", library.display());
    println!("cargo:rustc-env=PDFIUM_LIB_NAME={}", asset.lib_name);
    println!("cargo:rustc-env=PDFIUM_SHA256={actual_sha}");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PDFIUM_ARCHIVE_PATH");
    println!("cargo:rerun-if-env-changed=PDFIUM_EXPECTED_SHA256");
}
