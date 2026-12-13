// SPDX-License-Identifier: MPL-2.0
//! Native 8-bit `TopSound` cartridge packing.

use crate::{RenderProfile, Song, System, compiler};
use top_sound_rig::sms::SmsWrite;

use super::Error;

const PLAYER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sms-player.bin"));
const NOTICE: &[u8] = include_bytes!("../../../../firmware/sms-sound/LICENSE");
const CONFIG: usize = 0x100;
const STREAM: usize = 0x800;
const HEADER: usize = 0x7ff0;
const PAGE: usize = 0x4000;
const WINDOW: usize = 2 * PAGE;
const SG_LIMIT: usize = 3 * PAGE;
const SMS_LIMIT: usize = 64 * PAGE;

const _: () = {
    assert!(PLAYER.len() <= 0x400);
    assert!(PLAYER.len() + NOTICE.len() <= STREAM);
};

pub(super) fn export(
    song: &Song,
    subsong: usize,
    region: Option<RenderProfile>,
) -> Result<Vec<u8>, Error> {
    let mut song = std::borrow::Cow::Borrowed(song);
    if let Some(region) = region {
        let pal = region.is_pal();
        let profile = match (song.target, pal) {
            (System::Sms, false) => RenderProfile::SmsNtsc,
            (System::Sms, true) => RenderProfile::SmsPal,
            (_, false) => song.render_profile,
            _ => return Err(Error::Region),
        };
        song.to_mut().render_profile = profile;
    }
    let compiled = compiler::sms::compile(&song, subsong, compiler::Options::default())
        .map_err(Error::Compile)?;
    let fields = &compiled.fields;
    let linear_end = STREAM
        + fields
            .iter()
            .map(|field| 4 + field.len() * 2)
            .sum::<usize>()
        + usize::from(compiled.loop_field.is_none());
    let sg = song.target == System::Sg1000;
    let paged = !sg && linear_end > HEADER;
    let limit = if sg {
        SG_LIMIT
    } else if paged {
        SMS_LIMIT
    } else {
        HEADER
    };
    let mut offset = if paged { WINDOW } else { STREAM };
    let mut locations = Vec::with_capacity(fields.len() + 1);
    let lengths = fields
        .iter()
        .map(|field| 4 + field.len() * 2)
        .chain(compiled.loop_field.is_none().then_some(1));
    for (tick, bytes) in lengths.enumerate() {
        if paged && offset % PAGE + bytes > PAGE {
            offset = offset.next_multiple_of(PAGE);
        }
        if offset + bytes > limit {
            return Err(Error::SmsCapacity { tick, limit });
        }
        locations.push(offset);
        offset += bytes;
    }
    let mut cart = vec![
        0;
        if sg {
            offset.next_multiple_of(0x2000)
        } else if paged {
            offset.next_power_of_two()
        } else {
            2 * PAGE
        }
    ];
    cart[..PLAYER.len()].copy_from_slice(PLAYER);
    cart[PLAYER.len()..PLAYER.len() + NOTICE.len()].copy_from_slice(NOTICE);
    let marker = address(locations[0], paged);
    cart[CONFIG..CONFIG + 3].copy_from_slice(&marker);
    cart[CONFIG + 3] = u8::from(song.target.has_opll());
    cart[CONFIG + 4] = u8::from(song.target == System::Gg);
    for (index, field) in fields.iter().enumerate() {
        let start = locations[index];
        cart[start] = u8::try_from(field.len()).expect("compiler slot budget");
        let bytes = field.len() * 2;
        for (pair, &write) in cart[start + 1..start + 1 + bytes]
            .chunks_exact_mut(2)
            .zip(field)
        {
            pair.copy_from_slice(&port(write));
        }
        let next = locations
            .get(index + 1)
            .copied()
            .or_else(|| compiled.loop_field.map(|field| locations[field]))
            .expect("there is a loop destination or stop record");
        let trailer = start + 1 + bytes;
        cart[trailer..trailer + 3].copy_from_slice(&address(next, paged));
    }
    if compiled.loop_field.is_none() {
        cart[*locations.last().expect("stop record")] = 0xff;
    }
    if !sg {
        header(&mut cart, song.target);
    }
    Ok(cart)
}

fn address(offset: usize, paged: bool) -> [u8; 3] {
    let (page, cpu) = if paged {
        (offset / PAGE, WINDOW + offset % PAGE)
    } else {
        (0, offset)
    };
    let [lo, hi] = u16::try_from(cpu)
        .expect("cartridge bus address")
        .to_le_bytes();
    [lo, hi, u8::try_from(page).expect("Sega mapper page")]
}

fn port(write: SmsWrite) -> [u8; 2] {
    match write {
        SmsWrite::PsgWrite { value } => [0x7f, value],
        SmsWrite::GgStereo { value } => [6, value],
        SmsWrite::Ym2413Address { reg } => [0xf0, reg],
        SmsWrite::Ym2413Data { value } => [0xf1, value],
        SmsWrite::FmControl { value } => [0xf2, value],
    }
}

fn header(cart: &mut [u8], target: System) {
    // Use the short checksum range on 1 MiB cartridges because several
    // export firmware revisions mishandle their size code. The mapper
    // still receives the complete cartridge.
    let (size, end) = match cart.len() {
        0x10000 => (0xe, cart.len()),
        0x20000 => (0xf, cart.len()),
        0x40000 => (0x0, cart.len()),
        0x80000 => (0x1, cart.len()),
        _ => (0xc, 0x8000),
    };
    let region = match target {
        System::Gg => 6,
        System::SmsFm | System::SmsFmRhythm => 3,
        _ => 4,
    };
    let checksum = cart[..HEADER]
        .iter()
        .chain(&cart[HEADER + 16..end])
        .fold(0u16, |sum, &byte| sum.wrapping_add(u16::from(byte)));
    cart[HEADER..HEADER + 8].copy_from_slice(b"TMR SEGA");
    cart[HEADER + 10..HEADER + 12].copy_from_slice(&checksum.to_le_bytes());
    cart[HEADER + 15] = region << 4 | size;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_mib_header_advertises_and_checksums_only_32_kib() {
        let mut cart = vec![3; SMS_LIMIT];
        cart[..0x8000].fill(1);
        header(&mut cart, System::Sms);
        assert_eq!(cart[0x7fff], 0x4c);
        assert_eq!(cart[0x7ffa..0x7ffc], 0x7ff0u16.to_le_bytes());
        assert_eq!(cart[0x8000], 3);
        assert_eq!(cart[SMS_LIMIT - 1], 3);
    }
}
