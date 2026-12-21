use crate::models::AppConfig;
use crate::paths::AppPaths;
use std::fs;
use std::io::Write;

fn migrate_settings(text: &str, cfg: &mut AppConfig) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return;
    };
    let Some(settings) = value.get("settings") else {
        return;
    };
    if settings.get("downloadPrefix").is_some() {
        return;
    }
    // 旧版本只有 downloadProxy 一个字段，前缀加速和代理加速共用。
    // 按旧模式把原值归位到对应字段，另一个字段恢复默认值。
    if cfg.settings.download_mode == "proxy" {
        cfg.settings.download_prefix = crate::models::DEFAULT_DOWNLOAD_PROXY.to_string();
    } else {
        cfg.settings.download_prefix = cfg.settings.download_proxy.clone();
        cfg.settings.download_proxy = String::new();
    }
}

pub fn load(paths: &AppPaths) -> AppConfig {
    let path = paths.config_file();
    if let Ok(text) = fs::read_to_string(&path) {
        match serde_json::from_str::<AppConfig>(&text) {
            Ok(mut cfg) => {
                migrate_settings(&text, &mut cfg);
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

    if !cfg.enabled_modes.frpc && !cfg.enabled_modes.frps {
        cfg.enabled_modes.frpc = true;
    }
    if cfg.default_view != "frps" {
        cfg.default_view = "frpc".into();
    }
    cfg.frps.bind_addr = cfg.frps.bind_addr.trim().to_string();
    if cfg.frps.bind_addr.is_empty() {
        cfg.frps.bind_addr = "0.0.0.0".into();
    }
    if cfg.frps.bind_port == 0 {
        cfg.frps.bind_port = 7000;
    }
    cfg.frps.token = cfg.frps.token.trim().to_string();
    cfg.frps.subdomain_host = cfg.frps.subdomain_host.trim().to_string();
    cfg.frps.allow_ports = cfg.frps.allow_ports.trim().to_string();
    if cfg.frps.vhost_http_port == Some(0) {
        cfg.frps.vhost_http_port = None;
    }
    if cfg.frps.vhost_https_port == Some(0) {
        cfg.frps.vhost_https_port = None;
    }
    if cfg.frps.log_level.trim().is_empty() {
        cfg.frps.log_level = "info".into();
    }

    for proxy in &mut cfg.proxies {
        if proxy.id.trim().is_empty() {
            proxy.id = crate::models::random_id();
        }
        proxy.name = proxy.name.trim().to_string();
        if proxy.proxy_type.trim().is_empty() {
            proxy.proxy_type = "tcp".into();
        }
        proxy.proxy_type = proxy.proxy_type.trim().to_lowercase();
        if proxy.server_addr.trim().is_empty() {
            proxy.server_addr = cfg.server.addr.clone();
            proxy.server_port = cfg.server.port;
            proxy.token = cfg.server.token.clone();
        } else {
            proxy.server_addr = proxy.server_addr.trim().to_string();
            if proxy.server_port == 0 {
                proxy.server_port = 7000;
            }
            proxy.token = proxy.token.trim().to_string();
        }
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

    cfg.settings.download_prefix = cfg.settings.download_prefix.trim().to_string();
    cfg.settings.download_proxy = cfg.settings.download_proxy.trim().to_string();
    if cfg.settings.download_mode != "proxy" {
        cfg.settings.download_mode = "prefix".into();
    }
    if cfg.settings.auto_start_frpc != cfg.settings.auto_start_frps {
        let enabled = cfg.settings.auto_start_frpc || cfg.settings.auto_start_frps;
        cfg.settings.auto_start_frpc = enabled;
        cfg.settings.auto_start_frps = enabled;
    }
    if cfg.window.size_version < 7 {
        cfg.window.width = 950;
        cfg.window.height = 650;
        cfg.window.size_version = 7;
    }
    if cfg.window.width != 950 {
        cfg.window.width = 950;
    }
    if cfg.window.height != 650 {
        cfg.window.height = 650;
    }
    if cfg.window.dpi == 0 {
        cfg.window.dpi = 96;
    }
}
