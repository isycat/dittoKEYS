use build_vm::{
    MAX_FRAME, READY,
    guest::{read_frame, serve, write_frame},
};
use std::io::{self, ErrorKind, Read, Write};

#[derive(Default)]
struct Short {
    input: io::Cursor<Vec<u8>>,
    output: Vec<u8>,
}
impl Read for Short {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(1);
        self.input.read(&mut buf[..n])
    }
}
impl Write for Short {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = b.len().min(1);
        self.output.extend_from_slice(&b[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn fragmented_stream_and_multiple_requests() {
    let mut port = Short::default();
    write_frame(port.input.get_mut(), b"one").unwrap();
    write_frame(port.input.get_mut(), &[]).unwrap();
    write_frame(port.input.get_mut(), &[0, 255]).unwrap();
    serve(&mut port, |req| req.iter().rev().copied().collect()).unwrap();
    let mut out = port.output.strip_prefix(READY).unwrap();
    assert_eq!(read_frame(&mut out).unwrap().unwrap(), b"eno");
    assert!(read_frame(&mut out).unwrap().unwrap().is_empty());
    assert_eq!(read_frame(&mut out).unwrap().unwrap(), [255, 0]);
    assert_eq!(read_frame(&mut out).unwrap(), None);
}
#[test]
fn reject_truncation_and_oversize_before_body() {
    for bytes in [&[1][..], &[3, 0, 0], &[3, 0, 0, 0, 7]] {
        assert_eq!(
            read_frame(bytes).unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
    }
    assert_eq!(
        read_frame(&u32::MAX.to_le_bytes()[..]).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    let mut out = Vec::new();
    assert_eq!(
        write_frame(&mut out, &vec![0; MAX_FRAME + 1])
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
    assert!(out.is_empty());
}
