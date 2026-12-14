# 10. Concorrência

## O problema

O teste de porta (`p`) pode levar até 5 segundos (o *timeout* da conexão
TCP). Se ele rodasse na mesma thread da interface, a tela congelaria nesse
tempo: nenhuma tecla seria lida, nada seria redesenhado.

A solução é rodar o teste numa **thread** separada e mandar o resultado de
volta para a thread principal.

## Threads em Rust

```rust
use std::thread;

let handle = thread::spawn(|| {
    // roda em paralelo com quem chamou
    42
});
let resultado = handle.join().unwrap();   // espera terminar e pega o valor
```

`thread::spawn` cria uma thread do sistema operacional (uma thread "de
verdade", não uma *green thread*). O projeto não usa o `join`: a thread do
ping é "solta" e se comunica por um canal.

## Canais: comunicar em vez de compartilhar

> "Não se comunique compartilhando memória; compartilhe memória se
> comunicando." (lema popularizado pela linguagem Go, e que vale também em Rust)

Em vez de duas threads lerem e escreverem a mesma variável (o que exige
travas), uma **envia** uma mensagem e a outra **recebe**. Em Rust, o canal
padrão é o `std::sync::mpsc`:

- **mpsc** = *multiple producer, single consumer*: vários transmissores
  (`Sender`, que pode ser clonado), um único receptor (`Receiver`).
- Por dentro é uma fila FIFO segura para várias threads.

```rust
// src/connectivity.rs
pub fn spawn_tcp_check(hostname: String, port: u16) -> Receiver<String> {
    let (tx, rx) = mpsc::channel();     // cria as duas pontas
    thread::spawn(move || {             // `tx` vai para a thread
        let _ = tx.send(tcp_check(&hostname, port));
    });
    rx                                  // `rx` volta para quem chamou
}
```

E do lado de quem recebe, em `src/app.rs`:

```rust
pub fn tick(&mut self) {
    if let Some(rx) = &self.ping {
        match rx.try_recv() {
            Ok(message) => { /* chegou: mostra no popup */ }
            Err(TryRecvError::Empty) => {}            // ainda não chegou
            Err(TryRecvError::Disconnected) => { /* a thread morreu sem enviar */ }
        }
    }
}
```

### `recv` × `try_recv`

| Método | Comportamento |
|---|---|
| `recv()` | **bloqueia** até chegar uma mensagem |
| `try_recv()` | devolve na hora: a mensagem ou `Empty` |
| `recv_timeout(d)` | espera no máximo `d` |

A interface não pode bloquear, então usa `try_recv` a cada volta do loop.
Isso é *polling* (consulta periódica). Para o loop acordar com frequência
enquanto o ping roda, o tempo de espera por teclas cai de 1 s para 100 ms
(`src/tui.rs`).

### O ciclo de vida do canal

```
App                       canal                    thread do ping
 │  spawn_tcp_check ──────────────────────────────▶ começa a conectar
 │  guarda rx em self.ping                          ...
 │  tick(): try_recv → Empty                        ...
 │  tick(): try_recv → Empty                        tx.send(msg)
 │  tick(): try_recv → Ok(msg) ◀─────────────────── termina; tx é descartado
 │  self.ping = None (rx descartado)
```

E se o usuário fechar o popup antes do resultado? O `App` faz
`self.ping = None`, o que descarta o `Receiver`. Quando a thread terminar, o
`send` vai falhar (não há mais ninguém para receber). O código ignora esse
erro de propósito (`let _ =`), e a thread termina normalmente. Nada vaza, e
nada precisa ser cancelado à mão. É o RAII do capítulo 3 trabalhando a favor.

## Por que o compilador garante a segurança: `Send` e `Sync`

Em outras linguagens, compartilhar dados entre threads sem cuidado causa
*data races*: duas threads acessando o mesmo dado ao mesmo tempo, com pelo
menos uma escrevendo, e resultados imprevisíveis. Em Rust, isso **não
compila**. Dois mecanismos garantem isso:

1. **A regra do borrow checker** (capítulo 3): vários leitores *ou* um
   escritor. Ela vale também entre threads.
2. **Os traits automáticos `Send` e `Sync`**:
   - `Send`: o valor pode ser **movido** para outra thread.
   - `Sync`: o valor pode ser **compartilhado por referência** entre threads.

O compilador implementa esses traits sozinho para tipos seguros e não os
implementa para os inseguros. `thread::spawn` exige que a closure seja
`Send + 'static`:

- `Send`: tudo o que ela carrega pode ir para outra thread (`String`, `u16` e
  `Sender` podem).
- `'static`: ela não pode conter referências para variáveis locais, porque a
  thread pode viver mais que elas.

Por isso `spawn_tcp_check` recebe `hostname: String` e não `&str`, e por isso
a closure é `move`. Um exemplo do que **não** compila:

```rust
fn errado(hostname: &str) {
    thread::spawn(|| tcp_check(hostname, 22));
    // ERRO: `hostname` é uma referência emprestada que pode não viver o
    // suficiente: a thread pode continuar rodando depois que `errado` retornar
}
```

Um exemplo de tipo que não é `Send`: o `Rc<T>` (contador de referências sem
proteção para threads). Tentar enviá-lo para outra thread é erro de
compilação. Para compartilhar entre threads existe a versão atômica, `Arc<T>`.

## Outras ferramentas (não usadas no projeto)

| Ferramenta | Para quê |
|---|---|
| `Arc<T>` | compartilhar um valor (só leitura) entre threads; contador de referências atômico |
| `Mutex<T>` | acesso exclusivo, um por vez, com trava; geralmente `Arc<Mutex<T>>` |
| `RwLock<T>` | vários leitores ou um escritor, em tempo de execução |
| `AtomicUsize` etc. | números com operações atômicas, sem trava |
| `thread::scope` | threads que podem emprestar dados locais (terminam antes do escopo acabar) |
| `async`/`await` + tokio | milhares de tarefas de E/S concorrentes com poucas threads |

### Por que não `async`?

`async` brilha quando há **muitas** operações de E/S simultâneas (um
servidor com milhares de conexões). Aqui há no máximo um ping por vez. Uma
thread é mais simples, não exige um *runtime* (como o tokio) e não "contamina"
o resto do código com `async`. A escolha entre threads e async é de
engenharia, não de dogma.

## O que acontece com o terminal: processos externos

A conexão SSH não usa threads: o app **suspende a si mesmo**, entrega o
terminal ao processo `ssh` e espera ele terminar (`src/tui.rs`, `run_ssh`).
Dois processos não podem desenhar no mesmo terminal ao mesmo tempo, então
aqui a concorrência seria um problema, não uma solução. O capítulo 11
detalha esse fluxo.
