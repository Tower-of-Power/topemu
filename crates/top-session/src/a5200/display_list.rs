// SPDX-License-Identifier: MPL-2.0
//! Decode bytes ANTIC actually fetched, including jumps and 1 KiB DL wrapping.
//! The Atari XEGS session shares the decoder.

use alloc::vec::Vec;

use top_core::a5200::prelude::*;
use top_host_api::{
    A5200DisplayInstruction, A5200DisplayListView, A5200DisplayPicture, A5200EventDetail,
    A5200SlotOwner, A5200VideoEvent, A5200VideoMemory,
};

use super::{A5200Session, present::A5200Crop};

impl A5200Session {
    pub(super) fn display_list_view(&self) -> A5200DisplayListView {
        let events = self.video_events();
        let frame = events.last().map(|event| event.position.frame);
        let layout = self.system.a5200_antic_memory_layout();
        let picture = self.retained_picture().and_then(|picture| {
            (Some(picture.field?.index) == frame).then(|| A5200DisplayPicture {
                top_line: match self.settings.0.crop {
                    A5200Crop::Active => 8,
                    A5200Crop::FullRaster => 0,
                },
                width: picture.width,
                height: picture.height,
                xrgb: picture.pixels.to_vec(),
            })
        });
        view(
            events,
            (layout.charset, layout.player_missile, layout.single_line),
            |address| self.system.a5200_peek(address),
            picture,
        )
    }
}

/// The view of one frame's events. The layout is ANTIC's character sets,
/// player/missile areas and player resolution.
#[allow(clippy::type_complexity)]
pub(crate) fn view(
    events: &[A5200VideoEvent],
    (charset, player_missile, single_line): ([(u16, u16); 2], [(u16, u16); 5], bool),
    peek: impl Fn(u16) -> u8,
    picture: Option<A5200DisplayPicture>,
) -> A5200DisplayListView {
    let (instructions, addresses) = decode(events);
    let read = |(start, len): (u16, u16)| A5200VideoMemory {
        start,
        bytes: (0..len)
            .map(|offset| peek(start.wrapping_add(offset)))
            .collect(),
    };
    let screen_memory = addresses
        .into_iter()
        .map(|start| A5200VideoMemory {
            start,
            bytes: (0..0x1000)
                .map(|offset| peek((start & 0xf000) | (start.wrapping_add(offset) & 0x0fff)))
                .collect(),
        })
        .collect();
    A5200DisplayListView {
        frame: events.last().map(|event| event.position.frame),
        instructions,
        picture,
        charset: charset.map(read),
        player_missile: player_missile.map(read),
        single_line,
        screen_memory,
    }
}

fn decode(events: &[A5200VideoEvent]) -> (Vec<A5200DisplayInstruction>, Vec<u16>) {
    let mut rows: Vec<A5200DisplayInstruction> = Vec::new();
    let mut addresses = Vec::new();
    let mut memory = None;
    let mut low = None;
    for event in events {
        let line = event.position.scanline;
        let A5200EventDetail::Read {
            owner,
            address,
            value,
        } = event.detail
        else {
            continue;
        };
        match owner {
            A5200SlotOwner::DisplayList if event.position.cycle == 1 => {
                if let Some(row) = rows.last_mut() {
                    row.lines.end = line.max(row.lines.end);
                }
                low = None;
                rows.push(A5200DisplayInstruction {
                    address,
                    opcode: value,
                    operand: None,
                    lines: line..line + 1,
                    memory: (value & 15 >= 2 && value & 0x40 == 0)
                        .then_some(memory)
                        .flatten(),
                });
            }
            A5200SlotOwner::Lms | A5200SlotOwner::DisplayList => {
                let Some(row) = rows.last_mut().filter(|row| row.lines.start == line) else {
                    continue;
                };
                // ANTIC fetches the low operand at c6 and the high operand at c7.
                match event.position.cycle {
                    6 => low = Some(value),
                    7 => {
                        let Some(low) = low.take() else { continue };
                        let target = u16::from_le_bytes([low, value]);
                        row.operand = Some(target);
                        if row.opcode & 15 >= 2 {
                            let index = addresses
                                .iter()
                                .position(|&start| start == target)
                                .unwrap_or_else(|| {
                                    addresses.push(target);
                                    addresses.len() - 1
                                });
                            memory = Some(index);
                            row.memory = memory;
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if let Some(row) = rows.last_mut()
        && let Some(last) = events.last()
    {
        row.lines.end = (last.position.scanline + 1).min(248).max(row.lines.end);
    }
    (rows, addresses)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::A5200Position;

    #[test]
    fn decode_fetched_lms_and_jump_across_display_list_page() {
        let read = |scanline, cycle, owner, address, value| A5200VideoEvent {
            position: A5200Position {
                frame: 0,
                scanline,
                cycle,
            },
            detail: A5200EventDetail::Read {
                owner,
                address,
                value,
            },
            pc: None,
        };
        let dl = A5200SlotOwner::DisplayList;
        let lms = A5200SlotOwner::Lms;
        let (rows, addresses) = decode(&[
            read(8, 1, dl, 0x13ff, 0xf2),
            read(8, 6, lms, 0x1000, 0x81),
            read(8, 7, lms, 0x1001, 0x23),
            read(16, 1, dl, 0x1002, 0x02),
            read(24, 1, dl, 0x1003, 0x41),
            read(24, 6, dl, 0x1004, 0x20),
            read(24, 7, dl, 0x1005, 0x10),
        ]);
        assert_eq!(addresses, [0x2381]);
        assert_eq!(rows[0].lines, 8..16);
        assert_eq!(rows[1].lines, 16..24);
        assert_eq!(rows[1].memory, Some(0));
        assert_eq!(rows[2].operand, Some(0x1020));
        assert_eq!(rows[2].lines, 24..25);
    }
}
