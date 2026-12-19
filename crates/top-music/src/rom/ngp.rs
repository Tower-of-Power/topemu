// SPDX-License-Identifier: MPL-2.0
//! Shared-RAM image for a Neo Geo Pocket subsong.
//!
//! The file starts with a small header and the 0BSD notice, then the Z80
//! image the main CPU copies to shared `$0000` while the sound CPU is held.
//! The image is the player followed by the stream, and it ends at or before
//! [`top_ngp::sound::EXPORT_RAM`].

use std::borrow::Cow;

use top_sound_rig::ngp::{NgpWrite, Port};

use crate::{
    RenderProfile, Song,
    compiler::{self, ngp::CompiledNgp},
};

use super::Error;

#[path = "ngp_player.rs"]
mod player;

use player::{PLAYER, STREAM_PATCHES};

const NOTICE: &[u8] = include_bytes!("../../../../firmware/ngp-sound/LICENSE");
const MAGIC: &[u8; 4] = b"NGPM";
const VERSION: u16 = 1;
const HEADER: usize = 16;
const STOP: u8 = 0xFF;
const JUMP: u8 = 0xFE;
/// Maximum idle fields in one byte: `0x80 | 0x7D = 0xFD`, leaving `0xFE` (jump) and `0xFF` (stop).
const IDLE_MAX: usize = 0x7D;

/// Byte offset of the Z80 image in an export, after the header and the notice.
#[must_use]
pub fn image_offset() -> usize {
    HEADER + NOTICE.len()
}

/// Export a zero-based subsong as a shared-RAM image.
///
/// # Errors
/// Returns a profile error, compiler diagnostics, or a capacity error when
/// the player and the stream do not fit in shared RAM.
pub(super) fn export(
    song: &Song,
    subsong: usize,
    region: Option<RenderProfile>,
) -> Result<Vec<u8>, Error> {
    if region.is_some() {
        return Err(Error::NgpRegion);
    }
    let song = Cow::Borrowed(song);
    let compiled = compiler::ngp::compile(&song, subsong, compiler::Options::default())
        .map_err(Error::Compile)?;
    image(&compiled)
}

/// The writes stored in an image, one vector per driver field.
///
/// # Errors
/// Returns a message when the header, notice, player or stream is not one this packer writes.
pub fn read_fields(image: &[u8]) -> Result<Vec<Vec<NgpWrite>>, &'static str> {
    read_stream(image).map(|(fields, _)| fields)
}

/// The writes and optional loop field stored in an image.
///
/// # Errors
/// Returns a message when the header, notice, player or stream is not one this packer writes.
pub fn read_stream(image: &[u8]) -> Result<(Vec<Vec<NgpWrite>>, Option<usize>), &'static str> {
    let (stream, header_loop) = parse_image(image)?;
    decode(stream, header_loop)
}

fn parse_image(image: &[u8]) -> Result<(&[u8], Option<u16>), &'static str> {
    if image.len() < HEADER || &image[..4] != MAGIC {
        return Err("not a Pocket music image");
    }
    let version = u16::from_le_bytes([image[4], image[5]]);
    if version != VERSION {
        return Err("unsupported Pocket music image");
    }
    let at = u16::from_le_bytes([image[6], image[7]]) as usize;
    let player_len = u16::from_le_bytes([image[8], image[9]]) as usize;
    let stream_len = u16::from_le_bytes([image[10], image[11]]) as usize;
    let loop_off = u16::from_le_bytes([image[12], image[13]]);
    let end = at
        .checked_add(player_len)
        .and_then(|start| start.checked_add(stream_len))
        .ok_or("Pocket music image is too large")?;
    if at != image_offset() || player_len != PLAYER.len() || end != image.len() {
        return Err("Pocket music image layout is invalid");
    }
    if &image[HEADER..at] != NOTICE {
        return Err("Pocket music image notice does not match");
    }
    if player_len + stream_len > top_ngp::sound::EXPORT_RAM {
        return Err("Pocket music image exceeds shared RAM");
    }
    let mut expected_player = PLAYER;
    let base = u16::try_from(PLAYER.len())
        .expect("player fits one address")
        .to_le_bytes();
    for patch in STREAM_PATCHES {
        expected_player[patch..patch + 2].copy_from_slice(&base);
    }
    if image[at..at + player_len] != expected_player {
        return Err("Pocket music image player does not match");
    }
    let header_loop = (loop_off != u16::MAX).then_some(loop_off);
    Ok((&image[at + player_len..end], header_loop))
}

fn image(compiled: &CompiledNgp) -> Result<Vec<u8>, Error> {
    let mut stream = Vec::new();
    let mut places = Vec::new();
    for (field, bytes) in records(compiled) {
        places.push((field, stream.len()));
        stream.extend(bytes);
    }
    let loop_off = if let Some(field) = compiled.loop_field {
        let offset = places
            .iter()
            .find(|(first, _)| *first == field)
            .map(|&(_, offset)| offset)
            .expect("a loop starts a record");
        let target = u16::try_from(offset).map_err(|_| Error::NgpCapacity {
            bytes: stream.len(),
        })?;
        stream.push(JUMP);
        stream.extend(target.to_le_bytes());
        target
    } else {
        stream.push(STOP);
        u16::MAX
    };
    let ram = PLAYER.len() + stream.len();
    if ram > top_ngp::sound::EXPORT_RAM {
        return Err(Error::NgpCapacity { bytes: ram });
    }
    let mut z80 = PLAYER.to_vec();
    let base = u16::try_from(PLAYER.len()).expect("player fits one address");
    for at in STREAM_PATCHES {
        z80[at..at + 2].copy_from_slice(&base.to_le_bytes());
    }
    z80.extend(stream);
    let mut out = Vec::with_capacity(image_offset() + z80.len());
    out.extend(MAGIC);
    out.extend(VERSION.to_le_bytes());
    out.extend(
        u16::try_from(image_offset())
            .expect("header and notice fit")
            .to_le_bytes(),
    );
    out.extend(
        u16::try_from(PLAYER.len())
            .expect("player length")
            .to_le_bytes(),
    );
    out.extend(
        u16::try_from(z80.len() - PLAYER.len())
            .expect("stream length")
            .to_le_bytes(),
    );
    out.extend(loop_off.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    debug_assert_eq!(out.len(), HEADER);
    out.extend(NOTICE);
    debug_assert_eq!(out.len(), image_offset());
    out.extend(z80);
    Ok(out)
}

fn records(compiled: &CompiledNgp) -> Vec<(usize, Vec<u8>)> {
    let fields = &compiled.fields;
    let mut records = Vec::new();
    let mut at = 0;
    while at < fields.len() {
        if fields[at].is_empty() {
            let mut end = at + 1;
            while end < fields.len()
                && end - at < IDLE_MAX
                && fields[end].is_empty()
                && compiled.loop_field != Some(end)
            {
                end += 1;
            }
            let count = u8::try_from(end - at).expect("idle count fits seven bits");
            records.push((at, vec![0x80 | count]));
            at = end;
        } else {
            let writes = &fields[at];
            let mut bytes = vec![u8::try_from(writes.len()).expect("a field fits one count")];
            for write in writes {
                let (tag, value) = encode(*write);
                bytes.extend([tag, value]);
            }
            records.push((at, bytes));
            at += 1;
        }
    }
    records
}

fn encode(write: NgpWrite) -> (u8, u8) {
    match write {
        NgpWrite::Psg {
            port: Port::Right,
            byte,
        } => (0, byte),
        NgpWrite::Psg {
            port: Port::Left,
            byte,
        } => (1, byte),
        NgpWrite::Dac {
            port: Port::Right,
            code,
        } => (2, code),
        NgpWrite::Dac {
            port: Port::Left,
            code,
        } => (3, code),
        NgpWrite::Source(byte) => (4, byte),
    }
}

fn decode(
    stream: &[u8],
    header_loop: Option<u16>,
) -> Result<(Vec<Vec<NgpWrite>>, Option<usize>), &'static str> {
    let mut fields = Vec::new();
    let mut record_starts = Vec::new();
    let mut index = 0;
    while index < stream.len() {
        let start = index;
        let op = stream[index];
        index += 1;
        if op == STOP {
            if index != stream.len() || header_loop.is_some() {
                return Err("unexpected bytes or loop offset after stop");
            }
            return Ok((fields, None));
        }
        if op == JUMP {
            if stream.len() - index != 2 {
                return Err("truncated or trailing jump record");
            }
            let target = u16::from_le_bytes([stream[index], stream[index + 1]]);
            if header_loop != Some(target) {
                return Err("jump offset does not match image header");
            }
            let loop_field = record_starts
                .iter()
                .find(|&&(offset, _)| offset == usize::from(target))
                .map(|&(_, field)| field)
                .ok_or("jump target is not a record start")?;
            return Ok((fields, Some(loop_field)));
        }
        record_starts.push((start, fields.len()));
        if op & 0x80 != 0 {
            let count = usize::from(op & 0x7F);
            if count == 0 || count > IDLE_MAX {
                return Err("idle count is outside the player range");
            }
            fields.extend((0..count).map(|_| Vec::new()));
            continue;
        }
        let count = usize::from(op);
        if count == 0 || count > compiler::ngp::MAX_WRITES {
            return Err("write count is outside the player range");
        }
        if stream.len() - index < count * 2 {
            return Err("truncated write record");
        }
        let mut writes = Vec::with_capacity(count);
        for _ in 0..count {
            let tag = stream[index];
            let value = stream[index + 1];
            index += 2;
            writes.push(decode_write(tag, value)?);
        }
        fields.push(writes);
    }
    Err("Pocket music stream has no terminator")
}

fn decode_write(tag: u8, value: u8) -> Result<NgpWrite, &'static str> {
    Ok(match tag {
        0 => NgpWrite::Psg {
            port: Port::Right,
            byte: value,
        },
        1 => NgpWrite::Psg {
            port: Port::Left,
            byte: value,
        },
        2 => NgpWrite::Dac {
            port: Port::Right,
            code: value,
        },
        3 => NgpWrite::Dac {
            port: Port::Left,
            code: value,
        },
        4 => NgpWrite::Source(value),
        _ => return Err("unknown Pocket write tag"),
    })
}
