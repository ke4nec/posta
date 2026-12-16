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

fn tcp(host: &str, port: u16) -> Result<TcpStream> {
    let timeout = Duration::from_secs(12);
    let socket = (host, port)
        .to_socket_addrs()?
        .find_map(|addr| TcpStream::connect_timeout(&addr, timeout).ok())
        .ok_or(Error::Network)?;
    socket.set_read_timeout(Some(Duration::from_secs(25)))?;
    socket.set_write_timeout(Some(Duration::from_secs(25)))?;
    Ok(socket)
}

pub fn connect(host: &str, port: u16, mode: &str) -> Result<TcpStream> {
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
        return tcp(host, port);
    }
    let uri = if proxy.contains("://") {
        proxy
    } else {
        format!("http://{proxy}")
    };
    let url = url::Url::parse(&uri).map_err(|_| Error::Proxy)?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::Proxy);
    }
    let stream = tcp(
        url.host_str().ok_or(Error::Proxy)?,
        url.port_or_known_default().ok_or(Error::Proxy)?,
    )
    .map_err(|_| Error::Proxy)?;
    match url.scheme() {
        "http" => tunnel(stream, host, port),
        "socks5" => socks(stream, host, port),
        _ => Err(Error::Proxy),
    }
    .map_err(|_| Error::Proxy)
}

fn tunnel(mut stream: TcpStream, host: &str, port: u16) -> Result<TcpStream> {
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

fn socks(mut stream: TcpStream, host: &str, port: u16) -> Result<TcpStream> {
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
