//! Pure-Rust RFC-822 .eml serializer.

use std::fmt::Write as _;

pub struct EmlAttachment<'a> {
    pub filename: &'a str,
    pub mime: &'a str,
    pub data: &'a [u8],
}

pub fn build_eml(
    subject: &str,
    sender_name: &str,
    sender_email: &str,
    to_display: &str,
    cc_display: &str,
    timestamp: i64,
    body_text: &str,
    body_html: &str,
    attachments: &[EmlAttachment<'_>],
) -> Vec<u8> {
    let mut out = String::with_capacity(4096);

    let from_hdr = if !sender_email.is_empty() {
        if !sender_name.is_empty() && sender_name != sender_email {
            format!("\"{}\" <{}>", sender_name.replace('"', "'"), sender_email)
        } else {
            sender_email.to_string()
        }
    } else {
        sender_name.to_string()
    };

    let _ = writeln!(out, "MIME-Version: 1.0");
    let _ = writeln!(out, "Subject: {}", sanitize_hdr(subject));
    let _ = writeln!(out, "From: {}", sanitize_hdr(&from_hdr));
    if !to_display.is_empty() {
        let _ = writeln!(out, "To: {}", sanitize_hdr(to_display));
    }
    if !cc_display.is_empty() {
        let _ = writeln!(out, "Cc: {}", sanitize_hdr(cc_display));
    }
    if timestamp > 0 {
        if let Some(dt) = chrono::DateTime::from_timestamp(timestamp, 0) {
            let _ = writeln!(out, "Date: {}", dt.to_rfc2822());
        }
    }

    let mixed_boundary = "----=_Part_Mixed_OutlookPstViewer_001";
    let alt_boundary = "----=_Part_Alt_OutlookPstViewer_002";

    if !attachments.is_empty() {
        let _ = writeln!(out, "Content-Type: multipart/mixed; boundary=\"{mixed_boundary}\"");
        let _ = writeln!(out);
        let _ = writeln!(out, "--{mixed_boundary}");
    }

    if !body_html.is_empty() {
        let _ = writeln!(out, "Content-Type: multipart/alternative; boundary=\"{alt_boundary}\"");
        if attachments.is_empty() {
            let _ = writeln!(out);
        } else {
            let _ = writeln!(out);
        }
        let _ = writeln!(out, "--{alt_boundary}");
        let _ = writeln!(out, "Content-Type: text/plain; charset=\"utf-8\"");
        let _ = writeln!(out, "Content-Transfer-Encoding: base64");
        let _ = writeln!(out);
        let plain = if body_text.is_empty() {
            "Please view HTML version."
        } else {
            body_text
        };
        write_base64_lines(&mut out, plain.as_bytes());
        let _ = writeln!(out, "--{alt_boundary}");
        let _ = writeln!(out, "Content-Type: text/html; charset=\"utf-8\"");
        let _ = writeln!(out, "Content-Transfer-Encoding: base64");
        let _ = writeln!(out);
        write_base64_lines(&mut out, body_html.as_bytes());
        let _ = writeln!(out, "--{alt_boundary}--");
    } else {
        let _ = writeln!(out, "Content-Type: text/plain; charset=\"utf-8\"");
        let _ = writeln!(out, "Content-Transfer-Encoding: base64");
        let _ = writeln!(out);
        write_base64_lines(&mut out, body_text.as_bytes());
    }

    for att in attachments {
        let safe_name = att.filename.replace('"', "_").replace(['\r', '\n'], "");
        let _ = writeln!(out, "--{mixed_boundary}");
        let _ = writeln!(out, "Content-Type: {}; name=\"{}\"", att.mime, safe_name);
        let _ = writeln!(out, "Content-Transfer-Encoding: base64");
        let _ = writeln!(
            out,
            "Content-Disposition: attachment; filename=\"{}\"",
            safe_name
        );
        let _ = writeln!(out);
        write_base64_lines(&mut out, att.data);
    }

    if !attachments.is_empty() {
        let _ = writeln!(out, "--{mixed_boundary}--");
    }

    out.into_bytes()
}

fn sanitize_hdr(s: &str) -> String {
    s.replace(['\r', '\n'], " ").trim().to_string()
}

fn write_base64_lines(out: &mut String, data: &[u8]) {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut col = 0usize;
    let mut i = 0usize;
    while i < data.len() {
        let b0 = data[i];
        let b1 = if i + 1 < data.len() { data[i + 1] } else { 0 };
        let b2 = if i + 2 < data.len() { data[i + 2] } else { 0 };

        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if i + 1 < data.len() {
            TABLE[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if i + 2 < data.len() {
            TABLE[(b2 & 0x3F) as usize] as char
        } else {
            '='
        });
        col += 4;
        if col >= 76 {
            out.push_str("\r\n");
            col = 0;
        }
        i += 3;
    }
    if col > 0 || data.is_empty() {
        out.push_str("\r\n");
    }
}
