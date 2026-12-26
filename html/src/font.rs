//! Font DejaVu dibaca saat jalan (ab_glyph). Glif diurai dan dirasterisasi hanya saat pertama dipakai.

use crate::gfx::Fb;
use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Face {
    #[default]
    Regular = 0,
    Bold = 1,
    Italic = 2,
    BoldItalic = 3,
    Mono = 4,
    MonoBold = 5,
}

impl Face {
    pub fn pick(bold: bool, italic: bool, mono: bool) -> Face {
        match (mono, bold, italic) {
            (true, true, _) => Face::MonoBold,
            (true, false, _) => Face::Mono,
            (false, true, true) => Face::BoldItalic,
            (false, true, false) => Face::Bold,
            (false, false, true) => Face::Italic,
            _ => Face::Regular,
        }
    }
}

const FILES: [&str; 6] = [
    "DejaVuSans.ttf",
    "DejaVuSans-Bold.ttf",
    "DejaVuSans-Oblique.ttf",
    "DejaVuSans-BoldOblique.ttf",
    "DejaVuSansMono.ttf",
    "DejaVuSansMono-Bold.ttf",
];

const DIRS: [&str; 5] = [
    "/usr/share/fonts/dejavu",
    "/usr/share/fonts/truetype/dejavu",
    "/usr/share/fonts/TTF",
    "/usr/share/fonts/dejavu-sans-fonts",
    "/usr/local/share/fonts",
];

struct Glyph {
    adv: i32,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    cov: Vec<u8>,
}

pub struct Fonts {
    faces: [Option<Option<FontVec>>; 6],
    dir: Option<String>,
    cache: HashMap<(char, u16, Face), Glyph>,
}

impl Fonts {
    pub fn new() -> Result<Fonts, String> {
        let mut dirs: Vec<String> = Vec::new();
        dirs.extend(["RUZTPI_FONT_DIR", "RBROWSE_FONT_DIR"].iter().filter_map(|v| std::env::var(v).ok()));
        dirs.extend(DIRS.iter().map(|s| s.to_string()));
        let dir = dirs.into_iter().find(|d| std::path::Path::new(d).join(FILES[0]).exists());
        let mut f = Fonts { faces: Default::default(), dir, cache: HashMap::new() };
        if f.face(Face::Regular).is_none() {
            return Err("font DejaVu Sans tidak ditemukan (Alpine: apk add font-dejavu; Debian: apt install fonts-dejavu-core)".into());
        }
        Ok(f)
    }

    fn face(&mut self, face: Face) -> Option<&FontVec> {
        let i = face as usize;
        if self.faces[i].is_none() {
            let loaded = self
                .dir
                .as_ref()
                .and_then(|d| std::fs::read(std::path::Path::new(d).join(FILES[i])).ok())
                .and_then(|b| FontVec::try_from_vec(b).ok());
            self.faces[i] = Some(loaded);
        }
        self.faces[i].as_ref().unwrap().as_ref()
    }

    /// Wajah yang benar-benar tersedia (jatuh ke Regular bila berkas tidak ada).
    fn avail(&mut self, face: Face) -> Face {
        if self.face(face).is_some() {
            return face;
        }
        match face {
            Face::MonoBold if self.face(Face::Mono).is_some() => Face::Mono,
            Face::BoldItalic if self.face(Face::Bold).is_some() => Face::Bold,
            _ => Face::Regular,
        }
    }

    /// (ascent, descent positif, tinggi baris) dalam piksel.
    pub fn metrics(&mut self, size: u16, face: Face) -> (i32, i32, i32) {
        let face = self.avail(face);
        let f = self.face(face).unwrap().as_scaled(PxScale::from(size as f32));
        let asc = f.ascent().ceil() as i32;
        let desc = (-f.descent()).ceil() as i32;
        let lh = ((asc + desc) as f32 * 1.12).ceil() as i32;
        (asc, desc, lh)
    }

    fn glyph(&mut self, ch: char, size: u16, face: Face) -> &Glyph {
        let face = self.avail(face);
        if !self.cache.contains_key(&(ch, size, face)) {
            if self.cache.len() > 6000 {
                self.cache.clear();
            }
            let mut use_face = face;
            if self.face(face).unwrap().glyph_id(ch).0 == 0 && face != Face::Regular {
                use_face = Face::Regular;
            }
            let font = self.face(use_face).unwrap();
            let scale = PxScale::from(size as f32);
            let sf = font.as_scaled(scale);
            let gid = font.glyph_id(ch);
            let adv = sf.h_advance(gid).round() as i32;
            let g = gid.with_scale(scale);
            let glyph = match font.outline_glyph(g) {
                Some(og) => {
                    let b = og.px_bounds();
                    let (w, h) = (b.width() as u32, b.height() as u32);
                    let mut cov = vec![0u8; (w * h) as usize];
                    og.draw(|x, y, c| {
                        if x < w && y < h {
                            cov[(y * w + x) as usize] = (c.min(1.0) * 255.0) as u8;
                        }
                    });
                    Glyph { adv, x: b.min.x as i32, y: b.min.y as i32, w, h, cov }
                }
                None => Glyph { adv, x: 0, y: 0, w: 0, h: 0, cov: Vec::new() },
            };
            self.cache.insert((ch, size, face), glyph);
        }
        &self.cache[&(ch, size, face)]
    }

    pub fn char_w(&mut self, ch: char, size: u16, face: Face) -> i32 {
        if ch == '\t' {
            return self.glyph(' ', size, face).adv * 4;
        }
        self.glyph(ch, size, face).adv
    }

    pub fn width(&mut self, s: &str, size: u16, face: Face) -> i32 {
        s.chars().map(|c| self.char_w(c, size, face)).sum()
    }

    /// Gambar teks dengan garis dasar `base`. Berhenti bila melewati `maxw`. Mengembalikan lebar terpakai.
    pub fn draw(&mut self, fb: &mut Fb, x: i32, base: i32, s: &str, size: u16, face: Face, color: u32, maxw: i32) -> i32 {
        let mut pen = 0;
        for ch in s.chars() {
            let ch = if ch == '\t' { ' ' } else { ch };
            let g = self.glyph(ch, size, face);
            if pen + g.adv > maxw {
                break;
            }
            let gx = x + pen + g.x;
            let gy = base + g.y;
            for row in 0..g.h as i32 {
                for col in 0..g.w as i32 {
                    fb.blend(gx + col, gy + row, g.cov[(row * g.w as i32 + col) as usize], color);
                }
            }
            pen += g.adv;
        }
        pen
    }
}
