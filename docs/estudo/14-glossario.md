# 14. Glossário e referências

## Glossário

Os termos em inglês aparecem entre parênteses porque são os que você vai
encontrar na documentação, em mensagens de erro e em buscas.

| Termo | Significado | Capítulo |
|---|---|---|
| **Amortizado** | custo médio por operação ao longo de muitas operações | 8 |
| **Arena** | padrão em que objetos ficam numa coleção central e são referenciados por índices | 8 |
| **Borrow checker** | a parte do compilador que verifica as regras de empréstimo | 3 |
| **Borrowing** (empréstimo) | acessar um valor por referência (`&` ou `&mut`) sem tomar posse | 3 |
| **Builder** | padrão de configurar um objeto encadeando métodos | 11 |
| **Cargo** | gerenciador de pacotes e de build | 1 |
| **Clone** | cópia explícita (e possivelmente cara) de um valor | 3 |
| **Closure** | função anônima que captura variáveis do ambiente | 7 |
| **Copy** | trait de tipos copiados implicitamente (números, `bool`...) | 3 |
| **Crate** | unidade de compilação: um binário ou uma biblioteca | 1 |
| **Deref coercion** | conversão automática de `&String` para `&str`, `&Vec<T>` para `&[T]` etc. | 2 |
| **Derive** | atributo que gera implementações de traits automaticamente | 6 |
| **DFS** (busca em profundidade) | percorrer um grafo indo o mais fundo possível antes de voltar | 9 |
| **Drop** | liberação de um valor quando o dono sai de escopo | 3 |
| **Edition** | "dialeto" da linguagem (2015, 2018, 2021, 2024) | 1 |
| **Elisão de lifetimes** | regras que deixam o compilador deduzir lifetimes omitidos | 3 |
| **Enum** (tipo soma) | tipo cujo valor é uma de várias variantes, cada uma com seus dados | 4 |
| **Expressão** | código que produz um valor (`if`, `match` e blocos são expressões) | 2 |
| **Fatia** (slice) | visão emprestada de parte de uma sequência: `&[T]`, `&str` | 8 |
| **Feature** | parte opcional de um crate, ativada no `Cargo.toml` | 1 |
| **Genérico** | código parametrizado por tipos: `Vec<T>` | 6 |
| **Guarda** (match guard) | condição extra num braço de `match`: `Some(p) if p > 0` | 4 |
| **Heap** | memória para dados de tamanho variável ou de vida longa | 3 |
| **Imediato, modo** (immediate mode) | interface redesenhada inteira a cada quadro | 11 |
| **impl Trait** | "algum tipo que implementa este trait", sem dizer qual | 6 |
| **Invariante** | condição que o código garante ser sempre verdadeira | 5 |
| **Iterador** | objeto que produz uma sequência de itens com `next()` | 7 |
| **Lazy** (preguiçoso) | só calcula quando o resultado é pedido | 7 |
| **Lifetime** | trecho do programa em que uma referência é válida (`'a`) | 3 |
| **Macro** | código que gera código em tempo de compilação (`nome!`) | 2 |
| **Match** | comparação de um valor contra padrões, obrigatoriamente exaustiva | 4 |
| **Módulo** | unidade de organização e visibilidade dentro de um crate | 1 |
| **Monomorfização** | geração de uma cópia especializada de código genérico para cada tipo | 6 |
| **Move** | transferência de posse de um valor | 3 |
| **mpsc** | canal *multiple producer, single consumer* | 10 |
| **NLL** (non-lexical lifetimes) | empréstimos que terminam no último uso, não no fim do bloco | 3 |
| **Option** | `Some(valor)` ou `None`: a ausência explícita, sem `null` | 4 |
| **Orphan rule** (regra do órfão) | não se pode implementar trait de terceiros para tipo de terceiros | 6 |
| **Ownership** (posse) | o sistema de "cada valor tem um único dono" | 3 |
| **Panic** (pânico) | encerramento por erro irrecuperável (bug) | 5 |
| **Panic hook** | função executada quando o programa entra em pânico | 11 |
| **Pattern** (padrão) | forma usada para comparar e desestruturar valores | 4 |
| **Prelude** | itens importados automaticamente em todo arquivo | 1 |
| **RAII** | recursos liberados automaticamente no `drop` | 3 |
| **Raw mode** | modo do terminal em que cada tecla chega na hora, sem eco | 11 |
| **Result** | `Ok(valor)` ou `Err(erro)`: erros recuperáveis | 5 |
| **Send / Sync** | traits que marcam tipos seguros para mover / compartilhar entre threads | 10 |
| **Shadowing** (sombreamento) | redeclarar uma variável com o mesmo nome | 2 |
| **Stack** (pilha) | memória rápida para dados de tamanho fixo, organizada por chamada de função | 3 |
| **Stateful widget** | widget do ratatui cujo estado (seleção, rolagem) fica fora dele | 11 |
| **`'static`** | lifetime que dura o programa inteiro | 3 |
| **Trait** | conjunto de métodos que um tipo pode implementar (interface) | 6 |
| **Trait object** (`dyn Trait`) | valor de algum tipo que implementa um trait, decidido em execução | 6 |
| **Turbofish** | sintaxe `::<Tipo>` para informar um tipo genérico: `collect::<Vec<_>>()` | 7 |
| **Unit** (`()`) | o tipo "nada", com um único valor | 2 |
| **`usize` / `isize`** | inteiros do tamanho de um ponteiro; `usize` é o tipo de índices | 2 |
| **UTF-8** | codificação de texto de tamanho variável usada por `String` | 2 |
| **Vtable** | tabela de ponteiros de métodos usada no despacho dinâmico | 6 |

## Referências

### Para aprender a linguagem

- **The Rust Programming Language** ("o livro"), gratuito e oficial:
  <https://doc.rust-lang.org/book/>. Os capítulos 4 (ownership), 6 (enums),
  9 (erros), 10 (genéricos, traits e lifetimes) e 13 (closures e iteradores)
  correspondem aos capítulos 3 a 7 deste material.
- **Rust by Example**: os mesmos conceitos, ensinados por exemplos curtos
  e executáveis: <https://doc.rust-lang.org/rust-by-example/>.
- **Rustlings**: exercícios pequenos que você resolve no seu computador,
  guiado pelo compilador: <https://github.com/rust-lang/rustlings>.
  Ótimo complemento para os capítulos 2 a 7.
- **Exercism, trilha de Rust**: exercícios com mentoria:
  <https://exercism.org/tracks/rust>.

### Para consultar

- **Documentação da biblioteca padrão**: <https://doc.rust-lang.org/std/>.
  Use a busca no topo: digite `Vec`, `Option`, `Iterator`...
- **docs.rs**: documentação de qualquer crate. Por exemplo,
  <https://docs.rs/ratatui>.
- **Explicação de erros**: `rustc --explain E0502` no terminal, ou
  <https://doc.rust-lang.org/error_codes/>.
- **Clippy lints**: <https://rust-lang.github.io/rust-clippy/master/>.

### Sobre o ratatui

- Site oficial, com tutoriais e conceitos: <https://ratatui.rs/>.
- Exemplos do repositório (rode-os!):
  <https://github.com/ratatui/ratatui/tree/main/examples>.
- **The Elm Architecture**, explicada para ratatui:
  <https://ratatui.rs/concepts/application-patterns/the-elm-architecture/>.

### Para aprofundar

- **Rust for Rustaceans** (Jon Gjengset): para depois do livro oficial;
  explica o "porquê" de muitas decisões da linguagem.
- **Learn Rust With Entirely Too Many Linked Lists**: aprender ownership
  implementando listas ligadas, a estrutura mais difícil de escrever em Rust
  (e a explicação do porquê): <https://rust-unofficial.github.io/too-many-lists/>.
- **The Rustonomicon**: o lado `unsafe` da linguagem. Só depois de estar
  confortável com o resto: <https://doc.rust-lang.org/nomicon/>.

### Algoritmos e estruturas de dados

- **The Algorithms, Rust**: implementações de algoritmos clássicos em Rust:
  <https://github.com/TheAlgorithms/Rust>.
- Documentação de `std::collections`, que explica quando usar cada coleção e
  os custos de cada operação:
  <https://doc.rust-lang.org/std/collections/index.html>.
