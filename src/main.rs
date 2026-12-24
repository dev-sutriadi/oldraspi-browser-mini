//! rbrowse: peramban ringan untuk Raspberry Pi 1. X11 murni (x11rb), render CPU, tanpa JavaScript.
//! Bisa memakai Cloudflare Worker sebagai proxy perampingan (alamat diisi di Pengaturan; kosong = mode langsung).

mod config;
mod css;
mod dom;
mod font;
mod gfx;
mod layout;
mod net;
mod pages;
mod ruztpi;

use config::Config;
use dom::{Control, CtrlKind, Doc, NONE};
use font::{Face, Fonts};
use gfx::{Fb, Image, Presenter};
use layout::{ImgInfo, Item, Layout};
use net::{Net, Payload, Req, ReqKind, Resp, Via};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};
use url::Url;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

const TABS_H: i32 = 22;
const TOOL_H: i32 = 30;
const INFO_H: i32 = 22;
const STATUS_H: i32 = 20;
const SCROLL_W: i32 = 10;
const UI_SIZE: u16 = 13;
const IMG_BUDGET: usize = 14 << 20;

const C_BAR: u32 = 0xced7c5;
const C_TAB: u32 = 0xbfcab6;
const C_TAB_ACT: u32 = 0xeef2ea;
const C_FG: u32 = 0x202020;
const C_DIM: u32 = 0x707070;
const C_FOCUS: u32 = 0x296931;

struct HistEntry {
    url: String,
    post: Option<(Vec<u8>, String)>,
    scroll: i32,
}

struct ImgSlot {
    info: ImgInfo,
    data: Option<Image>,
}

struct Page {
    doc: Doc,
    url: Url,
    via: Via,
    status: u16,
    ctrls: Vec<Control>,
    imgs: Vec<ImgSlot>,
    lay: Layout,
    lay_w: i32,
    lay_zoom: f32,
    need_layout: bool,
    scroll: i32,
    focus: Option<u32>,
    img_bytes: usize,
    info: Option<(String, InfoAction)>,
    find_hit: Option<usize>,
}

#[derive(Clone, PartialEq)]
enum InfoAction {
    Settings,
    Render,
    Go(String),
    None,
}

struct Tab {
    id: u64,
    gen: Arc<AtomicU64>,
    hist: Vec<HistEntry>,
    hpos: usize,
    page: Option<Page>,
    loading: Option<String>,
    pending: u32,
    error: Option<String>,
    title: String,
    push_on_load: bool,
    restore_scroll: Option<i32>,
}

#[derive(Default)]
struct Edit {
    text: String,
    cur: usize,
    all: bool,
}

impl Edit {
    fn set(&mut self, s: &str) {
        self.text = s.to_string();
        self.cur = self.text.len();
        self.all = false;
    }
    fn insert(&mut self, s: &str) {
        if self.all {
            self.text.clear();
            self.cur = 0;
            self.all = false;
        }
        self.text.insert_str(self.cur, s);
        self.cur += s.len();
    }
    fn key(&mut self, ks: u32, ctrl: bool) -> bool {
        let prev = |s: &str, i: usize| s[..i].char_indices().next_back().map(|c| c.0).unwrap_or(0);
        let next = |s: &str, i: usize| s[i..].chars().next().map(|c| i + c.len_utf8()).unwrap_or(i);
        match ks {
            0xff08 => {
                if self.all {
                    self.text.clear();
                    self.cur = 0;
                } else if self.cur > 0 {
                    let p = if ctrl { word_start(&self.text, self.cur) } else { prev(&self.text, self.cur) };
                    self.text.replace_range(p..self.cur, "");
                    self.cur = p;
                }
            }
            0xffff => {
                if self.all {
                    self.text.clear();
                    self.cur = 0;
                } else if self.cur < self.text.len() {
                    let n = next(&self.text, self.cur);
                    self.text.replace_range(self.cur..n, "");
                }
            }
            0xff51 => self.cur = if self.all { 0 } else { prev(&self.text, self.cur) },
            0xff53 => self.cur = if self.all { self.text.len() } else { next(&self.text, self.cur) },
            0xff50 => self.cur = 0,
            0xff57 => self.cur = self.text.len(),
            _ => return false,
        }
        self.all = false;
        true
    }
}

fn word_start(s: &str, i: usize) -> usize {
    let b = &s[..i];
    let t = b.trim_end();
    t.rfind(|c: char| c.is_whitespace() || c == '/' || c == '.').map(|p| p + 1).unwrap_or(0)
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Page,
    Addr,
    Find,
}

struct Popup {
    ctrl: u32,
    x: i32,
    y: i32,
    w: i32,
    scroll: usize,
}

struct App {
    tabs: Vec<Tab>,
    cur: usize,
    cfg: Arc<Config>,
    net: Net,
    rx: Receiver<Resp>,
    next_id: u64,
    addr: Edit,
    find: Edit,
    focus: Focus,
    menu: bool,
    popup: Option<Popup>,
    hover: Option<String>,
    zoom: f32,
    w: i32,
    h: i32,
    sel_text: String,
    quit: bool,
    title_set: String,
}

const MENU: &[(&str, &str)] = &[
    ("Tab baru", "Ctrl+T"),
    ("Markahi halaman ini", "Ctrl+D"),
    ("Markah", "Ctrl+B"),
    ("Riwayat", "Ctrl+H"),
    ("Muat ulang dengan JavaScript", "Ctrl+J"),
    ("Buka langsung tanpa proxy", ""),
    ("Pengaturan", "Ctrl+,"),
    ("Bantuan", "F1"),
    ("Keluar", "Ctrl+Q"),
];

impl App {
    fn tab(&mut self) -> &mut Tab {
        &mut self.tabs[self.cur]
    }

    fn content_top(&self) -> i32 {
        let info = self.tabs[self.cur].page.as_ref().is_some_and(|p| p.info.is_some());
        TABS_H + TOOL_H + if info { INFO_H } else { 0 }
    }
    fn content_h(&self) -> i32 {
        (self.h - self.content_top() - STATUS_H).max(10)
    }
    fn page_w(&self) -> i32 {
        (self.w - SCROLL_W).max(100)
    }

    fn new_tab(&mut self, url: Option<String>, focus: bool) {
        let id = self.next_id;
        self.next_id += 1;
        let t = Tab {
            id,
            gen: Arc::new(AtomicU64::new(0)),
            hist: Vec::new(),
            hpos: 0,
            page: None,
            loading: None,
            pending: 0,
            error: None,
            title: "Tab baru".into(),
            push_on_load: true,
            restore_scroll: None,
        };
        self.tabs.insert(self.cur + 1.min(self.tabs.len()), t);
        let idx = if self.tabs.len() == 1 { 0 } else { self.cur + 1 };
        let prev = self.cur;
        self.cur = idx;
        let u = url.unwrap_or_else(|| self.cfg.home.clone());
        self.navigate(&u, None, true, false);
        if !focus {
            self.cur = prev;
        } else {
            self.sync_addr();
        }
    }

    fn close_tab(&mut self, i: usize) {
        if self.tabs.len() == 1 {
            self.quit = true;
            return;
        }
        let t = self.tabs.remove(i);
        t.gen.fetch_add(1, Ordering::Relaxed);
        self.net.cancel_tab(t.id);
        if self.cur >= self.tabs.len() || self.cur > i {
            self.cur = self.cur.saturating_sub(1);
        }
        self.sync_addr();
    }

    fn sync_addr(&mut self) {
        let t = &self.tabs[self.cur];
        let u = t.loading.clone().or_else(|| t.page.as_ref().map(|p| p.url.to_string())).unwrap_or_default();
        self.addr.set(&u);
        self.focus = Focus::Page;
    }

    /// Ubah teks bilah alamat menjadi URL (atau pencarian).
    fn to_url(&self, s: &str) -> String {
        let s = s.trim();
        if s.starts_with("about:") || s.starts_with("http://") || s.starts_with("https://") || s.starts_with("data:") {
            return s.to_string();
        }
        if s.starts_with("file:") {
            return s.to_string();
        }
        let hostish = !s.contains(' ') && (s.contains('.') || s.starts_with("localhost")) && !s.ends_with('.');
        if hostish {
            return format!("https://{s}");
        }
        let q: String = url::form_urlencoded::byte_serialize(s.as_bytes()).collect();
        self.cfg.search.replace("%s", &q)
    }

    fn navigate(&mut self, target: &str, post: Option<(Vec<u8>, String)>, push: bool, render: bool) {
        self.navigate_ex(target, post, push, render, false);
    }

    fn navigate_ex(&mut self, target: &str, post: Option<(Vec<u8>, String)>, push: bool, render: bool, direct: bool) {
        self.popup = None;
        let width = self.page_w();
        let cfg = self.cfg.clone();
        let cur = self.cur;
        // Simpan posisi gulir halaman lama di riwayat.
        {
            let t = &mut self.tabs[cur];
            if let (Some(p), Some(h)) = (t.page.as_ref(), t.hist.get_mut(t.hpos)) {
                h.scroll = p.scroll;
            }
        }
        let Ok(url) = Url::parse(target) else {
            let t = &mut self.tabs[cur];
            t.error = Some(format!("Alamat tidak valid: {target}"));
            return;
        };
        // Lompat ke jangkar di halaman yang sama.
        if post.is_none() && url.fragment().is_some() {
            let t = &mut self.tabs[cur];
            if let Some(p) = t.page.as_mut() {
                let mut a = p.url.clone();
                let mut b = url.clone();
                a.set_fragment(None);
                b.set_fragment(None);
                if a == b {
                    let frag = url.fragment().unwrap_or("").to_string();
                    let frag = percent_decode(&frag);
                    if let Some(&y) = p.lay.anchors.get(&frag) {
                        p.scroll = (y - 4).max(0);
                    }
                    p.url = url.clone();
                    if push {
                        t.hist.truncate(t.hpos + 1);
                        t.hist.push(HistEntry { url: url.to_string(), post: None, scroll: 0 });
                        t.hpos = t.hist.len() - 1;
                    }
                    self.sync_addr();
                    return;
                }
            }
        }
        let t = &mut self.tabs[cur];
        let g = t.gen.fetch_add(1, Ordering::Relaxed) + 1;
        self.net.cancel_tab(t.id);
        t.pending = 0;
        t.error = None;
        t.push_on_load = push;
        if push {
            t.restore_scroll = None;
        }
        if url.scheme() == "about" {
            self.load_about(&url, post);
            return;
        }
        if url.scheme() == "file" {
            let path = percent_decode(url.path());
            let html = match std::fs::read(&path) {
                Ok(b) => {
                    let s = net::decode_text(&b, "");
                    if path.ends_with(".html") || path.ends_with(".htm") { s } else { format!("<pre>{}</pre>", net::html_escape(&s)) }
                }
                Err(e) => format!("<h1>Tidak bisa membuka berkas</h1><p>{}: {e}</p>", net::html_escape(&path)),
            };
            let doc = self.build_local(&html, &url);
            self.install_page(doc, url, Via::Direct, 200, None);
            return;
        }
        if !matches!(url.scheme(), "http" | "https") {
            t.error = Some(format!("Skema {} tidak didukung", url.scheme()));
            return;
        }
        t.loading = Some(url.to_string());
        t.pending = 1;
        let render = render || cfg.render;
        let req = Req {
            tab: t.id,
            gen: g,
            cur_gen: t.gen.clone(),
            url: url.clone(),
            kind: ReqKind::Page { post: post.clone(), render, force_direct: direct },
            width,
            cfg,
        };
        if push {
            // Entri riwayat dibuat saat halaman tiba; simpan permintaan sementara.
            t.hist.truncate(t.hpos + 1);
            t.hist.push(HistEntry { url: url.to_string(), post, scroll: 0 });
            t.hpos = t.hist.len() - 1;
            t.push_on_load = false;
        }
        self.net.submit(req);
        if self.cur == cur {
            self.addr.set(url.as_str());
        }
    }

    fn build_local(&self, html: &str, url: &Url) -> Doc {
        let opts = dom::BuildOpts { width: self.page_w(), css: true, font_size: self.cfg.font_size };
        dom::build(html, url, &opts, |_| None)
    }

    fn load_about(&mut self, url: &Url, post: Option<(Vec<u8>, String)>) {
        let path = url.path().to_string();
        let query = url.query().unwrap_or("").to_string();
        let mut msg = None;
        if path == "search" {
            let q = url::form_urlencoded::parse(query.as_bytes()).find(|p| p.0 == "q").map(|p| p.1.into_owned()).unwrap_or_default();
            let target = self.to_url(&q);
            if target.starts_with("about:search") {
                return;
            }
            self.navigate(&target, None, true, false);
            return;
        }
        if path == "direct" {
            let u = url::form_urlencoded::parse(query.as_bytes()).find(|p| p.0 == "url").map(|p| p.1.into_owned()).unwrap_or_default();
            self.navigate_ex(&u, None, true, false, true);
            return;
        }
        if path == "settings" {
            if let Some((body, _)) = &post {
                let c = pages::apply_settings(&self.cfg, body);
                msg = Some(match c.save() {
                    Ok(()) => "Pengaturan disimpan.".to_string(),
                    Err(e) => format!("Gagal menyimpan: {e}"),
                });
                self.cfg = Arc::new(c);
            }
        }
        let html = pages::page(&path, &query, &self.cfg, msg.as_deref());
        let clean = Url::parse(&format!("about:{path}")).unwrap_or_else(|_| url.clone());
        let doc = self.build_local(&html, &clean);
        self.install_page(doc, clean, Via::Direct, 200, None);
    }

    fn install_page(&mut self, mut doc: Doc, url: Url, via: Via, status: u16, note: Option<String>) {
        let cfg = self.cfg.clone();
        let width = self.page_w();
        let ctrls = std::mem::take(&mut doc.controls);
        let max_w = (width - 24).max(32) as u32;
        let imgs: Vec<ImgSlot> = doc
            .images
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let show = cfg.images && i < cfg.max_images as usize;
                let size = match (r.w, r.h) {
                    (Some(w), Some(h)) if w > 0 => {
                        let (w2, h2) = if w > max_w { (max_w, (h as u64 * max_w as u64 / w as u64) as u32) } else { (w, h) };
                        Some((w2, h2.max(1)))
                    }
                    _ => None,
                };
                ImgSlot { info: ImgInfo { size, show }, data: None }
            })
            .collect();
        let mut info = None;
        if doc.js_needed {
            info = Some(match (cfg.proxy_base().is_some(), via) {
                (false, _) => (
                    "Halaman ini sepertinya butuh JavaScript. Server proxy belum diisi, jadi tampil apa adanya. Klik untuk membuka Pengaturan.".into(),
                    InfoAction::Settings,
                ),
                (true, Via::ProxyRender) => ("Halaman ini dimuat lewat Browser Rendering, tetapi isinya tetap sedikit.".into(), InfoAction::None),
                (true, _) => ("Halaman ini sepertinya butuh JavaScript. Klik di sini (atau Ctrl+J) untuk memuat lewat Browser Rendering.".into(), InfoAction::Render),
            });
        }
        if let Some((secs, target)) = doc.refresh.clone() {
            if secs <= 3 && target != url {
                let t = target.to_string();
                self.navigate(&t, None, false, false);
                return;
            }
            info = Some((format!("Halaman ini mengalihkan ke {target}. Klik untuk membuka."), InfoAction::Go(target.to_string())));
        }
        let title = if doc.title.is_empty() { url.host_str().unwrap_or(url.as_str()).to_string() } else { doc.title.clone() };
        let t = &mut self.tabs[self.cur];
        let _ = note;
        t.title = title.clone();
        t.loading = None;
        t.pending = 0;
        if t.push_on_load {
            t.hist.truncate(t.hpos + 1);
            t.hist.push(HistEntry { url: url.to_string(), post: None, scroll: 0 });
            t.hpos = t.hist.len() - 1;
        } else if let Some(h) = t.hist.get_mut(t.hpos) {
            if h.url != url.as_str() && !url.as_str().starts_with("about:") {
                h.url = url.to_string();
            }
            if url.scheme() == "about" {
                h.url = url.to_string();
                h.post = None;
            }
        }
        t.push_on_load = true;
        let scroll = t.restore_scroll.take().unwrap_or(0);
        t.page = Some(Page {
            doc,
            url: url.clone(),
            via,
            status,
            ctrls,
            imgs,
            lay: Layout::default(),
            lay_w: 0,
            lay_zoom: 0.0,
            need_layout: true,
            scroll,
            focus: None,
            img_bytes: 0,
            info,
            find_hit: None,
        });
        let tid = t.id;
        let gen = t.gen.load(Ordering::Relaxed);
        let gen_arc = t.gen.clone();
        config::add_history(url.as_str(), &title);
        // Minta gambar.
        let page = t.page.as_ref().unwrap();
        let mut n = 0;
        for (i, (slot, r)) in page.imgs.iter().zip(&page.doc.images).enumerate() {
            if !slot.info.show {
                continue;
            }
            n += 1;
            self.net.submit(Req {
                tab: tid,
                gen,
                cur_gen: gen_arc.clone(),
                url: r.url.clone(),
                kind: ReqKind::Image { idx: i as u32, max_w, attr_w: r.w, attr_h: r.h },
                width,
                cfg: cfg.clone(),
            });
        }
        let t = &mut self.tabs[self.cur];
        t.pending = n;
        if self.tabs[self.cur].id == tid {
            self.sync_addr();
        }
    }

    fn on_resp(&mut self, r: Resp) {
        let Some(ti) = self.tabs.iter().position(|t| t.id == r.tab) else { return };
        if self.tabs[ti].gen.load(Ordering::Relaxed) != r.gen {
            return;
        }
        match r.payload {
            Payload::Page(p) => {
                let saved = self.cur;
                self.cur = ti;
                let p = *p;
                let status = p.status;
                self.install_page(p.doc, p.url, p.via, status, p.note);
                if let Some(pg) = self.tabs[ti].page.as_mut() {
                    if status >= 400 && pg.info.is_none() {
                        pg.info = Some((format!("Server menjawab HTTP {status}."), InfoAction::None));
                    }
                }
                self.cur = saved;
                if saved == ti {
                    self.sync_addr();
                }
            }
            Payload::Failed(e) => {
                let t = &mut self.tabs[ti];
                let url = t.loading.take().unwrap_or_default();
                t.pending = 0;
                let proxy = self.cfg.proxy_base().is_some();
                let esc = net::html_escape;
                let direct: String = url::form_urlencoded::Serializer::new(String::new()).append_pair("url", &url).finish();
                let html = format!(
                    "<title>Gagal memuat</title><h1>Gagal memuat halaman</h1><p>{}</p><p><a href=\"{}\">Coba lagi</a>{}</p><p style='color:#666'>{}</p>",
                    esc(&e),
                    esc(&url),
                    if proxy { format!(" · <a href=\"about:direct?{}\">Buka langsung tanpa proxy</a> · <a href=\"about:settings\">Pengaturan proxy</a>", esc(&direct)) } else { String::new() },
                    esc(&url)
                );
                let u = Url::parse(&url).unwrap_or_else(|_| Url::parse("about:blank").unwrap());
                let saved = self.cur;
                self.cur = ti;
                let doc = self.build_local(&html, &u);
                self.tabs[ti].push_on_load = false;
                self.install_page(doc, u, Via::Direct, 0, None);
                self.cur = saved;
            }
            Payload::Image(i, res) => {
                let t = &mut self.tabs[ti];
                t.pending = t.pending.saturating_sub(1);
                let Some(p) = t.page.as_mut() else { return };
                let Some(slot) = p.imgs.get_mut(i as usize) else { return };
                match res {
                    Ok(img) => {
                        if p.img_bytes + img.bytes() > IMG_BUDGET {
                            slot.info.show = false;
                            p.need_layout = true;
                            return;
                        }
                        p.img_bytes += img.bytes();
                        let sz = (img.w, img.h);
                        if slot.info.size != Some(sz) {
                            if slot.info.size.is_none() || slot.info.size.is_some_and(|s| s.0.abs_diff(sz.0) > 2 || s.1.abs_diff(sz.1) > 2) {
                                p.need_layout = slot.info.size.is_none() || p.need_layout;
                            }
                            if slot.info.size.is_none() {
                                slot.info.size = Some(sz);
                            }
                        }
                        slot.data = Some(img);
                    }
                    Err(_) => {
                        slot.info.show = false;
                        p.need_layout = true;
                    }
                }
            }
        }
    }

    fn busy(&self) -> bool {
        self.tabs.iter().any(|t| t.pending > 0)
    }

    fn ensure_layout(&mut self, fonts: &mut Fonts, force: bool) {
        let w = self.page_w();
        let zoom = self.zoom;
        let ch = self.content_h();
        let t = &mut self.tabs[self.cur];
        let Some(p) = t.page.as_mut() else { return };
        if p.lay_w == w && p.lay_zoom == zoom && !p.need_layout && !force {
            return;
        }
        let infos: Vec<ImgInfo> = p.imgs.iter().map(|s| ImgInfo { size: s.info.size, show: s.info.show }).collect();
        // Pertahankan posisi baca relatif saat lebar berubah.
        let frac = if p.lay.height > 0 { p.scroll as f64 / p.lay.height as f64 } else { 0.0 };
        let width_changed = p.lay_w != w || p.lay_zoom != zoom;
        p.lay = layout::layout(&p.doc, &p.ctrls, &infos, fonts, w, zoom);
        if width_changed && p.lay_w != 0 {
            p.scroll = (frac * p.lay.height as f64) as i32;
        }
        let first = p.lay_w == 0;
        p.lay_w = w;
        p.lay_zoom = zoom;
        p.need_layout = false;
        if first {
            if let Some(f) = p.url.fragment() {
                if let Some(&y) = p.lay.anchors.get(&percent_decode(f)) {
                    p.scroll = (y - 4).max(0);
                }
            }
        }
        p.scroll = p.scroll.clamp(0, (p.lay.height - ch).max(0));
    }

    fn scroll_by(&mut self, d: i32) {
        let ch = self.content_h();
        if let Some(p) = self.tab().page.as_mut() {
            p.scroll = (p.scroll + d).clamp(0, (p.lay.height - ch).max(0));
        }
    }

    fn go_hist(&mut self, d: i64) {
        let t = self.tab();
        let np = t.hpos as i64 + d;
        if np < 0 || np >= t.hist.len() as i64 {
            return;
        }
        if let (Some(p), Some(h)) = (t.page.as_ref(), t.hist.get_mut(t.hpos)) {
            h.scroll = p.scroll;
        }
        t.hpos = np as usize;
        let e = &t.hist[t.hpos];
        let (u, post, sc) = (e.url.clone(), e.post.clone(), e.scroll);
        t.restore_scroll = Some(sc);
        self.navigate(&u, post, false, false);
        self.tab().restore_scroll = Some(sc);
        if let Some(p) = self.tab().page.as_mut() {
            if p.url.as_str() == u {
                p.scroll = sc;
            }
        }
    }

    fn reload(&mut self, render: bool) {
        let t = self.tab();
        let Some(e) = t.hist.get(t.hpos) else { return };
        let (u, post) = (e.url.clone(), e.post.clone());
        let sc = t.page.as_ref().map(|p| p.scroll).unwrap_or(0);
        t.restore_scroll = Some(sc);
        self.navigate(&u, post, false, render);
        self.tab().restore_scroll = Some(sc);
    }

    fn render_reload(&mut self) {
        if self.cfg.proxy_base().is_none() {
            self.navigate("about:settings", None, true, false);
            if let Some(p) = self.tab().page.as_mut() {
                p.info = Some(("Mode render butuh server proxy. Isi alamat server dan kunci akses di bawah.".into(), InfoAction::None));
            }
            return;
        }
        self.reload(true);
    }

    fn bookmark(&mut self) {
        let Some(p) = self.tabs[self.cur].page.as_ref() else { return };
        let (u, t) = (p.url.to_string(), self.tabs[self.cur].title.clone());
        let mut bm = config::read_list("bookmarks");
        if !bm.iter().any(|b| b.0 == u) {
            bm.push((u, t));
            config::write_list("bookmarks", &bm);
        }
        if let Some(p) = self.tab().page.as_mut() {
            p.info = Some(("Halaman ditambahkan ke markah (Ctrl+B untuk melihat).".into(), InfoAction::None));
        }
    }

    // ---------- Formulir ----------

    fn submit(&mut self, form: u32, button: Option<u32>) {
        let Some(p) = self.tabs[self.cur].page.as_ref() else { return };
        let Some(f) = p.doc.forms.get(form as usize) else { return };
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (i, c) in p.ctrls.iter().enumerate() {
            if c.form != form || c.name.is_empty() {
                continue;
            }
            match &c.kind {
                CtrlKind::Text { .. } | CtrlKind::Area | CtrlKind::Hidden => {
                    let v = if c.kind == CtrlKind::Area { c.value.replace('\n', "\r\n") } else { c.value.clone() };
                    ser.append_pair(&c.name, &v);
                }
                CtrlKind::Check | CtrlKind::Radio if c.checked => {
                    ser.append_pair(&c.name, if c.value.is_empty() { "on" } else { &c.value });
                }
                CtrlKind::Select(opts) => {
                    if let Some(o) = opts.get(c.sel) {
                        ser.append_pair(&c.name, &o.0);
                    }
                }
                CtrlKind::Submit if Some(i as u32) == button => {
                    ser.append_pair(&c.name, &c.value);
                }
                _ => {}
            }
        }
        let data = ser.finish();
        let mut action = f.action.clone();
        if f.post {
            let body = data.into_bytes();
            self.navigate(action.as_str(), Some((body, "application/x-www-form-urlencoded".into())), true, false);
        } else {
            action.set_fragment(None);
            action.set_query(Some(&data));
            let a = action.to_string();
            self.navigate(&a, None, true, false);
        }
    }

    fn activate_ctrl(&mut self, c: u32, sx: i32, sy: i32) {
        let Some(p) = self.tab().page.as_mut() else { return };
        let Some(ctrl) = p.ctrls.get(c as usize) else { return };
        let form = ctrl.form;
        match ctrl.kind.clone() {
            CtrlKind::Text { .. } | CtrlKind::Area => {
                p.focus = Some(c);
                let len = p.ctrls[c as usize].value.len();
                p.ctrls[c as usize].cursor = len;
                self.focus = Focus::Page;
            }
            CtrlKind::Check => {
                p.ctrls[c as usize].checked ^= true;
                p.focus = Some(c);
            }
            CtrlKind::Radio => {
                let name = ctrl.name.clone();
                for (i, o) in p.ctrls.iter_mut().enumerate() {
                    if o.kind == CtrlKind::Radio && o.name == name && o.form == form {
                        o.checked = i as u32 == c;
                    }
                }
                p.focus = Some(c);
            }
            CtrlKind::Submit => {
                p.focus = Some(c);
                if form != NONE {
                    self.submit(form, Some(c));
                }
            }
            CtrlKind::Reset => {
                p.focus = Some(c);
            }
            CtrlKind::Select(opts) => {
                p.focus = Some(c);
                let sel = ctrl.sel;
                let w = 160.max(sx.min(self.w - 40)).min(self.w);
                let _ = w;
                self.popup = Some(Popup { ctrl: c, x: sx, y: sy, w: 0, scroll: sel.saturating_sub(3).min(opts.len().saturating_sub(1)) });
            }
            CtrlKind::Button | CtrlKind::Hidden | CtrlKind::File => {}
        }
    }

    fn focus_next(&mut self, back: bool) {
        let Some(p) = self.tab().page.as_mut() else { return };
        let order: Vec<u32> = p
            .lay
            .boxes
            .iter()
            .filter(|b| b.ctrl != NONE)
            .map(|b| b.ctrl)
            .filter(|&c| !matches!(p.ctrls[c as usize].kind, CtrlKind::Hidden | CtrlKind::Button | CtrlKind::File))
            .collect();
        if order.is_empty() {
            return;
        }
        let pos = p.focus.and_then(|f| order.iter().position(|&c| c == f));
        let next = match (pos, back) {
            (None, false) => 0,
            (None, true) => order.len() - 1,
            (Some(i), false) => (i + 1) % order.len(),
            (Some(i), true) => (i + order.len() - 1) % order.len(),
        };
        let c = order[next];
        p.focus = Some(c);
        let len = p.ctrls[c as usize].value.len();
        p.ctrls[c as usize].cursor = len;
        // Gulir agar kontrol terlihat.
        if let Some(b) = p.lay.boxes.iter().find(|b| b.ctrl == c) {
            let by = b.y;
            let ch = self.content_h();
            let p = self.tab().page.as_mut().unwrap();
            if by < p.scroll || by > p.scroll + ch - 30 {
                p.scroll = (by - ch / 3).max(0);
            }
        }
    }

    /// Ketikan saat sebuah kontrol teks fokus. Mengembalikan true bila tombol dipakai.
    fn ctrl_key(&mut self, ks: u32, ch: Option<char>, ctrl: bool) -> bool {
        let Some(p) = self.tabs[self.cur].page.as_mut() else { return false };
        let Some(fc) = p.focus else { return false };
        let kind = p.ctrls[fc as usize].kind.clone();
        let form = p.ctrls[fc as usize].form;
        match kind {
            CtrlKind::Text { .. } | CtrlKind::Area => {
                let c = &mut p.ctrls[fc as usize];
                let mut e = Edit { text: std::mem::take(&mut c.value), cur: c.cursor.min(c.cursor), all: false };
                e.cur = e.cur.min(e.text.len());
                let mut used = true;
                match (ks, ch) {
                    (0xff0d | 0xff8d, _) if kind == CtrlKind::Area => e.insert("\n"),
                    (0xff0d | 0xff8d, _) => {
                        c.value = e.text;
                        c.cursor = e.cur;
                        if form != NONE {
                            // Kirim dengan tombol submit pertama formulir, bila ada.
                            let btn = p.ctrls.iter().position(|o| o.form == form && o.kind == CtrlKind::Submit).map(|i| i as u32);
                            self.submit(form, btn);
                        }
                        return true;
                    }
                    (0xff1b, _) => {
                        p.focus = None;
                        c.value = e.text;
                        return true;
                    }
                    (0xff52, _) if kind == CtrlKind::Area => {
                        let ls = e.text[..e.cur].rfind('\n').map(|i| i + 1).unwrap_or(0);
                        let col = e.text[ls..e.cur].chars().count();
                        if ls > 0 {
                            let ps = e.text[..ls - 1].rfind('\n').map(|i| i + 1).unwrap_or(0);
                            let line = &e.text[ps..ls - 1];
                            e.cur = ps + line.char_indices().nth(col).map(|x| x.0).unwrap_or(line.len());
                        }
                    }
                    (0xff54, _) if kind == CtrlKind::Area => {
                        let ls = e.text[..e.cur].rfind('\n').map(|i| i + 1).unwrap_or(0);
                        let col = e.text[ls..e.cur].chars().count();
                        if let Some(nl) = e.text[e.cur..].find('\n') {
                            let ns = e.cur + nl + 1;
                            let ne = e.text[ns..].find('\n').map(|i| ns + i).unwrap_or(e.text.len());
                            let line = &e.text[ns..ne];
                            e.cur = ns + line.char_indices().nth(col).map(|x| x.0).unwrap_or(line.len());
                        }
                    }
                    (k, _) if e.key(k, ctrl) => {}
                    (_, Some(chr)) if !ctrl => {
                        let mut b = [0u8; 4];
                        e.insert(chr.encode_utf8(&mut b));
                    }
                    _ => used = false,
                }
                c.value = e.text;
                c.cursor = e.cur;
                used
            }
            CtrlKind::Check | CtrlKind::Radio if ks == 0x20 => {
                let (x, y) = (0, 0);
                self.activate_ctrl(fc, x, y);
                true
            }
            CtrlKind::Submit if ks == 0x20 || ks == 0xff0d => {
                self.activate_ctrl(fc, 0, 0);
                true
            }
            CtrlKind::Select(opts) => {
                let c = &mut p.ctrls[fc as usize];
                match ks {
                    0xff52 => c.sel = c.sel.saturating_sub(1),
                    0xff54 => c.sel = (c.sel + 1).min(opts.len().saturating_sub(1)),
                    0x20 | 0xff0d => {
                        let (x, y) = p.lay.boxes.iter().find(|b| b.ctrl == fc).map(|b| (b.x, b.y + b.h - p.scroll)).unwrap_or((0, 0));
                        let top = self.content_top();
                        self.activate_ctrl(fc, x, y + top);
                    }
                    0xff1b => p.focus = None,
                    _ => return false,
                }
                true
            }
            _ => {
                if ks == 0xff1b {
                    p.focus = None;
                    return true;
                }
                false
            }
        }
    }

    fn paste_into_focus(&mut self, s: &str) {
        let s = s.replace("\r\n", "\n");
        match self.focus {
            Focus::Addr => self.addr.insert(&s.replace('\n', " ")),
            Focus::Find => self.find.insert(&s.replace('\n', " ")),
            Focus::Page => {
                if let Some(p) = self.tab().page.as_mut() {
                    if let Some(fc) = p.focus {
                        let c = &mut p.ctrls[fc as usize];
                        if matches!(c.kind, CtrlKind::Text { .. } | CtrlKind::Area) {
                            let s = if c.kind == CtrlKind::Area { s.clone() } else { s.replace('\n', " ") };
                            let cur = c.cursor.min(c.value.len());
                            c.value.insert_str(cur, &s);
                            c.cursor = cur + s.len();
                        }
                    }
                }
            }
        }
    }

    // ---------- Cari di halaman ----------

    fn find_next(&mut self) {
        let q = self.find.text.to_lowercase();
        if q.is_empty() {
            return;
        }
        let ch = self.content_h();
        let Some(p) = self.tab().page.as_mut() else { return };
        let start = p.find_hit.map(|i| i + 1).unwrap_or(0);
        let n = p.lay.items.len();
        for k in 0..n {
            let i = (start + k) % n;
            if let Item::Text { text, y, .. } = &p.lay.items[i] {
                if text.to_lowercase().contains(&q) {
                    p.find_hit = Some(i);
                    if *y < p.scroll || *y > p.scroll + ch - 30 {
                        p.scroll = (*y - ch / 3).max(0);
                    }
                    return;
                }
            }
        }
        p.find_hit = None;
    }

    // ---------- Gambar antarmuka ----------

    fn draw(&mut self, fb: &mut Fb, f: &mut Fonts) {
        let (w, h) = (self.w, self.h);
        fb.no_clip();
        // Bilah tab.
        fb.rect(0, 0, w, TABS_H, C_TAB);
        let n = self.tabs.len() as i32;
        let tw = ((w - 26) / n.max(1)).clamp(40, 200);
        for (i, t) in self.tabs.iter().enumerate() {
            let x = i as i32 * tw;
            if x > w - 26 {
                break;
            }
            let act = i == self.cur;
            fb.rect(x + 1, 2, tw - 2, TABS_H - 2, if act { C_TAB_ACT } else { 0xbfcab6 });
            let label = if t.loading.is_some() { format!("⏳ {}", t.title) } else { t.title.clone() };
            f.draw(fb, x + 6, 16, &label, UI_SIZE, Face::Regular, if act { C_FG } else { 0x404040 }, tw - 26);
            f.draw(fb, x + tw - 16, 16, "×", UI_SIZE, Face::Regular, C_DIM, 12);
        }
        let px = (n * tw).min(w - 24);
        f.draw(fb, px + 6, 16, "+", 15, Face::Bold, C_FG, 20);
        // Bilah alat.
        let ty = TABS_H;
        fb.rect(0, ty, w, TOOL_H, C_TAB_ACT);
        fb.rect(0, ty + TOOL_H - 1, w, 1, 0xc8c8c4);
        let t = &self.tabs[self.cur];
        let can_back = t.hpos > 0;
        let can_fwd = t.hpos + 1 < t.hist.len();
        let loading = t.loading.is_some();
        let btn = |fb: &mut Fb, f: &mut Fonts, x: i32, s: &str, on: bool| {
            fb.rect(x, ty + 4, 24, 22, 0xececea);
            fb.frame(x, ty + 4, 24, 22, 0xc4c4c0);
            let sw = f.width(s, 15, Face::Regular);
            f.draw(fb, x + (24 - sw) / 2, ty + 20, s, 15, Face::Regular, if on { C_FG } else { 0xb0b0b0 }, 24);
        };
        btn(fb, f, 4, "←", can_back);
        btn(fb, f, 30, "→", can_fwd);
        btn(fb, f, 56, if loading { "×" } else { "↻" }, true);
        let ax = 86;
        let aw = w - ax - 64;
        fb.rect(ax, ty + 4, aw, 22, 0xffffff);
        fb.frame(ax, ty + 4, aw, 22, if self.focus == Focus::Addr { C_FOCUS } else { 0xb8b8b4 });
        {
            let e = &self.addr;
            let shown = if self.focus != Focus::Addr && e.text.is_empty() { "Ketik alamat atau kata kunci" } else { &e.text };
            let color = if self.focus != Focus::Addr && e.text.is_empty() { 0x909090 } else { C_FG };
            // Gulir teks agar kursor terlihat.
            let cw = f.width(&e.text[..e.cur.min(e.text.len())], UI_SIZE, Face::Regular);
            let off = if self.focus == Focus::Addr { (cw - (aw - 14)).max(0) } else { 0 };
            fb.set_clip(ax + 2, ty + 5, aw - 4, 20);
            if e.all && self.focus == Focus::Addr {
                let tw = f.width(&e.text, UI_SIZE, Face::Regular);
                fb.rect(ax + 5 - off, ty + 7, tw + 2, 16, 0xc6e0bd);
            }
            f.draw(fb, ax + 6 - off, ty + 20, shown, UI_SIZE, Face::Regular, color, i32::MAX / 2);
            if self.focus == Focus::Addr {
                fb.rect(ax + 6 + cw - off, ty + 7, 1, 16, C_FG);
            }
            fb.no_clip();
        }
        // Tombol JS dan menu.
        let jx = w - 58;
        let mode_on = self.cfg.proxy_base().is_some();
        fb.rect(jx, ty + 4, 26, 22, if t.page.as_ref().is_some_and(|p| p.via == Via::ProxyRender) { 0xcfe3c8 } else { 0xececea });
        fb.frame(jx, ty + 4, 26, 22, 0xc4c4c0);
        f.draw(fb, jx + 5, ty + 20, "JS", 12, Face::Bold, if mode_on { C_FG } else { 0xa8a8a8 }, 24);
        btn(fb, f, w - 28, "≡", true);
        // Bilah info.
        let top = self.content_top();
        if let Some((msg, _)) = t.page.as_ref().and_then(|p| p.info.as_ref()) {
            let iy = TABS_H + TOOL_H;
            fb.rect(0, iy, w, INFO_H, 0xfff1b8);
            fb.rect(0, iy + INFO_H - 1, w, 1, 0xe0c870);
            f.draw(fb, 8, iy + 15, msg, 12, Face::Regular, 0x403000, w - 30);
            f.draw(fb, w - 18, iy + 15, "×", 13, Face::Regular, 0x605020, 14);
        }
        // Isi halaman.
        let ch = self.content_h();
        let pw = self.page_w();
        fb.set_clip(0, top, pw, ch);
        let t = &self.tabs[self.cur];
        match &t.page {
            Some(p) => {
                fb.rect(0, top, pw, ch, p.lay.page_bg);
                let (v0, v1) = (p.scroll, p.scroll + ch);
                let dy = top - p.scroll;
                for (idx, it) in p.lay.items.iter().enumerate() {
                    let (a, b) = it.vspan();
                    if b < v0 || a > v1 {
                        continue;
                    }
                    match it {
                        Item::Rect { x, y, w, h, color } => fb.rect(*x, y + dy, *w, *h, *color),
                        Item::Text { x, y, base, w, h, text, size, face, color, deco, .. } => {
                            if p.find_hit == Some(idx) {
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
                            let slot = &p.imgs[*img as usize];
                            match &slot.data {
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
                                fb.rect(*x, y + dy + h - 1, *w, 1, dom::LINK);
                            }
                        }
                        Item::Ctrl { x, y, w, h, ctrl } => draw_ctrl(fb, f, &p.ctrls[*ctrl as usize], *x, y + dy, *w, *h, p.focus == Some(*ctrl)),
                    }
                }
                // Bilah gulir.
                fb.no_clip();
                fb.rect(pw, top, SCROLL_W, ch, 0xeeeeea);
                if p.lay.height > ch {
                    let th = (ch as i64 * ch as i64 / p.lay.height as i64).max(20) as i32;
                    let ty2 = top + ((ch - th) as i64 * p.scroll as i64 / (p.lay.height - ch).max(1) as i64) as i32;
                    fb.rect(pw + 2, ty2, SCROLL_W - 4, th, 0xa8a8a4);
                }
            }
            None => {
                fb.rect(0, top, pw, ch, 0xffffff);
                if let Some(l) = &t.loading {
                    f.draw(fb, 20, top + 30, &format!("Memuat {l} …"), 14, Face::Regular, C_DIM, pw - 40);
                }
                fb.no_clip();
                fb.rect(pw, top, SCROLL_W, ch, 0xeeeeea);
            }
        }
        if let Some(err) = &t.error {
            fb.rect(0, top, pw, 24, 0xf8d0d0);
            f.draw(fb, 8, top + 17, err, 13, Face::Regular, 0x600000, pw - 16);
        }
        // Bilah status.
        let sy = h - STATUS_H;
        fb.rect(0, sy, w, STATUS_H, C_BAR);
        fb.rect(0, sy, w, 1, 0xc8c8c4);
        let mode = match (self.cfg.proxy_base().is_some(), t.page.as_ref().map(|p| p.via)) {
            (_, Some(Via::ProxyRender)) => "Proxy+JS",
            (true, Some(Via::Direct)) if t.page.as_ref().is_some_and(|p| matches!(p.url.scheme(), "http" | "https")) => "Langsung*",
            (true, _) => "Proxy",
            (false, _) => "Langsung",
        };
        let mw = f.width(mode, 12, Face::Bold);
        f.draw(fb, w - mw - 8, sy + 14, mode, 12, Face::Bold, if mode.starts_with("Proxy") { 0x206020 } else { 0x505050 }, mw + 2);
        let status = if self.focus == Focus::Find {
            let found = t.page.as_ref().is_some_and(|p| p.find_hit.is_some());
            format!("Cari: {}▏ {}", self.find.text, if self.find.text.is_empty() || found { "" } else { "(tidak ditemukan)" })
        } else if let Some(hv) = &self.hover {
            hv.clone()
        } else if let Some(l) = &t.loading {
            format!("Memuat {l} …")
        } else if t.pending > 0 {
            format!("Memuat gambar… ({} tersisa)", t.pending)
        } else if let Some(p) = &t.page {
            let mut s = String::new();
            if p.status >= 400 {
                s = format!("HTTP {} · ", p.status);
            }
            s + &format!("{} tautan, {} gambar", p.lay.links.len(), p.imgs.iter().filter(|i| i.data.is_some()).count())
        } else {
            String::new()
        };
        f.draw(fb, 8, sy + 14, &status, 12, Face::Regular, C_FG, w - mw - 24);
        // Menu.
        if self.menu {
            let mw2 = 280;
            let mx = w - mw2 - 4;
            let my = TABS_H + TOOL_H - 2;
            let rh = 22;
            fb.rect(mx, my, mw2, MENU.len() as i32 * rh + 6, 0xfdfdfb);
            fb.frame(mx, my, mw2, MENU.len() as i32 * rh + 6, 0x909090);
            for (i, (label, key)) in MENU.iter().enumerate() {
                let yy = my + 3 + i as i32 * rh;
                f.draw(fb, mx + 10, yy + 16, label, UI_SIZE, Face::Regular, C_FG, mw2 - 80);
                let kw = f.width(key, 12, Face::Regular);
                f.draw(fb, mx + mw2 - kw - 10, yy + 16, key, 12, Face::Regular, C_DIM, kw + 2);
            }
        }
        // Daftar pilihan <select>.
        if let Some(pp) = &self.popup {
            if let Some(CtrlKind::Select(opts)) = t.page.as_ref().map(|p| &p.ctrls[pp.ctrl as usize].kind) {
                let sel = t.page.as_ref().unwrap().ctrls[pp.ctrl as usize].sel;
                let rh = 20;
                let rows = (opts.len() as i32).min(((h - STATUS_H - pp.y) / rh).max(6)).min(16);
                let pw2 = opts.iter().take(300).map(|o| f.width(&o.1, UI_SIZE, Face::Regular)).max().unwrap_or(60).clamp(80, w - 20) + 20;
                let px2 = pp.x.min(w - pw2 - 2).max(0);
                let py = if pp.y + rows * rh > h - STATUS_H { (pp.y - rows * rh - 24).max(top) } else { pp.y };
                fb.rect(px2, py, pw2, rows * rh + 2, 0xffffff);
                fb.frame(px2, py, pw2, rows * rh + 2, 0x707070);
                for r in 0..rows {
                    let i = pp.scroll + r as usize;
                    let Some(o) = opts.get(i) else { break };
                    let yy = py + 1 + r * rh;
                    if i == sel {
                        fb.rect(px2 + 1, yy, pw2 - 2, rh, 0xc6e0bd);
                    }
                    f.draw(fb, px2 + 8, yy + 15, &o.1, UI_SIZE, Face::Regular, C_FG, pw2 - 12);
                }
                self.popup.as_mut().unwrap().w = pw2;
                let pp = self.popup.as_mut().unwrap();
                pp.x = px2;
                pp.y = py;
            }
        }
    }

    /// Klik pada daftar <select>. true bila klik ditangani.
    fn popup_click(&mut self, x: i32, y: i32) -> bool {
        let Some(pp) = self.popup.take() else { return false };
        let rh = 20;
        if x >= pp.x && x < pp.x + pp.w && y >= pp.y {
            let i = pp.scroll + ((y - pp.y - 1) / rh) as usize;
            if let Some(p) = self.tab().page.as_mut() {
                if let CtrlKind::Select(opts) = &p.ctrls[pp.ctrl as usize].kind {
                    if i < opts.len() && y < pp.y + 16 * rh + 2 {
                        p.ctrls[pp.ctrl as usize].sel = i;
                    }
                }
            }
        }
        true
    }

    fn menu_action(&mut self, i: usize) {
        self.menu = false;
        match i {
            0 => self.new_tab(None, true),
            1 => self.bookmark(),
            2 => self.navigate("about:bookmarks", None, true, false),
            3 => self.navigate("about:history", None, true, false),
            4 => self.render_reload(),
            5 => {
                if let Some(e) = self.tabs[self.cur].hist.get(self.tabs[self.cur].hpos) {
                    let u = e.url.clone();
                    self.navigate_ex(&u, None, false, false, true);
                }
            }
            6 => self.navigate("about:settings", None, true, false),
            7 => self.navigate("about:help", None, true, false),
            _ => self.quit = true,
        }
    }

    fn info_click(&mut self) {
        let act = self.tabs[self.cur].page.as_ref().and_then(|p| p.info.as_ref()).map(|i| i.1.clone());
        match act {
            Some(InfoAction::Settings) => self.navigate("about:settings", None, true, false),
            Some(InfoAction::Render) => self.render_reload(),
            Some(InfoAction::Go(u)) => self.navigate(&u, None, true, false),
            _ => {}
        }
    }

    fn hit(&self, x: i32, y: i32) -> Option<layout::HitBox> {
        let top = self.content_top();
        let p = self.tabs[self.cur].page.as_ref()?;
        if y < top || y >= top + self.content_h() || x >= self.page_w() {
            return None;
        }
        let py = y - top + p.scroll;
        p.lay.boxes.iter().rev().find(|b| x >= b.x && x < b.x + b.w && py >= b.y && py < b.y + b.h).copied()
    }

    fn link_url(&self, b: &layout::HitBox) -> Option<String> {
        let p = self.tabs[self.cur].page.as_ref()?;
        p.lay.links.get(b.link as usize).cloned()
    }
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
            let label = if c.kind == CtrlKind::Submit && !c.value.is_empty() && c.placeholder.is_empty() { &c.value } else if !c.placeholder.is_empty() { &c.placeholder } else { &c.value };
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

pub fn percent_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes()).next().map(|p| p.1.into_owned()).unwrap_or_default()
}

/// Keysym -> karakter yang diketik.
fn ks_char(ks: u32) -> Option<char> {
    match ks {
        0x20..=0x7e | 0xa0..=0xff => char::from_u32(ks),
        0x1000100..=0x110ffff => char::from_u32(ks - 0x1000000),
        0xffb0..=0xffb9 => char::from_u32(ks - 0xffb0 + '0' as u32),
        0xffaa => Some('*'),
        0xffab => Some('+'),
        0xffad => Some('-'),
        0xffae => Some('.'),
        0xffaf => Some('/'),
        0x20ac => Some('€'),
        _ => None,
    }
}

fn get_selection(conn: &impl Connection, win: Window, sel: Atom, utf8: Atom, prop: Atom, queue: &mut VecDeque<Event>) -> Option<String> {
    conn.convert_selection(win, sel, utf8, prop, x11rb::CURRENT_TIME).ok()?;
    conn.flush().ok()?;
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        match conn.poll_for_event().ok()? {
            Some(Event::SelectionNotify(n)) => {
                if n.property == x11rb::NONE {
                    return None;
                }
                let r = conn.get_property(true, win, prop, AtomEnum::ANY, 0, 1 << 20).ok()?.reply().ok()?;
                return Some(String::from_utf8_lossy(&r.value).into_owned());
            }
            Some(e) => queue.push_back(e),
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    None
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arg = std::env::args().nth(1);
    if matches!(arg.as_deref(), Some("-h" | "--help")) {
        println!("rbrowse {} — peramban ringan untuk Raspberry Pi 1\nPemakaian: rbrowse [alamat]\nPengaturan: {}/config", env!("CARGO_PKG_VERSION"), config::dir().display());
        return Ok(());
    }
    if matches!(arg.as_deref(), Some("-V" | "--version")) {
        println!("rbrowse {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let mut fonts = Fonts::new().map_err(|e| {
        eprintln!("rbrowse: {e}");
        e
    })?;
    let (conn, sn) = x11rb::connect(None).map_err(|e| format!("rbrowse: tidak bisa membuka layar X: {e}"))?;
    let screen = conn.setup().roots[sn].clone();
    let mut pres = Presenter::new(&conn, &screen)?;
    let (mut w, mut h) = (800i32, 600i32);
    if let Ok(g) = std::env::var("RBROWSE_GEOMETRY") {
        if let Some((a, b)) = g.split_once('x') {
            w = a.parse().unwrap_or(w);
            h = b.parse().unwrap_or(h);
        }
    }
    w = w.min(screen.width_in_pixels as i32);
    h = h.min(screen.height_in_pixels as i32);
    let win = conn.generate_id()?;
    let gc = conn.generate_id()?;
    conn.create_window(
        screen.root_depth,
        win,
        screen.root,
        0,
        0,
        w as u16,
        h as u16,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().background_pixel(screen.white_pixel).event_mask(
            EventMask::EXPOSURE
                | EventMask::KEY_PRESS
                | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::POINTER_MOTION
                | EventMask::STRUCTURE_NOTIFY
                | EventMask::PROPERTY_CHANGE,
        ),
    )?;
    conn.create_gc(gc, win, &CreateGCAux::new().graphics_exposures(0))?;
    let atom = |n: &[u8]| -> Result<Atom, Box<dyn std::error::Error>> { Ok(conn.intern_atom(false, n)?.reply()?.atom) };
    let wm_protocols = atom(b"WM_PROTOCOLS")?;
    let wm_delete = atom(b"WM_DELETE_WINDOW")?;
    let net_wm_name = atom(b"_NET_WM_NAME")?;
    let utf8 = atom(b"UTF8_STRING")?;
    let clipboard = atom(b"CLIPBOARD")?;
    let targets = atom(b"TARGETS")?;
    let sel_prop = atom(b"RBROWSE_SEL")?;
    conn.change_property32(PropMode::REPLACE, win, wm_protocols, AtomEnum::ATOM, &[wm_delete])?;
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"rbrowse\0Rbrowse\0")?;
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, b"Ruztpi Browser")?;
    let net_wm_icon = conn.intern_atom(false, b"_NET_WM_ICON")?.reply()?.atom;
    conn.change_property32(PropMode::REPLACE, win, net_wm_icon, AtomEnum::CARDINAL, &ruztpi::net_wm_icon())?;
    // Kursor tangan untuk tautan.
    let cfont = conn.generate_id()?;
    conn.open_font(cfont, b"cursor")?;
    let (cur_arrow, cur_hand, cur_text) = (conn.generate_id()?, conn.generate_id()?, conn.generate_id()?);
    conn.create_glyph_cursor(cur_arrow, cfont, cfont, 68, 69, 0, 0, 0, 0xffff, 0xffff, 0xffff)?;
    conn.create_glyph_cursor(cur_hand, cfont, cfont, 60, 61, 0, 0, 0, 0xffff, 0xffff, 0xffff)?;
    conn.create_glyph_cursor(cur_text, cfont, cfont, 152, 153, 0, 0, 0, 0xffff, 0xffff, 0xffff)?;
    conn.map_window(win)?;
    conn.flush()?;

    let (kmin, kmax) = (conn.setup().min_keycode, conn.setup().max_keycode);
    let km = conn.get_keyboard_mapping(kmin, kmax - kmin + 1)?.reply()?;
    let per = km.keysyms_per_keycode as usize;
    let keysym = |code: u8, state: u16| -> u32 {
        let base = (code - kmin) as usize * per;
        let get = |i: usize| if i < per { km.keysyms.get(base + i).copied().unwrap_or(0) } else { 0 };
        let shift = state & 1 != 0;
        let caps = state & 2 != 0;
        let altgr = state & 0x80 != 0;
        let (lo, hi) = if altgr && get(4) != 0 { (get(4), get(5)) } else { (get(0), get(1)) };
        let hi = if hi == 0 { lo } else { hi };
        let letter = (0x61..=0x7a).contains(&lo) || (0xe0..=0xfe).contains(&lo) && lo != 0xf7;
        let up = shift ^ (caps && letter);
        // Keypad: angka bila NumLock (mod2) aktif.
        if (0xff80..=0xffbd).contains(&hi) && state & 0x10 != 0 && (0xffb0..=0xffb9).contains(&hi) {
            return hi;
        }
        let ks = if up { hi } else { lo };
        // Tombol navigasi keypad (NumLock mati) disamakan dengan tombol biasa.
        match ks {
            0xff95 => 0xff50,
            0xff96 => 0xff51,
            0xff97 => 0xff52,
            0xff98 => 0xff53,
            0xff99 => 0xff54,
            0xff9a => 0xff55,
            0xff9b => 0xff56,
            0xff9c => 0xff57,
            0xff9f => 0xffff,
            0xff8d => 0xff0d,
            k => k,
        }
    };

    let (tx, rx) = channel();
    let cfg = Arc::new(Config::load());
    let mut app = App {
        tabs: Vec::new(),
        cur: 0,
        cfg,
        net: Net::new(tx, 3),
        rx,
        next_id: 1,
        addr: Edit::default(),
        find: Edit::default(),
        focus: Focus::Page,
        menu: false,
        popup: None,
        hover: None,
        zoom: 1.0,
        w,
        h,
        sel_text: String::new(),
        quit: false,
        title_set: String::new(),
    };
    let start = arg.map(|a| {
        if std::path::Path::new(&a).exists() && !a.contains("://") {
            std::fs::canonicalize(&a).ok().and_then(|p| Url::from_file_path(p).ok()).map(|u| u.to_string()).unwrap_or(a)
        } else {
            app.to_url(&a)
        }
    });
    app.new_tab(start, true);
    if app.tabs[0].page.as_ref().is_some_and(|p| p.url.as_str() == "about:start") {
        app.focus = Focus::Addr;
        app.addr.set("");
    }

    let mut fb = Fb::new(w, h);
    let mut queue: VecDeque<Event> = VecDeque::new();
    let mut last_click = (0u32, 0i32, 0i32);
    let mut drag_scroll: Option<i32> = None;
    let mut cursor_now = cur_arrow;
    let mut last_layout = Instant::now();
    let mut dirty = true;

    while !app.quit {
        while let Ok(r) = app.rx.try_recv() {
            app.on_resp(r);
            dirty = true;
        }
        let ev = match queue.pop_front() {
            Some(e) => Some(e),
            None => {
                if dirty {
                    conn.poll_for_event()?
                } else if app.busy() {
                    match conn.poll_for_event()? {
                        Some(e) => Some(e),
                        None => {
                            std::thread::sleep(Duration::from_millis(30));
                            None
                        }
                    }
                } else {
                    Some(conn.wait_for_event()?)
                }
            }
        };
        if let Some(ev) = ev {
            dirty = true;
            match ev {
                Event::Expose(e) if e.count == 0 => pres.invalidate(),
                Event::ConfigureNotify(c) => {
                    if (c.width as i32, c.height as i32) != (app.w, app.h) {
                        app.w = c.width as i32;
                        app.h = c.height as i32;
                        fb = Fb::new(app.w, app.h);
                        pres.invalidate();
                    }
                }
                Event::ClientMessage(m) if m.data.as_data32()[0] == wm_delete => break,
                Event::SelectionRequest(r) => {
                    let mut prop = r.property;
                    if r.target == targets {
                        conn.change_property32(PropMode::REPLACE, r.requestor, r.property, AtomEnum::ATOM, &[targets, utf8, AtomEnum::STRING.into()])?;
                    } else if r.target == utf8 || r.target == u32::from(AtomEnum::STRING) {
                        conn.change_property8(PropMode::REPLACE, r.requestor, r.property, r.target, app.sel_text.as_bytes())?;
                    } else {
                        prop = x11rb::NONE;
                    }
                    let n = SelectionNotifyEvent {
                        response_type: SELECTION_NOTIFY_EVENT,
                        sequence: 0,
                        time: r.time,
                        requestor: r.requestor,
                        selection: r.selection,
                        target: r.target,
                        property: prop,
                    };
                    conn.send_event(false, r.requestor, EventMask::NO_EVENT, n)?;
                    conn.flush()?;
                    dirty = false;
                }
                Event::MotionNotify(m) => {
                    // Lewati gerakan beruntun; ambil posisi terakhir saja.
                    let mut m = m;
                    if queue.is_empty() {
                        while let Some(e) = conn.poll_for_event()? {
                            match e {
                                Event::MotionNotify(n) => m = n,
                                other => {
                                    queue.push_back(other);
                                    break;
                                }
                            }
                        }
                    }
                    let (x, y) = (m.event_x as i32, m.event_y as i32);
                    if let Some(start) = drag_scroll {
                        let ch = app.content_h();
                        let top = app.content_top();
                        if let Some(p) = app.tab().page.as_mut() {
                            let max = (p.lay.height - ch).max(0);
                            p.scroll = ((y - top - start) as i64 * p.lay.height as i64 / ch.max(1) as i64).clamp(0, max as i64) as i32;
                        }
                        continue;
                    }
                    let hb = app.hit(x, y);
                    let new_hover = hb.and_then(|b| if b.ctrl == NONE { app.link_url(&b) } else { None });
                    let want = match hb {
                        Some(b) if b.ctrl != NONE => {
                            let p = app.tabs[app.cur].page.as_ref().unwrap();
                            if matches!(p.ctrls[b.ctrl as usize].kind, CtrlKind::Text { .. } | CtrlKind::Area) { cur_text } else { cur_hand }
                        }
                        Some(_) => cur_hand,
                        None => {
                            let ax = 86;
                            if y >= TABS_H && y < TABS_H + TOOL_H && x >= ax && x < app.w - 64 { cur_text } else { cur_arrow }
                        }
                    };
                    if want != cursor_now {
                        conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().cursor(want))?;
                        cursor_now = want;
                    }
                    if new_hover == app.hover {
                        dirty = false;
                    }
                    app.hover = new_hover;
                }
                Event::ButtonRelease(_) => {
                    drag_scroll = None;
                    dirty = false;
                }
                Event::ButtonPress(b) => {
                    let (x, y) = (b.event_x as i32, b.event_y as i32);
                    let btn = b.detail;
                    if btn == 4 || btn == 5 {
                        let d = if btn == 4 { -1 } else { 1 };
                        if let Some(pp) = app.popup.as_mut() {
                            pp.scroll = (pp.scroll as i64 + d * 3).max(0) as usize;
                        } else {
                            app.scroll_by(d as i32 * 60);
                        }
                        continue;
                    }
                    if app.popup.is_some() && btn == 1 {
                        app.popup_click(x, y);
                        continue;
                    }
                    app.popup = None;
                    if app.menu {
                        let mw2 = 280;
                        let mx = app.w - mw2 - 4;
                        let my = TABS_H + TOOL_H - 2;
                        app.menu = false;
                        if x >= mx && y >= my + 3 {
                            let i = ((y - my - 3) / 22) as usize;
                            if i < MENU.len() {
                                app.menu_action(i);
                            }
                        }
                        continue;
                    }
                    let dbl = btn == 1 && b.time.wrapping_sub(last_click.0) < 400 && (x - last_click.1).abs() < 4 && (y - last_click.2).abs() < 4;
                    last_click = (b.time, x, y);
                    if y < TABS_H {
                        let n = app.tabs.len() as i32;
                        let tw = ((app.w - 26) / n.max(1)).clamp(40, 200);
                        let i = (x / tw) as usize;
                        if i < app.tabs.len() && x < n * tw {
                            if btn == 2 || x > (i as i32 + 1) * tw - 18 {
                                app.close_tab(i);
                            } else {
                                app.cur = i;
                                app.sync_addr();
                            }
                        } else if x >= (n * tw).min(app.w - 24) && x < (n * tw).min(app.w - 24) + 22 {
                            app.new_tab(None, true);
                            app.focus = Focus::Addr;
                            app.addr.set("");
                        }
                        continue;
                    }
                    if y < TABS_H + TOOL_H {
                        match x {
                            4..=27 => app.go_hist(-1),
                            30..=53 => app.go_hist(1),
                            56..=79 => {
                                if app.tabs[app.cur].loading.is_some() {
                                    let t = app.tab();
                                    t.gen.fetch_add(1, Ordering::Relaxed);
                                    t.loading = None;
                                    t.pending = 0;
                                    app.sync_addr();
                                } else {
                                    app.reload(false);
                                }
                            }
                            _ if x >= app.w - 58 && x < app.w - 32 => app.render_reload(),
                            _ if x >= app.w - 28 => app.menu = !app.menu,
                            _ if x >= 86 => {
                                if btn == 2 {
                                    app.focus = Focus::Addr;
                                    app.addr.set("");
                                    if let Some(s) = get_selection(&conn, win, AtomEnum::PRIMARY.into(), utf8, sel_prop, &mut queue) {
                                        app.addr.insert(s.trim());
                                    }
                                } else if app.focus != Focus::Addr || dbl {
                                    app.focus = Focus::Addr;
                                    app.addr.all = true;
                                    app.addr.cur = app.addr.text.len();
                                } else {
                                    // Letakkan kursor di posisi klik.
                                    let rel = x - 92;
                                    let mut acc = 0;
                                    let mut pos = app.addr.text.len();
                                    for (i, c) in app.addr.text.char_indices() {
                                        let cw = fonts.char_w(c, UI_SIZE, Face::Regular);
                                        if acc + cw / 2 > rel {
                                            pos = i;
                                            break;
                                        }
                                        acc += cw;
                                    }
                                    app.addr.cur = pos;
                                    app.addr.all = false;
                                }
                            }
                            _ => {}
                        }
                        continue;
                    }
                    if app.focus != Focus::Page {
                        app.focus = Focus::Page;
                        if app.addr.text.is_empty() || app.addr.all {
                            app.sync_addr();
                        }
                    }
                    let top = app.content_top();
                    if top > TABS_H + TOOL_H && y < top {
                        if x > app.w - 24 {
                            if let Some(p) = app.tab().page.as_mut() {
                                p.info = None;
                            }
                        } else {
                            app.info_click();
                        }
                        continue;
                    }
                    if x >= app.page_w() && y < app.h - STATUS_H {
                        // Bilah gulir: klik memindah langsung, lalu seret.
                        let ch = app.content_h();
                        if let Some(p) = app.tab().page.as_mut() {
                            let max = (p.lay.height - ch).max(0);
                            p.scroll = ((y - top) as i64 * p.lay.height as i64 / ch.max(1) as i64 - ch as i64 / 2).clamp(0, max as i64) as i32;
                        }
                        drag_scroll = Some(ch / 2 * ch / app.tabs[app.cur].page.as_ref().map(|p| p.lay.height.max(1)).unwrap_or(1));
                        continue;
                    }
                    if std::env::var_os("RBROWSE_DEBUG").is_some() {
                        eprintln!("klik {x},{y} -> {:?}", app.hit(x, y).map(|b| (b.x, b.y, b.w, b.h, b.link, b.ctrl)));
                    }
                    match app.hit(x, y) {
                        Some(hb) if hb.ctrl != NONE && btn == 1 => {
                            let sy = hb.y + hb.h - app.tabs[app.cur].page.as_ref().map(|p| p.scroll).unwrap_or(0) + top;
                            app.activate_ctrl(hb.ctrl, hb.x, sy);
                        }
                        Some(hb) if hb.ctrl != NONE && btn == 2 => {
                            app.activate_ctrl(hb.ctrl, hb.x, 0);
                            app.popup = None;
                            if let Some(s) = get_selection(&conn, win, AtomEnum::PRIMARY.into(), utf8, sel_prop, &mut queue) {
                                app.paste_into_focus(&s);
                            }
                        }
                        Some(hb) => {
                            if let Some(u) = app.link_url(&hb) {
                                if btn == 2 {
                                    app.new_tab(Some(u), false);
                                } else if btn == 1 {
                                    app.hover = None;
                                    app.navigate(&u, None, true, false);
                                }
                            }
                        }
                        None => {
                            if let Some(p) = app.tab().page.as_mut() {
                                p.focus = None;
                            }
                        }
                    }
                }
                Event::KeyPress(k) => {
                    let st = u16::from(k.state);
                    let ks = keysym(k.detail, st);
                    if std::env::var_os("RBROWSE_DEBUG").is_some() {
                        eprintln!("tombol: kode {} keadaan {:#x} keysym {:#x}", k.detail, st, ks);
                    }
                    let (shift, ctrl, alt) = (st & 1 != 0, st & 4 != 0, st & 8 != 0);
                    let ch = ks_char(ks);
                    let ksl = if (0x41..=0x5a).contains(&ks) { ks + 0x20 } else { ks };
                    if app.menu && ks == 0xff1b {
                        app.menu = false;
                        continue;
                    }
                    if app.popup.is_some() {
                        let pp = app.popup.as_ref().unwrap();
                        let c = pp.ctrl;
                        match ks {
                            0xff1b | 0xff0d | 0x20 => app.popup = None,
                            0xff52 | 0xff54 => {
                                if let Some(p) = app.tab().page.as_mut() {
                                    if let CtrlKind::Select(o) = &p.ctrls[c as usize].kind {
                                        let n = o.len();
                                        let s = &mut p.ctrls[c as usize].sel;
                                        *s = if ks == 0xff52 { s.saturating_sub(1) } else { (*s + 1).min(n.saturating_sub(1)) };
                                        let sel = *s;
                                        let pp = app.popup.as_mut().unwrap();
                                        if sel < pp.scroll {
                                            pp.scroll = sel;
                                        } else if sel >= pp.scroll + 16 {
                                            pp.scroll = sel - 15;
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                        continue;
                    }
                    // Pintasan global.
                    let handled = match (ksl, ctrl, alt) {
                        (0x74, true, _) => {
                            app.new_tab(None, true);
                            app.focus = Focus::Addr;
                            app.addr.set("");
                            true
                        }
                        (0x77, true, _) => {
                            app.close_tab(app.cur);
                            true
                        }
                        (0x71, true, _) => {
                            app.quit = true;
                            true
                        }
                        (0x6c, true, _) | (0xffc3, _, _) => {
                            app.focus = Focus::Addr;
                            app.addr.all = true;
                            app.addr.cur = app.addr.text.len();
                            true
                        }
                        (0xff09 | 0xfe20, true, _) | (0xff56, true, _) | (0xff55, true, _) => {
                            let n = app.tabs.len();
                            let back = shift || ks == 0xff55 || ks == 0xfe20;
                            app.cur = if back { (app.cur + n - 1) % n } else { (app.cur + 1) % n };
                            app.sync_addr();
                            true
                        }
                        (0x31..=0x39, false, true) => {
                            let i = (ksl - 0x31) as usize;
                            if i < app.tabs.len() {
                                app.cur = i;
                                app.sync_addr();
                            }
                            true
                        }
                        (0xff51, false, true) => {
                            app.go_hist(-1);
                            true
                        }
                        (0xff53, false, true) => {
                            app.go_hist(1);
                            true
                        }
                        (0xffc2, ..) | (0x72, true, _) => {
                            app.reload(false);
                            true
                        }
                        (0x6a, true, _) => {
                            app.render_reload();
                            true
                        }
                        (0x64, true, _) => {
                            app.bookmark();
                            true
                        }
                        (0x62, true, _) => {
                            app.navigate("about:bookmarks", None, true, false);
                            true
                        }
                        (0x68, true, _) => {
                            app.navigate("about:history", None, true, false);
                            true
                        }
                        (0x2c, true, _) => {
                            app.navigate("about:settings", None, true, false);
                            true
                        }
                        (0xffbe, ..) => {
                            app.navigate("about:help", None, true, false);
                            true
                        }
                        (0xffc7, ..) => {
                            app.menu = !app.menu;
                            true
                        }
                        (0x66, true, _) => {
                            app.focus = Focus::Find;
                            app.find.all = true;
                            true
                        }
                        (0xffc0, ..) => {
                            app.find_next();
                            true
                        }
                        (0x3d | 0x2b, true, _) => {
                            app.zoom = (app.zoom + 0.1).min(2.5);
                            true
                        }
                        (0x2d, true, _) => {
                            app.zoom = (app.zoom - 0.1).max(0.6);
                            true
                        }
                        (0x30, true, _) => {
                            app.zoom = 1.0;
                            true
                        }
                        _ => false,
                    };
                    if handled {
                        continue;
                    }
                    match app.focus {
                        Focus::Addr => match ks {
                            0xff0d | 0xff8d => {
                                let u = app.to_url(&app.addr.text.clone());
                                app.focus = Focus::Page;
                                app.navigate(&u, None, true, false);
                            }
                            0xff1b => app.sync_addr(),
                            _ if ctrl && ksl == 0x61 => {
                                app.addr.all = true;
                            }
                            _ if ctrl && ksl == 0x76 => {
                                if let Some(s) = get_selection(&conn, win, clipboard, utf8, sel_prop, &mut queue) {
                                    app.addr.insert(s.trim());
                                }
                            }
                            _ if ctrl && (ksl == 0x63 || ksl == 0x78) => {
                                app.sel_text = app.addr.text.clone();
                                conn.set_selection_owner(win, clipboard, x11rb::CURRENT_TIME)?;
                                conn.set_selection_owner(win, u32::from(AtomEnum::PRIMARY), x11rb::CURRENT_TIME)?;
                                if ksl == 0x78 {
                                    app.addr.set("");
                                }
                            }
                            _ => {
                                if !app.addr.key(ks, ctrl) {
                                    if let (Some(c), false) = (ch, ctrl) {
                                        let mut b = [0u8; 4];
                                        app.addr.insert(c.encode_utf8(&mut b));
                                    }
                                }
                            }
                        },
                        Focus::Find => match ks {
                            0xff0d | 0xff8d => app.find_next(),
                            0xff1b => {
                                app.focus = Focus::Page;
                                if let Some(p) = app.tab().page.as_mut() {
                                    p.find_hit = None;
                                }
                            }
                            _ => {
                                if !app.find.key(ks, ctrl) {
                                    if let (Some(c), false) = (ch, ctrl) {
                                        let mut b = [0u8; 4];
                                        app.find.insert(c.encode_utf8(&mut b));
                                        if let Some(p) = app.tab().page.as_mut() {
                                            p.find_hit = None;
                                        }
                                        app.find_next();
                                    }
                                }
                            }
                        },
                        Focus::Page => {
                            let has_focus = app.tabs[app.cur].page.as_ref().is_some_and(|p| p.focus.is_some());
                            if ks == 0xff09 || ks == 0xfe20 {
                                app.focus_next(shift || ks == 0xfe20);
                                continue;
                            }
                            if has_focus {
                                if ctrl && ksl == 0x76 {
                                    if let Some(s) = get_selection(&conn, win, clipboard, utf8, sel_prop, &mut queue) {
                                        app.paste_into_focus(&s);
                                    }
                                    continue;
                                }
                                if app.ctrl_key(ks, ch, ctrl) {
                                    continue;
                                }
                            }
                            let ch_ = app.content_h();
                            match ks {
                                0xff54 => app.scroll_by(40),
                                0xff52 => app.scroll_by(-40),
                                0xff56 => app.scroll_by(ch_ - 40),
                                0xff55 => app.scroll_by(-(ch_ - 40)),
                                0x20 => app.scroll_by(if shift { -(ch_ - 40) } else { ch_ - 40 }),
                                0xff50 if !has_focus => app.scroll_by(i32::MIN / 2),
                                0xff57 if !has_focus => app.scroll_by(i32::MAX / 2),
                                0xff08 => app.go_hist(-1),
                                0xff1b => {
                                    let t = app.tab();
                                    if t.loading.is_some() || t.pending > 0 {
                                        t.gen.fetch_add(1, Ordering::Relaxed);
                                        let had = t.loading.take().is_some();
                                        t.pending = 0;
                                        if had {
                                            app.sync_addr();
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                _ => {
                    dirty = false;
                }
            }
            if !queue.is_empty() {
                continue;
            }
        }
        if dirty {
            // Tata ulang karena gambar tiba: dibatasi agar CPU lambat tidak terus menghitung ulang.
            let need = app.tabs[app.cur].page.as_ref().is_some_and(|p| p.need_layout && p.lay_w != 0);
            if !need || last_layout.elapsed() > Duration::from_millis(600) || !app.busy() {
                app.ensure_layout(&mut fonts, false);
                if need {
                    last_layout = Instant::now();
                }
            }
            let title = format!("{} — Ruztpi Browser", app.tabs[app.cur].title);
            if title != app.title_set {
                conn.change_property8(PropMode::REPLACE, win, net_wm_name, utf8, title.as_bytes())?;
                conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, title.as_bytes())?;
                app.title_set = title;
            }
            let t0 = Instant::now();
            app.draw(&mut fb, &mut fonts);
            pres.present(&conn, win, gc, &fb)?;
            if std::env::var_os("RBROWSE_TIMING").is_some() {
                eprintln!("bingkai: {:?}", t0.elapsed());
            }
            dirty = false;
        }
    }
    Ok(())
}
