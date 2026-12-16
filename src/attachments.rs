use serde::{Deserialize, Serialize};
use std::{io::{Cursor, Read}, path::Path};

pub const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_SIDE: u32 = 8192;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImageInfo {
    pub name: String,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub size_bytes: usize,
    pub sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
}

pub struct ImageAttachment {
    pub info: ImageInfo,
    pub bytes: Vec<u8>,
}

fn path_allowed(path: &Path) -> bool {
    if !path.is_absolute() || path.to_str().is_none_or(|s|s.chars().any(char::is_control)) { return false; }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))) { return false; }
        if path.components().any(|c| matches!(c, Component::Normal(s) if s.to_string_lossy().contains(':'))) { return false; }
    }
    true
}

pub fn load(path: &Path, disclose_path: bool) -> Result<ImageAttachment, String> {
    if !path_allowed(path) { return Err("An absolute local disk image path is required".into()); }
    let original = path.to_path_buf();
    let path = path.canonicalize().map_err(|_| "Image file not accessible")?;
    if !path_allowed(&path) { return Err("Network or device path not supported".into()); }
    let metadata = path.metadata().map_err(|_| "Image file not accessible")?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES as u64 { return Err("Expected a regular image file up to 16 MiB".into()); }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(target_os="linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Avoid blocking on a FIFO if the name changes between validation and open.
        options.custom_flags(0o4000 | 0o400000);
    }
    let file = options.open(&path).map_err(|_| "Image file not accessible")?;
    if !file.metadata().map_err(|_| "Image file not accessible")?.is_file() { return Err("Expected a regular file".into()); }
    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes).map_err(|_| "Image read failed")?;
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("Invalid image file name")?;
    let mut attachment = decode(name, bytes)?;
    if disclose_path { attachment.info.local_path = Some(original.to_str().ok_or("Non-Unicode path")?.to_owned()); }
    Ok(attachment)
}

pub(crate) fn decode(name: &str, bytes: Vec<u8>) -> Result<ImageAttachment, String> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES || name.is_empty() || name.len() > 512 || name.chars().any(char::is_control) { return Err("Invalid image size or name".into()); }
    let format = image::guess_format(&bytes).map_err(|_| "Unrecognized image format")?;
    let mime = match format {
        image::ImageFormat::Png => "image/png",
        image::ImageFormat::Jpeg => "image/jpeg",
        image::ImageFormat::WebP => "image/webp",
        _ => return Err("Only PNG, JPEG and WebP are supported".into()),
    };
    let (width, height) = image::ImageReader::with_format(Cursor::new(&bytes), format).into_dimensions().map_err(|_| "Invalid image header")?;
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS { return Err("Image dimensions exceed 8192 px / 16 megapixels".into()); }
    let mut reader = image::ImageReader::with_format(Cursor::new(&bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|_| "Image decoding failed")?;
    let sha256 = ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref().iter().map(|b| format!("{b:02x}")).collect();
    Ok(ImageAttachment { info: ImageInfo { name: name.into(), mime: mime.into(), width, height, size_bytes: bytes.len(), sha256, local_path: None }, bytes })
}

pub(crate) fn model_preview(attachment: &ImageAttachment) -> Result<(Vec<u8>, String, u32, u32, bool), String> {
    const LIMIT: usize = 2 * 1024 * 1024;
    if attachment.bytes.len() <= LIMIT && attachment.info.width.max(attachment.info.height) <= 1536 && attachment.info.mime != "image/webp" {
        return Ok((attachment.bytes.clone(), attachment.info.mime.clone(), attachment.info.width, attachment.info.height, false));
    }
    let mut image = image::load_from_memory(&attachment.bytes).map_err(|_| "Stored image decoding failed")?;
    let mut side = 1536;
    loop {
        if image.width().max(image.height()) > side { image = image.thumbnail(side, side); }
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).map_err(|_| "Image preview encoding failed")?;
        let bytes = bytes.into_inner();
        if bytes.len() <= LIMIT { return Ok((bytes, "image/png".into(), image.width(), image.height(), true)); }
        side /= 2;
        if side < 64 { return Err("Image preview exceeds transport budget".into()); }
    }
}

#[cfg(test)]
pub(crate) fn fixture() -> ImageAttachment {
    let mut data = Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(32, 24).write_to(&mut data, image::ImageFormat::Png).unwrap();
    decode("fixture.png", data.into_inner()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_preview_preserves_small_original_and_bounds_large_image(){
        let a=fixture();let (bytes,mime,w,h,converted)=model_preview(&a).unwrap();assert_eq!(bytes,a.bytes);assert_eq!((mime.as_str(),w,h,converted),("image/png",32,24,false));
        let mut pixels=image::RgbaImage::new(2000,1800);let mut state=1u32;
        for p in pixels.pixels_mut(){state=state.wrapping_mul(1664525).wrapping_add(1013904223);*p=image::Rgba(state.to_le_bytes());}
        let mut png=Cursor::new(Vec::new());image::DynamicImage::ImageRgba8(pixels).write_to(&mut png,image::ImageFormat::Png).unwrap();
        let a=decode("large.png",png.into_inner()).unwrap();let (bytes,mime,w,h,converted)=model_preview(&a).unwrap();assert!(converted);assert_eq!(mime,"image/png");assert!(w.max(h)<=1536&&bytes.len()<=2*1024*1024);assert_eq!(image::load_from_memory(&bytes).unwrap().width(),w);
    }
    #[test]
    fn validates_bytes_not_extensions() {
        let a = fixture();
        assert_eq!((a.info.width,a.info.height),(32,24));
        assert_eq!(a.info.sha256.len(),64);
        assert!(decode("fake.png", b"not an image".to_vec()).is_err());
        assert!(load(Path::new("relative.png"),false).is_err());
        let mut truncated = a.bytes;
        truncated.truncate(30);
        assert!(decode("truncated.png", truncated).is_err());
    }
}
