use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::ssh_config::expand_tilde;

/// Configuração em `~/.config/lazysshrs` (TOML).
#[derive(Debug, Serialize, Deserialize)]
pub struct AppConfig {
    /// Pasta com o `config` principal do ssh. Aceita `~`.
    pub workdir: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self { workdir: "~/.ssh".to_string() }
    }
}

impl AppConfig {
    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        if path.exists() {
            let content = fs::read_to_string(&path).with_context(|| format!("lendo {}", path.display()))?;
            toml::from_str(&content).with_context(|| format!("interpretando {}", path.display()))
        } else {
            let config = Self::default();
            config.save()?;
            Ok(config)
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, toml::to_string_pretty(self)?).with_context(|| format!("gravando {}", path.display()))
    }

    fn path() -> Result<PathBuf> {
        let home = home::home_dir().context("diretório home não encontrado")?;
        Ok(home.join(".config").join("lazysshrs"))
    }

    pub fn workdir(&self) -> PathBuf {
        expand_tilde(&self.workdir)
    }
}
