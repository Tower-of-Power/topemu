// SPDX-License-Identifier: MPL-2.0
//! Tec Toy Mega Net (Brazil, 1995) — cartridge UART and host modem boundary.
//!
//! # Used in
//!
//! Mega Drive / Genesis, on the Tec Toy Mega Net cartridge. The modem
//! behind this UART is not modelled here; see the host modem in
//! `crates/top-runtime/src/meganet.rs`.
//!
//! Identification (single-source \[1]): image `Mega Net (Brazil)
//! (Program)`, 262144 bytes, SHA-1 `7969FE1B43D29B65A1E24E118F4A6FEA27437E9C`,
//! CRC32 `FAB33CC2` (computed). Header `SEGA MEGA DRIVE`, title
//! `MEGA NET`, serial `GM 00000000-00`, no `RA`. Selection is by hash
//! only: one `role=exception` row in `docs/specs/md/board-profiles.csv`
//! with `mapper=MegaNet` (source key `MN1`). The header carries nothing
//! that identifies the modem, so a header rule would be a guess. Without
//! the row the image loads as plain linear and the program waits forever
//! at "Inicializa MODEM". See `crate::profiles`.
//!
//! # Overview
//!
//! An 8250/16450-class UART, polled, no FIFO, no interrupts (single-source
//! \[1] §1: FCR never written, IER always 0, IRQ2/IRQ4 vectors are
//! `nop; rte`). The part number and its clock are not visible in the code
//! (U-0590). Cartridge behaviour comes from one document, cited as MN1
//! \[1]: our own recursive-descent disassembly of the cartridge program,
//! citing a ROM address for every routine; no emulator source was read.
//! MN1 reads the program, not the board: a claim about what the program
//! does is `single-source` (code reading); a claim about the hardware
//! behind those addresses is weaker and is marked as such. The cartridge
//! program speaks the host login, link framing and `#…#` session protocol
//! described in \[1] §3–§7. The runtime can answer login and link frames
//! locally and relay session bytes to the service, or relay the entire
//! modem stream to the reference Python server; see
//! `crates/top-runtime/src/meganet.rs`.
//!
//! The host drains the transmit queue and fills the receive queue between
//! fields. All state, including both queues, lives in one volatile
//! cartridge `MemBlock` (key 7), so snapshots, rewind and run-ahead carry
//! them. The CART scalar layout and `schemas/md.lock` do not change.
//!
//! # Register / port map
//!
//! ```text
//! Range                    Behaviour
//! $000000-$1FFFFF          ROM, linear; 256 KiB image not mirrored,
//!                          reads past it undriven (single-source [1])
//! $200001-$20000F odd      UART registers, index=(addr-$200000)/2
//! $200000-$20000F even     undriven (unknown, U-0590)
//! $200010-$3FFFFF          undriven (unknown, U-0590)
//!
//! Idx Address   Read                                  Write
//! 0   $200001   DLAB=1: DLL; else RBR (queue head,    DLAB=1: DLL;
//!               or last byte read when empty)        else THR: append TX
//! 1   $200003   DLAB=1: DLM; else IER (low 4 bits)    DLM / IER
//! 2   $200005   IIR = $01 (no interrupt pending)      ignored (no FCR)
//! 3   $200007   LCR                                   LCR; bit 7 = DLAB
//! 4   $200009   MCR (low 5 bits)                      MCR, stored only
//! 5   $20000B   LSR: bit 0 DR, bits 5-6 THRE/TEMT     ignored
//! 6   $20000D   MSR: bit 7 DCD from host modem        ignored
//! 7   $20000F   SCR                                   SCR
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Address decode.** `device_window` is `$200000–$3FFFFF`, so the ROM
//!    keeps the linear fast path (single-source \[1] Source: code only in
//!    the image). A word access drives only the low (odd) lane. A debugger
//!    peek of a register is refused (`debug_port`), because an RBR read
//!    consumes a byte. See `register`.
//! 2. **Register semantics.** DLAB (LCR bit 7) redirects indices 0 and 1
//!    to the divisor latch; with DLAB set nothing is transmitted. The
//!    program writes LCR=`$83`, DLL=`$30`, DLM=0, LCR=`$03` (single-source
//!    \[1] §1). MCR is always 0 ("DTR is never raised"); MCR is stored
//!    only — DTR/RTS drive nothing, so the modem must behave as `&D0`.
//!    Power-on: every register reads 0 except IIR (`$01`) and LSR (`$60`).
//!    The program initialises every register it uses before use. Console
//!    reset leaves the UART and both queues unchanged (U-0591). See
//!    `read` and `write`.
//! 3. **Read effect and drain.** A CPU read of RBR (DLAB=0) pops the queue
//!    head into the RBR latch. The pure bus sample (`read`) never
//!    consumes; the effect edge (`read_effect`) does. A DMA sample does
//!    not consume. The program's UART init (`$97C8`) makes 256 RBR reads
//!    in a row to drop stale bytes (single-source \[1] §1); each read
//!    pops, so the queue empties, as the program expects.
//! 4. **Queues, timing and determinism.** Both queues are 1024 bytes each
//!    ([`QUEUE`]) and live with every register in one volatile cartridge
//!    `MemBlock` (key 7), so snapshots, rewind and run-ahead carry them.
//!    There is no line-rate pacing: the program checks LSR.DR before every
//!    receive and LSR.TEMT before every send (single-source \[1] §1.1), so
//!    it does not need 2400 bit/s cadence. Bytes move only at field
//!    boundaries. A full transmit queue clears THRE/TEMT, so the program's
//!    own 20 s transmit wait applies back-pressure. The differences this
//!    makes are in U-0592.
//! 5. **Host boundary.** `top-core` has no clock, thread or socket for this
//!    device. After each completed field the runtime calls
//!    `NativeSession<Md>::meganet_exchange`, which drains the transmit
//!    queue, sets DCD and appends received bytes. Nothing changes inside a
//!    field. See `crates/top-core/src/md/machine.rs` (`meganet_exchange`).
//! 6. **Outside input.** Received bytes come from the network, so the
//!    session counts each exchange that delivers bytes as an outside write
//!    (`EnhancementClass::MachineAltering` in the integrity report), the
//!    same rule as a memory import. The exchange is refused while the
//!    integrity gate is closed. Replays and netplay do not carry modem
//!    traffic.
//!
//! # Known unknowns
//!
//! - [U-0590] — UART address decode, mirrors, even bytes, ROM mirroring, part and crystal.
//! - [U-0591] — UART power-on and reset state; whether master reset is wired to slot reset.
//! - [U-0592] — Modem line timing (no 2400 bit/s pacing) and its observable differences.
//!
//! # References
//!
//! 1. Archived project notes, *Tec Toy Mega Net (Brazil, 1995): cartridge,
//!    modem and online protocol*, `knowledge/topics/meganet-tectoy-protocol.md`
//!    (2026-12). Our own recursive-descent disassembly of the cartridge
//!    program; it cites a ROM address for every routine. No emulator
//!    source was read.
//!
//! [U-0590]: archived source
//! [U-0591]: archived source
//! [U-0592]: archived source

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

/// Pure register sample at the bus effect edge. Never consumes: RBR
/// (DLAB=0) reads the queue head, or the last byte read when the queue is
/// empty. IER and MCR read back only their low 4 and 5 bits. LSR bit 0 is
/// DR (receive queue not empty); bits 5–6 are THRE/TEMT (transmit queue
/// not full). MSR bit 7 is DCD from the host modem; other bits 0. IIR
/// always reads `$01` (no interrupt pending). See the module header.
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

/// Read side effect: an RBR read (DLAB=0) consumes the queued byte into
/// the RBR latch. This edge runs the program's 256-read init drain; the
/// pure sample in `read` and DMA samples never consume.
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

/// Register write. With DLAB set, indices 0 and 1 reach DLL/DLM and
/// nothing is transmitted. Otherwise index 0 appends to the transmit
/// queue (dropped when full, clearing THRE/TEMT). MCR is stored only:
/// DTR/RTS drive nothing. Writes to IIR, LSR and MSR are ignored.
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
