use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use yadori_manifest::{Manifest, ManifestError, ManifestWarning};
use zeroize::Zeroizing;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const MANIFEST_FILE: &str = "manifest.json";
pub const SIGNATURE_FILE: &str = "SIGNATURE";
pub const ICON_FILE: &str = "icon.png";
pub const README_FILE: &str = "README.md";

pub const MAX_ARCHIVE_FILES: usize = 64;
pub const MAX_ARCHIVE_BYTES: usize = 55 * 1024 * 1024;
pub const MAX_TOTAL_UNCOMPRESSED_BYTES: usize = 50 * 1024 * 1024;
pub const MAX_ICON_BYTES: usize = 1024 * 1024;
pub const MAX_ICON_DIM: u32 = 256;
pub const ZIP_BOMB_THRESHOLD_BYTES: u64 = 1024 * 1024;
pub const MAX_COMPRESSION_RATIO: u64 = 100;
pub const SIGNATURE_ALG_ED25519: &str = "ed25519";

const WASM_MAGIC: &[u8; 4] = b"\0asm";
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Error)]
pub enum PackageError {
    #[error("archive exceeds maximum size of {MAX_ARCHIVE_BYTES} bytes")]
    ArchiveTooLarge,
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("archive contains more than {MAX_ARCHIVE_FILES} files")]
    TooManyFiles,
    #[error("expanded archive exceeds {MAX_TOTAL_UNCOMPRESSED_BYTES} bytes")]
    ExpandedTooLarge,
    #[error("potential zip bomb detected for '{0}'")]
    ZipBomb(String),
    #[error("unsafe entry path '{0}'")]
    UnsafePath(String),
    #[error("duplicate archive entry '{0}'")]
    DuplicateEntry(String),
    #[error("symbolic link forbidden: '{0}'")]
    SymlinkForbidden(String),
    #[error("missing required file '{0}'")]
    MissingFile(String),
    #[error("invalid manifest: {0}")]
    Manifest(#[from] ManifestError),
    #[error("entrypoint '{0}' does not start with WASM magic bytes")]
    InvalidWasmMagic(String),
    #[error("invalid icon.png: {0}")]
    InvalidIcon(&'static str),
    #[error("README.md is not valid UTF-8")]
    InvalidReadmeUtf8,
    #[error("package signature is required")]
    SignatureRequired,
    #[error("invalid SIGNATURE document: {0}")]
    InvalidSignatureDoc(String),
    #[error("signature verification failed: {0}")]
    SignatureVerification(String),
    #[error("file hash mismatch for '{0}'")]
    HashMismatch(String),
    #[error("SIGNATURE files_sha256 mismatch: missing={missing:?}, unlisted={unlisted:?}")]
    SignedFileSetMismatch {
        missing: Vec<String>,
        unlisted: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationMode {
    RequireSignature,
    AllowUnsignedDev,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureDocument {
    pub alg: String,
    pub public_key: String,
    pub files_sha256: BTreeMap<String, String>,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TofuStatus {
    FirstInstall,
    SamePublisher,
    PublisherChanged { previous: String, new: String },
}

pub fn check_tofu(existing_key: Option<&str>, new_key: &str) -> TofuStatus {
    match existing_key {
        None => TofuStatus::FirstInstall,
        Some(prev) if prev == new_key => TofuStatus::SamePublisher,
        Some(prev) => TofuStatus::PublisherChanged {
            previous: prev.to_string(),
            new: new_key.to_string(),
        },
    }
}

pub struct SigningKeyPair {
    key: SigningKey,
}

impl SigningKeyPair {
    pub fn generate() -> Self {
        let mut bytes = Zeroizing::new([0u8; 32]);
        rand::fill(bytes.as_mut());
        Self::from_secret_bytes(*bytes)
    }

    pub fn from_secret_bytes(bytes: [u8; 32]) -> Self {
        Self {
            key: SigningKey::from_bytes(&bytes),
        }
    }

    pub fn to_secret_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.key.to_bytes())
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }

    pub fn public_key_base64(&self) -> String {
        BASE64.encode(self.public_key_bytes())
    }

    pub fn fingerprint_sha256(&self) -> String {
        sha256_hex(&self.public_key_bytes())
    }

    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.key.sign(message).to_bytes()
    }
}

#[derive(Debug, Clone)]
pub struct VerifiedPackage {
    pub manifest: Manifest,
    pub warnings: Vec<ManifestWarning>,
    pub wasm_bytes: Vec<u8>,
    pub wasm_sha256: String,
    pub publisher_key: Option<String>,
    pub publisher_fingerprint: Option<String>,
    pub icon_png: Option<Vec<u8>>,
    pub readme_md: Option<String>,
    pub files: BTreeMap<String, Vec<u8>>,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Canonical signing payload: JSON array of `[name, sha256_hex]` sorted ascending by file name.
pub fn canonical_signing_payload(
    files_sha256: &BTreeMap<String, String>,
) -> Result<Vec<u8>, PackageError> {
    let pairs: Vec<(&str, &str)> = files_sha256
        .iter()
        .map(|(name, hash)| (name.as_str(), hash.as_str()))
        .collect();
    serde_json::to_vec(&pairs).map_err(|e| PackageError::InvalidSignatureDoc(e.to_string()))
}

pub fn pack_package(
    files: &BTreeMap<String, Vec<u8>>,
    signer: Option<&SigningKeyPair>,
) -> Result<Vec<u8>, PackageError> {
    if files.contains_key(SIGNATURE_FILE) {
        return Err(PackageError::DuplicateEntry(SIGNATURE_FILE.to_string()));
    }
    let expected_count = files.len() + usize::from(signer.is_some());
    if expected_count > MAX_ARCHIVE_FILES {
        return Err(PackageError::TooManyFiles);
    }

    let mut total = 0usize;
    for (name, content) in files {
        validate_entry_path(name)?;
        total = total
            .checked_add(content.len())
            .ok_or(PackageError::ExpandedTooLarge)?;
        if total > MAX_TOTAL_UNCOMPRESSED_BYTES {
            return Err(PackageError::ExpandedTooLarge);
        }
    }

    let manifest_bytes = files
        .get(MANIFEST_FILE)
        .ok_or_else(|| PackageError::MissingFile(MANIFEST_FILE.to_string()))?;
    let manifest_str = std::str::from_utf8(manifest_bytes)
        .map_err(|e| PackageError::Manifest(ManifestError::Parse(e.to_string())))?;
    let (manifest, _) = Manifest::parse_and_validate(manifest_str)?;

    let wasm_bytes = files
        .get(&manifest.runtime.entrypoint)
        .ok_or_else(|| PackageError::MissingFile(manifest.runtime.entrypoint.clone()))?;
    if !wasm_bytes.starts_with(WASM_MAGIC) {
        return Err(PackageError::InvalidWasmMagic(
            manifest.runtime.entrypoint.clone(),
        ));
    }
    if let Some(icon) = files.get(ICON_FILE) {
        validate_icon_png(icon)?;
    }
    if let Some(readme) = files.get(README_FILE)
        && std::str::from_utf8(readme).is_err()
    {
        return Err(PackageError::InvalidReadmeUtf8);
    }

    let mut all_entries: BTreeMap<String, Vec<u8>> = files.clone();
    if let Some(signer) = signer {
        let mut files_sha256 = BTreeMap::new();
        for (name, content) in files {
            files_sha256.insert(name.clone(), sha256_hex(content));
        }
        let payload = canonical_signing_payload(&files_sha256)?;
        let sig = signer.sign(&payload);
        let doc = SignatureDocument {
            alg: SIGNATURE_ALG_ED25519.to_string(),
            public_key: signer.public_key_base64(),
            files_sha256,
            signature: BASE64.encode(sig),
        };
        let sig_bytes = serde_json::to_vec_pretty(&doc)
            .map_err(|e| PackageError::InvalidSignatureDoc(e.to_string()))?;
        all_entries.insert(SIGNATURE_FILE.to_string(), sig_bytes);
    }

    let mut buf = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut buf);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, content) in &all_entries {
            writer.start_file(name, options)?;
            writer.write_all(content)?;
        }
        writer.finish()?;
    }
    Ok(buf.into_inner())
}

pub fn read_and_verify_package(
    archive_bytes: &[u8],
    mode: VerificationMode,
) -> Result<VerifiedPackage, PackageError> {
    if archive_bytes.len() > MAX_ARCHIVE_BYTES {
        return Err(PackageError::ArchiveTooLarge);
    }

    let mut archive = ZipArchive::new(Cursor::new(archive_bytes))?;
    if archive.len() > MAX_ARCHIVE_FILES {
        return Err(PackageError::TooManyFiles);
    }

    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut total_uncompressed: usize = 0;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let name = entry.name()?.into_owned();

        if entry
            .unix_mode()
            .is_some_and(|mode| (mode & 0o170000) == 0o120000)
        {
            return Err(PackageError::SymlinkForbidden(name));
        }
        if entry.is_dir() {
            return Err(PackageError::UnsafePath(name));
        }
        validate_entry_path(&name)?;
        if files.contains_key(&name) {
            return Err(PackageError::DuplicateEntry(name));
        }

        let compressed_size = entry.compressed_size();
        let remaining = MAX_TOTAL_UNCOMPRESSED_BYTES.saturating_sub(total_uncompressed);
        let mut data = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if data.len() + n > remaining {
                return Err(PackageError::ExpandedTooLarge);
            }
            data.extend_from_slice(&buf[..n]);
            let actual = data.len() as u64;
            if actual > ZIP_BOMB_THRESHOLD_BYTES
                && (compressed_size == 0
                    || actual > compressed_size.saturating_mul(MAX_COMPRESSION_RATIO))
            {
                return Err(PackageError::ZipBomb(name));
            }
        }
        total_uncompressed += data.len();
        files.insert(name, data);
    }

    let sig_bytes = files.remove(SIGNATURE_FILE);
    let (publisher_key, publisher_fingerprint) = match sig_bytes {
        Some(bytes) => {
            let (pk, fp) = verify_signature(&files, &bytes)?;
            (Some(pk), Some(fp))
        }
        None => match mode {
            VerificationMode::RequireSignature => return Err(PackageError::SignatureRequired),
            VerificationMode::AllowUnsignedDev => (None, None),
        },
    };

    let manifest_bytes = files
        .get(MANIFEST_FILE)
        .ok_or_else(|| PackageError::MissingFile(MANIFEST_FILE.to_string()))?;
    let manifest_str = std::str::from_utf8(manifest_bytes)
        .map_err(|e| PackageError::Manifest(ManifestError::Parse(e.to_string())))?;
    let (manifest, warnings) = Manifest::parse_and_validate(manifest_str)?;

    let wasm_bytes = files
        .get(&manifest.runtime.entrypoint)
        .ok_or_else(|| PackageError::MissingFile(manifest.runtime.entrypoint.clone()))?
        .clone();
    if !wasm_bytes.starts_with(WASM_MAGIC) {
        return Err(PackageError::InvalidWasmMagic(
            manifest.runtime.entrypoint.clone(),
        ));
    }
    let wasm_sha256 = sha256_hex(&wasm_bytes);

    let icon_png = if let Some(icon) = files.get(ICON_FILE) {
        validate_icon_png(icon)?;
        Some(icon.clone())
    } else {
        None
    };

    let readme_md = if let Some(readme) = files.get(README_FILE) {
        Some(
            std::str::from_utf8(readme)
                .map_err(|_| PackageError::InvalidReadmeUtf8)?
                .to_string(),
        )
    } else {
        None
    };

    Ok(VerifiedPackage {
        manifest,
        warnings,
        wasm_bytes,
        wasm_sha256,
        publisher_key,
        publisher_fingerprint,
        icon_png,
        readme_md,
        files,
    })
}

fn validate_entry_path(name: &str) -> Result<(), PackageError> {
    if name.is_empty()
        || name.starts_with('/')
        || name.ends_with('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return Err(PackageError::UnsafePath(name.to_string()));
    }
    // Reject Windows drive prefixes like "C:foo"
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(PackageError::UnsafePath(name.to_string()));
    }
    for comp in Path::new(name).components() {
        match comp {
            Component::Normal(_) => {}
            _ => return Err(PackageError::UnsafePath(name.to_string())),
        }
    }
    Ok(())
}

fn validate_icon_png(bytes: &[u8]) -> Result<(), PackageError> {
    if bytes.len() > MAX_ICON_BYTES {
        return Err(PackageError::InvalidIcon("exceeds 1 MiB"));
    }
    // 8-byte PNG signature + 4-byte length + 4-byte "IHDR" + 4-byte width + 4-byte height
    if bytes.len() < 24 || &bytes[..8] != PNG_MAGIC {
        return Err(PackageError::InvalidIcon("missing PNG signature"));
    }
    let chunk_len = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if chunk_len != 13 || &bytes[12..16] != b"IHDR" {
        return Err(PackageError::InvalidIcon("invalid IHDR chunk"));
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width == 0 || height == 0 || width > MAX_ICON_DIM || height > MAX_ICON_DIM {
        return Err(PackageError::InvalidIcon("dimensions must be 1..=256 px"));
    }
    Ok(())
}

fn verify_signature(
    files: &BTreeMap<String, Vec<u8>>,
    sig_bytes: &[u8],
) -> Result<(String, String), PackageError> {
    let doc: SignatureDocument = serde_json::from_slice(sig_bytes)
        .map_err(|e| PackageError::InvalidSignatureDoc(e.to_string()))?;
    if doc.alg != SIGNATURE_ALG_ED25519 {
        return Err(PackageError::InvalidSignatureDoc(format!(
            "unsupported alg '{}'",
            doc.alg
        )));
    }

    let missing: Vec<String> = doc
        .files_sha256
        .keys()
        .filter(|k| !files.contains_key(*k))
        .cloned()
        .collect();
    let unlisted: Vec<String> = files
        .keys()
        .filter(|k| !doc.files_sha256.contains_key(*k))
        .cloned()
        .collect();
    if !missing.is_empty() || !unlisted.is_empty() {
        return Err(PackageError::SignedFileSetMismatch { missing, unlisted });
    }

    for (name, expected_hash) in &doc.files_sha256 {
        let actual_hash = sha256_hex(&files[name]);
        if !actual_hash.eq_ignore_ascii_case(expected_hash) || actual_hash != *expected_hash {
            return Err(PackageError::HashMismatch(name.clone()));
        }
    }

    let pk_vec = BASE64
        .decode(&doc.public_key)
        .map_err(|e| PackageError::InvalidSignatureDoc(format!("bad public_key base64: {e}")))?;
    let pk_arr: [u8; 32] = pk_vec
        .try_into()
        .map_err(|_| PackageError::InvalidSignatureDoc("public_key must be 32 bytes".into()))?;
    let verifying_key = VerifyingKey::from_bytes(&pk_arr)
        .map_err(|e| PackageError::SignatureVerification(e.to_string()))?;

    let sig_vec = BASE64
        .decode(&doc.signature)
        .map_err(|e| PackageError::InvalidSignatureDoc(format!("bad signature base64: {e}")))?;
    let sig_arr: [u8; 64] = sig_vec
        .try_into()
        .map_err(|_| PackageError::InvalidSignatureDoc("signature must be 64 bytes".into()))?;
    let signature = Signature::from_bytes(&sig_arr);

    let payload = canonical_signing_payload(&doc.files_sha256)?;
    verifying_key
        .verify_strict(&payload, &signature)
        .map_err(|e| PackageError::SignatureVerification(e.to_string()))?;

    Ok((doc.public_key, sha256_hex(&pk_arr)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn minimal_manifest() -> Vec<u8> {
        json!({
            "schema_version": 1,
            "id": "hello",
            "name": "Hello",
            "version": "0.1.0",
            "description": "Minimal test plugin",
            "runtime": {
                "kind": "wasm-component",
                "world": "yadori:plugin/plugin@0.1.0",
                "entrypoint": "plugin.wasm"
            },
            "tools": [
                {
                    "name": "greet",
                    "annotations": { "readOnlyHint": true },
                    "default_policy": "allow"
                }
            ]
        })
        .to_string()
        .into_bytes()
    }

    fn minimal_wasm() -> Vec<u8> {
        b"\0asm\x0d\x00\x01\x00".to_vec()
    }

    fn png_with_dims(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(PNG_MAGIC);
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(b"IHDR");
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&[8, 6, 0, 0, 0]);
        out
    }

    fn sample_files() -> BTreeMap<String, Vec<u8>> {
        BTreeMap::from([
            (MANIFEST_FILE.to_string(), minimal_manifest()),
            ("plugin.wasm".to_string(), minimal_wasm()),
            (ICON_FILE.to_string(), png_with_dims(128, 128)),
            (README_FILE.to_string(), b"# Hello\n".to_vec()),
        ])
    }

    fn raw_zip(entries: Vec<(&str, Vec<u8>, Option<u32>)>) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut w = ZipWriter::new(&mut buf);
            for (name, data, mode) in entries {
                let mut opts =
                    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
                if let Some(m) = mode {
                    opts = opts.unix_permissions(m);
                }
                w.start_file(name, opts).unwrap();
                w.write_all(&data).unwrap();
            }
            w.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn signed_package_roundtrip_and_tofu() {
        let kp = SigningKeyPair::generate();
        let pkg_bytes = pack_package(&sample_files(), Some(&kp)).unwrap();
        let verified =
            read_and_verify_package(&pkg_bytes, VerificationMode::RequireSignature).unwrap();
        assert_eq!(verified.manifest.id, "hello");
        assert_eq!(
            verified.publisher_key.as_deref(),
            Some(kp.public_key_base64().as_str())
        );
        assert_eq!(
            verified.publisher_fingerprint.as_deref(),
            Some(kp.fingerprint_sha256().as_str())
        );
        assert_eq!(verified.readme_md.as_deref(), Some("# Hello\n"));
        assert!(verified.icon_png.is_some());

        let pk = verified.publisher_key.as_deref().unwrap();
        assert_eq!(check_tofu(None, pk), TofuStatus::FirstInstall);
        assert_eq!(check_tofu(Some(pk), pk), TofuStatus::SamePublisher);
        assert_eq!(
            check_tofu(Some("other"), pk),
            TofuStatus::PublisherChanged {
                previous: "other".into(),
                new: pk.into(),
            }
        );
    }

    #[test]
    fn unsigned_rejected_by_default_allowed_in_dev() {
        let pkg_bytes = pack_package(&sample_files(), None).unwrap();
        assert!(matches!(
            read_and_verify_package(&pkg_bytes, VerificationMode::RequireSignature),
            Err(PackageError::SignatureRequired)
        ));
        let verified =
            read_and_verify_package(&pkg_bytes, VerificationMode::AllowUnsignedDev).unwrap();
        assert!(verified.publisher_key.is_none());
    }

    #[test]
    fn tampered_file_and_forged_signature_rejected() {
        let kp = SigningKeyPair::generate();
        let pkg_bytes = pack_package(&sample_files(), Some(&kp)).unwrap();
        let mut archive = ZipArchive::new(Cursor::new(&pkg_bytes)).unwrap();
        let mut entries = Vec::new();
        for i in 0..archive.len() {
            let mut e = archive.by_index(i).unwrap();
            let name = e.name().unwrap().into_owned();
            let mut data = Vec::new();
            e.read_to_end(&mut data).unwrap();
            entries.push((name, data));
        }
        let tampered_zip = raw_zip(
            entries
                .iter()
                .map(|(n, d)| {
                    let mut d = d.clone();
                    if n == README_FILE {
                        d.extend_from_slice(b"evil");
                    }
                    (n.as_str(), d, None)
                })
                .collect(),
        );
        assert!(matches!(
            read_and_verify_package(&tampered_zip, VerificationMode::RequireSignature),
            Err(PackageError::HashMismatch(_))
        ));

        // Even in AllowUnsignedDev, an invalid signature must be rejected!
        assert!(
            read_and_verify_package(&tampered_zip, VerificationMode::AllowUnsignedDev).is_err()
        );

        // Forged signature with matching hashes (untampered files, replaced public_key)
        let mut forged = Vec::new();
        for (n, d) in entries {
            let data = if n == SIGNATURE_FILE {
                let mut doc: SignatureDocument = serde_json::from_slice(&d).unwrap();
                doc.public_key = SigningKeyPair::generate().public_key_base64();
                serde_json::to_vec(&doc).unwrap()
            } else {
                d
            };
            forged.push((n, data));
        }
        let forged_zip = raw_zip(
            forged
                .iter()
                .map(|(n, d)| (n.as_str(), d.clone(), None))
                .collect(),
        );
        assert!(matches!(
            read_and_verify_package(&forged_zip, VerificationMode::RequireSignature),
            Err(PackageError::SignatureVerification(_))
        ));
    }

    #[test]
    fn unlisted_or_missing_signed_file_rejected() {
        let kp = SigningKeyPair::generate();
        let pkg_bytes = pack_package(&sample_files(), Some(&kp)).unwrap();
        let mut archive = ZipArchive::new(Cursor::new(&pkg_bytes)).unwrap();
        let mut entries = Vec::new();
        for i in 0..archive.len() {
            let mut e = archive.by_index(i).unwrap();
            let mut data = Vec::new();
            e.read_to_end(&mut data).unwrap();
            entries.push((e.name().unwrap().into_owned(), data));
        }

        // Unlisted extra file
        let mut with_extra = entries.clone();
        with_extra.push(("sneaky.txt".into(), b"hi".to_vec()));
        let extra_zip = raw_zip(
            with_extra
                .iter()
                .map(|(n, d)| (n.as_str(), d.clone(), None))
                .collect(),
        );
        assert!(matches!(
            read_and_verify_package(&extra_zip, VerificationMode::RequireSignature),
            Err(PackageError::SignedFileSetMismatch { .. })
        ));

        // Missing signed file
        entries.retain(|(n, _)| n != README_FILE);
        let missing_zip = raw_zip(
            entries
                .iter()
                .map(|(n, d)| (n.as_str(), d.clone(), None))
                .collect(),
        );
        assert!(matches!(
            read_and_verify_package(&missing_zip, VerificationMode::RequireSignature),
            Err(PackageError::SignedFileSetMismatch { .. })
        ));
    }

    #[test]
    fn rejects_zip_slip_symlinks_too_many_files_zip_bomb_and_oversized_icon() {
        for bad_path in ["../evil", "/etc/passwd", "a\\b", "a/../b", "C:foo"] {
            let z = raw_zip(vec![(bad_path, b"x".to_vec(), None)]);
            assert!(
                matches!(
                    read_and_verify_package(&z, VerificationMode::AllowUnsignedDev),
                    Err(PackageError::UnsafePath(_))
                ),
                "path '{bad_path}' should be rejected"
            );
        }

        let sym = {
            let mut buf = Cursor::new(Vec::new());
            {
                let mut w = ZipWriter::new(&mut buf);
                w.add_symlink("link", "target", SimpleFileOptions::default())
                    .unwrap();
                w.finish().unwrap();
            }
            buf.into_inner()
        };
        assert!(matches!(
            read_and_verify_package(&sym, VerificationMode::AllowUnsignedDev),
            Err(PackageError::SymlinkForbidden(_))
        ));

        let names: Vec<String> = (0..65).map(|i| format!("f{i}")).collect();
        let many = raw_zip(
            names
                .iter()
                .map(|n| (n.as_str(), b"x".to_vec(), None))
                .collect(),
        );
        assert!(matches!(
            read_and_verify_package(&many, VerificationMode::AllowUnsignedDev),
            Err(PackageError::TooManyFiles)
        ));

        // 2 MiB of zeros compresses > 1000x -> zip bomb
        let bomb = raw_zip(vec![
            (MANIFEST_FILE, minimal_manifest(), None),
            ("plugin.wasm", vec![0u8; 2 * 1024 * 1024], None),
        ]);
        assert!(matches!(
            read_and_verify_package(&bomb, VerificationMode::AllowUnsignedDev),
            Err(PackageError::ZipBomb(_))
        ));

        let mut big_icon_files = sample_files();
        big_icon_files.insert(ICON_FILE.to_string(), png_with_dims(257, 64));
        assert!(matches!(
            pack_package(&big_icon_files, None),
            Err(PackageError::InvalidIcon(_))
        ));
    }
}
