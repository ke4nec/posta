mod dial;
pub use dial::DialCancel;

use crate::outbox::{Error, Result};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};
use windows_sys::Win32::{Foundation::GlobalFree, Networking::WinHttp::*};

fn system_proxy(host: &str) -> Result<String> {
    // WinHTTP allocates all three strings separately with GlobalAlloc.
    let (proxy, bypass, script) = unsafe {
        let mut cfg: WINHTTP_CURRENT_USER_IE_PROXY_CONFIG = std::mem::zeroed();
        if WinHttpGetIEProxyConfigForCurrentUser(&mut cfg) == 0 {
            return Err(Error::Proxy);
        }
        let take = |p: *mut u16| {
            if p.is_null() {
                return String::new();
            }
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            GlobalFree(p.cast());
            s
        };
        (
            take(cfg.lpszProxy),
            take(cfg.lpszProxyBypass),
            take(cfg.lpszAutoConfigUrl),
        )
    };
    if bypass.split(';').any(|s| {
        s.eq_ignore_ascii_case(host)
            || s == "<local>" && !host.contains('.')
            || s.strip_prefix('*').is_some_and(|suffix| {
                host.to_ascii_lowercase()
                    .ends_with(&suffix.to_ascii_lowercase())
            })
    }) {
        return Ok(String::new());
    }
    if proxy.is_empty() && !script.is_empty() {
        return Err(Error::Proxy);
    }
    let mut options = proxy.split(';');
    for prefix in ["https=", "http=", "socks="] {
        if let Some(addr) = options.clone().find_map(|s| s.trim().strip_prefix(prefix)) {
            return Ok(format!(
                "{}://{addr}",
                if prefix == "socks=" { "socks5" } else { "http" }
            ));
        }
    }
    Ok(options
        .find(|s| !s.contains('='))
        .unwrap_or_default()
        .trim()
        .to_owned())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProxyProtocol {
    Http,
    Socks5,
}

pub struct ManualProxy {
    pub protocol: ProxyProtocol,
    pub host: String,
    pub port: u16,
}

fn valid_proxy_domain(name: &str) -> bool {
    let domain = name.strip_suffix('.').unwrap_or(name);
    domain.len() <= 253
        && domain.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

impl ManualProxy {
    pub fn new(protocol: ProxyProtocol, host: &str, port: &str) -> Result<Self> {
        let host = host.trim();
        let port = port.trim();
        if !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::Proxy);
        }
        let port = port
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .ok_or(Error::Proxy)?;
        let host = if let Ok(ip) = host.parse::<std::net::Ipv6Addr>() {
            ip.to_string()
        } else {
            if host.contains(['%', '@', '/', '\\', '?', '#']) || host.chars().any(char::is_control)
            {
                return Err(Error::Proxy);
            }
            match url::Host::parse(host).map_err(|_| Error::Proxy)? {
                url::Host::Ipv6(ip) => ip.to_string(),
                url::Host::Ipv4(ip) => ip.to_string(),
                url::Host::Domain(name) if valid_proxy_domain(&name) => name,
                _ => return Err(Error::Proxy),
            }
        };
        Ok(Self {
            protocol,
            host,
            port,
        })
    }

    pub fn parse(value: &str) -> Result<Self> {
        let (scheme, authority) = value.split_once("://").unwrap_or(("http", value));
        let protocol = match scheme.to_ascii_lowercase().as_str() {
            "http" => ProxyProtocol::Http,
            "socks5" => ProxyProtocol::Socks5,
            _ => return Err(Error::Proxy),
        };
        let authority = authority.strip_suffix('/').unwrap_or(authority);
        let (host, port) = match authority.rsplit_once(':') {
            _ if authority.ends_with(']') && protocol == ProxyProtocol::Http => (authority, "80"),
            Some((host, port)) if !host.contains(':') || host.ends_with(']') => (host, port),
            None if protocol == ProxyProtocol::Http => (authority, "80"),
            _ => return Err(Error::Proxy),
        };
        Self::new(protocol, host, port)
    }

    pub fn address(&self) -> String {
        let scheme = match self.protocol {
            ProxyProtocol::Http => "http",
            ProxyProtocol::Socks5 => "socks5",
        };
        if self.host.contains(':') {
            format!("{scheme}://[{}]:{}", self.host, self.port)
        } else {
            format!("{scheme}://{}:{}", self.host, self.port)
        }
    }
}

pub fn was_stopped(result: &std::io::Result<usize>) -> bool {
    use windows_sys::Win32::Networking::WinSock::{
        WSA_OPERATION_ABORTED, WSAEINTR, WSAENOTCONN, WSAESHUTDOWN,
    };
    match result {
        Ok(bytes) => *bytes == 0,
        Err(error) => matches!(
            error.raw_os_error(),
            Some(WSAEINTR | WSA_OPERATION_ABORTED | WSAESHUTDOWN | WSAENOTCONN)
        ),
    }
}

pub fn stop(stream: &TcpStream) {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::System::IO::CancelIoEx;

    // Shutdown prevents new reads, but an outstanding Windows recv can still be waiting.
    let _ = stream.shutdown(std::net::Shutdown::Both);
    // SAFETY: the borrowed stream keeps the socket live. This connection is being discarded.
    unsafe {
        CancelIoEx(stream.as_raw_socket() as _, std::ptr::null());
    }
}

fn tcp(host: &str, port: u16, cancel: Option<&DialCancel>) -> Result<TcpStream> {
    let socket = match cancel {
        Some(cancel) => dial::tcp(host, port, cancel)?,
        None => (host, port)
            .to_socket_addrs()?
            .find_map(|addr| TcpStream::connect_timeout(&addr, Duration::from_secs(12)).ok())
            .ok_or(Error::Network)?,
    };
    socket.set_read_timeout(Some(Duration::from_secs(25)))?;
    socket.set_write_timeout(Some(Duration::from_secs(25)))?;
    Ok(socket)
}

/// Register the connected stream with its owner before any blocking proxy exchange.
pub fn connect<S: Read + Write>(
    host: &str,
    port: u16,
    mode: &str,
    cancel: Option<&DialCancel>,
    register: impl FnOnce(TcpStream) -> Result<S>,
) -> Result<S> {
    if host.is_empty()
        || host.len() > 255
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b))
        || port == 0
    {
        return Err(Error::Invalid);
    }
    let proxy = if mode == "system" {
        system_proxy(host)?
    } else {
        mode.to_owned()
    };
    if proxy.is_empty() {
        return register(tcp(host, port, cancel)?);
    }
    let proxy = ManualProxy::parse(&proxy)?;
    let stream = tcp(&proxy.host, proxy.port, cancel).map_err(|error| match error {
        Error::Network => Error::Proxy,
        other => other,
    })?;
    let stream = register(stream)?;
    match proxy.protocol {
        ProxyProtocol::Http => tunnel(stream, host, port),
        ProxyProtocol::Socks5 => socks(stream, host, port),
    }
    .map_err(|_| Error::Proxy)
}

fn tunnel<S: Read + Write>(mut stream: S, host: &str, port: u16) -> Result<S> {
    let target = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    write!(
        stream,
        "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n"
    )?;
    let mut input = BufReader::with_capacity(1, stream);
    let mut line = String::new();
    for n in 0..100 {
        line.clear();
        (&mut input).take(4096).read_line(&mut line)?;
        if !line.ends_with("\r\n") || (n == 0 && line.split_whitespace().nth(1) != Some("200")) {
            return Err(Error::Proxy);
        }
        if line == "\r\n" {
            return Ok(input.into_inner());
        }
    }
    Err(Error::Proxy)
}

fn socks<S: Read + Write>(mut stream: S, host: &str, port: u16) -> Result<S> {
    stream.write_all(&[5, 1, 0])?;
    let mut hello = [0; 2];
    stream.read_exact(&mut hello)?;
    if hello != [5, 0] {
        return Err(Error::Proxy);
    }
    stream.write_all(&[5, 1, 0, 3, host.len() as u8])?;
    stream.write_all(host.as_bytes())?;
    stream.write_all(&port.to_be_bytes())?;
    let mut response = [0; 4];
    stream.read_exact(&mut response)?;
    if response[..3] != [5, 0, 0] {
        return Err(Error::Proxy);
    }
    let len = match response[3] {
        1 => 4,
        4 => 16,
        3 => {
            let mut n = [0];
            stream.read_exact(&mut n)?;
            n[0] as usize
        }
        _ => return Err(Error::Proxy),
    };
    stream.read_exact(&mut vec![0; len + 2])?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_validation_handles_legacy_addresses_and_rejects_ambiguous_input() {
        for (address, expected) in [
            ("Proxy.example:3128", "http://proxy.example:3128"),
            ("http://localhost/", "http://localhost:80"),
            ("SOCKS5://[::1]:1080", "socks5://[::1]:1080"),
            ("[::1]", "http://[::1]:80"),
        ] {
            assert_eq!(ManualProxy::parse(address).unwrap().address(), expected);
        }
        for invalid in [
            "",
            "http://",
            "user:pass@proxy:80",
            "http://@proxy:80",
            "http://proxy/path",
            "http://proxy?auth",
            "proxy:0",
            "proxy:65536",
            "proxy:+80",
            "proxy:80#abc",
            "ftp://proxy:23",
            "http://proxy:",
            "socks5://proxy",
            "socks5://[::1]:-1",
            "bad host",
            "127.0.0.1:80:8080",
            "proxy\r\nother:80",
            "proxy..org",
        ] {
            assert!(ManualProxy::parse(invalid).is_err(), "{invalid}");
        }
        assert_eq!(
            ManualProxy::new(ProxyProtocol::Http, "::1", "80")
                .unwrap()
                .address(),
            "http://[::1]:80"
        );
        for host in [
            "http://proxy",
            "user@proxy",
            "proxy:80",
            "proxy/example",
            "",
        ] {
            assert!(ManualProxy::new(ProxyProtocol::Http, host, "80").is_err());
        }
    }

    #[test]
    fn proxy_tunnels_forward_mail_host_and_preserve_the_server_greeting() {
        for protocol in ["http", "socks5"] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = format!("{protocol}://{}", listener.local_addr().unwrap());
            let peer = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                if protocol == "http" {
                    let request =
                        b"CONNECT imap.example:993 HTTP/1.1\r\nHost: imap.example:993\r\n\r\n";
                    let mut wire = vec![0; request.len()];
                    stream.read_exact(&mut wire).unwrap();
                    assert_eq!(wire, request);
                    stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n* OK").unwrap();
                } else {
                    let mut greeting = [0; 3];
                    stream.read_exact(&mut greeting).unwrap();
                    assert_eq!(greeting, [5, 1, 0]);
                    stream.write_all(&[5, 0]).unwrap();
                    let mut wire = [0; 19];
                    stream.read_exact(&mut wire).unwrap();
                    assert_eq!(&wire, b"\x05\x01\x00\x03\x0cimap.example\x03\xe1");
                    stream
                        .write_all(b"\x05\x00\x00\x01\x7f\x00\x00\x01\x03\xe1* OK")
                        .unwrap();
                }
            });
            let mut client = connect("imap.example", 993, &address, None, Ok).unwrap();
            let mut greeting = [0; 4];
            client.read_exact(&mut greeting).unwrap();
            assert_eq!(&greeting, b"* OK");
            peer.join().unwrap();
        }
    }
}
