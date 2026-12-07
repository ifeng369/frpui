use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub root: PathBuf,
}

impl AppPaths {
    pub fn new() -> Self {
        let root = std::env::var_os("FRPUI_DATA_DIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                dirs::data_local_dir()
                    .or_else(dirs::home_dir)
                    .unwrap_or_else(std::env::temp_dir)
                    .join("FrpUI")
            });
        let paths = Self { root };
        for dir in [
            paths.root.clone(),
            paths.versions_dir(),
            paths.frps_versions_dir(),
            paths.logs_dir(),
            paths.cache_dir(),
            paths.temp_dir(),
        ] {
            let _ = fs::create_dir_all(dir);
        }
        paths
    }

    pub fn versions_dir(&self) -> PathBuf {
        self.root.join("frpc")
    }

    pub fn frps_versions_dir(&self) -> PathBuf {
        self.root.join("frps")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.root.join("cache")
    }

    pub fn temp_dir(&self) -> PathBuf {
        self.root.join("tmp")
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.json")
    }

    pub fn log_file(&self) -> PathBuf {
        self.logs_dir().join("frpc.log")
    }

    pub fn frps_log_file(&self) -> PathBuf {
        self.logs_dir().join("frps.log")
    }

    pub fn toml_file(&self) -> PathBuf {
        self.root.join("frpc.toml")
    }

    pub fn ini_file(&self) -> PathBuf {
        self.root.join("frpc.ini")
    }

    pub fn frps_toml_file(&self) -> PathBuf {
        self.root.join("frps.toml")
    }

    pub fn frps_ini_file(&self) -> PathBuf {
        self.root.join("frps.ini")
    }

    pub fn frps_channels_file(&self) -> PathBuf {
        self.root.join("frps-channels.json")
    }

    pub fn version_dir(&self, version: &str) -> PathBuf {
        self.versions_dir().join(sanitize_version(version))
    }

    pub fn version_exe(&self, version: &str) -> PathBuf {
        let name = if cfg!(windows) { "frpc.exe" } else { "frpc" };
        self.version_dir(version).join(name)
    }

    pub fn frps_version_dir(&self, version: &str) -> PathBuf {
        self.frps_versions_dir().join(sanitize_version(version))
    }

    pub fn frps_version_exe(&self, version: &str) -> PathBuf {
        let name = if cfg!(windows) { "frps.exe" } else { "frps" };
        self.frps_version_dir(version).join(name)
    }
}

pub fn sanitize_version(version: &str) -> String {
    let cleaned: String = version
        .trim()
        .trim_start_matches(['v', 'V'])
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if cleaned.is_empty() {
        "unknown".into()
    } else {
        cleaned
    }
}

pub fn file_size(path: &Path) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}
