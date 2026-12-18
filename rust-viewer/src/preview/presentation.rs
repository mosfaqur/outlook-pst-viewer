use crate::pst::html_escape;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::fmt::Write as _;
use std::io::{Cursor, Read};
use zip::ZipArchive;

pub fn render_pptx_html(data: &[u8]) -> Result<String, String> {
    let mut archive = ZipArchive::new(Cursor::new(data))
        .map_err(|e| format!("Invalid PPTX archive: {e}"))?;

    let mut slides: Vec<(usize, String)> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(f) = archive.by_index(i) {
            let Ok(name_cow) = f.name() else { continue };
            let name = name_cow.into_owned();
            if let Some(rest) = name.strip_prefix("ppt/slides/slide") {
                if let Some(num_str) = rest.strip_suffix(".xml") {
                    if let Ok(num) = num_str.parse::<usize>() {
                        slides.push((num, name));
                    }
                }
            }
        }
    }
    slides.sort_by_key(|(n, _)| *n);

    if slides.is_empty() {
        return Err("No slides found in presentation.".to_string());
    }

    let mut out = String::from("<div class='slides-wrap'>");
    for (num, path) in slides {
        let mut xml = String::new();
        if let Ok(mut f) = archive.by_name(&path) {
            let _ = f.read_to_string(&mut xml);
        }
        let paragraphs = extract_slide_paragraphs(&xml);
        let _ = write!(
            out,
            "<div class='slide-card'><div class='slide-header'>Slide {num}</div><div class='slide-body'>"
        );
        if paragraphs.is_empty() {
            out.push_str("<p style='color:var(--muted);'><em>(Visual / empty slide)</em></p>");
        } else {
            for (p_idx, p) in paragraphs.iter().enumerate() {
                if p_idx == 0 {
                    let _ = write!(out, "<h3 style='margin-top:0;'>{}</h3>", html_escape(p));
                } else {
                    let _ = write!(out, "<p>{}</p>", html_escape(p));
                }
            }
        }
        out.push_str("</div></div>");
    }
    out.push_str("</div>");
    Ok(out)
}

fn extract_slide_paragraphs(xml: &str) -> Vec<String> {
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut cur_para = String::new();
    let mut in_p = false;
    let mut in_t = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let qn = e.name();
                let name = local_name(qn.as_ref());
                if name == "p" {
                    in_p = true;
                    cur_para.clear();
                } else if name == "t" && in_p {
                    in_t = true;
                }
            }
            Ok(Event::Text(t)) if in_t => {
                let decoded = quick_xml::escape::unescape(&t)
                    .map(|c| c.into_owned())
                    .unwrap_or_else(|_| t.as_ref().to_string());
                cur_para.push_str(&decoded);
            }
            Ok(Event::End(e)) => {
                let qn = e.name();
                let name = local_name(qn.as_ref());
                if name == "t" {
                    in_t = false;
                } else if name == "p" && in_p {
                    in_p = false;
                    let trimmed = cur_para.trim();
                    if !trimmed.is_empty() {
                        out.push(trimmed.to_string());
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

fn local_name(full: &str) -> &str {
    match full.find(':') {
        Some(pos) => &full[pos + 1..],
        None => full,
    }
}
