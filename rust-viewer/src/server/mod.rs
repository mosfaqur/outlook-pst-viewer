use crate::config::{
    format_size, safe_header_filename, AppConfig, BASE_PHYSICAL_PST, COMBINED_ALIAS,
    HISTORICAL_PHYSICAL_PST,
};
use crate::db::DbManager;
use crate::preview;
use crate::pst::{guess_mime, FolderNode, PstHandle};
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncWriteExt;

#[derive(RustEmbed)]
#[folder = "../static"]
struct StaticAssets;

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub db: DbManager,
    pub inner: Arc<Mutex<ServerInner>>,
}

pub struct ServerInner {
    pub configured_psts: Vec<String>,
    pub enabled_psts: Vec<String>,
    pub hidden_psts: HashSet<String>,
    pub parsers_pool: HashMap<String, PstHandle>,
    pub pst_errors: HashMap<String, String>,
}

impl AppState {
    pub fn new(config: AppConfig, db: DbManager) -> Self {
        Self {
            config,
            db,
            inner: Arc::new(Mutex::new(ServerInner {
                configured_psts: Vec::new(),
                enabled_psts: Vec::new(),
                hidden_psts: HashSet::new(),
                parsers_pool: HashMap::new(),
                pst_errors: HashMap::new(),
            })),
        }
    }

    pub fn enabled_paths(&self) -> Vec<String> {
        self.inner.lock().unwrap().enabled_psts.clone()
    }

    pub fn active_summary(&self) -> (Option<String>, Option<String>) {
        let enabled = self.enabled_paths();
        if enabled.is_empty() {
            return (None, None);
        }
        if enabled.len() == 1 {
            let p = &enabled[0];
            let fname = Path::new(p)
                .file_name()
                .and_then(|s| s.to_str())
                .map(str::to_string);
            return (Some(p.clone()), fname);
        }
        (
            Some(format!("multi://{}", enabled.len())),
            Some(format!("{} PSTs Enabled", enabled.len())),
        )
    }

    fn persist_profiles(&self) {
        let (configured, enabled) = {
            let g = self.inner.lock().unwrap();
            (g.configured_psts.clone(), g.enabled_psts.clone())
        };
        self.db.save_pst_profiles(&configured, &enabled);
    }

    pub fn init_default_pst(&self) {
        if let Some(ref p) = self.config.initial_pst {
            if p.exists() {
                if let Err(e) = self.init_pst(&p.to_string_lossy()) {
                    eprintln!("Warning: failed to open initial PST {:?}: {e}", p);
                }
                return;
            }
        }

        let saved_profiles = self.db.load_pst_profiles();
        if !saved_profiles.is_empty() {
            let mut to_index = Vec::new();
            let mut restored_configured = Vec::new();
            let mut restored_enabled = Vec::new();
            let mut restored_errors = HashMap::new();

            for (raw_path, enabled) in saved_profiles {
                if raw_path == COMBINED_ALIAS || raw_path.contains("Combined") {
                    if self.db.count_messages_for_pst(COMBINED_ALIAS) > 0 {
                        if !restored_configured.contains(&COMBINED_ALIAS.to_string()) {
                            restored_configured.push(COMBINED_ALIAS.to_string());
                        }
                        if enabled && !restored_enabled.contains(&COMBINED_ALIAS.to_string()) {
                            restored_enabled.push(COMBINED_ALIAS.to_string());
                        }
                    }
                    continue;
                }

                let path_obj = Path::new(&raw_path);
                if let Some(parent) = path_obj.parent() {
                    self.config.add_search_dir(parent);
                }
                let canon = std::fs::canonicalize(path_obj).unwrap_or_else(|_| path_obj.to_path_buf());
                let canon_str = canon.to_string_lossy().into_owned();
                if !restored_configured.contains(&canon_str) {
                    restored_configured.push(canon_str.clone());
                }
                if enabled {
                    match self.get_or_open_parser_res(&canon_str) {
                        Ok(h) => {
                            if !restored_enabled.contains(&canon_str) {
                                restored_enabled.push(canon_str);
                            }
                            to_index.push(h);
                        }
                        Err(e) => {
                            restored_errors.insert(canon_str, e);
                        }
                    }
                }
            }

            {
                let mut guard = self.inner.lock().unwrap();
                guard.configured_psts = restored_configured;
                guard.enabled_psts = restored_enabled;
                for (k, v) in restored_errors {
                    guard.pst_errors.insert(k, v);
                }
            }
            for h in to_index {
                self.db.start_indexing(h, false);
            }
            return;
        }

        if self.db.count_messages_for_pst(COMBINED_ALIAS) > 0 {
            let _ = self.init_pst(COMBINED_ALIAS);
            return;
        }
        if let Some(p) = self.find_physical_default_pst() {
            let _ = self.init_pst(&p.to_string_lossy());
        }
    }

    fn find_physical_default_pst(&self) -> Option<PathBuf> {
        let mut candidates: Vec<(PathBuf, u64)> = Vec::new();
        let mut seen = HashSet::new();
        for dir in &self.config.get_search_dirs() {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let fname_os = entry.file_name();
                    let fname_str = fname_os.to_string_lossy();
                    let lower = fname_str.to_ascii_lowercase();
                    if (!lower.ends_with(".pst") && !lower.ends_with(".ost"))
                        || fname_str.contains("Combined")
                    {
                        continue;
                    }
                    let Ok(ft) = entry.file_type() else {
                        continue;
                    };
                    if !ft.is_file() && !ft.is_symlink() {
                        continue;
                    }
                    let p = if ft.is_symlink() {
                        std::fs::canonicalize(entry.path()).unwrap_or_else(|_| entry.path())
                    } else {
                        dir.join(&fname_os)
                    };
                    if seen.insert(p.clone()) {
                        let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                        candidates.push((p, sz));
                    }
                }
            }
        }
        candidates.sort_by(|a, b| b.1.cmp(&a.1));
        candidates.into_iter().next().map(|(p, _)| p)
    }

    fn log_error(&self, msg: &str) {
        eprintln!("{msg}");
        #[cfg(target_os = "windows")]
        {
            use std::io::Write;
            let base = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("OutlookPstViewer");
            let _ = std::fs::create_dir_all(&base);
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(base.join("viewer.log"))
            {
                let _ = writeln!(f, "{msg}");
            }
        }
    }

    fn get_or_open_parser_res(&self, pst_path: &str) -> Result<PstHandle, String> {
        if pst_path.is_empty() {
            return Err("Empty PST path".to_string());
        }
        let canon = std::fs::canonicalize(pst_path).unwrap_or_else(|_| PathBuf::from(pst_path));
        let key = canon.to_string_lossy().into_owned();
        {
            let guard = self.inner.lock().unwrap();
            if let Some(existing) = guard.parsers_pool.get(&key) {
                if existing.is_alive() {
                    return Ok(existing.clone());
                }
            }
        }
        if !canon.exists() {
            return Err(format!("PST/OST file not found: {key}"));
        }
        match PstHandle::open(&canon) {
            Ok(h) => {
                let mut guard = self.inner.lock().unwrap();
                guard.parsers_pool.insert(key, h.clone());
                Ok(h)
            }
            Err(e) => {
                self.log_error(&format!("Error opening PST {key}: {e}"));
                Err(e)
            }
        }
    }

    fn get_or_open_parser(&self, pst_path: &str) -> Option<PstHandle> {
        self.get_or_open_parser_res(pst_path).ok()
    }

    pub fn init_pst(&self, pst_path: &str) -> Result<(), String> {
        if pst_path == COMBINED_ALIAS || pst_path.contains("Combined") {
            let base = self
                .find_physical_default_pst()
                .and_then(|p| self.get_or_open_parser(&p.to_string_lossy()));
            let _ = base;
            let mut guard = self.inner.lock().unwrap();
            if !guard.configured_psts.contains(&COMBINED_ALIAS.to_string()) {
                guard.configured_psts.push(COMBINED_ALIAS.to_string());
            }
            guard.enabled_psts = vec![COMBINED_ALIAS.to_string()];
            guard.pst_errors.remove(COMBINED_ALIAS);
            drop(guard);
            self.persist_profiles();
            return Ok(());
        }

        let canon = std::fs::canonicalize(pst_path).unwrap_or_else(|_| PathBuf::from(pst_path));
        let canon_str = canon.to_string_lossy().into_owned();
        {
            let mut guard = self.inner.lock().unwrap();
            guard.hidden_psts.remove(&canon_str);
            if !guard.configured_psts.contains(&canon_str) {
                guard.configured_psts.push(canon_str.clone());
            }
        }
        let handle = match self.get_or_open_parser_res(&canon_str) {
            Ok(h) => h,
            Err(e) => {
                self.inner
                    .lock()
                    .unwrap()
                    .pst_errors
                    .insert(canon_str, e.clone());
                return Err(e);
            }
        };

        {
            let mut guard = self.inner.lock().unwrap();
            guard.pst_errors.remove(&canon_str);
            guard.enabled_psts = vec![canon_str];
        }

        self.persist_profiles();
        self.db.start_indexing(handle, false);
        Ok(())
    }

    pub fn toggle_pst(&self, pst_path: &str, enabled: bool) -> Result<(), String> {
        if pst_path == COMBINED_ALIAS || pst_path.contains("Combined") {
            let mut guard = self.inner.lock().unwrap();
            if enabled {
                if !guard.configured_psts.contains(&COMBINED_ALIAS.to_string()) {
                    guard.configured_psts.push(COMBINED_ALIAS.to_string());
                }
                if !guard.enabled_psts.iter().any(|p| p == COMBINED_ALIAS) {
                    guard.enabled_psts.push(COMBINED_ALIAS.to_string());
                }
            } else {
                guard.enabled_psts.retain(|p| p != COMBINED_ALIAS);
            }
            drop(guard);
            self.persist_profiles();
            return Ok(());
        }

        let canon = std::fs::canonicalize(pst_path).unwrap_or_else(|_| PathBuf::from(pst_path));
        let canon_str = canon.to_string_lossy().into_owned();

        if !enabled {
            self.db.cancel_pst_indexing(&canon_str);
            {
                let mut guard = self.inner.lock().unwrap();
                if !guard.configured_psts.contains(&canon_str) {
                    guard.configured_psts.push(canon_str.clone());
                }
                guard.enabled_psts.retain(|p| p != &canon_str);
            }
            self.persist_profiles();
            return Ok(());
        }

        {
            let mut guard = self.inner.lock().unwrap();
            guard.hidden_psts.remove(&canon_str);
            if !guard.configured_psts.contains(&canon_str) {
                guard.configured_psts.push(canon_str.clone());
            }
        }
        let handle = match self.get_or_open_parser_res(&canon_str) {
            Ok(h) => h,
            Err(e) => {
                self.inner
                    .lock()
                    .unwrap()
                    .pst_errors
                    .insert(canon_str, e.clone());
                return Err(e);
            }
        };
        {
            let mut guard = self.inner.lock().unwrap();
            guard.pst_errors.remove(&canon_str);
            if !guard.enabled_psts.contains(&canon_str) {
                guard.enabled_psts.push(canon_str);
            }
        }
        self.persist_profiles();
        self.db.start_indexing(handle, false);
        Ok(())
    }

    #[allow(dead_code)]
    pub fn add_and_enable_psts(&self, paths: &[PathBuf]) -> (Vec<String>, Vec<String>) {
        let mut opened = Vec::new();
        let mut errors = Vec::new();
        for p in paths {
            if let Some(parent) = p.parent() {
                self.config.add_search_dir(parent);
            }
            let raw = p.to_string_lossy().into_owned();
            match self.toggle_pst(&raw, true) {
                Ok(()) => {
                    let canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
                    opened.push(canon.to_string_lossy().into_owned());
                }
                Err(e) => errors.push(e),
            }
        }
        (opened, errors)
    }

    pub fn set_enabled_psts(&self, pst_paths: &[String]) -> (Vec<String>, Vec<String>) {
        let mut new_enabled = Vec::new();
        let mut errors = Vec::new();
        let mut to_index = Vec::new();

        for raw in pst_paths {
            if raw == COMBINED_ALIAS || raw.contains("Combined") {
                if !new_enabled.iter().any(|x| x == COMBINED_ALIAS) {
                    new_enabled.push(COMBINED_ALIAS.to_string());
                }
                continue;
            }
            if !self.config.is_allowed_pst_path(raw) {
                errors.push(format!("Path not allowed: {raw}"));
                continue;
            }
            let canon = std::fs::canonicalize(raw).unwrap_or_else(|_| PathBuf::from(raw));
            let canon_str = canon.to_string_lossy().into_owned();
            match self.get_or_open_parser_res(&canon_str) {
                Ok(h) => {
                    self.inner.lock().unwrap().pst_errors.remove(&canon_str);
                    if !new_enabled.contains(&canon_str) {
                        new_enabled.push(canon_str);
                        to_index.push(h);
                    }
                }
                Err(e) => {
                    self.inner
                        .lock()
                        .unwrap()
                        .pst_errors
                        .insert(canon_str.clone(), e.clone());
                    errors.push(e);
                }
            }
        }

        let prev_enabled = {
            let mut guard = self.inner.lock().unwrap();
            let prev = guard.enabled_psts.clone();
            for p in &new_enabled {
                guard.hidden_psts.remove(p);
                if !guard.configured_psts.contains(p) {
                    guard.configured_psts.push(p.clone());
                }
            }
            guard.enabled_psts = new_enabled.clone();
            prev
        };
        for p in prev_enabled {
            if !new_enabled.contains(&p) {
                self.db.cancel_pst_indexing(&p);
            }
        }
        self.persist_profiles();
        for h in to_index {
            self.db.start_indexing(h, false);
        }
        (new_enabled, errors)
    }

    pub fn remove_pst(&self, pst_path: &str) {
        let canon = if pst_path == COMBINED_ALIAS {
            pst_path.to_string()
        } else {
            std::fs::canonicalize(pst_path)
                .unwrap_or_else(|_| PathBuf::from(pst_path))
                .to_string_lossy()
                .into_owned()
        };
        self.db.cancel_pst_indexing(&canon);
        {
            let mut guard = self.inner.lock().unwrap();
            guard.enabled_psts.retain(|p| p != &canon);
            guard.configured_psts.retain(|p| p != &canon);
            guard.parsers_pool.remove(&canon);
            guard.pst_errors.remove(&canon);
            guard.hidden_psts.insert(canon);
        }
        self.persist_profiles();
    }

    fn resolve_source_target(
        &self,
        pst_path_hint: Option<&str>,
        folder_path: &str,
        msg_index: i64,
    ) -> (Option<PstHandle>, String, usize) {
        if let Some(hint) = pst_path_hint.map(str::trim).filter(|s| !s.is_empty()) {
            if hint.contains("Combined") || hint == COMBINED_ALIAS {
                if msg_index >= 36807 {
                    if let Some((src_pst, src_folder, src_idx)) =
                        self.db.resolve_combined_signature(msg_index, hint)
                    {
                        if Path::new(&src_pst).exists() {
                            if let Some(h) = self.get_or_open_parser(&src_pst) {
                                return (Some(h), src_folder, src_idx);
                            }
                        }
                    }
                }
            } else if let Some(h) = self.get_or_open_parser(hint) {
                return (Some(h), folder_path.to_string(), msg_index.max(0) as usize);
            }
        }

        let enabled = self.enabled_paths();
        if let Some(first) = enabled.first() {
            if first.contains("Combined") || !Path::new(first).exists() {
                if msg_index >= 36807 {
                    if let Some((src_pst, src_folder, src_idx)) =
                        self.db.resolve_combined_signature(msg_index, first)
                    {
                        if Path::new(&src_pst).exists() {
                            if let Some(h) = self.get_or_open_parser(&src_pst) {
                                return (Some(h), src_folder, src_idx);
                            }
                        }
                    }
                    if Path::new(HISTORICAL_PHYSICAL_PST).exists() {
                        if let Some(h) = self.get_or_open_parser(HISTORICAL_PHYSICAL_PST) {
                            return (Some(h), folder_path.to_string(), msg_index.max(0) as usize);
                        }
                    }
                }
                if Path::new(BASE_PHYSICAL_PST).exists() {
                    if let Some(h) = self.get_or_open_parser(BASE_PHYSICAL_PST) {
                        return (Some(h), folder_path.to_string(), msg_index.max(0) as usize);
                    }
                }
            }
        }

        if enabled.len() == 1 {
            if let Some(h) = self.get_or_open_parser(&enabled[0]) {
                return (Some(h), folder_path.to_string(), msg_index.max(0) as usize);
            }
        } else if enabled.len() > 1 {
            let idx_usize = msg_index.max(0) as usize;
            for p in &enabled {
                if let Some(h) = self.get_or_open_parser(p) {
                    if let Ok((_msgs, total)) = h.get_folder_summaries(folder_path, 0, 0) {
                        if total > idx_usize {
                            return (Some(h), folder_path.to_string(), idx_usize);
                        }
                    }
                }
            }
            if let Some(first_h) = enabled.iter().find_map(|p| self.get_or_open_parser(p)) {
                return (Some(first_h), folder_path.to_string(), idx_usize);
            }
        }

        if Path::new(BASE_PHYSICAL_PST).exists() {
            if let Some(h) = self.get_or_open_parser(BASE_PHYSICAL_PST) {
                return (Some(h), folder_path.to_string(), msg_index.max(0) as usize);
            }
        }
        let fallback = self
            .find_physical_default_pst()
            .and_then(|p| self.get_or_open_parser(&p.to_string_lossy()));
        (fallback, folder_path.to_string(), msg_index.max(0) as usize)
    }

    fn resolve_special_folders(&self, folder_type: &str, default_path: &str) -> Vec<(String, String)> {
        let enabled = self.enabled_paths();
        let found = self.db.find_folders_by_type_multi(&enabled, folder_type);
        if !found.is_empty() {
            return found;
        }
        let mut out = Vec::new();
        for p in &enabled {
            if let Some(h) = self.get_or_open_parser(p) {
                if let Ok(tree) = h.get_folder_tree() {
                    let mut stack = tree;
                    let mut matched = None;
                    while !stack.is_empty() {
                        let node = stack.remove(0);
                        if node.folder_type == folder_type && node.message_count > 0 {
                            matched = Some(node.path);
                            break;
                        }
                        stack.extend(node.children);
                    }
                    out.push((p.clone(), matched.unwrap_or_else(|| default_path.to_string())));
                }
            }
        }
        if out.is_empty() {
            if let Some(first) = enabled.first() {
                out.push((first.clone(), default_path.to_string()));
            }
        }
        out
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route("/static/*path", get(serve_static))
        .route("/api/status", get(api_status))
        .route("/api/psts", get(api_list_psts))
        .route("/api/psts/select", post(api_select_pst))
        .route("/api/psts/toggle", post(api_toggle_pst))
        .route("/api/psts/selection", post(api_set_pst_selection))
        .route("/api/psts/remove", post(api_remove_pst))
        .route("/api/psts/browse", post(api_browse_pst))
        .route("/api/psts/upload", post(api_upload_pst))
        .route("/api/index/start", post(api_index_start))
        .route("/api/folders", get(api_folders))
        .route("/api/messages", get(api_messages))
        .route("/api/messages/detail", get(api_message_detail))
        .route("/api/messages/eml", get(api_download_eml))
        .route("/api/messages/flag", post(api_toggle_flag))
        .route("/api/messages/read", post(api_toggle_read))
        .route("/api/search", get(api_global_search))
        .route("/api/calendar", get(api_calendar))
        .route("/api/contacts", get(api_contacts))
        .route("/api/attachment", get(api_attachment))
        .route("/api/attachment/preview-html", get(api_attachment_preview_html))
        .route("/api/attachment/render-pdf", get(api_attachment_render_pdf))
        .route("/api/attachments/all", get(api_attachments_all))
        .route("/api/attachments/zip", get(api_attachments_zip))
        .layer(DefaultBodyLimit::disable())
        .with_state(state)
}

async fn serve_index() -> impl IntoResponse {
    match StaticAssets::get("index.html") {
        Some(f) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-store, must-revalidate")
            .body(Body::from(f.data.into_owned()))
            .unwrap(),
        None => (StatusCode::NOT_FOUND, "index.html missing").into_response(),
    }
}

async fn serve_static(AxumPath(path): AxumPath<String>) -> Response {
    let clean = path.trim_start_matches('/');
    match StaticAssets::get(clean) {
        Some(f) => {
            let ext = Path::new(clean)
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            let mime = match ext.as_str() {
                "css" => "text/css; charset=utf-8",
                "js" => "text/javascript; charset=utf-8",
                "html" => "text/html; charset=utf-8",
                "svg" => "image/svg+xml",
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                _ => guess_mime(&ext),
            };
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime)
                .header(header::CACHE_CONTROL, "no-store, must-revalidate")
                .body(Body::from(f.data.into_owned()))
                .unwrap()
        }
        None => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}

fn json_err(status: StatusCode, detail: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "detail": detail.into() }))).into_response()
}

async fn api_status(State(state): State<AppState>) -> Response {
    let enabled = state.enabled_paths();
    let (active_opt, active_fname) = state.active_summary();
    if enabled.is_empty() {
        return Json(serde_json::json!({
            "has_pst": false,
            "active_pst": null,
            "active_filename": null,
            "enabled_psts": enabled,
            "enabled_count": 0,
            "stats": null,
            "office_preview_mode": "html",
            "native_gui": cfg!(target_os = "windows")
        }))
        .into_response();
    }
    let enabled_clone = enabled.clone();
    let db = state.db.clone();
    let stats = tokio::task::spawn_blocking(move || db.get_stats_multi(&enabled_clone))
        .await
        .unwrap_or_else(|_| state.db.get_stats_multi(&enabled));
    Json(serde_json::json!({
        "has_pst": true,
        "active_pst": active_opt,
        "active_filename": active_fname,
        "enabled_psts": enabled,
        "enabled_count": enabled.len(),
        "stats": stats,
        "office_preview_mode": "html",
        "native_gui": cfg!(target_os = "windows")
    }))
    .into_response()
}

#[derive(Serialize)]
struct PstListItem {
    path: String,
    filename: String,
    size_bytes: u64,
    formatted_size: String,
    is_active: bool,
    enabled: bool,
    indexed_messages: i64,
    total_messages: i64,
    index_status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_combined: Option<bool>,
}

async fn api_list_psts(State(state): State<AppState>) -> Response {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let (configured, enabled_list, hidden, errors_map) = {
            let g = st.inner.lock().unwrap();
            (
                g.configured_psts.clone(),
                g.enabled_psts.clone(),
                g.hidden_psts.clone(),
                g.pst_errors.clone(),
            )
        };
        let enabled_set: HashSet<String> = enabled_list.iter().cloned().collect();
        let (active_opt, active_filename) = st.active_summary();
        let (counts_map, comb_count) = st.db.get_pst_counts_and_combined(COMBINED_ALIAS);

        let mut pst_files = Vec::new();
        let mut seen = HashSet::new();

        for path_str in &configured {
            if path_str == COMBINED_ALIAS || hidden.contains(path_str) {
                continue;
            }
            let key = path_str.clone();
            if seen.insert(key.clone()) {
                let p = Path::new(&key);
                let sz = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                let is_enabled = enabled_set.contains(&key);
                let filename = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("archive.pst")
                    .to_string();
                let (indexed_messages, total_messages, index_status) = counts_map
                    .get(&key)
                    .cloned()
                    .unwrap_or((0, 0, "idle".to_string()));
                pst_files.push(PstListItem {
                    error: errors_map.get(&key).cloned(),
                    path: key,
                    filename,
                    size_bytes: sz,
                    formatted_size: format_size(sz),
                    is_active: is_enabled,
                    enabled: is_enabled,
                    indexed_messages,
                    total_messages,
                    index_status,
                    is_combined: None,
                });
            }
        }

        // Scan configured search directories in parallel with a bounded deadline so one slow/offline
        // network or cloud folder on Windows cannot block /api/psts into timing out.
        let search_dirs = st.config.get_search_dirs();
        if !search_dirs.is_empty() {
            let (tx, rx) = std::sync::mpsc::channel::<Vec<(String, String, u64)>>();
            let expected = search_dirs.len();
            for dir in search_dirs {
                let tx_dir = tx.clone();
                std::thread::spawn(move || {
                    let mut found = Vec::new();
                    if let Ok(entries) = std::fs::read_dir(&dir) {
                        for entry in entries.flatten() {
                            let fname_os = entry.file_name();
                            let fname_str = fname_os.to_string_lossy().into_owned();
                            let lower = fname_str.to_ascii_lowercase();
                            if !lower.ends_with(".pst") && !lower.ends_with(".ost") {
                                continue;
                            }
                            let Ok(ft) = entry.file_type() else {
                                continue;
                            };
                            if !ft.is_file() && !ft.is_symlink() {
                                continue;
                            }
                            let p = if ft.is_symlink() {
                                std::fs::canonicalize(entry.path()).unwrap_or_else(|_| entry.path())
                            } else {
                                dir.join(&fname_os)
                            };
                            let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                            found.push((p.to_string_lossy().into_owned(), fname_str, sz));
                        }
                    }
                    let _ = tx_dir.send(found);
                });
            }
            drop(tx);

            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(2500);
            for _ in 0..expected {
                let now = std::time::Instant::now();
                if now >= deadline {
                    break;
                }
                match rx.recv_timeout(deadline - now) {
                    Ok(found) => {
                        for (key, filename, sz) in found {
                            if hidden.contains(&key) {
                                continue;
                            }
                            if seen.insert(key.clone()) {
                                let is_enabled = enabled_set.contains(&key);
                                let (indexed_messages, total_messages, index_status) = counts_map
                                    .get(&key)
                                    .cloned()
                                    .unwrap_or((0, 0, "idle".to_string()));
                                pst_files.push(PstListItem {
                                    error: errors_map.get(&key).cloned(),
                                    path: key,
                                    filename,
                                    size_bytes: sz,
                                    formatted_size: format_size(sz),
                                    is_active: is_enabled,
                                    enabled: is_enabled,
                                    indexed_messages,
                                    total_messages,
                                    index_status,
                                    is_combined: None,
                                });
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
        }

        pst_files.sort_by(|a, b| b.enabled.cmp(&a.enabled).then(b.size_bytes.cmp(&a.size_bytes)));

        if comb_count > 0 && !hidden.contains(COMBINED_ALIAS) {
            let total_src: u64 = pst_files
                .iter()
                .filter(|x| !x.path.contains("Combined"))
                .map(|x| x.size_bytes)
                .sum();
            let comb_enabled = enabled_set.contains(COMBINED_ALIAS);
            pst_files.insert(
                0,
                PstListItem {
                    path: COMBINED_ALIAS.to_string(),
                    filename: format!("Combined Master Archive (All Mailboxes - {comb_count} items)"),
                    size_bytes: total_src,
                    formatted_size: format_size(total_src),
                    is_active: comb_enabled,
                    enabled: comb_enabled,
                    indexed_messages: comb_count,
                    total_messages: comb_count,
                    index_status: "complete".to_string(),
                    error: None,
                    is_combined: Some(true),
                },
            );
        }

        serde_json::json!({
            "psts": pst_files,
            "active_pst": active_opt,
            "active_filename": active_filename,
            "enabled_psts": enabled_list,
            "enabled_count": enabled_list.len(),
        })
    })
    .await;

    match res {
        Ok(val) => Json(val).into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct PstSelectReq {
    pst_path: String,
}

async fn api_select_pst(
    State(state): State<AppState>,
    Json(req): Json<PstSelectReq>,
) -> Response {
    if !state.config.is_allowed_pst_path(&req.pst_path) {
        return json_err(
            StatusCode::FORBIDDEN,
            "PST path is not in an allowed storage directory",
        );
    }
    if req.pst_path != COMBINED_ALIAS && !Path::new(&req.pst_path).exists() {
        return json_err(StatusCode::NOT_FOUND, "PST file not found");
    }
    let st = state.clone();
    let pst_path = req.pst_path;
    match tokio::task::spawn_blocking(move || st.init_pst(&pst_path)).await {
        Ok(Ok(())) => {
            let (active, fname) = state.active_summary();
            let enabled = state.enabled_paths();
            Json(serde_json::json!({
                "success": true,
                "active_pst": active,
                "filename": fname,
                "enabled_psts": enabled,
                "enabled_count": enabled.len()
            }))
            .into_response()
        }
        Ok(Err(e)) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct PstToggleReq {
    pst_path: String,
    enabled: bool,
}

async fn api_toggle_pst(
    State(state): State<AppState>,
    Json(req): Json<PstToggleReq>,
) -> Response {
    if req.enabled && !state.config.is_allowed_pst_path(&req.pst_path) {
        return json_err(
            StatusCode::FORBIDDEN,
            "PST path is not in an allowed storage directory",
        );
    }
    if req.enabled && req.pst_path != COMBINED_ALIAS && !Path::new(&req.pst_path).exists() {
        return json_err(StatusCode::NOT_FOUND, "PST file not found");
    }
    let st = state.clone();
    let pst_path = req.pst_path;
    let enabled_flag = req.enabled;
    match tokio::task::spawn_blocking(move || st.toggle_pst(&pst_path, enabled_flag)).await {
        Ok(Ok(())) => {
            let (active, fname) = state.active_summary();
            let enabled_list = state.enabled_paths();
            Json(serde_json::json!({
                "success": true,
                "active_pst": active,
                "filename": fname,
                "enabled_psts": enabled_list,
                "enabled_count": enabled_list.len()
            }))
            .into_response()
        }
        Ok(Err(e)) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct PstSelectionReq {
    pst_paths: Vec<String>,
}

async fn api_set_pst_selection(
    State(state): State<AppState>,
    Json(req): Json<PstSelectionReq>,
) -> Response {
    let st = state.clone();
    let paths = req.pst_paths;
    match tokio::task::spawn_blocking(move || st.set_enabled_psts(&paths)).await {
        Ok((enabled_list, errors)) => {
            let (active, fname) = state.active_summary();
            if enabled_list.is_empty() && !errors.is_empty() {
                return json_err(StatusCode::INTERNAL_SERVER_ERROR, errors.join("\n"));
            }
            Json(serde_json::json!({
                "success": true,
                "active_pst": active,
                "filename": fname,
                "enabled_psts": enabled_list,
                "enabled_count": enabled_list.len(),
                "errors": errors
            }))
            .into_response()
        }
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_remove_pst(
    State(state): State<AppState>,
    Json(req): Json<PstSelectReq>,
) -> Response {
    state.remove_pst(&req.pst_path);
    let (active, fname) = state.active_summary();
    let enabled_list = state.enabled_paths();
    Json(serde_json::json!({
        "success": true,
        "active_pst": active,
        "filename": fname,
        "enabled_psts": enabled_list,
        "enabled_count": enabled_list.len()
    }))
    .into_response()
}

async fn api_browse_pst(State(state): State<AppState>) -> Response {
    #[cfg(target_os = "windows")]
    {
        let picked = tokio::task::spawn_blocking(|| {
            rfd::FileDialog::new()
                .set_title("Select One or More Outlook Data Files (.PST / .OST)")
                .add_filter("Outlook Data Files", &["pst", "ost"])
                .pick_files()
        })
        .await
        .ok()
        .flatten();

        let Some(paths) = picked else {
            return Json(serde_json::json!({ "cancelled": true })).into_response();
        };
        if paths.is_empty() {
            return Json(serde_json::json!({ "cancelled": true })).into_response();
        }

        let st = state.clone();
        match tokio::task::spawn_blocking(move || st.add_and_enable_psts(&paths)).await {
            Ok((opened, errors)) => {
                if opened.is_empty() && !errors.is_empty() {
                    return json_err(StatusCode::INTERNAL_SERVER_ERROR, errors.join("\n"));
                }
                let (active, fname) = state.active_summary();
                let enabled_list = state.enabled_paths();
                Json(serde_json::json!({
                    "success": true,
                    "cancelled": false,
                    "active_pst": active,
                    "filename": fname,
                    "added": opened,
                    "errors": errors,
                    "enabled_psts": enabled_list,
                    "enabled_count": enabled_list.len()
                }))
                .into_response()
            }
            Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = state;
        json_err(
            StatusCode::BAD_REQUEST,
            "Native file picker is only available in Windows desktop mode",
        )
    }
}

async fn api_upload_pst(State(state): State<AppState>, mut multipart: Multipart) -> Response {
    while let Ok(Some(mut field)) = multipart.next_field().await {
        if field.name() != Some("file") {
            continue;
        }
        let raw_name = field.file_name().unwrap_or("").to_string();
        let safe_name = Path::new(&raw_name.replace('\\', "/"))
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let lower = safe_name.to_ascii_lowercase();
        if safe_name.is_empty()
            || safe_name.starts_with('.')
            || (!lower.ends_with(".pst") && !lower.ends_with(".ost"))
        {
            return json_err(
                StatusCode::BAD_REQUEST,
                "Only valid .pst and .ost filenames are supported",
            );
        }

        if let Err(e) = std::fs::create_dir_all(&state.config.pst_dir) {
            return json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
        let dest = state.config.pst_dir.join(&safe_name);
        let mut f = match tokio::fs::File::create(&dest).await {
            Ok(file) => file,
            Err(e) => return json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        };

        while let Ok(Some(chunk)) = field.chunk().await {
            if let Err(e) = f.write_all(&chunk).await {
                return json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
            }
        }
        let _ = f.flush().await;
        drop(f);

        let dest_str = dest.to_string_lossy().into_owned();
        let sz = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
        let st = state.clone();
        let ds = dest_str.clone();
        return match tokio::task::spawn_blocking(move || st.toggle_pst(&ds, true)).await {
            Ok(Ok(())) => Json(serde_json::json!({
                "success": true,
                "path": dest_str,
                "filename": safe_name,
                "size_bytes": sz
            }))
            .into_response(),
            Ok(Err(e)) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
            Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        };
    }

    json_err(StatusCode::BAD_REQUEST, "Missing file upload")
}

#[derive(Deserialize)]
struct IndexStartQuery {
    force: Option<bool>,
}

async fn api_index_start(
    State(state): State<AppState>,
    Query(q): Query<IndexStartQuery>,
) -> Response {
    let enabled = state.enabled_paths();
    if enabled.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "No active PST file");
    }
    let force = q.force.unwrap_or(false);
    let mut started = 0usize;
    for p in &enabled {
        if p == COMBINED_ALIAS || p.contains("Combined") {
            continue;
        }
        if let Some(handle) = state.get_or_open_parser(p) {
            state.db.start_indexing(handle, force);
            started += 1;
        }
    }
    if started == 0 {
        return json_err(StatusCode::BAD_REQUEST, "No physical PST parser available");
    }
    Json(serde_json::json!({ "success": true, "message": "Indexing started", "queued": started }))
        .into_response()
}

async fn api_folders(State(state): State<AppState>) -> Response {
    let enabled = state.enabled_paths();
    if enabled.is_empty() {
        return Json(serde_json::json!({ "tree": [], "enabled_count": 0 })).into_response();
    }
    let enabled_count = enabled.len();
    let st = state.clone();
    let tree_res = tokio::task::spawn_blocking(move || {
        if enabled.len() == 1 {
            let active_clone = &enabled[0];
            if active_clone == COMBINED_ALIAS
                || active_clone.contains("Combined")
                || st.db.is_pst_indexed(active_clone)
            {
                if let Ok(t) = st.db.get_folder_tree(active_clone) {
                    if !t.is_empty() {
                        return Ok::<Vec<FolderNode>, String>(t);
                    }
                }
            }
            if let Some(p) = st.get_or_open_parser(active_clone) {
                return p.get_folder_tree();
            }
            return Ok(Vec::new());
        }

        let mut multi_roots = Vec::with_capacity(enabled.len());
        for pst in &enabled {
            let tree = if pst == COMBINED_ALIAS
                || pst.contains("Combined")
                || st.db.is_pst_indexed(pst)
            {
                let from_db = st.db.get_folder_tree(pst).unwrap_or_default();
                if !from_db.is_empty() {
                    from_db
                } else if let Some(p) = st.get_or_open_parser(pst) {
                    p.get_folder_tree().unwrap_or_default()
                } else {
                    Vec::new()
                }
            } else if let Some(p) = st.get_or_open_parser(pst) {
                p.get_folder_tree().unwrap_or_default()
            } else {
                Vec::new()
            };
            multi_roots.push(DbManager::wrap_mailbox_node(pst, tree));
        }
        Ok(multi_roots)
    })
    .await;

    match tree_res {
        Ok(Ok(tree)) => Json(serde_json::json!({ "tree": tree, "enabled_count": enabled_count }))
            .into_response(),
        Ok(Err(e)) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct MessagesQuery {
    folder_path: String,
    pst_path: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
    sort_by: Option<String>,
    sort_dir: Option<String>,
    filter_type: Option<String>,
    search_query: Option<String>,
}

async fn api_messages(State(state): State<AppState>, Query(q): Query<MessagesQuery>) -> Response {
    let enabled = state.enabled_paths();
    if enabled.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "No active PST file");
    }

    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(50).clamp(1, 200);
    let offset = (page - 1) * page_size;
    let sort_by = q.sort_by.unwrap_or_else(|| "timestamp".to_string());
    let sort_dir = q.sort_dir.unwrap_or_else(|| "desc".to_string());
    let filter_type = q.filter_type.unwrap_or_else(|| "all".to_string());
    let folder_path = q.folder_path;
    let pst_hint = q
        .pst_path
        .or_else(|| folder_path.strip_prefix("__pst_all__:").map(str::to_string));
    let search_query = q.search_query;

    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let target_psts: Vec<String> = match pst_hint.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(p) => vec![p.to_string()],
            None => enabled,
        };
        let all_indexed = !target_psts.is_empty()
            && target_psts
                .iter()
                .all(|p| p == COMBINED_ALIAS || p.contains("Combined") || st.db.is_pst_indexed(p));

        if let Ok((msgs, total)) = st.db.query_messages(
            &target_psts,
            Some(&folder_path),
            &filter_type,
            &sort_by,
            &sort_dir,
            search_query.as_deref(),
            offset,
            page_size,
        ) {
            if total > 0
                || search_query.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false)
                || filter_type != "all"
                || all_indexed
            {
                let total_pages = if total > 0 {
                    (total + page_size - 1) / page_size
                } else {
                    1
                };
                return serde_json::json!({
                    "messages": msgs,
                    "total": total,
                    "page": page,
                    "page_size": page_size,
                    "total_pages": total_pages,
                    "source": "indexed"
                });
            }
        }

        if !folder_path.starts_with("__pst_all__:") {
            for target_p in &target_psts {
                if let Some(p) = st.get_or_open_parser(target_p) {
                    if let Ok((msgs, total_u)) =
                        p.get_folder_summaries(&folder_path, offset as usize, page_size as usize)
                    {
                        let total = total_u as i64;
                        let total_pages = if total > 0 {
                            (total + page_size - 1) / page_size
                        } else {
                            1
                        };
                        return serde_json::json!({
                            "messages": msgs,
                            "total": total,
                            "page": page,
                            "page_size": page_size,
                            "total_pages": total_pages,
                            "source": "live"
                        });
                    }
                }
            }
        }

        serde_json::json!({
            "messages": [],
            "total": 0,
            "page": page,
            "page_size": page_size,
            "total_pages": 1,
            "source": "empty"
        })
    })
    .await;

    match res {
        Ok(val) => Json(val).into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct MsgKeyQuery {
    folder_path: String,
    msg_index: i64,
    pst_path: Option<String>,
}

async fn api_message_detail(
    State(state): State<AppState>,
    Query(q): Query<MsgKeyQuery>,
) -> Response {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let (target_parser, target_folder, target_idx) =
            st.resolve_source_target(q.pst_path.as_deref(), &q.folder_path, q.msg_index);
        let Some(p) = target_parser else {
            return Err((StatusCode::BAD_REQUEST, "No active PST parser".to_string()));
        };
        match p.get_message_detail(
            &target_folder,
            target_idx,
            &q.folder_path,
            q.msg_index,
            Some(&st.db.db_path),
        ) {
            Ok(Some(detail)) => Ok(detail),
            Ok(None) => Err((StatusCode::NOT_FOUND, "Message not found".to_string())),
            Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, e)),
        }
    })
    .await;

    match res {
        Ok(Ok(detail)) => Json(detail).into_response(),
        Ok(Err((code, msg))) => json_err(code, msg),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_download_eml(State(state): State<AppState>, Query(q): Query<MsgKeyQuery>) -> Response {
    let st = state.clone();
    let msg_idx = q.msg_index;
    let res = tokio::task::spawn_blocking(move || {
        let (target_parser, target_folder, target_idx) =
            st.resolve_source_target(q.pst_path.as_deref(), &q.folder_path, q.msg_index);
        let Some(p) = target_parser else {
            return Err((StatusCode::BAD_REQUEST, "No active PST parser".to_string()));
        };
        match p.export_eml(&target_folder, target_idx, Some(&st.db.db_path)) {
            Ok(Some(bytes)) => Ok(bytes),
            Ok(None) => Err((StatusCode::NOT_FOUND, "Failed to generate EML".to_string())),
            Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, e)),
        }
    })
    .await;

    match res {
        Ok(Ok(bytes)) => {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("message/rfc822"),
            );
            if let Ok(cd) =
                HeaderValue::from_str(&format!("attachment; filename=\"email_{msg_idx}.eml\""))
            {
                headers.insert(header::CONTENT_DISPOSITION, cd);
            }
            (StatusCode::OK, headers, bytes).into_response()
        }
        Ok(Err((code, msg))) => json_err(code, msg),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct FlagReq {
    folder_path: String,
    msg_index: i64,
    is_flagged: bool,
    pst_path: Option<String>,
}

async fn api_toggle_flag(State(state): State<AppState>, Json(req): Json<FlagReq>) -> Response {
    let enabled = state.enabled_paths();
    if enabled.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "No active PST file");
    }
    let targets: Vec<String> = match req.pst_path.as_deref().filter(|s| !s.is_empty()) {
        Some(p) => vec![p.to_string()],
        None => enabled,
    };
    for p in &targets {
        let _ = state
            .db
            .toggle_flag(p, &req.folder_path, req.msg_index, req.is_flagged);
    }
    Json(serde_json::json!({ "success": true, "is_flagged": req.is_flagged })).into_response()
}

#[derive(Deserialize)]
struct ReadReq {
    folder_path: String,
    msg_index: i64,
    is_read: bool,
    pst_path: Option<String>,
}

async fn api_toggle_read(State(state): State<AppState>, Json(req): Json<ReadReq>) -> Response {
    let enabled = state.enabled_paths();
    if enabled.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "No active PST file");
    }
    let targets: Vec<String> = match req.pst_path.as_deref().filter(|s| !s.is_empty()) {
        Some(p) => vec![p.to_string()],
        None => enabled,
    };
    for p in &targets {
        let _ = state
            .db
            .toggle_read(p, &req.folder_path, req.msg_index, req.is_read);
    }
    Json(serde_json::json!({ "success": true, "is_read": req.is_read })).into_response()
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    folder_path: Option<String>,
    pst_path: Option<String>,
    has_attachment: Option<bool>,
    date_from: Option<i64>,
    date_to: Option<i64>,
    page: Option<i64>,
    page_size: Option<i64>,
}

async fn api_global_search(State(state): State<AppState>, Query(q): Query<SearchQuery>) -> Response {
    if q.q.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "Query cannot be empty");
    }
    let enabled = state.enabled_paths();
    if enabled.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "No active PST file");
    }
    let target_psts: Vec<String> = match q.pst_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => vec![p.to_string()],
        None => enabled,
    };
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(50).clamp(1, 200);
    let offset = (page - 1) * page_size;
    let db = state.db.clone();

    let res = tokio::task::spawn_blocking(move || {
        db.global_search(
            &target_psts,
            &q.q,
            q.folder_path.as_deref(),
            q.has_attachment,
            q.date_from,
            q.date_to,
            offset,
            page_size,
        )
    })
    .await;

    match res {
        Ok(Ok((results, total))) => {
            let total_pages = if total > 0 {
                (total + page_size - 1) / page_size
            } else {
                1
            };
            Json(serde_json::json!({
                "results": results,
                "total": total,
                "page": page,
                "page_size": page_size,
                "total_pages": total_pages
            }))
            .into_response()
        }
        Ok(Err(e)) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct ViewQuery {
    page: Option<i64>,
    page_size: Option<i64>,
    search: Option<String>,
}

async fn api_calendar(State(state): State<AppState>, Query(q): Query<ViewQuery>) -> Response {
    let enabled = state.enabled_paths();
    if enabled.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "No active PST file");
    }
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(100).clamp(1, 500);
    let offset = (page - 1) * page_size;
    let st = state.clone();

    let res = tokio::task::spawn_blocking(move || {
        let pairs = st.resolve_special_folders("calendar", "Top of Outlook data file/Calendar");
        let mut all_events: Vec<(i64, serde_json::Value)> = Vec::new();
        let search_trimmed = q.search.as_deref().map(str::trim).unwrap_or("");
        for (pst_p, cal_path) in &pairs {
            let p_slice = std::slice::from_ref(pst_p);
            if let Ok((msgs, _total)) = st.db.query_messages(
                p_slice,
                Some(cal_path),
                "all",
                "timestamp",
                "DESC",
                q.search.as_deref(),
                0,
                5000,
            ) {
                if !msgs.is_empty() || !search_trimmed.is_empty() || st.db.is_pst_indexed(pst_p) {
                    for m in msgs {
                        all_events.push((
                            m.timestamp,
                            serde_json::json!({
                                "pst_path": m.pst_path.as_deref().unwrap_or(pst_p),
                                "msg_index": m.msg_index,
                                "folder_path": m.folder_path,
                                "subject": m.subject,
                                "organizer": m.sender_name,
                                "date_str": m.date_str,
                                "timestamp": m.timestamp,
                                "snippet": m.snippet,
                                "has_attachments": m.has_attachments
                            }),
                        ));
                    }
                    continue;
                }
            }
            if search_trimmed.is_empty() {
                if let Some(p) = st.get_or_open_parser(pst_p) {
                    if let Ok((msgs, _)) = p.get_folder_summaries(cal_path, 0, 500) {
                        for m in msgs {
                            all_events.push((
                                m.timestamp,
                                serde_json::json!({
                                    "pst_path": m.pst_path.as_deref().unwrap_or(pst_p),
                                    "msg_index": m.msg_index,
                                    "folder_path": cal_path,
                                    "subject": m.subject,
                                    "organizer": m.sender_name,
                                    "date_str": m.date_str,
                                    "timestamp": m.timestamp,
                                    "snippet": m.snippet,
                                    "has_attachments": m.has_attachments
                                }),
                            ));
                        }
                    }
                }
            }
        }
        all_events.sort_by(|a, b| b.0.cmp(&a.0));
        let total = all_events.len() as i64;
        let start = (offset as usize).min(all_events.len());
        let end = (start + page_size as usize).min(all_events.len());
        let events: Vec<_> = all_events[start..end].iter().map(|(_, v)| v.clone()).collect();
        let total_pages = if total > 0 {
            (total + page_size - 1) / page_size
        } else {
            1
        };
        serde_json::json!({
            "events": events,
            "total": total,
            "page": page,
            "page_size": page_size,
            "total_pages": total_pages
        })
    })
    .await;

    match res {
        Ok(val) => Json(val).into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_contacts(State(state): State<AppState>, Query(q): Query<ViewQuery>) -> Response {
    let enabled = state.enabled_paths();
    if enabled.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "No active PST file");
    }
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(100).clamp(1, 500);
    let offset = (page - 1) * page_size;
    let st = state.clone();

    let res = tokio::task::spawn_blocking(move || {
        let pairs = st.resolve_special_folders("contacts", "Top of Outlook data file/Contacts");
        let mut all_contacts: Vec<(String, serde_json::Value)> = Vec::new();
        let search_trimmed = q.search.as_deref().map(str::trim).unwrap_or("");
        for (pst_p, contacts_path) in &pairs {
            let p_slice = std::slice::from_ref(pst_p);
            if let Ok((msgs, _total)) = st.db.query_messages(
                p_slice,
                Some(contacts_path),
                "all",
                "timestamp",
                "DESC",
                q.search.as_deref(),
                0,
                5000,
            ) {
                if !msgs.is_empty() || !search_trimmed.is_empty() || st.db.is_pst_indexed(pst_p) {
                    for m in msgs {
                        all_contacts.push((
                            m.subject.to_ascii_lowercase(),
                            serde_json::json!({
                                "pst_path": m.pst_path.as_deref().unwrap_or(pst_p),
                                "msg_index": m.msg_index,
                                "folder_path": m.folder_path,
                                "name": m.subject,
                                "email": m.sender_email,
                                "snippet": m.snippet
                            }),
                        ));
                    }
                    continue;
                }
            }
            if search_trimmed.is_empty() {
                if let Some(p) = st.get_or_open_parser(pst_p) {
                    if let Ok((msgs, _)) = p.get_folder_summaries(contacts_path, 0, 500) {
                        for m in msgs {
                            all_contacts.push((
                                m.subject.to_ascii_lowercase(),
                                serde_json::json!({
                                    "pst_path": m.pst_path.as_deref().unwrap_or(pst_p),
                                    "msg_index": m.msg_index,
                                    "folder_path": contacts_path,
                                    "name": m.subject,
                                    "email": m.sender_email,
                                    "snippet": m.snippet
                                }),
                            ));
                        }
                    }
                }
            }
        }
        all_contacts.sort_by(|a, b| a.0.cmp(&b.0));
        let total = all_contacts.len() as i64;
        let start = (offset as usize).min(all_contacts.len());
        let end = (start + page_size as usize).min(all_contacts.len());
        let contacts: Vec<_> = all_contacts[start..end].iter().map(|(_, v)| v.clone()).collect();
        let total_pages = if total > 0 {
            (total + page_size - 1) / page_size
        } else {
            1
        };
        serde_json::json!({
            "contacts": contacts,
            "total": total,
            "page": page,
            "page_size": page_size,
            "total_pages": total_pages
        })
    })
    .await;

    match res {
        Ok(val) => Json(val).into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct AttQuery {
    folder_path: String,
    msg_index: i64,
    att_index: usize,
    pst_path: Option<String>,
    inline: Option<i64>,
}

async fn api_attachment(State(state): State<AppState>, Query(q): Query<AttQuery>) -> Response {
    let st = state.clone();
    let inline = q.inline.unwrap_or(0) != 0;
    let res = tokio::task::spawn_blocking(move || {
        let (target_parser, target_folder, target_idx) =
            st.resolve_source_target(q.pst_path.as_deref(), &q.folder_path, q.msg_index);
        let Some(p) = target_parser else {
            return Err((StatusCode::BAD_REQUEST, "No active PST parser".to_string()));
        };
        match p.get_attachment_data(&target_folder, target_idx, q.att_index) {
            Ok(Some(res)) => Ok(res),
            Ok(None) => Err((StatusCode::NOT_FOUND, "Attachment not found".to_string())),
            Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, e)),
        }
    })
    .await;

    match res {
        Ok(Ok((data, filename, mime))) => {
            let safe = safe_header_filename(Some(&filename), "attachment");
            let disp = if inline { "inline" } else { "attachment" };
            let mut headers = HeaderMap::new();
            if let Ok(ct) = HeaderValue::from_str(&mime) {
                headers.insert(header::CONTENT_TYPE, ct);
            }
            if let Ok(cd) = HeaderValue::from_str(&format!("{disp}; filename=\"{safe}\"")) {
                headers.insert(header::CONTENT_DISPOSITION, cd);
            }
            (StatusCode::OK, headers, data).into_response()
        }
        Ok(Err((code, msg))) => json_err(code, msg),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_attachment_preview_html(
    State(state): State<AppState>,
    Query(q): Query<AttQuery>,
) -> Response {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let (target_parser, target_folder, target_idx) =
            st.resolve_source_target(q.pst_path.as_deref(), &q.folder_path, q.msg_index);
        let Some(p) = target_parser else {
            return Err((StatusCode::BAD_REQUEST, "No active PST parser".to_string()));
        };
        match p.get_attachment_data(&target_folder, target_idx, q.att_index) {
            Ok(Some((data, filename, _mime))) => Ok(preview::render_office_preview_html(&filename, &data)),
            Ok(None) => Err((StatusCode::NOT_FOUND, "Attachment not found".to_string())),
            Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, e)),
        }
    })
    .await;

    match res {
        Ok(Ok(html)) => Html(html).into_response(),
        Ok(Err((code, msg))) => json_err(code, msg),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_attachment_render_pdf(
    State(state): State<AppState>,
    Query(q): Query<AttQuery>,
) -> Response {
    // Pass through PDF directly; for Office documents return pure-Rust HTML preview
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let (target_parser, target_folder, target_idx) =
            st.resolve_source_target(q.pst_path.as_deref(), &q.folder_path, q.msg_index);
        let Some(p) = target_parser else {
            return Err((StatusCode::BAD_REQUEST, "No active PST parser".to_string()));
        };
        match p.get_attachment_data(&target_folder, target_idx, q.att_index) {
            Ok(Some((data, filename, _))) => Ok((data, filename)),
            Ok(None) => Err((StatusCode::NOT_FOUND, "Attachment not found".to_string())),
            Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, e)),
        }
    })
    .await;

    match res {
        Ok(Ok((data, filename))) => {
            if filename.to_ascii_lowercase().ends_with(".pdf") {
                let safe = safe_header_filename(Some(&filename), "document.pdf");
                let mut headers = HeaderMap::new();
                headers.insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/pdf"),
                );
                if let Ok(cd) = HeaderValue::from_str(&format!("inline; filename=\"{safe}\"")) {
                    headers.insert(header::CONTENT_DISPOSITION, cd);
                }
                (StatusCode::OK, headers, data).into_response()
            } else {
                Html(preview::render_office_preview_html(&filename, &data)).into_response()
            }
        }
        Ok(Err((code, msg))) => json_err(code, msg),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct AllAttsQuery {
    query: Option<String>,
    file_type: Option<String>,
    extension: Option<String>,
    folder_path: Option<String>,
    pst_path: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
}

async fn api_attachments_all(
    State(state): State<AppState>,
    Query(q): Query<AllAttsQuery>,
) -> Response {
    let enabled = state.enabled_paths();
    if enabled.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "No active PST file");
    }
    let target_psts: Vec<String> = match q.pst_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => vec![p.to_string()],
        None => enabled,
    };
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(50).clamp(1, 200);
    let offset = (page - 1) * page_size;
    let db = state.db.clone();

    let res = tokio::task::spawn_blocking(move || {
        db.query_attachments(
            &target_psts,
            q.query.as_deref(),
            q.extension.as_deref(),
            q.file_type.as_deref(),
            q.folder_path.as_deref(),
            offset,
            page_size,
        )
    })
    .await;

    match res {
        Ok(Ok((items, total))) => {
            let total_pages = if total > 0 {
                (total + page_size - 1) / page_size
            } else {
                1
            };
            Json(serde_json::json!({
                "attachments": items,
                "total": total,
                "page": page,
                "page_size": page_size,
                "total_pages": total_pages
            }))
            .into_response()
        }
        Ok(Err(e)) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_attachments_zip(
    State(state): State<AppState>,
    Query(q): Query<MsgKeyQuery>,
) -> Response {
    let st = state.clone();
    let msg_idx = q.msg_index;
    let res = tokio::task::spawn_blocking(move || {
        let (target_parser, target_folder, target_idx) =
            st.resolve_source_target(q.pst_path.as_deref(), &q.folder_path, q.msg_index);
        let Some(p) = target_parser else {
            return Err((StatusCode::BAD_REQUEST, "No active PST parser".to_string()));
        };
        match p.get_all_attachments_zip(&target_folder, target_idx) {
            Ok(Some(zip_bytes)) => Ok(zip_bytes),
            Ok(None) => Err((
                StatusCode::NOT_FOUND,
                "No attachments found for message".to_string(),
            )),
            Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, e)),
        }
    })
    .await;

    match res {
        Ok(Ok(bytes)) => {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/zip"),
            );
            if let Ok(cd) = HeaderValue::from_str(&format!(
                "attachment; filename=\"attachments_msg_{msg_idx}.zip\""
            )) {
                headers.insert(header::CONTENT_DISPOSITION, cd);
            }
            (StatusCode::OK, headers, bytes).into_response()
        }
        Ok(Err((code, msg))) => json_err(code, msg),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}
