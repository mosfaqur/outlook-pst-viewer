use crate::pst::{html_escape, rtf};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::fmt::Write as _;
use std::io::{Cursor, Read};
use zip::ZipArchive;

pub fn render_docx_html(data: &[u8]) -> Result<String, String> {
    let mut archive = ZipArchive::new(Cursor::new(data))
        .map_err(|e| format!("Invalid DOCX archive: {e}"))?;
    let mut doc_file = archive
        .by_name("word/document.xml")
        .map_err(|_| "DOCX missing word/document.xml".to_string())?;
    let mut xml = String::new();
    doc_file
        .read_to_string(&mut xml)
        .map_err(|e| format!("Failed reading document.xml: {e}"))?;

    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(false);

    let mut out = String::from("<div class='doc-page'>");
    let mut in_p = false;
    let mut in_r = false;
    let mut in_t = false;
    let mut is_heading = false;
    let mut is_list = false;
    let mut bold = false;
    let mut italic = false;
    let mut para_html = String::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let qn = e.name();
                let name = local_name(qn.as_ref());
                match name {
                    "tbl" => out.push_str("<table>"),
                    "tr" => out.push_str("<tr>"),
                    "tc" => out.push_str("<td>"),
                    "p" => {
                        in_p = true;
                        is_heading = false;
                        is_list = false;
                        para_html.clear();
                    }
                    "numPr" if in_p => is_list = true,
                    "r" if in_p => {
                        in_r = true;
                        bold = false;
                        italic = false;
                    }
                    "b" if in_r => bold = true,
                    "i" if in_r => italic = true,
                    "t" if in_r => in_t = true,
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let qn = e.name();
                let name = local_name(qn.as_ref());
                match name {
                    "pStyle" if in_p => {
                        for a in e.attributes().flatten() {
                            if local_name(a.key.as_ref()) == "val" {
                                let v = a.value.to_ascii_lowercase();
                                if v.contains("heading") || v.contains("title") {
                                    is_heading = true;
                                }
                            }
                        }
                    }
                    "numPr" if in_p => is_list = true,
                    "b" if in_r => bold = true,
                    "i" if in_r => italic = true,
                    "br" | "cr" if in_p => para_html.push_str("<br>"),
                    "tab" if in_p => para_html.push_str("&emsp;"),
                    _ => {}
                }
            }
            Ok(Event::Text(t)) if in_t => {
                let decoded = quick_xml::escape::unescape(&t)
                    .map(|c| c.into_owned())
                    .unwrap_or_else(|_| t.as_ref().to_string());
                let esc = html_escape(&decoded);
                if bold && italic {
                    let _ = write!(para_html, "<strong><em>{esc}</em></strong>");
                } else if bold {
                    let _ = write!(para_html, "<strong>{esc}</strong>");
                } else if italic {
                    let _ = write!(para_html, "<em>{esc}</em>");
                } else {
                    para_html.push_str(&esc);
                }
            }
            Ok(Event::End(e)) => {
                let qn = e.name();
                let name = local_name(qn.as_ref());
                match name {
                    "t" => in_t = false,
                    "r" => in_r = false,
                    "p" if in_p => {
                        in_p = false;
                        if para_html.trim().is_empty() {
                            out.push_str("<p>&nbsp;</p>");
                        } else if is_heading {
                            let _ = write!(out, "<h3>{para_html}</h3>");
                        } else if is_list {
                            let _ = write!(out, "<p>&bull; {para_html}</p>");
                        } else {
                            let _ = write!(out, "<p>{para_html}</p>");
                        }
                    }
                    "tc" => out.push_str("</td>"),
                    "tr" => out.push_str("</tr>"),
                    "tbl" => out.push_str("</table>"),
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("XML parse error: {e}")),
            _ => {}
        }
        buf.clear();
    }

    out.push_str("</div>");
    Ok(out)
}

pub fn render_odt_html(data: &[u8]) -> Result<String, String> {
    let mut archive = ZipArchive::new(Cursor::new(data))
        .map_err(|e| format!("Invalid ODT archive: {e}"))?;
    let mut doc_file = archive
        .by_name("content.xml")
        .map_err(|_| "ODT missing content.xml".to_string())?;
    let mut xml = String::new();
    doc_file
        .read_to_string(&mut xml)
        .map_err(|e| format!("Failed reading content.xml: {e}"))?;

    let mut reader = Reader::from_str(&xml);
    let mut out = String::from("<div class='doc-page'>");
    let mut in_text = false;
    let mut is_heading = false;
    let mut para = String::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match local_name(e.name().as_ref()) {
                "h" => {
                    in_text = true;
                    is_heading = true;
                    para.clear();
                }
                "p" => {
                    in_text = true;
                    is_heading = false;
                    para.clear();
                }
                "table" => out.push_str("<table>"),
                "table-row" => out.push_str("<tr>"),
                "table-cell" => out.push_str("<td>"),
                _ => {}
            },
            Ok(Event::Text(t)) if in_text => {
                let decoded = quick_xml::escape::unescape(&t)
                    .map(|c| c.into_owned())
                    .unwrap_or_else(|_| t.as_ref().to_string());
                para.push_str(&html_escape(&decoded));
            }
            Ok(Event::End(e)) => match local_name(e.name().as_ref()) {
                "h" | "p" if in_text => {
                    in_text = false;
                    if is_heading {
                        let _ = write!(out, "<h3>{para}</h3>");
                    } else if !para.trim().is_empty() {
                        let _ = write!(out, "<p>{para}</p>");
                    }
                }
                "table-cell" => out.push_str("</td>"),
                "table-row" => out.push_str("</tr>"),
                "table" => out.push_str("</table>"),
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("XML parse error: {e}")),
            _ => {}
        }
        buf.clear();
    }
    out.push_str("</div>");
    Ok(out)
}

pub fn render_rtf_html(data: &[u8]) -> Result<String, String> {
    if let Some(html) = rtf::extract_html_from_rtf(data) {
        return Ok(format!("<div class='doc-page'>{html}</div>"));
    }
    let plain = rtf::rtf_to_plain_text(data);
    Ok(format!(
        "<div class='doc-page'><pre style='white-space:pre-wrap;font-family:inherit;margin:0;'>{}</pre></div>",
        html_escape(&plain)
    ))
}

fn local_name(full: &str) -> &str {
    match full.find(':') {
        Some(pos) => &full[pos + 1..],
        None => full,
    }
}
