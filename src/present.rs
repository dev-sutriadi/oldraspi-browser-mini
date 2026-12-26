//! Mengirim kanvas ke server X.

use crate::gfx::Fb;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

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

    /// Ubah sebaris piksel ke format server. RGB565 (layar Pi) dan XRGB8888 punya jalur cepat.
    fn convert(&self, src: &[u32], dst: &mut [u8]) {
        match (self.bpp, self.big_endian, self.shifts) {
            (16, false, [(11, 5), (5, 6), (0, 5)]) => {
                for (d, &p) in dst.chunks_exact_mut(2).zip(src) {
                    let v = (p >> 8 & 0xf800) | (p >> 5 & 0x07e0) | (p >> 3 & 0x001f);
                    d.copy_from_slice(&(v as u16).to_le_bytes());
                }
            }
            (32, false, [(16, 8), (8, 8), (0, 8)]) => {
                for (d, &p) in dst.chunks_exact_mut(4).zip(src) {
                    d.copy_from_slice(&p.to_le_bytes());
                }
            }
            _ => {
                let bytes_pp = (self.bpp / 8) as usize;
                for (d, &p) in dst.chunks_exact_mut(bytes_pp).zip(src) {
                    let v = self.conv(p);
                    if self.big_endian {
                        d.copy_from_slice(&v.to_be_bytes()[4 - bytes_pp..]);
                    } else {
                        d.copy_from_slice(&v.to_le_bytes()[..bytes_pp]);
                    }
                }
            }
        }
    }

    pub fn invalidate(&mut self) {
        self.prev.clear();
    }

    /// Halaman digulir `dy` piksel di dalam kotak (x, y, w, h): server X menggeser piksel yang sudah tampil,
    /// sehingga `present` cukup mengirim bagian yang baru. Salinan `prev` digeser sama persis, jadi perbandingan
    /// di `present` tetap benar walau ada menu atau bilah di atas halaman.
    #[allow(clippy::too_many_arguments)]
    pub fn scroll(&mut self, conn: &impl Connection, win: Window, gc: Gcontext, x: i32, y: i32, w: i32, h: i32, dy: i32) -> Result<(), Box<dyn std::error::Error>> {
        let pw = self.prev_w;
        if self.prev.is_empty() || dy == 0 || dy.abs() >= h || x < 0 || y < 0 || w <= 0 || x + w > pw || (y + h) * pw > self.prev.len() as i32 {
            return Ok(());
        }
        let n = h - dy.abs();
        let (from, to) = if dy > 0 { (y + dy, y) } else { (y, y - dy) };
        conn.copy_area(win, win, gc, x as i16, from as i16, x as i16, to as i16, w as u16, n as u16)?;
        for i in 0..n {
            // Urutan baris dipilih supaya sumber tidak tertimpa sebelum disalin.
            let r = if dy > 0 { i } else { n - 1 - i };
            let s = ((from + r) * pw + x) as usize;
            self.prev.copy_within(s..s + w as usize, ((to + r) * pw + x) as usize);
        }
        Ok(())
    }

    pub fn present(&mut self, conn: &impl Connection, win: Window, gc: Gcontext, fb: &Fb) -> Result<(), Box<dyn std::error::Error>> {
        let w = fb.w as usize;
        let h = fb.h as usize;
        let full = self.prev.len() != fb.px.len() || self.prev_w != fb.w;
        let bytes_pp = (self.bpp / 8) as usize;
        // Rentang kolom yang berubah di satu baris.
        let span = |y: usize| -> Option<(usize, usize)> {
            if full {
                return Some((0, w));
            }
            let (a, b) = (&fb.px[y * w..(y + 1) * w], &self.prev[y * w..(y + 1) * w]);
            if a == b {
                return None;
            }
            let x0 = a.iter().zip(b).position(|(p, q)| p != q)?;
            let x1 = a.iter().zip(b).rposition(|(p, q)| p != q)? + 1;
            Some((x0, x1))
        };
        let mut y = 0usize;
        while y < h {
            let Some((mut x0, mut x1)) = span(y) else {
                y += 1;
                continue;
            };
            let mut n = 1;
            let mut used = x1 - x0;
            while y + n < h {
                let Some((a, b)) = span(y + n) else { break };
                let (l, r) = (x0.min(a), x1.max(b));
                // Gabungkan selama kotaknya tidak jauh lebih besar dari bagian yang benar-benar berubah.
                let size = (r - l) * (n + 1);
                if size > 2 * (used + b - a) + 4096 || ((r - l) * bytes_pp + 4) * (n + 1) + 64 > self.maxreq {
                    break;
                }
                (x0, x1, used, n) = (l, r, used + b - a, n + 1);
            }
            let rowb = ((x1 - x0) * bytes_pp).div_ceil(4) * 4;
            let mut data = vec![0u8; n * rowb];
            for (i, row) in data.chunks_exact_mut(rowb).enumerate() {
                let s = (y + i) * w;
                self.convert(&fb.px[s + x0..s + x1], row);
            }
            conn.put_image(ImageFormat::Z_PIXMAP, win, gc, (x1 - x0) as u16, n as u16, x0 as i16, y as i16, 0, self.depth, &data)?;
            y += n;
        }
        conn.flush()?;
        self.prev.clear();
        self.prev.extend_from_slice(&fb.px);
        self.prev_w = fb.w;
        Ok(())
    }
}
