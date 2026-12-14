# 09. Algoritmos no projeto

Um gerenciador de configuração SSH parece simples, mas por baixo dele há
vários algoritmos clássicos. Este capítulo apresenta cada um no contexto do
código.

## 1. Tokenização com máquina de estados: `split_args`

**Problema**: separar `web "meu servidor" w1` em `["web", "meu servidor", "w1"]`.
Um `split_whitespace()` comum quebraria `"meu servidor"` em dois.

**Solução**: percorrer caractere a caractere, mantendo um **estado**: estamos
dentro ou fora de aspas?

```
                   '"'
        ┌───────────────────────┐
        ▼                       │
  ┌───────────┐   '"'     ┌───────────┐
  │ FORA DE   │──────────▶│ DENTRO DE │
  │ ASPAS     │           │ ASPAS     │
  └───────────┘           └───────────┘
   espaço: fecha o token   espaço: faz parte do token
   outro: acumula          outro: acumula
```

```rust
// src/ssh_config/parser.rs
for c in value.chars() {
    match c {
        '"' => quoted = !quoted,                              // troca de estado
        c if c.is_whitespace() && !quoted => {                // fim de token
            if !current.is_empty() {
                args.push(std::mem::take(&mut current));
            }
        }
        c => current.push(c),                                 // acumula
    }
}
if !current.is_empty() { args.push(current); }               // último token
```

Isso é um **autômato finito**: um conjunto pequeno de estados e regras de
transição para cada entrada. Lexers de linguagens de programação, parsers de
CSV e validadores de formato usam a mesma ideia.

**Complexidade**: O(n), uma passada só.

**Detalhe**: o "último token" depois do laço é um erro clássico de esquecer.
Se o texto não termina com espaço, o último token está em `current` quando o
laço acaba.

## 2. Parser linha a linha com estado: `parse`

O `parse` (mesmo arquivo) é uma máquina de estados maior. O estado é
formado por três variáveis:

- `current: Option<SshHost>`: o bloco `Host` em construção, se houver;
- `in_match: bool`: estamos dentro de um bloco `Match`?;
- `needs_header: bool`: o próximo host precisa de cabeçalho de grupo?

E cada linha provoca uma transição:

| Linha | Ação |
|---|---|
| vazia ou comentário | ignora |
| `Host ...` | fecha o host atual (se houver), abre um novo |
| `Match ...` | fecha o host atual, entra em `in_match` |
| `Include ...` (nível superior) | fecha o host atual, lê os arquivos incluídos |
| outra diretiva | adiciona ao host atual (ou ignora, se não houver um) |
| fim do arquivo | fecha o host atual |

O ato de "fechar" ficou numa closure, `finish`, chamada em quatro lugares.
Ela também decide se o host entra na lista (hosts só de padrões, como
`Host *`, ficam de fora).

### Registrando intervalos

Enquanto lê, o parser guarda em que linhas cada bloco está:

```rust
"host" => { current = Some(SshHost { lines: idx..idx + 1, /* ... */ }); }
_      => { host.lines.end = idx + 1; }   // cada diretiva estende o fim
```

O bloco vai da linha `Host` até a **última diretiva**. Comentários e linhas
vazias *depois* dela não fazem parte, porque costumam pertencer ao próximo
bloco (`# servidores de produção` antes de um `Host`). Esse intervalo é o que
permite editar só o bloco (seção 5).

## 3. Grafo de includes: busca em profundidade com detecção de ciclos

Os arquivos de configuração formam um **grafo dirigido**: cada arquivo é um
vértice, e cada `Include` é uma aresta.

```
        config
       ╱      ╲
work/config   conf.d/*.conf ──▶ a.conf, b.conf
      │
      └──▶ config   ← ciclo! (work/config inclui o principal de volta)
```

Ler tudo é percorrer o grafo. O algoritmo usado é a **busca em profundidade**
(DFS, *depth-first search*): ao encontrar um `Include`, o parser lê o arquivo
incluído *imediatamente e por inteiro* (inclusive os includes dele), antes de
continuar o arquivo atual. Isso preserva a ordem em que o ssh leria as
diretivas.

A DFS é implementada por **recursão**: `parse` chama `load_file`, que chama
`parse` para o arquivo incluído.

```rust
fn load_file(config, path, depth, visited) -> Result<Option<Vec<Entry>>> {
    let path = canonical(path);
    if depth > MAX_INCLUDE_DEPTH || !path.is_file() || !visited.insert(path.clone()) {
        return Ok(None);                         // caso base: não desce mais
    }
    let content = fs::read_to_string(&path)?;
    parse(config, &content, &path, depth, visited)   // passo recursivo
}
```

### Por que um conjunto de visitados

Num grafo com ciclos, uma DFS ingênua entra em laço infinito (A → B → A →
B...). A solução clássica é marcar os vértices já visitados num conjunto
(`HashSet`, capítulo 8) e não visitá-los de novo. O `visited.insert` faz o
teste e a marcação numa operação O(1).

### Por que canonicalizar

`~/.ssh/config`, `/home/x/.ssh/config` e `/home/x/.ssh/./config` são o mesmo
arquivo, com nomes diferentes. Para o conjunto de visitados funcionar, cada
vértice precisa de um **nome único**. `fs::canonicalize` resolve links
simbólicos, `.` e `..`, e produz esse nome. Sem isso, um mesmo arquivo
incluído por dois caminhos seria lido duas vezes, e um ciclo por caminhos
diferentes não seria detectado.

### Limite de profundidade

`MAX_INCLUDE_DEPTH = 16` (o mesmo valor do OpenSSH) é uma segunda proteção.
Com o conjunto de visitados, ciclos já não são um problema. O limite protege
a **pilha de chamadas**: cada nível de recursão ocupa espaço na stack, e uma
recursão profunda demais estoura a pilha (*stack overflow*).

**Complexidade**: O(V + E), em que V é o número de arquivos e E o de
includes. Cada arquivo é lido uma vez.

**Exercício mental**: como você faria a mesma travessia **sem recursão**?
(Resposta: com uma pilha explícita, um `Vec` usado com `push`/`pop`. É assim
que se evita *stack overflow* em grafos muito profundos.)

## 4. Expansão de glob

`Include conf.d/*.conf` é um **padrão** (*glob*), não um caminho. O crate
`glob` lista o diretório e testa cada nome contra o padrão:

- `*`: qualquer sequência de caracteres (exceto `/`);
- `?`: um caractere qualquer;
- `[abc]`: um dos caracteres listados.

O casamento de glob é um parente simplificado das expressões regulares.
Uma implementação típica usa *backtracking* no `*`: tenta casar o `*` com
zero caracteres; se o resto falhar, tenta com um; e assim por diante.

Depois do glob, o código **ordena** os arquivos (`files.sort()`), porque a
ordem em que o sistema de arquivos lista um diretório não é garantida, e a
ordem dos includes muda a ordem das diretivas (e o ssh usa a primeira que
encontra).

## 5. Edição por intervalos: `splice`, `drain` e merge

Com o intervalo de linhas de cada bloco, editar um arquivo vira uma operação
sobre um vetor de linhas:

```
linhas do arquivo:  0 Include outro
                    1
                    2 # web
                    3 Host web w1        ┐
                    4   HostName old     │ host.lines = 3..7
                    5   ProxyJump b      │
                    6   User u           ┘
                    7
                    8 Host db
```

- **Remover**: `lines.drain(3..7)`.
- **Substituir**: `lines.splice(3..7, novo_bloco)` (o bloco novo pode ter
  outro tamanho).
- **Adicionar**: `lines.extend(bloco)` no fim.
- **Incluir no topo**: `lines.splice(0..0, vec![include])`.

Todas são O(n) no número de linhas do arquivo (o `Vec` desloca o que vem
depois). Para arquivos de configuração, isso é nada.

### Reescrever um bloco preservando o resto: `render_edit`

O formulário controla algumas diretivas (HostName, User, Port...). As outras
(`ForwardAgent`, comentários...) precisam ficar intactas, **na mesma
posição**. O algoritmo percorre o bloco original uma vez:

```
para cada linha do bloco original:
    se for a linha Host        → escreve os nomes novos
    se for uma chave controlada:
        se é a 1ª vez que a vejo → escreve TODOS os valores novos dela, aqui
        senão                    → descarta (os valores já foram escritos)
    senão                      → copia a linha como está
no fim: chaves controladas que nunca apareceram → acrescenta
```

É um **merge em uma passada** (como a etapa de junção do *merge sort*, que
combina duas sequências num único percurso): de um lado, as linhas originais;
do outro, os valores do formulário. O `HashSet` `emitted` registra quais
chaves já foram escritas.

**Complexidade**: O(n · k), em que n é o número de linhas do bloco e k o de
campos controlados (a busca da chave em `spec.fields` é linear). Com k = 6,
é efetivamente O(n).

### Limpeza de linhas em branco

Depois de remover um bloco, podem sobrar duas linhas vazias seguidas, ou uma
no início ou no fim do arquivo. O laço em `remove_block` remove as linhas
vazias na "emenda" até que não haja duplicação. É um pequeno exemplo de
**normalização**: deixar os dados num formato canônico depois de uma
operação.

## 6. Controle de concorrência otimista: `checked_lines`

**Problema**: o app leu o arquivo às 10h00. Às 10h05 você editou o arquivo
no vim. Às 10h06 você salva um host pelo app. Se o app aplicasse o
intervalo `3..7` lido às 10h00, apagaria as linhas erradas.

**Solução**: antes de escrever, conferir se o bloco ainda está onde estava.

```rust
let still_there = lines.get(host.lines.start)        // a linha inicial existe?
    .and_then(|l| split_line(l))
    .filter(|(key, _)| key.eq_ignore_ascii_case("host"))   // é uma linha Host?
    .is_some_and(|(_, value)| split_args(value) == host.names)  // com os mesmos nomes?
    && host.lines.end <= lines.len();                // o fim cabe no arquivo?
if !still_there { bail!("... recarregue com 'r' ..."); }
```

Isso é **controle de concorrência otimista**: em vez de travar o arquivo
(controle pessimista, com *locks*), assume-se que conflitos são raros, e só
na hora de gravar verifica-se se houve um. Se houve, a operação é recusada.
A mesma ideia aparece em bancos de dados (colunas de versão), em HTTP
(cabeçalhos `ETag`/`If-Match`) e em instruções de processador
(*compare-and-swap*).

A verificação não é perfeita (alguém poderia trocar o conteúdo e manter a
linha `Host` igual), mas pega os casos comuns por um custo mínimo.

## 7. Ordem das escritas: nunca perder dados

Mover um host de um arquivo para outro envolve duas escritas. Se o programa
cair entre elas, o que acontece?

```rust
// src/ssh_config/edit.rs, apply, caso Move
checked_lines(host)?;          // 1. confere a origem
append_block(to, block)?;      // 2. grava no destino
remove_block(host)?;           // 3. só então apaga da origem
ensure_included(config, to)    // 4. ajusta o Include
```

| Se falhar depois de... | Estado resultante |
|---|---|
| 1 | nada mudou |
| 2 | o host existe nos **dois** arquivos (duplicado, mas não perdido) |
| 3 | movido; o Include pode faltar (o host fica invisível até ele ser adicionado) |

A ordem inversa (apagar e depois gravar) poderia **perder** o host. Esse
raciocínio ("em cada ponto de falha, o estado é aceitável?") se chama
**consistência em caso de falha** (*crash consistency*), e é a base do
funcionamento de bancos de dados e sistemas de arquivos.

E por que o passo 4 vem por último? Porque inserir o `Include` no topo do
config principal **desloca todas as linhas** dele. Se a origem do host fosse
o config principal, o intervalo usado no passo 3 ficaria errado. Esse bug
existiu na primeira versão do código e foi corrigido durante o
desenvolvimento. O teste `move_writes_destination_then_removes_source`
cobre exatamente esse caso.

## 8. Busca fuzzy e ranking

A busca (`/`) aceita digitar `prdweb` e encontrar `prod-web-01`. Isso é
**casamento por subsequência**: as letras da consulta precisam aparecer no
texto, na mesma ordem, mas não necessariamente juntas.

```
consulta:  p r d   w e b
texto:     p r o d - w e b - 0 1
           ✓ ✓   ✓   ✓ ✓ ✓
```

Testar se existe uma subsequência é simples (O(n), dois ponteiros):

```rust
fn eh_subsequencia(consulta: &str, texto: &str) -> bool {
    let mut q = consulta.chars().peekable();
    for c in texto.chars() {
        if q.peek() == Some(&c) { q.next(); }
    }
    q.peek().is_none()   // consumiu a consulta inteira?
}
```

Mas o difícil é a **pontuação**: entre vários hosts que casam, quais
mostrar primeiro? O `SkimMatcherV2` (do crate `fuzzy-matcher`, o mesmo
algoritmo da ferramenta `skim`, parecida com o `fzf`) dá pontos extras para:

- letras **consecutivas** (`web` inteiro vale mais que `w..e..b`);
- letras no **começo de palavras** (depois de `-`, `.`, `_` ou numa mudança
  de maiúscula);
- casamento no **começo** do texto;

e tira pontos para lacunas entre as letras. Encontrar o *melhor*
alinhamento (há várias formas de casar as mesmas letras) é feito com
**programação dinâmica**, a mesma técnica dos algoritmos de alinhamento de
sequências da bioinformática (Smith-Waterman). O custo é O(n · m), em que n é
o tamanho do texto e m o da consulta.

No projeto (`src/app.rs`, `score`), cada host recebe a **melhor** pontuação
entre seus nomes, o HostName e o User. Depois a lista é ordenada pela
pontuação:

```rust
scored.sort_by(|a, b| b.1.cmp(&a.1));   // decrescente
```

### Ordenação estável

O `sort_by` do Rust é **estável**: itens com a mesma pontuação mantêm a ordem
relativa original (a ordem do arquivo). Sem estabilidade, empates
apareceriam em ordem arbitrária e a lista "pularia" a cada tecla. O
`sort_unstable_by` é um pouco mais rápido, mas não dá essa garantia.

**Complexidade total por tecla**: O(H · n · m) para pontuar H hosts, mais
O(H log H) para ordenar. Para centenas de hosts, é instantâneo.

## 9. Aritmética modular: navegação circular

Na lista, ↓ no último item volta ao primeiro. Isso é aritmética **módulo n**:

```rust
// src/form.rs
self.current = (self.current + 1) % FIELDS.len();                    // próximo
self.current = (self.current + FIELDS.len() - 1) % FIELDS.len();     // anterior
```

O "anterior" soma `len` antes de subtrair 1 porque `usize` não pode ficar
negativo: `0 - 1` daria pânico. Com a soma, `(0 + 8 - 1) % 8 = 7`.

Na busca (`src/app.rs`, `move_search`), a conta é feita com sinal e
`rem_euclid`:

```rust
(current as isize + delta).rem_euclid(len as isize) as usize
```

Por que não `%`? Em Rust (e C, Java, JavaScript), `-1 % 5 == -1`: o resto
segue o sinal do dividendo. O `rem_euclid` (resto euclidiano) sempre dá um
valor entre `0` e `n - 1`: `(-1).rem_euclid(5) == 4`. É o que se quer para
"dar a volta". (Em Python, `-1 % 5` já dá `4`; é uma diferença comum entre
linguagens.)

### Navegação com saltos e aritmética saturante

PageUp/PageDown e Home/End usam `saturating_add_signed`, que **satura** nos
limites em vez de estourar ou dar a volta:

```rust
Some(p) => p.saturating_add_signed(steps).min(last),
```

Home é implementado como "andar `isize::MIN / 2` passos": um número tão
grande que satura em 0. É um truque que reaproveita a mesma função para
quatro teclas.

## 10. Vizinho mais próximo depois de excluir

Ao excluir o host selecionado, qual selecionar em seguida? O `reload` tenta,
em ordem:

1. o host com o nome indicado (depois de adicionar/editar);
2. o host que estava selecionado (pelo nome, porque os índices mudaram);
3. o primeiro host **a partir da posição antiga** (o "vizinho de baixo");
4. o último host (se o excluído era o último).

```rust
let next = self.host_indices().find(|&i| i >= previous_index)
    .or_else(|| self.host_indices().next_back());
```

Detalhes assim parecem pequenos, mas fazem diferença na usabilidade:
selecionar o primeiro item depois de cada exclusão obrigaria o usuário a
navegar de volta toda vez.

## 11. Backups com rotação

`src/backup.rs` guarda as últimas N versões de cada arquivo. Duas ideias
simples sustentam o algoritmo, e um bug real mostra por que os detalhes
importam.

### Nomes que se ordenam sozinhos

Cada versão tem como nome a data e a hora, do campo mais significativo para o
menos significativo: `2026-12-14_10-30-05.123`. Com todos os campos de
tamanho fixo (zeros à esquerda), **a ordem alfabética é a ordem
cronológica**. A rotação, então, é só:

```rust
versions.sort();                                          // O(n log n)
let excess = versions.len().saturating_sub(self.keep);
for old in &versions[..excess] { fs::remove_file(old)?; } // apaga as mais antigas
```

Não é preciso ler datas de modificação nem guardar um índice à parte: o
próprio nome é a chave de ordenação. É o mesmo motivo pelo qual o formato de
data ISO 8601 (`AAAA-MM-DD`) é o preferido para nomes de arquivo.

### O bug: reaproveitar um nome livre

Dois backups no mesmo milissegundo teriam o mesmo nome. A primeira versão do
código resolvia isso com o **primeiro nome livre**: `T`, depois `T-1`, `T-2`...
Os testes rodam rápido o bastante para cair nesse caso, e um deles falhou
assim, com `keep = 3` e cinco backups seguidos:

```
backup 0 → "T"      pasta: T
backup 1 → "T-1"    pasta: T, T-1
backup 2 → "T-2"    pasta: T, T-1, T-2
backup 3 → "T-3"    pasta: T, T-1, T-2, T-3  → rotação apaga "T"
backup 4 → "T"  ⚠   "T" está livre de novo!   → ordenado como o MAIS ANTIGO
                    pasta: T, T-1, T-2, T-3  → rotação apaga "T": o backup novo some
```

A versão mais recente, justamente a que mais importa, era apagada. A causa é
uma **quebra de invariante**: a rotação depende de "nome maior = versão mais
nova", e o "primeiro nome livre" viola isso quando um nome antigo é liberado.

A correção restaura a invariante: o sufixo novo é sempre **maior que o maior
existente** (`T-004`, nunca `T`), com três dígitos para a ordem alfabética
continuar igual à numérica (`T-010` vem depois de `T-002`; sem o zero,
`T-10` viria antes de `T-2`).

Lições:

- Quando um algoritmo depende de uma **invariante** ("o nome reflete a
  ordem"), todo código que cria dados precisa preservá-la, inclusive o
  tratamento de casos raros.
- Testes que rodam muito rápido encontram condições de corrida e colisões que
  quase nunca aparecem no uso real. Um teste que falha "às vezes" é um
  presente, não um incômodo: aqui, ele falhava em 4 de 5 execuções.
- O teste de regressão `same_millisecond_never_reuses_a_rotated_name` monta a
  situação exata do bug, sem depender do relógio.

### Um backup por arquivo, por operação

Mover um host do config principal para outra pasta grava o config principal
**duas vezes** (remove o bloco, depois acrescenta o `Include`). O backup
precisa ser do estado *original*, então `touched_files` (`src/ssh_config/edit.rs`)
lista os arquivos que serão gravados e remove as repetições antes de copiar:

```rust
let mut seen = HashSet::new();
files.retain(|f| seen.insert(canonical(f)));   // deduplica mantendo a ordem
```

`retain` mantém só os itens para os quais a closure devolve `true`, e
`HashSet::insert` devolve `false` para o que já foi visto. É um idioma comum
para remover duplicatas preservando a ordem, em O(n).

## Resumo

| Algoritmo / técnica | Onde | Complexidade |
|---|---|---|
| Autômato finito (tokenização) | `split_args` | O(n) |
| Parser com estado | `parse` | O(linhas) |
| DFS recursiva com visitados | `load_file` / `parse` | O(V + E) |
| Casamento de glob | `resolve_include` (crate `glob`) | depende do padrão |
| Merge em uma passada | `render_edit` | O(n · k) |
| Edição por intervalos | `splice` / `drain` | O(linhas) |
| Concorrência otimista | `checked_lines` | O(linhas) |
| Ordem de escrita segura | `apply` (Move) | n/a |
| Fuzzy matching (programação dinâmica) | `score` (crate `fuzzy-matcher`) | O(n · m) por campo |
| Ordenação estável | `update_search` | O(H log H) |
| Aritmética modular / saturante | navegação | O(1) |
| Rotação por nome ordenável | `Backups::rotate` | O(n log n) |
| Deduplicação com `retain` + `HashSet` | `touched_files` | O(n) |
