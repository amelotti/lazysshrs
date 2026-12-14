# 05. Tratamento de erros

Rust separa os erros em duas categorias:

| | Recuperável | Irrecuperável |
|---|---|---|
| Exemplo | arquivo não existe, porta fechada, entrada inválida | bug: índice fora da faixa, conta que estoura |
| Mecanismo | `Result<T, E>` | `panic!` |
| Quem decide o que fazer | quem chamou | ninguém: o programa (ou a thread) aborta |

Não existem exceções. Um erro é um **valor comum**, devolvido pela função, e
o tipo de retorno avisa que ele pode acontecer.

## `Result<T, E>`

```rust
enum Result<T, E> {   // da biblioteca padrão
    Ok(T),            // deu certo, com um valor do tipo T
    Err(E),           // deu errado, com um erro do tipo E
}
```

```rust
// src/ssh_config/mod.rs
pub fn effective_port(&self) -> Result<u16, String> {
    match self.get("Port") {
        None => Ok(22),
        Some(p) => p.parse().map_err(|_| format!("porta inválida: {p}")),
    }
}
```

Quem chama **não pode** usar o `u16` sem antes tratar a possibilidade de
erro: o compilador não deixa. Em `src/app.rs`, `start_ping`:

```rust
match host.effective_port() {
    Err(e) => self.error(e),
    Ok(port) => { /* inicia o teste */ }
}
```

> Se você ignorar um `Result` (chamar a função e não usar o retorno), o
> compilador avisa: `unused Result that must be used`. Para descartar de
> propósito, escreva `let _ = ...;`, como em `src/connectivity.rs`.

## O operador `?`

Tratar cada erro com `match` seria cansativo. O `?` faz o caso mais comum,
que é **repassar o erro para cima**:

```rust
let content = fs::read_to_string(&path)?;
```

equivale a:

```rust
let content = match fs::read_to_string(&path) {
    Ok(c) => c,
    Err(e) => return Err(e.into()),   // `.into()` converte o tipo de erro se preciso
};
```

Regras:

- Só pode ser usado numa função que devolve `Result` (ou `Option`, para
  repassar `None`).
- O `.into()` implícito permite que um `std::io::Error` vire, por exemplo, um
  `anyhow::Error`, desde que exista a conversão `From` (capítulo 6).

O `?` também funciona com `Option`. Em `src/form.rs`, `spec`, dentro de uma
closure que devolve `Option`:

```rust
let key = field.key?;   // se `field.key` for None, a closure devolve None
```

E pode aparecer encadeado:

```rust
// src/ssh_config/edit.rs
Ok(checked_lines(host)?[host.lines.clone()].to_vec())
```

## Transformar erros

| Método | Para quê |
|---|---|
| `map_err(f)` | trocar o tipo/mensagem do erro |
| `ok()` | `Result<T, E>` → `Option<T>` (descarta o erro) |
| `unwrap_or(x)`, `unwrap_or_else(f)`, `unwrap_or_default()` | valor padrão em caso de erro |
| `is_ok()`, `is_err()`, `is_ok_and(pred)` | testes |

Em `src/ssh_config/parser.rs`, `resolve_include`, os erros de cada arquivo do
glob são descartados de propósito:

```rust
paths.filter_map(Result::ok)   // fica só com os Ok
```

## `panic!`: quando é um bug

Um pânico interrompe a thread com uma mensagem e o *stack trace*. Use-o para
situações que **indicam um bug no programa**, não para erros esperados.

Formas de entrar em pânico:

```rust
panic!("isto não deveria acontecer");
vetor[99];            // índice fora da faixa
opcao.unwrap();       // em um None
resultado.unwrap();   // em um Err
resultado.expect("mensagem explicando por que nunca falha");
```

Neste projeto, `unwrap()` aparece **só nos testes**, onde um pânico é
justamente a forma de o teste falhar. No código da aplicação, um pânico
deixaria o terminal num estado ruim. O `ratatui::init()` instala um
*panic hook* para restaurar o terminal nesse caso (capítulo 11), mas é melhor
não chegar lá.

Há um ponto em que o código *aceita* um pânico teórico, com uma justificativa:

```rust
// src/ssh_config/mod.rs
pub fn name(&self) -> &str {
    &self.names[0]   // seguro: o parser nunca cria um host sem nomes
}
```

Essa é uma **invariante**: uma regra que o resto do código garante. Se
alguém criar um `SshHost` com `names` vazio, isso é um bug, e o pânico o
revela cedo.

## Tipos de erro: `String`, `Box<dyn Error>` e `anyhow`

Que tipo colocar no `E` de `Result<T, E>`? O projeto usa três abordagens,
cada uma onde faz sentido:

### `String`: mensagens para o usuário

`src/form.rs` (`validate`), `src/connectivity.rs` (`connect_ssh`),
`App::plan_save`: a mensagem vai direto para a tela, e ninguém precisa
inspecionar o tipo do erro. Simples e suficiente.

### `anyhow::Error`: erros de E/S com contexto

Ler e gravar arquivos pode falhar de muitas formas (`io::Error`,
`toml::de::Error`...). O `anyhow::Error` aceita **qualquer** erro e permite
anexar contexto:

```rust
use anyhow::{Context, Result};   // Result<T> = Result<T, anyhow::Error>

fs::write(path, content).with_context(|| format!("gravando {}", path.display()))
```

Se a gravação falhar, a mensagem final fica:

```
gravando /home/x/.ssh/work/config: Permission denied (os error 13)
```

Sem o contexto, seria só `Permission denied`, sem dizer *qual* arquivo.

- `.context("msg")` para texto fixo; `.with_context(|| ...)` para texto
  montado (a closure só roda se houver erro).
- Também funciona em `Option`: `home::home_dir().context("diretório home não encontrado")?`
  transforma `None` em erro.
- `bail!("msg")` retorna um erro na hora.
- `format!("{e:#}")` mostra o erro com toda a cadeia de contexto (usado nos
  popups de `src/app.rs`).

### `Box<dyn std::error::Error>`: a versão antiga

O código original usava `Result<T, Box<dyn std::error::Error>>` em todo
lugar. Funciona (é um "qualquer erro" da biblioteca padrão; o `dyn` é
explicado no capítulo 6), mas não tem o `.context()`. Para aplicações, o
`anyhow` é a escolha mais comum hoje. Para **bibliotecas**, o costume é
definir um enum de erros próprio (com o crate `thiserror`), para quem usa a
biblioteca poder reagir a cada tipo de erro.

## Padrão: erro que não é erro

Às vezes um "erro" do sistema é uma situação normal para o programa. Em
`src/ssh_config/edit.rs`, `read_lines`, um arquivo que ainda não existe é
tratado como vazio:

```rust
match fs::read_to_string(path) {
    Ok(c) => Ok(c.lines().map(str::to_string).collect()),
    Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),   // normal
    Err(e) => Err(e).with_context(|| format!("lendo {}", path.display())),  // erro de verdade
}
```

## Padrão: guardar o resultado para limpar antes de sair

```rust
// src/tui.rs
let mut terminal = ratatui::init();
let result = event_loop(&mut terminal, app);   // sem `?` aqui!
ratatui::restore();                            // sempre restaura o terminal
result                                         // e só então devolve o erro, se houver
```

Com `event_loop(...)?`, um erro sairia da função antes do `restore()`.

## Resumo

```
O erro é esperado (entrada do usuário, rede, arquivo)?
├── sim → Result
│         ├── a mensagem vai para a tela?                  → Result<T, String>
│         ├── vem de E/S e precisa de contexto (aplicação) → anyhow::Result<T>
│         └── é uma biblioteca e quem usa precisa reagir   → enum de erros próprio
└── não, só acontece se houver um bug → panic! / unwrap / expect
```
