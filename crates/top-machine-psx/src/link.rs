// SPDX-License-Identifier: MPL-2.0
//! PlayStation SIO1 serial link timing on the headless bench (ADR-0040 §2.7).
//!
//! A CPU instruction or DMA stop part can span many system clocks. While
//! the rest of the board runs to the end of each step or DMA part as usual,
//! the SIO1 [`SerialTransceiver`] advances strictly through system clocks
//! before the exclusive bench cut. Incoming pin transitions (`RXD`, `CTS`,
//! `DSR`) take effect before the system clock edge at which they arrive,
//! even inside a multi-clock instruction or DMA stop, and outgoing pin
//! changes (`TXD`, `RTS`, `DTR`) are never published at or beyond the cut.
//!
//! [`LinkedPsx`] owns the `System<Psx>` so a cabled console cannot be mixed
//! with the standalone run loop or single-console state files. Its bench
//! checkpoint wraps the unmodified single-console positional image with the
//! `SerialTransceiver` state and the last emitted wire output level, leaving
//! single-console `PSX` chunks (`PXSR` v1) and identities untouched.

use alloc::{vec, vec::Vec};

use top_core::System;
use top_disc::MediaFault;
use top_psx::{SerialPins, SerialTransceiver, link::MAX_WIRE};
use top_state::{Form, Pod, Put, Slot, StateError, Stateful, xxh64};
use top_time::{PsxTimebase, PsxTimingProfile, Time};

use crate::{Machine, Psx, PsxExt, machine::Halt, run::owner};

const MAGIC: &[u8; 8] = b"PSXLNK\x01\0";

/// System clocks per bench turn of a cabled PlayStation pair: 32 audio sample
/// periods (`32 * 768 = 24,576` clocks, ~0.725 ms), strictly shorter than one
/// nominal NTSC or PAL field (ADR-0040 §2.5 S5).
pub const LINK_SLICE_CLOCKS: u64 = 24_576;

const _: () = {
    let ntsc = PsxTimebase::new(PsxTimingProfile::Ntsc);
    let pal = PsxTimebase::new(PsxTimingProfile::Pal);
    assert!(LINK_SLICE_CLOCKS * ntsc.system_clock() < 262 * ntsc.line());
    assert!(LINK_SLICE_CLOCKS * pal.system_clock() < 312 * pal.line());
};

/// One PlayStation console attached to a serial link cable from power-on.
pub struct LinkedPsx {
    system: System<Psx>,
    recovery: Slot<Machine>,
    recovery_link: SerialTransceiver,
    /// Last 3-bit output pin level emitted onto the cable.
    wire_out: u8,
}

/// Why a linked advance stopped before reaching the requested cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LinkError {
    State(StateError),
    Media(MediaFault),
}

impl From<StateError> for LinkError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

/// Coalesces output pin transitions so each tick emits at most its final
/// value, dropping any net no-op round-trip back to the pre-tick wire level.
struct Pins<'a> {
    drives: &'a mut Vec<(Time, u64)>,
    start: usize,
    initial: u64,
    pre_tick: u64,
}

impl<'a> Pins<'a> {
    fn new(drives: &'a mut Vec<(Time, u64)>, initial: u64) -> Self {
        let start = drives.len();
        Self {
            drives,
            start,
            initial,
            pre_tick: initial,
        }
    }

    fn push(&mut self, at: Time, level: u64) {
        if let Some(last) = self.drives[self.start..].last_mut()
            && last.0 == at
        {
            if level == self.pre_tick {
                self.drives.pop();
            } else {
                last.1 = level;
            }
            return;
        }
        let current = self.final_level();
        if level != current {
            self.pre_tick = current;
            self.drives.push((at, level));
        }
    }

    fn final_level(&self) -> u64 {
        self.drives[self.start..]
            .last()
            .map_or(self.initial, |&(_, value)| value)
    }
}

struct SliceWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl Put for SliceWriter<'_> {
    fn put(&mut self, bytes: &[u8]) {
        self.buf[self.pos..self.pos + bytes.len()].copy_from_slice(bytes);
        self.pos += bytes.len();
    }
}

impl LinkedPsx {
    /// Attach the serial link transceiver at the power-on cut.
    ///
    /// # Errors
    /// Refuses a provisional, already-running, already-linked, or serial-less
    /// console (such as PM-41 / PSone where `serial_port` is `false`).
    pub fn new(mut system: System<Psx>) -> Result<Self, StateError> {
        system.state().canonical()?;
        if system.cut() != Time::psx(0)
            || system.machine().now() != Time::psx(0)
            || !system.machine().profile().serial_port
            || system.machine().serial_link().is_some()
        {
            return Err(StateError::InvalidScalar);
        }
        system.access(&owner::KEY).drive(|machine| {
            machine.board.endpoint.serial_link = Some(SerialTransceiver::new());
        });
        Ok(Self {
            recovery: system.slot(),
            recovery_link: SerialTransceiver::new(),
            system,
            wire_out: SerialPins::IDLE.encode() as u8,
        })
    }

    /// Current published cut of this console.
    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    /// Passive inspection of the underlying machine. SIO1 stands at the cut;
    /// other units stand at the first step boundary at or after it.
    #[must_use]
    pub const fn machine(&self) -> &Machine {
        self.system.machine()
    }

    /// Time grid of this console profile.
    #[must_use]
    pub const fn timebase(&self) -> PsxTimebase {
        self.system.machine().board().timebase()
    }

    /// SHA-256 digest of the firmware and disc set for bench identity.
    #[must_use]
    pub fn media_digest(&self) -> [u8; 32] {
        self.machine().params.media_digest()
    }

    /// SHA-256 digest of console model, region and GPU revision for bench identity.
    #[must_use]
    pub fn options_digest(&self) -> [u8; 32] {
        self.machine().params.options_digest()
    }

    /// Plug or unplug a digital pad in connector 0 or 1.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn set_pad(&mut self, connector: usize, plugged: bool) -> Result<(), StateError> {
        self.system.psx_set_pad(connector, plugged)
    }

    /// Set pressed buttons on connector 0 or 1.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn set_buttons(&mut self, connector: usize, pressed: u16) -> Result<(), StateError> {
        self.system.psx_set_buttons(connector, pressed)
    }

    /// Move the console reset button. Going down resets the board and queues
    /// any output release for the next nonempty advance while keeping external
    /// inputs intact.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn set_reset_button(&mut self, down: bool) -> Result<(), StateError> {
        self.system.psx_set_reset_button(down, &mut ())
    }

    /// Soft-reset the console. Any active output drive is released to
    /// [`SerialPins::IDLE`] at the start of the next nonempty advance; external
    /// incoming pin levels survive.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn reset(&mut self) -> Result<(), StateError> {
        self.system.psx_reset(&mut ())
    }

    /// Update external incoming serial pins (`RXD`, `CTS`, `DSR`) at the cut.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn receive(&mut self, pins: SerialPins) -> Result<(), StateError> {
        self.system.access(&owner::KEY).admit(|machine| {
            let link = machine
                .board
                .endpoint
                .serial_link
                .as_mut()
                .ok_or(StateError::InvalidScalar)?;
            link.set_inputs(pins);
            Ok(())
        })
    }

    /// Run with stable incoming serial pins to an exclusive target cut.
    /// Appends any outgoing pin transitions in strictly increasing tick order,
    /// all strictly before `target`.
    ///
    /// # Errors
    /// Refuses a bad cut or provisional state. On a disc media fault, commits
    /// the exclusive prefix before the failing step and returns [`LinkError::Media`].
    pub fn advance(
        &mut self,
        target: Time,
        drives: &mut Vec<(Time, u64)>,
    ) -> Result<(), LinkError> {
        let from = self.cut();
        let time = self.timebase();
        if time
            .reference_bounds(time.profile(), from, target)
            .is_none()
        {
            return Err(StateError::InvalidScalar.into());
        }
        if from == target {
            return Ok(());
        }
        self.system.state().canonical()?;
        let current_link = self
            .machine()
            .serial_link()
            .copied()
            .ok_or(StateError::InvalidScalar)?;
        if self.machine().now().edge < target.edge {
            self.system.save(&mut self.recovery)?;
            self.recovery_link = current_link;
        }
        let start = drives.len();
        let wire_before = self.wire_out;
        let current_out = current_link.output_pins().encode();
        let mut access = self.system.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let mut pins = Pins::new(drives, u64::from(wire_before));
        if current_out != u64::from(wire_before) {
            pins.push(from, current_out);
        }
        let machine = pass.machine_mut();
        if let Err(fault) = machine.run_link(from, target, &mut pins) {
            let stop = machine.now();
            let media = match fault {
                Halt::Media(media) => media,
                Halt::Horizon => unreachable!("target was validated live"),
            };
            access.restore_recovery(&mut self.recovery)?;
            let link = self.recovery_link;
            access.drive(|restored| {
                restored.board.endpoint.serial_link = Some(link);
            });
            drives.truncate(start);
            self.wire_out = wire_before;
            if stop != from {
                self.advance(stop, drives)?;
            }
            return Err(LinkError::Media(media));
        }
        let wire_after = pins.final_level() as u8;
        pass.commit(target);
        self.wire_out = wire_after;
        Ok(())
    }

    /// Deterministic hash of the full linked console state at the cut.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn digest(&mut self) -> Result<u64, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        let hash = self.system.state_hash(&mut scratch, &mut cache)?;
        let link = self
            .machine()
            .serial_link()
            .ok_or(StateError::InvalidScalar)?;
        let link_hash = top_state::scalar_hash([6, 0, 0, 1], *b"PXSL", link);
        let at = xxh64(hash, &self.cut().edge.to_be_bytes());
        let with_link = xxh64(at, &link_hash.to_be_bytes());
        Ok(xxh64(with_link, &[self.wire_out]))
    }

    /// Encode a bench checkpoint including the SIO1 transceiver and wire state.
    ///
    /// # Errors
    /// Refuses a provisional cut.
    pub fn checkpoint(&self) -> Result<Vec<u8>, StateError> {
        let link = self
            .machine()
            .serial_link()
            .ok_or(StateError::InvalidScalar)?;
        let header = MAGIC.len() + 1 + SerialTransceiver::WIRE_LEN;
        let positional = top_state::size_bound(self.system.state());
        let mut bytes = vec![0; header + positional];
        bytes[..MAGIC.len()].copy_from_slice(MAGIC);
        bytes[MAGIC.len()] = self.wire_out;
        let mut writer = SliceWriter {
            buf: &mut bytes[MAGIC.len() + 1..header],
            pos: 0,
        };
        link.put(&mut writer);
        top_state::encode(
            self.system.state(),
            Form::Positional,
            &mut bytes[header..],
            &mut self.system.state_scratch(),
        )?;
        bytes.extend_from_slice(&xxh64(0, &bytes).to_be_bytes());
        Ok(bytes)
    }

    /// Restore a bench checkpoint atomically, rejecting damage or a foreign
    /// launch before changing any state.
    ///
    /// # Errors
    /// Returns [`StateError::Truncated`], [`StateError::Envelope`],
    /// [`StateError::InvalidScalar`], [`StateError::Identity`], or
    /// [`StateError::Layout`].
    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let (body, sum) = bytes.split_last_chunk::<8>().ok_or(StateError::Truncated)?;
        if xxh64(0, body) != u64::from_be_bytes(*sum) {
            return Err(StateError::Envelope);
        }
        let rest = body.strip_prefix(MAGIC).ok_or(StateError::Envelope)?;
        let (&wire_out, rest) = rest.split_first().ok_or(StateError::Truncated)?;
        if u64::from(wire_out) > MAX_WIRE {
            return Err(StateError::InvalidScalar);
        }
        if rest.len() < SerialTransceiver::WIRE_LEN {
            return Err(StateError::Truncated);
        }
        let (mut link_bytes, image) = rest.split_at(SerialTransceiver::WIRE_LEN);
        let mut link = SerialTransceiver::new();
        link.get(&mut link_bytes)?;
        if !link.is_valid() || image.len() != top_state::size_bound(self.system.state()) {
            return Err(StateError::InvalidScalar);
        }
        let mut scratch = self.system.state_scratch();
        let mut access = self.system.access(&owner::KEY);
        access.replace_state(|state| {
            top_state::decode_checked(
                state,
                Form::Positional,
                image,
                &mut scratch,
                Machine::validate_cut,
            )
        })?;
        access.drive(|machine| {
            machine.board.endpoint.serial_link = Some(link);
        });
        self.wire_out = wire_out;
        Ok(())
    }
}

impl Machine {
    fn run_link(&mut self, from: Time, target: Time, pins: &mut Pins<'_>) -> Result<(), Halt> {
        let tick = self.board.timebase().system_clock();
        let mut through = from.edge.saturating_sub(1) / tick;
        let last = (target.edge - 1) / tick;
        loop {
            let end = last.min(self.board.clock());
            if end > through {
                self.step_sio1(through, end, tick, pins);
                through = end;
            }
            if self.board.edge() >= target.edge {
                return Ok(());
            }
            let start_edge = self.board.edge();
            let before = self
                .board
                .endpoint
                .serial_link
                .as_ref()
                .expect("linked console has serial transceiver")
                .output_pins()
                .encode();
            self.advance()?;
            self.board.frames.clear();
            let after = self
                .board
                .endpoint
                .serial_link
                .as_ref()
                .expect("linked console has serial transceiver")
                .output_pins()
                .encode();
            if after != before {
                pins.push(Time::psx(start_edge), after);
            }
        }
    }

    fn step_sio1(&mut self, through: u64, end: u64, tick: u64, pins: &mut Pins<'_>) {
        let clocks = end - through;
        if let Some(link) = &mut self.board.endpoint.serial_link {
            link.step_clocks(clocks, |offset, out| {
                pins.push(Time::psx((through + offset) * tick), out.encode());
            });
        }
        self.board.sync_interrupts();
    }
}
