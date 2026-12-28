//! Developer preview of already packaged files. No filesystem path comes
//! from an HTTP request. Open the complete allowlist before binding a port.
#![forbid(unsafe_code)]
use std::{
    env,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    net::{TcpListener, TcpStream},
    ops::Range,
    path::Path,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
#[cfg(test)]
mod tests;

struct Asset {
    url: String,
    mime: &'static str,
    file: Mutex<File>,
    len: u64,
}

fn check_path(path: &Path, directory: bool) -> io::Result<()> {
    let m = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Also disallow junctions and other reparse points.
        if m.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("reparse point in preview path"));
        }
    }
    if m.is_symlink() || (directory && !m.is_dir()) || (!directory && !m.is_file()) {
        return Err(io::Error::other(format!(
            "unexpected file type at {}",
            path.display()
        )));
    }
    Ok(())
}

fn assets(root: &Path, image: Option<&str>) -> io::Result<Vec<Asset>> {
    let mut names = vec![
        ("index.html".to_owned(), "text/html; charset=utf-8"),
        ("dittoKEYS.png".to_owned(), "image/png"),
        (
            "configurator.js".to_owned(),
            "text/javascript; charset=utf-8",
        ),
        ("configurator_bg.wasm".to_owned(), "application/wasm"),
        ("Inter-LICENSE.txt".to_owned(), "text/plain; charset=utf-8"),
        ("RobotoFlex-LICENSE.txt".to_owned(), "text/plain; charset=utf-8"),
        ("SourceCodePro-LICENSE.txt".to_owned(), "text/plain; charset=utf-8"),
    ];
    if let Some(id) = image {
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(io::Error::other(
                "expected an image ID in DITTOKEYS_WEB_IMAGE",
            ));
        }
        names.push((format!("{id}.ext2"), "application/octet-stream"));
    }
    let target = root.join("target");
    let dir = target.join("web");
    for path in [root, &target, &dir] {
        check_path(path, true)?;
    }
    let mut result = Vec::new();
    for (name, mime) in names {
        let path = dir.join(&name);
        check_path(&path, false)
            .map_err(|e| io::Error::other(format!("{}: {e}", path.display())))?;
        let file = File::open(&path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > 2_000_000_000 {
            return Err(io::Error::other(format!(
                "invalid preview asset {}",
                path.display()
            )));
        }
        result.push(Asset {
            url: format!("/{name}"),
            mime,
            file: Mutex::new(file),
            len: meta.len(),
        });
    }
    Ok(result)
}

fn number(s: &str) -> Option<u64> {
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn byte_range(value: &str, len: u64) -> Option<Range<u64>> {
    let (unit, spec) = value.split_once('=')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (start, end) = if a.is_empty() {
        (len.saturating_sub(number(b)?), len)
    } else {
        (
            number(a)?,
            if b.is_empty() {
                len
            } else {
                number(b)?.saturating_add(1).min(len)
            },
        )
    };
    (start < end).then_some(start..end)
}

struct Request<'a> {
    url: &'a str,
    head: bool,
    range: Option<&'a str>,
}

fn parse<'a>(input: &'a str, host: &str) -> Result<Request<'a>, &'static str> {
    let bad = "400 Bad Request";
    let mut lines = input.split("\r\n");
    let mut parts = lines.next().ok_or(bad)?.split(' ');
    let method = parts.next().ok_or(bad)?;
    let url = parts.next().ok_or(bad)?;
    if parts.next() != Some("HTTP/1.1") || parts.next().is_some() {
        return Err(bad);
    }
    if !matches!(method, "HEAD" | "GET") {
        return Err("405 Method Not Allowed");
    }
    let mut range = None;
    let mut found_host = false;
    for line in lines {
        if line.is_empty() {
            break;
        }
        let (key, value) = line.split_once(':').ok_or(bad)?;
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(bad);
        }
        let value = value.trim();
        if key.eq_ignore_ascii_case("host") {
            if found_host || value != host {
                return Err(bad);
            }
            found_host = true;
        } else if key.eq_ignore_ascii_case("range") {
            if range.replace(value).is_some() {
                return Err(bad);
            }
        } else if key.eq_ignore_ascii_case("transfer-encoding")
            || (key.eq_ignore_ascii_case("content-length") && value != "0")
        {
            return Err(bad);
        } else if (key.eq_ignore_ascii_case("origin")
            && value.strip_prefix("http://") != Some(host))
            || (key.eq_ignore_ascii_case("sec-fetch-site")
                && !matches!(value, "none" | "same-origin"))
        {
            return Err("403 Forbidden");
        }
    }
    if !found_host {
        return Err(bad);
    }
    Ok(Request {
        url: if url == "/" { "/index.html" } else { url },
        head: method == "HEAD",
        range,
    })
}

fn headers(out: &mut impl Write, status: &str, len: u64) -> io::Result<()> {
    write!(
        out,
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {len}\r\n\
        Cross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Embedder-Policy: require-corp\r\n\
        Cross-Origin-Resource-Policy: same-origin\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\n"
    )
}
fn reject(out: &mut impl Write, status: &str) -> io::Result<()> {
    headers(out, status, 0)?;
    if status.starts_with("405") {
        out.write_all(b"Allow: GET, HEAD\r\n")?;
    }
    out.write_all(b"\r\n")
}

fn respond(out: &mut impl Write, assets: &[Asset], host: &str, request: &str) -> io::Result<()> {
    let req = match parse(request, host) {
        Ok(req) => req,
        Err(status) => return reject(out, status),
    };
    let Some(asset) = assets.iter().find(|a| a.url == req.url) else {
        return reject(out, "404 Not Found");
    };
    let len = asset.len;
    // RFC 9110 only applies Range to GET. HEAD describes a full GET.
    let range = if let Some(value) = req.range.filter(|_| !req.head) {
        let Some(range) = byte_range(value, len) else {
            headers(out, "416 Range Not Satisfiable", 0)?;
            return write!(out, "Content-Range: bytes */{len}\r\n\r\n");
        };
        headers(out, "206 Partial Content", range.end - range.start)?;
        write!(
            out,
            "Content-Range: bytes {}-{}/{len}\r\n",
            range.start,
            range.end - 1
        )?;
        range
    } else {
        headers(out, "200 OK", len)?;
        0..len
    };
    write!(
        out,
        "Content-Type: {}\r\nAccept-Ranges: bytes\r\n\r\n",
        asset.mime
    )?;
    if req.head {
        return Ok(());
    }
    let mut buffer = [0; 32 * 1024];
    let mut offset = range.start;
    while offset < range.end {
        let size = (range.end - offset).min(buffer.len() as u64) as usize;
        {
            let mut file = asset
                .file
                .lock()
                .map_err(|_| io::Error::other("asset unavailable"))?;
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(&mut buffer[..size])?;
        }
        out.write_all(&buffer[..size])?;
        offset += size as u64;
    }
    Ok(())
}

fn serve(mut stream: TcpStream, assets: &[Asset]) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let host = stream.local_addr()?.to_string();
    let mut reader = BufReader::new(&stream).take(16 * 1024);
    let start = Instant::now();
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        if reader.read_until(b'\n', &mut request)? == 0 || start.elapsed() > Duration::from_secs(5)
        {
            return reject(&mut stream, "400 Bad Request");
        }
    }
    let Ok(input) = std::str::from_utf8(&request) else {
        return reject(&mut stream, "400 Bad Request");
    };
    respond(&mut stream, assets, &host, input)
}

fn main() -> io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let image = env::var_os("DITTOKEYS_WEB_IMAGE")
        .map(|s| {
            s.into_string()
                .map_err(|_| io::Error::other("invalid image ID"))
        })
        .transpose()?;
    let assets = assets(root, image.as_deref())?;
    let listener = TcpListener::bind(("127.0.0.1", 8080))?;
    println!(
        "Preview at http://{}/ • Ctrl+C stops the server",
        listener.local_addr()?
    );
    // Fixed worker pool keeps speculative browser connections bounded.
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                while let Ok((stream, _)) = listener.accept() {
                    let _ = serve(stream, &assets);
                }
            });
        }
    });
    Ok(())
}
