// SPDX-License-Identifier: MPL-2.0
//! MCU §§4–6 and ADR-0019. Keep only the transfer continuation here.
//! The CPU owns the LDC tuples even while it cannot issue.
use super::{Cpu, Fault, MainBus, Mcu, Offer, Pod, Source, Stop};
use top_tlcs900::{Data, Descriptor, Dma, Grant, Kind, Request, beat, period};

const MASK: u32 = 0xff_ffff;
const TC: [Source; 4] = [Source::Tc0, Source::Tc1, Source::Tc2, Source::Tc3];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    Setup = 0,
    Start = 1,
    Finish = 2,
    Commit = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct Unit {
    #[id(1)]
    offer: Offer,
    #[id(2)]
    channel: u8,
    #[id(3)]
    width: u8,
    #[id(4)]
    phase: Phase,
    #[id(5)]
    end: u64,
    #[id(6)]
    data: u32,
    #[id(7)]
    descriptors: [Descriptor; 4],
    #[id(8)]
    req: Request,
    #[id(9)]
    sequence: u64,
    #[id(10)]
    result: u16,
}
impl Default for Unit {
    fn default() -> Self {
        Self {
            offer: Offer::NONE,
            channel: 0,
            width: 0,
            phase: Phase::Setup,
            end: 0,
            data: 0,
            descriptors: [Descriptor::NARROW; 4],
            req: Request::IDLE,
            sequence: 0,
            result: 0,
        }
    }
}
fn width(mode: u8) -> Result<u8, Fault> {
    match mode {
        0x14 => Ok(0),
        0..=0x12 if mode & 3 != 3 => Ok(1 << (mode & 3)),
        _ => Err(Fault::ReservedDma(mode)),
    }
}
impl Mcu {
    /// # Errors
    /// A reserved mode is reported after the CPU has accepted the DMA
    /// offer, because the mode lives only in the CPU's channel tuples
    /// and the offer is made without them. The fault is terminal: the
    /// board stops the run as unknown hardware, and the CPU/MCU pair it
    /// leaves (accepted DMA, no active unit) is rejected by
    /// [`Mcu::validate_cpu`], so it can neither resume nor be restored.
    pub(super) fn start_dma(&mut self, cpu: &Cpu) -> Result<(), Fault> {
        let channel = self.irq.sampled_channel;
        let width = width(cpu.registers().dma[usize::from(channel)].mode)?;
        let states = if width == 0 { 5 } else { 4 };
        let end = cpu
            .time()
            .checked_add(states * period(cpu.gear()))
            .ok_or(Fault::TimeOverflow)?;
        let offer = cpu.accepted();
        self.irq.acknowledge(offer);
        self.unit = Unit {
            offer,
            channel,
            width,
            end,
            sequence: self.unit.sequence,
            ..Unit::default()
        };
        Ok(())
    }
    /// Check both restored halves before returning ownership of the main
    /// slot. The channel registers live only in the CPU.
    /// # Errors
    /// Rejects inconsistent standby, transfer, divider or bus state.
    pub fn validate_cpu(&self, cpu: &Cpu) -> Result<(), top_state::StateError> {
        use top_state::{StateError::InvalidScalar, Stateful};
        Self::validate(self, &())?;
        let u = &self.unit;
        if self.gated && (!cpu.halted() || cpu.resume_at().unwrap_or(0) != self.restart)
            || u.active() != cpu.accepted().dma
        {
            return Err(InvalidScalar);
        }
        if !u.active() {
            return if self.gear == cpu.gear() {
                Ok(())
            } else {
                Err(InvalidScalar)
            };
        }
        let d = cpu.registers().dma[usize::from(u.channel)];
        let setup = if u.width == 0 { 5 } else { 4 };
        let first = cpu
            .time()
            .checked_add(setup * period(cpu.gear()))
            .ok_or(InvalidScalar)?;
        if u.offer != cpu.accepted()
            || width(d.mode) != Ok(u.width)
            || u.end < first
            || (u.end - first) % period(cpu.gear()) != 0
        {
            return Err(InvalidScalar);
        }
        if u.phase == Phase::Setup {
            return if u.end == first {
                Ok(())
            } else {
                Err(InvalidScalar)
            };
        }
        let r = u.req;
        let base = if r.write { d.destination } else { d.source };
        if r.gear != cpu.gear()
            || r.address != base.wrapping_add(u32::from(r.offset)) & MASK
            || r.start < first
            || (u.phase == Phase::Start && r.start != u.end)
        {
            return Err(InvalidScalar);
        }
        Ok(())
    }

    #[must_use]
    pub fn dma_active(&self) -> bool {
        self.unit.active()
    }
    /// Earliest main-slot transition, excluding an open grant or retry.
    #[must_use]
    pub fn dma_deadline(&self) -> Option<u64> {
        self.unit
            .active()
            .then_some(if self.unit.phase == Phase::Start {
                self.unit.req.start
            } else {
                self.unit.end
            })
    }
}

impl Unit {
    pub fn active(&self) -> bool {
        self.offer.dma
    }
    pub fn valid(&self) -> bool {
        let r = self.req;
        if !self.active() {
            return *self
                == Self {
                    sequence: self.sequence,
                    ..Self::default()
                };
        }
        if self.channel >= 4
            || self.offer.level != 6
            || self.offer.id == 0
            || !matches!(self.width, 0 | 1 | 2 | 4)
        {
            return false;
        }
        if self.phase == Phase::Setup {
            return r == Request::IDLE && self.end != 0;
        }
        r.offset < self.width
            && r.gear <= 7
            && r.address <= MASK
            && r.kind == Kind::Data
            && r.sequence == self.sequence
            && r.states == 2 + u16::from(r.descriptor.waits)
            && r.descriptor == self.descriptors[usize::from(r.offset)]
            && (r.bytes, r.lanes) == beat(r.address, self.width - r.offset, r.descriptor.wide)
            && (self.phase == Phase::Start || r.valid_end(self.end))
    }
    #[allow(clippy::cast_possible_truncation)] // Low one or two bytes of the remaining data.
    fn issue(
        &mut self,
        cpu: &Cpu,
        bus: &impl MainBus,
        write: bool,
        offset: u8,
    ) -> Result<(), Fault> {
        let d = cpu.registers().dma[usize::from(self.channel)];
        let base = if write { d.destination } else { d.source };
        if offset == 0 {
            for n in 0..self.width {
                self.descriptors[usize::from(n)] =
                    bus.descriptor(base.wrapping_add(u32::from(n)) & MASK);
            }
        }
        let address = base.wrapping_add(u32::from(offset)) & MASK;
        let descriptor = self.descriptors[usize::from(offset)];
        let (bytes, lanes) = beat(address, self.width - offset, descriptor.wide);
        let value = if write {
            (self.data >> (8 * offset)) as u16 & if bytes == 2 { 65535 } else { 255 }
        } else {
            0
        };
        let states = 2 + u16::from(descriptor.waits);
        self.end
            .checked_add(u64::from(states) * period(cpu.gear()))
            .ok_or(Fault::TimeOverflow)?;
        self.req = Request {
            sequence: self.sequence,
            start: self.end,
            gear: cpu.gear(),
            kind: Kind::Data,
            address,
            offset,
            bytes,
            lanes,
            descriptor,
            write,
            value,
            states,
        };
        self.phase = Phase::Start;
        Ok(())
    }
    /// Take the data of a finished beat. The beat's side effect has run
    /// by now, so the unit always leaves `Finish` and a later transition
    /// can never run `finish` again for this beat (the next beat's
    /// `finish` runs normally). An unspecified byte of a read still stops
    /// the run (`Stop::Unspecified` is fatal for the board); the unit then
    /// holds only the specified bytes, zero elsewhere. Only the two byte
    /// bits of a beat exist, so higher bits are never set by a sound board.
    fn receive(&mut self, data: Data) -> Stop {
        let mut value = data.value;
        let unspecified = data.unspecified != 0 && !self.req.write;
        if unspecified {
            if data.unspecified & 1 != 0 {
                value &= 0xff00;
            }
            if data.unspecified & 2 != 0 {
                value &= 0x00ff;
            }
        }
        self.result = value;
        self.phase = Phase::Commit;
        if unspecified {
            Stop::Unspecified
        } else {
            Stop::Progress
        }
    }
    fn progress(&mut self, cpu: &Cpu, bus: &mut impl MainBus, limit: u64) -> Result<Stop, Fault> {
        let r = self.req;
        if self.phase == Phase::Start {
            if r.start >= limit {
                return Ok(Stop::Bound);
            }
            let bus_start_result = bus.start(r, limit);
            match bus_start_result {
                Grant::Posted => return Ok(Stop::Pending),
                Grant::Open if r.descriptor.external => return Ok(Stop::Pending),
                Grant::Granted { end } | Grant::Done { end, .. } if r.valid_end(end) => {
                    self.end = end;
                    self.phase = Phase::Finish;
                    if let Grant::Done { data, .. } = bus_start_result {
                        return Ok(self.receive(data));
                    }
                }
                _ => return Ok(Stop::InvalidTiming),
            }
        } else if self.end >= limit {
            return Ok(Stop::Bound);
        } else {
            match self.phase {
                Phase::Setup if self.width == 0 => return Ok(Stop::Boundary),
                Phase::Setup => self.issue(cpu, bus, false, 0)?,
                Phase::Finish => {
                    return Ok(bus
                        .finish(r, self.end, limit)
                        .map_or(Stop::Pending, |data| self.receive(data)));
                }
                Phase::Commit => {
                    if !r.write {
                        let value = if r.bytes == 1 {
                            self.result & 255
                        } else {
                            self.result
                        };
                        self.data |= u32::from(value) << (8 * r.offset);
                    }
                    self.sequence = self.sequence.wrapping_add(1);
                    let offset = r.offset + r.bytes;
                    if offset < self.width {
                        self.issue(cpu, bus, r.write, offset)?;
                    } else if !r.write {
                        self.issue(cpu, bus, true, 0)?;
                    } else {
                        return Ok(Stop::Boundary);
                    }
                }
                Phase::Start => return Err(Fault::InvalidBoundary),
            }
        }
        Ok(Stop::Progress)
    }
    fn complete(self, cpu: &mut Cpu, mcu: &mut Mcu) -> Result<(), Fault> {
        let channel = usize::from(self.channel);
        let mut d = cpu.registers().dma[channel];
        post_adjust(&mut d, self.width);
        if !cpu.commit_dma(self.end, mcu.gear, channel, d) {
            return Err(Fault::InvalidBoundary);
        }
        if d.count == 0 {
            mcu.irq.selectors[channel] = 0;
            mcu.request(TC[channel]);
        }
        mcu.unit = Self {
            sequence: self.sequence,
            ..Self::default()
        };
        Ok(())
    }
}

fn post_adjust(d: &mut Dma, width: u8) {
    let n = u32::from(width);
    match d.mode >> 2 {
        0 => d.destination = d.destination.wrapping_add(n),
        1 => d.destination = d.destination.wrapping_sub(n),
        2 => d.source = d.source.wrapping_add(n),
        3 => d.source = d.source.wrapping_sub(n),
        5 => d.source = d.source.wrapping_add(1),
        _ => {}
    }
    d.count = d.count.wrapping_sub(1);
}

pub(super) fn step(cpu: &mut Cpu, bus: &mut impl MainBus, limit: u64) -> Result<Stop, Fault> {
    // A strobe can target MCU registers. Release the MCU borrow across
    // bus calls and write back only the sequencer, never a stale MCU.
    let mut unit = bus.mcu().unit;
    let stop = unit.progress(cpu, bus, limit.min(bus.bound()))?;
    if stop == Stop::Boundary {
        unit.complete(cpu, bus.mcu())?;
        return Ok(Stop::Progress);
    }
    bus.mcu().unit = unit;
    Ok(stop)
}

impl Mcu {
    pub(in super::super) fn starting(&self) -> Option<Request> {
        (self.unit.phase == Phase::Start).then_some(self.unit.req)
    }
    pub(in super::super) fn outstanding(&self) -> Option<(Request, u64)> {
        (self.unit.phase == Phase::Finish).then_some((self.unit.req, self.unit.end))
    }
}
