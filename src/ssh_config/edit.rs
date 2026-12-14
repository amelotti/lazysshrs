//! Escrita nos arquivos: adicionar, editar, mover e remover blocos `Host`.
//!
//! A estratégia é sempre a mesma: ler o arquivo inteiro como um vetor de
//! linhas, trocar só o trecho do bloco (usando o intervalo de linhas que o
//! parser registrou) e gravar tudo de volta. O resto do arquivo é preservado
//! byte a byte (exceto pelos finais de linha, normalizados para `\n`).

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::{Path, PathBuf};

// `bail!` é uma macro do anyhow: `bail!("msg")` equivale a
// `return Err(anyhow!("msg"))`, ou seja, retorna um erro na hora.
use anyhow::{bail, Context, Result};

use super::parser::{split_args, split_line};
use super::{canonical, SshConfig, SshHost};
use crate::backup::Backups;

/// Recuo usado em blocos novos. `&str` com lifetime `'static`: literais de
/// texto ficam embutidos no binário e valem durante todo o programa.
const INDENT: &str = "    ";

/// Onde um host está, e como ele estava quando foi lido.
///
/// Guardamos os nomes para conferir, antes de escrever, se o bloco ainda está
/// no mesmo lugar (alguém pode ter editado o arquivo por fora nesse meio-tempo).
#[derive(Debug, Clone)]
pub struct HostLocation {
    pub file: PathBuf,
    pub lines: Range<usize>,
    pub names: Vec<String>,
}

/// Implementar o trait `From` define uma conversão entre tipos. Ganhamos de
/// brinde o `Into` no sentido contrário: com isto, `host.into()` vira um
/// `HostLocation` quando o tipo de destino é conhecido (veja `app.rs`).
///
/// `impl From<&SshHost> for HostLocation` se lê: "HostLocation sabe ser
/// criado a partir de uma referência a SshHost".
impl From<&SshHost> for HostLocation {
    fn from(host: &SshHost) -> Self {
        // `.clone()` porque temos só uma referência ao host: para guardar os
        // dados em uma struct nova (com posse), precisamos de cópias.
        Self {
            file: host.source_file.clone(),
            lines: host.lines.clone(),
            names: host.names.clone(),
        }
    }
}

/// O que o formulário quer gravar: os nomes e as diretivas que ele controla.
/// Uma diretiva com lista vazia é removida do bloco.
#[derive(Debug, Clone)]
pub struct HostSpec {
    pub names: Vec<String>,
    /// Pares `(chave, valores)`. A chave é `&'static str` porque sempre vem
    /// das constantes de `form.rs`, que vivem o programa inteiro.
    pub fields: Vec<(&'static str, Vec<String>)>,
}

/// Uma alteração a ser aplicada. Modelar cada operação como uma variante de
/// enum deixa explícito o que cada uma precisa, e o `match` em `apply`
/// garante (em tempo de compilação) que todas são tratadas.
#[derive(Debug, Clone)]
pub enum Change {
    Add {
        file: PathBuf,
        block: Vec<String>,
    },
    Replace {
        host: HostLocation,
        block: Vec<String>,
    },
    Move {
        host: HostLocation,
        to: PathBuf,
        block: Vec<String>,
    },
    Remove {
        host: HostLocation,
    },
}

impl Change {
    /// Arquivo que será escrito (o de destino, no caso de mover).
    pub fn target(&self) -> &Path {
        match self {
            // *Or-patterns*: `A | B` casa com qualquer um dos dois. Os dois
            // lados precisam ligar as mesmas variáveis com o mesmo tipo, por
            // isso usamos `to: file` para renomear o campo `to` como `file`.
            Change::Add { file, .. } | Change::Move { to: file, .. } => file,
            Change::Replace { host, .. } | Change::Remove { host } => &host.file,
        }
    }

    /// Linhas que serão gravadas (vazio para remoção).
    pub fn block(&self) -> &[String] {
        match self {
            Change::Add { block, .. }
            | Change::Replace { block, .. }
            | Change::Move { block, .. } => block,
            // `&[]` é uma fatia vazia. Como não aponta para dado nenhum, ela
            // vale por qualquer lifetime.
            Change::Remove { .. } => &[],
        }
    }
}

/// Coloca aspas em nomes com espaço, como o ssh_config exige.
fn quote(name: &str) -> String {
    // `char::is_whitespace` passado como função: aceita qualquer espaço
    // Unicode (espaço, tab...).
    if name.contains(char::is_whitespace) {
        format!("\"{name}\"")
    } else {
        name.to_string()
    }
}

/// Monta a linha `Host nome alias...` com o recuo dado.
fn host_line(indent: &str, names: &[String]) -> String {
    // `|n| quote(n)` em vez de `quote` direto: os itens são `&String` e
    // `quote` recebe `&str`. Na closure, o compilador converte sozinho (*deref
    // coercion*); passando a função diretamente, os tipos não batem.
    let names: Vec<String> = names.iter().map(|n| quote(n)).collect();
    format!("{indent}Host {}", names.join(" "))
}

/// Bloco para um host novo.
pub fn render_new(spec: &HostSpec) -> Vec<String> {
    let mut out = vec![host_line("", &spec.names)];
    // Iterar sobre `&spec.fields` (referência) empresta cada item em vez de
    // mover. Desestruturamos a tupla direto no `for`.
    for (key, values) in &spec.fields {
        // Uma linha por valor. Valores vazios não geram linha nenhuma.
        out.extend(values.iter().map(|v| format!("{INDENT}{key} {v}")));
    }
    out
}

/// Reescreve um bloco existente: troca só as diretivas que o formulário
/// controla, na posição em que já estavam, e mantém o resto intacto.
///
/// Algoritmo:
/// 1. A linha 0 (`Host ...`) é trocada pelos nomes novos.
/// 2. Na primeira ocorrência de uma chave controlada, escrevemos todos os
///    valores novos dela; as ocorrências seguintes são descartadas.
/// 3. Linhas não controladas (comentários, `ForwardAgent`...) passam intactas.
/// 4. Chaves controladas que não existiam no bloco vão para o fim.
pub fn render_edit(original: &[String], spec: &HostSpec) -> Vec<String> {
    // Closure que devolve o recuo (espaços iniciais) de uma linha. O tamanho
    // do recuo é a diferença entre o tamanho da linha e o da linha sem ele.
    let leading_ws = |line: &str| line[..line.len() - line.trim_start().len()].to_string();
    // Recuo para as linhas novas: o da primeira diretiva existente, para
    // manter o estilo do arquivo; ou o padrão, se o bloco não tiver nenhuma.
    let indent = original
        .iter()
        .skip(1)
        .find(|l| split_line(l).is_some())
        .map(|l| leading_ws(l))
        .unwrap_or_else(|| INDENT.to_string());

    // `with_capacity` reserva espaço de antemão: só uma otimização, para o
    // `Vec` não precisar realocar enquanto cresce.
    let mut out = Vec::with_capacity(original.len());
    // Chaves controladas já escritas.
    let mut emitted = HashSet::new();
    for (i, line) in original.iter().enumerate() {
        if i == 0 {
            out.push(host_line(&leading_ws(line), &spec.names));
            continue;
        }
        // `and_then` encadeia operações que devolvem `Option`: se
        // `split_line` der `None`, o resultado é `None` sem chamar a closure.
        // Aqui procuramos se a chave da linha é uma das controladas e, se for,
        // devolvemos a chave como escrita no arquivo junto com o campo.
        let managed = split_line(line).and_then(|(key, _)| {
            spec.fields
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|f| (key, f))
        });
        match managed {
            None => out.push(line.clone()),
            // Padrão aninhado: desestrutura a tupla externa e, dentro dela, a
            // referência ao par `(chave, valores)`.
            Some((written_key, (key, values))) => {
                // `insert` devolve `true` se a chave ainda não estava no
                // conjunto: só a primeira ocorrência escreve os valores.
                if emitted.insert(*key) {
                    let ws = leading_ws(line);
                    // Mantemos a grafia original da chave (`hostname` ou
                    // `HostName`), para não mudar o estilo do arquivo.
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

/// Lê um arquivo como linhas. Arquivo inexistente vira lista vazia.
fn read_lines(path: &Path) -> Result<Vec<String>> {
    match fs::read_to_string(path) {
        // `str::to_string` passado como função: converte cada `&str` em
        // `String`. `lines()` já trata `\n` e `\r\n`.
        Ok(c) => Ok(c.lines().map(str::to_string).collect()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("lendo {}", path.display())),
    }
}

/// Grava as linhas no arquivo, criando as pastas se preciso.
fn write_lines(path: &Path, lines: &[String]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("criando {}", parent.display()))?;
    }
    let mut content = lines.join("\n");
    if !content.is_empty() {
        content.push('\n');
    }
    // fs::write mantém permissões e links simbólicos (ex.: dotfiles via stow).
    //
    // A alternativa "atômica" (gravar num arquivo temporário e renomear)
    // trocaria um link simbólico por um arquivo comum e perderia as
    // permissões originais, que o ssh verifica.
    fs::write(path, content).with_context(|| format!("gravando {}", path.display()))
}

/// Lê o arquivo e confere se o bloco ainda está onde estava quando foi lido.
fn checked_lines(host: &HostLocation) -> Result<Vec<String>> {
    let lines = read_lines(&host.file)?;
    // Cadeia de `Option`: pega a linha inicial (pode não existir), divide em
    // chave/valor (pode ser comentário), exige que a chave seja `Host` e que
    // os nomes sejam os mesmos. Qualquer etapa que falhe dá `false`.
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
    // `checked_lines(host)?` devolve o `Vec` inteiro; `[range]` fatia o
    // trecho do bloco; `.to_vec()` copia a fatia para um `Vec` novo (o
    // original é descartado ao fim da expressão).
    Ok(checked_lines(host)?[host.lines.clone()].to_vec())
}

/// `true` se a linha existir e estiver em branco.
fn is_blank(line: Option<&String>) -> bool {
    line.is_some_and(|l| l.trim().is_empty())
}

fn remove_block(host: &HostLocation) -> Result<()> {
    let mut lines = checked_lines(host)?;
    let start = host.lines.start;
    // `drain(range)` remove o trecho do vetor. Ele também devolveria os itens
    // removidos como iterador, mas aqui não precisamos deles.
    lines.drain(host.lines.clone());
    // Não deixa duas linhas vazias juntas (nem uma no início ou no fim).
    while is_blank(lines.get(start))
        && (start == 0 || is_blank(lines.get(start - 1)) || start + 1 >= lines.len())
    {
        lines.remove(start);
    }
    while is_blank(lines.last()) {
        lines.pop();
    }
    write_lines(&host.file, &lines)
}

fn replace_block(host: &HostLocation, block: &[String]) -> Result<()> {
    let mut lines = checked_lines(host)?;
    // `splice` substitui um trecho por outro, que pode ter outro tamanho.
    // `.iter().cloned()` produz cópias das linhas, já que `block` é emprestado.
    lines.splice(host.lines.clone(), block.iter().cloned());
    write_lines(&host.file, &lines)
}

fn append_block(file: &Path, block: &[String]) -> Result<()> {
    let mut lines = read_lines(file)?;
    while is_blank(lines.last()) {
        lines.pop();
    }
    // Uma linha em branco separando o bloco novo do anterior.
    if !lines.is_empty() {
        lines.push(String::new());
    }
    lines.extend(block.iter().cloned());
    write_lines(file, &lines)
}

/// `true` se o arquivo ainda não é lido a partir do config principal e,
/// portanto, vai precisar de um `Include`.
fn needs_include(config: &SshConfig, file: &Path) -> bool {
    let file = canonical(file);
    file != canonical(&config.main_config_path()) && !config.files.contains(&file)
}

/// Garante que o arquivo seja lido a partir do config principal.
fn ensure_included(config: &SshConfig, file: &Path) -> Result<()> {
    if !needs_include(config, file) {
        return Ok(());
    }
    let main = config.main_config_path();
    let include = format!("Include {}", canonical(file).display());
    let mut lines = read_lines(&main)?;
    if lines.iter().any(|l| l.trim() == include) {
        return Ok(());
    }
    // Include precisa vir antes dos blocos Host para valer para todos.
    let mut new = vec![include];
    if !lines.is_empty() && !lines[0].trim_start().starts_with("Include") {
        new.push(String::new());
    }
    // `splice(0..0, ...)` insere no início sem remover nada.
    lines.splice(0..0, new);
    write_lines(&main, &lines)
}

/// Arquivos que uma alteração vai gravar, sem repetição.
///
/// Um `Move` a partir do config principal grava nele duas vezes (remove o
/// bloco e depois acrescenta o `Include`), mas ele aparece uma vez só aqui:
/// o backup precisa guardar o estado *original*, não o intermediário.
fn touched_files(config: &SshConfig, change: &Change) -> Vec<PathBuf> {
    let mut files = match change {
        Change::Add { file, .. } => vec![file.clone()],
        Change::Replace { host, .. } | Change::Remove { host } => vec![host.file.clone()],
        Change::Move { host, to, .. } => vec![host.file.clone(), to.clone()],
    };
    if let Change::Add { file: dest, .. } | Change::Move { to: dest, .. } = change {
        if needs_include(config, dest) {
            files.push(config.main_config_path());
        }
    }
    // Remove duplicatas comparando os caminhos canônicos. `HashSet::insert`
    // devolve `false` para o que já foi visto, então o `retain` (que mantém
    // só os itens para os quais a closure devolve `true`) descarta as
    // repetições e preserva a ordem original.
    let mut seen = HashSet::new();
    files.retain(|f| seen.insert(canonical(f)));
    files
}

/// Executa uma alteração em três etapas:
///
/// 1. **Verificação**: confere se o bloco ainda está onde estava (para quem
///    altera um host existente). Se falhar, nada é tocado, nem o backup.
/// 2. **Backup**: copia cada arquivo que será gravado, uma vez só, com o
///    conteúdo de antes da operação. Se um backup falhar, nada é gravado.
/// 3. **Escrita**: cada variante do enum vira uma sequência de passos.
///
/// `backups` é um `Option<&Backups>`: `None` desliga os backups (é o que os
/// testes deste módulo usam, para não depender de um diretório externo).
pub fn apply(
    config: &SshConfig,
    change: &Change,
    backups: Option<&Backups>,
) -> Result<Vec<PathBuf>> {
    // 1. Verificação. `if let` com *or-pattern*: as três variantes têm um
    // campo `host`, então o padrão liga `host` em qualquer uma delas.
    if let Change::Replace { host, .. } | Change::Move { host, .. } | Change::Remove { host } =
        change
    {
        checked_lines(host)?;
    }

    // 2. Backup.
    // Guardamos os caminhos das cópias para devolvê-los a quem chamou (o
    // `App` os mostra no rodapé). `save` devolve `Option<PathBuf>`: `None`
    // quando não havia o que copiar (arquivo ainda não existe).
    let mut saved = Vec::new();
    if let Some(backups) = backups {
        for file in touched_files(config, change) {
            let copy = backups
                .save(&config.workdir, &file)
                .context("backup falhou; nada foi gravado")?;
            // `extend` com um `Option`: `Option` é iterável (zero ou um
            // item), então `Some(x)` acrescenta `x` e `None` não faz nada.
            saved.extend(copy);
        }
    }

    // 3. Escrita.
    match change {
        Change::Add { file, block } => {
            append_block(file, block)?;
            ensure_included(config, file)?;
        }
        Change::Replace { host, block } => replace_block(host, block)?,
        Change::Move { host, to, block } => {
            // Grava o destino antes de apagar a origem, para nunca perder o
            // host. O Include vem por último porque desloca as linhas do
            // config principal.
            append_block(to, block)?;
            remove_block(host)?;
            ensure_included(config, to)?;
        }
        Change::Remove { host } => remove_block(host)?,
    }
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// Cria uma pasta temporária com um config principal e o carrega.
    ///
    /// Devolvemos o `TempDir` junto: se ele fosse descartado aqui, a pasta
    /// seria apagada antes do teste usá-la.
    fn setup(main: &str) -> (TempDir, SshConfig) {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("config"), main).unwrap();
        let config = SshConfig::load(dir.path()).unwrap();
        (dir, config)
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    /// Monta um `HostSpec` a partir de literais, para encurtar os testes.
    fn spec(names: &[&str], fields: &[(&'static str, &[&str])]) -> HostSpec {
        HostSpec {
            names: names.iter().map(|s| s.to_string()).collect(),
            // `*k` copia o `&'static str` de dentro da referência (`&&str`).
            fields: fields
                .iter()
                .map(|(k, v)| (*k, v.iter().map(|s| s.to_string()).collect()))
                .collect(),
        }
    }

    fn location(config: &SshConfig, name: &str) -> HostLocation {
        // `.into()` usa o `impl From<&SshHost> for HostLocation` lá de cima.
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
            &spec(
                &["web", "w2"],
                &[
                    ("HostName", &["new"]),
                    ("User", &[]),
                    ("LocalForward", &["3 c:3"]),
                    ("Port", &["2222"]),
                ],
            ),
        );
        config
            .apply(&Change::Replace { host, block }, None)
            .unwrap();
        // ProxyJump (não controlado aqui) ficou; User (vazio) saiu; os dois
        // LocalForward viraram um; Port (novo) foi para o fim do bloco.
        assert_eq!(
            read(&dir.path().join("config")),
            "Include outro\n\n# web\nHost web w2\n  HostName new\n  ProxyJump bastion\n  LocalForward 3 c:3\n  Port 2222\n\n# banco\nHost db\n  HostName db.lan\n"
        );
    }

    #[test]
    fn remove_keeps_includes_and_neighbour_comments() {
        // Regressão: a versão antiga apagava tudo até o próximo `Host`,
        // inclusive o `Include extra`.
        let (dir, config) =
            setup("Host a\n  User x\n\n# b\nHost b\n  User y\n\nInclude extra\nHost c\n");
        config
            .apply(
                &Change::Remove {
                    host: location(&config, "b"),
                },
                None,
            )
            .unwrap();
        assert_eq!(
            read(&dir.path().join("config")),
            "Host a\n  User x\n\n# b\n\nInclude extra\nHost c\n"
        );
    }

    #[test]
    fn remove_last_host_trims_trailing_blank_lines() {
        let (dir, config) = setup("Host a\n\nHost b\n  User y\n");
        config
            .apply(
                &Change::Remove {
                    host: location(&config, "b"),
                },
                None,
            )
            .unwrap();
        assert_eq!(read(&dir.path().join("config")), "Host a\n");
    }

    #[test]
    fn remove_is_case_insensitive_and_matches_exact_names() {
        let (dir, config) = setup("host web-2\n  User a\nHOST web\n  User b\n");
        config
            .apply(
                &Change::Remove {
                    host: location(&config, "web"),
                },
                None,
            )
            .unwrap();
        assert_eq!(read(&dir.path().join("config")), "host web-2\n  User a\n");
    }

    #[test]
    fn add_to_new_folder_adds_include_once() {
        let (dir, config) = setup("Host a\n");
        let file = config.file_for_folder("work");
        let block = render_new(&spec(&["n"], &[("HostName", &["1.2.3.4"]), ("User", &[])]));
        config
            .apply(
                &Change::Add {
                    file: file.clone(),
                    block,
                },
                None,
            )
            .unwrap();
        let include = format!("Include {}", canonical(&file).display());
        assert_eq!(
            read(&dir.path().join("config")),
            format!("{include}\n\nHost a\n")
        );
        assert_eq!(read(&file), "Host n\n    HostName 1.2.3.4\n");

        // Recarrega (agora `work/config` está em `config.files`) e adiciona
        // outro host no mesmo arquivo: o Include não pode ser duplicado.
        let config = SshConfig::load(dir.path()).unwrap();
        let block = render_new(&spec(&["m"], &[]));
        config
            .apply(
                &Change::Add {
                    file: file.clone(),
                    block,
                },
                None,
            )
            .unwrap();
        assert_eq!(read(&file), "Host n\n    HostName 1.2.3.4\n\nHost m\n");
        assert_eq!(
            read(&dir.path().join("config")).matches("Include").count(),
            1
        );
    }

    #[test]
    fn add_to_main_config_creates_it_without_include() {
        let dir = TempDir::new().unwrap();
        let config = SshConfig::load(dir.path()).unwrap();
        let file = config.file_for_folder("");
        config
            .apply(
                &Change::Add {
                    file,
                    block: render_new(&spec(&["x"], &[])),
                },
                None,
            )
            .unwrap();
        assert_eq!(read(&dir.path().join("config")), "Host x\n");
    }

    #[test]
    fn move_writes_destination_then_removes_source() {
        let (dir, config) = setup("Host a\n  User x\nHost b\n");
        let host = location(&config, "a");
        let block = read_block(&host).unwrap();
        let to = config.file_for_folder("other");
        config
            .apply(
                &Change::Move {
                    host,
                    to: to.clone(),
                    block,
                },
                None,
            )
            .unwrap();
        assert_eq!(read(&to), "Host a\n  User x\n");
        assert!(read(&dir.path().join("config")).ends_with("\nHost b\n"));
        assert!(!read(&dir.path().join("config")).contains("Host a"));
    }

    #[test]
    fn refuses_to_write_when_file_changed_externally() {
        let (dir, config) = setup("Host a\nHost b\n");
        let host = location(&config, "b");
        // Simula outra pessoa editando o arquivo depois da leitura.
        fs::write(dir.path().join("config"), "Host b\nHost a\n").unwrap();
        // `unwrap_err()` é o inverso de `unwrap()`: exige um `Err`.
        let err = config.apply(&Change::Remove { host }, None).unwrap_err();
        assert!(err.to_string().contains("recarregue"));
        assert_eq!(read(&dir.path().join("config")), "Host b\nHost a\n");
    }

    #[test]
    fn quotes_names_with_spaces() {
        assert_eq!(render_new(&spec(&["a b", "c"], &[]))[0], "Host \"a b\" c");
    }
}
