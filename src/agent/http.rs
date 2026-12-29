//! A small HTTP/1.1 client: streaming replies, cancellation, time limits. Encryption comes from rustls.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Url { pub tls: bool, pub host: String, pub port: u16, pub path: String }
impl Url {
    /// The service behind the address, without the page: what a saved key belongs to.
    pub fn origin(&self) -> String { format!("{}:{}:{}", if self.tls { "https" } else { "http" }, self.host.to_lowercase(), self.port) }
    pub fn parse(s: &str) -> Result<Url, String> {
        let s = s.trim(); let bad = || format!("\"{}\" is not a web address.", s.chars().take(100).collect::<String>());
        let (tls, r) = if let Some(r) = s.strip_prefix("https://") { (true, r) } else if let Some(r) = s.strip_prefix("http://") { (false, r) } else { return Err(bad()) };
        let i = r.find(['/', '?', '#']).unwrap_or(r.len()); let (auth, path) = r.split_at(i); let path = path.split('#').next().unwrap();
        // names with a user part ("https://bank.com@evil.net") exist mostly to mislead
        if auth.contains('@') || s.chars().any(|c| c.is_control() || c.is_whitespace()) { return Err(bad()); }
        let (host, port) = if let Some(v6) = auth.strip_prefix('[') { let (h, p) = v6.split_once(']').ok_or_else(bad)?; (h, p.strip_prefix(':')) } else { match auth.split_once(':') { Some((h, p)) => (h, Some(p)), None => (auth, None) } };
        let port = match port { Some(p) => p.parse().map_err(|_| bad())?, None => if tls { 443 } else { 80 } };
        if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || "-._:".contains(c)) { return Err(bad()); }
        Ok(Url { tls, host: host.to_lowercase(), port, path: if path.starts_with('/') { path.into() } else { format!("/{path}") } })
    }
    /// Resolve a `Location` header.
    pub fn join(&self, l: &str) -> Result<Url, String> {
        if l.contains("://") { return Url::parse(l); }
        if let Some(r) = l.strip_prefix("//") { return Url::parse(&format!("http{}://{r}", if self.tls { "s" } else { "" })); }
        let dir = self.path.split('?').next().unwrap(); let base = &dir[..dir.rfind('/').unwrap_or(0)];
        let full = if l.starts_with('/') { l.into() } else { format!("{base}/{l}") }; let (p, q) = full.split_at(full.find('?').unwrap_or(full.len())); let mut v: Vec<&str> = vec![]; let last = p.split('/').next_back().unwrap_or("");
        for s in p.split('/').skip(1) { match s { "." => {} ".." => { v.pop(); } s => v.push(s) } } if (last == "." || last == "..") && !v.is_empty() { v.push(""); }
        let mut u = self.clone(); u.path = format!("/{}{q}", v.join("/")); Url::parse(&u.to_string())
    }
    pub fn authority(&self) -> String { let h = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() }; if self.port == if self.tls { 443 } else { 80 } { h } else { format!("{h}:{}", self.port) } }
}
impl std::fmt::Display for Url { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "http{}://{}{}", if self.tls { "s" } else { "" }, self.authority(), self.path) } }

/// Addresses that belong to this computer or the local network, not the public internet.
pub fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => { let o = a.octets(); a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || a.is_multicast() || (o[0] == 100 && o[1] & 0xc0 == 64) || o[0] == 0 || o[0] >= 240 || (o[0] == 198 && o[1] & 0xfe == 18) }
        IpAddr::V6(a) => { if let Some(v4) = a.to_ipv4_mapped() { return private(v4.into()); } let s = a.segments(); a.is_loopback() || a.is_unspecified() || a.is_multicast() || s[0] & 0xfe00 == 0xfc00 || s[0] & 0xffc0 == 0xfe80 || (s[0] == 0x64 && s[1] == 0xff9b) || s[0] == 0x2002 }
    }
}

/// Optional proxy settings shared with `pkg`: a file of `export name=value` lines.
pub fn system_proxy() -> (Option<String>, Option<String>) {
    let (mut p, mut ca) = (std::env::var("MERIDIAN_PROXY").ok(), std::env::var("SSL_CERT_FILE").ok());
    for f in ["/etc/meridian/proxy", "/data/etc/proxy"] { for l in std::fs::read_to_string(f).unwrap_or_default().lines() { if let Some((k, v)) = l.trim_start_matches("export ").split_once('=') { let v = Some(v.trim().trim_matches('"').to_string()); match k.trim() { "https_proxy" => p = v, "SSL_CERT_FILE" => ca = v, _ => {} } } } }
    (p, ca)
}
fn tls() -> Result<Arc<rustls::ClientConfig>, String> {
    use rustls::pki_types::{pem::PemObject, CertificateDer};
    static C: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    C.get_or_init(|| {
        let f = system_proxy().1.unwrap_or("/etc/ssl/certs/ca-certificates.crt".into()); let mut roots = rustls::RootCertStore::empty();
        for c in CertificateDer::pem_file_iter(&f).map_err(|e| format!("The list of trusted certificates could not be read: {e:?}"))?.flatten() { let _ = roots.add(c); }
        if roots.is_empty() { return Err("The list of trusted certificates is empty.".into()); }
        let mut c = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider())).with_safe_default_protocol_versions().map_err(|e| e.to_string())?.with_root_certificates(roots).with_no_client_auth();
        c.alpn_protocols = vec![b"http/1.1".to_vec()]; Ok(Arc::new(c))
    }).clone()
}

pub struct Opts { pub cancel: Arc<AtomicBool>, pub idle: Duration, pub total: Duration, pub public_only: bool }
impl Default for Opts { fn default() -> Opts { Opts { cancel: Arc::default(), idle: Duration::from_secs(60), total: Duration::from_secs(3600), public_only: false } } }

enum Net { Plain(TcpStream), Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>) }
/// The connection. The socket times out twice a second, which is when cancellation and time limits are checked.
struct Wire { n: Net, o: Opts, start: Instant, last: Instant }
impl Wire {
    fn again(&self, e: &io::Error) -> Result<(), io::Error> {
        if !matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) { return Err(io::Error::new(e.kind(), e.to_string())); }
        if self.o.cancel.load(Ordering::Relaxed) { return Err(io::Error::other("stopped")); }
        if self.last.elapsed() > self.o.idle || self.start.elapsed() > self.o.total { return Err(io::Error::new(io::ErrorKind::TimedOut, "no answer in time")); } Ok(())
    }
}
impl Read for Wire {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.o.cancel.load(Ordering::Relaxed) { return Err(io::Error::other("stopped")); }
            match match &mut self.n { Net::Plain(s) => s.read(b), Net::Tls(s) => s.read(b) } { Ok(n) => { self.last = Instant::now(); return Ok(n) } Err(e) => self.again(&e)? }
        }
    }
}
impl Write for Wire {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> { loop { match match &mut self.n { Net::Plain(s) => s.write(b), Net::Tls(s) => s.write(b) } { Ok(n) => { self.last = Instant::now(); return Ok(n) } Err(e) => self.again(&e)? } } }
    fn flush(&mut self) -> io::Result<()> { loop { match match &mut self.n { Net::Plain(s) => s.flush(), Net::Tls(s) => s.flush() } { Ok(()) => return Ok(()), Err(e) => self.again(&e)? } } }
}

fn dial(host: &str, port: u16, o: &Opts) -> Result<TcpStream, String> {
    let all: Vec<SocketAddr> = (host, port).to_socket_addrs().map_err(|_| format!("{host} was not found. Check the address and the internet connection."))?.collect();
    // decide on the address that is really used, so a name cannot point somewhere else a moment later
    let ok: Vec<&SocketAddr> = all.iter().filter(|a| !o.public_only || !private(a.ip())).collect();
    if ok.is_empty() { return Err(format!("{host} is on the local network, which agents may not reach.")); }
    let mut why = String::new();
    for a in ok.into_iter().take(4) {
        if o.cancel.load(Ordering::Relaxed) { return Err("stopped".into()); }
        match TcpStream::connect_timeout(a, Duration::from_secs(10)) { Ok(s) => { let t = Some(Duration::from_millis(500)); let _ = (s.set_read_timeout(t), s.set_write_timeout(t), s.set_nodelay(true)); return Ok(s) } Err(e) => why = e.to_string() }
    }
    Err(format!("Could not connect to {host}: {why}"))
}

pub struct Reply { pub status: u16, pub headers: Vec<(String, String)>, body: Body }
enum Len { Chunked(usize, bool), Fixed(usize), Close }
struct Body { r: BufReader<Wire>, l: Len }
impl Read for Body {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "the reply was damaged"); let cut = || io::Error::new(io::ErrorKind::UnexpectedEof, "the connection was cut off");
        match &mut self.l {
            Len::Close => match self.r.read(b) { Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(0), r => r }, // some servers skip the polite goodbye
            Len::Fixed(n) => { if *n == 0 || b.is_empty() { return Ok(0); } let m = b.len().min(*n); let k = self.r.read(&mut b[..m])?; if k == 0 { return Err(cut()); } *n -= k; Ok(k) }
            Len::Chunked(left, first) => {
                if b.is_empty() { return Ok(0); }
                if *left == 0 {
                    if !*first { let mut e = [0; 2]; self.r.read_exact(&mut e)?; }
                    *first = false; let mut l = String::new(); if (&mut self.r).take(1024).read_line(&mut l)? == 0 { return Err(cut()); }
                    *left = usize::from_str_radix(l.trim().split(';').next().unwrap(), 16).map_err(|_| bad())?;
                    if *left == 0 { self.l = Len::Fixed(0); return Ok(0); }
                }
                let m = b.len().min(*left); let k = self.r.read(&mut b[..m])?; if k == 0 { return Err(cut()); } *left -= k; Ok(k)
            }
        }
    }
}
impl Reply {
    pub fn header(&self, k: &str) -> Option<&str> { self.headers.iter().find(|h| h.0 == k).map(|h| h.1.as_str()) }
    /// The whole body as text, up to `max` bytes. What arrived before an error is still returned.
    pub fn text(self, max: usize) -> String { String::from_utf8_lossy(&self.bytes(max)).into_owned() }
    pub fn bytes(mut self, max: usize) -> Vec<u8> { let mut v = vec![]; let _ = (&mut self.body).take(max as u64).read_to_end(&mut v); v }
    pub fn copy(&mut self, o: &mut impl Write) -> io::Result<()> { io::copy(&mut self.body, o).map(|_| ()) }
    /// Server-sent events: calls `f` with each event's data until it returns false. An error means the stream broke early.
    pub fn events(self, mut f: impl FnMut(&str) -> bool) -> io::Result<()> {
        let mut r = BufReader::new(self.body); let (mut data, mut l) = (String::new(), vec![]);
        loop {
            l.clear(); if (&mut r).take(64 << 20).read_until(b'\n', &mut l)? == 0 { if !data.is_empty() { f(&data); } return Ok(()); }
            let t = String::from_utf8_lossy(&l); let t = t.trim_end_matches(['\n', '\r']);
            if t.is_empty() { if !data.is_empty() && !f(&data) { return Ok(()); } data.clear(); }
            else if let Some(d) = t.strip_prefix("data:") { if !data.is_empty() { data.push('\n'); } data += d.strip_prefix(' ').unwrap_or(d); }
        }
    }
}

pub fn request(method: &str, url: &Url, headers: &[(&str, String)], body: Option<&str>, o: Opts) -> Result<Reply, String> { send(method, url, headers, body.map(str::as_bytes), o) }
pub fn send(method: &str, url: &Url, headers: &[(&str, String)], body: Option<&[u8]>, o: Opts) -> Result<Reply, String> {
    let e = |e: io::Error| if e.to_string() == "stopped" { "stopped".to_string() } else { format!("The connection to {} failed: {e}", url.host) };
    let proxy = if url.host.parse::<IpAddr>().is_ok_and(private) || url.host == "localhost" { None } else { system_proxy().0 }; let mut target = url.path.clone();
    let mut s = match &proxy { Some(p) => { let p = Url::parse(p)?; dial(&p.host, p.port, &Opts::default())? } None => dial(&url.host, url.port, &o)? };
    if proxy.is_some() { if url.tls {
        let h = format!("{}:{}", url.host, url.port); s.write_all(format!("CONNECT {h} HTTP/1.1\r\nHost: {h}\r\n\r\n").as_bytes()).map_err(e)?; let _ = s.set_read_timeout(Some(Duration::from_secs(20)));
        let mut h = vec![]; let mut b = [0]; while !h.ends_with(b"\r\n\r\n") && h.len() < 8192 { if s.read(&mut b).map_err(e)? == 0 { break; } h.push(b[0]); }
        if !h.starts_with(b"HTTP/1.1 200") && !h.starts_with(b"HTTP/1.0 200") { return Err(format!("The proxy refused the connection to {}.", url.host)); } let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
    } else { target = url.to_string(); } }
    let n = if url.tls {
        let name = rustls::pki_types::ServerName::try_from(url.host.clone()).map_err(|_| "That address cannot be checked for safety.".to_string())?;
        Net::Tls(Box::new(rustls::StreamOwned::new(rustls::ClientConnection::new(tls()?, name).map_err(|e| e.to_string())?, s)))
    } else { Net::Plain(s) };
    let mut w = Wire { n, o, start: Instant::now(), last: Instant::now() };
    let mut h = format!("{method} {target} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAccept-Encoding: identity\r\nUser-Agent: Meridian\r\n", url.authority());
    for (k, v) in headers { if v.contains(['\r', '\n']) { return Err("A header contains a line break.".into()); } h += &format!("{k}: {v}\r\n"); }
    if let Some(b) = body { h += &format!("Content-Length: {}\r\n", b.len()); } h += "\r\n";
    w.write_all(h.as_bytes()).and_then(|_| w.write_all(body.unwrap_or(b""))).and_then(|_| w.flush()).map_err(e)?;
    let mut r = BufReader::with_capacity(32768, w);
    loop {
        let mut head = vec![]; loop { let mut l = String::new(); if (&mut r).take(65536).read_line(&mut l).map_err(e)? == 0 { return Err(format!("{} closed the connection without answering.", url.host)); } let l = l.trim_end().to_string(); if l.is_empty() { break; } if head.len() > 200 { return Err("The reply was not understood.".into()); } head.push(l); }
        let st = head.first().and_then(|l| l.strip_prefix("HTTP/1.")?.split(' ').nth(1)?.parse::<u16>().ok()).ok_or("The reply was not understood.")?; if (100..200).contains(&st) { continue; }
        let headers: Vec<(String, String)> = head[1..].iter().filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_lowercase(), v.trim().into())).collect(); let g = |k: &str| headers.iter().find(|h| h.0 == k).map(|h| h.1.to_lowercase());
        let l = if method == "HEAD" || st == 204 || st == 304 { Len::Fixed(0) } else if g("transfer-encoding").is_some_and(|t| t.contains("chunked")) { Len::Chunked(0, true) } else if let Some(n) = g("content-length").and_then(|n| n.parse().ok()) { Len::Fixed(n) } else { Len::Close };
        return Ok(Reply { status: st, headers, body: Body { r, l } });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn serve(reply: &'static [u8]) -> Url {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let p = l.local_addr().unwrap().port();
        std::thread::spawn(move || { let (mut s, _) = l.accept().unwrap(); let mut b = [0; 4096]; let _ = s.read(&mut b); for c in reply.chunks(7) { let _ = s.write_all(c); let _ = s.flush(); } });
        Url::parse(&format!("http://127.0.0.1:{p}/x")).unwrap()
    }
    #[test]
    fn addresses() {
        let u = Url::parse("https://Example.com/a/b?q=1#frag").unwrap(); assert_eq!((u.host.as_str(), u.port, u.path.as_str()), ("example.com", 443, "/a/b?q=1")); assert_eq!(u.to_string(), "https://example.com/a/b?q=1");
        assert_eq!(u.join("c").unwrap().to_string(), "https://example.com/a/c"); assert_eq!(u.join("//cdn.net/z").unwrap().to_string(), "https://cdn.net/z"); assert_eq!(Url::parse("http://[::1]:8080").unwrap().to_string(), "http://[::1]:8080/");
        for b in ["ftp://x", "https://", "https://bank.com@evil.net/", "https://a b/", "https://x/\r\nEvil: 1", "file:///etc/passwd", "https://x:99999/"] { assert!(Url::parse(b).is_err(), "{b}"); }
        for p in ["10.0.0.1", "127.0.0.1", "192.168.1.1", "172.20.0.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fe80::1", "fd00::1", "::ffff:10.0.0.1"] { assert!(private(p.parse().unwrap()), "{p}"); }
        for p in ["8.8.8.8", "172.32.0.1", "2606:4700::1"] { assert!(!private(p.parse().unwrap()), "{p}"); }
    }
    #[test]
    fn bodies_and_streams() {
        let g = |r| request("GET", &serve(r), &[], None, Opts::default()).unwrap();
        assert_eq!(g(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloEXTRA").text(100), "hello"); assert_eq!(g(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 404 No\r\nConnection: close\r\n\r\ngone").status, 404);
        assert_eq!(g(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n10;x=1\r\n0123456789abcdef\r\n0\r\n\r\n").text(100), "abc0123456789abcdef");
        let mut v = vec![]; g(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n33\r\nevent: a\r\ndata: {\"x\":1}\r\n\r\n: ping\n\ndata: two\ndata: \r\n6\r\nlines\n\r\n1\r\n\n\r\n0\r\n\r\n").events(|d| { v.push(d.to_string()); true }).unwrap(); assert_eq!(v, ["{\"x\":1}", "two\nlines"]);
        assert!(g(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nff\r\nshort").events(|_| true).is_err());
    }
    #[test]
    fn stops_and_refuses() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let u = Url::parse(&format!("http://127.0.0.1:{}/", l.local_addr().unwrap().port())).unwrap();
        let o = Opts::default(); let c = o.cancel.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(300)); c.store(true, Ordering::Relaxed); });
        let t = Instant::now(); assert_eq!(request("GET", &u, &[], None, o).err().unwrap(), "stopped"); assert!(t.elapsed() < Duration::from_secs(2));
        assert!(request("GET", &u, &[], None, Opts { public_only: true, ..Default::default() }).err().unwrap().contains("local network"));
        assert!(request("GET", &u, &[("X", "a\r\nb".into())], None, Opts::default()).is_err());
    }
}
