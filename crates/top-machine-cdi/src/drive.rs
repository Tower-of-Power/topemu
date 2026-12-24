// SPDX-License-Identifier: MPL-2.0
//! The drive: the discs of the title, the tray, and what the CDIC gets for a
//! sector that it asks for (notes 14 to 16 of the crate header).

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
    q: [u8; 12],
    packs: Option<[u8; SYMBOLS]>,
}

impl Loaded {
    pub(crate) fn sector(&self) -> Sector<'_> {
        Sector {
            raw: &self.raw,
            q: &self.q,
            packs: self.packs.as_ref(),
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

    /// The disc that the drive can read.
    fn loaded(&self) -> Option<&CdMedia> {
        let disc = self.tray.disc.filter(|_| !self.tray.open)?;
        self.discs.disc(disc)
    }

    pub(crate) fn status(&self) -> Disc {
        match self.loaded() {
            None => Disc::None,
            Some(disc) if disc.tracks().iter().any(|track| track.data) => Disc::WithData,
            Some(_) => Disc::AudioOnly,
        }
    }

    /// Reads what the CDIC asks for. `None` when it is not on the disc.
    ///
    /// # Errors
    ///
    /// Reports a failure of the host to read its media.
    pub(crate) fn read(&self, request: SectorRequest) -> Result<Option<Box<Loaded>>, MediaFault> {
        let Some(disc) = self.loaded() else {
            return Ok(None);
        };
        if request.kind == ReadKind::Contents {
            return Ok(Some(Box::new(Loaded {
                raw: [0; SECTOR_BYTES],
                q: contents(disc, request.frame).0,
                packs: None,
            })));
        }
        if request.frame >= disc.lead_out() {
            return Ok(None);
        }
        let mut frame = Frame::default();
        disc.read_normalized(request.frame, &mut frame)?;
        if frame.kind == SectorKind::Audio
            && !(request.kind != ReadKind::Cdda && hidden_data(request.frame, &mut frame.raw))
        {
            swap(&mut frame.raw);
        }
        let packs = frame.subcode.iter().any(|symbol| symbol & PACK_BITS != 0);
        Ok(Some(Box::new(Loaded {
            raw: frame.raw,
            q: SubQ::unpack(&frame.subcode).0,
            packs: packs.then_some(frame.subcode),
        })))
    }
}

fn swap(raw: &mut [u8; SECTOR_BYTES]) {
    for sample in raw.as_chunks_mut::<2>().0 {
        sample.reverse();
    }
}

/// Finds a data sector in a frame of an audio track, as in the pause of a
/// CD-i Ready disc, and brings it into the order that a data track has
/// (note 19 of the crate header). Leaves any other frame alone.
fn hidden_data(frame: u32, raw: &mut [u8; SECTOR_BYTES]) -> bool {
    let mut sector = *raw;
    if !sector.starts_with(&mode2::SYNC) {
        swap(&mut sector);
        if !sector.starts_with(&mode2::SYNC) {
            return false;
        }
    }
    let address = msf(frame);
    if sector[12..15] != address {
        mode2::scramble(&mut sector);
        if sector[12..15] != address {
            return false;
        }
    }
    *raw = sector;
    true
}

/// Two decimal digits of a number below 100.
fn bcd(value: u32) -> u8 {
    u8::try_from(value / 10 % 10 * 16 + value % 10).unwrap_or(0)
}

pub(crate) fn msf(frame: u32) -> [u8; 3] {
    [bcd(frame / 75 / 60), bcd(frame / 75 % 60), bcd(frame % 75)]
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
