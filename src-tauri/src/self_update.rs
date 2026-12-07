use crate::events::{emit_event, AppHandle};
use crate::frpc::{compare_versions, normalize_version};
use crate::models::{AppUpdateAsset, AppUpdateProgress, AppUpdateRelease, AppUpdateResult};
use crate::paths::AppPaths;
use crate::release::{build_url, extract_zip, find_file};
use futures_util::StreamExt;
use reqwest::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;

pub const APP_REPO: &str = "ifeng369/frpui";
const LATEST_URL: &str = "https://github.com/ifeng369/frpui/releases/latest/download/latest.json";
const DEFAULT_PROXY: &str = crate::models::DEFAULT_DOWNLOAD_PROXY;

fn add_candidate(list: &mut Vec<String>, url: &str) {
    if !url.is_empty() && !list.iter().any(|item| item == url) {
        list.push(url.to_string());
    }
}

fn candidates(url: &str, mirror: &str, use_prefix: bool) -> Vec<String> {
    let mut list = Vec::new();
    let mirror = mirror.trim();
    if use_prefix {
        if !mirror.is_empty() {
            add_candidate(&mut list, &build_url(url, mirror));
        }
        add_candidate(&mut list, &build_url(url, DEFAULT_PROXY));
    }
    add_candidate(&mut list, url);
    list
}

fn cache_bust(url: &str) -> String {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis())
        .unwrap_or(0);
    let separator = if url.contains('?') { '&' } else { '?' };
    format!("{url}{separator}_={stamp}")
}

async fn fetch_latest_json(client: &Client, mirror: &str, use_prefix: bool) -> Result<String, String> {
    let list = candidates(LATEST_URL, mirror, use_prefix);
    let mut errors = Vec::new();
    for url in list {
        let result = async {
            let request_url = cache_bust(&url);
            let response = client
                .get(&request_url)
                .header("User-Agent", "FrpUI/1.0.0")
                .header("Cache-Control", "no-cache")
                .header("Pragma", "no-cache")
                .timeout(Duration::from_secs(20))
                .send()
                .await
                .map_err(|e| format!("{e}"))?;
            let response = response.error_for_status().map_err(|e| {
                if e.status() == Some(reqwest::StatusCode::NOT_FOUND) {
                    "仓库还没有发布版本".to_string()
                } else {
                    format!("{e}")
                }
            })?;
            response.text().await.map_err(|e| format!("{e}"))
        }
        .await;
        match result {
            Ok(body) => return Ok(body),
            Err(error) => errors.push(error),
        }
    }
    Err(format!(
        "无法获取 FrpUI 更新清单：{}",
        errors.last().cloned().unwrap_or_else(|| "网络不可用".into())
    ))
}

fn pick_asset(value: &Value) -> Option<AppUpdateAsset> {
    let items = value.get("assets")?.as_array()?;
    let mut parsed = Vec::new();
    for item in items {
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let url = item
            .get("url")
            .or_else(|| item.get("browser_download_url"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if name.is_empty() || !url.starts_with("http") {
            continue;
        }
        parsed.push(AppUpdateAsset {
            name,
            url,
            size: item.get("size").and_then(Value::as_u64).unwrap_or(0),
            sha256: item
                .get("sha256")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        });
    }

    parsed
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("FrpUI.exe"))
        .or_else(|| {
            parsed
                .iter()
                .find(|a| a.name.to_lowercase().ends_with(".exe"))
        })
        .or_else(|| {
            parsed.iter().find(|a| {
                let name = a.name.to_lowercase();
                name.ends_with(".zip") && name.contains("windows")
            })
        })
        .or_else(|| parsed.iter().find(|a| a.name.to_lowercase().ends_with(".zip")))
        .cloned()
}

fn parse_latest(body: &str) -> Result<AppUpdateRelease, String> {
    let value: Value = serde_json::from_str(body).map_err(|e| format!("更新清单格式错误：{e}"))?;
    let raw_version = value
        .get("version")
        .or_else(|| value.get("tag_name"))
        .or_else(|| value.get("tag"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let version = normalize_version(raw_version);
    if version.is_empty() {
        return Err("更新清单缺少版本号".into());
    }
    let tag = value
        .get("tag")
        .or_else(|| value.get("tag_name"))
        .and_then(Value::as_str)
        .map(|v| v.to_string())
        .unwrap_or_else(|| format!("v{version}"));
    let notes = value
        .get("notes")
        .or_else(|| value.get("body"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .chars()
        .take(4000)
        .collect::<String>();
    let page_url = value
        .get("pageUrl")
        .or_else(|| value.get("html_url"))
        .and_then(Value::as_str)
        .map(|v| v.to_string())
        .filter(|v| v.starts_with("http"))
        .unwrap_or_else(|| format!("https://github.com/{APP_REPO}/releases/tag/{tag}"));
    Ok(AppUpdateRelease {
        version,
        tag,
        notes,
        page_url,
        asset: pick_asset(&value),
    })
}

pub async fn check(
    client: &Client,
    mirror: &str,
    current: &str,
    mode: &str,
    proxy: &str,
) -> Result<AppUpdateResult, String> {
    let http = if mode == "proxy" {
        crate::release::download_client(mode, proxy)?
    } else {
        client.clone()
    };
    let body = fetch_latest_json(&http, mirror, mode != "proxy").await?;
    let release = parse_latest(&body)?;
    let has_update = compare_versions(&release.version, current) == Ordering::Greater;
    Ok(AppUpdateResult {
        current_version: current.to_string(),
        latest_version: Some(release.version.clone()),
        has_update,
        release: Some(release),
    })
}

fn report(app: &AppHandle, progress: &AppUpdateProgress) {
    emit_event(
        app,
        "app.updateProgress",
        serde_json::to_value(progress).unwrap_or(Value::Null),
    );
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    out
}

pub async fn download(
    app: &AppHandle,
    paths: &AppPaths,
    client: &Client,
    asset: &AppUpdateAsset,
    mirror: &str,
    mode: &str,
    proxy: &str,
) -> Result<PathBuf, String> {
    let ext = Path::new(&asset.name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .filter(|e| e == "zip" || e == "exe" || e == "fpk")
        .unwrap_or_else(|| "exe".into());
    let target = paths.temp_dir().join(format!(
        "FrpUI_update_{}.{}",
        crate::frpc::now_millis(),
        ext
    ));

    report(
        app,
        &AppUpdateProgress {
            phase: "downloading".into(),
            total: asset.size,
            ..Default::default()
        },
    );

    let mut last_error = String::new();
    let proxy_client = if mode == "proxy" {
        Some(crate::release::download_client(mode, proxy)?)
    } else {
        None
    };
    for url in candidates(&asset.url, mirror, mode != "proxy") {
        let _ = fs::remove_file(&target);
        let result = async {
            let http = proxy_client.as_ref().unwrap_or(client);
            let response = http
                .get(&url)
                .header("User-Agent", "FrpUI/1.0.0")
                .header("Accept", "application/octet-stream")
                .timeout(Duration::from_secs(30))
                .send()
                .await
                .map_err(|e| format!("下载失败：{e}"))?;
            let response = response
                .error_for_status()
                .map_err(|e| format!("下载失败：{e}"))?;
            let total = response.content_length().unwrap_or(asset.size);
            let mut received = 0u64;
            let mut last = Instant::now();
            let mut hasher = Sha256::new();
            let mut file = tokio::fs::File::create(&target)
                .await
                .map_err(|e| format!("创建更新文件失败：{e}"))?;
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| format!("下载中断：{e}"))?;
                file.write_all(&chunk)
                    .await
                    .map_err(|e| format!("写入更新文件失败：{e}"))?;
                hasher.update(&chunk);
                received += chunk.len() as u64;
                if last.elapsed() > Duration::from_millis(200)
                    || (total > 0 && received >= total)
                {
                    last = Instant::now();
                    report(
                        app,
                        &AppUpdateProgress {
                            phase: "downloading".into(),
                            received,
                            total,
                            percent: if total > 0 {
                                ((received * 100 / total).min(100)) as u32
                            } else {
                                0
                            },
                            ..Default::default()
                        },
                    );
                }
            }
            file.flush().await.ok();
            drop(file);

            let digest = to_hex(&hasher.finalize());
            if !asset.sha256.trim().is_empty()
                && !digest.eq_ignore_ascii_case(asset.sha256.trim())
            {
                return Err("更新包校验失败，已换用备用地址".into());
            }
            Ok::<u64, String>(received)
        }
        .await;

        match result {
            Ok(received) => {
                report(
                    app,
                    &AppUpdateProgress {
                        phase: "done".into(),
                        received,
                        total: asset.size.max(received),
                        percent: 100,
                        ..Default::default()
                    },
                );
                return Ok(target);
            }
            Err(error) => {
                last_error = error;
                let _ = fs::remove_file(&target);
            }
        }
    }

    let error = if last_error.is_empty() {
        "下载更新包失败".to_string()
    } else {
        last_error
    };
    report(
        app,
        &AppUpdateProgress {
            phase: "error".into(),
            error: Some(error.clone()),
            ..Default::default()
        },
    );
    Err(error)
}

fn ps_escape(value: &str) -> String {
    value.replace('\'', "''")
}

fn resolve_exe(paths: &AppPaths, downloaded: &Path) -> Result<PathBuf, String> {
    let is_zip = downloaded
        .extension()
        .map(|e| e.to_string_lossy().eq_ignore_ascii_case("zip"))
        .unwrap_or(false);
    if !is_zip {
        return Ok(downloaded.to_path_buf());
    }

    let extract_dir = paths.temp_dir().join(format!(
        "FrpUI_update_extract_{}",
        crate::frpc::now_millis()
    ));
    extract_zip(downloaded, &extract_dir)?;
    find_file(&extract_dir, "FrpUI.exe")
        .or_else(|| find_file(&extract_dir, "frpui.exe"))
        .or_else(|| {
            walkdir::WalkDir::new(&extract_dir)
                .into_iter()
                .flatten()
                .find(|entry| {
                    entry.file_type().is_file()
                        && entry
                            .path()
                            .extension()
                            .map(|e| e.to_string_lossy().eq_ignore_ascii_case("exe"))
                            .unwrap_or(false)
                })
                .map(|entry| entry.path().to_path_buf())
        })
        .ok_or_else(|| "更新包中未找到 FrpUI.exe".to_string())
}

pub fn install(app: &AppHandle, paths: &AppPaths, downloaded: &Path) -> Result<(), String> {
    let new_exe = resolve_exe(paths, downloaded)?;
    let current_exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序：{e}"))?;
    let target_dir = current_exe
        .parent()
        .ok_or_else(|| "无法定位程序目录".to_string())?
        .to_path_buf();
    let stamp = crate::frpc::now_millis();
    let script_path = std::env::temp_dir().join(format!("frpui_update_{stamp}.ps1"));
    let log_path = std::env::temp_dir().join(format!("frpui_update_{stamp}.log"));
    let pid = std::process::id();

    let script = format!(
        "\u{FEFF}param([switch]$Elevated)\r\n\
$ErrorActionPreference = 'Stop'\r\n\
$log = '{log}'\r\n\
$new = '{new}'\r\n\
$exe = '{exe}'\r\n\
$dir = '{dir}'\r\n\
function Write-Log($m) {{ try {{ ((Get-Date -Format 'HH:mm:ss') + ' ' + $m) | Out-File -FilePath $log -Append -Encoding utf8 }} catch {{}} }}\r\n\
Write-Log 'update start'\r\n\
try {{ Wait-Process -Id {pid} -Timeout 120 -ErrorAction SilentlyContinue }} catch {{}}\r\n\
Start-Sleep -Milliseconds 1200\r\n\
$copied = $false\r\n\
for ($i = 0; $i -lt 10; $i++) {{\r\n\
  try {{ Copy-Item -LiteralPath $new -Destination $exe -Force -ErrorAction Stop; $copied = $true; break }} catch {{ Write-Log ('copy retry ' + $i + ': ' + $_.Exception.Message); Start-Sleep -Seconds 1 }}\r\n\
}}\r\n\
if (-not $copied) {{\r\n\
  if (-not $Elevated) {{\r\n\
    try {{ Start-Process -FilePath powershell.exe -ArgumentList @('-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-WindowStyle','Hidden','-File', $PSCommandPath, '-Elevated') -Verb RunAs; Write-Log 'elevated retry started'; exit }} catch {{ Write-Log ('elevate failed: ' + $_.Exception.Message) }}\r\n\
  }}\r\n\
  Write-Log 'FAILED: copy'\r\n\
  exit 1\r\n\
}}\r\n\
Write-Log 'copied'\r\n\
try {{ Start-Process -FilePath $exe -WorkingDirectory $dir; Write-Log 'restarted' }} catch {{ Write-Log ('restart failed: ' + $_.Exception.Message) }}\r\n\
try {{ Remove-Item -LiteralPath $new -Force -ErrorAction SilentlyContinue }} catch {{}}\r\n",
        log = ps_escape(&log_path.to_string_lossy()),
        new = ps_escape(&new_exe.to_string_lossy()),
        exe = ps_escape(&current_exe.to_string_lossy()),
        dir = ps_escape(&target_dir.to_string_lossy()),
        pid = pid
    );

    fs::write(&script_path, script).map_err(|e| format!("写入更新脚本失败：{e}"))?;

    Command::new("cmd.exe")
        .args([
            "/c",
            "start",
            "",
            "powershell.exe",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(&script_path)
        .spawn()
        .map_err(|e| format!("启动更新程序失败：{e}"))?;

    // frpc must not survive the update; the job object also covers forced exits.
    let _ = app;
    Ok(())
}
