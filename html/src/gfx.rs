//! Framebuffer CPU (0xRRGGBB per piksel) dan pengiriman ke server X untuk kedalaman 16, 24, dan 32 bpp.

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
    /// Bungkus kanvas milik aplikasi (0xRRGGBB, baris demi baris) tanpa menyalin; ambil kembali dengan `into_px`.
    pub fn from_px(w: i32, h: i32, mut px: Vec<u32>) -> Fb {
        let (w, h) = (w.max(0), h.max(0));
        px.resize(w as usize * h as usize, 0xffffff);
        Fb { w, h, px, clip: (0, 0, w, h) }
    }
    pub fn into_px(self) -> Vec<u32> {
        self.px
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
    /// Campurkan mask cakupan sebuah huruf (w x h) di (x, y). Pemotongan dihitung sekali per huruf.
    pub fn glyph(&mut self, x: i32, y: i32, w: i32, h: i32, cov: &[u8], c: u32) {
        let (x0, x1) = (x.max(self.clip.0), (x + w).min(self.clip.2));
        let (y0, y1) = (y.max(self.clip.1), (y + h).min(self.clip.3));
        if x0 >= x1 {
            return;
        }
        let (crb, cg) = (c & 0xff00ff, c & 0x00ff00);
        let n = (x1 - x0) as usize;
        for yy in y0..y1 {
            let s = ((yy - y) * w + x0 - x) as usize;
            let d = (yy * self.w + x0) as usize;
            for (p, &a) in self.px[d..d + n].iter_mut().zip(&cov[s..s + n]) {
                if a == 0 {
                    continue;
                }
                if a == 255 {
                    *p = c;
                    continue;
                }
                // Merah dan biru dicampur sekaligus; pembagi 256 menggantikan 255.
                let a = a as u32 + (a >> 7) as u32;
                let rb = (crb * a + (*p & 0xff00ff) * (256 - a)) >> 8 & 0xff00ff;
                let g = (cg * a + (*p & 0x00ff00) * (256 - a)) >> 8 & 0x00ff00;
                *p = rb | g;
            }
        }
    }
    /// Salin gambar ke (x, y), diskalakan ke dw x dh (tetangga terdekat) bila ukurannya berbeda.
    pub fn blit(&mut self, img: &Image, x: i32, y: i32, dw: i32, dh: i32) {
        if img.w == 0 || img.h == 0 || dw <= 0 || dh <= 0 {
            return;
        }
        let (x0, x1) = (x.max(self.clip.0), (x + dw).min(self.clip.2));
        let (y0, y1) = (y.max(self.clip.1), (y + dh).min(self.clip.3));
        if x0 >= x1 {
            return;
        }
        // Tanpa penskalaan tidak perlu tabel; selain itu pembagian dilakukan sekali per kolom.
        let same = dw == img.w as i32;
        let cols: Vec<u32> = if same { Vec::new() } else { (x0..x1).map(|xx| ((xx - x) as u64 * img.w as u64 / dw as u64) as u32).collect() };
        for yy in y0..y1 {
            let sy = ((yy - y) as u64 * img.h as u64 / dh as u64) as usize;
            let srow = &img.px[sy * img.w as usize..(sy + 1) * img.w as usize];
            let drow = (yy * self.w) as usize;
            let dst = &mut self.px[drow + x0 as usize..drow + x1 as usize];
            if same {
                for (d, &p) in dst.iter_mut().zip(&srow[(x0 - x) as usize..]) {
                    *d = from565(p);
                }
            } else {
                for (d, &sx) in dst.iter_mut().zip(&cols) {
                    *d = from565(srow[sx as usize]);
                }
            }
        }
    }
}
