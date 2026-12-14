//! Formulário de host: definição dos campos, edição e validação.
//!
//! O formulário é uma estrutura de dados simples, sem nada de terminal: um
//! array de textos e o índice do campo em edição. Quem desenha é o `ui.rs`, e
//! quem trata as teclas é o `app.rs`. Essa separação permite testar a
//! validação sem abrir uma TUI.

// `crate::` é o caminho absoluto a partir da raiz do crate (o `main.rs`).
use crate::ssh_config::{split_args, HostSpec, SshHost};

/// Descrição de um campo. Todos os campos usam `&'static str` porque os
/// valores são literais fixos no código (veja `FIELDS`).
pub struct Field {
    pub label: &'static str,
    /// Diretiva gravada no ssh_config (`None` para Pasta e Host).
    pub key: Option<&'static str>,
    /// Aceita vários valores separados por vírgula (uma linha por valor).
    pub multi: bool,
    pub hint: &'static str,
}

/// Índices dos campos especiais. Usar constantes com nome em vez de números
/// soltos ("números mágicos") deixa o código legível e evita erros.
pub const FOLDER: usize = 0;
pub const HOST: usize = 1;
const PORT: usize = 4;

/// A tabela de campos. Um array de tamanho fixo (`[Field; 8]`) declarado como
/// `const`: existe em tempo de compilação, sem alocação nenhuma.
///
/// Adicionar um campo novo é só acrescentar uma linha aqui (e ajustar o `8`):
/// o desenho, a validação e a gravação percorrem esta tabela. Se o tamanho
/// não bater com o número de itens, o compilador acusa o erro.
pub const FIELDS: [Field; 8] = [
    Field {
        label: "Pasta",
        key: None,
        multi: false,
        hint: "vazio = config principal",
    },
    Field {
        label: "Host",
        key: None,
        multi: false,
        hint: "nome e aliases, separados por espaço",
    },
    Field {
        label: "HostName",
        key: Some("HostName"),
        multi: false,
        hint: "",
    },
    Field {
        label: "User",
        key: Some("User"),
        multi: false,
        hint: "",
    },
    Field {
        label: "Port",
        key: Some("Port"),
        multi: false,
        hint: "",
    },
    Field {
        label: "IdentityFile",
        key: Some("IdentityFile"),
        multi: true,
        hint: "vários: separe por vírgula",
    },
    Field {
        label: "ProxyJump",
        key: Some("ProxyJump"),
        multi: false,
        hint: "",
    },
    Field {
        label: "LocalForward",
        key: Some("LocalForward"),
        multi: true,
        hint: "ex.: 8080 localhost:80, 9090 db:5432",
    },
];

/// Estado do formulário.
///
/// `Default` derivado: `HostForm::default()` cria todos os campos com o valor
/// padrão do tipo (`String` vazia, `0`).
#[derive(Debug, Clone, Default)]
pub struct HostForm {
    /// Um texto por campo, na mesma ordem de `FIELDS`. O tamanho do array é
    /// calculado a partir de `FIELDS.len()`, uma expressão constante; assim
    /// os dois nunca ficam fora de sincronia.
    pub values: [String; FIELDS.len()],
    /// Índice do campo em edição.
    pub current: usize,
}

impl HostForm {
    /// Formulário vazio, já com a pasta preenchida e o foco no campo Host.
    pub fn new_in_folder(folder: String) -> Self {
        // Criamos o padrão e depois ajustamos. Por isso o `let mut`.
        let mut form = Self::default();
        form.values[FOLDER] = folder;
        form.current = HOST;
        form
    }

    /// Formulário preenchido com os dados de um host existente.
    pub fn from_host(host: &SshHost, folder: String) -> Self {
        let mut form = Self::default();
        form.values[FOLDER] = folder;
        form.values[HOST] = host
            .names
            .iter()
            // Nomes com espaço voltam entre aspas, para sobreviver à ida e
            // volta pelo `split_args`.
            .map(|n| {
                if n.contains(char::is_whitespace) {
                    format!("\"{n}\"")
                } else {
                    n.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        // `.iter().enumerate()` dá `(índice, &Field)`.
        for (i, field) in FIELDS.iter().enumerate() {
            // Só os campos com `key` correspondem a diretivas.
            if let Some(key) = field.key {
                // As duas ramificações do `if` precisam ter o mesmo tipo
                // (`Vec<&str>`). `Option::into_iter()` gera 0 ou 1 item, o que
                // permite tratar "um valor opcional" como uma lista.
                let values: Vec<&str> = if field.multi {
                    host.get_all(key).collect()
                } else {
                    host.get(key).into_iter().collect()
                };
                form.values[i] = values.join(", ");
            }
        }
        form.current = HOST;
        form
    }

    /// Texto do campo em edição.
    pub fn current_value(&self) -> &str {
        // `&self.values[i]` é `&String`; o retorno `&str` funciona por *deref
        // coercion*: o compilador converte `&String` em `&str` sozinho.
        &self.values[self.current]
    }

    /// `&mut self`: o método altera o formulário.
    pub fn push_char(&mut self, c: char) {
        self.values[self.current].push(c);
    }

    pub fn pop_char(&mut self) {
        // `pop` remove o último *caractere* (não byte), então acentos
        // funcionam. Devolve `Option<char>`, que ignoramos aqui.
        self.values[self.current].pop();
    }

    pub fn clear_field(&mut self) {
        self.values[self.current].clear();
    }

    /// Próximo campo, voltando ao primeiro depois do último. `%` é o resto
    /// da divisão.
    pub fn next_field(&mut self) {
        self.current = (self.current + 1) % FIELDS.len();
    }

    /// Campo anterior. Somamos `FIELDS.len()` antes de subtrair 1 porque
    /// `usize` não pode ser negativo: `0 - 1` causaria pânico (em debug) ou
    /// daria a volta para um número gigante (em release).
    pub fn prev_field(&mut self) {
        self.current = (self.current + FIELDS.len() - 1) % FIELDS.len();
    }

    pub fn folder(&self) -> &str {
        self.values[FOLDER].trim()
    }

    pub fn names(&self) -> Vec<String> {
        split_args(&self.values[HOST])
    }

    /// Valida os campos (exceto regras que dependem dos outros hosts).
    ///
    /// Devolver `Result<(), String>` é o jeito idiomático de dizer "ou está
    /// tudo certo, ou aqui está a mensagem do problema". Quem chama pode usar
    /// `?` para repassar o erro.
    pub fn validate(&self) -> Result<(), String> {
        let names = self.names();
        if names.is_empty() {
            // `.into()` converte o `&str` literal em `String`, o tipo de erro
            // declarado no retorno.
            return Err("Host é obrigatório".into());
        }
        if let Some(bad) = names
            .iter()
            .find(|n| n.contains(['*', '?', '#']) || n.starts_with('!'))
        {
            return Err(format!(
                "nome inválido: {bad} (padrões não são editáveis aqui)"
            ));
        }
        let port = self.values[PORT].trim();
        // `parse::<u16>()` com turbofish, porque aqui não há um tipo de
        // destino de onde deduzir. `is_ok_and` testa o valor dentro do `Ok`.
        if !port.is_empty() && !port.parse::<u16>().is_ok_and(|p| p > 0) {
            return Err(format!("porta inválida: {port}"));
        }
        // Quebras de linha corromperiam o arquivo (cada linha é uma diretiva).
        if let Some((i, _)) = self
            .values
            .iter()
            .enumerate()
            .find(|(_, v)| v.contains(['\n', '\r']))
        {
            return Err(format!("{} não pode ter quebra de linha", FIELDS[i].label));
        }
        Ok(())
    }

    /// Valida o campo Pasta quando ele aponta para um arquivo novo.
    ///
    /// Impede caminhos absolutos e `..`, que poderiam fazer o app gravar fora
    /// do workdir.
    pub fn validate_folder(&self) -> Result<(), String> {
        let folder = self.folder();
        if folder.starts_with('/')
            || folder.starts_with('~')
            || folder.split('/').any(|p| p == "..")
        {
            return Err("Pasta deve ser relativa ao workdir, sem '..'".into());
        }
        Ok(())
    }

    /// Converte o formulário na especificação usada pelo módulo de escrita.
    pub fn spec(&self) -> HostSpec {
        let fields = FIELDS
            .iter()
            // `zip` caminha por dois iteradores em paralelo, gerando pares
            // `(&Field, &String)`.
            .zip(&self.values)
            .filter_map(|(field, value)| {
                // `?` também funciona com `Option` dentro de uma closure que
                // devolve `Option`: se `field.key` for `None`, a closure
                // devolve `None` e o `filter_map` descarta o item.
                let key = field.key?;
                let value = value.trim();
                let values = if field.multi {
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .map(String::from)
                        .collect()
                } else if value.is_empty() {
                    vec![]
                } else {
                    vec![value.to_string()]
                };
                Some((key, values))
            })
            .collect();
        HostSpec {
            names: self.names(),
            fields,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Monta um formulário a partir de pares (índice, valor).
    fn form(values: &[(usize, &str)]) -> HostForm {
        let mut f = HostForm::default();
        // O padrão `(i, v)` aplicado a `&(usize, &str)` liga `i` e `v` como
        // referências (*match ergonomics*), por isso o `*i` para obter o número.
        for (i, v) in values {
            f.values[*i] = v.to_string();
        }
        f
    }

    #[test]
    fn validates_required_host_and_port() {
        assert!(form(&[]).validate().is_err());
        assert!(form(&[(HOST, "a")]).validate().is_ok());
        assert!(form(&[(HOST, "a"), (PORT, "abc")]).validate().is_err());
        assert!(form(&[(HOST, "a"), (PORT, "0")]).validate().is_err());
        assert!(form(&[(HOST, "a"), (PORT, "2222")]).validate().is_ok());
        assert!(form(&[(HOST, "*")]).validate().is_err());
    }

    #[test]
    fn validates_folder() {
        assert!(form(&[(FOLDER, "../x")]).validate_folder().is_err());
        assert!(form(&[(FOLDER, "/etc")]).validate_folder().is_err());
        assert!(form(&[(FOLDER, "work/prod")]).validate_folder().is_ok());
        assert!(form(&[]).validate_folder().is_ok());
    }

    #[test]
    fn spec_splits_multi_value_fields() {
        // 7 = LocalForward, 3 = User (veja a ordem em `FIELDS`).
        let spec = form(&[(HOST, "a b"), (7, "1 x:1, 2 y:2,"), (3, "  ")]).spec();
        assert_eq!(spec.names, vec!["a", "b"]);
        let get = |k: &str| {
            spec.fields
                .iter()
                .find(|(key, _)| *key == k)
                .unwrap()
                .1
                .clone()
        };
        assert_eq!(get("LocalForward"), vec!["1 x:1", "2 y:2"]);
        assert!(get("User").is_empty());
    }
}
