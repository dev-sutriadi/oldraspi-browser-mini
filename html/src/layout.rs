//! Tata letak sederhana: aliran blok dan baris, daftar, tabel kolom, gambar, dan kontrol formulir.
//! Tanpa float/flex/grid: elemen seperti itu disusun berurutan ke bawah (gaya mode pembaca).

use crate::css::{Align, Display, Ws, Dim, Justify, Len};
use crate::dom::{Control, CtrlKind, Doc, Kind, NONE, Style, BoxStyle};
use crate::font::{Face, Fonts};
use std::collections::HashMap;

pub enum Item {
    Text { x: i32, y: i32, base: i32, w: i32, h: i32, text: String, size: u16, face: Face, color: u32, deco: u8, link: u32 },
    Rect { x: i32, y: i32, w: i32, h: i32, color: u32 },
    Img { x: i32, y: i32, w: i32, h: i32, img: u32, link: u32, alt: String },
    Ctrl { x: i32, y: i32, w: i32, h: i32, ctrl: u32 },
}

impl Item {
    pub fn vspan(&self) -> (i32, i32) {
        match self {
            Item::Text { y, h, .. } | Item::Rect { y, h, .. } | Item::Img { y, h, .. } | Item::Ctrl { y, h, .. } => (*y, *y + *h),
        }
    }
}

#[derive(Clone, Copy)]
pub struct HitBox {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub link: u32,
    pub ctrl: u32,
}

#[derive(Default)]
pub struct Layout {
    pub items: Vec<Item>,
    pub boxes: Vec<HitBox>,
    pub links: Vec<String>,
    /// Node dokumen untuk tiap tautan (untuk peristiwa klik JavaScript).
    pub link_nodes: Vec<u32>,
    pub anchors: HashMap<String, i32>,
    pub height: i32,
    pub page_bg: u32,
}

/// Ukuran gambar yang sudah diketahui (dari atribut atau hasil dekode), per indeks gambar.
pub struct ImgInfo {
    pub size: Option<(u32, u32)>,
    pub show: bool,
}

enum FragKind {
    Text { text: String, size: u16, face: Face, color: u32, deco: u8 },
    Img { img: u32, alt: String },
    Ctrl(u32),
}

struct Frag {
    x: i32,
    w: i32,
    h: i32,
    asc: i32,
    desc: i32,
    lh: i32,
    link: u32,
    kind: FragKind,
}

struct L<'a> {
    doc: &'a Doc,
    ctrls: &'a [Control],
    imgs: &'a [ImgInfo],
    f: &'a mut Fonts,
    out: Layout,
    y: i32,
    margin: i32,
    line: Vec<Frag>,
    line_w: i32,
    lx: i32,
    lwidth: i32,
    align: Align,
    space: bool,
    /// Jarak horizontal elemen inline yang belum dipakai.
    lead: i32,
    /// Node berikutnya adalah butir flex: disusun sebagai blok.
    item: bool,
    /// Kotak latar blok yang terakhir selesai (untuk meregangkan butir flex).
    last_bg: Option<usize>,
    link: u32,
    marker: Option<(String, Style)>,
    zoom: f32,
    reader: bool,
}

/// Kotak horizontal blok: geser dari tepi kiri wadah, lebar kotak, dan padding.
struct HBox {
    x: i32,
    w: i32,
    pl: i32,
    pr: i32,
}

/// Latar dan lebar kolom teks mode baca.
const READER_BG: u32 = 0xfffdf5;
const READER_COLS: i32 = 660;

pub fn layout(doc: &Doc, ctrls: &[Control], imgs: &[ImgInfo], f: &mut Fonts, width: i32, zoom: f32, reader: bool) -> Layout {
    // Mode baca: hanya isi utama, dalam satu kolom di tengah.
    let pad = if reader { ((width - READER_COLS) / 2).max(12) } else { 8 };
    let mut l = L {
        doc,
        ctrls,
        imgs,
        f,
        out: Layout { page_bg: 0xffffff, ..Default::default() },
        y: pad,
        margin: 0,
        line: Vec::new(),
        line_w: 0,
        lx: pad,
        lwidth: width - 2 * pad,
        align: Align::Left,
        space: false,
        lead: 0,
        item: false,
        last_bg: None,
        link: NONE,
        marker: None,
        zoom,
        reader,
    };
    if reader && doc.body != NONE {
        l.out.page_bg = READER_BG;
        let root = doc.main_content();
        if doc.title.len() > 1 {
            let mut st = doc.styles[root as usize].clone();
            st.size = 22.0;
            st.bold = true;
            st.color = 0x1f5a2a;
            st.ws = Ws::Normal;
            l.text(&doc.title, &st);
            l.flush(false);
            l.out.items.push(Item::Rect { x: pad, y: l.y + 4, w: width - 2 * pad, h: 1, color: 0x73866b });
            l.y += 14;
        }
        l.node(root, None);
    } else if doc.body != NONE {
    // Warna latar halaman dari <body> atau <html>.
        let mut b = doc.body;
        loop {
            if let Some(bg) = doc.styles[b as usize].bg {
                l.out.page_bg = bg;
                break;
            }
            let p = doc.nodes[b as usize].parent;
            if p == NONE {
                break;
            }
            b = p;
        }
        let root = doc.body;
        l.body(root, pad);
    }
    l.flush(false);
    l.out.height = l.y + pad + l.margin.min(16);
    l.out
}

impl<'a> L<'a> {
    fn st(&self, n: u32) -> &'a Style {
        &self.doc.styles[n as usize]
    }

    /// Warna teks; mode baca memakai warna seragam agar kontras di latar kertas.
    fn ink(&self, s: &Style) -> u32 {
        if !self.reader {
            s.color
        } else if s.color == crate::dom::LINK {
            s.color
        } else {
            0x1c1c1c
        }
    }

    fn metrics(&mut self, s: &Style) -> (i32, i32, i32, u16, Face) {
        let size = (s.size * self.zoom).round().clamp(8.0, 64.0) as u16;
        let face = Face::pick(s.bold, s.italic, s.mono);
        let (a, d, lh) = self.f.metrics(size, face);
        (a, d, lh, size, face)
    }

    fn body(&mut self, n: u32, pad: i32) {
        let s = self.st(n);
        let width = self.lwidth + 2 * pad;
        let h = self.hbox(s, width, [pad, pad], [0, 0], false);
        let bx = s.bx.as_deref();
        let top = bx.and_then(|b| b.margin[0]).map_or(pad, |d| self.vlen(d, s));
        let pt = bx.and_then(|b| b.padding[0]).map_or(0, |d| self.vlen(d, s));
        self.y = top + pt;
        self.lx = h.x + h.pl;
        self.lwidth = h.w - h.pl - h.pr;
        self.align = s.align;
        match bx.filter(|b| b.flex) {
            Some(b) if !b.column && self.flex_row(n, b, s) => {}
            _ => self.block_children(n, self.lx, self.lwidth),
        }
    }

    /// Panjang CSS dalam piksel; persen terhadap `base`. Auto = None.
    fn len(&self, d: Dim, s: &Style, base: i32) -> Option<i32> {
        let px = match d {
            Dim::Auto => return None,
            Dim::Len(Len::Px(p)) => p * self.zoom,
            Dim::Len(Len::Em(e)) => e * s.size * self.zoom,
            Dim::Len(Len::Rem(r)) => r * 16.0 * self.zoom,
            Dim::Pct(p) => p * base as f32 / 100.0,
        };
        Some(px.clamp(0.0, 4000.0) as i32)
    }

    fn vlen(&self, d: Dim, s: &Style) -> i32 {
        match d {
            Dim::Pct(_) => 0,
            _ => self.len(d, s, 0).unwrap_or(0).min(48),
        }
    }

    /// Kotak horizontal sebuah blok di dalam lebar `avail` (x relatif terhadap self.lx - self.lx = 0 untuk body).
    /// Margin dan padding dibatasi seperenam lebar supaya gaya desktop tidak meremas layar kecil.
    fn hbox(&self, s: &Style, avail: i32, dm: [i32; 2], dp: [i32; 2], item: bool) -> HBox {
        let bx = if self.reader { None } else { s.bx.as_deref() };
        let cap = (avail / 6).max(0);
        let side = |v: Option<Dim>, def: i32| v.map_or(def, |d| self.len(d, s, avail).unwrap_or(0)).min(cap);
        let m = |i: usize| bx.and_then(|b| b.margin[i]);
        let p = |i: usize| bx.and_then(|b| b.padding[i]);
        let (ml, mr) = (side(m(3), dm[0]), side(m(1), dm[1]));
        let (mut pl, mut pr) = (side(p(3), dp[0]), side(p(1), dp[1]));
        let room = (avail - ml - mr).max(20);
        let mut w = room;
        let (al, ar) = (!item && m(3) == Some(Dim::Auto), !item && m(1) == Some(Dim::Auto));
        if let Some(b) = bx {
            if let Some(mw) = b.max_width.and_then(|d| self.len(d, s, avail)) {
                w = w.min(mw.max(40));
            }
            // `width` hanya dipakai untuk memusatkan blok; tanpa float, lebar tetap lain malah merusak.
            if al && ar {
                if let Some(wd) = b.width.and_then(|d| self.len(d, s, avail)) {
                    w = w.min(wd.max(40));
                }
            }
        }
        let off = match (al, ar) {
            (true, true) => (room - w) / 2,
            (true, false) => room - w,
            _ => 0,
        };
        if w - pl - pr < 20 {
            (pl, pr) = (0, 0);
        }
        HBox { x: ml + off, w, pl, pr }
    }

    /// Margin + padding kiri dan kanan tanpa persen (untuk elemen inline dan pengukuran).
    fn sides(&self, s: &Style) -> (i32, i32) {
        let Some(b) = s.bx.as_deref().filter(|_| !self.reader) else { return (0, 0) };
        let one = |v: Option<Dim>| v.and_then(|d| self.len(d, s, 0)).unwrap_or(0).min(48);
        (one(b.margin[3]) + one(b.padding[3]), one(b.margin[1]) + one(b.padding[1]))
    }

    /// Susun anak-anak wadah flex berjajar. False = tidak muat; susun sebagai blok biasa.
    fn flex_row(&mut self, n: u32, b: &BoxStyle, s: &'a Style) -> bool {
        struct It {
            node: u32,
            base: i32,
            min: i32,
            grow: f32,
            auto_left: bool,
        }
        let doc = self.doc;
        let w = self.lwidth;
        let gap = b.col_gap.and_then(|d| self.len(d, s, w)).unwrap_or(0).min(w / 8);
        let rgap = b.row_gap.map_or(0, |d| self.vlen(d, s));
        let mut items = Vec::new();
        for &c in &doc.nodes[n as usize].children {
            let cs = self.st(c);
            if cs.display == Display::None || matches!(&doc.nodes[c as usize].kind, Kind::Text(t) if t.trim().is_empty()) {
                continue;
            }
            if items.len() >= 64 {
                return false;
            }
            let (mn, pf) = self.measure(c, 0);
            let cb = cs.bx.as_deref();
            let min = mn.min(w);
            let set = cb.and_then(|x| x.basis.filter(|d| *d != Dim::Auto).or(x.width)).and_then(|d| self.len(d, cs, w));
            // Sedikit kelonggaran supaya pembulatan tidak membungkus teks yang seharusnya muat.
            let base = set.unwrap_or(pf + 1).min(w);
            items.push(It {
                node: c,
                base,
                min,
                grow: cb.map_or(0.0, |x| x.grow),
                auto_left: cb.is_some_and(|x| x.margin[3] == Some(Dim::Auto)),
            });
        }
        if items.is_empty() {
            return true;
        }
        let mut lines: Vec<(usize, usize)> = Vec::new();
        if b.wrap {
            let (mut start, mut used) = (0, 0);
            for (i, it) in items.iter().enumerate() {
                let need = it.base.max(it.min);
                if i > start && used + gap + need > w {
                    lines.push((start, i));
                    (start, used) = (i, 0);
                }
                used += need + if i > start { gap } else { 0 };
            }
            lines.push((start, items.len()));
        } else {
            if items.iter().map(|i| i.min).sum::<i32>() + gap * (items.len() as i32 - 1) > w {
                return false;
            }
            lines.push((0, items.len()));
        }
        self.flush(false);
        self.y += self.margin;
        self.margin = 0;
        let saved = (self.lx, self.lwidth, self.align);
        for (li, &(a, z)) in lines.iter().enumerate() {
            if li > 0 {
                self.y += rgap;
            }
            let line = &items[a..z];
            let gaps = gap * (line.len() as i32 - 1);
            let mut ws: Vec<i32> = line.iter().map(|i| i.base).collect();
            let grow: f32 = line.iter().map(|i| i.grow).sum();
            let free = w - gaps - ws.iter().sum::<i32>();
            if free > 0 && grow > 0.0 {
                for (x, it) in ws.iter_mut().zip(line) {
                    *x += (free as f32 * it.grow / grow.max(1.0)) as i32;
                }
            }
            for (x, it) in ws.iter_mut().zip(line) {
                *x = (*x).max(it.min).max(1);
            }
            let over = ws.iter().sum::<i32>() + gaps - w;
            if over > 0 {
                let room: i64 = ws.iter().zip(line).map(|(x, i)| (x - i.min).max(0) as i64).sum();
                for (x, it) in ws.iter_mut().zip(line) {
                    let r = (*x - it.min).max(0) as i64;
                    *x -= (over as i64 * r / room.max(1)).min(r) as i32;
                }
            }
            let free = (w - gaps - ws.iter().sum::<i32>()).max(0);
            let autos = line.iter().filter(|i| i.auto_left).count() as i32;
            let count = line.len() as i32;
            let (mut x, between) = match b.justify {
                _ if autos > 0 => (0, 0),
                Justify::Start => (0, 0),
                Justify::Center => (free / 2, 0),
                Justify::End => (free, 0),
                Justify::Between => (0, if count > 1 { free / (count - 1) } else { 0 }),
                Justify::Around => (free / count / 2, free / count),
            };
            x += saved.0;
            let y_line = self.y;
            let mut y_end = y_line;
            let mut bgs = Vec::new();
            for (&iw, it) in ws.iter().zip(line) {
                if it.auto_left {
                    x += free / autos;
                }
                self.y = y_line;
                self.margin = 0;
                self.space = false;
                self.lead = 0;
                (self.lx, self.lwidth, self.align) = (x, iw.max(1), s.align);
                self.last_bg = None;
                self.item = true;
                self.node(it.node, None);
                self.item = false;
                self.flush(false);
                let mb = self.margin;
                if self.st(it.node).bg.is_some() {
                    if let Some(i) = self.last_bg {
                        bgs.push((i, mb));
                    }
                }
                y_end = y_end.max(self.y + mb);
                x += iw + gap + between;
            }
            // Latar butir diregangkan setinggi baris, seperti bawaan flex.
            for (i, mb) in bgs {
                if let Some(Item::Rect { y, h, .. }) = self.out.items.get_mut(i) {
                    *h = (y_end - mb - *y).max(*h);
                }
            }
            self.y = y_end;
            self.margin = 0;
        }
        (self.lx, self.lwidth, self.align) = saved;
        self.space = false;
        true
    }

    /// Tutup baris berjalan dan pindahkan hasilnya ke daftar item.
    fn flush(&mut self, force_empty: bool) {
        // Baris kosong tidak dibuat; penanda daftar menunggu baris berisi pertama.
        if self.line.is_empty() && !force_empty {
            return;
        }
        if self.margin > 0 {
            self.y += self.margin;
            self.margin = 0;
        }
        let (mut asc, mut desc, mut lh) = (0, 0, 0);
        for fr in &self.line {
            asc = asc.max(fr.asc);
            desc = desc.max(fr.desc);
            lh = lh.max(fr.lh);
        }
        if self.line.is_empty() {
            let s = self.marker.as_ref().map(|m| m.1.clone());
            if let Some(s) = s {
                let (a, d, h, ..) = self.metrics(&s);
                (asc, desc, lh) = (a, d, h);
            } else {
                lh = 16;
                asc = 12;
            }
        }
        let line_h = lh.max(asc + desc);
        let base = self.y + (line_h - asc - desc) / 2 + asc;
        let shift = match self.align {
            Align::Left => 0,
            Align::Center => ((self.lwidth - self.line_w) / 2).max(0),
            Align::Right => (self.lwidth - self.line_w).max(0),
        };
        if let Some((m, s)) = self.marker.take() {
            let (a, d, _, size, face) = self.metrics(&s);
            let w = self.f.width(&m, size, face);
            self.out.items.push(Item::Text {
                x: self.lx - w - 6,
                y: base - a,
                base,
                w,
                h: a + d,
                text: m,
                size,
                face,
                color: self.ink(&s),
                deco: 0,
                link: NONE,
            });
        }
        let line = std::mem::take(&mut self.line);
        let mut last_text: Option<usize> = None;
        for fr in line {
            let x = self.lx + shift + fr.x;
            let top = base - fr.asc;
            if fr.link != NONE || matches!(fr.kind, FragKind::Ctrl(_)) {
                let ctrl = if let FragKind::Ctrl(c) = fr.kind { c } else { NONE };
                // Gabungkan kotak tautan yang bersebelahan.
                let merged = match self.out.boxes.last_mut() {
                    Some(b) if ctrl == NONE && b.ctrl == NONE && b.link == fr.link && b.y == top.min(b.y) && b.x + b.w + 12 >= x && b.y + b.h >= top => {
                        b.w = x + fr.w - b.x;
                        true
                    }
                    _ => false,
                };
                if !merged {
                    self.out.boxes.push(HitBox { x, y: top, w: fr.w, h: fr.asc + fr.desc, link: fr.link, ctrl });
                }
            }
            match fr.kind {
                FragKind::Text { text, size, face, color, deco } => {
                    if let Some(i) = last_text {
                        if let Some(Item::Text { x: px, w: pw, text: pt, size: ps, face: pf, color: pc, deco: pd, link: pl, base: pb, .. }) = self.out.items.get_mut(i) {
                            if *ps == size && *pf == face && *pc == color && *pd == deco && *pl == fr.link && *pb == base && x >= *px + *pw && x - (*px + *pw) <= (size as i32 * 2 / 3).max(3) {
                                if x > *px + *pw {
                                    pt.push(' ');
                                }
                                pt.push_str(&text);
                                *pw = x + fr.w - *px;
                                continue;
                            }
                        }
                    }
                    self.out.items.push(Item::Text { x, y: top, base, w: fr.w, h: fr.asc + fr.desc, text, size, face, color, deco, link: fr.link });
                    last_text = Some(self.out.items.len() - 1);
                }
                FragKind::Img { img, alt } => {
                    self.out.items.push(Item::Img { x, y: top, w: fr.w, h: fr.h, img, link: fr.link, alt });
                    last_text = None;
                }
                FragKind::Ctrl(c) => {
                    self.out.items.push(Item::Ctrl { x, y: top, w: fr.w, h: fr.h, ctrl: c });
                    last_text = None;
                }
            }
        }
        self.y += line_h;
        self.line_w = 0;
        self.space = false;
        self.lead = 0;
    }

    fn push_frag(&mut self, mut fr: Frag, space_w: i32) {
        let sp = if self.space && !self.line.is_empty() { space_w } else { 0 };
        if !self.line.is_empty() && self.line_w + sp + self.lead + fr.w > self.lwidth {
            self.flush(false);
            return self.push_frag(fr, 0);
        }
        let sp = if self.line.is_empty() { 0 } else { sp };
        let sp = sp + std::mem::take(&mut self.lead).min((self.lwidth - self.line_w - sp - fr.w).max(0));
        fr.x = self.line_w + sp;
        self.line_w += sp + fr.w;
        self.line.push(fr);
        self.space = false;
    }

    fn text(&mut self, t: &str, s: &Style) {
        let (asc, desc, lh, size, face) = self.metrics(s);
        let sw = self.f.char_w(' ', size, face);
        let color = self.ink(s);
        let mk = |text: String, w: i32| Frag {
            x: 0,
            w,
            h: asc + desc,
            asc,
            desc,
            lh,
            link: NONE,
            kind: FragKind::Text { text, size, face, color, deco: s.deco },
        };
        if s.ws == Ws::Pre {
            for (i, ln) in t.split('\n').enumerate() {
                if i > 0 {
                    self.flush(true);
                }
                let ln = ln.trim_end_matches('\r').replace('\t', "    ");
                let mut cur = String::new();
                let mut cw = 0;
                for ch in ln.chars() {
                    let w = self.f.char_w(ch, size, face);
                    if self.line_w + cw + w > self.lwidth && (cw > 0 || !self.line.is_empty()) {
                        let mut fr = mk(std::mem::take(&mut cur), cw);
                        fr.link = self.link;
                        fr.x = self.line_w;
                        self.line_w += fr.w;
                        self.line.push(fr);
                        self.flush(false);
                        cw = 0;
                    }
                    cur.push(ch);
                    cw += w;
                }
                if !cur.is_empty() {
                    let mut fr = mk(cur, cw);
                    fr.link = self.link;
                    // Spasi sudah ada di dalam teks pra-format.
                    self.space = false;
                    fr.x = self.line_w;
                    self.line_w += fr.w;
                    self.line.push(fr);
                }
            }
            return;
        }
        if t.starts_with(char::is_whitespace) {
            self.space = true;
        }
        for word in t.split_whitespace() {
            let w = self.f.width(word, size, face);
            if w > self.lwidth {
                // Kata sangat panjang (mis. URL): potong per karakter.
                let mut cur = String::new();
                let mut cw = 0;
                for ch in word.chars() {
                    let chw = self.f.char_w(ch, size, face);
                    let room = if self.line.is_empty() { self.lwidth } else { self.lwidth - self.line_w - sw };
                    if cw + chw > room && !cur.is_empty() {
                        let mut fr = mk(std::mem::take(&mut cur), cw);
                        fr.link = self.link;
                        self.push_frag(fr, sw);
                        self.flush(false);
                        cw = 0;
                    }
                    cur.push(ch);
                    cw += chw;
                }
                if !cur.is_empty() {
                    let mut fr = mk(cur, cw);
                    fr.link = self.link;
                    self.push_frag(fr, sw);
                }
            } else {
                let mut fr = mk(word.to_string(), w);
                fr.link = self.link;
                self.push_frag(fr, sw);
            }
            self.space = true;
        }
        if !t.ends_with(char::is_whitespace) {
            self.space = false;
        }
    }

    fn atomic(&mut self, kind: FragKind, w: i32, h: i32, s: &Style) {
        let (_, _, lh, size, face) = self.metrics(s);
        let sw = self.f.char_w(' ', size, face);
        let w = w.min(self.lwidth).max(1);
        let desc = if matches!(kind, FragKind::Ctrl(_)) { 4.min(h / 3) } else { 0 };
        let fr = Frag { x: 0, w, h, asc: h - desc, desc, lh: lh.min(h + 2), link: self.link, kind };
        self.push_frag(fr, sw);
    }

    fn block_margin(&mut self, m: i32) {
        self.flush(false);
        self.margin = self.margin.max(m);
    }

    fn block_children(&mut self, n: u32, x0: i32, w: i32) {
        self.block_children_gap(n, x0, w, 0);
    }

    fn block_children_gap(&mut self, n: u32, x0: i32, w: i32, gap: i32) {
        let saved = (self.lx, self.lwidth, self.align);
        self.lx = x0;
        self.lwidth = w.max(20);
        self.align = self.st(n).align;
        let kids = &self.doc.nodes[n as usize].children;
        let mut num = self.doc.attr(n, "start").and_then(|s| s.parse::<i32>().ok()).unwrap_or(1);
        let mut last = None;
        for &c in kids {
            // Jarak antar butir flex kolom, hanya di antara butir yang benar-benar tampil.
            if gap > 0 {
                let now = (self.y, self.out.items.len(), self.line.len());
                if last.is_some_and(|l| l != now) {
                    self.margin += gap;
                }
                last = Some(now);
            }
            if self.doc.tag(c) == "li" && self.doc.tag(n) == "ol" {
                self.node(c, Some(num));
                num += 1;
            } else {
                self.node(c, None);
            }
        }
        self.flush(false);
        (self.lx, self.lwidth, self.align) = saved;
    }

    fn node(&mut self, n: u32, number: Option<i32>) {
        let item = std::mem::take(&mut self.item);
        let s = self.st(n);
        if s.display == Display::None {
            return;
        }
        if self.reader && self.clutter(n) {
            return;
        }
        let tag = match &self.doc.nodes[n as usize].kind {
            Kind::Text(t) => {
                let t = t.as_str();
                self.text(t, s);
                return;
            }
            Kind::Elem { tag, .. } => tag.as_str(),
        };
        if let Some(id) = self.doc.attr(n, "id").or_else(|| if tag == "a" { self.doc.attr(n, "name") } else { None }) {
            if !id.is_empty() {
                let y = self.y + self.margin;
                self.out.anchors.entry(id.to_string()).or_insert(y);
            }
        }
        // Elemen atom.
        match tag {
            "br" => {
                if self.line.is_empty() {
                    let (_, _, lh, ..) = self.metrics(s);
                    self.y += lh;
                    self.space = false;
                } else {
                    self.flush(false);
                }
                return;
            }
            "hr" => {
                self.block_margin(8);
                self.flush(false);
                self.y += self.margin;
                self.margin = 0;
                self.out.items.push(Item::Rect { x: self.lx, y: self.y, w: self.lwidth, h: 1, color: 0xb0b0b0 });
                self.y += 1;
                self.margin = 8;
                return;
            }
            "img" => {
                if let Some(i) = self.doc.img_of(n) {
                    self.image(i, s);
                }
                return;
            }
            "input" | "button" | "select" | "textarea" => {
                if let Some(c) = self.doc.ctrl_of(n) {
                    self.control(c, s);
                }
                return;
            }
            _ => {}
        }
        let old_link = self.link;
        let mut linked = false;
        if tag == "a" {
            if let Some(h) = self.doc.attr(n, "href") {
                let h = h.trim();
                if !h.is_empty() && !h.to_ascii_lowercase().starts_with("javascript:") {
                    let url = self.doc.base.join(h).map(|u| u.to_string()).unwrap_or_else(|_| h.to_string());
                    self.push_link(url, n);
                    linked = true;
                }
            }
        }
        if !linked && self.doc.is_clickable(n) {
            // Bukan tautan, tetapi ada skrip yang menunggu kliknya.
            self.push_link(String::new(), n);
        }
        match s.display {
            Display::Inline | Display::InlineBlock | Display::None if !item => {
                let (left, right) = self.sides(s);
                self.lead += left;
                for &c in &self.doc.nodes[n as usize].children {
                    self.node(c, None);
                }
                self.lead += right;
            }
            Display::Table if self.table(n) => {}
            _ => {
                let em = s.size;
                let (mt, mb, indent) = match tag {
                    "p" | "dl" | "figure" | "fieldset" => (em * 0.7, em * 0.7, 0.0),
                    "h1" | "h2" => (em * 0.55, em * 0.35, 0.0),
                    "h3" | "h4" | "h5" | "h6" => (em * 0.8, em * 0.3, 0.0),
                    "ul" | "ol" | "menu" | "dir" => {
                        let nested = self.doc.nodes[n as usize].parent != NONE
                            && matches!(self.doc.tag(self.doc.nodes[n as usize].parent), "li" | "ul" | "ol");
                        if nested { (0.0, 0.0, 22.0) } else { (em * 0.6, em * 0.6, 22.0) }
                    }
                    "blockquote" => (em * 0.6, em * 0.6, 20.0),
                    "dd" => (0.0, 0.0, 22.0),
                    "pre" => (em * 0.6, em * 0.6, 0.0),
                    "table" => (4.0, 4.0, 0.0),
                    "li" => (2.0, 2.0, 0.0),
                    _ => (0.0, 0.0, 0.0),
                };
                let bx = if self.reader { None } else { s.bx.as_deref() };
                let vert = |v: Option<Dim>, def: f32| v.map_or(def as i32, |d| self.vlen(d, s));
                let mt = vert(bx.and_then(|b| b.margin[0]), mt);
                let mb = vert(bx.and_then(|b| b.margin[2]), mb);
                let pt = bx.and_then(|b| b.padding[0]).map(|d| self.vlen(d, s));
                let pb = bx.and_then(|b| b.padding[2]).map(|d| self.vlen(d, s));
                self.block_margin(mt);
                let indent = (indent as i32).min(self.lwidth / 6);
                let list = matches!(tag, "ul" | "ol" | "menu" | "dir");
                let mut h = self.hbox(s, self.lwidth, [if list { 0 } else { indent }, 0], [if list { indent } else { 0 }, 0], item);
                if list && !s.list_none {
                    h.pl = h.pl.max(indent);
                }
                if s.display == Display::ListItem && !s.list_none {
                    let parent = self.doc.nodes[n as usize].parent;
                    let ordered = parent != NONE && self.doc.tag(parent) == "ol";
                    let depth = self.list_depth(n);
                    let m = match number {
                        Some(k) if ordered => format!("{k}."),
                        _ => ["•", "◦", "▪"][depth % 3].to_string(),
                    };
                    let mut ms = s.clone();
                    ms.deco = 0;
                    self.marker = Some((m, ms));
                }
                let bg_idx = s.bg.filter(|&c| c != self.out.page_bg && !self.reader).map(|c| {
                    self.flush(false);
                    self.y += self.margin;
                    self.margin = 0;
                    // Tanpa padding dari CSS, latar dilebarkan sedikit supaya teks tidak menempel.
                    let halo = if h.pl == 0 && h.pr == 0 { 2 } else { 0 };
                    self.out.items.push(Item::Rect { x: self.lx + h.x - halo, y: self.y, w: h.w + 2 * halo, h: 0, color: c });
                    (self.out.items.len() - 1, self.y)
                });
                let (x0, w) = (self.lx + h.x + h.pl, h.w - h.pl - h.pr);
                let top = pt.unwrap_or(if bg_idx.is_some() { 2 } else { 0 });
                if top > 0 {
                    self.flush(false);
                    self.y += self.margin;
                    self.margin = 0;
                    self.y += top;
                }
                let flex = match bx.filter(|b| b.flex && !b.column) {
                    Some(b) => {
                        let saved = (self.lx, self.lwidth, self.align);
                        (self.lx, self.lwidth, self.align) = (x0, w.max(20), s.align);
                        let ok = self.flex_row(n, b, s);
                        (self.lx, self.lwidth, self.align) = saved;
                        ok
                    }
                    None => false,
                };
                if !flex {
                    let gap = bx.filter(|b| b.flex).and_then(|b| b.row_gap).map_or(0, |d| self.vlen(d, s));
                    self.block_children_gap(n, x0, w, gap);
                }
                let bottom = pb.unwrap_or(if bg_idx.is_some() { 2 } else { 0 });
                if bottom > 0 {
                    self.flush(false);
                    self.y += self.margin;
                    self.margin = 0;
                    self.y += bottom;
                }
                if let Some((i, y0)) = bg_idx {
                    if let Some(Item::Rect { h, .. }) = self.out.items.get_mut(i) {
                        *h = self.y - y0;
                    }
                }
                self.last_bg = bg_idx.map(|b| b.0);
                self.marker = None;
                self.block_margin(mb);
            }
        }
        self.link = old_link;
    }

    fn push_link(&mut self, url: String, n: u32) {
        self.out.links.push(url);
        self.out.link_nodes.push(n);
        self.link = self.out.links.len() as u32 - 1;
    }

    /// Bagian yang dibuang di mode baca: navigasi, bilah samping, formulir, dan sejenisnya.
    fn clutter(&self, n: u32) -> bool {
        matches!(self.doc.tag(n), "nav" | "aside" | "footer" | "form" | "menu" | "button" | "select" | "input" | "textarea")
            || matches!(self.doc.attr(n, "role"), Some("navigation" | "banner" | "complementary" | "contentinfo" | "search"))
    }

    fn list_depth(&self, mut n: u32) -> usize {
        let mut d: usize = 0;
        while n != NONE {
            n = self.doc.nodes[n as usize].parent;
            if n != NONE && matches!(self.doc.tag(n), "ul" | "ol") {
                d += 1;
            }
        }
        d.saturating_sub(1)
    }

    fn image(&mut self, i: u32, s: &Style) {
        let info = &self.imgs[i as usize];
        let r = &self.doc.images[i as usize];
        let alt = r.alt.trim().to_string();
        if !info.show {
            // Gambar dimatikan atau gagal: tampilkan teks alt; gambar di dalam tautan tetap bisa diklik.
            let label = if !alt.is_empty() {
                format!("[{alt}]")
            } else if self.link != NONE {
                "[gambar]".into()
            } else {
                return;
            };
            let mut st = s.clone();
            st.color = 0x606060;
            if self.link != NONE {
                st.color = crate::dom::LINK;
            }
            self.text(&label, &st);
            self.space = true;
            return;
        }
        let (w, h) = match info.size {
            Some((w, h)) => (w as i32, h as i32),
            None => {
                // Belum diketahui: kotak kecil penanda sampai gambar tiba.
                let (_, _, _, size, face) = self.metrics(s);
                let aw = if alt.is_empty() { 0 } else { self.f.width(&alt, size, face) };
                ((aw + 10).clamp(20, self.lwidth), 20)
            }
        };
        let (w, h) = if w > self.lwidth { (self.lwidth, (h as i64 * self.lwidth as i64 / w.max(1) as i64) as i32) } else { (w, h) };
        if w <= 2 && h <= 2 {
            return; // piksel pelacak
        }
        self.atomic(FragKind::Img { img: i, alt }, w, h.max(1), s);
    }

    fn control(&mut self, c: u32, s: &Style) {
        let ctrl = &self.ctrls[c as usize];
        let (a, d, _, size, face) = self.metrics(s);
        let size = size.clamp(10, 18);
        let (a2, d2, ..) = self.f.metrics(size, face);
        let _ = (a, d);
        let h = a2 + d2 + 8;
        let cw = self.f.char_w('n', size, Face::Regular).max(5);
        let (w, h) = match &ctrl.kind {
            CtrlKind::Hidden => return,
            CtrlKind::Text { .. } => (ctrl.chars.clamp(4, 60) as i32 * cw + 10, h),
            CtrlKind::Area => (ctrl.chars.clamp(10, 90) as i32 * cw + 10, ctrl.rows as i32 * (a2 + d2 + 2) + 8),
            CtrlKind::Check | CtrlKind::Radio => (14, 14),
            CtrlKind::Submit | CtrlKind::Reset | CtrlKind::Button => {
                let label = if ctrl.value.is_empty() || !ctrl.placeholder.is_empty() && ctrl.kind != CtrlKind::Submit { &ctrl.placeholder } else { &ctrl.value };
                let label = if label.is_empty() { &ctrl.placeholder } else { label };
                (self.f.width(label, size, Face::Regular) + 18, h)
            }
            CtrlKind::Select(opts) => {
                let mw = opts.iter().take(200).map(|o| self.f.width(&o.1, size, Face::Regular)).max().unwrap_or(40);
                (mw + 28, h)
            }
            CtrlKind::File => (self.f.width("(unggah berkas tidak didukung)", size, Face::Italic) + 10, h),
        };
        self.atomic(FragKind::Ctrl(c), w, h, s);
    }

    /// Tabel dengan kolom. Mengembalikan false bila sebaiknya disusun sebagai blok biasa.
    fn table(&mut self, n: u32) -> bool {
        let mut rows: Vec<Vec<(u32, usize)>> = Vec::new();
        let mut caption = None;
        self.collect_rows(n, &mut rows, &mut caption, 0);
        let ncols = rows.iter().map(|r| r.iter().map(|c| c.1).sum::<usize>()).max().unwrap_or(0);
        if ncols <= 1 || rows.is_empty() || self.lwidth / (ncols as i32) < 40 {
            return false;
        }
        let border = self.doc.attr(n, "border").and_then(|b| b.parse::<i32>().ok()).unwrap_or(0) > 0;
        let pad = if border { 4 } else { 3 };
        let w = self.lwidth;
        let mut cmin = vec![0i32; ncols];
        let mut cpref = vec![0i32; ncols];
        for r in &rows {
            let mut col = 0;
            for &(cell, span) in r {
                if col >= ncols {
                    break;
                }
                let (mn, pf) = self.measure(cell, 0);
                if span == 1 {
                    cmin[col] = cmin[col].max(mn + 2 * pad);
                    cpref[col] = cpref[col].max(pf.min(w) + 2 * pad);
                }
                col += span;
            }
        }
        let (smin, spref): (i32, i32) = (cmin.iter().sum(), cpref.iter().sum());
        let widths: Vec<i32> = if spref <= w {
            let wide = self.doc.attr(n, "width").is_some_and(|v| v.ends_with('%'));
            if wide && spref > 0 { cpref.iter().map(|p| p * w / spref).collect() } else { cpref.clone() }
        } else if smin >= w {
            cmin.iter().map(|m| (m * w / smin.max(1)).max(10)).collect()
        } else {
            let extra = w - smin;
            let room = (spref - smin).max(1);
            cmin.iter().zip(&cpref).map(|(m, p)| m + (p - m) * extra / room).collect()
        };
        self.block_margin(4);
        self.flush(false);
        self.y += self.margin;
        self.margin = 0;
        if let Some(cap) = caption {
            let saved = self.align;
            self.block_children(cap, self.lx, w);
            self.align = saved;
        }
        let x0 = self.lx;
        let total_w: i32 = widths.iter().sum();
        if border {
            self.out.items.push(Item::Rect { x: x0, y: self.y, w: total_w, h: 1, color: 0xa0a0a0 });
        }
        for r in &rows {
            let y_row = self.y;
            let mut y_end = y_row;
            let mut col = 0;
            let mut x = x0;
            let mut cell_bgs = Vec::new();
            for &(cell, span) in r {
                if col >= ncols {
                    break;
                }
                let cw: i32 = widths[col..(col + span).min(ncols)].iter().sum();
                if let Some(bg) = self.st(cell).bg.or_else(|| self.st(self.doc.nodes[cell as usize].parent).bg).filter(|_| !self.reader) {
                    self.out.items.push(Item::Rect { x, y: y_row, w: cw, h: 0, color: bg });
                    cell_bgs.push(self.out.items.len() - 1);
                }
                self.y = y_row + pad;
                self.margin = 0;
                let saved_link = self.link;
                self.block_children(cell, x + pad, cw - 2 * pad);
                self.link = saved_link;
                y_end = y_end.max(self.y + pad);
                x += cw;
                col += span;
            }
            for i in cell_bgs {
                if let Some(Item::Rect { h, .. }) = self.out.items.get_mut(i) {
                    *h = y_end - y_row;
                }
            }
            self.y = y_end;
            if border {
                self.out.items.push(Item::Rect { x: x0, y: self.y, w: total_w, h: 1, color: 0xc0c0c0 });
                self.y += 1;
            }
        }
        self.margin = 4;
        true
    }

    fn collect_rows(&self, n: u32, rows: &mut Vec<Vec<(u32, usize)>>, caption: &mut Option<u32>, depth: u32) {
        for &c in &self.doc.nodes[n as usize].children {
            let st = self.st(c);
            if st.display == Display::None {
                continue;
            }
            match self.doc.tag(c) {
                "tr" => {
                    let cells: Vec<(u32, usize)> = self.doc.nodes[c as usize]
                        .children
                        .iter()
                        .filter(|&&k| matches!(self.doc.tag(k), "td" | "th") && self.st(k).display != Display::None)
                        .map(|&k| (k, self.doc.attr(k, "colspan").and_then(|s| s.parse().ok()).unwrap_or(1usize).clamp(1, 20)))
                        .collect();
                    if !cells.is_empty() {
                        rows.push(cells);
                    }
                }
                "caption" => *caption = Some(c),
                "thead" | "tbody" | "tfoot" if depth < 2 => self.collect_rows(c, rows, caption, depth + 1),
                _ => {}
            }
        }
    }

    /// (lebar minimum, lebar yang diinginkan) perkiraan isi sebuah node.
    fn measure(&mut self, n: u32, depth: u32) -> (i32, i32) {
        if depth > 12 {
            return (0, 0);
        }
        let s = self.st(n);
        if s.display == Display::None {
            return (0, 0);
        }
        match &self.doc.nodes[n as usize].kind {
            Kind::Text(t) => {
                let (_, _, _, size, face) = self.metrics(s);
                let sw = self.f.char_w(' ', size, face);
                let (mut mn, mut total) = (0, 0);
                for w in t.split_whitespace().take(400) {
                    let ww = self.f.width(w, size, face);
                    mn = mn.max(ww.min(200));
                    total += ww + sw;
                }
                (mn, total)
            }
            Kind::Elem { tag, .. } => {
                if tag == "img" {
                    if let Some(i) = self.doc.img_of(n) {
                        if let Some((w, _)) = self.imgs[i as usize].size.filter(|_| self.imgs[i as usize].show) {
                            let w = (w as i32).min(self.lwidth);
                            return (w.min(120), w);
                        }
                    }
                    // Gambar yang belum atau tidak tampil digambar sebagai teks alt.
                    let alt = self.doc.img_of(n).map(|i| self.doc.images[i as usize].alt.trim()).filter(|a| !a.is_empty());
                    let Some(alt) = alt else { return (20, 20) };
                    let (_, _, _, size, face) = self.metrics(s);
                    let w = self.f.width(alt, size, face).min(200) + 2 * self.f.char_w('[', size, face);
                    return (w, w);
                }
                if matches!(tag.as_str(), "input" | "select" | "button" | "textarea") {
                    return (60, 140);
                }
                let (mut mn, mut pf, mut run) = (0, 0, 0);
                let (mut sum, mut count) = (0, 0);
                for &c in &self.doc.nodes[n as usize].children {
                    let cb = !matches!(self.st(c).display, Display::Inline | Display::InlineBlock) || self.doc.tag(c) == "br";
                    // Tiap anak diukur sekali saja; mengukur ulang membuat flex bersarang berlipat eksponensial.
                    let (a, b) = self.measure(c, depth + 1);
                    mn = mn.max(a);
                    if cb {
                        pf = pf.max(run).max(b);
                        run = 0;
                    } else {
                        run += b;
                    }
                    if b > 0 {
                        sum += b;
                        count += 1;
                    }
                }
                pf = pf.max(run);
                if let Some(x) = s.bx.as_deref().filter(|x| x.flex && !x.column && !self.reader) {
                    let gap = x.col_gap.and_then(|d| self.len(d, s, 0)).unwrap_or(0).min(48);
                    pf = pf.max(sum + gap * (count - 1).max(0));
                }
                let (l, r) = self.sides(s);
                (mn + l + r, pf + l + r)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::{build, BuildOpts};

    fn susun(html: &str, width: i32) -> Layout {
        let u = url::Url::parse("https://contoh.id/").unwrap();
        let d = build(html, &u, &BuildOpts { width, css: true, font_size: 16 }, |_| None);
        let mut f = Fonts::new().unwrap();
        layout(&d, &d.controls, &[], &mut f, width, 1.0, false)
    }

    /// (x, y) teks yang persis sama dengan `t`.
    fn letak(l: &Layout, t: &str) -> (i32, i32) {
        l.items
            .iter()
            .find_map(|i| match i {
                Item::Text { x, y, text, .. } if text == t => Some((*x, *y)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("teks {t} tidak ada"))
    }

    #[test]
    fn baris_flex() {
        let l = susun("<style>.r{display:flex;gap:10px}.r div{flex:1}</style><body style='margin:0'><div class=r><div>satu</div><div>dua</div><div>tiga</div></div>", 620);
        let (a, b, c) = (letak(&l, "satu"), letak(&l, "dua"), letak(&l, "tiga"));
        assert_eq!((a.1, b.1), (b.1, c.1));
        assert_eq!((a.0, b.0, c.0), (0, 210, 420));
    }

    /// Bentuk `flex: 0 0 auto` (dipakai Bootstrap) tidak boleh dianggap basis 0.
    #[test]
    fn flex_basis_auto() {
        let l = susun("<style>.r{display:flex;flex-wrap:wrap}.c{flex:0 0 auto;width:100%}</style><body style='margin:0'><div class=r><div class=c>atas</div><div class=c>bawah</div></div>", 600);
        assert_eq!(letak(&l, "atas").0, letak(&l, "bawah").0);
        assert!(letak(&l, "bawah").1 > letak(&l, "atas").1);
    }

    #[test]
    fn flex_sempit_bertumpuk() {
        let l = susun("<div style='display:flex'><div>supercalifragilistik</div><div>pneumonoultramikroskopik</div></div>", 260);
        assert!(letak(&l, "pneumonoultramikroskopik").1 > letak(&l, "supercalifragilistik").1);
    }

    #[test]
    fn margin_dan_padding() {
        let l = susun("<body style='max-width:300px;margin:0 auto;padding:0'><p style='margin:0;padding-left:20px'>isi</p><a style='margin-right:30px'>satu</a><a>dua</a>", 500);
        assert_eq!(letak(&l, "isi").0, 120);
        assert_eq!(letak(&l, "satu").0, 100);
        assert!(letak(&l, "dua").0 > 100 + 30 + 20);
    }
}
