//! CSS dasar: pengurai lembar gaya, pencocokan selektor (tag, .kelas, #id, [atribut], keturunan, anak),
//! dan sebagian kecil properti yang berguna untuk membaca.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Display(Display),
    Color(Option<u32>),
    Bg(Option<u32>),
    Bold(bool),
    Italic(bool),
    Size(Len),
    Align(Align),
    Deco(u8),
    Ws(Ws),
    Mono(bool),
    ListNone(bool),
    Hidden,
    /// Sisi: 0 atas, 1 kanan, 2 bawah, 3 kiri.
    Margin(u8, Dim),
    Padding(u8, Dim),
    Width(Dim),
    MaxWidth(Dim),
    Flex(bool),
    FlexColumn(bool),
    FlexWrap(bool),
    RowGap(Dim),
    ColGap(Dim),
    Grow(f32),
    Basis(Dim),
    Justify(Justify),
}

/// Ukuran kotak; persen dihitung terhadap lebar wadah.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dim {
    Auto,
    Len(Len),
    Pct(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Justify {
    #[default]
    Start,
    Center,
    End,
    Between,
    Around,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    None,
    Block,
    Inline,
    InlineBlock,
    ListItem,
    Table,
    Row,
    Cell,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Ws {
    #[default]
    Normal,
    Pre,
    NoWrap,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Len {
    Px(f32),
    Em(f32),
    Rem(f32),
}

#[derive(Clone, Debug)]
struct Compound {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    /// (nama, operator: 0 = ada, '=', '~', '|', '^', '$', '*', nilai)
    attrs: Vec<(String, u8, String)>,
    nots: Vec<Compound>,
    pos: Vec<Pos>,
}

#[derive(Clone, Copy, Debug)]
enum Pos {
    First,
    Last,
    /// an + b
    Nth(i32, i32),
}

#[derive(Clone, Debug)]
struct Selector {
    /// Dari kanan ke kiri: (compound, apakah penghubung ke compound berikutnya adalah anak langsung).
    parts: Vec<(Compound, bool)>,
    spec: u32,
}

#[derive(Debug)]
struct Rule {
    sel: Selector,
    decls: Vec<(Val, bool)>,
    order: u32,
}

#[derive(Default, Debug)]
pub struct Sheet {
    rules: Vec<Rule>,
    by_id: HashMap<String, Vec<u32>>,
    by_class: HashMap<String, Vec<u32>>,
    by_tag: HashMap<String, Vec<u32>>,
    universal: Vec<u32>,
}

/// Akses elemen untuk pencocokan selektor.
pub trait Elem {
    fn tag(&self, n: u32) -> &str;
    fn attr(&self, n: u32, name: &str) -> Option<&str>;
    fn parent_elem(&self, n: u32) -> Option<u32>;
    /// (urutan mulai 1, jumlah) di antara elemen saudara. None = tidak dihitung: `:first-child` dianggap
    /// cocok dan yang lain tidak, supaya gaya halaman statis tetap murah.
    fn child_pos(&self, _n: u32) -> Option<(i32, i32)> {
        None
    }
}

/// Selektor untuk `querySelector` dan sejenisnya.
pub struct Query(Vec<Selector>);

impl Query {
    /// None bila ada bagian yang tidak didukung.
    pub fn parse(s: &str) -> Option<Query> {
        split_top(s, b',').into_iter().map(|p| parse_selector(p.trim())).collect::<Option<Vec<_>>>().filter(|v| !v.is_empty()).map(Query)
    }
    pub fn matches<E: Elem>(&self, e: &E, n: u32) -> bool {
        self.0.iter().any(|s| matches(e, n, s))
    }
}

impl Sheet {
    pub fn add(&mut self, src: &str, width: i32) {
        let src = strip_comments(src);
        let mut p = Parser { s: src.as_bytes(), i: 0 };
        self.parse_block(&mut p, width, 0);
    }

    fn parse_block(&mut self, p: &mut Parser, width: i32, depth: u32) {
        loop {
            p.ws();
            if p.eof() {
                return;
            }
            if p.peek() == b'}' {
                p.i += 1;
                return;
            }
            if p.peek() == b'@' {
                let prelude = p.until(b"{;").to_ascii_lowercase();
                if p.eof() {
                    return;
                }
                if p.peek() == b';' {
                    p.i += 1;
                    continue;
                }
                p.i += 1;
                if (prelude.starts_with("@media") && media_ok(&prelude[6..], width) || prelude.starts_with("@supports") || prelude.starts_with("@layer"))
                    && depth < 4
                {
                    self.parse_block(p, width, depth + 1);
                } else {
                    p.skip_block();
                }
                continue;
            }
            let sel = p.until(b"{}").to_string();
            if p.eof() {
                return;
            }
            if p.peek() == b'}' {
                p.i += 1;
                continue;
            }
            p.i += 1;
            let body = p.until(b"}").to_string();
            if !p.eof() {
                p.i += 1;
            }
            let decls = parse_decls(&body);
            if decls.is_empty() {
                continue;
            }
            for s in split_top(&sel, b',') {
                if let Some(sel) = parse_selector(s.trim()) {
                    let idx = self.rules.len() as u32;
                    let key = &sel.parts[0].0;
                    if let Some(id) = &key.id {
                        self.by_id.entry(id.clone()).or_default().push(idx);
                    } else if let Some(c) = key.classes.first() {
                        self.by_class.entry(c.clone()).or_default().push(idx);
                    } else if let Some(t) = &key.tag {
                        self.by_tag.entry(t.clone()).or_default().push(idx);
                    } else {
                        self.universal.push(idx);
                    }
                    self.rules.push(Rule { sel, decls: decls.clone(), order: idx });
                }
            }
        }
    }

    /// Deklarasi yang cocok untuk elemen n, terurut dari prioritas terendah ke tertinggi.
    pub fn matching<E: Elem>(&self, e: &E, n: u32, out: &mut Vec<Val>) {
        if self.rules.is_empty() {
            return;
        }
        let mut cand: Vec<u32> = Vec::new();
        if let Some(id) = e.attr(n, "id") {
            if let Some(v) = self.by_id.get(id) {
                cand.extend(v);
            }
        }
        if let Some(cls) = e.attr(n, "class") {
            for c in cls.split_ascii_whitespace() {
                if let Some(v) = self.by_class.get(c) {
                    cand.extend(v);
                }
            }
        }
        if let Some(v) = self.by_tag.get(e.tag(n)) {
            cand.extend(v);
        }
        cand.extend(&self.universal);
        if cand.is_empty() {
            return;
        }
        let mut hits: Vec<(bool, u32, u32, &Val)> = Vec::new();
        cand.sort_unstable();
        cand.dedup();
        for i in cand {
            let r = &self.rules[i as usize];
            if matches(e, n, &r.sel) {
                for (v, imp) in &r.decls {
                    hits.push((*imp, r.sel.spec, r.order, v));
                }
            }
        }
        hits.sort_by_key(|h| (h.0, h.1, h.2));
        out.extend(hits.into_iter().map(|h| h.3.clone()));
    }
}

fn media_ok(q: &str, width: i32) -> bool {
    let q = q.trim();
    if q.is_empty() {
        return true;
    }
    // Daftar dipisah koma: cocok bila salah satu cocok.
    q.split(',').any(|part| {
        let part = part.trim();
        if part.starts_with("not ") || part.contains("print") || part.contains("speech") {
            return false;
        }
        let mut ok = true;
        let mut rest = part;
        while let Some(i) = rest.find('(') {
            let Some(j) = rest[i..].find(')') else { break };
            let feat = &rest[i + 1..i + j];
            rest = &rest[i + j + 1..];
            if let Some((k, v)) = feat.split_once(':') {
                let px = parse_px(v.trim());
                match (k.trim(), px) {
                    ("max-width", Some(px)) => ok &= width as f32 <= px,
                    ("min-width", Some(px)) => ok &= width as f32 >= px,
                    ("prefers-color-scheme", _) => ok &= v.trim() == "light",
                    ("hover" | "pointer" | "any-hover", _) => {}
                    ("orientation", _) => ok &= v.trim() == "landscape",
                    _ => {}
                }
            }
        }
        ok
    })
}

fn parse_px(v: &str) -> Option<f32> {
    if let Some(n) = v.strip_suffix("px") {
        n.trim().parse().ok()
    } else if let Some(n) = v.strip_suffix("em") {
        n.trim().parse::<f32>().ok().map(|x| x * 16.0)
    } else {
        v.parse().ok()
    }
}

fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        match rest[i + 2..].find("*/") {
            Some(j) => rest = &rest[i + 2 + j + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn eof(&self) -> bool {
        self.i >= self.s.len()
    }
    fn peek(&self) -> u8 {
        self.s[self.i]
    }
    fn ws(&mut self) {
        while !self.eof() && self.peek().is_ascii_whitespace() {
            self.i += 1;
        }
    }
    /// Maju sampai salah satu byte `stops` (di luar string dan tanda kurung), mengembalikan teks yang dilewati.
    fn until(&mut self, stops: &[u8]) -> &'a str {
        let start = self.i;
        let mut quote = 0u8;
        let mut paren = 0i32;
        while !self.eof() {
            let c = self.peek();
            if quote != 0 {
                if c == b'\\' {
                    self.i += 1;
                } else if c == quote {
                    quote = 0;
                }
            } else if c == b'"' || c == b'\'' {
                quote = c;
            } else if c == b'(' || c == b'[' {
                paren += 1;
            } else if (c == b')' || c == b']') && paren > 0 {
                paren -= 1;
            } else if paren == 0 && stops.contains(&c) {
                break;
            }
            self.i += 1;
        }
        let end = self.i.min(self.s.len());
        std::str::from_utf8(&self.s[start..end]).unwrap_or("")
    }
    fn skip_block(&mut self) {
        let mut depth = 1;
        while !self.eof() && depth > 0 {
            match self.peek() {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            self.i += 1;
        }
    }
}

fn split_top(s: &str, sep: u8) -> Vec<&str> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let (mut depth, mut start, mut quote) = (0i32, 0usize, 0u8);
    for (i, &c) in b.iter().enumerate() {
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
            continue;
        }
        match c {
            b'"' | b'\'' => quote = c,
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if c == sep && depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

fn parse_selector(s: &str) -> Option<Selector> {
    if s.is_empty() {
        return None;
    }
    let b = s.as_bytes();
    let mut comps: Vec<(Compound, bool)> = Vec::new(); // kiri ke kanan; bool = penghubung SEBELUM compound ini adalah '>'
    let mut i = 0;
    let mut child_next = false;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'>' {
            child_next = true;
            i += 1;
            continue;
        }
        if c == b'+' || c == b'~' {
            return None; // penghubung saudara tidak didukung: lewati aturan
        }
        let mut comp = Compound { tag: None, id: None, classes: vec![], attrs: vec![], nots: vec![], pos: vec![] };
        let mut any = false;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' && b[i] != b'+' && b[i] != b'~' {
            match b[i] {
                b'*' => i += 1,
                b'#' | b'.' => {
                    let kind = b[i];
                    i += 1;
                    let st = i;
                    while i < b.len() && is_ident(b[i]) {
                        i += 1;
                    }
                    let name = s[st..i].to_string();
                    if kind == b'#' {
                        comp.id = Some(name);
                    } else {
                        comp.classes.push(name);
                    }
                }
                b'[' => {
                    let end = s[i..].find(']')? + i;
                    let inner = &s[i + 1..end];
                    if let Some((k, v)) = inner.split_once('=') {
                        let op = k.as_bytes().last().copied().filter(|c| b"~|^$*".contains(c)).unwrap_or(b'=');
                        let k = k.trim_end_matches(['~', '|', '^', '$', '*']);
                        let v = v.trim().trim_matches(['"', '\'']).to_string();
                        comp.attrs.push((k.trim().to_ascii_lowercase(), op, v));
                    } else {
                        comp.attrs.push((inner.trim().to_ascii_lowercase(), 0, String::new()));
                    }
                    i = end + 1;
                }
                b':' => {
                    // Pseudo-kelas yang selalu benar dalam keadaan statis dibiarkan; sisanya membuat aturan tidak cocok.
                    let st = i;
                    i += 1;
                    if i < b.len() && b[i] == b':' {
                        return None; // ::before, ::after, ...
                    }
                    while i < b.len() && (is_ident(b[i]) || b[i] == b'(') {
                        if b[i] == b'(' {
                            let close = s[i..].find(')')? + i;
                            i = close;
                        }
                        i += 1;
                    }
                    let ps = &s[st..i];
                    if let Some(inner) = ps.strip_prefix(":not(").and_then(|x| x.strip_suffix(')')) {
                        // :not() dengan satu selektor sederhana (tanpa penghubung).
                        let inner = inner.trim();
                        if inner.contains([' ', '>', '+', '~', ',', ':']) && inner != ":disabled" {
                            return None;
                        }
                        let sel = parse_selector(inner)?;
                        comp.nots.push(sel.parts.into_iter().next()?.0);
                    } else if ps == ":disabled" {
                        comp.attrs.push(("disabled".into(), 0, String::new()));
                    } else if ps == ":first-child" {
                        comp.pos.push(Pos::First);
                    } else if ps == ":last-child" {
                        comp.pos.push(Pos::Last);
                    } else if ps == ":only-child" {
                        comp.pos.extend([Pos::Last, Pos::First]);
                    } else if let Some(x) = ps.strip_prefix(":nth-child(").and_then(|x| x.strip_suffix(')')) {
                        let (a, b) = parse_nth(x)?;
                        comp.pos.push(Pos::Nth(a, b));
                    } else if !matches!(ps, ":link" | ":visited" | ":root" | ":is(*)" | ":where(*)") {
                        return None;
                    }
                }
                c if is_ident(c) => {
                    let st = i;
                    while i < b.len() && is_ident(b[i]) {
                        i += 1;
                    }
                    comp.tag = Some(s[st..i].to_ascii_lowercase());
                }
                _ => return None,
            }
            any = true;
        }
        if !any {
            return None;
        }
        comps.push((comp, child_next));
        child_next = false;
    }
    if comps.is_empty() {
        return None;
    }
    let spec = comps
        .iter()
        .map(|(c, _)| c.id.is_some() as u32 * 10000 + (c.classes.len() + c.attrs.len()) as u32 * 100 + c.tag.is_some() as u32)
        .sum();
    // Ubah ke kanan-ke-kiri: tiap entri menyimpan apakah hubungannya ke kiri adalah anak langsung.
    let n = comps.len();
    let mut parts = Vec::with_capacity(n);
    for k in (0..n).rev() {
        parts.push((comps[k].0.clone(), comps[k].1));
    }
    Some(Selector { parts, spec })
}

/// `odd`, `even`, `3`, `2n+1`, `-n+4`.
fn parse_nth(s: &str) -> Option<(i32, i32)> {
    let s: String = s.to_ascii_lowercase().split_whitespace().collect();
    match s.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    let Some((a, b)) = s.split_once('n') else { return s.parse().ok().map(|b| (0, b)) };
    let a = match a {
        "" | "+" => 1,
        "-" => -1,
        a => a.parse().ok()?,
    };
    Some((a, if b.is_empty() { 0 } else { b.parse().ok()? }))
}

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c >= 0x80 || c == b'\\'
}

fn comp_match<E: Elem>(e: &E, n: u32, c: &Compound) -> bool {
    if let Some(t) = &c.tag {
        if e.tag(n) != t {
            return false;
        }
    }
    if let Some(id) = &c.id {
        if e.attr(n, "id") != Some(id.as_str()) {
            return false;
        }
    }
    if !c.classes.is_empty() {
        let cls = e.attr(n, "class").unwrap_or("");
        if !c.classes.iter().all(|k| cls.split_ascii_whitespace().any(|x| x == k)) {
            return false;
        }
    }
    for (k, op, v) in &c.attrs {
        let Some(a) = e.attr(n, k) else { return false };
        let v = v.as_str();
        let ok = match op {
            0 => true,
            b'~' => a.split_ascii_whitespace().any(|x| x == v),
            b'|' => a.strip_prefix(v).is_some_and(|r| r.is_empty() || r.starts_with('-')),
            b'^' => !v.is_empty() && a.starts_with(v),
            b'$' => !v.is_empty() && a.ends_with(v),
            b'*' => !v.is_empty() && a.contains(v),
            _ => a == v,
        };
        if !ok {
            return false;
        }
    }
    if !c.pos.is_empty() {
        let at = e.child_pos(n);
        let ok = c.pos.iter().all(|p| match (p, at) {
            (Pos::First, None) => true,
            (_, None) => false,
            (Pos::First, Some((i, _))) => i == 1,
            (Pos::Last, Some((i, n))) => i == n,
            (Pos::Nth(0, b), Some((i, _))) => i == *b,
            (Pos::Nth(a, b), Some((i, _))) => (i - b) % a == 0 && (i - b) / a >= 0,
        });
        if !ok {
            return false;
        }
    }
    !c.nots.iter().any(|x| comp_match(e, n, x))
}

fn matches<E: Elem>(e: &E, n: u32, sel: &Selector) -> bool {
    if !comp_match(e, n, &sel.parts[0].0) {
        return false;
    }
    match_rest(e, n, &sel.parts, 0)
}

/// parts[k] sudah cocok dengan elemen `n`; cocokkan parts[k+1..] dengan leluhurnya.
fn match_rest<E: Elem>(e: &E, n: u32, parts: &[(Compound, bool)], k: usize) -> bool {
    if k + 1 >= parts.len() {
        return true;
    }
    let child = parts[k].1;
    let mut cur = e.parent_elem(n);
    while let Some(p) = cur {
        if comp_match(e, p, &parts[k + 1].0) && match_rest(e, p, parts, k + 1) {
            return true;
        }
        if child {
            return false;
        }
        cur = e.parent_elem(p);
    }
    false
}

pub fn parse_decls(body: &str) -> Vec<(Val, bool)> {
    let mut out = Vec::new();
    for d in split_top(body, b';') {
        let Some((k, v)) = d.split_once(':') else { continue };
        let k = k.trim().to_ascii_lowercase();
        let mut v = v.trim().to_ascii_lowercase();
        let imp = v.ends_with("!important");
        if imp {
            v.truncate(v.len() - 10);
            v = v.trim().to_string();
        }
        let v = v.as_str();
        if let Some(vals) = parse_box(&k, v) {
            out.extend(vals.into_iter().map(|x| (x, imp)));
            continue;
        }
        let val = match k.as_str() {
            "display" => {
                if matches!(v, "none" | "inline" | "contents" | "inline-block" | "inline-flex" | "inline-grid" | "list-item" | "table" | "table-row" | "table-cell" | "block" | "flex" | "grid" | "flow-root") {
                    out.push((Val::Flex(v == "flex" || v == "inline-flex"), imp));
                }
                Some(Val::Display(match v {
                "none" => Display::None,
                "inline" | "contents" => Display::Inline,
                "inline-block" | "inline-flex" | "inline-grid" => Display::InlineBlock,
                "list-item" => Display::ListItem,
                "table" => Display::Table,
                "table-row" => Display::Row,
                "table-cell" => Display::Cell,
                "block" | "flex" | "grid" | "flow-root" => Display::Block,
                _ => continue,
                }))
            }
            "visibility" if v == "hidden" || v == "collapse" => Some(Val::Hidden),
            // Teknik "khusus pembaca layar" (sr-only, visually-hidden): tidak tampil di layar.
            "opacity" if v == "0" || v == "0.0" => Some(Val::Hidden),
            "max-height" if v == "0" || v == "0px" => Some(Val::Hidden),
            "clip" if v.starts_with("rect(0") || v.starts_with("rect(1px") => Some(Val::Hidden),
            "clip-path" if v.starts_with("inset(50%") || v.starts_with("inset(100%") => Some(Val::Hidden),
            "left" | "top" | "text-indent" | "margin-left"
                if v.starts_with("-") && parse_px(v.trim_start_matches('-')).is_some_and(|px| px >= 999.0) =>
            {
                Some(Val::Hidden)
            }
            "color" => parse_color(v).map(|c| Val::Color(c)),
            "background-color" => parse_color(v).map(Val::Bg),
            "background" => v.split_ascii_whitespace().find_map(|t| parse_color(t)).map(Val::Bg),
            "font-weight" => Some(Val::Bold(matches!(v, "bold" | "bolder" | "600" | "700" | "800" | "900"))),
            "font-style" => Some(Val::Italic(v == "italic" || v == "oblique")),
            "font-size" => parse_size(v).map(Val::Size),
            "font-family" => Some(Val::Mono(v.contains("mono") || v.contains("courier") || v.contains("consolas"))),
            "font" => {
                let mut b = v.contains("bold");
                b |= v.split_ascii_whitespace().any(|t| matches!(t, "600" | "700" | "800" | "900"));
                out.push((Val::Bold(b), imp));
                out.push((Val::Italic(v.contains("italic")), imp));
                v.split_ascii_whitespace().find_map(|t| parse_size(t.split('/').next().unwrap_or(""))).map(Val::Size)
            }
            "text-align" => Some(Val::Align(match v {
                "center" | "-webkit-center" => Align::Center,
                "right" | "end" => Align::Right,
                _ => Align::Left,
            })),
            "text-decoration" | "text-decoration-line" => {
                Some(Val::Deco(if v.contains("underline") { 1 } else { 0 } | if v.contains("line-through") { 2 } else { 0 }))
            }
            "white-space" => Some(Val::Ws(match v {
                "pre" | "pre-wrap" | "break-spaces" => Ws::Pre,
                "nowrap" => Ws::NoWrap,
                _ => Ws::Normal,
            })),
            "list-style" | "list-style-type" => Some(Val::ListNone(v.contains("none"))),
            _ => None,
        };
        if let Some(val) = val {
            out.push((val, imp));
        }
    }
    out
}

fn parse_dim(v: &str) -> Option<Dim> {
    if v == "auto" {
        return Some(Dim::Auto);
    }
    if v == "0" {
        return Some(Dim::Len(Len::Px(0.0)));
    }
    if let Some(n) = v.strip_suffix('%') {
        return n.parse().ok().map(Dim::Pct);
    }
    parse_size(v).map(Dim::Len)
}

/// Properti kotak dan flex. None = bukan properti kotak (diurai di tempat lain).
/// `display` juga dibaca di sini untuk menandai wadah flex.
fn parse_box(k: &str, v: &str) -> Option<Vec<Val>> {
    let side = |s: &str| ["top", "right", "bottom", "left"].iter().position(|x| *x == s).map(|i| i as u8);
    // Nilai negatif sangat besar adalah teknik menyembunyikan teks; biarkan ditangani pemanggil.
    if v.starts_with('-') && k.starts_with("margin") {
        return None;
    }
    let four = |mk: fn(u8, Dim) -> Val| -> Vec<Val> {
        let d: Option<Vec<Dim>> = v.split_ascii_whitespace().map(|t| if t.starts_with('-') { Some(Dim::Len(Len::Px(0.0))) } else { parse_dim(t) }).collect();
        match d.as_deref() {
            Some(&[a]) => vec![mk(0, a), mk(1, a), mk(2, a), mk(3, a)],
            Some(&[a, b]) => vec![mk(0, a), mk(1, b), mk(2, a), mk(3, b)],
            Some(&[a, b, c]) => vec![mk(0, a), mk(1, b), mk(2, c), mk(3, b)],
            Some(&[a, b, c, d]) => vec![mk(0, a), mk(1, b), mk(2, c), mk(3, d)],
            _ => Vec::new(),
        }
    };
    let one = |f: fn(Dim) -> Val| -> Vec<Val> { parse_dim(v).map(f).into_iter().collect() };
    Some(match k {
        "margin" => four(Val::Margin),
        "padding" => four(Val::Padding),
        "width" => one(Val::Width),
        "max-width" if v == "none" => vec![Val::MaxWidth(Dim::Auto)],
        "max-width" => one(Val::MaxWidth),
        "gap" | "grid-gap" => {
            let mut it = v.split_ascii_whitespace();
            let Some(r) = it.next().and_then(parse_dim) else { return Some(Vec::new()) };
            vec![Val::RowGap(r), Val::ColGap(it.next().and_then(parse_dim).unwrap_or(r))]
        }
        "row-gap" => one(Val::RowGap),
        "column-gap" => one(Val::ColGap),
        "flex-direction" => vec![Val::FlexColumn(v.starts_with("column"))],
        "flex-wrap" => vec![Val::FlexWrap(v.starts_with("wrap"))],
        "flex-flow" => vec![Val::FlexColumn(v.contains("column")), Val::FlexWrap(v.contains("wrap") && !v.contains("nowrap"))],
        "flex-grow" => v.parse().ok().map(Val::Grow).into_iter().collect(),
        "flex-basis" => one(Val::Basis),
        "flex" => {
            let t: Vec<&str> = v.split_ascii_whitespace().collect();
            match t.as_slice() {
                ["none"] => vec![Val::Grow(0.0), Val::Basis(Dim::Auto)],
                ["auto"] => vec![Val::Grow(1.0), Val::Basis(Dim::Auto)],
                [g, rest @ ..] if g.parse::<f32>().is_ok() => {
                    // `flex: 1` berarti basis 0; angka kedua adalah flex-shrink.
                    let basis = match rest {
                        [b] if b.parse::<f32>().is_err() => parse_dim(b),
                        [_, b] => parse_dim(b),
                        _ => None,
                    };
                    let basis = if rest.len() == 2 || rest.iter().any(|b| b.parse::<f32>().is_err()) { Some(basis.unwrap_or(Dim::Auto)) } else { basis };
                    vec![Val::Grow(g.parse().unwrap_or(0.0)), Val::Basis(basis.unwrap_or(Dim::Len(Len::Px(0.0))))]
                }
                _ => Vec::new(),
            }
        }
        "justify-content" => vec![Val::Justify(match v {
            "center" => Justify::Center,
            "flex-end" | "end" | "right" => Justify::End,
            "space-between" => Justify::Between,
            "space-around" | "space-evenly" => Justify::Around,
            _ => Justify::Start,
        })],
        _ => {
            if let Some(s) = k.strip_prefix("margin-").and_then(side) {
                parse_dim(v).map(|d| Val::Margin(s, d)).into_iter().collect()
            } else if let Some(s) = k.strip_prefix("padding-").and_then(side) {
                parse_dim(v).map(|d| Val::Padding(s, d)).into_iter().collect()
            } else {
                return None;
            }
        }
    })
}

fn parse_size(v: &str) -> Option<Len> {
    Some(match v {
        "xx-small" => Len::Px(9.0),
        "x-small" => Len::Px(10.0),
        "small" => Len::Px(13.0),
        "medium" => Len::Px(16.0),
        "large" => Len::Px(18.0),
        "x-large" => Len::Px(24.0),
        "xx-large" => Len::Px(32.0),
        "smaller" => Len::Em(0.83),
        "larger" => Len::Em(1.2),
        _ => {
            if let Some(n) = v.strip_suffix("rem") {
                Len::Rem(n.parse().ok()?)
            } else if let Some(n) = v.strip_suffix("em") {
                Len::Em(n.parse().ok()?)
            } else if let Some(n) = v.strip_suffix('%') {
                Len::Em(n.parse::<f32>().ok()? / 100.0)
            } else if let Some(n) = v.strip_suffix("px") {
                Len::Px(n.parse().ok()?)
            } else if let Some(n) = v.strip_suffix("pt") {
                Len::Px(n.parse::<f32>().ok()? * 1.333)
            } else {
                return None;
            }
        }
    })
}

/// Some(None) = transparan / tidak berwarna, Some(Some(c)) = warna, None = tidak dikenal.
pub fn parse_color(v: &str) -> Option<Option<u32>> {
    let v = v.trim();
    if v == "transparent" || v == "none" || v == "inherit" || v == "initial" || v == "unset" || v == "currentcolor" {
        return Some(None);
    }
    if let Some(h) = v.strip_prefix('#') {
        let h = h.as_bytes();
        let x = |i: usize| (h[i] as char).to_digit(16);
        return match h.len() {
            3 | 4 => {
                if h.len() == 4 && x(3)? < 8 {
                    return Some(None);
                }
                Some(Some((x(0)? * 17) << 16 | (x(1)? * 17) << 8 | x(2)? * 17))
            }
            6 | 8 => {
                let n = u32::from_str_radix(std::str::from_utf8(&h[..6]).ok()?, 16).ok()?;
                if h.len() == 8 && u32::from_str_radix(std::str::from_utf8(&h[6..8]).ok()?, 16).ok()? < 128 {
                    return Some(None);
                }
                Some(Some(n))
            }
            _ => None,
        };
    }
    if v.starts_with("rgb") {
        let inner = v.split_once('(')?.1.trim_end_matches(')');
        let nums: Vec<f32> = inner
            .split([',', ' ', '/'])
            .filter(|s| !s.is_empty())
            .filter_map(|s| if let Some(p) = s.strip_suffix('%') { p.parse::<f32>().ok().map(|x| x * 2.55) } else { s.parse().ok() })
            .collect();
        if nums.len() < 3 {
            return None;
        }
        if nums.len() >= 4 && nums[3] < 0.5 {
            return Some(None);
        }
        let c = |f: f32| f.clamp(0.0, 255.0) as u32;
        return Some(Some(c(nums[0]) << 16 | c(nums[1]) << 8 | c(nums[2])));
    }
    let named = match v {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x008000,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "gray" | "grey" => 0x808080,
        "silver" => 0xc0c0c0,
        "maroon" => 0x800000,
        "navy" => 0x000080,
        "purple" => 0x800080,
        "teal" => 0x008080,
        "orange" => 0xffa500,
        "lime" => 0x00ff00,
        "aqua" | "cyan" => 0x00ffff,
        "fuchsia" | "magenta" => 0xff00ff,
        "olive" => 0x808000,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "whitesmoke" => 0xf5f5f5,
        "darkblue" => 0x00008b,
        "darkred" => 0x8b0000,
        "darkgreen" => 0x006400,
        "brown" => 0xa52a2a,
        "pink" => 0xffc0cb,
        "gold" => 0xffd700,
        "beige" => 0xf5f5dc,
        "ivory" => 0xfffff0,
        "dimgray" | "dimgrey" => 0x696969,
        "lightblue" => 0xadd8e6,
        "lightyellow" => 0xffffe0,
        "steelblue" => 0x4682b4,
        "royalblue" => 0x4169e1,
        "crimson" => 0xdc143c,
        "indigo" => 0x4b0082,
        "slategray" | "slategrey" => 0x708090,
        "gainsboro" => 0xdcdcdc,
        "linen" => 0xfaf0e6,
        _ => return None,
    };
    Some(Some(named))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct T {
        tags: Vec<&'static str>,
        attrs: Vec<Vec<(&'static str, &'static str)>>,
        parent: Vec<Option<u32>>,
    }
    impl Elem for T {
        fn tag(&self, n: u32) -> &str {
            self.tags[n as usize]
        }
        fn attr(&self, n: u32, name: &str) -> Option<&str> {
            self.attrs[n as usize].iter().find(|a| a.0 == name).map(|a| a.1)
        }
        fn parent_elem(&self, n: u32) -> Option<u32> {
            self.parent[n as usize]
        }
    }

    #[test]
    fn selectors() {
        // 0 body > 1 div.menu > 2 ul > 3 li.x
        let t = T {
            tags: vec!["body", "div", "ul", "li"],
            attrs: vec![vec![], vec![("class", "menu top")], vec![], vec![("class", "x"), ("id", "a")]],
            parent: vec![None, Some(0), Some(1), Some(2)],
        };
        let mut s = Sheet::default();
        s.add(
            ".menu .x { display:none } li:not(.x) { color: green } div > li { color: red } li:hover { color: blue } #a { font-weight: bold }
             @media (max-width: 100px) { li { font-style: italic } } @media print { li { color: green } }",
            640,
        );
        let mut out = vec![];
        s.matching(&t, 3, &mut out);
        assert_eq!(out, vec![Val::Flex(false), Val::Display(Display::None), Val::Bold(true)]);
    }

    #[test]
    fn colors() {
        assert_eq!(parse_color("#fff"), Some(Some(0xffffff)));
        assert_eq!(parse_color("rgb(10, 20, 30)"), Some(Some(0x0a141e)));
        assert_eq!(parse_color("rgba(0,0,0,0.1)"), Some(None));
        assert_eq!(parse_color("rgb(10 20 30 / 50%)"), Some(Some(0x0a141e)));
    }
}
