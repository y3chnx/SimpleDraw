//! Photos: reads image files, keeps them small, and draws them.
use base64::{prelude::BASE64_STANDARD, Engine};
use image::{codecs::jpeg::JpegEncoder, DynamicImage, ImageDecoder, ImageReader};
use simple_draw_sdk::{pt, Object, Point, Shape};
use std::{io::Cursor, path::Path, sync::{Arc, Mutex}};
use tiny_skia as sk;

pub const TYPES: [&str; 8] = ["png", "jpg", "jpeg", "webp", "gif", "bmp", "heic", "heif"];
/// Bigger photos are scaled down: twice the canvas width is as sharp as an exported PNG
const MAX_SIDE: u32 = 2560;

pub fn is_picture(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| TYPES.contains(&e.to_lowercase().as_str()))
}

/// Reads a picture file
pub fn load(p: &Path) -> Result<DynamicImage, String> {
    let bad = |e: String| format!("Could not open {}: {e}", p.display());
    let heic = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("heic") || e.eq_ignore_ascii_case("heif"));
    let data = if heic { from_heic(p) } else { std::fs::read(p).map_err(|e| e.to_string()) }.map_err(bad)?;
    let read = || {
        let mut d = ImageReader::new(Cursor::new(data)).with_guessed_format()?.into_decoder()?;
        // Phones store sideways photos with a note to turn them
        let turn = d.orientation()?;
        let mut img = DynamicImage::from_decoder(d)?;
        img.apply_orientation(turn);
        Ok(img)
    };
    read().map_err(|e: image::ImageError| bad(e.to_string()))
}

/// iPhone photos: macOS can convert them
fn from_heic(p: &Path) -> Result<Vec<u8>, String> {
    if !cfg!(target_os = "macos") { return Err("HEIC photos only work on a Mac. Save it as JPG first".into()) }
    let out = std::env::temp_dir().join(format!("simple-draw-{}.jpg", std::process::id()));
    let r = std::process::Command::new("sips").args(["-s", "format", "jpeg"]).arg(p).arg("--out").arg(&out).output();
    let data = std::fs::read(&out).map_err(|_| "this HEIC photo could not be converted".to_string());
    let _ = std::fs::remove_file(&out);
    r.map_err(|e| e.to_string())?;
    data
}

/// Makes an object with its top-left corner at `at`, or centered on the point if `center`.
/// Without a width it is made to fit the canvas
pub fn object(img: DynamicImage, at: Point, center: bool, width: Option<f32>) -> Result<Object, String> {
    let img = if img.width().max(img.height()) > MAX_SIDE {
        img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
    } else { img };
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let fit = (crate::render::W * 0.6 / iw).min(crate::render::H * 0.6 / ih).min(1.0);
    let k = width.map_or(fit, |w| w / iw);
    let (w, h) = (iw * k, ih * k);
    let a = if center { pt(at.x - w / 2.0, at.y - h / 2.0) } else { at };

    let rgba = img.to_rgba8();
    let mut data = Cursor::new(vec![]);
    if rgba.pixels().all(|p| p.0[3] == 255) {
        img.to_rgb8().write_with_encoder(JpegEncoder::new_with_quality(&mut data, 90))
    } else {
        rgba.write_to(&mut data, image::ImageFormat::Png)
    }.map_err(|e| e.to_string())?;
    let data = Arc::new(BASE64_STANDARD.encode(data.into_inner()));
    Ok(Object { shape: Shape::Image { a, b: pt(a.x + w, a.y + h), data }, stroke: None, fill: None, width: 4.0 })
}

/// The picture and copies at half, quarter ... size, so it stays smooth when drawn small
type Sizes = Arc<Vec<sk::Pixmap>>;
static CACHE: Mutex<Vec<(Arc<String>, Sizes)>> = Mutex::new(vec![]);

fn decode(data: &Arc<String>) -> Sizes {
    let mut cache = CACHE.lock().unwrap();
    if let Some(c) = cache.iter().find(|c| c.0 == *data) { return c.1.clone() }
    // Forget pictures that no drawing uses any more
    cache.retain(|c| Arc::strong_count(&c.0) > 1);
    let mut sizes = vec![];
    let img = BASE64_STANDARD.decode(data.as_bytes()).ok().and_then(|b| image::load_from_memory(&b).ok());
    if let Some(img) = img.map(|i| i.to_rgba8()) {
        if let Some(mut pm) = sk::Pixmap::new(img.width(), img.height()) {
            for (to, p) in pm.pixels_mut().iter_mut().zip(img.pixels()) {
                *to = sk::ColorU8::from_rgba(p.0[0], p.0[1], p.0[2], p.0[3]).premultiply();
            }
            while pm.width() > 32 && pm.height() > 32 {
                let next = half(&pm);
                sizes.push(std::mem::replace(&mut pm, next));
            }
            sizes.push(pm);
        }
    }
    let sizes = Arc::new(sizes);
    cache.push((data.clone(), sizes.clone()));
    sizes
}

fn half(p: &sk::Pixmap) -> sk::Pixmap {
    let mut out = sk::Pixmap::new(p.width() / 2, p.height() / 2).unwrap();
    let (w, ow, src) = (p.width() as usize, out.width() as usize, p.data());
    for (i, to) in out.data_mut().iter_mut().enumerate() {
        let (x, y, c) = (i / 4 % ow * 2, i / 4 / ow * 2, i % 4);
        let at = |x: usize, y: usize| src[(y * w + x) * 4 + c] as u32;
        *to = ((at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1) + 2) / 4) as u8;
    }
    out
}

pub fn draw(pm: &mut sk::Pixmap, a: Point, b: Point, data: &Arc<String>, t: sk::Transform) {
    let sizes = decode(data);
    let Some(full) = sizes.first() else { return };
    let want = (b.x - a.x).abs() * t.sx;
    let level = sizes.iter().rposition(|s| s.width() as f32 >= want).unwrap_or(0);
    let src = if full.width() as f32 <= want { full } else { &sizes[level] };
    let t = t.pre_translate(a.x, a.y).pre_scale((b.x - a.x) / src.width() as f32, (b.y - a.y) / src.height() as f32);
    let paint = sk::PixmapPaint { quality: sk::FilterQuality::Bilinear, ..Default::default() };
    pm.draw_pixmap(0, 0, src.as_ref(), &paint, t, None);
}

pub fn mime(data: &str) -> &'static str {
    if data.starts_with("/9j/") { "image/jpeg" } else { "image/png" }
}
