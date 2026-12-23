// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use top_core::tdo::{PBUS_SLOTS, TdoController, prelude::*};
use top_host_api::{ControlError, EventError, HostEventKind, PortDevice, StateError, Time};
use top_state::{Get, Pod, Put};

use super::TdoSession;

pub(super) const QUEUE_LIMIT: usize = 1_024;
pub(super) const EVENT_LEN: usize = 20;

/// A host operation on the lead-in tray or Control Port chain.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TdoInput {
    Controller {
        slot: u8,
        state: Option<TdoController>,
    },
    OpenTray,
    CloseTray,
    CloseEmpty,
}

/// A 3DO host operation on the exclusive reference grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TdoMovieEntry {
    pub at: Time,
    pub input: TdoInput,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(super) enum Port {
    None = 0,
    Pad = 1,
    Mouse = 2,
    Gun = 3,
    Flightstick = 4,
    ArcadeStick = 5,
    ArcadePod = 6,
}

impl Port {
    const ALL: [Self; 7] = [
        Self::None,
        Self::Pad,
        Self::Mouse,
        Self::Gun,
        Self::Flightstick,
        Self::ArcadeStick,
        Self::ArcadePod,
    ];

    pub(super) const fn of(state: Option<TdoController>) -> Self {
        match state {
            None => Self::None,
            Some(TdoController::Pad { .. }) => Self::Pad,
            Some(TdoController::Mouse { .. }) => Self::Mouse,
            Some(TdoController::LightGun { .. }) => Self::Gun,
            Some(TdoController::Flightstick { .. }) => Self::Flightstick,
            Some(TdoController::ArcadeStick { .. }) => Self::ArcadeStick,
            Some(TdoController::ArcadePod { .. }) => Self::ArcadePod,
        }
    }

    pub(super) const fn id(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Pad => 1,
            Self::Mouse => 2,
            Self::Gun => 4,
            Self::Flightstick => 5,
            Self::ArcadeStick => 257,
            Self::ArcadePod => 513,
        }
    }

    pub(super) fn from_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|port| port.id() == id)
    }

    pub(super) const fn neutral(self) -> Option<TdoController> {
        match self {
            Self::None => None,
            Self::Pad => Some(TdoController::Pad { buttons: 0 }),
            Self::Mouse => Some(TdoController::Mouse {
                buttons: 0,
                dx: 0,
                dy: 0,
            }),
            Self::Gun => Some(TdoController::LightGun {
                buttons: 0,
                aim: None,
            }),
            Self::Flightstick => Some(TdoController::Flightstick {
                buttons: 0,
                x: 512,
                y: 512,
                throttle: 512,
            }),
            Self::ArcadeStick => Some(TdoController::ArcadeStick { buttons: 0 }),
            Self::ArcadePod => Some(TdoController::ArcadePod {
                buttons: 0,
                cabinet: 0,
            }),
        }
    }
}

pub(super) fn devices() -> Vec<PortDevice> {
    Port::ALL
        .into_iter()
        .zip([
            "Disconnected",
            "3DO Control Pad",
            "3DO Mouse",
            "3DO GameGun",
            "Flightstick",
            "Arcade Stick",
            "Arcade Pod",
        ])
        .map(|(port, label)| PortDevice {
            id: port.id(),
            label: label.into(),
        })
        .collect()
}

pub(super) fn initial_ports() -> [Port; PBUS_SLOTS] {
    core::array::from_fn(|slot| if slot == 0 { Port::Pad } else { Port::None })
}

pub(super) fn port_slot(port: u32) -> Result<u8, EventError> {
    u8::try_from(port)
        .ok()
        .filter(|&slot| usize::from(slot) < PBUS_SLOTS)
        .ok_or(EventError::Unsupported)
}

pub(super) fn control_error(error: EventError) -> ControlError {
    match error {
        EventError::Refused | EventError::Full => ControlError::Refused,
        EventError::Past => ControlError::Invalid,
        EventError::Unsupported => ControlError::Unsupported,
    }
}

impl TdoSession {
    /// Queue a Control Port or tray operation at a live 3DO timestamp.
    /// Ties are applied in submission order, before the next machine edge.
    ///
    /// # Errors
    /// Refuses a foreign or past time, invalid slot, full queue, or live
    /// input during movie playback.
    pub fn submit_input(&mut self, at: Time, input: TdoInput) -> Result<(), EventError> {
        if self.playback.is_some() {
            return Err(EventError::Refused);
        }
        if !self.system.tdo_timebase().is_live(at) || !valid_input(input) {
            return Err(EventError::Unsupported);
        }
        if at.edge < self.cut().edge {
            return Err(EventError::Past);
        }
        if self.pending.len() >= QUEUE_LIMIT {
            return Err(EventError::Full);
        }
        let index = self
            .pending
            .partition_point(|entry| entry.at.edge <= at.edge);
        self.pending.insert(index, TdoMovieEntry { at, input });
        Ok(())
    }

    pub(super) fn requested_port(&self, at: Time, slot: u8) -> Option<Port> {
        let current = self.attached.get(usize::from(slot)).copied()?;
        Some(
            self.pending
                .iter()
                .rev()
                .find_map(|event| match event.input {
                    TdoInput::Controller {
                        slot: changed,
                        state,
                    } if changed == slot && event.at.edge <= at.edge => Some(Port::of(state)),
                    _ => None,
                })
                .unwrap_or(current),
        )
    }

    pub(super) fn host_input(
        &self,
        at: Time,
        kind: &HostEventKind,
    ) -> Result<TdoInput, EventError> {
        let (slot, state) = match *kind {
            HostEventKind::Pad { port, buttons } => {
                let slot = port_slot(port)?;
                let state = match self.requested_port(at, slot) {
                    Some(Port::Pad) => TdoController::Pad { buttons },
                    Some(Port::ArcadeStick) => TdoController::ArcadeStick { buttons },
                    Some(Port::ArcadePod) => arcade_pod(buttons),
                    Some(Port::Flightstick) => flightstick(buttons),
                    _ => return Err(EventError::Unsupported),
                };
                (slot, state)
            }
            HostEventKind::Mouse {
                port,
                dx,
                dy,
                buttons,
            } => {
                let slot = port_slot(port)?;
                if self.requested_port(at, slot) != Some(Port::Mouse) {
                    return Err(EventError::Unsupported);
                }
                // Host bits are Left, Right, Middle, Start. PBUS swaps Right/Middle.
                let buttons = (buttons & 9) | ((buttons & 2) << 1) | ((buttons & 4) >> 1);
                (slot, TdoController::Mouse { buttons, dx, dy })
            }
            HostEventKind::Gun {
                port,
                secondary: false,
                input,
            } => {
                let slot = port_slot(port)?;
                if self.requested_port(at, slot) != Some(Port::Gun) {
                    return Err(EventError::Unsupported);
                }
                let aim = (!input.offscreen).then_some([input.x, input.y]);
                (
                    slot,
                    TdoController::LightGun {
                        buttons: input.buttons,
                        aim,
                    },
                )
            }
            HostEventKind::DiscEjected(open) => {
                return Ok(if open {
                    TdoInput::OpenTray
                } else {
                    TdoInput::CloseTray
                });
            }
            HostEventKind::DiscIndex(0) if self.has_disc() => return Ok(TdoInput::CloseTray),
            HostEventKind::DiscIndex(index) if index == u32::from(self.has_disc()) => {
                return Ok(TdoInput::CloseEmpty);
            }
            _ => return Err(EventError::Unsupported),
        };
        Ok(TdoInput::Controller {
            slot,
            state: Some(state),
        })
    }

    pub(super) fn apply_input(&mut self, entry: TdoMovieEntry) {
        let TdoMovieEntry { at, input } = entry;
        if let TdoInput::Controller { slot, state } = input {
            if let Some(port) = self.attached.get_mut(usize::from(slot)) {
                *port = Port::of(state);
                let _ = self.system.tdo_set_controller(slot, state);
            }
            return;
        }

        // The core retains one scheduled tray edge. Keep its final tied
        // operation in Step 1, and apply earlier tied operations in order
        // so each fences pending transfers and advances the media generation.
        let follows = if let Some(playback) = &self.playback {
            tray_follows(playback.movie.entries.iter().skip(playback.cursor), at)
        } else {
            tray_follows(self.pending.iter(), at)
        };
        match (input, follows) {
            (TdoInput::OpenTray, true) => self.system.tdo_open_tray(),
            (TdoInput::CloseTray, true) => self.system.tdo_close_tray(),
            (TdoInput::CloseEmpty, true) => self.system.tdo_close_tray_empty(),
            (TdoInput::OpenTray, false) => self.system.tdo_schedule_tray_open(at.edge),
            (TdoInput::CloseTray, false) => self.system.tdo_schedule_tray_close(at.edge),
            (TdoInput::CloseEmpty, false) => self.system.tdo_schedule_tray_close_empty(at.edge),
            (TdoInput::Controller { .. }, _) => {}
        }
    }
}

fn tray_follows<'a>(mut entries: impl Iterator<Item = &'a TdoMovieEntry>, at: Time) -> bool {
    entries
        .find(|entry| entry.at != at || !matches!(entry.input, TdoInput::Controller { .. }))
        .is_some_and(|entry| entry.at == at)
}

pub(super) fn valid_input(input: TdoInput) -> bool {
    match input {
        TdoInput::Controller { slot, .. } => usize::from(slot) < PBUS_SLOTS,
        _ => true,
    }
}

pub(super) fn encode_entry(entry: TdoMovieEntry, output: &mut Vec<u8>) {
    entry.at.edge.put(&mut Bytes(output));
    let from = output.len();
    let (tag, slot) = match entry.input {
        TdoInput::Controller { slot, state } => (Port::of(state) as u8, slot),
        TdoInput::OpenTray => (7, 0),
        TdoInput::CloseTray => (8, 0),
        TdoInput::CloseEmpty => (9, 0),
    };
    output.extend_from_slice(&[tag, slot]);
    let mut wire = Bytes(output);
    match entry.input {
        TdoInput::Controller {
            state: Some(TdoController::Pad { buttons } | TdoController::ArcadeStick { buttons }),
            ..
        } => buttons.put(&mut wire),
        TdoInput::Controller {
            state: Some(TdoController::Mouse { buttons, dx, dy }),
            ..
        } => {
            buttons.put(&mut wire);
            wire.put(&dx.to_be_bytes());
            wire.put(&dy.to_be_bytes());
        }
        TdoInput::Controller {
            state: Some(TdoController::LightGun { buttons, aim }),
            ..
        } => {
            buttons.put(&mut wire);
            aim.put(&mut wire);
        }
        TdoInput::Controller {
            state:
                Some(TdoController::Flightstick {
                    buttons,
                    x,
                    y,
                    throttle,
                }),
            ..
        } => [buttons, x, y, throttle].put(&mut wire),
        TdoInput::Controller {
            state: Some(TdoController::ArcadePod { buttons, cabinet }),
            ..
        } => {
            buttons.put(&mut wire);
            cabinet.put(&mut wire);
        }
        _ => {}
    }
    output.resize(from + EVENT_LEN - 8, 0);
}

pub(super) fn decode_entry(mut bytes: &[u8]) -> Result<TdoMovieEntry, StateError> {
    let edge = take(&mut bytes)?;
    let [tag, slot] = Get::get(&mut bytes).map_err(crate::state::positional_error)?;
    let input = match (tag, slot) {
        (7, 0) => TdoInput::OpenTray,
        (8, 0) => TdoInput::CloseTray,
        (9, 0) => TdoInput::CloseEmpty,
        (0..=6, _) => TdoInput::Controller {
            slot,
            state: decode_controller(tag, &mut bytes)?,
        },
        _ => return Err(StateError::Invalid),
    };
    if edge == u64::MAX || !valid_input(input) || bytes.iter().any(|&byte| byte != 0) {
        return Err(StateError::Invalid);
    }
    Ok(TdoMovieEntry {
        at: Time::tdo(edge),
        input,
    })
}

fn decode_controller(tag: u8, bytes: &mut &[u8]) -> Result<Option<TdoController>, StateError> {
    Ok(Some(match tag {
        0 => return Ok(None),
        1 => TdoController::Pad {
            buttons: take(bytes)?,
        },
        2 => TdoController::Mouse {
            buttons: take(bytes)?,
            dx: i32::from_be_bytes(bytes.get().map_err(crate::state::positional_error)?),
            dy: i32::from_be_bytes(bytes.get().map_err(crate::state::positional_error)?),
        },
        3 => TdoController::LightGun {
            buttons: take(bytes)?,
            aim: take(bytes)?,
        },
        4 => {
            let [buttons, x, y, throttle] = take(bytes)?;
            TdoController::Flightstick {
                buttons,
                x,
                y,
                throttle,
            }
        }
        5 => TdoController::ArcadeStick {
            buttons: take(bytes)?,
        },
        6 => TdoController::ArcadePod {
            buttons: take(bytes)?,
            cabinet: take(bytes)?,
        },
        _ => return Err(StateError::Invalid),
    }))
}

pub(super) fn take<T: Pod + Default>(bytes: &mut &[u8]) -> Result<T, StateError> {
    let mut value = T::default();
    value.get(bytes).map_err(crate::state::positional_error)?;
    Ok(value)
}

struct Bytes<'a>(&'a mut Vec<u8>);

impl Put for Bytes<'_> {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

// The digital host fallback uses Select + X as the hat and throttle modifier.
fn flightstick(buttons: u16) -> TdoController {
    const SELECT: u16 = 1 << 2;
    const DIRECTIONS: u16 = 0xf0;
    const X: u16 = 1 << 9;
    let modifier = buttons & (SELECT | X) == (SELECT | X);
    // Provisional digital axis polarity (Up/Left -> 0, Down/Right -> 1023); see U-1073.
    let axis =
        |negative: u16, positive: u16| match (buttons & negative != 0, buttons & positive != 0) {
            (true, false) => 0,
            (false, true) => 1023,
            _ => 512,
        };
    let fire = if modifier { 0 } else { (buttons & X) << 4 };
    TdoController::Flightstick {
        buttons: (buttons
            & if modifier {
                !(SELECT | X | (1 << 10) | (1 << 11))
            } else {
                !DIRECTIONS
            })
            | fire,
        x: if modifier { 512 } else { axis(1 << 6, 1 << 7) },
        y: if modifier { 512 } else { axis(1 << 4, 1 << 5) },
        throttle: if modifier {
            axis(1 << 10, 1 << 11)
        } else {
            512
        },
    }
}

fn arcade_pod(buttons: u16) -> TdoController {
    let second = buttons & (1 << 2) != 0;
    let coin = u8::from(buttons & (1 << 9) != 0);
    let start = u8::from(buttons & (1 << 3) != 0);
    let service = u8::from(second && buttons & (1 << 8) != 0);
    TdoController::ArcadePod {
        buttons,
        cabinet: (coin << u8::from(second)) | (start << (3 - u8::from(second))) | (service << 4),
    }
}
