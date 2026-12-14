# 12. Testes

## Testes ficam junto do código

Em Rust, testes unitários ficam **no mesmo arquivo** do código testado, num
módulo especial no final:

```rust
#[cfg(test)]          // só compila em `cargo test`; não entra no binário final
mod tests {
    use super::*;     // importa tudo do módulo pai, inclusive itens privados

    #[test]           // marca a função como teste
    fn soma_funciona() {
        assert_eq!(2 + 2, 4);
    }
}
```

Por estar dentro do módulo, o teste enxerga funções **privadas**. Em
`src/ssh_config/parser.rs`, `split_line` é `pub(super)` e `is_pattern` é
privada, e mesmo assim são testadas diretamente.

> Existe também a pasta `tests/` na raiz do projeto, para **testes de
> integração**, que usam o crate só pela interface pública. Este projeto,
> sendo um binário, não a usa.

## Rodando

```bash
cargo test                          # todos
cargo test parser                   # só os que têm "parser" no nome completo
cargo test edit_keeps               # um específico
cargo test -- --nocapture           # mostra os println! dos testes
cargo test -- --test-threads=1      # um de cada vez (os testes rodam em paralelo por padrão)
```

O nome completo de um teste inclui o módulo:
`ssh_config::parser::tests::split_args_respects_quotes`.

## Asserções

| Macro | Falha quando |
|---|---|
| `assert!(cond)` | `cond` é `false` |
| `assert_eq!(a, b)` | `a != b`; mostra os dois valores |
| `assert_ne!(a, b)` | `a == b` |

Todas aceitam uma mensagem extra, com formatação:

```rust
assert_eq!(hosts[0].directives.len(), 1, "Match não pode vazar para o host anterior");
assert!(app.popup.is_none(), "{:?}", app.popup.as_ref().map(|p| &p.message));
```

O segundo exemplo é útil: se o teste falhar porque apareceu um popup de
erro, a mensagem do erro aparece na saída do teste.

`assert_eq!` exige que os tipos implementem `PartialEq` (para comparar) e
`Debug` (para mostrar), um motivo comum para o `#[derive(Debug, PartialEq)]`.

Num teste, `unwrap()` é aceitável: se falhar, o pânico faz o teste falhar com
a mensagem do erro. `unwrap_err()` faz o contrário: exige um `Err`.

## Testando com arquivos: `tempfile`

O projeto mexe em arquivos, então os testes precisam de arquivos de verdade,
sem tocar no `~/.ssh` de ninguém. O crate `tempfile` cria pastas temporárias
que se apagam sozinhas:

```rust
// src/ssh_config/edit.rs
fn setup(main: &str) -> (TempDir, SshConfig) {
    let dir = TempDir::new().unwrap();                     // /tmp/.tmpXXXX
    fs::write(dir.path().join("config"), main).unwrap();
    let config = SshConfig::load(dir.path()).unwrap();
    (dir, config)                                          // devolve o TempDir junto!
}
```

O `TempDir` apaga a pasta no `drop` (capítulo 3). Se o `setup` não o
devolvesse, ele seria descartado no fim da função e a pasta sumiria antes de
o teste usá-la. Nos testes, `let (_dir, mut app) = ...` usa `_dir` (com
underscore) para dizer "não vou usar esta variável, mas ela precisa viver até
o fim do teste". Cuidado: `let _ = ...` (só o underscore) **descarta na
hora**, o que apagaria a pasta.

Essa é a razão para o código receber o `workdir` como parâmetro em vez de
ler `~/.ssh` direto: **injeção de dependência** na sua forma mais simples.
Funções que recebem o que precisam são fáceis de testar.

## Testando a interface sem interface

Como o `App` não depende do terminal (capítulo 11), dá para simular um
usuário:

```rust
// src/app.rs
#[test]
fn delete_asks_then_removes_and_selects_neighbour() {
    let (dir, mut app) = app_with("Host a\nHost b\nHost c\n");
    press(&mut app, KeyCode::Down);           // seleciona b
    press(&mut app, KeyCode::Char('d'));      // pede para excluir
    assert_eq!(app.screen, Screen::Confirm);
    press(&mut app, KeyCode::Esc);            // desiste
    assert_eq!(app.config.hosts().count(), 3);
    press(&mut app, KeyCode::Char('d'));
    press(&mut app, KeyCode::Char('y'));      // confirma
    assert_eq!(fs::read_to_string(dir.path().join("config")).unwrap(), "Host a\nHost c\n");
    assert_eq!(selected(&app), "c");          // o vizinho ficou selecionado
}
```

O teste percorre o fluxo inteiro, do jeito que um usuário faria, e verifica
tanto o estado quanto o arquivo gravado.

## Testes de regressão

Um **teste de regressão** reproduz um bug que já existiu, para garantir que
ele não volte. Cada bug corrigido na refatoração ganhou um:

| Teste | Bug que cobre |
|---|---|
| `edit_main_config_host_updates_in_place` | editar um host do config principal o duplicava em `~/.ssh/.ssh/config` |
| `remove_keeps_includes_and_neighbour_comments` | excluir um host apagava as linhas `Include` seguintes |
| `include_with_tilde_alone_does_not_panic` | `Include ~` causava pânico |
| `empty_config_navigation_does_not_panic` | navegar com a lista vazia causava pânico |
| `edit_keeps_unmanaged_directives_and_comments` | editar perdia diretivas fora do formulário |
| `refuses_to_write_when_file_changed_externally` | gravar sobre um arquivo alterado por fora corrompia o arquivo |

**Boa prática**: ao achar um bug, escreva primeiro o teste que falha, veja-o
falhar, e só então corrija. Assim você sabe que o teste realmente detecta o
problema.

## O que torna um teste bom

- **Um comportamento por teste**, com um nome que o descreve
  (`remove_is_case_insensitive_and_matches_exact_names`). Quando falhar, o
  nome já diz o que quebrou.
- **Entrada e saída completas e visíveis**. Os testes de `edit.rs` comparam o
  arquivo inteiro, como texto, depois da operação. Fica fácil ver o que
  mudou.
- **Independência**: cada teste cria sua própria pasta temporária. Por isso
  podem rodar em paralelo.
- **Casos de borda**: lista vazia, arquivo inexistente, nomes com espaço,
  maiúsculas/minúsculas, último item, ciclos. É nos casos de borda que os
  bugs moram.

## Ferramentas para ir além

| Ferramenta | Para quê |
|---|---|
| `cargo test --doc` | executa os exemplos de código dentro dos comentários `///` (em bibliotecas) |
| `proptest` / `quickcheck` | **testes baseados em propriedades**: geram milhares de entradas aleatórias e verificam uma regra (ex.: "para todo texto, `split_args` seguido de `quote` e `join` volta ao original") |
| `insta` | *snapshot testing*: guarda a saída esperada em arquivo e mostra a diferença |
| `cargo tarpaulin` / `cargo llvm-cov` | cobertura: quais linhas os testes executam |
| `ratatui::backend::TestBackend` | desenha a interface num buffer em memória, para testar o `ui.rs` |
