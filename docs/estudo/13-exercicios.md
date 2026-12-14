# 13. Exercícios

Os exercícios estão em ordem de dificuldade. Cada um diz o que praticar e
onde mexer. Faça cada exercício numa branch (`git switch -c exercicio-N`),
para poder descartar ou guardar depois.

Antes de começar, confirme que tudo passa:

```bash
cargo test && cargo clippy
```

---

## Nível 1: ler e quebrar (conceitos dos capítulos 2 e 3)

O objetivo aqui é **ver os erros do compilador** e entendê-los. Desfaça cada
mudança depois.

### 1.1 O `.clone()` desnecessário

Em `src/app.rs`, `reload`, troque `&self.config.workdir.clone()` por
`&self.config.workdir`. Compila? Explique por quê, usando o conceito de NLL
(capítulo 3). Esta mudança pode ficar.

### 1.2 Reproduzir o E0502

Em `App::new`, junte as linhas `let first = ...;` e `app.select_index(first);`
numa só. Leia o erro inteiro. Rode `rustc --explain E0502`.

### 1.3 `mut` faltando

Em `src/form.rs`, `new_in_folder`, tire o `mut` de `let mut form`. Leia o
erro e a sugestão do compilador.

### 1.4 Move

Em `src/ssh_config/parser.rs`, dentro de `finish`, logo depois de
`entries.push(Entry::Host(host));`, adicione `println!("{:?}", host.names);`.
Qual é o erro? Por que o `host` não existe mais?

### 1.5 Match não exaustivo

Em `src/ssh_config/edit.rs`, `apply`, comente o braço `Change::Remove`. Leia
o erro. Agora imagine esse `match` em dez lugares diferentes: é assim que o
compilador avisa de cada lugar a ajustar quando um enum ganha uma variante.

---

## Nível 2: pequenas mudanças (capítulos 4 a 7)

### 2.1 Novo atalho: recarregar com F5

Faça F5 (`KeyCode::F(5)`) recarregar os arquivos, como o `r`. Onde fica o
tratamento de teclas da lista? Adicione o atalho também na ajuda (`?`).

### 2.2 Contador na barra de busca

Na tela de busca, mostre no título algo como `Resultados (3 de 42)`. Pratica:
iteradores (`count`), `format!`, `ui.rs`.

### 2.3 Campo novo no formulário: `ForwardAgent`

Adicione o campo `ForwardAgent` ao formulário. Dica: a tabela `FIELDS` em
`src/form.rs` é o único lugar onde os campos são definidos, mas o tamanho do
array (`[Field; 8]`) precisa mudar, e um teste usa índices fixos (`7`, `3`).
Valide que o valor seja `yes` ou `no`.

Escreva um teste em `form.rs` para a validação.

### 2.4 Mostrar a porta efetiva nos detalhes

No painel de detalhes, quando o host não tiver `Port`, mostre `Port: 22
(padrão)` em cinza. Pratica: `Option`, `match`, `Span::styled`. Use o método
`effective_port`, que já existe.

### 2.5 Buscar também por `ProxyJump`

Faça a busca fuzzy considerar o `ProxyJump`. Mexa em `score` (`src/app.rs`)
com mais um `.chain(...)`. Escreva um teste parecido com
`search_matches_hostname_and_selects_highlighted`.

---

## Nível 3: funcionalidades (capítulos 8 a 11)

### 3.1 Duplicar host (`c`)

Uma tecla `c` que abre o formulário de **novo** host já preenchido com os
dados do host selecionado, mas com o nome `<nome>-copia`.

- Reaproveite `HostForm::from_host`.
- `form_target` deve ser `FormTarget::New`.
- Escreva um teste que duplica e confere o arquivo.

### 3.2 Copiar o comando ssh

Uma tecla `y` que copia `ssh <host>` para a área de transferência. Duas
abordagens:

1. O crate `arboard` (área de transferência do sistema).
2. A sequência de escape **OSC 52**, que a maioria dos terminais aceita e que
   funciona até via ssh: `\x1b]52;c;<texto em base64>\x07`, escrito no
   stdout. Você vai precisar de base64 (crate `base64`, ou implementar à mão,
   o que é um ótimo exercício de manipulação de bits).

Mostre um popup confirmando a cópia.

### 3.3 Ordenar a lista

Uma tecla `o` que alterna entre a "ordem do arquivo" e a "ordem alfabética"
**dentro de cada grupo**. Pratica: `sort_by`, estabilidade, comparação de
strings (`cmp`, `to_lowercase`). Cuidado com os cabeçalhos de grupo: eles não
podem sair do lugar. Dica: ordene só as fatias entre dois cabeçalhos.

### 3.4 Histórico de conexões

Guarde a data da última conexão a cada host num arquivo
(`~/.config/lazysshrs-historico.toml`, por exemplo) e mostre nos detalhes.
Pratica: `HashMap<String, ...>`, serde, `std::time::SystemTime`. Pense: o que
acontece com o histórico quando um host é renomeado?

### 3.5 Ping de todos os hosts

Uma tecla `P` que testa **todos** os hosts em paralelo e mostra um ✓ ou ✗ ao
lado de cada um na lista. Pratica (capítulo 10):

- uma thread por host, ou um número fixo de threads (*pool*) consumindo uma
  fila;
- um único canal recebendo `(nome_do_host, bool)` de todas as threads (o
  `Sender` pode ser clonado: é o "multiple producer" do mpsc);
- um `HashMap<String, bool>` no `App` com os resultados.

Pergunta para pensar: com 300 hosts, é uma boa ideia criar 300 threads?

---

## Nível 4: algoritmos (capítulo 9)

### 4.1 DFS sem recursão

Reescreva a leitura dos includes com uma **pilha explícita** (`Vec` com
`push`/`pop`) em vez de recursão. A parte difícil: manter a ordem das
entradas igual à da versão recursiva. Os testes do parser precisam continuar
passando sem alteração; eles são a sua rede de segurança.

### 4.2 Fuzzy matcher próprio

Implemente sua própria função de busca fuzzy e troque o `SkimMatcherV2` por
ela:

1. Comece pelo teste de subsequência (O(n), dois ponteiros; há um exemplo no
   capítulo 9).
2. Adicione pontuação: +10 por letra casada, +5 se a letra anterior também
   casou (consecutiva), +8 se a letra está no começo de uma palavra (depois
   de `-`, `.`, `_` ou no início), −1 por letra pulada.
3. Compare os resultados com os do skim em alguns exemplos.
4. Desafio: a abordagem gulosa (casar sempre a primeira letra disponível) nem
   sempre dá a melhor pontuação. Encontre um exemplo em que ela erra e
   resolva com programação dinâmica.

### 4.3 Teste baseado em propriedades

Adicione o crate `proptest` (como `dev-dependency`) e escreva uma propriedade
para `split_args`: para qualquer lista de nomes sem aspas nem quebras de
linha, montar a linha `Host` com `host_line` e separar de volta com
`split_args` devolve a lista original. Rode e veja se o proptest encontra
algum caso que quebra. (Dica: o que acontece com um nome vazio? E com um
nome que contém `"`?)

### 4.4 Detectar diretivas duplicadas

Mostre um aviso nos detalhes quando um host tiver uma diretiva de valor
único repetida (dois `HostName`, por exemplo; o ssh usa só o primeiro).
`LocalForward` e `IdentityFile` podem se repetir. Pratica: `HashMap` para
contar ocorrências, ou `HashSet` para detectar a primeira repetição. Qual é a
complexidade de cada abordagem?

---

## Nível 5: projeto

### 5.1 Comandos de linha (CLI)

Faça o binário aceitar subcomandos, sem abrir a TUI:

```bash
lazysshrs list                 # lista os hosts
lazysshrs show web             # mostra os detalhes
lazysshrs ping web             # testa a porta
```

Use o crate `clap` (com `derive`). Toda a lógica já existe em `SshConfig` e
`connectivity`; o desafio é organizar o código para reaproveitá-la. Isso
mostra na prática o valor de ter separado o `App` do terminal.

### 5.2 Desfazer (`u`)

Guarde o conteúdo dos arquivos antes de cada alteração e permita desfazer a
última com `u`. Pense nas perguntas de projeto: guardar o arquivo inteiro ou
só a `Change` inversa? E se o arquivo mudou por fora desde então (capítulo 9,
concorrência otimista)? Quantos níveis de desfazer?

---

## Como saber se acertou

- `cargo test` passa (e você escreveu testes novos para o que criou).
- `cargo clippy` não reclama.
- O código novo segue a formatação padrão. Hoje o projeto ainda não passou
  pelo `cargo fmt`, e rodá-lo reformataria vários arquivos. Uma boa primeira
  tarefa é rodar `cargo fmt` uma vez, num commit só de formatação; daí em
  diante, `cargo fmt --check` deve ficar limpo.
- Você consegue explicar, em voz alta, cada `&`, `mut`, `clone` e `?` que
  escreveu.
