# 02. Sintaxe básica

## Variáveis: imutáveis por padrão

```rust
let x = 5;        // imutável
x = 6;            // ERRO: cannot assign twice to immutable variable

let mut y = 5;    // mutável
y = 6;            // ok
```

A imutabilidade padrão é uma escolha de projeto: a maior parte dos valores
não muda depois de criada, e marcar com `mut` os que mudam deixa o código
mais fácil de ler. Quando você vê `let mut`, sabe que vale prestar atenção.

### Inferência de tipos

O compilador deduz o tipo pelo uso. Você só precisa anotar quando ele não
consegue deduzir:

```rust
let n = 22;                      // i32 (padrão para inteiros)
let port: u16 = 22;              // anotado
let hosts: Vec<usize> = ...;     // anotação para o `collect()` saber o que montar
```

### Shadowing (sombreamento)

Você pode declarar uma nova variável com o mesmo nome, que "esconde" a
anterior. Em `src/ssh_config/parser.rs`, `split_line`:

```rust
let line = line.trim();                          // novo `line`, sem espaços
let rest = rest.trim_start();
let rest = rest.strip_prefix('=').unwrap_or(rest).trim();
```

Isso é diferente de `mut`: cada `let` cria uma variável nova, que pode até
ter outro tipo. É idiomático para "transformar um valor mantendo o nome".

## Tipos primitivos

### Inteiros

| Com sinal | Sem sinal | Tamanho |
|---|---|---|
| `i8` | `u8` | 8 bits |
| `i16` | `u16` | 16 bits (portas TCP: `u16`, 0 a 65535) |
| `i32` | `u32` | 32 bits |
| `i64` | `u64` | 64 bits |
| `isize` | `usize` | tamanho de um ponteiro (64 bits em máquinas modernas) |

`usize` é o tipo de **índices e tamanhos**: `vec.len()` devolve `usize`,
`vec[i]` exige `usize`. Você vai vê-lo o tempo todo.

**O Rust nunca converte números sozinho.** Somar um `u16` com um `usize` é
erro; você converte explicitamente com `as`:

```rust
// src/ui.rs: coordenadas do terminal são u16, contagens são usize
bar.x + 3 + app.search.query.chars().count() as u16
```

#### Overflow

O que acontece com `0usize - 1`? Em modo debug, o programa entra em **pânico**
(aborta com mensagem). Em release, o valor "dá a volta" para o maior `usize`.
Nos dois casos é um bug. O código antigo deste projeto tinha exatamente esse
bug: `self.hosts.len() - 1` com a lista vazia.

Para fazer conta sem esse risco, existem métodos explícitos:

```rust
5usize.saturating_sub(10)      // 0 (satura no limite)
5usize.checked_sub(10)         // None (devolve Option)
5usize.wrapping_sub(10)        // dá a volta, de propósito
p.saturating_add_signed(-3)    // soma um isize a um usize, sem estourar
```

Veja `move_selection` em `src/app.rs` e `render_popup` em `src/ui.rs`.

### Outros

- `bool`: `true` / `false`.
- `char`: **um caractere Unicode** (4 bytes), escrito com aspas simples: `'a'`, `'ç'`, `'→'`.
- `f32`, `f64`: ponto flutuante (não usados neste projeto).
- `()`: o *tipo unidade*, "nada". Uma função sem retorno devolve `()`.

## Tuplas e arrays

```rust
let par: (usize, i64) = (3, 120);   // tupla: tipos diferentes, tamanho fixo
let (indice, score) = par;          // desestruturação
par.0                               // acesso por posição

let cores = [1, 2, 3];              // array: mesmo tipo, tamanho FIXO, na stack
let campos: [String; 8] = ...;      // tipo: [T; N]
```

O tamanho de um array faz parte do tipo: `[String; 8]` e `[String; 9]` são
tipos diferentes. Para listas que crescem, use `Vec` (capítulo 8).

Em `src/form.rs`, os valores do formulário são `[String; FIELDS.len()]`: o
tamanho vem de uma constante, então o array e a tabela de campos nunca ficam
fora de sincronia.

## Strings: `String` e `&str`

Este é um ponto de confusão clássico. Há dois tipos principais:

| | `String` | `&str` |
|---|---|---|
| O que é | texto **com posse**, no heap, pode crescer | **referência** a um texto de outra pessoa |
| Analogia | um livro que é seu | uma página que você pegou emprestada |
| Literal | `"abc".to_string()` ou `String::from("abc")` | `"abc"` (literais são `&'static str`) |
| Quando usar | guardar em struct, devolver texto novo | parâmetros de função que só leem |

Regra prática: **parâmetros recebem `&str`, structs guardam `String`.**

```rust
// src/ssh_config/mod.rs
pub struct Directive {
    pub key: String,     // a struct é dona do texto
    pub value: String,
}

pub fn find_host(&self, name: &str) -> Option<&SshHost>  // só lê `name`
```

Um `&String` vira `&str` automaticamente quando necessário (*deref
coercion*), então uma função que recebe `&str` aceita os dois.

### Strings são UTF-8

Toda `String` é UTF-8 válido. Um caractere pode ocupar de 1 a 4 bytes:
`"ação"` tem 4 caracteres e 6 bytes. Por isso:

- `s.len()` é o número de **bytes**, não de caracteres.
- `s.chars().count()` conta caracteres (e é O(n): precisa percorrer tudo).
- `s[0]` **não compila**: indexar por posição não faz sentido em UTF-8.
- Fatiar por bytes (`&s[0..3]`) funciona, mas entra em pânico se cortar um
  caractere ao meio.

Em `src/ui.rs`, a posição do cursor usa `chars().count()`, não `len()`,
justamente para "ã" ocupar uma célula, e não duas.

### Montando texto

```rust
format!("Testando {hostname}:{port}...")      // interpolação de variáveis (Rust 2021+)
format!("{} hosts", count)                    // posicional
format!("{:<10}", "Host")                     // alinha à esquerda em 10 colunas
format!("{:?}", valor)                        // formato de depuração (Debug)
format!("{e:#}")                              // formato alternativo (anyhow mostra a cadeia de erros)
```

## Controle de fluxo: quase tudo é expressão

Em Rust, `if`, `match` e blocos `{ }` **devolvem valores**. A última
expressão de um bloco, **sem ponto e vírgula**, é o valor dele.

```rust
// src/ssh_config/parser.rs: não existe operador ternário `? :`; não precisa
let path = if path.is_absolute() { path } else { workdir.join(path) };

// src/app.rs: um match que devolve um valor
let timeout = if app.ping_running() { Duration::from_millis(100) } else { Duration::from_secs(1) };
```

O ponto e vírgula transforma uma expressão em *instrução* e descarta o valor.
Por isso funções terminam assim:

```rust
fn soma(a: i32, b: i32) -> i32 {
    a + b        // sem `;`: é o valor de retorno
}
```

Se você puser `a + b;`, o bloco passa a devolver `()` e o compilador reclama
que esperava `i32`.

### Laços

```rust
for item in &lista { }            // percorre por referência
for (i, linha) in texto.lines().enumerate() { }   // com índice
while condicao { }
loop { if pronto { break; } }     // laço infinito; `break` pode devolver valor
```

`continue` e `break` funcionam como em outras linguagens. O loop principal da
aplicação (`src/tui.rs`, `event_loop`) é um `loop` do qual se sai com `return`.

## Funções

```rust
fn nome(param: Tipo, outro: &str) -> TipoDeRetorno {
    // corpo
}
```

- Tipos dos parâmetros são **obrigatórios** (sem inferência na assinatura).
- Sem `-> Tipo`, a função devolve `()`.
- `return valor;` existe para sair cedo; no fim, prefira a expressão final.

### Métodos

Funções dentro de um bloco `impl` (capítulo 4). O primeiro parâmetro diz
como o método usa o objeto:

| Primeiro parâmetro | Significado |
|---|---|
| `&self` | só lê |
| `&mut self` | altera |
| `self` | consome o objeto (ele deixa de existir para quem chamou) |
| (nenhum) | *função associada*, chamada com `Tipo::funcao()` (como um método estático) |

## Macros: as coisas com `!`

Nomes terminados em `!` são **macros**: código que gera código em tempo de
compilação. Elas existem para fazer o que funções não podem, como receber um
número variável de argumentos ou verificar o formato do texto ao compilar.

| Macro | Para quê |
|---|---|
| `println!`, `print!`, `eprintln!` | imprimir |
| `format!` | montar `String` |
| `vec![1, 2, 3]` | criar `Vec` com itens |
| `assert!`, `assert_eq!` | verificações (testes) |
| `matches!(valor, Padrao)` | `true` se o valor casar com o padrão |
| `panic!("msg")` | abortar com mensagem |
| `bail!("msg")` | (anyhow) retornar um erro |
| `execute!` | (crossterm) enviar comandos ao terminal |

Atributos como `#[derive(Debug)]`, `#[test]` e `#[cfg(test)]` também são
processados em tempo de compilação. Eles são vistos nos capítulos 6 e 12.

## Resumo para quem vem de outras linguagens

| Em Python/JS/Java | Em Rust |
|---|---|
| `null` / `None` / `undefined` | `Option<T>` (capítulo 4) |
| exceções (`try/catch`) | `Result<T, E>` e `?` (capítulo 5) |
| classes e herança | `struct` + `impl` + traits; **sem herança** (capítulo 6) |
| interfaces | traits |
| `x ? a : b` | `if x { a } else { b }` |
| `switch` | `match` (muito mais poderoso) |
| lambdas / arrow functions | closures `\|x\| x + 1` (capítulo 7) |
| garbage collector | ownership (capítulo 3) |
