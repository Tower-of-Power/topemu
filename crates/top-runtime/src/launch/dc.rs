// SPDX-License-Identifier: MPL-2.0
//! Dreamcast start for a desktop or headless host (ADR-0060): the boot ROM,
//! the console region and video cable, the clock date and the discs.
//!
//! # Rules
//!
//! 1. All sales regions share the same 2 MiB boot ROM image; the console's
//!    region is configured in flash. The boot ROM is a file of the player's,
//!    known by its SHA-1 digest.
//! 2. Unless the player chose a region, the console follows the first disc's
//!    IP.BIN area symbols (`U`, `J`, `E`), defaulting to North America when
//!    none matches (`choice`).
//! 3. Render tiles execute on the shared render worker pool (ADR-0068 §7.1).

mod storage;

use std::{
    fmt, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{
    dreamcast_area_symbols,
    firmware::{Folder, Slot, dc},
};
pub use top_core::dc::{Broadcast, Cable, ConsoleProfile, ConsoleRegion};
use top_core::{CdToc, dc::DiscSet};
use top_session::DcSession;
pub use top_time::civil::CivilTime;

use crate::{Clock, FrameReceiver, Runtime, RuntimeOptions, render_pool};

/// The settings key of the console region.
pub const REGION_KEY: &str = "dc.region";
/// The values of [`REGION_KEY`] and their names. The first follows the disc.
pub const REGIONS: [(&str, &str); 4] = [
    ("auto", "Automatic"),
    ("japan", "Japan"),
    ("usa", "North America"),
    ("europe", "Europe"),
];

/// The settings key of the video cable.
pub const CABLE_KEY: &str = "dc.cable";
/// The values of [`CABLE_KEY`] and their names.
pub const CABLES: [(&str, &str); 3] = [("composite", "Composite"), ("rgb", "RGB"), ("vga", "VGA")];

/// The broadcast standard stored in the factory partition (plan D15).
pub const BROADCAST_KEY: &str = "dc.broadcast";
pub const BROADCASTS: [(&str, &str); 3] = [
    ("auto", "Automatic"),
    ("pal", "50 Hz (PAL)"),
    ("ntsc", "60 Hz (NTSC)"),
];

/// The console's television standard. Automatic follows the sales region.
/// This selects the factory profile, not a forced output rate. VGA has
/// its own timing and software can reprogram the display.
#[must_use]
pub fn chosen_broadcast(value: Option<&str>) -> Option<Broadcast> {
    match value? {
        "pal" => Some(Broadcast::Pal),
        "ntsc" => Some(Broadcast::Ntsc),
        _ => None,
    }
}

/// Construct the same factory profile for a launch and for the saves page.
/// Unless explicitly overridden, keep the region's original TV standard.
#[must_use]
pub const fn console_profile(region: ConsoleRegion, standard: Option<Broadcast>) -> ConsoleProfile {
    let mut profile = ConsoleProfile::retail(region);
    if let Some(standard) = standard {
        profile.broadcast = standard;
    }
    profile
}

/// The region the player chose. `None` follows the disc.
#[must_use]
pub fn chosen_region(value: Option<&str>) -> Option<ConsoleRegion> {
    match value? {
        "japan" => Some(ConsoleRegion::Japan),
        "usa" => Some(ConsoleRegion::NorthAmerica),
        "europe" => Some(ConsoleRegion::Europe),
        _ => None,
    }
}

/// The region that a disc declares in its IP.BIN area symbols (`0x30..0x38`).
#[must_use]
pub fn disc_region(disc: &CdToc) -> Option<ConsoleRegion> {
    let symbols = dreamcast_area_symbols(disc)?;
    if symbols.contains(&b'U') {
        Some(ConsoleRegion::NorthAmerica)
    } else if symbols.contains(&b'J') {
        Some(ConsoleRegion::Japan)
    } else if symbols.contains(&b'E') {
        Some(ConsoleRegion::Europe)
    } else {
        None
    }
}

/// Name of a region in the board status.
#[must_use]
pub const fn region_label(region: ConsoleRegion) -> &'static str {
    match region {
        ConsoleRegion::Japan => "Japan",
        ConsoleRegion::NorthAmerica => "North America",
        ConsoleRegion::Europe => "Europe",
    }
}

/// The video cable the player chose, defaulting to composite.
#[must_use]
pub fn chosen_cable(value: Option<&str>) -> Cable {
    match value {
        Some("rgb") => Cable::Rgb,
        Some("vga") => Cable::Vga,
        _ => Cable::Composite,
    }
}

/// Name of a video cable in the board status.
#[must_use]
pub const fn cable_label(cable: Cable) -> &'static str {
    match cable {
        Cable::Composite => "Composite",
        Cable::Rgb => "RGB",
        Cable::Vga => "VGA",
    }
}

/// Why there is no boot ROM. The text names the image by length and digest and
/// never by a file path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    /// No known boot ROM image was found.
    Missing,
    /// The chosen file is not a known boot ROM, or cannot be read.
    Unusable { detail: String },
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("Missing Dreamcast boot ROM")?,
            Self::Unusable { detail } => {
                write!(f, "Unusable Dreamcast boot ROM: {detail}")?;
            }
        }
        let digests = dc::digests().join(", ");
        write!(
            f,
            " {} ({} bytes, SHA-1 one of {digests})",
            Slot::DcBoot.key(),
            Slot::DcBoot.size()
        )
    }
}

impl std::error::Error for FirmwareError {}

/// A verified Dreamcast boot ROM image.
#[derive(Clone)]
pub struct BootFirmware {
    pub bytes: Arc<[u8]>,
    /// Revision string such as `"1.01d"`.
    pub revision: &'static str,
    pub path: PathBuf,
}

/// Read the Dreamcast boot ROM: the explicitly chosen file, or else the BIOS
/// folder's detected image.
///
/// # Errors
/// Names the image that is missing, or says why the chosen file is refused.
pub fn resolve_firmware(
    explicit: Option<&Path>,
    bios_dir: &Path,
) -> Result<BootFirmware, FirmwareError> {
    let slot = Slot::DcBoot;
    let path = explicit
        .map(Path::to_owned)
        .or_else(|| {
            let folder = Folder::scan(bios_dir).ok()?;
            folder.detected(slot).map(|dump| dump.path.clone())
        })
        .ok_or(FirmwareError::Missing)?;
    let unusable = |detail: String| FirmwareError::Unusable { detail };
    let (bytes, dump) = slot
        .read_identified(&path)
        .map_err(|error| unusable(error.to_string()))?;
    let revision = dump
        .revision()
        .ok_or_else(|| unusable("Not a known image.".into()))?;
    Ok(BootFirmware {
        bytes: bytes.into(),
        revision,
        path,
    })
}

/// A standard controller with a persistent unit ID for each occupied socket.
/// An empty controller port has no controller and therefore no sockets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DcController {
    pub units: [Option<[u8; 16]>; 2],
}

/// Everything a Dreamcast console starts with. It can start any number of times.
#[derive(Clone)]
pub struct DcStart {
    pub firmware: BootFirmware,
    pub profile: ConsoleProfile,
    /// The discs of the game.
    pub discs: Vec<CdToc>,
    /// The disc in the drive when the power comes on.
    pub initial: usize,
    /// Initial date for the console's real-time clock and flash witness.
    pub date: CivilTime,
}

impl DcStart {
    /// Switch the console on.
    ///
    /// # Errors
    /// Refuses too many discs, a boot ROM of another size, or an invalid
    /// initial disc index.
    pub fn open(&self) -> io::Result<DcSession> {
        let discs = self.disc_set()?;
        let mut session = DcSession::boot_console(
            self.profile,
            self.firmware.bytes.to_vec().into(),
            discs,
            self.date,
            NonZeroU64::MIN,
            render_pool(),
        )
        .map_err(|error| io::Error::other(format!("Dreamcast: {error}")))?;
        self.select_disc(&mut session)?;
        Ok(session)
    }

    pub(crate) fn disc_set(&self) -> io::Result<DiscSet> {
        if self.discs.is_empty() {
            Ok(DiscSet::default())
        } else {
            DiscSet::new(self.discs.clone().into())
                .ok_or_else(|| io::Error::other("A game has at most 255 discs."))
        }
    }

    pub(crate) fn select_disc(&self, session: &mut DcSession) -> io::Result<()> {
        if self.initial > 0 {
            use top_host_api::MediaControl as _;
            u32::try_from(self.initial)
                .map_err(|_| top_host_api::ControlError::Invalid)
                .and_then(|disc| {
                    session.set_ejected(true)?;
                    session.set_image_index(disc)?;
                    session.set_ejected(false)
                })
                .map_err(|error| io::Error::other(format!("Dreamcast lid: {error:?}")))?;
        }
        Ok(())
    }

    /// # Errors
    /// Returns the errors of [`Self::open`] and of the runtime.
    pub fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| start.open())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A console with a 2 MiB boot ROM that loops in place, and no disc.
    pub(crate) fn start() -> DcStart {
        let mut bytes = vec![0u8; 0x20_0000];
        // BRA -2; NOP (tight idle loop at reset vector 0xA000_0000).
        bytes[0..4].copy_from_slice(&[0xFE, 0xAF, 0x09, 0x00]);
        DcStart {
            firmware: BootFirmware {
                bytes: bytes.into(),
                revision: "test",
                path: PathBuf::new(),
            },
            profile: ConsoleProfile::retail(ConsoleRegion::NorthAmerica),
            discs: Vec::new(),
            initial: 0,
            date: CivilTime::Y2000,
        }
    }

    pub(crate) fn session() -> DcSession {
        start().open().unwrap()
    }

    #[test]
    fn a_refusal_names_the_slot_the_length_and_the_digests() {
        let dir = tempfile::tempdir().unwrap();
        let error = resolve_firmware(None, dir.path()).err().unwrap();
        assert_eq!(error, FirmwareError::Missing);
        let text = error.to_string();
        assert!(
            text.contains(Slot::DcBoot.key()) && text.contains("2097152"),
            "{text}"
        );
        for sha1 in dc::digests() {
            assert!(text.contains(sha1), "{text}");
        }
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, vec![0; 0x20_0000]).unwrap();
        assert_eq!(
            resolve_firmware(None, dir.path()).err().unwrap(),
            FirmwareError::Missing
        );
        let chosen = resolve_firmware(Some(&path), dir.path()).err().unwrap();
        assert!(matches!(chosen, FirmwareError::Unusable { .. }));
        assert!(!chosen.to_string().contains("private-name"), "{chosen}");
    }

    #[test]
    fn television_standard_selects_the_starting_rate_without_overriding_vga() {
        use top_host_api::CoreSession as _;
        assert_eq!(chosen_broadcast(Some("invalid")), None);
        assert_eq!(chosen_broadcast(None), None);
        assert_eq!(
            BROADCASTS.map(|(key, _)| chosen_broadcast(Some(key))),
            [None, Some(Broadcast::Pal), Some(Broadcast::Ntsc)]
        );
        let mut start = start();
        for (region, choice, cable, fifty) in [
            (ConsoleRegion::Japan, None, Cable::Composite, false),
            (ConsoleRegion::NorthAmerica, None, Cable::Rgb, false),
            (ConsoleRegion::Europe, None, Cable::Composite, true),
            (ConsoleRegion::Europe, Some("auto"), Cable::Vga, false),
            (ConsoleRegion::NorthAmerica, Some("pal"), Cable::Rgb, true),
            (ConsoleRegion::Europe, Some("ntsc"), Cable::Composite, false),
            (ConsoleRegion::Europe, Some("pal"), Cable::Vga, false),
        ] {
            start.profile = console_profile(region, chosen_broadcast(choice));
            if choice.is_none() || choice == Some("auto") {
                assert_eq!(start.profile, ConsoleProfile::retail(region));
            }
            start.profile.cable = cable;
            let fps = start.open().unwrap().av_info().fps;
            let denominator = fps.denominator.get();
            if fifty {
                assert_eq!(fps.numerator, 50 * denominator);
            } else {
                assert_eq!(fps.numerator * 1001, 60_000 * denominator);
            }
        }
    }

    #[test]
    fn region_and_cable_parsers_handle_all_choices() {
        assert_eq!(chosen_region(None), None);
        assert_eq!(
            REGIONS.map(|(key, _)| chosen_region(Some(key))),
            [
                None,
                Some(ConsoleRegion::Japan),
                Some(ConsoleRegion::NorthAmerica),
                Some(ConsoleRegion::Europe),
            ]
        );
        assert_eq!(
            CABLES.map(|(key, _)| chosen_cable(Some(key))),
            [Cable::Composite, Cable::Rgb, Cable::Vga]
        );
        assert_eq!(chosen_cable(None), Cable::Composite);
    }
}
