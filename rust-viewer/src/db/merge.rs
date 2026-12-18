use super::DbManager;
use crate::config::COMBINED_ALIAS;
use crate::pst::{FolderNode, IndexStreamEvent, IndexedMessageItem, PstHandle};
use rusqlite::params;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::Path;
use std::sync::mpsc;
use std::time::Instant;

fn compute_signature(
    subject: &str,
    sender_email: &str,
    sender_name: &str,
    timestamp: i64,
    num_att: i64,
    snippet: &str,
) -> String {
    let subj = subject.trim().to_ascii_lowercase();
    let sender = if !sender_email.trim().is_empty() {
        sender_email.trim().to_ascii_lowercase()
    } else {
        sender_name.trim().to_ascii_lowercase()
    };
    let snip: String = snippet.chars().take(50).collect::<String>().trim().to_ascii_lowercase();
    let raw = format!("{subj}|{sender}|{timestamp}|{num_att}|{snip}");
    let hash = Sha256::digest(raw.as_bytes());
    let mut hex = String::with_capacity(64);
    for b in hash {
        use std::fmt::Write as _;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

pub fn run_merge(db: &DbManager, base_pst: &str, extra_psts: &[String]) -> Result<(), String> {
    let t0 = Instant::now();
    println!("=== Starting Pure-Rust PST Deduplication & Merging ===");
    println!("Base Snapshot: {base_pst}");

    let mut conn = db.connect()?;
    conn.execute_batch(
        "DELETE FROM messages WHERE pst_path = ?1;
         DELETE FROM attachments WHERE pst_path = ?1;
         DELETE FROM folders WHERE pst_path = ?1;
         DELETE FROM pst_meta WHERE pst_path = ?1;
         DELETE FROM message_signatures;"
    )
    .ok();

    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM messages WHERE pst_path = ?1", [COMBINED_ALIAS])
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM attachments WHERE pst_path = ?1", [COMBINED_ALIAS])
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM folders WHERE pst_path = ?1", [COMBINED_ALIAS])
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM pst_meta WHERE pst_path = ?1", [COMBINED_ALIAS])
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM message_signatures", [])
        .map_err(|e| e.to_string())?;

    tx.execute(
        "INSERT INTO messages (pst_path, folder_path, msg_index, subject, sender_name, sender_email,
            to_display, cc_display, date_str, timestamp, has_attachments, num_attachments, snippet, is_read, is_flagged)
         SELECT ?1, folder_path, msg_index, subject, sender_name, sender_email,
            to_display, cc_display, date_str, timestamp, has_attachments, num_attachments, snippet, is_read, is_flagged
         FROM messages WHERE pst_path = ?2",
        params![COMBINED_ALIAS, base_pst],
    )
    .map_err(|e| e.to_string())?;

    tx.execute(
        "INSERT INTO attachments (pst_path, folder_path, msg_index, att_index, filename, size, formatted_size,
            mime, extension, is_image, is_pdf, subject, sender_name, date_str, timestamp)
         SELECT ?1, folder_path, msg_index, att_index, filename, size, formatted_size,
            mime, extension, is_image, is_pdf, subject, sender_name, date_str, timestamp
         FROM attachments WHERE pst_path = ?2",
        params![COMBINED_ALIAS, base_pst],
    )
    .map_err(|e| e.to_string())?;

    tx.execute(
        "INSERT INTO folders (pst_path, folder_path, name, folder_type, message_count, subfolder_count, parent_path)
         SELECT ?1, folder_path, name, folder_type, message_count, subfolder_count, parent_path
         FROM folders WHERE pst_path = ?2",
        params![COMBINED_ALIAS, base_pst],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;

    let mut existing_sigs: HashSet<String> = HashSet::new();
    let mut existing_folders: HashSet<String> = HashSet::new();
    {
        let mut stmt = conn
            .prepare("SELECT folder_path FROM folders WHERE pst_path = ?1")
            .map_err(|e| e.to_string())?;
        for r in stmt
            .query_map([COMBINED_ALIAS], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .flatten()
        {
            existing_folders.insert(r);
        }
    }

    {
        let base_rows: Vec<(i64, String, i64, String, String, String, i64, i64, String)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT id, folder_path, msg_index, subject, sender_name, sender_email, timestamp, num_attachments, snippet
                     FROM messages WHERE pst_path = ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows: Vec<_> = stmt.query_map([base_pst], |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    r.get(2)?,
                    r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    r.get::<_, Option<i64>>(6)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(7)?.unwrap_or(0),
                    r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                ))
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
            rows
        };

        let tx = conn.transaction().map_err(|e| e.to_string())?;
        {
            let mut sig_stmt = tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO message_signatures (sig, msg_id, pst_path, folder_path, msg_index)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .map_err(|e| e.to_string())?;
            for (id, fp, midx, subj, sname, semail, ts, natt, snip) in base_rows {
                let sig = compute_signature(&subj, &semail, &sname, ts, natt, &snip);
                existing_sigs.insert(sig.clone());
                let _ = sig_stmt.execute(params![sig, id, base_pst, fp, midx]);
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
    }

    let mut next_msg_idx = (existing_sigs.len() as i64) + 10_000;
    let mut total_dups = 0i64;
    let mut total_new = 0i64;

    for src_path in extra_psts {
        let p = Path::new(src_path);
        if !p.exists() {
            println!("Skipping missing archive: {src_path}");
            continue;
        }
        println!("--- Scanning & Deduplicating: {src_path} ---");
        let handle = PstHandle::open(p)?;
        let src_canon = handle.pst_path.clone();
        let (tx_ev, rx_ev) = mpsc::sync_channel::<IndexStreamEvent>(1024);
        handle.stream_index(tx_ev)?;

        let mut batch: Vec<(i64, String, IndexedMessageItem)> = Vec::with_capacity(500);

        while let Ok(ev) = rx_ev.recv() {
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
                    let tx_sql = conn.transaction().map_err(|e| e.to_string())?;
                    for f in flat {
                        if !existing_folders.contains(&f.path) {
                            let parent = Path::new(&f.path)
                                .parent()
                                .and_then(|p| p.to_str())
                                .unwrap_or("");
                            let _ = tx_sql.execute(
                                "INSERT OR IGNORE INTO folders (pst_path, folder_path, name, folder_type, message_count, subfolder_count, parent_path)
                                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                                params![
                                    COMBINED_ALIAS,
                                    f.path,
                                    f.name,
                                    f.folder_type,
                                    f.message_count,
                                    f.subfolder_count,
                                    parent
                                ],
                            );
                            existing_folders.insert(f.path);
                        }
                    }
                    tx_sql.commit().map_err(|e| e.to_string())?;
                }
                IndexStreamEvent::Message(item) => {
                    let s = &item.summary;
                    let sig = compute_signature(
                        &s.subject,
                        &s.sender_email,
                        &s.sender_name,
                        s.timestamp,
                        s.num_attachments,
                        &s.snippet,
                    );
                    if existing_sigs.contains(&sig) {
                        total_dups += 1;
                        continue;
                    }
                    existing_sigs.insert(sig.clone());
                    next_msg_idx += 1;
                    total_new += 1;
                    batch.push((next_msg_idx, sig, item));
                    if batch.len() >= 500 {
                        flush_merge_batch(&mut conn, &src_canon, &batch)?;
                        batch.clear();
                    }
                }
                IndexStreamEvent::Finished => break,
                IndexStreamEvent::Error(e) => return Err(e),
                _ => {}
            }
        }
        if !batch.is_empty() {
            flush_merge_batch(&mut conn, &src_canon, &batch)?;
            batch.clear();
        }
    }

    conn.execute_batch(
        "DELETE FROM messages_fts;
         INSERT INTO messages_fts (rowid, subject, sender_name, sender_email, to_display, snippet)
         SELECT id, subject, sender_name, sender_email, to_display, snippet FROM messages;",
    )
    .map_err(|e| e.to_string())?;

    conn.execute(
        "UPDATE folders SET message_count = (
            SELECT COUNT(*) FROM messages m
            WHERE m.pst_path = folders.pst_path AND m.folder_path = folders.folder_path
         ) WHERE pst_path = ?1",
        [COMBINED_ALIAS],
    )
    .map_err(|e| e.to_string())?;

    let combined_total: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE pst_path = ?1",
            [COMBINED_ALIAS],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let mut total_src_size = std::fs::metadata(base_pst).map(|m| m.len() as i64).unwrap_or(0);
    for ep in extra_psts {
        total_src_size += std::fs::metadata(ep).map(|m| m.len() as i64).unwrap_or(0);
    }

    conn.execute(
        "INSERT INTO pst_meta (pst_path, file_size, total_messages, indexed_messages, last_indexed_at, status)
         VALUES (?1, ?2, ?3, ?4, datetime('now'), 'complete')
         ON CONFLICT(pst_path) DO UPDATE SET
            file_size=excluded.file_size,
            total_messages=excluded.total_messages,
            indexed_messages=excluded.indexed_messages,
            status='complete'",
        params![COMBINED_ALIAS, total_src_size, combined_total, combined_total],
    )
    .map_err(|e| e.to_string())?;

    println!(
        "=== Merge Complete in {:.2}s: {combined_total} total ({total_new} new, {total_dups} duplicates skipped) ===",
        t0.elapsed().as_secs_f64()
    );
    Ok(())
}

fn flush_merge_batch(
    conn: &mut rusqlite::Connection,
    src_pst: &str,
    batch: &[(i64, String, IndexedMessageItem)],
) -> Result<(), String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    {
        let mut msg_stmt = tx
            .prepare_cached(
                "INSERT OR IGNORE INTO messages (
                    pst_path, folder_path, msg_index, subject, sender_name, sender_email,
                    to_display, cc_display, date_str, timestamp, has_attachments, num_attachments,
                    snippet, is_read, is_flagged
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 1, 0)",
            )
            .map_err(|e| e.to_string())?;
        let mut att_stmt = tx
            .prepare_cached(
                "INSERT OR IGNORE INTO attachments (
                    pst_path, folder_path, msg_index, att_index, filename, size, formatted_size,
                    mime, extension, is_image, is_pdf, subject, sender_name, date_str, timestamp
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            )
            .map_err(|e| e.to_string())?;
        let mut sig_stmt = tx
            .prepare_cached(
                "INSERT OR IGNORE INTO message_signatures (sig, msg_id, pst_path, folder_path, msg_index)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )
            .map_err(|e| e.to_string())?;

        for (new_idx, sig, item) in batch {
            let s = &item.summary;
            let _ = msg_stmt.execute(params![
                COMBINED_ALIAS,
                s.folder_path,
                new_idx,
                s.subject,
                s.sender_name,
                s.sender_email,
                s.to_display,
                s.cc_display,
                s.date_str,
                s.timestamp,
                if s.has_attachments { 1 } else { 0 },
                s.num_attachments,
                s.snippet
            ]);
            for a in &item.attachments {
                let _ = att_stmt.execute(params![
                    COMBINED_ALIAS,
                    s.folder_path,
                    new_idx,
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
            let _ = sig_stmt.execute(params![sig, new_idx, src_pst, s.folder_path, s.msg_index]);
        }
    }
    tx.commit().map_err(|e| e.to_string())
}
