//! The pixel cap of a render (`rule:core-classes/image-pixel-cap`): no raster image the document
//! shows is decoded when its header states more pixels than the cap.
//!
//! `krilla` decodes a PNG, GIF or WebP in the call that makes the picture, and `resvg` decodes one
//! while it draws an SVG filter. So the size is read from the bytes before either gets them: of an
//! `<img>` or a background, of an `<image>` of an SVG, and of a PNG glyph of an `@font-face` font.
//! Each size is the one the decoder itself goes by. A JPEG that `krilla` alone draws is copied
//! compressed and is not checked.
//!
//! A GIF states a screen and a WebP a canvas, and a frame states its own size, which the decoders
//! allocate. The larger of the two is the size here.
//!
//! Cost: one more header read for each picture, a walk over a WebP's chunk headers, and one lookup
//! for each distinct glyph of a font that has pictures. Memory: that font's glyph numbers, until
//! the file is written.

use krilla::Data;
use krilla::image::Image;
use skrifa::bitmap::BitmapData;
use skrifa::{FontRef, GlyphId, MetadataProvider};

use crate::Error;

/// The shipped cap, `[image] max_pixels = "24M"`.
pub const DEFAULT: u64 = 24 << 20;

/// A raster format a document can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl Format {
    /// The picture of `data`. Every format but a JPEG is decoded here, so [`Format::check`] comes
    /// first. The error is the decoder's own text.
    pub fn open(self, data: Data) -> Result<Image, String> {
        match self {
            Format::Png => Image::from_png(data, false),
            Format::Jpeg => Image::from_jpeg(data, false),
            Format::Gif => Image::from_gif(data, false),
            Format::Webp => Image::from_webp(data, false),
        }
    }

    /// Whether the header of `data` gives a size, and `Parse` naming `what` when that size or its
    /// frame's is more than `cap` pixels. Data with no size here does not decode either.
    pub fn check(self, data: &Data, cap: u64, what: &str) -> Result<bool, Error> {
        let bytes = data.as_ref();
        let (image, frame) = match self {
            Format::Png => (png_size(bytes), None),
            Format::Jpeg => (jpeg_size(data), None),
            Format::Gif => (gif_screen(bytes), gif_frame(bytes)),
            Format::Webp => (webp_canvas(bytes), webp_lossy_frame(bytes)),
        };
        for size in [image, frame].into_iter().flatten() {
            within(size, cap, what)?;
        }
        Ok(image.is_some())
    }
}

/// The size a PNG's `IHDR` states. The decoder accepts no other chunk before it.
fn png_size(data: &[u8]) -> Option<(u64, u64)> {
    let head = data.get(12..24).filter(|head| head.starts_with(b"IHDR"))?;
    let side = |at: usize| {
        u64::from(u32::from_be_bytes([
            head[at],
            head[at + 1],
            head[at + 2],
            head[at + 3],
        ]))
    };
    Some((side(4), side(8)))
}

/// The size a JPEG's frame header states. `krilla` reads only the headers of a JPEG.
fn jpeg_size(data: &Data) -> Option<(u64, u64)> {
    let (width, height) = Format::Jpeg.open(data.clone()).ok()?.size();
    Some((width.into(), height.into()))
}

/// The size of a GIF's screen.
fn gif_screen(data: &[u8]) -> Option<(u64, u64)> {
    let head = data.get(6..10)?;
    let side = |at: usize| u64::from(u16::from_le_bytes([head[at], head[at + 1]]));
    Some((side(0), side(2)))
}

/// The size of a WebP's canvas.
fn webp_canvas(data: &[u8]) -> Option<(u64, u64)> {
    let decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(data)).ok()?;
    let (width, height) = decoder.dimensions();
    Some((width.into(), height.into()))
}

fn within((width, height): (u64, u64), cap: u64, what: &str) -> Result<(), Error> {
    let pixels = width.saturating_mul(height);
    if pixels <= cap {
        return Ok(());
    }
    Err(Error::Parse(format!(
        "{what} is {width}x{height}, which is {pixels} pixels, over the cap of {cap} pixels that \
         `[image] max_pixels` sets"
    )))
}

/// The size of a GIF's first frame, the only one a render draws, and `None` when the decoder
/// reads none.
fn gif_frame(data: &[u8]) -> Option<(u64, u64)> {
    let mut decoder = gif::Decoder::new(data).ok()?;
    let frame = decoder.next_frame_info().ok()??;
    Some((frame.width.into(), frame.height.into()))
}

/// The RIFF chunks of `data` from the offset `at` on, each as its name and its body. A body that
/// the data cuts short is what there is of it.
fn riff_chunks(data: &[u8], mut at: usize) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let head = data.get(at..at.saturating_add(8))?;
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let start = at + 8;
        let end = start.saturating_add(size);
        at = end.saturating_add(size & 1);
        Some((&head[..4], &data[start..end.min(data.len())]))
    })
}

/// The size of the largest lossy frame in a WebP, as each `VP8 ` chunk's own header states it, and
/// `None` when it has none. `image-webp` decodes such a frame in full before it compares its size
/// with the canvas. It compares a lossless frame's size first.
fn webp_lossy_frame(data: &[u8]) -> Option<(u64, u64)> {
    let size = |(name, body): (&[u8], &[u8])| {
        let header = body.get(6..10).filter(|_| name == b"VP8 ")?;
        let side = |at: usize| u64::from(u16::from_le_bytes([header[at], header[at + 1]]) & 0x3fff);
        Some((side(0), side(2)))
    };
    riff_chunks(data, 12)
        .filter_map(|(name, body)| {
            if name == b"ANMF" {
                // The frame's place, size, duration and flags are 16 bytes before its chunks.
                riff_chunks(body, 16)
                    .filter_map(size)
                    .max_by_key(|(width, height)| width * height)
            } else {
                size((name, body))
            }
        })
        .max_by_key(|(width, height)| width * height)
}

/// Whether the font `data` has pictures for its glyphs, so [`glyph`] has something to check.
pub fn has_pictures(data: &[u8]) -> bool {
    FontRef::from_index(data, 0).is_ok_and(|font| !font.bitmap_strikes().is_empty())
}

/// Returns `Parse` when the picture that the font `data` has for the glyph `id` has more than
/// `cap` pixels. It is the strike `krilla` draws, and a PNG is the only kind it draws.
pub fn glyph(data: &[u8], id: u32, cap: u64) -> Result<(), Error> {
    let picture = FontRef::from_index(data, 0).ok().and_then(|font| {
        font.bitmap_strikes()
            .glyph_for_size(skrifa::instance::Size::unscaled(), GlyphId::new(id))
    });
    let Some(BitmapData::Png(png)) = picture.map(|glyph| glyph.data) else {
        return Ok(());
    };
    let what = "a glyph of a font in the document";
    png_size(png).map_or(Ok(()), |size| within(size, cap, what))
}
