//! Pengaturan, markah, dan riwayat di ~/.config/rbrowse/.

use std::path::PathBuf;
use url::Url;

#[derive(Clone, Debug)]
pub struct Config {
    /// Alamat server proxy (Cloudflare Worker). Kosong = mode langsung.
    pub proxy: String,
    /// Kunci akses Worker (ACCESS_KEY).
    pub key: String,
    /// Pakai Browser Rendering (JavaScript dijalankan di Cloudflare) untuk semua halaman.
    pub render: bool,
    /// RBML Lite untuk halaman web. Mengalahkan render dan pilihan JS per situs.
    pub mini: bool,
    /// Jalankan JavaScript ringan di semua situs (bawaan mati; bisa dibalik per situs).
    pub js: bool,
    pub images: bool,
    pub css: bool,
    /// Simpan CSS dan gambar di disk.
    pub cache: bool,
    /// Jangan unduh gambar sampai diminta (klik kanan).
    pub lazy_images: bool,
    pub max_images: u32,
    pub font_size: u16,
    pub home: String,
    pub search: String,
    pub user_agent: String,
}

pub const DEFAULT_UA: &str = "Mozilla/5.0 (X11; Linux armv6l) rbrowse/0.1 (seperti Dillo; tanpa JavaScript)";
pub const DEFAULT_SEARCH: &str = "https://lite.duckduckgo.com/lite/?q=%s";

impl Default for Config {
    fn default() -> Config {
        Config {
            proxy: String::new(),
            key: String::new(),
            render: false,
            mini: false,
            js: false,
            images: true,
            css: true,
            cache: true,
            lazy_images: false,
            max_images: 40,
            font_size: 14,
            home: "about:start".into(),
            search: DEFAULT_SEARCH.into(),
            user_agent: DEFAULT_UA.into(),
        }
    }
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("rbrowse")
}

fn yes(v: &str) -> bool {
    matches!(v.trim(), "1" | "ya" | "yes" | "true" | "on")
}

impl Config {
    pub fn load() -> Config {
        let mut c = Config::default();
        let Ok(s) = std::fs::read_to_string(dir().join("config")) else { return c };
        for line in s.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim().to_string();
            match k.trim() {
                "proxy" => c.proxy = v,
                "key" => c.key = v,
                "mini" => c.mini = yes(&v),
                "render" => c.render = yes(&v),
                "js" => c.js = yes(&v),
                "images" => c.images = yes(&v),
                "css" => c.css = yes(&v),
                "cache" => c.cache = yes(&v),
                "lazy_images" => c.lazy_images = yes(&v),
                "max_images" => c.max_images = v.parse().unwrap_or(40).min(500),
                "font_size" => c.font_size = v.parse().unwrap_or(14).clamp(9, 32),
                "home" if !v.is_empty() => c.home = v,
                "search" if v.contains("%s") => c.search = v,
                "user_agent" if !v.is_empty() => c.user_agent = v,
                _ => {}
            }
        }
        c
    }

    pub fn save(&self) -> std::io::Result<()> {
        let d = dir();
        std::fs::create_dir_all(&d)?;
        let b = |v: bool| if v { "1" } else { "0" };
        let s = format!(
            "# Pengaturan rbrowse. proxy kosong = mode langsung (tanpa server).\nproxy={}\nkey={}\nrender={}\nmini={}\njs={}\nimages={}\ncss={}\ncache={}\nlazy_images={}\nmax_images={}\nfont_size={}\nhome={}\nsearch={}\nuser_agent={}\n",
            self.proxy, self.key, b(self.render), b(self.mini), b(self.js), b(self.images), b(self.css), b(self.cache), b(self.lazy_images), self.max_images, self.font_size, self.home, self.search, self.user_agent
        );
        let p = d.join("config");
        let tmp = d.join("config.tmp");
        std::fs::write(&tmp, s)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Berkas berisi kunci akses: hanya pemilik yang boleh membaca.
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(tmp, p)
    }

    pub fn mini_active(&self) -> bool {
        self.mini && !self.proxy.trim().trim_end_matches('/').is_empty()
    }

    /// Apakah JavaScript ringan jalan untuk alamat ini: pilihan per situs, kalau tidak ada ikut pengaturan umum.
    pub fn js_on(&self, url: &Url) -> bool {
        if !matches!(url.scheme(), "http" | "https" | "file") {
            return false;
        }
        let site = site(url);
        read_list("js-sites").into_iter().find(|s| s.0 == site).map(|s| s.1 == "1").unwrap_or(self.js)
    }

    pub fn set_js(&self, url: &Url, on: bool) {
        let site = site(url);
        let mut l = read_list("js-sites");
        l.retain(|s| s.0 != site);
        if on != self.js {
            l.push((site, if on { "1" } else { "0" }.into()));
        }
        write_list("js-sites", &l);
    }

    /// Alamat proxy yang sudah dirapikan, atau None bila kosong.
    pub fn proxy_base(&self) -> Option<String> {
        let p = self.proxy.trim().trim_end_matches('/');
        if p.is_empty() {
            return None;
        }
        Some(if p.starts_with("http://") || p.starts_with("https://") { p.to_string() } else { format!("https://{p}") })
    }
}

/// Nama situs untuk pilihan JavaScript: host tanpa `www.`, atau "file".
pub fn site(url: &Url) -> String {
    match url.host_str() {
        Some(h) => h.strip_prefix("www.").unwrap_or(h).to_ascii_lowercase(),
        None => "file".into(),
    }
}

pub fn read_list(name: &str) -> Vec<(String, String)> {
    std::fs::read_to_string(dir().join(name))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (u, t) = l.split_once('\t').unwrap_or((l, ""));
            (!u.is_empty()).then(|| (u.to_string(), t.to_string()))
        })
        .collect()
}

pub fn write_list(name: &str, items: &[(String, String)]) {
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    let s: String = items.iter().map(|(u, t)| format!("{u}\t{}\n", t.replace(['\t', '\n'], " "))).collect();
    let _ = std::fs::write(d.join(name), s);
}

pub fn add_history(url: &str, title: &str) {
    if url.starts_with("about:") {
        return;
    }
    let mut h = read_list("history");
    h.retain(|(u, _)| u != url);
    h.push((url.to_string(), title.to_string()));
    if h.len() > 500 {
        h.drain(..h.len() - 500);
    }
    write_list("history", &h);
}

pub fn add_download(path: &str, url: &str) {
    let mut d = read_list("downloads");
    d.push((path.to_string(), url.to_string()));
    if d.len() > 100 {
        d.drain(..d.len() - 100);
    }
    write_list("downloads", &d);
}
