# LazySshRs

Um gerenciador de configuração SSH em Rust com interface TUI (Terminal User Interface).

## Sobre o Projeto

Este projeto foi inspirado na ferramenta [lazyssh](https://github.com/Adembc/lazyssh) e foi desenvolvido como um projeto de estudo da linguagem Rust, explorando conceitos como:

- Desenvolvimento de interfaces TUI com `ratatui`
- Gerenciamento de arquivos e configurações
- Parsing de arquivos SSH config
- Execução de processos externos
- Arquitetura modular em Rust

## Funcionalidades

### 🔍 Visualização e navegação
- Lê `~/.ssh/config` e segue `Include` (caminhos relativos, `~`, absolutos e globs como `conf.d/*.conf`), com proteção contra inclusão circular
- Hosts agrupados pelo arquivo de origem
- `Tab` alterna o painel de detalhes entre o bloco do arquivo e a **configuração efetiva** (`ssh -G`): o que o ssh vai usar de fato, separando as opções do bloco, as herdadas (`Host *`, `Match`, `/etc/ssh/ssh_config`) e quantas estão no valor padrão
- Depois de salvar, excluir, recarregar ou fechar o editor, uma mensagem no rodapé confirma a ação (e mostra o nome do backup criado) por alguns segundos
- Aceita `Chave Valor`, `Chave=Valor`, tabs e nomes entre aspas
- Hosts só de padrões (`Host *`, `Host *.lan`) e blocos `Match` ficam fora da lista
- Painel de detalhes com todas as diretivas, na ordem do arquivo, e o arquivo:linha de origem

### 🔌 Conectividade
- `Enter` conecta com `ssh <host>`; ao sair, volta para a TUI
- Se o ssh falhar (código 255), a mensagem dele fica visível até você pressionar Enter
- `p` testa a porta TCP em segundo plano (usa `HostName` ou o próprio nome e a porta 22 quando não houver `Port`)

### 📝 Gerenciamento de hosts
- `a` adiciona, `e` edita, `d` exclui, sempre com uma tela de revisão que mostra o texto exato a ser gravado
- Campos: Pasta, Host (nome + aliases), HostName, User, Port, IdentityFile, ProxyJump e LocalForward (IdentityFile e LocalForward aceitam vários valores separados por vírgula)
- A edição troca só as diretivas do formulário e preserva comentários e qualquer outra diretiva do bloco
- Mudar a Pasta move o host para `<workdir>/<pasta>/config`; Pasta vazia é o config principal
- Arquivos novos ganham um `Include` no topo do config principal
- Antes de gravar, confere se o arquivo não mudou desde a leitura; se mudou, pede para recarregar (`r`)
- Valida porta, nomes duplicados e caminhos de pasta
- `E` abre o arquivo do host no seu editor (`$VISUAL`, `$EDITOR` ou `vi`), já na linha do host; ao fechar, a lista é recarregada. Serve para qualquer diretiva que o formulário não cobre
  - vim, nvim, nano, emacs e similares recebem `+linha`; helix, zed e sublime, `arquivo:linha`; VS Code, `-g arquivo:linha`
  - editores gráficos precisam esperar o arquivo fechar (ex.: `EDITOR="code -w"`); sem isso, recarregue com `r` depois de salvar

### 💾 Backups
- Antes de qualquer gravação (formulário, exclusão ou abertura no editor), cada arquivo afetado é copiado para `~/.local/state/lazysshrs/backups/` (ou `$XDG_STATE_HOME/lazysshrs/backups/`)
- A pasta espelha o caminho do arquivo, e cada versão tem data e hora no nome: `backups/work/config/2026-12-14_10-30-05.123`
- Ficam as 20 versões mais recentes de cada arquivo (configurável; `0` desliga)
- Se o backup falhar, nada é gravado
- Os backups ficam fora do `~/.ssh` de propósito: um `Include conf.d/*` leria cópias deixadas ao lado dos originais
- Para restaurar, copie a versão desejada de volta, por exemplo: `cp ~/.local/state/lazysshrs/backups/config/<versão> ~/.ssh/config`

### 🔎 Busca
- `/` abre a busca fuzzy por nome, alias, HostName e User, ordenada por relevância

### ⚙️ Configuração
- Arquivo `~/.config/lazysshrs` (TOML), criado na primeira execução:
  ```toml
  workdir = "~/.ssh"
  backup_keep = 20    # versões de backup por arquivo; 0 desliga
  ```

## Como usar

### Instalação
```bash
git clone <repository-url>
cd lazysshrs
cargo build --release
```

### Execução
```bash
cargo run
```

### Testes
```bash
cargo test
```

### Controles

| Tela | Tecla | Ação |
|---|---|---|
| Lista | `↑↓` / `j k` | navegar (`PgUp PgDn Home End g G`) |
| | `Enter` | conectar |
| | `/` | buscar |
| | `a` / `e` / `d` | adicionar / editar / excluir |
| | `E` | abrir o arquivo do host no `$EDITOR` |
| | `Tab` | detalhes: arquivo ⇄ configuração efetiva |
| | `p` | testar porta TCP |
| | `r` | recarregar arquivos |
| | `?` | ajuda |
| | `q` / `Ctrl+C` | sair |
| Busca | digitar, `↑↓`, `Enter`, `Esc` | filtrar, navegar, selecionar, cancelar |
| Formulário | `Tab`/`Shift+Tab`/`↑↓` | trocar de campo |
| | `Ctrl+U` | limpar campo |
| | `Enter` / `Esc` | revisar / cancelar |
| Revisão | `Enter`/`y` · `Esc`/`n` | gravar · voltar |

### Limitações conhecidas
- `Include` com recuo dentro de um bloco `Host` é tratado como diretiva do host e não é seguido; sem recuo, é tratado como de nível superior
- Diretivas depois de um `Include` sem recuo, ainda no mesmo bloco, não aparecem no host
- Arquivos com CRLF são regravados com LF
- O `ssh` (no `Enter` e no `ssh -G`) sempre lê `~/.ssh/config`; com outro workdir, o painel efetivo mostra um aviso
- `ssh -G` executa os comandos de `Match exec`, como o ssh faria ao conectar

## Estudo

Este projeto também é material de estudo de Rust. O guia em
[`docs/estudo/`](docs/estudo/README.md) usa o próprio código para ensinar a
linguagem (ownership, enums, traits, iteradores, erros), estruturas de dados,
algoritmos (parsing, DFS em grafos, busca fuzzy) e a arquitetura de uma TUI,
e termina com exercícios graduados.

## Estrutura do Projeto

```
src/
├── main.rs             # Ponto de entrada
├── config.rs           # Configuração da aplicação (~/.config/lazysshrs)
├── app.rs              # Estado e tratamento de teclas (sem terminal; testável)
├── ui.rs               # Renderização das telas
├── tui.rs              # Terminal, loop de eventos e suspensão para ssh/editor
├── form.rs             # Campos e validação do formulário de host
├── connectivity.rs     # Teste TCP e execução do ssh
├── editor.rs           # Abertura do $EDITOR na linha certa
├── effective.rs        # Configuração efetiva via ssh -G
├── backup.rs           # Backups com rotação antes de cada gravação
└── ssh_config/
    ├── mod.rs          # Modelo (SshHost, Entry, SshConfig)
    ├── parser.rs       # Leitura de arquivos e Include
    └── edit.rs         # Adição, edição, movimentação e remoção de blocos
```

## Dependências

- `ratatui`: Interface TUI (inclui o `crossterm` reexportado)
- `anyhow`: Erros com contexto
- `glob`: Globs em `Include`
- `chrono`: Data e hora locais nos nomes dos backups
- `fuzzy-matcher`: Busca fuzzy inteligente
- `serde` + `toml`: Serialização e configuração
- `home`: Localização do diretório home

## Inspiração

Este projeto foi inspirado na excelente ferramenta [lazyssh](https://github.com/Adembc/lazyssh) e desenvolvido como um exercício de aprendizado da linguagem Rust, explorando suas capacidades para desenvolvimento de ferramentas de linha de comando com interfaces TUI.

## Licença

ISC License - Veja [LICENSE](LICENSE) para detalhes.