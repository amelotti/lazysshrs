//! Terminal: inicialização, loop de eventos e suspensão para o ssh.

use std::io::{self, BufRead, Write};
use std::time::Duration;

use anyhow::Result;
use ratatui::crossterm::cursor::Show;
use ratatui::crossterm::event::{self, Event, KeyEventKind};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{enable_raw_mode, EnterAlternateScreen};
use ratatui::DefaultTerminal;

use crate::app::{Action, App};
use crate::{connectivity, ui};

pub fn run(app: &mut App) -> Result<()> {
    // ratatui::init também instala um panic hook que restaura o terminal.
    let mut terminal = ratatui::init();
    let result = event_loop(&mut terminal, app);
    ratatui::restore();
    result
}

fn event_loop(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    loop {
        app.tick();
        terminal.draw(|f| ui::render(f, app))?;

        // Com ping em andamento, acorda periodicamente para mostrar o resultado.
        let timeout = if app.ping_running() { Duration::from_millis(100) } else { Duration::from_secs(1) };
        if !event::poll(timeout)? {
            continue;
        }
        let Event::Key(key) = event::read()? else { continue };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        match app.handle_key(key) {
            Action::None => {}
            Action::Quit => return Ok(()),
            Action::Connect(host) => run_ssh(terminal, &host)?,
        }
    }
}

/// Sai da TUI, entrega o terminal ao ssh e volta depois que ele termina.
fn run_ssh(terminal: &mut DefaultTerminal, host: &str) -> Result<()> {
    ratatui::restore();
    execute!(io::stdout(), Show)?;

    if let Err(msg) = connectivity::connect_ssh(host) {
        // A mensagem do ssh ficou na tela normal: espera o usuário ler.
        print!("\n{msg}\nPressione Enter para voltar ao lazysshrs...");
        io::stdout().flush()?;
        let _ = io::stdin().lock().read_line(&mut String::new());
    }

    enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen)?;
    terminal.clear()?;
    Ok(())
}
