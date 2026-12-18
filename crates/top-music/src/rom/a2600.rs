// SPDX-License-Identifier: MPL-2.0
//! Native Atari 2600 `TopSound` cartridge packing.
//!
//! The cartridge holds one to eight 4 KiB banks mapped at `$F000`. Every bank
//! carries the same 0BSD player (`firmware/a2600-sound/player.s`), the player
//! configuration and the reset vectors, so the CPU can cross a bank switch in
//! the middle of the code. The stream follows the configuration.
//!
//! | Offset in a bank | Contents |
//! |---|---|
//! | `$000..$0F0` | player, padded with NOP |
//! | `$0F0..$0F4` | configuration: stream address low and high, hot spot of bank 0, pad pairs |
//! | `$100` | bank 0: the 0BSD notice, then the stream. Other banks: the stream |
//! | `$FF4..$FFC` | bank hot spots (the mapper decodes reads, the ROM holds `$FF`) |
//! | `$FFC..$FFE` | reset vector, `$F000` |
//! | `$FFE..$1000` | interrupt vector, `$F000` |
//!
//! Banks use the F8 (two banks), F6 (four) or F4 (eight) hot spots, the
//! smallest that holds the stream, or no hot spot for one bank. Stream records
//! are described in the player source. A jump record ends a bank and carries
//! the loop of a looping song, and the packer keeps four bytes free at the end
//! of every bank for it.

use std::borrow::Cow;

use top_sound_rig::a2600::TiaWrite;

use crate::{
    RenderProfile, Song,
    compiler::{self, tia::CompiledTia},
};

use super::Error;

#[path = "a2600_player.rs"]
mod player;

use player::PLAYER;

const NOTICE: &[u8] = include_bytes!("../../../../firmware/a2600-sound/LICENSE");
/// Bytes in one bank.
pub const BANK: usize = 0x1000;
/// Offset of the configuration block, directly after the player region.
pub const CONFIG: usize = 0xF0;
/// Offset where stream data starts in every bank but the first.
pub const DATA: usize = 0x100;
/// Offset of the first bank hot spot, `$FFF4`.
pub const HOT_SPOTS: usize = 0xFF4;
/// Banks the F4 scheme addresses.
pub const MAX_BANKS: usize = 8;
const VECTORS: usize = 0xFFC;
const ORIGIN: usize = 0xF000;
/// A jump record: `$FE`, hot spot offset, target low and high.
pub const JUMP: u8 = 0xFE;
/// The stop record.
pub const STOP: u8 = 0xFF;
/// Idle runs set bit 7 and count up to this many fields.
pub const RUN_MAX: usize = 0x7D;
const RESERVE: usize = 4;

const _: () = assert!(PLAYER.len() == CONFIG);
const _: () = assert!(DATA + NOTICE.len() + 64 < HOT_SPOTS - RESERVE);

/// A place in the stream: a bank and an offset from `$F000`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Place {
    bank: usize,
    offset: usize,
}

/// Export a zero-based subsong as a cartridge image.
///
/// # Errors
/// Returns compiler diagnostics, or a capacity error past eight banks.
pub(super) fn export(
    song: &Song,
    subsong: usize,
    region: Option<RenderProfile>,
) -> Result<Vec<u8>, Error> {
    let mut song = Cow::Borrowed(song);
    if let Some(region) = region {
        song.to_mut().render_profile = if region.is_pal() {
            RenderProfile::A2600Pal
        } else {
            RenderProfile::A2600Ntsc
        };
    }
    let compiled = compiler::tia::compile(&song, subsong, compiler::Options::default())
        .map_err(Error::Compile)?;
    image(&compiled)
}

/// The records of a compiled subsong, each with the first field it plays.
fn records(compiled: &CompiledTia) -> Vec<(usize, Vec<u8>)> {
    let fields = &compiled.fields;
    let mut records = Vec::new();
    let mut at = 0;
    while at < fields.len() {
        if fields[at].is_empty() {
            let mut end = at + 1;
            while end < fields.len()
                && end - at < RUN_MAX
                && fields[end].is_empty()
                && compiled.loop_field != Some(end)
            {
                end += 1;
            }
            records.push((
                at,
                vec![0x80 | u8::try_from(end - at).expect("run fits seven bits")],
            ));
            at = end;
        } else {
            let writes = &fields[at];
            let mut bytes = vec![u8::try_from(writes.len()).expect("six slots")];
            for write in writes {
                bytes.extend([write.register.index(), write.value]);
            }
            records.push((at, bytes));
            at += 1;
        }
    }
    records
}

fn data_start(bank: usize) -> usize {
    if bank == 0 { DATA + NOTICE.len() } else { DATA }
}

struct Layout {
    banks: Vec<Vec<u8>>,
    /// Jump records: where each is written and where it goes.
    jumps: Vec<(Place, Place)>,
}

impl Layout {
    fn new() -> Self {
        Self {
            banks: vec![vec![0xFF; BANK]],
            jumps: Vec::new(),
        }
    }
}

fn layout(compiled: &CompiledTia) -> Result<Layout, Error> {
    let mut layout = Layout::new();
    let mut bank = 0;
    let mut cursor = data_start(0);
    let mut places = Vec::new();
    for (field, bytes) in records(compiled) {
        if cursor + bytes.len() + RESERVE > HOT_SPOTS {
            let next = bank + 1;
            if next == MAX_BANKS {
                return Err(Error::A2600Capacity { field });
            }
            layout.jumps.push((
                Place {
                    bank,
                    offset: cursor,
                },
                Place {
                    bank: next,
                    offset: DATA,
                },
            ));
            layout.banks.push(vec![0xFF; BANK]);
            bank = next;
            cursor = DATA;
        }
        layout.banks[bank][cursor..cursor + bytes.len()].copy_from_slice(&bytes);
        places.push((
            field,
            Place {
                bank,
                offset: cursor,
            },
        ));
        cursor += bytes.len();
    }
    let here = Place {
        bank,
        offset: cursor,
    };
    match compiled.loop_field {
        Some(field) => {
            let target = places
                .iter()
                .find(|(first, _)| *first == field)
                .map(|&(_, place)| place)
                .expect("a loop starts a record");
            layout.jumps.push((here, target));
        }
        None => layout.banks[bank][cursor] = STOP,
    }
    Ok(layout)
}

/// Offset of the first hot spot of the scheme, from `$FFF4`, and the bank count
/// of the image.
const fn scheme(banks: usize) -> (u8, usize) {
    match banks {
        1 => (0, 1),
        2 => (4, 2),
        3 | 4 => (2, 4),
        _ => (0, 8),
    }
}

fn image(compiled: &CompiledTia) -> Result<Vec<u8>, Error> {
    let mut layout = layout(compiled)?;
    let (base, total) = scheme(layout.banks.len());
    let hot = |bank: usize| base + u8::try_from(bank).expect("eight banks at most");
    for &(at, target) in &layout.jumps {
        let address = u16::try_from(ORIGIN + target.offset).expect("bank address");
        let [low, high] = address.to_le_bytes();
        layout.banks[at.bank][at.offset..at.offset + RESERVE].copy_from_slice(&[
            JUMP,
            hot(target.bank),
            low,
            high,
        ]);
    }
    let lines = if compiled.profile == RenderProfile::A2600Pal {
        crate::A2600_PAL_LINES
    } else {
        crate::A2600_NTSC_LINES
    };
    let pad = u8::try_from((lines - 10) / 2).expect("pad pairs fit a byte");
    let [start_low, start_high] = u16::try_from(ORIGIN + data_start(0))
        .expect("bank address")
        .to_le_bytes();
    layout.banks.resize(total, vec![0xFF; BANK]);
    let mut rom = Vec::with_capacity(total * BANK);
    for (index, mut bank) in layout.banks.into_iter().enumerate() {
        bank[..CONFIG].copy_from_slice(&PLAYER);
        bank[CONFIG..CONFIG + 4].copy_from_slice(&[start_low, start_high, hot(0), pad]);
        if index == 0 {
            bank[DATA..DATA + NOTICE.len()].copy_from_slice(NOTICE);
        }
        bank[VECTORS..].copy_from_slice(&[0x00, 0xF0, 0x00, 0xF0]);
        rom.extend(bank);
    }
    Ok(rom)
}

/// Decode the fields a cartridge image plays: the reference reader for the
/// player's stream, which the tests hold the packer to. Reading stops after
/// `count` fields.
///
/// # Panics
/// Panics if the image has a malformed stream.
#[must_use]
pub fn read_fields(rom: &[u8], count: usize) -> Vec<Vec<TiaWrite>> {
    use top_sound_rig::a2600::TiaRegister;
    let banks = rom.len() / BANK;
    let (base, _) = scheme(banks);
    let config = &rom[CONFIG..CONFIG + 4];
    let mut bank = usize::from(config[2] - base);
    let mut at = usize::from(u16::from_le_bytes([config[0], config[1]])) - ORIGIN;
    let mut fields = Vec::new();
    let mut idle = 0;
    while fields.len() < count {
        if idle > 0 {
            idle -= 1;
            fields.push(Vec::new());
            continue;
        }
        let image = &rom[bank * BANK..(bank + 1) * BANK];
        match image[at] {
            JUMP => {
                bank = if banks == 1 {
                    0
                } else {
                    usize::from(image[at + 1] - base)
                };
                at = usize::from(u16::from_le_bytes([image[at + 2], image[at + 3]])) - ORIGIN;
            }
            STOP => fields.push(Vec::new()),
            head if head & 0x80 != 0 => {
                idle = usize::from(head & 0x7F) - 1;
                fields.push(Vec::new());
                at += 1;
            }
            head => {
                let n = usize::from(head);
                fields.push(
                    image[at + 1..at + 1 + 2 * n]
                        .chunks_exact(2)
                        .map(|pair| TiaWrite {
                            register: TiaRegister::from_index(pair[0]).expect("audio register"),
                            value: pair[1],
                        })
                        .collect(),
                );
                at += 1 + 2 * n;
            }
        }
    }
    fields
}
