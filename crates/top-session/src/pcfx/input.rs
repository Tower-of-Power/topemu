// SPDX-License-Identifier: MPL-2.0
//! Host events to timed PC-FX board inputs. The board's own host queue orders
//! them by timestamp and acceptance ordinal, and states carry that queue, so
//! the session keeps no input queue of its own.

use alloc::vec::Vec;
use top_core::{
    SubmitError,
    pcfx::{PcfxHostEvent, PcfxPortDevice},
};
use top_host_api::{ControlError, EventError, HostEventKind, PortDevice, Time};

use super::{PcfxSession, movie::PcfxMovieEntry};

pub(super) const PORTS: u8 = 2;

pub(super) fn devices() -> Vec<PortDevice> {
    [
        (PcfxPortDevice::None, "Disconnected"),
        (PcfxPortDevice::Pad, "PC-FX pad"),
        (PcfxPortDevice::Mouse, "PC-FX mouse"),
    ]
    .into_iter()
    .map(|(device, label)| PortDevice {
        id: device_id(device),
        label: label.into(),
    })
    .collect()
}

/// Libretro device ids.
pub(super) const fn device_id(device: PcfxPortDevice) -> u32 {
    match device {
        PcfxPortDevice::None => 0,
        PcfxPortDevice::Pad => 1,
        PcfxPortDevice::Mouse => 2,
    }
}

pub(super) const fn device_from_id(id: u32) -> Option<PcfxPortDevice> {
    match id {
        0 => Some(PcfxPortDevice::None),
        1 => Some(PcfxPortDevice::Pad),
        2 => Some(PcfxPortDevice::Mouse),
        _ => None,
    }
}

pub(super) fn port(port: u32) -> Result<u8, EventError> {
    u8::try_from(port)
        .ok()
        .filter(|&port| port < PORTS)
        .ok_or(EventError::Unsupported)
}

pub(super) const fn control_error(error: EventError) -> ControlError {
    match error {
        EventError::Refused | EventError::Full => ControlError::Refused,
        EventError::Past => ControlError::Invalid,
        EventError::Unsupported => ControlError::Unsupported,
    }
}

/// Map libretro pad bits to the pad word of the board specification. A, B, Y,
/// X, L and R are I to VI; Start is RUN; L2 and R2 hold the MODE switches in
/// position B.
pub(super) const fn pad_word(buttons: u16) -> u16 {
    const MAP: [(u8, u8); 14] = [
        (8, 0),
        (0, 1),
        (1, 2),
        (9, 3),
        (10, 4),
        (11, 5),
        (2, 6),
        (3, 7),
        (4, 8),
        (7, 9),
        (5, 10),
        (6, 11),
        (12, 12),
        (13, 14),
    ];
    let mut word = 0;
    let mut index = 0;
    while index < MAP.len() {
        let (host, guest) = MAP[index];
        if buttons & (1 << host) != 0 {
            word |= 1 << guest;
        }
        index += 1;
    }
    word
}

impl PcfxSession {
    /// Queue a timed board input: pad, mouse, device swap, disc change or
    /// console reset.
    ///
    /// # Errors
    /// Refuses a foreign or past time, debug writes, a full queue, and live
    /// input during movie playback.
    pub fn submit_input(&mut self, at: Time, event: PcfxHostEvent) -> Result<(), EventError> {
        if self.playback.is_some() || matches!(event, PcfxHostEvent::Write { .. }) {
            return Err(EventError::Refused);
        }
        let accepted_at = self.cut();
        self.admit(at, event)?;
        if event == PcfxHostEvent::Reset {
            self.debugger_reset_admitted();
        }
        if let Some(movie) = &mut self.recording {
            movie.entries.push(PcfxMovieEntry {
                accepted_at,
                at,
                event,
            });
        }
        Ok(())
    }

    pub(super) fn admit(&mut self, at: Time, event: PcfxHostEvent) -> Result<(), EventError> {
        // An eject remembers what it removed; an insert what it mounted.
        let selected = match event {
            PcfxHostEvent::Disc(disc) => disc.or(self.system.pcfx_disc(at).0),
            _ => None,
        };
        self.system
            .submit_pcfx(at, event)
            .map_err(|error| match error {
                SubmitError::Past => EventError::Past,
                SubmitError::Full => EventError::Full,
                SubmitError::Invalid => EventError::Unsupported,
            })?;
        self.selected = selected.unwrap_or(self.selected);
        Ok(())
    }

    /// Choose the disc the next insert mounts. The tray must be open.
    pub(super) fn select_disc(&mut self, at: Time, index: u32) -> Result<(), EventError> {
        let index = u8::try_from(index)
            .ok()
            .filter(|&index| usize::from(index) < self.discs.len())
            .ok_or(EventError::Unsupported)?;
        if self.playback.is_some() || !self.system.pcfx_disc(at).1 {
            return Err(EventError::Refused);
        }
        self.selected = index;
        Ok(())
    }

    /// The timed input for a host event, or `None` when there is nothing to do:
    /// a pad poll of a seat that holds no pad (hosts poll both), or a tray
    /// already where it was asked to be.
    pub(super) fn host_input(
        &self,
        at: Time,
        kind: &HostEventKind,
    ) -> Result<Option<PcfxHostEvent>, EventError> {
        match *kind {
            HostEventKind::Pad {
                port: seat,
                buttons,
            } => {
                let port = port(seat)?;
                Ok(
                    (self.system.pcfx_port_device(port, at) == Some(PcfxPortDevice::Pad)).then(
                        || PcfxHostEvent::Pad {
                            port,
                            buttons: pad_word(buttons),
                        },
                    ),
                )
            }
            HostEventKind::Mouse {
                port: seat,
                dx,
                dy,
                buttons,
            } => {
                let port = port(seat)?;
                if self.system.pcfx_port_device(port, at) != Some(PcfxPortDevice::Mouse) {
                    return Err(EventError::Unsupported);
                }
                Ok(Some(PcfxHostEvent::Mouse {
                    port,
                    // Left and right only.
                    buttons: buttons & 3,
                    dx,
                    // The host counts up as positive, the mouse counts down.
                    dy: dy.saturating_neg(),
                }))
            }
            HostEventKind::DiscEjected(ejected) if !self.discs.is_empty() => {
                Ok((self.system.pcfx_disc(at).1 != ejected)
                    .then(|| PcfxHostEvent::Disc((!ejected).then_some(self.selected))))
            }
            _ => Err(EventError::Unsupported),
        }
    }
}
