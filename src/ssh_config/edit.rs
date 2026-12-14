use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use super::parser::{split_args, split_line};
use super::{canonical, SshConfig, SshHost};

const INDENT: &str = "    ";

/// Onde um host está, e como ele estava quando foi lido.
#[derive(Debug, Clone)]
pub struct HostLocation {
    pub file: PathBuf,
    pub lines: Range<usize>,
    pub names: Vec<String>,
}

impl From<&SshHost> for HostLocation {
    fn from(host: &SshHost) -> Self {
        Self { file: host.source_file.clone(), lines: host.lines.clone(), names: host.names.clone() }
    }
}

/// O que o formulário quer gravar: os nomes e as diretivas que ele controla.
/// Uma diretiva com lista vazia é removida do bloco.
#[derive(Debug, Clone)]
pub struct HostSpec {
    pub names: Vec<String>,
    pub fields: Vec<(&'static str, Vec<String>)>,
}

#[derive(Debug, Clone)]
pub enum Change {
    Add { file: PathBuf, block: Vec<String> },
    Replace { host: HostLocation, block: Vec<String> },
    Move { host: HostLocation, to: PathBuf, block: Vec<String> },
    Remove { host: HostLocation },
}

impl Change {
    /// Arquivo que será escrito (o de destino, no caso de mover).
    pub fn target(&self) -> &Path {
        match self {
            Change::Add { file, .. } | Change::Move { to: file, .. } => file,
            Change::Replace { host, .. } | Change::Remove { host } => &host.file,
        }
    }

    pub fn block(&self) -> &[String] {
        match self {
            Change::Add { block, .. } | Change::Replace { block, .. } | Change::Move { block, .. } => block,
            Change::Remove { .. } => &[],
        }
    }
}

fn quote(name: &str) -> String {
    if name.contains(char::is_whitespace) {
        format!("\"{name}\"")
    } else {
        name.to_string()
    }
}

fn host_line(indent: &str, names: &[String]) -> String {
    let names: Vec<String> = names.iter().map(|n| quote(n)).collect();
    format!("{indent}Host {}", names.join(" "))
}

/// Bloco para um host novo.
pub fn render_new(spec: &HostSpec) -> Vec<String> {
    let mut out = vec![host_line("", &spec.names)];
    for (key, values) in &spec.fields {
        out.extend(values.iter().map(|v| format!("{INDENT}{key} {v}")));
    }
    out
}

/// Reescreve um bloco existente: troca só as diretivas que o formulário
/// controla, na posição em que já estavam, e mantém o resto intacto.
pub fn render_edit(original: &[String], spec: &HostSpec) -> Vec<String> {
    let leading_ws = |line: &str| line[..line.len() - line.trim_start().len()].to_string();
    let indent = original
        .iter()
        .skip(1)
        .find(|l| split_line(l).is_some())
        .map(|l| leading_ws(l))
        .unwrap_or_else(|| INDENT.to_string());

    let mut out = Vec::with_capacity(original.len());
    let mut emitted = HashSet::new();
    for (i, line) in original.iter().enumerate() {
        if i == 0 {
            out.push(host_line(&leading_ws(line), &spec.names));
            continue;
        }
        let managed = split_line(line).and_then(|(key, _)| {
            spec.fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|f| (key, f))
        });
        match managed {
            None => out.push(line.clone()),
            Some((written_key, (key, values))) => {
                if emitted.insert(*key) {
                    let ws = leading_ws(line);
                    out.extend(values.iter().map(|v| format!("{ws}{written_key} {v}")));
                }
            }
        }
    }
    for (key, values) in &spec.fields {
        if !emitted.contains(key) {
            out.extend(values.iter().map(|v| format!("{indent}{key} {v}")));
        }
    }
    out
}

fn read_lines(path: &Path) -> Result<Vec<String>> {
    match fs::read_to_string(path) {
        Ok(c) => Ok(c.lines().map(str::to_string).collect()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("lendo {}", path.display())),
    }
}

fn write_lines(path: &Path, lines: &[String]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("criando {}", parent.display()))?;
    }
    let mut content = lines.join("\n");
    if !content.is_empty() {
        content.push('\n');
    }
    // fs::write mantém permissões e links simbólicos (ex.: dotfiles via stow).
    fs::write(path, content).with_context(|| format!("gravando {}", path.display()))
}

/// Lê o arquivo e confere se o bloco ainda está onde estava quando foi lido.
fn checked_lines(host: &HostLocation) -> Result<Vec<String>> {
    let lines = read_lines(&host.file)?;
    let still_there = lines
        .get(host.lines.start)
        .and_then(|l| split_line(l))
        .filter(|(key, _)| key.eq_ignore_ascii_case("host"))
        .is_some_and(|(_, value)| split_args(value) == host.names)
        && host.lines.end <= lines.len();
    if !still_there {
        bail!(
            "{} mudou desde a leitura; recarregue com 'r' e tente de novo",
            host.file.display()
        );
    }
    Ok(lines)
}

/// Linhas atuais do bloco, para montar a edição.
pub fn read_block(host: &HostLocation) -> Result<Vec<String>> {
    Ok(checked_lines(host)?[host.lines.clone()].to_vec())
}

fn is_blank(line: Option<&String>) -> bool {
    line.is_some_and(|l| l.trim().is_empty())
}

fn remove_block(host: &HostLocation) -> Result<()> {
    let mut lines = checked_lines(host)?;
    let start = host.lines.start;
    lines.drain(host.lines.clone());
    // Não deixa duas linhas vazias juntas (nem uma no início ou no fim).
    while is_blank(lines.get(start)) && (start == 0 || is_blank(lines.get(start - 1)) || start + 1 >= lines.len()) {
        lines.remove(start);
    }
    while is_blank(lines.last()) {
        lines.pop();
    }
    write_lines(&host.file, &lines)
}

fn replace_block(host: &HostLocation, block: &[String]) -> Result<()> {
    let mut lines = checked_lines(host)?;
    lines.splice(host.lines.clone(), block.iter().cloned());
    write_lines(&host.file, &lines)
}

fn append_block(file: &Path, block: &[String]) -> Result<()> {
    let mut lines = read_lines(file)?;
    while is_blank(lines.last()) {
        lines.pop();
    }
    if !lines.is_empty() {
        lines.push(String::new());
    }
    lines.extend(block.iter().cloned());
    write_lines(file, &lines)
}

/// Garante que o arquivo seja lido a partir do config principal.
fn ensure_included(config: &SshConfig, file: &Path) -> Result<()> {
    let main = config.main_config_path();
    let file = canonical(file);
    if file == canonical(&main) || config.files.contains(&file) {
        return Ok(());
    }
    let include = format!("Include {}", file.display());
    let mut lines = read_lines(&main)?;
    if lines.iter().any(|l| l.trim() == include) {
        return Ok(());
    }
    // Include precisa vir antes dos blocos Host para valer para todos.
    let mut new = vec![include];
    if !lines.is_empty() && !lines[0].trim_start().starts_with("Include") {
        new.push(String::new());
    }
    lines.splice(0..0, new);
    write_lines(&main, &lines)
}

pub fn apply(config: &SshConfig, change: &Change) -> Result<()> {
    match change {
        Change::Add { file, block } => {
            append_block(file, block)?;
            ensure_included(config, file)
        }
        Change::Replace { host, block } => replace_block(host, block),
        Change::Move { host, to, block } => {
            // Confere a origem antes de gravar o destino e grava o destino antes
            // de apagar a origem, para nunca perder o host. O Include vem por
            // último porque desloca as linhas do config principal.
            checked_lines(host)?;
            append_block(to, block)?;
            remove_block(host)?;
            ensure_included(config, to)
        }
        Change::Remove { host } => remove_block(host),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn setup(main: &str) -> (TempDir, SshConfig) {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("config"), main).unwrap();
        let config = SshConfig::load(dir.path()).unwrap();
        (dir, config)
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn spec(names: &[&str], fields: &[(&'static str, &[&str])]) -> HostSpec {
        HostSpec {
            names: names.iter().map(|s| s.to_string()).collect(),
            fields: fields.iter().map(|(k, v)| (*k, v.iter().map(|s| s.to_string()).collect())).collect(),
        }
    }

    fn location(config: &SshConfig, name: &str) -> HostLocation {
        config.find_host(name).unwrap().into()
    }

    const SAMPLE: &str = "Include outro\n\n# web\nHost web w1\n  HostName old\n  ProxyJump bastion\n  LocalForward 1 a:1\n  LocalForward 2 b:2\n  User u\n\n# banco\nHost db\n  HostName db.lan\n";

    #[test]
    fn edit_keeps_unmanaged_directives_and_comments() {
        let (dir, config) = setup(SAMPLE);
        let host = location(&config, "web");
        let original = read_block(&host).unwrap();
        let block = render_edit(
            &original,
            &spec(&["web", "w2"], &[("HostName", &["new"]), ("User", &[]), ("LocalForward", &["3 c:3"]), ("Port", &["2222"])]),
        );
        config.apply(&Change::Replace { host, block }).unwrap();
        assert_eq!(
            read(&dir.path().join("config")),
            "Include outro\n\n# web\nHost web w2\n  HostName new\n  ProxyJump bastion\n  LocalForward 3 c:3\n  Port 2222\n\n# banco\nHost db\n  HostName db.lan\n"
        );
    }

    #[test]
    fn remove_keeps_includes_and_neighbour_comments() {
        let (dir, config) = setup("Host a\n  User x\n\n# b\nHost b\n  User y\n\nInclude extra\nHost c\n");
        config.apply(&Change::Remove { host: location(&config, "b") }).unwrap();
        assert_eq!(read(&dir.path().join("config")), "Host a\n  User x\n\n# b\n\nInclude extra\nHost c\n");
    }

    #[test]
    fn remove_last_host_trims_trailing_blank_lines() {
        let (dir, config) = setup("Host a\n\nHost b\n  User y\n");
        config.apply(&Change::Remove { host: location(&config, "b") }).unwrap();
        assert_eq!(read(&dir.path().join("config")), "Host a\n");
    }

    #[test]
    fn remove_is_case_insensitive_and_matches_exact_names() {
        let (dir, config) = setup("host web-2\n  User a\nHOST web\n  User b\n");
        config.apply(&Change::Remove { host: location(&config, "web") }).unwrap();
        assert_eq!(read(&dir.path().join("config")), "host web-2\n  User a\n");
    }

    #[test]
    fn add_to_new_folder_adds_include_once() {
        let (dir, config) = setup("Host a\n");
        let file = config.file_for_folder("work");
        let block = render_new(&spec(&["n"], &[("HostName", &["1.2.3.4"]), ("User", &[])]));
        config.apply(&Change::Add { file: file.clone(), block }).unwrap();
        let include = format!("Include {}", canonical(&file).display());
        assert_eq!(read(&dir.path().join("config")), format!("{include}\n\nHost a\n"));
        assert_eq!(read(&file), "Host n\n    HostName 1.2.3.4\n");

        let config = SshConfig::load(dir.path()).unwrap();
        let block = render_new(&spec(&["m"], &[]));
        config.apply(&Change::Add { file: file.clone(), block }).unwrap();
        assert_eq!(read(&file), "Host n\n    HostName 1.2.3.4\n\nHost m\n");
        assert_eq!(read(&dir.path().join("config")).matches("Include").count(), 1);
    }

    #[test]
    fn add_to_main_config_creates_it_without_include() {
        let dir = TempDir::new().unwrap();
        let config = SshConfig::load(dir.path()).unwrap();
        let file = config.file_for_folder("");
        config.apply(&Change::Add { file, block: render_new(&spec(&["x"], &[])) }).unwrap();
        assert_eq!(read(&dir.path().join("config")), "Host x\n");
    }

    #[test]
    fn move_writes_destination_then_removes_source() {
        let (dir, config) = setup("Host a\n  User x\nHost b\n");
        let host = location(&config, "a");
        let block = read_block(&host).unwrap();
        let to = config.file_for_folder("other");
        config.apply(&Change::Move { host, to: to.clone(), block }).unwrap();
        assert_eq!(read(&to), "Host a\n  User x\n");
        assert!(read(&dir.path().join("config")).ends_with("\nHost b\n"));
        assert!(!read(&dir.path().join("config")).contains("Host a"));
    }

    #[test]
    fn refuses_to_write_when_file_changed_externally() {
        let (dir, config) = setup("Host a\nHost b\n");
        let host = location(&config, "b");
        fs::write(dir.path().join("config"), "Host b\nHost a\n").unwrap();
        let err = config.apply(&Change::Remove { host }).unwrap_err();
        assert!(err.to_string().contains("recarregue"));
        assert_eq!(read(&dir.path().join("config")), "Host b\nHost a\n");
    }

    #[test]
    fn quotes_names_with_spaces() {
        assert_eq!(render_new(&spec(&["a b", "c"], &[]))[0], "Host \"a b\" c");
    }
}
