//! Halaman internal about: (beranda, pengaturan, markah, riwayat, bantuan).

use crate::config::{self, Config};
use crate::net::html_escape as e;

const STYLE: &str = "<style>
body{background:#fbfbf8;color:#1d1d1d}
h1{color:#234}
.box{background:#fff4c2;padding:6px}
.ok{background:#dff3df;padding:6px}
.kecil{font-size:85%;color:#555}
th{text-align:left}
</style>";

pub fn page(path: &str, query: &str, cfg: &Config, msg: Option<&str>) -> String {
    let body = match path {
        "start" | "home" => start(cfg),
        "settings" => settings(cfg, msg),
        "bookmarks" => bookmarks(query),
        "history" => history(query),
        "help" => help(),
        "downloads" => downloads(query),
        "tentang" => about(),
        "blank" => String::new(),
        _ => format!("<h1>Halaman tidak dikenal</h1><p>about:{}</p>", e(path)),
    };
    let title = match path {
        "start" | "home" => "Beranda",
        "settings" => "Pengaturan",
        "bookmarks" => "Favorit",
        "history" => "Riwayat",
        "help" => "Bantuan",
        "downloads" => "Unduhan",
        "tentang" => "Tentang",
        "blank" => "",
        _ => "about",
    };
    format!("<html><head><title>{title}</title>{STYLE}</head><body>{body}</body></html>")
}

/// Peringatan sertifikat. Tautan `about:percaya` hanya berlaku di halaman ini.
pub fn bad_cert(i: &crate::cert::Issue, url: &url::Url) -> String {
    let local = crate::net::is_local(url) && url.host_str().is_some_and(|h| i.site.starts_with(h.trim_matches(['[', ']'])));
    let mut s = format!("<h1>Sertifikat {} tidak dipercaya</h1><p>{}</p>", e(&i.site), e(&i.reason));
    s += &match &i.was {
        Some(w) => format!(
            "<div class=box><b>Sertifikatnya berbeda dari yang Anda setujui dulu.</b> Wajar bila perangkat baru direset atau diperbarui.
            Bila tidak, jangan lanjut.<br>Sidik lama:<br><tt>{}</tt></div>",
            e(w)
        ),
        None if local => "<div class=box>Ini alamat di jaringan lokal. Router dan perangkat rumah biasanya memang memakai sertifikat buatan
            sendiri. Lanjutkan bila ini perangkat Anda dan jaringannya Anda percaya.</div>"
            .into(),
        None => "<div class=box><b>Ini situs internet, jadi peringatan ini tidak wajar.</b> Orang lain bisa membaca atau mengubah isi halaman.
            Jangan memasukkan kata sandi.</div>"
            .into(),
    };
    s += &format!(
        "<p>Sidik SHA-256 sertifikat ini:<br><tt>{}</tt></p>
        <p><a href=\"about:kembali\"><b>Kembali</b></a></p>
        <p><a href=\"about:percaya\">Tetap lanjut dan percayai sertifikat ini</a></p>
        <p class=kecil>Persetujuan hanya untuk {} dengan sertifikat ini, dan bisa dihapus di Pengaturan. Situs lain tetap diperiksa.</p>",
        e(&i.print),
        e(&i.site)
    );
    format!("<html><head><title>Sertifikat tidak dipercaya</title>{STYLE}</head><body>{s}</body></html>")
}

fn mode_box(cfg: &Config) -> String {
    match cfg.proxy_base() {
        None => "<div class=box><b>Server proxy: belum diisi (mode langsung).</b><br>
            Ruztpi Browser mengambil halaman sendiri langsung dari internet, memakai CSS dasar, gambar, dan formulir,
            dan <b>JavaScript mati</b> kecuali Anda menyalakannya per situs lewat tombol JS. Situs berita, Wikipedia, forum, dan mesin pencari versi ringan
            tampil baik. Situs berat yang isinya dibuat JavaScript (aplikasi web, sebagian toko daring, media sosial)
            mungkin kosong atau berantakan.<br>
            Untuk situs seperti itu, pasang Cloudflare Worker gratis dari repositori rbrowse lalu isi alamatnya di
            <a href=\"about:settings\">Pengaturan</a> (Ctrl+,).</div>"
            .into(),
        Some(p) if cfg.mini_active() => format!(
            "<div class=ok><b>Mini · RBML Lite</b> lewat {}. Tanpa Browser Run, JavaScript atau CSS situs.
            Klik kanan untuk memuat gambar. Matikan Mini di Pengaturan untuk memakai Ctrl+J.</div>",
            e(&p)
        ),
        Some(p) => format!(
            "<div class=ok><b>Server proxy: {}</b> ({}).<br>Halaman diambil dan dirampingkan oleh Worker.
            Tekan Ctrl+J untuk memuat ulang halaman lewat Browser Rendering (JavaScript dijalankan di Cloudflare,
            jatah gratis terbatas).</div>",
            e(&p),
            if cfg.render { "mode render untuk semua halaman" } else { "mode ringan" }
        ),
    }
}

fn start(cfg: &Config) -> String {
    let mut s = String::from("<h1>Ruztpi Browser</h1><p>Peramban ringan untuk Raspberry Pi 1.</p>");
    s += &mode_box(cfg);
    s += "<form action=\"about:search\" method=get><p><input name=q size=40 placeholder=\"Cari di web\"> <input type=submit value=Cari></p></form>";
    let bm = config::read_list("bookmarks");
    if !bm.is_empty() {
        s += "<h3>Favorit</h3><ul>";
        for (u, t) in bm.iter().rev().take(30) {
            s += &format!("<li><a href=\"{}\">{}</a>", e(u), e(if t.is_empty() { u } else { t }));
        }
        s += "</ul>";
    }
    s += "<p class=kecil><a href=\"about:settings\">Pengaturan</a> · <a href=\"about:bookmarks\">Favorit</a> · \
          <a href=\"about:history\">Riwayat</a> · <a href=\"about:help\">Bantuan dan pintasan</a></p>";
    s
}

fn settings(cfg: &Config, msg: Option<&str>) -> String {
    let ck = |b: bool| if b { " checked" } else { "" };
    let mut s = String::from("<h1>Pengaturan</h1>");
    if let Some(m) = msg {
        s += &format!("<p class=ok>{}</p>", e(m));
    }
    s += &mode_box(cfg);
    s += &format!(
        "<form action=\"about:settings\" method=post>
<h3>Server proxy (Cloudflare Worker)</h3>
<p>Alamat server<br><input name=proxy size=48 value=\"{}\" placeholder=\"kosong = mode langsung, mis. https://rbrowse.nama.workers.dev\"></p>
<p>Kunci akses (ACCESS_KEY yang Anda set di Worker)<br><input type=password name=key size=48 value=\"{}\"></p>
<p><input type=checkbox name=mini value=1{}> Mode Mini (RBML Lite) untuk Cloudflare Free</p>
<p class=kecil>Perlu Worker terbaru. Mini mengutamakan teks dan tautan. Gambar dimuat dengan klik kanan.
CSS situs, JavaScript dan Browser Rendering (termasuk Ctrl+J) tidak berjalan selama Mini aktif.</p>
<p><input type=checkbox name=render value=1{}> Selalu pakai Browser Rendering (JavaScript dijalankan di Cloudflare; lambat, jatah gratis 10 menit per hari)</p>
<p class=kecil>Bila alamat server dikosongkan, Ruztpi Browser tetap bekerja sebagai peramban langsung.</p>
<h3>JavaScript ringan</h3>
<p><input type=checkbox name=js value=1{}> Jalankan di semua situs (bawaan: mati, dinyalakan per situs lewat tombol JS)</p>
<p class=kecil>Untuk menu, tab, formulir, dan isi yang diambil belakangan. Tanpa animasi, canvas, video, iklan, dan pelacak. Situs aplikasi besar tetap tidak jalan.</p>
<h3>Tampilan</h3>
<p><input type=checkbox name=images value=1{}> Muat gambar &nbsp; maksimal <input name=max_images size=4 value=\"{}\"> gambar per halaman</p>
<p><input type=checkbox name=lazy_images value=1{}> Muat gambar hanya bila diminta (klik kanan pada gambar)</p>
<p><input type=checkbox name=css value=1{}> Pakai CSS situs (warna, tata letak, sembunyikan menu tersembunyi)</p>
<p><input type=checkbox name=cache value=1{}> Simpan CSS dan gambar di disk (paling banyak 32 MB, di ~/.cache/rbrowse)</p>
<p>Ukuran huruf dasar <input name=font_size size=4 value=\"{}\"> px</p>
<h3>Lainnya</h3>
<p>Beranda<br><input name=home size=48 value=\"{}\"></p>
<p>Alamat pencarian (%s = kata kunci)<br><input name=search size=48 value=\"{}\"></p>
<p>User-Agent<br><input name=user_agent size=48 value=\"{}\"></p>
<p><input type=submit value=\"Simpan pengaturan\"></p>
</form>
<p class=kecil>Disimpan di {}/config</p>",
        e(&cfg.proxy),
        e(&cfg.key),
        ck(cfg.mini),
        ck(cfg.render),
        ck(cfg.js),
        ck(cfg.images),
        cfg.max_images,
        ck(cfg.lazy_images),
        ck(cfg.css),
        ck(cfg.cache),
        cfg.font_size,
        e(&cfg.home),
        e(&cfg.search),
        e(&cfg.user_agent),
        e(&config::dir().display().to_string())
    );
    let certs = crate::cert::accepted();
    if !certs.is_empty() {
        s += "<h3>Sertifikat yang Anda percayai</h3><table>";
        for (site, print) in certs {
            let q: String = url::form_urlencoded::Serializer::new(String::new()).append_pair("cabut", &site).finish();
            s += &format!("<tr><td>{}<br><span class=kecil>{}</span></td><td><a href=\"about:settings?{}\">hapus</a></td></tr>", e(&site), e(&print), e(&q));
        }
        s += "</table>";
    }
    s
}

/// Terapkan isi formulir pengaturan (application/x-www-form-urlencoded).
pub fn apply_settings(cfg: &Config, body: &[u8]) -> Config {
    let mut c = cfg.clone();
    c.mini = false;
    c.render = false;
    c.js = false;
    c.images = false;
    c.css = false;
    c.cache = false;
    c.lazy_images = false;
    for (k, v) in url::form_urlencoded::parse(body) {
        let v = v.trim().to_string();
        match &*k {
            "proxy" => c.proxy = v,
            "key" => c.key = v,
            "mini" => c.mini = true,
            "render" => c.render = true,
            "js" => c.js = true,
            "images" => c.images = true,
            "css" => c.css = true,
            "cache" => c.cache = true,
            "lazy_images" => c.lazy_images = true,
            "max_images" => c.max_images = v.parse().unwrap_or(40).min(500),
            "font_size" => c.font_size = v.parse().unwrap_or(14).clamp(9, 32),
            "home" => c.home = if v.is_empty() { "about:start".into() } else { v },
            "search" if v.contains("%s") => c.search = v,
            "user_agent" => c.user_agent = if v.is_empty() { config::DEFAULT_UA.into() } else { v },
            _ => {}
        }
    }
    if c.mini_active() {
        c.render = false;
    }
    c
}

fn bookmarks(query: &str) -> String {
    let mut bm = config::read_list("bookmarks");
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        if k == "hapus" {
            bm.retain(|(u, _)| *u != v);
            config::write_list("bookmarks", &bm);
        }
    }
    let mut s = String::from("<h1>Favorit</h1><p class=kecil>Ctrl+D menambahkan halaman yang sedang dibuka.</p>");
    if bm.is_empty() {
        s += "<p>Belum ada favorit.</p>";
    }
    s += "<table>";
    for (u, t) in bm.iter().rev() {
        let q: String = url::form_urlencoded::Serializer::new(String::new()).append_pair("hapus", u).finish();
        s += &format!(
            "<tr><td><a href=\"{}\">{}</a><br><span class=kecil>{}</span></td><td><a href=\"about:bookmarks?{}\">hapus</a></td></tr>",
            e(u),
            e(if t.is_empty() { u } else { t }),
            e(u),
            e(&q)
        );
    }
    s + "</table>"
}

fn history(query: &str) -> String {
    if query == "bersihkan=1" {
        config::write_list("history", &[]);
        crate::cache::clear();
    }
    let h = config::read_list("history");
    let mut s = String::from("<h1>Riwayat</h1><p><a href=\"about:history?bersihkan=1\">Bersihkan riwayat</a></p><ul>");
    for (u, t) in h.iter().rev().take(300) {
        s += &format!("<li><a href=\"{}\">{}</a> <span class=kecil>{}</span>", e(u), e(if t.is_empty() { u } else { t }), e(u));
    }
    s + "</ul>"
}

fn downloads(query: &str) -> String {
    if query == "bersihkan=1" {
        config::write_list("downloads", &[]);
    }
    let d = config::read_list("downloads");
    let mut s = String::from("<h1>Unduhan</h1><p><a href=\"about:downloads?bersihkan=1\">Bersihkan daftar</a> (berkasnya tidak dihapus)</p>");
    if d.is_empty() {
        return s + "<p>Belum ada unduhan.</p>";
    }
    s += "<table border=1><tr><th>Berkas</th><th>Sumber</th></tr>";
    for (path, url) in d.iter().rev() {
        s += &format!("<tr><td>{}</td><td><a href=\"{}\">{}</a></td></tr>", e(path), e(url), e(url));
    }
    s + "</table>"
}

fn about() -> String {
    format!(
        "<h1>Ruztpi Browser</h1><p>Versi {}</p><p>Peramban ringan untuk Raspberry Pi 1, ditulis dalam Rust. \
         JavaScript ringan memakai QuickJS-ng (lisensi MIT).</p>",
        env!("CARGO_PKG_VERSION")
    )
}

fn help() -> String {
    "<h1>Bantuan</h1>
<h3>Pintasan keyboard</h3>
<table border=1>
<tr><th>Tombol</th><th>Aksi</th></tr>
<tr><td>Alt+B, S, T, F, A, N / F10</td><td>Buka menu Berkas, Sunting, Tampilan, Favorit, Alat, Bantuan</td></tr>
<tr><td>Ctrl+L, F6</td><td>Ke bilah alamat (alamat atau kata kunci pencarian)</td></tr>
<tr><td>Alt+Kiri, Backspace / Alt+Kanan / Alt+Home</td><td>Kembali / maju / beranda</td></tr>
<tr><td>F5, Ctrl+R / Esc</td><td>Segarkan / berhenti</td></tr>
<tr><td>Ctrl+T / Ctrl+W</td><td>Tab baru / tutup tab</td></tr>
<tr><td>Ctrl+Tab, Ctrl+PgDn / Ctrl+Shift+Tab, Ctrl+PgUp, Alt+1..9</td><td>Pindah tab</td></tr>
<tr><td>Klik kanan</td><td>Menu tautan, gambar, dan halaman</td></tr>
<tr><td>Klik tengah pada tautan</td><td>Buka di tab baru</td></tr>
<tr><td>Spasi, PgDn / Shift+Spasi, PgUp, panah, Home, End</td><td>Gulir</td></tr>
<tr><td>Ctrl+F, F3</td><td>Cari di halaman, cari berikutnya</td></tr>
<tr><td>F9</td><td>Mode baca</td></tr>
<tr><td>Tab / Shift+Tab</td><td>Pindah antar-isian formulir</td></tr>
<tr><td>Ctrl+D / Ctrl+I / Ctrl+H</td><td>Tambah Favorit / panel Favorit / panel Riwayat</td></tr>
<tr><td>Ctrl+B / Ctrl+U</td><td>Atur Favorit / daftar unduhan</td></tr>
<tr><td>Ctrl+Shift+J, tombol JS</td><td>Nyalakan/matikan JavaScript ringan di situs ini</td></tr>
<tr><td>Ctrl+J</td><td>Muat ulang lewat Browser Rendering (butuh server proxy)</td></tr>
<tr><td>Ctrl+= / Ctrl+- / Ctrl+0</td><td>Perbesar / perkecil / ukuran huruf bawaan</td></tr>
<tr><td>Ctrl+, / F1</td><td>Pengaturan / bantuan ini</td></tr>
<tr><td>Ctrl+Q</td><td>Keluar</td></tr>
</table>
<h3>Mode langsung dan mode proxy</h3>
<p><b>Mini (RBML Lite)</b> memakai Worker tanpa Browser Run. Isi alamat dan kunci di Pengaturan,
centang Mode Mini, simpan lalu buka halaman. Klik kanan untuk memuat gambar.
Matikan Mini sebelum memakai JavaScript atau Ctrl+J.</p>
<p>Tanpa alamat server proxy, Ruztpi Browser mengambil halaman sendiri (HTTPS lewat rustls) dan menampilkannya.
Dengan alamat server, setiap halaman diambil oleh Cloudflare Worker milik Anda, dibuang skrip dan
elemen beratnya, gambar diperkecil bila bisa, lalu dikirim ke Pi. Ctrl+J memakai Browser Rendering Cloudflare
untuk menjalankan JavaScript situs di server.</p>
<h3>JavaScript ringan</h3>
<p>Bawaannya mati. Tombol JS menyalakannya untuk situs yang sedang dibuka: klik, menu buka-tutup, formulir, dan isi yang
diambil belakangan. Animasi, canvas, video, iklan, dan pelacak tidak dijalankan. Situs aplikasi besar seperti YouTube
dan Gmail tetap tidak jalan. Skrip yang terlalu berat dihentikan. Situs yang JavaScript-nya menyala diambil langsung,
tidak lewat server proxy.</p>
<p>Bila server proxy tidak bisa dihubungi, halaman galat menyediakan tautan untuk membuka situs secara langsung.</p>"
        .into()
}

#[cfg(test)]
mod mini_tests {
    use super::*;

    #[test]
    fn settings_mini() {
        let c = apply_settings(&Config::default(), b"proxy=contoh.workers.dev&mini=1&render=1&js=1&images=1");
        assert!(c.mini_active() && !c.render && c.js && c.images);
        assert!(settings(&c, None).contains("name=mini value=1 checked"));
        assert!(!apply_settings(&c, b"proxy=&mini=1").mini_active());
        assert!(!apply_settings(&c, b"proxy=contoh.workers.dev").mini);
    }
}
