//! Collision-safe in-memory .zip archive bundler.

use std::collections::HashSet;
use std::io::{Cursor, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub fn build_attachments_zip(items: &[(String, Vec<u8>)]) -> Option<Vec<u8>> {
    if items.is_empty() {
        return None;
    }
    let mut buf = Cursor::new(Vec::new());
    let mut used = HashSet::new();
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    {
        let mut zw = ZipWriter::new(&mut buf);
        for (idx, (raw_name, data)) in items.iter().enumerate() {
            let base_name = Path::new(&raw_name.replace('\\', "/"))
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("attachment")
                .to_string();

            let (stem, ext) = match base_name.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
                _ => (base_name.clone(), String::new()),
            };

            let mut candidate = if base_name.is_empty() {
                format!("attachment_{}", idx + 1)
            } else {
                base_name
            };
            let mut n = 1usize;
            while !used.insert(candidate.clone()) {
                candidate = format!("{stem}_{n}{ext}");
                n += 1;
            }

            if zw.start_file(&candidate, opts).is_ok() {
                let _ = zw.write_all(data);
            }
        }
        let _ = zw.finish();
    }

    Some(buf.into_inner())
}
