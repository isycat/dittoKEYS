use crate::{QueueError, Timing};

/// UART2, full duplex, eight data bits, no parity, one stop bit.
pub const BAUD: u32 = 115_200;
pub(super) const ACK: [u8; 3] = [0x61, 13, 10];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Frame {
    data: [u8; 10],
    len: u8,
}

impl Frame {
    pub(super) fn new(command: u8, payload: &[u8]) -> Self {
        let mut frame = Self::default();
        let check = payload.len() + 1;
        frame.data[0] = command;
        frame.data[1..check].copy_from_slice(payload);
        frame.data[check] = payload.iter().copied().fold(command, u8::wrapping_add);
        frame.len = (check + 1) as u8;
        frame
    }

    pub(super) fn control(value: u8) -> Self {
        Self::new(0xa6, &[value])
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data[..self.len as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transmission {
    Idle,
    Waiting,
    Busy,
    Sent,
    /// The peer never acknowledged this frame. The caller may need
    /// to resubmit the current key state, especially after a release.
    Expired(Frame),
}

// The reference's 24-entry circular buffer reserves one empty slot.
const CAPACITY: usize = 23;

#[derive(Default)]
pub(super) struct Queue {
    frames: [Frame; CAPACITY],
    head: usize,
    len: usize,
    sent_at: Option<u32>,
    retries: u8,
}

impl Queue {
    pub fn empty(&self) -> bool {
        self.len == 0
    }

    // A transmitted frame owns the next ACK. Let it finish before changing
    // profile, but never start another queued frame for the previous host.
    pub fn discard_unsent(&mut self) {
        let frame = self.frames[self.head].bytes();
        let release = self.len > 0
            && matches!(frame[0], 0xa1 | 0xa3)
            && frame[1..frame.len() - 1].iter().all(|&b| b == 0);
        self.len = usize::from(release || self.sent_at.is_some());
    }

    pub fn remaining(&self) -> usize {
        CAPACITY - self.len
    }

    pub fn push(&mut self, frame: Frame) -> Result<(), QueueError> {
        if self.len == CAPACITY {
            return Err(QueueError::Full);
        }
        self.frames[(self.head + self.len) % CAPACITY] = frame;
        self.len += 1;
        Ok(())
    }

    pub fn ack(&mut self) {
        if self.sent_at.take().is_some() {
            self.head = (self.head + 1) % CAPACITY;
            self.len -= 1;
            self.retries = 0;
        }
    }

    pub fn poll(
        &mut self,
        now: u32,
        timing: Timing,
        send: impl FnOnce(&[u8]) -> bool,
    ) -> Transmission {
        if self.len == 0 {
            return Transmission::Idle;
        }
        let frame = self.frames[self.head];
        if let Some(sent) = self.sent_at {
            if now.wrapping_sub(sent) < timing.retry_ms {
                return Transmission::Waiting;
            }
            if self.retries >= timing.retries {
                self.ack();
                return Transmission::Expired(frame);
            }
        }
        if !send(frame.bytes()) {
            return Transmission::Busy;
        }
        if self.sent_at.replace(now).is_some() {
            self.retries += 1;
        }
        Transmission::Sent
    }
}

#[derive(Default)]
pub(super) struct Receiver([u8; 3]);

impl Receiver {
    pub fn next(&mut self, byte: u8) -> Option<(u8, u8)> {
        self.0.rotate_left(1);
        self.0[2] = byte;
        let [kind, value, sum] = self.0;
        if self.0 == ACK || ((0x5a..=0x5c).contains(&kind) && kind.wrapping_add(value) == sum) {
            self.0.fill(0);
            Some((kind, value))
        } else {
            None
        }
    }
}
