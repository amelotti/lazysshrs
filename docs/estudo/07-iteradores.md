# 07. Closures e iteradores

Boa parte do código do projeto é escrita como **cadeias de iteradores**, um
estilo vindo da programação funcional. Dominar este capítulo torna o resto
do código muito mais fácil de ler.

## Closures

Uma closure é uma função anônima que pode **capturar** variáveis do escopo
onde foi criada:

```rust
let limite = 10;
let maior = |x: usize| x > limite;   // captura `limite`
maior(15);                           // true
```

Sintaxe:

```rust
|x| x + 1                    // um parâmetro, corpo de uma expressão
|a, b| a + b                 // dois parâmetros
|| println!("oi")            // sem parâmetros
|x: u16| -> bool { x > 0 }   // com tipos e bloco
```

Os tipos geralmente são inferidos pelo uso. Às vezes é preciso anotá-los,
como em `src/ssh_config/parser.rs`: `line.find(|c: char| c.is_whitespace())`.

### Como uma closure captura

O compilador escolhe a forma de captura mais leve que funcione:

| Captura | Quando | Trait resultante |
|---|---|---|
| `&T` (empréstimo) | a closure só lê | `Fn` (pode ser chamada várias vezes) |
| `&mut T` | a closure altera a variável | `FnMut` |
| `T` (posse) | a closure consome a variável, ou foi marcada com `move` | `FnOnce` (se consome) |

### `move`

`move` força a closure a **tomar posse** de tudo o que captura. É necessário
quando a closure vai viver mais que o escopo onde foi criada:

```rust
// src/connectivity.rs
thread::spawn(move || {
    let _ = tx.send(tcp_check(&hostname, port));
});
```

A thread pode continuar rodando depois que `spawn_tcp_check` retorna. Sem
`move`, a closure guardaria referências para variáveis locais que deixariam
de existir. O compilador não permite isso.

Outro caso, em `src/ssh_config/mod.rs`, `get_all`: o filtro devolvido dentro
do iterador precisa carregar a `key` consigo, então usa `move |d| ...`.

### Passando funções no lugar de closures

Funções e métodos também são valores. Quando a closure só repassaria o
argumento, dá para passar a função direto:

```rust
.filter_map(Entry::as_host)       // em vez de .filter_map(|e| e.as_host())
.map(str::to_string)              // em vez de .map(|s| s.to_string())
.map(Some)                        // construtor de enum também é função
.filter_map(Result::ok)
```

Isso só funciona quando os tipos batem exatamente. Em `src/ssh_config/edit.rs`,
`host_line` precisa da closure `|n| quote(n)` porque os itens são `&String` e
`quote` recebe `&str`. A conversão automática (*deref coercion*) acontece na
chamada dentro da closure, mas não ao passar a função como valor.

## Iteradores

Um iterador é qualquer coisa que implementa o trait `Iterator`, que tem um
único método obrigatório:

```rust
fn next(&mut self) -> Option<Self::Item>;   // Some(próximo) ou None quando acabou
```

O laço `for` é só açúcar sintático para chamar `next()` até receber `None`.

### Três formas de iterar uma coleção

```rust
for x in &vetor { }       // vetor.iter():      empresta; x: &T
for x in &mut vetor { }   // vetor.iter_mut():  empresta mutável; x: &mut T
for x in vetor { }        // vetor.into_iter(): consome o vetor; x: T
```

Depois do terceiro, `vetor` não existe mais: seus itens foram movidos.

### São preguiçosos (lazy)

Adaptadores como `map` e `filter` **não fazem nada** sozinhos: eles montam
uma "receita". O trabalho só acontece quando um *consumidor* (`collect`,
`count`, `for`, `find`...) pede os itens.

```rust
let it = hosts.iter().map(|h| h.name());   // nada foi calculado ainda
let nomes: Vec<&str> = it.collect();       // agora sim
```

Vantagem: cadeias longas não criam vetores intermediários. Cada item passa
pela cadeia inteira antes do próximo começar. E consumidores como `find` e
`any` **param cedo**, assim que acham a resposta.

## Catálogo: os adaptadores do projeto

### Transformar

| Adaptador | O que faz | Exemplo |
|---|---|---|
| `map(f)` | transforma cada item | `.map(\|d\| d.value.as_str())` |
| `filter(pred)` | mantém os que passam no teste | `.filter(\|p\| p.is_file())` |
| `filter_map(f)` | transforma e descarta os `None` (map + filter) | `.filter_map(Entry::as_host)` |
| `flat_map(f)` | cada item vira vários; "achata" | `status_bar` em `src/ui.rs` |
| `enumerate()` | `(índice, item)` | `content.lines().enumerate()` |
| `zip(outro)` | anda em dois iteradores juntos: `(a, b)` | `FIELDS.iter().zip(&self.values)` |
| `chain(outro)` | um depois do outro | `score` em `src/app.rs` |
| `skip(n)` | pula os n primeiros | `render_edit` |
| `cloned()` | `&T` → `T` (clonando cada item) | `block.iter().cloned()` |

### Consumir

| Consumidor | Devolve | Exemplo |
|---|---|---|
| `collect()` | uma coleção (`Vec`, `HashSet`, `String`...) | quase toda cadeia |
| `count()` | quantos itens | `config.hosts().count()` |
| `find(pred)` | `Option` do primeiro que passa | `find_host` |
| `position(pred)` | `Option` do índice do primeiro | `select_host_named` |
| `any(pred)`, `all(pred)` | `bool` | `is_pattern`, `finish` |
| `max()`, `min()` | `Option` do maior/menor | `score` |
| `sum()` | soma | `render_popup` |
| `next()`, `next_back()` | o primeiro / o último | `reload` |
| `for` | (executa o corpo) | |

### `collect` e o tipo de destino

`collect` pode montar várias coleções diferentes. Ele descobre qual pelo tipo
esperado:

```rust
let hosts: Vec<usize> = self.host_indices().collect();          // anotação na variável
config.files = visited.into_iter().collect();                   // tipo do campo
.collect::<Vec<_>>()                                            // "turbofish"
```

O `::<Tipo>` se chama **turbofish** (pela semelhança com um peixe `::<>`).
O `_` dentro de `Vec<_>` pede ao compilador que deduza o tipo dos itens.

## Lendo uma cadeia real

`src/app.rs`, `update_search`:

```rust
let mut scored: Vec<(usize, i64)> = self
    .config
    .entries
    .iter()                                          // 1. &Entry
    .enumerate()                                     // 2. (usize, &Entry)
    .filter_map(|(i, e)| e.as_host().map(|h| (i, h)))// 3. (usize, &SshHost), sem cabeçalhos
    .filter_map(|(i, h)| if query.is_empty() {       // 4. (usize, i64): índice e pontuação;
        Some((i, 0))                                 //    sem consulta, todos com 0;
    } else {                                         //    com consulta, só os que casam
        self.score(h, &query).map(|s| (i, s))
    })
    .collect();                                      // 5. monta o Vec
scored.sort_by(|a, b| b.1.cmp(&a.1));                // 6. maior pontuação primeiro
self.search.results = scored.into_iter().map(|(i, _)| i).collect();  // 7. só os índices
```

**Dica de leitura**: anote mentalmente (ou num comentário) o tipo do item
depois de cada etapa, como foi feito acima. O RustRover mostra esses tipos
como *inlay hints* no fim de cada linha da cadeia.

Outra, `src/app.rs`, `score`:

```rust
let fields = host.names.iter().map(String::as_str)   // &str de cada nome
    .chain(host.get("HostName"))                     // + o HostName (Option é iterável: 0 ou 1 item)
    .chain(host.get("User"));                        // + o User
fields.filter_map(|f| self.matcher.fuzzy_match(f, query)).max()
```

Um `Option` também é iterável (produz 0 ou 1 item), por isso entra no `chain`.
O `max()` de um iterador vazio é `None`: "nenhum campo casou".

## Iterador × laço `for`

As duas formas são igualmente rápidas; o compilador otimiza cadeias de
iteradores muito bem (de novo, *abstração de custo zero*). A escolha é de
legibilidade:

- **Iteradores** ficam melhores quando o problema é "transformar uma coleção
  em outra": filtrar, mapear, contar, buscar.
- **Laços** ficam melhores quando há muito estado mutável, vários `break` e
  `continue`, ou efeitos colaterais. O `parse` (`src/ssh_config/parser.rs`) é
  um laço `for` porque mantém `current`, `in_match` e `needs_header` entre as
  linhas.

## Devolvendo iteradores

Funções podem devolver iteradores com `impl Iterator` (capítulo 6), o que
evita criar um `Vec` só para quem chama percorrê-lo:

```rust
fn host_indices(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
    self.config.entries.iter().enumerate()
        .filter(|(_, e)| e.as_host().is_some())
        .map(|(i, _)| i)
}
```

`DoubleEndedIterator` é um iterador que também anda de trás para frente
(`next_back`, `rev`). O `'_` indica que o iterador empresta `self`.
