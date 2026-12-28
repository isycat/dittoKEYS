use super::*;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = env::temp_dir().join(format!(
            "ditto-web-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let dir = root.join("target/web");
        fs::create_dir_all(&dir).unwrap();
        for name in [
            "index.html",
            "dittoKEYS.png",
            "configurator.js",
            "configurator_bg.wasm",
            "Inter-LICENSE.txt",
            "RobotoFlex-LICENSE.txt",
            "SourceCodePro-LICENSE.txt",
            "r-1.ext2",
            "other.ext2",
        ] {
            fs::write(dir.join(name), b"0123456789").unwrap();
        }
        Self(root)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
const HOST: &str = "127.0.0.1:8080";
fn request(files: &[Asset], method: &str, url: &str, headers: &str) -> String {
    let mut out = Vec::new();
    respond(
        &mut out,
        files,
        HOST,
        &format!("{method} {url} HTTP/1.1\r\nHost: {HOST}\r\n{headers}\r\n"),
    )
    .unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn isolated_and_exact_paths_only() {
    let fixture = Fixture::new();
    let files = assets(&fixture.0, None).unwrap();
    for (url, mime) in [
        ("/", "text/html"),
        ("/index.html", "text/html"),
        ("/dittoKEYS.png", "image/png"),
        ("/configurator.js", "text/javascript"),
        ("/configurator_bg.wasm", "application/wasm"),
        ("/Inter-LICENSE.txt", "text/plain; charset=utf-8"),
        ("/RobotoFlex-LICENSE.txt", "text/plain; charset=utf-8"),
        ("/SourceCodePro-LICENSE.txt", "text/plain; charset=utf-8"),
    ] {
        let r = request(&files, "GET", url, "");
        assert!(r.starts_with("HTTP/1.1 200"));
        assert!(r.contains(&format!("Content-Type: {mime}")));
        assert!(r.contains("Cross-Origin-Opener-Policy: same-origin\r\n"));
        assert!(r.contains("Cross-Origin-Embedder-Policy: require-corp\r\n"));
        assert!(r.ends_with("\r\n\r\n0123456789"));
    }
    for url in [
        "/r-1.ext2",
        "/other.ext2",
        "/../Cargo.toml",
        "//index.html",
        "/index.html?x",
        "/%2e%2e/index.html",
        "/..\\index.html",
        "/index.html:secret",
        "/INDEX.HTML",
    ] {
        assert!(request(&files, "GET", url, "").starts_with("HTTP/1.1 404"));
    }
    for id in ["", ".", "../r-1", "bad\\name", "a.ext2", "a:b", "missing"] {
        assert!(assets(&fixture.0, Some(id)).is_err());
    }
    assert!(parse("GET / HTTP/1.1\r\nHost: evil.test\r\n\r\n", HOST).is_err());
    for extra in [
        "Host: evil.test",
        "Origin: http://evil.test",
        "Sec-Fetch-Site: cross-site",
        "Content-Length: 1",
        "Transfer-Encoding: chunked",
    ] {
        assert!(request(&files, "GET", "/", &format!("{extra}\r\n")).starts_with("HTTP/1.1 4"));
    }
    assert!(request(&files, "POST", "/", "").starts_with("HTTP/1.1 405"));
}

#[test]
fn explicit_disk_ranges() {
    let fixture = Fixture::new();
    let files = assets(&fixture.0, Some("r-1")).unwrap();
    assert!(request(&files, "GET", "/other.ext2", "").starts_with("HTTP/1.1 404"));
    for (spec, range, body) in [
        ("0-0", "0-0", "0"),
        ("3-5", "3-5", "345"),
        ("7-", "7-9", "789"),
        ("-2", "8-9", "89"),
        ("8-50", "8-9", "89"),
        ("-20", "0-9", "0123456789"),
    ] {
        let r = request(
            &files,
            "GET",
            "/r-1.ext2",
            &format!("range: bytes={spec}\r\n"),
        );
        assert!(r.starts_with("HTTP/1.1 206"));
        assert!(r.contains(&format!("Content-Range: bytes {range}/10\r\n")));
        assert!(r.contains(&format!("Content-Length: {}\r\n", body.len())));
        assert!(r.ends_with(&format!("\r\n\r\n{body}")));
    }
    for spec in [
        "-0",
        "-",
        "10-",
        "4-2",
        "0-0,4-7",
        "a-9",
        "+1-",
        "18446744073709551616-",
    ] {
        let r = request(
            &files,
            "GET",
            "/r-1.ext2",
            &format!("Range: bytes={spec}\r\n"),
        );
        assert!(r.starts_with("HTTP/1.1 416"));
        assert!(r.ends_with("Content-Range: bytes */10\r\n\r\n"));
    }
    assert!(
        request(
            &files,
            "GET",
            "/r-1.ext2",
            "Range: bytes=0-1\r\nRange: bytes=2-3\r\n"
        )
        .starts_with("HTTP/1.1 400")
    );
    let head = request(&files, "HEAD", "/r-1.ext2", "Range: bytes=0-2\r\n");
    assert!(
        head.starts_with("HTTP/1.1 200")
            && head.contains("Content-Length: 10\r\n")
            && head.ends_with("\r\n\r\n")
    );
}

#[test]
fn rejects_symlink_assets() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink as symlink_file;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file;
    let fixture = Fixture::new();
    let dir = fixture.0.join("target/web");
    let result = symlink_file(dir.join("other.ext2"), dir.join("linked.ext2"));
    #[cfg(windows)]
    if result
        .as_ref()
        .is_err_and(|e| e.raw_os_error() == Some(1314))
    {
        eprintln!("Windows disallows symlink creation without developer mode");
        return;
    }
    result.unwrap();
    assert!(assets(&fixture.0, Some("linked")).is_err());
    #[cfg(unix)]
    use std::os::unix::fs::symlink as symlink_dir;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_dir;
    let moved = fixture.0.join("original-web");
    fs::rename(&dir, &moved).unwrap();
    symlink_dir(&moved, &dir).unwrap();
    assert!(assets(&fixture.0, None).is_err());
}

#[test]
fn real_loopback_request_stops_after_one_connection() {
    let fixture = Fixture::new();
    let files = assets(&fixture.0, Some("r-1")).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let mut client = TcpStream::connect(addr).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        client,
        "GET /r-1.ext2 HTTP/1.1\r\nHost: {addr}\r\nRange: bytes=1-3\r\n\r\n"
    )
    .unwrap();
    serve(listener.accept().unwrap().0, &files).unwrap();
    drop(listener);
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 206") && response.ends_with("\r\n\r\n123"));
}
