pub mod indexer;
pub mod merge;
pub mod search;

use crate::pst::{detect_folder_type, FolderNode, PstHandle};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, Default, Serialize)]
pub struct IndexProgress {
    pub is_indexing: bool,
    pub total_messages: i64,
    pub processed_messages: i64,
    pub current_folder: String,
    pub percent: f64,
    pub start_time: f64,
    pub elapsed_seconds: f64,
    pub indexed_folders: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct PstStats {
    pub pst_path: String,
    pub file_size: i64,
    pub total_messages: i64,
    pub indexed_messages: i64,
    pub total_attachments: i64,
    pub total_folders: i64,
    pub status: String,
    pub progress: IndexProgress,
}

#[derive(Clone)]
pub struct DbManager {
    pub db_path: PathBuf,
    pub progress: Arc<Mutex<IndexProgress>>,
    pub is_indexing: Arc<Mutex<bool>>,
    pub stop_flag: Arc<Mutex<bool>>,
    pub cancel_current_flag: Arc<Mutex<bool>>,
    pub current_indexing_pst: Arc<Mutex<Option<String>>>,
    pub index_queue: Arc<Mutex<VecDeque<(PstHandle, bool)>>>,
}

impl DbManager {
    pub fn new(db_path: PathBuf) -> Result<Self, String> {
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        let mgr = Self {
            db_path,
            progress: Arc::new(Mutex::new(IndexProgress::default())),
            is_indexing: Arc::new(Mutex::new(false)),
            stop_flag: Arc::new(Mutex::new(false)),
            cancel_current_flag: Arc::new(Mutex::new(false)),
            current_indexing_pst: Arc::new(Mutex::new(None)),
            index_queue: Arc::new(Mutex::new(VecDeque::new())),
        };
        mgr.init_schema()?;
        Ok(mgr)
    }

    pub fn connect(&self) -> Result<Connection, String> {
        let conn = Connection::open(&self.db_path).map_err(|e| e.to_string())?;
        conn.busy_timeout(Duration::from_secs(30))
            .map_err(|e| e.to_string())?;
        let _ = conn.execute_batch(
            "PRAGMA cache_size=-64000; PRAGMA temp_store=MEMORY;",
        );
        Ok(conn)
    }

    fn init_schema(&self) -> Result<(), String> {
        let conn = self.connect()?;
        let _ = conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;");
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS folders (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                pst_path TEXT NOT NULL,
                folder_path TEXT NOT NULL,
                name TEXT NOT NULL,
                folder_type TEXT NOT NULL,
                message_count INTEGER DEFAULT 0,
                subfolder_count INTEGER DEFAULT 0,
                parent_path TEXT,
                UNIQUE(pst_path, folder_path)
            );
            CREATE TABLE IF NOT EXISTS messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                pst_path TEXT NOT NULL,
                folder_path TEXT NOT NULL,
                msg_index INTEGER NOT NULL,
                subject TEXT,
                sender_name TEXT,
                sender_email TEXT,
                to_display TEXT,
                cc_display TEXT,
                date_str TEXT,
                timestamp INTEGER DEFAULT 0,
                has_attachments INTEGER DEFAULT 0,
                num_attachments INTEGER DEFAULT 0,
                snippet TEXT,
                is_read INTEGER DEFAULT 1,
                is_flagged INTEGER DEFAULT 0,
                UNIQUE(pst_path, folder_path, msg_index)
            );
            CREATE INDEX IF NOT EXISTS idx_msgs_folder ON messages(pst_path, folder_path, timestamp DESC);
            CREATE INDEX IF NOT EXISTS idx_msgs_timestamp ON messages(pst_path, timestamp DESC);
            CREATE INDEX IF NOT EXISTS idx_msgs_flags ON messages(pst_path, folder_path, is_read, is_flagged, has_attachments);

            CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                subject,
                sender_name,
                sender_email,
                to_display,
                snippet,
                content='messages',
                content_rowid='id'
            );

            CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
                INSERT INTO messages_fts(rowid, subject, sender_name, sender_email, to_display, snippet)
                VALUES (new.id, new.subject, new.sender_name, new.sender_email, new.to_display, new.snippet);
            END;
            CREATE TRIGGER IF NOT EXISTS messages_ad AFTER DELETE ON messages BEGIN
                INSERT INTO messages_fts(messages_fts, rowid, subject, sender_name, sender_email, to_display, snippet)
                VALUES ('delete', old.id, old.subject, old.sender_name, old.sender_email, old.to_display, old.snippet);
            END;
            CREATE TRIGGER IF NOT EXISTS messages_au AFTER UPDATE ON messages BEGIN
                INSERT INTO messages_fts(messages_fts, rowid, subject, sender_name, sender_email, to_display, snippet)
                VALUES ('delete', old.id, old.subject, old.sender_name, old.sender_email, old.to_display, old.snippet);
                INSERT INTO messages_fts(rowid, subject, sender_name, sender_email, to_display, snippet)
                VALUES (new.id, new.subject, new.sender_name, new.sender_email, new.to_display, new.snippet);
            END;

            CREATE TABLE IF NOT EXISTS attachments (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                pst_path TEXT NOT NULL,
                folder_path TEXT NOT NULL,
                msg_index INTEGER NOT NULL,
                att_index INTEGER NOT NULL,
                filename TEXT NOT NULL,
                size INTEGER DEFAULT 0,
                formatted_size TEXT,
                mime TEXT,
                extension TEXT,
                is_image INTEGER DEFAULT 0,
                is_pdf INTEGER DEFAULT 0,
                subject TEXT,
                sender_name TEXT,
                date_str TEXT,
                timestamp INTEGER DEFAULT 0,
                UNIQUE(pst_path, folder_path, msg_index, att_index)
            );
            CREATE INDEX IF NOT EXISTS idx_att_folder ON attachments(pst_path, folder_path, msg_index);
            CREATE INDEX IF NOT EXISTS idx_att_ext ON attachments(pst_path, extension, size DESC);

            CREATE TABLE IF NOT EXISTS pst_meta (
                pst_path TEXT PRIMARY KEY,
                file_size INTEGER DEFAULT 0,
                total_messages INTEGER DEFAULT 0,
                indexed_messages INTEGER DEFAULT 0,
                last_indexed_at TEXT,
                status TEXT DEFAULT 'pending'
            );

            CREATE TABLE IF NOT EXISTS message_signatures (
                sig TEXT PRIMARY KEY,
                msg_id INTEGER,
                pst_path TEXT NOT NULL,
                folder_path TEXT NOT NULL,
                msg_index INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_sig ON message_signatures(sig);

            CREATE TABLE IF NOT EXISTS pst_profiles (
                pst_path TEXT PRIMARY KEY,
                enabled INTEGER DEFAULT 1,
                sort_order INTEGER DEFAULT 0,
                updated_at TEXT DEFAULT (datetime('now'))
            );
            ",
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn save_pst_profiles(&self, configured: &[String], enabled: &[String]) {
        let Ok(mut conn) = self.connect() else {
            return;
        };
        let enabled_set: std::collections::HashSet<&str> =
            enabled.iter().map(String::as_str).collect();
        let Ok(tx) = conn.transaction() else {
            return;
        };
        let _ = tx.execute("DELETE FROM pst_profiles", []);
        if let Ok(mut stmt) = tx.prepare(
            "INSERT INTO pst_profiles (pst_path, enabled, sort_order, updated_at)
             VALUES (?1, ?2, ?3, datetime('now'))
             ON CONFLICT(pst_path) DO UPDATE SET
                enabled = excluded.enabled,
                sort_order = excluded.sort_order,
                updated_at = datetime('now')",
        ) {
            let mut seen = std::collections::HashSet::new();
            let mut order = 0i64;
            for p in configured {
                if seen.insert(p.as_str()) {
                    let en = if enabled_set.contains(p.as_str()) { 1 } else { 0 };
                    let _ = stmt.execute(params![p, en, order]);
                    order += 1;
                }
            }
            for p in enabled {
                if seen.insert(p.as_str()) {
                    let _ = stmt.execute(params![p, 1i64, order]);
                    order += 1;
                }
            }
        }
        let _ = tx.commit();
    }

    pub fn load_pst_profiles(&self) -> Vec<(String, bool)> {
        let Ok(conn) = self.connect() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT pst_path, enabled FROM pst_profiles ORDER BY sort_order ASC, updated_at ASC",
        ) else {
            return Vec::new();
        };
        stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0))
        })
        .ok()
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
    }

    pub fn count_messages_for_pst(&self, pst_path: &str) -> i64 {
        let Ok(conn) = self.connect() else {
            return 0;
        };
        let exists: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE pst_path = ?1 LIMIT 1)",
                [pst_path],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            return 0;
        }
        conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE pst_path = ?1",
            [pst_path],
            |r| r.get(0),
        )
        .unwrap_or(0)
    }

    pub fn is_pst_indexed(&self, pst_path: &str) -> bool {
        let Ok(conn) = self.connect() else {
            return false;
        };
        if let Ok(status) = conn.query_row(
            "SELECT status FROM pst_meta WHERE pst_path = ?1",
            [pst_path],
            |r| r.get::<_, String>(0),
        ) {
            if status == "complete" {
                return true;
            }
        }
        conn.query_row(
            "SELECT 1 FROM folders WHERE pst_path = ?1 LIMIT 1",
            [pst_path],
            |_| Ok(true),
        )
        .unwrap_or(false)
    }

    pub fn get_folder_tree(&self, pst_path: &str) -> Result<Vec<FolderNode>, String> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT folder_path, name, folder_type, message_count, subfolder_count
                 FROM folders WHERE pst_path = ?1 ORDER BY id ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows: Vec<(String, String, String, i64, i64)> = stmt
            .query_map([pst_path], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                ))
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();

        if rows.is_empty() {
            return Ok(Vec::new());
        }

        let mut count_stmt = conn
            .prepare("SELECT folder_path, COUNT(*) FROM messages WHERE pst_path = ?1 GROUP BY folder_path")
            .map_err(|e| e.to_string())?;
        let live_counts: HashMap<String, i64> = count_stmt
            .query_map([pst_path], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();

        let mut nodes: HashMap<String, FolderNode> = HashMap::new();
        let mut order: Vec<String> = Vec::with_capacity(rows.len());

        for (fp, name, ftype, stored_cnt, sub_cnt) in rows {
            let folder_type = if ftype.is_empty() {
                detect_folder_type(&name, "")
            } else {
                ftype
            };
            let msg_count = *live_counts.get(&fp).unwrap_or(&stored_cnt);
            order.push(fp.clone());
            nodes.insert(
                fp.clone(),
                FolderNode {
                    name,
                    path: fp,
                    folder_type,
                    message_count: msg_count,
                    subfolder_count: sub_cnt,
                    pst_path: Some(pst_path.to_string()),
                    children: Vec::new(),
                },
            );
        }

        let mut roots: Vec<String> = Vec::new();
        let mut child_map: HashMap<String, Vec<String>> = HashMap::new();
        for fp in &order {
            if let Some((parent, _)) = fp.rsplit_once('/') {
                if nodes.contains_key(parent) {
                    child_map.entry(parent.to_string()).or_default().push(fp.clone());
                    continue;
                }
            }
            roots.push(fp.clone());
        }

        fn build(
            fp: &str,
            nodes: &mut HashMap<String, FolderNode>,
            child_map: &HashMap<String, Vec<String>>,
        ) -> Option<FolderNode> {
            let mut node = nodes.remove(fp)?;
            if let Some(children_fps) = child_map.get(fp) {
                for cfp in children_fps {
                    if let Some(child) = build(cfp, nodes, child_map) {
                        node.children.push(child);
                    }
                }
                node.subfolder_count = node.children.len() as i64;
            }
            Some(node)
        }

        let mut tree = Vec::new();
        for rfp in roots {
            if let Some(node) = build(&rfp, &mut nodes, &child_map) {
                tree.push(node);
            }
        }
        Ok(tree)
    }

    pub fn find_folder_by_type(&self, pst_path: &str, folder_type: &str) -> Option<String> {
        let conn = self.connect().ok()?;
        let like = format!("%{folder_type}%");
        conn.query_row(
            "SELECT folder_path FROM folders
             WHERE pst_path = ?1 AND (folder_type = ?2 OR LOWER(name) LIKE ?3)
             ORDER BY CASE WHEN LOWER(name) = ?2 THEN 0 ELSE 1 END, message_count DESC
             LIMIT 1",
            params![pst_path, folder_type, like],
            |r| r.get::<_, String>(0),
        )
        .ok()
    }

    pub fn find_folders_by_type_multi(
        &self,
        pst_paths: &[String],
        folder_type: &str,
    ) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for p in pst_paths {
            if let Some(fp) = self.find_folder_by_type(p, folder_type) {
                out.push((p.clone(), fp));
            }
        }
        out
    }

    pub fn wrap_mailbox_node(pst_path: &str, children: Vec<FolderNode>) -> FolderNode {
        fn sum_msgs(nodes: &[FolderNode]) -> i64 {
            nodes
                .iter()
                .map(|n| n.message_count + sum_msgs(&n.children))
                .sum()
        }
        let name = Path::new(pst_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(pst_path)
            .to_string();
        let total = sum_msgs(&children);
        FolderNode {
            name,
            path: format!("__pst_all__:{pst_path}"),
            folder_type: "mailbox".to_string(),
            message_count: total,
            subfolder_count: children.len() as i64,
            pst_path: Some(pst_path.to_string()),
            children,
        }
    }

    pub fn resolve_combined_signature(
        &self,
        msg_index: i64,
        combined_alias: &str,
    ) -> Option<(String, String, usize)> {
        let conn = self.connect().ok()?;
        conn.query_row(
            "SELECT pst_path, folder_path, msg_index FROM message_signatures
             WHERE msg_id = ?1 AND pst_path != ?2 LIMIT 1",
            params![msg_index, combined_alias],
            |r| {
                let p: String = r.get(0)?;
                let fp: String = r.get(1)?;
                let idx: i64 = r.get(2)?;
                Ok((p, fp, idx.max(0) as usize))
            },
        )
        .ok()
    }

    pub fn toggle_flag(
        &self,
        pst_path: &str,
        folder_path: &str,
        msg_index: i64,
        is_flagged: bool,
    ) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute(
            "UPDATE messages SET is_flagged = ?1 WHERE pst_path = ?2 AND folder_path = ?3 AND msg_index = ?4",
            params![if is_flagged { 1 } else { 0 }, pst_path, folder_path, msg_index],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn toggle_read(
        &self,
        pst_path: &str,
        folder_path: &str,
        msg_index: i64,
        is_read: bool,
    ) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute(
            "UPDATE messages SET is_read = ?1 WHERE pst_path = ?2 AND folder_path = ?3 AND msg_index = ?4",
            params![if is_read { 1 } else { 0 }, pst_path, folder_path, msg_index],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_pst_counts_and_combined(
        &self,
        combined_alias: &str,
    ) -> (HashMap<String, (i64, i64, String)>, i64) {
        let mut map = HashMap::new();
        let Ok(conn) = self.connect() else {
            return (map, 0);
        };
        if let Ok(mut stmt) =
            conn.prepare("SELECT pst_path, indexed_messages, total_messages, status FROM pst_meta")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1).unwrap_or(0),
                    r.get::<_, i64>(2).unwrap_or(0),
                    r.get::<_, String>(3).unwrap_or_else(|_| "idle".to_string()),
                ))
            }) {
                for row in rows.flatten() {
                    let (p, indexed, total, st) = row;
                    map.insert(p, (indexed, total.max(indexed), st));
                }
            }
        }
        let comb_exists: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE pst_path = ?1 LIMIT 1)",
                [combined_alias],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let comb_count = if comb_exists != 0 {
            conn.query_row(
                "SELECT COUNT(*) FROM messages WHERE pst_path = ?1",
                [combined_alias],
                |r| r.get(0),
            )
            .unwrap_or(0)
        } else {
            0
        };
        (map, comb_count)
    }

    pub fn get_stats_multi(&self, pst_paths: &[String]) -> PstStats {
        if pst_paths.len() == 1 {
            return self.get_stats(&pst_paths[0]);
        }
        let mut file_size = 0i64;
        let mut total_messages = 0i64;
        let mut indexed_messages = 0i64;
        let mut total_attachments = 0i64;
        let mut total_folders = 0i64;
        let mut any_indexing = false;

        for p in pst_paths {
            let s = self.get_stats(p);
            file_size += s.file_size;
            total_messages += s.total_messages;
            indexed_messages += s.indexed_messages;
            total_attachments += s.total_attachments;
            total_folders += s.total_folders;
            if s.status == "indexing" {
                any_indexing = true;
            }
        }
        let progress = self
            .progress
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default();
        let status = if progress.is_indexing || any_indexing {
            "indexing".to_string()
        } else if indexed_messages > 0 {
            "complete".to_string()
        } else {
            "idle".to_string()
        };
        PstStats {
            pst_path: format!("multi://{}", pst_paths.len()),
            file_size,
            total_messages,
            indexed_messages,
            total_attachments,
            total_folders,
            status,
            progress,
        }
    }

    pub fn get_stats(&self, pst_path: &str) -> PstStats {
        let mut file_size = 0i64;
        let mut total_messages = 0i64;
        let mut status_opt: Option<String> = None;
        let mut indexed_count = 0i64;
        let mut att_count = 0i64;
        let mut folder_count = 0i64;
        let actively_indexing = self.is_indexing.lock().map(|b| *b).unwrap_or(false);

        if let Ok(conn) = self.connect() {
            if let Ok((fs, tm, im, st)) = conn.query_row(
                "SELECT file_size, total_messages, indexed_messages, status FROM pst_meta WHERE pst_path = ?1",
                [pst_path],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            ) {
                file_size = fs;
                total_messages = tm;
                indexed_count = im;
                status_opt = Some(st);
            }
            if indexed_count == 0 && status_opt.as_deref() != Some("indexing") {
                indexed_count = conn
                    .query_row(
                        "SELECT COUNT(*) FROM messages WHERE pst_path = ?1",
                        [pst_path],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
            }
            if !actively_indexing && indexed_count == 0 {
                att_count = conn
                    .query_row(
                        "SELECT COUNT(*) FROM attachments WHERE pst_path = ?1",
                        [pst_path],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
            }
            folder_count = conn
                .query_row(
                    "SELECT COUNT(*) FROM folders WHERE pst_path = ?1",
                    [pst_path],
                    |r| r.get(0),
                )
                .unwrap_or(0);
        }
        if file_size == 0 && Path::new(pst_path).exists() {
            file_size = std::fs::metadata(pst_path).map(|m| m.len() as i64).unwrap_or(0);
        }
        if total_messages == 0 {
            total_messages = indexed_count;
        }
        let status = status_opt.unwrap_or_else(|| {
            if indexed_count > 0 {
                "complete".to_string()
            } else {
                "idle".to_string()
            }
        });
        let progress = self
            .progress
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default();

        PstStats {
            pst_path: pst_path.to_string(),
            file_size,
            total_messages,
            indexed_messages: indexed_count,
            total_attachments: att_count,
            total_folders: folder_count,
            status,
            progress,
        }
    }
}
