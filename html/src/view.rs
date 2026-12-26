//! Penampil dokumen siap pakai, untuk aplikasi yang tidak membutuhkan peramban penuh.

use crate::dom::{self, BuildOpts, Doc, ImgRef};
use crate::font::Fonts;
use crate::gfx::{Fb, Image};
use crate::image::{data_url, decode_image};
use crate::layout::{ImgInfo, Item, Layout, layout};
use crate::paint::{Paint, paint};
use url::Url;

/// Jumlah memori semua gambar dalam satu dokumen.
const IMG_BUDGET: usize = 14 << 20;

#[derive(Clone, Debug)]
pub struct Options {
    /// Lebar awal, dipakai untuk `@media` dan memilih gambar `srcset`.
    pub width: i32,
    pub font_size: u16,
    /// Pakai CSS dari `<style>` dan atribut `style`. CSS dari berkas luar tidak pernah dimuat.
    pub css: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options { width: 640, font_size: 14, css: true }
    }
}

/// Dokumen HTML diam: tanpa skrip, tanpa jaringan, formulir hanya tampil. Panggil `layout` sebelum `height`, `draw`,
/// `link_at`, dan `text`, dan setelah `set_image`; bila tidak ada yang berubah, `layout` langsung selesai.
pub struct View {
    doc: Doc,
    imgs: Vec<Option<Image>>,
    lay: Layout,
    width: i32,
    zoom: f32,
    dirty: bool,
}

impl View {
    pub fn new(html: &str, o: &Options) -> View {
        // Alamat relatif tidak punya dasar, jadi diabaikan kecuali ada <base>.
        let base = Url::parse("about:blank").unwrap();
        let doc = dom::build(html, &base, &BuildOpts { width: o.width, css: o.css, font_size: o.font_size }, |_| None);
        let mut v = View { imgs: doc.images.iter().map(|_| None).collect(), doc, lay: Layout::default(), width: o.width, zoom: 1.0, dirty: true };
        for i in 0..v.imgs.len() {
            if v.doc.images[i].url.scheme() == "data" {
                if let Ok(b) = data_url(v.doc.images[i].url.as_str()) {
                    let _ = v.set_image(i, &b);
                }
            }
        }
        v
    }

    pub fn title(&self) -> &str {
        &self.doc.title
    }

    /// Semua gambar, dengan alamat apa adanya: `http(s):`, `cid:`, atau `data:` (yang terakhir sudah diisi).
    pub fn images(&self) -> &[ImgRef] {
        &self.doc.images
    }

    pub fn has_image(&self, i: usize) -> bool {
        self.imgs.get(i).is_some_and(|s| s.is_some())
    }

    /// Isi gambar ke-`i` dengan berkas JPEG, PNG, GIF, atau WebP. Yang belum diisi tampil sebagai teks alt.
    pub fn set_image(&mut self, i: usize, bytes: &[u8]) -> Result<(), String> {
        let r = self.doc.images.get(i).ok_or("gambar tidak ada")?;
        let img = decode_image(bytes, (self.width - 24).max(32) as u32, r.w, r.h)?;
        let used: usize = self.imgs.iter().enumerate().filter(|(j, _)| *j != i).filter_map(|(_, m)| m.as_ref()).map(Image::bytes).sum();
        if used + img.bytes() > IMG_BUDGET {
            return Err("gambar di dokumen ini terlalu banyak".into());
        }
        self.imgs[i] = Some(img);
        self.dirty = true;
        Ok(())
    }

    /// Tata dokumen untuk lebar ini. `zoom` 1.0 adalah ukuran biasa.
    pub fn layout(&mut self, f: &mut Fonts, width: i32, zoom: f32) {
        let width = width.max(40);
        if !self.dirty && width == self.width && zoom == self.zoom {
            return;
        }
        let infos: Vec<ImgInfo> = self.imgs.iter().map(|m| ImgInfo { size: m.as_ref().map(|m| (m.w, m.h)), show: m.is_some() }).collect();
        self.lay = layout(&self.doc, &self.doc.controls, &infos, f, width, zoom, false);
        self.width = width;
        self.zoom = zoom;
        self.dirty = false;
    }

    /// Tinggi seluruh dokumen setelah `layout`.
    pub fn height(&self) -> i32 {
        self.lay.height
    }

    /// Gambar ke kotak (x, y, w, h) di kanvas, mulai dari baris dokumen `scroll`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, fb: &mut Fb, f: &mut Fonts, x: i32, y: i32, w: i32, h: i32, scroll: i32) {
        let images = |i: u32| self.imgs[i as usize].as_ref();
        paint(fb, f, &Paint { lay: &self.lay, ctrls: &self.doc.controls, images: &images, focus: None, mark: None }, x, y, w, h, scroll);
    }

    /// Alamat tautan di titik dokumen (x, y). Untuk titik jendela: `link_at(px - x, py - y + scroll)`.
    /// Skema tidak disaring; tautan di dalam dokumen berbentuk `about:blank#nama`, lihat `anchor`.
    pub fn link_at(&self, x: i32, y: i32) -> Option<&str> {
        let b = self.lay.boxes.iter().rev().find(|b| b.link != dom::NONE && x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h)?;
        self.lay.links.get(b.link as usize).map(String::as_str).filter(|u| !u.is_empty())
    }

    /// Baris dokumen untuk `id` atau `name`, tujuan tautan `#nama`.
    pub fn anchor(&self, name: &str) -> Option<i32> {
        self.lay.anchors.get(name).copied()
    }

    /// Isi sebagai teks biasa, sesuai baris di tampilan setelah `layout`.
    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut last: Option<(i32, i32)> = None; // (garis dasar, tepi kanan)
        for it in &self.lay.items {
            if let Item::Text { x, base, w, text, .. } = it {
                match last {
                    Some((b, r)) if b == *base => {
                        if *x > r + 2 && !out.ends_with(' ') {
                            out.push(' ');
                        }
                    }
                    Some(_) => out.push('\n'),
                    None => {}
                }
                out.push_str(text);
                last = Some((*base, x + w));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIF: &str = "data:image/gif;base64,R0lGODlhAQABAIAAAP8AAAAAACH5BAAAAAAALAAAAAABAAEAAAICRAEAOw==";

    fn view(html: &str) -> (View, Fonts) {
        let mut f = Fonts::new().unwrap();
        let mut v = View::new(html, &Options::default());
        v.layout(&mut f, 400, 1.0);
        (v, f)
    }

    #[test]
    fn email() {
        let html = format!(
            "<style>.s{{display:none}}</style><script>alert(1)</script><p class=s>rahasia</p><p>Halo <a href='https://a.id/x'>buka</a></p>
             <img src='cid:logo@x' alt=Logo><img src='https://lacak.id/p.gif' width=1 height=1><img src='{GIF}' width=40 height=30>"
        );
        let (mut v, mut f) = view(&html);
        let t = v.text();
        assert!(t.contains("Halo buka") && t.contains("[Logo]") && !t.contains("rahasia") && !t.contains("alert"), "{t}");
        let urls: Vec<&str> = v.images().iter().map(|i| i.url.as_str()).collect();
        assert_eq!(&urls[..2], ["cid:logo@x", "https://lacak.id/p.gif"]);
        assert_eq!([v.has_image(0), v.has_image(1), v.has_image(2)], [false, false, true]);

        let (x, y) = v.lay.items.iter().find_map(|i| if let Item::Text { x, y, text, .. } = i { text.contains("buka").then_some((*x, *y)) } else { None }).unwrap();
        assert_eq!(v.link_at(x + 2, y + 2), Some("https://a.id/x"));
        assert_eq!(v.link_at(390, y + 2), None);

        let h = v.height();
        v.set_image(0, &data_url(GIF).unwrap()).unwrap();
        assert!(v.set_image(1, b"bukan gambar").is_err() && v.set_image(9, b"").is_err());
        v.layout(&mut f, 400, 1.0);
        assert!(!v.text().contains("[Logo]") && v.height() != 0 && h != 0);

        // Menggambar tidak keluar dari kotaknya, dan GIF merah tampil.
        let mut fb = Fb::from_px(500, 300, vec![0x123456; 500 * 300]);
        v.draw(&mut fb, &mut f, 50, 40, 400, 200, 0);
        let px = fb.into_px();
        for (i, p) in px.iter().enumerate() {
            let (x, y) = (i % 500, i / 500);
            if !(50..450).contains(&x) || !(40..240).contains(&y) {
                assert_eq!(*p, 0x123456, "{x},{y}");
            }
        }
        assert!(px.contains(&0xff0000));
    }

    /// Email besar bisa diurai di utas lain, lalu dikirim ke utas tampilan.
    #[test]
    fn bisa_pindah_utas() {
        fn send<T: Send>() {}
        send::<View>();
    }

    #[test]
    fn html_jahat() {
        let n = 100_000;
        let cases = [
            "<div>".repeat(n / 5),
            "<b><i>".repeat(n / 10),
            "<table><tr><td>".repeat(3000),
            "<ul><li>".repeat(3000),
            "<table><tr>".to_string() + &"<td colspan=99999 width=99999999>x".repeat(500),
            "<p style='font-size:99999999px;width:-5px;margin:-9999999px'>x</p>".repeat(100),
            format!("<style>{}</style>x", "a{".repeat(n)),
            format!("<style>{}{{color:red}}</style><p>x", "a ".repeat(n)),
            format!("<style>{}</style>x", ":not(".repeat(n)),
            format!("<style>{}</style>x", "@media screen{".repeat(n)),
            "<img src='https://a.id/a' width=4294967295 height=4294967295>".repeat(50),
            "<a href='#\u{0}\u{202e}é😀'>\u{0}é😀</a><base href='javascript:x'>".to_string(),
            "<textarea rows=999999999 cols=999999999></textarea><input size=999999999>".to_string(),
            "x".repeat(200_000),
        ];
        // Utas uji punya tumpukan 2 MB, lebih kecil daripada utas utama aplikasi (8 MB).
        for c in &cases {
            let (v, mut f) = view(c);
            let mut fb = Fb::new(400, 300);
            for s in [0, v.height() / 2, i32::MAX / 2, -50] {
                v.draw(&mut fb, &mut f, 0, 0, 400, 300, s);
            }
            v.link_at(5, 5);
            v.text();
        }
    }
}
