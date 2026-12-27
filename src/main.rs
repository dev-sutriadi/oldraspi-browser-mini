//! rbrowse: peramban ringan untuk Raspberry Pi 1. X11 murni (x11rb), render CPU, JavaScript ringan opsional.
//! Bisa memakai Cloudflare Worker sebagai proxy perampingan (alamat diisi di Pengaturan; kosong = mode langsung).

mod cache;
mod cert;
mod chrome;
mod config;
mod js;
mod net;
mod pages;
mod present;
mod ruztpi;

// Mesin HTML ada di pustaka ruztpi-html (folder html/).
pub(crate) use ruztpi_html::{css, dom, font, gfx, image, layout, tree};

use config::Config;
use dom::{Control, CtrlKind, Doc, NONE};
use font::{Face, Fonts};
use gfx::{Fb, Image};
use present::Presenter;
use ruztpi_html::paint::{Paint, paint};
use layout::{ImgInfo, Item, Layout};
use net::{Net, Payload, Req, ReqKind, Resp, Via};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};
use url::Url;
use chrome::{Button, Cmd, Entry, Menu, Panel, PanelKind, icons};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

const INFO_H: i32 = 22;
const SCROLL_W: i32 = 12;
const UI_SIZE: u16 = 13;
const IMG_BUDGET: usize = 14 << 20;
/// Batas gambar terdekode di semua tab; di atas ini gambar tab yang paling lama tidak dilihat dilepas.
const IMG_ALL_TABS: usize = 24 << 20;
const STATUS_H: i32 = chrome::STATUS_H;
/// Tepi kiri dan lebar tombol "Buka" di kanan bilah alamat.
const ADDR_X: i32 = 54;
const GO_W: i32 = 56;

const C_FG: u32 = 0x202020;
const C_DIM: u32 = 0x707070;

struct HistEntry {
    url: String,
    post: Option<(Vec<u8>, String)>,
    scroll: i32,
}

struct ImgSlot {
    info: ImgInfo,
    data: Option<Image>,
    /// Boleh diunduh. Salah hanya pada mode "muat bila diminta".
    wanted: bool,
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
    lay_reading: bool,
    need_layout: bool,
    scroll: i32,
    focus: Option<u32>,
    img_bytes: usize,
    /// Gambar dilepas karena tab lama tidak dilihat; diminta lagi saat tab dibuka.
    released: bool,
    info: Option<(String, InfoAction)>,
    find_hit: Option<usize>,
    /// JavaScript ringan, bila jalan di halaman ini.
    js: Option<js::Session>,
    /// Sertifikat yang ditolak, di halaman peringatan. Hanya halaman itu yang bisa menyetujuinya.
    cert: Option<cert::Issue>,
}

#[derive(Clone, PartialEq)]
enum InfoAction {
    Render,
    EnableJs,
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
    reading: bool,
    /// Pengalihan berturut-turut oleh skrip tanpa tindakan pengguna.
    js_navs: u8,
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
    tx: std::sync::mpsc::Sender<Resp>,
    next_id: u64,
    addr: Edit,
    find: Edit,
    focus: Focus,
    menu: Option<Menu>,
    panel: Option<Panel>,
    panel_hover: Option<usize>,
    /// Pesan sementara di bilah status.
    notice: Option<String>,
    clip_req: Option<ClipReq>,
    popup: Option<Popup>,
    hover: Option<String>,
    zoom: f32,
    w: i32,
    h: i32,
    sel_text: String,
    quit: bool,
    title_set: String,
}

enum ClipReq {
    Copy(String),
    PasteAddress,
}

impl App {
    fn tab(&mut self) -> &mut Tab {
        &mut self.tabs[self.cur]
    }

    fn tabs_h(&self) -> i32 {
        if self.tabs.len() > 1 { chrome::TAB_H } else { 0 }
    }
    fn tool_top(&self) -> i32 {
        chrome::MENU_H
    }
    fn addr_top(&self) -> i32 {
        chrome::MENU_H + chrome::TOOL_H
    }
    fn tabs_top(&self) -> i32 {
        self.addr_top() + chrome::ADDR_H
    }
    fn chrome_h(&self) -> i32 {
        self.tabs_top() + self.tabs_h()
    }
    fn content_top(&self) -> i32 {
        let info = self.tabs[self.cur].page.as_ref().is_some_and(|p| p.info.is_some());
        self.chrome_h() + if info { INFO_H } else { 0 }
    }
    fn content_h(&self) -> i32 {
        (self.h - self.content_top() - STATUS_H).max(10)
    }
    fn content_x(&self) -> i32 {
        if self.panel.is_some() { chrome::PANEL_W } else { 0 }
    }
    fn page_w(&self) -> i32 {
        (self.w - SCROLL_W - self.content_x()).max(100)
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
            reading: false,
            js_navs: 0,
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

    /// Muat gambar yang ditunda: satu (`only`) atau semua di tab aktif.
    fn load_images(&mut self, only: Option<u32>) {
        let width = self.page_w();
        let max_w = (width - 24).max(32) as u32;
        let cfg = self.cfg.clone();
        let t = &mut self.tabs[self.cur];
        let Some(page) = t.page.as_mut() else { return };
        for (k, (slot, r)) in page.imgs.iter_mut().zip(&page.doc.images).enumerate() {
            // Yang sudah diminta sedang diunduh atau sudah tampil.
            if !slot.info.show || slot.wanted || only.is_some_and(|o| o != k as u32) {
                continue;
            }
            slot.wanted = true;
            t.pending += 1;
            self.net.submit(Req {
                tab: t.id,
                gen: t.gen.load(Ordering::Relaxed),
                cur_gen: t.gen.clone(),
                url: r.url.clone(),
                kind: ReqKind::Image { idx: k as u32, max_w, attr_w: r.w, attr_h: r.h },
                width,
                cfg: cfg.clone(),
            });
        }
    }

    fn toggle_lazy_images(&mut self) {
        if self.cfg.mini_active() {
            self.notice = Some("Mini selalu menunda gambar. Klik kanan pada kotak gambar.".into());
            return;
        }
        let mut c = (*self.cfg).clone();
        c.lazy_images = !c.lazy_images;
        let on = c.lazy_images;
        if let Err(e) = c.save() {
            self.notice = Some(format!("Gagal menyimpan pengaturan: {e}"));
            return;
        }
        self.cfg = Arc::new(c);
        if on {
            self.notice = Some("Gambar halaman berikutnya dimuat hanya bila diminta (klik kanan).".into());
        } else {
            self.load_images(None);
        }
    }

    /// Minta gambar yang belum ada di memori untuk tab ke-i.
    fn request_images(&mut self, i: usize) {
        let width = self.page_w();
        let max_w = (width - 24).max(32) as u32;
        let cfg = self.cfg.clone();
        let t = &mut self.tabs[i];
        let Some(page) = t.page.as_ref() else { return };
        let gen = t.gen.load(Ordering::Relaxed);
        let mut n = 0;
        for (k, (slot, r)) in page.imgs.iter().zip(&page.doc.images).enumerate() {
            if !slot.info.show || !slot.wanted || slot.data.is_some() {
                continue;
            }
            n += 1;
            self.net.submit(Req {
                tab: t.id,
                gen,
                cur_gen: t.gen.clone(),
                url: r.url.clone(),
                kind: ReqKind::Image { idx: k as u32, max_w, attr_w: r.w, attr_h: r.h },
                width,
                cfg: cfg.clone(),
            });
        }
        t.pending = n;
    }

    /// Dipanggil saat tab yang tampil berganti. `recent` berisi id tab, yang terbaru dilihat di depan.
    fn tab_shown(&mut self, recent: &mut Vec<u64>) {
        let id = self.tabs[self.cur].id;
        recent.retain(|&x| x != id && self.tabs.iter().any(|t| t.id == x));
        recent.insert(0, id);
        if self.tabs[self.cur].page.as_ref().is_some_and(|p| p.released) {
            if let Some(p) = self.tabs[self.cur].page.as_mut() {
                p.released = false;
            }
            self.request_images(self.cur);
        }
        let mut total: usize = self.tabs.iter().filter_map(|t| t.page.as_ref()).map(|p| p.img_bytes).sum();
        for &old in recent.iter().skip(1).rev() {
            if total <= IMG_ALL_TABS {
                break;
            }
            let Some(t) = self.tabs.iter_mut().find(|t| t.id == old) else { continue };
            let Some(p) = t.page.as_mut().filter(|p| p.img_bytes > 0) else { continue };
            total -= p.img_bytes;
            p.img_bytes = 0;
            p.released = true;
            for slot in &mut p.imgs {
                slot.data = None;
            }
            // Unduhan gambar yang masih antre untuk tab itu tidak perlu lagi.
            self.net.cancel_tab(t.id);
            t.pending = 0;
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
        cache::bypass(false);
        self.popup = None;
        self.menu = None;
        self.notice = None;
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
            let js = (cfg.js_on(&url) && net::has_script(&html)).then(|| js::Boot { html, css: Default::default(), width });
            self.install_page(doc, url, Via::Direct, 200, js);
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
        if path == "percaya" || path == "kembali" {
            // Hanya dari halaman peringatan sertifikat; tautan yang sama di halaman web tidak berarti apa-apa.
            let t = &self.tabs[self.cur];
            let Some((issue, u)) = t.page.as_ref().and_then(|p| Some((p.cert.clone()?, p.url.to_string()))) else { return };
            if path == "percaya" {
                cert::accept(&issue);
                self.navigate_ex(&u, None, false, false, true);
            } else if t.hpos > 0 {
                self.go_hist(-1);
            } else {
                self.navigate("about:start", None, false, false);
            }
            return;
        }
        if path == "settings" {
            if let Some(site) = url::form_urlencoded::parse(query.as_bytes()).find(|p| p.0 == "cabut").map(|p| p.1.into_owned()) {
                cert::revoke(&site);
                msg = Some(format!("Pengecualian sertifikat untuk {site} dihapus."));
            }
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

    fn install_page(&mut self, mut doc: Doc, url: Url, via: Via, status: u16, boot: Option<js::Boot>) {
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
                    (Some(w), Some(h)) if w > 0 => Some(fit(w, h, max_w)),
                    _ => None,
                };
                // Gambar data: dan berkas lokal tidak memakai jaringan; halaman yang isinya gambar itu sendiri
                // memang sengaja dibuka.
                let wanted = (!cfg.lazy_images && via != Via::Mini)
                    || matches!(r.url.scheme(), "data" | "file") || r.url == url;
                ImgSlot { info: ImgInfo { size, show }, data: None, wanted }
            })
            .collect();
        // Kotak gambar yang belum dimuat diberi tulisan supaya cukup besar untuk diklik kanan.
        for (slot, r) in imgs.iter().zip(&mut doc.images) {
            if !slot.wanted && r.alt.trim().is_empty() {
                r.alt = "gambar".into();
            }
        }
        let mut info = None;
        if doc.js_needed && boot.is_none() {
            info = Some(match (cfg.proxy_base().is_some(), via) {
                (_, Via::Mini) => ("Mini tidak menjalankan JavaScript. Matikan Mini di Pengaturan untuk halaman ini.".into(), InfoAction::None),
                _ if via != Via::ProxyRender && !cfg.js_on(&url) => {
                    ("Halaman ini sepertinya butuh JavaScript. Klik di sini untuk menyalakan JavaScript ringan di situs ini.".into(), InfoAction::EnableJs)
                }
                (false, _) => ("Halaman ini sepertinya butuh JavaScript yang tidak didukung rbrowse.".into(), InfoAction::None),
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
        t.reading = false;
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
            lay_reading: false,
            need_layout: true,
            scroll,
            focus: None,
            img_bytes: 0,
            released: false,
            info,
            find_hit: None,
            js: None,
            cert: None,
        });
        let tid = t.id;
        let gen = t.gen.load(Ordering::Relaxed);
        let gen_arc = t.gen.clone();
        if let Some(boot) = boot {
            let ctx = js::Ctx { tab: tid, gen, cur_gen: gen_arc.clone(), cfg: cfg.clone(), url: url.clone(), out: self.tx.clone() };
            t.page.as_mut().unwrap().js = js::spawn(boot, ctx);
        }
        config::add_history(url.as_str(), &title);
        self.request_images(self.cur);
        if self.tabs[self.cur].id == tid {
            self.sync_addr();
        }
    }

    fn on_saved(&mut self, res: Result<String, String>, view: bool) {
        self.notice = Some(match res {
            Ok(path) if view => match open_viewer(&path) {
                Ok(()) => "Gambar dibuka di Ruztpi Picture Viewer".into(),
                Err(e) => format!("{e} Berkas ada di {path}"),
            },
            Ok(path) => format!("Disimpan ke {path}"),
            Err(e) => format!("Gagal menyimpan: {e}"),
        });
    }

    fn on_resp(&mut self, r: Resp) {
        let r = match r.payload {
            Payload::Saved(res, view) => return self.on_saved(res, view),
            payload => Resp { payload, ..r },
        };
        let Some(ti) = self.tabs.iter().position(|t| t.id == r.tab) else { return };
        if self.tabs[ti].gen.load(Ordering::Relaxed) != r.gen {
            return;
        }
        match r.payload {
            Payload::Saved(..) => {}
            Payload::Js(o) => self.on_js(ti, o),
            Payload::Page(p) => {
                let saved = self.cur;
                self.cur = ti;
                let p = *p;
                let status = p.status;
                self.install_page(p.doc, p.url, p.via, status, p.js.map(|b| *b));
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
            Payload::BadCert(issue) => {
                let t = &mut self.tabs[ti];
                let url = t.loading.take().unwrap_or_default();
                t.pending = 0;
                t.push_on_load = false;
                let u = Url::parse(&url).unwrap_or_else(|_| Url::parse("about:blank").unwrap());
                let saved = self.cur;
                self.cur = ti;
                let doc = self.build_local(&pages::bad_cert(&issue, &u), &u);
                self.install_page(doc, u, Via::Direct, 0, None);
                if let Some(p) = self.tabs[ti].page.as_mut() {
                    p.cert = Some(*issue);
                }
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

    // ---------- JavaScript ----------

    /// Teruskan tindakan pengguna ke skrip halaman. false = tidak ada skrip, jalankan tindakan biasa.
    fn js_send(&mut self, kind: &'static str, node: u32, key: &str) -> bool {
        let Some(p) = self.tab().page.as_mut() else { return false };
        let Some(js) = p.js.as_mut().filter(|j| j.ready && node != NONE) else { return false };
        let live = p.ctrls.iter().map(|c| (c.node, dom::Live { value: c.value.clone(), checked: c.checked, sel: c.sel })).collect();
        js.send(kind, node, key.to_string(), live);
        true
    }

    fn js_ctrl(&mut self, kind: &'static str, c: u32, key: &str) -> bool {
        let node = self.tab().page.as_ref().and_then(|p| p.ctrls.get(c as usize)).map(|c| c.node).unwrap_or(NONE);
        self.js_send(kind, node, key)
    }

    /// Klik kiri pada tautan atau elemen yang ditunggu skrip.
    fn click_link(&mut self, hb: &layout::HitBox) {
        self.hover = None;
        let node = self.tab().page.as_ref().and_then(|p| p.doc.origin.get(*p.lay.link_nodes.get(hb.link as usize)? as usize).copied()).unwrap_or(NONE);
        if !self.js_send("click", node, "") {
            if let Some(u) = self.link_url(hb) {
                self.navigate(&u, None, true, false);
            }
        }
    }

    fn set_focus(&mut self, c: Option<u32>) {
        let Some(p) = self.tab().page.as_mut() else { return };
        let old = std::mem::replace(&mut p.focus, c);
        if old != c {
            let text = |p: &Page, c: Option<u32>| c.filter(|&c| p.ctrls.get(c as usize).is_some_and(|c| matches!(c.kind, CtrlKind::Text { .. } | CtrlKind::Area)));
            let (from, to) = (text(p, old), text(p, c));
            if let Some(o) = from {
                self.js_ctrl("blur", o, "");
            }
            if let Some(n) = to {
                self.js_ctrl("focus", n, "");
            }
        }
    }

    fn on_js(&mut self, ti: usize, o: js::Out) {
        let saved = self.cur;
        match o {
            js::Out::Update { doc, seq } => self.apply_js_doc(ti, *doc, seq),
            js::Out::Idle { seq } => {
                if let Some(j) = self.tabs[ti].page.as_mut().and_then(|p| p.js.as_mut()) {
                    j.idle = seq == j.seq;
                }
            }
            js::Out::Alert(m) => {
                if let Some(p) = self.tabs[ti].page.as_mut() {
                    p.info = Some((format!("Pesan dari halaman: {m}"), InfoAction::None));
                }
            }
            js::Out::Dead(m) => {
                if let Some(p) = self.tabs[ti].page.as_mut() {
                    p.js = None;
                    p.info = Some(if self.cfg.proxy_base().is_some() { (m + " Klik untuk memuat lewat Browser Rendering.", InfoAction::Render) } else { (m, InfoAction::None) });
                }
            }
            js::Out::Submit { form, btn } => {
                self.cur = ti;
                let found = self.tabs[ti].page.as_ref().and_then(|p| {
                    let f = p.doc.forms.iter().position(|f| f.node == form)?;
                    Some((f as u32, p.ctrls.iter().position(|c| btn != NONE && c.node == btn).map(|i| i as u32)))
                });
                if let Some((f, b)) = found {
                    self.submit(f, b);
                }
                self.cur = saved;
            }
            js::Out::Nav { url, mode } => {
                let t = &mut self.tabs[ti];
                let Some(p) = t.page.as_mut() else { return };
                // Halaman web tidak boleh membuka berkas lokal atau halaman internal.
                let web = matches!(p.url.scheme(), "http" | "https");
                if web && !url.starts_with("http://") && !url.starts_with("https://") {
                    return;
                }
                let user = p.js.as_ref().is_some_and(|j| j.seq > 0);
                t.js_navs = if user { 0 } else { t.js_navs + 1 };
                if t.js_navs > 4 {
                    p.info = Some((format!("Halaman terus mengalihkan ke {url}. Klik untuk membuka."), InfoAction::Go(url)));
                    return;
                }
                self.cur = ti;
                if mode == 2 {
                    self.reload(false);
                } else {
                    self.navigate(&url, None, user && mode == 0, false);
                }
                self.cur = saved;
            }
        }
        if saved == ti && self.focus == Focus::Page && self.tabs[ti].loading.is_some() {
            self.sync_addr();
        }
    }

    /// Pasang tampilan baru dari skrip tanpa kehilangan posisi gulir, ketikan, dan gambar.
    fn apply_js_doc(&mut self, ti: usize, mut doc: Doc, seq: u64) {
        let cfg = self.cfg.clone();
        let width = self.page_w();
        let max_w = (width - 24).max(32) as u32;
        let t = &mut self.tabs[ti];
        let Some(p) = t.page.as_mut() else { return };
        let Some(j) = p.js.as_mut() else { return };
        let first = !j.ready;
        j.ready = true;
        j.acked = seq;
        // Pengguna sudah mengetik lagi sejak skrip melihat isian: ketikan terbaru yang menang.
        let stale = first || seq < j.seq;
        let mut ctrls = std::mem::take(&mut doc.controls);
        for c in &mut ctrls {
            // Tampilan pertama dibuat tanpa skrip dan belum punya node yang sama; cocokkan lewat nama.
            let old = p.ctrls.iter().find(|o| if first { !c.name.is_empty() && o.name == c.name && o.kind == c.kind && o.value != o.initial } else { o.node == c.node });
            if let Some(o) = old {
                if stale {
                    (c.value, c.checked, c.sel) = (o.value.clone(), o.checked, o.sel);
                }
                c.cursor = if c.value == o.value { o.cursor.min(c.value.len()) } else { c.value.len() };
            }
        }
        let remap = |i: u32| {
            let o = p.ctrls.get(i as usize)?;
            ctrls.iter().position(|c| if first { c.name == o.name && c.kind == o.kind && !c.name.is_empty() } else { c.node == o.node }).map(|i| i as u32)
        };
        p.focus = p.focus.and_then(remap);
        if ti == self.cur {
            self.popup = self.popup.take().and_then(|pp| Some(Popup { ctrl: remap(pp.ctrl)?, ..pp }));
        }
        p.ctrls = ctrls;
        // Gambar lama tetap di nomornya supaya unduhan yang masih berjalan sampai ke tempat yang benar.
        let mut images = std::mem::take(&mut p.doc.images);
        let known = images.len();
        let map: Vec<u32> = std::mem::take(&mut doc.images)
            .into_iter()
            .map(|r| match images.iter().position(|o| o.url == r.url && o.w == r.w && o.h == r.h) {
                Some(i) => i as u32,
                None => {
                    images.push(r);
                    images.len() as u32 - 1
                }
            })
            .collect();
        for ni in &mut doc.node_img {
            ni.1 = map[ni.1 as usize];
        }
        doc.images = images;
        for (i, r) in doc.images.iter().enumerate().skip(known) {
            let show = cfg.images && i < cfg.max_images as usize;
            let wanted = !cfg.lazy_images || matches!(r.url.scheme(), "data" | "file");
            p.imgs.push(ImgSlot { info: ImgInfo { size: r.w.zip(r.h).map(|(w, h)| fit(w, h, max_w)), show }, data: None, wanted });
            if show && wanted {
                t.pending += 1;
                self.net.submit(Req {
                    tab: t.id,
                    gen: t.gen.load(Ordering::Relaxed),
                    cur_gen: t.gen.clone(),
                    url: r.url.clone(),
                    kind: ReqKind::Image { idx: i as u32, max_w, attr_w: r.w, attr_h: r.h },
                    width,
                    cfg: cfg.clone(),
                });
            }
        }
        if !doc.title.is_empty() {
            t.title = doc.title.clone();
        }
        if first && doc.js_needed {
            p.info = Some(if cfg.proxy_base().is_some() {
                ("JavaScript ringan belum cukup untuk halaman ini. Klik di sini (atau Ctrl+J) untuk memuat lewat Browser Rendering.".into(), InfoAction::Render)
            } else {
                ("JavaScript ringan belum cukup untuk halaman ini; situsnya terlalu berat untuk rbrowse.".into(), InfoAction::None)
            });
        }
        p.doc = doc;
        p.need_layout = true;
        p.find_hit = None;
        self.hover = None;
    }

    fn js_on(&self) -> bool {
        self.tabs[self.cur].page.as_ref().is_some_and(|p| p.via != Via::Mini && self.cfg.js_on(&p.url))
    }

    fn toggle_js(&mut self) {
        if self.cfg.mini_active() {
            self.notice = Some("Matikan Mini di Pengaturan untuk memakai JavaScript.".into());
            return;
        }
        let Some(url) = self.tabs[self.cur].page.as_ref().map(|p| p.url.clone()) else { return };
        if !matches!(url.scheme(), "http" | "https" | "file") {
            self.notice = Some("Buka sebuah situs dulu, lalu nyalakan JavaScript untuk situs itu.".into());
            return;
        }
        let on = !self.cfg.js_on(&url);
        self.cfg.set_js(&url, on);
        self.reload(false);
        self.notice = Some(format!("JavaScript ringan {} untuk {}", if on { "dinyalakan" } else { "dimatikan" }, config::site(&url)));
    }

    /// Skrip masih mungkin mengirim sesuatu, jadi antarmuka perlu memeriksa saluran.
    fn js_active(&self) -> bool {
        self.tabs.iter().any(|t| t.page.as_ref().and_then(|p| p.js.as_ref()).is_some_and(|j| !j.idle))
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
        let reading = t.reading;
        if p.lay_w == w && p.lay_zoom == zoom && p.lay_reading == reading && !p.need_layout && !force {
            return;
        }
        let infos: Vec<ImgInfo> = p.imgs.iter().map(|s| ImgInfo { size: s.info.size, show: s.info.show }).collect();
        // Pertahankan posisi baca relatif saat lebar berubah.
        let frac = if p.lay.height > 0 { p.scroll as f64 / p.lay.height as f64 } else { 0.0 };
        let width_changed = p.lay_w != w || p.lay_zoom != zoom;
        let mode_changed = p.lay_reading != reading;
        p.lay = layout::layout(&p.doc, &p.ctrls, &infos, fonts, w, zoom, reading);
        p.lay_reading = reading;
        if mode_changed {
            p.scroll = 0;
            p.find_hit = None;
        } else if width_changed && p.lay_w != 0 {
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
        // Segarkan: ambil ulang CSS dan gambar, jangan dari cache.
        cache::bypass(true);
        self.tab().restore_scroll = Some(sc);
    }

    fn render_reload(&mut self) {
        if self.cfg.mini_active() {
            self.notice = Some("Mini tidak memakai Browser Run. Matikan Mini di Pengaturan dahulu.".into());
            return;
        }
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
        if self.panel.as_ref().is_some_and(|p| p.kind == PanelKind::Favorites) {
            self.open_panel(PanelKind::Favorites);
        }
        if let Some(p) = self.tab().page.as_mut() {
            p.info = Some(("Halaman ditambahkan ke Favorit (Ctrl+I untuk melihat).".into(), InfoAction::None));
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
                let len = p.ctrls[c as usize].value.len();
                p.ctrls[c as usize].cursor = len;
                self.focus = Focus::Page;
                self.set_focus(Some(c));
                self.js_ctrl("click", c, "");
            }
            CtrlKind::Check => {
                p.ctrls[c as usize].checked ^= true;
                self.set_focus(Some(c));
                self.js_ctrl("click", c, "");
            }
            CtrlKind::Radio => {
                let name = ctrl.name.clone();
                for (i, o) in p.ctrls.iter_mut().enumerate() {
                    if o.kind == CtrlKind::Radio && o.name == name && o.form == form {
                        o.checked = i as u32 == c;
                    }
                }
                self.set_focus(Some(c));
                self.js_ctrl("click", c, "");
            }
            CtrlKind::Submit => {
                self.set_focus(Some(c));
                if !self.js_ctrl("click", c, "") && form != NONE {
                    self.submit(form, Some(c));
                }
            }
            CtrlKind::Reset | CtrlKind::Button => {
                self.set_focus(Some(c));
                self.js_ctrl("click", c, "");
            }
            CtrlKind::Select(opts) => {
                let sel = ctrl.sel;
                self.set_focus(Some(c));
                self.popup = Some(Popup { ctrl: c, x: sx, y: sy, w: 0, scroll: sel.saturating_sub(3).min(opts.len().saturating_sub(1)) });
            }
            CtrlKind::Hidden | CtrlKind::File => {}
        }
    }

    fn focus_next(&mut self, back: bool) {
        let Some(p) = self.tab().page.as_mut() else { return };
        let has_js = p.js.is_some();
        let order: Vec<u32> = p
            .lay
            .boxes
            .iter()
            .filter(|b| b.ctrl != NONE)
            .map(|b| b.ctrl)
            .filter(|&c| !matches!(p.ctrls[c as usize].kind, CtrlKind::Hidden | CtrlKind::File) && (has_js || p.ctrls[c as usize].kind != CtrlKind::Button))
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
        let len = p.ctrls[c as usize].value.len();
        p.ctrls[c as usize].cursor = len;
        self.set_focus(Some(c));
        let Some(p) = self.tab().page.as_mut() else { return };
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
                let before = c.value.clone();
                let mut e = Edit { text: std::mem::take(&mut c.value), cur: c.cursor.min(c.cursor), all: false };
                e.cur = e.cur.min(e.text.len());
                let mut used = true;
                match (ks, ch) {
                    (0xff0d | 0xff8d, _) if kind == CtrlKind::Area => e.insert("\n"),
                    (0xff0d | 0xff8d, _) => {
                        c.value = e.text;
                        c.cursor = e.cur;
                        if !self.js_ctrl("enter", fc, "") && form != NONE {
                            let Some(p) = self.tabs[self.cur].page.as_ref() else { return true };
                            // Kirim dengan tombol submit pertama formulir, bila ada.
                            let btn = p.ctrls.iter().position(|o| o.form == form && o.kind == CtrlKind::Submit).map(|i| i as u32);
                            self.submit(form, btn);
                        }
                        return true;
                    }
                    (0xff1b, _) => {
                        c.value = e.text;
                        self.set_focus(None);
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
                let changed = before != e.text;
                c.value = e.text;
                c.cursor = e.cur;
                if changed {
                    let key = ch.filter(|c| !c.is_control()).map(String::from).unwrap_or_else(|| if ks == 0xff08 { "Backspace".into() } else { "Unidentified".into() });
                    self.js_ctrl("input", fc, &key);
                }
                used
            }
            CtrlKind::Check | CtrlKind::Radio if ks == 0x20 => {
                let (x, y) = (0, 0);
                self.activate_ctrl(fc, x, y);
                true
            }
            CtrlKind::Submit | CtrlKind::Button if ks == 0x20 || ks == 0xff0d => {
                self.activate_ctrl(fc, 0, 0);
                true
            }
            CtrlKind::Select(opts) => {
                let c = &mut p.ctrls[fc as usize];
                match ks {
                    0xff52 | 0xff54 => {
                        let old = c.sel;
                        c.sel = if ks == 0xff52 { c.sel.saturating_sub(1) } else { c.sel.saturating_add(1).min(opts.len().saturating_sub(1)) };
                        if c.sel != old {
                            self.js_ctrl("change", fc, "");
                        }
                    }
                    0x20 | 0xff0d => {
                        let (x, y) = p.lay.boxes.iter().find(|b| b.ctrl == fc).map(|b| (b.x, b.y + b.h - p.scroll)).unwrap_or((0, 0));
                        let top = self.content_top();
                        let ox = self.content_x();
                        self.activate_ctrl(fc, x + ox, y + top);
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
                            self.js_ctrl("input", fc, "Unidentified");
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

    fn buttons(&self) -> Vec<Button> {
        let t = &self.tabs[self.cur];
        let loading = t.loading.is_some() || t.pending > 0;
        let panel = self.panel.as_ref().map(|p| p.kind);
        let site = t.page.as_ref().is_some_and(|p| p.url.scheme() != "about");
        let via_js = t.page.as_ref().is_some_and(|p| p.via == Via::ProxyRender);
        let b = |cmd, label, icon, enabled, pressed, gap| Button { cmd, label, icon, enabled, pressed, gap };
        vec![
            b(Cmd::Back, "Kembali", &icons::BACK, t.hpos > 0, false, false),
            b(Cmd::Forward, "Maju", &icons::FORWARD, t.hpos + 1 < t.hist.len(), false, false),
            b(Cmd::Stop, "Berhenti", &icons::STOP, loading, false, false),
            b(Cmd::Refresh, "Segarkan", &icons::REFRESH, true, false, false),
            b(Cmd::Home, "Beranda", &icons::HOME, true, false, false),
            b(Cmd::Search, "Cari", &icons::SEARCH, true, false, true),
            b(Cmd::FavPanel, "Favorit", &icons::FAVORITE, true, panel == Some(PanelKind::Favorites), false),
            b(Cmd::HistPanel, "Riwayat", &icons::HISTORY, true, panel == Some(PanelKind::History), false),
            b(Cmd::Reading, "Baca", &icons::READ, true, t.reading, true),
            b(Cmd::Downloads, "Unduhan", &icons::DOWNLOAD, true, false, false),
            b(Cmd::ToggleJs, "JS", &icons::JS, site, via_js || self.js_on(), false),
        ]
    }

    fn draw(&mut self, fb: &mut Fb, f: &mut Fonts) {
        let (w, h) = (self.w, self.h);
        fb.no_clip();
        chrome::menubar(fb, f, w, self.menu.as_ref().and_then(|m| m.bar));
        chrome::toolbar(fb, f, self.tool_top(), w, &self.buttons());
        // Bilah alamat.
        let ay = self.addr_top();
        fb.rect(0, ay, w, chrome::ADDR_H, chrome::FACE);
        f.draw(fb, 8, ay + 17, "Alamat", chrome::UI, Face::Regular, C_FG, ADDR_X - 8);
        let ax = ADDR_X;
        let aw = (w - ax - GO_W - 6).max(40);
        fb.rect(ax, ay + 2, aw, 21, 0xffffff);
        chrome::sunken(fb, ax, ay + 2, aw, 21);
        {
            let e = &self.addr;
            let focused = self.focus == Focus::Addr;
            let placeholder = !focused && e.text.is_empty();
            let shown = if placeholder { "Ketik alamat atau kata kunci" } else { &e.text };
            // Gulir teks agar kursor terlihat.
            let cw = f.width(&e.text[..e.cur.min(e.text.len())], UI_SIZE, Face::Regular);
            let off = if focused { (cw - (aw - 14)).max(0) } else { 0 };
            fb.set_clip(ax + 2, ay + 4, aw - 4, 17);
            if e.all && focused {
                let tw = f.width(&e.text, UI_SIZE, Face::Regular);
                fb.rect(ax + 5 - off, ay + 4, tw + 2, 17, 0xc6e0bd);
            }
            f.draw(fb, ax + 6 - off, ay + 17, shown, UI_SIZE, Face::Regular, if placeholder { 0x808080 } else { C_FG }, i32::MAX / 2);
            if focused {
                fb.rect(ax + 6 + cw - off, ay + 5, 1, 15, C_FG);
            }
            fb.no_clip();
        }
        let gx = w - GO_W - 2;
        chrome::raised(fb, gx, ay + 2, GO_W, 21);
        chrome::icon(fb, gx + 5, ay + 4, &icons::FORWARD, true);
        f.draw(fb, gx + 25, ay + 17, "Buka", chrome::UI, Face::Regular, C_FG, GO_W - 25);
        // Bilah tab (hanya bila lebih dari satu).
        if self.tabs.len() > 1 {
            let y = self.tabs_top();
            fb.rect(0, y, w, chrome::TAB_H, chrome::FACE);
            let n = self.tabs.len() as i32;
            let tw = ((w - 26) / n.max(1)).clamp(40, 180);
            for (i, t) in self.tabs.iter().enumerate() {
                let x = i as i32 * tw;
                if x > w - 26 {
                    break;
                }
                let act = i == self.cur;
                if act {
                    fb.rect(x + 1, y, tw - 2, chrome::TAB_H, 0xffffff);
                }
                chrome::raised(fb, x + 1, y + 1, tw - 2, chrome::TAB_H - 1);
                let label = if t.loading.is_some() { format!("⏳ {}", t.title) } else { t.title.clone() };
                f.draw(fb, x + 7, y + 14, &label, chrome::UI, if act { Face::Bold } else { Face::Regular }, C_FG, tw - 27);
                f.draw(fb, x + tw - 15, y + 14, "×", UI_SIZE, Face::Regular, C_DIM, 12);
            }
            let px = (n * tw).min(w - 24);
            f.draw(fb, px + 8, y + 15, "+", 15, Face::Bold, C_FG, 18);
        }
        // Bilah info.
        let top = self.content_top();
        let t = &self.tabs[self.cur];
        if let Some((msg, _)) = t.page.as_ref().and_then(|p| p.info.as_ref()) {
            let iy = self.chrome_h();
            fb.rect(0, iy, w, INFO_H, 0xfff1b8);
            fb.rect(0, iy + INFO_H - 1, w, 1, 0xe0c870);
            f.draw(fb, 8, iy + 15, msg, 12, Face::Regular, 0x403000, w - 30);
            f.draw(fb, w - 18, iy + 15, "×", 13, Face::Regular, 0x605020, 14);
        }
        // Isi halaman.
        let ch = self.content_h();
        let pw = self.page_w();
        let ox = self.content_x();
        fb.set_clip(ox, top, pw, ch);
        let t = &self.tabs[self.cur];
        match &t.page {
            Some(p) => {
                let images = |i: u32| p.imgs[i as usize].data.as_ref();
                paint(fb, f, &Paint { lay: &p.lay, ctrls: &p.ctrls, images: &images, focus: p.focus, mark: p.find_hit }, ox, top, pw, ch, p.scroll);
                // Bilah gulir.
                fb.no_clip();
                let sx = ox + pw;
                fb.rect(sx, top, SCROLL_W, ch, 0xe6ebe2);
                if p.lay.height > ch {
                    let th = (ch as i64 * ch as i64 / p.lay.height as i64).max(20) as i32;
                    let ty2 = top + ((ch - th) as i64 * p.scroll as i64 / (p.lay.height - ch).max(1) as i64) as i32;
                    fb.rect(sx, ty2, SCROLL_W, th, chrome::FACE);
                    chrome::raised(fb, sx, ty2, SCROLL_W, th);
                }
            }
            None => {
                fb.rect(ox, top, pw, ch, 0xffffff);
                if let Some(l) = &t.loading {
                    f.draw(fb, ox + 20, top + 30, &format!("Memuat {l} …"), 14, Face::Regular, C_DIM, pw - 40);
                }
                fb.no_clip();
                fb.rect(ox + pw, top, SCROLL_W, ch, 0xe6ebe2);
            }
        }
        if let Some(err) = &t.error {
            fb.rect(ox, top, pw, 24, 0xf8d0d0);
            f.draw(fb, ox + 8, top + 17, err, 13, Face::Regular, 0x600000, pw - 16);
        }
        fb.no_clip();
        if let Some(p) = &self.panel {
            p.draw(fb, f, top, self.content_h(), self.panel_hover);
        }
        self.draw_status(fb, f, h - STATUS_H);
        if let Some(m) = &self.menu {
            m.draw(fb, f);
        }
        let t = &self.tabs[self.cur];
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

    fn draw_status(&self, fb: &mut Fb, f: &mut Fonts, sy: i32) {
        let w = self.w;
        let t = &self.tabs[self.cur];
        fb.rect(0, sy, w, STATUS_H, chrome::FACE);
        let mode = match (self.cfg.proxy_base().is_some(), t.page.as_ref().map(|p| p.via)) {
            (_, Some(Via::Mini)) => "Mini",
            (_, Some(Via::ProxyRender)) => "Proxy+JS",
            _ if t.page.as_ref().is_some_and(|p| p.js.is_some()) => "Langsung+JS",
            (true, Some(Via::Direct)) if t.page.as_ref().is_some_and(|p| matches!(p.url.scheme(), "http" | "https")) => "Langsung*",
            (true, _) => "Proxy",
            (false, _) => "Langsung",
        };
        // Zona kanan: cara halaman diambil.
        let zw = 92;
        chrome::sunken(fb, w - zw, sy + 2, zw - 2, STATUS_H - 3);
        f.draw(fb, w - zw + 7, sy + 14, mode, 12, Face::Bold, if mode.starts_with("Proxy") { 0x1f5a2a } else { C_FG }, zw - 12);
        // Kemajuan pemuatan (digambar hanya saat ada perubahan, tanpa animasi).
        let pw = 96;
        let px = w - zw - pw - 2;
        chrome::sunken(fb, px, sy + 2, pw, STATUS_H - 3);
        let total = t.page.as_ref().map(|p| p.imgs.iter().filter(|i| i.info.show).count()).unwrap_or(0);
        let blocks = if t.loading.is_some() {
            2
        } else if t.pending > 0 && total > 0 {
            (total.saturating_sub(t.pending as usize) * 9 / total) as i32 + 1
        } else {
            0
        };
        for i in 0..blocks.min(10) {
            fb.rect(px + 4 + i * 9, sy + 5, 7, STATUS_H - 9, 0x296931);
        }
        let status = if self.focus == Focus::Find {
            let found = t.page.as_ref().is_some_and(|p| p.find_hit.is_some());
            format!("Cari: {}▏ {}", self.find.text, if self.find.text.is_empty() || found { "" } else { "(tidak ditemukan)" })
        } else if let Some(hv) = &self.hover {
            hv.clone()
        } else if let Some(n) = &self.notice {
            n.clone()
        } else if let Some(l) = &t.loading {
            format!("Memuat {l} …")
        } else if t.pending > 0 {
            format!("Memuat gambar… ({} tersisa)", t.pending)
        } else if let Some(p) = &t.page {
            let mut s = String::new();
            if p.status >= 400 {
                s = format!("HTTP {} · ", p.status);
            }
            if t.reading {
                s + "Mode baca (F9 untuk kembali)"
            } else {
                let run = p.js.as_ref().is_some_and(|j| !j.ready);
                if run {
                    s += "Menjalankan JavaScript… · ";
                }
                let waiting = p.imgs.iter().filter(|i| i.info.show && !i.wanted).count();
                let hint = if waiting > 0 { format!(" · {waiting} belum dimuat (klik kanan)") } else { String::new() };
                s + &format!("Selesai · {} tautan, {} gambar", p.lay.links.iter().filter(|l| !l.is_empty()).count(), p.imgs.iter().filter(|i| i.data.is_some()).count()) + &hint
            }
        } else {
            String::new()
        };
        chrome::sunken(fb, 1, sy + 2, px - 3, STATUS_H - 3);
        f.draw(fb, 8, sy + 14, &status, 12, Face::Regular, C_FG, px - 16);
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
                        let old = std::mem::replace(&mut p.ctrls[pp.ctrl as usize].sel, i);
                        if old != i {
                            self.js_ctrl("change", pp.ctrl, "");
                        }
                    }
                }
            }
        }
        true
    }

    fn open_panel(&mut self, kind: PanelKind) {
        let mut items = config::read_list(if kind == PanelKind::Favorites { "bookmarks" } else { "history" });
        items.reverse();
        items.truncate(200);
        self.panel = Some(Panel { kind, items, scroll: 0 });
        self.panel_hover = None;
    }

    fn toggle_panel(&mut self, kind: PanelKind) {
        if self.panel.as_ref().is_some_and(|p| p.kind == kind) {
            self.panel = None;
        } else {
            self.open_panel(kind);
        }
    }

    fn open_bar_menu(&mut self, fonts: &mut Fonts, i: usize) {
        let t = &self.tabs[self.cur];
        let has_page = t.page.is_some();
        let (back, fwd) = (t.hpos > 0, t.hpos + 1 < t.hist.len());
        let loading = t.loading.is_some() || t.pending > 0;
        let entries = match i {
            0 => vec![
                Entry::new("Tab baru", "Ctrl+T", Cmd::NewTab),
                Entry::new("Buka alamat…", "Ctrl+L", Cmd::OpenAddress),
                Entry::new("Tutup tab", "Ctrl+W", Cmd::CloseTab),
                Entry::sep(),
                Entry::new("Daftar unduhan", "Ctrl+U", Cmd::Downloads),
                Entry::sep(),
                Entry::new("Keluar", "Ctrl+Q", Cmd::Quit),
            ],
            1 => vec![
                Entry::new("Salin alamat", "", Cmd::CopyAddress).enabled(has_page),
                Entry::new("Tempel ke alamat", "", Cmd::PasteAddress),
                Entry::sep(),
                Entry::new("Cari di halaman", "Ctrl+F", Cmd::Find).enabled(has_page),
                Entry::new("Cari berikutnya", "F3", Cmd::FindNext).enabled(has_page),
            ],
            2 => vec![
                Entry::new("Kembali", "Alt+←", Cmd::Back).enabled(back),
                Entry::new("Maju", "Alt+→", Cmd::Forward).enabled(fwd),
                Entry::new("Berhenti", "Esc", Cmd::Stop).enabled(loading),
                Entry::new("Segarkan", "F5", Cmd::Refresh),
                Entry::new("Beranda", "Alt+Home", Cmd::Home),
                Entry::sep(),
                Entry::new(if t.reading { "Tampilan biasa" } else { "Mode baca" }, "F9", Cmd::Reading).enabled(has_page),
                Entry::new("Perbesar", "Ctrl++", Cmd::ZoomIn),
                Entry::new("Perkecil", "Ctrl+-", Cmd::ZoomOut),
                Entry::new("Ukuran normal", "Ctrl+0", Cmd::ZoomReset),
                Entry::sep(),
                Entry::new(if self.cfg.lazy_images && !self.cfg.mini_active() { "Muat gambar langsung" } else { "Muat gambar bila diminta" }, "", Cmd::ToggleLazyImages).enabled(!self.cfg.mini_active()),
                Entry::sep(),
                Entry::new("Panel Favorit", "Ctrl+I", Cmd::FavPanel),
                Entry::new("Panel Riwayat", "Ctrl+H", Cmd::HistPanel),
            ],
            3 => {
                let mut v = vec![
                    Entry::new("Tambah ke Favorit", "Ctrl+D", Cmd::AddFavorite).enabled(has_page),
                    Entry::new("Atur Favorit…", "Ctrl+B", Cmd::OrganizeFavorites),
                ];
                let fav = config::read_list("bookmarks");
                if !fav.is_empty() {
                    v.push(Entry::sep());
                    let room = ((self.h - chrome::MENU_H - 70) / chrome::ROW_H).clamp(1, 15) as usize;
                    for (url, title) in fav.into_iter().rev().take(room) {
                        let label = if title.is_empty() { url.clone() } else { title };
                        v.push(Entry::new(label, "", Cmd::Go(url)));
                    }
                }
                v
            }
            4 => vec![
                Entry::new(if self.js_on() { "Matikan JavaScript di situs ini" } else { "Nyalakan JavaScript di situs ini" }, "Ctrl+Shift+J", Cmd::ToggleJs).enabled(has_page && !self.cfg.mini_active()),
                Entry::new("Muat ulang lewat Browser Rendering", "Ctrl+J", Cmd::Render).enabled(!self.cfg.mini_active()),
                Entry::new("Buka langsung tanpa proxy", "", Cmd::Direct).enabled(self.cfg.proxy_base().is_some()),
                Entry::new("Riwayat lengkap", "", Cmd::ShowHistory),
                Entry::sep(),
                Entry::new("Pengaturan…", "Ctrl+,", Cmd::Settings),
            ],
            _ => vec![Entry::new("Bantuan dan pintasan", "F1", Cmd::Help), Entry::new("Tentang Ruztpi Browser", "", Cmd::About)],
        };
        let x = chrome::menu_spans(fonts)[i].0;
        let mut m = Menu { x, y: chrome::MENU_H - 2, w: 0, entries, sel: None, bar: Some(i) };
        m.place(fonts, self.w, self.h);
        self.menu = Some(m);
        self.popup = None;
    }

    /// Indeks gambar di bawah penunjuk.
    fn image_at(&self, x: i32, y: i32) -> Option<(u32, Url)> {
        let top = self.content_top();
        let p = self.tabs[self.cur].page.as_ref()?;
        let (x, py) = (x - self.content_x(), y - top + p.scroll);
        p.lay.items.iter().rev().find_map(|it| match it {
            Item::Img { x: ix, y: iy, w, h, img, .. } if x >= *ix && x < ix + w && py >= *iy && py < iy + h => {
                p.doc.images.get(*img as usize).map(|r| (*img, r.url.clone()))
            }
            _ => None,
        })
    }

    fn open_context_menu(&mut self, fonts: &mut Fonts, x: i32, y: i32) {
        let t = &self.tabs[self.cur];
        let link = self.hit(x, y).filter(|b| b.ctrl == NONE).and_then(|b| self.link_url(&b));
        let img = self.image_at(x, y);
        let mut v = Vec::new();
        if let Some(u) = link {
            v.push(Entry::new("Buka tautan", "", Cmd::Go(u.clone())));
            v.push(Entry::new("Buka di tab baru", "", Cmd::GoNewTab(u.clone())));
            v.push(Entry::new("Salin alamat tautan", "", Cmd::Copy(u.clone())));
            v.push(Entry::new("Simpan tautan", "", Cmd::Save(u.clone())).enabled(u.starts_with("http")));
            v.push(Entry::sep());
        }
        let waiting = |k: Option<u32>| {
            t.page.as_ref().is_some_and(|p| p.imgs.iter().enumerate().any(|(i, s)| s.info.show && !s.wanted && k.is_none_or(|k| k == i as u32)))
        };
        if let Some((k, _)) = img.as_ref().filter(|(k, _)| waiting(Some(*k))) {
            v.push(Entry::new("Muat gambar ini", "", Cmd::LoadImage(Some(*k))));
        }
        if waiting(None) {
            v.push(Entry::new("Muat semua gambar", "", Cmd::LoadImage(None)));
            v.push(Entry::sep());
        }
        if let Some((_, u)) = img {
            let remote = matches!(u.scheme(), "http" | "https");
            let u = u.to_string();
            v.push(Entry::new("Lihat di Picture Viewer", "", Cmd::ViewImage(u.clone())).enabled(remote || u.starts_with("file:")));
            v.push(Entry::new("Buka gambar di tab baru", "", Cmd::GoNewTab(u.clone())));
            v.push(Entry::new("Salin alamat gambar", "", Cmd::Copy(u.clone())));
            v.push(Entry::new("Simpan gambar", "", Cmd::Save(u)).enabled(remote));
            v.push(Entry::sep());
        }
        v.push(Entry::new("Kembali", "", Cmd::Back).enabled(t.hpos > 0));
        v.push(Entry::new("Maju", "", Cmd::Forward).enabled(t.hpos + 1 < t.hist.len()));
        v.push(Entry::new("Segarkan", "", Cmd::Refresh));
        v.push(Entry::sep());
        v.push(Entry::new("Tambah ke Favorit", "", Cmd::AddFavorite).enabled(t.page.is_some()));
        v.push(Entry::new(if t.reading { "Tampilan biasa" } else { "Mode baca" }, "", Cmd::Reading).enabled(t.page.is_some()));
        let mut m = Menu { x, y, w: 0, entries: v, sel: None, bar: None };
        m.place(fonts, self.w, self.h);
        self.menu = Some(m);
        self.popup = None;
    }

    fn save(&mut self, url: &str, view: bool) {
        let Ok(url) = Url::parse(url) else { return };
        if view && url.scheme() == "file" {
            let res = url.to_file_path().map(|p| p.display().to_string()).map_err(|_| "alamat berkas rusak".to_string());
            self.on_saved(res, true);
            return;
        }
        self.notice = Some("Mengunduh…".into());
        // Tab 0 tidak pernah dipakai, jadi unduhan tidak ikut batal saat pindah halaman.
        let gen = Arc::new(AtomicU64::new(0));
        self.net.submit(Req { tab: 0, gen: 0, cur_gen: gen, url, kind: ReqKind::Save { view }, width: self.page_w(), cfg: self.cfg.clone() });
    }

    fn stop(&mut self) {
        let t = self.tab();
        if t.loading.is_some() || t.pending > 0 {
            t.gen.fetch_add(1, Ordering::Relaxed);
            let had = t.loading.take().is_some();
            t.pending = 0;
            if had {
                self.sync_addr();
            }
        }
    }

    fn start_typing_address(&mut self, clear: bool) {
        self.focus = Focus::Addr;
        if clear {
            self.addr.set("");
        } else {
            self.addr.all = true;
            self.addr.cur = self.addr.text.len();
        }
    }

    fn run(&mut self, cmd: Cmd) {
        self.menu = None;
        self.notice = None;
        match cmd {
            Cmd::NewTab => {
                self.new_tab(None, true);
                self.start_typing_address(true);
            }
            Cmd::CloseTab => self.close_tab(self.cur),
            Cmd::OpenAddress => self.start_typing_address(false),
            Cmd::Quit => self.quit = true,
            Cmd::CopyAddress => {
                if let Some(p) = &self.tabs[self.cur].page {
                    self.clip_req = Some(ClipReq::Copy(p.url.to_string()));
                }
            }
            Cmd::PasteAddress => {
                self.start_typing_address(false);
                self.clip_req = Some(ClipReq::PasteAddress);
            }
            Cmd::Find => {
                self.focus = Focus::Find;
                self.find.all = true;
            }
            Cmd::FindNext => self.find_next(),
            Cmd::Back => self.go_hist(-1),
            Cmd::Forward => self.go_hist(1),
            Cmd::Stop => self.stop(),
            Cmd::Refresh => self.reload(false),
            Cmd::Home => {
                let u = self.cfg.home.clone();
                self.navigate(&u, None, true, false);
            }
            Cmd::Search => {
                self.start_typing_address(true);
                self.notice = Some("Ketik kata kunci di bilah alamat lalu tekan Enter".into());
            }
            Cmd::ZoomIn => self.zoom = (self.zoom + 0.1).min(2.5),
            Cmd::ZoomOut => self.zoom = (self.zoom - 0.1).max(0.6),
            Cmd::ZoomReset => self.zoom = 1.0,
            Cmd::Reading => {
                let t = self.tab();
                if t.page.is_some() {
                    t.reading = !t.reading;
                }
            }
            Cmd::FavPanel => self.toggle_panel(PanelKind::Favorites),
            Cmd::HistPanel => self.toggle_panel(PanelKind::History),
            Cmd::Downloads => self.navigate("about:downloads", None, true, false),
            Cmd::AddFavorite => self.bookmark(),
            Cmd::OrganizeFavorites => self.navigate("about:bookmarks", None, true, false),
            Cmd::ShowHistory => self.navigate("about:history", None, true, false),
            Cmd::Render => self.render_reload(),
            Cmd::ToggleJs => self.toggle_js(),
            Cmd::Direct => {
                if let Some(e) = self.tabs[self.cur].hist.get(self.tabs[self.cur].hpos) {
                    let u = e.url.clone();
                    self.navigate_ex(&u, None, false, false, true);
                }
            }
            Cmd::Settings => self.navigate("about:settings", None, true, false),
            Cmd::Help => self.navigate("about:help", None, true, false),
            Cmd::About => self.navigate("about:tentang", None, true, false),
            Cmd::Go(u) => self.navigate(&u, None, true, false),
            Cmd::GoNewTab(u) => self.new_tab(Some(u), false),
            Cmd::Copy(u) => self.clip_req = Some(ClipReq::Copy(u)),
            Cmd::Save(u) => self.save(&u, false),
            Cmd::ViewImage(u) => self.save(&u, true),
            Cmd::LoadImage(k) => self.load_images(k),
            Cmd::ToggleLazyImages => self.toggle_lazy_images(),
        }
    }

    fn info_click(&mut self) {
        let act = self.tabs[self.cur].page.as_ref().and_then(|p| p.info.as_ref()).map(|i| i.1.clone());
        match act {
            Some(InfoAction::Render) => self.render_reload(),
            Some(InfoAction::EnableJs) => self.toggle_js(),
            Some(InfoAction::Go(u)) => self.navigate(&u, None, true, false),
            _ => {}
        }
    }

    fn hit(&self, x: i32, y: i32) -> Option<layout::HitBox> {
        let top = self.content_top();
        let p = self.tabs[self.cur].page.as_ref()?;
        let ox = self.content_x();
        if y < top || y >= top + self.content_h() || x < ox || x >= ox + self.page_w() {
            return None;
        }
        let x = x - ox;
        let py = y - top + p.scroll;
        p.lay.boxes.iter().rev().find(|b| x >= b.x && x < b.x + b.w && py >= b.y && py < b.y + b.h).copied()
    }

    fn link_url(&self, b: &layout::HitBox) -> Option<String> {
        let p = self.tabs[self.cur].page.as_ref()?;
        p.lay.links.get(b.link as usize).filter(|u| !u.is_empty()).cloned()
    }
}

/// Ukuran gambar setelah dibatasi lebar halaman.
fn fit(w: u32, h: u32, max_w: u32) -> (u32, u32) {
    let (w, h) = if w > max_w { (max_w, (h as u64 * max_w as u64 / w as u64) as u32) } else { (w, h) };
    (w, h.max(1))
}

/// Jalankan Ruztpi Picture Viewer (rpv) untuk sebuah berkas.
fn open_viewer(path: &str) -> Result<(), String> {
    for exe in ["rpv", "oldraspi-picture-viewer"] {
        if let Ok(mut child) = std::process::Command::new(exe).arg(path).spawn() {
            // Tunggu di utas lain agar tidak menjadi proses zombi.
            std::thread::spawn(move || child.wait());
            return Ok(());
        }
    }
    Err("Picture Viewer (rpv) belum terpasang.".into())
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
        net: Net::new(tx.clone(), 3),
        tx,
        rx,
        next_id: 1,
        addr: Edit::default(),
        find: Edit::default(),
        focus: Focus::Page,
        menu: None,
        panel: None,
        panel_hover: None,
        notice: None,
        clip_req: None,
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
    // Posisi gulir yang terakhir tampil: (kotak isi, scroll).
    let mut shown: Option<([i32; 4], i32)> = None;

    let mut recent: Vec<u64> = Vec::new();

    while !app.quit {
        if recent.first() != Some(&app.tabs[app.cur].id) {
            app.tab_shown(&mut recent);
        }
        while let Ok(r) = app.rx.try_recv() {
            app.on_resp(r);
            dirty = true;
        }
        let ev = match queue.pop_front() {
            Some(e) => Some(e),
            None => {
                if dirty {
                    conn.poll_for_event()?
                } else if app.busy() || app.js_active() || app.notice.as_deref() == Some("Mengunduh…") {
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
            // Peristiwa yang tidak mengubah apa pun tidak boleh membatalkan gambar ulang yang tertunda.
            let was = dirty;
            dirty = true;
            match ev {
                Event::Expose(e) if e.count == 0 => pres.invalidate(),
                // Bagian jendela yang tertutup tidak bisa digeser server X: kirim ulang semuanya.
                Event::GraphicsExposure(_) => pres.invalidate(),
                Event::NoExposure(_) => dirty = was,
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
                    dirty = was;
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
                    if let Some(menu) = app.menu.as_mut() {
                        // Sorot entri menu; geser di bilah menu membuka menu sebelahnya.
                        let over = chrome::menu_spans(&mut fonts).iter().position(|&(mx, mw)| y < chrome::MENU_H && x >= mx && x < mx + mw);
                        match (menu.bar, over) {
                            (Some(cur), Some(i)) if i != cur => app.open_bar_menu(&mut fonts, i),
                            _ => {
                                let sel = menu.index_at(x, y);
                                if sel == menu.sel {
                                    dirty = was;
                                }
                                menu.sel = sel;
                            }
                        }
                        continue;
                    }
                    let top = app.content_top();
                    let panel_hover = app.panel.as_ref().filter(|_| y >= top && y < app.h - STATUS_H).and_then(|p| p.item_at(x, y - top));
                    let panel_changed = panel_hover != app.panel_hover;
                    app.panel_hover = panel_hover;
                    let hb = app.hit(x, y);
                    let new_hover = hb
                        .and_then(|b| if b.ctrl == NONE { app.link_url(&b) } else { None })
                        .or_else(|| panel_hover.and_then(|i| app.panel.as_ref().map(|p| p.items[i].0.clone())));
                    let want = match hb {
                        Some(b) if b.ctrl != NONE => {
                            let p = app.tabs[app.cur].page.as_ref().unwrap();
                            if matches!(p.ctrls[b.ctrl as usize].kind, CtrlKind::Text { .. } | CtrlKind::Area) { cur_text } else { cur_hand }
                        }
                        Some(_) => cur_hand,
                        None if panel_hover.is_some() => cur_hand,
                        None => {
                            let ay = app.addr_top();
                            if y >= ay && y < ay + chrome::ADDR_H && x >= ADDR_X && x < app.w - GO_W - 6 { cur_text } else { cur_arrow }
                        }
                    };
                    if want != cursor_now {
                        conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().cursor(want))?;
                        cursor_now = want;
                    }
                    if new_hover == app.hover && !panel_changed {
                        dirty = was;
                    }
                    app.hover = new_hover;
                }
                Event::ButtonRelease(_) => {
                    drag_scroll = None;
                    dirty = was;
                }
                Event::ButtonPress(b) => {
                    let (x, y) = (b.event_x as i32, b.event_y as i32);
                    let btn = b.detail;
                    let top = app.content_top();
                    if btn == 4 || btn == 5 {
                        let d: i32 = if btn == 4 { -1 } else { 1 };
                        if app.menu.is_some() {
                            app.menu = None;
                        } else if let Some(pp) = app.popup.as_mut() {
                            pp.scroll = (pp.scroll as i64 + d as i64 * 3).max(0) as usize;
                        } else if x < app.content_x() && y >= top {
                            if let Some(p) = app.panel.as_mut() {
                                p.scroll = (p.scroll as i64 + d as i64 * 3).clamp(0, p.items.len().saturating_sub(1) as i64) as usize;
                            }
                        } else {
                            app.scroll_by(d * 60);
                        }
                        continue;
                    }
                    if app.popup.is_some() && btn == 1 {
                        app.popup_click(x, y);
                        continue;
                    }
                    app.popup = None;
                    let dbl = btn == 1 && b.time.wrapping_sub(last_click.0) < 400 && (x - last_click.1).abs() < 4 && (y - last_click.2).abs() < 4;
                    last_click = (b.time, x, y);
                    let title_at = chrome::menu_spans(&mut fonts).iter().position(|&(mx, mw)| y < chrome::MENU_H && x >= mx && x < mx + mw);
                    if let Some(menu) = app.menu.as_ref() {
                        if menu.contains(x, y) {
                            if let Some(cmd) = menu.index_at(x, y).and_then(|i| menu.entries[i].cmd.clone()) {
                                app.run(cmd);
                            }
                        } else {
                            // Klik judul yang sama atau di luar menu: tutup.
                            let cur = menu.bar;
                            app.menu = None;
                            if let Some(i) = title_at {
                                if cur != Some(i) {
                                    app.open_bar_menu(&mut fonts, i);
                                }
                            }
                        }
                        continue;
                    }
                    if y < chrome::MENU_H {
                        if let Some(i) = title_at {
                            app.open_bar_menu(&mut fonts, i);
                        }
                        continue;
                    }
                    if y < app.addr_top() {
                        let buttons = app.buttons();
                        let (spans, _) = chrome::button_spans(&mut fonts, &buttons, app.w);
                        if let Some((btn_, _)) = buttons.iter().zip(&spans).find(|(_, &(bx, bw))| x >= bx && x < bx + bw) {
                            if btn_.enabled {
                                let cmd = btn_.cmd.clone();
                                app.run(cmd);
                            }
                        }
                        continue;
                    }
                    if y < app.tabs_top() {
                        if x >= app.w - GO_W - 2 {
                            let u = app.to_url(&app.addr.text.clone());
                            if !app.addr.text.trim().is_empty() {
                                app.focus = Focus::Page;
                                app.navigate(&u, None, true, false);
                            }
                        } else if x >= ADDR_X {
                            if btn == 2 {
                                app.start_typing_address(true);
                                if let Some(s) = get_selection(&conn, win, AtomEnum::PRIMARY.into(), utf8, sel_prop, &mut queue) {
                                    app.addr.insert(s.trim());
                                }
                            } else if app.focus != Focus::Addr || dbl {
                                app.start_typing_address(false);
                            } else {
                                // Letakkan kursor di posisi klik.
                                let rel = x - ADDR_X - 6;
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
                        continue;
                    }
                    if y < app.chrome_h() {
                        let n = app.tabs.len() as i32;
                        let tw = ((app.w - 26) / n.max(1)).clamp(40, 180);
                        let i = (x / tw) as usize;
                        if i < app.tabs.len() && x < n * tw {
                            if btn == 2 || x > (i as i32 + 1) * tw - 18 {
                                app.close_tab(i);
                            } else {
                                app.cur = i;
                                app.sync_addr();
                            }
                        } else if x >= (n * tw).min(app.w - 24) && x < (n * tw).min(app.w - 24) + 22 {
                            app.run(Cmd::NewTab);
                        }
                        continue;
                    }
                    if app.focus != Focus::Page {
                        app.focus = Focus::Page;
                        if app.addr.text.is_empty() || app.addr.all {
                            app.sync_addr();
                        }
                    }
                    app.notice = None;
                    if top > app.chrome_h() && y < top {
                        if x > app.w - 24 {
                            if let Some(p) = app.tab().page.as_mut() {
                                p.info = None;
                            }
                        } else {
                            app.info_click();
                        }
                        continue;
                    }
                    if x < app.content_x() && y < app.h - STATUS_H {
                        if chrome::Panel::close_hit(x, y - top) {
                            app.panel = None;
                        } else if let Some(u) = app.panel.as_ref().and_then(|p| p.item_at(x, y - top).map(|i| p.items[i].0.clone())) {
                            app.run(if btn == 2 { Cmd::GoNewTab(u) } else { Cmd::Go(u) });
                        }
                        continue;
                    }
                    if btn == 3 && y >= top && y < app.h - STATUS_H && x < app.content_x() + app.page_w() {
                        app.open_context_menu(&mut fonts, x, y);
                        continue;
                    }
                    if x >= app.content_x() + app.page_w() && y < app.h - STATUS_H {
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
                            let ox = app.content_x();
                            app.activate_ctrl(hb.ctrl, hb.x + ox, sy);
                        }
                        Some(hb) if hb.ctrl != NONE && btn == 2 => {
                            app.activate_ctrl(hb.ctrl, hb.x, 0);
                            app.popup = None;
                            if let Some(s) = get_selection(&conn, win, AtomEnum::PRIMARY.into(), utf8, sel_prop, &mut queue) {
                                app.paste_into_focus(&s);
                            }
                        }
                        Some(hb) => {
                            if btn == 1 {
                                app.click_link(&hb);
                            } else if let Some(u) = app.link_url(&hb).filter(|_| btn == 2) {
                                app.new_tab(Some(u), false);
                            }
                        }
                        None => app.set_focus(None),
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
                    if let Some(menu) = app.menu.as_mut() {
                        let bar = menu.bar;
                        match ks {
                            0xff1b => app.menu = None,
                            0xff52 => menu.step(-1),
                            0xff54 => menu.step(1),
                            0xff51 | 0xff53 => {
                                if let Some(i) = bar {
                                    let n = chrome::MENUS.len();
                                    let next = if ks == 0xff51 { (i + n - 1) % n } else { (i + 1) % n };
                                    app.open_bar_menu(&mut fonts, next);
                                    if let Some(m) = app.menu.as_mut() {
                                        m.step(1);
                                    }
                                }
                            }
                            0xff0d | 0xff8d | 0x20 => {
                                if let Some(cmd) = menu.sel.and_then(|i| menu.entries[i].cmd.clone()) {
                                    app.run(cmd);
                                }
                            }
                            _ => app.menu = None,
                        }
                        continue;
                    }
                    // Alt+huruf dan F10 membuka bilah menu.
                    let bar_key = if alt && !ctrl { chrome::MENUS.iter().position(|m| m.1 as u32 == ksl) } else if ks == 0xffc7 { Some(0) } else { None };
                    if let Some(i) = bar_key {
                        app.open_bar_menu(&mut fonts, i);
                        if let Some(m) = app.menu.as_mut() {
                            m.step(1);
                        }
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
                    let cmd = match (ksl, ctrl, alt) {
                        (0x74, true, _) => Some(Cmd::NewTab),
                        (0x77, true, _) => Some(Cmd::CloseTab),
                        (0x71, true, _) => Some(Cmd::Quit),
                        (0x6c, true, _) | (0xffc3, _, _) => Some(Cmd::OpenAddress),
                        (0xff51, false, true) => Some(Cmd::Back),
                        (0xff53, false, true) => Some(Cmd::Forward),
                        (0xff50, false, true) => Some(Cmd::Home),
                        (0xffc2, ..) | (0x72, true, _) => Some(Cmd::Refresh),
                        (0x6a, true, _) => Some(if shift { Cmd::ToggleJs } else { Cmd::Render }),
                        (0x64, true, _) => Some(Cmd::AddFavorite),
                        (0x62, true, _) => Some(Cmd::OrganizeFavorites),
                        (0x69, true, _) => Some(Cmd::FavPanel),
                        (0x68, true, _) => Some(Cmd::HistPanel),
                        (0x75, true, _) => Some(Cmd::Downloads),
                        (0x2c, true, _) => Some(Cmd::Settings),
                        (0xffbe, ..) => Some(Cmd::Help),
                        (0xffc6, ..) => Some(Cmd::Reading),
                        (0x66, true, _) => Some(Cmd::Find),
                        (0xffc0, ..) => Some(Cmd::FindNext),
                        (0x3d | 0x2b, true, _) => Some(Cmd::ZoomIn),
                        (0x2d, true, _) => Some(Cmd::ZoomOut),
                        (0x30, true, _) => Some(Cmd::ZoomReset),
                        _ => None,
                    };
                    let handled = if let Some(cmd) = cmd {
                        app.run(cmd);
                        true
                    } else {
                        match (ksl, ctrl, alt) {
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
                            _ => false,
                        }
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
                                0xff1b => app.stop(),
                                _ => {}
                            }
                        }
                    }
                }
                _ => {
                    dirty = was;
                }
            }
        }
        match app.clip_req.take() {
            Some(ClipReq::Copy(text)) => {
                app.sel_text = text;
                conn.set_selection_owner(win, clipboard, x11rb::CURRENT_TIME)?;
                conn.set_selection_owner(win, u32::from(AtomEnum::PRIMARY), x11rb::CURRENT_TIME)?;
                app.notice = Some("Alamat disalin".into());
                dirty = true;
            }
            Some(ClipReq::PasteAddress) => {
                if let Some(s) = get_selection(&conn, win, clipboard, utf8, sel_prop, &mut queue) {
                    app.addr.insert(s.trim());
                    dirty = true;
                }
            }
            None => {}
        }
        if !queue.is_empty() {
            continue;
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
            let now = app.tabs[app.cur].page.as_ref().map(|p| ([app.content_x(), app.content_top(), app.page_w(), app.content_h()], p.scroll));
            if let (Some((r0, s0)), Some((r, s))) = (shown, now) {
                if r0 == r && s0 != s {
                    pres.scroll(&conn, win, gc, r[0], r[1], r[2], r[3], s - s0)?;
                }
            }
            shown = now;
            pres.present(&conn, win, gc, &fb)?;
            if std::env::var_os("RBROWSE_TIMING").is_some() {
                eprintln!("bingkai: {:?}", t0.elapsed());
            }
            dirty = false;
        }
    }
    Ok(())
}
