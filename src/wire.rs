//! The Wayland wire format: length-prefixed messages plus file descriptors over a Unix socket.
use std::collections::VecDeque;
use std::io;
use std::os::fd::RawFd;

pub struct Conn { pub fd: RawFd, inb: Vec<u8>, pub infds: VecDeque<RawFd>, out: Vec<u8>, outfds: Vec<RawFd> }
pub struct Msg { pub obj: u32, pub op: u16, d: Vec<u8>, p: usize }

impl Msg {
    pub fn u(&mut self) -> u32 { let v = self.d.get(self.p..self.p + 4).map_or(0, |b| u32::from_ne_bytes(b.try_into().unwrap())); self.p += 4; v }
    pub fn i(&mut self) -> i32 { self.u() as i32 }
    /// 24.8 fixed point.
    pub fn f(&mut self) -> f32 { self.i() as f32 / 256.0 }
    pub fn arr(&mut self) -> Vec<u8> {
        let n = self.u() as usize;
        let v = self.d.get(self.p..self.p.saturating_add(n)).unwrap_or(&[]).to_vec();
        self.p = self.p.saturating_add(n).saturating_add(3) & !3; v
    }
    pub fn s(&mut self) -> String { let mut v = self.arr(); if v.last() == Some(&0) { v.pop(); } String::from_utf8_lossy(&v).into_owned() }
}

#[derive(Default)]
pub struct Args(pub Vec<u8>);
pub fn a() -> Args { Args(vec![]) }
impl Args {
    pub fn u(mut self, v: u32) -> Self { self.0.extend(v.to_ne_bytes()); self }
    pub fn i(self, v: i32) -> Self { self.u(v as u32) }
    pub fn f(self, v: f32) -> Self { self.i((v * 256.0) as i32) }
    pub fn arr(mut self, v: &[u8]) -> Self { self = self.u(v.len() as u32); self.0.extend(v); while self.0.len() % 4 != 0 { self.0.push(0) } self }
    pub fn s(self, s: &str) -> Self {
        // one message is limited to 64 KiB on the wire
        let mut e = s.len().min(60000); while !s.is_char_boundary(e) { e -= 1 }
        let mut v = s.as_bytes()[..e].to_vec(); v.push(0); self.arr(&v)
    }
}

impl Conn {
    /// The program at the other end.
    pub fn pid(&self) -> i32 { let mut c = libc::ucred { pid: 0, uid: 0, gid: 0 }; let mut n = std::mem::size_of::<libc::ucred>() as u32; unsafe { libc::getsockopt(self.fd, libc::SOL_SOCKET, libc::SO_PEERCRED, &mut c as *mut _ as *mut _, &mut n); } c.pid }
    pub fn new(fd: RawFd) -> Conn {
        unsafe { let f = libc::fcntl(fd, libc::F_GETFL); libc::fcntl(fd, libc::F_SETFL, f | libc::O_NONBLOCK); libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC); }
        Conn { fd, inb: vec![], infds: VecDeque::new(), out: vec![], outfds: vec![] }
    }
    pub fn send(&mut self, obj: u32, op: u16, a: Args) {
        self.out.extend(obj.to_ne_bytes());
        self.out.extend((((a.0.len() as u32 + 8) << 16) | op as u32).to_ne_bytes());
        self.out.extend(a.0);
    }
    /// Queue a descriptor to travel with the next flushed data. Takes ownership.
    pub fn push_fd(&mut self, fd: RawFd) { self.outfds.push(fd) }
    pub fn pending(&self) -> usize { self.out.len() }
    pub fn flush(&mut self) -> io::Result<()> {
        while !self.out.is_empty() {
            let n = self.outfds.len().min(28);
            let mut iov = libc::iovec { iov_base: self.out.as_mut_ptr() as _, iov_len: self.out.len() };
            let mut cbuf = [0u64; 32];
            let r = unsafe {
                let mut m: libc::msghdr = std::mem::zeroed();
                m.msg_iov = &mut iov; m.msg_iovlen = 1;
                if n > 0 {
                    m.msg_control = cbuf.as_mut_ptr() as _; m.msg_controllen = libc::CMSG_SPACE((n * 4) as u32) as _;
                    let c = libc::CMSG_FIRSTHDR(&m);
                    (*c).cmsg_level = libc::SOL_SOCKET; (*c).cmsg_type = libc::SCM_RIGHTS; (*c).cmsg_len = libc::CMSG_LEN((n * 4) as u32) as _;
                    std::ptr::copy_nonoverlapping(self.outfds.as_ptr(), libc::CMSG_DATA(c) as *mut RawFd, n);
                }
                libc::sendmsg(self.fd, &m, libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT)
            };
            if r < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::WouldBlock { return Ok(()); }
                if e.kind() == io::ErrorKind::Interrupted { continue; }
                return Err(e);
            }
            for fd in self.outfds.drain(..n) { unsafe { libc::close(fd); } }
            self.out.drain(..r as usize);
        }
        Ok(())
    }
    /// Read what is available. Err means the peer has gone.
    pub fn fill(&mut self) -> io::Result<()> {
        let mut buf = [0u8; 16384];
        loop {
            let mut iov = libc::iovec { iov_base: buf.as_mut_ptr() as _, iov_len: buf.len() };
            let mut cbuf = [0u64; 32];
            let r = unsafe {
                let mut m: libc::msghdr = std::mem::zeroed();
                m.msg_iov = &mut iov; m.msg_iovlen = 1; m.msg_control = cbuf.as_mut_ptr() as _; m.msg_controllen = std::mem::size_of_val(&cbuf) as _;
                let r = libc::recvmsg(self.fd, &mut m, libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC);
                if r > 0 {
                    let mut c = libc::CMSG_FIRSTHDR(&m);
                    while !c.is_null() {
                        if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                            let n = ((*c).cmsg_len as usize - libc::CMSG_LEN(0) as usize) / 4;
                            for i in 0..n { self.infds.push_back(*(libc::CMSG_DATA(c) as *const RawFd).add(i)); }
                        }
                        c = libc::CMSG_NXTHDR(&m, c);
                    }
                }
                r
            };
            if r == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
            if r < 0 {
                let e = io::Error::last_os_error();
                return match e.kind() { io::ErrorKind::WouldBlock => Ok(()), io::ErrorKind::Interrupted => continue, _ => Err(e) };
            }
            self.inb.extend(&buf[..r as usize]);
            if (r as usize) < buf.len() { return Ok(()); }
        }
    }
    pub fn next(&mut self) -> Option<Msg> {
        if self.inb.len() < 8 { return None; }
        let w = |o: usize| u32::from_ne_bytes(self.inb[o..o + 4].try_into().unwrap());
        let (obj, h) = (w(0), w(4));
        let n = ((h >> 16) as usize).max(8);
        if self.inb.len() < n { return None; }
        let d = self.inb[8..n].to_vec(); self.inb.drain(..n);
        Some(Msg { obj, op: h as u16, d, p: 0 })
    }
    pub fn take_fd(&mut self) -> RawFd { self.infds.pop_front().unwrap_or(-1) }
}
impl Drop for Conn {
    fn drop(&mut self) { unsafe { for f in self.infds.drain(..).chain(self.outfds.drain(..)) { libc::close(f); } libc::close(self.fd); } }
}

pub fn memfd(size: usize) -> RawFd {
    unsafe { let fd = libc::memfd_create(b"meridian\0".as_ptr() as _, libc::MFD_CLOEXEC); if fd >= 0 && libc::ftruncate(fd, size as _) != 0 { libc::close(fd); return -1; } fd }
}
pub fn runtime_dir() -> String { std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user".into()) }

/// Send one command to init over its control socket and return the reply.
pub fn init_call(cmd: &str) -> Result<String, String> {
    use std::io::{Read, Write};
    let mut s = std::os::unix::net::UnixStream::connect("/run/init.sock").map_err(|_| "The system service is not reachable.".to_string())?;
    s.write_all(cmd.as_bytes()).and_then(|_| s.shutdown(std::net::Shutdown::Write)).map_err(|e| e.to_string())?;
    let mut r = String::new(); s.read_to_string(&mut r).map_err(|e| e.to_string())?;
    match r.split_once(' ') { Some(("ok", v)) => Ok(v.trim().into()), Some((_, v)) => Err(v.trim().into()), None if r.trim() == "ok" => Ok(String::new()), None => Err("The system service gave no answer.".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn messages_and_fds_round_trip() {
        let mut p = [0; 2];
        unsafe { assert_eq!(libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, p.as_mut_ptr()), 0) };
        let (mut x, mut y) = (Conn::new(p[0]), Conn::new(p[1]));
        x.push_fd(memfd(10)); x.send(7, 3, a().u(5).s("héllo").f(-1.5).arr(&[1, 2, 3])); x.send(8, 0, a()); x.flush().unwrap();
        y.fill().unwrap();
        let mut m = y.next().unwrap();
        assert_eq!((m.obj, m.op, m.u(), m.s(), m.f(), m.arr()), (7, 3, 5, "héllo".into(), -1.5, vec![1, 2, 3]));
        assert!(y.take_fd() >= 0); assert_eq!(y.take_fd(), -1);
        assert_eq!(y.next().unwrap().obj, 8); assert!(y.next().is_none());
        // truncated arguments must not panic
        x.send(9, 0, Args(vec![255, 255, 255, 255])); x.flush().unwrap(); y.fill().unwrap(); assert_eq!(y.next().unwrap().s(), "");
        drop(x); assert!(y.fill().is_err());
    }
}
