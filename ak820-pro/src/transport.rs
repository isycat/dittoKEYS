use crate::{Dispatcher, Output, Transmission, uart::ACK};
use sn32f290::{Registers, Rx, Uart2};

/// One complete keyboard command at a time. Inbound status acknowledgements
/// take priority at frame boundaries, never in the middle of a report.
pub struct Link<R> {
    uart: Uart2<R>,
    bytes: [u8; 10],
    next: usize,
    len: usize,
    replies: u16,
    pub line_errors: u32,
}

impl<R: Registers> Link<R> {
    pub fn new(uart: Uart2<R>) -> Self {
        Self {
            uart,
            bytes: [0; 10],
            next: 0,
            len: 0,
            replies: 0,
            line_errors: 0,
        }
    }

    fn enqueue(&mut self, bytes: &[u8]) -> bool {
        if self.next != self.len || bytes.len() > self.bytes.len() {
            return false;
        }
        self.bytes[..bytes.len()].copy_from_slice(bytes);
        self.next = 0;
        self.len = bytes.len();
        true
    }

    /// Run between scans or small LCD tiles, at least once per UART byte
    /// (about 87 µs) for continuous throughput. Never spin on a busy UART.
    pub fn poll(
        &mut self,
        d: &mut Dispatcher,
        now: u32,
        locks: u8,
        usb: impl FnMut(Output) -> bool,
    ) -> Transmission {
        // Bound time even if a noisy peer continuously supplies bytes.
        for _ in 0..16 {
            let tx = self.bytes[..self.len].get(self.next).copied();
            let (rx, accepted) = self.uart.step(tx);
            self.next += usize::from(accepted);
            match rx {
                Rx::Byte(b) => {
                    if d.receive(b, now).is_some() {
                        self.replies = self.replies.saturating_add(1);
                    }
                }
                Rx::Error => {
                    self.line_errors = self.line_errors.saturating_add(1);
                    d.line_error();
                }
                Rx::Empty if !accepted => break,
                Rx::Empty => {}
            }
            if self.replies != 0 && self.enqueue(&ACK) {
                self.replies -= 1;
            }
        }
        d.poll(now, locks, usb, |frame| self.enqueue(frame))
    }
}
