// SPDX-License-Identifier: MPL-2.0
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use top_session::{Directory, SlotInfo, inspect_slot, slot_file};
use top_ui::{
    save_thumbnails::LatestSave,
    shell::{SavedSlot, SlotNumber, SlotThumbnail},
};

use super::Running;

pub(super) struct Slot {
    label: String,
    saved: Option<String>,
    field: u64,
    /// Whether the file has a label and a picture. Without them nothing in it
    /// says that it is a state.
    pictured: bool,
    image: Vec<u8>,
}

impl Slot {
    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        let bytes = match top_runtime::slot::read_front(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        // A plain file, from before every save had a label and a picture, is
        // listed without them. A damaged envelope is an error.
        slot_file(&bytes)
            .map_err(|error| io::Error::other(format!("{}: {error:?}", path.display())))?;
        let mut directory = Directory::new(128);
        let info = inspect_slot(&bytes, &mut directory).ok();
        let (width, height) = SlotInfo::THUMBNAIL_SIZE;
        Ok(Some(Self {
            label: info.as_ref().map_or("", |info| info.label).into(),
            saved: fs::metadata(path)
                .and_then(|meta| meta.modified())
                .ok()
                .map(timestamp),
            field: info.as_ref().map_or(0, |info| info.field),
            pictured: info.is_some(),
            image: info.map_or_else(
                || vec![0; width * height * 3],
                |info| info.thumbnail_rgb.to_vec(),
            ),
        }))
    }

    /// A slot of both compared games, with the picture of the first.
    pub fn read_bench(path: &Path) -> io::Result<Option<Self>> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let file = top_runtime::bench::BenchFile::decode(&bytes)
            .map_err(|error| io::Error::other(format!("{}: {error:?}", path.display())))?;
        let mut directory = Directory::new(128);
        let first = file.seats.iter().flatten().next();
        let info = first.and_then(|seat| inspect_slot(&seat.image.0, &mut directory).ok());
        let (width, height) = SlotInfo::THUMBNAIL_SIZE;
        Ok(Some(Self {
            label: String::new(),
            saved: fs::metadata(path)
                .and_then(|meta| meta.modified())
                .ok()
                .map(timestamp),
            field: info.as_ref().map_or(file.turns, |info| info.field),
            pictured: info.is_some(),
            image: info.map_or_else(
                || vec![0; width * height * 3],
                |info| info.thumbnail_rgb.to_vec(),
            ),
        }))
    }

    pub fn view(&self) -> SavedSlot<'_> {
        let (width, height) = SlotInfo::THUMBNAIL_SIZE;
        SavedSlot {
            label: &self.label,
            saved: self.saved.as_deref(),
            field: self.field,
            thumbnail: SlotThumbnail::from_rgb([width, height], &self.image),
        }
    }

    /// The view model a recent-saves shelf shows. `None` for a file without a
    /// picture, or if the picture does not have the size the format declares.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "UX-C2 and UX-D2 shelves consume the recent-saves query"
        )
    )]
    pub fn latest(self, slot: SlotNumber, unix_seconds: Option<i64>) -> Option<LatestSave> {
        let (width, height) = SlotInfo::THUMBNAIL_SIZE;
        if !self.pictured || width == 0 || height == 0 || self.image.len() != width * height * 3 {
            return None;
        }
        Some(LatestSave {
            slot,
            unix_seconds,
            saved: self.saved,
            thumbnail: std::sync::Arc::new(top_ui::ColorImage::from_rgb(
                [width, height],
                &self.image,
            )),
        })
    }

    pub fn sidebar(self) -> top_ui::game_list::SidebarSlot {
        let (width, height) = SlotInfo::THUMBNAIL_SIZE;
        top_ui::game_list::SidebarSlot {
            saved: self.saved,
            image: top_ui::ColorImage::from_rgb([width, height], &self.image),
        }
    }
}

pub(super) fn timestamp(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Civil date from Unix days (Howard Hinnant's Gregorian calendar algorithm).
    let days = seconds / 86_400 + 719_468;
    let era = days / 146_097;
    let day = days % 146_097;
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let doy = day - (365 * year + year / 4 - year / 100);
    let month = (5 * doy + 2) / 153;
    let day = doy - (153 * month + 2) / 5 + 1;
    let month = (month + 2) % 12 + 1;
    let year = era * 400 + year + u64::from(month <= 2);
    let hour = seconds / 3600 % 24;
    let minute = seconds / 60 % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

impl Running {
    pub(super) fn slot_path(&self, slot: SlotNumber) -> PathBuf {
        let base = &self.files.slots[slot.index()];
        self.cd
            .as_ref()
            .map(|cd| &cd.slot_dir)
            .or_else(|| self.mdplus.as_ref().map(|m| &m.slot_dir))
            .or_else(|| self.xband.as_ref().map(|pair| &pair.slot_dir))
            .map_or_else(
                || base.clone(),
                |directory| {
                    base.parent()
                        .unwrap_or_else(|| std::path::Path::new("."))
                        .join(directory)
                        .join(base.file_name().expect("slot filename"))
                },
            )
    }
}
