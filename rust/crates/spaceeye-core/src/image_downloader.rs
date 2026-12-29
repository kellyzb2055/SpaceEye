use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use reqwest::Client;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::errors::{CoreError, Result};

/// Builds a shared `reqwest::Client` with SpaceEye's User-Agent and timeout defaults.
/// Respects system HTTP/HTTPS proxy environment variables automatically.
pub fn build_http_client(user_agent: &str) -> Result<Client> {
    Ok(Client::builder()
        .user_agent(user_agent)
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(30))
        .tcp_keepalive(std::time::Duration::from_secs(30))
        .build()?)
}

/// Formats an error along with its nested source chain so network/TLS failures
/// show the actual root cause instead of just "error sending request".
pub fn format_error_chain(err: &dyn std::error::Error) -> String {
    let mut parts = vec![err.to_string()];
    let mut current = err.source();
    while let Some(src) = current {
        let msg = src.to_string();
        if !parts.last().map(|p| p == &msg).unwrap_or(false) {
            parts.push(msg);
        }
        current = src.source();
    }
    parts.join(": ")
}

/// Streams a URL to `dest_path` atomically via a `.download` temp file.
///
/// Reports progress as `Some(0..=100)` when `Content-Length` is known,
/// `Some(-1)` when indeterminate, and `None` when finished.
pub async fn download_to_path<F>(
    client: &Client,
    url: &str,
    dest_path: &Path,
    cancel: CancellationToken,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(Option<i32>) + Send,
{
    if let Some(parent) = dest_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let tmp_path = PathBuf::from(format!("{}.download", dest_path.display()));

    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = client.get(url).send() => res?,
    };
    if !resp.status().is_success() {
        return Err(CoreError::Config(format!(
            "Failed to download {url}: HTTP {}",
            resp.status()
        )));
    }

    let total_len = resp.content_length();
    if total_len.is_none() {
        on_progress(Some(-1));
    }

    let mut file = tokio::fs::File::create(&tmp_path).await?;
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_pct: i32 = -1;

    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => {
                drop(file);
                let _ = tokio::fs::remove_file(&tmp_path).await;
                on_progress(None);
                return Err(CoreError::Cancelled);
            }
            chunk = stream.next() => chunk,
        };

        let Some(chunk_res) = next else {
            break;
        };

        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                drop(file);
                let _ = tokio::fs::remove_file(&tmp_path).await;
                on_progress(None);
                return Err(e.into());
            }
        };

        if let Err(e) = file.write_all(&chunk).await {
            drop(file);
            let _ = tokio::fs::remove_file(&tmp_path).await;
            on_progress(None);
            return Err(e.into());
        }

        downloaded += chunk.len() as u64;
        if let Some(total) = total_len {
            if total > 0 {
                let pct = ((downloaded as f64 / total as f64) * 100.0).round() as i32;
                let pct = pct.clamp(0, 100);
                if pct != last_pct {
                    last_pct = pct;
                    on_progress(Some(pct));
                }
            }
        }
    }

    file.flush().await?;
    drop(file);
    tokio::fs::rename(&tmp_path, dest_path).await?;
    on_progress(None);
    Ok(dest_path.to_path_buf())
}

/// Downloads raw bytes (used for thumbnails) into memory with cancellation.
pub async fn download_bytes(
    client: &Client,
    url: &str,
    cancel: CancellationToken,
) -> Result<Vec<u8>> {
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = client.get(url).send() => res?,
    };
    if !resp.status().is_success() {
        return Err(CoreError::Config(format!(
            "Failed to download {url}: HTTP {}",
            resp.status()
        )));
    }
    let bytes = tokio::select! {
        _ = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = resp.bytes() => res?,
    };
    Ok(bytes.to_vec())
}
