# 04. Structs, enums e pattern matching

Rust não tem classes. Os dados ficam em `struct` e `enum`, e o comportamento
em blocos `impl`. Não existe herança; o reuso vem de traits (capítulo 6) e
de composição (uma struct contendo outras).

## Structs

```rust
// src/ssh_config/mod.rs
pub struct SshHost {
    pub names: Vec<String>,
    pub directives: Vec<Directive>,
    pub source_file: PathBuf,
    pub lines: Range<usize>,
}
```

Criando um valor:

```rust
let host = SshHost {
    names,                          // atalho: igual a `names: names`
    directives: Vec::new(),
    source_file: path.to_path_buf(),
    lines: idx..idx + 1,
};
```

Todos os campos precisam ser preenchidos; não existe "campo não inicializado".
Se você quer valores padrão, implemente `Default` (capítulo 6) e use:

```rust
let mut form = HostForm::default();
```

Outras formas de struct:

```rust
struct Ponto(i32, i32);        // tuple struct: campos por posição (p.0, p.1)
struct Marcador;               // unit struct: sem dados
```

## `impl`: métodos

```rust
impl SshHost {
    // método: recebe self
    pub fn name(&self) -> &str { &self.names[0] }

    // função associada: sem self, chamada como SshHost::algo()
    pub fn novo(nome: String) -> Self { /* ... */ }
}
```

`Self` (maiúsculo) é um apelido para o tipo do `impl`. `self` (minúsculo) é a
instância.

Um tipo pode ter vários blocos `impl`, inclusive em arquivos diferentes do
mesmo crate. É comum separar "métodos próprios" de "implementações de traits".

### Construtores

Não existe construtor especial. Por convenção, a função associada `new` faz
esse papel (`App::new` em `src/app.rs`). Outras funções também podem criar
instâncias, com nomes descritivos: `HostForm::new_in_folder`,
`HostForm::from_host`.

## Enums: muito mais que constantes

Em C ou Java, um enum é uma lista de constantes. Em Rust, **cada variante
pode carregar dados diferentes**:

```rust
// src/ssh_config/mod.rs
pub enum Entry {
    Group { label: String },   // variante com campos nomeados
    Host(SshHost),             // variante com um valor dentro
}

// src/ssh_config/edit.rs
pub enum Change {
    Add { file: PathBuf, block: Vec<String> },
    Replace { host: HostLocation, block: Vec<String> },
    Move { host: HostLocation, to: PathBuf, block: Vec<String> },
    Remove { host: HostLocation },
}
```

Na teoria de tipos isso se chama **tipo soma** (*sum type*), ou *união
marcada*: um `Entry` é um `Group` **ou** um `Host`, nunca os dois. Uma struct
é um **tipo produto**: tem um campo **e** outro **e** outro.

Por que isso importa? Compare com a alternativa sem enum, a do código
original deste projeto:

```rust
// versão antiga
pub struct SshHost {
    pub name: String,
    pub is_separator: bool,   // se true, os outros campos são lixo
    pub hostname: Option<String>,
    // ...
}
```

Nada impedia criar um "separador com hostname", e todo código precisava
lembrar de checar `is_separator`. Com o enum, um cabeçalho simplesmente
**não tem** hostname. Estados inválidos ficam *impossíveis de representar*.
Esse é um dos princípios mais úteis de modelagem em Rust.

## `Option<T>`: a ausência explícita

Rust não tem `null`. Um valor que pode não existir é um `Option<T>`:

```rust
enum Option<T> {   // definido na biblioteca padrão
    Some(T),
    None,
}
```

O compilador **obriga** você a tratar o caso `None` antes de usar o valor.
Não existe `NullPointerException`.

```rust
pub fn get(&self, key: &str) -> Option<&str>   // a diretiva pode não existir
```

### Métodos de `Option` usados no projeto

| Método | O que faz | Exemplo no código |
|---|---|---|
| `unwrap_or(x)` | valor ou `x` | `self.get("HostName").unwrap_or(self.name())` |
| `unwrap_or_else(f)` | valor ou o resultado de `f()` (só calcula se precisar) | `canonical` |
| `unwrap_or_default()` | valor ou o padrão do tipo | `open_new_form` |
| `map(f)` | transforma o valor de dentro, se houver | `.map(\|h\| h.name().to_string())` |
| `and_then(f)` | encadeia algo que também devolve `Option` | `selected_host` |
| `filter(pred)` | vira `None` se o predicado falhar | `checked_lines` |
| `is_some()`, `is_none()` | testes | |
| `is_some_and(pred)` | é `Some` *e* o predicado vale | `label_for` |
| `or(outro)` | este ou outro | `reload` |
| `take()` | tira o valor e deixa `None` | `parse`, `on_confirm_key` |
| `as_mut()` | `&mut Option<T>` → `Option<&mut T>` | `parse` |
| `as_deref()` | `Option<String>` → `Option<&str>` | `on_confirm_key` |
| `unwrap()` | valor, ou **pânico** se `None` | só nos testes |

Exemplo de encadeamento, em `src/app.rs`:

```rust
pub fn selected_host(&self) -> Option<&SshHost> {
    self.list_state.selected()                       // Option<usize>
        .and_then(|i| self.config.entries.get(i))    // Option<&Entry>
        .and_then(Entry::as_host)                    // Option<&SshHost>
}
```

Cada etapa pode "não ter", e qualquer `None` interrompe a cadeia. Sem
`Option`, seriam três `if` aninhados.

## Pattern matching

### `match`

```rust
match key.to_ascii_lowercase().as_str() {
    "host" => { /* ... */ }
    "match" => { /* ... */ }
    "include" if condicao => { /* ... */ }   // guarda
    _ => { /* qualquer outra coisa */ }
}
```

Características:

- **Exaustivo**: o compilador exige que todos os casos estejam cobertos. Se
  alguém adicionar uma variante a `Change`, todo `match` que não a trata
  deixa de compilar, e você descobre na hora cada lugar a ajustar.
- **Ordenado**: o primeiro braço que casar vence.
- **É uma expressão**: devolve um valor.

### Padrões que você vai encontrar

```rust
// literais e alternativas
KeyCode::Down | KeyCode::Char('j') => ...

// desestruturar variantes de enum
Entry::Host(h) => Some(h),
Entry::Group { .. } => None,          // `..` ignora os campos

// renomear um campo ao desestruturar
Change::Move { to: file, .. } => file,

// guardas: condição extra
Some(p) if steps == 1 && p == last => 0,
Err(e) if e.kind() == ErrorKind::NotFound => ...,

// tuplas e aninhamento
Some((written_key, (key, values))) => ...

// curinga
_ => {}
```

### `if let`: um caso só

Quando só interessa um padrão:

```rust
if let Some(host) = current.as_mut() {
    host.directives.push(...);
}
```

### `let ... else`: casar ou sair

```rust
let Some((key, value)) = split_line(line) else { continue };
// daqui em diante, `key` e `value` existem
```

O `else` precisa **sair do fluxo** (`return`, `continue`, `break` ou
`panic!`). Isso evita aninhar o resto da função dentro de um `if let`, e é
ótimo para "pule se não for o caso". Aparece muito em `src/app.rs`:

```rust
let Some(host) = self.selected_host() else { return };
```

### `matches!`

Uma macro que devolve `bool`:

```rust
matches!(e, Entry::Host(_))
matches!(key.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q'))
```

### Desestruturação em `let`, `for` e parâmetros

Padrões não aparecem só no `match`:

```rust
let (key, rest) = line.split_at(end);              // tupla
let [main, status] = Layout::vertical(...).areas(area);   // array
for (i, field) in FIELDS.iter().enumerate() { }    // em laços
.map(|(i, _)| i)                                   // em parâmetros de closure
.and_then(|&i| self.config.entries.get(i))         // `&i` desfaz a referência
```

## Modelando estados com enums

O `App` usa enums para descrever o estado da interface:

```rust
pub enum Screen { List, Search, Form, Confirm }

pub enum FormTarget {
    New,
    Edit(HostLocation),   // só a edição sabe qual host está editando
}

pub enum Action {
    None,
    Quit,
    Connect(String),      // conectar precisa saber a qual host
}
```

`FormTarget` é um bom exemplo do princípio "estados inválidos impossíveis":
não existe "modo de edição sem host" nem "modo de criação com host". Compare
com a versão antiga, que tinha `state: AppState::Edit` **e**
`editing_host_index: Option<usize>` separados, e nada impedia que ficassem
inconsistentes entre si.

O capítulo 11 mostra como esses enums formam uma máquina de estados.
