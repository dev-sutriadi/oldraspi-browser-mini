//! Framebuffer CPU (0xRRGGBB per piksel) dan pengiriman ke server X untuk kedalaman 16, 24, dan 32 bpp.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

pub struct Fb {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    /// Area potong aktif: x0, y0, x1, y1 (eksklusif).
    clip: (i32, i32, i32, i32),
}

/// Gambar terdekode, disimpan sebagai RGB565 agar hemat memori (2 byte per piksel).
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u16>,
}

impl Image {
    pub fn bytes(&self) -> usize {
        self.px.len() * 2
    }
}

#[inline]
pub fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (b as u16 >> 3)
}

#[inline]
fn from565(p: u16) -> u32 {
    let r = ((p >> 11) & 31) as u32;
    let g = ((p >> 5) & 63) as u32;
    let b = (p & 31) as u32;
    ((r << 3 | r >> 2) << 16) | ((g << 2 | g >> 4) << 8) | (b << 3 | b >> 2)
}

impl Fb {
    pub fn new(w: i32, h: i32) -> Fb {
        Fb { w, h, px: vec![0xffffff; (w.max(1) * h.max(1)) as usize], clip: (0, 0, w, h) }
    }
    pub fn set_clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.clip = (x.max(0), y.max(0), (x + w).min(self.w), (y + h).min(self.h));
    }
    pub fn clip(&self) -> (i32, i32, i32, i32) {
        self.clip
    }
    pub fn no_clip(&mut self) {
        self.clip = (0, 0, self.w, self.h);
    }
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let (x0, x1) = (x.max(self.clip.0), (x + w).min(self.clip.2));
        let (y0, y1) = (y.max(self.clip.1), (y + h).min(self.clip.3));
        if x0 >= x1 {
            return;
        }
        for yy in y0..y1 {
            let r = (yy * self.w) as usize;
            self.px[r + x0 as usize..r + x1 as usize].fill(c);
        }
    }
    /// Bingkai 1 piksel.
    pub fn frame(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        self.rect(x, y, w, 1, c);
        self.rect(x, y + h - 1, w, 1, c);
        self.rect(x, y, 1, h, c);
        self.rect(x + w - 1, y, 1, h, c);
    }
    #[inline]
    pub fn blend(&mut self, x: i32, y: i32, a: u8, c: u32) {
        if a == 0 || x < self.clip.0 || y < self.clip.1 || x >= self.clip.2 || y >= self.clip.3 {
            return;
        }
        let d = &mut self.px[(y * self.w + x) as usize];
        if a == 255 {
            *d = c;
            return;
        }
        let a = a as u32;
        let mix = |s: u32, t: u32| (s * a + t * (255 - a)) / 255;
        let r = mix(c >> 16 & 255, *d >> 16 & 255);
        let g = mix(c >> 8 & 255, *d >> 8 & 255);
        let b = mix(c & 255, *d & 255);
        *d = r << 16 | g << 8 | b;
    }
    /// Salin gambar ke (x, y), diskalakan ke dw x dh (tetangga terdekat) bila ukurannya berbeda.
    pub fn blit(&mut self, img: &Image, x: i32, y: i32, dw: i32, dh: i32) {
        if img.w == 0 || img.h == 0 || dw <= 0 || dh <= 0 {
            return;
        }
        let (x0, x1) = (x.max(self.clip.0), (x + dw).min(self.clip.2));
        let (y0, y1) = (y.max(self.clip.1), (y + dh).min(self.clip.3));
        for yy in y0..y1 {
            let sy = ((yy - y) as u64 * img.h as u64 / dh as u64) as usize;
            let srow = &img.px[sy * img.w as usize..(sy + 1) * img.w as usize];
            let drow = (yy * self.w) as usize;
            for xx in x0..x1 {
                let sx = ((xx - x) as u64 * img.w as u64 / dw as u64) as usize;
                self.px[drow + xx as usize] = from565(srow[sx]);
            }
        }
    }
}

/// Mengubah framebuffer 0xRRGGBB ke format piksel server X dan hanya mengirim baris yang berubah.
pub struct Presenter {
    bpp: u8,
    depth: u8,
    big_endian: bool,
    shifts: [(u32, u32); 3], // (geser, jumlah bit) untuk merah, hijau, biru
    maxreq: usize,
    prev: Vec<u32>,
    prev_w: i32,
}

fn mask_info(m: u32) -> (u32, u32) {
    if m == 0 {
        return (0, 0);
    }
    (m.trailing_zeros(), (m >> m.trailing_zeros()).trailing_ones())
}

impl Presenter {
    pub fn new(conn: &impl Connection, screen: &Screen) -> Result<Presenter, String> {
        let depth = screen.root_depth;
        let setup = conn.setup();
        let bpp = setup
            .pixmap_formats
            .iter()
            .find(|f| f.depth == depth)
            .map(|f| f.bits_per_pixel)
            .ok_or("format piksel tidak ditemukan")?;
        let vis = screen
            .allowed_depths
            .iter()
            .flat_map(|d| d.visuals.iter())
            .find(|v| v.visual_id == screen.root_visual)
            .ok_or("visual tidak ditemukan")?;
        if !matches!(bpp, 16 | 24 | 32) {
            return Err(format!("kedalaman layar {bpp} bpp belum didukung (butuh 16, 24, atau 32)"));
        }
        Ok(Presenter {
            bpp,
            depth,
            big_endian: setup.image_byte_order == ImageOrder::MSB_FIRST,
            shifts: [mask_info(vis.red_mask), mask_info(vis.green_mask), mask_info(vis.blue_mask)],
            maxreq: conn.maximum_request_bytes(),
            prev: Vec::new(),
            prev_w: 0,
        })
    }

    #[inline]
    fn conv(&self, p: u32) -> u32 {
        let ch = |v: u32, (sh, bits): (u32, u32)| if bits == 0 { 0 } else { (v >> (8 - bits.min(8))) << sh };
        ch(p >> 16 & 255, self.shifts[0]) | ch(p >> 8 & 255, self.shifts[1]) | ch(p & 255, self.shifts[2])
    }

    pub fn invalidate(&mut self) {
        self.prev.clear();
    }

    pub fn present(&mut self, conn: &impl Connection, win: Window, gc: Gcontext, fb: &Fb) -> Result<(), Box<dyn std::error::Error>> {
        let w = fb.w as usize;
        let full = self.prev.len() != fb.px.len() || self.prev_w != fb.w;
        let bytes_pp = (self.bpp / 8) as usize;
        let rowb = (w * bytes_pp).div_ceil(4) * 4;
        let max_rows = (self.maxreq.saturating_sub(64) / rowb).max(1);
        let mut y = 0usize;
        let h = fb.h as usize;
        while y < h {
            let changed = |yy: usize| full || fb.px[yy * w..(yy + 1) * w] != self.prev[yy * w..(yy + 1) * w];
            if !changed(y) {
                y += 1;
                continue;
            }
            let mut n = 1;
            while y + n < h && n < max_rows && changed(y + n) {
                n += 1;
            }
            let mut data = Vec::with_capacity(n * rowb);
            for yy in y..y + n {
                let start = data.len();
                for &p in &fb.px[yy * w..(yy + 1) * w] {
                    let v = self.conv(p);
                    match (bytes_pp, self.big_endian) {
                        (2, false) => data.extend_from_slice(&(v as u16).to_le_bytes()),
                        (2, true) => data.extend_from_slice(&(v as u16).to_be_bytes()),
                        (3, false) => data.extend_from_slice(&v.to_le_bytes()[..3]),
                        (3, true) => data.extend_from_slice(&v.to_be_bytes()[1..]),
                        (_, false) => data.extend_from_slice(&v.to_le_bytes()),
                        (_, true) => data.extend_from_slice(&v.to_be_bytes()),
                    }
                }
                data.resize(start + rowb, 0);
            }
            conn.put_image(ImageFormat::Z_PIXMAP, win, gc, fb.w as u16, n as u16, 0, y as i16, 0, self.depth, &data)?;
            y += n;
        }
        conn.flush()?;
        self.prev.clear();
        self.prev.extend_from_slice(&fb.px);
        self.prev_w = fb.w;
        Ok(())
    }
}
