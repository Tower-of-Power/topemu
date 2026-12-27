// SPDX-License-Identifier: MPL-2.0
//! Serial bench timing for both models (crate notes 7 and 9).
//!
//! A CPU step can span many bits. The CPU and independent peripherals
//! finish the step as usual. Timer 0 and the UART advance together only
//! through edges strictly before the cut. This lets a peer change `RxDB`
//! between matches, even during one instruction. The match at the step
//! boundary precedes the next interrupt decision and CPU write.
//!
//! The linked console owns the system so that it cannot accidentally be
//! run through the standalone loop halfway through an instruction. Its
//! bench checkpoint wraps the ordinary positional image with the clock
//! gate of the unfinished interval and any pending release after reset.
//! No connector queues are part of that image.

use alloc::{vec, vec::Vec};

use top_core::System;
use top_state::{Form, Slot, StateError, Stateful, xxh64};
use top_time::{GamecomTimebase, Time};

use crate::{
    Gamecom, GamecomExt, Inputs, Machine, ROWS, Sink, TICKS_PER_PERIOD, Unsupported, run::owner,
};

const MAGIC: &[u8; 8] = b"GCOMLNK\x01";

/// One machine attached to a cable from power-on.
pub struct LinkedGamecom {
    system: System<Gamecom>,
    recovery: Slot<Machine>,
    /// The clock in force *before* a possible STOP at the end of the step.
    main: bool,
    /// Reset took a low transmitter back to idle at this cut.
    release: bool,
}

/// Why the machine stopped before a link bound.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkError {
    State(StateError),
    Instruction(Unsupported),
}

impl From<StateError> for LinkError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

/// The bench wants only the final level of a tick. If a CPU write reverses
/// a timer transition on the same tick, the pin never changed on the wire.
struct Pins<'a>(&'a mut Vec<(Time, u64)>);

impl Sink for Pins<'_> {
    fn column(&mut self, _: u64, _: usize, _: &[u8; ROWS]) {}

    fn serial_tx(&mut self, tick: u64, high: bool) {
        let at = Time::gamecom(tick);
        if self.0.last().is_some_and(|&(time, _)| time == at) {
            self.0.pop();
        } else {
            self.0.push((at, u64::from(high)));
        }
    }
}

impl LinkedGamecom {
    /// Fit at the power-on cut. Restore linked checkpoints after fitting.
    ///
    /// # Errors
    /// Refuses a provisional, already running or externally driven board.
    pub fn new(system: System<Gamecom>) -> Result<Self, StateError> {
        system.state().canonical()?;
        let pins = system.machine().serial_pins();
        if system.cut() != Time::gamecom(0)
            || system.machine().now() != system.cut()
            || !pins.rx
            || !pins.tx
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(Self {
            recovery: system.slot(),
            system,
            main: false,
            release: false,
        })
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    /// Passive inspection. Timer 0 and the UART stand at the cut, the
    /// other units at the first step boundary at or after it.
    #[must_use]
    pub const fn machine(&self) -> &Machine {
        self.system.machine()
    }

    /// Both firmware digests and both cartridge digests in slot order.
    #[must_use]
    pub fn media(&self) -> [[u8; 32]; 4] {
        self.machine()
            .params
            .with_file_identity(|id| core::array::from_fn(|i| id.manifest[i].hash))
    }

    /// # Errors
    /// Refuses a provisional machine.
    pub fn set_inputs(&mut self, inputs: Inputs) -> Result<(), StateError> {
        self.system.gamecom_set_inputs(inputs)
    }

    /// # Errors
    /// Refuses a provisional machine.
    pub fn receive(&mut self, high: bool) -> Result<(), StateError> {
        self.system.gamecom_set_serial_rx(Some(high))
    }

    /// Release `TxDB` on the first tick of the next nonempty run. The
    /// external drive on `RxDB` survives.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn reset(&mut self) -> Result<(), StateError> {
        let low = !self.machine().serial_pins().tx;
        self.system.gamecom_reset()?;
        self.main = false;
        self.release |= low;
        Ok(())
    }

    /// Run with a stable receive pin to an exclusive target. Append the
    /// transmitter changes of the retained interval, in tick order.
    ///
    /// # Errors
    /// Refuses a bad cut or state. An unsupported instruction leaves the
    /// console at its starting tick, before any drive on that tick.
    pub fn advance(
        &mut self,
        target: Time,
        drives: &mut Vec<(Time, u64)>,
    ) -> Result<(), LinkError> {
        let from = self.cut();
        if GamecomTimebase.reference_bounds(from, target).is_none() {
            return Err(StateError::InvalidScalar.into());
        }
        if from == target {
            return Ok(());
        }
        // Only a new step can fault. In particular a one-tick bench turn
        // inside an instruction never needs to take another recovery slot.
        if self.machine().now().edge < target.edge {
            self.system.save(&mut self.recovery)?;
        }
        let start = drives.len();
        let mut access = self.system.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let mut main = self.main;
        let mut pins = Pins(drives);
        if self.release {
            pins.serial_tx(from.edge, true);
        }
        let machine = pass.machine_mut();
        if let Err(fault) = machine.run_link(from, target, &mut main, &mut pins) {
            let stop = machine.now();
            // The ordinary fault replay runs timer 0 through the end of
            // the crossing instruction. Replay here with the linked cut.
            access.restore_recovery(&mut self.recovery)?;
            drives.truncate(start);
            if stop != from {
                self.advance(stop, drives)?;
            }
            return Err(LinkError::Instruction(fault));
        }
        pass.commit(target);
        self.main = main;
        self.release = false;
        Ok(())
    }

    fn flags(&self) -> [u8; 2] {
        [u8::from(self.main), u8::from(self.release)]
    }

    /// # Errors
    /// Refuses a provisional cut.
    pub fn digest(&mut self) -> Result<u64, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        let hash = self.system.state_hash(&mut scratch, &mut cache)?;
        // The same CPU boundary can stand for several different UART cuts.
        let at = xxh64(hash, &self.cut().edge.to_be_bytes());
        Ok(xxh64(at, &self.flags()))
    }

    /// # Errors
    /// Refuses a provisional cut.
    pub fn checkpoint(&self) -> Result<Vec<u8>, StateError> {
        let header = MAGIC.len() + 2;
        let mut bytes = vec![0; header + self.system.gamecom_positional_len()];
        bytes[..MAGIC.len()].copy_from_slice(MAGIC);
        bytes[MAGIC.len()..header].copy_from_slice(&self.flags());
        self.system
            .gamecom_encode(&mut bytes[header..], &mut self.system.state_scratch())?;
        bytes.extend_from_slice(&xxh64(0, &bytes).to_be_bytes());
        Ok(bytes)
    }

    /// # Errors
    /// Rejects damage or a different launch before changing any state.
    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let (body, sum) = bytes.split_last_chunk().ok_or(StateError::Truncated)?;
        if xxh64(0, body) != u64::from_be_bytes(*sum) {
            return Err(StateError::Envelope);
        }
        let Some([main, release, image @ ..]) = body.strip_prefix(MAGIC) else {
            return Err(StateError::Envelope);
        };
        if image.len() != self.system.gamecom_positional_len()
            || !matches!((*main, *release), (0, 0 | 1) | (1, 0))
        {
            return Err(StateError::InvalidScalar);
        }
        let mut scratch = self.system.state_scratch();
        self.system.access(&owner::KEY).replace_state(|state| {
            top_state::decode_checked(
                state,
                Form::Positional,
                image,
                &mut scratch,
                |s, params, cut| {
                    Machine::validate_cut(s, params, cut)?;
                    if *release != 0 && !s.registers_at_reset() {
                        return Err(StateError::InvalidScalar);
                    }
                    Ok(())
                },
            )
        })?;
        self.main = *main != 0;
        self.release = *release != 0;
        Ok(())
    }
}

impl Machine {
    fn run_link(
        &mut self,
        from: Time,
        target: Time,
        main: &mut bool,
        pins: &mut Pins<'_>,
    ) -> Result<(), Unsupported> {
        // The last main edge strictly before the starting cut. Edge zero
        // is the origin, not a completed period.
        let mut through = from.edge.saturating_sub(1) / TICKS_PER_PERIOD;
        let last = (target.edge - 1) / TICKS_PER_PERIOD;
        loop {
            let end = last.min(self.now / TICKS_PER_PERIOD);
            if *main && end > through {
                // Both a board step and its remaining tail fit in u32.
                let periods = u32::try_from(end - through).expect("one board step");
                self.timer0(through * TICKS_PER_PERIOD, periods, pins);
            }
            if self.now >= target.edge {
                return Ok(());
            }
            through = end;
            *main = self
                .step_except_timer0(self.budget(target.edge), pins)?
                .main;
        }
    }
}
