use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::{App, Screen};
use crate::form::FIELDS;
use crate::ssh_config::{Change, Entry, SshHost};

const KEY: Style = Style::new().fg(Color::Yellow);
const DIM: Style = Style::new().fg(Color::DarkGray);
const HIGHLIGHT: Style = Style::new().add_modifier(Modifier::REVERSED);

pub fn render(f: &mut Frame, app: &mut App) {
    match app.screen {
        Screen::List => render_list(f, app),
        Screen::Search => render_search(f, app),
        Screen::Form => {
            render_list(f, app);
            render_form(f, app);
        }
        Screen::Confirm => {
            render_list(f, app);
            render_confirm(f, app);
        }
    }
    if let Some(popup) = &app.popup {
        render_popup(f, &popup.title, &popup.message);
    }
}

fn status_bar(f: &mut Frame, area: Rect, hints: &[(&str, &str)]) {
    let spans: Vec<Span> = hints
        .iter()
        .flat_map(|(k, d)| [Span::styled(*k, KEY), Span::raw(format!(" {d}  "))])
        .collect();
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn host_label(host: &SshHost) -> Line<'_> {
    let mut spans = vec![Span::raw(host.name())];
    if !host.aliases().is_empty() {
        spans.push(Span::styled(format!(" ({})", host.aliases().join(", ")), DIM));
    }
    Line::from(spans)
}

fn render_list(f: &mut Frame, app: &mut App) {
    let [main, status] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(f.area());
    let [left, right] = Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(main);

    let items: Vec<ListItem> = app
        .config
        .entries
        .iter()
        .map(|e| match e {
            Entry::Group { label } => ListItem::new(Line::styled(format!("── {label} ──"), DIM)),
            Entry::Host(h) => ListItem::new(host_label(h)),
        })
        .collect();
    let count = app.config.hosts().count();
    let title = format!(" Hosts ({count}) · {} ", app.workdir().display());
    let list = if items.is_empty() {
        List::new([ListItem::new(Line::styled("Nenhum host. Pressione 'a' para adicionar.", DIM))])
    } else {
        List::new(items)
    };
    let list = list.block(Block::bordered().title(title)).highlight_style(HIGHLIGHT).highlight_symbol("› ");
    f.render_stateful_widget(list, left, &mut app.list_state);

    render_details(f, right, app.selected_host());
    status_bar(
        f,
        status,
        &[("Enter", "conectar"), ("/", "buscar"), ("a", "adicionar"), ("e", "editar"), ("d", "excluir"), ("p", "ping"), ("r", "recarregar"), ("?", "ajuda"), ("q", "sair")],
    );
}

fn render_details(f: &mut Frame, area: Rect, host: Option<&SshHost>) {
    let block = Block::bordered().title(" Detalhes ");
    let Some(host) = host else {
        f.render_widget(Paragraph::new(Line::styled("Nenhum host selecionado", DIM)).block(block), area);
        return;
    };
    let field = |k: String, v: String| Line::from(vec![Span::styled(format!("{k}: "), KEY), Span::raw(v)]);
    let mut lines = vec![field("Host".into(), host.name().into())];
    if !host.aliases().is_empty() {
        lines.push(field("Aliases".into(), host.aliases().join(", ")));
    }
    lines.extend(host.directives.iter().map(|d| field(d.key.clone(), d.value.clone())));
    lines.push(Line::raw(""));
    lines.push(Line::styled(format!("{}:{}", host.source_file.display(), host.lines.start + 1), DIM));
    f.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: false }), area);
}

fn render_search(f: &mut Frame, app: &mut App) {
    let [bar, main, status] =
        Layout::vertical([Constraint::Length(3), Constraint::Min(0), Constraint::Length(1)]).areas(f.area());
    let [left, right] = Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(main);

    let input = Paragraph::new(Line::from(vec![Span::styled("/ ", KEY), Span::raw(&app.search.query)]))
        .block(Block::bordered().title(" Busca fuzzy "));
    f.render_widget(input, bar);
    f.set_cursor_position((bar.x + 3 + app.search.query.chars().count() as u16, bar.y + 1));

    let items: Vec<ListItem> = app
        .search
        .results
        .iter()
        .filter_map(|&i| app.config.entries[i].as_host())
        .map(|h| ListItem::new(host_label(h)))
        .collect();
    let title = format!(" Resultados ({}) ", items.len());
    let list = if items.is_empty() {
        List::new([ListItem::new(Line::styled("Nenhum resultado", DIM))])
    } else {
        List::new(items)
    };
    let list = list.block(Block::bordered().title(title)).highlight_style(HIGHLIGHT).highlight_symbol("› ");
    f.render_stateful_widget(list, left, &mut app.search.state);

    render_details(f, right, app.search_selected_host());
    status_bar(f, status, &[("↑↓", "navegar"), ("Enter", "selecionar"), ("Esc", "cancelar")]);
}

/// Retângulo centralizado, limitado ao tamanho da área.
fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

fn render_form(f: &mut Frame, app: &App) {
    let title = match app.form_target {
        crate::app::FormTarget::New => " Adicionar host ",
        crate::app::FormTarget::Edit(_) => " Editar host ",
    };
    let label_width = FIELDS.iter().map(|fd| fd.label.len()).max().unwrap_or(0) + 2;
    let area = centered(f.area(), 90, FIELDS.len() as u16 + 7);
    f.render_widget(Clear, area);

    let mut lines: Vec<Line> = FIELDS
        .iter()
        .zip(&app.form.values)
        .enumerate()
        .map(|(i, (field, value))| {
            let current = i == app.form.current;
            let label_style = if current { KEY.add_modifier(Modifier::BOLD) } else { Style::new() };
            let mut spans = vec![
                Span::styled(format!("{:<label_width$}", field.label), label_style),
                Span::raw(value.as_str()),
            ];
            if current && !field.hint.is_empty() {
                spans.push(Span::styled(format!("   {}", field.hint), DIM));
            }
            Line::from(spans)
        })
        .collect();
    lines.push(Line::raw(""));
    match &app.form_error {
        Some(err) => lines.push(Line::styled(err.as_str(), Style::new().fg(Color::Red))),
        None => lines.push(Line::raw("")),
    }
    lines.push(Line::styled("Tab/↑↓ campos · Ctrl+U limpa campo · Enter revisar · Esc cancelar", DIM));

    f.render_widget(Paragraph::new(lines).block(Block::bordered().title(title)), area);
    let x = area.x + 1 + label_width as u16 + app.form.current_value().chars().count() as u16;
    let y = area.y + 1 + app.form.current as u16;
    if x < area.right() - 1 {
        f.set_cursor_position((x, y));
    }
}

fn render_confirm(f: &mut Frame, app: &App) {
    let Some(pending) = &app.pending else { return };
    let removing = matches!(pending.change, Change::Remove { .. });
    let mut lines = vec![
        Line::from(vec![Span::styled("Arquivo: ", KEY), Span::raw(pending.change.target().display().to_string())]),
    ];
    if let Change::Move { host, .. } = &pending.change {
        lines.push(Line::from(vec![Span::styled("Sai de:  ", KEY), Span::raw(host.file.display().to_string())]));
    }
    lines.push(Line::raw(""));
    let style = if removing { Style::new().fg(Color::Red).crossed_out() } else { Style::new().fg(Color::Green) };
    lines.extend(pending.preview.iter().map(|l| Line::styled(l.as_str(), style)));
    lines.push(Line::raw(""));
    let action = if removing { "excluir" } else { "gravar" };
    lines.push(Line::styled(format!("Enter/y {action} · Esc/n voltar"), DIM));

    let height = (lines.len() as u16 + 2).max(7);
    let area = centered(f.area(), 90, height);
    f.render_widget(Clear, area);
    let block = Block::bordered().title(format!(" {} ", pending.title));
    f.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: false }), area);
}

fn render_popup(f: &mut Frame, title: &str, message: &str) {
    let width = 70.min(f.area().width.saturating_sub(4)).max(20);
    let inner = width.saturating_sub(2).max(1) as usize;
    let text_lines: usize = message.lines().map(|l| l.chars().count().max(1).div_ceil(inner)).sum();
    let area = centered(f.area(), width, text_lines as u16 + 4);
    f.render_widget(Clear, area);
    let mut lines: Vec<Line> = message.lines().map(Line::raw).collect();
    lines.push(Line::raw(""));
    lines.push(Line::styled("Enter/Esc fechar", DIM).centered());
    let block = Block::default().borders(Borders::ALL).title(format!(" {title} "));
    f.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: false }), area);
}
