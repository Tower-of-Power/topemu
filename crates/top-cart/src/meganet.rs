// SPDX-License-Identifier: MPL-2.0
//! Tec Toy Mega Net modem UART (`docs/specs/md/meganet.md`).
//!
//! An 8250/16450-class UART on the odd bytes of `$200001`-`$20000F`. The
//! modem behind it is not modelled here: the host drains the transmit queue
//! and fills the receive queue between fields. All state, including both
//! queues, lives in one volatile block so that it is part of every snapshot.

use top_state::MemBlock;

/// First and last bus byte decoded as UART registers (odd lane only).
pub(crate) const FIRST: u32 = 0x20_0000;
pub(crate) const LAST: u32 = 0x20_000f;

/// Bytes queued in each direction. A full transmit queue clears THRE/TEMT,
/// so the guest's own transmit wait applies back-pressure.
pub const QUEUE: usize = 1024;

// Register and queue-control bytes at the start of the block.
const RBR: usize = 0;
const IER: usize = 1;
const LCR: usize = 2;
const MCR: usize = 3;
const SCR: usize = 4;
const DLL: usize = 5;
const DLM: usize = 6;
const MSR: usize = 7;
const RX_HEAD: usize = 8;
const RX_LEN: usize = 10;
const TX_HEAD: usize = 12;
const TX_LEN: usize = 14;
const RX_BASE: usize = 16;
const TX_BASE: usize = RX_BASE + QUEUE;
pub(crate) const LEN: usize = TX_BASE + QUEUE;

const DLAB: u8 = 0x80;
const LSR_DR: u8 = 0x01;
const LSR_THRE_TEMT: u8 = 0x60;
const MSR_DCD: u8 = 0x80;
/// IIR with no interrupt pending (16450: FIFO bits read 0).
const IIR_NONE: u8 = 0x01;

/// Register index of a decoded odd-lane byte address, `None` elsewhere.
pub(crate) fn register(addr: u32) -> Option<usize> {
    (addr & 1 == 1 && (FIRST..=LAST).contains(&addr)).then(|| ((addr - FIRST) >> 1) as usize)
}

fn byte(mem: &MemBlock, at: usize) -> u8 {
    mem.get(at).unwrap_or(0)
}

fn word(mem: &MemBlock, at: usize) -> usize {
    usize::from(u16::from_le_bytes([byte(mem, at), byte(mem, at + 1)]))
}

fn put(mem: &mut MemBlock, at: usize, value: u8) {
    let _ = mem.set(at, value);
}

fn put_word(mem: &mut MemBlock, at: usize, value: usize) {
    let value = u16::try_from(value).unwrap_or(u16::MAX).to_le_bytes();
    let _ = mem.write(at, &value);
}

/// Queue head and length, clamped so a damaged block can never index out
/// of its ring.
fn queue(mem: &MemBlock, head: usize, len: usize) -> (usize, usize) {
    (word(mem, head) % QUEUE, word(mem, len).min(QUEUE))
}

fn rx(mem: &MemBlock) -> (usize, usize) {
    queue(mem, RX_HEAD, RX_LEN)
}

fn tx(mem: &MemBlock) -> (usize, usize) {
    queue(mem, TX_HEAD, TX_LEN)
}

fn dlab(mem: &MemBlock) -> bool {
    byte(mem, LCR) & DLAB != 0
}

/// Pure register sample at the bus effect edge.
pub(crate) fn read(mem: &MemBlock, index: usize) -> u8 {
    let (rx_head, rx_len) = rx(mem);
    match index {
        0 if dlab(mem) => byte(mem, DLL),
        // RBR holds the byte at the queue head, or the last byte read.
        0 if rx_len != 0 => byte(mem, RX_BASE + rx_head),
        0 => byte(mem, RBR),
        1 if dlab(mem) => byte(mem, DLM),
        1 => byte(mem, IER) & 0x0f,
        2 => IIR_NONE,
        3 => byte(mem, LCR),
        4 => byte(mem, MCR) & 0x1f,
        5 => {
            let ready = if tx(mem).1 < QUEUE { LSR_THRE_TEMT } else { 0 };
            let data = if rx_len != 0 { LSR_DR } else { 0 };
            ready | data
        }
        6 => byte(mem, MSR),
        _ => byte(mem, SCR),
    }
}

/// Read side effect: an RBR read consumes the queued byte.
pub(crate) fn read_effect(mem: &mut MemBlock, index: usize) {
    if index != 0 || dlab(mem) {
        return;
    }
    let (head, len) = rx(mem);
    if len == 0 {
        return;
    }
    let value = byte(mem, RX_BASE + head);
    put(mem, RBR, value);
    put_word(mem, RX_HEAD, (head + 1) % QUEUE);
    put_word(mem, RX_LEN, len - 1);
}

pub(crate) fn write(mem: &mut MemBlock, index: usize, value: u8) {
    match index {
        0 if dlab(mem) => put(mem, DLL, value),
        0 => {
            let (head, len) = tx(mem);
            if len < QUEUE {
                put(mem, TX_BASE + (head + len) % QUEUE, value);
                put_word(mem, TX_LEN, len + 1);
            }
        }
        1 if dlab(mem) => put(mem, DLM, value),
        1 => put(mem, IER, value),
        3 => put(mem, LCR, value),
        4 => put(mem, MCR, value),
        7 => put(mem, SCR, value),
        // FCR does not exist on a 16450; LSR and MSR are read-only here.
        _ => {}
    }
}

/// Append received bytes; returns how many fitted.
pub(crate) fn push_rx(mem: &mut MemBlock, bytes: &[u8]) -> usize {
    let (head, len) = rx(mem);
    let accepted = bytes.len().min(QUEUE - len);
    for (offset, &value) in bytes[..accepted].iter().enumerate() {
        put(mem, RX_BASE + (head + len + offset) % QUEUE, value);
    }
    if accepted != 0 {
        put_word(mem, RX_LEN, len + accepted);
    }
    accepted
}

/// Free space in the receive queue.
pub(crate) fn rx_free(mem: &MemBlock) -> usize {
    QUEUE - rx(mem).1
}

/// Move every transmitted byte to `out`, oldest first.
pub(crate) fn take_tx(mem: &mut MemBlock, out: &mut alloc::vec::Vec<u8>) {
    let (head, len) = tx(mem);
    if len == 0 {
        return;
    }
    out.extend((0..len).map(|offset| byte(mem, TX_BASE + (head + offset) % QUEUE)));
    put_word(mem, TX_HEAD, 0);
    put_word(mem, TX_LEN, 0);
}

/// Data carrier detect, MSR bit 7. Delta bits are not modelled.
pub(crate) fn set_carrier(mem: &mut MemBlock, carrier: bool) {
    if (byte(mem, MSR) & MSR_DCD != 0) != carrier {
        put(mem, MSR, if carrier { MSR_DCD } else { 0 });
    }
}
