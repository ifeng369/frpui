use crate::models::{AppConfig, DEFAULT_DOWNLOAD_PROXY};
use crate::paths::AppPaths;
use std::fs;
use std::io::Write;

pub fn load(paths: &AppPaths) -> AppConfig {
    let path = paths.config_file();
    if let Ok(text) = fs::read_to_string(&path) {
        match serde_json::from_str::<AppConfig>(&text) {
            Ok(mut cfg) => {
                normalize(&mut cfg);
                return cfg;
            }
            Err(_) => {
                let _ = fs::rename(&path, path.with_extension("json.bak"));
            }
        }
    }
    let mut cfg = AppConfig::default();
    normalize(&mut cfg);
    cfg
}

pub fn save(paths: &AppPaths, cfg: &AppConfig) -> Result<(), String> {
    let mut value = cfg.clone();
    normalize(&mut value);
    let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
    let path = paths.config_file();
    let tmp = path.with_extension("json.tmp");
    let mut file = fs::File::create(&tmp).map_err(|e| format!("保存配置失败：{e}"))?;
    file.write_all(text.as_bytes())
        .map_err(|e| format!("保存配置失败：{e}"))?;
    file.sync_all().ok();
    fs::rename(&tmp, &path).map_err(|e| format!("保存配置失败：{e}"))?;
    Ok(())
}

pub fn normalize(cfg: &mut AppConfig) {
    cfg.server.addr = cfg.server.addr.trim().to_string();
    if cfg.server.port == 0 {
        cfg.server.port = 7000;
    }
    cfg.server.token = cfg.server.token.trim().to_string();

    for proxy in &mut cfg.proxies {
        if proxy.id.trim().is_empty() {
            proxy.id = crate::models::random_id();
        }
        proxy.name = proxy.name.trim().to_string();
        if proxy.proxy_type.trim().is_empty() {
            proxy.proxy_type = "tcp".into();
        }
        proxy.proxy_type = proxy.proxy_type.trim().to_lowercase();
        proxy.local_ip = if proxy.local_ip.trim().is_empty() {
            "127.0.0.1".into()
        } else {
            proxy.local_ip.trim().to_string()
        };
        let mut domains = Vec::new();
        for domain in &proxy.custom_domains {
            let value = domain.trim();
            if !value.is_empty()
                && !domains
                    .iter()
                    .any(|item: &String| item.eq_ignore_ascii_case(value))
            {
                domains.push(value.to_string());
            }
        }
        proxy.custom_domains = domains;
        if proxy.subdomain.as_deref().map(str::trim).unwrap_or("").is_empty() {
            proxy.subdomain = None;
        } else {
            proxy.subdomain = proxy.subdomain.take().map(|v| v.trim().to_string());
        }
        if proxy.secret_key.as_deref().map(str::trim).unwrap_or("").is_empty() {
            proxy.secret_key = None;
        } else {
            proxy.secret_key = proxy.secret_key.take().map(|v| v.trim().to_string());
        }
        if proxy.remark.as_deref().map(str::trim).unwrap_or("").is_empty() {
            proxy.remark = None;
        } else {
            proxy.remark = proxy.remark.take().map(|v| v.trim().to_string());
        }
    }

    cfg.settings.download_proxy = cfg.settings.download_proxy.trim().to_string();
    if cfg.settings.download_proxy.is_empty() {
        cfg.settings.download_proxy = DEFAULT_DOWNLOAD_PROXY.to_string();
    }
    if cfg.window.size_version < 5 {
        cfg.window.width = 900;
        cfg.window.height = 630;
        cfg.window.size_version = 5;
    }
    if cfg.window.width < 860 || cfg.window.width > 900 {
        cfg.window.width = 900;
    }
    if cfg.window.height < 590 || cfg.window.height > 630 {
        cfg.window.height = 630;
    }
    if cfg.window.dpi == 0 {
        cfg.window.dpi = 96;
    }
}
