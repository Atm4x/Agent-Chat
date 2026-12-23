//! Inbox media classes are a presentation policy, never a storage admission rule.
//! A known suffix describes a candidate. Only bytes independently validated below
//! are eligible for inline MCP content; everything else remains a scoped resource.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Image,
    Audio,
    Text,
    Resource,
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map_or("", |(_, suffix)| suffix)
        .to_ascii_lowercase()
}

pub(super) fn classify(name: &str) -> Kind {
    // Conventional credential containers never inline automatically, even if a
    // suffix such as .json on a dotenv profile would otherwise be eligible.
    let lower = name.to_ascii_lowercase();
    if lower == ".env" || lower.starts_with(".env.") {
        return Kind::Resource;
    }
    match extension(name).as_str() {
        "png" | "jpg" | "jpeg" | "jpe" | "webp" => Kind::Image,
        "wav" | "wave" | "mp3" | "flac" | "ogg" | "opus" | "m4a" | "aac" | "aiff" => Kind::Audio,
        "txt" | "text" | "md" | "markdown" | "mdx" | "rst" | "adoc" | "csv" | "tsv" | "json"
        | "jsonl" | "ndjson" | "geojson" | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf"
        | "log" | "xml" | "html" | "htm" | "css" | "scss" | "less" | "js" | "mjs" | "jsx"
        | "ts" | "tsx" | "vue" | "svelte" | "py" | "rb" | "php" | "go" | "rs" | "swift" | "kt"
        | "java" | "scala" | "cs" | "fs" | "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "m"
        | "lua" | "r" | "clj" | "ex" | "hs" | "sql" | "graphql" | "proto" | "tex" | "bib"
        | "diff" | "patch" | "gitignore" | "gitattributes" | "editorconfig" | "srt" | "vtt" => {
            Kind::Text
        }
        // Familiar resource-only formats: PDF/Office/ebooks, archives,
        // programs, rasters outside the decoder policy, video, and binaries.
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp"
        | "rtf" | "epub" | "zip" | "gz" | "7z" | "rar" | "tar" | "exe" | "msi" | "dll" | "so"
        | "wasm" | "app" | "apk" | "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd"
        | "gif" | "bmp" | "tiff" | "svg" | "ico" | "heic" | "avif" | "mp4" | "mov" | "mkv"
        | "avi" | "webm" | "bin" | "sqlite" | "env" | "pem" | "key" | "p12" | "pfx" | "jks"
        | "keystore" | "kdbx" => Kind::Resource,
        _ => Kind::Resource,
    }
}

/// Validate the same bytes eventually encoded in MCP. This function never reads a path
/// and never treats an unsupported audio codec as a validated stream.
pub(super) fn validate(kind: Kind, name: &str, bytes: &[u8]) -> Option<&'static str> {
    if kind != classify(name) || bytes.is_empty() {
        return None;
    }
    let ext = extension(name);
    match kind {
        Kind::Image => raster_mime(name, &ext, bytes),
        Kind::Audio if matches!(ext.as_str(), "wav" | "wave") && pcm_wave(bytes) => {
            Some("audio/wav")
        }
        Kind::Text => text_mime(&ext, bytes),
        Kind::Audio | Kind::Resource => None,
    }
}

fn raster_mime(name: &str, ext: &str, bytes: &[u8]) -> Option<&'static str> {
    use image::{ImageFormat, ImageReader};
    use std::io::Cursor;
    let (format, mime) = match ext {
        "png" => (ImageFormat::Png, "image/png"),
        "jpg" | "jpeg" | "jpe" => (ImageFormat::Jpeg, "image/jpeg"),
        "webp" => (ImageFormat::WebP, "image/webp"),
        _ => return None,
    };
    if bytes.len() > crate::attachments::MAX_BYTES || image::guess_format(bytes).ok()? != format {
        return None;
    }
    let (width, height) = ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .ok()?;
    // The automatic inbox path is more conservative than explicit artifact reading.
    if width == 0 || height == 0 || width > 2048 || height > 2048 {
        return None;
    }
    let decoded = crate::attachments::decode(name, bytes.to_vec()).ok()?;
    (decoded.info.mime == mime).then_some(mime)
}

fn text_mime(ext: &str, bytes: &[u8]) -> Option<&'static str> {
    let source = std::str::from_utf8(bytes).ok()?;
    // Some wrongly suffixed binary or rich-document formats begin in valid ASCII.
    let header = source.trim_start_matches('\u{feff}').trim_start();
    if ["#!", "%PDF-", "%!PS", "{\\rtf", "MZ", "PK\u{3}\u{4}"]
        .iter()
        .any(|signature| header.starts_with(*signature))
        || source
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
    {
        return None;
    }
    Some(match ext {
        "md" | "markdown" | "mdx" => "text/markdown",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "json" | "geojson" if serde_json::from_str::<serde_json::Value>(header).is_ok() => {
            "application/json"
        }
        "jsonl" | "ndjson"
            if header
                .lines()
                .filter(|l| !l.trim().is_empty())
                .all(|l| serde_json::from_str::<serde_json::Value>(l).is_ok()) =>
        {
            "application/x-ndjson"
        }
        _ => "text/plain",
    })
}

/// Accept RIFF/WAVE PCM only, not a header-only guess or a compressed WAV codec.
fn pcm_wave(bytes: &[u8]) -> bool {
    fn number16(b: &[u8], at: usize) -> Option<u16> {
        Some(u16::from_le_bytes(
            b.get(at..at.checked_add(2)?)?.try_into().ok()?,
        ))
    }
    fn number32(b: &[u8], at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(
            b.get(at..at.checked_add(4)?)?.try_into().ok()?,
        ))
    }
    fn check(b: &[u8]) -> Option<()> {
        if b.get(..4)? != b"RIFF"
            || b.get(8..12)? != b"WAVE"
            || usize::try_from(number32(b, 4)?).ok()?.checked_add(8)? != b.len()
        {
            return None;
        }
        let mut frame = None;
        let mut data = false;
        let mut at = 12usize;
        while at < b.len() {
            let tag = b.get(at..at.checked_add(4)?)?;
            let n = usize::try_from(number32(b, at.checked_add(4)?)?).ok()?;
            let start = at.checked_add(8)?;
            let finish = start.checked_add(n)?;
            let chunk = b.get(start..finish)?;
            at = finish.checked_add(n & 1)?;
            if at > b.len() {
                return None;
            }
            if tag == b"fmt " {
                if frame.is_some()
                    || !matches!(n, 16 | 18)
                    || number16(chunk, 0)? != 1
                    || (n == 18 && number16(chunk, 16)? != 0)
                {
                    return None;
                }
                let channels = u32::from(number16(chunk, 2)?);
                let rate = number32(chunk, 4)?;
                let width = u32::from(number16(chunk, 14)?);
                if !(1..=2).contains(&channels)
                    || !(8_000..=192_000).contains(&rate)
                    || !matches!(width, 8 | 16 | 24 | 32)
                {
                    return None;
                }
                let stride = channels * (width / 8);
                if u32::from(number16(chunk, 12)?) != stride
                    || number32(chunk, 8)? != rate.checked_mul(stride)?
                {
                    return None;
                }
                frame = Some(stride as usize);
            } else if tag == b"data" {
                let stride = frame?;
                if data || n == 0 || n % stride != 0 {
                    return None;
                }
                data = true;
            }
        }
        (at == b.len() && data).then_some(())
    }
    check(bytes).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbox_extension_classes_and_inert_text_are_distinct() {
        for name in [
            "file.PDF",
            "file.docx",
            "file.zip",
            "file.exe",
            "file.svg",
            "file.rtf",
            "file.cmd",
            "file.ps1",
            ".env",
            ".ENV.local.json",
            "config.env",
            "file.pem",
            "file.unknown",
            "file",
        ] {
            assert_eq!(classify(name), Kind::Resource, "{name}");
            assert_eq!(validate(classify(name), name, b"ASCII"), None, "{name}");
        }
        for name in ["file.RS", "file.MD", "file.JSON", ".gitignore", "file.vtt"] {
            assert_eq!(classify(name), Kind::Text, "{name}");
            assert!(validate(Kind::Text, name, "UTF-8 \u{43f}\r\n".as_bytes()).is_some());
        }
        for bytes in [
            b"%PDF-1.7".as_slice(),
            b"#!/usr/bin/env python\n".as_slice(),
            b"{\\rtf1",
            b"MZbinary",
            b"ZIP\0payload",
            b"\xff\n",
        ] {
            assert_eq!(validate(Kind::Text, "disguised.txt", bytes), None);
        }
    }

    #[test]
    fn inbox_raster_requires_matching_suffix_and_a_complete_decode() {
        let png = crate::attachments::fixture();
        assert_eq!(
            validate(Kind::Image, "pixel.PNG", &png.bytes),
            Some("image/png")
        );
        assert_eq!(validate(Kind::Image, "pixel.jpg", &png.bytes), None);
        assert_eq!(validate(Kind::Image, "pixel.png", &png.bytes[..30]), None);
        assert_eq!(validate(Kind::Text, "pixel.txt", &png.bytes), None);
    }

    #[test]
    fn inbox_pcm_requires_a_complete_supported_stream() {
        let mut wave = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x04\0\0\0\0\0\x01\0".to_vec();
        assert_eq!(validate(Kind::Audio, "voice.WAV", &wave), Some("audio/wav"));
        assert_eq!(validate(Kind::Audio, "voice.mp3", &wave), None);
        assert_eq!(validate(Kind::Audio, "voice.wav", &wave[..47]), None);
        wave[20] = 3; // IEEE float, not PCM.
        assert_eq!(validate(Kind::Audio, "voice.wav", &wave), None);
    }
}
