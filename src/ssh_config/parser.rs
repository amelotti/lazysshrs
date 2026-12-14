use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::{canonical, expand_tilde, Directive, Entry, SshConfig, SshHost};

/// Limite de profundidade de `Include`, o mesmo do OpenSSH.
const MAX_INCLUDE_DEPTH: usize = 16;

pub fn load(workdir: &Path) -> Result<SshConfig> {
    let mut config = SshConfig {
        entries: Vec::new(),
        files: Vec::new(),
        workdir: workdir.to_path_buf(),
    };
    let main = workdir.join("config");
    let mut visited = HashSet::new();
    if let Some(entries) = load_file(&config, &main, 0, &mut visited)? {
        config.entries = entries;
    }
    config.files = visited.into_iter().collect();
    config.files.sort();
    Ok(config)
}

/// Lê um arquivo e seus includes. `None` se o arquivo não existe ou já foi lido.
fn load_file(
    config: &SshConfig,
    path: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
) -> Result<Option<Vec<Entry>>> {
    let path = canonical(path);
    if depth > MAX_INCLUDE_DEPTH || !path.is_file() || !visited.insert(path.clone()) {
        return Ok(None);
    }
    let content = match fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            visited.remove(&path);
            return Ok(None);
        }
        Err(e) => return Err(e).with_context(|| format!("lendo {}", path.display())),
    };
    parse(config, &content, &path, depth, visited).map(Some)
}

/// Divide uma linha em chave e valor. Aceita `Chave Valor`, `Chave=Valor`
/// e `Chave = Valor`, com espaços ou tabs.
pub(super) fn split_line(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(line.len());
    let (key, rest) = line.split_at(end);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest).trim();
    Some((key, rest))
}

/// Separa uma lista de argumentos respeitando aspas duplas.
pub fn split_args(value: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in value.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

/// Um host só de padrões (`*`, `*.dominio`, `!x`) define padrões, não é um
/// destino de conexão, e fica fora da lista.
fn is_pattern(name: &str) -> bool {
    name.contains(['*', '?']) || name.starts_with('!')
}

fn parse(
    config: &SshConfig,
    content: &str,
    path: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    let mut current: Option<SshHost> = None;
    let mut in_match = false;
    // Depois de inserir hosts de um include, os hosts seguintes deste arquivo
    // ganham um novo cabeçalho, para não parecerem parte do include.
    let mut needs_header = false;

    let finish = |host: Option<SshHost>, entries: &mut Vec<Entry>, needs_header: &mut bool| {
        if let Some(host) = host {
            if host.names.iter().all(|n| is_pattern(n)) {
                return;
            }
            if *needs_header {
                entries.push(Entry::Group { label: config.label_for(path) });
                *needs_header = false;
            }
            entries.push(Entry::Host(host));
        }
    };

    for (idx, line) in content.lines().enumerate() {
        let Some((key, value)) = split_line(line) else { continue };

        match key.to_ascii_lowercase().as_str() {
            "host" => {
                finish(current.take(), &mut entries, &mut needs_header);
                in_match = false;
                let names = split_args(value);
                if names.is_empty() {
                    continue;
                }
                current = Some(SshHost {
                    names,
                    directives: Vec::new(),
                    source_file: path.to_path_buf(),
                    lines: idx..idx + 1,
                });
            }
            "match" => {
                finish(current.take(), &mut entries, &mut needs_header);
                in_match = true;
            }
            // Include sem recuo é de nível superior: fecha o bloco atual. Com
            // recuo dentro de Host/Match (inclusão condicional no ssh), vira
            // uma diretiva comum do host, sem ser seguido.
            "include" if (current.is_none() && !in_match) || !line.starts_with(char::is_whitespace) => {
                finish(current.take(), &mut entries, &mut needs_header);
                in_match = false;
                for pattern in split_args(value) {
                    for file in resolve_include(&config.workdir, &pattern) {
                        let Some(child) = load_file(config, &file, depth + 1, visited)? else {
                            continue;
                        };
                        if child.iter().any(|e| matches!(e, Entry::Host(_))) {
                            if !matches!(child.first(), Some(Entry::Group { .. })) {
                                entries.push(Entry::Group { label: config.label_for(&canonical(&file)) });
                            }
                            entries.extend(child);
                            needs_header = true;
                        }
                    }
                }
            }
            _ => {
                if let Some(host) = current.as_mut() {
                    host.directives.push(Directive { key: key.to_string(), value: value.to_string() });
                    host.lines.end = idx + 1;
                }
            }
        }
    }
    finish(current.take(), &mut entries, &mut needs_header);
    Ok(entries)
}

/// Resolve um argumento de `Include`: `~`, caminho absoluto ou relativo ao
/// workdir (como o ssh faz com `~/.ssh`), com suporte a glob.
fn resolve_include(workdir: &Path, pattern: &str) -> Vec<PathBuf> {
    let path = expand_tilde(pattern);
    let path = if path.is_absolute() { path } else { workdir.join(path) };
    let text = path.to_string_lossy();
    if text.contains(['*', '?', '[']) {
        let mut files: Vec<PathBuf> = glob::glob(&text)
            .map(|paths| paths.filter_map(Result::ok).filter(|p| p.is_file()).collect())
            .unwrap_or_default();
        files.sort();
        files
    } else {
        vec![path]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn write(dir: &Path, rel: &str, content: &str) -> PathBuf {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn names(config: &SshConfig) -> Vec<String> {
        config
            .entries
            .iter()
            .map(|e| match e {
                Entry::Group { label } => format!("[{label}]"),
                Entry::Host(h) => h.name().to_string(),
            })
            .collect()
    }

    #[test]
    fn split_line_accepts_all_separators() {
        assert_eq!(split_line("HostName example.com"), Some(("HostName", "example.com")));
        assert_eq!(split_line("\tPort\t2222"), Some(("Port", "2222")));
        assert_eq!(split_line("User=root"), Some(("User", "root")));
        assert_eq!(split_line("User = root"), Some(("User", "root")));
        assert_eq!(split_line("  # comentário"), None);
        assert_eq!(split_line("   "), None);
    }

    #[test]
    fn split_args_respects_quotes() {
        assert_eq!(split_args(r#"a "b c"  d"#), vec!["a", "b c", "d"]);
    }

    #[test]
    fn missing_main_config_is_empty() {
        let dir = TempDir::new().unwrap();
        let config = SshConfig::load(dir.path()).unwrap();
        assert!(config.entries.is_empty());
        assert!(config.files.is_empty());
    }

    #[test]
    fn parses_hosts_aliases_and_ranges() {
        let dir = TempDir::new().unwrap();
        write(
            dir.path(),
            "config",
            "# topo\nHost web w1 \"w 2\"\n    HostName 10.0.0.1\n    LocalForward 8080 localhost:80\n    LocalForward 9090 localhost:90\n\n# comentário do próximo\nHost db\n\tUser=postgres\n",
        );
        let config = SshConfig::load(dir.path()).unwrap();
        let hosts: Vec<_> = config.hosts().collect();
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].names, vec!["web", "w1", "w 2"]);
        assert_eq!(hosts[0].get("hostname"), Some("10.0.0.1"));
        assert_eq!(hosts[0].get_all("LocalForward").count(), 2);
        assert_eq!(hosts[0].lines, 1..5);
        assert_eq!(hosts[1].get("User"), Some("postgres"));
        assert_eq!(hosts[1].lines, 7..9);
    }

    #[test]
    fn skips_pattern_hosts_and_match_blocks() {
        let dir = TempDir::new().unwrap();
        write(
            dir.path(),
            "config",
            "Host a\n  User x\nMatch host b\n  User y\nHost *\n  ServerAliveInterval 30\nHost !c *.lan\nHost d\n",
        );
        let config = SshConfig::load(dir.path()).unwrap();
        let hosts: Vec<_> = config.hosts().collect();
        assert_eq!(hosts.iter().map(|h| h.name()).collect::<Vec<_>>(), vec!["a", "d"]);
        assert_eq!(hosts[0].directives.len(), 1, "Match não pode vazar para o host anterior");
        assert_eq!(hosts[0].lines, 0..2);
    }

    #[test]
    fn follows_includes_with_globs_relative_paths_and_cycles() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write(root, "config", "Include work/config\nInclude conf.d/*.conf\nHost main1\n");
        write(root, "work/config", "Include config\nHost w1\n");
        write(root, "conf.d/a.conf", "Host a1\n");
        write(root, "conf.d/b.conf", "Host b1\n");
        write(root, "conf.d/empty.conf", "# nada\n");
        let config = SshConfig::load(root).unwrap();
        assert_eq!(
            names(&config),
            vec!["[work]", "w1", "[conf.d/a.conf]", "a1", "[conf.d/b.conf]", "b1", "[config]", "main1"]
        );
        assert_eq!(config.files.len(), 5);
    }

    #[test]
    fn include_with_tilde_alone_does_not_panic() {
        let dir = TempDir::new().unwrap();
        write(dir.path(), "config", "Include ~\nHost x\n");
        let config = SshConfig::load(dir.path()).unwrap();
        assert_eq!(config.hosts().count(), 1);
    }

    #[test]
    fn unindented_include_after_host_is_top_level() {
        let dir = TempDir::new().unwrap();
        write(dir.path(), "w/config", "Host b\n");
        write(dir.path(), "config", "Host a\n  User u\nInclude w/config\n");
        let config = SshConfig::load(dir.path()).unwrap();
        assert_eq!(names(&config), vec!["a", "[w]", "b"]);
        assert_eq!(config.find_host("a").unwrap().lines, 0..2);
    }

    #[test]
    fn indented_include_inside_host_is_kept_as_directive() {
        let dir = TempDir::new().unwrap();
        write(dir.path(), "config", "Host x\n  Include extra\n  User u\n");
        let config = SshConfig::load(dir.path()).unwrap();
        let host = config.hosts().next().unwrap();
        assert_eq!(host.get("Include"), Some("extra"));
        assert_eq!(host.get("User"), Some("u"));
        assert_eq!(host.lines, 0..3);
    }
}
