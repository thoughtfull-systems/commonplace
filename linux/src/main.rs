//! One owner per local library. GTK invokes the core directly; other clients use
//! a private Unix socket. A server build does not link GTK.
mod cli;
mod clipper;
#[cfg(feature = "gtk")]
mod desktop;

use commonplace_core::Core;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::{Arc, mpsc},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt},
    net::UnixListener,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const APP: &str = if cfg!(feature = "production") {
    "commonplace-next"
} else {
    "commonplace-next-dev"
};

fn home() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("COMMONPLACE_HOME").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let base = match env::var_os("XDG_DATA_HOME").filter(|s| !s.is_empty()) {
        Some(data) => PathBuf::from(data),
        None => PathBuf::from(env::var_os("HOME").ok_or("Missing HOME")?).join(".local/share"),
    };
    Ok(base.join(APP))
}

fn main() -> ExitCode {
    match execute() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonplace: {e}");
            ExitCode::FAILURE
        }
    }
}

fn graphical() -> bool {
    cfg!(feature = "gtk")
        && ["WAYLAND_DISPLAY", "DISPLAY"]
            .iter()
            .any(|v| env::var_os(v).is_some_and(|s| !s.is_empty()))
}

fn execute() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("firefox-host") => clipper::run(),
        Some("serve") | Some("--background") => {
            let ui = args[0] == "--background" && graphical();
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()?;
            rt.block_on(serve(&home()?, ui))
        }
        _ => cli::run(args),
    }
}

async fn serve(dir: &Path, ui: bool) -> Result<()> {
    let core = Arc::new(Core::open(dir)?);
    let socket = dir.join("instance.sock");
    if socket.try_exists()? {
        fs::remove_file(&socket)?;
    }
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
    let (tx, rx) = mpsc::channel::<String>();
    let shutdown = tx.clone();
    tokio::spawn(async move {
        let mut term =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
        tokio::select! {_=tokio::signal::ctrl_c()=>{},_=term.recv()=>{}}
        let _ = shutdown.send("stop".into());
    });
    let state = core.clone();
    let task = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (db, tx) = (state.clone(), tx.clone());
            tokio::spawn(async move {
                let _ = handle(stream, db, tx, ui).await;
            });
        }
    });
    #[cfg(feature = "gtk")]
    if ui {
        desktop::run(core.clone(), rx);
    } else {
        let _ = rx.recv();
    }
    #[cfg(not(feature = "gtk"))]
    let _ = rx.recv();
    task.abort();
    let _ = task.await;
    let _ = fs::remove_file(socket);
    Ok(())
}

async fn handle(
    mut stream: tokio::net::UnixStream,
    db: Arc<Core>,
    tx: mpsc::Sender<String>,
    ui: bool,
) -> Result<()> {
    let mut line = String::new();
    // The clipper can send up to 32 MiB of PDF or image data plus Base64 and article text.
    let mut reader = tokio::io::BufReader::new((&mut stream).take(48 * 1024 * 1024 + 1));
    tokio::time::timeout(Duration::from_secs(10), reader.read_line(&mut line)).await??;
    let request: Value = serde_json::from_str(&line)?;
    let stop = request["op"] == "stop";
    let reply = if stop {
        json!({"ok":true})
    } else if request["op"] == "ui" {
        if !ui {
            json!({"error":"This instance is headless. Stop it and launch from a graphical session."})
        } else {
            tx.send(request["action"].as_str().unwrap_or("open").to_string())?;
            json!({"ok":true})
        }
    } else {
        tokio::task::spawn_blocking(move || db.call(request)).await?
    };
    let mut bytes = serde_json::to_vec(&reply)?;
    bytes.push(b'\n');
    stream.write_all(&bytes).await?;
    if stop {
        let _ = tx.send("stop".into());
    }
    Ok(())
}

fn request(value: Value) -> Result<Value> {
    let socket = home()?.join("instance.sock");
    let mut stream = match UnixStream::connect(&socket) {
        Ok(s) => s,
        Err(e) => {
            if value["op"] == "stop" {
                return Err("No running instance".into());
            }
            if value["op"] == "ui" && !graphical() {
                return Err("A graphical session is required. See commonplace --help for terminal commands.".into());
            }
            if !matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) {
                return Err(e.into());
            }
            let mut child = Command::new(env::current_exe()?)
                .arg("--background")
                .process_group(0)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            let start = std::time::Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(35));
                if let Ok(s) = UnixStream::connect(&socket) {
                    break s;
                }
                if start.elapsed() > Duration::from_secs(15)
                    || (start.elapsed() > Duration::from_secs(1) && child.try_wait()?.is_some())
                {
                    return Err("Cannot start Commonplace. Run commonplace serve in a terminal for diagnostics.".into());
                }
            }
        }
    };
    // An attachment import, fetch or move may copy a large file. This is a
    // local Unix socket; allow those operations to finish before timing out.
    if matches!(
        value["op"].as_str(),
        Some("import_file" | "import_local_pdf" | "import_web_clip" | "open_file" | "move")
    ) {
        stream.set_read_timeout(None)?;
    } else {
        stream.set_read_timeout(Some(Duration::from_secs(35)))?;
    }
    let mut data = serde_json::to_vec(&value)?;
    data.push(b'\n');
    stream.write_all(&data)?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    let response: Value = serde_json::from_str(&line)?;
    if let Some(err) = response["error"].as_str() {
        return Err(err.to_string().into());
    }
    Ok(response)
}
