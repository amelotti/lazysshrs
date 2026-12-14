# 11. Arquitetura de uma TUI

Este capítulo junta as peças: como o estado, os eventos e o desenho se
conectam, e como o ratatui funciona.

## As três camadas

```
┌──────────────────────────────────────────────────────────────┐
│ tui.rs   terminal real: raw mode, tela alternativa, eventos  │
│          ┌────────────────────────────────────────────────┐  │
│          │ ui.rs   desenho: estado → widgets              │  │
│          │          ┌──────────────────────────────────┐  │  │
│          │          │ app.rs  estado + regras          │  │  │
│          │          │ (sem terminal; testável)         │  │  │
│          │          └──────────────────────────────────┘  │  │
│          └────────────────────────────────────────────────┘  │
└──────────────────────────────────────────────────────────────┘
```

- `app.rs` não sabe que existe um terminal. Recebe teclas (`KeyEvent`) e
  muda o estado.
- `ui.rs` não muda o estado (exceto a rolagem das listas); só o lê e
  desenha.
- `tui.rs` é a "cola" com o mundo real: lê teclas do terminal, chama os
  outros dois e cuida de suspender a TUI para o ssh.

Esse isolamento é o que permite testar a aplicação inteira (adicionar,
editar, excluir, buscar) com teclas simuladas, sem abrir terminal nenhum
(capítulo 12).

## O padrão: estado → desenho, evento → novo estado

```
            ┌──────────────┐
   tecla ──▶│ handle_key   │──▶ novo estado
            └──────────────┘         │
                    ▲                ▼
                    │         ┌──────────────┐
                    │         │ ui::render   │──▶ tela
                    │         └──────────────┘
                    └──── próxima tecla ─────┘
```

Esse padrão é conhecido como **Elm Architecture** (da linguagem Elm) e é o
mesmo de React + Redux. A regra é que **a tela é uma função do estado**:
dado o mesmo `App`, `render` sempre desenha a mesma coisa. Não existe "a
lista está desatualizada": ela é reconstruída a cada quadro.

## O loop de eventos

`src/tui.rs`, `event_loop`:

```rust
loop {
    app.tick();                                  // 1. tarefas em segundo plano (ping)
    terminal.draw(|f| ui::render(f, app))?;      // 2. desenha
    if !event::poll(timeout)? { continue; }      // 3. espera uma tecla (com limite)
    let Event::Key(key) = event::read()? else { continue };
    if key.kind != KeyEventKind::Press { continue; }
    match app.handle_key(key) {                  // 4. atualiza o estado
        Action::None => {}
        Action::Quit => return Ok(()),
        Action::Connect(host) => run_ssh(terminal, &host)?,
    }
}
```

Todo programa interativo tem um loop assim: jogos, navegadores e editores de
texto. Às vezes ele fica escondido dentro de um framework.

### Por que `handle_key` devolve uma `Action`

Conectar via ssh exige mexer no terminal, que o `App` não conhece. Em vez de
o `App` chamar o terminal, ele **devolve um pedido** (`Action::Connect`), e o
loop executa. Esse padrão de "devolver a intenção em vez de executar o efeito"
mantém o `App` puro e testável. No teste `enter_connects_using_host_name`,
basta verificar que a `Action` devolvida é a certa.

## A máquina de estados das telas

```
                         Esc
        ┌──────────────────────────────────┐
        ▼                                  │
   ┌─────────┐   /    ┌────────┐  Enter    │
   │  List   │───────▶│ Search │───────────┤
   └─────────┘        └────────┘           │
     │  │  │ a, e                             │
     │  │  └──────────▶┌────────┐  Esc       │
     │  │              │  Form  │────────────┘
     │  │              └────────┘
     │  │                 │ ▲
     │  │           Enter │ │ Esc
     │  │                 ▼ │
     │  │  d          ┌─────────┐  Enter (grava)
     │  └────────────▶│ Confirm │─────────────▶ List
     │                └─────────┘
     │ p, ?, erros
     ▼
   [Popup]: sobreposto a qualquer tela; Enter/Esc fecha
```

Em código, isso é o enum `Screen` e o `match self.screen` em `handle_key`. Um
`Option<Popup>` separado funciona como uma "camada" por cima: enquanto houver
popup, ele captura todas as teclas.

Repare que a tela de confirmação guarda para onde voltar (`Pending::back`):
Esc volta ao formulário (no caso de salvar) ou à lista (no caso de excluir).
Estado que pertence a uma transição fica junto dela.

## Como o ratatui desenha: modo imediato

Existem dois estilos de bibliotecas de interface:

| Retido (*retained*) | Imediato (*immediate*) |
|---|---|
| GTK, Qt, DOM do navegador | ratatui, Dear ImGui |
| cria os widgets uma vez e os modifica | recria os widgets a cada quadro |
| o widget guarda o estado | o **seu programa** guarda o estado |
| você precisa sincronizar widget e dados | não há o que sincronizar |

No ratatui, a cada quadro você **descreve a tela inteira**. Parece caro, mas
não é, por causa do *double buffering* com diferença:

1. O `Terminal` mantém dois buffers (matrizes de células: caractere + estilo).
2. `draw` passa um `Frame` para a sua função, que escreve no buffer novo.
3. O ratatui compara o buffer novo com o anterior e envia ao terminal **só
   as células que mudaram**.
4. Os buffers trocam de papel.

Mover a seleção uma linha para baixo muda umas poucas células, e só elas são
enviadas.

## Layout: dividir a tela em retângulos

Tudo no ratatui é desenhado dentro de um `Rect` (x, y, largura, altura, em
células de caractere). O `Layout` divide um `Rect` em vários:

```rust
// src/ui.rs, render_list
let [main, status] = Layout::vertical([
    Constraint::Min(0),      // todo o espaço que sobrar
    Constraint::Length(1),   // exatamente 1 linha
]).areas(f.area());

let [left, right] = Layout::horizontal([
    Constraint::Percentage(45),
    Constraint::Percentage(55),
]).areas(main);
```

```
┌──────────── f.area() ─────────────┐
│┌─── left ───┐┌────── right ──────┐│
││            ││                   ││ main
││            ││                   ││
│└────────────┘└───────────────────┘│
│ status                            │ Length(1)
└───────────────────────────────────┘
```

O `Layout` resolve as restrições com um *solver* de restrições lineares
(o algoritmo Cassowary, o mesmo usado no Auto Layout do iOS).

Para janelas centralizadas (formulário, popups), o projeto calcula o `Rect`
à mão em `centered`, com o cuidado de não deixar a subtração ficar negativa.

## Widgets

| Widget | Uso no projeto |
|---|---|
| `Block` | moldura com título (`Block::bordered().title(...)`) |
| `Paragraph` | texto, com quebra de linha opcional (detalhes, formulário, popup) |
| `List` + `ListItem` | lista de hosts e de resultados |
| `Clear` | apaga uma área antes de desenhar uma janela por cima |

Os widgets usam o padrão **builder**: cada método consome o widget e devolve
uma versão configurada.

```rust
List::new(items)
    .block(Block::bordered().title(title))
    .highlight_style(HIGHLIGHT)
    .highlight_symbol("› ")
```

### Texto estilizado

```
Span  = um trecho com um estilo        Span::styled("Host: ", KEY)
Line  = vários spans em uma linha      Line::from(vec![span1, span2])
Text  = várias linhas                  Vec<Line> / Text::from(...)
```

### Widgets com estado: `StatefulWidget`

A `List` precisa saber qual item está selecionado e quanto rolou. Esse estado
fica num `ListState` que **você** guarda (no `App`), porque o widget é
recriado a cada quadro:

```rust
f.render_stateful_widget(list, left, &mut app.list_state);
```

O `&mut` existe porque o ratatui **ajusta a rolagem** durante o desenho para
manter o item selecionado visível. É a única escrita que a camada de desenho
faz no estado.

### Sobreposição

Desenhar uma janela por cima é só desenhar depois:

```rust
Screen::Form => {
    render_list(f, app);   // fundo
    render_form(f, app);   // por cima (com Clear antes, para não "vazar" o fundo)
}
```

## O terminal: raw mode e tela alternativa

Normalmente o terminal está em **modo canônico**: ele guarda o que você digita
até o Enter, ecoa as teclas e interpreta Ctrl+C como "encerre o processo".
Uma TUI precisa de cada tecla na hora, então liga o **raw mode**.

Ela também usa a **tela alternativa**: um segundo buffer de tela (o mesmo
que o vim e o less usam). Ao sair, o terminal volta exatamente como estava.

```rust
let mut terminal = ratatui::init();   // raw mode + tela alternativa + panic hook
// ...
ratatui::restore();                   // desfaz tudo
```

Se o programa sair sem restaurar (por um pânico, por exemplo), o terminal
fica sem eco e com as quebras de linha erradas (conserta-se com o comando
`reset`). Por isso o `ratatui::init` instala um **panic hook**, uma função
chamada quando o programa entra em pânico, que restaura o terminal antes de
mostrar a mensagem.

## Suspender a TUI para rodar o ssh ou o editor

O ssh e o editor (`E`) precisam do terminal inteiro. A função `suspended`
(`src/tui.rs`) faz a suspensão para qualquer programa externo:

```
1. ratatui::restore()           sai do raw mode e da tela alternativa
2. execute!(stdout, Show)       mostra o cursor (o ratatui o escondeu)
3. run()                        o programa externo assume o terminal até terminar
4. enable_raw_mode() + EnterAlternateScreen   volta para a TUI
5. terminal.clear()             força um redesenho completo
```

Ela é **genérica** sobre o que o programa devolve, e recebe o "miolo" como
closure:

```rust
fn suspended<T>(terminal: &mut DefaultTerminal, run: impl FnOnce() -> T) -> Result<T> {
    // passos 1 e 2
    let output = run();
    // passos 4 e 5
    Ok(output)
}

// o ssh pausa para mostrar o erro, se houver
suspended(terminal, || { if let Err(msg) = connectivity::connect_ssh(host) { /* ... */ } })

// o editor devolve seu resultado para o App mostrar
let result = suspended(terminal, || editor::open(&file, line))?;
app.editor_finished(result);
```

Esse padrão ("preparar, executar o miolo, desfazer") é muito comum. Passar o
miolo como closure garante que a preparação e a limpeza nunca fiquem
descasadas, porque elas existem num lugar só. É a mesma ideia de um
`try/finally` ou de um *context manager* (`with`) em Python. `FnOnce` é o
trait de closure mais permissivo: aceita qualquer closure que possa ser
chamada ao menos uma vez.

O passo 5 existe por causa do buffer com diferença: o ratatui acha que a tela
ainda mostra o último quadro e enviaria só as diferenças, deixando restos da
sessão ssh ou do editor na tela. O `clear` faz o próximo `draw` enviar tudo.

O código original também deixava a **captura de mouse** ligada durante o ssh,
o que injetava sequências de escape estranhas na sessão remota. Como o app
não usa o mouse, a captura foi removida.

## `tick`: trabalho entre um quadro e outro

O loop chama `app.tick()` antes de cada `draw`. É onde ficam as tarefas que
não são reação a uma tecla:

- **receber resultados de threads** (o teste de porta, via canal);
- **expirar a mensagem do rodapé**: `Status` guarda o `Instant` em que foi
  criada, e o `tick` a apaga depois de `STATUS_TTL`. Como o loop acorda pelo
  menos uma vez por segundo (o `poll` tem timeout), a mensagem some mesmo sem
  nenhuma tecla;
- **atualizar estado derivado**: com o painel efetivo aberto (`Tab`), o
  `refresh_effective` roda `ssh -G` para o host selecionado.

O último ponto mostra uma regra da arquitetura: **a UI nunca faz E/S**.
`ui::render` só lê `app.effective`, um cache com o nome do host a que se
refere. Se a seleção mudou, o `tick` vê que o nome não bate e recarrega; se
não mudou, não faz nada. Cada host custa um `ssh -G` só, e o `reload` apaga o
cache, porque os arquivos podem ter mudado.

```rust
if self.effective.as_ref().is_some_and(|e| e.host == host.name()) {
    return;                         // cache válido
}
self.effective = Some(Effective { host: ..., result: effective::load(host) });
```

Guardar a chave junto do valor é a forma mais simples de invalidação de
cache: em vez de lembrar de limpar o cache em cada lugar que muda a seleção
(teclas, busca, reload...), quem *lê* confere se o cache ainda vale.

## Eventos: detalhes que pegam desprevenido

- **Press e Release**: no Windows, o crossterm envia um evento ao apertar e
  outro ao soltar. Sem o filtro `key.kind != KeyEventKind::Press`, cada tecla
  contaria duas vezes.
- **Esc e Alt**: no terminal, Alt+e é enviado como "Esc seguido de e". Se um
  Esc e uma letra chegarem muito juntos, o crossterm interpreta como Alt.
  Isso apareceu ao testar o app via tmux.
- **Redimensionar**: gera um `Event::Resize`. O loop o ignora, e o próximo
  `draw` já usa o tamanho novo, porque a tela é sempre redesenhada a partir do
  estado.
- **Ctrl+C**: em raw mode, não mata o processo; chega como uma tecla comum.
  O `App` trata isso explicitamente como "sair".

## Resumo das decisões de arquitetura

| Decisão | Motivo |
|---|---|
| `App` sem terminal | testes sem TUI; regras de negócio isoladas |
| `Action` em vez de efeitos no `App` | o `App` continua puro e testável |
| enum `Screen` + `Option<Popup>` | estados explícitos; o popup é uma camada |
| `Pending` com a prévia do texto | o usuário vê exatamente o que será gravado |
| `ListState` no `App` | o estado sobrevive entre quadros |
| polling com timeout | o resultado do ping aparece sem esperar uma tecla |
| `terminal.clear()` depois do ssh | o buffer de diferença não sabe o que o ssh desenhou |
