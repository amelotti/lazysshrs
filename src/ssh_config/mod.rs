//! Modelo, leitura e escrita de arquivos `ssh_config`.
//!
//! Cada host guarda o arquivo de origem e o intervalo de linhas que ocupa nele.
//! Assim a edição e a remoção reescrevem só o bloco afetado e preservam
//! comentários, diretivas desconhecidas e o restante do arquivo.
//!
//! ## Organização do módulo
//!
//! Este arquivo (`mod.rs`) é a "porta de entrada" da pasta `ssh_config/`. Ele
//! define os tipos de dados e declara os submódulos:
//!
//! - `parser`: transforma o texto dos arquivos em `SshConfig`.
//! - `edit`: transforma alterações (`Change`) em escrita nos arquivos.
//!
//! Quem usa o módulo de fora (`app.rs`, por exemplo) só enxerga o que for
//! `pub` aqui, inclusive o que é reexportado com `pub use`.

// Submódulos privados: `mod` sem `pub` significa que só este módulo (e os
// filhos) podem acessar `parser::...` e `edit::...` diretamente.
mod edit;
mod parser;

use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::backup::Backups;

// `pub use` reexporta itens dos submódulos. Para quem está fora, eles parecem
// definidos aqui mesmo: `crate::ssh_config::Change` em vez de
// `crate::ssh_config::edit::Change`. Isso esconde a organização interna e
// deixa a API pública mais simples.
pub use edit::{read_block, render_edit, render_new, Change, HostLocation, HostSpec};
pub use parser::split_args;

/// Uma diretiva `Chave Valor` dentro de um bloco `Host`, na ordem do arquivo.
///
/// `#[derive(...)]` pede ao compilador para gerar implementações automáticas
/// de traits (interfaces):
/// - `Debug`: permite imprimir com `{:?}` (útil em testes e depuração).
/// - `Clone`: permite `.clone()`, uma cópia profunda e explícita.
/// - `PartialEq`, `Eq`: permitem comparar com `==` (usado nos `assert_eq!`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directive {
    /// Chave como escrita no arquivo (a comparação ignora maiúsculas).
    ///
    /// `String` é texto *com posse* (owned), alocado no heap. A struct é dona
    /// do texto, então ele vive enquanto a struct viver. Compare com `&str`,
    /// que é só uma *referência* emprestada para texto de outra pessoa.
    pub key: String,
    pub value: String,
}

/// Um bloco `Host` lido de algum arquivo.
#[derive(Debug, Clone)]
pub struct SshHost {
    /// Nomes da linha `Host` (o primeiro é o nome principal; os demais, aliases).
    ///
    /// `Vec<T>` é o vetor dinâmico (lista que cresce) da biblioteca padrão.
    pub names: Vec<String>,
    /// Usamos `Vec` em vez de `HashMap` de propósito: o `HashMap` não guarda a
    /// ordem e não aceita chaves repetidas, mas no ssh_config a ordem importa
    /// e `LocalForward` pode aparecer várias vezes.
    pub directives: Vec<Directive>,
    /// Arquivo de onde o host foi lido.
    ///
    /// `PathBuf` está para `Path` assim como `String` está para `&str`: é a
    /// versão com posse de um caminho de arquivo.
    pub source_file: PathBuf,
    /// Linhas `[início, fim)` do bloco no arquivo, da linha `Host` até a última
    /// diretiva. Comentários e linhas vazias depois do bloco ficam de fora.
    ///
    /// `Range<usize>` é o tipo da expressão `a..b`: inclui `a` e exclui `b`.
    /// `usize` é o inteiro sem sinal do tamanho de um ponteiro, o tipo padrão
    /// para índices e tamanhos em Rust.
    pub lines: Range<usize>,
}

// Bloco `impl`: aqui ficam os métodos de `SshHost`. Em Rust, dados (struct) e
// comportamento (impl) são declarados separadamente.
impl SshHost {
    /// Nome principal do host.
    ///
    /// `&self` é um empréstimo imutável do próprio objeto: o método só lê.
    /// O retorno `&str` é uma referência para dentro de `self.names[0]`. O
    /// compilador garante (pelas regras de *lifetime*) que essa referência não
    /// sobreviva ao `SshHost` de onde veio.
    pub fn name(&self) -> &str {
        // Indexar um `Vec` com `[0]` entra em pânico se ele estiver vazio. É
        // seguro aqui porque o parser nunca cria um host sem nomes.
        &self.names[0]
    }

    /// Aliases: todos os nomes depois do primeiro.
    ///
    /// `&self.names[1..]` é uma *fatia* (slice): uma visão emprestada de parte
    /// do vetor, sem copiar nada. O tipo `&[String]` significa "fatia de
    /// Strings".
    pub fn aliases(&self) -> &[String] {
        &self.names[1..]
    }

    /// Primeiro valor da diretiva (o que o `ssh` usaria).
    ///
    /// `Option<&str>` representa "pode não existir": é `Some(valor)` ou `None`.
    /// Rust não tem `null`; a ausência sempre aparece no tipo, e o compilador
    /// obriga você a tratar o caso `None`.
    pub fn get(&self, key: &str) -> Option<&str> {
        // `get_all` devolve um iterador; `.next()` pega o primeiro item, se
        // houver. Iteradores em Rust são "preguiçosos" (lazy): nada é
        // calculado até alguém pedir o próximo item.
        self.get_all(key).next()
    }

    /// Todos os valores de uma diretiva (ex.: vários `LocalForward`).
    ///
    /// Esta assinatura merece uma leitura com calma:
    /// - `<'a>` declara um *parâmetro de lifetime* chamado `'a`, um nome para
    ///   "quanto tempo um empréstimo vale".
    /// - `&'a self` diz que o empréstimo de `self` dura `'a`.
    /// - `impl Iterator<Item = &'a str>`: devolvemos "algum tipo que
    ///   implementa Iterator", sem dizer qual. O tipo real é complexo (uma
    ///   cadeia de adaptadores), e `impl Trait` o esconde.
    /// - `+ 'a` promete que o iterador não vive mais que `self`, já que ele
    ///   aponta para dentro de `self.directives`.
    pub fn get_all<'a>(&'a self, key: &str) -> impl Iterator<Item = &'a str> + 'a {
        // Copiamos a chave para uma `String` própria. Se o iterador guardasse
        // o `&str` recebido, teria que respeitar também o lifetime de `key`
        // (que pode ser menor que `'a`); com a cópia, ele só depende de `self`.
        let key = key.to_owned();
        self.directives
            .iter()
            // `move |d| ...` é uma closure (função anônima). O `move` faz a
            // closure tomar posse de `key`, que passa a viver dentro dela,
            // junto com o iterador.
            .filter(move |d| d.key.eq_ignore_ascii_case(&key))
            .map(|d| d.value.as_str())
    }

    /// Endereço efetivo: `HostName` ou, na falta dele, o próprio nome do host.
    ///
    /// `unwrap_or(x)` em um `Option`: devolve o valor de dentro, ou `x` se for
    /// `None`. É uma forma concisa de dar um valor padrão.
    pub fn effective_hostname(&self) -> &str {
        self.get("HostName").unwrap_or(self.name())
    }

    /// Porta efetiva: `Port` ou 22.
    ///
    /// `Result<u16, String>` é "deu certo com um `u16`" (`Ok`) ou "deu erro
    /// com uma mensagem" (`Err`). `u16` é um inteiro sem sinal de 16 bits
    /// (0 a 65535), exatamente a faixa de portas TCP.
    pub fn effective_port(&self) -> Result<u16, String> {
        // `match` compara um valor contra padrões e precisa cobrir todos os
        // casos possíveis (o compilador verifica isso).
        match self.get("Port") {
            None => Ok(22),
            // `p.parse()` converte texto em número. O tipo de destino (`u16`)
            // é deduzido pelo retorno da função. `map_err` transforma o erro
            // de conversão na nossa mensagem. `{p}` dentro de `format!`
            // interpola a variável `p` (recurso do Rust 2021).
            Some(p) => p.parse().map_err(|_| format!("porta inválida: {p}")),
        }
    }
}

/// Um item da lista exibida: ou um cabeçalho de grupo, ou um host.
///
/// Os `enum` de Rust são muito mais poderosos que os de C/Java: cada variante
/// pode carregar dados diferentes. `Group` tem um campo nomeado (`label`) e
/// `Host` carrega um `SshHost` inteiro. É o que outras linguagens chamam de
/// *tipo soma* ou *union marcada*.
#[derive(Debug, Clone)]
pub enum Entry {
    /// Cabeçalho de grupo: hosts seguintes vêm deste arquivo.
    Group {
        label: String,
    },
    Host(SshHost),
}

impl Entry {
    /// Devolve o host se esta entrada for um host.
    ///
    /// Padrão muito comum: converter um enum em `Option` para poder usar os
    /// métodos de `Option` (`filter_map`, `and_then`, etc.) depois.
    pub fn as_host(&self) -> Option<&SshHost> {
        match self {
            // `Entry::Host(h)` *desestrutura* a variante: `h` passa a ser uma
            // referência para o `SshHost` de dentro.
            Entry::Host(h) => Some(h),
            // `{ .. }` ignora todos os campos da variante.
            Entry::Group { .. } => None,
        }
    }
}

/// Toda a configuração carregada: entradas da lista, arquivos lidos e workdir.
pub struct SshConfig {
    pub entries: Vec<Entry>,
    /// Todos os arquivos lidos (principal e incluídos), já canonicalizados.
    pub files: Vec<PathBuf>,
    pub workdir: PathBuf,
}

impl SshConfig {
    /// Lê `<workdir>/config` e todos os `Include`. Se o arquivo principal
    /// ainda não existir, devolve uma configuração vazia.
    ///
    /// `Self` é um apelido para o tipo do `impl` (aqui, `SshConfig`). Uma
    /// função sem `self` como primeiro parâmetro é uma *função associada*
    /// (como um método estático), chamada com `SshConfig::load(...)`.
    pub fn load(workdir: &Path) -> Result<Self> {
        parser::load(workdir)
    }

    /// Caminho do arquivo principal. `join` monta caminhos com o separador
    /// correto do sistema operacional.
    pub fn main_config_path(&self) -> PathBuf {
        self.workdir.join("config")
    }

    /// Iterador só sobre os hosts, pulando cabeçalhos.
    ///
    /// `filter_map` aplica uma função que devolve `Option` e descarta os
    /// `None`. Passamos `Entry::as_host` diretamente, sem closure: um método
    /// também é uma função que pode ser passada como valor.
    pub fn hosts(&self) -> impl Iterator<Item = &SshHost> {
        self.entries.iter().filter_map(Entry::as_host)
    }

    /// Procura um host que tenha `name` entre seus nomes (principal ou alias).
    ///
    /// `find` para no primeiro item que satisfaz a condição e devolve
    /// `Option`. `any` devolve `true` se algum item satisfizer a condição.
    pub fn find_host(&self, name: &str) -> Option<&SshHost> {
        self.hosts().find(|h| h.names.iter().any(|n| n == name))
    }

    /// Pasta (relativa ao workdir) que representa o arquivo no formulário.
    /// String vazia representa o config principal.
    pub fn folder_of(&self, file: &Path) -> String {
        let workdir = canonical(&self.workdir);
        // `parent()` devolve `Option<&Path>` (a raiz `/` não tem pai).
        let parent = file.parent().unwrap_or(Path::new(""));
        // `strip_prefix` devolve `Result`: `Ok(resto)` se `parent` começa com
        // `workdir`, ou `Err` caso contrário (arquivo fora do workdir).
        match parent.strip_prefix(&workdir) {
            // `to_string_lossy` converte o caminho para texto. "Lossy" porque
            // caminhos podem ter bytes que não são UTF-8 válido; esses viram
            // `�`. `into_owned` garante uma `String` com posse.
            Ok(rel) => rel.to_string_lossy().into_owned(),
            Err(_) => parent.to_string_lossy().into_owned(),
        }
    }

    /// Arquivo usado para uma pasta digitada no formulário.
    pub fn file_for_folder(&self, folder: &str) -> PathBuf {
        // *Shadowing*: declaramos um novo `folder` que "esconde" o parâmetro.
        // É idiomático em Rust para transformar um valor mantendo o nome.
        let folder = folder.trim().trim_matches('/');
        if folder.is_empty() {
            self.main_config_path()
        } else {
            self.workdir.join(folder).join("config")
        }
    }

    /// Aplica uma alteração nos arquivos (delega para o submódulo `edit`).
    ///
    /// Com `backups`, cada arquivo é copiado antes de ser gravado; devolve
    /// os caminhos das cópias feitas (vazio sem backups).
    pub fn apply(&self, change: &Change, backups: Option<&Backups>) -> Result<Vec<PathBuf>> {
        edit::apply(self, change, backups)
    }

    /// Rótulo curto de um arquivo para cabeçalhos de grupo.
    ///
    /// Sem `pub`: o método é privado ao módulo `ssh_config` e a seus filhos
    /// (o `parser` usa). Em Rust, a visibilidade é por módulo, não por classe.
    fn label_for(&self, file: &Path) -> String {
        let workdir = canonical(&self.workdir);
        let rel = file.strip_prefix(&workdir).unwrap_or(file);
        if rel == Path::new("config") {
            // `return` explícito para sair cedo da função.
            return "config".to_string();
        }
        // `is_some_and(|n| ...)`: `true` se for `Some` e a condição valer.
        if rel.file_name().is_some_and(|n| n == "config") {
            // `if let`: executa o bloco só se o padrão casar. É um `match` de
            // um caso só, que ignora os demais.
            if let Some(parent) = rel.parent() {
                return parent.to_string_lossy().into_owned();
            }
        }
        rel.to_string_lossy().into_owned()
    }
}

/// Canonicaliza quando possível (o arquivo pode ainda não existir).
///
/// "Canonicalizar" é resolver links simbólicos, `.` e `..` para obter o
/// caminho absoluto real. Fazemos isso para comparar caminhos com segurança:
/// `~/.ssh/./config` e `/home/x/.ssh/config` são o mesmo arquivo.
///
/// `pub(crate)` torna a função visível no crate inteiro, mas não para quem
/// usar este código como biblioteca. É um meio-termo entre privado e `pub`.
pub(crate) fn canonical(path: &Path) -> PathBuf {
    // `unwrap_or_else` recebe uma closure que só roda no caso de erro. É
    // melhor que `unwrap_or` quando o valor padrão tem custo (aqui, uma cópia).
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Expande `~` e `~/...` para o diretório home.
pub(crate) fn expand_tilde(value: &str) -> PathBuf {
    if value == "~" {
        return home::home_dir().unwrap_or_else(|| PathBuf::from("~"));
    }
    // `strip_prefix` em texto devolve `Some(resto)` se o prefixo existir.
    if let Some(rest) = value.strip_prefix("~/") {
        if let Some(home) = home::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(value)
}
