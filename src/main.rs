mod app;
mod config;
mod connectivity;
mod form;
mod ssh_config;
mod tui;
mod ui;

use app::App;
use config::AppConfig;
use ssh_config::SshConfig;

fn main() -> anyhow::Result<()> {
    let app_config = AppConfig::load()?;
    let ssh_config = SshConfig::load(&app_config.workdir())?;
    let mut app = App::new(ssh_config);
    tui::run(&mut app)
}
