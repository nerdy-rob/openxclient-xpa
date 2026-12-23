//! OpenXClient: an administration and viewing client for Milestone XProtect.
//! One process: it serves the web page, answers its API, and applies the work schedules in the background.

mod api;
mod archive;
mod catalog;
mod changes;
mod command;
mod datafolder;
mod downtime;
mod events;
mod export;
mod h26x;
mod imageserver;
mod live;
mod log;
mod migrate;
mod milestone;
mod models;
mod mslog_names;
mod mslogs;
mod ptz;
mod recorders;
mod report;
mod shifts;
mod store;
mod sync;
mod sysstatus;
mod tls;
mod wall;
mod win;
mod windows_login;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::Request;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

use crate::api::AppState;
use crate::store::Store;
use crate::sync::{Conn, Worker};

/// The page. A release build carries it inside the binary; a debug build reads it from web/, so
/// a change shows on reload.
#[derive(RustEmbed)]
#[folder = "web/"]
struct Web;

async fn page(request: Request) -> Response {
    let path = request.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    // The documentation has no folder index: its address without a file leads to its first page.
    if path == "docs" || path == "docs/" {
        return axum::response::Redirect::permanent("/docs/index.html").into_response();
    }
    match Web::get(path) {
        Some(file) => {
            (
                [
                    (header::CONTENT_TYPE, content_type(path)),
                    (header::CACHE_CONTROL, "no-store".to_string()),
                    (header::CONTENT_SECURITY_POLICY, "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'".to_string()),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                ],
                file.data.into_owned(),
            )
                .into_response()
        }
        None => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}

/// What a file of the page is served as. The manifest of the installable app has a type of
/// its own, which browsers ask for.
fn content_type(path: &str) -> String {
    if path.ends_with(".webmanifest") {
        return "application/manifest+json".to_string();
    }
    mime_guess::from_path(path).first_or_octet_stream().as_ref().to_string()
}

fn program_data() -> PathBuf {
    PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| "C:\\ProgramData".into()))
}

/// Whether this build carries the documentation (the offline copy of the website in web\docs).
pub fn has_docs() -> bool {
    Web::get("docs/index.html").is_some()
}

/// Which page this build carries: the SHA-256 of all its files, shortened. Every answer says it, so
/// that a page that was open during an upgrade notices that it is the old one and loads itself anew.
pub static PAGE_BUILD: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    let mut names: Vec<_> = Web::iter().filter(|name| !name.starts_with("docs/")).collect();
    names.sort();
    let mut all = ring::digest::Context::new(&ring::digest::SHA256);
    for name in names {
        all.update(name.as_bytes());
        all.update(&Web::get(&name).map(|file| file.metadata.sha256_hash()).unwrap_or_default());
    }
    all.finish().as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect()
});

/// Where a setting of the start came from.
#[derive(Clone, Copy, PartialEq, Debug)]
enum From {
    Argument,
    Environment,
    /// The variable of before the product was renamed (`MC_…`): still read, and said in the log.
    OldEnvironment,
    Default,
}

/// `--name value` from the command line, else the environment variable `OXC_<NAME>`, else the
/// one of the earlier name `MC_<NAME>`, else the default.
fn setting(args: &[String], name: &str, env: &str, default: &str, read: impl Fn(&str) -> Option<String>) -> (String, From) {
    if let Some(value) = args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned()) {
        return (value, From::Argument);
    }
    if let Some(value) = read(&format!("OXC_{env}")) {
        return (value, From::Environment);
    }
    match read(&format!("MC_{env}")) {
        Some(value) => (value, From::OldEnvironment),
        None => (default.to_string(), From::Default),
    }
}

const SERVICE_NAME: &str = "OpenXClient";
/// The data folder, under `%ProgramData%`, unless another is chosen.
const DATA_FOLDER: &str = "OpenXClient";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("openxclient [--listen 127.0.0.1:5290] [--data <folder>] [--http] [--reset-connection] [--service]");
        println!("  --listen            address and port of the page (also OXC_LISTEN)");
        println!("  --data              folder of the database, the certificate and the log (also OXC_DATA; default %ProgramData%\\OpenXClient)");
        println!("  --http              serve without encryption, for development; the default is HTTPS with tls\\cert.pem and tls\\key.pem of the data folder");
        println!("  --reset-connection  forget the stored service account, then start: the first setup is asked for again");
        println!("  --service           run as the Windows service {SERVICE_NAME} (set by the installer)");
        return;
    }
    // Run by the installer, as SYSTEM, before the service starts. It takes no folder: only the
    // default one is ever prepared.
    if args.iter().any(|a| a == "--prepare-data") {
        let base = win::program_data().ok_or_else(|| "Windows does not say where ProgramData is".to_string());
        match base.and_then(|base| datafolder::prepare(&base.join(DATA_FOLDER), datafolder::ACCESS)) {
            Ok(said) => println!("{said}"),
            Err(said) => {
                eprintln!("{said}");
                std::process::exit(1);
            }
        }
        return;
    }
    if args.iter().any(|a| a == "--service") {
        if let Err(e) = service::start() {
            eprintln!("Cannot run as a service: {e}. Start it without --service in a console.");
            std::process::exit(1);
        }
        return;
    }
    let stop = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    if let Err(e) = runtime().block_on(run(args, stop)) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("the runtime starts")
}

/// Serves until `stop` is done. An error is a sentence about why it could not start.
async fn run(args: Vec<String>, stop: impl std::future::Future<Output = ()> + Send + 'static) -> Result<(), String> {
    let started = std::time::Instant::now();
    let env = |name: &str| std::env::var(name).ok();
    let (listen, listen_from) = setting(&args, "--listen", "LISTEN", "127.0.0.1:5290", env);
    let (data, data_from) = setting(&args, "--data", "DATA", &program_data().join(DATA_FOLDER).to_string_lossy(), env);
    let data = PathBuf::from(data);
    let plain = args.iter().any(|a| a == "--http");
    // A data folder that was deleted under the installed service comes back as the installer makes
    // it: one open to every user would be set aside at the next upgrade.
    if data_from == From::Default && args.iter().any(|a| a == "--service") {
        let _ = datafolder::make(&data, datafolder::ACCESS);
    }
    std::fs::create_dir_all(&data).map_err(|e| format!("Cannot create {}: {e}", data.display()))?;
    log::init(&data, log::Limits::default());
    log::catch_panics();
    let fail = |line: String| {
        crate::error!("the service cannot start {}", log::kv("said", &line));
        line
    };
    let version = env!("CARGO_PKG_VERSION");
    crate::info!(
        "starting OpenXClient version={version} build={} pid={} os=\"Windows {}\" arch={} {} {} {} service={}",
        if cfg!(debug_assertions) { "debug" } else { "release" },
        std::process::id(),
        win::os_version(),
        std::env::consts::ARCH,
        log::kv("computer", &std::env::var("COMPUTERNAME").unwrap_or_default()),
        log::kv("data", &data.to_string_lossy()),
        log::kv("listen", &format!("{}://{listen}", if plain { "http" } else { "https" })),
        args.iter().any(|a| a == "--service")
    );

    for (from, name) in [(listen_from, "LISTEN"), (data_from, "DATA")] {
        if from == From::OldEnvironment {
            crate::warn!("the environment variable MC_{name} has the name of before the product was renamed: it is still read, set OXC_{name} instead");
        }
    }
    // An installation under the earlier name: a database of that name in this data folder gets
    // its new name where it is; and the folder the earlier service had by itself is copied into
    // the one this service has by itself (never into a folder that was chosen).
    let earlier = [Some(data.clone()), (data_from == From::Default).then(|| program_data().join(migrate::OLD_FOLDER))];
    let taken = earlier.into_iter().flatten().find_map(|old| migrate::take_over(&old, &data, &migrate::Checks::of_windows()));
    match &taken {
        Some(migrate::Taken::Done(said)) => crate::info!("{said}"),
        Some(migrate::Taken::Not(said)) => crate::warn!("{said}"),
        Some(migrate::Taken::Failed(said)) => crate::error!("{said}"),
        None => {}
    }

    // The data folder holds the key of the certificate and the sealed login of the service: said when others may read it.
    match win::readable_by_others(&data) {
        Ok(others) if !others.is_empty() => crate::warn!("the data folder can be read by others than SYSTEM, the Administrators and the account of the service {} {}", log::kv("folder", &data.to_string_lossy()), log::kv("readable_by", &others.join(", "))),
        Ok(_) => {}
        Err(e) => crate::warn!("who may read the data folder could not be told {}", log::kv("said", &e)),
    }
    let aside = datafolder::set_aside(&data);
    if let Some(newest) = aside.last() {
        crate::warn!("the installer found something it could not trust in the place of the data folder and set it aside: look at what is in it, then delete it {} count={}", log::kv("newest", newest), aside.len());
    }
    let store = Arc::new(Store::open(&data.join("openxclient.db")).map_err(&fail)?);
    // The level and the bounds of the log as the settings have them, from the first line on.
    let limits = api::apply_log_settings(&store);
    log::set_limits(limits);
    if matches!(taken, Some(migrate::Taken::Done(_))) {
        if let Some(said) = migrate::first_setup_is_open(&store) {
            crate::error!("{said}");
        }
    }
    if args.iter().any(|a| a == "--reset-connection") {
        store.forget_connection();
        // Not to be brought back by the data of an installation under the earlier name.
        store.set_setting(migrate::DONE, "the stored connection was removed from the command line");
        store.audit("", "Settings", "Stored connection removed from the command line", true);
        println!("The stored service account was removed.");
    }
    store.note_left_role_members();
    let address: std::net::SocketAddr = listen.parse().map_err(|_| fail(format!("'{listen}' is not an address like 0.0.0.0:5290")))?;

    // The certificate of the page, before anything is served. A PFX file someone put into tls\ is taken first.
    let tls = if plain {
        None
    } else {
        // ring builds without extra tools on Windows; the other provider needs CMake and NASM.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        match tls::take_dropped_pfx(&data) {
            Some(Ok(said)) => {
                crate::info!("{said}");
                store.audit("", "Certificate replaced", &said, true);
            }
            Some(Err(said)) => crate::error!("{said}"),
            None => {}
        }
        let (cert, key) = tls::ensure(&data).map_err(&fail)?.inspect_new(|text| if text.contains("was not usable") { crate::warn!("{text}") } else { crate::info!("{text}") });
        match tls::current(&data) {
            Ok((info, self_made)) => crate::info!("certificate of the page {} {} self_signed={self_made} not_after={} days_left={} {}", log::kv("subject", &info.subject), log::kv("names", &info.names.join(",")), info.not_after.format("%Y-%m-%d"), (info.not_after - chrono::Utc::now()).num_days(), log::kv("sha256", &info.fingerprint)),
            Err(e) => crate::warn!("certificate of the page cannot be read {}", log::kv("said", &e)),
        }
        let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(&cert, &key).await.map_err(|e| fail(format!("Cannot read the certificate {} and its key: {e}", cert.display())))?;
        Some(api::Tls { data: data.clone(), config })
    };
    let listener = tls.as_ref().map(|t| t.config.clone());

    let conn = Arc::new(Conn::new(store.clone()));
    let worker = Arc::new(Worker::default());
    let reports = Arc::new(report::Reports::new(data.join("reports"), store.clone(), conn.clone()));
    let recorders = Arc::new(recorders::Recorders::new(conn.clone(), store.clone()));
    let live = live::Live::new(conn.clone(), recorders.clone(), store.clone());
    let state = Arc::new(AppState {
        store: store.clone(),
        conn: conn.clone(),
        worker: worker.clone(),
        reports: reports.clone(),
        archive: archive::Archive::new(live.clone()),
        exports: export::Exports::new(live.clone(), data.join("exports")),
        ptz: ptz::Ptz::new(live.clone()),
        wall: wall::Wall::new(store.clone(), conn.clone()),
        live,
        recorders,
        sysstatus: sysstatus::SysStatus::default(),
        sessions: Mutex::new(HashMap::new()),
        signins: Default::default(),
        external: Default::default(),
        assistant: Default::default(),
        secure: !plain,
        tls,
        place: api::Place::new(data.clone(), &listen),
    });
    {
        let number = |key: &str, default: u64| store.setting(key).and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(default);
        let connection = store.connection();
        let (level, parts, _) = log::level();
        crate::info!(
            "settings {} {} live_max_streams={} live_max_viewers={} archive_max_sessions={} archive_max_per_user={} archive_max_cells={} exports_max_total_gb={} log_level={} {} log_file_mb={} log_keep_days={} log_total_mb={} milestone_parallel=6 permission_task_every_ms=1000",
            log::kv("milestone", connection.as_ref().map_or("(not set up)", |c| c.server_url.as_str())),
            log::kv("account", connection.as_ref().map_or("-", |c| c.username.as_str())),
            number("liveMaxStreams", 64),
            number("liveMaxViewers", 8),
            number("archiveMaxSessions", 8),
            number("archiveMaxPerUser", 2),
            number("archiveMaxCells", 16),
            number("exportsMaxTotalGb", 20),
            level.word(),
            log::kv("log_detail_of", &parts.join(",")),
            limits.file_bytes / 1048576,
            limits.keep_days,
            limits.total_bytes / 1048576
        );
        if let Some(warning) = connection.as_ref().and_then(|c| api::unencrypted(&c.server_url)) {
            crate::warn!("{warning}");
        }
    }
    let running = state.clone();
    // The worker is what applies the work schedules. Should it ever die, the whole service goes down with
    // it, so that Windows starts it again, instead of a page that answers while nothing is applied.
    let working = tokio::spawn(worker.run(store, conn));
    tokio::spawn(async move {
        if let Err(e) = working.await {
            crate::error!("the worker stopped unexpectedly, ending the service so that it is started again {}", log::kv("said", &e.to_string()));
            std::process::exit(1);
        }
    });
    let status = Arc::downgrade(&state);
    reports.csv_reports_from(Box::new(move |word| {
        let status = status.clone();
        Box::pin(async move {
            match status.upgrade() {
                Some(app) => api::csv_report(&app, word).await,
                None => Err("The service is stopping.".into()),
            }
        })
    }));
    tokio::spawn(reports.run());
    tokio::spawn(sysstatus::run(state.clone()));
    tokio::spawn(downtime::run(state.clone()));
    tokio::spawn(api::keep_tidy(state.clone()));
    tokio::spawn(state.wall.clone().run());
    tokio::spawn(changes::run(state.conn.clone()));

    let app = api::guarded(api::routes().fallback(page), &state).with_state(state);
    let handle = axum_server::Handle::new();
    let stopper = handle.clone();
    let (sockets_ended, sockets_end) = tokio::sync::oneshot::channel::<std::time::Instant>();
    tokio::spawn(async move {
        stop.await;
        let sessions = running.sessions.lock().map(|s| s.len()).unwrap_or(0);
        crate::info!("stopping: asked to stop sessions={sessions} live={} archive_sessions={} exports={} wall={} {}", running.live.figures(), running.archive.open(), running.exports.figures(), running.wall.figures(), log::kv("requests_changing_something", &api::jobs_running().join(" | ")));
        stopper.graceful_shutdown(Some(std::time::Duration::from_secs(5)));
        // The sockets end by themselves now, each through its own closing (a moving camera is told
        // to stop, a view gets its entry in Activity), while the listener lets its connections go.
        let asked = std::time::Instant::now();
        tokio::join!(running.ptz.close_all(SOCKETS_WAIT), running.archive.close_all(SOCKETS_WAIT), running.live.close_all(SOCKETS_WAIT), running.wall.close_all(SOCKETS_WAIT));
        let _ = sockets_ended.send(asked);
    });
    let served = match listener {
        None => {
            crate::info!("listening {} encrypted=false", log::kv("address", &format!("http://{listen}")));
            given_up_after(axum_server::bind(address), HEAD_WITHIN).handle(handle).serve(app.into_make_service_with_connect_info::<std::net::SocketAddr>()).await.map_err(|e| fail(format!("Cannot listen on {listen}: {e}")))
        }
        Some(config) => {
            crate::info!("listening {} encrypted=true", log::kv("address", &format!("https://{listen}")));
            given_up_after(axum_server::bind_rustls(address, config), HEAD_WITHIN).handle(handle).serve(app.into_make_service_with_connect_info::<std::net::SocketAddr>()).await.map_err(|e| fail(format!("Cannot listen on {listen}: {e}")))
        }
    };
    // Nobody is answered any more, but a change that is half way at Milestone is let to its end
    // (and to its entry in Activity) before everything is dropped.
    if served.is_ok() {
        let asked = tokio::time::timeout(SOCKETS_WAIT + std::time::Duration::from_secs(1), sockets_end).await.ok().and_then(Result::ok);
        api::finish_jobs(left_for_requests(asked.map(|at| at.elapsed()))).await;
    }
    crate::info!("stopped {} uptime_s={}", log::kv("clean", &served.is_ok().to_string()), started.elapsed().as_secs());
    served
}

/// How long a connection may take to send the head of a request. The listener has no such limit of
/// its own: anybody could hold connections open that never ask for anything.
const HEAD_WITHIN: std::time::Duration = std::time::Duration::from_secs(30);

/// The server with that limit: for the first request (HTTP/2 too) and for every later one of HTTP/1.
fn given_up_after<T>(server: axum_server::Server<std::net::SocketAddr, T>, wait: std::time::Duration) -> axum_server::Server<std::net::SocketAddr, T> {
    let mut server = server.first_request_timeout(wait);
    server.http_builder().http1().header_read_timeout(wait);
    server
}

/// How long the service takes to stop at most, from the moment it is asked: the sockets first,
/// then the requests that are still changing something get what is left of it. Windows Installer
/// waits 30 seconds for a service to stop and gives up an upgrade or a removal after that, and
/// Windows itself gives services about 20 seconds when the computer shuts down.
const STOP_WITHIN: std::time::Duration = std::time::Duration::from_secs(25);
/// How long it waits for the live, archive and PTZ sockets to end: a stop of a camera that times
/// out once (4 s) is tried again within it.
const SOCKETS_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
/// What the service manager is told while the service stops: it is done within this.
const STOP_HINT: std::time::Duration = std::time::Duration::from_secs(30);

/// How long requests that are still changing something are waited for, when the sockets took
/// `passed` of the stop (None: they did not say that they ended).
fn left_for_requests(passed: Option<std::time::Duration>) -> std::time::Duration {
    STOP_WITHIN.saturating_sub(passed.unwrap_or(SOCKETS_WAIT + std::time::Duration::from_secs(1)))
}

/// Running under the Windows service manager: it starts the process, and its stop ends the server.
mod service {
    use std::ffi::OsString;
    use std::time::Duration;

    use windows_service::service::{ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType};
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    use windows_service::{define_windows_service, service_dispatcher};

    use super::SERVICE_NAME;

    define_windows_service!(ffi_main, service_main);

    pub fn start() -> windows_service::Result<()> {
        service_dispatcher::start(SERVICE_NAME, ffi_main)
    }

    fn status(state: ServiceState, exit: u32, checkpoint: u32) -> ServiceStatus {
        ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: if state == ServiceState::Running { ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN } else { ServiceControlAccept::empty() },
            exit_code: ServiceExitCode::Win32(exit),
            checkpoint,
            // Stopping waits for open connections and for changes that are half way (see `STOP_WITHIN`).
            wait_hint: if state == ServiceState::StopPending { super::STOP_HINT } else { Duration::from_secs(10) },
            process_id: None,
        }
    }

    fn service_main(_arguments: Vec<OsString>) {
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let tx = std::sync::Mutex::new(Some(tx));
        let handler = move |control| match control {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                if let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) {
                    let _ = tx.send(());
                }
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        };
        let Ok(handle) = service_control_handler::register(SERVICE_NAME, handler) else { return };
        let _ = handle.set_service_status(status(ServiceState::Running, 0, 0));
        // Whether the service has stopped: held while a state is told, so that "stopping" is never told after "stopped".
        let stopped = std::sync::Arc::new(std::sync::Mutex::new(false));
        let stopping = stopped.clone();
        // The arguments of the process (not those of the start request) carry --listen and --data.
        let args: Vec<String> = std::env::args().skip(1).collect();
        let stop = async move {
            let _ = rx.await;
            // The service manager (and an installer that waits for it) is told every second that the stop goes on.
            std::thread::spawn(move || {
                for checkpoint in 1.. {
                    {
                        let stopped = stopping.lock().unwrap_or_else(|e| e.into_inner());
                        if *stopped {
                            return;
                        }
                        let _ = handle.set_service_status(status(ServiceState::StopPending, 0, checkpoint));
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            });
        };
        let result = super::runtime().block_on(super::run(args, stop));
        let mut stopped = stopped.lock().unwrap_or_else(|e| e.into_inner());
        *stopped = true;
        let _ = handle.set_service_status(status(ServiceState::Stopped, if result.is_ok() { 0 } else { 1 }, 0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_comes_from_the_command_line_then_the_new_variable_then_the_old_one() {
        let args: Vec<String> = ["--listen", "0.0.0.0:1"].iter().map(|a| a.to_string()).collect();
        let both = |name: &str| Some(name.to_string());
        let old = |name: &str| name.starts_with("MC_").then(|| name.to_string());
        assert_eq!(setting(&args, "--listen", "LISTEN", "d", both), ("0.0.0.0:1".to_string(), From::Argument));
        assert_eq!(setting(&args, "--data", "DATA", "d", both), ("OXC_DATA".to_string(), From::Environment));
        assert_eq!(setting(&args, "--data", "DATA", "d", old), ("MC_DATA".to_string(), From::OldEnvironment));
        assert_eq!(setting(&args, "--data", "DATA", "d", |_| None), ("d".to_string(), From::Default));
    }

    #[test]
    fn the_service_stops_within_what_windows_installer_waits_for() {
        let s = std::time::Duration::from_secs;
        // The sockets, then the requests: together never more than the bound, which is under the hint and the 30 seconds of the installer.
        assert!(SOCKETS_WAIT < STOP_WITHIN && STOP_WITHIN < STOP_HINT && STOP_HINT <= s(30));
        assert_eq!((left_for_requests(Some(s(0))), left_for_requests(Some(s(10))), left_for_requests(Some(s(40))), left_for_requests(None)), (s(25), s(15), s(0), s(14)));
    }

    #[tokio::test]
    async fn a_connection_that_never_ends_the_head_of_its_request_is_closed() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let handle = axum_server::Handle::new();
        let server = given_up_after(axum_server::bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0))), std::time::Duration::from_millis(200)).handle(handle.clone());
        tokio::spawn(server.serve(axum::Router::<()>::new().into_make_service()));
        let mut slow = tokio::net::TcpStream::connect(handle.listening().await.unwrap()).await.unwrap();
        slow.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nX: ").await.unwrap();
        let mut said = vec![];
        tokio::time::timeout(std::time::Duration::from_secs(5), slow.read_to_end(&mut said)).await.expect("the connection is closed").ok();
    }

    #[test]
    fn the_page_can_be_installed_as_an_app() {
        assert_eq!(content_type("manifest.webmanifest"), "application/manifest+json");
        assert_eq!((content_type("icons/icon-192.png"), content_type("favicon.svg"), content_type("js/app.js").starts_with("text/javascript") || content_type("js/app.js").starts_with("application/javascript")), ("image/png".to_string(), "image/svg+xml".to_string(), true));
        // The manifest names what a browser asks of an installable page, and every icon it names is there.
        let manifest: serde_json::Value = serde_json::from_slice(&Web::get("manifest.webmanifest").expect("the manifest is part of the page").data).unwrap();
        assert_eq!((&manifest["name"], &manifest["start_url"], &manifest["display"]), (&serde_json::json!("OpenXClient"), &serde_json::json!("/"), &serde_json::json!("standalone")));
        let icons = manifest["icons"].as_array().unwrap();
        for size in ["192x192", "512x512"] {
            assert!(icons.iter().any(|i| i["sizes"] == size && i["type"] == "image/png" && i["purpose"] == "any"), "a PNG of {size}");
            assert!(icons.iter().any(|i| i["sizes"] == size && i["purpose"] == "maskable"), "a maskable icon of {size}");
        }
        for icon in icons {
            let file = Web::get(icon["src"].as_str().unwrap()).unwrap_or_else(|| panic!("{} is missing", icon["src"]));
            if icon["type"] == "image/png" {
                // A PNG says its size in its first chunk.
                let (w, h) = (u32::from_be_bytes(file.data[16..20].try_into().unwrap()), u32::from_be_bytes(file.data[20..24].try_into().unwrap()));
                assert_eq!(format!("{w}x{h}"), icon["sizes"].as_str().unwrap(), "{}", icon["src"]);
            }
        }
        let index = String::from_utf8(Web::get("index.html").unwrap().data.to_vec()).unwrap();
        assert!(index.contains("<link rel=\"manifest\" href=\"manifest.webmanifest\">") && index.contains("name=\"theme-color\""));
    }
}
