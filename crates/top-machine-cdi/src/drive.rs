// SPDX-License-Identifier: MPL-2.0
//! The drive: the discs of the title, the tray, and what the CDIC gets for a
//! sector that it asks for (notes 14–16, 26 and 27 of the crate header).

extern crate alloc;

use alloc::boxed::Box;

use top_cdi::slave::Disc;
use top_cdic::{ReadKind, SECTOR_BYTES, Sector, SectorRequest};
use top_disc::{
    CdMedia, DiscSet, DiscType, Frame, MediaFault, SectorKind, mode2,
    subchannel::{SYMBOLS, SubQ},
};
use top_state::Pod;

/// Lead-in frames that repeat one entry of the table of contents.
const REPEATS: u32 = 3;
const POINT_FIRST_TRACK: u8 = 0xa0;
const POINT_LAST_TRACK: u8 = 0xa1;
const POINT_LEAD_OUT: u8 = 0xa2;
/// Q mode of a position and of an entry of the table of contents.
const Q_POSITION: u8 = 1;
const CONTROL_DATA: u8 = 4;
/// The six channels R to W of a subcode symbol.
const PACK_BITS: u8 = 0x3f;

/// The mechanism, as the user left it. The discs are host media.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Tray {
    #[id(1)]
    pub open: bool,
    /// Position in the set of the disc in the tray.
    #[id(2)]
    pub disc: Option<u8>,
}

impl Tray {
    /// Whether a title of so many discs can leave the tray like this.
    pub(crate) fn is_valid(self, discs: usize) -> bool {
        self.disc.is_none_or(|disc| usize::from(disc) < discs)
    }
}

pub(crate) struct Drive {
    discs: DiscSet,
    pub(crate) tray: Tray,
}

/// A sector on its way to the CDIC.
pub(crate) struct Loaded {
    raw: [u8; SECTOR_BYTES],
    q: SubQ,
    packs: Option<[u8; SYMBOLS]>,
    /// True when the frame carries CD-ROM data (data track, lead-in, or
    /// recovered CD-i Ready pregap); false for raw audio samples.
    pub(crate) synced: bool,
    /// True when the requested frame lies in a data track (`CdTrack::data`).
    pub(crate) data_track: bool,
}

impl Loaded {
    pub(crate) fn sector(&self) -> Sector<'_> {
        Sector {
            raw: &self.raw,
            q: &self.q.0,
            packs: self.packs.as_ref(),
        }
    }
}

/// Outcome of one drive sector read.
pub(crate) enum DriveRead {
    /// A sector ready for the CDIC.
    Sector(Box<Loaded>),
    /// The tray is open or holds no disc.
    NoDisc,
    /// The frame is outside the disc (past lead-out or in a density-map gap)
    /// or failed data-sector sync / Form 1 error correction.
    Unreadable,
}

impl DriveRead {
    #[cfg(test)]
    pub(crate) fn into_sector(self) -> Option<Box<Loaded>> {
        match self {
            Self::Sector(loaded) => Some(loaded),
            Self::NoDisc | Self::Unreadable => None,
        }
    }
}

impl Drive {
    /// A closed drive with the first disc in it, if the set has one.
    pub(crate) fn new(discs: DiscSet) -> Self {
        let tray = Tray {
            open: false,
            disc: discs.disc(0).map(|_| 0),
        };
        Self { discs, tray }
    }

    /// The same discs in a drive as it is at power on.
    pub(crate) fn power_cycled(&self) -> Self {
        Self::new(self.discs.clone())
    }

    pub(crate) fn has_media(&self) -> bool {
        self.count() != 0
    }

    pub(crate) fn count(&self) -> usize {
        self.discs.discs().len()
    }

    /// Index of the disc currently closed in the tray, if any.
    pub(crate) const fn loaded_index(&self) -> Option<u8> {
        if self.tray.open { None } else { self.tray.disc }
    }

    /// The disc that the drive can read.
    fn loaded(&self) -> Option<&CdMedia> {
        self.discs.disc(self.loaded_index()?)
    }

    pub(crate) fn status(&self) -> Disc {
        match self.loaded() {
            None => Disc::None,
            Some(disc) if disc.tracks().iter().any(|track| track.data) => Disc::WithData,
            Some(_) => Disc::AudioOnly,
        }
    }

    /// Reads what the CDIC asks for. Returns [`DriveRead::NoDisc`] when the
    /// tray is open or empty, and [`DriveRead::Unreadable`] when the frame is
    /// missing or fails data-sector sync / Form 1 ECC repair.
    ///
    /// # Errors
    ///
    /// Reports a failure of the host to read its media.
    pub(crate) fn read(&self, request: SectorRequest) -> Result<DriveRead, MediaFault> {
        let Some(disc) = self.loaded() else {
            return Ok(DriveRead::NoDisc);
        };
        if request.kind == ReadKind::Contents {
            return Ok(DriveRead::Sector(Box::new(Loaded {
                raw: [0; SECTOR_BYTES],
                q: contents(disc, request.frame),
                packs: None,
                synced: true,
                data_track: false,
            })));
        }
        if !disc.contains_frame(request.frame) {
            return Ok(DriveRead::Unreadable);
        }
        let mut frame = Frame::default();
        disc.read_normalized(request.frame, &mut frame)?;
        // A stored pause can be labelled as data independently of the
        // track. Use the same sync and address test as the Ready probe.
        let audio = frame.kind == SectorKind::Audio;
        let data_track = disc
            .track(request.frame)
            .checked_sub(1)
            .and_then(|slot| disc.tracks().get(slot))
            .is_some_and(|track| track.data);
        let first_pause = disc
            .tracks()
            .first()
            .is_some_and(|track| !track.data && request.frame < track.index_one);
        let recovered = request.kind != ReadKind::Cdda
            && (audio || first_pause)
            && mode2::recover_data(&mut frame.raw, msf(request.frame));
        if audio && !recovered {
            swap(&mut frame.raw);
        }
        let synced = !audio || recovered;
        if request.kind != ReadKind::Cdda && synced {
            if frame.raw[..mode2::SYNC_BYTES] != mode2::SYNC {
                return Ok(DriveRead::Unreadable);
            }
            // Repair and verify Mode 2 Form 1 sectors (second subheader copy,
            // U-4696) when an EDC/ECC field is present. Sectors with all-zero
            // EDC/ECC bytes bypass P/Q repair so stripped-ECC or unsealed
            // fixtures are not zeroed out by empty parity columns (U-4649).
            let has_ecc = frame.raw[mode2::FORM1_EDC_OFFSET..]
                .iter()
                .any(|&byte| byte != 0);
            if frame.raw[mode2::HEADER_OFFSET + 3] == mode2::MODE
                && frame.raw[mode2::SUBHEADER_COPY_OFFSET + 2] & mode2::SUBMODE_FORM2 == 0
                && has_ecc
                && mode2::correct_form1(&mut frame.raw) == mode2::Repair::Failed
            {
                return Ok(DriveRead::Unreadable);
            }
        }
        let mut q = SubQ::unpack(&frame.subcode);
        if q.0 == [0; 12] {
            q = position_q(disc, request.frame).unwrap_or(q);
        }
        let packs = frame.subcode.iter().any(|symbol| symbol & PACK_BITS != 0);
        Ok(DriveRead::Sector(Box::new(Loaded {
            raw: frame.raw,
            q,
            packs: packs.then_some(frame.subcode),
            synced,
            data_track,
        })))
    }
}

fn swap(raw: &mut [u8; SECTOR_BYTES]) {
    for sample in raw.chunks_exact_mut(2) {
        sample.reverse();
    }
}

/// Two decimal digits of a number below 100.
fn bcd(value: u32) -> u8 {
    u8::try_from(value / 10 % 10 * 16 + value % 10).unwrap_or(0)
}

pub(crate) fn msf(frame: u32) -> [u8; 3] {
    [bcd(frame / 75 / 60), bcd(frame / 75 % 60), bcd(frame % 75)]
}

/// Position of a track frame with no Q (note 26). A session gap has
/// no track and must not extend the preceding track's running time.
fn position_q(disc: &CdMedia, frame: u32) -> Option<SubQ> {
    let number = disc.track(frame);
    let slot = number.checked_sub(1)?;
    let track = disc.tracks().get(slot)?;
    let index = if let Some(layout) = disc.layout() {
        let (_, extent) = layout.track_at(frame)?;
        extent
            .indices
            .iter()
            .rev()
            .find(|point| point.absolute <= frame)
            .map_or(0, |point| point.number)
    } else {
        u8::from(frame >= track.index_one)
    };
    let mut content = [0; 10];
    content[0] = disc.control(slot)? << 4 | Q_POSITION;
    content[1] = bcd(u32::try_from(number).ok()?);
    content[2] = bcd(u32::from(index));
    content[3..6].copy_from_slice(&msf(frame.abs_diff(track.index_one)));
    content[7..10].copy_from_slice(&msf(frame));
    Some(SubQ::sealed(content))
}

/// The Q channel of a lead-in frame (note 15).
pub(crate) fn contents(disc: &CdMedia, frame: u32) -> SubQ {
    let tracks = disc.tracks();
    let count = tracks.len();
    let first_data = tracks.first().is_some_and(|track| track.data);
    let inferred = if first_data {
        DiscType::Cdi
    } else {
        DiscType::Standard
    };
    let disc_type = disc.lead_in().disc_type.unwrap_or(inferred);
    // The tracks of a CD-i disc that are not audio stay out of the list.
    let hidden = if disc_type == DiscType::Cdi {
        tracks.iter().take_while(|track| track.data).count()
    } else {
        0
    };
    let listed = count - hidden;
    let number = |index: usize| bcd(u32::try_from(index + 1).unwrap_or(0));
    let control = |index: usize| disc.control(index).unwrap_or(CONTROL_DATA);

    let entry = usize::try_from(frame / REPEATS).unwrap_or(0) % (listed + 3);
    let (control, point, value) = match entry.checked_sub(listed) {
        None => {
            let index = hidden + entry;
            (control(index), number(index), msf(tracks[index].index_one))
        }
        Some(0) => (
            control(0),
            POINT_FIRST_TRACK,
            [number(hidden), disc_type.to_byte(), 0],
        ),
        Some(1) => {
            // Without an audio track, both numbers are the one after the
            // last track.
            let last = if listed == 0 { count } else { count - 1 };
            (control(count - 1), POINT_LAST_TRACK, [number(last), 0, 0])
        }
        Some(_) => (control(count - 1), POINT_LEAD_OUT, msf(disc.lead_out())),
    };
    let [minutes, seconds, frames] = msf(frame);
    let [first, second, third] = value;
    SubQ::sealed([
        control << 4 | Q_POSITION,
        0,
        point,
        minutes,
        seconds,
        frames,
        0,
        first,
        second,
        third,
    ])
}
