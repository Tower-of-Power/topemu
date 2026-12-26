// SPDX-License-Identifier: MPL-2.0
//! `TopSound` assets for a host cartridge.

use std::borrow::Cow;

use crate::{Expansion, RenderProfile, Song, System, compiler};

use super::{BANK, Error, NOTICE, pack, player, song_in_region};

const BLOB_START: usize = BANK - 16;
const ROUTINES: &[u8] = include_bytes!("../../../../firmware/md-sound/package/topsound.s");
const HEADER: &[u8] = include_bytes!("../../../../firmware/md-sound/package/topsound.h");
const EXAMPLE: &[u8] = include_bytes!("../../../../firmware/md-sound/package/example.s");
const LINKER: &[u8] = include_bytes!("../../../../firmware/md-sound/package/example.ld");
const README: &str = include_str!("../../../../firmware/md-sound/package/package.md");

/// A collection of files that can be assembled from the package directory.
pub type Files = Vec<(&'static str, Cow<'static, [u8]>)>;

/// Export a selected subsong and its 0BSD integration files.
///
/// # Errors
/// Returns compiler diagnostics or a cartridge capacity error.
pub fn export(
    song: &Song,
    subsong: usize,
    region: Option<RenderProfile>,
    options: compiler::Options,
) -> Result<Files, Error> {
    if song.target == System::Ngcd {
        if region.is_some() {
            return Err(Error::NgcdRegion);
        }
        return super::ngcd::files(song, subsong, options);
    }
    if song.target == System::NeoGeo {
        return super::neogeo::files(song, subsong, region, options);
    }
    if matches!(song.target, System::A2600 | System::A7800) {
        return super::a7800::export(song, subsong, region, options);
    }
    if song.target == System::Ngp {
        return Err(Error::NgpPackage);
    }
    if song.target == System::Lynx {
        return Err(Error::LynxPackage);
    }
    if song.target == System::Gb {
        return Err(Error::GbPackage);
    }
    if song.expansion == Expansion::MegaCd {
        return Err(Error::Expansion);
    }
    let song = song_in_region(song, region);
    let compiled = compiler::compile(&song, subsong, options).map_err(Error::Compile)?;
    let dac = compiled.driver.uses_dac();
    let mut data = vec![0; BANK];
    data[BLOB_START..BLOB_START + 4].copy_from_slice(&[b'T', b'S', 1, u8::from(dac)]);
    pack(&compiled.driver, &mut data, options.host_reserve)?;
    data.resize(data.len().next_multiple_of(2), 0);
    let blob = data.split_off(BLOB_START);
    let (region, region_letter) = if song.render_profile.is_pal() {
        ("PAL", b'E')
    } else {
        ("NTSC", b'U')
    };
    let include = format!(
        "| SPDX-License-Identifier: 0BSD\n\
         .equ TOPSOUND_SONG_ADDRESS,0x{BLOB_START:04x}\n\
         .equ TOPSOUND_EMPTY,0\n\
         .equ TOPSOUND_READY,1\n\
         .equ TOPSOUND_PLAYING,2\n\
         .equ TOPSOUND_DRIVER_DAC,{}\n\
         .equ TOPSOUND_REGION,{region_letter}\n",
        u8::from(dac)
    );
    let readme = format!(
        "{README}\nThis song was compiled for {region} with a host reserve of {} slots per field.\n",
        options.host_reserve
    );
    let mut files = vec![
        ("driver.bin", player(dac).into()),
        ("song.bin", blob.into()),
        ("topsound.s", ROUTINES.into()),
        ("topsound.h", HEADER.into()),
        ("topsound.inc", include.into_bytes().into()),
        ("example.s", EXAMPLE.into()),
        ("example.ld", LINKER.into()),
        ("README.md", readme.into_bytes().into()),
        ("LICENSE", NOTICE.into()),
    ];
    if song.expansion == Expansion::X32 {
        files.extend(super::x32::files(&compiled)?);
    }
    Ok(files)
}
