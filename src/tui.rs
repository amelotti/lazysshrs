//! Terminal: inicialização, loop de eventos e suspensão para programas
//! externos (ssh e editor).
//!
//! ## Modos do terminal
//!
//! Um terminal normalmente está em **modo canônico** ("cooked"): o que você
//! digita só chega ao programa depois do Enter, e o próprio terminal ecoa as
//! teclas na tela. Para uma TUI isso não serve, então o ratatui (via
//! crossterm) liga:
//!
//! - **raw mode**: cada tecla chega na hora, sem eco e sem tratamento
//!   especial (Ctrl+C vira só mais uma tecla, por isso tratamos no `App`);
//! - **tela alternativa** (*alternate screen*): um segundo buffer de tela,
//!   como o do `vim` e do `less`. Ao sair, o terminal volta a mostrar o que
//!   havia antes, intacto.
//!
//! É essencial desfazer as duas coisas na saída, inclusive em caso de pânico.
//! Do contrário o terminal do usuário fica "quebrado" (sem eco, sem quebras
//! de linha).

use std::io::{self, BufRead, Write};
use std::time::Duration;

use anyhow::Result;
use ratatui::crossterm::cursor::Show;
use ratatui::crossterm::event::{self, Event, KeyEventKind};
// `execute!` é uma macro do crossterm que envia comandos ao terminal (mudar
// de tela, mostrar o cursor...) e faz o flush na hora.
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{enable_raw_mode, EnterAlternateScreen};
// `DefaultTerminal` é um apelido do ratatui para
// `Terminal<CrosstermBackend<Stdout>>`: o terminal desenhando no stdout via
// crossterm.
use ratatui::DefaultTerminal;

use crate::app::{Action, App};
use crate::{connectivity, editor, ui};

/// Liga a TUI, roda o loop e restaura o terminal ao sair.
pub fn run(app: &mut App) -> Result<()> {
    // ratatui::init também instala um panic hook que restaura o terminal.
    //
    // Um *panic hook* é uma função chamada quando o programa entra em pânico,
    // antes de encerrar. Sem ele, um pânico deixaria o terminal em raw mode.
    let mut terminal = ratatui::init();
    // Guardamos o resultado em vez de usar `?` aqui: mesmo que o loop falhe,
    // precisamos restaurar o terminal antes de devolver o erro.
    let result = event_loop(&mut terminal, app);
    ratatui::restore();
    result
}

/// O coração da TUI: desenha, espera um evento, atualiza o estado, repete.
fn event_loop(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    // `loop` é um laço infinito; saímos com `return`.
    loop {
        // 1. Recebe resultados de tarefas em segundo plano (ping).
        app.tick();
        // 2. Desenha o quadro. `draw` recebe uma closure que ganha o `Frame`
        //    e chama o nosso `ui::render`. A closure captura `app` por
        //    referência mutável.
        terminal.draw(|f| ui::render(f, app))?;

        // 3. Espera por um evento, com tempo limite. `poll` devolve `true` se
        //    há algo para ler. Sem tempo limite (`event::read()` direto), o
        //    programa ficaria bloqueado até a próxima tecla e o resultado do
        //    ping só apareceria depois dela.
        //
        // Com ping em andamento, acorda periodicamente para mostrar o resultado.
        let timeout = if app.ping_running() {
            Duration::from_millis(100)
        } else {
            Duration::from_secs(1)
        };
        if !event::poll(timeout)? {
            continue;
        }
        // Eventos podem ser teclas, mouse, redimensionamento, colar texto...
        // Só nos interessam as teclas. Num redimensionamento caímos no
        // `continue`, e o próximo `draw` já usa o tamanho novo.
        let Event::Key(key) = event::read()? else {
            continue;
        };
        // No Windows, o crossterm envia eventos de "apertar" e de "soltar". Só
        // queremos o de apertar; senão cada tecla contaria duas vezes.
        if key.kind != KeyEventKind::Press {
            continue;
        }
        // 4. Atualiza o estado e executa a ação pedida, se houver.
        match app.handle_key(key) {
            Action::None => {}
            Action::Quit => return Ok(()),
            Action::Connect(host) => run_ssh(terminal, &host)?,
            Action::OpenEditor { file, line } => {
                let result = suspended(terminal, || editor::open(&file, line))?;
                app.editor_finished(result);
            }
        }
    }
}

/// Suspende a TUI, executa `run` com o terminal em modo normal e volta.
///
/// Serve para qualquer programa que precise do terminal inteiro (ssh,
/// editor...). É uma função **genérica**:
///
/// - `<T>`: o tipo que `run` devolve. Pode ser qualquer um; a função só o
///   repassa. Para o editor, `T` é `Result<(), String>`.
/// - `impl FnOnce() -> T`: "qualquer closure que possa ser chamada uma vez e
///   devolva `T`". `FnOnce` é o mais permissivo dos traits de closure: aceita
///   inclusive closures que consomem o que capturaram.
///
/// O retorno é `Result<T>`: o `Ok` carrega o valor de `run`, e o `Err` indica
/// falha ao mexer no próprio terminal.
fn suspended<T>(terminal: &mut DefaultTerminal, run: impl FnOnce() -> T) -> Result<T> {
    // Desliga o raw mode e volta para a tela normal. O programa externo
    // precisa do terminal em modo normal (o ssh e o vim ligam o próprio raw
    // mode quando precisam).
    ratatui::restore();
    // O ratatui esconde o cursor enquanto desenha; mostramos de volta.
    execute!(io::stdout(), Show)?;

    let output = run();

    // Volta para a TUI. Não chamamos `ratatui::init()` de novo porque ele
    // instalaria outro panic hook a cada suspensão.
    enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen)?;
    // `clear` força um redesenho completo no próximo `draw`. Sem ele, o
    // ratatui acharia que a tela ainda mostra o quadro anterior e só enviaria
    // as diferenças, deixando restos do programa externo.
    terminal.clear()?;
    Ok(output)
}

/// Entrega o terminal ao ssh e volta depois que ele termina.
fn run_ssh(terminal: &mut DefaultTerminal, host: &str) -> Result<()> {
    suspended(terminal, || {
        if let Err(msg) = connectivity::connect_ssh(host) {
            // A mensagem do ssh ficou na tela normal: espera o usuário ler.
            // `print!` não quebra a linha nem faz flush sozinho; o flush
            // garante que o texto apareça antes de esperarmos a entrada.
            // Erros aqui são ignorados (`let _`): na pior das hipóteses, a
            // mensagem não aparece, e não vale abortar por isso.
            print!("\n{msg}\nPressione Enter para voltar ao lazysshrs...");
            let _ = io::stdout().flush();
            // `read_line` em modo canônico espera o Enter. O texto lido não
            // interessa, por isso a `String` descartável.
            let _ = io::stdin().lock().read_line(&mut String::new());
        }
    })
}
