use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{Image, ImageCache, ImageLimits};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

struct Cache {
    decoder: ImageCache,
    recent: VecDeque<(String, Image)>,
}

static DIRTY: AtomicBool = AtomicBool::new(false);
static WAKER: Mutex<Option<rune::Waker>> = Mutex::new(None);
pub fn set_waker(waker: rune::Waker) {
    if let Ok(mut slot)=WAKER.lock(){*slot=Some(waker);}
}
fn mark_dirty() {
    DIRTY.store(true, Ordering::Release);
    let wake=WAKER.lock().ok().and_then(|slot|slot.clone());
    if let Some(wake)=wake{wake();}
}
pub fn changed() -> bool {
    DIRTY.swap(false, Ordering::AcqRel)
}

pub fn load(src: &str) -> Option<Image> {
    if src.len() > 24000 {
        return None;
    }
    let (header, data) = src.split_once(',')?;
    if !matches!(
        header,
        "data:image/png;base64" | "data:image/jpeg;base64" | "data:image/webp;base64"
    ) {
        return None;
    }
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let mut cache = CACHE
        .get_or_init(|| {
            Mutex::new(Cache {
                decoder: ImageCache::new(Arc::new(mark_dirty)),
                recent: VecDeque::new(),
            })
        })
        .lock()
        .ok()?;
    if let Some(i) = cache.recent.iter().position(|(key, _)| key == src) {
        let entry = cache.recent.remove(i)?;
        let image = entry.1.clone();
        cache.recent.push_front(entry);
        return Some(image);
    }
    let bytes = STANDARD.decode(data).ok()?;
    let valid = match header {
        "data:image/png;base64" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "data:image/jpeg;base64" => bytes.starts_with(b"\xff\xd8\xff"),
        _ => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
    };
    if !valid {
        return None;
    }
    let limits = ImageLimits::new()
        .with_max_side(1024)
        .with_max_pixels(1024 * 1024)
        .with_max_alloc(4 * 1024 * 1024);
    let image = cache
        .decoder
        .load_scaled_with_limits(bytes, 768., 1., limits);
    cache.recent.push_front((src.to_owned(), image.clone()));
    cache.recent.truncate(16);
    Some(image)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_external_and_bad_data() {
        assert!(load("file:///etc/passwd").is_none());
        assert!(load("https://example.com/image.png").is_none());
        assert!(load("data:image/png;base64,AAAA").is_none());
    }
}

/// Persistent local attachment preview. No file path is accepted by the presentation DSL.
pub fn attachment_preview(bytes: Vec<u8>) -> Image {
    static CACHE: OnceLock<ImageCache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| ImageCache::new(Arc::new(mark_dirty)));
    cache.load_scaled_with_limits(bytes, 1536., 1., ImageLimits::new().with_max_side(8192).with_max_pixels(16 * 1024 * 1024).with_max_alloc(64 * 1024 * 1024))
}

/// Small thumbnail for a visible attachment row, with the same format and
/// decompression bounds as the full attachment preview.
pub fn attachment_thumbnail(bytes: Vec<u8>) -> Image {
    static CACHE: OnceLock<ImageCache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| ImageCache::new(Arc::new(mark_dirty)));
    cache.load_scaled_with_limits(bytes, 64., 1., ImageLimits::new().with_max_side(8192)
        .with_max_pixels(16 * 1024 * 1024).with_max_alloc(64 * 1024 * 1024))
}
