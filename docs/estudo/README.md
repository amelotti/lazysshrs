# Estudando Rust com o lazysshrs

Este material usa o próprio código do lazysshrs para ensinar Rust e os
conceitos de algoritmos e estruturas de dados que aparecem nele. Ele parte do
princípio de que você já programa em alguma linguagem (sabe o que é uma
variável, uma função, um laço, uma lista), mas **nunca usou Rust**.

## Como usar

1. Leia os capítulos na ordem. Cada um se apoia nos anteriores.
2. Mantenha o código aberto ao lado. As referências aparecem como
   `src/arquivo.rs` + nome da função; no RustRover, `Ctrl+Shift+N` abre o
   arquivo e `Ctrl+F12` lista as funções dele.
3. **Experimente.** O compilador do Rust é o melhor professor que existe:
   mude algo, rode `cargo build` e leia a mensagem de erro com calma. Ela
   costuma dizer o problema *e* a solução.
4. Faça os exercícios do capítulo 13. Ler sem praticar não fixa nada.

## Capítulos

| # | Capítulo | Do que trata |
|---|---|---|
| 01 | [Ferramentas e estrutura do projeto](01-ferramentas.md) | cargo, crates, módulos, como compilar, testar e ler a documentação |
| 02 | [Sintaxe básica](02-sintaxe-basica.md) | variáveis, tipos, strings, controle de fluxo, funções, macros |
| 03 | [Ownership e borrowing](03-ownership.md) | **o capítulo mais importante**: posse, empréstimos, lifetimes |
| 04 | [Structs, enums e pattern matching](04-tipos.md) | modelar dados, `Option`, `match`, desestruturação |
| 05 | [Tratamento de erros](05-erros.md) | `Result`, `?`, `panic!`, anyhow |
| 06 | [Traits e genéricos](06-traits.md) | interfaces, `derive`, `impl Trait`, `From`/`Into` |
| 07 | [Closures e iteradores](07-iteradores.md) | funções anônimas, programação funcional sobre coleções |
| 08 | [Estruturas de dados](08-estruturas-de-dados.md) | `Vec`, `HashSet`, `String`, intervalos, custos (Big-O) |
| 09 | [Algoritmos no projeto](09-algoritmos.md) | parsing, grafos e DFS, busca fuzzy, edição por intervalos |
| 10 | [Concorrência](10-concorrencia.md) | threads, canais, `Send` |
| 11 | [Arquitetura de uma TUI](11-arquitetura-tui.md) | máquina de estados, modo imediato, loop de eventos |
| 12 | [Testes](12-testes.md) | testes unitários, regressão, arquivos temporários |
| 13 | [Exercícios](13-exercicios.md) | práticas graduadas no próprio projeto |
| 14 | [Glossário e referências](14-glossario.md) | termos em português/inglês e onde estudar mais |

## Mapa do código

```
src/
├── main.rs             ponto de entrada; roteiro de leitura do código
├── config.rs           configuração do app (serde + TOML)
├── ssh_config/
│   ├── mod.rs          tipos de dados: SshHost, Entry, SshConfig
│   ├── parser.rs       texto → estruturas (parsing, includes)
│   └── edit.rs         estruturas → texto (adicionar, editar, remover)
├── form.rs             campos e validação do formulário
├── connectivity.rs     teste TCP em thread e execução do ssh
├── editor.rs           abertura do $EDITOR na linha certa
├── effective.rs        configuração efetiva (ssh -G) classificada
├── backup.rs           backups com rotação antes de cada gravação
├── app.rs              estado da aplicação e tratamento de teclas
├── ui.rs               desenho das telas (ratatui)
└── tui.rs              terminal e loop de eventos
```

O fluxo de dados, do disco até a tela:

```
~/.ssh/config ──parser──▶ SshConfig ──▶ App (estado) ──ui──▶ tela
      ▲                                   │
      └────────────edit◀── Change ◀───────┘ (teclas do usuário)
```

## Uma advertência honesta

Rust tem fama de curva de aprendizado íngreme, e a fama é merecida
principalmente por causa do *borrow checker* (capítulo 3). Nas primeiras
semanas você vai brigar com o compilador. Isso é normal e passa: as regras
que parecem arbitrárias no começo são as mesmas que, depois, impedem que seu
programa tenha *data races*, *use-after-free* e *null pointer exceptions*.

Começar já com ratatui foi ousado, mas não é um problema: o ratatui em si é
simples (capítulo 11). O que dá trabalho é o Rust, e você aprenderia isso
de qualquer forma.
