//! Offline GMMK Pro reference recognition and STM32 ROM DFU readback.
//! A reference match identifies the bytes, not the physical board.
//! See ST AN3156 sections 4 and 5 for the control transfer sequence.
use crate::update::fingerprint::sha256;
use alloc::{vec, vec::Vec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reference {
    Rev1Ansi,
    Rev1AnsiEmDash,
    Rev1Iso,
    Rev2Ansi,
    Rev2Iso,
}

use Reference::*;
// The five original application images share USB IDs or vector values.
// Only exact length and SHA-256 matches are known references.
const IMAGES: [(Reference, usize, [u32; 8]); 5] = [
    (
        Rev1Ansi,
        57692,
        [
            0xc657a5f1, 0x60b0baf6, 0x1034a013, 0x12ebb803, 0x0b2b51c3, 0x20d089de, 0x14de683c,
            0x46942db2,
        ],
    ),
    (
        Rev1AnsiEmDash,
        59692,
        [
            0xca5a9795, 0x9c872dc0, 0x67f4c087, 0x29548005, 0x58675df2, 0x280eda38, 0xc193c5ac,
            0x6c204479,
        ],
    ),
    (
        Rev1Iso,
        57712,
        [
            0x6c12654d, 0x39cd58e7, 0xfdfa9bc3, 0xf5c6898d, 0x56715224, 0x7afa7c70, 0x16d32646,
            0x2328903a,
        ],
    ),
    (
        Rev2Ansi,
        54352,
        [
            0xefb2c041, 0x2a8b7dea, 0xf7d8952f, 0x21aebc2e, 0xaae1ade7, 0x74611374, 0x136fea22,
            0x738461cf,
        ],
    ),
    (
        Rev2Iso,
        54360,
        [
            0x3405e2ba, 0xfb4fe89d, 0xd610e2f4, 0x47617df8, 0x85269cdb, 0x1a05929d, 0xd9122032,
            0xcf36b816,
        ],
    ),
];

pub fn reference(image: &[u8]) -> Option<Reference> {
    IMAGES.iter().find_map(|&(id, len, digest)| {
        (len == image.len() && sha256(image) == digest).then_some(id)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Interface,
    WrongBoard,
    UnknownImage,
    Transport,
    ShortReply,
    Status(u8),
    State(u8),
    Timeout,
    Mismatch(usize),
}

pub fn rev1_ansi(image: &[u8]) -> Result<Reference, Error> {
    match reference(image) {
        Some(id @ (Rev1Ansi | Rev1AnsiEmDash)) => Ok(id),
        Some(_) => Err(Error::WrongBoard),
        None => Err(Error::UnknownImage),
    }
}

/// Values from the selected USB alternate setting and DFU functional
/// descriptor. The caller must exclusively claim that interface.
pub struct Interface<'a> {
    pub usb_id: (u16, u16),
    pub class: [u8; 3],
    pub alternate: u8,
    pub name: &'a str,
    pub functional: &'a [u8],
}

impl Interface<'_> {
    fn transfer(&self) -> Result<usize, Error> {
        let [9, 0x21, attributes, _, _, lo, hi, 0x1a, 1] = *self.functional else {
            return Err(Error::Interface);
        };
        let size = usize::from(u16::from_le_bytes([lo, hi]));
        // Restrict addresses to internal flash. In particular, never
        // select option bytes, RAM or device-wide erase commands.
        let mut parts = self.name.split('/').map(str::trim);
        if self.usb_id != (0x0483, 0xdf11)
            || self.class != [0xfe, 1, 2]
            || self.alternate != 0
            || attributes & 3 != 3
            || !matches!(size, 1024 | 2048)
            || parts.next() != Some("@Internal Flash")
            || parts.next() != Some("0x08000000")
            || !matches!(parts.next(), Some("128*002Kg" | "064*002Kg"))
            || parts.next().is_some()
        {
            return Err(Error::Interface);
        }
        Ok(size)
    }
}

/// Class requests on the claimed interface. Control transfers must have a
/// bounded timeout. No transport is opened by this library.
#[allow(async_fn_in_trait)]
pub trait Control {
    async fn input(&mut self, request: u8, value: u16, bytes: &mut [u8]) -> Result<usize, Error>;
    async fn output(&mut self, request: u8, value: u16, bytes: &[u8]) -> Result<usize, Error>;
    async fn wait_ms(&mut self, ms: u32);
}

fn exact(n: usize, expected: usize) -> Result<(), Error> {
    if n != expected {
        Err(Error::ShortReply)
    } else {
        Ok(())
    }
}

async fn state(link: &mut impl Control, expected: u8) -> Result<(), Error> {
    let mut reply = [0];
    exact(link.input(5, 0, &mut reply).await?, 1)?;
    if reply[0] != expected {
        return Err(Error::State(reply[0]));
    }
    Ok(())
}

async fn idle(link: &mut impl Control) -> Result<(), Error> {
    exact(link.output(6, 0, &[]).await?, 0)?;
    state(link, 2).await
}

async fn address(link: &mut impl Control) -> Result<(), Error> {
    // GETSTATUS can execute a pending download. Check GETSTATE first.
    state(link, 2).await?;
    let command = [0x21, 0, 0, 0, 8];
    exact(link.output(1, 0, &command).await?, command.len())?;
    let mut budget = 1000;
    for _ in 0..32 {
        let mut reply = [0; 6];
        exact(link.input(3, 0, &mut reply).await?, 6)?;
        let [status, a, b, c, current, _] = reply;
        if status != 0 {
            return Err(Error::Status(status));
        }
        match current {
            4 => {
                let delay = u32::from_le_bytes([a, b, c, 0]).max(1);
                if delay > budget {
                    return Err(Error::Timeout);
                }
                budget -= delay;
                link.wait_ms(delay).await;
            }
            5 => return idle(link).await,
            _ => return Err(Error::State(current)),
        }
    }
    Err(Error::Timeout)
}

/// Compare an exact, known rev1 ANSI application to a ROM upload. Request
/// full blocks even for the final fragment: ST multiplies the block index
/// by the request length. Keep the rest of the final erase page intact.
pub async fn verify_installed(
    link: &mut impl Control,
    interface: &Interface<'_>,
    expected: &[u8],
) -> Result<Vec<u8>, Error> {
    let size = interface.transfer()?;
    rev1_ansi(expected)?;
    let mut bytes = vec![0; expected.len().next_multiple_of(2048)];
    upload(link, size, &mut bytes).await?;
    if let Some(i) = expected.iter().zip(&bytes).position(|(a, b)| a != b) {
        return Err(Error::Mismatch(i));
    }
    Ok(bytes)
}

async fn upload(link: &mut impl Control, size: usize, bytes: &mut [u8]) -> Result<(), Error> {
    address(link).await?;
    for (index, block) in bytes.chunks_exact_mut(size).enumerate() {
        let count = link.input(2, 2 + index as u16, block).await?;
        if count != size {
            // A short transfer may have ended the upload on the device.
            // Abort only a confirmed upload so a fresh read can set its
            // address again. Never acknowledge a pending download here.
            if state(link, 9).await.is_ok() {
                idle(link).await?;
            }
            return Err(Error::ShortReply);
        }
        state(link, 9).await?;
    }
    idle(link).await
}

#[cfg(test)]
mod tests;
