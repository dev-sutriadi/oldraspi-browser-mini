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
