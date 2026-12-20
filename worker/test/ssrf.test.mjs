import test from "node:test";
import assert from "node:assert/strict";
import { checkTarget } from "../src/index.js";

const bad = [
  "http://localhost/", "http://127.0.0.1/", "http://127.1/", "http://0x7f000001/", "http://2130706433/",
  "http://10.1.2.3/", "http://192.168.1.1/", "http://172.20.0.1/", "http://169.254.169.254/latest/meta-data",
  "http://100.64.0.1/", "http://0.0.0.0/", "http://[::1]/", "http://[fe80::1]/", "http://[fd00::1]/",
  "http://[::ffff:127.0.0.1]/", "http://printer.local/", "http://router.lan/", "http://intranet/",
  "file:///etc/passwd", "ftp://example.com/", "http://example.com:22/", "http://user:pw@example.com/",
  "http://foo.localhost/", "gopher://example.com/",
];
const good = ["https://example.com/", "http://id.wikipedia.org/wiki/Raspberry_Pi", "https://8.8.8.8/", "https://[2606:4700::1111]/", "https://example.com:8443/x"];

test("menolak alamat lokal dan privat", () => {
  for (const u of bad) assert.equal(checkTarget(u, {})[0], null, u);
});
test("menerima alamat publik", () => {
  for (const u of good) assert.notEqual(checkTarget(u, {})[0], null, u);
});
