// SPDX-License-Identifier: MPL-2.0
//! Movies of two to four Game Boy Advances on a link cable or on a pair of
//! wireless adapters (ADR-0042 §2.12).
//!
//! The link is one seat of the movie. Each console has the row of a standalone
//! Game Boy Advance ([`super`]) and its place in `ports`, `0` to `3`. A console
//! without a Game Pak has no medium and no `board`: it runs the BIOS startup
//! and waits for a download. The first console also holds what belongs to the
//! link:
//!
//! | `boot` key | Content |
//! | --- | --- |
//! | `link.topology` | 1 byte: `0` crossed cable, `1` chained cable, `2` wireless adapters |
//!
//! The key is part of the movie format. Every pad event names its port and
//! every clock event its console, so the log needs no records of its own.
//!
//! A turn is one slice of the link: a field of the first console.

use sha2::{Digest as _, Sha256};
use top_core::gba::{
    GbaConsole, GbaContent, SeatId, layout_identity,
    link::{GbaLinkTopology, gba_link_layout, gba_wireless_layout},
};
use top_host_api::clock::ClockStart;
use top_session::gba::link::{GbaLinkSeatBoot, GbaLinkSession};
use top_workbench::{BenchMovie, Console as Row, ReplayLaw, SeatManifest};

use super::{
    super::{GbaLinkDesktop, link::power_on},
    Boot, GbaMedia, ReplayLaunchError, clock_start, console_row, game_pak, sole_row,
};
use crate::movie;

pub const TOPOLOGY: &str = "link.topology";

pub(crate) fn replay_law(session: &GbaLinkSession) -> Option<ReplayLaw> {
    let first = &session.seats().first()?.machine;
    let mut schema = Sha256::new();
    schema.update(layout_identity());
    let wireless = session.topology() == GbaLinkTopology::Wireless;
    let layouts = [Some(gba_link_layout()), wireless.then(gba_wireless_layout)];
    for (tag, version, layout) in layouts.into_iter().flatten() {
        schema.update(tag);
        schema.update(version.to_be_bytes());
        schema.update(layout.to_be_bytes());
    }
    let schema = schema.finalize();
    Some(ReplayLaw {
        core: "gba-link".into(),
        profile: "exact".into(),
        epoch: first.behavior_epoch,
        schema: schema[..8]
            .iter()
            .fold(0, |word, &byte| word << 8 | u64::from(byte)),
        field_cut: first.frame_cut_rev,
    })
}

/// The rows of the consoles, in the order of the link. `starts` has the clock
/// start of each one. `None` for a link that no launch from a movie builds.
pub(crate) fn consoles<'a>(
    session: &GbaLinkSession,
    starts: impl Iterator<Item = Option<&'a ClockStart>>,
) -> Option<Vec<Row>> {
    let mut rows = (0u8..)
        .zip(session.seats())
        .zip(starts)
        .map(|((port, seat), start)| {
            // No link starts from a program that was not sent over it.
            if matches!(seat.machine.content, GbaContent::Multiboot(_)) {
                return None;
            }
            let wiring = session.wiring(SeatId(port));
            let mut row = console_row(&seat.machine, wiring, false, &seat.cold, start)?;
            row.ports = vec![port.into()];
            Some(row)
        })
        .collect::<Option<Vec<_>>>()?;
    let topology = session.topology() as u8;
    let first = rows.first_mut()?;
    first.boot.push((TOPOLOGY.into(), vec![topology]));
    Some(rows)
}

fn topology(first: &Row) -> Option<GbaLinkTopology> {
    let (_, value) = first.boot.iter().find(|(key, _)| key == TOPOLOGY)?;
    let known = [
        GbaLinkTopology::Crossed,
        GbaLinkTopology::Chain,
        GbaLinkTopology::Wireless,
    ];
    known
        .into_iter()
        .find(|topology| value[..] == [*topology as u8])
}

/// Power on the linked consoles that `movie` was made on, once its manifest
/// agrees with itself. See [`from_link_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_link_manifest`] refuses.
pub fn from_link_movie(
    movie: &BenchMovie,
    media: Vec<GbaMedia>,
) -> Result<GbaLinkDesktop, ReplayLaunchError> {
    from_link_manifest(sole_row(movie)?, media)
}

/// Power on the linked consoles that `row` describes. `media` has the images of
/// each console, in the order of the link. The session has no store, so what
/// the programs save stays in it.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, images that are not the movie's, and a link
/// that is not the movie's in the end, naming the first difference.
pub fn from_link_manifest(
    row: &SeatManifest,
    media: Vec<GbaMedia>,
) -> Result<GbaLinkDesktop, ReplayLaunchError> {
    let first = row.consoles.first().and_then(topology);
    let topology = first.ok_or(ReplayLaunchError::Unsupported)?;
    if media.len() != row.consoles.len() {
        return Err(ReplayLaunchError::Unsupported);
    }
    let mut boots = Vec::new();
    let mut starts = Vec::new();
    for (console, media) in row.consoles.iter().zip(media) {
        let boot = Boot::parse(console).ok_or(ReplayLaunchError::Unsupported)?;
        starts.push(clock_start(console)?);
        let firmware = boot.check_files(console, &media)?;
        let pak = boot.wiring.map(|wiring| game_pak(media.image, wiring));
        boots.push(GbaLinkSeatBoot {
            console: GbaConsole::Agb001,
            firmware,
            pak: pak.transpose()?,
            cold: boot.cold,
        });
    }
    let session = power_on(topology, boots).map_err(ReplayLaunchError::Boot)?;
    let mut desktop = GbaLinkDesktop::without_store(session, starts);
    let live = movie::seat_manifest(&mut desktop, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live)?;
    Ok(desktop)
}
