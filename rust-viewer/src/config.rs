use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

pub const COMBINED_ALIAS: &str = "/root/Nokia_Backup_Master_Combined.pst";
pub const BASE_PHYSICAL_PST: &str = "/root/Nokia_Backup_25-06-2025.pst";
pub const HISTORICAL_PHYSICAL_PST: &str = "/root/Nokia_Backup_2025-a.pst";

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub pst_dir: PathBuf,
    pub db_path: PathBuf,
    pub search_dirs: Arc<RwLock<Vec<PathBuf>>>,
    pub host: String,
    pub port: u16,
    pub open_browser: bool,
    pub server_only: bool,
    pub initial_pst: Option<PathBuf>,
}

impl AppConfig {
    pub fn from_env_and_args() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let cwd = std::env::current_dir().ok();

        let default_storage = exe_dir
            .clone()
            .or_else(|| cwd.clone())
            .unwrap_or_else(|| PathBuf::from("."));

        let pst_dir = std::env::var("PST_DIR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                if Path::new("/root").exists() && cfg!(target_os = "linux") {
                    PathBuf::from("/root")
                } else {
                    default_storage.clone()
                }
            });

        let db_path = std::env::var("PST_DB_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                if let Some(ref d) = exe_dir {
                    let candidate = d.join("pst_index.db");
                    if candidate.exists() {
                        return candidate;
                    }
                }
                if let Some(ref d) = cwd {
                    let candidate = d.join("pst_index.db");
                    if candidate.exists() {
                        return candidate;
                    }
                }
                pst_dir.join("pst_index.db")
            });

        let mut raw_dirs: Vec<PathBuf> = Vec::new();
        if let Ok(env_paths) = std::env::var("PST_SEARCH_PATHS") {
            for part in env_paths.split([',', ';']) {
                let trimmed = part.trim();
                if !trimmed.is_empty() {
                    raw_dirs.push(PathBuf::from(trimmed));
                }
            }
        }
        raw_dirs.push(pst_dir.clone());
        if let Some(d) = exe_dir {
            raw_dirs.push(d);
        }
        if let Some(d) = cwd {
            raw_dirs.push(d);
        }
        if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
            let h = PathBuf::from(home);
            raw_dirs.push(h.join("Documents"));
            raw_dirs.push(h);
        }
        if cfg!(target_os = "linux") {
            raw_dirs.push(PathBuf::from("/root"));
            raw_dirs.push(PathBuf::from("/root/nokia"));
        }

        let mut seen = HashSet::new();
        let mut search_dirs = Vec::new();
        for d in raw_dirs {
            let canon = std::fs::canonicalize(&d).unwrap_or(d);
            if seen.insert(canon.clone()) {
                search_dirs.push(canon);
            }
        }

        let mut host = "127.0.0.1".to_string();
        let mut port: u16 = 8080;
        let mut open_browser = false;
        let mut server_only = !cfg!(target_os = "windows");
        let mut initial_pst: Option<PathBuf> = None;
        let mut custom_db: Option<PathBuf> = None;

        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--server" | "--no-gui" => {
                    server_only = true;
                    i += 1;
                }
                "--host" if i + 1 < args.len() => {
                    host = args[i + 1].clone();
                    i += 2;
                }
                "--port" if i + 1 < args.len() => {
                    if let Ok(p) = args[i + 1].parse::<u16>() {
                        port = p;
                    }
                    i += 2;
                }
                "--pst" if i + 1 < args.len() => {
                    initial_pst = Some(PathBuf::from(&args[i + 1]));
                    i += 2;
                }
                "--db" if i + 1 < args.len() => {
                    custom_db = Some(PathBuf::from(&args[i + 1]));
                    i += 2;
                }
                "--no-browser" => {
                    open_browser = false;
                    i += 1;
                }
                "--browser" => {
                    open_browser = true;
                    i += 1;
                }
                arg if !arg.starts_with('-') && initial_pst.is_none() => {
                    let p = PathBuf::from(arg);
                    if p.exists() {
                        initial_pst = Some(p);
                    }
                    i += 1;
                }
                _ => {
                    i += 1;
                }
            }
        }

        if let Some(p) = &initial_pst {
            if let Some(parent) = p.parent() {
                let canon = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
                if !search_dirs.contains(&canon) {
                    search_dirs.insert(0, canon);
                }
            }
        }

        Self {
            pst_dir,
            db_path: custom_db.unwrap_or(db_path),
            search_dirs: Arc::new(RwLock::new(search_dirs)),
            host,
            port,
            open_browser,
            server_only,
            initial_pst,
        }
    }

    pub fn get_search_dirs(&self) -> Vec<PathBuf> {
        self.search_dirs.read().unwrap().clone()
    }

    #[allow(dead_code)]
    pub fn add_search_dir(&self, dir: &Path) {
        let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let mut guard = self.search_dirs.write().unwrap();
        if !guard.contains(&canon) {
            guard.insert(0, canon);
        }
    }

    pub fn is_allowed_pst_path(&self, raw_path: &str) -> bool {
        if raw_path == COMBINED_ALIAS {
            return true;
        }
        let path = Path::new(raw_path);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if ext != "pst" && ext != "ost" {
            return false;
        }
        let canon = match std::fs::canonicalize(path) {
            Ok(c) => c,
            Err(_) => return false,
        };
        let dirs = self.search_dirs.read().unwrap();
        dirs.iter().any(|dir| canon.starts_with(dir))
    }
}

pub fn safe_header_filename(filename: Option<&str>, fallback: &str) -> String {
    let raw = filename.unwrap_or(fallback);
    let normalized = raw.replace('\\', "/");
    let base = Path::new(&normalized)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(fallback);
    let cleaned: String = base
        .chars()
        .filter(|&c| c != '"' && c != '\r' && c != '\n')
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}
