//! Mengurai HTML (html5ever) ke pohon ringkas berbasis indeks, lalu menghitung gaya tiap elemen.

use crate::css::{self, Align, Display, Len, Sheet, Val, Ws, Dim, Justify};
use crate::tree::{Data, Tree};
use std::collections::{HashMap, HashSet};
use url::Url;

pub use crate::tree::NONE;
pub const LINK: u32 = 0x1a0dab;

pub enum Kind {
    Elem { tag: String, attrs: Vec<(String, String)> },
    Text(String),
}

pub struct Node {
    pub parent: u32,
    pub children: Vec<u32>,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub struct Style {
    pub display: Display,
    pub color: u32,
    pub bg: Option<u32>,
    /// Warna latar efektif (warisan), untuk menjaga kontras teks.
    pub eff_bg: u32,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub size: f32,
    pub align: Align,
    pub deco: u8,
    pub ws: Ws,
    pub list_none: bool,
    /// Margin, padding, lebar, dan flex; tidak diwariskan. None = bawaan.
    pub bx: Option<Box<BoxStyle>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoxStyle {
    /// Atas, kanan, bawah, kiri.
    pub margin: [Option<Dim>; 4],
    pub padding: [Option<Dim>; 4],
    pub width: Option<Dim>,
    pub max_width: Option<Dim>,
    pub flex: bool,
    pub column: bool,
    pub wrap: bool,
    pub row_gap: Option<Dim>,
    pub col_gap: Option<Dim>,
    pub grow: f32,
    pub basis: Option<Dim>,
    pub justify: Justify,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CtrlKind {
    Text { pw: bool },
    Area,
    Check,
    Radio,
    Submit,
    Reset,
    Button,
    Select(Vec<(String, String)>),
    Hidden,
    File,
}

#[derive(Clone, Debug)]
pub struct Control {
    pub kind: CtrlKind,
    pub name: String,
    pub value: String,
    pub checked: bool,
    pub sel: usize,
    pub form: u32,
    pub chars: u32,
    pub rows: u32,
    pub cursor: usize,
    pub placeholder: String,
    /// Node asal di pohon (dipakai JavaScript).
    pub node: u32,
    /// Nilai saat halaman dibuat, untuk mengetahui apakah pengguna sudah mengubahnya.
    pub initial: String,
}



#[derive(Clone, Debug)]
pub struct Form {
    pub action: Url,
    pub post: bool,
    pub node: u32,
}

#[derive(Clone, Debug)]
pub struct ImgRef {
    pub url: Url,
    pub w: Option<u32>,
    pub h: Option<u32>,
    pub alt: String,
}

pub struct Doc {
    pub nodes: Vec<Node>,
    pub styles: Vec<Style>,
    pub title: String,
    pub base: Url,
    pub controls: Vec<Control>,
    pub forms: Vec<Form>,
    pub images: Vec<ImgRef>,
    /// Indeks node -> kontrol/gambar (disimpan sebagai pasangan terurut agar hemat).
    pub node_ctrl: Vec<(u32, u32)>,
    pub node_img: Vec<(u32, u32)>,
    pub refresh: Option<(u32, Url)>,
    pub js_needed: bool,
    pub body: u32,
    /// Halaman ber-JavaScript: node dokumen -> node pohon. Kosong bila JavaScript mati.
    pub origin: Vec<u32>,
    /// Elemen bukan tautan yang bisa diklik karena punya penangan klik, terurut.
    pub clickable: Vec<u32>,
}

/// Nilai kontrol formulir yang sudah diubah pengguna atau skrip.
#[derive(Clone, Debug, PartialEq)]
pub struct Live {
    pub value: String,
    pub checked: bool,
    pub sel: usize,
}

/// Keadaan dari JavaScript yang ikut menentukan tampilan.
#[derive(Default)]
pub struct Script {
    pub live: HashMap<u32, Live>,
    /// Node dengan penangan klik sendiri.
    pub click: HashSet<u32>,
    /// Ada penangan klik di dokumen, jadi elemen yang berperan tombol juga bisa diklik.
    pub delegated: bool,
}

impl Doc {
    pub fn is_clickable(&self, n: u32) -> bool {
        self.clickable.binary_search(&n).is_ok()
    }

    /// Elemen yang paling mungkin berisi artikel: <article>/<main> bila cukup berisi, selain itu
    /// induk dari paragraf terbanyak. Jatuh ke <body>.
    pub fn main_content(&self) -> u32 {
        let n = self.nodes.len();
        let mut score = vec![0u32; n];
        let mut total = vec![0u32; n];
        // Anak selalu berindeks lebih besar daripada induk, jadi cukup satu lintasan mundur.
        for i in (0..n).rev() {
            if let Kind::Text(t) = &self.nodes[i].kind {
                total[i] += t.trim().len() as u32;
            }
            let p = self.nodes[i].parent;
            if p == NONE {
                continue;
            }
            total[p as usize] += total[i];
            if matches!(self.tag(i as u32), "p" | "pre" | "blockquote") && total[i] > 40 {
                score[p as usize] += total[i];
                let g = self.nodes[p as usize].parent;
                if g != NONE {
                    score[g as usize] += total[i] / 2;
                }
            }
        }
        let best = (0..n).max_by_key(|&i| score[i]).filter(|&i| score[i] > 0);
        let semantic = (0..n)
            .filter(|&i| matches!(self.tag(i as u32), "article" | "main") || self.attr(i as u32, "role") == Some("main"))
            .max_by_key(|&i| total[i]);
        match (semantic, best) {
            (Some(a), Some(b)) if total[a] * 2 >= total[b] => a as u32,
            (_, Some(b)) => b as u32,
            (Some(a), None) if total[a] > 0 => a as u32,
            _ => self.body,
        }
    }

    pub fn tag(&self, n: u32) -> &str {
        match &self.nodes[n as usize].kind {
            Kind::Elem { tag, .. } => tag,
            _ => "",
        }
    }
    pub fn attr(&self, n: u32, name: &str) -> Option<&str> {
        match &self.nodes[n as usize].kind {
            Kind::Elem { attrs, .. } => attrs.iter().find(|a| a.0 == name).map(|a| a.1.as_str()),
            _ => None,
        }
    }
    pub fn ctrl_of(&self, n: u32) -> Option<u32> {
        self.node_ctrl.binary_search_by_key(&n, |p| p.0).ok().map(|i| self.node_ctrl[i].1)
    }
    pub fn img_of(&self, n: u32) -> Option<u32> {
        self.node_img.binary_search_by_key(&n, |p| p.0).ok().map(|i| self.node_img[i].1)
    }
}

impl css::Elem for Doc {
    fn tag(&self, n: u32) -> &str {
        Doc::tag(self, n)
    }
    fn attr(&self, n: u32, name: &str) -> Option<&str> {
        Doc::attr(self, n, name)
    }
    fn parent_elem(&self, n: u32) -> Option<u32> {
        let p = self.nodes[n as usize].parent;
        (p != NONE).then_some(p)
    }
}

const SKIP: &[&str] = &["script", "style", "template", "head", "title", "meta", "link", "base", "svg", "math", "object", "embed", "canvas", "param", "source", "track", "map", "area", "dialog"];

struct Builder<'a> {
    doc: Doc,
    css_text: Vec<String>,
    css_links: Vec<Url>,
    form_stack: Vec<u32>,
    script_count: u32,
    noscript_text: String,
    width: i32,
    t: &'a Tree,
    script: Option<&'a Script>,
}

pub struct BuildOpts {
    pub width: i32,
    pub css: bool,
    pub font_size: u16,
}

/// Lembar gaya halaman, disimpan agar tidak diurai ulang saat skrip mengubah halaman.
#[derive(Default)]
pub struct Styles {
    links: Vec<Url>,
    text: Vec<String>,
    pub sheet: Sheet,
}

/// Mengurai HTML. `fetch_css` dipanggil untuk tiap lembar gaya eksternal (bila CSS aktif).
pub fn build(html: &str, url: &Url, opts: &BuildOpts, fetch_css: impl FnMut(&Url) -> Option<String>) -> Doc {
    let tree = Tree::parse(html, false);
    build_tree(&tree, url, opts, None, &mut Styles::default(), fetch_css)
}

pub fn build_tree(tree: &Tree, url: &Url, opts: &BuildOpts, script: Option<&Script>, styles: &mut Styles, mut fetch_css: impl FnMut(&Url) -> Option<String>) -> Doc {
    let mut b = Builder {
        doc: Doc {
            nodes: Vec::new(),
            styles: Vec::new(),
            title: String::new(),
            base: url.clone(),
            controls: Vec::new(),
            forms: Vec::new(),
            images: Vec::new(),
            node_ctrl: Vec::new(),
            node_img: Vec::new(),
            refresh: None,
            js_needed: false,
            body: NONE,
            origin: Vec::new(),
            clickable: Vec::new(),
        },
        css_text: Vec::new(),
        css_links: Vec::new(),
        form_stack: Vec::new(),
        script_count: 0,
        noscript_text: String::new(),
        width: opts.width,
        t: tree,
        script,
    };
    // Lintasan pertama: head (judul, base, meta refresh, stylesheet).
    b.scan_head(0, 0);
    b.convert(0, NONE, 0);
    let mut doc = b.doc;
    if doc.body == NONE && !doc.nodes.is_empty() {
        doc.body = 0;
    }

    if opts.css && (styles.links != b.css_links || styles.text != b.css_text) {
        let mut sheet = Sheet::default();
        let mut total = 0usize;
        for l in b.css_links.iter().take(6) {
            if total > 800_000 {
                break;
            }
            if let Some(s) = fetch_css(l) {
                total += s.len();
                sheet.add(&s, opts.width);
            }
        }
        for t in &b.css_text {
            sheet.add(t, opts.width);
        }
        *styles = Styles { links: b.css_links, text: b.css_text, sheet };
    }
    compute_styles(&mut doc, &styles.sheet, opts);

    // Perkiraan: halaman yang isinya baru muncul lewat JavaScript.
    let mut txt = String::new();
    if doc.body != NONE {
        visible_text(&doc, doc.body, &mut txt, 2000);
    }
    let words = txt.split_whitespace().count();
    let ns = b.noscript_text.to_ascii_lowercase();
    let asks_js = ns.contains("javascript") && (ns.contains("enable") || ns.contains("aktifkan") || ns.contains("requires") || ns.contains("need"));
    doc.js_needed = if script.is_some() { words < 3 && doc.controls.is_empty() && doc.images.is_empty() && b.script_count > 0 } else { (words < 40 && b.script_count >= 2) || (asks_js && words < 150) };
    doc
}

fn visible_text(doc: &Doc, n: u32, out: &mut String, cap: usize) {
    if out.len() > cap {
        return;
    }
    if doc.styles[n as usize].display == Display::None {
        return;
    }
    match &doc.nodes[n as usize].kind {
        Kind::Text(t) => {
            out.push(' ');
            out.push_str(t);
        }
        Kind::Elem { .. } => {
            for &c in &doc.nodes[n as usize].children {
                visible_text(doc, c, out, cap);
            }
        }
    }
}

impl<'a> Builder<'a> {
    fn resolve(&self, s: &str) -> Option<Url> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        self.doc.base.join(s).ok()
    }

    fn scan_head(&mut self, h: u32, depth: u32) {
        if depth > 64 {
            return;
        }
        let t = self.t;
        let get_attr = |name: &str| t.attr(h, name);
        if let Data::Elem { tag, .. } = &t.nodes[h as usize].data {
            match tag.as_str() {
                "base" => {
                    if let Some(u) = get_attr("href").and_then(|s| self.doc.base.join(s).ok()) {
                        self.doc.base = u;
                    }
                }
                "title" if self.doc.title.is_empty() => {
                    let t = t.text_of(h);
                    self.doc.title = t.split_whitespace().collect::<Vec<_>>().join(" ");
                }
                "meta" => {
                    if get_attr("http-equiv").is_some_and(|v| v.eq_ignore_ascii_case("refresh")) {
                        if let Some(c) = get_attr("content") {
                            let (secs, rest) = c.split_once([';', ',']).unwrap_or((c, ""));
                            let rest = rest.trim();
                            let target = rest
                                .strip_prefix("url=")
                                .or_else(|| rest.strip_prefix("URL="))
                                .or_else(|| rest.strip_prefix("Url="))
                                .unwrap_or(rest)
                                .trim_matches(['\'', '"', ' ']);
                            if !target.is_empty() {
                                if let (Ok(s), Some(u)) = (secs.trim().parse::<f32>(), self.resolve(target)) {
                                    self.doc.refresh = Some((s as u32, u));
                                }
                            }
                        }
                    }
                }
                "link" => {
                    let rel = get_attr("rel").unwrap_or("").to_ascii_lowercase();
                    let media = get_attr("media").unwrap_or("").to_ascii_lowercase();
                    if rel.split_whitespace().any(|r| r == "stylesheet")
                        && !rel.contains("alternate")
                        && (media.is_empty() || media.contains("screen") || media.contains("all") || media.contains("width"))
                        && !media.contains("print")
                    {
                        if let Some(u) = get_attr("href").and_then(|s| self.resolve(s)) {
                            if matches!(u.scheme(), "http" | "https") {
                                self.css_links.push(u);
                            }
                        }
                    }
                }
                "style" => {
                    let media = get_attr("media").unwrap_or("").to_ascii_lowercase();
                    if !media.contains("print") {
                        let t = t.text_of(h);
                        self.css_text.push(t);
                    }
                }
                "script" => self.script_count += 1,
                "noscript" => {
                    self.noscript_text.push_str(&t.text_of(h));
                }
                _ => {}
            }
        }
        for &c in &t.nodes[h as usize].kids {
            self.scan_head(c, depth + 1);
        }
    }

    fn push(&mut self, parent: u32, kind: Kind) -> u32 {
        let id = self.doc.nodes.len() as u32;
        if self.script.is_some() {
            // Elemen tambahan (mis. label bingkai) mewarisi asal induknya; convert() mengoreksi sisanya.
            let o = if parent == NONE { NONE } else { self.doc.origin[parent as usize] };
            self.doc.origin.push(o);
        }
        self.doc.nodes.push(Node { parent, children: Vec::new(), kind });
        if parent != NONE {
            self.doc.nodes[parent as usize].children.push(id);
        }
        id
    }

    /// Elemen yang mendapat kotak klik karena JavaScript.
    fn wants_click(&self, h: u32, tag: &str) -> bool {
        let Some(sc) = self.script else { return false };
        let has = |a: &str| self.t.attr(h, a).is_some();
        sc.click.contains(&h) && !matches!(tag, "body" | "html")
            || has("onclick")
            || tag == "summary"
            || tag == "a" && has("href")
            || sc.delegated && (self.t.attr(h, "role") == Some("button") || has("data-toggle") || has("data-bs-toggle") || has("data-target") || has("aria-expanded"))
    }

    fn convert(&mut self, h: u32, parent: u32, depth: u32) {
        // Pohon yang terlalu dalam diratakan ke induk terakhir.
        let (parent, depth) = if depth > 200 { (parent, depth - 1) } else { (parent, depth) };
        let tree = self.t;
        match &tree.nodes[h as usize].data {
            Data::Root => {
                for &c in &tree.nodes[h as usize].kids {
                    self.convert(c, parent, depth + 1);
                }
            }
            Data::Text(t) => {
                if parent == NONE {
                    return;
                }
                // Gabungkan dengan node teks sebelumnya bila bersebelahan.
                if let Some(&last) = self.doc.nodes[parent as usize].children.last() {
                    if let Kind::Text(s) = &mut self.doc.nodes[last as usize].kind {
                        s.push_str(t);
                        return;
                    }
                }
                self.push(parent, Kind::Text(t.clone()));
            }
            Data::Elem { tag, attrs, html } => {
                if !html || SKIP.contains(&tag.as_str()) || self.script.is_some() && tag == "noscript" {
                    return;
                }
                let id = self.push(parent, Kind::Elem { tag: tag.clone(), attrs: attrs.clone() });
                if self.script.is_some() {
                    self.doc.origin[id as usize] = h;
                    if self.wants_click(h, tag) {
                        self.doc.clickable.push(id);
                    }
                }
                match tag.as_str() {
                    "body" if self.doc.body == NONE => self.doc.body = id,
                    "form" => {
                        let action = self.doc.attr(id, "action").and_then(|a| self.resolve(a)).unwrap_or_else(|| self.doc.base.clone());
                        let post = self.doc.attr(id, "method").is_some_and(|m| m.eq_ignore_ascii_case("post"));
                        self.doc.forms.push(Form { action, post, node: h });
                        self.form_stack.push(self.doc.forms.len() as u32 - 1);
                    }
                    "img" => self.add_img(id),
                    "input" | "textarea" | "select" | "button" => self.add_ctrl(id, tag, h),
                    "iframe" | "frame" | "video" | "audio" => {
                        // Tampilkan sebagai tautan.
                        let src = self.doc.attr(id, "src").map(str::to_string);
                        if let Some(u) = src.as_deref().and_then(|s| self.resolve(s)) {
                            let label = match tag.as_str() {
                                "video" => "[video]",
                                "audio" => "[audio]",
                                _ => "[bingkai]",
                            };
                            let a = self.push(id, Kind::Elem { tag: "a".into(), attrs: vec![("href".into(), u.to_string())] });
                            self.push(a, Kind::Text(format!("{label} {}", u.host_str().unwrap_or(""))));
                        }
                        if tag == "video" || tag == "audio" {
                            // Isi fallback tetap ditampilkan.
                        } else {
                            return;
                        }
                    }
                    _ => {}
                }
                if matches!(tag.as_str(), "select" | "textarea") {
                    return; // isi sudah dibaca ke kontrol
                }
                for &c in &tree.nodes[h as usize].kids {
                    self.convert(c, id, depth + 1);
                }
                if tag == "form" {
                    self.form_stack.pop();
                }
                if tag == "a" && self.doc.attr(id, "href").is_some() && !self.has_content(id) {
                    let label = self.doc.attr(id, "aria-label").or_else(|| self.doc.attr(id, "title")).map(str::to_string);
                    if let Some(l) = label {
                        self.push(id, Kind::Text(format!("[{}]", l.trim())));
                    }
                }
            }
            _ => {}
        }
    }

    fn has_content(&self, n: u32) -> bool {
        self.doc.nodes[n as usize].children.iter().any(|&c| match &self.doc.nodes[c as usize].kind {
            Kind::Text(t) => !t.trim().is_empty(),
            Kind::Elem { tag, .. } => tag == "img" || tag == "input" || self.has_content(c),
        })
    }

    fn add_img(&mut self, id: u32) {
        let d = &self.doc;
        let mut src = d.attr(id, "src").unwrap_or("").to_string();
        for lazy in ["data-src", "data-lazy-src", "data-original", "data-lazy", "data-url"] {
            if let Some(v) = d.attr(id, lazy) {
                if src.is_empty() || src.starts_with("data:") || !v.is_empty() {
                    src = v.to_string();
                    break;
                }
            }
        }
        let srcset = d.attr(id, "srcset").or_else(|| d.attr(id, "data-srcset")).unwrap_or("");
        if !srcset.is_empty() {
            if let Some(s) = pick_srcset(srcset, self.width as u32) {
                src = s;
            }
        }
        let num = |v: Option<&str>| v.and_then(|s| s.trim().trim_end_matches("px").parse::<f32>().ok()).filter(|&n| n >= 1.0).map(|n| n as u32);
        let w = num(d.attr(id, "width"));
        let h = num(d.attr(id, "height"));
        let alt = d.attr(id, "alt").unwrap_or("").to_string();
        if let Some(url) = self.resolve(&src) {
            if matches!(url.scheme(), "http" | "https" | "data" | "cid") || url.scheme() == "file" && self.doc.base.scheme() == "file" {
                self.doc.images.push(ImgRef { url, w, h, alt });
                let i = self.doc.images.len() as u32 - 1;
                self.doc.node_img.push((id, i));
            }
        }
    }

    fn add_ctrl(&mut self, id: u32, tag: &str, h: u32) {
        let mut c = self.make_ctrl(id, tag, h);
        c.node = h;
        if let Some(l) = self.script.and_then(|s| s.live.get(&h)) {
            c.checked = l.checked;
            c.sel = l.sel;
            if matches!(c.kind, CtrlKind::Text { .. } | CtrlKind::Area | CtrlKind::Hidden) {
                c.value = l.value.clone();
                c.cursor = c.value.len();
            }
        }
        c.initial = c.value.clone();
        self.doc.controls.push(c);
        self.doc.node_ctrl.push((id, self.doc.controls.len() as u32 - 1));
    }

    fn make_ctrl(&self, id: u32, tag: &str, h: u32) -> Control {
        let d = &self.doc;
        let ty = d.attr(id, "type").unwrap_or("").to_ascii_lowercase();
        let name = d.attr(id, "name").unwrap_or("").to_string();
        let mut value = d.attr(id, "value").unwrap_or("").to_string();
        let checked = d.attr(id, "checked").is_some();
        let placeholder = d.attr(id, "placeholder").or_else(|| d.attr(id, "aria-label")).unwrap_or("").to_string();
        let kind = match tag {
            "textarea" => {
                let t = self.t.text_of(h);
                value = t.strip_prefix('\n').unwrap_or(&t).to_string();
                CtrlKind::Area
            }
            "select" => {
                let mut opts = Vec::new();
                let mut sel = 0;
                collect_options(self.t, h, &mut opts, &mut sel, 0);
                return Control {
                    kind: CtrlKind::Select(opts),
                    name,
                    value,
                    checked,
                    sel,
                    form: self.form_stack.last().copied().unwrap_or(NONE),
                    chars: 0,
                    rows: 1,
                    cursor: 0,
                    placeholder,
                    node: h,
                    initial: String::new(),
                };
            }
            "button" => {
                let t = self.t.text_of(h);
                let label = t.split_whitespace().collect::<Vec<_>>().join(" ");
                let label = if label.is_empty() { d.attr(id, "aria-label").unwrap_or("Tombol").to_string() } else { label };
                return Control {
                    kind: match ty.as_str() {
                        "button" => CtrlKind::Button,
                        "reset" => CtrlKind::Reset,
                        _ => CtrlKind::Submit,
                    },
                    name,
                    value: if value.is_empty() { String::new() } else { value },
                    checked,
                    sel: 0,
                    form: self.form_stack.last().copied().unwrap_or(NONE),
                    chars: 0,
                    rows: 1,
                    cursor: 0,
                    placeholder: label,
                    node: h,
                    initial: String::new(),
                };
            }
            _ => match ty.as_str() {
                "hidden" => CtrlKind::Hidden,
                "password" => CtrlKind::Text { pw: true },
                "checkbox" => CtrlKind::Check,
                "radio" => CtrlKind::Radio,
                "submit" | "image" => {
                    if value.is_empty() {
                        value = d.attr(id, "alt").unwrap_or("Kirim").to_string();
                    }
                    CtrlKind::Submit
                }
                "reset" => CtrlKind::Reset,
                "button" => CtrlKind::Button,
                "file" => CtrlKind::File,
                _ => CtrlKind::Text { pw: false },
            },
        };
        let chars = d.attr(id, "size").or_else(|| d.attr(id, "cols")).and_then(|s| s.parse().ok()).unwrap_or(if kind == CtrlKind::Area { 40 } else { 20 });
        let rows = d.attr(id, "rows").and_then(|s| s.parse().ok()).unwrap_or(3).clamp(1, 30);
        let cursor = value.len();
        Control { kind, name, value, checked, sel: 0, form: self.form_stack.last().copied().unwrap_or(NONE), chars, rows, cursor, placeholder, node: h, initial: String::new() }
    }
}

pub fn collect_options(t: &Tree, h: u32, opts: &mut Vec<(String, String)>, sel: &mut usize, depth: u32) {
    if depth > 4 {
        return;
    }
    for &c in &t.nodes[h as usize].kids {
        if t.tag(c) == "option" {
            let label = t.text_of(c).split_whitespace().collect::<Vec<_>>().join(" ");
            let value = t.attr(c, "value").map(str::to_string).unwrap_or_else(|| label.clone());
            if t.attr(c, "selected").is_some() {
                *sel = opts.len();
            }
            opts.push((value, label));
        } else {
            collect_options(t, c, opts, sel, depth + 1);
        }
    }
}

/// Apakah elemen disembunyikan CSS (dipakai getComputedStyle, tanpa menghitung gaya seluruh halaman).
pub fn hidden(t: &Tree, sheet: &Sheet, n: u32) -> bool {
    let mut vals = Vec::new();
    sheet.matching(t, n, &mut vals);
    if let Some(st) = t.attr(n, "style") {
        vals.extend(css::parse_decls(st).into_iter().map(|v| v.0));
    }
    let mut none = t.attr(n, "hidden").is_some() || ua_display(t.tag(n)) == Display::None;
    for v in &vals {
        match v {
            Val::Display(d) => none = *d == Display::None,
            Val::Hidden => none = true,
            _ => {}
        }
    }
    none
}

pub fn is_block(tag: &str) -> bool {
    !matches!(ua_display(tag), Display::Inline | Display::InlineBlock | Display::None)
}

/// Pilih kandidat srcset: yang lebarnya terkecil namun >= lebar tampilan, atau yang terbesar bila semua lebih kecil.
pub fn pick_srcset(srcset: &str, width: u32) -> Option<String> {
    let mut best: Option<(u32, String)> = None;
    let mut largest: Option<(u32, String)> = None;
    for cand in srcset.split(", ").flat_map(|c| c.split(",\n")) {
        let mut it = cand.split_whitespace();
        let Some(u) = it.next() else { continue };
        let desc = it.next().unwrap_or("1x");
        let w = if let Some(n) = desc.strip_suffix('w') {
            n.parse().unwrap_or(0)
        } else if let Some(n) = desc.strip_suffix('x') {
            (n.parse::<f32>().unwrap_or(1.0) * 400.0) as u32
        } else {
            0
        };
        if w >= width && best.as_ref().is_none_or(|b| w < b.0) {
            best = Some((w, u.to_string()));
        }
        if largest.as_ref().is_none_or(|b| w > b.0) {
            largest = Some((w, u.to_string()));
        }
    }
    best.or(largest).map(|b| b.1)
}

fn ua_display(tag: &str) -> Display {
    match tag {
        "html" | "body" | "div" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "dl" | "dt" | "dd" | "pre" | "blockquote"
        | "form" | "fieldset" | "legend" | "address" | "article" | "aside" | "footer" | "header" | "main" | "nav" | "section" | "figure"
        | "figcaption" | "hr" | "center" | "details" | "summary" | "menu" | "dir" | "hgroup" | "noscript" | "caption" | "picture"
        | "listing" | "xmp" | "plaintext" | "frameset" | "search" => Display::Block,
        "li" => Display::ListItem,
        "table" => Display::Table,
        "tr" => Display::Row,
        "td" | "th" => Display::Cell,
        "thead" | "tbody" | "tfoot" | "colgroup" => Display::Block,
        "col" | "datalist" | "rp" | "noembed" | "noframes" | "option" | "optgroup" => Display::None,
        "img" | "input" | "button" | "select" | "textarea" => Display::InlineBlock,
        _ => Display::Inline,
    }
}

fn lum(c: u32) -> i32 {
    let (r, g, b) = ((c >> 16 & 255) as i32, (c >> 8 & 255) as i32, (c & 255) as i32);
    (r * 299 + g * 587 + b * 114) / 1000
}

fn bx(s: &mut Style) -> &mut BoxStyle {
    s.bx.get_or_insert_with(Default::default)
}

fn compute_styles(doc: &mut Doc, sheet: &Sheet, opts: &BuildOpts) {
    let scale = opts.font_size as f32 / 16.0;
    let root_size = 16.0 * scale;
    let root = Style {
        display: Display::Block,
        color: 0x111111,
        bg: None,
        eff_bg: 0xffffff,
        bold: false,
        italic: false,
        mono: false,
        size: root_size,
        align: Align::Left,
        deco: 0,
        ws: Ws::Normal,
        list_none: false,
        bx: None,
    };
    let mut vals: Vec<Val> = Vec::new();
    doc.styles = Vec::with_capacity(doc.nodes.len());
    for n in 0..doc.nodes.len() as u32 {
        let p = doc.nodes[n as usize].parent;
        let ps = if p == NONE { root.clone() } else { doc.styles[p as usize].clone() };
        let tag = doc.tag(n).to_string();
        if tag.is_empty() {
            // Node teks mewarisi gaya induk.
            let mut s = ps;
            s.bg = None;
            s.bx = None;
            doc.styles.push(s);
            continue;
        }
        let mut s = ps.clone();
        s.bg = None;
        s.bx = None;
        s.display = if ps.display == Display::None { Display::None } else { ua_display(&tag) };
        if ps.display == Display::None {
            doc.styles.push(s);
            continue;
        }
        let em = |f: f32| ps.size * f;
        match tag.as_str() {
            "h1" => (s.size, s.bold) = (em(2.0), true),
            "h2" => (s.size, s.bold) = (em(1.5), true),
            "h3" => (s.size, s.bold) = (em(1.17), true),
            "h4" | "dt" | "legend" | "summary" => s.bold = true,
            "h5" => (s.size, s.bold) = (em(0.83), true),
            "h6" => (s.size, s.bold) = (em(0.75), true),
            "b" | "strong" | "th" => s.bold = true,
            "i" | "em" | "cite" | "var" | "dfn" | "address" => s.italic = true,
            "code" | "kbd" | "samp" | "tt" => s.mono = true,
            "pre" | "listing" | "xmp" | "plaintext" => (s.mono, s.ws) = (true, Ws::Pre),
            "a" if doc.attr(n, "href").is_some() => (s.color, s.deco) = (LINK, s.deco | 1),
            "u" | "ins" => s.deco |= 1,
            "s" | "strike" | "del" => s.deco |= 2,
            "small" | "sub" | "sup" => s.size = em(0.83),
            "big" => s.size = em(1.2),
            "center" => s.align = Align::Center,
            "mark" => s.bg = Some(0xffff66),
            "nobr" => s.ws = Ws::NoWrap,
            _ => {}
        }
        if tag == "th" {
            s.align = Align::Center;
        }
        // Atribut presentasional lama.
        if let Some(a) = doc.attr(n, "align") {
            match a.to_ascii_lowercase().as_str() {
                "center" | "middle" => s.align = Align::Center,
                "right" => s.align = Align::Right,
                "left" => s.align = Align::Left,
                _ => {}
            }
        }
        if let Some(Some(c)) = doc.attr(n, "bgcolor").and_then(|v| css::parse_color(&v.to_ascii_lowercase())) {
            s.bg = Some(c);
        }
        if tag == "font" {
            if let Some(Some(c)) = doc.attr(n, "color").and_then(|v| css::parse_color(&v.to_ascii_lowercase())) {
                s.color = c;
            }
        }
        if tag == "body" {
            if let Some(Some(c)) = doc.attr(n, "text").and_then(|v| css::parse_color(&v.to_ascii_lowercase())) {
                s.color = c;
            }
        }
        if doc.attr(n, "hidden").is_some() || doc.attr(n, "aria-hidden") == Some("true") && tag != "a" && tag != "body" {
            s.display = Display::None;
        }
        vals.clear();
        if opts.css {
            sheet.matching(&*doc, n, &mut vals);
            if let Some(st) = doc.attr(n, "style") {
                vals.extend(css::parse_decls(st).into_iter().map(|v| v.0));
            }
        } else if let Some(st) = doc.attr(n, "style") {
            // Tanpa CSS: tetap hormati display:none di atribut style.
            vals.extend(css::parse_decls(st).into_iter().map(|v| v.0).filter(|v| matches!(v, Val::Display(Display::None) | Val::Hidden)));
        }
        for v in &vals {
            match v {
                Val::Display(d) => {
                    // Elemen tabel dan formulir mempertahankan sifat dasarnya kecuali disembunyikan.
                    let base = ua_display(&tag);
                    s.display = if *d == Display::None || !matches!(base, Display::Table | Display::Row | Display::Cell | Display::InlineBlock) {
                        *d
                    } else {
                        base
                    };
                }
                Val::Hidden => s.display = Display::None,
                Val::Color(Some(c)) => s.color = *c,
                Val::Color(None) => {}
                Val::Bg(c) => s.bg = *c,
                Val::Bold(b) => s.bold = *b,
                Val::Italic(b) => s.italic = *b,
                Val::Size(l) => {
                    s.size = match l {
                        Len::Px(px) => px * scale,
                        Len::Em(e) => ps.size * e,
                        Len::Rem(r) => root_size * r,
                    }
                }
                Val::Align(a) => s.align = *a,
                Val::Deco(d) => s.deco = *d,
                Val::Ws(w) => s.ws = *w,
                Val::Mono(m) => s.mono = *m,
                Val::ListNone(l) => s.list_none = *l,
                Val::Margin(i, d) => bx(&mut s).margin[*i as usize] = Some(*d),
                Val::Padding(i, d) => bx(&mut s).padding[*i as usize] = Some(*d),
                Val::Width(d) => bx(&mut s).width = Some(*d),
                Val::MaxWidth(d) => bx(&mut s).max_width = Some(*d),
                Val::Flex(f) => {
                    if *f || s.bx.is_some() {
                        bx(&mut s).flex = *f;
                    }
                }
                Val::FlexColumn(c) => bx(&mut s).column = *c,
                Val::FlexWrap(w) => bx(&mut s).wrap = *w,
                Val::RowGap(d) => bx(&mut s).row_gap = Some(*d),
                Val::ColGap(d) => bx(&mut s).col_gap = Some(*d),
                Val::Grow(g) => bx(&mut s).grow = g.clamp(0.0, 1000.0),
                Val::Basis(d) => bx(&mut s).basis = Some(*d),
                Val::Justify(j) => bx(&mut s).justify = *j,
            }
        }
        // <details> tertutup: hanya <summary> yang tampil.
        if p != NONE && doc.tag(p) == "details" && doc.attr(p, "open").is_none() && tag != "summary" {
            s.display = Display::None;
        }
        if tag == "input" && doc.attr(n, "type").is_some_and(|t| t.eq_ignore_ascii_case("hidden")) {
            s.display = Display::None;
        }
        s.size = s.size.clamp(9.0, 48.0);
        if let Some(bg) = s.bg {
            s.eff_bg = bg;
        }
        // Jaga kontras: teks yang hampir sewarna dengan latar diganti hitam/putih.
        if (lum(s.color) - lum(s.eff_bg)).abs() < 70 {
            s.color = if lum(s.eff_bg) > 128 { 0x111111 } else { 0xeeeeee };
        }
        doc.styles.push(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_basic() {
        let u = Url::parse("https://contoh.id/a/b.html").unwrap();
        let html = r#"<html><head><title> Halo  dunia </title><style>.x{display:none}</style></head>
            <body><p class=x>sembunyi</p><p>lihat <a href="c">tautan</a></p>
            <form action="/cari"><input name=q value=rust><input type=submit></form>
            <img data-src="/g.jpg" src="data:image/gif;base64,R0lGOD" width=10 height=20 alt=gbr></body></html>"#;
        let d = build(html, &u, &BuildOpts { width: 640, css: true, font_size: 16 }, |_| None);
        assert_eq!(d.title, "Halo dunia");
        assert_eq!(d.forms[0].action.as_str(), "https://contoh.id/cari");
        assert_eq!(d.controls.len(), 2);
        assert_eq!(d.images[0].url.as_str(), "https://contoh.id/g.jpg");
        let hidden = (0..d.nodes.len() as u32).find(|&n| d.attr(n, "class") == Some("x")).unwrap();
        assert_eq!(d.styles[hidden as usize].display, Display::None);
    }

    #[test]
    fn isi_utama() {
        let u = Url::parse("https://contoh.id/").unwrap();
        let p = "kalimat panjang yang cukup untuk dihitung sebagai paragraf isi artikel. ".repeat(3);
        let html = format!("<body><div id=menu><a href=a>satu</a></div><div id=isi><p>{p}</p><p>{p}</p></div></body>");
        let d = build(&html, &u, &BuildOpts { width: 640, css: true, font_size: 16 }, |_| None);
        assert_eq!(d.attr(d.main_content(), "id"), Some("isi"));
    }

    #[test]
    fn srcset() {
        assert_eq!(pick_srcset("a.jpg 320w, b.jpg 640w, c.jpg 1280w", 600).unwrap(), "b.jpg");
        assert_eq!(pick_srcset("a.jpg 1x, b.jpg 2x", 300).unwrap(), "a.jpg");
    }
}
