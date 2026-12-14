//! Configuração do próprio lazysshrs, gravada em `~/.config/lazysshrs` (TOML).
//!
//! Exemplo do arquivo:
//!
//! ```toml
//! workdir = "~/.ssh"
//! backup_keep = 20    # versões guardadas por arquivo; 0 desliga os backups
//! ```

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
// `serde` é a biblioteca padrão de fato para (de)serialização em Rust. Os
// traits `Serialize`/`Deserialize` dizem "este tipo sabe virar / ser lido de"
// qualquer formato suportado (JSON, TOML, YAML...). O formato em si fica em
// outro crate (aqui, `toml`).
use serde::{Deserialize, Serialize};

use crate::backup::Backups;
use crate::ssh_config::expand_tilde;

/// Quantas versões de backup guardar por arquivo, se a configuração não disser.
const DEFAULT_BACKUP_KEEP: usize = 20;

/// Função usada pelo serde para preencher `backup_keep` quando o campo não
/// existe no arquivo (veja o atributo `#[serde(default = ...)]` abaixo).
fn default_backup_keep() -> usize {
    DEFAULT_BACKUP_KEEP
}

/// Configuração em `~/.config/lazysshrs` (TOML).
///
/// O `#[derive(Serialize, Deserialize)]` gera, em tempo de compilação, o
/// código que converte esta struct de e para TOML. Cada campo vira uma chave
/// com o mesmo nome. Sem reflexão em tempo de execução: é tudo código gerado
/// por *macros procedurais*.
#[derive(Debug, Serialize, Deserialize)]
pub struct AppConfig {
    /// Pasta com o `config` principal do ssh. Aceita `~`.
    pub workdir: String,
    /// Versões de backup guardadas por arquivo (0 desliga).
    ///
    /// Arquivos de configuração criados por versões antigas do app não têm
    /// este campo. Sem o `#[serde(default = ...)]`, ler um deles daria erro
    /// ("missing field"); com ele, o serde chama a função indicada e usa o
    /// valor devolvido. É assim que se adiciona campos a um formato salvo sem
    /// quebrar quem já o usa (*compatibilidade retroativa*).
    #[serde(default = "default_backup_keep")]
    pub backup_keep: usize,
}

/// Implementação manual de `Default` (em vez de `derive`), porque o padrão
/// de `String` seria vazio e queremos `~/.ssh`.
impl Default for AppConfig {
    fn default() -> Self {
        Self {
            workdir: "~/.ssh".to_string(),
            backup_keep: DEFAULT_BACKUP_KEEP,
        }
    }
}

impl AppConfig {
    /// Lê a configuração; na primeira execução, cria o arquivo com o padrão.
    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        if path.exists() {
            let content =
                fs::read_to_string(&path).with_context(|| format!("lendo {}", path.display()))?;
            // `toml::from_str` é genérico: descobre que deve gerar um
            // `AppConfig` pelo tipo de retorno da função (`Result<Self>`).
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
        // O `?` em `toml::to_string_pretty(self)?` converte o erro do toml em
        // `anyhow::Error` automaticamente, porque o anyhow implementa `From`
        // para qualquer tipo de erro padrão.
        fs::write(&path, toml::to_string_pretty(self)?)
            .with_context(|| format!("gravando {}", path.display()))
    }

    /// Caminho do arquivo de configuração.
    fn path() -> Result<PathBuf> {
        // `.context(...)` em um `Option` transforma `None` em erro com essa
        // mensagem (também vem do trait `Context` do anyhow).
        let home = home::home_dir().context("diretório home não encontrado")?;
        Ok(home.join(".config").join("lazysshrs"))
    }

    /// Workdir com o `~` expandido.
    pub fn workdir(&self) -> PathBuf {
        expand_tilde(&self.workdir)
    }

    /// Política de backup, ou `None` se estiver desligada (ou se não houver
    /// um diretório home onde guardar).
    pub fn backups(&self) -> Option<Backups> {
        if self.backup_keep == 0 {
            return None;
        }
        // `?` em uma função que devolve `Option`: se `default_dir()` for
        // `None`, a função devolve `None` na hora.
        Some(Backups::new(Backups::default_dir()?, self.backup_keep))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_without_backup_keep_still_loads() {
        let config: AppConfig = toml::from_str("workdir = \"~/.ssh\"\n").unwrap();
        assert_eq!(config.backup_keep, DEFAULT_BACKUP_KEEP);
    }

    #[test]
    fn zero_disables_backups() {
        let config: AppConfig = toml::from_str("workdir = \"~/.ssh\"\nbackup_keep = 0\n").unwrap();
        assert!(config.backups().is_none());
    }
}
