//! Rede e processos: teste de porta TCP e execução do `ssh`.

use std::net::{TcpStream, ToSocketAddrs};
use std::process::Command;
// `mpsc` = "multiple producer, single consumer": um canal por onde várias
// threads podem enviar mensagens para uma única receptora.
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(5);

/// Tenta abrir uma conexão TCP em cada endereço resolvido. Roda numa thread
/// separada para não travar a interface; o resultado chega pelo canal.
///
/// Como funciona:
/// 1. `mpsc::channel()` cria um par: `tx` (transmissor) e `rx` (receptor).
/// 2. `thread::spawn` inicia uma thread nova com a closure dada.
/// 3. A thread faz o teste (que pode levar segundos) e envia o texto por `tx`.
/// 4. Devolvemos `rx`; o `App` verifica a cada volta do loop se chegou algo,
///    sem bloquear (veja `App::tick`).
///
/// Os parâmetros são `String` (com posse), e não `&str`, por um bom motivo: a
/// thread pode viver mais que quem chamou esta função, então ela não pode
/// guardar referências emprestadas. Ela precisa ser *dona* dos dados.
pub fn spawn_tcp_check(hostname: String, port: u16) -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    // `move` transfere a posse de `hostname`, `port` e `tx` para a closure
    // (e, portanto, para a thread). Sem `move` o compilador recusaria o
    // código: a closure tentaria emprestar variáveis desta função, que
    // deixam de existir quando ela retorna.
    thread::spawn(move || {
        // `send` devolve erro se o receptor já foi descartado (o usuário
        // fechou o popup antes do fim). Nesse caso não há o que fazer, e
        // `let _ =` descarta o resultado de propósito.
        let _ = tx.send(tcp_check(&hostname, port));
    });
    rx
}

/// O teste em si (bloqueante). Devolve uma mensagem pronta para exibir.
fn tcp_check(hostname: &str, port: u16) -> String {
    // `to_socket_addrs` faz a resolução de DNS e pode devolver vários
    // endereços (IPv4 e IPv6, por exemplo). Está implementado para a tupla
    // `(&str, u16)` pelo trait `ToSocketAddrs`.
    let addrs: Vec<_> = match (hostname, port).to_socket_addrs() {
        Ok(addrs) => addrs.collect(),
        Err(e) => return format!("Não foi possível resolver {hostname}: {e}"),
    };
    let mut last_err = None;
    // `&addrs`: iteramos por referência, sem consumir o vetor.
    for addr in &addrs {
        let start = Instant::now();
        match TcpStream::connect_timeout(addr, TIMEOUT) {
            // `Ok(_)`: conectou. A conexão é fechada sozinha quando o
            // `TcpStream` é descartado (fim do escopo), sem `close()` manual.
            Ok(_) => {
                return format!(
                    "{hostname} ({addr}) respondeu na porta {port} em {} ms",
                    start.elapsed().as_millis()
                )
            }
            Err(e) => last_err = Some(e),
        }
    }
    match last_err {
        Some(e) => format!("{hostname} não respondeu na porta {port}: {e}"),
        None => format!("{hostname} não resolveu para nenhum endereço"),
    }
}

/// Executa `ssh <host>` no terminal atual. Só o código 255 é erro do próprio
/// ssh; os demais são o status do último comando na sessão remota.
///
/// `Command` monta um processo filho. Por padrão, `.status()` herda
/// stdin/stdout/stderr do processo atual, então o ssh conversa direto com o
/// terminal do usuário. Por isso o `tui.rs` precisa sair do modo TUI antes de
/// chamar esta função.
pub fn connect_ssh(host: &str) -> Result<(), String> {
    let status = Command::new("ssh")
        .arg(host)
        // `.status()` espera o processo terminar e devolve o código de saída.
        .status()
        .map_err(|e| format!("não foi possível executar ssh: {e}"))?;
    // `code()` é `None` quando o processo foi morto por um sinal (Unix).
    match status.code() {
        Some(255) => Err(format!("ssh {host} falhou (código 255).")),
        Some(_) => Ok(()),
        None => Err("ssh foi encerrado por um sinal".into()),
    }
}
