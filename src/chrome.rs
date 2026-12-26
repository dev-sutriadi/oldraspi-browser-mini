//! Tampilan jendela bergaya peramban klasik: bilah menu, toolbar berikon, bilah alamat, panel samping,
//! bilah status, dan menu tarik-turun. Warna mengikuti palet Ruztpi (DESIGN.md di oldraspi-desktop).

use crate::font::{Face, Fonts};
use crate::gfx::Fb;

pub const FACE: u32 = 0xced7c5;
pub const SHADOW: u32 = 0x73866b;
pub const HILITE: u32 = 0xffffff;
pub const DARK: u32 = 0x000000;
pub const SELECT: u32 = 0x296931;
pub const TEXT: u32 = 0x000000;

pub const UI: u16 = 12;
pub const MENU_H: i32 = 20;
pub const TOOL_H: i32 = 38;
pub const ADDR_H: i32 = 26;
pub const TAB_H: i32 = 20;
pub const STATUS_H: i32 = 20;
pub const PANEL_W: i32 = 190;
pub const ROW_H: i32 = 20;
pub const PANEL_HEAD: i32 = 24;

/// Semua perintah antarmuka (menu, toolbar, menu klik kanan).
#[derive(Clone, PartialEq, Debug)]
pub enum Cmd {
    NewTab,
    CloseTab,
    OpenAddress,
    Quit,
    CopyAddress,
    PasteAddress,
    Find,
    FindNext,
    Back,
    Forward,
    Stop,
    Refresh,
    Home,
    Search,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Reading,
    FavPanel,
    HistPanel,
    Downloads,
    AddFavorite,
    OrganizeFavorites,
    ShowHistory,
    Render,
    ToggleJs,
    Direct,
    Settings,
    Help,
    About,
    Go(String),
    GoNewTab(String),
    Copy(String),
    Save(String),
    ViewImage(String),
    /// Muat satu gambar (indeks) atau semua gambar di halaman.
    LoadImage(Option<u32>),
    ToggleLazyImages,
}

// ---------- Bingkai timbul ----------

/// Bingkai timbul (tombol, panel) dua lapis seperti Windows klasik.
pub fn raised(fb: &mut Fb, x: i32, y: i32, w: i32, h: i32) {
    fb.rect(x, y, w, 1, HILITE);
    fb.rect(x, y, 1, h, HILITE);
    fb.rect(x, y + h - 1, w, 1, DARK);
    fb.rect(x + w - 1, y, 1, h, DARK);
    fb.rect(x + 1, y + h - 2, w - 2, 1, SHADOW);
    fb.rect(x + w - 2, y + 1, 1, h - 2, SHADOW);
}

/// Bingkai tenggelam (kolom isian, area status).
pub fn sunken(fb: &mut Fb, x: i32, y: i32, w: i32, h: i32) {
    fb.rect(x, y, w, 1, SHADOW);
    fb.rect(x, y, 1, h, SHADOW);
    fb.rect(x, y + h - 1, w, 1, HILITE);
    fb.rect(x + w - 1, y, 1, h, HILITE);
    fb.rect(x + 1, y + 1, w - 2, 1, DARK);
    fb.rect(x + 1, y + 1, 1, h - 2, DARK);
}

/// Garis pemisah timbul horizontal.
pub fn groove(fb: &mut Fb, x: i32, y: i32, w: i32) {
    fb.rect(x, y, w, 1, SHADOW);
    fb.rect(x, y + 1, w, 1, HILITE);
}

// ---------- Ikon 16x16 ----------

/// Ikon digambar dari pola teks: '#' garis tepi, 'r' merah buah, 'g' hijau, 'w' putih, 'y' krem, 'b' biru.
type Icon = [&'static str; 16];

#[rustfmt::skip]
pub mod icons {
    use super::Icon;
    pub const BACK: Icon = [
        "................", "......##........", ".....#g#........", "....#gg#........",
        "...#ggg########.", "..#ggggggggggg#.", ".#gggggggggggg#.", "#ggggggggggggg#.",
        "#ggggggggggggg#.", ".#gggggggggggg#.", "..#ggggggggggg#.", "...#ggg########.",
        "....#gg#........", ".....#g#........", "......##........", "................"];
    pub const FORWARD: Icon = [
        "................", "........##......", "........#g#.....", "........#gg#....",
        ".########ggg#...", ".#ggggggggggg#..", ".#gggggggggggg#.", ".#ggggggggggggg#",
        ".#ggggggggggggg#", ".#gggggggggggg#.", ".#ggggggggggg#..", ".########ggg#...",
        "........#gg#....", "........#g#.....", "........##......", "................"];
    pub const STOP: Icon = [
        "................", "....########....", "...#rrrrrrrr#...", "..#rrrrrrrrrr#..",
        ".#rrwrrrrrrwrr#.", ".#rrwwrrrrwwrr#.", ".#rrrwwrrwwrrr#.", ".#rrrrwwwwrrrr#.",
        ".#rrrrrwwrrrrr#.", ".#rrrrwwwwrrrr#.", ".#rrrwwrrwwrrr#.", ".#rrwwrrrrwwrr#.",
        "..#rrrrrrrrrr#..", "...#rrrrrrrr#...", "....########....", "................"];
    pub const REFRESH: Icon = [
        "................", ".....######.....", "...##gggggg##...", "..#ggg####ggg#..",
        "..#gg#....#gg#..", ".#gg#.....######", ".#gg#......#ggg#", ".#gg#.......#g#.",
        ".#gg#........#..", ".#gg#......#gg#.", "..#gg#....#gg#..", "..#ggg####ggg#..",
        "...##gggggg##...", ".....######.....", "................", "................"];
    pub const HOME: Icon = [
        "................", ".......##.......", "......#rr#......", ".....#rrrr#.##..",
        "....#rrrrrr#y#..", "...#rrrrrrrr##..", "..#rrrrrrrrrr#..", ".#rrrrrrrrrrrr#.",
        "#####yyyyyy#####", "...#yyyyyyyy#...", "...#ybbyy##y#...", "...#ybbyy#g#y#..",
        "...#yyyyy#g#y#..", "...#yyyyy#g#y#..", "...##########...", "................"];
    pub const SEARCH: Icon = [
        "................", "....#####.......", "...#bbbbb#......", "..#bwwbbbb#.....",
        ".#bwwbbbbbb#....", ".#bwbbbbbbb#....", ".#bbbbbbbbb#....", ".#bbbbbbbbb#....",
        "..#bbbbbbb#.....", "...#bbbbb##.....", "....#####yy#....", ".........#yy#...",
        "..........#yy#..", "...........#yy#.", "............###.", "................"];
    pub const FAVORITE: Icon = [
        "................", ".......##.......", ".......##.......", "......#yy#......",
        "......#yy#......", "######yyyy######", "#yyyyyyyyyyyyyy#", ".##yyyyyyyyyy##.",
        "...##yyyyyy##...", "....#yyyyyy#....", "...#yyyyyyyy#...", "...#yyy##yyy#...",
        "..#yy##..##yy#..", "..###......###..", "................", "................"];
    pub const HISTORY: Icon = [
        "................", ".....######.....", "...##wwwwww##...", "..#wwww#wwwww#..",
        "..#wwww#wwwww#..", ".#wwwww#wwwwww#.", ".#wwwww#wwwwww#.", ".#wwwww#####ww#.",
        ".#wwwwwwwwwwww#.", ".#wwwwwwwwwwww#.", "..#wwwwwwwwww#..", "..#wwwwwwwwww#..",
        "...##wwwwww##...", ".....######.....", "................", "................"];
    pub const READ: Icon = [
        "................", "................", ".#####....#####.", "#wwwww#..#wwwww#",
        "#w###ww##ww###w#", "#wwwwwww#wwwwww#", "#w####w##w####w#", "#wwwwwww#wwwwww#",
        "#w####w##w####w#", "#wwwwwww#wwwwww#", "#w###ww##ww###w#", "#wwwwwww#wwwwww#",
        "########..######", ".......####.....", "................", "................"];
    pub const DOWNLOAD: Icon = [
        "................", "......####......", "......#gg#......", "......#gg#......",
        "......#gg#......", "......#gg#......", "..#####gg#####..", "...#gggggggg#...",
        "....#gggggg#....", ".....#gggg#.....", "......#gg#......", ".......##.......",
        ".##..........##.", ".#yyyyyyyyyyyy#.", ".##############.", "................"];
    pub const JS: Icon = [
        "................", "..############..", "..#yyyyyyyyyy#..", "..#yyyyyyyyyy#..",
        "..#yyyyyyyyyy#..", "..#yyy##yy###y..", "..#yyyy#y#yyy#..", "..#yyyy#y#yyy#..",
        "..#yyyy#yy##y#..", "..#yyyy#yyyy##..", "..#y#yy#yyyy##..", "..#yy##y####y#..",
        "..#yyyyyyyyyy#..", "..#yyyyyyyyyy#..", "..############..", "................"];
}

pub fn icon(fb: &mut Fb, x: i32, y: i32, ic: &Icon, enabled: bool) {
    for (row, line) in ic.iter().enumerate() {
        for (col, ch) in line.bytes().enumerate() {
            let c = match ch {
                b'#' => 0x3a1020,
                b'r' => 0xb8143c,
                b'g' => 0x296931,
                b'w' => 0xffffff,
                b'y' => 0xfff3dc,
                b'b' => 0x9cc4e4,
                _ => continue,
            };
            // Ikon nonaktif: bayangan abu-abu.
            let c = if enabled { c } else if ch == b'w' || ch == b'y' { FACE } else { SHADOW };
            fb.rect(x + col as i32, y + row as i32, 1, 1, c);
        }
    }
}

// ---------- Toolbar ----------

pub struct Button {
    pub cmd: Cmd,
    pub label: &'static str,
    pub icon: &'static Icon,
    pub enabled: bool,
    pub pressed: bool,
    /// Jarak pemisah sebelum tombol ini.
    pub gap: bool,
}

/// Posisi (x, lebar) tiap tombol. Label disembunyikan bila jendela sempit.
pub fn button_spans(f: &mut Fonts, buttons: &[Button], width: i32) -> (Vec<(i32, i32)>, bool) {
    let measure = |f: &mut Fonts, labels: bool| {
        let mut x = 4;
        let spans: Vec<(i32, i32)> = buttons
            .iter()
            .map(|b| {
                if b.gap {
                    x += 8;
                }
                let w = if labels { (f.width(b.label, 11, Face::Regular) + 8).max(34) } else { 30 };
                let s = (x, w);
                x += w + 1;
                s
            })
            .collect();
        (spans, x)
    };
    let (spans, end) = measure(f, true);
    if end <= width {
        (spans, true)
    } else {
        (measure(f, false).0, false)
    }
}

pub fn toolbar(fb: &mut Fb, f: &mut Fonts, y: i32, width: i32, buttons: &[Button]) {
    fb.rect(0, y, width, TOOL_H, FACE);
    let (spans, labels) = button_spans(f, buttons, width);
    for (b, &(x, w)) in buttons.iter().zip(&spans) {
        if b.gap {
            fb.rect(x - 5, y + 3, 1, TOOL_H - 8, SHADOW);
            fb.rect(x - 4, y + 3, 1, TOOL_H - 8, HILITE);
        }
        if b.pressed {
            fb.rect(x, y + 2, w, TOOL_H - 5, 0xe4eade);
            sunken(fb, x, y + 2, w, TOOL_H - 5);
        } else {
            raised(fb, x, y + 2, w, TOOL_H - 5);
        }
        let iy = if labels { y + 4 } else { y + 11 };
        icon(fb, x + (w - 16) / 2, iy, b.icon, b.enabled);
        if labels {
            let lw = f.width(b.label, 11, Face::Regular);
            f.draw(fb, x + (w - lw) / 2, y + 31, b.label, 11, Face::Regular, if b.enabled { TEXT } else { SHADOW }, w);
        }
    }
    groove(fb, 0, y + TOOL_H - 2, width);
}

// ---------- Bilah menu ----------

pub const MENUS: [(&str, char); 6] = [("Berkas", 'b'), ("Sunting", 's'), ("Tampilan", 't'), ("Favorit", 'f'), ("Alat", 'a'), ("Bantuan", 'n')];

pub fn menu_spans(f: &mut Fonts) -> Vec<(i32, i32)> {
    let mut x = 2;
    MENUS
        .iter()
        .map(|(label, _)| {
            let w = f.width(label, UI, Face::Regular) + 14;
            let s = (x, w);
            x += w;
            s
        })
        .collect()
}

pub fn menubar(fb: &mut Fb, f: &mut Fonts, width: i32, open: Option<usize>) {
    fb.rect(0, 0, width, MENU_H, FACE);
    for (i, ((label, key), (x, w))) in MENUS.iter().zip(menu_spans(f)).enumerate() {
        let act = open == Some(i);
        if act {
            fb.rect(x, 1, w, MENU_H - 3, SELECT);
        }
        let color = if act { HILITE } else { TEXT };
        f.draw(fb, x + 7, 14, label, UI, Face::Regular, color, w);
        // Garis bawah huruf pintasan Alt.
        if let Some(pos) = label.to_lowercase().find(*key) {
            let before = f.width(&label[..pos], UI, Face::Regular);
            let cw = f.width(&label[pos..pos + 1], UI, Face::Regular);
            fb.rect(x + 7 + before, 16, cw, 1, color);
        }
    }
    groove(fb, 0, MENU_H - 2, width);
}

// ---------- Menu tarik-turun dan menu klik kanan ----------

#[derive(Clone)]
pub struct Entry {
    pub label: String,
    pub key: &'static str,
    pub cmd: Option<Cmd>,
    pub enabled: bool,
}

impl Entry {
    pub fn new(label: impl Into<String>, key: &'static str, cmd: Cmd) -> Entry {
        Entry { label: label.into(), key, cmd: Some(cmd), enabled: true }
    }
    pub fn sep() -> Entry {
        Entry { label: String::new(), key: "", cmd: None, enabled: false }
    }
    pub fn enabled(mut self, on: bool) -> Entry {
        self.enabled = on;
        self
    }
}

pub struct Menu {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub entries: Vec<Entry>,
    pub sel: Option<usize>,
    /// Indeks menu di bilah menu, atau None untuk menu klik kanan.
    pub bar: Option<usize>,
}

const SEP_H: i32 = 8;

impl Menu {
    fn entry_h(e: &Entry) -> i32 {
        if e.cmd.is_none() { SEP_H } else { ROW_H }
    }

    pub fn height(&self) -> i32 {
        self.entries.iter().map(Menu::entry_h).sum::<i32>() + 6
    }

    /// Ukur lebar dan geser agar tetap di dalam jendela.
    pub fn place(&mut self, f: &mut Fonts, win_w: i32, win_h: i32) {
        let widest = self
            .entries
            .iter()
            .map(|e| f.width(&e.label, UI, Face::Regular) + if e.key.is_empty() { 0 } else { f.width(e.key, UI, Face::Regular) + 24 })
            .max()
            .unwrap_or(0);
        self.w = (widest + 36).clamp(150, 320.min(win_w));
        self.x = self.x.min(win_w - self.w).max(0);
        let h = self.height();
        if self.y + h > win_h {
            self.y = (self.y - h).max(0);
        }
    }

    pub fn index_at(&self, x: i32, y: i32) -> Option<usize> {
        if x < self.x || x >= self.x + self.w {
            return None;
        }
        let mut top = self.y + 3;
        for (i, e) in self.entries.iter().enumerate() {
            let h = Menu::entry_h(e);
            if y >= top && y < top + h {
                return (e.cmd.is_some() && e.enabled).then_some(i);
            }
            top += h;
        }
        None
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.height()
    }

    /// Pilih entri aktif berikutnya (d = 1) atau sebelumnya (d = -1).
    pub fn step(&mut self, d: isize) {
        let n = self.entries.len() as isize;
        let mut i = self.sel.map(|s| s as isize).unwrap_or(if d > 0 { -1 } else { n });
        for _ in 0..n {
            i = (i + d).rem_euclid(n);
            let e = &self.entries[i as usize];
            if e.cmd.is_some() && e.enabled {
                self.sel = Some(i as usize);
                return;
            }
        }
    }

    pub fn draw(&self, fb: &mut Fb, f: &mut Fonts) {
        let h = self.height();
        fb.rect(self.x, self.y, self.w, h, FACE);
        raised(fb, self.x, self.y, self.w, h);
        let mut top = self.y + 3;
        for (i, e) in self.entries.iter().enumerate() {
            let eh = Menu::entry_h(e);
            if e.cmd.is_none() {
                groove(fb, self.x + 4, top + 3, self.w - 8);
            } else {
                let act = self.sel == Some(i);
                if act {
                    fb.rect(self.x + 3, top, self.w - 6, eh, SELECT);
                }
                let color = if !e.enabled { SHADOW } else if act { HILITE } else { TEXT };
                let kw = if e.key.is_empty() { 0 } else { f.width(e.key, UI, Face::Regular) };
                f.draw(fb, self.x + 22, top + 14, &e.label, UI, Face::Regular, color, self.w - 34 - kw);
                if kw > 0 {
                    f.draw(fb, self.x + self.w - kw - 10, top + 14, e.key, UI, Face::Regular, color, kw + 2);
                }
            }
            top += eh;
        }
    }
}

// ---------- Panel samping (Favorit / Riwayat) ----------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PanelKind {
    Favorites,
    History,
}

pub struct Panel {
    pub kind: PanelKind,
    /// (alamat, judul)
    pub items: Vec<(String, String)>,
    pub scroll: usize,
}

impl Panel {
    /// Indeks item pada koordinat jendela, relatif terhadap tepi atas panel.
    pub fn item_at(&self, x: i32, rel_y: i32) -> Option<usize> {
        if x >= PANEL_W - 3 || rel_y < PANEL_HEAD {
            return None;
        }
        let i = self.scroll + ((rel_y - PANEL_HEAD) / ROW_H) as usize;
        (i < self.items.len()).then_some(i)
    }

    /// Tombol tutup di judul panel.
    pub fn close_hit(x: i32, rel_y: i32) -> bool {
        rel_y < PANEL_HEAD && x >= PANEL_W - 22
    }

    pub fn draw(&self, fb: &mut Fb, f: &mut Fonts, top: i32, h: i32, hover: Option<usize>) {
        fb.rect(0, top, PANEL_W, h, FACE);
        let title = match self.kind {
            PanelKind::Favorites => "Favorit",
            PanelKind::History => "Riwayat",
        };
        f.draw(fb, 8, top + 16, title, UI, Face::Bold, TEXT, PANEL_W - 30);
        f.draw(fb, PANEL_W - 17, top + 16, "×", 14, Face::Bold, TEXT, 14);
        let list_y = top + PANEL_HEAD;
        let list_h = h - PANEL_HEAD;
        fb.rect(2, list_y, PANEL_W - 5, list_h, HILITE);
        sunken(fb, 1, list_y - 1, PANEL_W - 3, list_h + 1);
        let rows = (list_h / ROW_H) as usize;
        if self.items.is_empty() {
            f.draw(fb, 10, list_y + 16, "(kosong)", UI, Face::Italic, SHADOW, PANEL_W - 20);
        }
        for (row, (url, title)) in self.items.iter().skip(self.scroll).take(rows).enumerate() {
            let y = list_y + row as i32 * ROW_H + 1;
            let act = hover == Some(self.scroll + row);
            if act {
                fb.rect(3, y, PANEL_W - 7, ROW_H, SELECT);
            }
            icon(fb, 6, y + 2, if self.kind == PanelKind::Favorites { &icons::FAVORITE } else { &icons::HISTORY }, true);
            let label = if title.is_empty() { url } else { title };
            f.draw(fb, 26, y + 14, label, UI, Face::Regular, if act { HILITE } else { TEXT }, PANEL_W - 34);
        }
        fb.rect(PANEL_W - 1, top, 1, h, SHADOW);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_square() {
        use icons::*;
        for ic in [BACK, FORWARD, STOP, REFRESH, HOME, SEARCH, FAVORITE, HISTORY, READ, DOWNLOAD, JS] {
            assert!(ic.iter().all(|l| l.len() == 16), "{ic:?}");
        }
    }

    #[test]
    fn menu_hit_and_step() {
        let mut m = Menu {
            x: 10,
            y: 20,
            w: 100,
            entries: vec![Entry::new("a", "", Cmd::Back), Entry::sep(), Entry::new("b", "", Cmd::Home).enabled(false), Entry::new("c", "", Cmd::Stop)],
            sel: None,
            bar: None,
        };
        assert_eq!(m.index_at(15, 25), Some(0));
        assert_eq!(m.index_at(15, 20 + 3 + ROW_H + SEP_H + 1), None);
        m.step(1);
        assert_eq!(m.sel, Some(0));
        m.step(1);
        assert_eq!(m.sel, Some(3));
        m.step(1);
        assert_eq!(m.sel, Some(0));
        m.step(-1);
        assert_eq!(m.sel, Some(3));
    }

    #[test]
    fn panel_hit() {
        let p = Panel { kind: PanelKind::History, items: vec![("u".into(), "t".into()); 3], scroll: 1 };
        assert_eq!(p.item_at(10, PANEL_HEAD + 1), Some(1));
        assert_eq!(p.item_at(10, PANEL_HEAD + ROW_H * 2 + 1), None);
        assert!(Panel::close_hit(PANEL_W - 10, 5));
    }
}
