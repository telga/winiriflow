use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub psk: String,
    pub name: String,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default = "default_true")]
    pub auto_connect: bool,
    #[serde(default = "default_layout")]
    pub layout: String,
}

fn default_true() -> bool {
    true
}

fn default_layout() -> String {
    "jp".into()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: "192.168.1.1".into(),
            port: protocol::DEFAULT_PORT,
            psk: "change-me".into(),
            name: "niri".into(),
            autostart: false,
            auto_connect: true,
            layout: default_layout(),
        }
    }
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        if let Some(path) = configured_path() {
            return Ok(path);
        }
        let dirs = directories::ProjectDirs::from("dev", "WiniriFlow", "winiriflow")
            .context("project dirs")?;
        Ok(dirs.config_dir().join("config.toml"))
    }

    pub fn load() -> Self {
        let mut cfg = Self::default();
        for path in load_paths() {
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(parsed) = toml::from_str::<Config>(&text) {
                    cfg = parsed;
                    break;
                }
            }
        }
        if cfg.layout.trim().is_empty() {
            cfg.layout = default_layout();
        }
        cfg
    }

    pub fn persist_layout(&self) {
        let Ok(path) = Self::user_path() else {
            return;
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        if text.contains("layout") {
            return;
        }
        let _ = self.save();
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn host_addr(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

fn configured_path() -> Option<PathBuf> {
    std::env::var_os("WINIRIFLOW_CONFIG").map(PathBuf::from)
}

fn load_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(path) = configured_path() {
        paths.push(path);
    }
    if let Ok(path) = Config::user_path() {
        paths.push(path);
    }
    paths.push(Path::new("/etc/winiriflow/config.toml").to_path_buf());
    paths
}

impl Config {
    fn user_path() -> Result<PathBuf> {
        let dirs = directories::ProjectDirs::from("dev", "WiniriFlow", "winiriflow")
            .context("project dirs")?;
        Ok(dirs.config_dir().join("config.toml"))
    }
}
