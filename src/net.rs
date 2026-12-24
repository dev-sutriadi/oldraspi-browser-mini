//! Jaringan: ambil halaman langsung (rustls) atau lewat proxy Cloudflare Worker, kue (cookie), unduhan,
//! dan dekode gambar. Semua berjalan di utas pekerja agar antarmuka tidak macet.

use crate::config::Config;
use crate::dom::{self, BuildOpts, Doc};
use crate::gfx::{Image, rgb565};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;
use ureq::ResponseExt;
use url::Url;

const HTML_LIMIT: u64 = 8 << 20;
const IMG_LIMIT: u64 = 6 << 20;
const MAX_SRC_PIXELS: u64 = 6_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Via {
    Direct,
    Proxy,
    ProxyRender,
}

pub enum ReqKind {
    Page { post: Option<(Vec<u8>, String)>, render: bool, force_direct: bool },
    Image { idx: u32, max_w: u32, attr_w: Option<u32>, attr_h: Option<u32> },
    /// Simpan berkas ke folder unduhan, atau ke folder sementara untuk dibuka di penampil gambar.
    Save { view: bool },
}

pub struct Req {
    pub tab: u64,
    pub gen: u64,
    pub cur_gen: Arc<AtomicU64>,
    pub url: Url,
    pub kind: ReqKind,
    pub width: i32,
    pub cfg: Arc<Config>,
}

pub struct PageData {
    pub doc: Doc,
    pub url: Url,
    pub via: Via,
    pub status: u16,
    pub note: Option<String>,
}

pub enum Payload {
    Page(Box<PageData>),
    Image(u32, Result<Image, String>),
    Failed(String),
    /// (lokasi berkas, buka di penampil gambar)
    Saved(Result<String, String>, bool),
}

pub struct Resp {
    pub tab: u64,
    pub gen: u64,
    pub payload: Payload,
}

struct Queue {
    q: Mutex<VecDeque<Req>>,
    cv: Condvar,
}

pub struct Net {
    queue: Arc<Queue>,
}

impl Net {
    pub fn new(tx: Sender<Resp>, workers: usize) -> Net {
        let queue = Arc::new(Queue { q: Mutex::new(VecDeque::new()), cv: Condvar::new() });
        for _ in 0..workers {
            let q = queue.clone();
            let tx = tx.clone();
            std::thread::Builder::new()
                .stack_size(4 << 20)
                .spawn(move || {
                    loop {
                        let req = {
                            let mut g = q.q.lock().unwrap();
                            loop {
                                if let Some(r) = g.pop_front() {
                                    break r;
                                }
                                g = q.cv.wait(g).unwrap();
                            }
                        };
                        if req.cur_gen.load(Ordering::Relaxed) != req.gen {
                            continue; // navigasi sudah berganti
                        }
                        let payload = handle(&req);
                        if req.cur_gen.load(Ordering::Relaxed) == req.gen && tx.send(Resp { tab: req.tab, gen: req.gen, payload }).is_err() {
                            return;
                        }
                    }
                })
                .expect("utas jaringan");
        }
        Net { queue }
    }

    pub fn submit(&self, r: Req) {
        let mut g = self.queue.q.lock().unwrap();
        if matches!(r.kind, ReqKind::Page { .. }) {
            g.push_front(r);
        } else {
            g.push_back(r);
        }
        drop(g);
        self.queue.cv.notify_one();
    }

    /// Buang permintaan gambar yang belum dikerjakan untuk tab ini.
    pub fn cancel_tab(&self, tab: u64) {
        self.queue.q.lock().unwrap().retain(|r| r.tab != tab);
    }
}

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        #[allow(deprecated)]
        let crypto = Arc::new(rustls::crypto::ring::default_provider());
        let mut tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::Rustls).unversioned_rustls_crypto_provider(crypto);
        // SSL_CERT_FILE (mis. /etc/ssl/certs/ca-certificates.crt) menggantikan daftar CA bawaan bila diset.
        if let Some(pem) = std::env::var_os("SSL_CERT_FILE").and_then(|p| std::fs::read(p).ok()) {
            let certs: Vec<ureq::tls::Certificate<'static>> = ureq::tls::parse_pem(&pem)
                .filter_map(|i| match i {
                    Ok(ureq::tls::PemItem::Certificate(c)) => Some(c),
                    _ => None,
                })
                .collect();
            if !certs.is_empty() {
                tls = tls.root_certs(ureq::tls::RootCerts::Specific(Arc::new(certs)));
            }
        }
        ureq::Agent::config_builder()
            .tls_config(tls.build())
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_global(Some(Duration::from_secs(120)))
            .build()
            .new_agent()
    })
}

// ---------- Kue (cookie) sederhana, hanya di memori ----------

struct Cookie {
    domain: String,
    host_only: bool,
    path: String,
    name: String,
    value: String,
    secure: bool,
}

fn jar() -> &'static Mutex<Vec<Cookie>> {
    static J: OnceLock<Mutex<Vec<Cookie>>> = OnceLock::new();
    J.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn store_cookie(url: &Url, set: &str) {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let mut parts = set.split(';');
    let Some((name, value)) = parts.next().and_then(|nv| nv.split_once('=')) else { return };
    let mut c = Cookie {
        domain: host.clone(),
        host_only: true,
        path: "/".into(),
        name: name.trim().to_string(),
        value: value.trim().to_string(),
        secure: false,
    };
    let mut expired = false;
    for a in parts {
        let (k, v) = a.split_once('=').unwrap_or((a, ""));
        match k.trim().to_ascii_lowercase().as_str() {
            "domain" => {
                let d = v.trim().trim_start_matches('.').to_ascii_lowercase();
                if host == d || host.ends_with(&format!(".{d}")) {
                    c.domain = d;
                    c.host_only = false;
                } else {
                    return; // domain asing: tolak
                }
            }
            "path" => c.path = v.trim().to_string(),
            "secure" => c.secure = true,
            "max-age" => expired |= v.trim().parse::<i64>().is_ok_and(|n| n <= 0),
            "expires" => expired |= v.contains("1970"),
            _ => {}
        }
    }
    let mut j = jar().lock().unwrap();
    j.retain(|o| !(o.domain == c.domain && o.path == c.path && o.name == c.name));
    if !expired {
        j.push(c);
        if j.len() > 2000 {
            j.remove(0);
        }
    }
}

pub fn cookie_header(url: &Url) -> Option<String> {
    let host = url.host_str()?.to_ascii_lowercase();
    let path = url.path();
    let https = url.scheme() == "https";
    let j = jar().lock().unwrap();
    let v: Vec<String> = j
        .iter()
        .filter(|c| if c.host_only { host == c.domain } else { host == c.domain || host.ends_with(&format!(".{}", c.domain)) })
        .filter(|c| path.starts_with(&c.path) && (!c.secure || https))
        .map(|c| format!("{}={}", c.name, c.value))
        .collect();
    (!v.is_empty()).then(|| v.join("; "))
}

// ---------- Pengambilan ----------

struct Fetched {
    url: Url,
    status: u16,
    ctype: String,
    disposition: String,
    body: ureq::Body,
    via: Via,
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn fetch(req: &Req, url: &Url, post: Option<&(Vec<u8>, String)>, image: bool, render: bool, force_direct: bool) -> Result<Fetched, String> {
    let cfg = &req.cfg;
    let accept = if image {
        "image/jpeg,image/png,image/gif,image/webp;q=0.8,*/*;q=0.1"
    } else {
        "text/html,application/xhtml+xml,text/plain;q=0.9,*/*;q=0.5"
    };
    if let (Some(base), false) = (cfg.proxy_base(), force_direct) {
        let ep = if image { "img" } else { "fetch" };
        let mut purl = format!("{base}/{ep}?url={}&w={}", enc(url.as_str()), req.width.max(100));
        if render {
            purl.push_str("&render=1");
        }
        if !cfg.css {
            purl.push_str("&css=0");
        }
        let mut r = agent().request_builder_for(post.is_some(), &purl);
        r = r.header("X-Key", cfg.key.trim()).header("User-Agent", &cfg.user_agent).header("Accept", accept);
        if let Some(c) = cookie_header(url) {
            r = r.header("X-Cookie", c);
        }
        let res = match post {
            Some((body, ct)) => r.header("Content-Type", ct.as_str()).send(&body[..]),
            None => r.call(),
        }
        .map_err(|e| format!("Server proxy tidak bisa dihubungi ({base}): {e}"))?;
        let h = res.headers();
        let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let perr = get("x-proxy-error");
        if !perr.is_empty() || res.status().as_u16() == 401 {
            let mut res = res;
            let msg = res.body_mut().with_config().limit(4096).read_to_string().unwrap_or_default();
            return Err(format!("Server proxy menolak permintaan: {}", if msg.is_empty() { perr } else { msg }));
        }
        for v in h.get_all("x-set-cookie") {
            if let Ok(s) = v.to_str() {
                if let Some((u, c)) = s.split_once(' ') {
                    if let Ok(u) = Url::parse(u) {
                        store_cookie(&u, c);
                    }
                }
            }
        }
        let final_url = Url::parse(&get("x-final-url")).unwrap_or_else(|_| url.clone());
        let status = get("x-upstream-status").parse().unwrap_or(res.status().as_u16());
        let ctype = get("content-type");
        let disposition = get("content-disposition");
        let via = if render { Via::ProxyRender } else { Via::Proxy };
        return Ok(Fetched { url: final_url, status, ctype, disposition, body: res.into_body(), via });
    }

    let mut cur = url.clone();
    let mut post = post.cloned();
    for _ in 0..10 {
        if !matches!(cur.scheme(), "http" | "https") {
            return Err(format!("Skema tidak didukung: {}", cur.scheme()));
        }
        let mut r = agent().request_builder_for(post.is_some(), cur.as_str());
        r = r
            .header("User-Agent", &cfg.user_agent)
            .header("Accept", accept)
            .header("Accept-Language", "id,en;q=0.8");
        if let Some(c) = cookie_header(&cur) {
            r = r.header("Cookie", c);
        }
        let res = match &post {
            Some((body, ct)) => r.header("Content-Type", ct.as_str()).send(&body[..]),
            None => r.call(),
        }
        .map_err(|e| net_err(&cur, e))?;
        for v in res.headers().get_all("set-cookie") {
            if let Ok(s) = v.to_str() {
                store_cookie(&cur, s);
            }
        }
        let st = res.status().as_u16();
        if (300..400).contains(&st) {
            if let Some(loc) = res.headers().get("location").and_then(|v| v.to_str().ok()) {
                if let Ok(next) = cur.join(loc) {
                    if st != 307 && st != 308 {
                        post = None;
                    }
                    cur = next;
                    continue;
                }
            }
        }
        let _ = res.get_uri();
        let get = |k: &str| res.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let (ctype, disposition) = (get("content-type"), get("content-disposition"));
        return Ok(Fetched { url: cur, status: st, ctype, disposition, body: res.into_body(), via: Via::Direct });
    }
    Err("Terlalu banyak pengalihan (redirect)".into())
}

trait ReqFor {
    fn request_builder_for(&self, post: bool, url: &str) -> AnyReq;
}

/// ureq memakai tipe berbeda untuk GET dan POST; bungkus keduanya.
enum AnyReq {
    Get(ureq::RequestBuilder<ureq::typestate::WithoutBody>),
    Post(ureq::RequestBuilder<ureq::typestate::WithBody>),
}

impl AnyReq {
    fn header(self, k: &str, v: impl AsRef<str>) -> AnyReq {
        match self {
            AnyReq::Get(r) => AnyReq::Get(r.header(k, v.as_ref())),
            AnyReq::Post(r) => AnyReq::Post(r.header(k, v.as_ref())),
        }
    }
    fn call(self) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        match self {
            AnyReq::Get(r) => r.call(),
            AnyReq::Post(r) => r.send_empty(),
        }
    }
    fn send(self, body: &[u8]) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        match self {
            AnyReq::Get(r) => r.call(),
            AnyReq::Post(r) => r.send(body),
        }
    }
}

impl ReqFor for ureq::Agent {
    fn request_builder_for(&self, post: bool, url: &str) -> AnyReq {
        if post { AnyReq::Post(self.post(url)) } else { AnyReq::Get(self.get(url)) }
    }
}

fn net_err(u: &Url, e: ureq::Error) -> String {
    let host = u.host_str().unwrap_or("");
    match e {
        ureq::Error::HostNotFound => format!("Nama server {host} tidak ditemukan (periksa alamat atau koneksi internet)"),
        ureq::Error::Timeout(_) => format!("Waktu habis saat menghubungi {host}"),
        ureq::Error::Io(e) => format!("Gagal terhubung ke {host}: {e}"),
        ureq::Error::Tls(e) => format!("Galat TLS dengan {host}: {e}"),
        ureq::Error::Rustls(e) => format!("Galat TLS dengan {host}: {e}"),
        e => format!("Gagal mengambil {host}: {e}"),
    }
}

// ---------- Penanganan permintaan ----------

fn handle(req: &Req) -> Payload {
    match &req.kind {
        ReqKind::Page { post, render, force_direct } => match load_page(req, post.as_ref(), *render, *force_direct) {
            Ok(p) => Payload::Page(Box::new(p)),
            Err(e) => Payload::Failed(e),
        },
        ReqKind::Image { idx, max_w, attr_w, attr_h } => {
            let r = load_image(req, *max_w, *attr_w, *attr_h);
            Payload::Image(*idx, r)
        }
        ReqKind::Save { view } => Payload::Saved(save(req, *view), *view),
    }
}

pub fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn load_page(req: &Req, post: Option<&(Vec<u8>, String)>, render: bool, force_direct: bool) -> Result<PageData, String> {
    let url = &req.url;
    let render = render && req.cfg.proxy_base().is_some() && !force_direct;
    let mut f = fetch(req, url, post, false, render, force_direct)?;
    let ct = f.ctype.to_ascii_lowercase();
    let mime = ct.split(';').next().unwrap_or("").trim().to_string();
    let attach = f.disposition.to_ascii_lowercase().starts_with("attachment");
    let opts = BuildOpts { width: req.width, css: req.cfg.css, font_size: req.cfg.font_size };
    let is_html = mime.is_empty() || mime.contains("html") || mime == "application/xml";
    let is_text = mime.starts_with("text/") || mime == "application/json" || mime.ends_with("+json") || mime == "application/javascript";
    if !attach && mime.starts_with("image/") && !mime.contains("svg") {
        let html = format!("<title>{0}</title><body style='text-align:center'><img src=\"{0}\">", html_escape(f.url.as_str()));
        let doc = dom::build(&html, &f.url, &opts, |_| None);
        return Ok(PageData { doc, url: f.url, via: f.via, status: f.status, note: None });
    }
    if attach || !(is_html || is_text) {
        let path = download(&mut f)?;
        let html = format!(
            "<title>Unduhan selesai</title><h2>Berkas disimpan</h2><p>{}</p><p>dari <a href=\"{u}\">{u}</a></p>",
            html_escape(&path),
            u = html_escape(f.url.as_str())
        );
        let doc = dom::build(&html, &f.url, &opts, |_| None);
        return Ok(PageData { doc, url: f.url, via: f.via, status: f.status, note: Some(format!("Diunduh ke {path}")) });
    }
    let bytes = f.body.with_config().limit(HTML_LIMIT).read_to_vec().map_err(|e| format!("Gagal membaca halaman: {e}"))?;
    let text = decode_text(&bytes, &ct);
    drop(bytes);
    let html = if is_html { text } else { format!("<pre>{}</pre>", html_escape(&text)) };
    let via = f.via;
    let final_url = f.url.clone();
    let doc = dom::build(&html, &final_url, &opts, |u| {
        let r = fetch(req, u, None, false, false, force_direct).ok()?;
        if !(200..300).contains(&r.status) {
            return None;
        }
        let mut b = r.body;
        let v = b.with_config().limit(600_000).read_to_vec().ok()?;
        Some(decode_text(&v, &r.ctype))
    });
    Ok(PageData { doc, url: final_url, via, status: f.status, note: None })
}

/// Teks UTF-8 dari byte, mengenali windows-1252/latin-1 dari header atau <meta charset>.
pub fn decode_text(b: &[u8], ctype: &str) -> String {
    let b = b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b);
    let mut cs = ctype.to_ascii_lowercase().split("charset=").nth(1).map(|s| s.trim_matches(['"', ' ', ';']).to_string());
    if cs.is_none() {
        let head = String::from_utf8_lossy(&b[..b.len().min(2048)]).to_ascii_lowercase();
        if let Some(i) = head.find("charset=") {
            let rest = head[i + 8..].trim_start_matches(['"', '\'']);
            cs = Some(rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect());
        }
    }
    let single = cs.as_deref().is_some_and(|c| matches!(c, "iso-8859-1" | "latin1" | "windows-1252" | "cp1252" | "us-ascii" | "iso-8859-15"));
    if single && std::str::from_utf8(b).is_err() {
        const HI: [u16; 32] = [
            0x20ac, 0x81, 0x201a, 0x192, 0x201e, 0x2026, 0x2020, 0x2021, 0x2c6, 0x2030, 0x160, 0x2039, 0x152, 0x8d, 0x17d, 0x8f, 0x90, 0x2018, 0x2019,
            0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x2dc, 0x2122, 0x161, 0x203a, 0x153, 0x9d, 0x17e, 0x178,
        ];
        return b
            .iter()
            .map(|&c| if (0x80..0xa0).contains(&c) { char::from_u32(HI[(c - 0x80) as usize] as u32).unwrap_or('?') } else { c as char })
            .collect();
    }
    String::from_utf8_lossy(b).into_owned()
}

fn save(req: &Req, view: bool) -> Result<String, String> {
    let mut f = fetch(req, &req.url, None, view, false, false)?;
    if !(200..300).contains(&f.status) {
        return Err(format!("HTTP {}", f.status));
    }
    if view {
        let dir = std::env::temp_dir().join(format!("rbrowse-{}", std::process::id()));
        write_body(&mut f, &dir)
    } else {
        download(&mut f)
    }
}

fn download_dir() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    std::env::var("XDG_DOWNLOAD_DIR").ok().map(std::path::PathBuf::from).unwrap_or_else(|| {
        let u = std::path::Path::new(&home).join("Unduhan");
        if u.is_dir() { u } else { std::path::Path::new(&home).join("Downloads") }
    })
}

/// Simpan unduhan dan catat di daftar unduhan.
fn download(f: &mut Fetched) -> Result<String, String> {
    let url = f.url.to_string();
    let path = write_body(f, &download_dir())?;
    crate::config::add_download(&path, &url);
    Ok(path)
}

fn write_body(f: &mut Fetched, dir: &std::path::Path) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Tidak bisa membuat folder unduhan: {e}"))?;
    let mut name = f
        .disposition
        .split(';')
        .find_map(|p| p.trim().strip_prefix("filename=").map(|s| s.trim_matches('"').to_string()))
        .or_else(|| f.url.path_segments().and_then(|mut s| s.next_back().map(str::to_string)))
        .unwrap_or_default();
    name = name.replace(['/', '\\', '\0'], "_");
    if name.is_empty() || name.starts_with('.') {
        name = format!("unduhan{name}");
    }
    let mut path = dir.join(&name);
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("{n}-{name}"));
        n += 1;
    }
    let mut file = std::fs::File::create(&path).map_err(|e| format!("Tidak bisa menulis {}: {e}", path.display()))?;
    let mut rd = f.body.with_config().limit(4 << 30).reader();
    std::io::copy(&mut rd, &mut file).map_err(|e| format!("Unduhan terputus: {e}"))?;
    Ok(path.display().to_string())
}

// ---------- Gambar ----------

fn b64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        } as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn load_image(req: &Req, max_w: u32, aw: Option<u32>, ah: Option<u32>) -> Result<Image, String> {
    let bytes = if req.url.scheme() == "file" {
        let p = req.url.to_file_path().map_err(|_| "alamat berkas rusak")?;
        let m = std::fs::metadata(&p).map_err(|e| e.to_string())?;
        if m.len() > IMG_LIMIT {
            return Err("gambar terlalu besar".into());
        }
        std::fs::read(p).map_err(|e| e.to_string())?
    } else if req.url.scheme() == "data" {
        let s = req.url.as_str();
        let (meta, data) = s.split_once(',').ok_or("data URL rusak")?;
        if !meta.ends_with(";base64") {
            return Err("data URL tanpa base64".into());
        }
        let data = url::form_urlencoded::parse(format!("x={data}").as_bytes()).next().map(|p| p.1.into_owned()).unwrap_or_default();
        b64(&data).ok_or("base64 rusak")?
    } else {
        let f = fetch(req, &req.url, None, true, false, false)?;
        if !(200..300).contains(&f.status) {
            return Err(format!("HTTP {}", f.status));
        }
        let mut body = f.body;
        body.with_config().limit(IMG_LIMIT).read_to_vec().map_err(|e| e.to_string())?
    };
    decode_image(&bytes, max_w, aw, ah)
}

/// Ukuran tujuan: ikuti atribut width/height bila ada, tidak melebihi max_w.
fn target(nw: u32, nh: u32, max_w: u32, aw: Option<u32>, ah: Option<u32>) -> (u32, u32) {
    let (mut w, mut h) = match (aw, ah) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, (nh as u64 * w as u64 / nw.max(1) as u64) as u32),
        (None, Some(h)) => ((nw as u64 * h as u64 / nh.max(1) as u64) as u32, h),
        (None, None) => (nw, nh),
    };
    if w > max_w {
        h = (h as u64 * max_w as u64 / w as u64) as u32;
        w = max_w;
    }
    (w.max(1), h.max(1))
}

pub fn decode_image(b: &[u8], max_w: u32, aw: Option<u32>, ah: Option<u32>) -> Result<Image, String> {
    let max_w = max_w.max(16);
    if b.starts_with(&[0xff, 0xd8]) {
        let mut d = jpeg_decoder::Decoder::new(std::io::Cursor::new(b));
        d.read_info().map_err(|e| format!("JPEG: {e}"))?;
        let info = d.info().ok_or("JPEG tanpa info")?;
        let (tw, th) = target(info.width as u32, info.height as u32, max_w, aw, ah);
        let (sw, sh) = d.scale(tw.min(65535) as u16, th.min(65535) as u16).map_err(|e| format!("JPEG: {e}"))?;
        let px = d.decode().map_err(|e| format!("JPEG: {e}"))?;
        let info = d.info().unwrap();
        let ch = match info.pixel_format {
            jpeg_decoder::PixelFormat::L8 => 1,
            jpeg_decoder::PixelFormat::L16 => 2,
            jpeg_decoder::PixelFormat::RGB24 => 3,
            jpeg_decoder::PixelFormat::CMYK32 => 4,
        };
        let get = |i: usize| -> (u8, u8, u8, u8) {
            match ch {
                1 => (px[i], px[i], px[i], 255),
                2 => (px[i * 2], px[i * 2], px[i * 2], 255),
                3 => (px[i * 3], px[i * 3 + 1], px[i * 3 + 2], 255),
                _ => {
                    let (c, m, y, k) = (px[i * 4] as u32, px[i * 4 + 1] as u32, px[i * 4 + 2] as u32, px[i * 4 + 3] as u32);
                    ((c * k / 255) as u8, (m * k / 255) as u8, (y * k / 255) as u8, 255)
                }
            }
        };
        return Ok(resample(sw as u32, sh as u32, tw, th, get));
    }
    if b.starts_with(b"\x89PNG") {
        let mut dec = png::Decoder::new(std::io::Cursor::new(b));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut r = dec.read_info().map_err(|e| format!("PNG: {e}"))?;
        let (w, h) = (r.info().width, r.info().height);
        if w as u64 * h as u64 > MAX_SRC_PIXELS {
            return Err("gambar terlalu besar".into());
        }
        let mut buf = vec![0; r.output_buffer_size().ok_or("PNG terlalu besar")?];
        let fi = r.next_frame(&mut buf).map_err(|e| format!("PNG: {e}"))?;
        let ch = match fi.color_type {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            _ => 4,
        };
        let stride = fi.line_size;
        let (tw, th) = target(w, h, max_w, aw, ah);
        let get = |i: usize| {
            let (x, y) = (i % w as usize, i / w as usize);
            let o = y * stride + x * ch;
            match ch {
                1 => (buf[o], buf[o], buf[o], 255),
                2 => (buf[o], buf[o], buf[o], buf[o + 1]),
                3 => (buf[o], buf[o + 1], buf[o + 2], 255),
                _ => (buf[o], buf[o + 1], buf[o + 2], buf[o + 3]),
            }
        };
        return Ok(resample(w, h, tw, th, get));
    }
    if b.starts_with(b"GIF8") {
        let mut o = gif::DecodeOptions::new();
        o.set_color_output(gif::ColorOutput::RGBA);
        let mut d = o.read_info(std::io::Cursor::new(b)).map_err(|e| format!("GIF: {e}"))?;
        let (w, h) = (d.width() as u32, d.height() as u32);
        if w as u64 * h as u64 > MAX_SRC_PIXELS {
            return Err("gambar terlalu besar".into());
        }
        let f = d.read_next_frame().map_err(|e| format!("GIF: {e}"))?.ok_or("GIF kosong")?;
        // Tempel bingkai pertama pada kanvas putih seukuran layar logis GIF.
        let mut canvas = vec![255u8; (w * h * 4) as usize];
        for yy in 0..f.height as u32 {
            for xx in 0..f.width as u32 {
                let (cx, cy) = (xx + f.left as u32, yy + f.top as u32);
                if cx < w && cy < h {
                    let s = ((yy * f.width as u32 + xx) * 4) as usize;
                    let dd = ((cy * w + cx) * 4) as usize;
                    canvas[dd..dd + 4].copy_from_slice(&f.buffer[s..s + 4]);
                }
            }
        }
        let (tw, th) = target(w, h, max_w, aw, ah);
        return Ok(resample(w, h, tw, th, |i| (canvas[i * 4], canvas[i * 4 + 1], canvas[i * 4 + 2], canvas[i * 4 + 3])));
    }
    if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        let mut d = image_webp::WebPDecoder::new(std::io::Cursor::new(b)).map_err(|e| format!("WebP: {e}"))?;
        let (w, h) = d.dimensions();
        if w as u64 * h as u64 > MAX_SRC_PIXELS {
            return Err("gambar terlalu besar".into());
        }
        let mut buf = vec![0u8; d.output_buffer_size().ok_or("WebP terlalu besar")?];
        d.read_image(&mut buf).map_err(|e| format!("WebP: {e}"))?;
        let ch = if d.has_alpha() { 4 } else { 3 };
        let (tw, th) = target(w, h, max_w, aw, ah);
        return Ok(resample(w, h, tw, th, |i| {
            let o = i * ch;
            (buf[o], buf[o + 1], buf[o + 2], if ch == 4 { buf[o + 3] } else { 255 })
        }));
    }
    Err("format gambar tidak didukung (SVG/AVIF)".into())
}

/// Perkecil (rata-rata kotak) atau perbesar (tetangga terdekat) ke tw x th, alfa dicampur dengan putih.
fn resample(sw: u32, sh: u32, tw: u32, th: u32, get: impl Fn(usize) -> (u8, u8, u8, u8)) -> Image {
    let (tw, th) = (tw.max(1), th.max(1));
    let mut px = Vec::with_capacity((tw * th) as usize);
    for ty in 0..th {
        let y0 = (ty as u64 * sh as u64 / th as u64) as u32;
        let y1 = (((ty + 1) as u64 * sh as u64 / th as u64) as u32).max(y0 + 1).min(sh);
        for tx in 0..tw {
            let x0 = (tx as u64 * sw as u64 / tw as u64) as u32;
            let x1 = (((tx + 1) as u64 * sw as u64 / tw as u64) as u32).max(x0 + 1).min(sw);
            // Batasi jumlah sampel per piksel agar tetap cepat di CPU lambat.
            let (stepx, stepy) = (((x1 - x0) / 4).max(1), ((y1 - y0) / 4).max(1));
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            let mut y = y0;
            while y < y1 {
                let mut x = x0;
                while x < x1 {
                    let (pr, pg, pb, pa) = get((y * sw + x) as usize);
                    let a = pa as u32;
                    r += (pr as u32 * a + 255 * (255 - a)) / 255;
                    g += (pg as u32 * a + 255 * (255 - a)) / 255;
                    b += (pb as u32 * a + 255 * (255 - a)) / 255;
                    n += 1;
                    x += stepx;
                }
                y += stepy;
            }
            let n = n.max(1);
            px.push(rgb565((r / n) as u8, (g / n) as u8, (b / n) as u8));
        }
    }
    Image { w: tw, h: th, px }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies() {
        let u = Url::parse("https://www.contoh.id/a/b").unwrap();
        store_cookie(&u, "sid=123; Path=/; Domain=contoh.id; Secure");
        store_cookie(&u, "x=1; Domain=jahat.com");
        assert_eq!(cookie_header(&Url::parse("https://contoh.id/").unwrap()).as_deref(), Some("sid=123"));
        assert_eq!(cookie_header(&Url::parse("http://contoh.id/").unwrap()), None);
        assert_eq!(cookie_header(&Url::parse("https://jahat.com/").unwrap()), None);
    }

    #[test]
    fn latin1() {
        assert_eq!(decode_text(b"caf\xe9 \x80", "text/html; charset=ISO-8859-1"), "café €");
        assert_eq!(decode_text("café".as_bytes(), "text/html; charset=iso-8859-1"), "café");
    }

    #[test]
    fn base64() {
        assert_eq!(b64("aGVsbG8=").unwrap(), b"hello");
    }
}
