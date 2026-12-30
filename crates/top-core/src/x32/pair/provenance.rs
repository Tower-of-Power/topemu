// SPDX-License-Identifier: MPL-2.0
//! Event-time 32X transfer observation. High confidence for the implemented
//! bus and controller model. No new hardware behaviour.
//!
//! 1. Each DMAC latches one channel at selection. Channel registers may
//!    change before the strobe. Read selected (4) and unit (12), CHCR (4) and DRCR (6)
//!    from the chip's tagged scalar projection, never the live register bank.
//!    A reset can abandon a grant. Do not assign a replacement unit to it.
//! 2. FIFO slots are physical words, even after the producer count reaches
//!    zero. Only a cursor advance at $A15112 or $20004012 proves acceptance.
//! 3. Long video operations strobe twice. Owner, page and mask belong to
//!    each strobe. An unbacked SH address (including the CPU-private data
//!    array from a DMA master) has no physical RAM effect.
//!
//! References: `crates/top-sh7604/src/dma.rs:49-75,133-152,402-443,534-540`,
//! `crates/top-x32/src/dreq.rs:217-238,310-330`,
//! `crates/top-core/src/x32/pair.rs:3250-3266,3302-3332`,
//! `crates/top-core/src/x32/video.rs:804-863,1229-1267`.

use super::{CycleReq, Exec, Execution, Sh2Pair, Sh7604};
use top_bus::{
    Observer,
    observe::{MarsDmaUnit, MarsTransfer, MdCartByte, StoreId, mars},
};
use top_sh7604::dma::Dma;
use top_state::{Pod, Put};

/// A fixed scratch buffer for the public tagged `Pod` interface. Tags keep
/// this independent of Rust layout, padding and unrelated field lengths.
struct Scalar {
    bytes: [u8; Dma::FILE_LEN],
    len: usize,
}

impl Put for Scalar {
    fn put(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        self.bytes[self.len..end].copy_from_slice(bytes);
        self.len = end;
    }
}

fn field(mut bytes: &[u8], tag: u16) -> Option<&[u8]> {
    while let Some((header, rest)) = bytes.split_first_chunk::<7>() {
        let len = u32::from_be_bytes(header[3..].try_into().ok()?) as usize;
        let (value, tail) = rest.split_at_checked(len)?;
        if u16::from_be_bytes([header[0], header[1]]) == tag {
            return Some(value);
        }
        bytes = tail;
    }
    None
}

fn unit(cpu: &Sh7604, seq: u32) -> Option<MarsDmaUnit> {
    let state = cpu.state();
    if state.pending_transfers()[1]?.req.seq != seq {
        return None;
    }
    let mut image = Scalar {
        bytes: [0; Dma::FILE_LEN],
        len: 0,
    };
    state.peripherals.dma.put_file(&mut image);
    let channel = *field(&image.bytes, 4)?.first()?;
    let latched = field(&image.bytes, 12)?;
    let control = field(latched, 4)?;
    Some(MarsDmaUnit {
        channel,
        control: u16::from_be_bytes(control.get(2..)?.try_into().ok()?),
        request: *field(latched, 6)?.first()? & 3,
    })
}

#[inline]
pub(in crate::x32) fn transfers<X: Exec>(exec: &mut Execution<'_, X>) -> bool {
    X::OBSERVED
        && X::Obs::ENABLED
        && X::Obs::MARS_TRANSFERS
        && exec.observe(|obs| obs.wants_mars_transfers()) == Some(true)
}

fn emit<X: Exec>(
    exec: &mut Execution<'_, X>,
    cpu: Option<&Sh7604>,
    req: &CycleReq,
    (at, commit): (u64, u64),
    data: u32,
    (store, offset, lanes): (StoreId, u32, u8),
) {
    exec.observe(|obs| {
        obs.mars_transfer(MarsTransfer {
            at,
            commit,
            master: req.master,
            seq: req.seq,
            address: req.addr,
            store,
            offset,
            lanes,
            size: req.size,
            write: req.kind.is_write(),
            data: if req.kind.is_write() { req.data } else { data },
            unit: cpu.and_then(|cpu| unit(cpu, req.seq)),
        });
    });
}

#[inline]
pub(super) fn sdram<X: Exec>(
    exec: &mut Execution<'_, X>,
    cpu: &Sh7604,
    req: &CycleReq,
    at: u64,
    offset: u32,
    data: u32,
) {
    if (req.master >= 5 || req.kind.is_write()) && transfers(exec) {
        emit(
            exec,
            (req.master >= 5).then_some(cpu),
            req,
            (at, at),
            data,
            (mars::SDRAM, offset, (1 << req.size as u8) - 1),
        );
    }
}

impl Sh2Pair {
    /// Called only inside the transfer gate at a device effect.
    pub(in crate::x32) fn transfer<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        req: &CycleReq,
        at: u64,
        data: u32,
        physical: (StoreId, u32, u8),
    ) {
        let cpu = req
            .master
            .checked_sub(5)
            .and_then(|i| self.cpu.get(usize::from(i)));
        emit(exec, cpu, req, (at, at), data, physical);
    }

    /// Only MD bytes that survive the same-edge COMM merge are writers.
    pub(in crate::x32) fn comm_transfer<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        req: &CycleReq,
        at: u64,
        data: u32,
        blocked: Option<(usize, usize)>,
    ) {
        let offset = req.addr & 15;
        let mut lanes = 0;
        for i in 0..req.size as usize {
            if !blocked.is_some_and(|(lo, hi)| (lo..hi).contains(&(offset as usize + i))) {
                lanes |= 1 << i;
            }
        }
        if lanes != 0 {
            self.transfer(exec, req, at, data, (mars::COMM, offset, lanes));
        }
    }

    pub(in crate::x32) fn video_transfer<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        req: &CycleReq,
        at: u64,
        data: u32,
        lanes: [MdCartByte; 2],
        video: &crate::x32::video::Video,
    ) {
        use MdCartByte::Storage;
        let physical = match lanes {
            [Storage(store, offset), Storage(..)] => (store, offset, 3),
            [Storage(store, offset), _] => (store, offset, 1),
            [_, Storage(store, offset)] => (store, offset - 1, 2),
            _ => return,
        };
        let commit = if req.master >= 3 && req.kind.is_write() && mars::PAGE.contains(&physical.0) {
            video.debug_last_drain()
        } else {
            at
        };
        let cpu = req
            .master
            .checked_sub(5)
            .and_then(|i| self.cpu.get(usize::from(i)));
        emit(exec, cpu, req, (at, commit), data, physical);
    }
}
