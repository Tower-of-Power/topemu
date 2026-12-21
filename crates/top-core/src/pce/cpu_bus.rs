// SPDX-License-Identifier: MPL-2.0
//! CPU adapter. Timed budget is staged by the board after device service.

use top_bus::pce_observe::{AccessRole, Address, StorageByte};
use top_huc6280::{Access, AccessKind, Bus, Direction, Lines, Read, Speed, Target, Transfer};

use super::{
    board::Devices,
    decode::{PceSpace, PortRead, PortWrite},
    video::Port,
};

#[derive(Clone, Copy)]
pub(super) struct Effect {
    pub transfer: Transfer,
    pub storage: Option<StorageByte>,
    pub pins: Option<u8>,
}

pub(super) struct CpuBus<'a> {
    devices: &'a mut Devices,
    at: u64,
    remaining_budget: u32,
    result: PortWrite,
    // At most two transfers in one CPU invocation, both only for bootstrap.
    effects: [Option<Effect>; 2],
}

impl<'a> CpuBus<'a> {
    pub fn new(devices: &'a mut Devices, at: u64, remaining_budget: u32) -> Self {
        Self {
            devices,
            at,
            remaining_budget,
            result: PortWrite::IGNORED,
            effects: [None; 2],
        }
    }

    pub fn effects(self) -> impl Iterator<Item = Effect> {
        self.effects.into_iter().flatten()
    }
}

impl Bus for CpuBus<'_> {
    fn advance(&mut self, ticks: u32) {
        self.remaining_budget = self
            .remaining_budget
            .checked_sub(ticks)
            .expect("one staged PCE master interval");
    }

    fn lines(&self) -> Lines {
        self.devices.lines()
    }

    fn read(&mut self, access: Access) -> Read {
        let PortRead { value, storage } = match access.target {
            Target::Mapped { physical, .. } => self.devices.read(physical, self.at),
            Target::VdcPort(port) => self.devices.video.read(Port::St(port), self.at),
        };
        self.result.storage = storage;
        value
    }

    fn write(&mut self, access: Access) {
        let Direction::Write(data) = access.direction else {
            return;
        };
        self.result = match access.target {
            Target::Mapped { physical, .. } => self.devices.write(physical, data, self.at),
            Target::VdcPort(port) => self.devices.video.write(Port::St(port), data, self.at),
        };
    }

    fn fixed_wait(&self, access: Access, speed: Speed) -> u32 {
        access.video_wait(speed)
    }

    fn contend(&self, access: &Access) -> bool {
        self.devices.video.contends(*access)
    }

    fn observe(&mut self, transfer: Transfer) {
        let effect = Effect {
            transfer,
            storage: self.result.storage,
            pins: self.result.pins,
        };
        self.result = PortWrite::IGNORED;
        if let Some(slot) = self.effects.iter_mut().find(|e| e.is_none()) {
            *slot = Some(effect);
        }
    }
}

pub(super) const fn address(access: Access) -> Address {
    match access.target {
        Target::Mapped { logical, physical } => Address::Mapped { logical, physical },
        Target::VdcPort(port) => Address::St(port),
    }
}

pub(super) fn space(devices: &Devices, access: Access) -> PceSpace {
    match access.target {
        Target::Mapped { physical, .. } => devices.decode(physical).space(),
        Target::VdcPort(_) => PceSpace::Video,
    }
}

pub(super) const fn physical(access: Access) -> u32 {
    match access.target {
        Target::Mapped { physical, .. } => physical,
        Target::VdcPort(port) => 0x1f_e000 + port as u32,
    }
}

pub(super) const fn role(access: Access) -> AccessRole {
    match access.kind {
        AccessKind::Opcode => AccessRole::Opcode,
        AccessKind::Operand => AccessRole::Operand,
        AccessKind::Dummy => AccessRole::Dummy,
        AccessKind::Data => AccessRole::Data,
        AccessKind::Stack => AccessRole::Stack,
        AccessKind::Vector => AccessRole::Vector,
        AccessKind::ResetVector => AccessRole::ResetVector,
        AccessKind::BlockRead => AccessRole::BlockRead,
        AccessKind::BlockWrite => AccessRole::BlockWrite,
        AccessKind::VdcStrobe => AccessRole::St,
    }
}
