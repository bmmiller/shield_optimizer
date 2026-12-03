//! ATV Optimizer as a web app: the desktop UI served to a browser, with every
//! `invoke()` dispatched to the desktop app's real command layer.
//!
//! Commands go through `atv_optimizer_lib::invoke_handler`, the handler table
//! the desktop app registers, on a Tauri `MockRuntime` app (no window or
//! webview), with the same state the desktop app builds
//! (`atv_optimizer_lib::headless_state`). The frontend side is
//! `src/lib/web-bridge.ts`, built with `VITE_WEB=1`.
//!
//! Configuration (environment):
//!   ATVOPT_PORT      port to listen on (default 8080)
//!   ATVOPT_HOST      address to bind (default 0.0.0.0)
//!   ATVOPT_PASSWORD  require this password: a sign-in page sets a session
//!                    cookie (scripts may send it by HTTP Basic auth instead)
//!   ATVOPT_UI_DIR    the built frontend (default ./build)
//!   ATVOPT_IMAGE_VERSION  this build's own version (the Docker image's), shown
//!                    in the log and /api/info. The UI shows the app's version.
//!   XDG_DATA_HOME    data root: app data in ATVOptimizer/, plus apks/,
//!                    uploads/ and downloads/ for files moved through the browser

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use futures_util::{Stream, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::ipc::InvokeResponseBody;
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{Manager, WebviewWindowBuilder};
use tokio::io::AsyncWriteExt;
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;
use tokio_util::io::ReaderStream;
use tower_http::services::{ServeDir, ServeFile};

use atv_optimizer_core::commands::AppState;
use atv_optimizer_lib::commands::{adb_engine::AdbEngineControl, diagnostics, quit};

type MockWebview = tauri::WebviewWindow<tauri::test::MockRuntime>;

struct Server {
    webview: MockWebview,
    /// Progress messages from `tauri::ipc::Channel` arguments, as JSON text.
    channel: broadcast::Sender<String>,
    password: Option<String>,
    /// The session cookie's value while `password` is set: HMAC-SHA256 of the
    /// password under a key kept in the data folder, so sessions survive a
    /// restart and end when the password changes.
    session: Option<String>,
    /// Where uploads, download folders and the APK folder live.
    files_root: PathBuf,
    /// Paths `/api/download` may serve from.
    download_roots: Vec<PathBuf>,
    counter: AtomicU64,
    /// Last upstream release check, and when it was made.
    upstream: tokio::sync::Mutex<Option<(std::time::Instant, Value)>>,
}

/// Commands answered here instead of dispatched: they reach the host desktop
/// or the self-updater, neither of which exists in a container.
fn intercepted(cmd: &str) -> Option<Value> {
    Some(match cmd {
        // The image is updated by pulling a new one, not by the app.
        "check_for_update" => json!({
            "current": atv_optimizer_lib::VERSION,
            "latest": null,
            "update_available": false,
            "url": "https://github.com/bryanroscoe/shield_optimizer/releases",
            "current_notes": null,
        }),
        // "flatpak" makes the UI skip the self-updater entirely.
        "update_channel" => json!("flatpak"),
        "open_log_dir" | "open_local_network_settings" => Value::Null,
        "local_network_access" => json!({"status": "not_applicable"}),
        _ => return None,
    })
}

#[derive(Deserialize)]
struct InvokeBody {
    cmd: String,
    #[serde(default)]
    args: Value,
}

async fn invoke(State(s): State<Arc<Server>>, Json(body): Json<InvokeBody>) -> Json<Value> {
    if let Some(v) = intercepted(&body.cmd) {
        return Json(json!({"ok": true, "value": v}));
    }
    let args = if body.args.is_null() {
        json!({})
    } else {
        body.args
    };
    let request = InvokeRequest {
        cmd: body.cmd.clone(),
        callback: tauri::ipc::CallbackFn(0),
        error: tauri::ipc::CallbackFn(1),
        url: "tauri://localhost".parse().expect("static url"),
        body: tauri::ipc::InvokeBody::Json(args),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    };
    let webview = s.webview.clone();
    let response = tokio::task::spawn_blocking(move || get_ipc_response(&webview, request)).await;
    Json(match response {
        Ok(Ok(body)) => {
            json!({"ok": true, "value": body.deserialize::<Value>().unwrap_or(Value::Null)})
        }
        Ok(Err(error)) => json!({"ok": false, "error": error}),
        Err(e) => {
            tracing::error!(cmd = %body.cmd, error = %e, "command panicked");
            json!({"ok": false, "error": format!("{} failed: {e}", body.cmd)})
        }
    })
}

/// Server-sent events carrying `Channel` messages: `{id, index, message}`.
async fn channel_events(
    State(s): State<Arc<Server>>,
) -> Sse<impl Stream<Item = Result<Event, std::convert::Infallible>>> {
    let stream = BroadcastStream::new(s.channel.subscribe())
        .filter_map(|m| async move { m.ok().map(|text| Ok(Event::default().data(text))) });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn info(State(s): State<Arc<Server>>) -> Json<Value> {
    Json(json!({
        "version": atv_optimizer_lib::VERSION,
        "image_version": image_version(),
        "auth": s.password.is_some(),
        "apk_dir": s.files_root.join("apks"),
    }))
}

/// The newest upstream release, for the header's version line. Uses the
/// desktop app's own release lookup (upstream's `v2-*` GitHub releases) and
/// caches it, since GitHub allows 60 unauthenticated requests an hour: six
/// hours after a successful check, ten minutes after a failed one.
async fn upstream(State(s): State<Arc<Server>>) -> Json<Value> {
    let mut cached = s.upstream.lock().await;
    if let Some((at, value)) = cached.as_ref() {
        let ttl = if value["latest"].is_null() {
            600
        } else {
            6 * 3600
        };
        if at.elapsed() < Duration::from_secs(ttl) {
            return Json(value.clone());
        }
    }
    let value = match atv_optimizer_lib::commands::update::check_for_update().await {
        Ok(found) => json!({
            "current": found.current,
            "latest": found.latest,
            "update_available": found.update_available,
            "url": found.latest.as_ref().map(|v| format!("{}/tag/v2-{v}", found.url)),
        }),
        Err(_) => {
            json!({ "current": atv_optimizer_lib::VERSION, "latest": null, "update_available": false, "url": null })
        }
    };
    *cached = Some((std::time::Instant::now(), value.clone()));
    Json(value)
}

/// Keeps a browser-supplied name to one plain path component.
fn safe_name(name: &str) -> String {
    let base = Path::new(name)
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().to_string()),
            _ => None,
        })
        .next_back()
        .unwrap_or_default();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || c == '/' || c == '\\' {
                '_'
            } else {
                c
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "file".into()
    } else {
        cleaned
    }
}

impl Server {
    /// A new, empty directory under `files_root/<kind>/`.
    fn fresh_dir(&self, kind: &str) -> std::io::Result<PathBuf> {
        let stamp = unix_seconds();
        let n = self.counter.fetch_add(1, Ordering::Relaxed);
        let dir = self.files_root.join(kind).join(format!("{stamp}-{n}"));
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    fn may_download(&self, path: &Path) -> bool {
        self.download_roots
            .iter()
            .any(|root| path.starts_with(root))
    }
}

fn unix_seconds() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    secs.to_string()
}

#[derive(Deserialize)]
struct UploadQuery {
    name: String,
}

/// Saves a file the browser picked; the app then works with its path.
async fn upload(
    State(s): State<Arc<Server>>,
    Query(q): Query<UploadQuery>,
    body: Body,
) -> Result<Json<Value>, (StatusCode, String)> {
    let err = |e: std::io::Error| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    let dir = s.fresh_dir("uploads").map_err(err)?;
    let path = dir.join(safe_name(&q.name));
    let mut file = tokio::fs::File::create(&path).await.map_err(err)?;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
        file.write_all(&chunk).await.map_err(err)?;
    }
    file.flush().await.map_err(err)?;
    Ok(Json(json!({"path": path})))
}

#[derive(Deserialize)]
struct FolderQuery {
    #[serde(default)]
    kind: Option<String>,
}

/// An empty server folder standing in for a "choose a folder" dialog; the
/// browser downloads what the command writes there.
async fn folder(
    State(s): State<Arc<Server>>,
    Query(q): Query<FolderQuery>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let kind = match q.kind.as_deref() {
        Some("apks") => {
            let dir = s.files_root.join("apks");
            std::fs::create_dir_all(&dir)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            return Ok(Json(json!({"path": dir})));
        }
        _ => "downloads",
    };
    let dir = s
        .fresh_dir(kind)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({"path": dir})))
}

#[derive(Deserialize)]
struct DownloadQuery {
    path: String,
}

/// Sends a file the app wrote, or a folder as a zip (a lone file in a folder
/// is sent as itself).
async fn download(
    State(s): State<Arc<Server>>,
    Query(q): Query<DownloadQuery>,
) -> Result<Response, (StatusCode, String)> {
    let not_found = || (StatusCode::NOT_FOUND, "No such file.".to_string());
    let mut path = std::fs::canonicalize(&q.path).map_err(|_| not_found())?;
    if !s.may_download(&path) {
        return Err((StatusCode::FORBIDDEN, "Outside the data folder.".into()));
    }
    if path.is_dir() {
        let entries: Vec<PathBuf> = std::fs::read_dir(&path)
            .map_err(|_| not_found())?
            .flatten()
            .map(|e| e.path())
            .collect();
        if entries.is_empty() {
            return Err((StatusCode::NOT_FOUND, "The folder is empty.".into()));
        }
        path = if entries.len() == 1 && entries[0].is_file() {
            entries[0].clone()
        } else {
            let dir = path.clone();
            let zip_dir = s
                .fresh_dir("zips")
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            let name = format!(
                "{}.zip",
                safe_name(&dir.file_name().unwrap_or_default().to_string_lossy())
            );
            let out = zip_dir.join(name);
            let target = out.clone();
            tokio::task::spawn_blocking(move || zip_dir_to(&dir, &target))
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            out
        };
    }
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|_| not_found())?;
    let len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let name = safe_name(&path.file_name().unwrap_or_default().to_string_lossy());
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    let disposition = format!("attachment; filename=\"{}\"", name.replace('"', "_"));
    if let Ok(v) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok((headers, Body::from_stream(ReaderStream::new(file))).into_response())
}

fn zip_dir_to(dir: &Path, out: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let file = std::fs::File::create(out)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(true);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current)?.flatten() {
            let path = entry.path();
            let rel = path
                .strip_prefix(dir)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if path.is_dir() {
                zip.add_directory(format!("{rel}/"), options)
                    .map_err(std::io::Error::other)?;
                stack.push(path);
            } else {
                zip.start_file(rel, options)
                    .map_err(std::io::Error::other)?;
                let mut src = std::fs::File::open(&path)?;
                std::io::copy(&mut src, &mut zip)?;
            }
        }
    }
    zip.finish().map_err(std::io::Error::other)?.flush()
}

const SESSION_COOKIE: &str = "atvopt_session";
const LOGIN_PAGE: &str = include_str!("login.html");

/// When `ATVOPT_PASSWORD` is set, every request needs the session cookie from
/// the sign-in page, or the password by HTTP Basic auth (any user name, for
/// scripts). Pages without one go to /login; API calls get 401. No
/// `WWW-Authenticate` header, so browsers never show their own prompt.
async fn require_password(State(s): State<Arc<Server>>, request: Request, next: Next) -> Response {
    let (Some(expected), Some(session)) = (s.password.as_deref(), s.session.as_deref()) else {
        return next.run(request).await;
    };
    let path = request.uri().path();
    if matches!(path, "/login" | "/logout" | "/favicon.png") {
        return next.run(request).await;
    }
    let headers = request.headers();
    let by_cookie = cookie(headers, SESSION_COOKIE)
        .is_some_and(|c| constant_time_eq(c.as_bytes(), session.as_bytes()));
    let by_basic = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Basic "))
        .and_then(|b| {
            base64::engine::general_purpose::STANDARD
                .decode(b.trim())
                .ok()
        })
        .and_then(|raw| String::from_utf8(raw).ok())
        .and_then(|pair| pair.split_once(':').map(|(_, p)| p.to_string()))
        .is_some_and(|p| constant_time_eq(p.as_bytes(), expected.as_bytes()));
    if by_cookie || by_basic {
        let mut response = next.run(request).await;
        // Pages must come back to the server each time, or a browser that
        // signed out still shows the app from its cache.
        let is_html = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/html"));
        if is_html {
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        }
        response
    } else if path.starts_with("/api/") {
        (StatusCode::UNAUTHORIZED, "Sign in first.").into_response()
    } else {
        redirect("/login")
    }
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

fn redirect(to: &str) -> Response {
    (StatusCode::SEE_OTHER, [(header::LOCATION, to.to_string())]).into_response()
}

#[derive(Deserialize)]
struct LoginQuery {
    error: Option<String>,
}

async fn login_page(State(s): State<Arc<Server>>, Query(q): Query<LoginQuery>) -> Response {
    if s.password.is_none() {
        return redirect("/");
    }
    let error = if q.error.is_some() {
        r#"<p class="error" role="alert">Wrong password.</p>"#
    } else {
        ""
    };
    (
        [(header::CACHE_CONTROL, "no-store")],
        axum::response::Html(LOGIN_PAGE.replace("<!--ERROR-->", error)),
    )
        .into_response()
}

#[derive(Deserialize)]
struct LoginForm {
    password: String,
}

async fn login(State(s): State<Arc<Server>>, axum::Form(form): axum::Form<LoginForm>) -> Response {
    let (Some(expected), Some(session)) = (s.password.as_deref(), s.session.as_deref()) else {
        return redirect("/");
    };
    if !constant_time_eq(form.password.as_bytes(), expected.as_bytes()) {
        // Slows down guessing.
        tokio::time::sleep(Duration::from_secs(1)).await;
        tracing::warn!("sign-in with a wrong password");
        return redirect("/login?error=1");
    }
    let mut response = redirect("/");
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&format!(
            "{SESSION_COOKIE}={session}; Path=/; HttpOnly; SameSite=Lax; Max-Age=2592000"
        ))
        .expect("cookie header"),
    );
    response
}

async fn logout() -> Response {
    let mut response = redirect("/login");
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static("atvopt_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0"),
    );
    response
}

/// The built-in ADB engine only uses its key when the app data folder, its
/// `native-adb` folder and the key are owned by this user with private
/// permissions (`src-tauri/src/adb/identity.rs`). Copying a data volume
/// around easily changes owners and modes, and the engine then falls back to
/// Google platform-tools, so put them back before the engine starts. Symbolic
/// links are left alone: the engine refuses those on purpose.
fn repair_identity_permissions(app_data: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // Neither call has preconditions or side effects.
        let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
        let fix = |path: &Path, mode: Box<dyn Fn(u32) -> u32>| {
            let Ok(meta) = std::fs::symlink_metadata(path) else {
                return;
            };
            if meta.file_type().is_symlink() {
                return;
            }
            if meta.uid() != uid {
                match std::os::unix::fs::lchown(path, Some(uid), Some(gid)) {
                    Ok(()) => {
                        tracing::warn!("{}: owner was {}, set to {uid}", path.display(), meta.uid())
                    }
                    Err(e) => tracing::warn!("{}: could not change its owner: {e}", path.display()),
                }
            }
            let current = meta.mode() & 0o7777;
            let wanted = mode(current);
            if wanted != current {
                match std::fs::set_permissions(path, std::fs::Permissions::from_mode(wanted)) {
                    Ok(()) => tracing::warn!(
                        "{}: mode was {current:o}, set to {wanted:o}",
                        path.display()
                    ),
                    Err(e) => tracing::warn!("{}: could not change its mode: {e}", path.display()),
                }
            }
        };
        fix(app_data, Box::new(|m| m & !0o022));
        let private = app_data.join("native-adb");
        if !std::fs::symlink_metadata(&private).is_ok_and(|m| m.is_dir()) {
            return;
        }
        fix(&private, Box::new(|_| 0o700));
        if let Ok(entries) = std::fs::read_dir(&private) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_file()) {
                    fix(&entry.path(), Box::new(|_| 0o600));
                }
            }
        }
    }
    #[cfg(not(unix))]
    let _ = app_data;
}

/// The session cookie's value for `password`: HMAC-SHA256 under a random key
/// created once in the data folder.
fn session_token(app_data: &Path, password: &str) -> String {
    use hmac::{Hmac, Mac};
    let key_file = app_data.join("web-session.key");
    let key = std::fs::read(&key_file)
        .ok()
        .filter(|k| k.len() == 32)
        .unwrap_or_else(|| {
            let mut key = vec![0u8; 32];
            std::fs::File::open("/dev/urandom")
                .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut key))
                .expect("read /dev/urandom");
            if let Err(e) = std::fs::write(&key_file, &key) {
                tracing::warn!("could not save {}: {e}", key_file.display());
            }
            key
        });
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(&key).expect("HMAC key");
    mac.update(password.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn image_version() -> String {
    env_or("ATVOPT_IMAGE_VERSION", "dev")
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}

fn main() {
    let port: u16 = env_or("ATVOPT_PORT", "8080").parse().unwrap_or_else(|_| {
        eprintln!("ATVOPT_PORT must be a port number");
        std::process::exit(2);
    });
    let host = env_or("ATVOPT_HOST", "0.0.0.0");
    let ui_dir = PathBuf::from(env_or("ATVOPT_UI_DIR", "build"));
    let password = std::env::var("ATVOPT_PASSWORD")
        .ok()
        .filter(|p| !p.is_empty());

    let data_root = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("data"));
    let app_data = data_root.join("ATVOptimizer");
    std::fs::create_dir_all(&app_data).expect("create the data folder");
    atv_optimizer_lib::rename::set_session_data_dir(app_data.clone());
    let files_root = data_root.clone();
    for dir in ["apks", "uploads", "downloads"] {
        let _ = std::fs::create_dir_all(files_root.join(dir));
    }
    // Zips are rebuilt on demand; earlier ones are dead weight.
    let _ = std::fs::remove_dir_all(files_root.join("zips"));

    let log_control = diagnostics::init_logging(&app_data);
    repair_identity_permissions(&app_data);
    if !ui_dir.join("index.html").is_file() {
        tracing::error!(dir = %ui_dir.display(), "no built UI; set ATVOPT_UI_DIR");
    }

    let (state, engine_control): (AppState, AdbEngineControl) =
        tauri::async_runtime::block_on(atv_optimizer_lib::headless_state(app_data.clone()));

    let (channel_tx, _) = broadcast::channel::<String>(1024);
    let intercept_tx = channel_tx.clone();
    let app = mock_builder()
        .manage(state)
        .manage(log_control)
        .manage(quit::AdbQuitControl::default())
        .manage(engine_control)
        .channel_interceptor(move |_webview, callback, index, body| {
            let message = match body {
                InvokeResponseBody::Json(text) => serde_json::from_str::<Value>(text)
                    .unwrap_or_else(|_| Value::String(text.clone())),
                InvokeResponseBody::Raw(bytes) => json!(bytes),
            };
            let _ = intercept_tx
                .send(json!({"id": callback.0, "index": index, "message": message}).to_string());
            true
        })
        .invoke_handler(atv_optimizer_lib::invoke_handler())
        .build(mock_context(noop_assets()))
        .expect("build the app");
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("create the command webview");

    let mut download_roots = vec![std::fs::canonicalize(&data_root).unwrap_or(data_root.clone())];
    if let Some(home) = dirs::home_dir().and_then(|h| std::fs::canonicalize(h).ok()) {
        download_roots.push(home);
    }
    let server = Arc::new(Server {
        webview,
        channel: channel_tx,
        session: password.as_deref().map(|p| session_token(&app_data, p)),
        password,
        files_root,
        download_roots,
        counter: AtomicU64::new(0),
        upstream: tokio::sync::Mutex::new(None),
    });

    let static_files = ServeDir::new(&ui_dir).fallback(ServeFile::new(ui_dir.join("index.html")));
    let router = Router::new()
        .route("/api/invoke", post(invoke))
        .route("/api/channel", get(channel_events))
        .route("/login", get(login_page).post(login))
        .route("/logout", get(logout).post(logout))
        .route("/api/info", get(info))
        .route("/api/upstream", get(upstream))
        .route(
            "/api/upload",
            post(upload).layer(DefaultBodyLimit::disable()),
        )
        .route("/api/folder", post(folder))
        .route("/api/download", get(download))
        .fallback_service(static_files)
        .layer(middleware::from_fn_with_state(
            server.clone(),
            require_password,
        ))
        .with_state(server.clone());

    tauri::async_runtime::block_on(async move {
        let listener = tokio::net::TcpListener::bind((host.as_str(), port))
            .await
            .unwrap_or_else(|e| {
                eprintln!("can't listen on {host}:{port}: {e}");
                std::process::exit(1);
            });
        let auth = if server.password.is_some() {
            "password required"
        } else {
            "no password"
        };
        let app_version = atv_optimizer_lib::VERSION;
        let image = image_version();
        tracing::info!(%host, port, auth, app_version, %image, "ATV Optimizer web app listening");
        println!(
            "ATV Optimizer {app_version} (web image {image}) listening on http://{host}:{port} ({auth})"
        );
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(shutdown_signal())
            .await;

        // Same cleanup as quitting the desktop app.
        let state = app.state::<AppState>();
        let control = app.state::<quit::AdbQuitControl>();
        let _ = tokio::time::timeout(
            Duration::from_secs(10),
            quit::stop_adb_server_on_quit(state.inner(), control.inner()),
        )
        .await;
        app.state::<diagnostics::LogControl>().flush_and_close();
    });
}
