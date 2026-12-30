//! The Picsou backend: one binary that serves the API and the frontend, on an embedded SQLite database.

mod accounts;
mod actuator;
mod admin;
mod ai;
mod app;
mod auth;
mod budget;
mod clock;
mod config;
mod connectors;
mod crypto;
mod db;
mod env;
mod error;
mod http;
mod identity;
mod jobs;
mod ledger;
mod logging;
mod market;
mod mcp;
mod native_sidecars;
mod routes;
mod setup_auth;
mod single_flight;
mod sync;
mod transfer;
mod wealth;
mod wiring;

use std::net::SocketAddr;
use std::num::NonZeroUsize;
use std::time::{Duration, Instant};

use crate::app::{AppState, Inner};
use crate::config::Config;
use crate::env::Env;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(2);
/// The fewest async workers, so that one long computation or compression does not stop every
/// other request on a one-CPU host.
const MIN_WORKERS: usize = 4;

fn main() {
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    // Unset, Tokio starts one worker per available CPU. Set, it keeps reading the variable.
    if std::env::var_os("TOKIO_WORKER_THREADS").is_none() {
        let cpus = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        runtime.worker_threads(cpus.max(MIN_WORKERS));
    }
    runtime
        .enable_all()
        .build()
        .expect("the async runtime starts")
        .block_on(run());
}

async fn run() {
    let _ = app::PROCESS_START.set(Instant::now());
    // Before any HTTP client: reqwest is built without a provider and panics without this one.
    rustls::crypto::ring::default_provider()
        .install_default()
        .expect("no TLS provider is installed yet");
    // `picsou healthcheck [--port <PORT>]` and database maintenance subcommands
    // (`picsou migrate|verify|export-sqlite|export-archive|import-archive`).
    if let Some(command) = std::env::args().nth(1) {
        let args: Vec<String> = std::env::args().skip(2).collect();
        let env = Env::from_process();
        let code = if command == "healthcheck" {
            run_healthcheck(&args, &env).await
        } else {
            crate::db::release_cli::run_with_args(&command, &args, &env).await
        };
        std::process::exit(code);
    }
    let env = Env::from_process();
    crate::logging::init(Config::log_file_of(&env).as_deref());
    let result = serve_until_stopped(&env, |config, addr| async move {
        match bind(addr).await {
            Ok(listener) => app::serve(config, listener).await,
            Err(e) => Err(anyhow::anyhow!("cannot listen on {addr}: {e}")),
        }
    })
    .await;
    if let Err(message) = result {
        eprintln!("{message}");
        tracing::error!("{message}");
        std::process::exit(1);
    }
}

/// Serves until a run ends with `Exit::Stopped`. An archive import staged from the setup screen
/// ends a run with `Exit::Restart`: the configuration is read again and `serve` is called again,
/// in this process, so the restart does not depend on a Docker restart policy. The next start
/// applies the import. A configuration, bind or start failure ends the loop with its message.
async fn serve_until_stopped<F, Fut>(env: &Env, mut serve: F) -> Result<(), String>
where
    F: FnMut(Config, SocketAddr) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<app::Exit>>,
{
    loop {
        let config = Config::load(env).map_err(|e| format!("Application failed to start: {e}"))?;
        let addr = SocketAddr::new(config.server_address, config.server_port);
        match serve(config, addr).await {
            Ok(app::Exit::Restart) => tracing::info!("Restarting to apply the staged archive"),
            Ok(app::Exit::Stopped) => return Ok(()),
            Err(e) => return Err(format!("Application failed to start: {e:#}")),
        }
    }
}

/// Binds `addr`, retrying briefly: the previous run's listener is closed when `serve` returns,
/// but the kernel can take a moment to release the port.
async fn bind(addr: SocketAddr) -> std::io::Result<tokio::net::TcpListener> {
    let mut attempts = 0;
    loop {
        match tokio::net::TcpListener::bind(addr).await {
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && attempts < 20 => {
                attempts += 1;
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            other => return other,
        }
    }
}

fn parse_port_str(raw: &str) -> Result<u16, &'static str> {
    raw.trim()
        .parse::<u16>()
        .ok()
        .filter(|p| *p >= 1)
        .ok_or("Invalid port number; expected 1..=65535.")
}

fn parse_healthcheck_port(args: &[String], env: &Env) -> Result<u16, &'static str> {
    match args {
        [] => match env
            .get("SERVER_PORT")
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            Some(raw) => parse_port_str(raw),
            None => Ok(8080),
        },
        [flag, value] if flag == "--port" => parse_port_str(value),
        [arg] if arg.starts_with("--port=") => parse_port_str(&arg["--port=".len()..]),
        _ => Err("Usage: picsou healthcheck [--port <PORT>]"),
    }
}

fn healthcheck_host(env: &Env) -> String {
    let raw = env.get("SERVER_ADDRESS").map(str::trim).unwrap_or_default();
    if raw.is_empty() || matches!(raw, "0.0.0.0" | "::" | "[::]" | "*") {
        return "127.0.0.1".to_owned();
    }
    if let Some(inner) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        if inner == "::" {
            return "127.0.0.1".to_owned();
        }
        return format!("[{inner}]");
    }
    if raw.contains(':') {
        format!("[{raw}]")
    } else {
        raw.to_owned()
    }
}

async fn probe_health(host: &str, port: u16, timeout: Duration) -> bool {
    let target = format!("{host}:{port}");
    let probe = async {
        let mut stream = tokio::net::TcpStream::connect(&target).await.ok()?;
        let request =
            format!("GET /actuator/health HTTP/1.1\r\nHost: {target}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.ok()?;
        let mut buf = Vec::with_capacity(256);
        let mut chunk = [0u8; 256];
        while buf.len() < 1024 {
            let n = stream.read(&mut chunk).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.windows(2).any(|w| w == b"\r\n") {
                break;
            }
        }
        let head = std::str::from_utf8(&buf).ok()?;
        let status_line = head.lines().next()?;
        let mut parts = status_line.split_whitespace();
        let version = parts.next()?;
        let status = parts.next()?;
        Some(version.starts_with("HTTP/1.") && status == "200")
    };
    tokio::time::timeout(timeout, probe)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

async fn run_healthcheck(args: &[String], env: &Env) -> i32 {
    let port = match parse_healthcheck_port(args, env) {
        Ok(port) => port,
        Err(msg) => {
            eprintln!("{msg}");
            return 1;
        }
    };
    let host = healthcheck_host(env);
    if probe_health(&host, port, HEALTHCHECK_TIMEOUT).await {
        0
    } else {
        1
    }
}
