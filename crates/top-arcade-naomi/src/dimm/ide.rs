// SPDX-License-Identifier: MPL-2.0
//! FLEX task file and PCI bus master. Time is relative to the caller's
//! cut in Arcade ticks. Expiration at the cut remains pending.

use super::{Bridge, Error, Pic, Profile, bridge::GAME};
use crate::io::BUS_PERIOD;
use top_disc::CdMedia;
use top_gdrom::{GdRom, Motion, Register, Submission, Wait, regs::STATUS_CHECK};

const ACTIVE: u8 = 1;
const FAILED: u8 = 2;
const IRQ: u8 = 4;
const BURST: usize = 32;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct Progress {
    pub descriptor: u32,
    pub destination: u32,
    pub remaining: u32,
    pub last: bool,
    pub committed: u32,
    pub staged: u8,
}

#[derive(Clone, Debug)]
pub(super) struct Ide {
    pub drive: GdRom,
    pub elapsed: u64,
    pub progress: Progress,
    pub ready: bool,
    // Snapshot the descriptor at fetch. Firmware may rewrite its table
    // while the controller still owns the current range.
    latched: Progress,
    interrupted: bool,
    command: u8,
    status: u8,
    table: u32,
    buffer: [u8; BURST],
    wait: Option<u64>,
    motion: Option<u64>,
    bus: Option<u64>,
}

// 529.2 ticks/ns, rounded up at the individual handoff.
fn ticks(ns: u64) -> u64 {
    (ns * 2646).div_ceil(5)
}

impl Ide {
    pub fn new(profile: Profile, media: &CdMedia) -> Self {
        let drive = GdRom::new(profile.drive, Some(media));
        Self {
            wait: drive.wait_duration_ns().map(ticks),
            motion: drive.motion_duration_ns().map(ticks),
            drive,
            elapsed: 0,
            progress: Progress::default(),
            ready: false,
            latched: Progress::default(),
            interrupted: false,
            command: 0,
            status: 0,
            table: 0,
            buffer: [0; BURST],
            bus: None,
        }
    }

    fn active(&self) -> bool {
        self.status & ACTIVE != 0
    }

    fn grant_delay(&self) -> Option<u64> {
        if !self.active() {
            None
        } else if self.progress.staged != 0 {
            Some(BUS_PERIOD)
        } else if self.drive.dma_ready() != 0 {
            Some(ticks(self.drive.dma_burst_ns()))
        } else {
            None
        }
    }

    pub fn next(&self) -> Option<u64> {
        [self.wait, self.motion, self.bus]
            .into_iter()
            .flatten()
            .min()
    }

    fn refresh(&mut self, old_motion: Option<Motion>) {
        self.wait = self.drive.wait_duration_ns().map(ticks);
        if self.drive.motion() != old_motion {
            self.motion = self.drive.motion_duration_ns().map(ticks);
        }
        if self.bus.is_none() {
            self.bus = self.grant_delay();
        }
    }

    fn stop(&mut self, bridge: &mut Bridge, failed: bool) {
        self.bus = None;
        self.status &= !ACTIVE;
        if failed {
            self.status |= FAILED;
        }
        self.progress.staged = 0;
        self.ready = false;
        self.interrupted = true;
        bridge.ram.revoke();
    }

    pub fn access(
        &mut self,
        bank: usize,
        offset: u32,
        width: usize,
        write: Option<u32>,
        bridge: &mut Bridge,
    ) -> Result<u32, Error> {
        if bank == 2 {
            return self.master(offset, width, write, bridge);
        }
        let reg = match bank {
            0 if offset % 4 == 0 => {
                Register::from_offset(0x80 + offset).ok_or(Error::InvalidPort)?
            }
            1 if offset == 0x18 => Register::AlternateStatus,
            _ => return Err(Error::InvalidPort),
        };
        if reg == Register::Data && width < 2 {
            return Err(Error::InvalidPort);
        }
        let motion = self.drive.motion();
        let wait = self.drive.wait();
        let mut restart = false;
        let result = if let Some(value) = write {
            let [lo, hi, ..] = value.to_le_bytes();
            if let Some(Submission::Ata {
                opcode,
                accepted: true,
            }) = self.drive.write_observed(reg, u16::from_le_bytes([lo, hi]))
            {
                restart = true;
                if self.active()
                    && (opcode != 0xa0 || self.progress.committed != 0 || self.progress.staged != 0)
                {
                    self.stop(bridge, true);
                }
                if opcode == 0xa0 {
                    self.interrupted = false;
                    // A pending first grant belonged to the abandoned packet.
                    self.bus = self.grant_delay();
                }
            }
            0
        } else {
            u32::from(self.drive.read(reg))
        };
        if restart || wait != self.drive.wait() || motion != self.drive.motion() {
            self.refresh(motion);
        }
        Ok(result)
    }

    fn master(
        &mut self,
        offset: u32,
        width: usize,
        write: Option<u32>,
        bridge: &mut Bridge,
    ) -> Result<u32, Error> {
        match (offset, width) {
            (4, 4) => {
                if let Some(table) = write {
                    if self.active() {
                        return Err(Error::Busy);
                    }
                    self.table = table;
                }
                Ok(self.table)
            }
            (2, 1) => {
                if let Some(ack) = write {
                    self.status &= !(ack.to_le_bytes()[0] & (FAILED | IRQ));
                }
                Ok(self.status.into())
            }
            (0, 1) => {
                if let Some(value) = write {
                    let command = value.to_le_bytes()[0] & 9;
                    if command & 1 == 0 && self.active() {
                        self.stop(bridge, false);
                    }
                    if command & 1 != 0 && self.command & 1 == 0 {
                        if self.interrupted {
                            return Err(Error::NotReady);
                        }
                        if command != 9 {
                            return Err(Error::Descriptor);
                        }
                        let mut progress = Progress {
                            descriptor: self.table,
                            ..Progress::default()
                        };
                        progress.fetch(bridge)?;
                        self.latched = progress;
                        self.progress = progress;
                        self.ready = false;
                        self.status = ACTIVE;
                        self.bus = self.grant_delay();
                    }
                    if self.active() && command != 9 {
                        return Err(Error::Busy);
                    }
                    self.command = command;
                }
                Ok(self.command.into())
            }
            _ => Err(Error::InvalidPort),
        }
    }

    pub fn advance(
        &mut self,
        mut delta: u64,
        media: &CdMedia,
        bridge: &mut Bridge,
        pic: &mut impl Pic,
        profile: Profile,
    ) -> Result<(), Error> {
        self.elapsed.checked_add(delta).ok_or(Error::TickOverflow)?;
        while delta > 0 {
            let step = self.next().map_or(delta, |t| t.min(delta));
            for timer in [&mut self.wait, &mut self.motion, &mut self.bus]
                .into_iter()
                .flatten()
            {
                *timer -= step;
            }
            self.elapsed += step;
            delta -= step;
            if delta == 0 {
                break;
            }
            if self.motion == Some(0) {
                self.drive.settle(Some(media));
                self.motion = self.drive.motion_duration_ns().map(ticks);
            }
            if self.wait == Some(0) {
                let motion = self.drive.motion();
                let phase = self.drive.wait();
                if let Err(e) = self.drive.elapse(Some(media)) {
                    self.stop(bridge, true);
                    return Err(Error::MediaRead {
                        frame: e.frame,
                        code: e.code,
                    });
                }
                self.refresh(motion);
                if self.drive.state().regs.interrupt {
                    self.status |= IRQ;
                }
                if self.active() && self.drive.state().regs.status & STATUS_CHECK != 0 {
                    self.stop(bridge, true);
                    return Err(Error::DriveCheck(self.drive.state().regs.error));
                }
                if phase == Some(Wait::Status) && self.active() {
                    if self.progress.remaining != 0 || !self.progress.last {
                        self.stop(bridge, true);
                        return Err(Error::TransferLength);
                    }
                    self.ready = true;
                    self.status &= !ACTIVE;
                }
            }
            if self.bus == Some(0) {
                self.bus = None;
                if let Err(e) = self.grant(bridge, pic, profile) {
                    self.stop(bridge, true);
                    return Err(e);
                }
                self.bus = self.grant_delay();
            }
        }
        Ok(())
    }

    fn grant(
        &mut self,
        bridge: &mut Bridge,
        pic: &mut impl Pic,
        profile: Profile,
    ) -> Result<(), Error> {
        let p = &mut self.progress;
        if p.staged == 0 {
            let count = BURST.min(p.remaining as usize).min(self.drive.dma_ready());
            if count == 0 {
                return Err(Error::TransferLength);
            }
            if p.committed == 0 && !pic.begin(profile.disk, &self.drive.state().regs.packet) {
                return Err(Error::DeviceFault);
            }
            let motion = self.drive.motion();
            let bytes = &mut self.buffer[..count];
            if self.drive.dma_read(bytes) != count {
                return Err(Error::TransferLength);
            }
            self.wait = self.drive.wait_duration_ns().map(ticks);
            if self.drive.motion() != motion {
                self.motion = self.drive.motion_duration_ns().map(ticks);
            }
            if !pic.exchange(bytes) {
                return Err(Error::DeviceFault);
            }
            profile.qualify(pic)?;
            p.staged = u8::try_from(count).map_err(|_| Error::TransferLength)?;
            return Ok(());
        }
        for &byte in &self.buffer[..usize::from(p.staged)] {
            bridge.ram.write(p.destination, byte, true);
            p.destination += 1;
        }
        p.remaining -= u32::from(p.staged);
        p.committed += u32::from(p.staged);
        p.staged = 0;
        let end = self.drive.wait() == Some(Wait::Status);
        if end != (p.remaining == 0 && p.last) {
            return Err(Error::TransferLength);
        }
        if !end && p.remaining == 0 {
            // Do not install an invalid cursor if the next PRD is missing.
            let mut next = Progress {
                descriptor: p.descriptor + 8,
                ..*p
            };
            next.fetch(bridge)?;
            self.latched = next;
            *p = next;
        }
        Ok(())
    }

    pub fn valid(&self, bridge: &Bridge) -> bool {
        let p = self.progress;
        let timer = |remaining: Option<u64>, duration: Option<u64>| match (remaining, duration) {
            (None, None) => true,
            (Some(t), Some(d)) => t <= d,
            _ => false,
        };
        self.command & !9 == 0
            && self.status & !7 == 0
            && (!self.interrupted || !self.active() && !self.ready)
            && p.matches_latch(self.latched)
            && (!self.active()
                || self.command == 9
                    && !self.ready
                    && p.descriptor >= self.table
                    && (p.descriptor - self.table) % 8 == 0
                    && (p.remaining != 0 || p.last && self.drive.wait() == Some(Wait::Status)))
            && (self.active() || p.staged == 0)
            && (!self.ready || p.last && p.committed > 0 && p.remaining == 0)
            && usize::from(p.staged) <= BURST
            && u32::from(p.staged) <= p.remaining
            && p.committed % 2 == 0
            && p.staged % 2 == 0
            && p.destination % 2 == 0
            && p.remaining % 2 == 0
            && (p.destination & 0xffff).saturating_add(p.remaining) <= 65536
            && p.committed
                .checked_add(p.remaining)
                .is_some_and(|end| end <= bridge.density.bytes())
            && (p == Progress::default()
                || bridge.ram.descriptor(p.descriptor).is_ok()
                    && p.remaining <= 65536
                    && p.destination >= GAME
                    && p.destination
                        .checked_add(p.remaining)
                        .is_some_and(|end| end <= GAME + bridge.density.bytes()))
            && self.drive.state().regs.packet_fill <= 12
            && timer(self.wait, self.drive.wait_duration_ns().map(ticks))
            && timer(self.motion, self.drive.motion_duration_ns().map(ticks))
            && timer(self.bus, self.grant_delay())
    }
}

impl Progress {
    fn matches_latch(self, latched: Self) -> bool {
        let Some(consumed) = latched.remaining.checked_sub(self.remaining) else {
            return false;
        };
        self.descriptor == latched.descriptor
            && self.last == latched.last
            && latched.staged == 0
            && latched.remaining <= 65536
            && latched.destination.checked_add(consumed) == Some(self.destination)
            && latched.committed.checked_add(consumed) == Some(self.committed)
    }

    fn fetch(&mut self, bridge: &Bridge) -> Result<(), Error> {
        let [addr, flags] = bridge.ram.descriptor(self.descriptor)?;
        if addr == 0 && flags == 0 {
            return Err(Error::Descriptor);
        }
        let count = match flags & 0xffff {
            0 => 65536,
            n => n,
        };
        if flags & 0x7fff_0001 != 0 || addr & 1 != 0 || (addr & 0xffff) + count > 65536 {
            return Err(Error::Descriptor);
        }
        if addr < GAME
            || addr > GAME + bridge.density.bytes() - count
            || self.committed > bridge.density.bytes() - count
        {
            return Err(Error::Density);
        }
        self.destination = addr;
        self.remaining = count;
        self.last = flags >> 31 != 0;
        Ok(())
    }
}
