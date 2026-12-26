//! Menggambar halaman yang sudah ditata ke kanvas.

use crate::dom::{Control, CtrlKind, LINK, NONE};
use crate::font::{Face, Fonts};
use crate::gfx::{Fb, Image};
use crate::layout::{Item, Layout};

const C_FG: u32 = 0x202020;
const C_FOCUS: u32 = 0x296931;

pub struct Paint<'a> {
    pub lay: &'a Layout,
    pub ctrls: &'a [Control],
    /// Gambar terdekode untuk tiap indeks gambar, bila sudah ada.
    pub images: &'a dyn Fn(u32) -> Option<&'a Image>,
    /// Kontrol yang sedang diisi.
    pub focus: Option<u32>,
    /// Potongan teks yang disorot (hasil pencarian).
    pub mark: Option<usize>,
}

/// Gambar bagian halaman mulai baris `scroll` ke kotak (x0, y0, w, h) di kanvas.
#[allow(clippy::too_many_arguments)]
pub fn paint(fb: &mut Fb, f: &mut Fonts, p: &Paint, x0: i32, y0: i32, w: i32, h: i32, scroll: i32) {
    fb.set_clip_save(x0, y0, w, h, |fb| {
        fb.rect(x0, y0, w, h, p.lay.page_bg);
        let (v0, v1) = (scroll, scroll + h);
        let dy = y0 - scroll;
        for (idx, it) in p.lay.items.iter().enumerate() {
            let (a, b) = it.vspan();
            if b < v0 || a > v1 {
                continue;
            }
            match it {
                Item::Rect { x, y, w, h, color } => fb.rect(x + x0, y + dy, *w, *h, *color),
                Item::Text { x, y, base, w, h, text, size, face, color, deco, .. } => {
                    let x = &(x + x0);
                    if p.mark == Some(idx) {
                        fb.rect(*x - 1, y + dy, w + 2, *h, 0xffe060);
                    }
                    f.draw(fb, *x, base + dy, text, *size, *face, *color, i32::MAX / 2);
                    if deco & 1 != 0 {
                        fb.rect(*x, base + dy + 2, *w, 1, *color);
                    }
                    if deco & 2 != 0 {
                        fb.rect(*x, base + dy - (*size as i32) / 3, *w, 1, *color);
                    }
                }
                Item::Img { x, y, w, h, img, link, alt } => {
                    let x = &(x + x0);
                    match (p.images)(*img) {
                        Some(im) => fb.blit(im, *x, y + dy, *w, *h),
                        None => {
                            fb.rect(*x, y + dy, *w, *h, 0xf0f0ec);
                            fb.frame(*x, y + dy, *w, *h, 0xc8c8c0);
                            if !alt.is_empty() && *h >= 14 {
                                f.draw(fb, x + 4, y + dy + 14.min(*h - 2), alt, 11, Face::Italic, 0x808080, w - 6);
                            }
                        }
                    }
                    if *link != NONE {
                        fb.rect(*x, y + dy + h - 1, *w, 1, LINK);
                    }
                }
                Item::Ctrl { x, y, w, h, ctrl } => draw_ctrl(fb, f, &p.ctrls[*ctrl as usize], x + x0, y + dy, *w, *h, p.focus == Some(*ctrl)),
            }
        }
    });
}

fn draw_ctrl(fb: &mut Fb, f: &mut Fonts, c: &Control, x: i32, y: i32, w: i32, h: i32, focus: bool) {
    let size = ((h - 8) as f32 / 1.2).clamp(10.0, 16.0) as u16;
    let base = y + (h + size as i32) / 2 - 2;
    match &c.kind {
        CtrlKind::Text { pw } => {
            fb.rect(x, y, w, h, 0xffffff);
            fb.frame(x, y, w, h, if focus { C_FOCUS } else { 0x999999 });
            let shown: String = if *pw { "•".repeat(c.value.chars().count()) } else { c.value.clone() };
            let cur_b = if *pw { c.value[..c.cursor.min(c.value.len())].chars().count() * "•".len() } else { c.cursor.min(c.value.len()) };
            let cw = f.width(&shown[..cur_b.min(shown.len())], size, Face::Regular);
            let off = (cw - (w - 10)).max(0);
            fb.set_clip_save(x + 2, y + 1, w - 4, h - 2, |fb| {
                if shown.is_empty() && !focus {
                    f.draw(fb, x + 5, base, &c.placeholder, size, Face::Italic, 0x999999, w - 8);
                } else {
                    f.draw(fb, x + 5 - off, base, &shown, size, Face::Regular, C_FG, i32::MAX / 2);
                }
                if focus {
                    fb.rect(x + 5 + cw - off, y + 3, 1, h - 6, C_FG);
                }
            });
        }
        CtrlKind::Area => {
            fb.rect(x, y, w, h, 0xffffff);
            fb.frame(x, y, w, h, if focus { C_FOCUS } else { 0x999999 });
            let (a, d, _) = f.metrics(size, Face::Regular);
            let lh = a + d + 2;
            let cur = c.cursor.min(c.value.len());
            let cur_line = c.value[..cur].matches('\n').count() as i32;
            let rows = ((h - 6) / lh).max(1);
            let first = (cur_line - rows + 1).max(0);
            fb.set_clip_save(x + 2, y + 1, w - 4, h - 2, |fb| {
                if c.value.is_empty() && !focus {
                    f.draw(fb, x + 5, y + 4 + a, &c.placeholder, size, Face::Italic, 0x999999, w - 8);
                }
                let mut start = 0;
                for (i, line) in c.value.split('\n').enumerate() {
                    let i = i as i32;
                    let ly = y + 4 + (i - first) * lh;
                    if i >= first && i < first + rows {
                        f.draw(fb, x + 5, ly + a, line, size, Face::Regular, C_FG, w - 8);
                        if focus && i == cur_line {
                            let cw = f.width(&c.value[start..cur], size, Face::Regular);
                            fb.rect(x + 5 + cw, ly, 1, a + d, C_FG);
                        }
                    }
                    start += line.len() + 1;
                }
            });
        }
        CtrlKind::Check | CtrlKind::Radio => {
            fb.rect(x, y, w, h, 0xffffff);
            fb.frame(x, y, w, h, if focus { C_FOCUS } else { 0x777777 });
            if c.checked {
                if c.kind == CtrlKind::Radio {
                    fb.rect(x + 4, y + 4, w - 8, h - 8, 0x303030);
                } else {
                    f.draw(fb, x + 1, y + h - 2, "✓", 13, Face::Bold, 0x202020, w);
                }
            }
        }
        CtrlKind::Submit | CtrlKind::Reset | CtrlKind::Button => {
            fb.rect(x, y, w, h, 0xe8e8e4);
            fb.rect(x, y + h / 2, w, h - h / 2, 0xdcdcd8);
            fb.frame(x, y, w, h, if focus { C_FOCUS } else { 0x8c8c88 });
            let label = if c.kind == CtrlKind::Submit && !c.value.is_empty() && c.placeholder.is_empty() {
                &c.value
            } else if !c.placeholder.is_empty() {
                &c.placeholder
            } else {
                &c.value
            };
            let lw = f.width(label, size, Face::Regular);
            f.draw(fb, x + (w - lw) / 2, base, label, size, Face::Regular, C_FG, w - 4);
        }
        CtrlKind::Select(opts) => {
            fb.rect(x, y, w, h, 0xf6f6f4);
            fb.frame(x, y, w, h, if focus { C_FOCUS } else { 0x8c8c88 });
            if let Some(o) = opts.get(c.sel) {
                f.draw(fb, x + 5, base, &o.1, size, Face::Regular, C_FG, w - 24);
            }
            f.draw(fb, x + w - 16, base, "▾", size, Face::Regular, C_FG, 14);
        }
        CtrlKind::File => {
            f.draw(fb, x + 2, base, "(unggah berkas tidak didukung)", size, Face::Italic, 0x888888, w);
        }
        CtrlKind::Hidden => {}
    }
}

trait ClipSave {
    fn set_clip_save(&mut self, x: i32, y: i32, w: i32, h: i32, draw: impl FnOnce(&mut Fb));
}
impl ClipSave for Fb {
    fn set_clip_save(&mut self, x: i32, y: i32, w: i32, h: i32, draw: impl FnOnce(&mut Fb)) {
        let old = self.clip();
        let (cx0, cy0, cx1, cy1) = old;
        let nx0 = x.max(cx0);
        let ny0 = y.max(cy0);
        let nx1 = (x + w).min(cx1);
        let ny1 = (y + h).min(cy1);
        self.set_clip(nx0, ny0, (nx1 - nx0).max(0), (ny1 - ny0).max(0));
        draw(self);
        self.set_clip(cx0, cy0, cx1 - cx0, cy1 - cy0);
    }
}
