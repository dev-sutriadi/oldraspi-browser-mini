//! Dekode gambar ke RGB565, langsung pada ukuran tampil.

use crate::gfx::{Image, rgb565};

/// Batas luas gambar sumber dan hasil, dalam piksel.
const MAX_PIXELS: u64 = 6_000_000;

/// Isi alamat `data:...;base64,...`.
pub fn data_url(s: &str) -> Result<Vec<u8>, String> {
    let (meta, data) = s.split_once(',').ok_or("data URL rusak")?;
    if !meta.ends_with(";base64") {
        return Err("data URL tanpa base64".into());
    }
    let data = url::form_urlencoded::parse(format!("x={}", data.replace('+', "%2B")).as_bytes()).next().map(|p| p.1.into_owned()).unwrap_or_default();
    Ok(b64(&data).ok_or("base64 rusak")?)
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        } as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// Ukuran tujuan: ikuti atribut width/height bila ada, tidak melebihi max_w.
fn target(nw: u32, nh: u32, max_w: u32, aw: Option<u32>, ah: Option<u32>) -> (u32, u32) {
    let (mut w, mut h) = match (aw, ah) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, (nh as u64 * w as u64 / nw.max(1) as u64) as u32),
        (None, Some(h)) => ((nw as u64 * h as u64 / nh.max(1) as u64) as u32, h),
        (None, None) => (nw, nh),
    };
    if w > max_w {
        h = (h as u64 * max_w as u64 / w as u64) as u32;
        w = max_w;
    }
    // Atribut ukuran bisa berisi angka apa saja: batasi luasnya agar memori tidak habis.
    let (w, h) = (w.max(1), h.max(1));
    (w, h.min((MAX_PIXELS / w as u64).max(1) as u32))
}

/// Dekode JPEG, PNG, GIF (bingkai pertama), atau WebP, diperkecil ke paling lebar `max_w`.
/// `aw` dan `ah` adalah ukuran dari atribut `width` dan `height`, bila ada.
pub fn decode_image(b: &[u8], max_w: u32, aw: Option<u32>, ah: Option<u32>) -> Result<Image, String> {
    let max_w = max_w.max(16);
    if b.starts_with(&[0xff, 0xd8]) {
        let mut d = jpeg_decoder::Decoder::new(std::io::Cursor::new(b));
        d.read_info().map_err(|e| format!("JPEG: {e}"))?;
        let info = d.info().ok_or("JPEG tanpa info")?;
        let (tw, th) = target(info.width as u32, info.height as u32, max_w, aw, ah);
        let (sw, sh) = d.scale(tw.min(65535) as u16, th.min(65535) as u16).map_err(|e| format!("JPEG: {e}"))?;
        if sw as u64 * sh as u64 > MAX_PIXELS {
            return Err("gambar terlalu besar".into());
        }
        let px = d.decode().map_err(|e| format!("JPEG: {e}"))?;
        let info = d.info().unwrap();
        let ch = match info.pixel_format {
            jpeg_decoder::PixelFormat::L8 => 1,
            jpeg_decoder::PixelFormat::L16 => 2,
            jpeg_decoder::PixelFormat::RGB24 => 3,
            jpeg_decoder::PixelFormat::CMYK32 => 4,
        };
        let get = |i: usize| -> (u8, u8, u8, u8) {
            match ch {
                1 => (px[i], px[i], px[i], 255),
                2 => (px[i * 2], px[i * 2], px[i * 2], 255),
                3 => (px[i * 3], px[i * 3 + 1], px[i * 3 + 2], 255),
                _ => {
                    let (c, m, y, k) = (px[i * 4] as u32, px[i * 4 + 1] as u32, px[i * 4 + 2] as u32, px[i * 4 + 3] as u32);
                    ((c * k / 255) as u8, (m * k / 255) as u8, (y * k / 255) as u8, 255)
                }
            }
        };
        return Ok(resample(sw as u32, sh as u32, tw, th, get));
    }
    if b.starts_with(b"\x89PNG") {
        let mut dec = png::Decoder::new(std::io::Cursor::new(b));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut r = dec.read_info().map_err(|e| format!("PNG: {e}"))?;
        let (w, h) = (r.info().width, r.info().height);
        if w as u64 * h as u64 > MAX_PIXELS {
            return Err("gambar terlalu besar".into());
        }
        let mut buf = vec![0; r.output_buffer_size().ok_or("PNG terlalu besar")?];
        let fi = r.next_frame(&mut buf).map_err(|e| format!("PNG: {e}"))?;
        let ch = match fi.color_type {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            _ => 4,
        };
        let stride = fi.line_size;
        let (tw, th) = target(w, h, max_w, aw, ah);
        let get = |i: usize| {
            let (x, y) = (i % w as usize, i / w as usize);
            let o = y * stride + x * ch;
            match ch {
                1 => (buf[o], buf[o], buf[o], 255),
                2 => (buf[o], buf[o], buf[o], buf[o + 1]),
                3 => (buf[o], buf[o + 1], buf[o + 2], 255),
                _ => (buf[o], buf[o + 1], buf[o + 2], buf[o + 3]),
            }
        };
        return Ok(resample(w, h, tw, th, get));
    }
    if b.starts_with(b"GIF8") {
        let mut o = gif::DecodeOptions::new();
        o.set_color_output(gif::ColorOutput::RGBA);
        let mut d = o.read_info(std::io::Cursor::new(b)).map_err(|e| format!("GIF: {e}"))?;
        let (w, h) = (d.width() as u32, d.height() as u32);
        if w as u64 * h as u64 > MAX_PIXELS {
            return Err("gambar terlalu besar".into());
        }
        let f = d.read_next_frame().map_err(|e| format!("GIF: {e}"))?.ok_or("GIF kosong")?;
        // Tempel bingkai pertama pada kanvas putih seukuran layar logis GIF.
        let mut canvas = vec![255u8; (w * h * 4) as usize];
        for yy in 0..f.height as u32 {
            for xx in 0..f.width as u32 {
                let (cx, cy) = (xx + f.left as u32, yy + f.top as u32);
                if cx < w && cy < h {
                    let s = ((yy * f.width as u32 + xx) * 4) as usize;
                    let dd = ((cy * w + cx) * 4) as usize;
                    canvas[dd..dd + 4].copy_from_slice(&f.buffer[s..s + 4]);
                }
            }
        }
        let (tw, th) = target(w, h, max_w, aw, ah);
        return Ok(resample(w, h, tw, th, |i| (canvas[i * 4], canvas[i * 4 + 1], canvas[i * 4 + 2], canvas[i * 4 + 3])));
    }
    if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        let mut d = image_webp::WebPDecoder::new(std::io::Cursor::new(b)).map_err(|e| format!("WebP: {e}"))?;
        let (w, h) = d.dimensions();
        if w as u64 * h as u64 > MAX_PIXELS {
            return Err("gambar terlalu besar".into());
        }
        let mut buf = vec![0u8; d.output_buffer_size().ok_or("WebP terlalu besar")?];
        d.read_image(&mut buf).map_err(|e| format!("WebP: {e}"))?;
        let ch = if d.has_alpha() { 4 } else { 3 };
        let (tw, th) = target(w, h, max_w, aw, ah);
        return Ok(resample(w, h, tw, th, |i| {
            let o = i * ch;
            (buf[o], buf[o + 1], buf[o + 2], if ch == 4 { buf[o + 3] } else { 255 })
        }));
    }
    Err("format gambar tidak didukung (SVG/AVIF)".into())
}

/// Perkecil (rata-rata kotak) atau perbesar (tetangga terdekat) ke tw x th, alfa dicampur dengan putih.
fn resample(sw: u32, sh: u32, tw: u32, th: u32, get: impl Fn(usize) -> (u8, u8, u8, u8)) -> Image {
    let (tw, th) = (tw.max(1), th.max(1));
    let mut px = Vec::with_capacity((tw * th) as usize);
    for ty in 0..th {
        let y0 = (ty as u64 * sh as u64 / th as u64) as u32;
        let y1 = (((ty + 1) as u64 * sh as u64 / th as u64) as u32).max(y0 + 1).min(sh);
        for tx in 0..tw {
            let x0 = (tx as u64 * sw as u64 / tw as u64) as u32;
            let x1 = (((tx + 1) as u64 * sw as u64 / tw as u64) as u32).max(x0 + 1).min(sw);
            // Batasi jumlah sampel per piksel agar tetap cepat di CPU lambat.
            let (stepx, stepy) = (((x1 - x0) / 4).max(1), ((y1 - y0) / 4).max(1));
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            let mut y = y0;
            while y < y1 {
                let mut x = x0;
                while x < x1 {
                    let (pr, pg, pb, pa) = get((y * sw + x) as usize);
                    let a = pa as u32;
                    r += (pr as u32 * a + 255 * (255 - a)) / 255;
                    g += (pg as u32 * a + 255 * (255 - a)) / 255;
                    b += (pb as u32 * a + 255 * (255 - a)) / 255;
                    n += 1;
                    x += stepx;
                }
                y += stepy;
            }
            let n = n.max(1);
            px.push(rgb565((r / n) as u8, (g / n) as u8, (b / n) as u8));
        }
    }
    Image { w: tw, h: th, px }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64() {
        assert_eq!(data_url("data:text/plain;base64,aGVsbG8=").unwrap(), b"hello");
        assert_eq!(data_url("data:x;base64,++//").unwrap(), [0xfb, 0xef, 0xff]);
        assert!(data_url("data:text/plain,hello").is_err());
    }

    #[test]
    fn ukuran_atribut_dibatasi() {
        let (w, h) = target(1, 1000, 800, Some(800), None);
        assert!(w as u64 * h as u64 <= MAX_PIXELS);
        let (w, h) = target(10, 10, 800, Some(1), Some(u32::MAX));
        assert!(w as u64 * h as u64 <= MAX_PIXELS);
    }
}
