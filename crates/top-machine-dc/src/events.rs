// SPDX-License-Identifier: MPL-2.0
//! What happens at a tick, and which tick is next.

use top_disc::MediaFault;
use top_holly::bus_dma::Channel;
use top_sh7750::Sh7750;
use top_sh7750::cpg::{Block, Overflow, Reset};

use crate::console::{Console, TA_CHANNEL};
use crate::schedule::{self, BUS, CORE, MODULE, SAMPLE, arm, take};

/// Level on the interrupt pins without a request.
const NO_REQUEST: u32 = 15;

/// What runs the sound processor for a sample. The result is the same.
pub(crate) enum SoundRun<'a> {
    /// The model, cycle by cycle.
    Model,
    /// Whole instructions (`top_dc::Sound::sample_direct`).
    Direct,
    /// Cached blocks. Only for the fixed workload of the census: an immutable
    /// driver and no external sound writes.
    Census(&'a mut top_aica::AicaArmPlayEngine),
}

impl SoundRun<'_> {
    /// The same choice for one more tick.
    pub(crate) const fn again(&mut self) -> SoundRun<'_> {
        match self {
            Self::Model => SoundRun::Model,
            Self::Direct => SoundRun::Direct,
            Self::Census(engine) => SoundRun::Census(engine),
        }
    }
}

impl Console {
    /// Run one tick in tie order, notifying Play of DMA writes.
    pub(crate) fn events_with_dma(
        &mut self,
        chip: &mut Sh7750,
        tick: u64,
        caller: &impl crate::machine::Caller,
        sound: SoundRun<'_>,
        on_dma_write: &mut impl FnMut(u32, u32, bool),
    ) -> Result<Option<Reset>, MediaFault> {
        let read = self.read_disc(tick)?;
        self.now = tick;
        self.settle(tick);
        let pixel = self.pixel();
        if self.schedule.sample == tick {
            let disc = self.disc_sample(read.as_ref());
            caller.sample_start();
            let sample = match sound {
                SoundRun::Model => self.board.sample(disc, &mut self.memory.lend()),
                SoundRun::Direct => self.board.sample_direct(disc, &mut self.memory.lend()),
                SoundRun::Census(engine) => {
                    let output =
                        self.board
                            .sound
                            .sample_play(disc, &mut self.memory.sound, engine, tick);
                    self.board.update_lines();
                    output
                }
            };
            caller.sample_end(sample);
            self.sample(tick, sample);
            self.schedule.sample += SAMPLE;
        }
        if let Some(read) = read {
            self.board.with_drive(|drive| *drive = read.drive);
        }
        take(&mut self.schedule.drive_wait, tick);
        if take(&mut self.schedule.drive_motion, tick) {
            self.settle_drive();
        }
        if self.schedule.maple == Some(tick) {
            if let Some((addr, len)) = self.maple_event_notifying(tick) {
                let drive_dma_busy = self.board.bus_dma.busy(Channel::Drive);
                on_dma_write(addr, len, drive_dma_busy);
            }
        }
        if chip.cpu.holds_bus() {
            self.schedule.hold_dma(tick);
        }
        for (n, channel) in Channel::ALL.into_iter().enumerate() {
            if take(&mut self.schedule.channels[n], tick) {
                let pending = self.board.bus_dma.next(channel);
                if self.board.bus_unit(channel, &mut self.memory.lend()) {
                    if let Some(mv) = pending {
                        if mv.to_memory {
                            let drive_dma_busy = self.board.bus_dma.busy(Channel::Drive);
                            on_dma_write(mv.memory, top_holly::bus_dma::UNIT, drive_dma_busy);
                        }
                    }
                }
            }
        }
        if take(&mut self.schedule.sort, tick) {
            self.board.sort_step(&mut self.memory.lend());
        }
        let owed = self.owed_at(tick);
        let overflow = chip.core_clocks(owed.core);
        chip.bus_clocks(owed.bus);
        chip.peripheral_clocks(owed.peripheral, self);
        if take(&mut self.schedule.dmac, tick) {
            if let Some(unit) = chip.dma_unit(self) {
                if let Some(dest) = unit.destination {
                    let drive_dma_busy = self.board.bus_dma.busy(Channel::Drive);
                    on_dma_write(dest, unit.bytes, drive_dma_busy);
                }
                let both = unit.source.is_some() && unit.destination.is_some();
                self.schedule.dmac = Some(tick + schedule::dmac_unit(unit.bytes, both));
            }
        }
        self.keep_pace(pixel);
        Ok(match overflow {
            Some(Overflow::Reset(kind)) => Some(kind),
            Some(Overflow::Interval | Overflow::Settled) | None => None,
        })
    }

    /// Carries the lines between the board and the processor, and starts to
    /// wait for the work that has come up.
    pub fn arm(&mut self, chip: &mut Sh7750) {
        let now = self.now;
        self.arm_maple(now);
        let drive = &self.board.drive;
        let (wait, motion) = (drive.wait(), drive.motion());
        let wait_time = schedule::drive_wait(drive);
        let motion_time = schedule::drive_motion(drive);
        let schedule = &mut self.schedule;
        // A new wait replaces an interrupted one, such as reset or NOP during a read.
        if wait != self.wait {
            self.wait = wait;
            schedule.drive_wait = None;
        }
        arm(
            &mut schedule.drive_wait,
            wait_time.is_some(),
            now + wait_time.unwrap_or(0),
        );
        // A new motion ends the one before, such as the wait for standby.
        if motion != self.motion {
            self.motion = motion;
            schedule.drive_motion = None;
        }
        arm(
            &mut schedule.drive_motion,
            motion_time.is_some(),
            now + motion_time.unwrap_or(0),
        );
        for (n, channel) in Channel::ALL.into_iter().enumerate() {
            let active = self.board.bus_dma.next(channel).is_some();
            let time = schedule::channel_unit(channel, &self.board.drive);
            arm(&mut schedule.channels[n], active, now + time);
        }
        let sort = self.board.ta_dma.sort().is_some();
        arm(&mut schedule.sort, sort, now + schedule::ROOT_UNIT);

        let modules = &mut chip.on_chip;
        let wanted = self.board.channel_2().is_some();
        schedule.demanded &= wanted;
        if wanted && !schedule.demanded {
            schedule.demanded = modules.dmac.demand(TA_CHANNEL);
        }
        let ready = modules.cpg.clocked(Block::Dmac) && modules.dmac.pending();
        arm(&mut schedule.dmac, ready, now + BUS);

        let level = self.board.irq.highest_pending();
        modules
            .intc
            .set_irl(level.map_or(NO_REQUEST, top_holly::sb::Level::irl_code));
        let (outputs, levels) = (modules.port.outputs(), modules.port.levels());
        modules
            .port
            .set_pins(self.profile.port_levels(outputs, levels));
        modules.port.drive(&mut modules.intc);
    }

    /// The tick of the next event, always after the last one.
    pub fn due(&self, chip: &Sh7750) -> u64 {
        let schedule = &self.schedule;
        let raster = self.board.spg.clocks_to_event(&self.board.core);
        let mut due = schedule
            .due()
            .min(schedule.raster + u64::from(raster) * self.pixel());
        if let Some(clocks) = self.board.render.next_event() {
            due = due.min((schedule.render + u64::from(clocks)) * BUS);
        }
        let horizon = chip.horizon();
        for (clocks, given, period) in [
            (horizon.core, schedule.on_chip[0], CORE),
            (horizon.bus, schedule.on_chip[1], BUS),
            (horizon.peripheral, schedule.on_chip[2], MODULE),
        ] {
            if let Some(clocks) = clocks {
                due = due.min((given + u64::from(clocks)) * period);
            }
        }
        due
    }
}
