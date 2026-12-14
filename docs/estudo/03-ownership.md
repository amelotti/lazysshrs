# 03. Ownership e borrowing

Este é o capítulo que separa o Rust das outras linguagens. Vale ler devagar,
talvez duas vezes. Tudo o que vem depois depende dele.

## Antes: stack e heap

Programas guardam dados em dois lugares:

- **Stack (pilha)**: memória rápida, organizada em "camadas" que empilham a
  cada chamada de função e desempilham quando ela retorna. Só cabe ali o que
  tem tamanho conhecido em tempo de compilação: números, `bool`, `char`,
  tuplas e arrays de tamanho fixo.
- **Heap (monte)**: memória para dados de tamanho variável ou que precisam
  sobreviver à função que os criou. Alocar e liberar no heap custa mais.

Uma `String` é dividida em duas partes:

```
stack (a variável)            heap (o conteúdo)
┌────────────┬─────┐          ┌───┬───┬───┬───┐
│ ponteiro ──┼─────┼────────▶ │ w │ e │ b │ 1 │
│ tamanho: 4 │     │          └───┴───┴───┴───┘
│ capacid.: 8│     │
└────────────┴─────┘
```

O problema central de qualquer linguagem é: **quem libera o conteúdo do
heap, e quando?** Liberar cedo demais causa *use-after-free* (ler memória que
já foi devolvida). Liberar duas vezes corrompe a memória. Não liberar causa
vazamento.

## As três regras de ownership

1. Cada valor tem **um único dono** (uma variável).
2. Só existe um dono por vez.
3. Quando o dono sai de escopo, o valor é **liberado** (o Rust chama `drop`).

```rust
{
    let s = String::from("web");   // `s` é dona do texto
    // usa `s`...
}                                  // `s` sai de escopo: o texto é liberado aqui
```

Não há coletor de lixo e não há `free()` manual: o compilador insere a
liberação no fim do escopo do dono.

## Move: transferir a posse

Atribuir ou passar um valor para uma função **move** a posse:

```rust
let a = String::from("web");
let b = a;              // a posse passou para `b`
println!("{a}");        // ERRO: borrow of moved value: `a`
```

Por que não copiar? Porque copiar uma `String` significa alocar memória nova
e duplicar o conteúdo, uma operação cara que o Rust nunca faz escondido. E por
que não deixar `a` e `b` apontarem para o mesmo texto? Porque aí, no fim do
escopo, os dois tentariam liberá-lo (*double free*).

No projeto, em `src/ssh_config/parser.rs`:

```rust
entries.push(Entry::Host(host));   // `host` é MOVIDO para dentro do Vec
// daqui em diante, `host` não pode mais ser usado
```

### Clone: cópia explícita

Quando você realmente quer uma cópia, pede com `.clone()`:

```rust
let b = a.clone();      // nova alocação, conteúdo duplicado; `a` continua válida
```

Ver `.clone()` no código é um sinal de "aqui existe um custo". Em
`src/ssh_config/edit.rs`, `impl From<&SshHost> for HostLocation` clona os
campos porque recebeu só uma referência e precisa montar uma struct com
posse dos dados.

### Copy: tipos baratos são copiados

Tipos pequenos que vivem inteiros na stack (números, `bool`, `char`, e
structs/enums marcados com `#[derive(Copy, Clone)]`) são **copiados** em vez
de movidos:

```rust
let x = 5;
let y = x;       // cópia; `x` continua válido
```

O enum `Screen` em `src/app.rs` é `Copy`, por isso `self.screen = p.back`
não "esvazia" o `p`.

## Borrowing: emprestar em vez de transferir

Mover a posse a cada chamada de função seria impraticável. A alternativa é
**emprestar**, criando uma *referência*:

```rust
fn tamanho(s: &String) -> usize {   // recebe um empréstimo
    s.len()
}                                   // o empréstimo acaba; nada é liberado

let nome = String::from("web");
tamanho(&nome);                     // `&` cria a referência
println!("{nome}");                 // ok: `nome` continua sendo a dona
```

Existem dois tipos de empréstimo:

| | `&T` (compartilhado) | `&mut T` (exclusivo) |
|---|---|---|
| Permite | só ler | ler e alterar |
| Quantos ao mesmo tempo | **quantos quiser** | **apenas um**, e nenhum `&T` junto |

Essa é **a regra de ouro do borrow checker**:

> Em um dado momento, você pode ter **vários leitores** OU **um escritor**,
> nunca os dois.

Por que essa regra? Ela elimina uma família inteira de bugs. Exemplo
clássico em outras linguagens: percorrer uma lista enquanto a altera.

```rust
for h in &hosts {          // empréstimo compartilhado durante o laço
    hosts.push(...);       // ERRO: empréstimo exclusivo ao mesmo tempo
}
```

Em Java isso dá `ConcurrentModificationException` em tempo de execução. Em
C++, comportamento indefinido. Em Rust, **não compila**. A mesma regra, com
threads, impede *data races* (capítulo 10).

## Quanto tempo dura um empréstimo (NLL)

Um empréstimo dura do ponto em que é criado **até o último uso**, não até o
fim do bloco. Isso se chama *non-lexical lifetimes* (NLL).

### Caso real 1: E0502 em `App::new`

A primeira versão de `src/app.rs` tinha:

```rust
app.select_index(app.host_indices().next());
```

E o compilador recusou:

```
error[E0502]: cannot borrow `app` as mutable because it is also borrowed as immutable
```

O que aconteceu, passo a passo:

1. `app.host_indices()` cria um iterador que **empresta `app` para leitura**.
2. `.next()` produz o primeiro índice, mas o iterador temporário só é
   descartado no fim da instrução inteira.
3. `app.select_index(...)` precisa de `&mut app` enquanto o empréstimo de
   leitura ainda existe. Leitor e escritor ao mesmo tempo: erro.

A correção foi separar em duas instruções:

```rust
let first = app.host_indices().next();   // empréstimo de leitura começa e termina aqui
app.select_index(first);                 // agora o empréstimo exclusivo é permitido
```

`first` é um `Option<usize>`, um número copiado, sem ligação nenhuma com `app`.

### Caso real 2: E0506 em `open_edit_form`

```rust
let Some(host) = self.selected_host() else { return };   // `host` empresta `self`
self.form = HostForm::from_host(host, ...);              // altera `self`...
self.form_target = FormTarget::Edit(host.into());        // ...e `host` ainda é usado aqui
```

```
error[E0506]: cannot assign to `self.form` because it is borrowed
```

`host` é uma referência para dentro de `self.config`. Atribuir a `self.form`
exige alterar `self` enquanto `host` ainda vai ser usado na linha seguinte.
A correção foi montar o formulário numa variável e atribuir só depois do
último uso de `host`:

```rust
let form = HostForm::from_host(host, ...);
self.form_target = FormTarget::Edit(host.into());   // último uso de `host`
self.form = form;                                   // empréstimo já terminou
```

> **Lição**: quando o borrow checker reclamar, pergunte "qual empréstimo
> ainda está vivo aqui?". Na maioria das vezes, a solução é reordenar as
> linhas, extrair um valor para uma variável ou clonar algo barato.

## Lifetimes: dando nome à duração de um empréstimo

Toda referência tem um *lifetime*: o trecho do programa em que ela é válida.
Na maioria das vezes o compilador deduz sozinho. Às vezes ele precisa de
ajuda.

```rust
// src/ssh_config/mod.rs
pub fn name(&self) -> &str {
    &self.names[0]
}
```

O `&str` devolvido aponta para dentro de `self`. O compilador entende que ele
não pode viver mais que o `SshHost`. Isso é a **elisão de lifetimes**: com
uma única referência de entrada (`&self`), a de saída é ligada a ela
automaticamente. A versão explícita seria:

```rust
pub fn name<'a>(&'a self) -> &'a str
```

Leia `'a` como "algum trecho de tempo chamado a". A assinatura diz: "o
resultado vale enquanto o empréstimo de `self` valer".

Quando a elisão não basta, você escreve os lifetimes. Em `get_all`:

```rust
pub fn get_all<'a>(&'a self, key: &str) -> impl Iterator<Item = &'a str> + 'a {
    let key = key.to_owned();
    self.directives.iter()
        .filter(move |d| d.key.eq_ignore_ascii_case(&key))
        .map(|d| d.value.as_str())
}
```

O iterador devolvido aponta para dentro de `self.directives`, então não pode
viver mais que `self` (`+ 'a`). E por que copiar `key` para uma `String`? Se
o filtro guardasse o `&str` recebido, o iterador dependeria *também* do
lifetime de `key`, que pode ser mais curto que o de `self`. Com a cópia, ele
só depende de `self`. Sem a cópia, o compilador recusa com
`E0621: explicit lifetime required in the type of key`: ele pede que `key`
também seja marcado com `'a`, o que obrigaria quem chama a manter a chave viva
enquanto usar o iterador.

### `'static`

`'static` é o lifetime que dura o programa inteiro. Literais de texto são
`&'static str` porque ficam embutidos no binário. Em `src/form.rs`, os
rótulos dos campos são `&'static str`:

```rust
pub struct Field {
    pub label: &'static str,   // sempre um literal fixo no código
    // ...
}
```

### Por que structs costumam guardar dados com posse

Uma struct que guarda uma referência precisa declarar o lifetime dela
(`struct Foo<'a> { s: &'a str }`), e esse lifetime "contamina" todo código
que usa a struct. Por isso, como regra geral, structs guardam `String`,
`Vec`, `PathBuf` (com posse), e funções recebem `&str`, `&[T]`, `&Path`
(emprestados).

No `App`, a busca guarda **índices** (`Vec<usize>`) em vez de `Vec<&SshHost>`:
referências para dentro de `self.config` impediriam alterar `self.config`
enquanto existissem. Índices são números, sem lifetime. Esse padrão (guardar
índices em vez de referências) aparece muito em Rust.

## Drop e RAII

Quando o dono sai de escopo, o Rust chama `drop`, que libera o valor. Tipos
podem personalizar o `drop` para liberar **qualquer recurso**, não só
memória. Esse padrão se chama RAII (*Resource Acquisition Is
Initialization*). No projeto:

- `TcpStream` (`src/connectivity.rs`): a conexão é fechada no `drop`. Não
  existe `close()` manual.
- `TempDir` (testes): a pasta temporária é apagada no `drop`. Por isso o
  `setup` dos testes devolve o `TempDir` junto: se ele fosse descartado
  dentro do `setup`, a pasta sumiria antes do teste usá-la.
- `Receiver` (`src/app.rs`): ao atribuir `self.ping = None`, o receptor antigo
  é descartado; o `send` da thread passa a falhar, e ela termina.

## `take`: tirar um valor de dentro de algo emprestado

Você não pode mover um campo para fora de uma struct que só pegou emprestada
(ficaria um "buraco"). `Option::take()` resolve: tira o valor e deixa `None`
no lugar.

```rust
// src/ssh_config/parser.rs
finish(current.take(), ...);   // `current` vira None; `finish` recebe o host com posse
```

`std::mem::take(&mut s)` faz o mesmo para qualquer tipo com valor padrão (uma
`String` fica vazia). Veja `split_args`.

## Resumo visual

```
           posse (T)                  empréstimo (&T)            empréstimo (&mut T)
quem       um dono                    vários leitores            um único escritor
pode       tudo, inclusive mover      ler                        ler e alterar
custo      move: O(1), sem cópia      O(1)                       O(1)
fim        drop no fim do escopo      no último uso              no último uso
```

## Para praticar

1. Em `src/app.rs`, `reload`, o `.clone()` de `self.config.workdir.clone()`
   é desnecessário. Remova e veja que compila. Explique por quê.
2. Em `App::new`, junte as duas linhas de volta em uma e leia o erro inteiro.
3. Em `src/ssh_config/mod.rs`, remova o `let key = key.to_owned();` de
   `get_all` (usando `key` direto no filtro) e leia o erro de lifetime.

Desfaça as mudanças depois. Com tudo commitado, `git restore src/` volta os
arquivos ao último commit. Cuidado: esse comando descarta **todas** as
alterações não commitadas em `src/`.
