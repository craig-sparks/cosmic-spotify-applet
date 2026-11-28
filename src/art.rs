//! Downloading and decoding album art.
//!
//! Players give the cover as `mpris:artUrl`: Spotify as a 640×640 JPEG on
//! `https://i.scdn.co/...`, browsers as a `file://` path to the video thumbnail they
//! saved. We download or read it, then decode and shrink it on a background thread,
//! so the UI only ever receives a small, ready-to-draw image.

use std::error::Error;
use std::sync::OnceLock;
use std::time::Duration;

use cosmic::widget::image::Handle;

/// Decoded art is shrunk to fit this many pixels per side: 2× the 96px it's drawn
/// at in the popup, so it stays sharp on HiDPI screens.
const ART_SIZE_PX: u32 = 192;
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

/// Any error type, boxed. Convenient when a function can fail in several unrelated
/// ways (network, HTTP status, file IO, image decoding) and we only report it.
type BoxError = Box<dyn Error + Send + Sync>;

/// Shared HTTP client: reuses connections between downloads.
fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .build()
            .expect("HTTP client with static config should always build")
    })
}

/// Fetch and decode the art at `url`. Returns `None` (after logging why) on failure,
/// so the caller just shows the placeholder.
pub async fn fetch(url: String) -> Option<Handle> {
    match load(&url).await {
        Ok(handle) => Some(handle),
        Err(err) => {
            eprintln!("cosmic-applet-spotify: couldn't load album art from {url}: {err}");
            None
        }
    }
}

async fn load(url: &str) -> Result<Handle, BoxError> {
    let bytes: Vec<u8> = if let Some(path) = url.strip_prefix("file://") {
        // Some players point at a local file instead of a URL.
        let path = path.to_owned();
        tokio::task::spawn_blocking(move || std::fs::read(path)).await??
    } else {
        let response = client().get(url).send().await?.error_for_status()?;
        response.bytes().await?.to_vec()
    };

    // Decoding a JPEG is CPU work; keep it off the UI thread.
    let handle = tokio::task::spawn_blocking(move || decode(&bytes)).await??;
    Ok(handle)
}

fn decode(bytes: &[u8]) -> Result<Handle, image::ImageError> {
    let rgba = decode_thumbnail(bytes)?;
    let (width, height) = rgba.dimensions();
    Ok(Handle::from_rgba(width, height, rgba.into_raw()))
}

/// Decode any supported format and shrink it to fit `ART_SIZE_PX`, keeping the aspect ratio.
fn decode_thumbnail(bytes: &[u8]) -> Result<image::RgbaImage, image::ImageError> {
    Ok(image::load_from_memory(bytes)?
        .thumbnail(ART_SIZE_PX, ART_SIZE_PX)
        .into_rgba8())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, RgbaImage};
    use std::io::Cursor;

    /// Encode a blank image of the given size as PNG bytes, like a downloaded file.
    fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        RgbaImage::new(width, height)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn shrinks_large_art_keeping_aspect_ratio() {
        assert_eq!(decode_thumbnail(&png_bytes(640, 640)).unwrap().dimensions(), (192, 192));
        assert_eq!(decode_thumbnail(&png_bytes(640, 320)).unwrap().dimensions(), (192, 96));
    }

    #[test]
    fn rejects_data_that_is_not_an_image() {
        assert!(decode_thumbnail(b"<html>not found</html>").is_err());
    }
}
