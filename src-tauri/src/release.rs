use crate::events::{emit_event, AppHandle};
use crate::frpc::{compare_versions, guess_version_from_filename, normalize_version, probe_version};
use crate::models::{DownloadProgress, FrpcRelease, ReleaseCache};
use crate::paths::{sanitize_version, AppPaths};
use futures_util::StreamExt;
use reqwest::Client;
use serde_json::Value;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

const RELEASES_API: &str = "https://api.github.com/repos/fatedier/frp/releases?per_page=60";
const CACHE_TTL_SECS: i64 = 600;

fn cache_path(paths: &AppPaths) -> PathBuf {
    paths.cache_dir().join("releases.json")
}

fn read_cache(paths: &AppPaths) -> Option<ReleaseCache> {
    let text = fs::read_to_string(cache_path(paths)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_cache(paths: &AppPaths, cache: &ReleaseCache) {
    if let Ok(text) = serde_json::to_string(cache) {
        let path = cache_path(paths);
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, text).is_ok() {
            let _ = fs::rename(&tmp, &path);
        }
    }
}

fn cache_is_fresh(cache: &ReleaseCache) -> bool {
    chrono::DateTime::parse_from_rfc3339(&cache.fetched_at)
        .map(|dt| {
            chrono::Utc::now()
                .signed_duration_since(dt.with_timezone(&chrono::Utc))
                .num_seconds()
                < CACHE_TTL_SECS
        })
        .unwrap_or(false)
}

pub async fn get_releases(
    client: &Client,
    paths: &AppPaths,
    force: bool,
    mirror: &str,
) -> Result<(Vec<FrpcRelease>, bool, String), String> {
    if !force {
        if let Some(cache) = read_cache(paths) {
            if cache_is_fresh(&cache) {
                return Ok((cache.releases, true, cache.fetched_at));
            }
        }
    }

    let mut urls = Vec::new();
    let proxied = build_url(RELEASES_API, mirror);
    if !proxied.is_empty() {
        urls.push(proxied);
    }
    if !urls.iter().any(|url| url == RELEASES_API) {
        urls.push(RELEASES_API.to_string());
    }

    let mut value = None;
    let mut last_error = None;
    for url in urls {
        let response = client
            .get(&url)
            .header("User-Agent", "FrpUI/1.0.0")
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .timeout(Duration::from_secs(25))
            .send()
            .await;

        let result = match response {
            Ok(response) => match response.error_for_status() {
                Ok(response) => response.json::<Value>().await,
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        };

        match result {
            Ok(parsed) => {
                value = Some(parsed);
                break;
            }
            Err(error) => last_error = Some(error),
        }
    }

    let value = match value {
        Some(value) => value,
        None => {
            if let Some(cache) = read_cache(paths) {
                return Ok((cache.releases, true, cache.fetched_at));
            }
            let error = last_error
                .map(|e| e.to_string())
                .unwrap_or_else(|| "未知错误".to_string());
            return Err(format!("获取 frp 版本列表失败：{error}"));
        }
    };

    let mut releases = Vec::new();
    if let Some(items) = value.as_array() {
        for item in items {
            if item
                .get("draft")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            let tag = item
                .get("tag_name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let version = normalize_version(tag);
            if version.is_empty() {
                continue;
            }
            let mut found = None;
            if let Some(assets) = item.get("assets").and_then(Value::as_array) {
                for asset in assets {
                    let name = asset
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let (marker, ext) = platform_marker();
                    let lower = name.to_lowercase();
                    if !lower.contains(marker) || !lower.ends_with(ext) {
                        continue;
                    }
                    found = Some(FrpcRelease {
                        version: version.clone(),
                        name: item
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or(&version)
                            .to_string(),
                        published_at: item
                            .get("published_at")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        size: asset.get("size").and_then(Value::as_u64).unwrap_or(0),
                        download_url: asset
                            .get("browser_download_url")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        page_url: item
                            .get("html_url")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        prerelease: item
                            .get("prerelease")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        notes: item
                            .get("body")
                            .and_then(Value::as_str)
                            .map(trim_notes),
                    });
                    break;
                }
            }
            if let Some(release) = found {
                releases.push(release);
            }
        }
    }

    if releases.is_empty() {
        if let Some(cache) = read_cache(paths) {
            return Ok((cache.releases, true, cache.fetched_at));
        }
        return Err("未获取到适用于当前平台的 frp 发布包".into());
    }

    releases.sort_by(|a, b| compare_versions(&b.version, &a.version));
    let cache = ReleaseCache {
        fetched_at: chrono::Utc::now().to_rfc3339(),
        releases: releases.clone(),
    };
    write_cache(paths, &cache);
    Ok((releases, false, cache.fetched_at))
}

fn trim_notes(notes: &str) -> String {
    let trimmed = notes.trim();
    if trimmed.chars().count() > 4000 {
        trimmed.chars().take(4000).collect()
    } else {
        trimmed.to_string()
    }
}

pub fn download_client(mode: &str, proxy: &str) -> Result<Client, String> {
    let mut builder = Client::builder().user_agent("FrpUI/1.0.0");
    if mode == "proxy" {
        let value = proxy.trim();
        if value.is_empty() {
            return Err("请填写代理地址".into());
        }
        let proxy = reqwest::Proxy::all(value).map_err(|e| format!("代理地址无效：{e}"))?;
        builder = builder.proxy(proxy);
    }
    builder.build().map_err(|e| format!("创建下载客户端失败：{e}"))
}

pub fn build_url(url: &str, mirror: &str) -> String {
    let mirror = mirror.trim();
    if mirror.is_empty() {
        return url.to_string();
    }
    let mut base = mirror.to_string();
    if !base.ends_with('/') {
        base.push('/');
    }
    if url.to_lowercase().starts_with(&base.to_lowercase()) {
        url.to_string()
    } else {
        format!("{base}{url}")
    }
}

fn report(app: &AppHandle, progress: &DownloadProgress) {
    emit_event(
        app,
        "frpc.download",
        serde_json::to_value(progress).unwrap_or(Value::Null),
    );
}

pub async fn download_and_install(
    app: &AppHandle,
    paths: &AppPaths,
    client: &Client,
    version: &str,
    url: &str,
    size: u64,
    mirror: &str,
    mode: &str,
    proxy: &str,
    token: tokio_util::sync::CancellationToken,
) -> Result<String, String> {
    let clean = sanitize_version(version);
    let url = if mode == "proxy" { url.to_string() } else { build_url(url, mirror) };
    let proxy_client = if mode == "proxy" {
        Some(download_client(mode, proxy)?)
    } else {
        None
    };
    let zip_path = paths
        .temp_dir()
        .join(format!(
            "frp_{}_{}{}",
            clean,
            crate::frpc::now_millis(),
            platform_marker().1
        ));
    let extract_dir = paths
        .temp_dir()
        .join(format!("extract_{}", crate::frpc::now_millis()));

    report(
        app,
        &DownloadProgress {
            version: clean.clone(),
            phase: "downloading".into(),
            total: size,
            ..Default::default()
        },
    );

    let result = async {
        let http = proxy_client.as_ref().unwrap_or(client);
        let response = http
            .get(&url)
            .header("User-Agent", "FrpUI/1.0.0")
            .send()
            .await
            .map_err(|e| format!("下载失败：{e}"))?;
        let response = response
            .error_for_status()
            .map_err(|e| format!("下载失败：{e}"))?;
        let total = response.content_length().unwrap_or(size);
        let mut received = 0u64;
        let mut last = Instant::now();
        let mut file = tokio::fs::File::create(&zip_path)
            .await
            .map_err(|e| format!("创建下载文件失败：{e}"))?;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            if token.is_cancelled() {
                return Err("已取消下载".to_string());
            }
            let chunk = chunk.map_err(|e| format!("下载中断：{e}"))?;
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("写入下载文件失败：{e}"))?;
            received += chunk.len() as u64;
            if last.elapsed() > Duration::from_millis(200) || (total > 0 && received >= total) {
                last = Instant::now();
                report(
                    app,
                    &DownloadProgress {
                        version: clean.clone(),
                        phase: "downloading".into(),
                        received,
                        total,
                        percent: if total > 0 {
                            ((received * 100 / total).min(100)) as u32
                        } else {
                            0
                        },
                        error: None,
                    },
                );
            }
        }
        file.flush().await.ok();
        drop(file);

        report(
            app,
            &DownloadProgress {
                version: clean.clone(),
                phase: "extracting".into(),
                received: size,
                total: size,
                percent: 100,
                error: None,
            },
        );

        let zip_path_clone = zip_path.clone();
        let extract_dir_clone = extract_dir.clone();
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            extract_archive(&zip_path_clone, &extract_dir_clone)
        })
        .await
        .map_err(|e| format!("解压失败：{e}"))??;

        let frpc_name = binary_name("frpc");
        let frps_name = binary_name("frps");
        let frpc = find_file(&extract_dir, &frpc_name);
        let frps = find_file(&extract_dir, &frps_name);
        if frpc.is_none() && frps.is_none() {
            return Err(format!("下载包中未找到 {frpc_name} 或 {frps_name}"));
        }
        let target_dir = paths.version_dir(&clean);
        fs::create_dir_all(&target_dir).map_err(|e| format!("创建版本目录失败：{e}"))?;
        if let Some(frpc) = frpc {
            install_binary(&frpc, &target_dir.join(&frpc_name))?;
        }
        let frps_target_dir = paths.frps_version_dir(&clean);
        fs::create_dir_all(&frps_target_dir).map_err(|e| format!("创建版本目录失败：{e}"))?;
        if let Some(frps) = frps {
            install_binary(&frps, &frps_target_dir.join(&frps_name))?;
        }
        if let Some(license) = find_file(&extract_dir, "LICENSE") {
            let _ = fs::copy(&license, target_dir.join("LICENSE"));
            let _ = fs::copy(license, frps_target_dir.join("LICENSE"));
        }

        report(
            app,
            &DownloadProgress {
                version: clean.clone(),
                phase: "done".into(),
                received: size,
                total: size,
                percent: 100,
                error: None,
            },
        );
        Ok::<String, String>(clean.clone())
    }
    .await;

    if let Err(error) = &result {
        report(
            app,
            &DownloadProgress {
                version: clean.clone(),
                phase: "error".into(),
                error: Some(error.clone()),
                ..Default::default()
            },
        );
    }
    let _ = fs::remove_file(&zip_path);
    let _ = fs::remove_dir_all(&extract_dir);
    result
}

fn platform_marker() -> (&'static str, &'static str) {
    if cfg!(target_os = "windows") {
        ("windows_amd64", ".zip")
    } else if cfg!(target_arch = "aarch64") {
        ("linux_arm64", ".tar.gz")
    } else {
        ("linux_amd64", ".tar.gz")
    }
}

fn binary_name(name: &str) -> String {
    if cfg!(target_os = "windows") {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        if let Ok(meta) = fs::metadata(path) {
            let mut permissions = meta.permissions();
            permissions.set_mode(0o755);
            let _ = fs::set_permissions(path, permissions);
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn install_binary(source: &Path, dest: &Path) -> Result<(), String> {
    let name = dest
        .file_name()
        .map(|v| v.to_string_lossy().to_string())
        .unwrap_or_else(|| "frp".to_string());
    let parent = dest.parent().ok_or_else(|| format!("安装 {name} 失败：目标目录无效"))?;
    fs::create_dir_all(parent).map_err(|e| format!("创建版本目录失败：{e}"))?;

    #[cfg(unix)]
    {
        let tmp = parent.join(format!(".{name}.{}.tmp", crate::frpc::now_millis()));
        let _ = fs::remove_file(&tmp);
        fs::copy(source, &tmp).map_err(|e| format!("安装 {name} 失败：{e}"))?;
        make_executable(&tmp);
        // Rename over the old binary so a running frpc/frps does not cause ETXTBSY.
        if let Err(e) = fs::rename(&tmp, dest) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("安装 {name} 失败：{e}"));
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::copy(source, dest).map_err(|e| format!("安装 {name} 失败：{e}"))?;
        make_executable(dest);
        Ok(())
    }
}

pub(crate) fn extract_archive(archive: &Path, target: &Path) -> Result<(), String> {
    let name = archive
        .file_name()
        .map(|v| v.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        fs::create_dir_all(target).map_err(|e| format!("创建解压目录失败：{e}"))?;
        let file = File::open(archive).map_err(|e| format!("打开压缩包失败：{e}"))?;
        let decoder = flate2::read::GzDecoder::new(file);
        let mut tar = tar::Archive::new(decoder);
        tar.unpack(target).map_err(|e| format!("解压 tar.gz 失败：{e}"))?;
        Ok(())
    } else {
        extract_zip(archive, target)
    }
}

pub(crate) fn extract_zip(zip_path: &Path, target: &Path) -> Result<(), String> {
    fs::create_dir_all(target).map_err(|e| format!("创建解压目录失败：{e}"))?;
    let file = fs::File::open(zip_path).map_err(|e| format!("打开压缩包失败：{e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("读取压缩包失败：{e}"))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩包条目失败：{e}"))?;
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let out_path = target.join(name);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).ok();
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).ok();
        }
        let mut out = fs::File::create(&out_path).map_err(|e| format!("解压文件失败：{e}"))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("解压文件失败：{e}"))?;
    }
    Ok(())
}

pub(crate) fn find_file(root: &Path, name: &str) -> Option<PathBuf> {
    for entry in walkdir::WalkDir::new(root).into_iter().flatten() {
        if entry.file_type().is_file()
            && entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(name)
        {
            return Some(entry.path().to_path_buf());
        }
    }
    None
}

pub fn import_local(paths: &AppPaths, file_path: &Path, target: &str) -> Result<String, String> {
    let target_name = binary_name(target);
    let frpc_name = binary_name("frpc");
    let frps_name = binary_name("frps");
    if !file_path.exists() {
        return Err("文件不存在".into());
    }
    let ext = file_path
        .extension()
        .map(|v| v.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let is_archive = ext == "zip" || ext == "tar.gz" || ext == "tgz";
    let extract_dir = paths
        .temp_dir()
        .join(format!("import_{}", crate::frpc::now_millis()));
    let result = (|| {
        let exe = if is_archive {
            extract_archive(file_path, &extract_dir)?;
            find_file(&extract_dir, &target_name)
                .ok_or_else(|| format!("压缩包中未找到 {target_name}"))?
        } else {
            let name = file_path
                .file_name()
                .map(|v| v.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if !name.contains(target) {
                return Err(format!(
                    "请选择 {target_name} 文件或包含该文件的 zip/tar.gz 压缩包"
                ));
            }
            file_path.to_path_buf()
        };
        let version = probe_version(&exe)
            .map(|v| sanitize_version(&v))
            .or_else(|| {
                guess_version_from_filename(
                    &file_path
                        .file_name()
                        .map(|v| v.to_string_lossy().to_string())
                        .unwrap_or_default(),
                )
            })
            .unwrap_or_else(|| {
                format!(
                    "custom-{}",
                    chrono::Local::now().format("%Y%m%d%H%M%S")
                )
            });
        let target_dir = paths.version_dir(&version);
        fs::create_dir_all(&target_dir).map_err(|e| format!("创建版本目录失败：{e}"))?;
        let frps_dir = paths.frps_version_dir(&version);
        fs::create_dir_all(&frps_dir).map_err(|e| format!("创建版本目录失败：{e}"))?;
        if is_archive {
            if let Some(frpc) = find_file(&extract_dir, &frpc_name) {
                install_binary(&frpc, &target_dir.join(&frpc_name))?;
            }
            if let Some(frps) = find_file(&extract_dir, &frps_name) {
                install_binary(&frps, &frps_dir.join(&frps_name))?;
            }
        } else if target == "frps" {
            install_binary(&exe, &frps_dir.join(&frps_name))?;
        } else {
            install_binary(&exe, &target_dir.join(&frpc_name))?;
        }
        Ok::<String, String>(version)
    })();
    let _ = fs::remove_dir_all(&extract_dir);
    result
}
