pub mod document;
pub mod presentation;
pub mod spreadsheet;

use crate::pst::html_escape;
use std::path::Path;

pub fn render_office_preview_html(filename: &str, data: &[u8]) -> String {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    let body = match ext.as_str() {
        "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" => spreadsheet::render_workbook_html(data),
        "csv" => spreadsheet::render_delimited_html(data, b','),
        "tsv" => spreadsheet::render_delimited_html(data, b'\t'),
        "docx" | "dotx" => document::render_docx_html(data),
        "odt" => document::render_odt_html(data),
        "rtf" => document::render_rtf_html(data),
        "pptx" | "ppsx" | "potx" => presentation::render_pptx_html(data),
        _ => Err(format!("Preview for .{ext} binary format is not supported offline; please download to open in the native application.")),
    };

    match body {
        Ok(inner_html) => wrap_preview_page(filename, &inner_html),
        Err(msg) => wrap_preview_page(
            filename,
            &format!(
                "<div class='fallback-box'><h3>Preview Unavailable</h3><p>{}</p></div>",
                html_escape(&msg)
            ),
        ),
    }
}

fn wrap_preview_page(title: &str, inner_html: &str) -> String {
    let safe_title = html_escape(title);
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{safe_title}</title>
<style>
  :root {{
    color-scheme: light dark;
    --bg: #f5f5f5;
    --card: #ffffff;
    --text: #201f1e;
    --muted: #605e5c;
    --border: #e1dfdd;
    --accent: #0078d4;
    --th-bg: #f3f2f1;
    --tr-alt: #faf9f8;
  }}
  @media (prefers-color-scheme: dark) {{
    :root {{
      --bg: #1e1e1e;
      --card: #252423;
      --text: #f3f2f1;
      --muted: #a19f9d;
      --border: #3b3a39;
      --th-bg: #292827;
      --tr-alt: #201f1e;
    }}
  }}
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0;
    padding: 20px;
    font-family: "Segoe UI", -apple-system, BlinkMacSystemFont, Roboto, sans-serif;
    font-size: 14px;
    line-height: 1.55;
    background: var(--bg);
    color: var(--text);
  }}
  .doc-page {{
    max-width: 920px;
    margin: 0 auto;
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 28px 34px;
    box-shadow: 0 2px 8px rgba(0,0,0,0.08);
  }}
  .doc-page h1, .doc-page h2, .doc-page h3 {{ margin: 16px 0 8px; color: var(--text); }}
  .doc-page p {{ margin: 0 0 10px; white-space: pre-wrap; word-break: break-word; }}
  .doc-page table {{ width: 100%; border-collapse: collapse; margin: 14px 0; font-size: 13px; }}
  .doc-page th, .doc-page td {{ border: 1px solid var(--border); padding: 6px 10px; text-align: left; vertical-align: top; }}
  .doc-page th {{ background: var(--th-bg); font-weight: 600; }}
  /* Pure-CSS Spreadsheet Tabs */
  .sheet-tabs {{ position: relative; }}
  .sheet-tabs > input[type="radio"] {{ display: none; }}
  .sheet-tab-bar {{ display: flex; flex-wrap: wrap; gap: 4px; margin-bottom: 12px; border-bottom: 1px solid var(--border); padding-bottom: 8px; }}
  .sheet-tab-label {{
    padding: 5px 12px;
    border-radius: 4px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--muted);
    cursor: pointer;
    font-size: 12px;
    font-weight: 600;
  }}
  .sheet-panel {{ display: none; overflow: auto; max-height: calc(100vh - 100px); background: var(--card); border: 1px solid var(--border); border-radius: 6px; }}
  .sheet-table {{ border-collapse: collapse; font-size: 12px; min-width: 100%; }}
  .sheet-table th, .sheet-table td {{ border: 1px solid var(--border); padding: 5px 9px; white-space: nowrap; max-width: 360px; overflow: hidden; text-overflow: ellipsis; }}
  .sheet-table th {{ background: var(--th-bg); position: sticky; top: 0; z-index: 1; font-weight: 600; color: var(--muted); }}
  .sheet-table tr:nth-child(even) td {{ background: var(--tr-alt); }}
  .row-num {{ color: var(--muted); background: var(--th-bg) !important; text-align: right; font-variant-numeric: tabular-nums; user-select: none; }}
  .sheet-meta {{ padding: 8px 12px; font-size: 12px; color: var(--muted); border-bottom: 1px solid var(--border); }}
  /* Slides */
  .slides-wrap {{ display: flex; flex-direction: column; gap: 16px; max-width: 880px; margin: 0 auto; }}
  .slide-card {{ background: var(--card); border: 1px solid var(--border); border-radius: 6px; overflow: hidden; box-shadow: 0 2px 6px rgba(0,0,0,0.08); }}
  .slide-header {{ background: var(--th-bg); padding: 8px 14px; font-size: 12px; font-weight: 600; color: var(--accent); border-bottom: 1px solid var(--border); }}
  .slide-body {{ padding: 18px 22px; }}
  .slide-body p {{ margin: 0 0 8px; }}
  .fallback-box {{ max-width: 560px; margin: 40px auto; text-align: center; background: var(--card); border: 1px solid var(--border); border-radius: 8px; padding: 28px; }}
</style>
</head>
<body>
{inner_html}
</body>
</html>"#
    )
}
