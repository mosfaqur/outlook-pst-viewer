use super::{DbManager, IndexProgress};
use crate::pst::{FolderNode, IndexStreamEvent, IndexedMessageItem, PstHandle};
use rusqlite::{params, Connection};
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

impl DbManager {
    pub fn is_pst_fully_indexed(&self, pst_path: &str) -> bool {
        let Ok(conn) = self.connect() else {
            return false;
        };
        let Ok((status, stored_size)) = conn.query_row(
            "SELECT status, file_size FROM pst_meta WHERE pst_path = ?1",
            [pst_path],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1).unwrap_or(0))),
        ) else {
            return false;
        };
        if status != "complete" {
            return false;
        }
        if stored_size > 0 {
            if let Ok(meta) = std::fs::metadata(pst_path) {
                if meta.len() as i64 != stored_size {
                    return false;
                }
            }
        }
        true
    }

    pub fn cancel_pst_indexing(&self, pst_path: &str) {
        {
            let mut q = self.index_queue.lock().unwrap();
            q.retain(|(h, _)| h.pst_path != pst_path);
        }
        if let Some(cur) = self.current_indexing_pst.lock().unwrap().as_deref() {
            if cur == pst_path {
                *self.cancel_current_flag.lock().unwrap() = true;
            }
        }
    }

    pub fn start_indexing(&self, pst: PstHandle, force: bool) {
        if !force && self.is_pst_fully_indexed(&pst.pst_path) {
            return;
        }
        {
            let mut running = self.is_indexing.lock().unwrap();
            if *running {
                let is_current = self
                    .current_indexing_pst
                    .lock()
                    .unwrap()
                    .as_deref()
                    == Some(pst.pst_path.as_str());
                if is_current && !force {
                    *self.cancel_current_flag.lock().unwrap() = false;
                    return;
                }
                let mut q = self.index_queue.lock().unwrap();
                if !q.iter().any(|(h, f)| h.pst_path == pst.pst_path && *f == force) {
                    q.push_back((pst, force));
                }
                return;
            }
            *running = true;
        }
        *self.stop_flag.lock().unwrap() = false;
        *self.cancel_current_flag.lock().unwrap() = false;

        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);

        {
            let mut prog = self.progress.lock().unwrap();
            *prog = IndexProgress {
                is_indexing: true,
                total_messages: 0,
                processed_messages: 0,
                current_folder: String::new(),
                percent: 0.0,
                start_time: now_secs,
                elapsed_seconds: 0.0,
                indexed_folders: 0,
            };
        }

        let db = self.clone();
        thread::spawn(move || {
            let mut current = Some((pst, force));
            while let Some((handle, do_force)) = current {
                if *db.stop_flag.lock().unwrap() {
                    break;
                }
                db.run_index_worker(handle, do_force);
                current = db.index_queue.lock().unwrap().pop_front();
                if current.is_some() {
                    let mut prog = db.progress.lock().unwrap();
                    prog.is_indexing = true;
                    prog.processed_messages = 0;
                    prog.total_messages = 0;
                    prog.percent = 0.0;
                    prog.indexed_folders = 0;
                }
            }
            db.progress.lock().unwrap().is_indexing = false;
            *db.is_indexing.lock().unwrap() = false;
        });
    }

    fn run_index_worker(&self, pst: PstHandle, force: bool) {
        let started = Instant::now();
        let pst_path = pst.pst_path.clone();

        if !force && self.is_pst_fully_indexed(&pst_path) {
            return;
        }

        *self.current_indexing_pst.lock().unwrap() = Some(pst_path.clone());
        *self.cancel_current_flag.lock().unwrap() = false;

        let (tx, rx) = mpsc::sync_channel::<IndexStreamEvent>(1024);
        if let Err(e) = pst.stream_index(tx) {
            eprintln!("Failed to start PST index stream: {e}");
            *self.current_indexing_pst.lock().unwrap() = None;
            return;
        }

        let Ok(mut conn) = self.connect() else {
            *self.current_indexing_pst.lock().unwrap() = None;
            return;
        };

        let mut total_messages_all = 0i64;
        let mut processed_count = 0i64;
        let mut finished_cleanly = false;
        let mut batch: Vec<IndexedMessageItem> = Vec::with_capacity(500);
        const BATCH_SIZE: usize = 500;

        while let Ok(ev) = rx.recv() {
            if *self.stop_flag.lock().unwrap() || *self.cancel_current_flag.lock().unwrap() {
                break;
            }
            match ev {
                IndexStreamEvent::FolderTree(tree) => {
                    let mut flat = Vec::new();
                    fn collect(nodes: &[FolderNode], out: &mut Vec<FolderNode>) {
                        for n in nodes {
                            out.push(n.clone());
                            collect(&n.children, out);
                        }
                    }
                    collect(&tree, &mut flat);
                    total_messages_all = flat.iter().map(|f| f.message_count).sum();
                    self.progress.lock().unwrap().total_messages = total_messages_all;

                    if let Ok(tx_sql) = conn.transaction() {
                        for f in &flat {
                            let parent = Path::new(&f.path)
                                .parent()
                                .and_then(|p| p.to_str())
                                .unwrap_or("");
                            let _ = tx_sql.execute(
                                "INSERT INTO folders (pst_path, folder_path, name, folder_type, message_count, subfolder_count, parent_path)
                                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                                 ON CONFLICT(pst_path, folder_path) DO UPDATE SET
                                    message_count = excluded.message_count,
                                    subfolder_count = excluded.subfolder_count",
                                params![
                                    pst_path,
                                    f.path,
                                    f.name,
                                    f.folder_type,
                                    f.message_count,
                                    f.subfolder_count,
                                    parent
                                ],
                            );
                        }
                        let file_size = std::fs::metadata(&pst_path)
                            .map(|m| m.len() as i64)
                            .unwrap_or(0);
                        let _ = tx_sql.execute(
                            "INSERT INTO pst_meta (pst_path, file_size, total_messages, indexed_messages, last_indexed_at, status)
                             VALUES (?1, ?2, ?3, 0, datetime('now'), 'indexing')
                             ON CONFLICT(pst_path) DO UPDATE SET
                                file_size = excluded.file_size,
                                total_messages = excluded.total_messages,
                                status = 'indexing'",
                            params![pst_path, file_size, total_messages_all],
                        );
                        let _ = tx_sql.commit();
                    }
                }
                IndexStreamEvent::FolderStart { folder_name } => {
                    self.progress.lock().unwrap().current_folder = folder_name;
                }
                IndexStreamEvent::Message(item) => {
                    batch.push(item);
                    processed_count += 1;
                    if batch.len() >= BATCH_SIZE {
                        commit_batch(&mut conn, &pst_path, &batch);
                        batch.clear();
                        let _ = conn.execute(
                            "UPDATE pst_meta SET indexed_messages = ?1 WHERE pst_path = ?2",
                            params![processed_count, pst_path],
                        );
                        let mut p = self.progress.lock().unwrap();
                        p.processed_messages = processed_count;
                        p.percent = ((processed_count as f64 / total_messages_all.max(1) as f64)
                            * 1000.0)
                            .round()
                            / 10.0;
                        p.elapsed_seconds = (started.elapsed().as_secs_f64() * 10.0).round() / 10.0;
                    }
                }
                IndexStreamEvent::FolderDone => {
                    self.progress.lock().unwrap().indexed_folders += 1;
                }
                IndexStreamEvent::Finished => {
                    finished_cleanly = true;
                    break;
                }
                IndexStreamEvent::Error(e) => {
                    eprintln!("Indexing stream error: {e}");
                    break;
                }
            }
        }

        if !batch.is_empty() {
            commit_batch(&mut conn, &pst_path, &batch);
            batch.clear();
        }

        let final_status = if finished_cleanly { "complete" } else { "paused" };
        let _ = conn.execute(
            "UPDATE pst_meta SET indexed_messages = ?1, last_indexed_at = datetime('now'), status = ?2 WHERE pst_path = ?3",
            params![processed_count, final_status, pst_path],
        );

        let mut p = self.progress.lock().unwrap();
        p.processed_messages = processed_count;
        if finished_cleanly {
            p.percent = 100.0;
        }
        p.elapsed_seconds = (started.elapsed().as_secs_f64() * 10.0).round() / 10.0;
        drop(p);
        *self.current_indexing_pst.lock().unwrap() = None;
        *self.cancel_current_flag.lock().unwrap() = false;
    }
}

fn commit_batch(conn: &mut Connection, pst_path: &str, items: &[IndexedMessageItem]) {
    let Ok(tx) = conn.transaction() else {
        return;
    };
    {
        let Ok(mut msg_stmt) = tx.prepare_cached(
            "INSERT INTO messages (
                pst_path, folder_path, msg_index, subject, sender_name, sender_email,
                to_display, cc_display, date_str, timestamp, has_attachments, num_attachments,
                snippet, is_read, is_flagged
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
            ON CONFLICT(pst_path, folder_path, msg_index) DO UPDATE SET
                subject=excluded.subject,
                sender_name=excluded.sender_name,
                sender_email=excluded.sender_email,
                to_display=excluded.to_display,
                cc_display=excluded.cc_display,
                date_str=excluded.date_str,
                timestamp=excluded.timestamp,
                has_attachments=excluded.has_attachments,
                num_attachments=excluded.num_attachments,
                snippet=excluded.snippet",
        ) else {
            return;
        };
        let Ok(mut att_stmt) = tx.prepare_cached(
            "INSERT INTO attachments (
                pst_path, folder_path, msg_index, att_index, filename, size, formatted_size,
                mime, extension, is_image, is_pdf, subject, sender_name, date_str, timestamp
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
            ON CONFLICT(pst_path, folder_path, msg_index, att_index) DO UPDATE SET
                filename=excluded.filename,
                size=excluded.size,
                formatted_size=excluded.formatted_size,
                mime=excluded.mime,
                extension=excluded.extension,
                is_image=excluded.is_image,
                is_pdf=excluded.is_pdf,
                subject=excluded.subject,
                sender_name=excluded.sender_name,
                date_str=excluded.date_str,
                timestamp=excluded.timestamp",
        ) else {
            return;
        };

        for item in items {
            let s = &item.summary;
            let _ = msg_stmt.execute(params![
                pst_path,
                s.folder_path,
                s.msg_index,
                s.subject,
                s.sender_name,
                s.sender_email,
                s.to_display,
                s.cc_display,
                s.date_str,
                s.timestamp,
                if s.has_attachments { 1 } else { 0 },
                s.num_attachments,
                s.snippet,
                1,
                0
            ]);
            for a in &item.attachments {
                let _ = att_stmt.execute(params![
                    pst_path,
                    s.folder_path,
                    s.msg_index,
                    a.att_index,
                    a.filename,
                    a.size as i64,
                    a.formatted_size,
                    a.mime,
                    a.extension,
                    if a.is_image { 1 } else { 0 },
                    if a.is_pdf { 1 } else { 0 },
                    s.subject,
                    s.sender_name,
                    s.date_str,
                    s.timestamp
                ]);
            }
        }
    }
    let _ = tx.commit();
}
