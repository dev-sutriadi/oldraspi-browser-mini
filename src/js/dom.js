// DOM ringkas untuk skrip halaman. Pohon aslinya ada di Rust; berkas ini hanya pembungkusnya.
// Sengaja TIDAK ada: canvas, WebGL, audio/video, worker, animasi. requestAnimationFrame dan setInterval
// diperlambat dan dibatasi jumlahnya per tindakan pengguna, supaya putaran animasi berhenti sendiri.
(function (G) {
'use strict';
const h = G.__h;
delete G.__h;
const [QUERY, GETA, SETA, DELA, INFO, PARENT, KIDS, ELEM, TEXT, INSERT, REMOVE, GETT, SETT, GETH, SETH, MATCH, GETV, SETV, CHK, SEL, LISTEN, NAV,
  SUBMIT, FETCH, COOKIE, SETCK, LOG, CLONE, ATTRS, FRAG, URLP, HIDDEN, SCRIPT, RAND, WRITE, COMMENT, CONTAINS, TITLE, LIVE, BLOCK] = Array.from({ length: 40 }, (_, i) => i + 1);

const def = (o, props) => { for (const k of Object.keys(props)) Object.defineProperty(o, k, { value: props[k], writable: true, configurable: true, enumerable: false }); };
const err = (name, msg) => { const e = new Error(msg); e.name = name; return e; };
const report = e => { h(LOG, 0, 0, 0, 'galat: ' + (e && e.stack ? e + '\n' + e.stack : e)); };
const safe = (f, self, args) => { try { return f.apply(self, args); } catch (e) { report(e); } };

// ---------- Peristiwa ----------
class Event {
  constructor(type, o = {}) {
    this.type = String(type); this.bubbles = !!o.bubbles; this.cancelable = !!o.cancelable; this.composed = !!o.composed;
    this.defaultPrevented = false; this.target = null; this.currentTarget = null; this.eventPhase = 0; this.timeStamp = now(); this.isTrusted = false;
  }
  preventDefault() { if (this.cancelable) this.defaultPrevented = true; }
  stopPropagation() { this._stop = true; }
  stopImmediatePropagation() { this._stop = this._now = true; }
  composedPath() { return this._path || []; }
  initEvent(t, b, c) { this.type = t; this.bubbles = !!b; this.cancelable = !!c; }
  get returnValue() { return !this.defaultPrevented; }
  set returnValue(v) { if (v === false) this.preventDefault(); }
  get cancelBubble() { return !!this._stop; }
  set cancelBubble(v) { if (v) this._stop = true; }
  get srcElement() { return this.target; }
}
class CustomEvent extends Event { constructor(t, o = {}) { super(t, o); this.detail = o.detail ?? null; } initCustomEvent(t, b, c, d) { this.initEvent(t, b, c); this.detail = d; } }
class UIEvent extends Event { constructor(t, o = {}) { super(t, o); this.view = G; this.detail = o.detail || 0; } }
class MouseEvent extends UIEvent {
  constructor(t, o = {}) {
    super(t, o);
    for (const k of ['clientX', 'clientY', 'pageX', 'pageY', 'screenX', 'screenY', 'offsetX', 'offsetY', 'button', 'buttons']) this[k] = o[k] || 0;
    this.ctrlKey = this.shiftKey = this.altKey = this.metaKey = false; this.relatedTarget = null; this.which = 1;
  }
}
class KeyboardEvent extends UIEvent { constructor(t, o = {}) { super(t, o); this.key = o.key || ''; this.code = o.code || ''; this.keyCode = this.which = o.keyCode || 0; this.ctrlKey = this.shiftKey = this.altKey = this.metaKey = false; } }
class InputEvent extends UIEvent {}
class FocusEvent extends UIEvent {}
class SubmitEvent extends Event { constructor(t, o = {}) { super(t, o); this.submitter = o.submitter || null; } }

const L = Symbol('pendengar');
class EventTarget {
  addEventListener(type, fn, o) {
    if (!fn) return;
    const cap = typeof o === 'object' && o ? !!o.capture : !!o, all = this[L] || (this[L] = Object.create(null)), list = all[type] || (all[type] = []);
    if (list.some(l => l.fn === fn && l.cap === cap)) return;
    const l = { fn, cap, once: !!(o && o.once) };
    list.push(l);
    if (o && o.signal) o.signal.addEventListener('abort', () => this.removeEventListener(type, fn, o));
    if (type === 'click' || type === 'mousedown' || type === 'mouseup' || type === 'pointerdown' || type === 'pointerup') h(LISTEN, this[ID] ?? 0);
  }
  removeEventListener(type, fn, o) {
    const cap = typeof o === 'object' && o ? !!o.capture : !!o, list = this[L] && this[L][type];
    if (list) { const i = list.findIndex(l => l.fn === fn && l.cap === cap); if (i >= 0) this[L][type] = list.filter((_, j) => j !== i); }
  }
  dispatchEvent(ev) {
    const path = [this];
    if (this instanceof Node) { let n = this; while ((n = n.parentNode)) path.push(n); if (path[path.length - 1] === document) path.push(G); }
    if (!ev.target) ev.target = this;
    ev._path = path;
    const run = (t, cap) => {
      if (ev._stop) return;
      ev.currentTarget = t;
      const list = t[L] && t[L][ev.type];
      if (list) for (const l of list) {
        if (l.cap !== cap) continue;
        if (l.once) t.removeEventListener(ev.type, l.fn, l.cap);
        if (typeof l.fn === 'function') safe(l.fn, t, [ev]); else if (l.fn && l.fn.handleEvent) safe(l.fn.handleEvent, l.fn, [ev]);
        if (ev._now) return;
      }
      if (!cap) { const f = t['on' + ev.type]; if (typeof f === 'function' && safe(f, t, [ev]) === false) ev.preventDefault(); }
    };
    for (let i = path.length - 1; i >= 0; i--) run(path[i], true);
    for (let i = 0; i < path.length; i++) { if (i && !ev.bubbles) break; run(path[i], false); }
    ev.currentTarget = null;
    return !ev.defaultPrevented;
  }
}
const ON = ['click', 'dblclick', 'mousedown', 'mouseup', 'mouseover', 'mouseout', 'change', 'input', 'submit', 'reset', 'focus', 'blur', 'keydown', 'keyup', 'keypress', 'load', 'error', 'scroll', 'resize'];

// ---------- Node ----------
const ID = Symbol('id'), cache = new Map();
const kebab = s => s.replace(/[A-Z]/g, c => '-' + c.toLowerCase());
const ids = s => (s ? s.split(',').map(Number) : []);
function wrap(id) {
  if (id === null || id === undefined || id < 0) return null;
  let n = cache.get(id);
  if (n) return n;
  if (id === 0) return document;
  const t = h(INFO, id), C = t === '#text' ? Text : t === '#comment' ? Comment : t === '#root' ? DocumentFragment : KINDS[t] || HTMLElement;
  n = Object.create(C.prototype);
  n[ID] = id;
  if (t[0] !== '#') n._tag = t;
  cache.set(id, n);
  return n;
}
class NodeList extends Array { item(i) { return this[i] ?? null; } namedItem(n) { return this.find(e => e.id === n || e.name === n) || null; } }
const list = s => { const l = new NodeList(); for (const i of ids(s)) l.push(wrap(i)); return l; };
const nid = n => { if (!(n instanceof Node)) throw new TypeError('bukan Node'); return n[ID]; };
const toNode = x => (x instanceof Node ? x : document.createTextNode(String(x)));

class Node extends EventTarget {
  get nodeType() { return 1; }
  get parentNode() { return wrap(h(PARENT, this[ID])); }
  get parentElement() { const p = this.parentNode; return p instanceof Element ? p : null; }
  get childNodes() { return list(h(KIDS, this[ID], 0)); }
  get firstChild() { return this.childNodes[0] || null; }
  get lastChild() { const c = this.childNodes; return c[c.length - 1] || null; }
  _sib(d, el) { const p = this.parentNode; if (!p) return null; const c = el ? p.children : p.childNodes, i = c.indexOf(this); return c[i + d] || null; }
  get nextSibling() { return this._sib(1); }
  get previousSibling() { return this._sib(-1); }
  get ownerDocument() { return this === document ? null : document; }
  get isConnected() { return h(CONTAINS, 0, this[ID]) === 1; }
  get baseURI() { return location.href; }
  get textContent() { return h(GETT, this[ID]); }
  set textContent(v) { h(SETT, this[ID], 0, 0, v == null ? '' : String(v)); }
  get nodeValue() { return null; }
  hasChildNodes() { return this.childNodes.length > 0; }
  contains(n) { return !!n && h(CONTAINS, this[ID], nid(n)) === 1; }
  getRootNode() { let n = this, p; while ((p = n.parentNode)) n = p; return n; }
  insertBefore(c, ref) {
    const kids = c instanceof DocumentFragment ? [...c.childNodes] : [c];
    h(INSERT, this[ID], nid(c), ref ? nid(ref) : -1);
    for (const k of kids) if (k._made && k._tag === 'script' && !k._ran && this.isConnected) runScript(k);
    return c;
  }
  appendChild(c) { return this.insertBefore(c, null); }
  removeChild(c) { if (h(PARENT, nid(c)) !== this[ID]) throw err('NotFoundError', 'bukan anak node ini'); h(REMOVE, c[ID]); return c; }
  replaceChild(n, o) { this.insertBefore(n, o); return this.removeChild(o); }
  remove() { h(REMOVE, this[ID]); }
  cloneNode(deep) { return wrap(h(CLONE, this[ID], deep ? 1 : 0)); }
  normalize() {}
  isSameNode(o) { return o === this; }
  isEqualNode(o) { return !!o && o.outerHTML === this.outerHTML; }
  compareDocumentPosition(o) {
    if (o === this) return 0;
    if (this.contains(o)) return 20;
    if (o.contains(this)) return 10;
    const path = n => { const r = []; for (; n; n = n.parentNode) r.unshift(n); return r; }, a = path(this), b = path(o);
    if (a[0] !== b[0]) return 1;
    let i = 0; while (a[i] === b[i]) i++;
    const c = a[i - 1].childNodes;
    return c.indexOf(a[i]) < c.indexOf(b[i]) ? 4 : 2;
  }
  before(...a) { const p = this.parentNode; if (p) for (const x of a) p.insertBefore(toNode(x), this); }
  after(...a) { const p = this.parentNode, r = this.nextSibling; if (p) for (const x of a) p.insertBefore(toNode(x), r); }
  replaceWith(...a) { this.before(...a); this.remove(); }
}
const NT = { ELEMENT_NODE: 1, ATTRIBUTE_NODE: 2, TEXT_NODE: 3, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_FRAGMENT_NODE: 11, DOCUMENT_POSITION_DISCONNECTED: 1, DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4, DOCUMENT_POSITION_CONTAINS: 8, DOCUMENT_POSITION_CONTAINED_BY: 16 };
Object.assign(Node, NT); def(Node.prototype, NT);

class CharacterData extends Node {
  get data() { return this.textContent; }
  set data(v) { this.textContent = v; }
  get nodeValue() { return this.data; }
  set nodeValue(v) { this.data = v; }
  get length() { return this.data.length; }
  get nextElementSibling() { let n = this; while ((n = n.nextSibling)) if (n.nodeType === 1) return n; return null; }
}
class Text extends CharacterData {
  constructor(t = '') { super(); return document.createTextNode(t); }
  get nodeType() { return 3; } get nodeName() { return '#text'; }
  splitText(i) { const s = this.data, r = document.createTextNode(s.slice(i)); this.data = s.slice(0, i); if (this.parentNode) this.after(r); return r; }
}
class Comment extends CharacterData { get nodeType() { return 8; } get nodeName() { return '#comment'; } }

function query(root, sel, first) {
  sel = String(sel).trim().replace(/^:scope\s*>?\s*/, '');
  // :checked/:disabled/:selected bergantung pada keadaan, jadi disaring di sini.
  const m = /^(.*?):(checked|disabled|enabled|selected)$/.exec(sel);
  if (m && !m[1].includes(',')) {
    const f = m[2] === 'disabled' ? e => e.disabled : m[2] === 'enabled' ? e => !e.disabled : e => (e._tag === 'option' ? e.selected : e.checked);
    const r = NodeList.from(query(root, m[1].trim() || '*').filter(f));
    return first ? r[0] || null : r;
  }
  const r = h(QUERY, root[ID], first ? 1 : 0, 0, sel);
  if (r === null) throw err('SyntaxError', 'selektor tidak didukung: ' + sel);
  return first ? (r ? wrap(+r) : null) : list(r);
}
const parentMix = {
  querySelector(s) { return query(this, s, true); },
  querySelectorAll(s) { return query(this, s, false); },
  getElementsByTagName(t) { return t === '*' ? query(this, '*') : query(this, String(t).toLowerCase()); },
  getElementsByClassName(c) { return query(this, String(c).trim().split(/\s+/).map(x => '[class~="' + x + '"]').join('')); },
  append(...a) { for (const x of a) this.appendChild(toNode(x)); },
  prepend(...a) { const f = this.firstChild; for (const x of a) this.insertBefore(toNode(x), f); },
  replaceChildren(...a) { this.textContent = ''; this.append(...a); },
};
const parentGet = {
  children: { get() { return list(h(KIDS, this[ID], 1)); }, configurable: true },
  childElementCount: { get() { return this.children.length; }, configurable: true },
  firstElementChild: { get() { return this.children[0] || null; }, configurable: true },
  lastElementChild: { get() { const c = this.children; return c[c.length - 1] || null; }, configurable: true },
};
class DocumentFragment extends Node {
  constructor() { super(); return document.createDocumentFragment(); }
  get nodeType() { return 11; } get nodeName() { return '#document-fragment'; }
  getElementById(i) { return query(this, '[id="' + i + '"]', true); }
}

class DOMTokenList {
  constructor(el, a) { this._e = el; this._a = a; }
  _g() { return (this._e.getAttribute(this._a) || '').split(/\s+/).filter(Boolean); }
  _s(l) { this._e.setAttribute(this._a, l.join(' ')); }
  get length() { return this._g().length; }
  get value() { return this._e.getAttribute(this._a) || ''; }
  set value(v) { this._e.setAttribute(this._a, v); }
  item(i) { return this._g()[i] ?? null; }
  contains(c) { return this._g().includes(String(c)); }
  add(...c) { const l = this._g(), n = c.filter(x => !l.includes(x)); if (n.length) this._s([...l, ...new Set(n)]); }
  remove(...c) { const l = this._g(), n = l.filter(x => !c.includes(x)); if (n.length !== l.length) this._s(n); }
  toggle(c, f) { const has = this.contains(c), want = f === undefined ? !has : !!f; if (want !== has) want ? this.add(c) : this.remove(c); return want; }
  replace(a, b) { const l = this._g(), i = l.indexOf(a); if (i < 0) return false; l[i] = b; this._s([...new Set(l)]); return true; }
  forEach(f, t) { this._g().forEach((v, i) => f.call(t, v, i, this)); }
  toString() { return this.value; }
  [Symbol.iterator]() { return this._g()[Symbol.iterator](); }
}

// Gaya sebaris: dibaca dari dan ditulis ke atribut style.
const styleBase = {
  _m() { const m = new Map(); for (const p of (this._e.getAttribute('style') || '').split(/;(?![^(]*\))/)) { const i = p.indexOf(':'); if (i > 0) m.set(p.slice(0, i).trim().toLowerCase(), p.slice(i + 1).trim()); } return m; },
  _w(m) { const s = [...m].map(([k, v]) => k + ': ' + v + ';').join(' '); if (s) this._e.setAttribute('style', s); else this._e.removeAttribute('style'); },
  getPropertyValue(k) { return (this._m().get(k) || '').replace(/\s*!important$/, ''); },
  getPropertyPriority(k) { return /!important$/.test(this._m().get(k) || '') ? 'important' : ''; },
  setProperty(k, v, p) { const m = this._m(), old = m.get(k); v = v == null ? '' : String(v); if (v === '') { if (!m.delete(k)) return; } else { if (p) v += ' !important'; if (old === v) return; m.set(k, v); } this._w(m); },
  removeProperty(k) { const v = this.getPropertyValue(k); this.setProperty(k, ''); return v; },
  get cssText() { return this._e.getAttribute('style') || ''; },
  set cssText(v) { this._e.setAttribute('style', v); },
  get length() { return this._m().size; },
};
const cssName = k => (k === 'cssFloat' ? 'float' : k.startsWith('--') ? k : kebab(k).replace(/^(webkit|moz|ms)-/, '-$1-'));
const styleProxy = {
  get(t, k) { return typeof k === 'symbol' || k in t ? Reflect.get(t, k, t) : t.getPropertyValue(cssName(k)); },
  set(t, k, v) { if (k === 'cssText' || k === '_e') t[k] = v; else t.setProperty(cssName(String(k)), v); return true; },
  has(t, k) { return typeof k === 'string'; },
};
const mkStyle = el => { const o = Object.create(styleBase); Object.defineProperty(o, '_e', { value: el }); return new Proxy(o, styleProxy); };
const dataProxy = {
  get(t, k) { return typeof k === 'symbol' ? undefined : t.e.getAttribute('data-' + kebab(k)) ?? undefined; },
  set(t, k, v) { t.e.setAttribute('data-' + kebab(k), v); return true; },
  deleteProperty(t, k) { t.e.removeAttribute('data-' + kebab(k)); return true; },
  has(t, k) { return typeof k === 'string' && t.e.hasAttribute('data-' + kebab(k)); },
  ownKeys(t) { return t.e.getAttributeNames().filter(a => a.startsWith('data-')).map(a => a.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase())); },
  getOwnPropertyDescriptor(t, k) { const v = this.get(t, k); return v === undefined ? undefined : { value: v, enumerable: true, configurable: true, writable: true }; },
};
const rect = () => ({ x: 0, y: 0, left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0, toJSON() { return this; } });

class Element extends Node {
  get tagName() { return this._tag.toUpperCase(); }
  get nodeName() { return this.tagName; }
  get localName() { return this._tag; }
  get namespaceURI() { return 'http://www.w3.org/1999/xhtml'; }
  get attributes() { const r = this.getAttributeNames().map(name => ({ name, nodeName: name, value: this.getAttribute(name), specified: true })); r.getNamedItem = n => r.find(a => a.name === n) || null; for (const a of r) r[a.name] ??= a; return r; }
  getAttribute(k) { return h(GETA, this[ID], 0, 0, String(k).toLowerCase()); }
  setAttribute(k, v) { h(SETA, this[ID], 0, 0, String(k).toLowerCase(), String(v)); }
  removeAttribute(k) { h(DELA, this[ID], 0, 0, String(k).toLowerCase()); }
  hasAttribute(k) { return this.getAttribute(k) !== null; }
  toggleAttribute(k, f) { const w = f === undefined ? !this.hasAttribute(k) : !!f; w ? this.setAttribute(k, '') : this.removeAttribute(k); return w; }
  getAttributeNames() { const s = h(ATTRS, this[ID]); return s ? s.split('\n') : []; }
  hasAttributes() { return this.getAttributeNames().length > 0; }
  getAttributeNode(k) { const v = this.getAttribute(k); return v === null ? null : { name: k, value: v, specified: true }; }
  getAttributeNS(_, k) { return this.getAttribute(k); }
  setAttributeNS(_, k, v) { this.setAttribute(k, v); }
  get className() { return this.getAttribute('class') || ''; }
  set className(v) { this.setAttribute('class', v); }
  get classList() { return (this._cl ||= new DOMTokenList(this, 'class')); }
  set classList(v) { this.className = v; }
  get style() { return (this._st ||= mkStyle(this)); }
  set style(v) { this.setAttribute('style', v); }
  get dataset() { return (this._ds ||= new Proxy({ e: this }, dataProxy)); }
  get innerHTML() { return h(GETH, this[ID], 0); }
  set innerHTML(v) { h(SETH, this[ID], 0, 0, v == null ? '' : String(v)); }
  get outerHTML() { return h(GETH, this[ID], 1); }
  set outerHTML(v) { this.replaceWith(frag(v, this.parentNode && this.parentNode._tag)); }
  get innerText() { return this.textContent; }
  set innerText(v) { this.textContent = v; }
  get nextElementSibling() { return this._sib(1, true); }
  get previousElementSibling() { return this._sib(-1, true); }
  matches(s) { const r = h(MATCH, this[ID], 0, 0, String(s)); if (r === null) throw err('SyntaxError', 'selektor tidak didukung: ' + s); return r === 1; }
  closest(s) { let n = this; while (n instanceof Element) { if (n.matches(s)) return n; n = n.parentNode; } return null; }
  insertAdjacentHTML(p, s) { const f = frag(s, /^(before|after)(begin|end)$/i.test(p) && /begin|end/i.test(p) ? this._tag : 'body'); this._adj(p, f); }
  insertAdjacentElement(p, e) { this._adj(p, e); return e; }
  insertAdjacentText(p, s) { this._adj(p, document.createTextNode(s)); }
  _adj(p, n) { p = p.toLowerCase(); if (p === 'beforebegin') this.before(n); else if (p === 'afterend') this.after(n); else if (p === 'afterbegin') this.prepend(n); else this.append(n); }
  getBoundingClientRect() { return rect(); }
  getClientRects() { return h(HIDDEN, this[ID]) === 1 ? [] : [rect()]; }
  // Tata letak tidak diketahui skrip; cukup bedakan tampil dan tersembunyi.
  get offsetWidth() { return this.getClientRects().length ? 100 : 0; }
  get offsetHeight() { return this.getClientRects().length ? 20 : 0; }
  get offsetParent() { return this.getClientRects().length ? document.body : null; }
  scrollIntoView() {} scrollTo() {} scrollBy() {} animate() { return { finished: Promise.resolve(), cancel() {}, play() {}, pause() {}, addEventListener() {} }; }
  attachShadow() { throw err('NotSupportedError', 'shadow DOM tidak didukung'); }
  setPointerCapture() {} releasePointerCapture() {} requestFullscreen() { return Promise.reject(err('NotSupportedError', 'tidak didukung')); }
}
for (const k of ['clientWidth', 'scrollWidth']) Object.defineProperty(Element.prototype, k, { get() { return this.offsetWidth; } });
for (const k of ['clientHeight', 'scrollHeight']) Object.defineProperty(Element.prototype, k, { get() { return this.offsetHeight; } });
for (const k of ['offsetTop', 'offsetLeft', 'clientTop', 'clientLeft', 'scrollTop', 'scrollLeft']) Object.defineProperty(Element.prototype, k, { get() { return 0; }, set() {} });
class HTMLElement extends Element {
  click() { click(this); }
  focus() { document._active = this; } blur() { if (document._active === this) document._active = null; }
}
// Atribut yang tercermin sebagai properti.
const str = (C, o) => { for (const k of Object.keys(o)) { const a = o[k] || k.toLowerCase(); Object.defineProperty(C.prototype, k, { get() { return this.getAttribute(a) || ''; }, set(v) { this.setAttribute(a, v); }, configurable: true }); } };
const bool = (C, l) => { for (const k of l) { const a = k.toLowerCase(); Object.defineProperty(C.prototype, k, { get() { return this.hasAttribute(a); }, set(v) { this.toggleAttribute(a, !!v); }, configurable: true }); } };
const url = (C, l) => { for (const k of l) Object.defineProperty(C.prototype, k, { get() { const v = this.getAttribute(k); return v === null ? '' : abs(v); }, set(v) { this.setAttribute(k, v); }, configurable: true }); };
str(HTMLElement, { id: '', title: '', lang: '', dir: '', name: '', type: '', rel: '', target: '', alt: '', placeholder: '', htmlFor: 'for', accessKey: '', role: '', slot: '', media: '', content: '', charset: '', srcset: '', autocomplete: '', method: '', enctype: '', label: '', min: '', max: '', step: '', pattern: '', width: '', height: '' });
bool(HTMLElement, ['hidden', 'disabled', 'required', 'readOnly', 'multiple', 'open', 'autofocus', 'async', 'defer', 'noModule', 'draggable']);
Object.defineProperty(HTMLElement.prototype, 'tabIndex', { get() { return +(this.getAttribute('tabindex') ?? -1); }, set(v) { this.setAttribute('tabindex', v); } });
for (const t of ON) {
  // onclick="..." di HTML dan el.onclick = fungsi.
  Object.defineProperty(HTMLElement.prototype, 'on' + t, {
    get() {
      const k = '_on' + t;
      if (this[k] !== undefined) return this[k];
      const code = this.getAttribute('on' + t);
      if (code === null) return null;
      try { this[k] = new Function('event', code); } catch (e) { report(e); this[k] = null; }
      return this[k];
    },
    set(f) { this['_on' + t] = typeof f === 'function' ? f : null; if (t === 'click' && f) h(LISTEN, this[ID]); },
    configurable: true,
  });
}

class HTMLAnchorElement extends HTMLElement { toString() { return this.href; } get text() { return this.textContent; } }
url(HTMLAnchorElement, ['href']);
for (const k of ['protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin']) Object.defineProperty(HTMLAnchorElement.prototype, k, { get() { try { return new URL(this.href)[k]; } catch { return ''; } } });
class HTMLImageElement extends HTMLElement { get complete() { return true; } get naturalWidth() { return 1; } get naturalHeight() { return 1; } decode() { return Promise.resolve(); } }
url(HTMLImageElement, ['src']);
class HTMLScriptElement extends HTMLElement { get text() { return this.textContent; } set text(v) { this.textContent = v; } }
url(HTMLScriptElement, ['src']);
class HTMLLinkElement extends HTMLElement {} url(HTMLLinkElement, ['href']);
class HTMLIFrameElement extends HTMLElement { get contentWindow() { return null; } get contentDocument() { return null; } } url(HTMLIFrameElement, ['src']);
class HTMLTemplateElement extends HTMLElement { get content() { return wrap(ids(h(KIDS, this[ID], 2))[0]) || document.createDocumentFragment(); } }
class HTMLCanvasElement extends HTMLElement { getContext() { return null; } toDataURL() { return 'data:,'; } }
class HTMLMediaElement extends HTMLElement { play() { return Promise.reject(err('NotSupportedError', 'media tidak didukung')); } pause() {} load() {} canPlayType() { return ''; } get paused() { return true; } }

const liveMix = {
  value: { get() { return h(GETV, this[ID]); }, set(v) { h(SETV, this[ID], 0, 0, v == null ? '' : String(v)); }, configurable: true },
  form: { get() { return this.closest('form'); }, configurable: true },
  validity: { get() { return { valid: this.checkValidity(), valueMissing: this.required && !this.value }; }, configurable: true },
  validationMessage: { get() { return ''; }, configurable: true },
  willValidate: { get() { return !this.disabled; }, configurable: true },
};
class FormControl extends HTMLElement {
  checkValidity() {
    const v = this.value, t = this.type;
    if (this.disabled) return true;
    if (this.required && (t === 'checkbox' || t === 'radio' ? !this.checked : v === '')) return false;
    if (v && t === 'email' && !/^\S+@\S+$/.test(v)) return false;
    const p = this.getAttribute('pattern');
    if (v && p) try { return new RegExp('^(?:' + p + ')$', 'u').test(v); } catch {}
    return true;
  }
  reportValidity() { return this.checkValidity(); } setCustomValidity() {} select() {} setSelectionRange() {}
  get labels() { return this.id ? query(document, 'label[for="' + this.id + '"]') : new NodeList(); }
}
Object.defineProperties(FormControl.prototype, liveMix);
class HTMLInputElement extends FormControl {
  get type() { return (this.getAttribute('type') || 'text').toLowerCase(); } set type(v) { this.setAttribute('type', v); }
  get checked() { return h(CHK, this[ID], -1) === 1; }
  set checked(v) { h(CHK, this[ID], v ? 1 : 0); }
  get defaultValue() { return this.getAttribute('value') || ''; } set defaultValue(v) { this.setAttribute('value', v); }
  get defaultChecked() { return this.hasAttribute('checked'); }
  get valueAsNumber() { return parseFloat(this.value); }
  get files() { return []; }
}
class HTMLTextAreaElement extends FormControl { get type() { return 'textarea'; } }
class HTMLButtonElement extends FormControl { get type() { return (this.getAttribute('type') || 'submit').toLowerCase(); } set type(v) { this.setAttribute('type', v); } get value() { return this.getAttribute('value') || ''; } set value(v) { this.setAttribute('value', v); } }
class HTMLSelectElement extends FormControl {
  get type() { return 'select-one'; }
  get options() { const o = query(this, 'option'); o.selectedIndex = this.selectedIndex; o.add = e => this.add(e); return o; }
  get length() { return this.options.length; }
  get selectedIndex() { return h(SEL, this[ID], -2); }
  set selectedIndex(i) { h(SEL, this[ID], i); }
  get selectedOptions() { const o = this.options[this.selectedIndex]; return o ? NodeList.of(o) : new NodeList(); }
  add(o, b) { this.insertBefore(o, b instanceof Node ? b : null); }
}
class HTMLOptionElement extends HTMLElement {
  get value() { return this.getAttribute('value') ?? this.text; } set value(v) { this.setAttribute('value', v); }
  get text() { return this.textContent.trim().replace(/\s+/g, ' '); } set text(v) { this.textContent = v; }
  get _sel() { return this.closest('select'); }
  get index() { const s = this._sel; return s ? s.options.indexOf(this) : 0; }
  get selected() { const s = this._sel; return s ? s.selectedIndex === this.index : this.hasAttribute('selected'); }
  set selected(v) { const s = this._sel; if (s && v) s.selectedIndex = this.index; }
}
class HTMLFormElement extends HTMLElement {
  get elements() { return query(this, 'input, select, textarea, button'); }
  get length() { return this.elements.length; }
  get action() { return abs(this.getAttribute('action') || ''); } set action(v) { this.setAttribute('action', v); }
  submit() { h(SUBMIT, this[ID], -1); }
  requestSubmit(b) { submit(this, b); }
  reset() { if (this.dispatchEvent(new Event('reset', { bubbles: true, cancelable: true }))) h(LIVE, this[ID]); }
  checkValidity() { return this.elements.every(e => e.checkValidity()); }
  reportValidity() { return this.checkValidity(); }
}
class HTMLTableElement extends HTMLElement { get rows() { return query(this, 'tr'); } get tBodies() { return query(this, 'tbody'); } }
class HTMLTableRowElement extends HTMLElement { get cells() { return this.children; } get rowIndex() { return this.closest('table').rows.indexOf(this); } insertCell() { return this.appendChild(document.createElement('td')); } }
class HTMLDivElement extends HTMLElement {} class HTMLSpanElement extends HTMLElement {} class HTMLBodyElement extends HTMLElement {} class HTMLHeadElement extends HTMLElement {} class HTMLHtmlElement extends HTMLElement {}
class HTMLParagraphElement extends HTMLElement {} class HTMLUListElement extends HTMLElement {} class HTMLLIElement extends HTMLElement {} class HTMLStyleElement extends HTMLElement {} class SVGElement extends HTMLElement {}
const KINDS = { a: HTMLAnchorElement, area: HTMLAnchorElement, img: HTMLImageElement, script: HTMLScriptElement, link: HTMLLinkElement, iframe: HTMLIFrameElement, template: HTMLTemplateElement, canvas: HTMLCanvasElement, video: HTMLMediaElement, audio: HTMLMediaElement, input: HTMLInputElement, textarea: HTMLTextAreaElement, button: HTMLButtonElement, select: HTMLSelectElement, option: HTMLOptionElement, form: HTMLFormElement, table: HTMLTableElement, tr: HTMLTableRowElement, div: HTMLDivElement, span: HTMLSpanElement, body: HTMLBodyElement, head: HTMLHeadElement, html: HTMLHtmlElement, p: HTMLParagraphElement, ul: HTMLUListElement, li: HTMLLIElement, style: HTMLStyleElement, svg: SVGElement };

const frag = (s, ctx) => wrap(h(FRAG, 0, 0, 0, String(s), ctx || 'body'));
class Document extends Node {
  get nodeType() { return 9; } get nodeName() { return '#document'; }
  get documentElement() { return query(this, 'html', true); }
  get head() { return query(this, 'head', true); }
  get body() { return query(this, 'body', true); }
  get title() { return h(TITLE).trim(); }
  set title(v) { h(TITLE, 1, 0, 0, String(v)); }
  get cookie() { return h(COOKIE) || ''; }
  set cookie(v) { h(SETCK, 0, 0, 0, String(v)); }
  get location() { return location; } set location(v) { location.href = v; }
  get URL() { return location.href; } get documentURI() { return location.href; } get domain() { return location.hostname; }
  get referrer() { return ''; } get characterSet() { return 'UTF-8'; } get charset() { return 'UTF-8'; } get compatMode() { return 'CSS1Compat'; } get contentType() { return 'text/html'; }
  get hidden() { return false; } get visibilityState() { return 'visible'; }
  get defaultView() { return G; } get activeElement() { return this._active || this.body; } hasFocus() { return true; }
  get scrollingElement() { return this.documentElement; } get currentScript() { return this._cur || null; }
  get forms() { return query(this, 'form'); } get links() { return query(this, 'a[href]'); } get images() { return query(this, 'img'); } get scripts() { return query(this, 'script'); } get styleSheets() { return []; }
  get fonts() { return { ready: Promise.resolve(), load: () => Promise.resolve([]), addEventListener() {} }; }
  getElementById(i) { return query(this, '[id="' + String(i).replace(/["\]]/g, '') + '"]', true); }
  getElementsByName(n) { return query(this, '[name="' + n + '"]'); }
  createElement(t) { const e = wrap(h(ELEM, 0, 0, 0, String(t).toLowerCase())); e._made = true; return e; }
  createElementNS(_, t) { return this.createElement(t); }
  createTextNode(s) { return wrap(h(TEXT, 0, 0, 0, String(s))); }
  createComment(s) { return wrap(h(COMMENT, 0, 0, 0, String(s))); }
  createDocumentFragment() { return frag('', 'body'); }
  createEvent(t) { return /mouse/i.test(t) ? new MouseEvent('') : /custom/i.test(t) ? new CustomEvent('') : new Event(''); }
  createAttribute(name) { return { name, value: '' }; }
  createRange() { return { createContextualFragment: s => frag(s, 'body'), selectNodeContents() {}, setStart() {}, setEnd() {}, collapse() {}, getBoundingClientRect: rect, getClientRects: () => [] }; }
  createTreeWalker(root, what = -1) {
    const all = []; const go = n => { for (const c of n.childNodes) { if (what & (1 << (c.nodeType - 1))) all.push(c); go(c); } }; go(root);
    let i = -1; return { root, currentNode: root, nextNode() { return ++i < all.length ? (this.currentNode = all[i]) : null; } };
  }
  importNode(n, d) { return n.cloneNode(d); } adoptNode(n) { n.remove(); return n; }
  write(...s) { h(WRITE, this._cur ? this._cur[ID] : -1, 0, 0, s.join('')); } writeln(...s) { this.write(...s, '\n'); }
  open() {} close() {} execCommand() { return false; } elementFromPoint() { return null; } getSelection() { return G.getSelection(); }
  get implementation() { return { hasFeature: () => true, createHTMLDocument: () => detached() }; }
}
// Dokumen terpisah: cukup untuk pustaka yang mengurai HTML di luar halaman.
function detached(s = '') {
  const f = frag('<div></div>', 'body'), body = f.firstChild; body.innerHTML = s;
  const d = Object.create(Document.prototype); d[ID] = f[ID];
  Object.defineProperties(d, { body: { value: body }, head: { value: document.createElement('head') }, documentElement: { value: body } });
  return d;
}
for (const C of [Element, Document, DocumentFragment]) { def(C.prototype, parentMix); Object.defineProperties(C.prototype, parentGet); }
const document = Object.create(Document.prototype);
document[ID] = 0; document.readyState = 'loading';
cache.set(0, document);

// ---------- Alamat ----------
const PARTS = ['href', 'protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin', 'username', 'password'];
const parse = (u, base) => { const s = h(URLP, 0, 0, 0, String(u), base === undefined ? null : String(base)); if (s === null) return null; const p = s.split('\n'), o = {}; PARTS.forEach((k, i) => (o[k] = p[i])); return o; };
const abs = u => { const p = parse(u, location.href); return p ? p.href : String(u); };
class URLSearchParams {
  constructor(i = '') {
    this._l = [];
    if (typeof i === 'string') { for (const p of i.replace(/^\?/, '').split('&')) if (p) { const [k, ...v] = p.split('='); const d = s => { s = s.replace(/\+/g, ' '); try { return decodeURIComponent(s); } catch { return s; } }; this._l.push([d(k), d(v.join('='))]); } }
    else for (const [k, v] of i[Symbol.iterator] ? i : Object.entries(i)) this._l.push([String(k), String(v)]);
  }
  _c() { if (this._u) this._u(this.toString()); }
  get(k) { const e = this._l.find(p => p[0] === k); return e ? e[1] : null; }
  getAll(k) { return this._l.filter(p => p[0] === k).map(p => p[1]); }
  has(k) { return this._l.some(p => p[0] === k); }
  append(k, v) { this._l.push([String(k), String(v)]); this._c(); }
  delete(k) { this._l = this._l.filter(p => p[0] !== k); this._c(); }
  set(k, v) { const i = this._l.findIndex(p => p[0] === k); if (i < 0) this.append(k, v); else { this._l = this._l.filter((p, j) => p[0] !== k || j === i); this._l[i][1] = String(v); this._c(); } }
  sort() { this._l.sort((a, b) => (a[0] < b[0] ? -1 : 1)); this._c(); }
  forEach(f, t) { for (const [k, v] of this._l) f.call(t, v, k, this); }
  keys() { return this._l.map(p => p[0]).values(); } values() { return this._l.map(p => p[1]).values(); } entries() { return this._l.map(p => [...p]).values(); }
  [Symbol.iterator]() { return this.entries(); }
  get size() { return this._l.length; }
  toString() { const e = s => encodeURIComponent(s).replace(/%20/g, '+').replace(/[!'()~]/g, c => '%' + c.charCodeAt(0).toString(16).toUpperCase()); return this._l.map(([k, v]) => e(k) + '=' + e(v)).join('&'); }
}
class URL {
  constructor(u, base) { const p = parse(u, base); if (!p) throw new TypeError('URL tidak valid: ' + u); Object.defineProperty(this, '_p', { value: p, writable: true }); }
  static canParse(u, b) { return !!parse(u, b); } static createObjectURL() { return 'blob:tidak-didukung'; } static revokeObjectURL() {}
  _set(s) { const p = parse(s); if (p) this._p = p; }
  get searchParams() { const s = new URLSearchParams(this._p.search); s._u = q => { this.search = q; }; return s; }
  toString() { return this._p.href; } toJSON() { return this._p.href; }
}
for (const k of PARTS) Object.defineProperty(URL.prototype, k, {
  get() { return this._p[k]; },
  set(v) {
    const p = this._p; v = String(v);
    if (k === 'href') return this._set(v);
    const q = { ...p, [k]: v };
    if (k === 'search') q.search = v && v[0] !== '?' ? '?' + v : v;
    if (k === 'hash') q.hash = v && v[0] !== '#' ? '#' + v : v;
    if (k === 'hostname' || k === 'port') q.host = q.hostname + (q.port ? ':' + q.port : '');
    if (k !== 'origin') this._set(q.protocol + '//' + q.host + q.pathname + q.search + q.hash);
  },
});
let here = parse('', '');
const go = (u, rep) => { const p = parse(u, here.href); if (!p) throw err('SyntaxError', 'alamat tidak valid'); if (/^javascript:/i.test(p.href)) return; if (p.hash !== here.hash && p.href.split('#')[0] === here.href.split('#')[0]) { const e = new Event('hashchange'); e.oldURL = here.href; e.newURL = p.href; here = p; later('timeout', () => G.dispatchEvent(e), 0, []); } h(NAV, rep ? 1 : 0, 0, 0, p.href); };
const location = { assign(u) { go(u); }, replace(u) { go(u, true); }, reload() { h(NAV, 2, 0, 0, here.href); }, toString() { return here.href; }, ancestorOrigins: [] };
for (const k of PARTS.slice(0, 9)) Object.defineProperty(location, k, { enumerable: true, get() { return here[k]; }, set(v) { if (k === 'href') return go(v); const u = new URL(here.href); u[k] = v; go(u.href); } });
const history = { length: 1, state: null, scrollRestoration: 'auto', back() {}, forward() {}, go() {}, pushState(s, _, u) { this.state = s; if (u != null) { const p = parse(u, here.href); if (p && p.origin === here.origin) here = p; } }, replaceState(s, t, u) { this.pushState(s, t, u); } };

// ---------- Pewaktu ----------
const t0 = Date.now();
function now() { return Date.now() - t0; }
let timers = [], tid = 0, quota;
const refill = () => { quota = { timeout: 300, interval: 10, frame: 30 }; };
refill();
function later(kind, fn, ms, args, every) {
  if (typeof fn !== 'function') { const code = String(fn); fn = () => (0, eval)(code); }
  timers.push({ id: ++tid, at: now() + ms, fn, args, every, kind });
  return tid;
}
const cancel = id => { timers = timers.filter(t => t.id !== id); };
def(G, {
  setTimeout: (f, ms = 0, ...a) => later('timeout', f, Math.max(0, +ms || 0), a),
  setInterval: (f, ms = 0, ...a) => { ms = Math.max(1000, +ms || 0); return later('interval', f, ms, a, ms); },
  requestAnimationFrame: f => later('frame', () => f(now()), 100, []),
  requestIdleCallback: f => later('timeout', () => f({ didTimeout: false, timeRemaining: () => 10 }), 50, []),
  clearTimeout: cancel, clearInterval: cancel, cancelAnimationFrame: cancel, cancelIdleCallback: cancel,
  queueMicrotask: f => { Promise.resolve().then(() => safe(f)); },
});

// ---------- Jaringan ----------
const waits = new Map(); let fid = 0;
class Headers {
  constructor(i) { this._m = new Map(); if (i) for (const [k, v] of i instanceof Headers ? i._m : i[Symbol.iterator] ? i : Object.entries(i)) this.append(k, v); }
  get(k) { return this._m.get(k.toLowerCase()) ?? null; } has(k) { return this._m.has(k.toLowerCase()); } set(k, v) { this._m.set(k.toLowerCase(), String(v)); }
  append(k, v) { k = k.toLowerCase(); this._m.set(k, this._m.has(k) ? this._m.get(k) + ', ' + v : String(v)); } delete(k) { this._m.delete(k.toLowerCase()); }
  forEach(f) { this._m.forEach((v, k) => f(v, k, this)); } entries() { return this._m.entries(); } keys() { return this._m.keys(); } [Symbol.iterator]() { return this._m[Symbol.iterator](); }
}
class FormData {
  constructor(f, b) {
    this._l = [];
    if (f) for (const e of f.elements) {
      if (!e.name || e.disabled || e._tag === 'button' && e !== b || /^(submit|button|reset|image|file)$/.test(e.type) && e !== b || /^(checkbox|radio)$/.test(e.type) && !e.checked) continue;
      this._l.push([e.name, e.type === 'checkbox' || e.type === 'radio' ? e.value || 'on' : e.value]);
    }
  }
}
for (const k of ['get', 'getAll', 'has', 'append', 'delete', 'set', 'forEach', 'keys', 'values', 'entries', '_c']) def(FormData.prototype, { [k]: URLSearchParams.prototype[k] });
FormData.prototype[Symbol.iterator] = FormData.prototype.entries;
class Response {
  constructor(b = '', o = {}) { this._b = b == null ? '' : String(b); this.status = o.status ?? 200; this.ok = this.status >= 200 && this.status < 300; this.statusText = o.statusText || ''; this.headers = new Headers(o.headers); this.url = o.url || ''; this.type = 'basic'; this.redirected = false; this.bodyUsed = false; this.body = null; }
  text() { this.bodyUsed = true; return Promise.resolve(this._b); }
  json() { return this.text().then(JSON.parse); }
  arrayBuffer() { return this.text().then(t => new TextEncoder().encode(t).buffer); }
  clone() { return new Response(this._b, this); }
}
class Request { constructor(u, o = {}) { this.url = abs(u && u.url || u); Object.assign(this, { method: 'GET' }, o); this.headers = new Headers(o.headers); } }
const encBody = (b, hd) => {
  if (b == null) return null;
  if (b instanceof FormData || b instanceof URLSearchParams) { if (!hd.has('content-type')) hd.set('content-type', 'application/x-www-form-urlencoded;charset=UTF-8'); return URLSearchParams.prototype.toString.call(b); }
  if (!hd.has('content-type')) hd.set('content-type', 'text/plain;charset=UTF-8');
  return String(b);
};
function send(u, o) {
  return new Promise((ok, no) => {
    const hd = new Headers(o.headers), body = encBody(o.body, hd), id = ++fid;
    waits.set(id, { ok, no });
    h(FETCH, id, o.credentials === 'include' ? 1 : o.credentials === 'omit' ? 2 : 0, 0, [String(o.method || 'GET').toUpperCase(), abs(u), ...[...hd].map(([k, v]) => k + ': ' + v)].join('\n'), body);
    if (o.signal) o.signal.addEventListener('abort', () => { if (waits.delete(id)) no(err('AbortError', 'dibatalkan')); });
  });
}
def(G, { fetch: (u, o = {}) => (u instanceof Request ? send(u.url, { ...u, ...o }) : send(u, o)) });
class XMLHttpRequest extends EventTarget {
  constructor() { super(); this.readyState = 0; this.status = 0; this.statusText = ''; this.responseText = ''; this.responseType = ''; this.response = null; this.responseURL = ''; this.withCredentials = false; this.upload = new EventTarget(); this._h = new Headers(); }
  open(m, u, a = true) { this._m = m; this._u = u; this._async = a; this._st(1); }
  setRequestHeader(k, v) { this._h.append(k, v); }
  getResponseHeader(k) { return this._r ? this._r.headers.get(k) : null; }
  getAllResponseHeaders() { return this._r ? [...this._r.headers].map(([k, v]) => k + ': ' + v).join('\r\n') : ''; }
  overrideMimeType() {}
  _st(n) { this.readyState = n; this.dispatchEvent(new Event('readystatechange')); }
  send(b) {
    if (!this._async) throw err('InvalidAccessError', 'permintaan sinkron tidak didukung');
    const my = (this._t = {}), end = t => { if (this._t === my) { this.dispatchEvent(new Event(t)); this.dispatchEvent(new Event('loadend')); } };
    send(this._u, { method: this._m, headers: this._h, body: b, credentials: this.withCredentials ? 'include' : undefined }).then(r => {
      if (this._t !== my) return;
      this._r = r; this.status = r.status; this.statusText = r.statusText; this.responseText = r._b; this.responseURL = r.url;
      try { this.response = this.responseType === 'json' ? JSON.parse(r._b) : r._b; } catch { this.response = null; }
      this._st(2); this._st(3); this._st(4); end('load');
    }, () => { if (this._t === my) { this._st(4); end('error'); } });
  }
  abort() { this._t = null; }
}
Object.assign(XMLHttpRequest, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 }); def(XMLHttpRequest.prototype, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 });
class AbortSignal extends EventTarget { constructor() { super(); this.aborted = false; } throwIfAborted() { if (this.aborted) throw err('AbortError', 'dibatalkan'); } }
class AbortController { constructor() { this.signal = new AbortSignal(); } abort(r) { if (!this.signal.aborted) { this.signal.aborted = true; this.signal.reason = r; this.signal.dispatchEvent(new Event('abort')); } } }

// ---------- Lain-lain ----------
class Storage {
  constructor() { def(this, { _m: new Map() }); }
  getItem(k) { return this._m.get(String(k)) ?? null; } setItem(k, v) { v = String(v); if (this._m.size > 500 || v.length > 200000) throw err('QuotaExceededError', 'penyimpanan penuh'); this._m.set(String(k), v); }
  removeItem(k) { this._m.delete(String(k)); } clear() { this._m.clear(); } key(i) { return [...this._m.keys()][i] ?? null; } get length() { return this._m.size; }
}
const store = () => new Proxy(new Storage(), { get(t, k) { return typeof k === 'symbol' || k in t ? (typeof t[k] === 'function' ? t[k].bind(t) : t[k]) : t.getItem(k) ?? undefined; }, set(t, k, v) { t.setItem(k, v); return true; }, deleteProperty(t, k) { t.removeItem(k); return true; } });
class TextEncoder { get encoding() { return 'utf-8'; } encode(s = '') { const b = unescape(encodeURIComponent(s)), a = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) a[i] = b.charCodeAt(i); return a; } }
class TextDecoder { get encoding() { return 'utf-8'; } decode(a) { if (!a) return ''; a = new Uint8Array(a.buffer || a); let s = ''; for (const c of a) s += String.fromCharCode(c); try { return decodeURIComponent(escape(s)); } catch { return s; } } }
class Obs { constructor(f) { this._f = f; } observe() {} unobserve() {} disconnect() {} takeRecords() { return []; } }
// Semua elemen dianggap terlihat, supaya konten yang dimuat saat digulir langsung diambil.
class IntersectionObserver extends Obs { observe(target) { later('timeout', () => this._f([{ target, isIntersecting: true, intersectionRatio: 1, boundingClientRect: rect(), intersectionRect: rect(), time: now() }], this), 0, []); } }
class MutationObserver extends Obs {} class ResizeObserver extends Obs {} class PerformanceObserver extends Obs {}
const W = 800, H = 600;
const media = q => { let ok = !/print|prefers-(color-scheme:\s*dark|reduced-motion:\s*no)/.test(q); q.replace(/\((min|max)-width:\s*([\d.]+)(px|em|rem)\)/g, (_, m, n, u) => { n *= u === 'px' ? 1 : 16; ok &&= m === 'min' ? W >= n : W <= n; }); return ok; };
const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
const log = lv => (...a) => h(LOG, 0, 0, 0, lv + a.map(x => { try { return typeof x === 'object' && x && !(x instanceof Error) ? JSON.stringify(x) : String(x); } catch { return '[objek]'; } }).join(' '));
const noop = () => {};
const navigator = { userAgent: 'Mozilla/5.0 (X11; Linux armv6l) rbrowse', appName: 'Netscape', appVersion: '5.0', platform: 'Linux armv6l', vendor: '', product: 'Gecko', language: 'id', languages: ['id', 'en'], onLine: true, cookieEnabled: true, hardwareConcurrency: 1, maxTouchPoints: 0, doNotTrack: '1', plugins: [], mimeTypes: [], javaEnabled: () => false, sendBeacon: () => true };
def(G, {
  window: G, self: G, top: G, parent: G, frames: G, document, location, history, navigator, name: '', closed: false, opener: null, frameElement: null, origin: here.origin, isSecureContext: here.protocol === 'https:',
  screen: { width: W, height: H, availWidth: W, availHeight: H, colorDepth: 16, pixelDepth: 16, orientation: { type: 'landscape-primary', addEventListener: noop } },
  innerWidth: W, innerHeight: H, outerWidth: W, outerHeight: H, devicePixelRatio: 1, scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0, screenX: 0, screenY: 0,
  localStorage: store(), sessionStorage: store(), console: { log: log(''), info: log(''), debug: log(''), warn: log('peringatan: '), error: log('galat: '), trace: noop, table: noop, group: noop, groupEnd: noop, groupCollapsed: noop, time: noop, timeEnd: noop, assert: noop, dir: noop, count: noop },
  performance: { now, timeOrigin: t0, timing: { navigationStart: t0 }, mark: noop, measure: noop, clearMarks: noop, clearMeasures: noop, getEntriesByType: () => [], getEntriesByName: () => [] },
  crypto: { getRandomValues(a) { const b = new Uint8Array(a.buffer, a.byteOffset, a.byteLength), s = h(RAND, b.length); for (let i = 0; i < b.length; i++) b[i] = parseInt(s.substr(i * 2, 2), 16); return a; }, randomUUID() { const b = this.getRandomValues(new Uint8Array(16)); b[6] = (b[6] & 15) | 64; b[8] = (b[8] & 63) | 128; return [...b].map((x, i) => ([4, 6, 8, 10].includes(i) ? '-' : '') + x.toString(16).padStart(2, '0')).join(''); } },
  alert: m => h(LOG, 1, 0, 0, String(m ?? '')), confirm: () => false, prompt: () => null, print: noop, open: u => { if (u) go(u); return null; }, close: noop, focus: noop, blur: noop, stop: noop, postMessage: noop, scroll: noop, scrollTo: noop, scrollBy: noop,
  getSelection: () => ({ rangeCount: 0, isCollapsed: true, toString: () => '', removeAllRanges: noop, addRange: noop, getRangeAt: () => null }),
  matchMedia: q => ({ media: q, matches: media(q), addListener: noop, removeListener: noop, addEventListener: noop, removeEventListener: noop }),
  getComputedStyle: el => new Proxy({}, { get(_, k) {
    const get = n => { const v = el.style.getPropertyValue(n); if (n === 'display') return h(HIDDEN, el[ID]) === 1 ? 'none' : v && v !== 'none' ? v : h(BLOCK, el[ID]) === 1 ? 'block' : 'inline'; return v || { visibility: 'visible', opacity: '1', position: 'static', overflow: 'visible', float: 'none', 'transition-duration': '0s', 'animation-name': 'none' }[n] || ''; };
    return k === 'getPropertyValue' ? get : typeof k === 'string' ? get(cssName(k)) : undefined;
  } }),
  atob(s) { s = String(s).replace(/[\s=]/g, ''); let o = '', b = 0, n = 0; for (const c of s) { const i = B64.indexOf(c); if (i < 0) throw err('InvalidCharacterError', 'base64 tidak valid'); b = (b << 6) | i; n += 6; if (n >= 8) { n -= 8; o += String.fromCharCode((b >> n) & 255); } } return o; },
  btoa(s) { s = String(s); let o = ''; for (let i = 0; i < s.length; i += 3) { const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2); if (a > 255 || b > 255 || c > 255) throw err('InvalidCharacterError', 'karakter di luar Latin-1'); const n = (a << 16) | ((b || 0) << 8) | (c || 0); o += B64[n >> 18] + B64[(n >> 12) & 63] + (i + 1 < s.length ? B64[(n >> 6) & 63] : '=') + (i + 2 < s.length ? B64[n & 63] : '='); } return o; },
  structuredClone: x => JSON.parse(JSON.stringify(x)),
  customElements: { define: noop, get: noop, whenDefined: () => new Promise(noop), upgrade: noop },
  CSS: { supports: () => false, escape: s => String(s).replace(/[^\w-]/g, c => '\\' + c) },
  Image: function (w, hh) { const e = document.createElement('img'); if (w) e.width = w; if (hh) e.height = hh; return e; },
  Option: function (t = '', v, _, s) { const e = document.createElement('option'); e.textContent = t; if (v !== undefined) e.value = v; if (s) e.setAttribute('selected', ''); return e; },
  DOMParser: class { parseFromString(s) { return detached(s); } }, XMLSerializer: class { serializeToString(n) { return n.outerHTML; } },
  Event, CustomEvent, UIEvent, MouseEvent, KeyboardEvent, InputEvent, FocusEvent, SubmitEvent, PointerEvent: MouseEvent, EventTarget, Node, CharacterData, Text, Comment, Element, HTMLElement, Document, HTMLDocument: Document, DocumentFragment, DOMTokenList, NodeList, HTMLCollection: NodeList,
  HTMLAnchorElement, HTMLImageElement, HTMLScriptElement, HTMLLinkElement, HTMLIFrameElement, HTMLTemplateElement, HTMLCanvasElement, HTMLMediaElement, HTMLInputElement, HTMLTextAreaElement, HTMLButtonElement, HTMLSelectElement, HTMLOptionElement, HTMLFormElement, HTMLTableElement, HTMLTableRowElement, HTMLDivElement, HTMLSpanElement, HTMLBodyElement, HTMLHeadElement, HTMLHtmlElement, HTMLParagraphElement, HTMLUListElement, HTMLLIElement, HTMLStyleElement, SVGElement,
  URL, URLSearchParams, Headers, FormData, Response, Request, XMLHttpRequest, AbortController, AbortSignal, Storage, TextEncoder, TextDecoder, IntersectionObserver, MutationObserver, ResizeObserver, PerformanceObserver, DOMException: Error, NodeFilter: { SHOW_ALL: -1, SHOW_ELEMENT: 1, SHOW_TEXT: 4, SHOW_COMMENT: 128 },
});
// Intl seadanya: QuickJS tidak membawa data bahasa. Angka dan tanggal memakai kebiasaan Indonesia.
const num = (n, o = {}) => { const d = o.minimumFractionDigits ?? (o.style === 'currency' ? 0 : 0), m = Math.max(d, o.maximumFractionDigits ?? (o.style === 'percent' || o.style === 'currency' ? 0 : 3)); if (o.style === 'percent') n *= 100; let [a, b = ''] = Math.abs(n).toFixed(m).split('.'); while (b.length > d && b.endsWith('0')) b = b.slice(0, -1); a = o.useGrouping === false ? a : a.replace(/\B(?=(\d{3})+$)/g, '.'); const s = (n < 0 ? '-' : '') + a + (b && ',' + b); return o.style === 'percent' ? s + '%' : o.style === 'currency' ? (o.currency === 'IDR' ? 'Rp' : o.currency) + ' ' + s : s; };
const two = n => String(n).padStart(2, '0');
const date = (d, o = {}) => { d = d === undefined ? new Date() : new Date(d); const t = o.hour || o.minute || o.timeStyle, D = !t || o.day || o.month || o.year || o.dateStyle; return [D && d.getDate() + '/' + (d.getMonth() + 1) + '/' + d.getFullYear(), t && two(d.getHours()) + '.' + two(d.getMinutes())].filter(Boolean).join(' '); };
const intl = (f, x = {}) => class { constructor(_, o = {}) { this._o = o; this.format = (...a) => f(...a, this._o); } resolvedOptions() { return { locale: 'id', timeZone: 'UTC', numberingSystem: 'latn', calendar: 'gregory', ...this._o }; } formatToParts(v) { return [{ type: 'literal', value: this.format(v) }]; } static supportedLocalesOf() { return ['id']; } static { def(this.prototype, x); } };
def(G, { Intl: { NumberFormat: intl((n, o) => num(+n, o)), DateTimeFormat: intl((d, o) => date(d, o)), RelativeTimeFormat: intl((n, u) => Math.abs(n) + ' ' + u + (n < 0 ? ' lalu' : ' lagi')), ListFormat: intl(l => [...l].join(', ')), PluralRules: intl(String, { select: () => 'other' }), Collator: intl(String, { compare: (a, b) => (a < b ? -1 : a > b ? 1 : 0) }) } });
def(Number.prototype, { toLocaleString(_, o) { return num(+this, o); } });
def(Date.prototype, { toLocaleDateString(_, o) { return date(this, o); }, toLocaleTimeString() { return date(this, { hour: 1 }); } });

// Nama yang hanya dipakai pustaka untuk `instanceof`.
for (const k of ['Window', 'ShadowRoot', 'Range', 'Selection', 'Blob', 'File', 'FileList', 'NamedNodeMap', 'CSSStyleDeclaration', 'CSSStyleSheet', 'History', 'Location', 'Navigator', 'DataTransfer', 'XPathResult']) def(G, { [k]: class {} });
for (const k of ['Label', 'FieldSet', 'OList', 'Heading', 'TableCell', 'TableSection', 'Details', 'Dialog', 'Video', 'Audio', 'Picture', 'Source', 'Meta', 'Title', 'Pre', 'Quote', 'HR', 'BR', 'Unknown', 'Slot', 'Progress', 'Meter', 'Output', 'DataList', 'OptGroup', 'Legend', 'Embed', 'Object']) def(G, { ['HTML' + k + 'Element']: class extends HTMLElement {} });
for (const k of ['addEventListener', 'removeEventListener', 'dispatchEvent']) def(G, { [k]: EventTarget.prototype[k] });
G[ID] = 0;

// ---------- Tindakan bawaan ----------
const fire = (el, C, t, o = {}) => el.dispatchEvent(new C(t, { bubbles: true, cancelable: true, ...o }));
function submit(form, btn) { if (fire(form, SubmitEvent, 'submit', { submitter: btn })) h(SUBMIT, form[ID], btn ? btn[ID] : -1); }
// Klik lengkap. `native` = berasal dari pengguna, jadi kotak centang sudah diubah antarmuka.
function click(el, native) {
  const box = el._tag === 'input' && (el.type === 'checkbox' || el.type === 'radio');
  if (el.disabled && el instanceof FormControl) return;
  const old = box && el.checked;
  if (box && !native) el.checked = el.type === 'radio' || !old;
  if (!fire(el, MouseEvent, 'click')) { if (box && !native) el.checked = old; return; }
  if (box) { if (native || el.checked !== old) { fire(el, Event, 'input'); fire(el, Event, 'change'); } return; }
  for (let n = el; n instanceof Element; n = n.parentNode) {
    if (n._tag === 'a' && n.hasAttribute('href')) {
      const u = n.getAttribute('href').trim();
      if (/^javascript:/i.test(u)) { let c = u.slice(11); try { c = decodeURIComponent(c); } catch {} try { (0, eval)(c); } catch (e) { report(e); } } else if (u !== '#') go(u);
      return;
    }
    if ((n._tag === 'button' || n._tag === 'input') && n.type === 'submit') { const f = n.form; if (f) submit(f, n); return; }
    if (n._tag === 'button' && n.type === 'reset') { const f = n.form; if (f) f.reset(); return; }
    if (n._tag === 'summary') { const d = n.parentNode; if (d && d._tag === 'details') { d.open = !d.open; d.dispatchEvent(new Event('toggle')); } return; }
    if (n._tag === 'label') { const t = n.htmlFor ? document.getElementById(n.htmlFor) : n.querySelector('input, select, textarea'); if (t && t !== el) click(t); return; }
  }
}
function runScript(s) { s._ran = true; if (s.type && !/javascript|ecmascript|^text\/js$/i.test(s.type)) return; if (s.hasAttribute('src')) h(SCRIPT, s[ID], 0, 0, s.src); else { document._cur = s; try { (0, eval)(s.textContent); } catch (e) { report(e); } document._cur = null; } }

// Pintu masuk dari Rust.
def(G, {
  __rb: Object.freeze({
    cur(id) { document._cur = id < 0 ? null : wrap(id); if (id >= 0) document._cur._ran = true; },
    done(id, ok) { const s = wrap(id); s.dispatchEvent(new Event(ok ? 'load' : 'error')); },
    ready() {
      document.readyState = 'interactive'; document.dispatchEvent(new Event('readystatechange')); document.dispatchEvent(new Event('DOMContentLoaded', { bubbles: true }));
      document.readyState = 'complete'; document.dispatchEvent(new Event('readystatechange'));
      const b = document.body, f = b && b.onload; if (f) safe(f, G, [new Event('load')]);
      G.dispatchEvent(new Event('load')); G.dispatchEvent(new Event('pageshow'));
    },
    ev(kind, id, key) {
      refill();
      const el = wrap(id);
      if (!el) return;
      if (kind === 'click') { document._active = el; for (const t of ['pointerdown', 'mousedown', 'pointerup', 'mouseup']) fire(el, MouseEvent, t); click(el, true); }
      else if (kind === 'input') { fire(el, KeyboardEvent, 'keydown', { key }); fire(el, InputEvent, 'input'); fire(el, KeyboardEvent, 'keyup', { key }); }
      else if (kind === 'change') { fire(el, Event, 'input'); fire(el, Event, 'change'); }
      else if (kind === 'blur') { fire(el, Event, 'change'); el.dispatchEvent(new FocusEvent('blur')); fire(el, FocusEvent, 'focusout'); }
      else if (kind === 'focus') { document._active = el; el.dispatchEvent(new FocusEvent('focus')); fire(el, FocusEvent, 'focusin'); }
      else if (kind === 'enter') {
        const e = new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', keyCode: 13, bubbles: true, cancelable: true });
        if (!el.dispatchEvent(e)) return;
        fire(el, KeyboardEvent, 'keypress', { key: 'Enter', keyCode: 13 }); fire(el, KeyboardEvent, 'keyup', { key: 'Enter', keyCode: 13 });
        fire(el, Event, 'change');
        const f = el.form; if (f) { const b = f.elements.find(x => x.type === 'submit' && !x.disabled); if (b) click(b); else submit(f, null); }
      }
    },
    net(id, status, u, hd, body) {
      const w = waits.get(id); waits.delete(id);
      if (!w) return;
      if (status < 0) w.no(new TypeError('Gagal mengambil: ' + body));
      else w.ok(new Response(body, { status, url: u, headers: hd.split('\n').filter(Boolean).map(l => { const i = l.indexOf(':'); return [l.slice(0, i), l.slice(i + 1).trim()]; }) }));
    },
    // Milidetik ke pewaktu berikutnya, atau -1.
    next() { return timers.length ? Math.max(0, Math.min(...timers.map(t => t.at)) - now()) : -1; },
    tick() {
      const n = now(), due = timers.filter(t => t.at <= n).sort((a, b) => a.at - b.at || a.id - b.id).slice(0, 50);
      for (const t of due) {
        if (!timers.includes(t)) continue;
        if (quota[t.kind]-- <= 0) { cancel(t.id); continue; }
        if (t.every) t.at = now() + t.every; else cancel(t.id);
        safe(t.fn, G, t.args);
      }
    },
  }),
});
})(globalThis);
