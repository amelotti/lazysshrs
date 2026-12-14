//! Backups automáticos dos arquivos antes de qualquer escrita.
//!
//! Cada arquivo tem uma pasta própria dentro do diretório de backups, que
//! espelha o caminho dele em relação ao workdir. Dentro dela, cada versão é um
//! arquivo com a data e a hora no nome:
//!
//! ```text
//! ~/.local/state/lazysshrs/backups/
//! ├── config/                         ← versões de ~/.ssh/config
//! │   ├── 2026-12-14_10-30-05.123
//! │   └── 2026-12-14_11-02-41.870
//! └── work/config/                    ← versões de ~/.ssh/work/config
//!     └── 2026-12-14_10-31-12.004
//! ```
//!
//! ## Por que fora do `~/.ssh`
//!
//! Um backup ao lado do original (`config.bak`) parece mais simples, mas um
//! `Include conf.d/*` no ssh_config passaria a ler também os backups, e os
//! hosts apareceriam em dobro. Por isso os backups ficam no diretório de
//! "estado" do usuário, definido pelo padrão XDG.
//!
//! ## Rotação
//!
//! O nome de cada versão começa pela data no formato ano-mês-dia-hora, que
//! tem uma propriedade útil: **a ordem alfabética é a ordem cronológica**.
//! Para apagar as mais antigas, basta ordenar os nomes e remover os primeiros.

use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};

/// Política de backup: onde guardar e quantas versões manter por arquivo.
///
/// Os campos são privados: quem está fora do módulo só cria a política com
/// `Backups::new` e consulta com os métodos. Assim nenhum código externo
/// consegue montar uma política inconsistente.
#[derive(Debug, Clone)]
pub struct Backups {
    dir: PathBuf,
    keep: usize,
}

impl Backups {
    /// `keep = 0` desliga os backups.
    pub fn new(dir: PathBuf, keep: usize) -> Self {
        Self { dir, keep }
    }

    /// Diretório padrão: `$XDG_STATE_HOME/lazysshrs/backups`, ou
    /// `~/.local/state/lazysshrs/backups` quando a variável não está definida.
    pub fn default_dir() -> Option<PathBuf> {
        // `std::env::var_os` lê uma variável de ambiente como `OsString`
        // (texto do sistema operacional, que pode não ser UTF-8). Devolve
        // `None` se ela não existir.
        let state = match std::env::var_os("XDG_STATE_HOME") {
            // A especificação XDG manda ignorar valores relativos.
            Some(dir) if Path::new(&dir).is_absolute() => PathBuf::from(dir),
            _ => home::home_dir()?.join(".local").join("state"),
        };
        Some(state.join("lazysshrs").join("backups"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Copia `file` para o diretório de backups, se ele existir, e apaga as
    /// versões mais antigas além do limite. Devolve o caminho do backup
    /// criado, ou `None` se não havia o que copiar (ou se está desligado).
    pub fn save(&self, workdir: &Path, file: &Path) -> Result<Option<PathBuf>> {
        if self.keep == 0 || !file.is_file() {
            return Ok(None);
        }
        let folder = self.dir.join(relative_name(workdir, file));
        fs::create_dir_all(&folder).with_context(|| format!("criando {}", folder.display()))?;

        // `chrono::Local::now()` é a data e hora locais; `format` usa a mesma
        // notação do `strftime` do C. `%.3f` acrescenta os milissegundos.
        let stamp = chrono::Local::now()
            .format("%Y-%m-%d_%H-%M-%S%.3f")
            .to_string();
        let target = unique_path(&folder, &stamp);
        // `fs::copy` copia o conteúdo e as permissões. Se `file` for um link
        // simbólico, copia o arquivo para o qual ele aponta, que é o que
        // queremos guardar.
        fs::copy(file, &target)
            .with_context(|| format!("copiando {} para {}", file.display(), target.display()))?;

        self.rotate(&folder)?;
        Ok(Some(target))
    }

    /// Mantém só as `keep` versões mais recentes da pasta.
    fn rotate(&self, folder: &Path) -> Result<()> {
        // `read_dir` devolve um iterador de `Result<DirEntry>`: cada entrada
        // pode falhar individualmente. `filter_map(Result::ok)` ignora as que
        // falharam, e `path()` dá o caminho completo de cada uma.
        let mut versions: Vec<PathBuf> = fs::read_dir(folder)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        // Ordem alfabética = ordem cronológica (veja o topo do arquivo).
        versions.sort();
        // `saturating_sub`: se houver menos versões que o limite, dá 0 e o
        // laço não apaga nada.
        let excess = versions.len().saturating_sub(self.keep);
        // `&versions[..excess]`: fatia com as `excess` primeiras, as mais antigas.
        for old in &versions[..excess] {
            fs::remove_file(old).with_context(|| format!("apagando {}", old.display()))?;
        }
        Ok(())
    }
}

/// Caminho relativo usado para a pasta de backups de um arquivo.
///
/// - Dentro do workdir: o caminho relativo (`work/config`).
/// - Fora dele: o caminho absoluto sem a raiz, dentro de `_externos`
///   (`/etc/ssh/ssh_config` vira `_externos/etc/ssh/ssh_config`).
fn relative_name(workdir: &Path, file: &Path) -> PathBuf {
    let workdir = crate::ssh_config::canonical(workdir);
    let file = crate::ssh_config::canonical(file);
    match file.strip_prefix(&workdir) {
        Ok(rel) => rel.to_path_buf(),
        // `components()` quebra o caminho em partes. Filtrar só as partes
        // "normais" remove a raiz (`/`) e qualquer `..`, garantindo que o
        // resultado fique *dentro* do diretório de backups.
        Err(_) => Path::new("_externos").join(
            file.components()
                .filter(|c| matches!(c, Component::Normal(_)))
                .collect::<PathBuf>(),
        ),
    }
}

/// Nome para uma versão nova: `stamp`, ou `stamp-001`, `stamp-002`... se já
/// houver versões com o mesmo carimbo (cópias no mesmo milissegundo).
///
/// O sufixo é sempre **maior que o maior existente**, nunca o primeiro nome
/// livre. A diferença importa: a rotação pode ter apagado justamente `stamp`
/// (a mais antiga); reaproveitar esse nome faria a versão nova ser ordenada
/// como a mais antiga e apagada na rotação seguinte. Os três dígitos mantêm a
/// ordem alfabética igual à numérica (`-002` < `-010`; sem o zero à
/// esquerda, `-10` viria antes de `-2`).
fn unique_path(folder: &Path, stamp: &str) -> PathBuf {
    // `read_dir(...).into_iter().flatten()`: se a pasta não puder ser lida, o
    // `Result` vira um iterador vazio em vez de um erro.
    let highest = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        // `into_string` converte o nome (`OsString`) em `String`, se for UTF-8.
        .filter_map(|e| e.file_name().into_string().ok())
        // Para cada nome com este carimbo: 0 para `stamp`, N para `stamp-N`.
        // O `?` dentro da closure descarta (com `None`) os que não casam.
        .filter_map(|name| {
            let rest = name.strip_prefix(stamp)?;
            if rest.is_empty() {
                Some(0)
            } else {
                rest.strip_prefix('-')?.parse::<u32>().ok()
            }
        })
        .max();
    match highest {
        None => folder.join(stamp),
        // `{:03}`: número com pelo menos 3 dígitos, completado com zeros.
        Some(n) => folder.join(format!("{stamp}-{:03}", n + 1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// Cria um workdir com um arquivo e uma política de backup, ambos em
    /// pastas temporárias.
    fn setup(keep: usize) -> (TempDir, TempDir, Backups) {
        let work = TempDir::new().unwrap();
        let store = TempDir::new().unwrap();
        fs::create_dir_all(work.path().join("w")).unwrap();
        fs::write(work.path().join("w/config"), "Host a\n").unwrap();
        let backups = Backups::new(store.path().to_path_buf(), keep);
        (work, store, backups)
    }

    fn versions(dir: &Path) -> Vec<PathBuf> {
        let mut v: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn copies_file_into_mirrored_folder() {
        let (work, store, backups) = setup(5);
        let saved = backups
            .save(work.path(), &work.path().join("w/config"))
            .unwrap()
            .unwrap();
        assert!(saved.starts_with(store.path().join("w/config")));
        assert_eq!(fs::read_to_string(saved).unwrap(), "Host a\n");
    }

    #[test]
    fn keeps_only_the_newest_versions() {
        let (work, store, backups) = setup(3);
        let file = work.path().join("w/config");
        for i in 0..5 {
            fs::write(&file, format!("versão {i}\n")).unwrap();
            backups.save(work.path(), &file).unwrap();
        }
        let kept = versions(&store.path().join("w/config"));
        assert_eq!(kept.len(), 3);
        // As três que sobraram são as últimas: 2, 3 e 4, nessa ordem.
        let contents: Vec<String> = kept
            .iter()
            .map(|p| fs::read_to_string(p).unwrap())
            .collect();
        assert_eq!(contents, vec!["versão 2\n", "versão 3\n", "versão 4\n"]);
    }

    #[test]
    fn same_millisecond_never_reuses_a_rotated_name() {
        // Regressão: com o "primeiro nome livre", a versão nova reaproveitava
        // o nome da mais antiga (apagada pela rotação) e era apagada em seguida.
        let folder = TempDir::new().unwrap();
        for name in ["T-001", "T-002", "T-003"] {
            fs::write(folder.path().join(name), "").unwrap();
        }
        assert_eq!(unique_path(folder.path(), "T"), folder.path().join("T-004"));
        assert_eq!(unique_path(folder.path(), "U"), folder.path().join("U"));
    }

    #[test]
    fn disabled_or_missing_file_does_nothing() {
        let (work, store, backups) = setup(0);
        assert!(backups
            .save(work.path(), &work.path().join("w/config"))
            .unwrap()
            .is_none());
        let (work2, _store2, backups2) = setup(5);
        assert!(backups2
            .save(work2.path(), &work2.path().join("nao-existe"))
            .unwrap()
            .is_none());
        assert!(versions(store.path()).is_empty());
    }

    #[test]
    fn files_outside_workdir_stay_inside_backup_dir() {
        let (work, store, backups) = setup(5);
        let outside = TempDir::new().unwrap();
        let file = outside.path().join("extra.conf");
        fs::write(&file, "Host x\n").unwrap();
        let saved = backups.save(work.path(), &file).unwrap().unwrap();
        assert!(saved.starts_with(store.path().join("_externos")));
    }
}
