//! JavaScript ringan: menjalankan skrip halaman dengan QuickJS di utas sendiri.
//!
//! Tujuannya hal-hal dasar (klik, buka-tutup, formulir, mengambil data), bukan aplikasi web besar.
//! Utas ini memegang pohon halaman; setiap kali skrip mengubahnya, tampilan baru (`Doc`) dikirim ke
//! antarmuka. Skrip yang terlalu lama atau terlalu rakus memori dihentikan, dan antarmuka tidak ikut macet.

use crate::config::Config;
use crate::css::Query;
use crate::dom::{self, BuildOpts, Doc, Live, Script, Styles};
use crate::net::{self, Payload, Resp};
use crate::tree::{Data, NONE, Tree};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use url::Url;

/// Batas memori mesin JavaScript per halaman.
const MEM: usize = 24 << 20;
const STACK: usize = 512 << 10;
const THREAD_STACK: usize = 3 << 20;
/// Batas waktu: satu skrip, semua skrip saat memuat, dan satu tindakan pengguna.
const T_SCRIPT: Duration = Duration::from_secs(6);
const T_LOAD: Duration = Duration::from_secs(20);
const T_EVENT: Duration = Duration::from_secs(4);
/// Skrip luar yang lebih besar dari ini dilewati.
const MAX_SCRIPT: u64 = 512 << 10;
const MAX_TOTAL: usize = 1 << 20;
const MAX_SCRIPTS: usize = 30;
/// Halaman yang melewati batas waktu sebanyak ini dianggap terlalu berat; skripnya dimatikan.
const MAX_STRIKES: u32 = 2;
const MAX_NODES: usize = 60_000;
const MAX_FETCHES: u32 = 100;

/// Iklan, pelacak, dan statistik: tidak pernah diambil.
const BLOCK: &[&str] = &[
    "googletagmanager.", "google-analytics.", "googlesyndication.", "doubleclick.", "googleadservices.", "adservice.google", "connect.facebook.",
    "facebook.com/tr", "hotjar.", "clarity.ms", "segment.io", "segment.com/analytics", "mixpanel.", "amplitude.", "fullstory.", "newrelic.",
    "nr-data.net", "criteo.", "taboola.", "outbrain.", "adnxs.", "amazon-adsystem.", "scorecardresearch.", "quantserve.", "chartbeat.", "matomo.",
    "cloudflareinsights.", "onesignal.", "histats.", "statcounter.", "adsbygoogle", "sentry.io", "browser.sentry-cdn.", "bat.bing.", "analytics.tiktok.",
    "yandex.ru/metrika", "optimizely.", "intercom.", "popads.", "propellerads.", "mgid.",
];

pub fn blocked(u: &Url) -> bool {
    let s = u.as_str().to_ascii_lowercase();
    BLOCK.iter().any(|b| s.contains(b))
}

/// Semua yang dibutuhkan untuk menjalankan ulang halaman dengan JavaScript.
pub struct Boot {
    pub html: String,
    pub css: HashMap<Url, String>,
    pub width: i32,
}

pub enum Cmd {
    /// Tindakan pengguna pada node. `live` berisi isi formulir saat ini.
    Event { seq: u64, kind: &'static str, node: u32, key: String, live: Vec<(u32, Live)> },
    Net { id: u32, res: Result<net::JsReply, String> },
    Script { node: u32, src: Option<String> },
    Quit,
}

pub enum Out {
    Update { doc: Box<Doc>, seq: u64 },
    /// Tidak ada pekerjaan tersisa sampai tindakan berikutnya. (urutan terakhir, ringkasan)
    Idle { seq: u64 },
    /// mode: 0 = biasa, 1 = ganti entri riwayat, 2 = muat ulang
    Nav { url: String, mode: u8 },
    Submit { form: u32, btn: u32 },
    Alert(String),
    /// Mesin gagal disiapkan.
    Dead(String),
}

/// Pegangan di sisi antarmuka. Melepasnya menghentikan utas.
pub struct Session {
    tx: Sender<Cmd>,
    pub seq: u64,
    pub acked: u64,
    pub idle: bool,
    /// Skrip awal sudah selesai; sebelum itu klik diproses tanpa JavaScript.
    pub ready: bool,
}

impl Session {
    pub fn send(&mut self, kind: &'static str, node: u32, key: String, live: Vec<(u32, Live)>) {
        self.seq += 1;
        self.idle = false;
        let _ = self.tx.send(Cmd::Event { seq: self.seq, kind, node, key, live });
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
    }
}

pub struct Ctx {
    pub tab: u64,
    pub gen: u64,
    pub cur_gen: Arc<AtomicU64>,
    pub cfg: Arc<Config>,
    pub url: Url,
    pub out: Sender<Resp>,
}

pub fn spawn(boot: Boot, ctx: Ctx) -> Option<Session> {
    let (tx, rx) = channel();
    let tx2 = tx.clone();
    std::thread::Builder::new().name("js".into()).stack_size(THREAD_STACK).spawn(move || run(boot, ctx, tx2, rx)).ok()?;
    Some(Session { tx, seq: 0, acked: 0, idle: false, ready: false })
}

// ---------- Mesin ----------

#[repr(C)]
struct RbJs {
    _p: [u8; 0],
}

unsafe extern "C" {
    fn rb_js_new(opaque: *mut c_void, mem: usize, stack: usize) -> *mut RbJs;
    fn rb_js_eval(j: *mut RbJs, src: *const c_char, len: usize, name: *const c_char, res: *mut *mut c_char) -> c_int;
    fn rb_js_jobs(j: *mut RbJs) -> c_int;
    fn rb_js_mem(j: *mut RbJs) -> usize;
    fn rb_js_free_str(s: *mut c_char);
    fn rb_js_free(j: *mut RbJs);
}

struct Host {
    t: Tree,
    ctx: Ctx,
    script: Script,
    styles: Styles,
    dirty: bool,
    deadline: Instant,
    out: String,
    acts: Vec<Out>,
    /// (id, spesifikasi, isi) yang menunggu dikirim ke jaringan.
    fetches: Vec<(u32, String, Option<String>)>,
    scripts: Vec<(u32, Url)>,
    /// document.write() dari skrip yang sedang berjalan.
    written: String,
    /// Berapa kali batas waktu terlewati.
    strikes: u32,
    log: bool,
}

struct Engine {
    js: *mut RbJs,
    host: *mut Host,
}

impl Engine {
    fn new(host: Host) -> Option<Engine> {
        let host = Box::into_raw(Box::new(host));
        let js = unsafe { rb_js_new(host.cast(), MEM, STACK) };
        let e = Engine { js, host };
        if js.is_null() {
            return None;
        }
        e.host().deadline = Instant::now() + T_LOAD;
        match e.eval(include_str!("dom.js"), "dom.js") {
            Ok(_) => Some(e),
            Err(m) => {
                eprintln!("rbrowse: dom.js: {m}");
                None
            }
        }
    }

    /// Jangan simpan pinjaman ini melewati eval(): selama skrip berjalan, `Host` dipakai oleh rb_js_host.
    #[allow(clippy::mut_from_ref)]
    fn host(&self) -> &mut Host {
        unsafe { &mut *self.host }
    }

    fn eval(&self, src: &str, name: &str) -> Result<String, String> {
        // QuickJS menuntut NUL di akhir; NUL di tengah skrip tidak sah.
        let c = CString::new(src.replace('\0', " ")).unwrap();
        let name = CString::new(name.replace('\0', "")).unwrap();
        let mut res: *mut c_char = std::ptr::null_mut();
        let rc = unsafe { rb_js_eval(self.js, c.as_ptr(), c.as_bytes().len(), name.as_ptr(), &mut res) };
        let s = if res.is_null() {
            String::new()
        } else {
            let s = unsafe { CStr::from_ptr(res) }.to_string_lossy().into_owned();
            unsafe { rb_js_free_str(res) };
            s
        };
        if rc == 0 { Ok(s) } else { Err(s) }
    }

    /// Panggil skrip dengan batas waktu, lalu selesaikan antrean Promise.
    fn call(&self, src: &str, name: &str, limit: Duration) {
        self.host().deadline = Instant::now() + limit;
        let r = self.eval(src, name);
        unsafe { rb_js_jobs(self.js) };
        if Instant::now() > self.host().deadline {
            self.host().strikes += 1;
        }
        if let Err(m) = r {
            if self.host().log {
                eprintln!("js: {name}: {m}");
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe {
            if !self.js.is_null() {
                rb_js_free(self.js);
            }
            drop(Box::from_raw(self.host));
        }
    }
}

fn lit(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\u{2028}' => o.push_str("\\u2028"),
            '\u{2029}' => o.push_str("\\u2029"),
            '\0' => o.push_str("\\0"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

// ---------- Utas halaman ----------

fn run(boot: Boot, ctx: Ctx, self_tx: Sender<Cmd>, rx: Receiver<Cmd>) {
    let start = Instant::now();
    let log = std::env::var_os("RBROWSE_JSLOG").is_some();
    let opts = BuildOpts { width: boot.width, css: ctx.cfg.css, font_size: ctx.cfg.font_size };
    let tree = Tree::parse(&boot.html, true);
    let css = boot.css;
    drop(boot.html);
    let (cfg, url, out) = (ctx.cfg.clone(), ctx.url.clone(), ctx.out.clone());
    let (tab, gen, cur_gen) = (ctx.tab, ctx.gen, ctx.cur_gen.clone());
    let alive = move || cur_gen.load(Ordering::Relaxed) == gen;
    let send = move |o: Out| out.send(Resp { tab, gen, payload: Payload::Js(o) }).is_ok();
    let host = Host {
        t: tree,
        ctx,
        script: Script::default(),
        styles: Styles::default(),
        dirty: true,
        deadline: start,
        out: String::new(),
        acts: Vec::new(),
        fetches: Vec::new(),
        scripts: Vec::new(),
        written: String::new(),
        strikes: 0,
        log,
    };
    let Some(js) = Engine::new(host) else {
        send(Out::Dead("Mesin JavaScript gagal disiapkan.".into()));
        return;
    };

    // Bangun tampilan bila berubah, lalu teruskan tindakan (navigasi, kirim formulir).
    let flush = |seq: u64| -> bool {
        let h = js.host();
        if h.strikes >= MAX_STRIKES {
            send(Out::Dead("JavaScript di halaman ini terlalu berat dan dihentikan. Halaman tetap bisa dibaca tanpa JavaScript.".into()));
            return false;
        }
        if h.dirty {
            h.dirty = false;
            let mut doc = dom::build_tree(&h.t, &url, &opts, Some(&h.script), &mut h.styles, |u| css.get(u).cloned());
            doc.refresh = None;
            if !send(Out::Update { doc: Box::new(doc), seq }) {
                return false;
            }
        }
        std::mem::take(&mut h.acts).into_iter().all(&send)
    };

    // Lembar gaya disiapkan dulu: getComputedStyle dalam skrip awal membutuhkannya.
    {
        let h = js.host();
        dom::build_tree(&h.t, &url, &opts, Some(&h.script), &mut h.styles, |u| css.get(u).cloned());
    }

    // Skrip awal, berurutan seperti `defer`.
    let mut list = Vec::new();
    {
        let t = &js.host().t;
        t.walk(0, &mut |n| {
            if t.tag(n) == "script" {
                list.push(n);
            }
            true
        });
    }
    let (mut total, mut done) = (0usize, 0usize);
    for n in list {
        if !alive() {
            return;
        }
        let left = T_LOAD.saturating_sub(start.elapsed());
        if left.is_zero() || done >= MAX_SCRIPTS || js.host().strikes >= MAX_STRIKES {
            break;
        }
        let (src, name) = {
            let h = js.host();
            let ty = h.t.attr(n, "type").unwrap_or("").to_ascii_lowercase();
            if !(ty.is_empty() || ty.contains("javascript") || ty.contains("ecmascript")) {
                continue; // module, json, templat
            }
            match h.t.attr(n, "src") {
                Some(s) => {
                    let Some(u) = h.base().join(s.trim()).ok().filter(|u| !blocked(u)) else { continue };
                    match net::script_text(&cfg, &url, &u, MAX_SCRIPT) {
                        Ok(s) => (s, u.to_string()),
                        Err(e) => {
                            if log {
                                eprintln!("js: {u}: {e}");
                            }
                            continue;
                        }
                    }
                }
                None => (h.t.text_of(n), format!("skrip-{n}")),
            }
        };
        total += src.len();
        if total > MAX_TOTAL {
            break;
        }
        done += 1;
        let t0 = Instant::now();
        js.call(&format!("__rb.cur({n})"), "cur", T_SCRIPT);
        js.call(&src, &name, left.min(T_SCRIPT));
        js.call("__rb.cur(-1)", "cur", T_SCRIPT);
        if log {
            eprintln!("js: {name}: {} byte, {:?}", src.len(), t0.elapsed());
        }
        let h = js.host();
        if !h.written.is_empty() {
            let w = std::mem::take(&mut h.written);
            let f = h.t.fragment(&w, "body");
            let p = h.t.nodes[n as usize].parent;
            if p != NONE {
                let _ = h.t.insert(p, f, n);
            }
        }
    }
    if js.host().strikes < MAX_STRIKES {
        js.call("__rb.ready()", "ready", T_EVENT);
        // Pewaktu yang sudah jatuh tempo (setTimeout 0) ikut ke tampilan pertama.
        js.call("__rb.tick()", "tick", T_EVENT);
    }
    let mut fetches = 0u32;
    let mut inflight = 0u32;
    // Kirim permintaan jaringan yang diminta skrip ke utas kecil, satu per permintaan.
    let mut pump = |inflight: &mut u32| {
        let h = js.host();
        for (id, spec, body) in std::mem::take(&mut h.fetches) {
            fetches += 1;
            let (tx, cfg, url) = (self_tx.clone(), cfg.clone(), url.clone());
            *inflight += 1;
            if fetches > MAX_FETCHES || *inflight > 6 {
                let _ = tx.send(Cmd::Net { id, res: Err("terlalu banyak permintaan".into()) });
                continue;
            }
            let job = move || {
                let res = net::js_fetch(&cfg, &url, &spec, body.as_deref());
                let _ = tx.send(Cmd::Net { id, res });
            };
            if std::thread::Builder::new().stack_size(512 << 10).spawn(job).is_err() {
                let _ = self_tx.send(Cmd::Net { id, res: Err("utas jaringan gagal dibuat".into()) });
            }
        }
        for (node, u) in std::mem::take(&mut h.scripts) {
            done += 1;
            *inflight += 1;
            let (tx, cfg, url) = (self_tx.clone(), cfg.clone(), url.clone());
            if done > MAX_SCRIPTS || blocked(&u) {
                let _ = tx.send(Cmd::Script { node, src: None });
                continue;
            }
            let job = move || {
                let src = net::script_text(&cfg, &url, &u, MAX_SCRIPT).ok();
                let _ = tx.send(Cmd::Script { node, src });
            };
            if std::thread::Builder::new().stack_size(512 << 10).spawn(job).is_err() {
                let _ = self_tx.send(Cmd::Script { node, src: None });
            }
        }
    };
    pump(&mut inflight);
    if log {
        eprintln!("js: siap {:?}, memori mesin {} KB, node {}", start.elapsed(), unsafe { rb_js_mem(js.js) } / 1024, js.host().t.nodes.len());
    }
    let mut seq = 0;
    js.host().dirty = true;
    if !flush(seq) {
        return;
    }

    loop {
        if !alive() {
            return;
        }
        js.host().deadline = Instant::now() + T_EVENT;
        let next: f64 = js.eval("__rb.next()", "next").ok().and_then(|s| s.parse().ok()).unwrap_or(-1.0);
        let msg = if next >= 0.0 {
            // Paling cepat 20 kali per detik, supaya pewaktu tidak menghabiskan CPU.
            match rx.recv_timeout(Duration::from_millis((next as u64).clamp(50, 60_000))) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(_) => return,
            }
        } else {
            if inflight == 0 && !send(Out::Idle { seq }) {
                return;
            }
            match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            }
        };
        match msg {
            Some(Cmd::Event { seq: s, kind, node, key, live }) => {
                seq = s;
                js.host().script.live.extend(live);
                js.call(&format!("__rb.ev({},{node},{})", lit(kind), lit(&key)), "tindakan", T_EVENT);
            }
            Some(Cmd::Net { id, res }) => {
                inflight = inflight.saturating_sub(1);
                let src = match res {
                    Ok(r) => format!("__rb.net({id},{},{},{},{})", r.status, lit(&r.url), lit(&r.headers), lit(&r.body)),
                    Err(e) => format!("__rb.net({id},-1,'','',{})", lit(&e)),
                };
                js.call(&src, "jaringan", T_EVENT);
            }
            Some(Cmd::Script { node, src }) => {
                inflight = inflight.saturating_sub(1);
                let ok = src.is_some();
                if let Some(s) = src {
                    total += s.len();
                    if total <= MAX_TOTAL {
                        js.call(&format!("__rb.cur({node})"), "cur", T_SCRIPT);
                        js.call(&s, "skrip susulan", T_SCRIPT);
                        js.call("__rb.cur(-1)", "cur", T_SCRIPT);
                    }
                }
                js.call(&format!("__rb.done({node},{ok})"), "muat", T_EVENT);
            }
            Some(Cmd::Quit) => return,
            None => {}
        }
        js.call("__rb.tick()", "tick", T_EVENT);
        pump(&mut inflight);
        if !flush(seq) {
            return;
        }
    }
}

// ---------- Kemampuan yang dilihat dom.js ----------

enum Ret {
    Null,
    Num(f64),
    /// Teks ada di `Host::out`.
    Str,
    Err(&'static str),
}

#[unsafe(no_mangle)]
extern "C" fn rb_js_interrupt(opaque: *mut c_void) -> c_int {
    let h = unsafe { &*(opaque as *const Host) };
    (Instant::now() > h.deadline || h.ctx.cur_gen.load(Ordering::Relaxed) != h.ctx.gen) as c_int
}

#[unsafe(no_mangle)]
extern "C" fn rb_js_host(
    opaque: *mut c_void, op: c_int, a: f64, b: f64, c: f64, s: *const c_char, sl: usize, t: *const c_char, tl: usize, num: *mut f64,
    out: *mut *const c_char, outlen: *mut usize,
) -> c_int {
    let h = unsafe { &mut *(opaque as *mut Host) };
    let get = |p: *const c_char, l: usize| (!p.is_null()).then(|| String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(p.cast::<u8>(), l) }));
    let (s, t) = (get(s, sl), get(t, tl));
    h.out.clear();
    let give = |p: &str| unsafe {
        *out = p.as_ptr().cast();
        *outlen = p.len();
    };
    match h.op(op, a, b as i64, c as i64, s.as_deref().unwrap_or(""), t.as_deref()) {
        Ret::Null => 0,
        Ret::Num(n) => {
            unsafe { *num = n };
            1
        }
        Ret::Str => {
            give(&h.out);
            2
        }
        Ret::Err(e) => {
            give(e);
            3
        }
    }
}

impl Host {
    /// Alamat dasar untuk tautan relatif (<base href> bila ada).
    fn base(&self) -> Url {
        let mut b = self.ctx.url.clone();
        self.t.walk(0, &mut |n| {
            if self.t.tag(n) == "base" {
                if let Some(u) = self.t.attr(n, "href").and_then(|h| self.ctx.url.join(h).ok()) {
                    b = u;
                }
                return false;
            }
            self.t.tag(n) != "body"
        });
        b
    }

    fn select_index(&self, n: u32) -> (Vec<(String, String)>, usize) {
        let (mut opts, mut sel) = (Vec::new(), 0);
        dom::collect_options(&self.t, n, &mut opts, &mut sel, 0);
        (opts, sel)
    }

    fn live(&self, n: u32) -> Live {
        if let Some(l) = self.script.live.get(&n) {
            return l.clone();
        }
        let (value, sel) = match self.t.tag(n) {
            "textarea" => {
                let v = self.t.text_of(n);
                (v.strip_prefix('\n').map(str::to_string).unwrap_or(v), 0)
            }
            "select" => (String::new(), self.select_index(n).1),
            _ => (self.t.attr(n, "value").unwrap_or("").to_string(), 0),
        };
        Live { value, checked: self.t.attr(n, "checked").is_some(), sel }
    }

    fn hidden(&self, mut n: u32) -> bool {
        while n != NONE {
            if matches!(self.t.nodes[n as usize].data, Data::Elem { .. }) && dom::hidden(&self.t, &self.styles.sheet, n) {
                return true;
            }
            n = self.t.nodes[n as usize].parent;
        }
        false
    }

    fn ids(&mut self, v: impl IntoIterator<Item = u32>) -> Ret {
        use std::fmt::Write;
        for n in v {
            if !self.out.is_empty() {
                self.out.push(',');
            }
            let _ = write!(self.out, "{n}");
        }
        Ret::Str
    }

    fn text(&mut self, s: &str) -> Ret {
        self.out.push_str(s);
        Ret::Str
    }

    fn op(&mut self, op: i32, a: f64, b: i64, c: i64, s: &str, t: Option<&str>) -> Ret {
        // Nomor operasi harus sama dengan daftar di awal dom.js.
        let n = a as u32;
        let len = self.t.nodes.len();
        if !matches!(op, 8 | 9 | 22 | 24..=27 | 30 | 31 | 34..=36 | 38) && (a < 0.0 || n as usize >= len) {
            return Ret::Err("node tidak dikenal");
        }
        if matches!(op, 8 | 9 | 13 | 15 | 28 | 30 | 36) && len > MAX_NODES {
            return Ret::Err("halaman terlalu besar");
        }
        match op {
            1 => {
                // querySelector(All)
                let Some(q) = Query::parse(s) else { return Ret::Null };
                let mut hits = Vec::new();
                self.t.walk(n, &mut |k| {
                    if matches!(self.t.nodes[k as usize].data, Data::Elem { .. }) && q.matches(&self.t, k) {
                        hits.push(k);
                        return b == 0;
                    }
                    true
                });
                self.ids(hits)
            }
            2 => match self.t.attr(n, s) {
                Some(v) => {
                    self.out.push_str(v);
                    Ret::Str
                }
                None => Ret::Null,
            },
            3 => {
                let v = t.unwrap_or("");
                if self.t.attr(n, s) != Some(v) {
                    self.t.set_attr(n, s, Some(v));
                    self.dirty = true;
                }
                Ret::Null
            }
            4 => {
                if self.t.attr(n, s).is_some() {
                    self.t.set_attr(n, s, None);
                    self.dirty = true;
                }
                Ret::Null
            }
            5 => {
                let name = match &self.t.nodes[n as usize].data {
                    Data::Root => "#root",
                    Data::Text(_) => "#text",
                    Data::Comment(_) => "#comment",
                    Data::Elem { tag, .. } => tag,
                };
                self.out.push_str(name);
                Ret::Str
            }
            6 => match self.t.nodes[n as usize].parent {
                NONE => Ret::Null,
                p => Ret::Num(p as f64),
            },
            7 => {
                // b: 0 = semua kecuali isi <template>, 1 = elemen saja, 2 = hanya isi <template>
                let kids: Vec<u32> = self.t.nodes[n as usize]
                    .kids
                    .iter()
                    .copied()
                    .filter(|&k| match &self.t.nodes[k as usize].data {
                        Data::Root => b == 2,
                        Data::Elem { .. } => b != 2,
                        _ => b == 0,
                    })
                    .collect();
                self.ids(kids)
            }
            8 => Ret::Num(self.t.add(Data::Elem { tag: s.to_string(), attrs: Vec::new(), html: true }) as f64),
            9 => Ret::Num(self.t.add(Data::Text(s.to_string())) as f64),
            10 => {
                if b < 0 || b as usize >= len || c >= len as i64 {
                    return Ret::Err("node tidak dikenal");
                }
                self.dirty = true;
                match self.t.insert(n, b as u32, if c < 0 { NONE } else { c as u32 }) {
                    Ok(()) => Ret::Null,
                    Err(e) => Ret::Err(e),
                }
            }
            11 => {
                self.t.detach(n);
                self.dirty = true;
                Ret::Null
            }
            12 => {
                if let Data::Comment(c) = &self.t.nodes[n as usize].data {
                    self.out.push_str(c);
                } else {
                    self.t.text(n, &mut self.out);
                }
                Ret::Str
            }
            13 => {
                match &mut self.t.nodes[n as usize].data {
                    Data::Text(v) | Data::Comment(v) => {
                        if v == s {
                            return Ret::Null;
                        }
                        *v = s.to_string();
                    }
                    _ => {
                        if let [k] = self.t.nodes[n as usize].kids[..] {
                            // Teks yang sama (mis. jam yang ditulis ulang) tidak memicu gambar ulang.
                            if matches!(&self.t.nodes[k as usize].data, Data::Text(v) if v == s) {
                                return Ret::Null;
                            }
                        }
                        self.t.clear(n);
                        if !s.is_empty() {
                            let k = self.t.add(Data::Text(s.to_string()));
                            let _ = self.t.insert(n, k, NONE);
                        }
                    }
                }
                self.dirty = true;
                Ret::Null
            }
            14 => {
                self.t.html(n, b == 1, &mut self.out);
                Ret::Str
            }
            15 => {
                let tag = self.t.tag(n).to_string();
                let f = self.t.fragment(s, if tag.is_empty() { "body" } else { &tag });
                // Isi <template> tersimpan di fragmen di dalamnya.
                let inner = self.t.nodes[n as usize].kids.iter().copied().find(|&k| matches!(self.t.nodes[k as usize].data, Data::Root));
                let at = inner.filter(|_| tag == "template").unwrap_or(n);
                self.t.clear(at);
                let _ = self.t.insert(at, f, NONE);
                self.dirty = true;
                Ret::Null
            }
            16 => match Query::parse(s) {
                Some(q) => Ret::Num(q.matches(&self.t, n) as u32 as f64),
                None => Ret::Null,
            },
            17 => {
                let l = self.live(n);
                if self.t.tag(n) == "select" {
                    let v = self.select_index(n).0.into_iter().nth(l.sel).map(|o| o.0).unwrap_or_default();
                    return self.text(&v);
                }
                let check = matches!(self.t.attr(n, "type"), Some("checkbox" | "radio"));
                if check && l.value.is_empty() && self.t.attr(n, "value").is_none() { self.text("on") } else { self.text(&l.value) }
            }
            18 => {
                let mut l = self.live(n);
                if self.t.tag(n) == "select" {
                    l.sel = self.select_index(n).0.iter().position(|o| o.0 == s).unwrap_or(usize::MAX);
                } else {
                    l.value = s.to_string();
                }
                self.set_live(n, l)
            }
            19 => {
                let mut l = self.live(n);
                if b < 0 {
                    return Ret::Num(l.checked as u32 as f64);
                }
                l.checked = b == 1;
                if l.checked && self.t.attr(n, "type").is_some_and(|t| t.eq_ignore_ascii_case("radio")) {
                    self.clear_radio(n);
                }
                self.set_live(n, l)
            }
            20 => {
                let mut l = self.live(n);
                if b == -2 {
                    let count = self.select_index(n).0.len();
                    return Ret::Num(if l.sel < count { l.sel as f64 } else { -1.0 });
                }
                l.sel = if b < 0 { usize::MAX } else { b as usize };
                self.set_live(n, l)
            }
            21 => {
                if n == 0 || matches!(self.t.tag(n), "body" | "html") {
                    self.dirty |= !self.script.delegated;
                    self.script.delegated = true;
                } else {
                    self.dirty |= self.script.click.insert(n);
                }
                Ret::Null
            }
            22 => {
                if self.acts.len() < 20 {
                    self.acts.push(Out::Nav { url: s.to_string(), mode: a as u8 });
                }
                Ret::Null
            }
            23 => {
                self.acts.push(Out::Submit { form: n, btn: if b < 0 { NONE } else { b as u32 } });
                Ret::Null
            }
            24 => {
                self.fetches.push((n, s.to_string(), t.map(str::to_string)));
                Ret::Null
            }
            25 => {
                let v = net::script_cookies(&self.ctx.url);
                self.text(&v)
            }
            26 => {
                net::store_script_cookie(&self.ctx.url, s);
                Ret::Null
            }
            27 => {
                if a == 1.0 && self.acts.len() < 20 {
                    self.acts.push(Out::Alert(s.chars().take(200).collect()));
                }
                if self.log {
                    eprintln!("js: {s}");
                }
                Ret::Null
            }
            28 => {
                let k = self.t.clone_node(n, b == 1);
                Ret::Num(k as f64)
            }
            29 => {
                if let Data::Elem { attrs, .. } = &self.t.nodes[n as usize].data {
                    self.out = attrs.iter().map(|a| a.0.as_str()).collect::<Vec<_>>().join("\n");
                }
                Ret::Str
            }
            30 => Ret::Num(self.t.fragment(s, t.unwrap_or("body")) as f64),
            31 => {
                let u = match t {
                    None => Url::parse(s),
                    Some("") => Ok(self.ctx.url.clone()),
                    Some(b) => {
                        // Tautan relatif mengikuti <base>; URL dasar lain dipakai apa adanya.
                        if b == self.ctx.url.as_str() { self.base().join(s) } else { Url::parse(b).and_then(|b| b.join(s)) }
                    }
                };
                let Ok(u) = u else { return Ret::Null };
                let host = u.host_str().unwrap_or("");
                let port = u.port().map(|p| p.to_string()).unwrap_or_default();
                let hp = if port.is_empty() { host.to_string() } else { format!("{host}:{port}") };
                let q = u.query().filter(|q| !q.is_empty()).map(|q| format!("?{q}")).unwrap_or_default();
                let f = u.fragment().filter(|q| !q.is_empty()).map(|q| format!("#{q}")).unwrap_or_default();
                self.out = [
                    u.as_str(), &format!("{}:", u.scheme()), &hp, host, &port, u.path(), &q, &f, &u.origin().ascii_serialization(), u.username(),
                    u.password().unwrap_or(""),
                ]
                .join("\n");
                Ret::Str
            }
            32 => Ret::Num(self.hidden(n) as u32 as f64),
            33 => {
                if let Ok(u) = Url::parse(s) {
                    self.scripts.push((n, u));
                }
                Ret::Null
            }
            34 => {
                use std::fmt::Write;
                let mut buf = vec![0u8; (a as usize).min(65536)];
                let ok = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut buf)).is_ok();
                if !ok {
                    return Ret::Err("sumber acak tidak tersedia");
                }
                for x in buf {
                    let _ = write!(self.out, "{x:02x}");
                }
                Ret::Str
            }
            35 => {
                // Hanya berlaku selama skrip awal; sesudah itu diabaikan, tidak menghapus halaman.
                if a >= 0.0 && self.written.len() < 200_000 {
                    self.written.push_str(s);
                }
                Ret::Null
            }
            36 => Ret::Num(self.t.add(Data::Comment(s.to_string())) as f64),
            37 => Ret::Num((b >= 0 && (b as usize) < len && self.t.contains(n, b as u32)) as u32 as f64),
            38 => {
                let mut title = NONE;
                self.t.walk(0, &mut |k| {
                    if self.t.tag(k) == "title" {
                        title = k;
                    }
                    title == NONE
                });
                if a == 0.0 {
                    if title != NONE {
                        self.t.text(title, &mut self.out);
                    }
                    return Ret::Str;
                }
                if title == NONE {
                    title = self.t.add(Data::Elem { tag: "title".into(), attrs: Vec::new(), html: true });
                    let mut head = 0;
                    self.t.walk(0, &mut |k| {
                        if self.t.tag(k) == "head" {
                            head = k;
                        }
                        head == 0
                    });
                    let _ = self.t.insert(head, title, NONE);
                }
                self.t.clear(title);
                let k = self.t.add(Data::Text(s.to_string()));
                let _ = self.t.insert(title, k, NONE);
                self.dirty = true;
                Ret::Null
            }
            39 => {
                let mut v = Vec::new();
                self.t.walk(n, &mut |k| {
                    v.push(k);
                    true
                });
                for k in v {
                    self.dirty |= self.script.live.remove(&k).is_some();
                }
                Ret::Null
            }
            40 => Ret::Num(dom::is_block(self.t.tag(n)) as u32 as f64),
            _ => Ret::Err("operasi tidak dikenal"),
        }
    }

    fn set_live(&mut self, n: u32, l: Live) -> Ret {
        if self.live(n) != l {
            self.script.live.insert(n, l);
            self.dirty = true;
        }
        Ret::Null
    }

    /// Matikan radio lain dengan nama yang sama di formulir yang sama.
    fn clear_radio(&mut self, n: u32) {
        let name = self.t.attr(n, "name").unwrap_or("").to_string();
        let mut root = n;
        while self.t.nodes[root as usize].parent != NONE && self.t.tag(root) != "form" {
            root = self.t.nodes[root as usize].parent;
        }
        let mut v = Vec::new();
        self.t.walk(root, &mut |k| {
            if k != n && self.t.tag(k) == "input" && self.t.attr(k, "type").is_some_and(|t| t.eq_ignore_ascii_case("radio")) && self.t.attr(k, "name") == Some(&name) {
                v.push(k);
            }
            true
        });
        for k in v {
            let l = Live { checked: false, ..self.live(k) };
            self.script.live.insert(k, l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Page {
        s: Session,
        rx: Receiver<Resp>,
        doc: Doc,
        acts: Vec<Out>,
        _gen: Arc<AtomicU64>,
    }

    impl Page {
        fn open(html: &str) -> Page {
            let (out, rx) = channel();
            let cur_gen = Arc::new(AtomicU64::new(1));
            let url = Url::parse("https://skrip.id/a/").unwrap();
            let ctx = Ctx { tab: 1, gen: 1, cur_gen: cur_gen.clone(), cfg: Arc::new(Config::default()), url: url.clone(), out };
            let s = spawn(Boot { html: html.into(), css: HashMap::new(), width: 640 }, ctx).unwrap();
            let doc = dom::build("", &url, &BuildOpts { width: 640, css: true, font_size: 14 }, |_| None);
            let mut p = Page { s, rx, doc, acts: Vec::new(), _gen: cur_gen };
            p.settle(0);
            p
        }
        /// Tunggu sampai skrip selesai menangani tindakan ke-`seq`.
        fn settle(&mut self, seq: u64) {
            loop {
                let Payload::Js(o) = self.rx.recv_timeout(Duration::from_secs(30)).expect("utas js").payload else { continue };
                match o {
                    Out::Update { doc, .. } => self.doc = *doc,
                    Out::Idle { seq: s } if s == seq => return,
                    o => self.acts.push(o),
                }
            }
        }
        fn node(&self, id: &str) -> u32 {
            (0..self.doc.nodes.len() as u32).find(|&n| self.doc.attr(n, "id") == Some(id)).unwrap_or_else(|| panic!("#{id}"))
        }
        fn send(&mut self, kind: &'static str, id: &str) {
            let live = self.doc.controls.iter().map(|c| (c.node, Live { value: c.value.clone(), checked: c.checked, sel: c.sel })).collect();
            self.s.send(kind, self.doc.origin[self.node(id) as usize], String::new(), live);
            self.settle(self.s.seq);
        }
        fn text(&self, id: &str) -> String {
            fn go(d: &Doc, n: u32, o: &mut String) {
                if d.styles[n as usize].display == crate::css::Display::None {
                    return;
                }
                if let dom::Kind::Text(t) = &d.nodes[n as usize].kind {
                    o.push_str(t);
                }
                for &c in &d.nodes[n as usize].children {
                    go(d, c, o);
                }
            }
            let mut o = String::new();
            go(&self.doc, self.node(id), &mut o);
            o
        }
    }

    #[test]
    fn klik_dan_buka_tutup() {
        let mut p = Page::open(
            r#"<style>.off{display:none}</style><body><button id=b>Menu</button><div id=w><ul id=m class=off><li>satu</ul></div>
            <div id=d onclick="this.textContent = 'x' + (++window.n)">0</div><p id=t></p>
            <script>var n = 0; document.getElementById('b').addEventListener('click', () => { document.querySelector('#m').classList.toggle('off'); });
            document.body.insertAdjacentHTML('beforeend', '<i id=baru>' + getComputedStyle(document.getElementById('m')).display + '</i>');
            setTimeout(() => { document.getElementById('t').textContent = 'nanti'; }, 80);</script>"#,
        );
        assert_eq!((p.text("w").as_str(), p.text("baru").as_str(), p.text("t").as_str()), ("", "none", "nanti"));
        assert!(p.doc.is_clickable(p.node("d")) && !p.doc.is_clickable(p.node("w")));
        p.send("click", "b");
        assert_eq!(p.text("w"), "satu");
        p.send("click", "b");
        assert_eq!(p.text("w"), "");
        p.send("click", "d");
        p.send("click", "d");
        assert_eq!(p.text("d"), "x2");
    }

    #[test]
    fn formulir() {
        let mut p = Page::open(
            r##"<form id=f action="/kirim"><input id=a name=a required><input type=radio name=r id=r1 checked><input type=radio name=r id=r2>
            <select id=s><option value=1>satu<option value=2>dua</select><button id=k>Kirim</button></form><p id=e></p><a id=l href="../b#c">x</a>
            <script>f = document.forms[0]; f.onsubmit = e => { if (!document.getElementById('a').value) { e.preventDefault(); document.getElementById('e').textContent = 'wajib'; } };
            document.getElementById('a').oninput = e => { document.getElementById('e').textContent = e.target.value.length; document.getElementById('s').value = '2'; document.getElementById('r2').checked = true; };</script>"##,
        );
        p.send("click", "k");
        assert_eq!(p.text("e"), "wajib");
        assert!(p.acts.is_empty());
        p.doc.controls[0].value = "abc".into();
        p.send("input", "a");
        assert_eq!(p.text("e"), "3");
        let c = &p.doc.controls;
        assert_eq!((c[0].value.as_str(), c[1].checked, c[2].checked, c[3].sel), ("abc", false, true, 1));
        p.send("click", "k");
        assert!(matches!(p.acts[..], [Out::Submit { form, btn }] if form == p.doc.forms[0].node && btn == p.doc.controls[4].node));
        p.send("click", "l");
        assert!(matches!(&p.acts[1], Out::Nav { url, mode: 0 } if url == "https://skrip.id/b#c"));
    }

    #[test]
    fn api_dasar() {
        let p = Page::open(
            r#"<ul id=u><li class="a b">1<li data-nama-lengkap=z>2</ul><pre id=o></pre><script>
            const o = [], u = document.getElementById('u'), li = u.children;
            o.push(li.length, li[1].dataset.namaLengkap, li[0].matches('ul > .a.b'), li[1].closest('ul') === u, li[0].nextElementSibling === li[1]);
            const c = u.cloneNode(true); c.firstChild.textContent = '<9>'; o.push(c.innerHTML);
            const f = document.createDocumentFragment(); f.append('x', document.createElement('b')); u.prepend(f); o.push(u.childNodes.length, u.firstChild.data);
            li[0].style.backgroundColor = 'red'; o.push(li[0].getAttribute('style'), li[0].style.backgroundColor);
            const q = new URL('?a=1&b=x%20y', location.href); q.searchParams.set('a', '2'); o.push(q.href, q.searchParams.get('b'));
            o.push(btoa('halo'), atob('aGFsbw=='), document.querySelectorAll('li:nth-child(2)').length);
            document.cookie = 'k=v; path=/'; o.push(document.cookie, typeof fetch, typeof __h, (1234567.5).toLocaleString(), new Intl.DateTimeFormat('id').format(new Date(2026, 11, 25)), 'canvas:' + document.createElement('canvas').getContext('2d'));
            document.write('<em id=w>tulis</em>');
            Promise.resolve(o).then(o => { document.getElementById('o').textContent = o.join('|'); });</script>"#,
        );
        assert_eq!(
            p.text("o"),
            "2|z|true|true|true|<li class=\"a b\">&lt;9&gt;</li><li data-nama-lengkap=\"z\">2</li>|4|x|background-color: red;|red|https://skrip.id/a/?a=2&b=x+y|x y|aGFsbw==|halo|1|k=v|function|undefined|1.234.567,5|25/12/2026|canvas:null"
        );
        assert_eq!(p.text("w"), "tulis");
    }

    #[test]
    fn skrip_liar_dihentikan() {
        let mut p = Page::open(
            r#"<p id=a>0</p><button id=b>x</button><button id=c>y</button><script>
            const el = document.getElementById('a'); let n = 0;
            (function gerak() { n++; el.textContent = n; requestAnimationFrame(gerak); })();
            document.getElementById('b').onclick = () => { const l = []; for (;;) l.push('x'.repeat(9999) + l.length); };
            document.getElementById('c').onclick = () => { try { for (;;); } catch (e) {} };</script>"#,
        );
        // Putaran animasi berhenti sendiri, jadi settle() di atas selesai.
        assert!(p.text("a").parse::<u32>().unwrap() <= 40);
        p.send("click", "b");
        let t = Instant::now();
        p.send("click", "c");
        assert!(t.elapsed() < T_EVENT + Duration::from_secs(6), "{:?}", t.elapsed());
        // Kedua kalinya, skrip halaman dimatikan.
        p.s.send("click", p.doc.origin[p.node("c") as usize], String::new(), vec![]);
        loop {
            if let Payload::Js(Out::Dead(_)) = p.rx.recv_timeout(Duration::from_secs(15)).unwrap().payload {
                break;
            }
        }
    }
}
