# Ruztpi Browser (`rbrowse`)

Peramban web dalam Rust untuk Pi 1 (ARMv6, 256–512 MB RAM, tanpa GPU). X11 murni (x11rb), render CPU,
font DejaVu dibaca saat jalan (ab_glyph), TLS lewat rustls + ring. Satu biner statis ±3,9 MB, tanpa GTK/Qt.
**JavaScript ringan** (percobaan, bawaan mati) bisa dinyalakan per situs untuk hal dasar: klik, menu buka-tutup,
formulir, dan isi yang diambil belakangan. Ini bukan peramban modern penuh; untuk situs berat ada **proxy Cloudflare
Worker** opsional yang Anda pasang sendiri di akun Cloudflare gratis.

Tampilannya mengikuti peramban klasik (ala Internet Explorer lama) dengan palet Ruztpi: bilah menu, bilah alat
berikon, bilah alamat, dan bilah status.

Fitur:
- Menu Berkas, Sunting, Tampilan, Favorit, Alat, Bantuan; menu klik kanan untuk tautan, gambar, dan halaman
- Panel Favorit dan Riwayat di samping halaman, daftar unduhan, simpan tautan atau gambar
- **Mode baca** (F9): hanya isi artikel, tanpa menu dan kolom samping, dengan latar terang
- **Lihat di Picture Viewer**: klik kanan pada gambar membukanya di `rpv` (atau `oldraspi-picture-viewer`) bila terpasang
- HTML5 lengkap lewat html5ever (parser yang sama dengan Servo), isi `<noscript>` ditampilkan
- CSS dasar dari `<style>`, `<link rel=stylesheet>` (maks. 6 berkas, 800 KB) dan atribut `style`: tag, `.kelas`, `#id`,
  `[atribut]`, keturunan, anak `>`, `:not()`, `@media` lebar layar; properti `display`, `visibility`, `color`,
  `background`, `font-*`, `text-align`, `text-decoration`, `white-space`, `list-style`, dan teknik "sembunyi"
  (`clip`, `opacity:0`, `left:-9999px`) sehingga menu tersembunyi dan teks pembaca layar tidak ikut tampil
- Tata letak blok/baris, daftar bertingkat, tabel berkolom (tabel sempit/terlalu banyak kolom disusun ke bawah),
  `<pre>`, kutipan, garis, `<details>` tertutup; float dan grid disusun berurutan ke bawah (gaya mode pembaca)
- Margin, padding, `max-width` (termasuk memusatkan dengan `margin: auto`), dan baris flex sederhana
  (`gap`, `flex`, `flex-wrap`, `justify-content`); baris yang tidak muat disusun ke bawah
- Gambar JPEG (didekode langsung pada skala kecil), PNG, GIF (bingkai pertama), WebP; diperkecil ke lebar layar,
  disimpan RGB565; perbaikan gambar *lazy-load* (`data-src`, `srcset`); batas 14 MB gambar per tab; bila semua tab lewat 24 MB, gambar tab yang paling lama
  tidak dilihat dilepas dan dimuat lagi saat tab itu dibuka
- Cache CSS dan gambar di `~/.cache/rbrowse` (paling banyak 32 MB). Hanya jawaban dengan `Cache-Control:
  max-age` dan tanpa kue yang disimpan; F5 mengambil ulang, **Bersihkan riwayat** ikut menghapusnya, dan bisa
  dimatikan di Pengaturan
- Opsi **Muat gambar bila diminta** (menu Tampilan atau Pengaturan): gambar tidak diunduh sampai Anda klik
  kanan pada kotaknya lalu pilih **Muat gambar ini** atau **Muat semua gambar**
- Gulir menggeser gambar yang sudah tampil, sehingga hanya bagian baru yang dikirim ke server X
- Formulir: teks, sandi, area teks, kotak centang, radio, pilihan (`<select>` dengan daftar gulir), tombol;
  kirim GET dan POST
- Tab, bilah alamat (alamat atau kata kunci pencarian), mundur/maju dengan posisi gulir, muat ulang/hentikan,
  cari di halaman, perbesar/perkecil, Favorit, riwayat, unduhan berkas ke `~/Unduhan` atau `~/Downloads`
- **JavaScript ringan** per situs (tombol JS), lihat [di bawah](#javascript-ringan-percobaan)
- Kue (cookie) di memori, salin/tempel alamat lewat papan klip X11
- Layar 16 bpp (bawaan Pi 1), 24, dan 32 bpp; hanya baris layar yang berubah yang dikirim ke server X

## Mode Mini (rbrowse 0.9.0)

Mini ditujukan untuk artikel, dokumentasi dan pencarian di Pi 1. **Hanya perlu Worker dan
`ACCESS_KEY`**. Tidak perlu Browser Run, token API, Images atau VPS. Pengaturan lama tetap
berlaku sampai Mini dicentang.

1. [Pasang Worker](#memasang-proxy-di-cloudflare-gratis) atau ganti isi Worker lama dengan
   [skrip lengkap](worker/src/index.js) dan pilih *Deploy*. Pertahankan kunci yang lama.
   Buka alamat Worker dan periksa tulisan **Mini RBML Lite v1 tersedia**.
2. Di rbrowse tekan Ctrl+koma, isi alamat dan kunci server, centang **Mode Mini (RBML Lite)**,
   lalu simpan. Buka halaman baru atau tekan F5 pada tab lama. Periksa tulisan **Mini**
   di bilah status. Tanpa alamat server, browser tetap menggunakan mode langsung.
3. Untuk melihat gambar, aktifkan **Muat gambar** di Pengaturan. Klik kanan kotak gambar
   lalu pilih **Muat gambar ini** atau **Muat semua gambar**. Bila Images tidak dikonfigurasi,
   gambar yang diminta bisa berukuran asli.
4. Bila situs membutuhkan JavaScript, matikan Mini dan muat ulang. Saat Mini aktif, pilihan
   JavaScript situs diabaikan, Ctrl+J diblokir dan pengaturan render otomatis dinonaktifkan.
   Bila Worker lama menolak Mini, perbarui Worker. Permintaan tidak diulang otomatis.

**RBML Lite v1** memakai subset HTML berbasis teks agar bisa memakai parser dan tata letak
Rust yang ada. `GET` dan `POST /mini?url=...&w=...` memakai header `X-Key` dan respons
`X-RBML-Lite: 1`. Worker menyaring HTML sambil mengalirkan hasilnya. Judul, tautan, tabel,
formulir dasar dan alamat gambar dipertahankan. CSS, skrip, media tertanam dan atribut
presentasi dibuang. Pi menyusun ulang teks sesuai lebar jendela. Situs dinamis dapat kosong.
Teks biasa dan unduhan diteruskan sesuai tipe aslinya. Jalur /fetch, /view dan /img tetap tersedia.

Batas Mini untuk HTML dengan panjang diketahui di Worker adalah 2.500.000 byte sebelum
penyaringan. Pi membaca maksimal 1 MiB dokumen hasilnya sebelum menyusun halaman.
Halaman rumit masih bisa melampaui waktu CPU Workers Free. Gunakan mode langsung bila perlu.
Alamat, isi formulir dan kue situs melewati Worker. Gunakan koneksi langsung untuk data sensitif.

**Uji cepat** dengan satu halaman artikel dan formulir pencarian. Pastikan Ctrl+J tidak memuat
ulang halaman saat Mini aktif, gambar hanya muncul sesudah diminta dan tautan relatif terbuka.
Uji integrasi lokal dengan Node.js 22.19+ dari folder worker memakai `npm ci && npm test`.
Miniflare menjalankan workerd dan situs tiruan secara lokal tanpa memakai kuota Cloudflare.

## Mode langsung dan mode proxy (Mini mati)

Di **Pengaturan** (menu Alat atau Ctrl+,) ada isian **Alamat server** dan **Kunci akses**. Bawaannya **kosong**.

| Alamat server | Yang terjadi |
|---|---|
| Kosong (bawaan) | **Mode langsung.** rbrowse mengambil halaman sendiri dari internet (HTTPS di Pi), memakai CSS dasar, gambar, dan formulir. JavaScript mati kecuali Anda menyalakannya. Bilah status menulis `Langsung` atau `Langsung+JS`. Bila halaman tampak butuh JavaScript (isinya hampir kosong atau ada pesan "enable JavaScript"), muncul bilah kuning; klik untuk menyalakan JavaScript ringan di situs itu. Beranda `about:start` juga menjelaskan mode ini dan cara mengisi alamat server. Ctrl+J (Browser Rendering) membuka Pengaturan. |
| Diisi | **Mode proxy.** Setiap halaman, CSS, dan gambar diambil oleh Worker Anda: skrip, iframe, SVG, dan elemen berat dibuang, gambar lazy-load diperbaiki, gambar diperkecil bila Cloudflare Images diaktifkan. Bilah status menulis `Proxy`. Ctrl+J atau klik bilah kuning memuat ulang lewat **Browser Run** (JavaScript dijalankan di Cloudflare), status `Proxy+JS`. |
| Diisi tetapi Worker mati/kunci salah | Halaman galat menjelaskan sebabnya dengan tautan **Buka langsung tanpa proxy** dan **Pengaturan proxy**. Menu Alat juga punya "Buka langsung tanpa proxy". |

Situs yang cocok di mode langsung: Wikipedia, situs berita, forum, dokumentasi, PyPI, mesin pencari versi ringan
(bawaan: DuckDuckGo Lite). Situs aplikasi (mis. crates.io, sebagian toko daring dan media sosial) kosong tanpa
JavaScript, dan umumnya terlalu berat untuk JavaScript ringan; untuk itu pakai mode render lewat Worker.

## JavaScript ringan (percobaan)

Bawaannya **mati**. Tombol **JS** di bilah alat atau Ctrl+Shift+J menyalakan dan mematikannya untuk situs yang sedang
dibuka (dicatat di `~/.config/rbrowse/js-sites`). Di Pengaturan ada pilihan untuk semua situs. Halaman statis tampil
dulu, skrip menyusul di utas terpisah, jadi halaman tetap bisa dibaca dan digulir selama skrip bekerja. Situs yang
JavaScript-nya menyala selalu diambil langsung, tidak lewat proxy, karena Worker membuang skrip.

| Jalan | Sengaja tidak ada |
|---|---|
| Klik, menu dan panel buka-tutup, tab, `<details>` | Animasi dan transisi (langsung ke keadaan akhir) |
| Mengisi, memeriksa, dan mengirim formulir | Canvas, WebGL, video, audio, WebSocket, Worker |
| `fetch`/XHR dan mengganti isi halaman | Efek gulir; `getBoundingClientRect` dan sejenisnya hanya perkiraan |
| `localStorage` (di memori), kue, pewaktu | Skrip iklan dan pelacak yang dikenal, modul ES (`type=module`) |

Pustaka yang diuji: jQuery 3.7, Bootstrap 5.3 (collapse, dropdown), Alpine.js 3.14, Vue 3.4, htmx 1.9. YouTube, Gmail,
Facebook, dan aplikasi web besar lain tidak akan jalan.

Batas per halaman: 24 MB memori skrip, 6 detik per skrip, 20 detik saat memuat, 4 detik per klik; skrip maksimal
512 KB per berkas, 1 MB total, 30 berkas; `setInterval` paling cepat 1 detik. Skrip yang dua kali melewati batas waktu
dimatikan dan halaman kembali ke bentuk tanpa JavaScript.

Keamanan: permintaan skrip mengikuti aturan asal yang sama dan CORS (permintaan yang butuh *preflight* ditolak), kue
`HttpOnly` tidak terlihat, dan halaman publik tidak bisa menghubungi alamat jaringan lokal. Mesinnya
[QuickJS-ng](https://github.com/quickjs-ng/quickjs) 0.18 (C, lisensi MIT, disertakan di `vendor/quickjs`), sehingga
membangun rbrowse butuh kompilator C.

## Sertifikat buatan sendiri (router, NAS, perangkat rumah)

Bila sertifikat HTTPS sebuah alamat tidak lolos pemeriksaan, rbrowse menampilkan peringatan berisi sebabnya dan sidik
SHA-256 sertifikat, dengan pilihan **Kembali** atau **Tetap lanjut dan percayai sertifikat ini**. Persetujuan hanya
berlaku untuk alamat, port, dan sertifikat itu persis, dicatat di `~/.config/rbrowse/cert-exceptions`, dan bisa dihapus
di Pengaturan. Bila sertifikatnya berganti, peringatan muncul lagi beserta sidik lamanya. Pemeriksaan untuk situs lain
tidak berubah. Perangkat lama yang hanya mendukung TLS 1.0/1.1, sertifikat X.509 v1, atau kunci RSA di bawah 2048 bit
tetap tidak bisa dibuka lewat HTTPS.

## Instalasi di Pi (Alpine atau Raspberry Pi OS)

```sh
# Alpine:          apk add font-dejavu ca-certificates
# Raspberry Pi OS: sudo apt install fonts-dejavu-core fonts-dejavu-extra
V=v0.9.0   # versi pertama dengan Mini
B=https://github.com/dev-sutriadi/oldraspi-browser-mini/releases/download/$V
curl -LO $B/rbrowse-armv6-musl -O $B/SHA256SUMS -O $B/rbrowse.desktop
sha256sum -c SHA256SUMS --ignore-missing
sudo install -m755 rbrowse-armv6-musl /usr/local/bin/rbrowse
sudo install -m644 rbrowse.desktop /usr/share/applications/rbrowse.desktop
rbrowse                      # atau: rbrowse id.wikipedia.org
```

Menu IceWM (`~/.icewm/menu`): `prog "Peramban (rbrowse)" web-browser rbrowse`

Variabel lingkungan: `RBROWSE_GEOMETRY=800x600` (ukuran jendela awal), `RBROWSE_FONT_DIR` (folder font DejaVu),
`SSL_CERT_FILE` (daftar CA PEM pengganti daftar Mozilla bawaan, mis. untuk proxy kantor), `RBROWSE_TIMING=1`.
Pengaturan, Favorit, riwayat, dan daftar unduhan ada di `~/.config/rbrowse/` (berkas `config` berizin 600 karena memuat kunci akses).

## Memasang proxy di Cloudflare (gratis)

Dikerjakan sekali dari PC (bukan Pi), butuh Node.js 20 atau lebih baru dan akun Cloudflare gratis.

```sh
# 1. Ambil kode Worker
git clone https://github.com/dev-sutriadi/oldraspi-browser-mini && cd oldraspi-browser-mini/worker
#    (atau unduh rbrowse-proxy-worker.tar.gz dari Releases lalu: mkdir worker && tar -xzf rbrowse-proxy-worker.tar.gz -C worker && cd worker)
npm install

# 2. Masuk ke Cloudflare (membuka peramban di PC). Tanpa peramban: buat API token dengan templat
#    "Edit Cloudflare Workers" di dash.cloudflare.com -> My Profile -> API Tokens, lalu
#    export CLOUDFLARE_API_TOKEN=tokennya
npx wrangler login

# 3. Pasang Worker. Pertama kali, wrangler meminta Anda memilih subdomain workers.dev.
npx wrangler deploy
#    Catat alamatnya, mis. https://rbrowse-proxy.namaanda.workers.dev

# 4. Buat kunci akses acak dan simpan sebagai secret (tempel saat diminta)
openssl rand -hex 24
npx wrangler secret put ACCESS_KEY

# 5. Uji dari PC (harus keluar HTML, bukan "Kunci akses salah")
curl -H "X-Key: KUNCI_ANDA" "https://rbrowse-proxy.namaanda.workers.dev/fetch?url=https://example.com/"
```

Lalu di rbrowse: Ctrl+, → **Alamat server** `https://rbrowse-proxy.namaanda.workers.dev`, **Kunci akses** sama
dengan `ACCESS_KEY` → **Simpan pengaturan**. Kosongkan alamat server untuk kembali ke mode langsung.

Opsional:
- **Mode render (Ctrl+J, JavaScript dijalankan di Cloudflare).** Di dasbor Cloudflare buat API token dengan izin
  akun **Browser Run - Edit**, catat Account ID (di halaman Workers & Pages), lalu
  `npx wrangler secret put CF_ACCOUNT_ID` dan `npx wrangler secret put CF_API_TOKEN`. Centang "Selalu pakai Browser
  Rendering" di Pengaturan bila ingin dipakai untuk semua halaman.
- **Perkecil gambar di server.** Hapus tanda `#` pada blok `[images]` di `wrangler.toml`, lalu `npx wrangler deploy`
  lagi. Gambar diubah ke JPEG selebar layar Pi (juga AVIF yang tidak bisa didekode rbrowse).

Batas rencana gratis (dicek 20 Desember 2026, bisa berubah):
[Workers](https://developers.cloudflare.com/workers/platform/limits/) 100.000 permintaan per hari (satu halaman
= 1 permintaan + 1 per gambar + 1 per CSS), 10 ms CPU per permintaan (halaman di atas 2,5 MB diteruskan tanpa
dirampingkan agar tidak melewati batas), 50 subpermintaan; [Browser Run](https://developers.cloudflare.com/browser-run/pricing/)
10 menit browser per hari, 1 permintaan per 10 detik ([batas](https://developers.cloudflare.com/browser-run/limits/));
[Images](https://developers.cloudflare.com/images/pricing/) 5.000 transformasi unik per bulan.

Keamanan Worker:
- Tanpa secret `ACCESS_KEY`, Worker menolak semua permintaan (tidak pernah menjadi proxy terbuka). Kunci dibandingkan
  dengan waktu konstan.
- Hanya `http`/`https` ke port 80, 443, 8080, 8443. Ditolak: `localhost`, nama tanpa titik, `.local`, `.internal`,
  `.lan`, `.home.arpa`, IP privat/loopback/link-local/CGNAT/multicast (termasuk bentuk desimal/heksadesimal), IPv6
  lokal dan IPv4-terpetakan, alamat dengan nama pengguna. Pemeriksaan diulang di setiap pengalihan. Lihat
  `worker/test/ssrf.test.mjs`.
- Worker tidak menyimpan apa pun. Kue (cookie) situs disimpan di memori rbrowse dan dikirim ke Worker per permintaan.
- Ada juga jalur `/view?url=...&key=...` yang menulis ulang tautan agar Worker bisa dipakai dari peramban lain
  (mis. Dillo/NetSurf). Kunci ikut di alamat, jadi pakai hanya di jaringan sendiri.

## Pintasan

| Tombol | Aksi |
|---|---|
| Alt+B, S, T, F, A, N / F10 | Buka menu Berkas, Sunting, Tampilan, Favorit, Alat, Bantuan |
| Ctrl+L, F6 | Bilah alamat (Enter: buka; teks tanpa titik atau berspasi = pencarian) |
| Alt+Kiri, Backspace / Alt+Kanan / Alt+Home | Kembali / maju / beranda |
| F5, Ctrl+R / Esc | Segarkan / berhenti |
| Ctrl+T / Ctrl+W, klik tengah pada tab | Tab baru / tutup tab |
| Ctrl+Tab, Ctrl+PgDn / Ctrl+Shift+Tab, Ctrl+PgUp, Alt+1..9 | Pindah tab (bilah tab muncul bila tab lebih dari satu) |
| Klik kanan / klik tengah pada tautan | Menu konteks / buka di tab baru |
| Spasi, PgDn / Shift+Spasi, PgUp, panah, Home, End, roda tetikus | Gulir |
| Tab / Shift+Tab, Enter | Pindah antar-isian formulir, kirim |
| Ctrl+F, F3 | Cari di halaman |
| F9 | Mode baca |
| Ctrl+D / Ctrl+I / Ctrl+H | Tambah ke Favorit / panel Favorit / panel Riwayat |
| Ctrl+B / Ctrl+U | Atur Favorit / daftar unduhan |
| Ctrl+Shift+J | Nyalakan/matikan JavaScript ringan di situs ini |
| Ctrl+J | Muat ulang lewat Browser Run (butuh proxy) |
| Ctrl+= / Ctrl+- / Ctrl+0 | Perbesar / perkecil / normal |
| Ctrl+, / F1 | Pengaturan / bantuan |
| Ctrl+V, klik tengah di isian | Tempel CLIPBOARD / PRIMARY |
| Ctrl+Q | Keluar |

## Ukuran dan RAM (diukur 20 Desember 2026, BUKAN di Pi asli)

**ARMv6 di `qemu-arm -cpu arm1176`**, Xvfb 800×600 16 bpp, puncak RSS proses QEMU. Lantai QEMU (program yang
langsung keluar) 8,8 MB. RSS QEMU memuat cache terjemahan TCG, jadi angka ini batas atas.

| | rbrowse 0.1 |
|---|---|
| Biner | 2,8 MB (statis, musl, ARMv6) |
| Beranda `about:start` | 21,2 MB |
| Halaman uji lokal (CSS, tabel, formulir, gambar) | 21,9 MB |
| pypi.org/project/requests (±330 KB HTML + CSS), langsung dengan TLS di Pi | 40,8 MB |
| Halaman yang sama lewat Worker (diuji dengan `wrangler dev` lokal) | 37,2 MB |

Versi 0.3.0 (diukur 24 Desember 2026, cara yang sama): biner 2,9 MB; halaman artikel uji dengan panel Favorit,
mode baca, dan menu terbuka 26 MB RSS (termasuk QEMU).

Versi 0.4.0 (diukur 25 Desember 2026): biner 3,9 MB. JavaScript mati dibandingkan dengan nyala:

| Halaman | RAM native x86_64, mati → nyala | CPU total di QEMU ARM1176, mati → nyala | Skrip siap di QEMU |
|---|---|---|---|
| Tanpa skrip | 12,3 → 12,4 MB | 0,22 → 0,23 dtk | - |
| Uji jQuery | 12,4 → 15,2 MB | 0,25 → 0,59 dtk | 0,31 dtk |
| Uji Vue 3 | 12,3 → 16,2 MB | 0,23 → 0,66 dtk | 0,42 dtk |
| hex.pm/packages/phoenix | 16,8 → 22,7 MB | 0,63 → 1,20 dtk | 0,69 dtk |
| pub.dev/packages/http | 16,3 → 23,5 MB | 0,59 → 1,45 dtk | 0,80 dtk |
| pypi.org/project/requests | 21,6 → 39,2 MB | 1,22 → 4,12 dtk | 2,95 dtk |

Satu kali ukur per baris (satuan RAM: 1 MB = 1.000 KB). Beberapa skrip pihak ketiga di situs sungguhan terblokir oleh
jaringan tempat uji. Waktu di QEMU bukan waktu Pi 1; anggap Pi asli lebih lambat sampai diukur.

TLS rustls + ring berjalan di emulator ARM1176 (jabat tangan dan unduhan HTTPS ke GitHub dan PyPI). Biner memang
berisi instruksi NEON/ARMv7 milik ring (SHA, AES) dan musl (`dmb`), tetapi keduanya hanya dipanggil setelah
pemeriksaan kemampuan CPU saat jalan, jadi tidak tersentuh di ARMv6.

**Perbandingan native x86_64**, Xvfb 16 bpp, halaman pypi.org yang sama: rbrowse 21,6 MB, Dillo 3.0.5 17,9 MB.
Dillo sedikit lebih kecil; rbrowse menampilkan CSS situs (warna, menu tersembunyi) yang diabaikan Dillo 3.0.5.
Kecepatan di emulator tidak mewakili Pi asli; pengukuran di Pi asli belum dilakukan.

## Mesin HTML sebagai pustaka

Mesin tampilan rbrowse ada di folder [`html/`](html) sebagai pustaka `ruztpi-html` yang bisa dipakai aplikasi lain.
Fungsinya menampilkan HTML dengan gaya yang tertanam di dalamnya (`<style>` dan atribut `style`). Lihat
[html/README.md](html/README.md).

## Keterbatasan

- JavaScript hanya untuk hal dasar (lihat di atas); situs aplikasi butuh mode render lewat Worker
- Tanpa float, grid, posisi absolut, tinggi CSS, garis tepi (border) CSS, font web, SVG, AVIF,
  video/audio (tampil sebagai tautan), animasi GIF (bingkai pertama saja)
- Flex hanya untuk baris: tanpa `order`, `align-items`, dan arah terbalik; `width` hanya berlaku untuk
  butir flex dan blok yang dipusatkan; margin dan padding kiri-kanan dibatasi seperenam lebar
- Satu keluarga font (DejaVu Sans/Mono); karakter yang tidak ada (mis. CJK, emoji) tampil sebagai kotak
- Belum ada metode input (XIM/IBus) dan kunci mati (dead keys); pilih/salin teks halaman belum ada
  (alamat bisa disalin dengan Ctrl+C di bilah alamat)
- Kue (cookie) hanya di memori: hilang saat rbrowse ditutup
- Teks selain UTF-8, ISO-8859-1, dan windows-1252 tampil rusak
- Unggah berkas pada formulir belum didukung

## Build dari sumber

```sh
rustup target add arm-unknown-linux-musleabihf
sudo apt install gcc-arm-linux-gnueabihf     # Debian/Ubuntu x86_64
sh armv6/build-armv6-musl.sh                 # hasil: target/arm-unknown-linux-musleabihf/release/rbrowse
cargo test --workspace                                   # uji unit: CSS, parser, kue, teks
cd worker && npm test                        # uji anti-SSRF Worker
cd worker && npx wrangler dev --var ACCESS_KEY:coba   # Worker lokal di http://localhost:8787
```

Rilis dibuat oleh GitHub Actions: push ke cabang utama repositori menerbitkan versi baru sesuai Cargo.toml setelah uji ARMv6 berhasil. Cabang `main` memperbarui rilis `nightly`. Actions tidak menyimpan artefak.

Lisensi MIT.

## Project responsibilities

See [PROJECT-RESPONSIBILITIES.md](PROJECT-RESPONSIBILITIES.md) for this repository's ownership, work boundaries, release requirements, and hand-off rules within the Raspi + Alpine + Rust App ecosystem.
