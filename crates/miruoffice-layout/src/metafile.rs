//! Minimal WMF/EMF text extraction for placeholder painting.
//!
//! Full metafile playback is out of scope. When a picture is a WMF or EMF,
//! layout/paint can at least recover embedded text records so files such as
//! `docx-120` and `docx-151` are not blank grey boxes.

/// Extract concatenated text runs from a WMF or EMF blob.
///
/// Returns `None` when the bytes are not a metafile or contain no text.
pub fn extract_metafile_text(bytes: &[u8]) -> Option<String> {
    let runs = if is_emf(bytes) {
        emf_text_runs(bytes)
    } else if is_wmf(bytes) {
        wmf_text_runs(bytes)
    } else {
        return None;
    };
    let text = runs
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if text.is_empty() { None } else { Some(text) }
}

fn is_emf(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && bytes[0] == 0x01 && bytes[1] == 0x00 && bytes[2] == 0x00 && bytes[3] == 0x00
}

fn is_wmf(bytes: &[u8]) -> bool {
    if bytes.len() >= 4 && bytes[..4] == [0xD7, 0xCD, 0xC6, 0x9A] {
        return true;
    }
    bytes.len() >= 4 && bytes[0] == 0x01 && bytes[1] == 0x00 && bytes[2] == 0x09 && bytes[3] == 0x00
}

fn wmf_text_runs(bytes: &[u8]) -> Vec<String> {
    let mut off = if bytes.len() >= 4 && bytes[..4] == [0xD7, 0xCD, 0xC6, 0x9A] {
        22
    } else {
        0
    };
    if off + 18 > bytes.len() {
        return Vec::new();
    }
    off += 18;
    let mut runs = Vec::new();
    let mut symbol = false;
    while off + 6 <= bytes.len() {
        let size_words = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
        let func = u16::from_le_bytes(bytes[off + 4..off + 6].try_into().unwrap());
        let size = size_words.saturating_mul(2);
        if size < 6 || off + size > bytes.len() {
            break;
        }
        let rec = &bytes[off..off + size];
        match func {
            0x02FB => {
                symbol = font_is_symbol(rec);
            }
            // META_TEXTOUT: observed as 0x0521 in Word WMFs; 0x0523 is the
            // documented value. Layout is length, bytes, y, x.
            0x0521 | 0x0523 => {
                if let Some(text) = wmf_text_out(rec, symbol) {
                    runs.push(text);
                }
            }
            0x0A32 => {
                if let Some(text) = wmf_ext_text_out(rec, symbol) {
                    runs.push(text);
                }
            }
            0x0000 => break,
            _ => {}
        }
        off += size;
    }
    runs
}

fn font_is_symbol(rec: &[u8]) -> bool {
    rec.windows(6).any(|w| w.eq_ignore_ascii_case(b"Symbol")) || rec.get(6 + 13) == Some(&2) // lfCharSet SYMBOL_CHARSET
}

fn wmf_text_out(rec: &[u8], symbol: bool) -> Option<String> {
    if rec.len() < 8 {
        return None;
    }
    let len = i16::from_le_bytes(rec[6..8].try_into().ok()?) as usize;
    let start = 8usize;
    let end = start.saturating_add(len).min(rec.len());
    decode_ansi(&rec[start..end], symbol)
}

fn wmf_ext_text_out(rec: &[u8], symbol: bool) -> Option<String> {
    if rec.len() < 14 {
        return None;
    }
    let count = i16::from_le_bytes(rec[10..12].try_into().ok()?) as usize;
    let opts = u16::from_le_bytes(rec[12..14].try_into().ok()?);
    let mut start = 14usize;
    if opts & 0x0006 != 0 {
        start = start.saturating_add(8);
    }
    let end = start.saturating_add(count).min(rec.len());
    if start >= rec.len() {
        return None;
    }
    decode_ansi(&rec[start..end], symbol)
}

fn decode_ansi(bytes: &[u8], symbol: bool) -> Option<String> {
    let bytes: Vec<u8> = bytes.iter().copied().take_while(|b| *b != 0).collect();
    if bytes.is_empty() {
        return None;
    }
    if symbol {
        Some(bytes.iter().map(|b| symbol_char(*b)).collect())
    } else {
        Some(bytes.iter().map(|b| *b as char).collect())
    }
}

fn symbol_char(b: u8) -> char {
    match b {
        b'a' => 'α',
        b'b' => 'β',
        b'c' => 'χ',
        b'd' => 'δ',
        b'e' => 'ε',
        b'f' => 'φ',
        b'g' => 'γ',
        b'h' => 'η',
        b'i' => 'ι',
        b'k' => 'κ',
        b'l' => 'λ',
        b'm' => 'μ',
        b'n' => 'ν',
        b'p' => 'π',
        b'q' => 'θ',
        b'r' => 'ρ',
        b's' => 'σ',
        b't' => 'τ',
        b'u' => 'υ',
        b'w' => 'ω',
        b'x' => 'ξ',
        b'y' => 'ψ',
        b'z' => 'ζ',
        other => other as char,
    }
}

fn emf_text_runs(bytes: &[u8]) -> Vec<String> {
    let mut off = 0usize;
    let mut runs = Vec::new();
    while off + 8 <= bytes.len() {
        let typ = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
        let size = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap()) as usize;
        if size < 8 || off + size > bytes.len() {
            break;
        }
        let rec = &bytes[off..off + size];
        match typ {
            83 => {
                if let Some(text) = emf_ext_text(rec, false) {
                    runs.push(text);
                }
            }
            84 => {
                if let Some(text) = emf_ext_text(rec, true) {
                    runs.push(text);
                }
            }
            14 => break,
            _ => {}
        }
        off += size;
    }
    runs
}

fn emf_ext_text(rec: &[u8], wide: bool) -> Option<String> {
    // EMRTEXT starts at offset 36: ptl (8), nChars (4), offString (4), ...
    if rec.len() < 52 {
        return None;
    }
    let nchars = u32::from_le_bytes(rec[44..48].try_into().ok()?) as usize;
    let off = u32::from_le_bytes(rec[48..52].try_into().ok()?) as usize;
    if nchars == 0 || off >= rec.len() {
        return None;
    }
    if wide {
        let end = off.saturating_add(nchars.saturating_mul(2)).min(rec.len());
        let mut u16s = Vec::new();
        let mut i = off;
        while i + 1 < end {
            u16s.push(u16::from_le_bytes([rec[i], rec[i + 1]]));
            i += 2;
        }
        let text = String::from_utf16_lossy(&u16s);
        if text.is_empty() { None } else { Some(text) }
    } else {
        let end = off.saturating_add(nchars).min(rec.len());
        decode_ansi(&rec[off..end], false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::path::PathBuf;

    fn corpus_media(docx: &str, media: &str) -> Option<Vec<u8>> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../upstream-silurus/packages/docx/public/corpus")
            .join(docx);
        if !path.exists() {
            return None;
        }
        let file = std::fs::File::open(path).ok()?;
        let mut zip = zip::ZipArchive::new(file).ok()?;
        let mut part = zip.by_name(media).ok()?;
        let mut buf = Vec::new();
        part.read_to_end(&mut buf).ok()?;
        Some(buf)
    }

    #[test]
    fn wmf_symbol_text_maps_to_greek() {
        let Some(bytes) =
            corpus_media("docx-120-wmf-default-charset.docx", "word/media/image1.wmf")
        else {
            return;
        };
        let text = extract_metafile_text(&bytes).expect("wmf text");
        assert!(
            text.contains('α') && text.contains('β') && text.contains('γ'),
            "Symbol charset should decode α+β=γ, got {text}"
        );
    }

    #[test]
    fn emf_and_wmf_hhhhhh_text_is_extracted() {
        let Some(emf) = corpus_media(
            "docx-151-metafile-text-advances.docx",
            "word/media/image1.emf",
        ) else {
            return;
        };
        let text = extract_metafile_text(&emf).expect("emf text");
        assert!(text.contains("HHHHHH"), "emf text {text}");
        let Some(wmf) = corpus_media(
            "docx-151-metafile-text-advances.docx",
            "word/media/image4.wmf",
        ) else {
            return;
        };
        let text = extract_metafile_text(&wmf).expect("wmf text");
        assert!(text.contains("HHHHHH"), "wmf text {text}");
    }

    #[test]
    fn wmf_records_image_extracts_caption_text() {
        let Some(bytes) = corpus_media(
            "docx-182-wmf-records-from-emf.docx",
            "word/media/image1.wmf",
        ) else {
            return;
        };
        let text = extract_metafile_text(&bytes).expect("caption");
        assert!(text.contains("Text"), "got {text}");
    }
}
