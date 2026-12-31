// SPDX-License-Identifier: MPL-2.0
//! Host session for one local GBA cable or wireless pair (ADR-0034).

use alloc::vec::Vec;
use core::num::NonZeroU64;
use top_core::{
    System,
    gba::{
        GbaConfigError, GbaConsole, GbaContent, GbaCut, GbaIdentity, GbaInput, GbaInputEvent,
        GbaLinkExt, GbaLinkStateExt, InputError, SeatId,
        cart::{CartError, CartWiring, RtcSeed},
        link::{GbaLink, GbaLinkConfig, GbaLinkFileTools, GbaLinkMachine, GbaLinkTopology},
    },
};
use top_host_api::{
    EventError, FrameRef, StateError,
    clock::{ClockAct, ClockValue},
};
use top_state::{HashCache, Scratch};

use super::{
    GbaCartInputs, GbaFirmware, GbaGamePak, GbaRunError, gba_keys_from_host_buttons, launch_config,
};
use crate::{history::History, state::file_error};

mod netplay;
mod output;
mod state;

pub use netplay::{
    GBA_LINK_NETPLAY_VERSION, GbaLinkColdStart, GbaLinkConfirmedSlice, GbaLinkFrontier,
    GbaLinkNetplay, GbaLinkNetplayError, GbaLinkNetplayInput, GbaLinkNetplayMode,
    GbaLinkNetplaySave, GbaLinkPeerIdentity, GbaLinkResync,
};
pub use output::{GbaLinkPicture, GbaLinkSeatOutput, GbaLinkSliceOutput};
pub use state::GbaLinkCheckpoint;
pub use top_core::gba::link::GbaLinkError;

use super::saves::GbaSaveKey;
use output::{Capture, VideoState};

/// Resolved boot media and cold cartridge inputs for one seat.
pub struct GbaLinkSeatBoot {
    pub console: GbaConsole,
    pub firmware: GbaFirmware,
    pub pak: Option<GbaGamePak>,
    pub cold: GbaCartInputs,
}

impl GbaLinkSeatBoot {
    /// Resolve the file identity before loading this seat's cold inputs.
    #[must_use]
    pub fn save_key(&self, seat: SeatId) -> Option<GbaSaveKey> {
        let mut key = self.pak.as_ref()?.save_key();
        key.seat = seat;
        Some(key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaLinkSeatIdentity {
    pub machine: GbaIdentity,
    pub save_key: Option<GbaSaveKey>,
    pub cold: GbaCartInputs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaLinkSessionError {
    Launch(GbaLinkError),
    State(StateError),
    Run(GbaRunError),
}

/// Durable output at the last confirmed cut. The save key also identifies
/// the cartridge's RTC file when it has a calendar without writable backup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaLinkSave<'a> {
    pub key: GbaSaveKey,
    pub bytes: &'a [u8],
    pub rtc: Option<RtcSeed>,
}

/// The desktop can present each seat separately or compose a mosaic from
/// the same confirmed output. Audio selection is a host decision.
pub struct GbaLinkSession {
    system: System<GbaLink>,
    topology: GbaLinkTopology,
    seats: Vec<GbaLinkSeatIdentity>,
    scratch: Scratch<GbaLinkMachine>,
    hash: Option<HashCache>,
    file: GbaLinkFileTools,
    capture: Capture,
    confirmed: Option<GbaLinkSliceOutput>,
    retained_cut: Option<GbaCut>,
    history: Option<History<GbaLinkMachine, VideoState>>,
    saves_detached: bool,
    /// The player was told that a save is detached.
    detach_told: bool,
}

impl GbaLinkSession {
    /// Mount every seat and the common cable before the first instruction.
    ///
    /// # Errors
    /// Refuses incompatible seat configurations or cold inputs.
    pub fn launch(
        instance: NonZeroU64,
        topology: GbaLinkTopology,
        seats: Vec<GbaLinkSeatBoot>,
    ) -> Result<Self, GbaLinkSessionError> {
        Self::from_config(GbaLinkConfig {
            instance,
            topology,
            seats: seats
                .into_iter()
                .map(|seat| {
                    launch_config(seat.console, instance, seat.firmware, seat.pak, seat.cold)
                })
                .collect(),
        })
    }

    /// # Errors
    /// Refuses invalid topology, invalid seat media and clock seeds,
    /// or incompatible state layouts.
    pub fn from_config(config: GbaLinkConfig) -> Result<Self, GbaLinkSessionError> {
        let topology = config.topology;
        if !topology.accepts(config.seats.len()) {
            return Err(GbaLinkSessionError::Launch(GbaLinkError::Topology));
        }
        let mut clocks = Vec::new();
        for (i, seat) in (0u8..).zip(&config.seats) {
            let rtc = seat.cartridge.rtc;
            if !rtc.is_valid() {
                let error = GbaConfigError::Cartridge(CartError::InvalidRtcSeed);
                return Err(GbaLinkSessionError::Launch(GbaLinkError::Seat(
                    SeatId(i),
                    error,
                )));
            }
            clocks.push(rtc);
        }
        let system = System::new_gba_link(config).map_err(GbaLinkSessionError::Launch)?;
        let seats = (0u8..)
            .zip(system.gba_link_identities().iter().zip(clocks))
            .map(|(i, (&machine, rtc))| {
                let seat = SeatId(i);
                let save_key = match machine.content {
                    GbaContent::Cartridge(media) => Some(GbaSaveKey {
                        media_sha256: media.sha256,
                        hardware: machine.save_hardware,
                        seat,
                    }),
                    _ => None,
                };
                let save = system
                    .gba_link_backup(seat)
                    .filter(|bytes| !bytes.is_empty())
                    .map(Into::into);
                GbaLinkSeatIdentity {
                    machine,
                    save_key,
                    cold: GbaCartInputs { save, rtc },
                }
            })
            .collect::<Vec<_>>();
        let capture = Capture::new(seats.len(), Some(GbaCut::new(0)));
        Ok(Self {
            scratch: system.gba_link_scratch(),
            hash: None,
            file: system
                .gba_link_file_tools()
                .map_err(|error| GbaLinkSessionError::State(file_error(error)))?,
            system,
            topology,
            seats,
            capture,
            confirmed: None,
            retained_cut: None,
            history: None,
            saves_detached: false,
            detach_told: false,
        })
    }

    #[must_use]
    pub const fn cut(&self) -> GbaCut {
        GbaCut::new(self.system.cut().edge)
    }

    #[must_use]
    pub const fn topology(&self) -> GbaLinkTopology {
        self.topology
    }

    #[must_use]
    pub fn seats(&self) -> &[GbaLinkSeatIdentity] {
        &self.seats
    }

    /// The board of a seat's Game Pak, `None` without one.
    #[must_use]
    pub fn wiring(&self, seat: SeatId) -> Option<CartWiring> {
        self.system.gba_link_wiring(seat)
    }

    /// Latest closed picture for each seat, retained across slices with no
    /// new field and restored along with the picture prefix on rewind.
    #[must_use]
    pub fn video(&self, seat: SeatId) -> Option<FrameRef<'_>> {
        Some(
            self.capture
                .video
                .last
                .get(usize::from(seat.0))?
                .as_ref()?
                .frame(),
        )
    }

    #[must_use]
    pub const fn confirmed_output(&self) -> Option<&GbaLinkSliceOutput> {
        self.confirmed.as_ref()
    }

    /// Whole-composition confirmation gates every seat's durable output.
    #[must_use]
    pub fn confirmed_save(&self, seat: SeatId) -> Option<GbaLinkSave<'_>> {
        if self.saves_detached || self.retained_cut != Some(self.cut()) {
            return None;
        }
        self.save_at_cut(seat)
    }

    /// The notice that battery writes stopped, once per session.
    pub fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        if self.detach_told
            || !self.saves_detached
            || !(0u8..)
                .take(self.seats.len())
                .any(|seat| self.save_at_cut(SeatId(seat)).is_some())
        {
            return None;
        }
        self.detach_told = true;
        Some(crate::save_notice::detached(self.cut().into()))
    }

    /// The clock of a seat's cartridge, for the player. `None` without one.
    #[must_use]
    pub fn clock_value(&self, seat: SeatId) -> Option<ClockValue> {
        let clock = self.system.gba_link_rtc(seat);
        clock.as_ref().map(super::saves::clock_value)
    }

    fn save_at_cut(&self, seat: SeatId) -> Option<GbaLinkSave<'_>> {
        let key = self.seats.get(usize::from(seat.0))?.save_key?;
        let bytes = self.system.gba_link_backup(seat)?;
        let rtc = self.system.gba_link_rtc(seat);
        (!bytes.is_empty() || rtc.is_some()).then_some(GbaLinkSave { key, bytes, rtc })
    }

    /// # Errors
    /// Refuses invalid or unordered input.
    pub fn queue_input(&mut self, input: GbaInputEvent) -> Result<(), InputError> {
        self.system.queue_gba_link_input(input)
    }

    /// Change the clock of one console's Game Pak at the current cut.
    ///
    /// # Errors
    /// Refuses a seat that is not there and a pak without a clock.
    pub fn change_clock(&mut self, seat: SeatId, act: ClockAct) -> Result<(), EventError> {
        self.system
            .gba_link_change_clock(seat, act)
            .map_err(|_| EventError::Unsupported)
    }

    /// Stamp a typed input using the next sequence on this seat.
    ///
    /// # Errors
    /// Refuses invalid, unordered or out-of-range events.
    pub fn push_input(
        &mut self,
        seat: SeatId,
        at: GbaCut,
        input: GbaInput,
    ) -> Result<(), InputError> {
        let seq = self
            .system
            .gba_link_last_input_seq(seat)
            .map_or(Ok(0), |seq| {
                seq.checked_add(1).ok_or(InputError::OutOfOrder)
            })?;
        self.queue_input(GbaInputEvent {
            at,
            seat,
            seq,
            input,
        })
    }

    /// # Errors
    /// Refuses invalid seats and input outside the current timeline.
    pub fn push_buttons(
        &mut self,
        seat: SeatId,
        at: GbaCut,
        buttons: u16,
    ) -> Result<(), InputError> {
        self.push_input(
            seat,
            at,
            GbaInput::Keys(gba_keys_from_host_buttons(buttons)),
        )
    }

    /// Run one anchor slice and publish only its accepted outputs.
    ///
    /// # Errors
    /// Refuses invalid execution state.
    pub fn run_slice(&mut self) -> Result<Option<&GbaLinkSliceOutput>, GbaLinkSessionError> {
        let start = self.cut();
        self.system
            .run_gba_link_slice(&mut self.capture)
            .map_err(GbaLinkSessionError::Run)?;
        let Some(output) = self.finish_slice(start) else {
            return Ok(None);
        };
        self.confirmed = Some(output);
        self.retained_cut = Some(self.cut());
        Ok(self.confirmed.as_ref())
    }

    fn finish_slice(&mut self, start: GbaCut) -> Option<GbaLinkSliceOutput> {
        let end = self.cut();
        if start == end {
            return None;
        }
        let (index, aligned) = self.system.gba_link_anchor_picture();
        self.capture.anchor(end, index, aligned);
        Some(self.capture.confirm(start, end))
    }

    fn clear_rewind(&mut self) {
        if let Some(history) = &mut self.history {
            history.forget();
        }
    }
}

#[cfg(test)]
mod tests;
