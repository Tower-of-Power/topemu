// SPDX-License-Identifier: MPL-2.0
//! Neo Geo CD `TopSound` homebrew package packing.
//!
//! The Z80 image pairs the pinned 0BSD player with the compiled field
//! stream starting at `$0200`; the player header at `$0100` carries
//! that address. Every field is a little-endian strobe count, that
//! many `(port, value)` pairs for ports `$04`–`$07`, and a
//! little-endian next-record address. A looping subsong points the
//! final record back at its loop field; a one-shot subsong ends in a
//! `$FFFF` stop record. Standalone disc export stays gated on
//! [U-0922](../../../docs/unknowns/U-0922-ngcd-music-disc-boot.md);
//! this module only builds the host-loaded package.

use top_sound_rig::ngcd::{NgcdWrite, OpnbBank};

use crate::{Song, compiler};

use super::{Error, package::Files};

const PLAYER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ngcd-player.bin"));
const LOADER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ngcd-loader.bin"));
const PLAYER_SOURCE: &[u8] = include_bytes!("../../../../firmware/ngcd-sound/player.s");
const LOADER_SOURCE: &[u8] = include_bytes!("../../../../firmware/ngcd-sound/loader.s");
const HEADER: &[u8] = include_bytes!("../../../../firmware/ngcd-sound/topsound_ngcd.h");
const NOTICE: &[u8] = include_bytes!("../../../../firmware/ngcd-sound/LICENSE");
const README: &str = include_str!("../../../../firmware/ngcd-sound/README.md");

const STREAM: usize = 0x0200;
const LIMIT: usize = 0xfe00;

const _: () = {
    assert!(PLAYER.len() <= STREAM);
};

fn port(write: NgcdWrite) -> Result<[u8; 2], Error> {
    Ok(match write {
        NgcdWrite::OpnbAddress {
            bank: OpnbBank::A,
            reg,
        } => [0x04, reg],
        NgcdWrite::OpnbAddress {
            bank: OpnbBank::B,
            reg,
        } => [0x06, reg],
        NgcdWrite::OpnbData {
            bank: OpnbBank::A,
            value,
        } => [0x05, value],
        NgcdWrite::OpnbData {
            bank: OpnbBank::B,
            value,
        } => [0x07, value],
        NgcdWrite::PcmByte { .. } | NgcdWrite::SoundReset => {
            return Err(Error::Compile(compiler::Error::Target));
        }
    })
}

/// Build the Neo Geo CD homebrew package files for one subsong.
///
/// # Errors
/// Returns compiler diagnostics or a Z80 stream capacity error.
pub(super) fn files(
    song: &Song,
    subsong: usize,
    options: compiler::Options,
) -> Result<Files, Error> {
    let compiled = compiler::ngcd::compile(song, subsong, options).map_err(Error::Compile)?;
    if compiled.pcm.len() > crate::adpcm_a::MAX_BYTES {
        return Err(Error::Capacity {
            required: compiled.pcm.len(),
            available: crate::adpcm_a::MAX_BYTES,
        });
    }
    let mut offsets = Vec::with_capacity(compiled.fields.len());
    let mut offset = STREAM;
    for field in &compiled.fields {
        offsets.push(offset);
        offset += 4 + field.len() * 2;
    }
    let stop = compiled.loop_field.is_none();
    let required = offset + usize::from(stop) * 2;
    if required > LIMIT {
        return Err(Error::Capacity {
            required: required.saturating_sub(STREAM),
            available: LIMIT - STREAM,
        });
    }
    let mut z80 = vec![0; required];
    z80[..PLAYER.len()].copy_from_slice(PLAYER);
    z80[0x100..0x102]
        .copy_from_slice(&u16::try_from(STREAM).expect("stream address").to_le_bytes());
    for (index, field) in compiled.fields.iter().enumerate() {
        let start = offsets[index];
        let count = u16::try_from(field.len()).map_err(|_| Error::Capacity {
            required: required.saturating_sub(STREAM),
            available: LIMIT - STREAM,
        })?;
        z80[start..start + 2].copy_from_slice(&count.to_le_bytes());
        for (slot, pair) in field
            .iter()
            .map(|&write| port(write))
            .collect::<Result<Vec<_>, _>>()?
            .iter()
            .enumerate()
        {
            let at = start + 2 + slot * 2;
            z80[at..at + 2].copy_from_slice(pair);
        }
        let next = offsets
            .get(index + 1)
            .copied()
            .or_else(|| compiled.loop_field.map(|field| offsets[field]))
            .unwrap_or(offset);
        let trailer = start + 2 + field.len() * 2;
        z80[trailer..trailer + 2]
            .copy_from_slice(&u16::try_from(next).expect("Z80 address").to_le_bytes());
    }
    if stop {
        z80[offset..offset + 2].copy_from_slice(&u16::MAX.to_le_bytes());
    }
    let include = "| SPDX-License-Identifier: 0BSD\n\
         .equ TOPSOUND_NGCD_LOAD_PCM,0\n\
         .equ TOPSOUND_NGCD_LOAD_Z80,4\n\
         .equ TOPSOUND_NGCD_TICK,8\n\
         .equ TOPSOUND_NGCD_STOP,12\n\
         .equ TOPSOUND_NGCD_RESTART,16\n\
         .equ TOPSOUND_NGCD_STOPPED,0\n\
         .equ TOPSOUND_NGCD_READY,1\n\
         .equ TOPSOUND_NGCD_PLAYING,2\n";
    let readme = format!(
        "{README}\nThis song was compiled for ngcd-v1 with a host reserve of {} strobes per field.\n",
        options.host_reserve
    );
    Ok(vec![
        ("z80.bin", z80.into()),
        ("pcm.bin", compiled.pcm.into()),
        ("loader.bin", LOADER.into()),
        ("loader.s", LOADER_SOURCE.into()),
        ("player.s", PLAYER_SOURCE.into()),
        ("topsound_ngcd.h", HEADER.into()),
        ("topsound_ngcd.inc", include.as_bytes().into()),
        ("README.md", readme.into_bytes().into()),
        ("LICENSE", NOTICE.into()),
    ])
}
