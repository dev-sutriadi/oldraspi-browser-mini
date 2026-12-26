# ruztpi-html

Mesin HTML Ruztpi Browser sebagai pustaka Rust untuk aplikasi di Pi 1: membuka HTML dengan gaya yang tertanam di
dalamnya (`<style>` dan atribut `style`), menatanya, dan menggambarnya ke kanvas `Vec<u32>` 0xRRGGBB. Lisensi MIT.

- Tidak ada kode jaringan, X11, atau JavaScript di pustaka ini. CSS luar tidak dimuat, `<script>` diabaikan.
- Gambar `data:` langsung tampil. Gambar lain (`cid:`, `https:`) tampil sebagai teks alt sampai aplikasi mengisinya.
- Font DejaVu dibaca dari sistem (`font-dejavu` di Alpine), atau dari folder di `RUZTPI_FONT_DIR`.
- CSS dan tata letaknya sederhana, sama seperti rbrowse: tanpa float, grid, dan border.
  Margin, padding, `max-width`, dan baris flex sederhana didukung.

```toml
ruztpi-html = { git = "https://github.com/dev-sutriadi/oldraspi-browser-mini", rev = "..." }
```

```rust
use ruztpi_html::{Fb, Fonts, Options, View};

let mut fonts = Fonts::new()?;
let mut view = View::new(html, &Options { width, font_size: 14, css: true });
view.layout(&mut fonts, width, 1.0);

// Kanvas aplikasi dibungkus tanpa disalin.
let mut fb = Fb::from_px(w, h, std::mem::take(&mut canvas.px));
view.draw(&mut fb, &mut fonts, x, y, width, tinggi, scroll);
canvas.px = fb.into_px();

// Klik di jendela pada (px, py). Aplikasi yang menyaring skema dan membuka tautannya.
if let Some(url) = view.link_at(px - x, py - y + scroll) { /* ... */ }

// Gambar yang diizinkan pengguna. Setelah itu panggil layout lagi.
for i in 0..view.images().len() {
    if view.images()[i].url.scheme() == "cid" { view.set_image(i, &bytes)?; }
}
view.layout(&mut fonts, width, 1.0);
```

`height()`, `draw()`, `link_at()`, dan `text()` memakai hasil `layout()` terakhir. Mengurai HTML besar bisa memakan
waktu di Pi 1; `View` bisa dibuat di utas lain lalu dikirim ke utas tampilan.
