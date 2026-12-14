//! Estado da aplicação e tratamento de teclas, sem dependência do terminal.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::ListState;

use crate::connectivity;
use crate::form::{HostForm, FIELDS};
use crate::ssh_config::{
    canonical, read_block, render_edit, render_new, Change, Entry, HostLocation, SshConfig, SshHost,
};

const PAGE: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    List,
    Search,
    Form,
    Confirm,
}

pub enum Action {
    None,
    Quit,
    Connect(String),
}

pub enum FormTarget {
    New,
    Edit(HostLocation),
}

pub struct Popup {
    pub title: String,
    pub message: String,
}

/// Alteração aguardando confirmação, com o texto que será gravado.
pub struct Pending {
    pub change: Change,
    pub title: &'static str,
    pub preview: Vec<String>,
    /// Tela para onde Esc volta.
    pub back: Screen,
    /// Host a selecionar depois de gravar.
    pub select: Option<String>,
}

#[derive(Default)]
pub struct Search {
    pub query: String,
    /// Índices em `config.entries`, do melhor para o pior resultado.
    pub results: Vec<usize>,
    pub state: ListState,
}

pub struct App {
    pub config: SshConfig,
    pub screen: Screen,
    pub list_state: ListState,
    pub search: Search,
    pub form: HostForm,
    pub form_target: FormTarget,
    pub form_error: Option<String>,
    pub pending: Option<Pending>,
    pub popup: Option<Popup>,
    ping: Option<Receiver<String>>,
    matcher: SkimMatcherV2,
}

impl App {
    pub fn new(config: SshConfig) -> Self {
        let mut app = Self {
            config,
            screen: Screen::List,
            list_state: ListState::default(),
            search: Search::default(),
            form: HostForm::default(),
            form_target: FormTarget::New,
            form_error: None,
            pending: None,
            popup: None,
            ping: None,
            matcher: SkimMatcherV2::default(),
        };
        let first = app.host_indices().next();
        app.select_index(first);
        app
    }

    pub fn workdir(&self) -> &PathBuf {
        &self.config.workdir
    }

    // ---- seleção -------------------------------------------------------

    fn host_indices(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        self.config.entries.iter().enumerate().filter(|(_, e)| e.as_host().is_some()).map(|(i, _)| i)
    }

    fn select_index(&mut self, index: Option<usize>) {
        self.list_state.select(index);
    }

    pub fn selected_host(&self) -> Option<&SshHost> {
        self.list_state.selected().and_then(|i| self.config.entries.get(i)).and_then(Entry::as_host)
    }

    pub fn search_selected_host(&self) -> Option<&SshHost> {
        self.search
            .state
            .selected()
            .and_then(|i| self.search.results.get(i))
            .and_then(|&i| self.config.entries.get(i))
            .and_then(Entry::as_host)
    }

    /// Move `steps` hosts para frente (positivo) ou para trás, pulando
    /// cabeçalhos. Um passo simples dá a volta na lista; páginas param na ponta.
    fn move_selection(&mut self, steps: isize) {
        let hosts: Vec<usize> = self.host_indices().collect();
        if hosts.is_empty() {
            self.select_index(None);
            return;
        }
        let current = self.list_state.selected().and_then(|s| hosts.iter().position(|&i| i == s));
        let last = hosts.len() - 1;
        let pos = match current {
            None => 0,
            Some(p) if steps == 1 && p == last => 0,
            Some(p) if steps == -1 && p == 0 => last,
            Some(p) => p.saturating_add_signed(steps).min(last),
        };
        self.select_index(Some(hosts[pos]));
    }

    fn select_host_named(&mut self, name: &str) -> bool {
        let found = self
            .config
            .entries
            .iter()
            .position(|e| e.as_host().is_some_and(|h| h.name() == name));
        if found.is_some() {
            self.select_index(found);
        }
        found.is_some()
    }

    // ---- recarga -------------------------------------------------------

    /// Relê os arquivos e tenta manter a seleção.
    pub fn reload(&mut self, select: Option<&str>) {
        let previous_name = self.selected_host().map(|h| h.name().to_string());
        let previous_index = self.list_state.selected().unwrap_or(0);
        match SshConfig::load(&self.config.workdir.clone()) {
            Ok(config) => self.config = config,
            Err(e) => return self.error(format!("{e:#}")),
        }
        let name = select.map(str::to_string).or(previous_name);
        if name.is_some_and(|n| self.select_host_named(&n)) {
            return;
        }
        // O host sumiu (ex.: foi excluído): fica no vizinho mais próximo.
        let next = self.host_indices().find(|&i| i >= previous_index).or_else(|| self.host_indices().next_back());
        self.select_index(next);
    }

    // ---- popups e ping -------------------------------------------------

    fn error(&mut self, message: String) {
        self.popup = Some(Popup { title: "Erro".into(), message });
    }

    /// Chamado a cada volta do loop: recebe resultados de tarefas em segundo plano.
    pub fn tick(&mut self) {
        if let Some(rx) = &self.ping {
            match rx.try_recv() {
                Ok(message) => {
                    self.ping = None;
                    if let Some(popup) = self.popup.as_mut() {
                        popup.message = message;
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.ping = None,
            }
        }
    }

    pub fn ping_running(&self) -> bool {
        self.ping.is_some()
    }

    fn start_ping(&mut self) {
        let Some(host) = self.selected_host() else { return };
        let hostname = host.effective_hostname().to_string();
        match host.effective_port() {
            Err(e) => self.error(e),
            Ok(port) => {
                self.popup = Some(Popup {
                    title: format!("Conectividade: {}", host.name()),
                    message: format!("Testando {hostname}:{port}..."),
                });
                self.ping = Some(connectivity::spawn_tcp_check(hostname, port));
            }
        }
    }

    fn show_help(&mut self) {
        self.popup = Some(Popup {
            title: "Ajuda".into(),
            message: [
                "Enter      conectar via ssh",
                "↑↓ / j k   navegar   PgUp PgDn Home End",
                "/          busca fuzzy (nome, alias, hostname, user)",
                "a          adicionar host",
                "e          editar host",
                "d          excluir host",
                "p          testar porta TCP",
                "r          recarregar arquivos",
                "q          sair",
            ]
            .join("\n"),
        });
    }

    // ---- teclas --------------------------------------------------------

    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Action::Quit;
        }
        if self.popup.is_some() {
            if matches!(key.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q')) {
                self.popup = None;
                self.ping = None;
            }
            return Action::None;
        }
        match self.screen {
            Screen::List => return self.on_list_key(key),
            Screen::Search => self.on_search_key(key),
            Screen::Form => self.on_form_key(key),
            Screen::Confirm => self.on_confirm_key(key),
        }
        Action::None
    }

    fn on_list_key(&mut self, key: KeyEvent) -> Action {
        match key.code {
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::PageDown => self.move_selection(PAGE as isize),
            KeyCode::PageUp => self.move_selection(-(PAGE as isize)),
            KeyCode::Home | KeyCode::Char('g') => self.move_selection(isize::MIN / 2),
            KeyCode::End | KeyCode::Char('G') => self.move_selection(isize::MAX / 2),
            KeyCode::Enter => {
                if let Some(host) = self.selected_host() {
                    return Action::Connect(host.name().to_string());
                }
            }
            KeyCode::Char('/') => {
                self.search = Search::default();
                self.update_search();
                self.screen = Screen::Search;
            }
            KeyCode::Char('a') => self.open_new_form(),
            KeyCode::Char('e') => self.open_edit_form(),
            KeyCode::Char('d') => self.ask_delete(),
            KeyCode::Char('p') => self.start_ping(),
            KeyCode::Char('r') => self.reload(None),
            KeyCode::Char('?') => self.show_help(),
            _ => {}
        }
        Action::None
    }

    // ---- busca ---------------------------------------------------------

    fn on_search_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => self.screen = Screen::List,
            KeyCode::Enter => {
                if let Some(&i) = self.search.state.selected().and_then(|s| self.search.results.get(s)) {
                    self.select_index(Some(i));
                }
                self.screen = Screen::List;
            }
            KeyCode::Down => self.move_search(1),
            KeyCode::Up => self.move_search(-1),
            KeyCode::Char('n') if ctrl => self.move_search(1),
            KeyCode::Char('p') if ctrl => self.move_search(-1),
            KeyCode::Char(c) if !ctrl => {
                self.search.query.push(c);
                self.update_search();
            }
            KeyCode::Backspace => {
                self.search.query.pop();
                self.update_search();
            }
            _ => {}
        }
    }

    fn move_search(&mut self, delta: isize) {
        let len = self.search.results.len();
        if len == 0 {
            return;
        }
        let current = self.search.state.selected().unwrap_or(0);
        self.search.state.select(Some((current as isize + delta).rem_euclid(len as isize) as usize));
    }

    fn score(&self, host: &SshHost, query: &str) -> Option<i64> {
        let fields = host.names.iter().map(String::as_str).chain(host.get("HostName")).chain(host.get("User"));
        fields.filter_map(|f| self.matcher.fuzzy_match(f, query)).max()
    }

    fn update_search(&mut self) {
        let query = self.search.query.trim().to_string();
        let mut scored: Vec<(usize, i64)> = self
            .config
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.as_host().map(|h| (i, h)))
            .filter_map(|(i, h)| if query.is_empty() { Some((i, 0)) } else { self.score(h, &query).map(|s| (i, s)) })
            .collect();
        // Ordenação estável: empates mantêm a ordem do arquivo.
        scored.sort_by(|a, b| b.1.cmp(&a.1));
        self.search.results = scored.into_iter().map(|(i, _)| i).collect();
        self.search.state.select(if self.search.results.is_empty() { None } else { Some(0) });
    }

    // ---- formulário ----------------------------------------------------

    fn open_new_form(&mut self) {
        let folder = self.selected_host().map(|h| self.config.folder_of(&h.source_file)).unwrap_or_default();
        self.form = HostForm::new_in_folder(folder);
        self.form_target = FormTarget::New;
        self.form_error = None;
        self.screen = Screen::Form;
    }

    fn open_edit_form(&mut self) {
        let Some(host) = self.selected_host() else { return };
        let form = HostForm::from_host(host, self.config.folder_of(&host.source_file));
        self.form_target = FormTarget::Edit(host.into());
        self.form = form;
        self.form_error = None;
        self.screen = Screen::Form;
    }

    fn on_form_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => self.screen = Screen::List,
            KeyCode::Tab | KeyCode::Down => self.form.next_field(),
            KeyCode::BackTab | KeyCode::Up => self.form.prev_field(),
            KeyCode::Enter => match self.plan_save() {
                Ok(pending) => {
                    self.form_error = None;
                    self.pending = Some(pending);
                    self.screen = Screen::Confirm;
                }
                Err(e) => self.form_error = Some(e),
            },
            KeyCode::Char('u') if ctrl => self.form.clear_field(),
            KeyCode::Char(c) if !ctrl => self.form.push_char(c),
            KeyCode::Backspace => self.form.pop_char(),
            _ => {}
        }
        if self.form.current >= FIELDS.len() {
            self.form.current = 0;
        }
    }

    /// Valida o formulário e monta a alteração a ser confirmada.
    pub fn plan_save(&self) -> Result<Pending, String> {
        self.form.validate()?;
        let spec = self.form.spec();
        let editing = match &self.form_target {
            FormTarget::Edit(loc) => Some(loc),
            FormTarget::New => None,
        };

        for name in &spec.names {
            if let Some(other) = self.config.find_host(name) {
                let is_self = editing.is_some_and(|l| l.file == other.source_file && l.lines == other.lines);
                if !is_self {
                    return Err(format!("já existe um host '{name}' em {}", other.source_file.display()));
                }
            }
        }

        let folder_file = || -> Result<PathBuf, String> {
            self.form.validate_folder()?;
            Ok(self.config.file_for_folder(self.form.folder()))
        };

        let (change, title) = match editing {
            None => {
                let file = folder_file()?;
                (Change::Add { file, block: render_new(&spec) }, "Adicionar host")
            }
            Some(loc) => {
                let original = read_block(loc).map_err(|e| format!("{e:#}"))?;
                let block = render_edit(&original, &spec);
                let original_folder = self.config.folder_of(&loc.file);
                let to = if self.form.folder() == original_folder.trim_matches('/') {
                    loc.file.clone()
                } else {
                    folder_file()?
                };
                if canonical(&to) == canonical(&loc.file) {
                    (Change::Replace { host: loc.clone(), block }, "Salvar alterações")
                } else {
                    (Change::Move { host: loc.clone(), to, block }, "Mover host")
                }
            }
        };

        Ok(Pending {
            preview: change.block().to_vec(),
            change,
            title,
            back: Screen::Form,
            select: spec.names.first().cloned(),
        })
    }

    fn ask_delete(&mut self) {
        let Some(host) = self.selected_host() else { return };
        let loc: HostLocation = host.into();
        match read_block(&loc) {
            Ok(preview) => {
                self.pending = Some(Pending {
                    change: Change::Remove { host: loc },
                    title: "Excluir host",
                    preview,
                    back: Screen::List,
                    select: None,
                });
                self.screen = Screen::Confirm;
            }
            Err(e) => self.error(format!("{e:#}")),
        }
    }

    fn on_confirm_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('n') => {
                if let Some(p) = self.pending.take() {
                    self.screen = p.back;
                }
            }
            KeyCode::Enter | KeyCode::Char('y') | KeyCode::Char('s') => {
                let Some(pending) = self.pending.take() else { return };
                self.screen = Screen::List;
                if let Err(e) = self.config.apply(&pending.change) {
                    self.error(format!("{e:#}"));
                }
                self.reload(pending.select.as_deref());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form::{FOLDER, HOST};
    use ratatui::crossterm::event::KeyEvent;
    use std::fs;
    use std::path::Path;
    use tempfile::TempDir;

    fn app_with(main: &str) -> (TempDir, App) {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("config"), main).unwrap();
        let app = App::new(SshConfig::load(dir.path()).unwrap());
        (dir, app)
    }

    fn press(app: &mut App, code: KeyCode) -> Action {
        app.handle_key(KeyEvent::from(code))
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    fn selected(app: &App) -> &str {
        app.selected_host().unwrap().name()
    }

    #[test]
    fn empty_config_navigation_does_not_panic() {
        let dir = TempDir::new().unwrap();
        let mut app = App::new(SshConfig::load(dir.path()).unwrap());
        for code in [KeyCode::Down, KeyCode::Up, KeyCode::PageDown, KeyCode::End, KeyCode::Enter, KeyCode::Char('e'), KeyCode::Char('d'), KeyCode::Char('p')] {
            press(&mut app, code);
        }
        assert_eq!(app.screen, Screen::List);
    }

    #[test]
    fn navigation_skips_groups_and_wraps() {
        let dir = TempDir::new().unwrap();
        fs::create_dir(dir.path().join("w")).unwrap();
        fs::write(dir.path().join("w/config"), "Host b\n").unwrap();
        fs::write(dir.path().join("config"), "Host a\nInclude w/config\n").unwrap();
        let mut app = App::new(SshConfig::load(dir.path()).unwrap());
        assert_eq!(selected(&app), "a");
        press(&mut app, KeyCode::Down);
        assert_eq!(selected(&app), "b");
        press(&mut app, KeyCode::Down);
        assert_eq!(selected(&app), "a");
        press(&mut app, KeyCode::Up);
        assert_eq!(selected(&app), "b");
    }

    #[test]
    fn search_matches_hostname_and_selects_highlighted() {
        let (_dir, mut app) = app_with("Host alpha\n  HostName 10.0.0.1\nHost beta\n  HostName db.example.com\nHost gamma\n");
        press(&mut app, KeyCode::Char('/'));
        assert_eq!(app.search.results.len(), 3, "busca vazia lista tudo");
        type_text(&mut app, "example");
        assert_eq!(app.search_selected_host().unwrap().name(), "beta");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.screen, Screen::List);
        assert_eq!(selected(&app), "beta");
    }

    #[test]
    fn enter_connects_using_host_name() {
        let (_dir, mut app) = app_with("Host x y\n");
        assert!(matches!(press(&mut app, KeyCode::Enter), Action::Connect(n) if n == "x"));
    }

    #[test]
    fn edit_main_config_host_updates_in_place() {
        // Regressão: editar um host do config principal duplicava o host.
        let (dir, mut app) = app_with("Host web\n  HostName old\n  ForwardAgent yes\n");
        press(&mut app, KeyCode::Char('e'));
        assert_eq!(app.form.values[FOLDER], "");
        press(&mut app, KeyCode::Tab); // HostName
        app.form.values[app.form.current].clear();
        type_text(&mut app, "new");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.screen, Screen::Confirm);
        press(&mut app, KeyCode::Enter);
        assert!(app.popup.is_none(), "{:?}", app.popup.as_ref().map(|p| &p.message));
        assert_eq!(
            fs::read_to_string(dir.path().join("config")).unwrap(),
            "Host web\n  HostName new\n  ForwardAgent yes\n"
        );
        assert!(!dir.path().join(".ssh").exists());
        assert_eq!(app.config.hosts().count(), 1);
    }

    #[test]
    fn add_host_reloads_list_and_selects_it() {
        let (dir, mut app) = app_with("Host a\n");
        press(&mut app, KeyCode::Char('a'));
        assert_eq!(app.form.current, HOST);
        type_text(&mut app, "novo");
        app.form.values[FOLDER] = "lab".into();
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Enter);
        assert_eq!(selected(&app), "novo");
        assert!(Path::new(&dir.path().join("lab/config")).exists());
    }

    #[test]
    fn rejects_duplicate_names() {
        let (_dir, mut app) = app_with("Host a\nHost b\n");
        press(&mut app, KeyCode::Char('a'));
        type_text(&mut app, "c b");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.screen, Screen::Form);
        assert!(app.form_error.as_deref().unwrap().contains("'b'"));
    }

    #[test]
    fn delete_asks_then_removes_and_selects_neighbour() {
        let (dir, mut app) = app_with("Host a\nHost b\nHost c\n");
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Char('d'));
        assert_eq!(app.screen, Screen::Confirm);
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.screen, Screen::List);
        assert_eq!(app.config.hosts().count(), 3);
        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Char('y'));
        assert_eq!(fs::read_to_string(dir.path().join("config")).unwrap(), "Host a\nHost c\n");
        assert_eq!(selected(&app), "c");
    }

    #[test]
    fn ping_without_port_uses_22() {
        let (_dir, mut app) = app_with("Host local\n  HostName 127.0.0.1\n");
        press(&mut app, KeyCode::Char('p'));
        assert!(app.popup.as_ref().unwrap().message.contains("127.0.0.1:22"));
        press(&mut app, KeyCode::Esc);
        assert!(app.popup.is_none() && !app.ping_running());
    }
}
