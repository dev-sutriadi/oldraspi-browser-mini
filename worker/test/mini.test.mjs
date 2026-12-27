import test from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import worker from "../src/index.js";

test("Mini memerlukan kunci sebelum mengambil halaman", async () => {
  const res = await worker.fetch(new Request("https://worker.test/mini?url=https://example.org"), {});
  assert.equal(res.status, 503);
});

// CI tanpa npm ci tetap menjalankan uji dasar. npm ci && npm test memakai
// workerd dari Wrangler, tanpa jaringan keluar atau akun Cloudflare.
const runtime = await import("miniflare").catch(e => {
  if (e.code !== "ERR_MODULE_NOT_FOUND") throw e;
});
test("RBML Lite v1 di workerd", { skip: !runtime }, async t => {
  const seen = [];
  const html = `<!doctype html><html><head><title>Uji</title><link rel=stylesheet href="x.css">
    <meta http-equiv="refresh" content="0;url=/next"><style>p{color:red}</style></head>
    <body><!--RAHASIA--><script>RAHASIA</script><aside hidden>RAHASIA</aside>
    <div style="display: none">RAHASIA</div><iframe src="x">RAHASIA</iframe>
    <h1 id="top" class="judul">Bumi</h1><p><span>Air &amp; tanah</span></p>
    <a href="../air" onclick="RAHASIA">Air</a><img data-src="a.jpg" srcset="b.jpg 480w, c.jpg 960w">
    <img src="data:image/png;base64,AAAA" alt="Logo"><table><tr><td>1</td></tr></table>
    <form action="/cari" method="post"><input type="hidden" name="kode" value="123"></form>
    <noscript>Teks cadangan</noscript></body></html>`;
  const mf = new runtime.Miniflare(runtime.convertV4MiniflareOptions({
    modules: true, scriptPath: fileURLToPath(new URL("../src/index.js", import.meta.url)),
    compatibilityDate: "2025-12-01", bindings: { ACCESS_KEY: "uji" },
    outboundService: async req => {
      seen.push([req.url, req.method, await req.text()]);
      if (req.url.endsWith("/go")) return new Response(null, { status: 302, headers: { location: "/a/b" } });
      if (req.url.endsWith("/txt")) return new Response("teks");
      if (req.url.endsWith("/file")) return new Response(html, {headers: {"content-disposition":"attachment", "content-type":"text/html"}});
      return new Response(html, { headers: { "content-type": "text/html; charset=utf-8" } });
    },
  }));
  t.after(() => mf.dispose());
  const load = (path, key = "uji", opts = {}) => mf.dispatchFetch(
    "https://worker.test/mini?render=1&w=800&url=" + encodeURIComponent("https://example.org" + path),
    { headers: { "x-key": key }, ...opts });
  assert.equal((await load("/", "salah")).status, 401);
  assert.equal(seen.length, 0);
  const res = await load("/go");
  const text = await res.text();
  assert.equal(res.status, 200, text);
  assert.equal(res.headers.get("x-rbml-lite"), "1");
  assert.equal(res.headers.get("x-final-url"), "https://example.org/a/b");
  assert.doesNotMatch(text, /RAHASIA|stylesheet|refresh|<style|<script|onclick|class=|data:|srcset|<span/);
  for (const part of ['id="top"', 'Air &amp; tanah', 'href="../air"', 'src="b.jpg"', 'Logo', '<td>1</td>', 'action="/cari"', 'value="123"', 'Teks cadangan']) {
    assert.ok(text.includes(part), text);
  }
  t.diagnostic(html.length + " -> " + text.length + " karakter");
  assert.equal(await (await load("/txt", "uji", {method:"POST", body:"a=1"})).text(), "teks");
  assert.equal(await (await load("/file")).text(), html);
  assert.deepEqual(seen, [
    ["https://example.org/go", "GET", ""], ["https://example.org/a/b", "GET", ""],
    ["https://example.org/txt", "POST", "a=1"], ["https://example.org/file", "GET", ""],
  ]);
});
