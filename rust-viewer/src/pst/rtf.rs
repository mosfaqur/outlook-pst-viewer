//! Pure-Rust MS-OXRTF decompressor (LZFu & MELA), encapsulated-HTML extractor, and RTF-to-text converter.

const INIT_DICT: &[u8; 207] =
    b"{\\rtf1\\ansi\\mac\\deff0\\deftab720{\\fonttbl;}{\\f0\\fnil \\froman \\fswiss \\fmodern \\fscript \\fdecor MS Sans SerifSymbolArialTimes New RomanCourier{\\colortbl\\red0\\green0\\blue0\r\n\\par \\pard\\plain\\f0\\fs20\\b\\i\\u\\tab\\tx";

const COMPRESSED_SIG: u32 = 0x7546_5A4C; // "LZFu"
const UNCOMPRESSED_SIG: u32 = 0x414C_454D; // "MELA"

/// Decompress MS-OXRTF (LZFu or MELA) payload.
pub fn decompress_rtf(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() < 16 {
        return None;
    }
    let comp_size = u32::from_le_bytes(raw[0..4].try_into().ok()?) as usize;
    let raw_size = u32::from_le_bytes(raw[4..8].try_into().ok()?) as usize;
    let magic = u32::from_le_bytes(raw[8..12].try_into().ok()?);
    // raw[12..16] is CRC32

    if magic == UNCOMPRESSED_SIG {
        let end = (16 + raw_size).min(raw.len());
        return Some(raw[16..end].to_vec());
    }
    if magic != COMPRESSED_SIG {
        if raw.starts_with(b"{\\rtf") {
            return Some(raw.to_vec());
        }
        return None;
    }

    let mut dict = [0u8; 4096];
    dict[..INIT_DICT.len()].copy_from_slice(INIT_DICT);
    let mut write_offset: usize = INIT_DICT.len();

    let end = (4 + comp_size).min(raw.len());
    let src = &raw[16..end];
    let mut pos = 0usize;
    let mut out = Vec::with_capacity(raw_size.min(4 * 1024 * 1024));

    'outer: while pos < src.len() {
        let control = src[pos];
        pos += 1;
        for bit in 0..8 {
            if (control & (1 << bit)) != 0 {
                // Dictionary reference (2 bytes big-endian: 12-bit offset, 4-bit length-2)
                if pos + 2 > src.len() {
                    break 'outer;
                }
                let hi = src[pos] as usize;
                let lo = src[pos + 1] as usize;
                pos += 2;
                let ref_offset = (hi << 4) | (lo >> 4);
                let length = (lo & 0x0F) + 2;

                if ref_offset == write_offset {
                    break 'outer;
                }
                for i in 0..length {
                    let b = dict[(ref_offset + i) & 0x0FFF];
                    out.push(b);
                    dict[write_offset] = b;
                    write_offset = (write_offset + 1) & 0x0FFF;
                }
            } else {
                // Literal byte
                if pos >= src.len() {
                    break 'outer;
                }
                let b = src[pos];
                pos += 1;
                out.push(b);
                dict[write_offset] = b;
                write_offset = (write_offset + 1) & 0x0FFF;
            }
        }
    }

    if raw_size > 0 && out.len() > raw_size {
        out.truncate(raw_size);
    }
    Some(out)
}

fn decode_rtf_bytes(bytes: &[u8]) -> String {
    // Detect \ansicpgN if present
    let prefix = &bytes[..bytes.len().min(512)];
    if let Some(pos) = find_bytes(prefix, b"\\ansicpg") {
        let digits: String = prefix[pos + 8..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .map(|&b| b as char)
            .collect();
        if let Ok(cp) = digits.parse::<u16>() {
            if let Some(enc) = codepage::to_encoding(cp) {
                let (cow, _, _) = enc.decode(bytes);
                return cow.into_owned();
            }
        }
    }
    let (cow, _, _) = encoding_rs::WINDOWS_1252.decode(bytes);
    cow.into_owned()
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Extract encapsulated HTML from RTF (`\fromhtml1` / `\htmltag` / `\mhtmltag`).
pub fn extract_html_from_rtf(rtf_bytes: &[u8]) -> Option<String> {
    let text = decode_rtf_bytes(rtf_bytes);
    if !text.contains("\\htmltag") && !text.contains("\\fromhtml") {
        return None;
    }

    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut html_out = String::with_capacity(len / 2);

    // Group stack: (is_html_group, skip_group, uc_skip)
    let mut stack: Vec<(bool, bool, usize)> = vec![(false, false, 1)];
    let mut in_html_tag = false;
    let mut pending_skip = 0usize;

    while i < len {
        let b = bytes[i];
        match b {
            b'{' => {
                let top = *stack.last().unwrap_or(&(false, false, 1));
                stack.push(top);
                i += 1;
            }
            b'}' => {
                stack.pop();
                if stack.is_empty() {
                    stack.push((false, false, 1));
                }
                in_html_tag = false;
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= len {
                    break;
                }
                let next = bytes[i];
                if matches!(next, b'\\' | b'{' | b'}') {
                    let top = *stack.last().unwrap();
                    if (top.0 || in_html_tag) && !top.1 && pending_skip == 0 {
                        html_out.push(next as char);
                    }
                    if pending_skip > 0 {
                        pending_skip -= 1;
                    }
                    i += 1;
                } else if next == b'*' {
                    i += 1;
                    // Peek next control word; \* \htmltag or \* \mhtmltag should be kept!
                    if i < len && bytes[i] == b'\\' {
                        let rest = &text[i..];
                        if rest.starts_with("\\htmltag") || rest.starts_with("\\mhtmltag") {
                            if let Some(top) = stack.last_mut() {
                                top.0 = true;
                                top.1 = false;
                            }
                        } else if let Some(top) = stack.last_mut() {
                            top.1 = true;
                        }
                    } else if let Some(top) = stack.last_mut() {
                        top.1 = true;
                    }
                } else if next == b'\'' {
                    // Hex escape \'hh
                    i += 1;
                    if i + 2 <= len && bytes[i].is_ascii_hexdigit() && bytes[i + 1].is_ascii_hexdigit() {
                        if let Ok(val) = u8::from_str_radix(&text[i..i + 2], 16) {
                            let top = *stack.last().unwrap();
                            if (top.0 || in_html_tag) && !top.1 && pending_skip == 0 {
                                let ch = val as char;
                                html_out.push(ch);
                            }
                            if pending_skip > 0 {
                                pending_skip -= 1;
                            }
                        }
                        i += 2;
                    }
                } else if next == b'~' {
                    let top = *stack.last().unwrap();
                    if (top.0 || in_html_tag) && !top.1 {
                        html_out.push('\u{00A0}');
                    }
                    i += 1;
                } else if next == b'\r' || next == b'\n' {
                    i += 1;
                } else if next.is_ascii_alphabetic() {
                    let start = i;
                    while i < len && bytes[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word = &text[start..i];
                    let num_start = i;
                    if i < len && (bytes[i] == b'-' || bytes[i].is_ascii_digit()) {
                        if bytes[i] == b'-' {
                            i += 1;
                        }
                        while i < len && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                    let param = text[num_start..i].parse::<i32>().ok();
                    if i < len && bytes[i] == b' ' {
                        i += 1;
                    }

                    match word {
                        "htmltag" | "mhtmltag" => {
                            in_html_tag = true;
                            if let Some(top) = stack.last_mut() {
                                top.0 = true;
                                top.1 = false;
                            }
                        }
                        "htmlrtf" => {
                            // \htmlrtf turns on RTF-only (ignore in HTML), \htmlrtf0 turns it off
                            if let Some(top) = stack.last_mut() {
                                top.1 = param != Some(0);
                            }
                        }
                        "fromhtml" => {
                            if let Some(top) = stack.last_mut() {
                                top.0 = true;
                            }
                        }
                        "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict" | "object"
                        | "pntext" | "listtable" | "listoverridetable" => {
                            if let Some(top) = stack.last_mut() {
                                top.1 = true;
                            }
                        }
                        "par" | "line" => {
                            let top = *stack.last().unwrap();
                            if !top.1 && (top.0 || in_html_tag) {
                                html_out.push('\n');
                            }
                        }
                        "tab" => {
                            let top = *stack.last().unwrap();
                            if !top.1 && (top.0 || in_html_tag) {
                                html_out.push('\t');
                            }
                        }
                        "uc" => {
                            if let Some(n) = param {
                                if let Some(top) = stack.last_mut() {
                                    top.2 = n.max(0) as usize;
                                }
                            }
                        }
                        "u" => {
                            if let Some(code) = param {
                                let top = *stack.last().unwrap();
                                let cp = if code < 0 {
                                    (code + 65536) as u32
                                } else {
                                    code as u32
                                };
                                if (top.0 || in_html_tag) && !top.1 {
                                    if let Some(ch) = char::from_u32(cp) {
                                        html_out.push(ch);
                                    }
                                }
                                pending_skip = top.2;
                            }
                        }
                        _ => {}
                    }
                } else {
                    let ch = text[i..].chars().next().unwrap_or(' ');
                    i += ch.len_utf8();
                }
            }
            b'\r' | b'\n' => {
                i += 1;
            }
            _ => {
                let ch = text[i..].chars().next().unwrap_or(' ');
                let clen = ch.len_utf8();
                let top = *stack.last().unwrap();
                if (top.0 || in_html_tag) && !top.1 && pending_skip == 0 {
                    html_out.push(ch);
                }
                if pending_skip > 0 {
                    pending_skip -= 1;
                }
                i += clen;
            }
        }
    }

    let trimmed = html_out.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Strip RTF formatting to plain text (used for plain RTF bodies and .rtf previews).
pub fn rtf_to_plain_text(rtf_bytes: &[u8]) -> String {
    let text = decode_rtf_bytes(rtf_bytes);
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut out = String::with_capacity(len / 3);
    let mut stack: Vec<(bool, usize)> = vec![(false, 1)]; // (skip, uc)
    let mut pending_skip = 0usize;

    while i < len {
        let b = bytes[i];
        match b {
            b'{' => {
                let top = *stack.last().unwrap_or(&(false, 1));
                stack.push(top);
                i += 1;
            }
            b'}' => {
                stack.pop();
                if stack.is_empty() {
                    stack.push((false, 1));
                }
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= len {
                    break;
                }
                let next = bytes[i];
                if matches!(next, b'\\' | b'{' | b'}') {
                    let top = *stack.last().unwrap();
                    if !top.0 && pending_skip == 0 {
                        out.push(next as char);
                    }
                    if pending_skip > 0 {
                        pending_skip -= 1;
                    }
                    i += 1;
                } else if next == b'*' {
                    if let Some(top) = stack.last_mut() {
                        top.0 = true;
                    }
                    i += 1;
                } else if next == b'\'' {
                    i += 1;
                    if i + 2 <= len && bytes[i].is_ascii_hexdigit() && bytes[i + 1].is_ascii_hexdigit() {
                        if let Ok(val) = u8::from_str_radix(&text[i..i + 2], 16) {
                            let top = *stack.last().unwrap();
                            if !top.0 && pending_skip == 0 {
                                out.push(val as char);
                            }
                            if pending_skip > 0 {
                                pending_skip -= 1;
                            }
                        }
                        i += 2;
                    }
                } else if next == b'~' {
                    if !stack.last().unwrap().0 {
                        out.push(' ');
                    }
                    i += 1;
                } else if next == b'\r' || next == b'\n' {
                    if !stack.last().unwrap().0 {
                        out.push('\n');
                    }
                    i += 1;
                } else if next.is_ascii_alphabetic() {
                    let start = i;
                    while i < len && bytes[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word = &text[start..i];
                    let num_start = i;
                    if i < len && (bytes[i] == b'-' || bytes[i].is_ascii_digit()) {
                        if bytes[i] == b'-' {
                            i += 1;
                        }
                        while i < len && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                    let param = text[num_start..i].parse::<i32>().ok();
                    if i < len && bytes[i] == b' ' {
                        i += 1;
                    }
                    match word {
                        "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict" | "object"
                        | "fldinst" | "listtable" | "listoverridetable" => {
                            if let Some(top) = stack.last_mut() {
                                top.0 = true;
                            }
                        }
                        "par" | "line" => {
                            if !stack.last().unwrap().0 {
                                out.push('\n');
                            }
                        }
                        "tab" => {
                            if !stack.last().unwrap().0 {
                                out.push('\t');
                            }
                        }
                        "uc" => {
                            if let Some(n) = param {
                                if let Some(top) = stack.last_mut() {
                                    top.1 = n.max(0) as usize;
                                }
                            }
                        }
                        "u" => {
                            if let Some(code) = param {
                                let top = *stack.last().unwrap();
                                let cp = if code < 0 {
                                    (code + 65536) as u32
                                } else {
                                    code as u32
                                };
                                if !top.0 {
                                    if let Some(ch) = char::from_u32(cp) {
                                        out.push(ch);
                                    }
                                }
                                pending_skip = top.1;
                            }
                        }
                        _ => {}
                    }
                } else {
                    let ch = text[i..].chars().next().unwrap_or(' ');
                    i += ch.len_utf8();
                }
            }
            b'\r' | b'\n' => {
                i += 1;
            }
            _ => {
                let ch = text[i..].chars().next().unwrap_or(' ');
                let clen = ch.len_utf8();
                if !stack.last().unwrap().0 && pending_skip == 0 {
                    out.push(ch);
                }
                if pending_skip > 0 {
                    pending_skip -= 1;
                }
                i += clen;
            }
        }
    }

    out.trim().to_string()
}
