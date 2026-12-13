// SPDX-License-Identifier: MPL-2.0
//! Independent QOI2 pictures per crates/top-content/src/mmi/mod.rs notes 5-8.

use std::ops::Range;

pub(super) struct DecodeError {
    pub offset: usize,
    pub detail: &'static str,
}

/// Decode exactly `pixels` output pixels. A run emits one range so the VBI
/// indexer can skip pixels outside its four rows without expanding the run.
pub(super) fn decode(
    payload: &[u8],
    pixels: usize,
    mut emit: impl FnMut(Range<usize>, [u8; 3]),
) -> Result<(), DecodeError> {
    let mut previous = [0, 0, 0, 255];
    let mut slots = [[0; 4]; 64];
    let mut input = payload;
    let mut pixel = 0;
    while pixel < pixels {
        let error = |detail| DecodeError {
            offset: payload.len() - input.len(),
            detail,
        };
        let (&opcode, rest) = input
            .split_first()
            .ok_or_else(|| error("incomplete raster"))?;
        let run = match opcode {
            0xc0..=0xdf => 1 + usize::from(opcode & 31),
            0xe0..=0xfb => (2 + usize::from(opcode & 31)) * 32,
            0xfc..=0xff => 1 + usize::from(opcode & 3),
            _ => 1,
        };
        if run > pixels - pixel {
            return Err(error("opcode runs past the final pixel"));
        }
        if opcode >= 0xfc {
            let (literal, rest) = rest
                .split_at_checked(run * 3)
                .ok_or_else(|| error("truncated RGB literal block"))?;
            for &[red, green, blue] in literal.as_chunks::<3>().0 {
                previous = [red, green, blue, previous[3]];
                remember(&mut slots, previous);
                emit(pixel..pixel + 1, [red, green, blue]);
                pixel += 1;
            }
            input = rest;
            continue;
        }
        let next = match opcode {
            0x00..=0x3f => {
                previous = slots[usize::from(opcode)];
                rest
            }
            0x6a => {
                let (rgba, after) = rest
                    .split_first_chunk::<4>()
                    .ok_or_else(|| error("truncated RGBA literal"))?;
                previous = *rgba;
                after
            }
            0x40..=0x7f => {
                apply_delta(
                    &mut previous,
                    [delta(opcode >> 4), delta(opcode >> 2), delta(opcode)],
                );
                rest
            }
            0x80..=0xbf => {
                let (&difference, after) = rest
                    .split_first()
                    .ok_or_else(|| error("truncated luma delta"))?;
                let green = i8::from_ne_bytes([opcode & 63]) - 32;
                apply_delta(
                    &mut previous,
                    [
                        green + i8::from_ne_bytes([difference >> 4]) - 8,
                        green,
                        green + i8::from_ne_bytes([difference & 15]) - 8,
                    ],
                );
                after
            }
            0xc0..=0xff => rest,
        };
        // Both repeat opcodes write the slot at the first pixel of the run.
        remember(&mut slots, previous);
        let [red, green, blue, _] = previous;
        emit(pixel..pixel + run, [red, green, blue]);
        pixel += run;
        input = next;
    }
    if input.is_empty() {
        return Ok(());
    }
    Err(DecodeError {
        offset: payload.len() - input.len(),
        detail: "trailing payload after complete raster",
    })
}

fn delta(bits: u8) -> i8 {
    i8::from_ne_bytes([bits & 3]) - 2
}

fn apply_delta(colour: &mut [u8; 4], delta: [i8; 3]) {
    for (channel, delta) in colour.iter_mut().zip(delta) {
        *channel = channel.wrapping_add_signed(delta);
    }
}

fn remember(slots: &mut [[u8; 4]; 64], colour: [u8; 4]) {
    let [red, green, blue, alpha] = colour.map(u16::from);
    let hash = (3 * red + 5 * green + 7 * blue + 11 * alpha) % 64;
    slots[usize::from(hash)] = colour;
}
