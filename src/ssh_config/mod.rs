//! Modelo, leitura e escrita de arquivos `ssh_config`.
//!
//! Cada host guarda o arquivo de origem e o intervalo de linhas que ocupa nele.
//! Assim a edição e a remoção reescrevem só o bloco afetado e preservam
//! comentários, diretivas desconhecidas e o restante do arquivo.

mod edit;
mod parser;

use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::Result;

pub use parser::split_args;
pub use edit::{read_block, render_edit, render_new, Change, HostLocation, HostSpec};

/// Uma diretiva `Chave Valor` dentro de um bloco `Host`, na ordem do arquivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directive {
    /// Chave como escrita no arquivo (a comparação ignora maiúsculas).
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone)]
pub struct SshHost {
    /// Nomes da linha `Host` (o primeiro é o nome principal; os demais, aliases).
    pub names: Vec<String>,
    pub directives: Vec<Directive>,
    /// Arquivo de onde o host foi lido.
    pub source_file: PathBuf,
    /// Linhas `[início, fim)` do bloco no arquivo, da linha `Host` até a última
    /// diretiva. Comentários e linhas vazias depois do bloco ficam de fora.
    pub lines: Range<usize>,
}

impl SshHost {
    pub fn name(&self) -> &str {
        &self.names[0]
    }

    pub fn aliases(&self) -> &[String] {
        &self.names[1..]
    }

    /// Primeiro valor da diretiva (o que o `ssh` usaria).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.get_all(key).next()
    }

    pub fn get_all<'a>(&'a self, key: &str) -> impl Iterator<Item = &'a str> + 'a {
        let key = key.to_owned();
        self.directives
            .iter()
            .filter(move |d| d.key.eq_ignore_ascii_case(&key))
            .map(|d| d.value.as_str())
    }

    /// Endereço efetivo: `HostName` ou, na falta dele, o próprio nome do host.
    pub fn effective_hostname(&self) -> &str {
        self.get("HostName").unwrap_or(self.name())
    }

    /// Porta efetiva: `Port` ou 22.
    pub fn effective_port(&self) -> Result<u16, String> {
        match self.get("Port") {
            None => Ok(22),
            Some(p) => p.parse().map_err(|_| format!("porta inválida: {p}")),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Entry {
    /// Cabeçalho de grupo: hosts seguintes vêm deste arquivo.
    Group { label: String },
    Host(SshHost),
}

impl Entry {
    pub fn as_host(&self) -> Option<&SshHost> {
        match self {
            Entry::Host(h) => Some(h),
            Entry::Group { .. } => None,
        }
    }
}

pub struct SshConfig {
    pub entries: Vec<Entry>,
    /// Todos os arquivos lidos (principal e incluídos), já canonicalizados.
    pub files: Vec<PathBuf>,
    pub workdir: PathBuf,
}

impl SshConfig {
    /// Lê `<workdir>/config` e todos os `Include`. Se o arquivo principal
    /// ainda não existir, devolve uma configuração vazia.
    pub fn load(workdir: &Path) -> Result<Self> {
        parser::load(workdir)
    }

    pub fn main_config_path(&self) -> PathBuf {
        self.workdir.join("config")
    }

    pub fn hosts(&self) -> impl Iterator<Item = &SshHost> {
        self.entries.iter().filter_map(Entry::as_host)
    }

    pub fn find_host(&self, name: &str) -> Option<&SshHost> {
        self.hosts().find(|h| h.names.iter().any(|n| n == name))
    }

    /// Pasta (relativa ao workdir) que representa o arquivo no formulário.
    /// String vazia representa o config principal.
    pub fn folder_of(&self, file: &Path) -> String {
        let workdir = canonical(&self.workdir);
        let parent = file.parent().unwrap_or(Path::new(""));
        match parent.strip_prefix(&workdir) {
            Ok(rel) => rel.to_string_lossy().into_owned(),
            Err(_) => parent.to_string_lossy().into_owned(),
        }
    }

    /// Arquivo usado para uma pasta digitada no formulário.
    pub fn file_for_folder(&self, folder: &str) -> PathBuf {
        let folder = folder.trim().trim_matches('/');
        if folder.is_empty() {
            self.main_config_path()
        } else {
            self.workdir.join(folder).join("config")
        }
    }

    pub fn apply(&self, change: &Change) -> Result<()> {
        edit::apply(self, change)
    }

    /// Rótulo curto de um arquivo para cabeçalhos de grupo.
    fn label_for(&self, file: &Path) -> String {
        let workdir = canonical(&self.workdir);
        let rel = file.strip_prefix(&workdir).unwrap_or(file);
        if rel == Path::new("config") {
            return "config".to_string();
        }
        if rel.file_name().is_some_and(|n| n == "config") {
            if let Some(parent) = rel.parent() {
                return parent.to_string_lossy().into_owned();
            }
        }
        rel.to_string_lossy().into_owned()
    }
}

/// Canonicaliza quando possível (o arquivo pode ainda não existir).
pub(crate) fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Expande `~` e `~/...` para o diretório home.
pub(crate) fn expand_tilde(value: &str) -> PathBuf {
    if value == "~" {
        return home::home_dir().unwrap_or_else(|| PathBuf::from("~"));
    }
    if let Some(rest) = value.strip_prefix("~/") {
        if let Some(home) = home::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(value)
}
