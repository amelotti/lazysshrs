//! Desenho das telas com ratatui.
//!
//! ## Como o ratatui funciona (modo imediato)
//!
//! Em bibliotecas de interface "retidas" (GTK, Qt, o DOM do navegador), você
//! cria botões e listas uma vez e depois os modifica. O ratatui é de **modo
//! imediato**: a cada quadro, a tela inteira é *redesenhada do zero* a partir
//! do estado. Os widgets (`List`, `Paragraph`, `Block`...) são objetos
//! descartáveis, criados, desenhados e jogados fora em cada chamada de
//! `render`.
//!
//! Parece caro, mas não é: o ratatui desenha num *buffer* em memória, compara
//! com o quadro anterior e envia ao terminal só as células que mudaram.
//!
//! As consequências práticas:
//! - Esta camada só *lê* o estado do `App` (com uma exceção, explicada em
//!   `render_list`).
//! - Não existe "atualizar a lista quando um host for adicionado": a lista é
//!   sempre montada a partir de `app.config` no momento do desenho.
//!
//! ## Peças básicas
//!
//! - `Frame`: a "tela" do quadro atual; `f.area()` é o retângulo inteiro.
//! - `Rect`: um retângulo (x, y, largura, altura) em células de caractere.
//! - `Layout`: divide um `Rect` em pedaços menores, segundo `Constraint`s.
//! - Widgets: `f.render_widget(widget, area)` desenha o widget na área.
//! - Texto: `Span` (trecho com um estilo) → `Line` (linha com vários spans)
//!   → `Text`/`Vec<Line>` (várias linhas).

use ratatui::layout::{Constraint, Layout, Rect};
// `Stylize` é um trait que adiciona atalhos de estilo (`.crossed_out()`,
// `.bold()`...) a estilos e textos.
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::{App, Screen};
use crate::form::FIELDS;
use crate::ssh_config::{Change, Entry, SshHost};

// Estilos reutilizados. `Style::new()` é uma `const fn` (função que pode ser
// avaliada em tempo de compilação), por isso pode inicializar uma `const`.
const KEY: Style = Style::new().fg(Color::Yellow);
const DIM: Style = Style::new().fg(Color::DarkGray);
const HIGHLIGHT: Style = Style::new().add_modifier(Modifier::REVERSED);

/// Desenha o quadro atual. Chamado pelo loop do `tui.rs` a cada volta.
///
/// `&mut App`: precisamos de acesso mutável só por causa dos `ListState`
/// (veja `render_list`).
pub fn render(f: &mut Frame, app: &mut App) {
    // As telas de formulário e confirmação são "janelas" sobre a lista:
    // desenhamos a lista primeiro e a janela por cima. Como tudo é redesenhado
    // a cada quadro, sobrepor é só uma questão de ordem: o que vem depois
    // fica por cima.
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
    // O popup fica por cima de qualquer tela.
    if let Some(popup) = &app.popup {
        render_popup(f, &popup.title, &popup.message);
    }
}

/// Barra de atalhos no rodapé: pares (tecla, descrição).
///
/// `&[(&str, &str)]` é uma fatia de tuplas: quem chama passa um array
/// literal `&[("a", "b"), ...]`, sem alocar nada.
fn status_bar(f: &mut Frame, area: Rect, hints: &[(&str, &str)]) {
    let spans: Vec<Span> = hints
        .iter()
        // `flat_map`: cada par vira *dois* spans (tecla colorida + descrição),
        // e o resultado é "achatado" numa sequência só. O array `[a, b]` é
        // iterável, por isso serve como retorno da closure.
        .flat_map(|(k, d)| [Span::styled(*k, KEY), Span::raw(format!(" {d}  "))])
        .collect();
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Linha de um host na lista: nome e, em cinza, os aliases.
///
/// `Line<'_>`: a linha pode guardar referências para o texto do host (um
/// `Span::raw(host.name())` não copia o nome). O `'_` diz que ela empresta
/// algo de `host` e não pode viver mais que ele.
fn host_label(host: &SshHost) -> Line<'_> {
    let mut spans = vec![Span::raw(host.name())];
    if !host.aliases().is_empty() {
        spans.push(Span::styled(
            format!(" ({})", host.aliases().join(", ")),
            DIM,
        ));
    }
    Line::from(spans)
}

/// Tela principal: lista à esquerda, detalhes à direita, atalhos no rodapé.
fn render_list(f: &mut Frame, app: &mut App) {
    // `Layout::vertical` divide a área de cima para baixo:
    // - `Min(0)`: ocupa todo o espaço que sobrar;
    // - `Length(1)`: exatamente 1 linha (o rodapé).
    // `.areas(...)` devolve um array de tamanho fixo, que desestruturamos
    // direto em `[main, status]`. Se o número de nomes não bater com o de
    // restrições, o código não compila.
    let [main, status] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(f.area());
    // A mesma ideia na horizontal, com porcentagens.
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(main);

    // Uma `ListItem` por entrada. O índice de cada item na lista é o mesmo da
    // entrada em `app.config.entries`, e é isso que o `list_state` guarda.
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
        List::new([ListItem::new(Line::styled(
            "Nenhum host. Pressione 'a' para adicionar.",
            DIM,
        ))])
    } else {
        List::new(items)
    };
    // Padrão *builder*: cada método consome o widget e devolve uma versão
    // configurada. `Block::bordered()` é a moldura com título.
    let list = list
        .block(Block::bordered().title(title))
        .highlight_style(HIGHLIGHT)
        .highlight_symbol("› ");
    // `render_stateful_widget` em vez de `render_widget`: a lista precisa de
    // um estado externo (`ListState`) com a seleção e a rolagem. O ratatui
    // *atualiza* esse estado durante o desenho (ajusta a rolagem para manter
    // o item selecionado visível). Por isso `&mut app.list_state`, e por isso
    // esta função recebe `&mut App`.
    f.render_stateful_widget(list, left, &mut app.list_state);

    render_details(f, right, app.selected_host());
    status_bar(
        f,
        status,
        &[
            ("Enter", "conectar"),
            ("/", "buscar"),
            ("a", "adicionar"),
            ("e", "editar"),
            ("d", "excluir"),
            ("p", "ping"),
            ("r", "recarregar"),
            ("?", "ajuda"),
            ("q", "sair"),
        ],
    );
}

/// Painel de detalhes, usado pela lista e pela busca.
///
/// Recebe `Option<&SshHost>` em vez de `&App`: depende só do que precisa, o
/// que facilita o reuso.
fn render_details(f: &mut Frame, area: Rect, host: Option<&SshHost>) {
    let block = Block::bordered().title(" Detalhes ");
    let Some(host) = host else {
        f.render_widget(
            Paragraph::new(Line::styled("Nenhum host selecionado", DIM)).block(block),
            area,
        );
        return;
    };
    // Closure auxiliar que monta "chave: valor" com a chave colorida. Ela
    // recebe `String` (com posse) para que a `Line` resultante não dependa de
    // referências temporárias.
    let field =
        |k: String, v: String| Line::from(vec![Span::styled(format!("{k}: "), KEY), Span::raw(v)]);
    let mut lines = vec![field("Host".into(), host.name().into())];
    if !host.aliases().is_empty() {
        lines.push(field("Aliases".into(), host.aliases().join(", ")));
    }
    // Todas as diretivas, na ordem do arquivo.
    lines.extend(
        host.directives
            .iter()
            .map(|d| field(d.key.clone(), d.value.clone())),
    );
    lines.push(Line::raw(""));
    // Linhas são guardadas a partir de 0; editores mostram a partir de 1.
    lines.push(Line::styled(
        format!("{}:{}", host.source_file.display(), host.lines.start + 1),
        DIM,
    ));
    // `Wrap { trim: false }` quebra linhas longas sem remover os espaços.
    f.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

/// Tela de busca: campo de texto, resultados e detalhes.
fn render_search(f: &mut Frame, app: &mut App) {
    let [bar, main, status] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(f.area());
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(main);

    let input = Paragraph::new(Line::from(vec![
        Span::styled("/ ", KEY),
        Span::raw(&app.search.query),
    ]))
    .block(Block::bordered().title(" Busca fuzzy "));
    f.render_widget(input, bar);
    // Posiciona o cursor piscante no fim do texto digitado. Coordenadas:
    // `bar.x + 3` pula a borda (1) e o "/ " (2); `bar.y + 1` pula a borda de
    // cima. `as u16` porque as coordenadas do terminal são `u16`.
    f.set_cursor_position((
        bar.x + 3 + app.search.query.chars().count() as u16,
        bar.y + 1,
    ));

    // Resultados: os índices guardados na busca, convertidos em hosts.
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
    let list = list
        .block(Block::bordered().title(title))
        .highlight_style(HIGHLIGHT)
        .highlight_symbol("› ");
    // A busca tem seu próprio `ListState`, porque os índices aqui são
    // posições na lista de *resultados*, não nas entradas da config.
    f.render_stateful_widget(list, left, &mut app.search.state);

    render_details(f, right, app.search_selected_host());
    status_bar(
        f,
        status,
        &[
            ("↑↓", "navegar"),
            ("Enter", "selecionar"),
            ("Esc", "cancelar"),
        ],
    );
}

/// Retângulo centralizado, limitado ao tamanho da área.
///
/// O `min` evita que a subtração `area.width - width` dê negativo (em `u16`
/// isso seria pânico em debug). A versão antiga do popup fazia
/// `area.width - 4` sem essa proteção e quebrava em terminais estreitos.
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

/// Janela do formulário de host.
fn render_form(f: &mut Frame, app: &App) {
    let title = match app.form_target {
        crate::app::FormTarget::New => " Adicionar host ",
        crate::app::FormTarget::Edit(_) => " Editar host ",
    };
    // Largura da coluna de rótulos: o maior rótulo + 2 espaços.
    let label_width = FIELDS.iter().map(|fd| fd.label.len()).max().unwrap_or(0) + 2;
    let area = centered(f.area(), 90, FIELDS.len() as u16 + 7);
    // `Clear` apaga a área antes de desenhar: sem ele, o texto da lista por
    // baixo "vazaria" nas células em branco da janela.
    f.render_widget(Clear, area);

    // Uma linha por campo, com o campo atual destacado.
    let mut lines: Vec<Line> = FIELDS
        .iter()
        .zip(&app.form.values)
        .enumerate()
        .map(|(i, (field, value))| {
            let current = i == app.form.current;
            let label_style = if current {
                KEY.add_modifier(Modifier::BOLD)
            } else {
                Style::new()
            };
            let mut spans = vec![
                // `{:<label_width$}`: alinha à esquerda, preenchendo com
                // espaços até `label_width` caracteres. O `$` indica que a
                // largura vem de uma variável.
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
    lines.push(Line::styled(
        "Tab/↑↓ campos · Ctrl+U limpa campo · Enter revisar · Esc cancelar",
        DIM,
    ));

    f.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(title)),
        area,
    );
    // Cursor no fim do campo atual: borda (1) + rótulo + texto digitado.
    // `chars().count()` conta caracteres, não bytes: "ã" ocupa 2 bytes em
    // UTF-8, mas uma célula na tela. (Caracteres largos, como emojis e
    // ideogramas, ocupariam duas células; ignoramos esse caso aqui.)
    let x = area.x + 1 + label_width as u16 + app.form.current_value().chars().count() as u16;
    let y = area.y + 1 + app.form.current as u16;
    // Se o texto passar da largura da janela, escondemos o cursor em vez de
    // posicioná-lo fora dela.
    if x < area.right() - 1 {
        f.set_cursor_position((x, y));
    }
}

/// Janela de revisão: mostra o arquivo e o texto exato que será gravado ou
/// removido.
fn render_confirm(f: &mut Frame, app: &App) {
    let Some(pending) = &app.pending else { return };
    let removing = matches!(pending.change, Change::Remove { .. });
    let mut lines = vec![Line::from(vec![
        Span::styled("Arquivo: ", KEY),
        Span::raw(pending.change.target().display().to_string()),
    ])];
    if let Change::Move { host, .. } = &pending.change {
        lines.push(Line::from(vec![
            Span::styled("Sai de:  ", KEY),
            Span::raw(host.file.display().to_string()),
        ]));
    }
    lines.push(Line::raw(""));
    // Verde para o que será gravado; vermelho riscado para o que será apagado.
    let style = if removing {
        Style::new().fg(Color::Red).crossed_out()
    } else {
        Style::new().fg(Color::Green)
    };
    lines.extend(
        pending
            .preview
            .iter()
            .map(|l| Line::styled(l.as_str(), style)),
    );
    lines.push(Line::raw(""));
    let action = if removing { "excluir" } else { "gravar" };
    lines.push(Line::styled(
        format!("Enter/y {action} · Esc/n voltar"),
        DIM,
    ));

    // A altura acompanha o conteúdo (+2 das bordas), com um mínimo de 7.
    let height = (lines.len() as u16 + 2).max(7);
    let area = centered(f.area(), 90, height);
    f.render_widget(Clear, area);
    let block = Block::bordered().title(format!(" {} ", pending.title));
    f.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

/// Popup de mensagem (erros, resultado do ping, ajuda).
fn render_popup(f: &mut Frame, title: &str, message: &str) {
    // `saturating_sub` não fica abaixo de zero: em um terminal com menos de 4
    // colunas, dá 0 em vez de pânico.
    let width = 70.min(f.area().width.saturating_sub(4)).max(20);
    let inner = width.saturating_sub(2).max(1) as usize;
    // Estimativa de quantas linhas o texto ocupa depois da quebra automática:
    // para cada linha, o arredondamento para cima de comprimento / largura.
    let text_lines: usize = message
        .lines()
        .map(|l| l.chars().count().max(1).div_ceil(inner))
        .sum();
    let area = centered(f.area(), width, text_lines as u16 + 4);
    f.render_widget(Clear, area);
    let mut lines: Vec<Line> = message.lines().map(Line::raw).collect();
    lines.push(Line::raw(""));
    lines.push(Line::styled("Enter/Esc fechar", DIM).centered());
    let block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" {title} "));
    f.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}
