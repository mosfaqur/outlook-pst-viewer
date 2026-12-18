use crate::pst::html_escape;
use calamine::{open_workbook_auto_from_rs, Data, Reader};
use std::fmt::Write as _;
use std::io::Cursor;

const MAX_ROWS_PER_SHEET: usize = 2000;
const MAX_COLS_PER_SHEET: usize = 64;

pub fn render_workbook_html(data: &[u8]) -> Result<String, String> {
    let mut wb = open_workbook_auto_from_rs(Cursor::new(data))
        .map_err(|e| format!("Failed to open spreadsheet: {e}"))?;
    let sheet_names = wb.sheet_names().to_vec();
    if sheet_names.is_empty() {
        return Err("Spreadsheet contains no sheets.".to_string());
    }

    let mut out = String::from("<div class='sheet-tabs'>");
    let mut css_rules = String::from("<style>");
    for idx in 0..sheet_names.len() {
        let checked = if idx == 0 { " checked" } else { "" };
        let _ = write!(
            out,
            "<input type='radio' name='sheet_tab' id='tab_{idx}'{checked}>"
        );
        let _ = write!(
            css_rules,
            "#tab_{idx}:checked ~ .sheet-tab-bar label[for='tab_{idx}'] {{ background: var(--accent); color: #fff; border-color: var(--accent); }}
             #tab_{idx}:checked ~ #panel_{idx} {{ display: block; }}"
        );
    }
    css_rules.push_str("</style>");
    out.push_str(&css_rules);

    out.push_str("<div class='sheet-tab-bar'>");
    for (idx, name) in sheet_names.iter().enumerate() {
        let _ = write!(
            out,
            "<label class='sheet-tab-label' for='tab_{idx}'>{}</label>",
            html_escape(name)
        );
    }
    out.push_str("</div>");

    for (idx, name) in sheet_names.iter().enumerate() {
        let _ = write!(out, "<div class='sheet-panel' id='panel_{idx}'>");
        match wb.worksheet_range(name) {
            Ok(range) => {
                let total_rows = range.height();
                let total_cols = range.width();
                let shown_rows = total_rows.min(MAX_ROWS_PER_SHEET);
                let shown_cols = total_cols.min(MAX_COLS_PER_SHEET);

                let _ = write!(
                    out,
                    "<div class='sheet-meta'>Sheet: <strong>{}</strong> &bull; {} rows &times; {} columns{}</div>",
                    html_escape(name),
                    total_rows,
                    total_cols,
                    if total_rows > shown_rows || total_cols > shown_cols {
                        format!(" (showing first {shown_rows} &times; {shown_cols})")
                    } else {
                        String::new()
                    }
                );

                out.push_str("<table class='sheet-table'><thead><tr><th>#</th>");
                for c in 0..shown_cols {
                    let _ = write!(out, "<th>{}</th>", col_letter(c));
                }
                out.push_str("</tr></thead><tbody>");

                for (r_idx, row) in range.rows().take(shown_rows).enumerate() {
                    let _ = write!(out, "<tr><td class='row-num'>{}</td>", r_idx + 1);
                    for cell in row.iter().take(shown_cols) {
                        let txt = format_cell(cell);
                        let _ = write!(out, "<td title=\"{}\">{}</td>", html_escape(&txt), html_escape(&txt));
                    }
                    for _ in row.len()..shown_cols {
                        out.push_str("<td></td>");
                    }
                    out.push_str("</tr>");
                }
                out.push_str("</tbody></table>");
            }
            Err(e) => {
                let _ = write!(
                    out,
                    "<div class='sheet-meta'>Unable to read sheet {}: {}</div>",
                    html_escape(name),
                    html_escape(&e.to_string())
                );
            }
        }
        out.push_str("</div>");
    }

    out.push_str("</div>");
    Ok(out)
}

pub fn render_delimited_html(data: &[u8], delim: u8) -> Result<String, String> {
    let text = String::from_utf8_lossy(data);
    let mut rows: Vec<Vec<String>> = Vec::new();
    for line in text.lines().take(MAX_ROWS_PER_SHEET) {
        let mut fields = Vec::new();
        let mut cur = String::new();
        let mut in_quotes = false;
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'"' {
                if in_quotes && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                    cur.push('"');
                    i += 2;
                    continue;
                }
                in_quotes = !in_quotes;
                i += 1;
            } else if b == delim && !in_quotes {
                fields.push(std::mem::take(&mut cur));
                i += 1;
            } else {
                let ch = line[i..].chars().next().unwrap_or(' ');
                cur.push(ch);
                i += ch.len_utf8();
            }
        }
        fields.push(cur);
        rows.push(fields);
    }

    if rows.is_empty() {
        return Err("Empty file.".to_string());
    }
    let max_cols = rows.iter().map(|r| r.len()).max().unwrap_or(0).min(MAX_COLS_PER_SHEET);
    let mut out = String::from("<div class='sheet-panel' style='display:block;'>");
    let _ = write!(
        out,
        "<div class='sheet-meta'>{} rows shown &bull; {} columns</div><table class='sheet-table'><thead><tr><th>#</th>",
        rows.len(),
        max_cols
    );
    for c in 0..max_cols {
        let _ = write!(out, "<th>{}</th>", col_letter(c));
    }
    out.push_str("</tr></thead><tbody>");
    for (idx, row) in rows.iter().enumerate() {
        let _ = write!(out, "<tr><td class='row-num'>{}</td>", idx + 1);
        for cell in row.iter().take(max_cols) {
            let _ = write!(out, "<td>{}</td>", html_escape(cell));
        }
        for _ in row.len()..max_cols {
            out.push_str("<td></td>");
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table></div>");
    Ok(out)
}

fn format_cell(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Int(v) => v.to_string(),
        Data::Float(v) => {
            if v.fract() == 0.0 && v.abs() < 1e15 {
                format!("{:.0}", v)
            } else {
                v.to_string()
            }
        }
        Data::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
        Data::DateTime(dt) => dt.to_string(),
        Data::DateTimeIso(s) => s.clone(),
        Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#{e:?}"),
    }
}

fn col_letter(mut idx: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (idx % 26) as u8) as char);
        if idx < 26 {
            break;
        }
        idx = idx / 26 - 1;
    }
    s
}
