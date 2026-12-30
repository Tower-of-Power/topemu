// SPDX-License-Identifier: MPL-2.0
//! AMD `Am79C973` (`PCnet-FAST III`) on Sega `NetDIMM`
//!
//! # Used in
//! Ethernet option on NAOMI and NAOMI 2 DIMM stacks \[1]\[2].
//!
//! # Overview
//! The DIMM SH-4 programs PCI and owns the frame buffers. The optional
//! peer supplies complete Ethernet frames on the Arcade grid and observes
//! TX. It cannot write game memory, process boot commands or assert reset.
//! Firmware owns ordering, retransmission and the mailbox \[1].
//!
//! # Register / port map
//! ```text
//! PCI config 2000 ID, 2004 command (MEM:1 MASTER:2)
//!            2014 memory BAR (32 bytes in C1xxxxxx)
//! Word ports +10 CSR data, +12 RAP index, +14 reset (read), +16 BCR data
//! BCR20 software style 2, CSR1/2 initialization address low/high
//! CSR0 low  INIT STRT STOP TDMD TXON RXON IENA INTR (bits 0..7)
//!      high IDON TINT RINT MERR MISS (8..12, write one to clear), ERR (15)
//! Init +02 RX/TX log2 lengths (7:4/15:12), +14/+18 RX/TX PCI bases
//! Ring entry (16 bytes, little endian)
//!   +00 PCI buffer address, +04 negative length, +06 status
//!   +08 received count including FCS, +0c reserved
//!   status OWN:15 ERR:14 STP:9 ENP:8
//! ```
//!
//! # Behaviour and quirks
//! 1. The board and firmware history are single-source \[2]. Firmware
//!    3.01 introduces network boot. Installing flash alone attaches no peer.
//! 2. Word mode, software style 2, one buffer per frame, demand TX and
//!    prefiltered RX form the diagnostic subset of the chip contract
//!    \[3]\[4]. Only local and bridge RAM are DMA targets. Return ownership
//!    after payload and count. RX starvation latches MISS. Bad DMA stops
//!    both engines without touching the offending buffer.
//! 3. Peer timestamps are end-of-frame edges. Ties follow input order,
//!    before TX. STOP cancels pending TX. It never rewinds the wire.
//!    A provisional local bus grant separates TX descriptors \[1].
//!
//! # Known unknowns
//! - U-5851 PCI grant timing.
//! - U-5853 retention beyond a host-only reset.
//! - U-5854 option wiring, firmware access modes and IRQ routing.
//!
//! # References
//! - \[1] `docs/research/naomi/README.md:306-325,376-389`,
//!   `docs/research/naomi/plan.md:234-274,426-430`.
//! - \[2] MAME contributors, `163c0f30944484b8689670514e2d4e06ffbf1f40`,
//!   `src/mame/sega/naomigd.cpp:14-49,77-86,1109-1122` (single-source).
//! - \[3] AMD, `Am79C973/Am79C975` data sheet, register access,
//!   `CSR0-2`, `BCR20`, initialization block and descriptor rings
//!   (official chip contract, board use unverified).
//! - \[4] Linux v6.12, `drivers/net/ethernet/amd/pcnet32.c:180-238,338-378,`
//!   `974-1057,1200-1201,1290-1292,1663-1664,1860-1861,1903-1911`
//!   (driver comparison).

use super::{
    Error,
    bridge::{Ram, local_range},
};
use crate::io::BUS_PERIOD;
use alloc::{sync::Arc, vec::Vec};
use sha2::{Digest, Sha256};

// Leave room for a final PCI grant at every accepted cut.
pub(super) const HORIZON: u64 = u64::MAX - BUS_PERIOD;

const IDON: u16 = 0x0100;
const TINT: u16 = 0x0200;
const RINT: u16 = 0x0400;
const MERR: u16 = 0x0800;
const MISS: u16 = 0x1000;
const CAUSES: u16 = IDON | TINT | RINT | MERR | MISS;
const OWN: u32 = 0x8000_0000;
const PACKET: u32 = 0x0300_0000;

/// One wire event. Supply Ethernet header and payload without preamble or
/// FCS. Repeat the same bytes at another tick to replay a duplicate.
#[derive(Clone, Debug)]
pub enum Input {
    Frame(Arc<[u8]>),
    Lost,
    Link(bool),
}

/// Immutable script in absolute Arcade ticks. Stable order breaks ties.
pub struct OfflinePeer {
    events: Vec<(u64, Input)>,
    digest: [u8; 32],
}

impl OfflinePeer {
    /// # Errors
    /// Rejects backwards timestamps, unreachable edges and invalid frame sizes.
    pub fn new(events: Vec<(u64, Input)>) -> Result<Self, Error> {
        let mut previous = 0;
        let mut hash = Sha256::new();
        for (tick, event) in &events {
            if *tick < previous || *tick >= HORIZON {
                return Err(Error::TickOverflow);
            }
            previous = *tick;
            hash.update(tick.to_le_bytes());
            match event {
                Input::Frame(bytes) => {
                    let len = frame_len(bytes)?;
                    hash.update(len.to_le_bytes());
                    hash.update(bytes);
                }
                Input::Lost => hash.update([0, 0]),
                Input::Link(up) => hash.update([1, u8::from(*up)]),
            }
        }
        Ok(Self {
            events,
            digest: hash.finalize().into(),
        })
    }
}

fn frame_len(bytes: &[u8]) -> Result<u16, Error> {
    u16::try_from(bytes.len())
        .ok()
        .filter(|n| (60..=1514).contains(n))
        .ok_or(Error::TransferLength)
}

fn fcs(bytes: &[u8]) -> [u8; 4] {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 0x01 == 0 { 0 } else { 0xedb8_8320 };
        }
    }
    (!crc).to_le_bytes()
}

fn read_word(ram: &Ram, addr: u32) -> u32 {
    u32::from_le_bytes([0, 1, 2, 3].map(|i| ram.read(addr + i)))
}

fn write_word(ram: &mut Ram, addr: u32, word: u32) {
    for (at, byte) in (addr..).zip(word.to_le_bytes()) {
        ram.write(at, byte, false);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Ring {
    base: u32,
    slots: u32,
    head: u32,
}

impl Ring {
    fn new(base: u32, order: u32) -> Result<Self, Error> {
        let ring = Self {
            base,
            slots: 1 << order,
            head: 0,
        };
        if !ring.valid() {
            return Err(Error::Descriptor);
        }
        Ok(ring)
    }

    fn valid(self) -> bool {
        self.base % 16 == 0
            && self.slots.is_power_of_two()
            && self.slots <= 512
            && self.head < self.slots
            && local_range(self.base, self.slots * 16)
    }

    fn address(self) -> u32 {
        self.base + self.head * 16
    }

    fn fetch(self, ram: &Ram) -> Result<Option<Buffer>, Error> {
        let addr = self.address();
        let flags = read_word(ram, addr + 4);
        if flags & OWN == 0 {
            return Ok(None);
        }
        let base = read_word(ram, addr);
        let len = 0x1000 - (flags & 0x0fff);
        if flags & 0xf000 != 0xf000 || !local_range(base, len) {
            return Err(Error::Descriptor);
        }
        Ok(Some(Buffer { base, len, flags }))
    }

    fn complete(&mut self, ram: &mut Ram, flags: u32, result: u32) {
        let addr = self.address();
        write_word(ram, addr + 8, result);
        write_word(ram, addr + 4, flags & !OWN);
        self.head = (self.head + 1) % self.slots;
    }
}

struct Buffer {
    base: u32,
    len: u32,
    flags: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Rings {
    rx: Ring,
    tx: Ring,
}

impl Rings {
    fn load(ram: &Ram, addr: u32) -> Result<Self, Error> {
        if addr % 4 != 0 || !local_range(addr, 28) {
            return Err(Error::Descriptor);
        }
        let mode = read_word(ram, addr);
        if mode & 0x03 != 0 {
            return Err(Error::Descriptor);
        }
        Ok(Self {
            rx: Ring::new(read_word(ram, addr + 20), (mode >> 20) & 0x0f)?,
            tx: Ring::new(read_word(ram, addr + 24), mode >> 28)?,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Controller {
    rap: u16,
    style: u16,
    init: u32,
    causes: u16,
    enabled: bool,
    running: bool,
    rings: Option<Rings>,
    demand: Option<u64>,
}

impl Controller {
    fn status(&self) -> u16 {
        let mut status = self.causes;
        if self.causes & (MISS | MERR) != 0 {
            status |= 0x8000;
        }
        if self.causes != 0 {
            status |= 0x80;
        }
        if self.enabled {
            status |= 0x40;
        }
        status
            | if self.running {
                0x32
            } else if self.rings.is_some() {
                0x01
            } else {
                0x04
            }
    }

    fn stop(&mut self) {
        self.running = false;
        self.demand = None;
        self.rings = None;
    }

    fn control(&mut self, value: u16, ram: &Ram) -> Result<(), Error> {
        if value & 0x04 != 0 {
            self.stop();
            self.causes = 0;
            self.enabled = false;
            return Ok(());
        }
        if value & 0x01 != 0 {
            if self.running || self.style != 2 {
                return Err(Error::NotReady);
            }
            self.rings = Some(Rings::load(ram, self.init)?);
            self.causes = (self.causes & !MERR) | IDON;
        }
        if value & 0x02 != 0 && self.rings.is_none() {
            return Err(Error::NotReady);
        }
        if value & 0x02 != 0 {
            self.running = true;
        }
        if value & 0x08 != 0 && self.running {
            self.demand.get_or_insert(BUS_PERIOD);
        }
        self.causes &= !(value & CAUSES);
        self.enabled = value & 0x40 != 0;
        Ok(())
    }

    fn receive(&mut self, ram: &mut Ram, bytes: &[u8]) -> Result<(), Error> {
        let ring = &mut self.rings.as_mut().ok_or(Error::NotReady)?.rx;
        let Some(buffer) = ring.fetch(ram)? else {
            self.causes |= MISS;
            return Ok(());
        };
        let count = u32::from(frame_len(bytes)?) + 4;
        if count > buffer.len {
            // Single-buffer diagnostic: report overflow without writing past it.
            ring.complete(ram, (buffer.flags & 0xffff) | 0x5200_0000, 0);
        } else {
            let frame = bytes.iter().copied().chain(fcs(bytes));
            for (addr, byte) in (buffer.base..).zip(frame) {
                ram.write(addr, byte, false);
            }
            ring.complete(ram, (buffer.flags & 0xffff) | PACKET, count);
        }
        self.causes |= RINT;
        Ok(())
    }

    fn transmit(&mut self, ram: &mut Ram, link: bool) -> Result<Option<Vec<u8>>, Error> {
        self.demand = None;
        let ring = &mut self.rings.as_mut().ok_or(Error::NotReady)?.tx;
        let Some(buffer) = ring.fetch(ram)? else {
            return Ok(None);
        };
        if buffer.flags & PACKET != PACKET || !(60..=1514).contains(&buffer.len) {
            return Err(Error::Descriptor);
        }
        let frame = if link {
            let bytes = (buffer.base..buffer.base + buffer.len)
                .map(|a| ram.read(a))
                .collect();
            ring.complete(ram, buffer.flags, 0);
            Some(bytes)
        } else {
            ring.complete(ram, buffer.flags | 0x4000_0000, 0x0800_0000);
            None
        };
        self.causes |= TINT;
        self.demand = Some(BUS_PERIOD);
        Ok(frame)
    }
}

/// Live PCI function and replay cursor. Guest writes go through the bridge.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Nic {
    digest: [u8; 32],
    bar: u32,
    command: u32,
    controller: Controller,
    cursor: usize,
    link: bool,
    transmitted: u64,
    last_tx: Vec<u8>,
}

impl Nic {
    pub(super) fn new(peer: &OfflinePeer) -> Self {
        Self {
            digest: peer.digest,
            bar: 0xc100_0000,
            command: 0,
            controller: Controller::default(),
            cursor: 0,
            link: true,
            transmitted: 0,
            last_tx: Vec::new(),
        }
    }

    #[must_use]
    pub fn interrupt(&self) -> bool {
        self.controller.enabled && self.controller.causes != 0
    }

    #[must_use]
    pub const fn link_up(&self) -> bool {
        self.link
    }

    /// Count of completed frames observed by the peer.
    #[must_use]
    pub const fn transmitted(&self) -> u64 {
        self.transmitted
    }

    /// Latest successful transmission, excluding FCS.
    #[must_use]
    pub fn last_tx(&self) -> &[u8] {
        &self.last_tx
    }

    pub(super) fn config(
        &mut self,
        offset: u32,
        width: usize,
        write: Option<u32>,
    ) -> Result<u32, Error> {
        match (offset, width) {
            (0, 4) => Ok(0x2000_1022),
            (0x04, 2 | 4) => {
                if let Some(value) = write {
                    if value & 0x04 == 0 && self.controller.running {
                        return Err(Error::Busy);
                    }
                    self.command = value & 0x06;
                }
                Ok(self.command)
            }
            (0x14, 4) => {
                if let Some(value) = write {
                    self.bar = value & 0xffff_ffe0;
                }
                Ok(self.bar)
            }
            _ => Err(Error::InvalidPort),
        }
    }

    pub(super) fn access(
        &mut self,
        pci: u32,
        width: usize,
        write: Option<u32>,
        ram: &Ram,
    ) -> Result<u32, Error> {
        if width != 2 || self.command & 0x02 == 0 {
            return Err(Error::InvalidPort);
        }
        let csr = &mut self.controller;
        let port = pci.wrapping_sub(self.bar);
        let value = write.map(|word| {
            let [lo, hi, ..] = word.to_le_bytes();
            u16::from_le_bytes([lo, hi])
        });
        let result = match (port, csr.rap, value) {
            (0x12, _, Some(index)) => {
                csr.rap = index & 0x7f;
                csr.rap
            }
            (0x12, _, None) => csr.rap,
            (0x14, _, None) => {
                *csr = Controller::default();
                0
            }
            (0x16, 20, _) => {
                if let Some(style) = value {
                    if csr.rings.is_some() || style & 0xff != 2 {
                        return Err(Error::InvalidPort);
                    }
                    csr.style = 2;
                }
                csr.style
            }
            (0x10, 0, _) => {
                if let Some(control) = value {
                    if control & 0x03 != 0 && self.command & 0x04 == 0 {
                        return Err(Error::NotReady);
                    }
                    csr.control(control, ram)?;
                }
                csr.status()
            }
            (0x10, 1 | 2, _) => {
                let shift = (csr.rap - 1) * 16;
                if let Some(half) = value {
                    if csr.rings.is_some() {
                        return Err(Error::Busy);
                    }
                    csr.init = (csr.init & !(0xffff << shift)) | (u32::from(half) << shift);
                }
                return Ok((csr.init >> shift) & 0xffff);
            }
            _ => return Err(Error::InvalidPort),
        };
        Ok(result.into())
    }

    pub(super) fn next(&self, peer: &OfflinePeer, now: u64) -> Option<u64> {
        let wire = peer.events.get(self.cursor).map(|(at, _)| at - now);
        wire.into_iter().chain(self.controller.demand).min()
    }

    pub(super) fn advance(&mut self, peer: &OfflinePeer, ram: &mut Ram, mut now: u64, end: u64) {
        while now < end {
            let step = self.next(peer, now).map_or(end - now, |t| t.min(end - now));
            if let Some(timer) = &mut self.controller.demand {
                *timer -= step;
            }
            now += step;
            if now == end {
                break;
            }
            while let Some((at, event)) = peer.events.get(self.cursor) {
                if *at != now {
                    break;
                }
                self.cursor += 1;
                match event {
                    Input::Link(up) => self.link = *up,
                    Input::Frame(bytes) if self.link && self.controller.running => {
                        if self.controller.receive(ram, bytes).is_err() {
                            self.fault();
                        }
                    }
                    Input::Lost | Input::Frame(_) => {}
                }
            }
            if self.controller.demand == Some(0) {
                match self.controller.transmit(ram, self.link) {
                    Ok(Some(bytes)) => {
                        self.last_tx = bytes;
                        self.transmitted += 1;
                    }
                    Ok(None) => {}
                    Err(_) => self.fault(),
                }
            }
        }
    }

    fn fault(&mut self) {
        self.controller.stop();
        self.controller.causes = (self.controller.causes & !IDON) | MERR;
    }

    pub(super) fn valid(&self, peer: &OfflinePeer, now: u64) -> bool {
        let csr = &self.controller;
        let position = peer.events.partition_point(|(at, _)| *at < now);
        let link = peer.events[..position]
            .iter()
            .rev()
            .find_map(|(_, event)| match event {
                Input::Link(up) => Some(*up),
                _ => None,
            })
            .unwrap_or(true);
        self.digest == peer.digest
            && (!csr.running || csr.causes & MERR == 0)
            && (csr.rings.is_some() || csr.causes & IDON == 0)
            && self.cursor == position
            && self.link == link
            && self.bar % 32 == 0
            && self.command & !0x06 == 0
            && csr.rap <= 0x7f
            && matches!(csr.style, 0 | 2)
            && csr.causes & !CAUSES == 0
            && csr.rings.is_none_or(|rings| {
                csr.style == 2
                    && rings.rx.valid()
                    && rings.tx.valid()
                    && csr.init % 4 == 0
                    && local_range(csr.init, 28)
            })
            && (!csr.running || csr.rings.is_some() && self.command & 0x04 != 0)
            && csr.demand.is_none_or(|t| csr.running && t <= BUS_PERIOD)
            && self.transmitted <= now / BUS_PERIOD
            && if self.transmitted == 0 {
                self.last_tx.is_empty()
            } else {
                frame_len(&self.last_tx).is_ok()
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn reject_bad_wire_and_impossible_grants() {
        assert_eq!(
            OfflinePeer::new(vec![(2, Input::Lost), (1, Input::Lost)]).err(),
            Some(Error::TickOverflow)
        );
        assert_eq!(
            OfflinePeer::new(vec![(HORIZON, Input::Lost)]).err(),
            Some(Error::TickOverflow)
        );
        for length in [59, 1515] {
            let frame = Input::Frame(vec![0; length].into());
            assert_eq!(
                OfflinePeer::new(vec![(0, frame)]).err(),
                Some(Error::TransferLength)
            );
        }
        let peer = OfflinePeer::new(vec![(4, Input::Link(false))]).unwrap();
        let mut nic = Nic::new(&peer);
        assert!(nic.valid(&peer, 4));
        assert!(!nic.valid(&peer, 5));
        nic.controller.demand = Some(0);
        assert!(!nic.valid(&peer, 4));
        nic.controller.demand = None;
        nic.controller.style = 2;
        nic.controller.init = 0x7000_0000;
        let ring = Ring::new(0x7000_0100, 1).unwrap();
        nic.controller.rings = Some(Rings {
            rx: ring,
            tx: Ring::new(0x7000_0200, 0).unwrap(),
        });
        assert!(nic.valid(&peer, 4));
        nic.controller.rings.as_mut().unwrap().rx.head = 2;
        assert!(!nic.valid(&peer, 4));
    }

    #[test]
    fn ethernet_check_sequence_is_sent_least_significant_byte_first() {
        assert_eq!(fcs(b"123456789"), [0x26, 0x39, 0xf4, 0xcb]);
    }
}
