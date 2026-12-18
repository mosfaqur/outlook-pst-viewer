use super::DbManager;
use crate::pst::{url_encode_component, MessageSummary};
use rusqlite::types::Value;
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize)]
pub struct SearchResultItem {
    #[serde(flatten)]
    pub summary: MessageSummary,
    pub match_subject: String,
    pub match_snippet: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AttachmentQueryItem {
    pub id: i64,
    pub pst_path: String,
    pub folder_path: String,
    pub msg_index: i64,
    pub att_index: i64,
    pub filename: String,
    pub size: i64,
    pub formatted_size: String,
    pub mime: String,
    pub extension: String,
    pub is_image: bool,
    pub is_pdf: bool,
    pub subject: String,
    pub sender_name: String,
    pub date_str: String,
    pub timestamp: i64,
    pub download_url: String,
    pub preview_url: String,
}

pub fn build_smart_fts_query(query: &str, mode: &str) -> String {
    let cleaned: String = query
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c.is_whitespace() || "@.-:".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.is_empty() {
        return String::new();
    }

    let mut groups = Vec::with_capacity(words.len());
    for w in words {
        let w_clean = w.trim();
        let w_lower = w_clean.to_ascii_lowercase();
        if w_lower.is_empty() {
            continue;
        }
        let mut variants = BTreeSet::new();
        variants.insert(w_clean.to_string());

        if w_lower.len() >= 3 {
            if w_lower.ends_with("ies") && w_lower.len() > 4 {
                variants.insert(format!("{}y", &w_clean[..w_clean.len() - 3]));
            } else if w_lower.ends_with("es") && w_lower.len() > 4 {
                variants.insert(w_clean[..w_clean.len() - 2].to_string());
                variants.insert(w_clean[..w_clean.len() - 1].to_string());
            } else if w_lower.ends_with('s') && !w_lower.ends_with("ss") {
                variants.insert(w_clean[..w_clean.len() - 1].to_string());
            } else if w_lower.ends_with("ing") && w_lower.len() > 5 {
                variants.insert(w_clean[..w_clean.len() - 3].to_string());
            } else if w_lower.ends_with("ed") && w_lower.len() > 4 {
                variants.insert(w_clean[..w_clean.len() - 2].to_string());
                variants.insert(w_clean[..w_clean.len() - 1].to_string());
            }
        }

        if variants.len() == 1 {
            groups.push(format!("\"{w_clean}\"*"));
        } else {
            let joined = variants
                .into_iter()
                .map(|v| format!("\"{v}\"*"))
                .collect::<Vec<_>>()
                .join(" OR ");
            groups.push(format!("({joined})"));
        }
    }

    let delim = if mode == "and" { " AND " } else { " OR " };
    groups.join(delim)
}

fn append_message_filters(
    where_clauses: &mut Vec<String>,
    params: &mut Vec<Value>,
    folder_path: Option<&str>,
    filter_type: &str,
    has_attachment: Option<bool>,
    date_from: Option<i64>,
    date_to: Option<i64>,
) {
    if let Some(fp) = folder_path {
        if !fp.is_empty() {
            where_clauses.push("m.folder_path = ?".to_string());
            params.push(Value::Text(fp.to_string()));
        }
    }
    match filter_type {
        "unread" => where_clauses.push("m.is_read = 0".to_string()),
        "flagged" => where_clauses.push("m.is_flagged = 1".to_string()),
        "has_attachments" => where_clauses.push("m.has_attachments = 1".to_string()),
        _ => {}
    }
    match has_attachment {
        Some(true) => where_clauses.push("m.has_attachments = 1".to_string()),
        Some(false) => where_clauses.push("m.has_attachments = 0".to_string()),
        None => {}
    }
    if let Some(df) = date_from {
        where_clauses.push("m.timestamp >= ?".to_string());
        params.push(Value::Integer(df));
    }
    if let Some(dt) = date_to {
        where_clauses.push("m.timestamp <= ?".to_string());
        params.push(Value::Integer(dt));
    }
}

fn append_pst_filter(
    where_clauses: &mut Vec<String>,
    params: &mut Vec<Value>,
    col_prefix: &str,
    pst_paths: &[String],
    use_plus: bool,
) {
    if pst_paths.is_empty() {
        where_clauses.push("1 = 0".to_string());
        return;
    }
    let plus = if use_plus { "+" } else { "" };
    if pst_paths.len() == 1 {
        where_clauses.push(format!("{plus}{col_prefix}pst_path = ?"));
        params.push(Value::Text(pst_paths[0].clone()));
    } else {
        let placeholders = vec!["?"; pst_paths.len()].join(", ");
        where_clauses.push(format!("{plus}{col_prefix}pst_path IN ({placeholders})"));
        for p in pst_paths {
            params.push(Value::Text(p.clone()));
        }
    }
}

fn row_to_summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<MessageSummary> {
    Ok(MessageSummary {
        folder_path: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
        pst_path: r.get::<_, Option<String>>(1)?,
        msg_index: r.get(3)?,
        subject: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
        sender_name: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
        sender_email: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
        to_display: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
        cc_display: r.get::<_, Option<String>>(8)?.unwrap_or_default(),
        date_str: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
        timestamp: r.get::<_, Option<i64>>(10)?.unwrap_or(0),
        has_attachments: r.get::<_, Option<i64>>(11)?.unwrap_or(0) != 0,
        num_attachments: r.get::<_, Option<i64>>(12)?.unwrap_or(0),
        snippet: r.get::<_, Option<String>>(13)?.unwrap_or_default(),
        is_read: r.get::<_, Option<i64>>(14)?.unwrap_or(1) != 0,
        is_flagged: r.get::<_, Option<i64>>(15)?.unwrap_or(0) != 0,
    })
}

impl DbManager {
    pub fn query_messages(
        &self,
        pst_paths: &[String],
        folder_path: Option<&str>,
        filter_type: &str,
        sort_by: &str,
        sort_dir: &str,
        search_query: Option<&str>,
        offset: i64,
        limit: i64,
    ) -> Result<(Vec<MessageSummary>, i64), String> {
        let conn = self.connect()?;

        // Support virtual mailbox root "__pst_all__:<path>" to view all folders in a specific PST
        let mut owned_single: Vec<String> = Vec::new();
        let (eff_psts, eff_folder) = if let Some(fp) = folder_path {
            if let Some(target_pst) = fp.strip_prefix("__pst_all__:") {
                owned_single.push(target_pst.to_string());
                (owned_single.as_slice(), None)
            } else {
                (pst_paths, folder_path)
            }
        } else {
            (pst_paths, None)
        };

        let order_col = match sort_by {
            "subject" => "m.subject COLLATE NOCASE",
            "sender_name" => "m.sender_name COLLATE NOCASE",
            "size" => "m.num_attachments",
            _ => "m.timestamp",
        };
        let order_dir = if sort_dir.eq_ignore_ascii_case("ASC") {
            "ASC"
        } else {
            "DESC"
        };

        if let Some(q) = search_query.map(str::trim).filter(|s| !s.is_empty()) {
            let fts_and = build_smart_fts_query(q, "and");
            let fts_or = build_smart_fts_query(q, "or");

            for (fts_q, is_or) in [(fts_and, false), (fts_or, true)] {
                if fts_q.is_empty() {
                    continue;
                }
                let mut where_clauses = Vec::new();
                let mut params = vec![Value::Text(fts_q)];
                append_pst_filter(&mut where_clauses, &mut params, "m.", eff_psts, true);
                append_message_filters(
                    &mut where_clauses,
                    &mut params,
                    eff_folder,
                    filter_type,
                    None,
                    None,
                    None,
                );
                let where_sql = where_clauses.join(" AND ");
                let count_sql = format!(
                    "SELECT COUNT(*) FROM (SELECT rowid AS fts_id FROM messages_fts WHERE messages_fts MATCH ?) f
                     JOIN messages m ON m.id = f.fts_id WHERE {where_sql}"
                );
                if let Ok(total_count) = conn.query_row(
                    &count_sql,
                    rusqlite::params_from_iter(params.iter()),
                    |r| r.get::<_, i64>(0),
                ) {
                    if total_count > 0 || !is_or {
                        let query_sql = format!(
                            "SELECT m.id, m.pst_path, m.folder_path, m.msg_index, m.subject, m.sender_name,
                                    m.sender_email, m.to_display, m.cc_display, m.date_str, m.timestamp,
                                    m.has_attachments, m.num_attachments, m.snippet, m.is_read, m.is_flagged
                             FROM (SELECT rowid AS fts_id FROM messages_fts WHERE messages_fts MATCH ?) f
                             JOIN messages m ON m.id = f.fts_id
                             WHERE {where_sql}
                             ORDER BY {order_col} {order_dir}
                             LIMIT ? OFFSET ?"
                        );
                        let mut q_params = params.clone();
                        q_params.push(Value::Integer(limit));
                        q_params.push(Value::Integer(offset));
                        if let Ok(mut stmt) = conn.prepare(&query_sql) {
                            let rows: Vec<MessageSummary> = stmt
                                .query_map(rusqlite::params_from_iter(q_params.iter()), row_to_summary)
                                .map_err(|e| e.to_string())?
                                .filter_map(Result::ok)
                                .collect();
                            if !rows.is_empty() || !is_or {
                                return Ok((rows, total_count));
                            }
                        }
                    }
                }
            }

            // Tier 3 Fallback: SQL Substring LIKE search with uniform filters
            let mut where_clauses = Vec::new();
            let mut params = Vec::new();
            append_pst_filter(&mut where_clauses, &mut params, "m.", eff_psts, false);
            append_message_filters(
                &mut where_clauses,
                &mut params,
                eff_folder,
                filter_type,
                None,
                None,
                None,
            );
            let like_pat = format!("%{q}%");
            where_clauses.push(
                "(m.subject LIKE ? OR m.sender_name LIKE ? OR m.sender_email LIKE ? OR m.to_display LIKE ? OR m.snippet LIKE ?)"
                    .to_string(),
            );
            for _ in 0..5 {
                params.push(Value::Text(like_pat.clone()));
            }
            let where_sql = where_clauses.join(" AND ");
            let total_count: i64 = conn
                .query_row(
                    &format!("SELECT COUNT(*) FROM messages m WHERE {where_sql}"),
                    rusqlite::params_from_iter(params.iter()),
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let query_sql = format!(
                "SELECT m.id, m.pst_path, m.folder_path, m.msg_index, m.subject, m.sender_name,
                        m.sender_email, m.to_display, m.cc_display, m.date_str, m.timestamp,
                        m.has_attachments, m.num_attachments, m.snippet, m.is_read, m.is_flagged
                 FROM messages m
                 WHERE {where_sql}
                 ORDER BY {order_col} {order_dir}
                 LIMIT ? OFFSET ?"
            );
            params.push(Value::Integer(limit));
            params.push(Value::Integer(offset));
            let mut stmt = conn.prepare(&query_sql).map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(params.iter()), row_to_summary)
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .collect();
            return Ok((rows, total_count));
        }

        // Standard browse
        let mut where_clauses = Vec::new();
        let mut params = Vec::new();
        append_pst_filter(&mut where_clauses, &mut params, "m.", eff_psts, false);
        append_message_filters(
            &mut where_clauses,
            &mut params,
            eff_folder,
            filter_type,
            None,
            None,
            None,
        );
        let where_sql = where_clauses.join(" AND ");
        let total_count: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM messages m WHERE {where_sql}"),
                rusqlite::params_from_iter(params.iter()),
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let query_sql = format!(
            "SELECT m.id, m.pst_path, m.folder_path, m.msg_index, m.subject, m.sender_name,
                    m.sender_email, m.to_display, m.cc_display, m.date_str, m.timestamp,
                    m.has_attachments, m.num_attachments, m.snippet, m.is_read, m.is_flagged
             FROM messages m
             WHERE {where_sql}
             ORDER BY {order_col} {order_dir}
             LIMIT ? OFFSET ?"
        );
        params.push(Value::Integer(limit));
        params.push(Value::Integer(offset));
        let mut stmt = conn.prepare(&query_sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(params.iter()), row_to_summary)
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        Ok((rows, total_count))
    }

    pub fn global_search(
        &self,
        pst_paths: &[String],
        query: &str,
        folder_path: Option<&str>,
        has_attachment: Option<bool>,
        date_from: Option<i64>,
        date_to: Option<i64>,
        offset: i64,
        limit: i64,
    ) -> Result<(Vec<SearchResultItem>, i64), String> {
        let conn = self.connect()?;
        let fts_and = build_smart_fts_query(query, "and");
        let fts_or = build_smart_fts_query(query, "or");

        for (fts_q, is_or) in [(fts_and, false), (fts_or, true)] {
            if fts_q.is_empty() {
                continue;
            }
            let mut where_clauses = Vec::new();
            let mut params = vec![Value::Text(fts_q)];
            append_pst_filter(&mut where_clauses, &mut params, "m.", pst_paths, true);
            append_message_filters(
                &mut where_clauses,
                &mut params,
                folder_path,
                "all",
                has_attachment,
                date_from,
                date_to,
            );
            let where_sql = where_clauses.join(" AND ");
            let count_sql = format!(
                "SELECT COUNT(*) FROM (SELECT rowid AS fts_id FROM messages_fts WHERE messages_fts MATCH ?) f
                 JOIN messages m ON m.id = f.fts_id WHERE {where_sql}"
            );
            if let Ok(total_count) = conn.query_row(
                &count_sql,
                rusqlite::params_from_iter(params.iter()),
                |r| r.get::<_, i64>(0),
            ) {
                if total_count > 0 || !is_or {
                    let query_sql = format!(
                        "SELECT m.id, m.pst_path, m.folder_path, m.msg_index, m.subject, m.sender_name,
                                m.sender_email, m.to_display, m.cc_display, m.date_str, m.timestamp,
                                m.has_attachments, m.num_attachments, m.snippet, m.is_read, m.is_flagged
                         FROM (SELECT rowid AS fts_id FROM messages_fts WHERE messages_fts MATCH ?) f
                         JOIN messages m ON m.id = f.fts_id
                         WHERE {where_sql}
                         ORDER BY m.timestamp DESC
                         LIMIT ? OFFSET ?"
                    );
                    let mut q_params = params.clone();
                    q_params.push(Value::Integer(limit));
                    q_params.push(Value::Integer(offset));
                    if let Ok(mut stmt) = conn.prepare(&query_sql) {
                        let rows: Vec<SearchResultItem> = stmt
                            .query_map(rusqlite::params_from_iter(q_params.iter()), |r| {
                                let s = row_to_summary(r)?;
                                Ok(SearchResultItem {
                                    match_subject: s.subject.clone(),
                                    match_snippet: s.snippet.clone(),
                                    summary: s,
                                })
                            })
                            .map_err(|e| e.to_string())?
                            .filter_map(Result::ok)
                            .collect();
                        if !rows.is_empty() || !is_or {
                            return Ok((rows, total_count));
                        }
                    }
                }
            }
        }

        // Tier 3 Fallback: LIKE with uniform filters
        let mut where_clauses = Vec::new();
        let mut params = Vec::new();
        append_pst_filter(&mut where_clauses, &mut params, "m.", pst_paths, false);
        append_message_filters(
            &mut where_clauses,
            &mut params,
            folder_path,
            "all",
            has_attachment,
            date_from,
            date_to,
        );
        let like_pat = format!("%{}%", query.trim());
        where_clauses.push(
            "(m.subject LIKE ? OR m.sender_name LIKE ? OR m.sender_email LIKE ? OR m.to_display LIKE ? OR m.snippet LIKE ?)"
                .to_string(),
        );
        for _ in 0..5 {
            params.push(Value::Text(like_pat.clone()));
        }
        let where_sql = where_clauses.join(" AND ");
        let total_count: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM messages m WHERE {where_sql}"),
                rusqlite::params_from_iter(params.iter()),
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let query_sql = format!(
            "SELECT m.id, m.pst_path, m.folder_path, m.msg_index, m.subject, m.sender_name,
                    m.sender_email, m.to_display, m.cc_display, m.date_str, m.timestamp,
                    m.has_attachments, m.num_attachments, m.snippet, m.is_read, m.is_flagged
             FROM messages m
             WHERE {where_sql}
             ORDER BY m.timestamp DESC
             LIMIT ? OFFSET ?"
        );
        params.push(Value::Integer(limit));
        params.push(Value::Integer(offset));
        let mut stmt = conn.prepare(&query_sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(params.iter()), |r| {
                let s = row_to_summary(r)?;
                Ok(SearchResultItem {
                    match_subject: s.subject.clone(),
                    match_snippet: s.snippet.clone(),
                    summary: s,
                })
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        Ok((rows, total_count))
    }

    pub fn query_attachments(
        &self,
        pst_paths: &[String],
        query: Option<&str>,
        extension: Option<&str>,
        file_type: Option<&str>,
        folder_path: Option<&str>,
        offset: i64,
        limit: i64,
    ) -> Result<(Vec<AttachmentQueryItem>, i64), String> {
        let conn = self.connect()?;
        let mut where_clauses = Vec::new();
        let mut params = Vec::new();
        append_pst_filter(&mut where_clauses, &mut params, "", pst_paths, false);

        if let Some(fp) = folder_path.filter(|s| !s.is_empty()) {
            where_clauses.push("folder_path = ?".to_string());
            params.push(Value::Text(fp.to_string()));
        }
        if let Some(q) = query.map(str::trim).filter(|s| !s.is_empty()) {
            where_clauses.push("(filename LIKE ? OR subject LIKE ? OR sender_name LIKE ?)".to_string());
            let pat = format!("%{q}%");
            params.push(Value::Text(pat.clone()));
            params.push(Value::Text(pat.clone()));
            params.push(Value::Text(pat));
        }
        if let Some(ext) = extension.map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase()).filter(|s| !s.is_empty()) {
            where_clauses.push("extension = ?".to_string());
            params.push(Value::Text(ext));
        }
        match file_type.unwrap_or("") {
            "image" => where_clauses.push("is_image = 1".to_string()),
            "pdf" => where_clauses.push("is_pdf = 1".to_string()),
            "document" => where_clauses.push("extension IN ('doc', 'docx', 'rtf', 'txt', 'odt', 'pdf')".to_string()),
            "spreadsheet" => where_clauses.push("extension IN ('xls', 'xlsx', 'csv', 'ods')".to_string()),
            "presentation" => where_clauses.push("extension IN ('ppt', 'pptx', 'odp')".to_string()),
            "archive" => where_clauses.push("extension IN ('zip', 'rar', '7z', 'tar', 'gz', 'bz2')".to_string()),
            _ => {}
        }

        let where_sql = where_clauses.join(" AND ");
        let total_count: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM attachments WHERE {where_sql}"),
                rusqlite::params_from_iter(params.iter()),
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;

        let query_sql = format!(
            "SELECT id, pst_path, folder_path, msg_index, att_index, filename, size, formatted_size,
                    mime, extension, is_image, is_pdf, subject, sender_name, date_str, timestamp
             FROM attachments WHERE {where_sql}
             ORDER BY timestamp DESC LIMIT ? OFFSET ?"
        );
        params.push(Value::Integer(limit));
        params.push(Value::Integer(offset));

        let mut stmt = conn.prepare(&query_sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(params.iter()), |r| {
                let p_path: String = r.get(1)?;
                let fp: String = r.get(2)?;
                let msg_index: i64 = r.get(3)?;
                let att_index: i64 = r.get(4)?;
                let enc_fp = url_encode_component(&fp);
                let enc_pst = url_encode_component(&p_path);
                Ok(AttachmentQueryItem {
                    id: r.get(0)?,
                    pst_path: p_path,
                    folder_path: fp,
                    msg_index,
                    att_index,
                    filename: r.get(5)?,
                    size: r.get::<_, Option<i64>>(6)?.unwrap_or(0),
                    formatted_size: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
                    mime: r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                    extension: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
                    is_image: r.get::<_, Option<i64>>(10)?.unwrap_or(0) != 0,
                    is_pdf: r.get::<_, Option<i64>>(11)?.unwrap_or(0) != 0,
                    subject: r.get::<_, Option<String>>(12)?.unwrap_or_default(),
                    sender_name: r.get::<_, Option<String>>(13)?.unwrap_or_default(),
                    date_str: r.get::<_, Option<String>>(14)?.unwrap_or_default(),
                    timestamp: r.get::<_, Option<i64>>(15)?.unwrap_or(0),
                    download_url: format!(
                        "/api/attachment?folder_path={enc_fp}&msg_index={msg_index}&att_index={att_index}&pst_path={enc_pst}"
                    ),
                    preview_url: format!(
                        "/api/attachment?folder_path={enc_fp}&msg_index={msg_index}&att_index={att_index}&pst_path={enc_pst}&inline=1"
                    ),
                })
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();

        Ok((rows, total_count))
    }
}
