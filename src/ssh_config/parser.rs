//! Leitura dos arquivos `ssh_config` e montagem de `SshConfig`.
//!
//! O formato é simples: cada linha é `Chave Valor`. Um bloco começa em
//! `Host nome...` e vai até o próximo `Host`, `Match` ou `Include` de nível
//! superior. `Include` puxa outros arquivos, que são lidos recursivamente.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

// `Context` é um *trait* do anyhow. Ao importá-lo, os tipos `Result` ganham o
// método `.with_context(...)`. Em Rust, métodos de um trait só ficam
// disponíveis quando o trait está no escopo, por isso o `use`.
use anyhow::{Context, Result};

// `super` é o módulo pai (`ssh_config`). Daqui importamos os tipos de dados.
use super::{canonical, expand_tilde, Directive, Entry, SshConfig, SshHost};

/// Limite de profundidade de `Include`, o mesmo do OpenSSH.
///
/// `const` é uma constante de compilação: o valor é embutido onde for usado.
/// Constantes exigem o tipo explícito (`usize`).
const MAX_INCLUDE_DEPTH: usize = 16;

/// Lê `<workdir>/config` e tudo o que ele incluir.
pub fn load(workdir: &Path) -> Result<SshConfig> {
    // Criamos a config vazia primeiro porque `load_file` precisa dela (para
    // saber o workdir e gerar rótulos), e só depois preenchemos as entradas.
    let mut config = SshConfig {
        entries: Vec::new(),
        files: Vec::new(),
        workdir: workdir.to_path_buf(),
    };
    let main = workdir.join("config");
    // `HashSet` é um conjunto: guarda valores únicos, com busca rápida. Aqui
    // registra os arquivos já lidos, para evitar laços (A inclui B, que
    // inclui A).
    let mut visited = HashSet::new();
    // `&mut visited` empresta o conjunto de forma *mutável*: `load_file` pode
    // alterá-lo. Rust permite um único empréstimo mutável por vez, o que
    // elimina por construção uma classe inteira de bugs de concorrência.
    //
    // `if let Some(entries) = ...?`: primeiro o `?` trata o `Result` (sai em
    // caso de erro), depois o `if let` trata o `Option` (arquivo ausente).
    if let Some(entries) = load_file(&config, &main, 0, &mut visited)? {
        config.entries = entries;
    }
    // `into_iter()` consome o conjunto (toma posse dele) e `collect()` monta
    // um `Vec`. O tipo de destino vem da declaração de `config.files`.
    config.files = visited.into_iter().collect();
    // A ordem de um `HashSet` é imprevisível; ordenamos para ter um
    // resultado estável.
    config.files.sort();
    Ok(config)
}

/// Lê um arquivo e seus includes. `None` se o arquivo não existe ou já foi lido.
///
/// O tipo de retorno `Result<Option<Vec<Entry>>>` combina duas ideias:
/// - `Err(...)`: algo deu errado (ex.: sem permissão de leitura).
/// - `Ok(None)`: nada a ler (arquivo ausente, diretório ou já visitado).
/// - `Ok(Some(entradas))`: arquivo lido com sucesso.
fn load_file(
    config: &SshConfig,
    path: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
) -> Result<Option<Vec<Entry>>> {
    let path = canonical(path);
    // `insert` devolve `false` se o valor já estava no conjunto, o que serve
    // ao mesmo tempo para registrar e para testar se já foi visitado.
    // `path.clone()` é necessário porque `insert` toma posse do valor e ainda
    // precisamos de `path` logo abaixo.
    if depth > MAX_INCLUDE_DEPTH || !path.is_file() || !visited.insert(path.clone()) {
        return Ok(None);
    }
    // `match` sobre o `Result` de leitura, com três casos:
    let content = match fs::read_to_string(&path) {
        Ok(c) => c,
        // *Guarda* (`if ...` depois do padrão): o caso só casa se a condição
        // também valer. O arquivo pode ter sumido entre o `is_file` e a
        // leitura, então tratamos "não encontrado" como "nada a ler".
        Err(e) if e.kind() == ErrorKind::NotFound => {
            visited.remove(&path);
            return Ok(None);
        }
        // Outros erros sobem com contexto. `with_context` recebe uma closure
        // para só montar a mensagem se houver erro (sem custo no caso feliz).
        Err(e) => return Err(e).with_context(|| format!("lendo {}", path.display())),
    };
    // `.map(Some)`: se `parse` der `Ok(v)`, vira `Ok(Some(v))`. `Some` também
    // é uma função (construtor de enum), por isso pode ser passado assim.
    parse(config, &content, &path, depth, visited).map(Some)
}

/// Divide uma linha em chave e valor. Aceita `Chave Valor`, `Chave=Valor`
/// e `Chave = Valor`, com espaços ou tabs.
///
/// Repare nos lifetimes *elididos* (omitidos): a assinatura completa seria
/// `fn split_line<'a>(line: &'a str) -> Option<(&'a str, &'a str)>`. Com
/// uma única referência de entrada, o compilador deduz que as de saída
/// apontam para ela. As duas partes devolvidas são fatias da linha original,
/// sem nenhuma cópia.
///
/// `pub(super)`: visível só para o módulo pai (`ssh_config`) e seus filhos,
/// o que inclui o `edit`.
pub(super) fn split_line(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    // `find` com uma closure devolve a posição (em bytes) do primeiro
    // caractere que satisfaz a condição. `c: char` anota o tipo do parâmetro
    // porque `find` aceita vários tipos de padrão e o compilador precisa
    // saber qual usamos.
    let end = line
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(line.len());
    // `split_at` divide a fatia em duas, na posição dada, devolvendo uma
    // *tupla*. `let (a, b) = ...` desestrutura a tupla em duas variáveis.
    let (key, rest) = line.split_at(end);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest).trim();
    Some((key, rest))
}

/// Separa uma lista de argumentos respeitando aspas duplas.
///
/// Exemplo: `a "b c" d` vira `["a", "b c", "d"]`. Uma pequena máquina de
/// estados que percorre caractere a caractere.
pub fn split_args(value: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    // `.chars()` itera por caracteres Unicode. Em Rust, `String` é sempre
    // UTF-8, e um caractere pode ocupar de 1 a 4 bytes.
    for c in value.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    // `std::mem::take` tira o valor de `current`, deixa uma
                    // `String` vazia no lugar e nos entrega o conteúdo antigo,
                    // sem copiar. Evita um `clone()` seguido de `clear()`.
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
    // `contains` aceita um array de caracteres: "contém algum destes?".
    name.contains(['*', '?']) || name.starts_with('!')
}

/// Interpreta o conteúdo de um arquivo, linha a linha.
fn parse(
    config: &SshConfig,
    content: &str,
    path: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    // O host em construção. `Option` porque pode não haver nenhum aberto
    // (antes do primeiro `Host`, ou depois de um `Match`).
    let mut current: Option<SshHost> = None;
    let mut in_match = false;
    // Depois de inserir hosts de um include, os hosts seguintes deste arquivo
    // ganham um novo cabeçalho, para não parecerem parte do include.
    let mut needs_header = false;

    // Closure que "fecha" o host atual e o adiciona à lista. Ela *captura*
    // `config` e `path` do escopo (por referência, só para leitura).
    //
    // Por que `entries` e `needs_header` são passados como parâmetros em vez
    // de também capturados? Se a closure os capturasse por empréstimo mutável,
    // esse empréstimo duraria enquanto a closure existisse, e o resto da
    // função não poderia mais mexer neles (regra: um único `&mut` por vez).
    // Passando como parâmetro, o empréstimo dura só durante cada chamada.
    let finish = |host: Option<SshHost>, entries: &mut Vec<Entry>, needs_header: &mut bool| {
        if let Some(host) = host {
            if host.names.iter().all(|n| is_pattern(n)) {
                return;
            }
            // `*needs_header` *desreferencia*: lê o `bool` para o qual a
            // referência aponta. Para escrever, também usamos `*`.
            if *needs_header {
                entries.push(Entry::Group {
                    label: config.label_for(path),
                });
                *needs_header = false;
            }
            // `host` é *movido* para dentro do `Vec`: a posse passa para a
            // lista e a variável `host` não pode mais ser usada aqui.
            entries.push(Entry::Host(host));
        }
    };

    // `enumerate()` transforma cada item em uma tupla `(índice, item)`.
    for (idx, line) in content.lines().enumerate() {
        // `let ... else`: se o padrão não casar, executa o `else`, que
        // precisa sair do fluxo (`continue`, `return`, `break`...). É uma
        // forma enxuta de "pule linhas vazias e comentários".
        let Some((key, value)) = split_line(line) else {
            continue;
        };

        // `to_ascii_lowercase()` cria uma `String` nova; `.as_str()` empresta
        // como `&str` para podermos comparar com literais nos padrões.
        match key.to_ascii_lowercase().as_str() {
            "host" => {
                // `current.take()` tira o valor de dentro do `Option`, deixa
                // `None` no lugar e devolve o que havia. É o `mem::take`
                // específico de `Option`.
                finish(current.take(), &mut entries, &mut needs_header);
                in_match = false;
                let names = split_args(value);
                if names.is_empty() {
                    continue;
                }
                current = Some(SshHost {
                    // Atalho de inicialização: `names` sozinho equivale a
                    // `names: names` quando a variável tem o nome do campo.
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
            //
            // Este braço usa uma guarda (`if ...`): mesmo com a chave
            // "include", se a condição falhar o `match` segue para o `_`.
            "include"
                if (current.is_none() && !in_match) || !line.starts_with(char::is_whitespace) =>
            {
                finish(current.take(), &mut entries, &mut needs_header);
                in_match = false;
                for pattern in split_args(value) {
                    for file in resolve_include(&config.workdir, &pattern) {
                        // Recursão: o arquivo incluído é lido com a mesma
                        // função. `depth + 1` limita a profundidade, e
                        // `visited` é repassado (reempréstimo do `&mut`).
                        let Some(child) = load_file(config, &file, depth + 1, visited)? else {
                            continue;
                        };
                        // `matches!` é uma macro que devolve `true` se o valor
                        // casar com o padrão. `Entry::Host(_)`: o `_` ignora o
                        // conteúdo.
                        if child.iter().any(|e| matches!(e, Entry::Host(_))) {
                            if !matches!(child.first(), Some(Entry::Group { .. })) {
                                entries.push(Entry::Group {
                                    label: config.label_for(&canonical(&file)),
                                });
                            }
                            // `extend` move todos os itens de `child` para o
                            // fim de `entries`.
                            entries.extend(child);
                            needs_header = true;
                        }
                    }
                }
            }
            // `_` casa com qualquer coisa: as demais diretivas.
            _ => {
                // `as_mut()` transforma `&mut Option<SshHost>` em
                // `Option<&mut SshHost>`, permitindo alterar o host de dentro
                // sem tirá-lo do `Option`.
                if let Some(host) = current.as_mut() {
                    host.directives.push(Directive {
                        key: key.to_string(),
                        value: value.to_string(),
                    });
                    host.lines.end = idx + 1;
                }
            }
        }
    }
    // O último host do arquivo não é seguido por outro `Host`, então
    // precisamos fechá-lo aqui.
    finish(current.take(), &mut entries, &mut needs_header);
    Ok(entries)
}

/// Resolve um argumento de `Include`: `~`, caminho absoluto ou relativo ao
/// workdir (como o ssh faz com `~/.ssh`), com suporte a glob.
fn resolve_include(workdir: &Path, pattern: &str) -> Vec<PathBuf> {
    let path = expand_tilde(pattern);
    // `if` em Rust é uma *expressão*: devolve um valor. Não existe operador
    // ternário (`? :`) porque `if/else` já cumpre esse papel.
    let path = if path.is_absolute() {
        path
    } else {
        workdir.join(path)
    };
    let text = path.to_string_lossy();
    if text.contains(['*', '?', '[']) {
        // `glob::glob` devolve `Result<iterador de Result<PathBuf>>`: o
        // padrão pode ser inválido, e cada arquivo pode falhar ao ser lido.
        let mut files: Vec<PathBuf> = glob::glob(&text)
            // `filter_map(Result::ok)` descarta os itens com erro: `ok()`
            // converte `Result` em `Option`.
            .map(|paths| {
                paths
                    .filter_map(Result::ok)
                    .filter(|p| p.is_file())
                    .collect()
            })
            // Padrão inválido: lista vazia (`Vec::default()`).
            .unwrap_or_default();
        files.sort();
        files
    } else {
        // `vec![...]` é a macro para criar um `Vec` com itens.
        vec![path]
    }
}

// `#[cfg(test)]`: este módulo só é compilado em `cargo test`. Ele não entra
// no binário final.
#[cfg(test)]
mod tests {
    // `use super::*` importa tudo do módulo pai, inclusive itens privados.
    // Testes em Rust ficam no mesmo arquivo e podem testar funções privadas.
    use super::*;
    use std::fs;
    // `TempDir` cria uma pasta temporária e a apaga quando sai de escopo (no
    // fim do teste). Isso é o padrão RAII: a limpeza fica no `Drop`, que o
    // Rust chama automaticamente.
    use tempfile::TempDir;

    /// Auxiliar: cria um arquivo (e as pastas) dentro de `dir`.
    fn write(dir: &Path, rel: &str, content: &str) -> PathBuf {
        let path = dir.join(rel);
        // `unwrap()` extrai o valor ou entra em pânico. Em testes é aceitável:
        // um pânico faz o teste falhar com a mensagem do erro.
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    /// Auxiliar: representa as entradas como texto, para comparar facilmente.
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

    // `#[test]` marca a função como teste. `assert_eq!(a, b)` falha se
    // `a != b` e mostra os dois valores (por isso os tipos precisam de
    // `Debug` e `PartialEq`).
    #[test]
    fn split_line_accepts_all_separators() {
        assert_eq!(
            split_line("HostName example.com"),
            Some(("HostName", "example.com"))
        );
        assert_eq!(split_line("\tPort\t2222"), Some(("Port", "2222")));
        assert_eq!(split_line("User=root"), Some(("User", "root")));
        assert_eq!(split_line("User = root"), Some(("User", "root")));
        assert_eq!(split_line("  # comentário"), None);
        assert_eq!(split_line("   "), None);
    }

    #[test]
    fn split_args_respects_quotes() {
        // `r#"..."#` é uma *raw string*: barras e aspas não precisam de
        // escape. Útil para textos com `"`.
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
        // `Vec<_>`: o `_` pede ao compilador para deduzir o tipo dos itens.
        let hosts: Vec<_> = config.hosts().collect();
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].names, vec!["web", "w1", "w 2"]);
        assert_eq!(hosts[0].get("hostname"), Some("10.0.0.1"));
        assert_eq!(hosts[0].get_all("LocalForward").count(), 2);
        // O bloco de `web` vai da linha 1 (Host) à 4 (último LocalForward);
        // a linha vazia e o comentário depois dele ficam de fora.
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
        // Turbofish `::<Vec<_>>`: outra forma de dizer ao `collect` qual tipo
        // montar, quando não há uma variável com tipo declarado.
        assert_eq!(
            hosts.iter().map(|h| h.name()).collect::<Vec<_>>(),
            vec!["a", "d"]
        );
        // O terceiro argumento é a mensagem mostrada se a asserção falhar.
        assert_eq!(
            hosts[0].directives.len(),
            1,
            "Match não pode vazar para o host anterior"
        );
        assert_eq!(hosts[0].lines, 0..2);
    }

    #[test]
    fn follows_includes_with_globs_relative_paths_and_cycles() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write(
            root,
            "config",
            "Include work/config\nInclude conf.d/*.conf\nHost main1\n",
        );
        // `work/config` inclui o principal de volta: o ciclo precisa ser
        // ignorado, sem laço infinito.
        write(root, "work/config", "Include config\nHost w1\n");
        write(root, "conf.d/a.conf", "Host a1\n");
        write(root, "conf.d/b.conf", "Host b1\n");
        write(root, "conf.d/empty.conf", "# nada\n");
        let config = SshConfig::load(root).unwrap();
        assert_eq!(
            names(&config),
            vec![
                "[work]",
                "w1",
                "[conf.d/a.conf]",
                "a1",
                "[conf.d/b.conf]",
                "b1",
                "[config]",
                "main1"
            ]
        );
        assert_eq!(config.files.len(), 5);
    }

    #[test]
    fn include_with_tilde_alone_does_not_panic() {
        // Regressão: a versão antiga fazia `&valor[2..]` e entrava em pânico
        // com `Include ~` (fatia além do fim da string).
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
