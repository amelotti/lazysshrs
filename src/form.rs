use crate::ssh_config::{split_args, HostSpec, SshHost};

pub struct Field {
    pub label: &'static str,
    /// Diretiva gravada no ssh_config (`None` para Pasta e Host).
    pub key: Option<&'static str>,
    /// Aceita vários valores separados por vírgula (uma linha por valor).
    pub multi: bool,
    pub hint: &'static str,
}

pub const FOLDER: usize = 0;
pub const HOST: usize = 1;
const PORT: usize = 4;

pub const FIELDS: [Field; 8] = [
    Field { label: "Pasta", key: None, multi: false, hint: "vazio = config principal" },
    Field { label: "Host", key: None, multi: false, hint: "nome e aliases, separados por espaço" },
    Field { label: "HostName", key: Some("HostName"), multi: false, hint: "" },
    Field { label: "User", key: Some("User"), multi: false, hint: "" },
    Field { label: "Port", key: Some("Port"), multi: false, hint: "" },
    Field { label: "IdentityFile", key: Some("IdentityFile"), multi: true, hint: "vários: separe por vírgula" },
    Field { label: "ProxyJump", key: Some("ProxyJump"), multi: false, hint: "" },
    Field { label: "LocalForward", key: Some("LocalForward"), multi: true, hint: "ex.: 8080 localhost:80, 9090 db:5432" },
];

#[derive(Debug, Clone, Default)]
pub struct HostForm {
    pub values: [String; FIELDS.len()],
    pub current: usize,
}

impl HostForm {
    pub fn new_in_folder(folder: String) -> Self {
        let mut form = Self::default();
        form.values[FOLDER] = folder;
        form.current = HOST;
        form
    }

    pub fn from_host(host: &SshHost, folder: String) -> Self {
        let mut form = Self::default();
        form.values[FOLDER] = folder;
        form.values[HOST] = host
            .names
            .iter()
            .map(|n| if n.contains(char::is_whitespace) { format!("\"{n}\"") } else { n.clone() })
            .collect::<Vec<_>>()
            .join(" ");
        for (i, field) in FIELDS.iter().enumerate() {
            if let Some(key) = field.key {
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

    pub fn current_value(&self) -> &str {
        &self.values[self.current]
    }

    pub fn push_char(&mut self, c: char) {
        self.values[self.current].push(c);
    }

    pub fn pop_char(&mut self) {
        self.values[self.current].pop();
    }

    pub fn clear_field(&mut self) {
        self.values[self.current].clear();
    }

    pub fn next_field(&mut self) {
        self.current = (self.current + 1) % FIELDS.len();
    }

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
    pub fn validate(&self) -> Result<(), String> {
        let names = self.names();
        if names.is_empty() {
            return Err("Host é obrigatório".into());
        }
        if let Some(bad) = names.iter().find(|n| n.contains(['*', '?', '#']) || n.starts_with('!')) {
            return Err(format!("nome inválido: {bad} (padrões não são editáveis aqui)"));
        }
        let port = self.values[PORT].trim();
        if !port.is_empty() && !port.parse::<u16>().is_ok_and(|p| p > 0) {
            return Err(format!("porta inválida: {port}"));
        }
        if let Some((i, _)) = self.values.iter().enumerate().find(|(_, v)| v.contains(['\n', '\r'])) {
            return Err(format!("{} não pode ter quebra de linha", FIELDS[i].label));
        }
        Ok(())
    }

    /// Valida o campo Pasta quando ele aponta para um arquivo novo.
    pub fn validate_folder(&self) -> Result<(), String> {
        let folder = self.folder();
        if folder.starts_with('/') || folder.starts_with('~') || folder.split('/').any(|p| p == "..") {
            return Err("Pasta deve ser relativa ao workdir, sem '..'".into());
        }
        Ok(())
    }

    pub fn spec(&self) -> HostSpec {
        let fields = FIELDS
            .iter()
            .zip(&self.values)
            .filter_map(|(field, value)| {
                let key = field.key?;
                let value = value.trim();
                let values = if field.multi {
                    value.split(',').map(str::trim).filter(|v| !v.is_empty()).map(String::from).collect()
                } else if value.is_empty() {
                    vec![]
                } else {
                    vec![value.to_string()]
                };
                Some((key, values))
            })
            .collect();
        HostSpec { names: self.names(), fields }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(values: &[(usize, &str)]) -> HostForm {
        let mut f = HostForm::default();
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
        let spec = form(&[(HOST, "a b"), (7, "1 x:1, 2 y:2,"), (3, "  ")]).spec();
        assert_eq!(spec.names, vec!["a", "b"]);
        let get = |k: &str| spec.fields.iter().find(|(key, _)| *key == k).unwrap().1.clone();
        assert_eq!(get("LocalForward"), vec!["1 x:1", "2 y:2"]);
        assert!(get("User").is_empty());
    }
}
