//! Abrir um arquivo no editor de texto do usuário, já na linha certa.
//!
//! O editor vem das variáveis de ambiente `$VISUAL` e `$EDITOR`, nessa ordem
//! (é a convenção do Unix: `git commit` e `crontab -e` fazem o mesmo). Sem
//! nenhuma das duas, usamos o `vi`, que existe em praticamente todo sistema.
//!
//! O desafio é que **cada editor tem um jeito de receber a linha**:
//!
//! | Editor | Como pular para a linha 12 |
//! |---|---|
//! | vi, vim, nvim, nano, emacs, micro, kak... | `vim +12 arquivo` |
//! | helix, zed, sublime | `hx arquivo:12` |
//! | VS Code / VSCodium | `code -g arquivo:12` |
//!
//! A montagem do comando (`editor_args`) é uma função pura, separada da
//! execução, para poder ser testada sem abrir editor nenhum.

use std::path::Path;
use std::process::Command;

use crate::ssh_config::split_args;

/// Editor configurado pelo usuário, ou `vi`.
fn editor_from_env() -> String {
    // `std::env::var` devolve `Result<String, VarError>`: erro se a variável
    // não existir (ou não for UTF-8). `.ok()` converte para `Option`, e
    // `filter` descarta valores vazios (`EDITOR=` definido, mas sem nada).
    std::env::var("VISUAL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            std::env::var("EDITOR")
                .ok()
                .filter(|v| !v.trim().is_empty())
        })
        .unwrap_or_else(|| "vi".to_string())
}

/// Monta o programa e os argumentos para abrir `file` na linha `line`
/// (contada a partir de 1).
///
/// `editor` pode ter argumentos próprios (`EDITOR="code -w"`) e aspas
/// (`EDITOR="\"/opt/Meu Editor/bin/ed\""`), por isso é separado com o mesmo
/// `split_args` do parser do ssh_config.
///
/// Devolve `None` se `editor` estiver vazio.
pub fn editor_args(editor: &str, file: &Path, line: usize) -> Option<(String, Vec<String>)> {
    let mut parts = split_args(editor);
    if parts.is_empty() {
        return None;
    }
    // `remove(0)` tira o primeiro item (o programa) e devolve ele com posse;
    // `parts` fica só com os argumentos que o usuário configurou.
    let program = parts.remove(0);
    // Para reconhecer o editor, olhamos só o nome do executável, sem a pasta:
    // `/usr/bin/nvim` → `nvim`. `file_name()` devolve `Option<&OsStr>`, que
    // convertemos para texto (com perdas, se não for UTF-8).
    let name = Path::new(&program)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let file = file.display().to_string();

    // `match` sobre `&str` com alternativas (`|`): agrupa os editores pela
    // sintaxe que aceitam.
    match name.as_str() {
        "code" | "code-insiders" | "codium" | "vscodium" => {
            parts.extend(["-g".to_string(), format!("{file}:{line}")]);
        }
        "hx" | "helix" | "zed" | "subl" | "sublime_text" => {
            parts.push(format!("{file}:{line}"));
        }
        // O padrão `+linha arquivo` é o mais comum; editores desconhecidos
        // caem aqui.
        _ => {
            parts.extend([format!("+{line}"), file]);
        }
    }
    Some((program, parts))
}

/// Abre o editor e espera ele fechar. Deve ser chamada com a TUI suspensa
/// (veja `tui::suspended`), porque o editor assume o terminal.
///
/// Editores gráficos (VS Code, por exemplo) só esperam o arquivo ser fechado
/// se receberem a opção certa, como `EDITOR="code -w"`. Sem ela, o comando
/// retorna na hora e a lista é recarregada antes de você salvar; nesse caso,
/// recarregue depois com `r`.
pub fn open(file: &Path, line: usize) -> Result<(), String> {
    let editor = editor_from_env();
    let (program, args) =
        editor_args(&editor, file, line).ok_or_else(|| "nenhum editor configurado".to_string())?;
    let status = Command::new(&program)
        .args(&args)
        .status()
        .map_err(|e| format!("não foi possível executar '{program}': {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("o editor '{program}' terminou com erro ({status})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Atalho: os argumentos como `Vec<&str>`, para comparar com literais.
    fn args(editor: &str) -> (String, Vec<String>) {
        editor_args(editor, Path::new("/home/u/.ssh/config"), 12).unwrap()
    }

    #[test]
    fn terminal_editors_use_plus_line() {
        for editor in ["vim", "nvim", "/usr/bin/nano", "emacs", "vi"] {
            let (_, a) = args(editor);
            assert_eq!(a, vec!["+12", "/home/u/.ssh/config"], "{editor}");
        }
    }

    #[test]
    fn file_colon_line_editors() {
        assert_eq!(args("hx").1, vec!["/home/u/.ssh/config:12"]);
        assert_eq!(
            args("code -w").1,
            vec!["-w", "-g", "/home/u/.ssh/config:12"]
        );
    }

    #[test]
    fn keeps_user_arguments_and_quoted_paths() {
        let (program, a) = args(r#""/opt/Meu Editor/bin/vim" -u NONE"#);
        assert_eq!(program, "/opt/Meu Editor/bin/vim");
        assert_eq!(a, vec!["-u", "NONE", "+12", "/home/u/.ssh/config"]);
    }

    #[test]
    fn empty_editor_is_none() {
        assert!(editor_args("   ", Path::new("x"), 1).is_none());
    }
}
