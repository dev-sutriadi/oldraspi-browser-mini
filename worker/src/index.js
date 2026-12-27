// rbrowse-proxy: Cloudflare Worker yang mengambil halaman web untuk rbrowse (Raspberry Pi 1),
// membuang JavaScript dan elemen berat, memperbaiki gambar lazy-load, dan (opsional) memperkecil gambar
// atau menjalankan JavaScript lewat Browser Run.
//
// /mini mengirim RBML Lite v1 tanpa Browser Run, cukup ACCESS_KEY.
// Keamanan:
// - Setiap permintaan wajib membawa kunci akses (header X-Key atau ?key=) yang sama dengan secret ACCESS_KEY.
//   Tanpa ACCESS_KEY, Worker menolak semua permintaan (tidak pernah menjadi proxy terbuka).
// - Hanya http/https ke port 80/443/8080/8443; nama localhost, .local, .internal, alamat IP privat,
//   loopback, link-local, dan IPv6 lokal ditolak, termasuk di setiap pengalihan (redirect).

const MAX_REDIRECTS = 8;
const MAX_POST = 1 << 20;
const ALLOWED_PORTS = new Set(["", "80", "443", "8080", "8443"]);
const DEFAULT_UA = "Mozilla/5.0 (X11; Linux armv6l) rbrowse-proxy/0.1";

export default {
  async fetch(request, env) {
    const u = new URL(request.url);
    if (u.pathname === "/" || u.pathname === "/favicon.ico") {
      return new Response("rbrowse-proxy aktif. Mini RBML Lite v1 tersedia. Pakai dari rbrowse dengan kunci akses.\n", {
        headers: { "content-type": "text/plain; charset=utf-8" },
      });
    }
    if (!env.ACCESS_KEY) {
      return perr(503, "ACCESS_KEY belum diset di Worker. Jalankan: npx wrangler secret put ACCESS_KEY");
    }
    const key = request.headers.get("x-key") || u.searchParams.get("key") || "";
    if (!(await sameSecret(key, env.ACCESS_KEY))) {
      return perr(401, "Kunci akses salah atau kosong. Samakan isian 'Kunci akses' di Pengaturan rbrowse dengan ACCESS_KEY Worker.");
    }
    try {
      switch (u.pathname) {
        case "/mini":
        case "/fetch":
          return await handleFetch(request, env, u, false);
        case "/view":
          return await handleFetch(request, env, u, true);
        case "/img":
          return await handleImg(request, env, u);
        default:
          return perr(404, "Jalur tidak dikenal");
      }
    } catch (e) {
      return perr(502, "Gagal mengambil halaman: " + (e && e.message ? e.message : String(e)));
    }
  },
};

function perr(status, msg) {
  return new Response(msg, {
    status,
    headers: { "content-type": "text/plain; charset=utf-8", "x-proxy-error": String(status), "cache-control": "no-store" },
  });
}

async function sameSecret(a, b) {
  const enc = new TextEncoder();
  const [ha, hb] = await Promise.all([
    crypto.subtle.digest("SHA-256", enc.encode(a)),
    crypto.subtle.digest("SHA-256", enc.encode(b)),
  ]);
  return crypto.subtle.timingSafeEqual(ha, hb);
}

// ---------- Anti-SSRF ----------

function ipv4Private(h) {
  const m = h.match(/^(\d+)\.(\d+)\.(\d+)\.(\d+)$/);
  if (!m) return null;
  const [a, b] = [Number(m[1]), Number(m[2])];
  return (
    a === 0 || a === 10 || a === 127 || a >= 224 ||
    (a === 100 && b >= 64 && b <= 127) ||
    (a === 169 && b === 254) ||
    (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && b === 168) ||
    (a === 192 && b === 0) ||
    (a === 198 && (b === 18 || b === 19))
  );
}

export function checkTarget(raw, env) {
  let t;
  try {
    t = new URL(raw);
  } catch {
    return [null, "Alamat tidak valid"];
  }
  if (t.protocol !== "http:" && t.protocol !== "https:") return [null, "Hanya http dan https yang diizinkan"];
  if (t.username || t.password) return [null, "Alamat dengan nama pengguna/kata sandi ditolak"];
  if (!ALLOWED_PORTS.has(t.port)) return [null, "Port " + t.port + " tidak diizinkan"];
  const h = t.hostname.toLowerCase().replace(/\.$/, "");
  if (env && env.ALLOW_PRIVATE_FOR_TESTING === "1") return [t, null];
  if (h.startsWith("[")) {
    // IPv6 literal: hanya alamat global unicast (2000::/3) yang bukan pemetaan IPv4/NAT64.
    const v6 = h.slice(1, -1);
    if (!/^[23][0-9a-f]{0,3}:/.test(v6) || v6.startsWith("2002:") || v6.startsWith("2001:db8") || v6.includes(".")) {
      return [null, "Alamat IPv6 lokal/khusus ditolak"];
    }
    return [t, null];
  }
  const priv = ipv4Private(h);
  if (priv === true) return [null, "Alamat IP privat/lokal ditolak"];
  if (priv === null) {
    if (!h.includes(".") || h === "localhost" || /\.(localhost|local|internal|lan|home\.arpa|intranet|corp)$/.test(h)) {
      return [null, "Nama host lokal ditolak"];
    }
  }
  return [t, null];
}

// ---------- Pengambilan dengan pengalihan manual ----------

async function upstream(request, env, target, init, cookies) {
  let url = target;
  let method = init.method;
  let body = init.body;
  for (let i = 0; i <= MAX_REDIRECTS; i++) {
    const headers = new Headers({
      "user-agent": init.ua || DEFAULT_UA,
      accept: init.accept,
      "accept-language": request.headers.get("accept-language") || "id,en;q=0.8",
    });
    if (init.cookie) headers.set("cookie", init.cookie);
    if (body && init.ctype) headers.set("content-type", init.ctype);
    const res = await fetch(url.toString(), { method, headers, body, redirect: "manual" });
    const sc = typeof res.headers.getSetCookie === "function" ? res.headers.getSetCookie() : [];
    for (const c of sc) cookies.push(url.toString() + " " + c);
    if ([301, 302, 303, 307, 308].includes(res.status) && res.headers.get("location")) {
      const next = new URL(res.headers.get("location"), url);
      const [ok, err] = checkTarget(next.toString(), env);
      if (!ok) throw new Error("Pengalihan ke alamat terlarang: " + err);
      if (res.status !== 307 && res.status !== 308) {
        method = "GET";
        body = undefined;
      }
      // Kue untuk host berikutnya dikirim ulang oleh rbrowse pada permintaan selanjutnya; di sini hanya
      // kue dari jawaban sebelumnya yang cocok host-nya yang diteruskan.
      if (next.host !== url.host) init.cookie = "";
      url = next;
      continue;
    }
    return { res, url };
  }
  throw new Error("Terlalu banyak pengalihan");
}

// ---------- Mode render (Browser Run) ----------

async function rendered(env, target, ua) {
  const api = `https://api.cloudflare.com/client/v4/accounts/${env.CF_ACCOUNT_ID}/browser-run/content`;
  const res = await fetch(api, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: "Bearer " + env.CF_API_TOKEN },
    body: JSON.stringify({
      url: target.toString(),
      rejectResourceTypes: ["image", "media", "font"],
      gotoOptions: { waitUntil: "networkidle2", timeout: 30000 },
      userAgent: ua || undefined,
    }),
  });
  const text = await res.text();
  if (res.status === 429) throw new Error("Jatah Browser Run habis atau terlalu sering (batas gratis: 1 permintaan per 10 detik, 10 menit per hari)");
  if (!res.ok) throw new Error("Browser Run menolak (" + res.status + "): " + text.slice(0, 300));
  if (text.trimStart().startsWith("{")) {
    const j = JSON.parse(text);
    if (j.success === false) throw new Error("Browser Run: " + JSON.stringify(j.errors || j).slice(0, 300));
    return typeof j.result === "string" ? j.result : JSON.stringify(j.result);
  }
  return text;
}

// ---------- Penulisan ulang HTML ----------

function pickSrcset(srcset, width) {
  let best = null;
  let largest = null;
  for (const part of srcset.split(/,\s+/)) {
    const [u, d = "1x"] = part.trim().split(/\s+/);
    if (!u) continue;
    let w = 0;
    if (d.endsWith("w")) w = parseInt(d) || 0;
    else if (d.endsWith("x")) w = Math.round((parseFloat(d) || 1) * 400);
    if (w >= width && (!best || w < best[0])) best = [w, u];
    if (!largest || w > largest[0]) largest = [w, u];
  }
  return (best || largest || [0, null])[1];
}

function rewriter(opts) {
  const { width, keepCss, render, viewBase, key, baseUrl } = opts;
  const via = (abs, path) => `${viewBase}/${path}?url=${encodeURIComponent(abs)}&key=${encodeURIComponent(key)}&w=${width}`;
  const absolute = (v) => {
    try {
      return new URL(v, baseUrl).toString();
    } catch {
      return null;
    }
  };
  const rw = new HTMLRewriter()
    .on("script, template, canvas, object, embed, applet, portal, dialog", { element: (e) => e.remove() })
    .on("svg", {
      element: (e) => {
        const label = e.getAttribute("aria-label");
        if (label) e.replace(`<span>[${escapeHtml(label)}]</span>`, { html: true });
        else e.remove();
      },
    })
    .on("noscript", { element: (e) => (render ? e.remove() : e.removeAndKeepContent()) })
    .on("iframe, frame", {
      element: (e) => {
        const src = e.getAttribute("src");
        const abs = src && absolute(src);
        if (abs && /^https?:/.test(abs)) {
          const href = viewBase ? via(abs, "view") : abs;
          e.replace(`<p><a href="${escapeHtml(href)}">[bingkai] ${escapeHtml(new URL(abs).hostname)}</a></p>`, { html: true });
        } else e.remove();
      },
    })
    .on("link", {
      element: (e) => {
        const rel = (e.getAttribute("rel") || "").toLowerCase();
        if (!(keepCss && rel.split(/\s+/).includes("stylesheet"))) e.remove();
        else if (viewBase) {
          const abs = absolute(e.getAttribute("href") || "");
          if (abs) e.setAttribute("href", via(abs, "view"));
        }
      },
    })
    .on("style", { element: (e) => (keepCss ? null : e.remove()) })
    .on("meta", {
      element: (e) => {
        const he = (e.getAttribute("http-equiv") || "").toLowerCase();
        if (!(e.getAttribute("charset") || he === "refresh" || he === "content-type" || e.getAttribute("name") === "viewport")) e.remove();
      },
    })
    .on("picture source, video source, audio source, track", { element: (e) => e.remove() })
    .on("img", {
      element: (e) => {
        let src = e.getAttribute("src") || "";
        for (const a of ["data-src", "data-lazy-src", "data-original", "data-lazy", "data-url"]) {
          const v = e.getAttribute(a);
          if (v && (!src || src.startsWith("data:") || v)) {
            src = v;
            break;
          }
        }
        const ss = e.getAttribute("srcset") || e.getAttribute("data-srcset");
        if (ss) {
          const p = pickSrcset(ss, width);
          if (p) src = p;
        }
        for (const a of ["srcset", "data-srcset", "sizes", "loading", "decoding", "data-src", "data-lazy-src", "data-original"]) e.removeAttribute(a);
        if (src) {
          const abs = absolute(src);
          if (abs) e.setAttribute("src", viewBase && /^https?:/.test(abs) ? via(abs, "img") : abs);
        }
      },
    })
    .on("*", {
      element: (e) => {
        for (const [name] of e.attributes) {
          if (name.startsWith("on")) e.removeAttribute(name);
        }
      },
    })
    .on("head", {
      element: (e) => {
        // Informasi untuk penguraian tautan relatif di peramban.
        if (!viewBase) e.prepend(`<base href="${escapeHtml(baseUrl)}">`, { html: true });
      },
    });
  if (viewBase) {
    rw.on("a[href], area[href]", {
      element: (e) => {
        const h = e.getAttribute("href");
        if (!h || h.startsWith("#") || /^(javascript|mailto|tel):/i.test(h)) return;
        const abs = absolute(h);
        if (abs && /^https?:/.test(abs)) e.setAttribute("href", via(abs, "view"));
      },
    }).on("form", {
      element: (e) => {
        const abs = absolute(e.getAttribute("action") || "") || baseUrl;
        const post = (e.getAttribute("method") || "").toLowerCase() === "post";
        if (post) e.setAttribute("action", via(abs, "view"));
        else {
          e.setAttribute("action", `${viewBase}/view`);
          e.prepend(
            `<input type="hidden" name="__url" value="${escapeHtml(abs)}"><input type="hidden" name="key" value="${escapeHtml(key)}">`,
            { html: true },
          );
        }
      },
    });
  }
  return rw;
}

function escapeHtml(s) {
  return String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
}

// RBML Lite v1: profil HTML untuk parser bawaan rbrowse. Satu lintasan,
// tanpa DOM di Worker, tanpa CSS eksternal, Browser Run atau layanan Images.
const MINI_DROP = new Set(("script style link template canvas object embed applet portal dialog iframe frame " +
  "svg math video audio source track map area param noembed").split(" "));
const MINI_KEEP = new Set(("html head title base body main article section aside header footer nav div p br hr " +
  "h1 h2 h3 h4 h5 h6 a b i em strong u s small sup sub mark pre code kbd samp blockquote q " +
  "ul ol li dl dt dd table caption thead tbody tfoot tr th td details summary figure figcaption " +
  "img form fieldset legend label input button textarea select option optgroup").split(" "));
const MINI_ATTR = new Set(("id href name action method type value checked selected disabled readonly " +
  "multiple placeholder size maxlength rows cols for colspan rowspan start open alt charset").split(" "));

function miniRewriter(width) {
  return new HTMLRewriter()
    .onDocument({ comments(c) { c.remove(); } })
    .on("*", {
      element(e) {
        const tag = e.tagName;
        if (MINI_DROP.has(tag) || (tag === "meta" && !e.hasAttribute("charset"))) {
          e.remove();
          return;
        }
        // Pertahankan input tersembunyi (mis. token formulir).
        if (tag !== "input" && (e.hasAttribute("hidden") ||
            /(?:^|;)\s*(?:display\s*:\s*none|visibility\s*:\s*hidden)\s*(?:!important\s*)?(?:;|$)/i.test(e.getAttribute("style") || ""))) {
          e.remove();
          return;
        }
        if (tag === "img") {
          const ss = e.getAttribute("srcset") || e.getAttribute("data-srcset");
          const src = (ss && pickSrcset(ss, Math.min(width, 480))) ||
            e.getAttribute("data-src") || e.getAttribute("data-lazy-src") ||
            e.getAttribute("data-original") || e.getAttribute("src") || "";
          if (!src.trim() || /^\s*data:/i.test(src)) {
            e.replace(e.getAttribute("alt") || "");
            return;
          }
          e.setAttribute("src", src);
        } else if (tag !== "meta" && !MINI_KEEP.has(tag) && !e.hasAttribute("id")) {
          e.removeAndKeepContent();
          return;
        }
        // Salin nama sebelum mengubah daftar atribut.
        for (const [name] of Array.from(e.attributes)) {
          if (!MINI_ATTR.has(name) && !(tag === "img" && name === "src")) e.removeAttribute(name);
        }
      },
    });
}

// ---------- Jalur ----------

async function handleFetch(request, env, u, view) {
  let raw = u.searchParams.get("url") || "";
  if (view && u.searchParams.get("__url")) {
    // Formulir GET dari mode /view: susun ulang query asli.
    const q = new URLSearchParams(u.search);
    raw = q.get("__url");
    for (const k of ["__url", "key", "url", "w"]) q.delete(k);
    const t = new URL(raw);
    t.search = q.toString();
    raw = t.toString();
  }
  const [target, err] = checkTarget(raw, env);
  if (!target) return perr(403, err);
  const width = Math.min(Math.max(parseInt(u.searchParams.get("w")) || 640, 100), 2000);
  const mini = u.pathname === "/mini";
  const wantRender = !mini && u.searchParams.get("render") === "1";
  const keepCss = u.searchParams.get("css") !== "0";
  const ua = request.headers.get("user-agent") || DEFAULT_UA;
  const cookies = [];
  const out = new Headers({ "cache-control": "no-store", "x-final-url": target.toString() });

  let body;
  if (request.method === "POST") {
    const len = parseInt(request.headers.get("content-length") || "0");
    if (len > MAX_POST) return perr(413, "Isi formulir terlalu besar");
    body = await request.arrayBuffer();
    if (body.byteLength > MAX_POST) return perr(413, "Isi formulir terlalu besar");
  }

  if (wantRender && request.method === "GET") {
    if (!env.CF_ACCOUNT_ID || !env.CF_API_TOKEN) {
      return perr(501, "Mode render belum disiapkan: set secret CF_ACCOUNT_ID dan CF_API_TOKEN (izin Browser Run - Edit) di Worker.");
    }
    const html = await rendered(env, target, ua);
    out.set("content-type", "text/html; charset=utf-8");
    out.set("x-upstream-status", "200");
    const res = new Response(html, { headers: out });
    return rewriter({ width, keepCss, render: true, viewBase: view ? u.origin : null, key: u.searchParams.get("key") || "", baseUrl: target.toString() }).transform(res);
  }

  const { res, url: finalUrl } = await upstream(request, env, target, {
    method: request.method === "POST" ? "POST" : "GET",
    body,
    ctype: request.headers.get("content-type"),
    accept: request.headers.get("accept") || "text/html,application/xhtml+xml,*/*;q=0.5",
    cookie: request.headers.get("x-cookie") || "",
    ua,
  }, cookies);
  out.set("x-final-url", finalUrl.toString());
  out.set("x-upstream-status", String(res.status));
  for (const c of cookies) out.append("x-set-cookie", c);
  const ct = res.headers.get("content-type") || "";
  if (ct) out.set("content-type", ct);
  const cd = res.headers.get("content-disposition");
  if (cd) out.set("content-disposition", cd);
  const isHtml = /html/i.test(ct) || ct === "";
  const big = parseInt(res.headers.get("content-length") || "0") > 2_500_000;
  if (mini) {
    out.set("x-rbml-lite", "1");
    if ((isHtml || /^application\/xml\b/i.test(ct)) && !/^attachment/i.test(cd || "")) {
      if (big) return perr(413, "Halaman terlalu besar untuk Mini. Matikan Mini untuk membukanya.");
      // HTMLRewriter memerlukan tipe HTML. Pertahankan charset asal.
      out.set("content-type", "text/html" + (ct.includes(";") ? ct.slice(ct.indexOf(";")) : ""));
      return miniRewriter(width).transform(new Response(res.body, { headers: out }));
    }
    // Teks biasa, gambar dan unduhan tetap memakai tipe dan isi aslinya.
    return new Response(res.body, { headers: out });
  }
  const passthrough = new Response(res.body, { status: view ? res.status : 200, headers: out });
  if (!isHtml || big) return passthrough;
  return rewriter({
    width,
    keepCss,
    render: false,
    viewBase: view ? u.origin : null,
    key: u.searchParams.get("key") || "",
    baseUrl: finalUrl.toString(),
  }).transform(passthrough);
}

async function handleImg(request, env, u) {
  const [target, err] = checkTarget(u.searchParams.get("url") || "", env);
  if (!target) return perr(403, err);
  const width = Math.min(Math.max(parseInt(u.searchParams.get("w")) || 640, 16), 2000);
  const { res } = await upstream(request, env, target, {
    method: "GET",
    accept: "image/jpeg,image/png,image/gif;q=0.9,image/webp;q=0.8,*/*;q=0.1",
    cookie: request.headers.get("x-cookie") || "",
    ua: request.headers.get("user-agent") || DEFAULT_UA,
  }, []);
  const headers = new Headers({ "cache-control": "public, max-age=86400", "x-upstream-status": String(res.status), "x-final-url": target.toString() });
  const ct = res.headers.get("content-type") || "application/octet-stream";
  if (!res.ok) return new Response(res.body, { status: res.status, headers });
  if (env.IMAGES && /^image\/(jpeg|png|gif|webp|avif)/.test(ct)) {
    try {
      // Perkecil dan ubah ke JPEG agar ringan di Pi 1 (dekoder AVIF tidak ada di rbrowse).
      const r = (await env.IMAGES.input(res.body).transform({ width, fit: "scale-down" }).output({ format: "image/jpeg", quality: 70 })).response();
      const h2 = new Headers(r.headers);
      for (const [k, v] of headers) h2.set(k, v);
      return new Response(r.body, { status: 200, headers: h2 });
    } catch (e) {
      headers.set("x-proxy-note", "images-failed");
      // Isi sudah terpakai: ambil ulang tanpa transformasi.
      const again = await upstream(request, env, target, { method: "GET", accept: "image/*", ua: DEFAULT_UA }, []);
      headers.set("content-type", again.res.headers.get("content-type") || ct);
      return new Response(again.res.body, { status: 200, headers });
    }
  }
  headers.set("content-type", ct);
  return new Response(res.body, { status: 200, headers });
}
