//! Pemeriksaan sertifikat HTTPS. Sertifikat yang tidak lolos (mis. buatan sendiri di router rumah) hanya diterima
//! bila pengguna sudah menyetujui sertifikat itu persis (SHA-256) untuk alamat dan port itu.

use crate::config;
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError as Ce, ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme, StreamOwned};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, OnceLock};
use ureq::unversioned::transport::{Buffers, ConnectProxyConnector, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, TcpConnector, Transport, TransportAdapter};

const FILE: &str = "cert-exceptions";

/// Sertifikat yang ditolak, untuk ditampilkan di halaman peringatan.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    /// host:port
    pub site: String,
    pub reason: String,
    pub print: String,
    /// Sidik sertifikat yang dulu disetujui, bila sekarang berbeda.
    pub was: Option<String>,
}

thread_local! {
    // Jabat tangan TLS berjalan di utas yang memanggil ureq, jadi keduanya cukup per utas.
    static PORT: Cell<u16> = const { Cell::new(443) };
    static LAST: RefCell<Option<Issue>> = const { RefCell::new(None) };
}

/// Sertifikat yang terakhir ditolak di utas ini.
pub fn take() -> Option<Issue> {
    LAST.with(|l| l.borrow_mut().take())
}

fn store() -> &'static Mutex<Vec<(String, String)>> {
    static S: OnceLock<Mutex<Vec<(String, String)>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(if cfg!(test) { vec![] } else { config::read_list(FILE) }))
}

fn save(l: &[(String, String)]) {
    if !cfg!(test) {
        config::write_list(FILE, l);
    }
}

pub fn accept(i: &Issue) {
    let mut l = store().lock().unwrap();
    l.retain(|e| e.0 != i.site);
    l.push((i.site.clone(), i.print.clone()));
    save(&l);
}

pub fn revoke(site: &str) {
    let mut l = store().lock().unwrap();
    l.retain(|e| e.0 != site);
    save(&l);
    drop(l);
    // Buang sesi TLS yang tersimpan, karena melanjutkan sesi melewati pemeriksaan sertifikat.
    *tls().lock().unwrap() = Arc::new(client_config());
}

/// Daftar pengecualian: (host:port, sidik SHA-256).
pub fn accepted() -> Vec<(String, String)> {
    store().lock().unwrap().clone()
}

fn fingerprint(der: &[u8]) -> String {
    let d = ring::digest::digest(&ring::digest::SHA256, der);
    d.as_ref().iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

fn reason(e: &rustls::Error) -> String {
    match e {
        rustls::Error::InvalidCertificate(c) => match c {
            // Banyak perangkat memakai satu sertifikat sebagai CA sekaligus sertifikat server.
            c if *c == Ce::UnknownIssuer || format!("{c:?}").contains("CaUsedAsEndEntity") => "Sertifikatnya buatan sendiri atau diterbitkan pihak yang tidak dikenal.".into(),
            Ce::Expired | Ce::ExpiredContext { .. } => "Sertifikatnya sudah kedaluwarsa. Periksa juga tanggal dan jam di Pi.".into(),
            Ce::NotValidYet | Ce::NotValidYetContext { .. } => "Sertifikatnya belum berlaku. Periksa tanggal dan jam di Pi.".into(),
            Ce::NotValidForName | Ce::NotValidForNameContext { .. } => "Sertifikatnya dibuat untuk alamat lain.".into(),
            c => format!("Sertifikatnya tidak lolos pemeriksaan ({c})."),
        },
        e => format!("Sertifikatnya tidak lolos pemeriksaan ({e})."),
    }
}

#[derive(Debug)]
struct Verifier(Arc<WebPkiServerVerifier>);

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, chain: &[CertificateDer<'_>], name: &ServerName<'_>, ocsp: &[u8], now: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let e = match self.0.verify_server_cert(cert, chain, name, ocsp, now) {
            Ok(v) => return Ok(v),
            Err(e) => e,
        };
        // Sertifikat yang tidak terbaca tidak bisa dipakai memeriksa tanda tangan, jadi tidak ditawarkan.
        if rustls::server::ParsedCertificate::try_from(cert).is_err() {
            return Err(e);
        }
        let site = format!("{}:{}", name.to_str().to_ascii_lowercase(), PORT.get());
        let print = fingerprint(cert);
        let was = store().lock().unwrap().iter().find(|x| x.0 == site).map(|x| x.1.clone());
        if was.as_ref() == Some(&print) {
            return Ok(ServerCertVerified::assertion());
        }
        LAST.with(|l| *l.borrow_mut() = Some(Issue { site, reason: reason(&e), print, was }));
        Err(e)
    }

    // Tanda tangan selalu diperiksa: server harus benar-benar memegang kunci sertifikat itu.
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls12_signature(m, c, d)
    }

    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls13_signature(m, c, d)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_verify_schemes()
    }
}

fn client_config() -> ClientConfig {
    #[allow(deprecated)]
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    let mut roots = RootCertStore::empty();
    // SSL_CERT_FILE (mis. /etc/ssl/certs/ca-certificates.crt) menggantikan daftar CA bawaan bila diset.
    if let Some(pem) = std::env::var_os("SSL_CERT_FILE").and_then(|p| std::fs::read(p).ok()) {
        roots.add_parsable_certificates(ureq::tls::parse_pem(&pem).filter_map(|i| match i {
            Ok(ureq::tls::PemItem::Certificate(c)) => Some(CertificateDer::from(c.der().to_vec())),
            _ => None,
        }));
    }
    if roots.is_empty() {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    let v = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), crypto.clone()).build().expect("daftar CA");
    ClientConfig::builder_with_provider(crypto)
        .with_safe_default_protocol_versions()
        .expect("versi TLS")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Verifier(v)))
        .with_no_client_auth()
}

fn tls() -> &'static Mutex<Arc<ClientConfig>> {
    static C: OnceLock<Mutex<Arc<ClientConfig>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Arc::new(client_config())))
}

/// Penghubung untuk ureq: proxy CONNECT dari lingkungan, TCP, lalu TLS dengan pemeriksaan di atas.
pub fn connector() -> impl Connector {
    ().chain(ConnectProxyConnector::default()).chain(TcpConnector::default()).chain(Tls)
}

#[derive(Debug)]
struct Tls;

impl<In: Transport> Connector<In> for Tls {
    type Out = Either<In, TlsTransport>;

    fn connect(&self, d: &ConnectionDetails, chained: Option<In>) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(t) = chained else { return Ok(None) };
        if !d.needs_tls() || t.is_tls() {
            return Ok(Some(Either::A(t)));
        }
        let host = d.uri.host().unwrap_or("").trim_matches(['[', ']']);
        let name = ServerName::try_from(host).map_err(|_| ureq::Error::Tls("nama server tidak sah"))?.to_owned();
        PORT.set(d.uri.port_u16().unwrap_or(443));
        let config = tls().lock().unwrap().clone();
        let mut conn = ClientConnection::new(config, name)?;
        let mut sock = TransportAdapter::new(t.boxed(), d.current_time.clone());
        sock.set_timeout(d.timeout);
        conn.complete_io(&mut sock)?;
        let buffers = LazyBuffers::new(d.config.input_buffer_size(), d.config.output_buffer_size());
        Ok(Some(Either::B(TlsTransport { buffers, stream: StreamOwned { conn, sock } })))
    }
}

struct TlsTransport {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl fmt::Debug for TlsTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TlsTransport")
    }
}

impl Transport for TlsTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.sock.set_timeout(timeout);
        self.stream.write_all(&self.buffers.output()[..amount])?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.sock.set_timeout(timeout);
        let n = self.stream.read(self.buffers.input_append_buf())?;
        self.buffers.input_appended(n);
        Ok(n > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.sock.get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

#[cfg(test)]
#[allow(deprecated)]
mod tests {
    use super::*;
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use rustls::{ServerConfig, ServerConnection};
    use std::net::TcpListener;

    fn server(certs: &'static [(&[u8], &[u8])]) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        // Sambungan ke-n memakai sertifikat ke-n (yang terakhir dipakai terus).
        std::thread::spawn(move || {
            for (n, s) in l.incoming().enumerate() {
                let (c, k) = certs[n.min(certs.len() - 1)];
                let cfg = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                    .with_safe_default_protocol_versions()
                    .unwrap()
                    .with_no_client_auth()
                    .with_single_cert(vec![CertificateDer::from(c.to_vec())], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(k.to_vec())))
                    .unwrap();
                let mut s = StreamOwned::new(ServerConnection::new(Arc::new(cfg)).unwrap(), s.unwrap());
                let mut b = [0; 2048];
                if s.read(&mut b).is_ok() {
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nhalo");
                    let _ = s.flush();
                }
            }
        });
        port
    }

    const A: (&[u8], &[u8]) = (include_bytes!("../tests/cert/a.der"), include_bytes!("../tests/cert/a.key"));
    const B: (&[u8], &[u8]) = (include_bytes!("../tests/cert/b.der"), include_bytes!("../tests/cert/b.key"));

    fn get(port: u16) -> Result<String, ureq::Error> {
        take();
        let cfg = ureq::Agent::config_builder().proxy(None).build();
        ureq::Agent::with_parts(cfg, connector(), ureq::unversioned::resolver::DefaultResolver::default())
            .get(format!("https://127.0.0.1:{port}/"))
            .call()?
            .body_mut()
            .read_to_string()
    }

    #[test]
    fn exception_is_per_site_and_certificate() {
        let p = server(&[A, A, A, B, B, B]);
        let site = format!("127.0.0.1:{p}");
        assert!(get(p).is_err());
        let i = take().unwrap();
        assert_eq!((i.site.as_str(), i.print.as_str(), &i.was), (site.as_str(), fingerprint(A.0).as_str(), &None));

        accept(&i);
        assert_eq!(get(p).unwrap(), "halo");
        // Port lain dengan sertifikat yang sama tetap ditolak.
        assert!(get(server(&[A])).is_err());
        assert!(take().unwrap().was.is_none());

        assert_eq!(get(p).unwrap(), "halo");
        // Sertifikat berganti: ditolak lagi dan sidik lama ikut dilaporkan.
        assert!(get(p).is_err());
        let j = take().unwrap();
        assert_eq!((j.print, j.was), (fingerprint(B.0), Some(i.print.clone())));

        accept(&Issue { print: fingerprint(B.0), ..i });
        assert_eq!(get(p).unwrap(), "halo");
        revoke(&site);
        assert!(get(p).is_err());
        assert!(take().is_some());
    }

    #[test]
    fn stolen_certificate_without_key_is_refused() {
        // Server memakai sertifikat A yang sudah disetujui, tetapi kuncinya kunci B.
        #[derive(Debug)]
        struct Fake(Arc<rustls::sign::CertifiedKey>);
        impl rustls::server::ResolvesServerCert for Fake {
            fn resolve(&self, _: rustls::server::ClientHello<'_>) -> Option<Arc<rustls::sign::CertifiedKey>> {
                Some(self.0.clone())
            }
        }
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let p = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let key = rustls::crypto::ring::sign::any_supported_type(&PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(B.1.to_vec()))).unwrap();
            let ck = Arc::new(rustls::sign::CertifiedKey::new(vec![CertificateDer::from(A.0.to_vec())], key));
            let cfg = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_cert_resolver(Arc::new(Fake(ck)));
            let mut s = StreamOwned::new(ServerConnection::new(Arc::new(cfg)).unwrap(), l.accept().unwrap().0);
            let _ = s.read(&mut [0; 64]);
        });
        accept(&Issue { site: format!("127.0.0.1:{p}"), reason: String::new(), print: fingerprint(A.0), was: None });
        let e = get(p).unwrap_err().to_string();
        assert!(e.contains("BadSignature") || e.contains("signature"), "{e}");
    }
}
