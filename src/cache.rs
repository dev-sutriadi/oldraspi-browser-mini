//! Cache CSS dan gambar di disk, supaya halaman berikutnya di situs yang sama tidak mengunduh ulang.
//! Hanya menyimpan jawaban yang oleh servernya boleh disimpan (`Cache-Control: max-age`), tanpa kue.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Batas seluruh cache dan satu berkas; kecil supaya ramah kartu SD.
const LIMIT: u64 = 32 << 20;
const ENTRY_LIMIT: usize = 1 << 20;

/// Saat halaman disegarkan, isi cache tidak dibaca (tetapi tetap diperbarui).
static BYPASS: AtomicBool = AtomicBool::new(false);
static WRITES: AtomicUsize = AtomicUsize::new(0);

pub fn bypass(on: bool) {
    BYPASS.store(on, Ordering::Relaxed);
}

fn dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("rbrowse"))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// FNV-1a; kunci lengkap juga disimpan di berkas sehingga tabrakan hanya berarti tidak kena cache.
fn name(key: &str) -> String {
    let h = key.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{h:016x}")
}

/// Lama simpan dalam detik menurut `Cache-Control`; None = jangan disimpan.
pub fn lifetime(cache_control: &str) -> Option<u64> {
    let mut age = None;
    for d in cache_control.split(',') {
        let d = d.trim().to_ascii_lowercase();
        if matches!(d.as_str(), "no-store" | "no-cache" | "private") {
            return None;
        }
        if let Some(v) = d.strip_prefix("max-age=") {
            age = v.parse::<u64>().ok();
        }
    }
    age.filter(|&a| a > 0).map(|a| a.min(30 * 86400))
}

/// (tipe isi, isi) bila masih segar.
pub fn get(key: &str) -> Option<(String, Vec<u8>)> {
    if BYPASS.load(Ordering::Relaxed) {
        return None;
    }
    get_from(&dir()?, key)
}

fn get_from(dir: &std::path::Path, key: &str) -> Option<(String, Vec<u8>)> {
    let path = dir.join(name(key));
    let data = std::fs::read(&path).ok()?;
    let mut parts = data.splitn(4, |&b| b == b'\n');
    let expires: u64 = std::str::from_utf8(parts.next()?).ok()?.parse().ok()?;
    let stored = parts.next()?;
    let ctype = String::from_utf8(parts.next()?.to_vec()).ok()?;
    let body = parts.next()?;
    if expires <= now() || stored != key.as_bytes() {
        return None;
    }
    Some((ctype, body.to_vec()))
}

pub fn put(key: &str, ctype: &str, body: &[u8], seconds: u64) {
    let Some(dir) = dir() else { return };
    put_in(&dir, key, ctype, body, seconds);
    // Pangkas sesekali, bukan di setiap tulisan.
    if WRITES.fetch_add(1, Ordering::Relaxed) % 64 == 0 {
        trim(&dir, LIMIT);
    }
}

fn put_in(dir: &std::path::Path, key: &str, ctype: &str, body: &[u8], seconds: u64) {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if body.len() > ENTRY_LIMIT || key.contains('\n') || ctype.contains('\n') {
        return;
    }
    if std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).is_err() {
        return;
    }
    // Tulis ke berkas sementara lalu ganti nama, supaya utas lain tidak membaca setengah berkas.
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let tmp = dir.join(format!("tmp-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let written = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp).and_then(|mut f| {
        write!(f, "{}\n{key}\n{ctype}\n", now() + seconds)?;
        f.write_all(body)
    });
    if written.is_err() || std::fs::rename(&tmp, dir.join(name(key))).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Buang berkas terlama sampai totalnya di bawah `limit`.
fn trim(dir: &std::path::Path, limit: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| (m.modified().unwrap_or(UNIX_EPOCH), m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, len, path) in files {
        if total <= limit {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= len;
        }
    }
}

pub fn clear() {
    if let Some(d) = dir() {
        trim(&d, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aturan_simpan() {
        assert_eq!(lifetime("public, max-age=600"), Some(600));
        assert_eq!(lifetime("max-age=600, private"), None);
        assert_eq!(lifetime("no-store"), None);
        assert_eq!(lifetime("max-age=0"), None);
        assert_eq!(lifetime(""), None);
    }

    #[test]
    fn simpan_baca_pangkas() {
        let d = std::env::temp_dir().join(format!("rbrowse-cache-uji-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        put_in(&d, "https://a.id/x.css", "text/css", b"p{}\n\nq{}", 60);
        assert_eq!(get_from(&d, "https://a.id/x.css"), Some(("text/css".into(), b"p{}\n\nq{}".to_vec())));
        assert_eq!(get_from(&d, "https://a.id/y.css"), None);
        put_in(&d, "lama", "text/css", b"x", 0);
        assert_eq!(get_from(&d, "lama"), None);
        trim(&d, 0);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }
}
