# 08. Estruturas de dados

Este capítulo explica as estruturas de dados que o projeto usa: como
funcionam por dentro, quanto custa cada operação e por que cada uma foi
escolhida.

## Notação Big-O, em uma página

Big-O descreve como o custo de uma operação **cresce** com o tamanho da
entrada (`n`), ignorando constantes:

| Notação | Nome | Intuição | Exemplo |
|---|---|---|---|
| O(1) | constante | não depende de n | ler `vec[i]` |
| O(log n) | logarítmica | dobrar n soma um passo | busca binária |
| O(n) | linear | dobrar n dobra o custo | percorrer uma lista |
| O(n log n) | linearítmica | | ordenar |
| O(n²) | quadrática | dobrar n quadruplica | dois laços aninhados sobre a lista |

"O(1) **amortizado**" significa que a operação às vezes é cara, mas, na média
de muitas operações, o custo por operação é constante (veja `Vec::push`).

Para os tamanhos deste projeto (dezenas ou centenas de hosts), quase tudo é
instantâneo. Mesmo assim, vale entender os custos: são esses hábitos que
separam um programa que escala de um que trava com 100 mil itens.

## `Vec<T>`: o array dinâmico

A estrutura mais usada em Rust (e no projeto). Um `Vec` guarda três coisas
na stack: um ponteiro para um bloco contíguo no heap, o **tamanho** (quantos
itens tem) e a **capacidade** (quantos cabem antes de precisar crescer).

```
len = 3, capacity = 4
┌───┬───┬───┬───┐
│ a │ b │ c │   │   ← memória contígua no heap
└───┴───┴───┴───┘
```

### Como o `push` é O(1) amortizado

Quando `len == capacity`, o `push` precisa de mais espaço: ele aloca um bloco
**com o dobro** do tamanho, copia tudo e libera o antigo. Essa cópia custa
O(n), mas acontece cada vez mais raramente (com 1, 2, 4, 8, 16... itens).
Somando todas as cópias para n pushes, o total fica em torno de 2n, ou seja,
O(1) por push em média.

Se você sabe o tamanho final, pode evitar as realocações:

```rust
// src/ssh_config/edit.rs, render_edit
let mut out = Vec::with_capacity(original.len());
```

### Custos

| Operação | Custo | Uso no projeto |
|---|---|---|
| `v[i]`, `v.get(i)` | O(1) | `self.config.entries.get(i)` |
| `push`, `pop` (no fim) | O(1) amortizado | em todo lugar |
| `insert(i, x)`, `remove(i)` | **O(n)**: desloca tudo depois de i | `remove_block` |
| `drain(a..b)` | O(n) | `remove_block` |
| `splice(a..b, novos)` | O(n + m) | `replace_block`, `ensure_included` |
| `contains`, `iter().find` | **O(n)**: busca linear | `config.files.contains(&file)` |
| `sort` | O(n log n), **estável** | `update_search`, `resolve_include` |
| `len`, `is_empty` | O(1) | |

O `get(i)` devolve `Option` (`None` fora da faixa); o `v[i]` entra em pânico.
Prefira `get` quando o índice vem de fora (como uma seleção que pode estar
desatualizada).

### Por que memória contígua importa

Processadores leem memória em blocos (*linhas de cache*). Percorrer um `Vec`
lê posições vizinhas, que já estão no cache, o que é muito rápido. Por isso,
em coleções pequenas, uma busca linear num `Vec` costuma ser mais rápida que
um `HashMap`, apesar do O(n). Na prática, `Vec` deve ser sua escolha padrão,
até ter um motivo para usar outra coisa.

### Fatias: `&[T]`

Uma fatia é uma **visão** de parte de um `Vec` (ou array): um ponteiro e um
tamanho, sem cópia.

```rust
&self.names[1..]                  // aliases: do índice 1 até o fim
checked_lines(host)?[host.lines.clone()].to_vec()   // fatia e copia para um Vec novo
```

Funções que só leem uma sequência devem receber `&[T]`, que aceita `Vec`,
arrays e fatias de qualquer um deles.

## Decisão de modelagem: `Vec<Directive>` em vez de `HashMap`

O código original guardava as diretivas de um host num
`HashMap<String, String>`. A versão atual usa `Vec<Directive>`. Por quê?

| Requisito | `HashMap` | `Vec<Directive>` |
|---|---|---|
| Manter a ordem do arquivo | ❌ ordem imprevisível | ✅ |
| Chaves repetidas (`LocalForward` 2x) | ❌ a segunda sobrescreve a primeira | ✅ |
| Busca por chave | O(1) | O(n) |

Um host tem, no máximo, umas dez diretivas. Uma busca linear em dez itens é
instantânea, e o `HashMap` **perdia dados** (o segundo `LocalForward`). Este é
um bom exemplo de que a complexidade assintótica não é o único critério: a
estrutura precisa, antes de tudo, representar os dados corretamente.

## `HashSet<T>` e tabelas hash

Um `HashSet` guarda **valores únicos**, com inserção e busca em O(1) em média.

### Como funciona uma tabela hash

1. Uma **função hash** transforma o valor num número
   (`hash("/home/x/.ssh/config") = 8273648...`).
2. O número, módulo o tamanho da tabela, escolhe um **balde** (*bucket*).
3. O valor é guardado naquele balde. Para buscar, calcula-se o hash de novo
   e olha-se direto no balde certo, sem percorrer tudo.
4. Dois valores diferentes podem cair no mesmo balde (**colisão**). Por isso
   cada busca ainda compara o valor com `==`, e o pior caso (todos no mesmo
   balde) é O(n). Com uma boa função hash, isso praticamente não acontece.
5. Quando a tabela enche, ela cresce e redistribui tudo (de novo, O(1)
   amortizado).

Para ser guardado num `HashSet`, o tipo precisa implementar `Hash` e `Eq`.
O `HashMap<K, V>` usa exatamente a mesma estrutura, com um valor associado a
cada chave.

### Uso no projeto

**Arquivos visitados** (`src/ssh_config/parser.rs`, `load`):

```rust
let mut visited = HashSet::new();
// ...
if ... || !visited.insert(path.clone()) {   // insert devolve false se já existia
    return Ok(None);
}
```

`insert` faz duas coisas numa operação O(1): testa se o arquivo já foi lido
e o registra. É o que impede um laço infinito de `Include` (capítulo 9).

**Chaves já escritas** (`src/ssh_config/edit.rs`, `render_edit`):

```rust
let mut emitted = HashSet::new();
if emitted.insert(*key) { /* primeira ocorrência: escreve os valores */ }
```

### A ordem de um `HashSet` é imprevisível

A ordem de iteração depende dos hashes, e o Rust ainda sorteia uma semente
aleatória por execução (proteção contra ataques que forçam colisões). Por
isso, em `load`, a lista de arquivos é ordenada depois de sair do conjunto:

```rust
config.files = visited.into_iter().collect();
config.files.sort();   // resultado estável, independente dos hashes
```

### `BTreeSet` / `BTreeMap`: a alternativa ordenada

Guardam os itens **ordenados**, com operações em O(log n) (são árvores B,
uma variação de árvore de busca balanceada). Use quando precisar iterar em
ordem ou buscar por faixa. Aqui não foi necessário.

## `String`: um `Vec<u8>` com garantia de UTF-8

Por dentro, uma `String` é um `Vec<u8>` com a promessa de que os bytes são
UTF-8 válido. Por isso herda os custos do `Vec`:

| Operação | Custo |
|---|---|
| `push(c)`, `push_str(s)` | O(1) amortizado |
| `len()` (bytes) | O(1) |
| `chars().count()` (caracteres) | **O(n)**: precisa decodificar tudo |
| `contains`, `find` (de outro texto) | O(n + m): o Rust usa o algoritmo *Two-Way*, linear |
| `s[a..b]` (por bytes) | O(1), mas entra em pânico se cortar um caractere |

Não existe acesso ao "n-ésimo caractere" em O(1), porque os caracteres têm
tamanhos variáveis. Se precisar disso com frequência, converta uma vez para
`Vec<char>`.

`format!` e `join` alocam uma `String` nova a cada chamada. Num desenho de
tela isso é irrelevante; num laço que roda milhões de vezes, vale reutilizar
um buffer.

## `Range<usize>`: intervalos semiabertos

`a..b` inclui `a` e **exclui** `b`: `[a, b)`. O tipo é `Range<usize>`.

```rust
pub lines: Range<usize>,   // linhas do bloco no arquivo
```

Por que semiaberto? Porque as contas ficam simples:

- tamanho = `b - a` (sem `+ 1`);
- intervalos vizinhos se encaixam: `[0, 3)` e `[3, 7)` não se sobrepõem e não
  deixam buraco;
- intervalo vazio = `a..a`.

Ranges também indexam fatias (`&v[2..5]`) e servem para `drain`/`splice`. Os
intervalos aparecem de novo no capítulo 9, na edição de blocos.

## `Option<T>` como estrutura de dados

`Option<T>` é uma "coleção de 0 ou 1 item". Por isso é iterável e entra em
`chain`, e por isso `Option::into_iter()` aparece em `src/form.rs`:

```rust
host.get(key).into_iter().collect()   // Vec com 0 ou 1 item
```

Detalhe de implementação: `Option<&T>` ocupa o mesmo espaço que `&T`, porque
uma referência nunca é nula e o `None` usa o valor 0. Você tem segurança sem
custo de memória (*niche optimization*).

## Índices em vez de referências

Em `src/app.rs`, os resultados da busca são `Vec<usize>` (índices em
`config.entries`), e não `Vec<&SshHost>`. O capítulo 3 explicou o motivo do
ponto de vista do borrow checker. Do ponto de vista de estruturas de dados,
isso é uma versão simples do padrão **arena**: todos os objetos ficam num
`Vec` central, e as outras estruturas guardam índices para eles. É comum em
Rust para grafos, árvores com ponteiros para o pai e jogos.

O cuidado: se o `Vec` central mudar (um host for removido), os índices
antigos ficam inválidos. Por isso o `App` reconstrói a busca e a seleção
depois de cada `reload`.

## `mpsc::channel`: uma fila entre threads

Um canal é uma **fila FIFO** (o primeiro a entrar é o primeiro a sair)
segura para uso entre threads, com uma ponta de envio e uma de recebimento.
Detalhes no capítulo 10.

## Resumo: qual estrutura usar

```
Preciso de...
├── uma sequência ordenada, acesso por posição           → Vec<T>
├── uma sequência de tamanho fixo, conhecido ao compilar → [T; N]
├── testar "já vi este valor?" rápido                    → HashSet<T>
├── buscar valor por chave rápido                        → HashMap<K, V>
├── o mesmo, mas iterando em ordem de chave              → BTreeMap<K, V>
├── fila com inserção/remoção nas duas pontas            → VecDeque<T>
├── sempre pegar o maior / menor                         → BinaryHeap<T>
└── um valor que pode não existir                        → Option<T>
```

E a regra prática: comece com `Vec`. Troque quando um requisito (unicidade,
busca por chave com muitos itens, ordem) pedir outra coisa.
