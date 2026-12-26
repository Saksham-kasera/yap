//! Resumable, SHA-256 verified, path-traversal-safe `.tar.bz2` model downloader.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use bzip2::read::BzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tar::Archive;
use yap_core::traits::YapError;

use crate::catalog::{locate_model_files, model_install_dir, LocalModelSpec};

/// Lifecycle phase emitted during model download and installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadPhase {
    Downloading,
    Verifying,
    Extracting,
    Ready,
    Cancelled,
    Error,
}

/// Progress snapshot emitted to the UI via `yap://model-download-progress`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub model_id: String,
    pub phase: DownloadPhase,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub message: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct InstalledMarker {
    model_id: String,
    sha256: String,
    installed_at_epoch_secs: u64,
}

/// Downloads, resumes (via HTTP `Range`), SHA-256 verifies, and safely extracts a model archive.
///
/// If `spec.sha256_allowlist` is non-empty, any mismatch rejects installation and deletes
/// the partial `.part` file immediately.
pub async fn download_and_install_model<F>(
    client: &reqwest::Client,
    base_dir: &Path,
    spec: &LocalModelSpec,
    cancel: Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<PathBuf, YapError>
where
    F: FnMut(DownloadProgress) + Send,
{
    fs::create_dir_all(base_dir)
        .map_err(|e| YapError::StorageError(format!("Failed to create models directory: {e}")))?;

    let part_path = base_dir.join(format!("{}.tar.bz2.part", spec.id));
    let final_dir = model_install_dir(base_dir, spec.id);
    let staging_dir = base_dir.join(format!(".{}.staging", spec.id));

    let mut existing_bytes = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);

    if cancel.load(Ordering::Acquire) {
        let _ = fs::remove_file(&part_path);
        on_progress(DownloadProgress {
            model_id: spec.id.to_owned(),
            phase: DownloadPhase::Cancelled,
            downloaded_bytes: 0,
            total_bytes: None,
            message: Some("Download cancelled".into()),
        });
        return Err(YapError::Cancelled);
    }

    let mut req = client.get(spec.url);
    if existing_bytes > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={existing_bytes}-"));
    }

    let mut resp = req
        .send()
        .await
        .map_err(|e| YapError::NetworkError(format!("Failed to reach model mirror: {e}")))?;

    let status = resp.status();
    if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        // Already downloaded completely or stale length — restart cleanly.
        let _ = fs::remove_file(&part_path);
        existing_bytes = 0;
        resp =
            client.get(spec.url).send().await.map_err(|e| {
                YapError::NetworkError(format!("Failed to reach model mirror: {e}"))
            })?;
    }

    let status = resp.status();
    if !status.is_success() {
        return Err(YapError::HttpStatus {
            status: status.as_u16(),
            message: "Model download failed".into(),
        });
    }

    let append = status == reqwest::StatusCode::PARTIAL_CONTENT && existing_bytes > 0;
    let total_bytes = if append {
        resp.content_length().map(|len| existing_bytes + len)
    } else {
        existing_bytes = 0;
        resp.content_length()
    };

    let mut file = if append {
        OpenOptions::new()
            .append(true)
            .create(true)
            .open(&part_path)
    } else {
        File::create(&part_path)
    }
    .map_err(|e| YapError::StorageError(format!("Failed to open download buffer: {e}")))?;

    let mut downloaded = existing_bytes;
    let mut last_reported = 0u64;

    on_progress(DownloadProgress {
        model_id: spec.id.to_owned(),
        phase: DownloadPhase::Downloading,
        downloaded_bytes: downloaded,
        total_bytes,
        message: None,
    });

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| YapError::NetworkError(format!("Download interrupted: {e}")))?
    {
        if cancel.load(Ordering::Acquire) {
            drop(file);
            let _ = fs::remove_file(&part_path);
            on_progress(DownloadProgress {
                model_id: spec.id.to_owned(),
                phase: DownloadPhase::Cancelled,
                downloaded_bytes: downloaded,
                total_bytes,
                message: Some("Download cancelled".into()),
            });
            return Err(YapError::Cancelled);
        }

        file.write_all(&chunk)
            .map_err(|e| YapError::StorageError(format!("Failed writing model archive: {e}")))?;
        downloaded = downloaded.saturating_add(chunk.len() as u64);

        // Throttle progress updates to ~256 KB steps or completion.
        if downloaded.saturating_sub(last_reported) >= 256 * 1024
            || total_bytes.is_some_and(|t| downloaded >= t)
        {
            last_reported = downloaded;
            on_progress(DownloadProgress {
                model_id: spec.id.to_owned(),
                phase: DownloadPhase::Downloading,
                downloaded_bytes: downloaded,
                total_bytes,
                message: None,
            });
        }
    }

    file.flush()
        .map_err(|e| YapError::StorageError(format!("Failed flushing model archive: {e}")))?;
    drop(file);

    // SHA-256 verification
    on_progress(DownloadProgress {
        model_id: spec.id.to_owned(),
        phase: DownloadPhase::Verifying,
        downloaded_bytes: downloaded,
        total_bytes,
        message: Some("Checking integrity…".into()),
    });

    let part_for_hash = part_path.clone();
    let digest = tokio::task::spawn_blocking(move || compute_file_sha256(&part_for_hash))
        .await
        .map_err(|e| YapError::StorageError(format!("Checksum task failed: {e}")))??;
    if !spec.sha256_allowlist.is_empty()
        && !spec
            .sha256_allowlist
            .iter()
            .any(|expected| expected.eq_ignore_ascii_case(&digest))
    {
        let _ = fs::remove_file(&part_path);
        on_progress(DownloadProgress {
            model_id: spec.id.to_owned(),
            phase: DownloadPhase::Error,
            downloaded_bytes: 0,
            total_bytes,
            message: Some("SHA-256 checksum mismatch".into()),
        });
        return Err(YapError::StorageError(
            "SHA-256 checksum mismatch — download deleted".into(),
        ));
    }

    // Safe extraction into staging dir, then atomic swap into final_dir
    on_progress(DownloadProgress {
        model_id: spec.id.to_owned(),
        phase: DownloadPhase::Extracting,
        downloaded_bytes: downloaded,
        total_bytes,
        message: Some("Unpacking model…".into()),
    });

    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    fs::create_dir_all(&staging_dir)
        .map_err(|e| YapError::StorageError(format!("Failed creating staging directory: {e}")))?;

    let part_for_extract = part_path.clone();
    let staging_for_extract = staging_dir.clone();
    let expected_for_extract: Vec<&'static str> = spec.expected_files.to_vec();
    let extract_res = tokio::task::spawn_blocking(move || {
        extract_tar_bz2_safe(
            &part_for_extract,
            &staging_for_extract,
            Some(&expected_for_extract),
        )
    })
    .await
    .map_err(|e| YapError::StorageError(format!("Extraction task failed: {e}")))?;

    if let Err(err) = extract_res {
        let _ = fs::remove_dir_all(&staging_dir);
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }

    if let Err(err) = locate_model_files(&staging_dir, spec) {
        let _ = fs::remove_dir_all(&staging_dir);
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }

    let marker = InstalledMarker {
        model_id: spec.id.to_owned(),
        sha256: digest,
        installed_at_epoch_secs: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    };
    let marker_json = serde_json::to_vec_pretty(&marker)
        .map_err(|e| YapError::StorageError(format!("Failed serializing install marker: {e}")))?;
    fs::write(staging_dir.join(".installed.json"), marker_json)
        .map_err(|e| YapError::StorageError(format!("Failed writing install marker: {e}")))?;

    if final_dir.exists() {
        fs::remove_dir_all(&final_dir).map_err(|e| {
            YapError::StorageError(format!("Failed replacing existing model directory: {e}"))
        })?;
    }
    fs::rename(&staging_dir, &final_dir)
        .map_err(|e| YapError::StorageError(format!("Failed finalizing model install: {e}")))?;
    let _ = fs::remove_file(&part_path);

    on_progress(DownloadProgress {
        model_id: spec.id.to_owned(),
        phase: DownloadPhase::Ready,
        downloaded_bytes: downloaded,
        total_bytes: Some(downloaded),
        message: Some("Ready for offline dictation".into()),
    });

    Ok(final_dir)
}

/// Computes lowercase hex SHA-256 of a file using streaming reads.
pub fn compute_file_sha256(path: &Path) -> Result<String, YapError> {
    let file = File::open(path)
        .map_err(|e| YapError::StorageError(format!("Failed opening archive for checksum: {e}")))?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| YapError::StorageError(format!("Failed reading archive: {e}")))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let bytes = hasher.finalize();
    let mut hex = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

/// Extracts a `.tar.bz2` archive strictly beneath `dest`, rejecting path traversal,
/// absolute paths, drive prefixes, and symlinks/hardlinks.
///
/// When `expected_files` is `Some(allowlist)` and non-empty, only regular files whose
/// file name appears in `allowlist` are written to disk (skipping unused fp32 `.onnx`
/// weights and `test_wavs/`).
pub fn extract_tar_bz2_safe(
    archive_path: &Path,
    dest: &Path,
    expected_files: Option<&[&str]>,
) -> Result<(), YapError> {
    let file = File::open(archive_path)
        .map_err(|e| YapError::StorageError(format!("Failed opening model archive: {e}")))?;
    let bz = BzDecoder::new(BufReader::new(file));
    let mut archive = Archive::new(bz);

    let entries = archive
        .entries()
        .map_err(|e| YapError::StorageError(format!("Invalid tar.bz2 archive: {e}")))?;

    let filter = expected_files.filter(|list| !list.is_empty());

    for entry_res in entries {
        let mut entry =
            entry_res.map_err(|e| YapError::StorageError(format!("Corrupt archive entry: {e}")))?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err(YapError::StorageError(
                "Archive contains forbidden symlink or hardlink entry".into(),
            ));
        }

        let rel_path = entry
            .path()
            .map_err(|e| YapError::StorageError(format!("Invalid archive entry path: {e}")))?
            .into_owned();
        if !is_safe_relative_path(&rel_path) {
            return Err(YapError::StorageError(
                "Archive contains unsafe path traversal entry".into(),
            ));
        }

        if let Some(allowlist) = filter {
            if !entry_type.is_file() {
                continue;
            }
            let Some(file_name) = rel_path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !allowlist
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(file_name))
            {
                continue;
            }
        }

        let out_path = dest.join(&rel_path);
        if entry_type.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| YapError::StorageError(format!("Failed creating directory: {e}")))?;
        } else if entry_type.is_file() {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    YapError::StorageError(format!("Failed creating parent directory: {e}"))
                })?;
            }
            let mut out_file = File::create(&out_path).map_err(|e| {
                YapError::StorageError(format!("Failed creating extracted file: {e}"))
            })?;
            io::copy(&mut entry, &mut out_file)
                .map_err(|e| YapError::StorageError(format!("Failed extracting file: {e}")))?;
        }
    }

    Ok(())
}

fn is_safe_relative_path(path: &Path) -> bool {
    if path.is_absolute() {
        return false;
    }
    for comp in path.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

/// Removes an installed model directory and any leftover `.part` / `.staging` artifacts.
pub fn delete_model(base_dir: &Path, model_id: &str) -> Result<(), YapError> {
    let clean_id = model_id.trim();
    if clean_id.is_empty()
        || clean_id.contains("..")
        || clean_id.contains('/')
        || clean_id.contains('\\')
    {
        return Err(YapError::ConfigError("Invalid model ID".into()));
    }

    let final_dir = model_install_dir(base_dir, clean_id);
    if final_dir.exists() {
        fs::remove_dir_all(&final_dir)
            .map_err(|e| YapError::StorageError(format!("Failed deleting model files: {e}")))?;
    }
    let _ = fs::remove_file(base_dir.join(format!("{clean_id}.tar.bz2.part")));
    let staging_dir = base_dir.join(format!(".{clean_id}.staging"));
    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::LocalModelKind;
    use bzip2::write::BzEncoder;
    use bzip2::Compression;
    use tar::Builder;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn build_tar_bz2(files: &[(&str, &[u8])]) -> Vec<u8> {
        let bz = BzEncoder::new(Vec::new(), Compression::fast());
        let mut tar = Builder::new(bz);
        for (name, data) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, name, *data).unwrap();
        }
        tar.finish().unwrap();
        let bz = tar.into_inner().unwrap();
        bz.finish().unwrap()
    }

    fn test_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("yap_local_dl_{label}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn download_rejects_sha256_mismatch_and_cleans_part_file() {
        let payload = build_tar_bz2(&[
            ("model/encoder.int8.onnx", b"enc"),
            ("model/decoder.int8.onnx", b"dec"),
            ("model/joiner.int8.onnx", b"joi"),
            ("model/tokens.txt", b"a 0\n"),
        ]);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body = payload.clone();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req_buf = [0u8; 1024];
            let _ = sock.read(&mut req_buf).await;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            sock.write_all(header.as_bytes()).await.unwrap();
            sock.write_all(&body).await.unwrap();
        });

        let base = test_temp_dir("mismatch");
        let url_leaked: &'static str =
            Box::leak(format!("http://{addr}/model.tar.bz2").into_boxed_str());
        let spec = LocalModelSpec {
            id: "test-mismatch",
            name: "Test",
            languages_label: "EN",
            license: "MIT",
            approx_size_mb: 1,
            recommended: false,
            kind: LocalModelKind::OfflineNemoTransducer,
            url: url_leaked,
            sha256_allowlist: &["0000000000000000000000000000000000000000000000000000000000000000"],
            expected_files: &[
                "encoder.int8.onnx",
                "decoder.int8.onnx",
                "joiner.int8.onnx",
                "tokens.txt",
            ],
        };

        let client = reqwest::Client::new();
        let err = download_and_install_model(
            &client,
            &base,
            &spec,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("SHA-256"));
        assert!(!base.join("test-mismatch.tar.bz2.part").exists());
        assert!(!base.join("test-mismatch").exists());

        server.await.unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn download_verifies_sha256_extracts_and_deletes_cleanly() {
        let payload = build_tar_bz2(&[
            ("pkg/encoder.int8.onnx", b"enc"),
            ("pkg/decoder.int8.onnx", b"dec"),
            ("pkg/joiner.int8.onnx", b"joi"),
            ("pkg/tokens.txt", b"a 0\n"),
        ]);
        let mut hasher = Sha256::new();
        hasher.update(&payload);
        let expected_sha = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let sha_slice: &'static [&'static str] =
            Box::leak(vec![&*Box::leak(expected_sha.into_boxed_str())].into_boxed_slice());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body = payload.clone();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req_buf = [0u8; 1024];
            let _ = sock.read(&mut req_buf).await;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            sock.write_all(header.as_bytes()).await.unwrap();
            sock.write_all(&body).await.unwrap();
        });

        let base = test_temp_dir("ok");
        let url_leaked: &'static str =
            Box::leak(format!("http://{addr}/model.tar.bz2").into_boxed_str());
        let spec = LocalModelSpec {
            id: "test-ok",
            name: "Test",
            languages_label: "EN",
            license: "MIT",
            approx_size_mb: 1,
            recommended: false,
            kind: LocalModelKind::OfflineNemoTransducer,
            url: url_leaked,
            sha256_allowlist: sha_slice,
            expected_files: &[
                "encoder.int8.onnx",
                "decoder.int8.onnx",
                "joiner.int8.onnx",
                "tokens.txt",
            ],
        };

        let client = reqwest::Client::new();
        let installed = download_and_install_model(
            &client,
            &base,
            &spec,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
        assert!(installed.join(".installed.json").is_file());
        assert!(locate_model_files(&installed, &spec).is_ok());

        delete_model(&base, "test-ok").unwrap();
        assert!(!installed.exists());

        server.await.unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn rejects_path_traversal_archive_entry() {
        assert!(!is_safe_relative_path(Path::new("../evil.dll")));
        assert!(!is_safe_relative_path(Path::new("/abs/path")));
        assert!(is_safe_relative_path(Path::new("model/encoder.int8.onnx")));
    }

    #[test]
    fn selective_extraction_skips_unrequested_fp32_files() {
        let payload = build_tar_bz2(&[
            ("pkg/encoder.int8.onnx", b"int8-enc"),
            ("pkg/encoder.onnx", b"fp32-enc-huge"),
            ("pkg/decoder.int8.onnx", b"int8-dec"),
            ("pkg/tokens.txt", b"a 0\n"),
            ("pkg/test_wavs/0.wav", b"wav-noise"),
        ]);
        let base = test_temp_dir("selective");
        let archive_path = base.join("model.tar.bz2");
        let dest = base.join("out");
        fs::write(&archive_path, payload).unwrap();
        fs::create_dir_all(&dest).unwrap();

        extract_tar_bz2_safe(
            &archive_path,
            &dest,
            Some(&["encoder.int8.onnx", "decoder.int8.onnx", "tokens.txt"]),
        )
        .unwrap();

        assert!(dest.join("pkg/encoder.int8.onnx").is_file());
        assert!(dest.join("pkg/decoder.int8.onnx").is_file());
        assert!(dest.join("pkg/tokens.txt").is_file());
        assert!(!dest.join("pkg/encoder.onnx").exists());
        assert!(!dest.join("pkg/test_wavs/0.wav").exists());

        let _ = fs::remove_dir_all(&base);
    }
}
