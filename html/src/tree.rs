//! Pohon HTML berbasis indeks yang bisa diubah. Hasil html5ever disalin ke sini, lalu dipakai
//! untuk menyusun tampilan (`dom`) dan sebagai DOM yang dilihat JavaScript (`js`).

use crate::css;
use html5ever::tendril::TendrilSink;
use html5ever::{LocalName, ParseOpts, QualName, ns, parse_document, parse_fragment, tree_builder::TreeBuilderOpts};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

pub const NONE: u32 = u32::MAX;
const MAX_DEPTH: u32 = 400;

pub enum Data {
    /// Akar dokumen atau DocumentFragment.
    Root,
    /// `html` = false untuk SVG/MathML.
    Elem { tag: String, attrs: Vec<(String, String)>, html: bool },
    Text(String),
    Comment(String),
}

pub struct TNode {
    pub parent: u32,
    pub kids: Vec<u32>,
    pub data: Data,
}

#[derive(Default)]
pub struct Tree {
    pub nodes: Vec<TNode>,
}

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

fn opts(scripting: bool) -> ParseOpts {
    ParseOpts { tree_builder: TreeBuilderOpts { scripting_enabled: scripting, ..Default::default() }, ..Default::default() }
}

impl Tree {
    /// Node 0 selalu akar dokumen. `scripting` membuat isi <noscript> diperlakukan sebagai teks mentah.
    pub fn parse(html: &str, scripting: bool) -> Tree {
        let dom = parse_document(RcDom::default(), opts(scripting)).one(html);
        let mut t = Tree::default();
        t.add(Data::Root);
        t.import(&dom.document, 0);
        t
    }

    pub fn add(&mut self, data: Data) -> u32 {
        self.nodes.push(TNode { parent: NONE, kids: Vec::new(), data });
        self.nodes.len() as u32 - 1
    }

    fn add_to(&mut self, parent: u32, data: Data) -> u32 {
        let id = self.add(data);
        self.nodes[id as usize].parent = parent;
        self.nodes[parent as usize].kids.push(id);
        id
    }

    /// Salin anak-anak `h` ke bawah `parent`. Memakai tumpukan sendiri, karena kedalaman HTML ditentukan halaman.
    fn import(&mut self, h: &Handle, parent: u32) {
        let mut todo: Vec<(Handle, u32, u32)> = Vec::new();
        let push = |todo: &mut Vec<_>, h: &Handle, parent: u32, depth: u32| todo.extend(h.children.borrow().iter().rev().map(|c| (c.clone(), parent, depth)));
        push(&mut todo, h, parent, 0);
        while let Some((c, parent, depth)) = todo.pop() {
            match &c.data {
                NodeData::Text { contents } => {
                    self.add_to(parent, Data::Text(contents.borrow().to_string()));
                }
                NodeData::Comment { contents } => {
                    self.add_to(parent, Data::Comment(contents.to_string()));
                }
                NodeData::Element { name, attrs, template_contents, .. } => {
                    let attrs = attrs.borrow().iter().map(|a| (a.name.local.to_string(), a.value.to_string())).collect();
                    let id = self.add_to(parent, Data::Elem { tag: name.local.to_string(), attrs, html: name.ns == ns!(html) });
                    // Pohon yang terlalu dalam diratakan.
                    let deep = depth >= MAX_DEPTH;
                    push(&mut todo, &c, if deep { parent } else { id }, (depth + 1).min(MAX_DEPTH));
                    if let (Some(tc), false) = (template_contents.borrow().as_ref(), deep) {
                        let frag = self.add_to(id, Data::Root);
                        push(&mut todo, tc, frag, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }

    /// Urai potongan HTML menjadi fragmen baru (belum terpasang).
    pub fn fragment(&mut self, html: &str, context: &str) -> u32 {
        let name = QualName::new(None, ns!(html), LocalName::from(context));
        let dom = parse_fragment(RcDom::default(), opts(true), name, Vec::new(), true).one(html);
        let frag = self.add(Data::Root);
        // Hasilnya dibungkus satu elemen <html>.
        let root = dom.document.children.borrow().first().cloned();
        if let Some(r) = root {
            self.import(&r, frag);
        }
        frag
    }

    pub fn tag(&self, n: u32) -> &str {
        match &self.nodes[n as usize].data {
            Data::Elem { tag, .. } => tag,
            _ => "",
        }
    }

    pub fn attr(&self, n: u32, name: &str) -> Option<&str> {
        match &self.nodes[n as usize].data {
            Data::Elem { attrs, .. } => attrs.iter().find(|a| a.0 == name).map(|a| a.1.as_str()),
            _ => None,
        }
    }

    pub fn set_attr(&mut self, n: u32, name: &str, val: Option<&str>) {
        if let Data::Elem { attrs, .. } = &mut self.nodes[n as usize].data {
            match (attrs.iter().position(|a| a.0 == name), val) {
                (Some(i), Some(v)) => attrs[i].1 = v.to_string(),
                (Some(i), None) => {
                    attrs.remove(i);
                }
                (None, Some(v)) => attrs.push((name.to_string(), v.to_string())),
                (None, None) => {}
            }
        }
    }

    pub fn detach(&mut self, n: u32) {
        let p = std::mem::replace(&mut self.nodes[n as usize].parent, NONE);
        if p != NONE {
            self.nodes[p as usize].kids.retain(|&k| k != n);
        }
    }

    /// Apakah `a` sama dengan atau leluhur dari `n`.
    pub fn contains(&self, a: u32, mut n: u32) -> bool {
        while n != NONE {
            if n == a {
                return true;
            }
            n = self.nodes[n as usize].parent;
        }
        false
    }

    /// Sisipkan `child` ke `parent` sebelum `before` (NONE = di akhir). Fragmen dipindah isinya.
    pub fn insert(&mut self, parent: u32, child: u32, before: u32) -> Result<(), &'static str> {
        if self.contains(child, parent) {
            return Err("HierarchyRequestError: node tidak bisa disisipkan ke dirinya sendiri");
        }
        if before != NONE && self.nodes[before as usize].parent != parent {
            return Err("NotFoundError: node acuan bukan anak dari induk ini");
        }
        if matches!(self.nodes[child as usize].data, Data::Root) {
            for k in std::mem::take(&mut self.nodes[child as usize].kids) {
                self.nodes[k as usize].parent = NONE;
                self.place(parent, k, before);
            }
        } else if child != before {
            self.detach(child);
            self.place(parent, child, before);
        }
        Ok(())
    }

    fn place(&mut self, parent: u32, child: u32, before: u32) {
        let kids = &mut self.nodes[parent as usize].kids;
        let at = if before == NONE { kids.len() } else { kids.iter().position(|&k| k == before).unwrap_or(kids.len()) };
        kids.insert(at, child);
        self.nodes[child as usize].parent = parent;
    }

    pub fn clear(&mut self, n: u32) {
        for k in std::mem::take(&mut self.nodes[n as usize].kids) {
            self.nodes[k as usize].parent = NONE;
        }
    }

    pub fn clone_node(&mut self, n: u32, deep: bool) -> u32 {
        let data = match &self.nodes[n as usize].data {
            Data::Root => Data::Root,
            Data::Elem { tag, attrs, html } => Data::Elem { tag: tag.clone(), attrs: attrs.clone(), html: *html },
            Data::Text(t) => Data::Text(t.clone()),
            Data::Comment(t) => Data::Comment(t.clone()),
        };
        let id = self.add(data);
        if deep {
            for k in self.nodes[n as usize].kids.clone() {
                let c = self.clone_node(k, true);
                self.nodes[c as usize].parent = id;
                self.nodes[id as usize].kids.push(c);
            }
        }
        id
    }

    pub fn text(&self, n: u32, out: &mut String) {
        match &self.nodes[n as usize].data {
            Data::Text(t) => out.push_str(t),
            Data::Comment(_) => {}
            _ => {
                for &k in &self.nodes[n as usize].kids {
                    self.text(k, out);
                }
            }
        }
    }

    pub fn text_of(&self, n: u32) -> String {
        let mut s = String::new();
        self.text(n, &mut s);
        s
    }

    /// Semua keturunan `root` dalam urutan dokumen (tanpa isi <template>).
    pub fn walk(&self, root: u32, f: &mut impl FnMut(u32) -> bool) -> bool {
        for &k in &self.nodes[root as usize].kids {
            if matches!(self.nodes[k as usize].data, Data::Root) {
                continue;
            }
            if !f(k) || !self.walk(k, f) {
                return false;
            }
        }
        true
    }

    pub fn html(&self, n: u32, outer: bool, out: &mut String) {
        let node = &self.nodes[n as usize];
        match &node.data {
            Data::Text(t) => {
                let raw = node.parent != NONE && matches!(self.tag(node.parent), "script" | "style" | "noscript" | "iframe" | "xmp");
                if raw { out.push_str(t) } else { escape(t, false, out) }
            }
            Data::Comment(t) => {
                out.push_str("<!--");
                out.push_str(t);
                out.push_str("-->");
            }
            Data::Root => self.html_kids(n, out),
            Data::Elem { tag, attrs, .. } => {
                if outer {
                    out.push('<');
                    out.push_str(tag);
                    for (k, v) in attrs {
                        out.push(' ');
                        out.push_str(k);
                        out.push_str("=\"");
                        escape(v, true, out);
                        out.push('"');
                    }
                    out.push('>');
                }
                if VOID.contains(&tag.as_str()) {
                    return;
                }
                self.html_kids(n, out);
                if outer {
                    out.push_str("</");
                    out.push_str(tag);
                    out.push('>');
                }
            }
        }
    }

    fn html_kids(&self, n: u32, out: &mut String) {
        for &k in &self.nodes[n as usize].kids {
            self.html(k, true, out);
        }
    }
}

fn escape(s: &str, attr: bool, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            '"' if attr => out.push_str("&quot;"),
            '<' if !attr => out.push_str("&lt;"),
            '>' if !attr => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

impl css::Elem for Tree {
    fn tag(&self, n: u32) -> &str {
        Tree::tag(self, n)
    }
    fn attr(&self, n: u32, name: &str) -> Option<&str> {
        Tree::attr(self, n, name)
    }
    fn parent_elem(&self, n: u32) -> Option<u32> {
        let p = self.nodes[n as usize].parent;
        (p != NONE && matches!(self.nodes[p as usize].data, Data::Elem { .. })).then_some(p)
    }
    fn child_pos(&self, n: u32) -> Option<(i32, i32)> {
        let p = self.nodes[n as usize].parent;
        if p == NONE {
            return Some((1, 1));
        }
        let (mut at, mut count) = (0, 0);
        for &k in &self.nodes[p as usize].kids {
            if matches!(self.nodes[k as usize].data, Data::Elem { .. }) {
                count += 1;
                if k == n {
                    at = count;
                }
            }
        }
        Some((at, count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(t: &Tree, n: u32) -> String {
        let mut s = String::new();
        t.html(n, false, &mut s);
        s
    }

    #[test]
    fn selektor() {
        let t = Tree::parse("<ul><li>1<li class='a b'>2<li data-x='https://a.id/z.pdf'>3</ul><p><a href='#x'>k</a></p>", true);
        let q = |s: &str| {
            let q = css::Query::parse(s).unwrap();
            let mut out = String::new();
            t.walk(0, &mut |n| {
                if q.matches(&t, n) {
                    t.text(n, &mut out);
                }
                true
            });
            out
        };
        assert_eq!(q("li:first-child, li:nth-child(3)"), "13");
        assert_eq!(q("ul > li:last-child"), "3");
        assert_eq!(q("li:nth-child(odd):not(.a)"), "13");
        assert_eq!(q("[data-x^=https][data-x$='.pdf']"), "3");
        assert_eq!(q("a[href*='#'], .a.b"), "2k");
        assert!(css::Query::parse("li:hover").is_none());
    }

    #[test]
    fn fragmen_dan_pindah() {
        let mut t = Tree::parse("<body><ul id=u><li>a</li></ul></body>", true);
        let mut u = NONE;
        t.walk(0, &mut |n| {
            if t.attr(n, "id") == Some("u") {
                u = n;
            }
            true
        });
        let f = t.fragment("<li>b &lt; c</li><li title='\"x\"'>d</li>", "ul");
        let first = t.nodes[u as usize].kids[0];
        t.insert(u, f, first).unwrap();
        assert_eq!(html(&t, u), "<li>b &lt; c</li><li title=\"&quot;x&quot;\">d</li><li>a</li>");
        assert!(t.insert(first, u, NONE).is_err());
        let c = t.clone_node(u, true);
        t.clear(u);
        assert_eq!(html(&t, u), "");
        assert_eq!(t.text_of(c), "b < cda");
    }
}
