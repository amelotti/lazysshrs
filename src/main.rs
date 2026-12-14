//! # lazysshrs: ponto de entrada
//!
//! Comentários começados com `//!` documentam o item que os *contém* (aqui, o
//! crate inteiro). Comentários com `///` documentam o item *seguinte* (função,
//! struct, campo...). Os dois viram documentação HTML com `cargo doc --open`.
//! Comentários com `//` são comuns e o compilador os ignora.
//!
//! ## Roteiro de estudo sugerido
//!
//! O código foi organizado em camadas, da mais "pura" (sem terminal, fácil de
//! testar) até a mais ligada ao mundo externo. Uma boa ordem de leitura:
//!
//! 1. `ssh_config/mod.rs`: os tipos de dados (structs, enums, `impl`).
//! 2. `ssh_config/parser.rs`: leitura de texto, `Option`, `Result`, `?`,
//!    iteradores, closures e recursão.
//! 3. `ssh_config/edit.rs`: escrita em arquivos, enums com dados, `match`.
//! 4. `form.rs`: arrays, constantes e validação.
//! 5. `connectivity.rs`: threads, canais (`mpsc`) e processos externos.
//! 6. `config.rs`: `serde` + TOML (serialização com `derive`).
//! 7. `app.rs`: a máquina de estados da aplicação (teclas → mudanças de estado).
//! 8. `ui.rs`: desenho das telas com ratatui (layout, widgets).
//! 9. `tui.rs`: o terminal em si e o loop de eventos.
//!
//! Cada arquivo tem testes no final (`#[cfg(test)] mod tests`), que são ótimos
//! exemplos de uso. Rode `cargo test` e experimente quebrar algo para ver o
//! teste falhar.

// `mod nome;` declara um módulo. O compilador procura o código em
// `src/nome.rs` ou em `src/nome/mod.rs` (caso de `ssh_config`, que é uma pasta
// com submódulos). Sem esta declaração o arquivo simplesmente não é compilado:
// em Rust, a árvore de módulos é explícita, não deduzida dos arquivos.
mod app;
mod backup;
mod config;
mod connectivity;
mod editor;
mod effective;
mod form;
mod ssh_config;
mod tui;
mod ui;

// `use` traz nomes para o escopo atual, para não precisar escrever o caminho
// completo (`app::App`) toda vez. É parecido com `import` de outras linguagens.
use app::App;
use config::AppConfig;
use ssh_config::SshConfig;

/// Função principal. Retornar `anyhow::Result<()>` permite usar o operador `?`
/// aqui dentro: se algo der errado, o erro sobe e o Rust imprime a mensagem
/// (com o contexto adicionado pelo `anyhow`) e sai com código de erro.
///
/// `()` é o "tipo unidade", equivalente a "nada" (como `void`). Então
/// `Result<()>` quer dizer "ou deu certo sem valor de retorno, ou deu erro".
fn main() -> anyhow::Result<()> {
    // `?` no fim de uma expressão que devolve `Result`: se for `Ok(valor)`,
    // extrai o valor; se for `Err(e)`, retorna `Err(e)` da função na hora.
    let app_config = AppConfig::load()?;

    // `&app_config.workdir()` passa uma *referência* (empréstimo) para o
    // `PathBuf` devolvido. A função só precisa ler o caminho, então não faz
    // sentido transferir a posse (ownership) dele.
    let ssh_config = SshConfig::load(&app_config.workdir())?;

    // `let mut`: variáveis em Rust são imutáveis por padrão. Precisamos de
    // `mut` porque `tui::run` vai modificar o estado do app.
    //
    // `with_backups` segue o padrão *builder*: recebe o `App` (por valor),
    // configura e o devolve. Os testes criam o `App` sem chamar este método
    // e, portanto, sem backups num diretório real.
    let mut app = App::new(ssh_config).with_backups(app_config.backups());

    // A última expressão de um bloco, sem `;`, é o valor de retorno. Aqui o
    // `Result` de `tui::run` vira o resultado de `main`.
    tui::run(&mut app)
}
