//! Configuração **efetiva** de um host: o que o ssh vai usar de fato.
//!
//! O bloco `Host web` no arquivo é só parte da história. O ssh também aplica
//! `Host *`, blocos `Match`, outros blocos cujo padrão case com o nome, o
//! `/etc/ssh/ssh_config` e os seus próprios valores padrão. Reproduzir essas
//! regras aqui seria trabalhoso e frágil, mas o próprio ssh resolve tudo:
//!
//! ```text
//! $ ssh -G web
//! user luiz
//! hostname 10.0.0.5
//! port 22
//! ...           (umas 80 linhas, uma opção por linha, chaves em minúsculas)
//! ```
//!
//! Oitenta linhas é demais para o painel, e a maioria é valor padrão. Para
//! separar o que interessa, rodamos o ssh duas vezes:
//!
//! 1. `ssh -G web`: a configuração completa;
//! 2. `ssh -G -F /dev/null web`: a mesma coisa sem arquivo nenhum, ou seja,
//!    só os padrões (a *linha de base*).
//!
//! Comparando as duas, cada opção cai em uma de três categorias:
//!
//! - **do bloco**: a chave aparece no bloco do host;
//! - **herdada**: não está no bloco, mas difere da linha de base (veio de
//!   `Host *`, `Match`, `/etc/ssh/ssh_config`...);
//! - **padrão**: igual à linha de base; só contamos quantas são.
//!
//! A classificação (`classify`) é uma função pura, testada sem rodar o ssh.
//!
//! Atenção: `ssh -G` avalia `Match exec "comando"`, ou seja, executa esses
//! comandos, exatamente como faria ao conectar.

use std::collections::HashSet;
use std::process::{Command, Stdio};

use crate::ssh_config::SshHost;

/// Uma opção da saída do `ssh -G`: (chave em minúsculas, valor).
pub type Opt = (String, String);

/// Resultado já classificado, pronto para desenhar.
#[derive(Debug, Default, PartialEq)]
pub struct EffectiveConfig {
    /// Opções cuja chave está no bloco do host.
    pub own: Vec<Opt>,
    /// Opções que vieram de outro lugar e mudam o comportamento padrão.
    pub inherited: Vec<Opt>,
    /// Quantas opções estão no valor padrão (não são mostradas).
    pub defaults: usize,
}

/// Converte a saída do `ssh -G` em pares (chave, valor).
///
/// Cada linha é `chave valor`; o valor pode ter espaços (`localforward 8080
/// [db]:80`), então dividimos só no **primeiro** espaço, com `split_once`.
/// Chaves com vários valores (como `identityfile`) aparecem em várias linhas,
/// e mantemos todas.
pub fn parse(output: &str) -> Vec<Opt> {
    output
        .lines()
        .filter_map(|line| {
            // `split_once` devolve `Option<(&str, &str)>`. Linhas sem espaço
            // (que não deveriam existir) viram `None` e são descartadas pelo
            // `filter_map`.
            let (key, value) = line.split_once(' ')?;
            Some((key.to_string(), value.to_string()))
        })
        // A linha `host <nome>` só repete o nome que já está na tela.
        .filter(|(key, _)| key != "host")
        .collect()
}

/// Separa `effective` em opções do bloco, herdadas e padrão.
///
/// - `baseline`: a saída de `ssh -G -F /dev/null` (só os padrões).
/// - `own_keys`: as chaves que aparecem no bloco do host, em minúsculas
///   (o ssh não diferencia maiúsculas nas chaves; a saída do `-G` usa
///   minúsculas).
pub fn classify(
    effective: Vec<Opt>,
    baseline: &[Opt],
    own_keys: &HashSet<String>,
) -> EffectiveConfig {
    // Um `HashSet` de pares *emprestados* (`(&str, &str)`): perguntar "este
    // par está na linha de base?" passa a custar O(1), em vez de percorrer a
    // lista toda a cada opção. Os `&str` apontam para dentro de `baseline`,
    // que vive mais que o conjunto, então não é preciso copiar nada.
    let base: HashSet<(&str, &str)> = baseline
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();

    let mut result = EffectiveConfig::default();
    // `into_iter()` consome `effective`: cada `Opt` é *movido* para uma das
    // listas do resultado, sem cópia.
    for opt in effective {
        if own_keys.contains(&opt.0) {
            result.own.push(opt);
        } else if base.contains(&(opt.0.as_str(), opt.1.as_str())) {
            result.defaults += 1;
        } else {
            result.inherited.push(opt);
        }
    }
    result
}

/// Roda `ssh -G` com os argumentos dados e devolve a saída como texto.
fn ssh_g(args: &[&str]) -> Result<String, String> {
    let output = Command::new("ssh")
        .arg("-G")
        .args(args)
        // A TUI está em raw mode e o ssh não deve ler nada do terminal.
        // `Stdio::null()` entrega a ele uma entrada vazia.
        .stdin(Stdio::null())
        // `.output()` (diferente de `.status()`) captura stdout e stderr em
        // memória em vez de mostrá-los no terminal, e espera o fim.
        .output()
        .map_err(|e| format!("não foi possível executar ssh: {e}"))?;
    if !output.status.success() {
        // `from_utf8_lossy` troca bytes inválidos por "�" em vez de falhar.
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("ssh -G falhou: {}", stderr.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Carrega e classifica a configuração efetiva de `host`.
///
/// Usa os mesmos arquivos que `ssh <host>` (é o que o Enter executa), por isso
/// não passamos `-F`: se o workdir não for o `~/.ssh`, a configuração
/// mostrada é a que o ssh de fato vai usar, e não a do workdir.
pub fn load(host: &SshHost) -> Result<EffectiveConfig, String> {
    let name = host.name();
    let effective = parse(&ssh_g(&[name])?);
    let baseline = parse(&ssh_g(&["-F", "/dev/null", name])?);
    let own_keys: HashSet<String> = host
        .directives
        .iter()
        .map(|d| d.key.to_lowercase())
        .collect();
    Ok(classify(effective, &baseline, &own_keys))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(pairs: &[(&str, &str)]) -> Vec<Opt> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn parse_splits_on_first_space_and_skips_host() {
        let parsed = parse("host web\nuser luiz\nlocalforward 8080 [db]:80\n");
        assert_eq!(
            parsed,
            opts(&[("user", "luiz"), ("localforward", "8080 [db]:80")])
        );
    }

    #[test]
    fn classify_separates_own_inherited_and_defaults() {
        let effective = opts(&[
            ("hostname", "10.0.0.5"),     // do bloco
            ("user", "deploy"),           // herdado (Host *)
            ("port", "22"),               // padrão
            ("identityfile", "~/.ssh/a"), // do bloco
            ("identityfile", "~/.ssh/b"), // do bloco (mesma chave)
            ("forwardagent", "yes"),      // herdado
        ]);
        let baseline = opts(&[
            ("hostname", "web"),
            ("user", "luiz"),
            ("port", "22"),
            ("forwardagent", "no"),
        ]);
        let own: HashSet<String> = ["hostname", "identityfile"].map(String::from).into();
        let result = classify(effective, &baseline, &own);
        assert_eq!(
            result.own,
            opts(&[
                ("hostname", "10.0.0.5"),
                ("identityfile", "~/.ssh/a"),
                ("identityfile", "~/.ssh/b"),
            ])
        );
        assert_eq!(
            result.inherited,
            opts(&[("user", "deploy"), ("forwardagent", "yes")])
        );
        assert_eq!(result.defaults, 1);
    }
}
