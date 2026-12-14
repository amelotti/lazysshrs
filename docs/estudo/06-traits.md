# 06. Traits e genéricos

## O que é um trait

Um **trait** define um conjunto de métodos que um tipo pode implementar,
parecido com uma *interface* em Java ou Go:

```rust
trait Descrever {
    fn descrever(&self) -> String;

    // métodos podem ter implementação padrão
    fn gritar(&self) -> String {
        self.descrever().to_uppercase()
    }
}

impl Descrever for SshHost {
    fn descrever(&self) -> String {
        format!("host {}", self.name())
    }
}
```

Diferenças importantes em relação a interfaces de outras linguagens:

- Você pode implementar um trait **seu** para um tipo **de outra pessoa**
  (como `String`), e um trait de outra pessoa para um tipo seu. Só não pode
  implementar um trait de terceiros para um tipo de terceiros (a *orphan
  rule*, ou regra do órfão).
- **Não há herança de dados**. Traits definem comportamento; os dados ficam
  nas structs.

### Métodos de traits só existem com o trait em escopo

Isto surpreende no começo:

```rust
use fuzzy_matcher::FuzzyMatcher;          // sem esta linha...
self.matcher.fuzzy_match(f, query)        // ...este método "não existe"
```

O método `fuzzy_match` pertence ao trait `FuzzyMatcher`, não ao tipo
`SkimMatcherV2`. Para chamá-lo, o trait precisa estar importado. O mesmo vale
para `anyhow::Context` (dá o `.with_context()`), `ratatui::style::Stylize`
(dá o `.crossed_out()`) e `std::io::Write` (dá o `.flush()`). Quando o
compilador disser que um método não existe, mas a documentação disser que
existe, procure qual trait importar. A mensagem de erro geralmente sugere.

## `derive`: implementações automáticas

Muitos traits têm uma implementação "óbvia", que o compilador gera para você:

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directive { pub key: String, pub value: String }
```

| Trait | Dá | Usado para |
|---|---|---|
| `Debug` | formato `{:?}` | imprimir para depuração, mensagens do `assert_eq!` |
| `Clone` | `.clone()` | cópia explícita |
| `Copy` | cópia implícita | tipos pequenos (ver capítulo 3) |
| `PartialEq`, `Eq` | `==`, `!=` | comparar |
| `PartialOrd`, `Ord` | `<`, `>`, ordenação | `sort()` |
| `Hash` | hash | ser chave de `HashMap`/`HashSet` |
| `Default` | `Tipo::default()` | valores padrão |
| `Serialize`, `Deserialize` | (serde) conversão de/para JSON, TOML... | `src/config.rs` |

O `derive` só funciona se todos os campos também implementarem o trait. Uma
struct com um campo que não é `Clone` não pode derivar `Clone`.

## Traits da biblioteca padrão que aparecem no projeto

### `Default`

Valor padrão de um tipo. Em `src/config.rs`, implementado à mão porque o
padrão derivado seria uma `String` vazia:

```rust
impl Default for AppConfig {
    fn default() -> Self {
        Self { workdir: "~/.ssh".to_string() }
    }
}
```

### `From` e `Into`: conversões

```rust
// src/ssh_config/edit.rs
impl From<&SshHost> for HostLocation {
    fn from(host: &SshHost) -> Self { /* ... */ }
}
```

Implementar `From<A> for B` dá **de graça** `Into<B> for A`, no sentido
contrário. Por isso, em `src/app.rs`:

```rust
self.form_target = FormTarget::Edit(host.into());   // &SshHost → HostLocation
let loc: HostLocation = host.into();                // o tipo vem da anotação
```

O `.into()` precisa saber o tipo de destino, pelo contexto ou por uma
anotação. As conversões `From` também são o que permite ao operador `?`
converter tipos de erro automaticamente (capítulo 5).

Conversões comuns de texto:

```rust
"abc".to_string()       // &str → String
String::from("abc")     // idem
"abc".into()            // idem, quando o destino é String
s.as_str()              // String → &str
"abc".to_owned()        // &str → String (nome mais genérico, vale para outros tipos)
```

### `Iterator`

O trait mais usado da linguagem; tem um capítulo próprio (7). Implementar
`Iterator` exige só um método, `next()`. Todos os outros (`map`, `filter`,
`collect`...) vêm com implementação padrão.

### `Display` e `Debug`

`{}` usa `Display` (formatação para o usuário); `{:?}` usa `Debug` (para
programadores). `Debug` se deriva; `Display` se implementa à mão. `PathBuf`
não implementa `Display` porque um caminho pode não ser UTF-8 válido, por
isso o código usa `path.display()`, um adaptador que implementa.

### `Drop`

Executado quando um valor sai de escopo (capítulo 3). `TempDir`, `TcpStream`
e `Receiver` o implementam.

## Genéricos

Funções e tipos podem ser **genéricos**: parametrizados por um tipo.

```rust
Vec<T>              // vetor de qualquer T
Option<T>
Result<T, E>
HashSet<PathBuf>    // T = PathBuf
```

Uma função genérica com **restrição de trait** (*trait bound*):

```rust
fn imprimir_todos<T: std::fmt::Debug>(itens: &[T]) {
    for i in itens { println!("{i:?}"); }
}
// ou, de forma equivalente:
fn imprimir_todos<T>(itens: &[T]) where T: std::fmt::Debug { /* ... */ }
```

"Para qualquer tipo `T` que implemente `Debug`". Sem a restrição, o
`{i:?}` não compilaria, porque o compilador não saberia se `T` é imprimível.

### Monomorfização: genéricos sem custo

Para cada tipo concreto usado, o compilador gera uma **cópia especializada**
da função (`imprimir_todos::<String>`, `imprimir_todos::<u16>`...). O
resultado é tão rápido quanto escrever cada versão à mão, ao custo de um
binário um pouco maior. É o que se chama de *abstração de custo zero*.

## `impl Trait`: "algum tipo que implementa"

Em posição de **retorno**, `impl Trait` esconde um tipo concreto
complicado:

```rust
// src/ssh_config/mod.rs
pub fn hosts(&self) -> impl Iterator<Item = &SshHost> {
    self.entries.iter().filter_map(Entry::as_host)
}
```

O tipo real é algo como `FilterMap<std::slice::Iter<'_, Entry>, fn(&Entry) -> Option<&SshHost>>`.
Ninguém quer escrever isso, e quem chama só precisa saber que é um iterador.
O tipo continua sendo um só, conhecido pelo compilador (é estático), apenas
sem nome na assinatura.

Em posição de **parâmetro**, é um atalho para genéricos:

```rust
fn contar(it: impl Iterator<Item = u32>) -> usize   // = fn contar<I: Iterator<Item = u32>>(it: I)
```

## `dyn Trait`: despacho dinâmico

Às vezes você precisa guardar valores de **tipos diferentes** que
implementam o mesmo trait, como uma lista de "qualquer coisa desenhável".
Para isso existe o *trait object*:

```rust
let erros: Vec<Box<dyn std::error::Error>> = ...;
```

- `dyn Error`: "algum tipo que implementa `Error`, decidido em tempo de
  execução".
- `Box<...>`: um ponteiro para o heap. Necessário porque tipos diferentes
  têm tamanhos diferentes, e o `Vec` precisa de itens do mesmo tamanho; um
  ponteiro tem sempre o mesmo tamanho.
- A chamada de método passa por uma tabela de ponteiros (*vtable*), como os
  métodos virtuais de C++/Java. Há um pequeno custo em tempo de execução.

| | Genéricos / `impl Trait` | `dyn Trait` |
|---|---|---|
| Decisão do tipo | compilação | execução |
| Custo | zero (monomorfização) | indireção (vtable) |
| Tipos diferentes na mesma coleção | não | sim |

O código original usava `Box<dyn std::error::Error>` como tipo de erro
genérico. O `anyhow::Error` é, por dentro, uma versão mais elaborada da
mesma ideia.

## Associated types: `Item = ...`

Em `Iterator<Item = &SshHost>`, `Item` é um **tipo associado**: um tipo que
faz parte da definição do trait e que cada implementação escolhe. Um
iterador sobre `SshHost` tem `Item = &SshHost`; o de `lines()` tem
`Item = &str`.

## Macros procedurais: como o `derive` funciona

`#[derive(Serialize, Deserialize)]` não é mágica do compilador: é uma
**macro procedural** do crate `serde_derive`, que lê a definição da struct e
gera código Rust. Em `src/config.rs`, ela gera algo como "para serializar
`AppConfig`, escreva o campo `workdir` como uma string". Não há reflexão em
tempo de execução, como em Java ou Python: tudo é resolvido ao compilar.
