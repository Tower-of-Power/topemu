// SPDX-License-Identifier: MPL-2.0
//! Movies of linked Game Boys: a pair, and up to four consoles on a DMG-07
//! four-player adapter (ADR-0042 §2.12).
//!
//! The link is one seat of the movie. Each console has the row of a standalone
//! Game Boy ([`super`]) and its place in `ports`: `0` or `1` in a pair, `0` to
//! `3` on the adapter, where an empty place has no row. The first console also
//! holds what belongs to the link, one byte each:
//!
//! | `boot` key | Content |
//! | --- | --- |
//! | `link.serial` | pair: `0` no cable, `1` cable, `2` and `3` a printer on the first or second console, `4` and `5` a Mobile Adapter GB there |
//! | `link.infrared` | pair: `1` when the infrared ports face each other |
//! | `link.ambient_light` | pair: `1` when ambient light reaches the ports |
//! | `link.mobile` | pair with an adapter, two bytes: its device byte, and `0` no phone, `1` a phone without service, `2` a phone with an outside service |
//! | `link.dmg07` | adapter: the cables plugged in at power-on, bit 0 for place 0 |
//!
//! The keys are part of the movie format. A cable that is pulled or plugged
//! later is a host event.
//!
//! A battery cartridge whose save did not come through [`CartClock`] cannot
//! record, nor can an adapter whose first memory nobody knows or that has a
//! telephone line.
//!
//! ## The Mobile Adapter GB
//!
//! The memory that the adapter started with is the durable image
//! `mobile_adapter` of its console, before the save of the cartridge. What the
//! outside service tells the adapter is host event 49, so a replay needs no
//! service.
//!
//! **Such a movie can hold personal data.** The memory has the settings of the
//! player's account, and the events have the addresses and the data that the
//! service sent. The key `link.mobile` is the mark of it, and
//! [`holds_service_data`] reads it, so that whoever shares a movie can warn.
//!
//! No integrity claim covers a linked session. One with an adapter must not get
//! one: nothing vouches for what the service sent.

use std::num::NonZeroU64;

use sha2::{Digest as _, Sha256};
use top_core::{
    System,
    gb::{BootClass, Gb, GbCart, GbPairExt, GbParameters, GbQuadExt},
};
use top_host_api::clock::ClockStart;
use top_session::{
    gb::{CartClock, CartStart},
    gb_pair::{
        Adapter, Fitting, GB_PAIR_FRAME_CUT, GbPair, GbPairOptions, GbPairSession, GbSeat, IrRoute,
        MEMORY_BYTES, Phone, SerialTopology,
    },
    gb_quad::{Dmg07Options, GB_QUAD_FRAME_CUT, GbQuad, GbQuadSeat, GbQuadSession},
};
use top_workbench::{BenchMovie, Console, DurableImage, Manifest, ReplayLaw, SeatManifest};

use super::{GbBootFirmware, GbMedia, ReplayLaunchError, boot_value, console_row, power_on};
use crate::{RuntimeSession, gb_quad::LinkedGbQuad, movie};

pub const SERIAL: &str = "link.serial";
pub const INFRARED: &str = "link.infrared";
pub const AMBIENT_LIGHT: &str = "link.ambient_light";
pub const DMG07: &str = "link.dmg07";
pub const MOBILE: &str = "link.mobile";
/// The role of the memory of a Mobile Adapter GB.
pub const MOBILE_MEMORY: &str = "mobile_adapter";

/// Whether `manifest` is of a session with a Mobile Adapter GB. Its movie holds
/// the settings of the adapter and what an outside service sent, which can be
/// personal data.
#[must_use]
pub fn holds_service_data(manifest: &Manifest) -> bool {
    let Manifest::Bound { seats, .. } = manifest else {
        return false;
    };
    let mut consoles = seats.iter().flat_map(|row| &row.consoles);
    consoles.any(|console| boot_value(console, MOBILE).is_some())
}

fn law(core: &str, epoch: u32, schema: u64, field_cut: u8) -> ReplayLaw {
    ReplayLaw {
        core: core.into(),
        profile: "exact".into(),
        epoch,
        schema,
        field_cut,
    }
}

pub(crate) fn pair_law(pair: &GbPairSession) -> ReplayLaw {
    let identity = pair.session_identity();
    law(
        "gb-link",
        identity.behaviour_epoch,
        identity.schema,
        GB_PAIR_FRAME_CUT,
    )
}

pub(crate) fn quad_law(quad: &GbQuadSession) -> ReplayLaw {
    let identity = quad.session_identity();
    law(
        "gb-dmg07",
        identity.behaviour_epoch,
        identity.schema,
        GB_QUAD_FRAME_CUT,
    )
}

pub(crate) fn pair_consoles(pair: &GbPairSession) -> Option<Vec<Console>> {
    let identity = pair.session_identity();
    let options = identity.options;
    let serial = match options.serial {
        SerialTopology::Disconnected => 0,
        SerialTopology::PeerConsole => 1,
        SerialTopology::Printer(GbSeat::A) => 2,
        SerialTopology::Printer(GbSeat::B) => 3,
        SerialTopology::MobileAdapter(GbSeat::A) => 4,
        SerialTopology::MobileAdapter(GbSeat::B) => 5,
        SerialTopology::FourPlayerAdapter => return None,
    };
    let mut rows = Vec::new();
    for seat in GbSeat::ALL {
        rows.push(linked_row(
            seat as u32,
            identity.seats[seat as usize].0,
            pair.system().gb_pair_boot_image(seat),
            pair.system().gb_pair_cart(seat),
            pair.cart_start(seat)?,
        )?);
    }
    rows[0].boot.extend([
        (SERIAL.into(), vec![serial]),
        (
            INFRARED.into(),
            vec![u8::from(options.infrared == IrRoute::PairFacing)],
        ),
        (AMBIENT_LIGHT.into(), vec![u8::from(options.ambient_light)]),
    ]);
    if let SerialTopology::MobileAdapter(seat) = options.serial {
        let memory = pair.mobile_start()?;
        let image = DurableImage {
            role: MOBILE_MEMORY.into(),
            sha256: Sha256::digest(memory).into(),
            bytes: memory.to_vec(),
        };
        rows[seat as usize].durable.insert(0, image);
        let mobile = options.mobile;
        let fitting = vec![mobile.adapter as u8, mobile.phone as u8];
        rows[0].boot.push((MOBILE.into(), fitting));
    }
    Some(rows)
}

pub(crate) fn quad_consoles(quad: &GbQuadSession) -> Option<Vec<Console>> {
    let identity = quad.session_identity();
    let mut rows = Vec::new();
    for seat in GbQuadSeat::ALL {
        let Some((parameters, _)) = identity.seats[seat as usize] else {
            continue;
        };
        rows.push(linked_row(
            seat as u32,
            parameters,
            quad.system().gb_quad_boot_image(seat),
            quad.system().gb_quad_cart(seat)?,
            quad.cart_start(seat)?,
        )?);
    }
    let first = rows.first_mut()?;
    first
        .boot
        .push((DMG07.into(), vec![identity.options.attached]));
    Some(rows)
}

fn linked_row(
    port: u32,
    parameters: GbParameters,
    boot_image: Option<&[u8]>,
    cart: &GbCart,
    start: CartStart<'_>,
) -> Option<Console> {
    let firmware = match (parameters.boot_class, boot_image) {
        (BootClass::DeterministicHandover, _) => GbBootFirmware::None,
        (_, None) => GbBootFirmware::Unknown,
        (_, Some(image)) => GbBootFirmware::Image {
            sha256: Sha256::digest(image).into(),
            bytes: image.len() as u64,
        },
    };
    let machine = (parameters.profile, parameters.seed, parameters.boot_class);
    let mut row = console_row(machine, firmware, cart, start.save)?;
    row.boot
        .extend(start.clock.into_iter().flat_map(ClockStart::to_boot));
    row.ports = vec![port];
    Some(row)
}

fn sole_row(movie: &BenchMovie) -> Result<&SeatManifest, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    Ok(row)
}

fn linked_seat(
    console: &Console,
    media: GbMedia<'_>,
) -> Result<(System<Gb>, CartClock), ReplayLaunchError> {
    let mut on = power_on(console, media)?;
    let clock = CartClock::reopen(&mut on.system, on.save, on.clock)
        .map_err(ReplayLaunchError::SaveImport)?;
    Ok((on.system, clock))
}

fn boot_byte(console: &Console, key: &str) -> Result<u8, ReplayLaunchError> {
    match boot_value(console, key) {
        Some(&[value]) => Ok(value),
        _ => Err(ReplayLaunchError::Unsupported),
    }
}

fn boot_flag(console: &Console, key: &str) -> Result<bool, ReplayLaunchError> {
    match boot_byte(console, key)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(ReplayLaunchError::Unsupported),
    }
}

/// The adapter and its phone. Without an adapter there is no key.
fn fitting(first: &Console) -> Result<Fitting, ReplayLaunchError> {
    let (adapter, phone) = match boot_value(first, MOBILE) {
        None => return Ok(Fitting::default()),
        Some(&[adapter, phone]) => (adapter, phone),
        Some(_) => return Err(ReplayLaunchError::Unsupported),
    };
    let adapter = Adapter::ALL
        .into_iter()
        .find(|known| *known as u8 == adapter);
    let phone = [Phone::None, Phone::NoService, Phone::Service]
        .into_iter()
        .find(|known| *known as u8 == phone);
    match (adapter, phone) {
        (Some(adapter), Some(phone)) => Ok(Fitting { adapter, phone }),
        _ => Err(ReplayLaunchError::Unsupported),
    }
}

/// Take the memory of the adapter out of the row, which then is that of a
/// console alone.
fn take_memory(console: &mut Console) -> Result<[u8; MEMORY_BYTES], ReplayLaunchError> {
    let images = &mut console.durable;
    let at = images.iter().position(|image| image.role == MOBILE_MEMORY);
    let image = images.remove(at.ok_or(ReplayLaunchError::Unsupported)?);
    image
        .bytes
        .as_slice()
        .try_into()
        .map_err(|_| ReplayLaunchError::Unsupported)
}

fn check(row: &SeatManifest, session: &mut dyn RuntimeSession) -> Result<(), ReplayLaunchError> {
    let live =
        movie::seat_manifest(session, &row.system, &[]).ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)
}

/// Power on the two consoles that `movie` was made on. `media` has the files of
/// each console, in the order of the link.
///
/// # Errors
/// Refuses a movie of anything but a linked pair, a damaged manifest, wrong
/// files, and a pair that is not the movie's in the end.
pub fn from_pair_movie(
    movie: &BenchMovie,
    media: [GbMedia<'_>; 2],
) -> Result<GbPairSession, ReplayLaunchError> {
    let row = sole_row(movie)?;
    let [first, second] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let serial = match boot_byte(first, SERIAL)? {
        0 => SerialTopology::Disconnected,
        1 => SerialTopology::PeerConsole,
        2 => SerialTopology::Printer(GbSeat::A),
        3 => SerialTopology::Printer(GbSeat::B),
        4 => SerialTopology::MobileAdapter(GbSeat::A),
        5 => SerialTopology::MobileAdapter(GbSeat::B),
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let infrared = if boot_flag(first, INFRARED)? {
        IrRoute::PairFacing
    } else {
        IrRoute::Disconnected
    };
    let options = GbPairOptions {
        serial,
        infrared,
        ambient_light: boot_flag(first, AMBIENT_LIGHT)?,
        mobile: fitting(first)?,
    };
    let mut consoles = [first.clone(), second.clone()];
    let memory = match serial {
        SerialTopology::MobileAdapter(seat) => Some(take_memory(&mut consoles[seat as usize])?),
        _ => None,
    };
    let (first, first_clock) = linked_seat(&consoles[0], media[0])?;
    let (second, second_clock) = linked_seat(&consoles[1], media[1])?;
    let mut system =
        System::<GbPair>::gb_pair_from_seats([first, second], options, NonZeroU64::MIN)
            .map_err(|_| ReplayLaunchError::Unsupported)?;
    if let Some(memory) = memory {
        system
            .gb_pair_load_mobile_memory(memory)
            .map_err(|_| ReplayLaunchError::Unsupported)?;
    }
    let mut pair = GbPairSession::from_gb_pair_system(system);
    pair.set_clock(GbSeat::A, first_clock);
    pair.set_clock(GbSeat::B, second_clock);
    let mut linked = crate::session::linked_gb(pair);
    check(row, &mut linked)?;
    Ok(linked.into_pair())
}

/// Power on the consoles on a four-player adapter that `movie` was made on.
/// `media` has the files of each console that is there, in the order of their
/// places.
///
/// # Errors
/// Refuses a movie of anything but such an adapter, a damaged manifest, wrong
/// files, and a session that is not the movie's in the end.
pub fn from_quad_movie(
    movie: &BenchMovie,
    media: &[GbMedia<'_>],
) -> Result<GbQuadSession, ReplayLaunchError> {
    let row = sole_row(movie)?;
    let first = row.consoles.first().ok_or(ReplayLaunchError::Unsupported)?;
    if media.len() != row.consoles.len() {
        return Err(ReplayLaunchError::Unsupported);
    }
    let options = Dmg07Options {
        attached: boot_byte(first, DMG07)?,
    };
    let mut seats: [Option<System<Gb>>; 4] = std::array::from_fn(|_| None);
    let mut clocks = Vec::new();
    for (console, &media) in row.consoles.iter().zip(media) {
        let seat = GbQuadSeat::ALL
            .into_iter()
            .find(|seat| console.ports == [*seat as u32])
            .filter(|seat| seats[*seat as usize].is_none())
            .ok_or(ReplayLaunchError::Unsupported)?;
        let (system, clock) = linked_seat(console, media)?;
        seats[seat as usize] = Some(system);
        clocks.push((seat, clock));
    }
    let system = System::<GbQuad>::gb_quad_from_seats(seats, options, NonZeroU64::MIN)
        .map_err(|_| ReplayLaunchError::Unsupported)?;
    let mut quad = GbQuadSession::from_gb_quad_system(system);
    for (seat, clock) in clocks {
        quad.set_clock(seat, clock);
    }
    let mut linked = LinkedGbQuad::without_saves(quad);
    check(row, &mut linked)?;
    Ok(linked.into_session())
}
