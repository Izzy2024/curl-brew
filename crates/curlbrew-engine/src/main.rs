//! `curlbrew-engine` binary: NDJSON over stdin/stdout, plus `--version`/`--help`.
//!
//! There is no interactive mode and no argv passthrough: the CLI sends semantic actions and the
//! engine plans and executes them itself.

#![forbid(unsafe_code)]

use curlbrew_engine::protocol::{Event, Request};
use curlbrew_engine::server::{EngineServer, EventSink};
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.first().map(String::as_str) {
        None => serve(),
        Some("--version" | "-V") => println!("{}", env!("CARGO_PKG_VERSION")),
        Some("--help" | "-h") => print_help(),
        Some(other) => {
            eprintln!("curlbrew-engine: argumento desconocido: {other}");
            std::process::exit(2);
        }
    }
}

fn print_help() {
    println!(
        "curlbrew-engine {}\n\n\
         Uso:\n  \
         curlbrew-engine            Protocolo NDJSON por stdin/stdout (hasta EOF).\n  \
         curlbrew-engine --version  Muestra la versión.\n  \
         curlbrew-engine --help     Muestra esta ayuda.",
        env!("CARGO_PKG_VERSION")
    );
}

/// Runs the NDJSON loop until stdin reaches EOF.
fn serve() {
    let stdout = Arc::new(Mutex::new(std::io::stdout()));
    let sink: EventSink = {
        let stdout = Arc::clone(&stdout);
        Arc::new(move |event: Event| {
            let Ok(line) = serde_json::to_string(&event) else {
                return;
            };
            let mut writer = stdout
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = writeln!(writer, "{line}");
            let _ = writer.flush();
        })
    };

    let server = Arc::new(EngineServer::standard(sink));
    let stdin = std::io::stdin();
    let mut reader = stdin.lock();
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => {
                eprintln!("curlbrew-engine: error leyendo stdin: {error}");
                break;
            }
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<Request>(trimmed) {
            Ok(request) => server.handle(request),
            Err(error) => server.emit_error(None, format!("petición no válida: {error}")),
        }
    }
    drop(reader);
    server.shutdown();
}
