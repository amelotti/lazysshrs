# 01. Ferramentas e estrutura do projeto

## O que é o Rust, em uma página

Rust é uma linguagem **compilada** (gera um binário nativo, como C e Go),
**estaticamente tipada** (todo valor tem um tipo conhecido em tempo de
compilação) e **sem coletor de lixo** (garbage collector).

Esse último ponto é o que torna o Rust diferente. Linguagens como Java,
Python e JavaScript usam um coletor de lixo: o programa aloca memória à
vontade, e de tempos em tempos um processo varre a memória e libera o que não
é mais usado. C e C++ não têm coletor: o programador libera a memória na mão,
e esquecer (vazamento) ou liberar duas vezes (corrupção) é um erro clássico.

O Rust segue um terceiro caminho: o **compilador** sabe, pelas regras de
*ownership* (capítulo 3), exatamente quando cada valor deixa de ser usado, e
insere a liberação nesse ponto. Você ganha o desempenho do C sem os erros de
memória, ao custo de seguir regras que o compilador verifica.

## Cargo: a ferramenta que faz tudo

O `cargo` é o gerenciador de pacotes *e* o sistema de build do Rust. Os
comandos que você vai usar todo dia:

| Comando | O que faz |
|---|---|
| `cargo build` | compila em modo debug (rápido de compilar, binário lento) em `target/debug/` |
| `cargo build --release` | compila otimizado em `target/release/` |
| `cargo run` | compila e executa |
| `cargo test` | compila e roda os testes |
| `cargo test parser` | roda só os testes cujo nome contém "parser" |
| `cargo check` | só verifica erros, sem gerar binário (o mais rápido; ótimo enquanto edita) |
| `cargo clippy` | *linter*: aponta código que funciona mas poderia ser mais idiomático |
| `cargo fmt` | formata o código no estilo padrão |
| `cargo doc --open --document-private-items` | gera e abre a documentação HTML do projeto |
| `cargo add nome` | adiciona uma dependência ao `Cargo.toml` |

> **Dica**: `cargo clippy` é um professor de graça. Quando ele sugerir algo,
> leia a explicação no link que ele mostra.

## `Cargo.toml`: o manifesto

```toml
[package]
name = "lazysshrs"
version = "0.1.0"
edition = "2021"          # versão da linguagem (2015, 2018, 2021, 2024)

[dependencies]
ratatui = "0.29"          # interface de terminal
serde = { version = "1.0", features = ["derive"] }
anyhow = "1.0.105"        # erros com contexto
glob = "0.3.4"            # padrões como *.conf
# ...

[dev-dependencies]
tempfile = "3.27.0"       # só para os testes
```

- Uma biblioteca em Rust se chama **crate** (caixote). Elas vêm do
  [crates.io](https://crates.io).
- `"0.29"` significa "qualquer 0.29.x compatível" (*versionamento semântico*).
  As versões exatas escolhidas ficam no `Cargo.lock`.
- `features` liga partes opcionais de um crate. O `serde` só gera o código de
  `#[derive(Serialize)]` com a feature `derive`.
- O `edition` não é a versão do compilador: é um "dialeto" da linguagem. Ele
  permite que o Rust evolua sem quebrar código antigo.

## Crate, módulo, arquivo

Um **crate** é uma unidade de compilação: aqui, o binário `lazysshrs`. A
raiz dele é o `src/main.rs`.

Dentro do crate, o código se organiza em **módulos**. Diferente de Python ou
JavaScript, **os arquivos não viram módulos sozinhos**: é preciso declará-los.
Em `src/main.rs`:

```rust
mod app;         // procura src/app.rs
mod ssh_config;  // procura src/ssh_config.rs OU src/ssh_config/mod.rs
```

E `src/ssh_config/mod.rs` declara seus próprios submódulos:

```rust
mod edit;    // src/ssh_config/edit.rs
mod parser;  // src/ssh_config/parser.rs
```

O resultado é uma árvore:

```
crate (main.rs)
├── app
├── config
├── connectivity
├── form
├── ssh_config
│   ├── edit
│   └── parser
├── tui
└── ui
```

### Caminhos e `use`

Para usar algo de outro módulo, você escreve o caminho:

- `crate::ssh_config::SshConfig`: caminho absoluto, a partir da raiz.
- `super::Directive`: o módulo pai (usado em `parser.rs`).
- `self::algo`: o módulo atual (raro).

O `use` cria um atalho para não repetir o caminho inteiro:

```rust
use crate::ssh_config::{SshConfig, SshHost};  // vários itens de uma vez
use std::sync::mpsc::{self, Receiver};        // `self` importa o próprio módulo `mpsc`
```

### Visibilidade

Tudo é **privado por padrão**. A visibilidade é por *módulo*, não por classe:

| Marcação | Quem enxerga |
|---|---|
| (nada) | o próprio módulo e seus filhos |
| `pub(super)` | também o módulo pai |
| `pub(crate)` | o crate inteiro |
| `pub` | todo mundo (inclusive quem usar o crate como biblioteca) |

Em `ssh_config/mod.rs`, `pub use edit::{Change, ...}` **reexporta**: quem está
fora escreve `ssh_config::Change`, sem saber que `Change` mora em `edit.rs`.
É um jeito de separar a organização interna da interface pública.

## Comentários e documentação

```rust
// comentário comum, ignorado pelo compilador

/// documenta o item SEGUINTE (função, struct, campo...)
/// Aceita **Markdown**.
pub fn exemplo() {}

//! documenta o item que CONTÉM o comentário (usado no topo de arquivos)
```

Os comentários `///` e `//!` viram páginas HTML com `cargo doc`. Experimente
`cargo doc --open --document-private-items` e navegue pelo projeto.

## A biblioteca padrão (`std`)

`std` vem com o Rust e é bem completa: coleções (`Vec`, `HashMap`,
`HashSet`), arquivos (`std::fs`), rede (`std::net`), threads
(`std::thread`), processos (`std::process`). A documentação dela, em
<https://doc.rust-lang.org/std/>, é excelente: cada tipo tem exemplos
executáveis. Quando o texto falar de um método, procure-o lá.

Alguns itens são importados automaticamente em todo arquivo (o *prelude*):
`Vec`, `String`, `Option`, `Some`, `None`, `Result`, `Ok`, `Err`, `Box`,
`Clone`, `Iterator` e outros. Por isso você não vê `use std::vec::Vec`.

## Ler mensagens de erro

Uma mensagem típica do compilador:

```
error[E0502]: cannot borrow `app` as mutable because it is also borrowed as immutable
  --> src/app.rs:91:9
   |
91 |         app.select_index(app.host_indices().next());
   |         ^^^^^^^^^^^^^^^^^------------------^^^^^^^^-
   |         |                |
   |         |                immutable borrow occurs here
   |         mutable borrow occurs here
```

- `E0502` é o código do erro. `rustc --explain E0502` mostra uma explicação
  longa, com exemplos.
- As setas mostram *onde* cada parte do problema acontece.
- Muitas vezes há uma linha `help:` com a correção sugerida.

Esse erro aconteceu de verdade durante o desenvolvimento deste projeto; o
capítulo 3 explica a causa e a correção.
