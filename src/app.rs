//! Estado da aplicação e tratamento de teclas, sem dependência do terminal.
//!
//! ## A arquitetura em uma frase
//!
//! O `App` guarda *todo* o estado (que tela está aberta, qual host está
//! selecionado, o que foi digitado...). A cada tecla, `handle_key` altera esse
//! estado. A cada volta do loop, `ui::render` desenha a tela a partir do
//! estado. Nada mais.
//!
//! Esse padrão (estado → desenho, evento → novo estado) é o mesmo de Elm,
//! React/Redux e da maioria dos apps com ratatui. A vantagem é que o `App` não
//! sabe nada de terminal e pode ser testado com teclas simuladas (veja os
//! testes no fim do arquivo).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use fuzzy_matcher::skim::SkimMatcherV2;
// Importamos o trait `FuzzyMatcher` só para ganhar o método `fuzzy_match` no
// `SkimMatcherV2`. Sem esta linha o compilador diria que o método não existe.
use fuzzy_matcher::FuzzyMatcher;
// O ratatui reexporta o crossterm (a biblioteca de terminal). Usar a
// reexportação garante que as versões dos dois sejam compatíveis.
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::ListState;

use crate::backup::Backups;
use crate::connectivity;
use crate::effective::{self, EffectiveConfig};
use crate::form::{HostForm, FIELDS};
use crate::ssh_config::{
    canonical, read_block, render_edit, render_new, Change, Entry, HostLocation, SshConfig, SshHost,
};

/// Quantos hosts PageUp/PageDown pulam.
const PAGE: usize = 10;

/// Por quanto tempo a mensagem do rodapé fica visível.
const STATUS_TTL: Duration = Duration::from_secs(4);

/// Telas da aplicação. Só uma fica ativa por vez.
///
/// `Copy` permite copiar o valor implicitamente, como um número (`let a = b;`
/// copia em vez de mover). Só é possível em tipos pequenos e sem dados no
/// heap, como este enum sem campos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    List,
    Search,
    Form,
    Confirm,
}

/// O que o loop do terminal deve fazer depois de uma tecla.
///
/// Conectar via ssh exige mexer no terminal (sair da TUI), o que o `App` não
/// sabe fazer. Então ele só *pede* a ação, e o `tui.rs` a executa.
pub enum Action {
    None,
    Quit,
    Connect(String),
    /// Abrir `file` no editor externo, na linha `line` (contada a partir de 1).
    /// Variante com campos nomeados: mais legível que `OpenEditor(PathBuf, usize)`
    /// quando os dois valores poderiam ser confundidos.
    OpenEditor {
        file: PathBuf,
        line: usize,
    },
}

/// O formulário está criando um host novo ou editando um existente?
pub enum FormTarget {
    New,
    Edit(HostLocation),
}

/// Janela de mensagem sobreposta a qualquer tela.
pub struct Popup {
    pub title: String,
    pub message: String,
}

/// Alteração aguardando confirmação, com o texto que será gravado.
pub struct Pending {
    pub change: Change,
    pub title: &'static str,
    /// Mensagem do rodapé depois de gravar ("Host web salvo").
    pub done: String,
    pub preview: Vec<String>,
    /// Tela para onde Esc volta.
    pub back: Screen,
    /// Host a selecionar depois de gravar.
    pub select: Option<String>,
}

/// O que o painel de detalhes mostra. `Tab` alterna entre os dois.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Details {
    /// O bloco como está no arquivo.
    #[default]
    File,
    /// O que o ssh vai usar de fato (`ssh -G`).
    Effective,
}

/// Configuração efetiva já carregada, junto com o nome do host a que se
/// refere. O nome serve de chave de cache: só rodamos o `ssh -G` de novo
/// quando a seleção muda para outro host.
pub struct Effective {
    pub host: String,
    pub result: Result<EffectiveConfig, String>,
}

/// Mensagem temporária do rodapé.
///
/// `Instant` é um instante do relógio *monotônico*: só serve para medir
/// intervalos (não sabe a data), mas nunca anda para trás, mesmo se o
/// relógio do sistema for ajustado. É o tipo certo para "há quanto tempo?".
pub struct Status {
    pub text: String,
    pub since: Instant,
}

/// Estado da tela de busca.
#[derive(Default)]
pub struct Search {
    pub query: String,
    /// Índices em `config.entries`, do melhor para o pior resultado.
    ///
    /// Guardamos índices em vez de referências (`&SshHost`) de propósito:
    /// uma struct que guarda referências para dentro de outra parte do mesmo
    /// `App` exigiria lifetimes complicados (e o compilador não deixaria
    /// alterar `config` enquanto elas existissem). Índices são só números.
    pub results: Vec<usize>,
    /// Item destacado na lista de resultados.
    pub state: ListState,
}

/// Todo o estado da aplicação.
pub struct App {
    pub config: SshConfig,
    pub screen: Screen,
    /// `ListState` é do ratatui: guarda o item selecionado e a rolagem da
    /// lista. Ele fica no `App` (e não no widget) porque widgets do ratatui
    /// são recriados a cada quadro; o estado precisa sobreviver entre quadros.
    pub list_state: ListState,
    pub search: Search,
    pub form: HostForm,
    pub form_target: FormTarget,
    pub form_error: Option<String>,
    pub pending: Option<Pending>,
    pub popup: Option<Popup>,
    /// Canal do teste de porta em andamento (`None` se não houver nenhum).
    /// Campo privado (sem `pub`): só o próprio `App` mexe nele.
    ping: Option<Receiver<String>>,
    matcher: SkimMatcherV2,
    /// Política de backup. `None` nos testes e quando o usuário desliga.
    backups: Option<Backups>,
    pub details: Details,
    /// Cache da configuração efetiva do host selecionado.
    pub effective: Option<Effective>,
    /// Mensagem do rodapé, se houver uma recente.
    pub status: Option<Status>,
}

impl App {
    /// Cria o app com a configuração carregada e seleciona o primeiro host.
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
            backups: None,
            details: Details::File,
            effective: None,
            status: None,
        };
        // Duas linhas em vez de `app.select_index(app.host_indices().next())`.
        // Na versão de uma linha, o iterador de `host_indices()` mantém `app`
        // emprestado (leitura) enquanto `select_index` precisa dele mutável, e
        // o compilador recusa. Guardando o resultado antes, o primeiro
        // empréstimo termina e o segundo fica liberado.
        let first = app.host_indices().next();
        app.select_index(first);
        app
    }

    /// Liga os backups antes de cada gravação.
    ///
    /// Padrão *builder*: `self` por valor (o método consome o `App`) e `Self`
    /// no retorno (devolve o `App` alterado). Permite encadear na criação:
    /// `App::new(config).with_backups(...)`. O `mut` em `mut self` só
    /// diz que o método pode alterar o valor que recebeu.
    pub fn with_backups(mut self, backups: Option<Backups>) -> Self {
        self.backups = backups;
        self
    }

    pub fn workdir(&self) -> &PathBuf {
        &self.config.workdir
    }

    // ---- seleção -------------------------------------------------------

    /// Índices das entradas que são hosts (pula os cabeçalhos).
    ///
    /// `DoubleEndedIterator` permite percorrer também de trás para frente
    /// (`next_back`), o que usamos em `reload`. O `'_` é um *lifetime anônimo*:
    /// "o iterador empresta `self` por algum tempo; o compilador que deduza".
    fn host_indices(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        self.config
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.as_host().is_some())
            .map(|(i, _)| i)
    }

    fn select_index(&mut self, index: Option<usize>) {
        self.list_state.select(index);
    }

    /// Host selecionado na lista principal.
    ///
    /// Uma cadeia de `Option`: índice selecionado (pode não haver) → entrada
    /// nesse índice (pode estar fora da faixa) → host (pode ser cabeçalho).
    /// `and_then` encadeia cada passo e para no primeiro `None`.
    pub fn selected_host(&self) -> Option<&SshHost> {
        self.list_state
            .selected()
            .and_then(|i| self.config.entries.get(i))
            .and_then(Entry::as_host)
    }

    /// Host destacado na lista de resultados da busca.
    pub fn search_selected_host(&self) -> Option<&SshHost> {
        self.search
            .state
            .selected()
            .and_then(|i| self.search.results.get(i))
            // `|&i|` desestrutura a referência: recebe `&usize`, liga `i` como
            // `usize` (possível porque `usize` é `Copy`).
            .and_then(|&i| self.config.entries.get(i))
            .and_then(Entry::as_host)
    }

    /// Move `steps` hosts para frente (positivo) ou para trás, pulando
    /// cabeçalhos. Um passo simples dá a volta na lista; páginas param na ponta.
    ///
    /// `isize` é o inteiro *com* sinal do tamanho de um ponteiro, para poder
    /// representar passos negativos.
    fn move_selection(&mut self, steps: isize) {
        let hosts: Vec<usize> = self.host_indices().collect();
        // Lista vazia: nada a selecionar. Antes da refatoração, este caso
        // causava pânico com `hosts.len() - 1` (subtração em `usize` zero).
        if hosts.is_empty() {
            self.select_index(None);
            return;
        }
        // Posição do host selecionado dentro de `hosts`.
        let current = self
            .list_state
            .selected()
            .and_then(|s| hosts.iter().position(|&i| i == s));
        let last = hosts.len() - 1;
        // `match` com guardas, avaliadas em ordem: o primeiro braço que casar
        // vence.
        let pos = match current {
            None => 0,
            Some(p) if steps == 1 && p == last => 0,
            Some(p) if steps == -1 && p == 0 => last,
            // `saturating_add_signed` soma um `isize` a um `usize` sem estourar:
            // abaixo de 0 fica em 0, e acima do máximo fica no máximo.
            Some(p) => p.saturating_add_signed(steps).min(last),
        };
        self.select_index(Some(hosts[pos]));
    }

    /// Seleciona o host com este nome principal. Devolve se encontrou.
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
        // Guardamos *cópias* (`to_string`) das informações da seleção atual:
        // logo abaixo `self.config` será substituído, e referências para a
        // configuração antiga deixariam de ser válidas (o compilador não
        // permitiria mantê-las).
        let previous_name = self.selected_host().map(|h| h.name().to_string());
        let previous_index = self.list_state.selected().unwrap_or(0);
        // Observação de estudo: este `.clone()` é dispensável. O empréstimo de
        // `self.config.workdir` termina quando `load` retorna (o resultado não
        // guarda referência nenhuma), então `self.config = config` já seria
        // permitido. Experimente trocar por `&self.config.workdir` e ver que
        // compila: é um bom jeito de sentir o "NLL" (non-lexical lifetimes),
        // em que o empréstimo termina no último uso, não no fim do bloco.
        match SshConfig::load(&self.config.workdir.clone()) {
            Ok(config) => {
                self.config = config;
                // Os arquivos podem ter mudado: a configuração efetiva em
                // cache pode estar velha. `tick` recarrega quando precisar.
                self.effective = None;
            }
            // `{e:#}` é o formato "alternativo" do anyhow: mostra o erro e
            // toda a cadeia de contexto, como "gravando x: Permission denied".
            // `return self.error(...)` funciona porque `error` também
            // devolve `()`, o mesmo tipo desta função.
            Err(e) => return self.error(format!("{e:#}")),
        }
        // `Option::or`: usa `select` se houver; senão, o nome anterior.
        let name = select.map(str::to_string).or(previous_name);
        if name.is_some_and(|n| self.select_host_named(&n)) {
            return;
        }
        // O host sumiu (ex.: foi excluído): fica no vizinho mais próximo.
        let next = self
            .host_indices()
            .find(|&i| i >= previous_index)
            .or_else(|| self.host_indices().next_back());
        self.select_index(next);
    }

    // ---- popups, rodapé e ping -----------------------------------------

    /// Mostra uma mensagem no rodapé por alguns segundos.
    ///
    /// `impl Into<String>` aceita tanto `&str` quanto `String`: quem chama
    /// escreve `notify("texto")` ou `notify(format!(...))`, e a conversão
    /// acontece aqui dentro.
    fn notify(&mut self, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            since: Instant::now(),
        });
    }

    /// Texto curto sobre os backups feitos, para juntar à mensagem do rodapé:
    /// " · backup: config/2026-12-14_10-30-05.123". Mostra o caminho relativo
    /// à pasta de backups, que é o que diferencia uma cópia da outra.
    fn backup_note(&self, saved: &[PathBuf]) -> String {
        let Some(backups) = &self.backups else {
            return String::new();
        };
        let names: Vec<String> = saved
            .iter()
            // `strip_prefix` dá `Err` se o caminho não começar com a pasta;
            // `unwrap_or(p)` usa então o caminho inteiro.
            .map(|p| {
                p.strip_prefix(backups.dir())
                    .unwrap_or(p)
                    .display()
                    .to_string()
            })
            .collect();
        match names.as_slice() {
            [] => String::new(),
            [one] => format!(" · backup: {one}"),
            many => format!(" · backups: {}", many.join(", ")),
        }
    }

    fn error(&mut self, message: String) {
        self.popup = Some(Popup {
            title: "Erro".into(),
            message,
        });
    }

    /// Chamado a cada volta do loop: recebe resultados de tarefas em segundo plano.
    pub fn tick(&mut self) {
        // A mensagem do rodapé some sozinha. `is_some_and` testa o conteúdo
        // do `Option` sem tirá-lo de lá; `elapsed()` é o tempo desde `since`.
        if self
            .status
            .as_ref()
            .is_some_and(|s| s.since.elapsed() >= STATUS_TTL)
        {
            self.status = None;
        }
        self.refresh_effective();
        // `if let Some(rx) = &self.ping`: empresta o receptor sem tirá-lo do
        // `Option`.
        if let Some(rx) = &self.ping {
            // `try_recv` não bloqueia: devolve na hora, com ou sem mensagem.
            // (`recv` esperaria, travando a interface.)
            match rx.try_recv() {
                Ok(message) => {
                    self.ping = None;
                    if let Some(popup) = self.popup.as_mut() {
                        popup.message = message;
                    }
                }
                Err(TryRecvError::Empty) => {}
                // A thread terminou sem enviar nada (não deveria acontecer).
                Err(TryRecvError::Disconnected) => self.ping = None,
            }
        }
    }

    /// Carrega a configuração efetiva do host selecionado, se o painel a
    /// estiver mostrando e o cache for de outro host (ou não existir).
    ///
    /// Roda dentro do `tick`, ou seja, antes de cada desenho. O `ssh -G` leva
    /// alguns milissegundos, o que não chega a travar a navegação; e com o
    /// cache, só roda uma vez por host selecionado.
    fn refresh_effective(&mut self) {
        if self.details != Details::Effective || self.screen != Screen::List {
            return;
        }
        let Some(host) = self.selected_host() else {
            self.effective = None;
            return;
        };
        // `is_some_and` de novo: "existe cache E ele é deste host?".
        if self
            .effective
            .as_ref()
            .is_some_and(|e| e.host == host.name())
        {
            return;
        }
        self.effective = Some(Effective {
            host: host.name().to_string(),
            result: effective::load(host),
        });
    }

    /// O ssh lê o `~/.ssh/config` deste config? Falso quando o workdir é
    /// outra pasta: aí `ssh <host>` (o Enter) e `ssh -G` ignoram os arquivos
    /// mostrados na lista, e o painel efetivo avisa isso.
    pub fn ssh_uses_workdir(&self) -> bool {
        // `is_none_or`: verdadeiro se for `None` (sem home, não há com o que
        // comparar) ou se a closure devolver verdadeiro para o valor.
        home::home_dir().is_none_or(|home| {
            canonical(&home.join(".ssh/config")) == canonical(&self.config.main_config_path())
        })
    }

    pub fn ping_running(&self) -> bool {
        self.ping.is_some()
    }

    fn start_ping(&mut self) {
        let Some(host) = self.selected_host() else {
            return;
        };
        // Copiamos o hostname para uma `String` porque ele vai para outra
        // thread, que precisa ser dona dos dados (não pode guardar um `&str`
        // emprestado do `App`).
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
        // Um array de `&str` unido com quebras de linha: fica mais legível
        // que uma string longa cheia de `\n`.
        let mut message = [
            "Enter      conectar via ssh",
            "↑↓ / j k   navegar   PgUp PgDn Home End",
            "/          busca fuzzy (nome, alias, hostname, user)",
            "a          adicionar host",
            "e          editar host (formulário)",
            "E          abrir o arquivo do host no $EDITOR",
            "Tab        detalhes: arquivo ⇄ efetiva (ssh -G)",
            "d          excluir host",
            "p          testar porta TCP",
            "r          recarregar arquivos",
            "q          sair",
        ]
        .join("\n");
        // A última linha depende da configuração, então é montada à parte.
        // `match` sobre `&self.backups` empresta a política em vez de movê-la.
        let backups = match &self.backups {
            Some(b) => format!("\n\nBackups em {}", b.dir().display()),
            None => "\n\nBackups desligados".to_string(),
        };
        message.push_str(&backups);
        self.popup = Some(Popup {
            title: "Ajuda".into(),
            message,
        });
    }

    // ---- editor externo ------------------------------------------------

    /// Prepara a abertura do editor: escolhe o arquivo e a linha, faz o
    /// backup e devolve a `Action` para o `tui.rs` executar.
    ///
    /// Sem host selecionado (lista vazia), abre o config principal, o que
    /// também é um jeito de começar um arquivo do zero.
    fn open_in_editor(&mut self) -> Action {
        let (file, line) = match self.selected_host() {
            // `lines.start` conta a partir de 0; editores, a partir de 1.
            Some(host) => (host.source_file.clone(), host.lines.start + 1),
            None => (self.config.main_config_path(), 1),
        };
        // Backup antes de entregar o arquivo ao editor: o usuário pode
        // apagar algo por engano lá também.
        if let Err(e) = self.backup(&file) {
            self.error(format!("{e:#}"));
            return Action::None;
        }
        Action::OpenEditor { file, line }
    }

    /// Faz o backup de um arquivo, se os backups estiverem ligados.
    fn backup(&self, file: &Path) -> anyhow::Result<()> {
        if let Some(backups) = &self.backups {
            backups.save(&self.config.workdir, file)?;
        }
        Ok(())
    }

    /// Chamado pelo `tui.rs` quando o editor fecha: relê os arquivos (o
    /// usuário pode ter mudado qualquer coisa) e mostra o erro, se houver.
    pub fn editor_finished(&mut self, result: Result<(), String>) {
        self.reload(None);
        match result {
            Err(e) => self.error(e),
            // Só avisa se a recarga não abriu um popup de erro.
            Ok(()) if self.popup.is_none() => self.notify("Editor fechado · arquivos recarregados"),
            Ok(()) => {}
        }
    }

    // ---- teclas --------------------------------------------------------

    /// Ponto de entrada de todas as teclas. Encaminha para o tratador da tela
    /// atual.
    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        // `contains` em `KeyModifiers`: os modificadores são um *bitflag*
        // (vários podem estar ativos ao mesmo tempo, como Ctrl+Shift).
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Action::Quit;
        }
        // Com um popup aberto, ele captura todas as teclas.
        if self.popup.is_some() {
            if matches!(key.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q')) {
                self.popup = None;
                // Descartar o receptor faz o `send` da thread falhar em
                // silêncio; a thread termina sozinha.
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
            // `|` nos padrões: qualquer uma das teclas.
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            // `as isize` converte entre tipos numéricos. Rust nunca converte
            // números implicitamente; a conversão é sempre explícita.
            KeyCode::PageDown => self.move_selection(PAGE as isize),
            KeyCode::PageUp => self.move_selection(-(PAGE as isize)),
            // Um passo enorme para cada lado leva à ponta da lista.
            // `saturating_add_signed` impede o estouro.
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
            // Com Shift, o crossterm entrega a letra já em maiúscula.
            KeyCode::Char('E') => return self.open_in_editor(),
            KeyCode::Char('d') => self.ask_delete(),
            KeyCode::Char('p') => self.start_ping(),
            KeyCode::Char('r') => {
                self.reload(None);
                // Sem popup de erro, a recarga deu certo.
                if self.popup.is_none() {
                    let count = self.config.hosts().count();
                    // `if` é uma expressão: devolve o valor do ramo escolhido.
                    let plural = if count == 1 { "" } else { "s" };
                    self.notify(format!("Arquivos recarregados · {count} host{plural}"));
                }
            }
            KeyCode::Tab => {
                self.details = match self.details {
                    Details::File => Details::Effective,
                    Details::Effective => Details::File,
                };
            }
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
                // Leva para a lista principal o host destacado na busca.
                if let Some(&i) = self
                    .search
                    .state
                    .selected()
                    .and_then(|s| self.search.results.get(s))
                {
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
        // `rem_euclid` é o resto que nunca fica negativo: -1 rem_euclid 5 = 4.
        // (O operador `%` daria -1.) É o que faz a seleção dar a volta.
        self.search.state.select(Some(
            (current as isize + delta).rem_euclid(len as isize) as usize
        ));
    }

    /// Melhor pontuação fuzzy entre os nomes, o HostName e o User do host.
    fn score(&self, host: &SshHost, query: &str) -> Option<i64> {
        // `chain` concatena iteradores. Um `Option` também é iterável (0 ou 1
        // item), então dá para encadear `host.get(...)` direto.
        let fields = host
            .names
            .iter()
            .map(String::as_str)
            .chain(host.get("HostName"))
            .chain(host.get("User"));
        // `max()` de um iterador vazio é `None`: nenhum campo casou.
        fields
            .filter_map(|f| self.matcher.fuzzy_match(f, query))
            .max()
    }

    fn update_search(&mut self) {
        // Cópia da consulta já sem espaços nas pontas. Uma referência
        // (`let query = self.search.query.trim();`) também funcionaria:
        // vários empréstimos de leitura podem coexistir, e o último uso dela
        // vem antes da atribuição a `self.search.results`. A cópia é barata e
        // deixa a função mais robusta a mudanças.
        let query = self.search.query.trim().to_string();
        let mut scored: Vec<(usize, i64)> = self
            .config
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.as_host().map(|h| (i, h)))
            // Consulta vazia mostra todos os hosts, com pontuação 0.
            .filter_map(|(i, h)| {
                if query.is_empty() {
                    Some((i, 0))
                } else {
                    self.score(h, &query).map(|s| (i, s))
                }
            })
            .collect();
        // Ordenação estável: empates mantêm a ordem do arquivo.
        // `b.1.cmp(&a.1)` (b antes de a) ordena do maior para o menor.
        scored.sort_by(|a, b| b.1.cmp(&a.1));
        self.search.results = scored.into_iter().map(|(i, _)| i).collect();
        self.search.state.select(if self.search.results.is_empty() {
            None
        } else {
            Some(0)
        });
    }

    // ---- formulário ----------------------------------------------------

    fn open_new_form(&mut self) {
        // Sugere a pasta do host selecionado: quem está navegando num grupo
        // provavelmente quer adicionar nele.
        let folder = self
            .selected_host()
            .map(|h| self.config.folder_of(&h.source_file))
            .unwrap_or_default();
        self.form = HostForm::new_in_folder(folder);
        self.form_target = FormTarget::New;
        self.form_error = None;
        self.screen = Screen::Form;
    }

    fn open_edit_form(&mut self) {
        let Some(host) = self.selected_host() else {
            return;
        };
        // Montamos o formulário numa variável antes de atribuir: `host` é um
        // empréstimo de `self`, e atribuir `self.form` direto enquanto `host`
        // ainda vai ser usado (na linha seguinte) seria alterar `self`
        // durante um empréstimo. O compilador recusaria (erro E0506).
        let form = HostForm::from_host(host, self.config.folder_of(&host.source_file));
        // `host.into()` converte `&SshHost` em `HostLocation` usando o
        // `impl From` de `edit.rs`. O tipo de destino vem de
        // `FormTarget::Edit(HostLocation)`. Depois desta linha `host` não é
        // mais usado, e o empréstimo termina.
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
            // `match` direto sobre o resultado de `plan_save()`.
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
        // Proteção extra: o índice do campo nunca deve sair da faixa.
        if self.form.current >= FIELDS.len() {
            self.form.current = 0;
        }
    }

    /// Valida o formulário e monta a alteração a ser confirmada.
    ///
    /// Repare que esta função recebe `&self` (só leitura): ela *planeja* a
    /// alteração mas não grava nada. A gravação só acontece em
    /// `on_confirm_key`, depois de o usuário revisar o texto.
    pub fn plan_save(&self) -> Result<Pending, String> {
        // `?` com `Result<_, String>`: se a validação falhar, a mensagem
        // volta direto para quem chamou.
        self.form.validate()?;
        let spec = self.form.spec();
        // `&self.form_target` com `match`: emprestamos o `HostLocation` de
        // dentro em vez de movê-lo para fora do `self`.
        let editing = match &self.form_target {
            FormTarget::Edit(loc) => Some(loc),
            FormTarget::New => None,
        };

        // Nenhum nome pode pertencer a outro host.
        for name in &spec.names {
            if let Some(other) = self.config.find_host(name) {
                // Na edição, o próprio host não conta como duplicado.
                let is_self =
                    editing.is_some_and(|l| l.file == other.source_file && l.lines == other.lines);
                if !is_self {
                    return Err(format!(
                        "já existe um host '{name}' em {}",
                        other.source_file.display()
                    ));
                }
            }
        }

        // Closure que valida a pasta e devolve o arquivo correspondente. Fica
        // numa closure porque é usada em dois lugares e só deve rodar quando
        // a pasta realmente importa.
        let folder_file = || -> Result<PathBuf, String> {
            self.form.validate_folder()?;
            Ok(self.config.file_for_folder(self.form.folder()))
        };

        // Nome do host para a mensagem do rodapé. `unwrap_or_default` usa a
        // `String` vazia se não houver nome (a validação acima já impede).
        let name = spec.names.first().cloned().unwrap_or_default();

        // Desestruturação de tupla direto no `let`: o `match` devolve
        // `(Change, &str, String)`.
        let (change, title, done) = match editing {
            None => {
                let file = folder_file()?;
                (
                    Change::Add {
                        file,
                        block: render_new(&spec),
                    },
                    "Adicionar host",
                    format!("Host {name} adicionado"),
                )
            }
            Some(loc) => {
                // `map_err` converte o `anyhow::Error` em `String`, o tipo de
                // erro desta função.
                let original = read_block(loc).map_err(|e| format!("{e:#}"))?;
                let block = render_edit(&original, &spec);
                let original_folder = self.config.folder_of(&loc.file);
                // Pasta inalterada: continua no mesmo arquivo, mesmo que não
                // se chame `config` (ex.: `conf.d/web.conf`).
                let to = if self.form.folder() == original_folder.trim_matches('/') {
                    loc.file.clone()
                } else {
                    folder_file()?
                };
                if canonical(&to) == canonical(&loc.file) {
                    (
                        Change::Replace {
                            host: loc.clone(),
                            block,
                        },
                        "Salvar alterações",
                        format!("Host {name} salvo"),
                    )
                } else {
                    (
                        Change::Move {
                            host: loc.clone(),
                            to,
                            block,
                        },
                        "Mover host",
                        // Pasta vazia é o config principal.
                        match self.form.folder() {
                            "" => format!("Host {name} movido para o config principal"),
                            folder => {
                                format!("Host {name} movido para {}/", folder.trim_matches('/'))
                            }
                        },
                    )
                }
            }
        };

        Ok(Pending {
            // A ordem dos campos importa aqui: `preview` usa `change` por
            // referência, então vem antes de `change` ser movido para a struct.
            preview: change.block().to_vec(),
            change,
            title,
            done,
            back: Screen::Form,
            select: spec.names.first().cloned(),
        })
    }

    fn ask_delete(&mut self) {
        let Some(host) = self.selected_host() else {
            return;
        };
        // Anotação de tipo (`: HostLocation`) para que o `.into()` saiba o
        // destino da conversão.
        let done = format!("Host {} excluído", host.name());
        let loc: HostLocation = host.into();
        match read_block(&loc) {
            Ok(preview) => {
                self.pending = Some(Pending {
                    change: Change::Remove { host: loc },
                    title: "Excluir host",
                    done,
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
                // `take()` tira o `Pending` do `Option`, deixando `None`.
                if let Some(p) = self.pending.take() {
                    self.screen = p.back;
                }
            }
            KeyCode::Enter | KeyCode::Char('y') | KeyCode::Char('s') => {
                let Some(pending) = self.pending.take() else {
                    return;
                };
                self.screen = Screen::List;
                let result = self.config.apply(&pending.change, self.backups.as_ref());
                // Recarrega sempre, mesmo após erro: a tela passa a refletir
                // o que está de fato nos arquivos. `as_deref()` converte
                // `Option<String>` em `Option<&str>`.
                self.reload(pending.select.as_deref());
                match result {
                    Ok(saved) => {
                        let note = self.backup_note(&saved);
                        self.notify(format!("{}{note}", pending.done));
                    }
                    Err(e) => self.error(format!("{e:#}")),
                }
            }
            _ => {}
        }
    }
}

// Testes da máquina de estados: simulam teclas e verificam o estado e os
// arquivos resultantes, sem abrir terminal nenhum.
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

    /// Simula uma tecla. `KeyEvent::from(KeyCode)` cria o evento sem
    /// modificadores (o crossterm implementa `From` para isso).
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
        for code in [
            KeyCode::Down,
            KeyCode::Up,
            KeyCode::PageDown,
            KeyCode::End,
            KeyCode::Enter,
            KeyCode::Char('e'),
            KeyCode::Char('d'),
            KeyCode::Char('p'),
        ] {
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
        let (_dir, mut app) = app_with(
            "Host alpha\n  HostName 10.0.0.1\nHost beta\n  HostName db.example.com\nHost gamma\n",
        );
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
        // `matches!` com guarda: casa com `Connect(n)` *e* exige `n == "x"`.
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
        // Mensagem do `assert!` com `{:?}`: se falhar, mostra o erro do popup.
        assert!(
            app.popup.is_none(),
            "{:?}",
            app.popup.as_ref().map(|p| &p.message)
        );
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
        assert_eq!(
            fs::read_to_string(dir.path().join("config")).unwrap(),
            "Host a\nHost c\n"
        );
        assert_eq!(selected(&app), "c");
    }

    /// Liga os backups num diretório temporário. Devolve o `TempDir` para
    /// ele continuar existindo até o fim do teste.
    fn with_temp_backups(app: App) -> (TempDir, App) {
        let store = TempDir::new().unwrap();
        let app = app.with_backups(Some(Backups::new(store.path().to_path_buf(), 5)));
        (store, app)
    }

    /// Conta os arquivos de backup guardados para um caminho relativo.
    fn backup_count(store: &TempDir, rel: &str) -> usize {
        fs::read_dir(store.path().join(rel))
            .map(|d| d.count())
            .unwrap_or(0)
    }

    #[test]
    fn saving_backs_up_original_content() {
        let (dir, app) = app_with("Host a\n  User x\n");
        let (store, mut app) = with_temp_backups(app);
        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Char('y'));
        assert_eq!(fs::read_to_string(dir.path().join("config")).unwrap(), "");
        let saved = fs::read_dir(store.path().join("config"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(
            fs::read_to_string(saved.path()).unwrap(),
            "Host a\n  User x\n"
        );
    }

    #[test]
    fn move_backs_up_main_config_once() {
        // O config principal é gravado duas vezes num Move (remoção e
        // Include), mas precisa de um backup só, com o conteúdo original.
        let (_dir, app) = app_with("Host a\nHost b\n");
        let (store, mut app) = with_temp_backups(app);
        press(&mut app, KeyCode::Char('e'));
        app.form.values[FOLDER] = "novo".into();
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Enter);
        assert!(
            app.popup.is_none(),
            "{:?}",
            app.popup.as_ref().map(|p| &p.message)
        );
        assert_eq!(backup_count(&store, "config"), 1);
        // O destino não existia antes: não há o que guardar.
        assert_eq!(backup_count(&store, "novo/config"), 0);
    }

    #[test]
    fn conflict_writes_nothing_not_even_backup() {
        let (dir, app) = app_with("Host a\nHost b\n");
        let (store, mut app) = with_temp_backups(app);
        press(&mut app, KeyCode::Char('d'));
        // O arquivo muda por fora entre a revisão e a confirmação.
        fs::write(dir.path().join("config"), "Host x\n").unwrap();
        press(&mut app, KeyCode::Char('y'));
        assert!(app.popup.is_some(), "o conflito precisa aparecer");
        assert_eq!(
            fs::read_to_string(dir.path().join("config")).unwrap(),
            "Host x\n"
        );
        assert_eq!(backup_count(&store, "config"), 0);
    }

    #[test]
    fn shift_e_opens_editor_at_host_line_after_backup() {
        let (dir, app) = app_with("# topo\n\nHost a\nHost b\n");
        let (store, mut app) = with_temp_backups(app);
        press(&mut app, KeyCode::Down);
        let action = press(&mut app, KeyCode::Char('E'));
        let Action::OpenEditor { file, line } = action else {
            panic!("esperava OpenEditor");
        };
        assert_eq!(file, canonical(&dir.path().join("config")));
        assert_eq!(line, 4, "Host b está na 4ª linha");
        assert_eq!(backup_count(&store, "config"), 1);
    }

    #[test]
    fn editor_finished_reloads_and_reports_errors() {
        let (dir, mut app) = app_with("Host a\n");
        fs::write(dir.path().join("config"), "Host a\nHost novo\n").unwrap();
        app.editor_finished(Err("o editor falhou".into()));
        assert_eq!(app.config.hosts().count(), 2);
        assert_eq!(app.popup.as_ref().unwrap().message, "o editor falhou");
    }

    /// Texto da mensagem do rodapé (ou "" se não houver).
    fn status_text(app: &App) -> &str {
        app.status.as_ref().map_or("", |s| s.text.as_str())
    }

    #[test]
    fn saving_shows_status_with_backup_name() {
        let (_dir, app) = app_with("Host a\nHost b\n");
        let (_store, mut app) = with_temp_backups(app);
        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Char('y'));
        let text = status_text(&app);
        assert!(
            text.starts_with("Host a excluído · backup: config/"),
            "{text}"
        );
    }

    #[test]
    fn moving_names_the_target_folder() {
        let (_dir, mut app) = app_with("Host a\n");
        press(&mut app, KeyCode::Char('e'));
        app.form.values[FOLDER] = "work/".into();
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Enter);
        // Sem backups (o `App` dos testes não tem), não há nota de backup.
        assert_eq!(status_text(&app), "Host a movido para work/");
    }

    #[test]
    fn failed_save_shows_popup_not_status() {
        let (dir, mut app) = app_with("Host a\n");
        press(&mut app, KeyCode::Char('d'));
        fs::write(dir.path().join("config"), "Host x\n").unwrap();
        press(&mut app, KeyCode::Char('y'));
        assert!(app.popup.is_some());
        assert!(app.status.is_none());
    }

    #[test]
    fn status_expires_after_ttl() {
        let (_dir, mut app) = app_with("Host a\n");
        press(&mut app, KeyCode::Char('r'));
        assert_eq!(status_text(&app), "Arquivos recarregados · 1 host");
        app.tick();
        assert!(app.status.is_some(), "ainda não expirou");
        // Em vez de esperar 4 segundos, "envelhecemos" a mensagem.
        // `checked_sub` devolve `None` se o instante ficasse antes do início
        // do relógio; num teste isso não acontece.
        app.status.as_mut().unwrap().since = Instant::now().checked_sub(STATUS_TTL).unwrap();
        app.tick();
        assert!(app.status.is_none());
    }

    #[test]
    fn tab_toggles_details_panel() {
        let (_dir, mut app) = app_with("Host a\n");
        assert_eq!(app.details, Details::File);
        press(&mut app, KeyCode::Tab);
        assert_eq!(app.details, Details::Effective);
        press(&mut app, KeyCode::Tab);
        assert_eq!(app.details, Details::File);
    }

    #[test]
    fn reload_drops_effective_cache() {
        let (_dir, mut app) = app_with("Host a\n");
        app.effective = Some(Effective {
            host: "a".into(),
            result: Err("velho".into()),
        });
        app.reload(None);
        assert!(app.effective.is_none());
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
