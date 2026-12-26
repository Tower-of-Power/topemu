// SPDX-License-Identifier: MPL-2.0
//! A paused movie editor. Only a page of rows crosses the driver boundary.
//! Cells and positions stay in the workbench, including the record count at
//! a cut with several admissions (ADR-0042 §2.7).

use std::ops::Range;

use top_host_api::HostEventKind;
use top_workbench::{Fill, InputRoll, Marker, PadColumn, Position, RollError, RollRow, SeatIndex};

/// Each command returns an updated [`RollPage`]. Stop saves the entire log,
/// even when the preview stands in its middle.
#[derive(Debug)]
pub enum RollCommand {
    Open,
    Page(u64),
    Edit(RollEdit),
    Seek(u64),
}

#[derive(Debug)]
pub enum RollEdit {
    Set {
        turn: u64,
        pad: PadColumn,
        buttons: u16,
    },
    Paint {
        turns: Range<u64>,
        pad: PadColumn,
        mask: u16,
        pressed: bool,
    },
    Insert {
        at: u64,
        count: u64,
        fill: Fill,
    },
    Delete {
        turns: Range<u64>,
    },
    Marker {
        turn: u64,
        label: Option<String>,
    },
    Sample {
        turn: u64,
        index: usize,
        kind: HostEventKind,
    },
}

#[derive(Debug)]
pub struct RollPad {
    pub column: PadColumn,
    /// Mask and guest button name, in the device's display order.
    pub buttons: Vec<(u16, String)>,
}

#[derive(Debug)]
pub struct RollSample {
    pub turn: u64,
    pub seat: SeatIndex,
    pub index: usize,
    pub kind: HostEventKind,
}

#[derive(Debug)]
pub struct RollPage {
    pub turns: Range<u64>,
    pub focus: u64,
    /// Absent after an edit behind the cursor until the next seek.
    pub current: Option<u64>,
    pub pads: Vec<RollPad>,
    pub rows: Vec<RollRow>,
    pub samples: Vec<RollSample>,
    pub markers: Vec<Marker>,
    pub keyframes: Vec<u64>,
    pub rerecords: u64,
}

pub(crate) struct Editor {
    pub(crate) roll: InputRoll,
    pub(crate) live: Option<Position>,
    pub(crate) focus: u64,
    /// Return the game to the cut at which the editor was opened. Preview
    /// writes must never replace a player's durable saves.
    pub(crate) entry: Vec<u8>,
    pub(crate) cheats: top_cheats::Patches,
}

impl Editor {
    pub(crate) fn edit(&mut self, edit: RollEdit) -> Result<(), RollError> {
        let roll = &mut self.roll;
        let check_pad = |pad: &PadColumn| {
            if roll.columns().contains(pad) {
                Ok(())
            } else {
                Err(RollError::Turn)
            }
        };
        let focus = match edit {
            RollEdit::Set { turn, pad, buttons } => {
                check_pad(&pad)?;
                roll.set_pad(turn, pad, buttons)?;
                turn
            }
            RollEdit::Paint {
                turns,
                pad,
                mask,
                pressed,
            } => {
                check_pad(&pad)?;
                let start = turns.start;
                roll.paint(turns, pad, mask, pressed)?;
                start
            }
            RollEdit::Insert { at, count, fill } => {
                let rows = roll.rows();
                if (rows.end - rows.start).saturating_add(count) > super::MAX_MOVIE_TURNS {
                    return Err(RollError::TooLong);
                }
                roll.insert_fields(at, count, fill)?;
                at
            }
            RollEdit::Delete { turns } => {
                let start = turns.start;
                roll.delete_fields(turns, false)?;
                start
            }
            RollEdit::Marker { turn, label } => {
                if let Some(label) = label {
                    roll.set_marker(turn, &label)?;
                } else {
                    roll.row_position(turn).ok_or(RollError::Turn)?;
                    roll.remove_marker(turn);
                }
                turn
            }
            RollEdit::Sample { turn, index, kind } => {
                roll.replace_sample(turn, index, kind)?;
                turn
            }
        };
        if let Some(turn) = roll.take_stale() {
            let at = roll.row_position(turn).ok_or(RollError::Turn)?;
            self.live = self.live.filter(|&live| live <= at);
        }
        self.focus = focus;
        Ok(())
    }

    pub(crate) fn page(&self, pads: Vec<RollPad>) -> RollPage {
        const ROWS: u64 = 64;
        let turns = self.roll.rows();
        let start = self
            .focus
            .saturating_sub(ROWS / 2)
            .min(turns.end.saturating_sub(ROWS))
            .max(turns.start);
        let end = start.saturating_add(ROWS).min(turns.end);
        let movie = self.roll.movie();
        let records = movie.log.records();
        let first = records.partition_point(|record| record.turn() < start);
        let samples = records
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, record)| record.turn() < end)
            .filter_map(|(index, record)| {
                use HostEventKind::{
                    Device, Gun, Keys, Mouse, Paddle, Ps2Byte, SaturnKey, ScKeyboard, XbandKey,
                };
                let top_workbench::Record::Input { turn, seat, event } = record else {
                    return None;
                };
                matches!(
                    event.kind,
                    Mouse { .. }
                        | Gun { .. }
                        | Paddle { .. }
                        | Keys { .. }
                        | Ps2Byte { .. }
                        | SaturnKey { .. }
                        | XbandKey { .. }
                        | ScKeyboard { .. }
                        | Device { .. }
                )
                .then(|| RollSample {
                    turn: *turn,
                    seat: *seat,
                    index,
                    kind: event.kind.clone(),
                })
            })
            .collect();
        RollPage {
            turns,
            focus: self.focus,
            current: self.live.map(|pos| pos.turns),
            pads,
            rows: self.roll.page(start..end),
            samples,
            markers: self.roll.markers(),
            keyframes: movie.keyframes.iter().map(|frame| frame.at.turns).collect(),
            rerecords: movie.counters.as_ref().map_or(0, |c| c.rerecords),
        }
    }
}
