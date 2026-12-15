//! Shared framing for the Linux guest and desktop launcher.
use crate::{MAX_FRAME, READY};
use std::io::{self, ErrorKind, Read, Write};

/// A clean EOF is allowed only between complete frames.
pub fn read_frame(mut input: impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut length = [0; 4];
    loop {
        match input.read(&mut length[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    input.read_exact(&mut length[1..])?;
    let size = u32::from_le_bytes(length) as usize;
    if size > MAX_FRAME {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "oversize serial frame",
        ));
    }
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes)?;
    Ok(Some(bytes))
}

pub fn write_frame(mut output: impl Write, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX_FRAME {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "oversize serial frame",
        ));
    }
    output.write_all(&(bytes.len() as u32).to_le_bytes())?;
    output.write_all(bytes)?;
    output.flush()
}

/// Signal readiness once the guest is ready for work. The handle must be a
/// dedicated, binary-clean stream. Diagnostics belong on a different device.
pub fn serve(
    mut stream: impl Read + Write,
    mut handle: impl FnMut(&[u8]) -> Vec<u8>,
) -> io::Result<()> {
    stream.write_all(READY)?;
    stream.flush()?;
    while let Some(request) = read_frame(&mut stream)? {
        write_frame(&mut stream, &handle(&request))?;
    }
    Ok(())
}
