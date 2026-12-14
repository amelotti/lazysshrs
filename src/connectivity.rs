use std::net::{TcpStream, ToSocketAddrs};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(5);

/// Tenta abrir uma conexão TCP em cada endereço resolvido. Roda numa thread
/// separada para não travar a interface; o resultado chega pelo canal.
pub fn spawn_tcp_check(hostname: String, port: u16) -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(tcp_check(&hostname, port));
    });
    rx
}

fn tcp_check(hostname: &str, port: u16) -> String {
    let addrs: Vec<_> = match (hostname, port).to_socket_addrs() {
        Ok(addrs) => addrs.collect(),
        Err(e) => return format!("Não foi possível resolver {hostname}: {e}"),
    };
    let mut last_err = None;
    for addr in &addrs {
        let start = Instant::now();
        match TcpStream::connect_timeout(addr, TIMEOUT) {
            Ok(_) => {
                return format!("{hostname} ({addr}) respondeu na porta {port} em {} ms", start.elapsed().as_millis())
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
pub fn connect_ssh(host: &str) -> Result<(), String> {
    let status = Command::new("ssh")
        .arg(host)
        .status()
        .map_err(|e| format!("não foi possível executar ssh: {e}"))?;
    match status.code() {
        Some(255) => Err(format!("ssh {host} falhou (código 255).")),
        Some(_) => Ok(()),
        None => Err("ssh foi encerrado por um sinal".into()),
    }
}
