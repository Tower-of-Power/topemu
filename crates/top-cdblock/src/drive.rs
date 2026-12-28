// SPDX-License-Identifier: MPL-2.0
//! Mounted disc, pickup and host transfer. See crate quirks 16–22.

use crate::media::Access;
use crate::{
    BLOCKS, CdBlock, Command, DISCONNECTED, FAD_OFFSET, Filter, PARTITIONS, files, hirq,
    report::PERIOD_DOUBLE, status,
};
use top_disc::{CdMedia, MediaFault, mode2};

const RESET_DONE: u16 = hirq::RESET & !hirq::DCHG;
const TOC_WORDS: u32 = 204;
const READ: u8 = 1;
const TOC: u8 = 2;
const GET_DELETE: u8 = 3;
const CHECK: u8 = 4;
const STREAM: u8 = 5;
const POSITION: u8 = 6;
const STOP: u8 = 7;
const VOLUME: u8 = 8;
const ROOT: u8 = 9;
const FILE_END: u8 = 10;
const READ_FILE: u8 = 11;
const INFO: u8 = 12;

/// A read-only transfer holds absolute sector references. This also keeps
/// the order stable across partition deletion and resumed play.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Drive {
    operation: u8,
    pub(super) ticks: u32,
    end: u32,
    kind: u8,
    pub(super) delay: u32,
    factor: u16,
    transfer: u8,
    frames: [u32; BLOCKS],
    count: u8,
    words: u32,
    length: u8,
    directory: u32,
    directory_size: u32,
    records: u16,
    reader: u8,
}
top_state::pod_struct!(Drive {
    1 => operation:u8,
    2 => ticks:u32,
    3 => end:u32,
    4 => kind:u8,
    5 => delay:u32,
    6 => factor:u16,
    7 => transfer:u8,
    8 => frames:[u32;BLOCKS],
    9 => count:u8,
    10 => words:u32,
    11 => length:u8,
    12 => directory:u32,
    13 => directory_size:u32,
    14 => records:u16,
    15 => reader:u8,
});

impl Drive {
    pub(super) const IDLE: Self = Self {
        operation: 0,
        ticks: 0,
        end: 0,
        kind: 0,
        delay: 0,
        factor: 0,
        transfer: 0,
        frames: [0; BLOCKS],
        count: 0,
        words: 0,
        length: 0,
        directory: 0,
        directory_size: 0,
        records: 0,
        reader: 0,
    };

    /// Check disc references against the immutable launch manifest.
    #[must_use]
    pub fn fits_disc(&self, lead_out: u32) -> bool {
        if lead_out == 0 {
            return self.operation == 0
                && self.transfer == 0
                && self.kind == 0
                && self.directory == 0;
        }
        self.end <= lead_out
            && self.directory <= lead_out
            && self.directory_size.div_ceil(2048) <= lead_out - self.directory
            && self.frames.iter().all(|&fad| fad < lead_out)
    }

    pub(super) fn valid(&self, authenticated: bool, file_info: [u16; 2]) -> bool {
        let n = usize::from(self.count);
        matches!(
            self.operation,
            0 | CHECK | STREAM | POSITION | STOP | VOLUME | ROOT | FILE_END | READ_FILE
        ) && usize::from(self.reader) < PARTITIONS
            && self.end <= top_disc::CD_LEAD_OUT_LIMIT
            && self.directory <= top_disc::CD_LEAD_OUT_LIMIT
            && (self.directory == 0) == (self.directory_size == 0)
            && (self.directory == 0 || self.directory >= FAD_OFFSET)
            && (self.operation != ROOT || self.directory != 0)
            && self.directory_size.div_ceil(2048) <= top_disc::CD_LEAD_OUT_LIMIT - self.directory
            && (self.operation == 0) == (self.ticks == 0)
            && matches!(self.kind, 0 | 1 | 2 | 4)
            && authenticated == (self.kind == 4)
            && (self.factor != hirq::DRDY || (self.transfer != 0 && self.words == 0))
            && self.delay <= if self.factor == RESET_DONE { 8192 } else { 485 }
            && matches!(
                self.factor,
                0 | hirq::ESEL | hirq::EHST | hirq::DRDY | hirq::EFLS | RESET_DONE
            )
            && (self.delay == 0) == (self.factor == 0)
            && n <= BLOCKS
            && self.length <= 3
            && self.frames[..n]
                .iter()
                .all(|&fad| (FAD_OFFSET..top_disc::CD_LEAD_OUT_LIMIT).contains(&fad))
            && self.frames[n..].iter().all(|&v| v == 0)
            && (self.transfer == INFO || file_info == [0; 2])
            && match self.transfer {
                INFO => {
                    let [first, count] = file_info;
                    n == 0
                        && self.length == 0
                        && self.directory != 0
                        && (count == 1 || first == 2)
                        && first
                            .checked_add(count)
                            .is_some_and(|end| end <= self.records.min(files::SLOTS))
                        && self.words <= u32::from(count) * 6
                }
                0 => n == 0 && self.words == 0 && self.length == 0,
                TOC => n == 0 && self.words <= TOC_WORDS && self.length == 0,
                READ | GET_DELETE => {
                    n > 0 && self.words <= u32::from(self.count) * self.max_sector_words()
                }
                _ => false,
            }
    }

    fn max_sector_words(&self) -> u32 {
        match self.length {
            0 => 1162,
            1 => 1168,
            2 => 1170,
            _ => 1176,
        }
    }

    fn payload<'a>(&self, raw: &'a [u8; crate::SECTOR_BYTES]) -> &'a [u8] {
        match self.length {
            0 => user_data(raw),
            1 => &raw[16..],
            2 => &raw[12..],
            _ => raw,
        }
    }

    pub(super) fn consume(&mut self) {
        self.words += 1;
    }

    pub(super) fn reserved(&self) -> usize {
        if self.transfer == GET_DELETE {
            usize::from(self.count)
        } else {
            0
        }
    }

    pub(super) fn schedule(&mut self, factor: u16, delay: u32) {
        self.delay = delay;
        self.factor = factor;
    }
    fn motion(&mut self, operation: u8, ticks: u32) {
        self.operation = operation;
        self.ticks = ticks;
    }
}

fn user_data(raw: &[u8; crate::SECTOR_BYTES]) -> &[u8] {
    if raw[15] == 2 {
        mode2::data(raw, mode2::subheaders(raw)[0].form())
    } else {
        &raw[16..2064]
    }
}

fn control(media: &CdMedia, i: usize) -> u8 {
    media.control(i).unwrap_or_default() << 4 | 1
}

fn update_position(s: &mut crate::CdBlockState, media: &CdMedia) {
    let number = media.track(s.fad);
    if let Some(i) = number.checked_sub(1) {
        s.control_adr = control(media, i);
        s.track = u8::try_from(number).expect("a CD has at most 99 tracks");
        s.index = u8::from(s.fad >= media.tracks()[i].index_one);
    }
}

fn toc_word(media: &CdMedia, word: u32) -> Option<u16> {
    let tracks = media.tracks();
    let last = tracks.len().checked_sub(1)?;
    let entry = match word / 2 {
        i @ 0..=98 => tracks.get(i as usize).map_or(u32::MAX, |track| {
            u32::from(control(media, i as usize)) << 24 | track.index_one
        }),
        99 => u32::from_be_bytes([
            control(media, 0),
            1,
            media
                .lead_in()
                .disc_type
                .map_or(0, top_disc::DiscType::to_byte),
            0,
        ]),
        100 => u32::from_be_bytes([control(media, last), u8::try_from(tracks.len()).ok()?, 0, 0]),
        101 => u32::from(control(media, last)) << 24 | media.lead_out(),
        _ => return None,
    };
    let [a, b, c, d] = entry.to_be_bytes();
    Some(u16::from_be_bytes(if word & 1 == 0 {
        [a, b]
    } else {
        [c, d]
    }))
}

impl CdBlock {
    /// Start with a single-session CD backed by memory or a frame provider.
    #[must_use]
    pub fn with_disc(media: CdMedia) -> Option<Self> {
        if !media.contains_frame(FAD_OFFSET)
            || media
                .layout()
                .is_some_and(|l| l.sessions().len() != 1 || l.density().is_some())
        {
            return None;
        }
        let mut cd = Self::new(crate::Config);
        cd.media = Some(media);
        cd.reset();
        Some(cd)
    }

    /// The immutable disc survives a block reset or a power cycle.
    #[must_use]
    pub const fn disc(&self) -> Option<&CdMedia> {
        self.media.as_ref()
    }

    pub fn reset(&mut self) {
        self.cache.clear();
        self.fault = None;
        self.state = crate::CdBlockState::power_on();
        if let Some(media) = &self.media {
            self.state.status = status::PAUSE;
            update_position(&mut self.state, media);
        }
    }

    pub(super) fn data_word(&mut self) -> Result<Option<u16>, MediaFault> {
        Self::word_at(
            &self.state,
            self.media.as_ref(),
            Access::Active(&mut self.cache),
            self.state.drive.words,
        )
    }

    pub(super) fn peek_data_word(&self, ahead: u32) -> Option<u16> {
        Self::word_at(
            &self.state,
            self.media.as_ref(),
            Access::Passive(&self.cache),
            self.state.drive.words.checked_add(ahead)?,
        )
        .ok()
        .flatten()
    }

    /// Second half of a passive long read in the two-strobe mirror.
    #[must_use]
    pub fn peek_second_word(&self) -> Option<u16> {
        self.peek_data_word(1)
    }

    fn word_at(
        state: &crate::CdBlockState,
        media: Option<&CdMedia>,
        mut access: Access<'_>,
        word: u32,
    ) -> Result<Option<u16>, MediaFault> {
        let Some(media) = media else {
            return Ok(None);
        };
        let d = &state.drive;
        if d.factor == hirq::DRDY {
            return Ok(None);
        }
        if d.transfer == TOC {
            return Ok(toc_word(media, word));
        }
        if d.transfer == INFO {
            let [first, count] = state.file_info;
            if word >= u32::from(count) * 6 {
                return Ok(None);
            }
            return Ok(
                Self::file_entry(d, media, access, u32::from(first) + word / 6)?
                    .map(|entry| entry.words()[word as usize % files::WORDS]),
            );
        }
        let mut offset = word as usize * 2;
        for &fad in &d.frames[..usize::from(d.count)] {
            let value = access.read(media, fad, |raw| {
                let data = d.payload(raw);
                if offset < data.len() {
                    return Some(u16::from_be_bytes([data[offset], data[offset + 1]]));
                }
                offset -= data.len();
                None
            })?;
            if let Some(Some(value)) = value {
                return Ok(Some(value));
            }
        }
        Ok(None)
    }

    pub(super) fn finish_read(&mut self) {
        let d = &mut self.state.drive;
        let count = match d.transfer {
            0 => 0xff_ffff,
            TOC | INFO => d.words,
            _ => {
                d.schedule(hirq::EHST, 130);
                // The sector FIFO prefetches up to five words.
                let mut total = 0;
                if let Some(media) = &self.media {
                    for &fad in &d.frames[..usize::from(d.count)] {
                        match Access::Active(&mut self.cache)
                            .read(media, fad, |raw| d.payload(raw).len() / 2)
                        {
                            Ok(Some(n)) => total += n,
                            Ok(None) => break,
                            Err(error) => {
                                self.fault.get_or_insert(error);
                                return;
                            }
                        }
                    }
                }
                (d.words + 5).min(u32::try_from(total).unwrap_or_default())
            }
        };
        self.state.file_info = [0; 2];
        d.transfer = 0;
        d.words = 0;
        d.count = 0;
        d.frames.fill(0);
        d.length = 0;
        let [_, high, a, b] = count.to_be_bytes();
        self.answer([
            u16::from_be_bytes([self.state.status, high]),
            u16::from_be_bytes([a, b]),
            0,
            0,
        ]);
        self.resume();
    }

    fn wait(&mut self) {
        self.answer(self.state.standard_response(status::WAIT));
    }

    fn sectors(&mut self, cmd: Command, partition: u8, offset: u16, count: u16) {
        if usize::from(partition) >= PARTITIONS {
            return self.reject();
        }
        let available = self.partition_count(partition);
        let start = if offset == 0xffff {
            available.saturating_sub(1)
        } else {
            offset
        };
        let n = if count == 0xffff {
            available.saturating_sub(start)
        } else {
            count
        };
        let read = cmd != Command::DeleteSectorData;
        if n == 0
            || start > available
            || n > available - start
            || (read && self.state.drive.transfer != 0)
        {
            return self.wait();
        }
        let s = &mut self.state;
        let mut skip = start;
        let mut taken = 0;
        for (owner, fad) in s.block_partition.iter_mut().zip(&mut s.block_fad) {
            if *owner != partition {
                continue;
            }
            if skip != 0 {
                skip -= 1;
                continue;
            }
            if read {
                s.drive.frames[taken] = *fad;
            }
            if cmd != Command::GetSectorData {
                *owner = DISCONNECTED;
                *fad = 0;
            }
            taken += 1;
            if taken == usize::from(n) {
                break;
            }
        }
        if read {
            s.drive.transfer = if cmd == Command::GetSectorData {
                READ
            } else {
                GET_DELETE
            };
            s.drive.count = n.to_le_bytes()[0];
            s.drive.length = s.sector_lengths[0];
            s.drive.schedule(hirq::DRDY, 460);
            self.answer(self.state.standard_response(status::TRANSFER));
        } else {
            s.drive.schedule(hirq::EHST, 485);
            self.answer_status();
        }
    }

    fn partition_count(&self, p: u8) -> u16 {
        self.state
            .block_partition
            .iter()
            .map(|&v| u16::from(v == p))
            .sum()
    }

    fn initialize(&mut self, software_reset: bool) {
        self.abort_read();
        if self.media.is_some() {
            self.state.status = status::BUSY;
            self.state.drive.motion(POSITION, PERIOD_DOUBLE);
        }
        self.answer_status();
        if software_reset {
            let reset = crate::CdBlockState::power_on();
            self.state.filters = reset.filters;
            self.state.device_connection = DISCONNECTED;
            self.state.sector_lengths = [0; 2];
            self.release_blocks(None);
            self.state.file_info = [0; 2];
            self.state.drive = Drive {
                kind: self.state.drive.kind,
                operation: self.state.drive.operation,
                ticks: self.state.drive.ticks,
                ..Drive::IDLE
            };
            self.state.drive.schedule(RESET_DONE, 8192);
        }
    }

    fn session(&mut self, number: u8) {
        let Some(media) = &self.media else {
            return self.reject();
        };
        let [a, b, c, d] = match number {
            0 => 0x0100_0000 | media.lead_out(),
            1 => 0x0100_0000,
            _ => u32::MAX,
        }
        .to_be_bytes();
        self.answer([
            u16::from(self.state.status) << 8,
            0,
            u16::from_be_bytes([a, b]),
            u16::from_be_bytes([c, d]),
        ]);
    }

    pub(super) fn drive_command(&mut self, cmd: Command, w: [u16; 4]) {
        let status_word = u16::from(self.state.status) << 8;
        let p = w[2].to_be_bytes()[0];
        let low = w[0].to_be_bytes()[1];
        match cmd {
            Command::SetFilterRange | Command::SetFilterMode => self.configure_filter(cmd, w),
            Command::InitializeSystem => self.initialize(low & 1 != 0),
            Command::ChangeDirectory
            | Command::GetFileSystemScope
            | Command::GetFileInfo
            | Command::ReadFile
                if matches!(self.state.drive.operation, VOLUME | ROOT) =>
            {
                self.wait();
            }
            Command::ChangeDirectory if self.state.drive.transfer == INFO => self.wait(),
            Command::ChangeDirectory
                if self.media.is_some()
                    && usize::from(p) < PARTITIONS
                    && w[2] & 255 == 255
                    && w[3] == 0xffff =>
            {
                self.answer_status();
                self.state.drive.reader = p;
                self.state.drive.records = 0;
                self.state.drive.directory = 0;
                self.state.drive.directory_size = 0;
                self.state.device_connection = p;
                self.state.filters[usize::from(p)] = Filter::reset(p);
                self.seek(VOLUME, FAD_OFFSET + 16, 0);
            }
            Command::GetFileSystemScope if self.state.drive.directory != 0 => {
                let count = self.state.drive.records.saturating_sub(2);
                self.answer([
                    status_word,
                    count.min(254),
                    u16::from(count <= 254) << 8,
                    if count == 0 { 0 } else { 2 },
                ]);
            }
            Command::GetFileInfo | Command::GetToc if self.state.drive.transfer != 0 => self.wait(),
            Command::GetFileInfo | Command::ReadFile => self.file_command(cmd, w),
            Command::GetToc if self.media.is_some() => {
                self.state.drive.transfer = TOC;
                self.state.drive.schedule(hirq::DRDY, 128);
                self.answer([status_word | 0x4000, 204, 0, 0]);
            }
            Command::GetSessionInfo => self.session(low),
            Command::IsAuthenticated => {
                self.answer([status_word, u16::from(self.state.drive.kind), 0, 0]);
            }
            Command::Authenticate if self.media.is_some() && usize::from(p) < PARTITIONS => {
                self.answer_status();
                if self.media.as_ref().is_some_and(|m| m.tracks()[0].data) {
                    self.state.filters[usize::from(p)] = Filter::reset(p);
                    self.state.device_connection = p;
                    self.seek(CHECK, FAD_OFFSET, 0);
                } else {
                    self.state.drive.kind = 1;
                    self.state.drive.schedule(hirq::EFLS, 200);
                }
            }
            Command::SetDeviceConnection if p == DISCONNECTED || usize::from(p) < PARTITIONS => {
                self.state.device_connection = p;
                self.state.drive.schedule(hirq::ESEL, 96);
                self.answer_status();
            }
            Command::GetDeviceConnection => self.answer([
                status_word,
                0,
                u16::from(self.state.device_connection) << 8,
                0,
            ]),
            Command::GetBufferSize => self.answer([
                status_word,
                u16::try_from(self.state.free_blocks()).unwrap_or_default(),
                0x1800,
                200,
            ]),
            Command::GetSectorNumber if usize::from(p) < PARTITIONS => {
                self.answer([status_word, 0, 0, self.partition_count(p)]);
            }
            Command::GetSectorData
            | Command::GetThenDeleteSectorData
            | Command::DeleteSectorData => self.sectors(cmd, p, w[1], w[3]),
            Command::Play | Command::Seek if self.media.is_some() => self.move_pickup(cmd, w),
            _ => self.reject(),
        }
    }

    // The directory is immutable on an admitted CD. Reconstruct the
    // selected entry from the same extent after restoring a saved cursor.
    fn file_entry(
        d: &Drive,
        media: &CdMedia,
        mut access: Access<'_>,
        id: u32,
    ) -> Result<Option<files::Entry>, MediaFault> {
        if d.directory == 0 || id >= u32::from(d.records.min(files::SLOTS)) {
            return Ok(None);
        }
        let mut index = 0;
        for i in 0..d.directory_size.div_ceil(2048) {
            let left = (d.directory_size - i * 2048).min(2048);
            let result = access.read(media, d.directory + i, |raw| {
                for record in files::records(&user_data(raw)[..left as usize]) {
                    index += 1;
                    if index == id + 1 {
                        return files::Entry::from_record(record);
                    }
                }
                None
            })?;
            if index > id {
                return Ok(result.flatten());
            }
        }
        Ok(None)
    }

    fn file_command(&mut self, cmd: Command, w: [u16; 4]) {
        let id = (u32::from(w[2] & 255) << 16) | u32::from(w[3]);
        let d = &self.state.drive;
        let available = d.records.min(files::SLOTS);
        if d.directory == 0 || available < 2 {
            return self.reject();
        }
        if cmd == Command::GetFileInfo {
            let [first, count] = if id == 0xff_ffff {
                [2, available.saturating_sub(2)]
            } else if id < u32::from(available) {
                [u16::try_from(id).unwrap(), 1]
            } else {
                return self.reject();
            };
            self.state.file_info = [first, count];
            self.state.drive.transfer = INFO;
            self.state.drive.schedule(hirq::DRDY, 128);
            self.answer([
                u16::from(self.state.status | status::TRANSFER) << 8,
                count * 6,
                0,
                0,
            ]);
            return;
        }
        let p = w[2].to_be_bytes()[0];
        let offset = (u32::from(w[0] & 255) << 16) | u32::from(w[1]);
        let Some(media) = &self.media else {
            return self.reject();
        };
        let entry = match Self::file_entry(d, media, Access::Active(&mut self.cache), id) {
            Ok(Some(entry)) if usize::from(p) < PARTITIONS => entry,
            Ok(_) => return self.reject(),
            Err(error) => {
                self.fault.get_or_insert(error);
                return;
            }
        };
        let Some(range) = entry.range(offset, media.lead_out()) else {
            return self.reject();
        };
        self.answer_status();
        self.release_blocks(Some(p));
        self.state.device_connection = p;
        self.state.filters[usize::from(p)] = Filter {
            fad_start: range.start,
            fad_range: range.end - range.start,
            file: entry.number,
            mode: 0x41,
            ..Filter::reset(p)
        };
        self.seek(READ_FILE, range.start, range.end);
    }

    fn move_pickup(&mut self, cmd: Command, w: [u16; 4]) {
        let start = u32::from(w[0] & 255) << 16 | u32::from(w[1]);
        let length = u32::from(w[2] & 255) << 16 | u32::from(w[3]);
        let limit = self.media.as_ref().map_or(0, CdMedia::lead_out);
        if cmd == Command::Seek && start == 0 {
            self.state.status = status::BUSY;
            self.state.drive.motion(STOP, 380_000);
        } else if cmd == Command::Seek && start == 0xff_ffff {
            self.state.status = status::BUSY;
            self.state.drive.motion(POSITION, PERIOD_DOUBLE);
        } else if start & 0x80_0000 != 0 {
            let from = (start & 0x7f_ffff).clamp(FAD_OFFSET, limit);
            if cmd == Command::Seek {
                self.seek(POSITION, from, 0);
            } else if length == 0 || length & 0x80_0000 != 0 {
                let end = if length == 0 {
                    limit
                } else {
                    limit.min(from + (length & 0x7f_ffff))
                };
                self.seek(STREAM, from, end);
            } else {
                return self.reject();
            }
        } else {
            return self.reject();
        }
        self.answer_status();
    }

    fn seek(&mut self, op: u8, to: u32, end: u32) {
        let distance = self.state.fad.abs_diff(to);
        let back = self.state.fad > to;
        let extra = u32::from(back || distance >= 150);
        let clocks = 256_000 + (14 + extra) * PERIOD_DOUBLE + distance * if back { 28 } else { 26 };
        self.state.drive.motion(op, clocks);
        self.state.drive.end = end;
        self.state.status = status::BUSY;
        self.state.fad = to;
        if let Some(media) = &self.media {
            update_position(&mut self.state, media);
        }
    }

    pub(super) fn resume(&mut self) {
        if matches!(self.state.drive.operation, STREAM | READ_FILE)
            && self.state.status == status::PAUSE
            && self.state.free_blocks() != 0
        {
            self.seek(
                self.state.drive.operation,
                self.state.fad,
                self.state.drive.end,
            );
        }
    }

    pub(super) fn advance_drive(&mut self, step: u32) {
        let s = &mut self.state;
        if s.drive.ticks == 0 {
            return;
        }
        s.drive.ticks -= step;
        if s.drive.ticks != 0 {
            return;
        }
        let op = s.drive.operation;
        s.drive.motion(0, 0);
        let Some(media) = &self.media else {
            return;
        };
        match op {
            VOLUME | ROOT => self.directory_step(op),
            FILE_END => s.hirq |= hirq::EFLS,
            CHECK => {
                s.authenticated =
                    match Access::Active(&mut self.cache).read(media, FAD_OFFSET, |raw| {
                        &user_data(raw)[..16] == b"SEGA SEGASATURN "
                    }) {
                        Ok(value) => value.unwrap_or(false),
                        Err(error) => {
                            self.fault.get_or_insert(error);
                            return;
                        }
                    };
                s.drive.kind = if s.authenticated { 4 } else { 2 };
                s.device_connection = DISCONNECTED;
                s.status = status::PAUSE;
                s.hirq |= hirq::CSCT;
                s.drive.motion(FILE_END, 60);
            }
            STREAM | READ_FILE => {
                if s.fad < s.drive.end {
                    if s.free_blocks() == 0 {
                        s.drive.motion(op, PERIOD_DOUBLE);
                        s.status = status::PAUSE;
                        return;
                    }
                    if s.drive.kind != 0
                        && s.control_adr & 0x40 != 0
                        && let Err(error) =
                            Access::Active(&mut self.cache)
                                .read(media, s.fad, |raw| s.route_sector(raw))
                    {
                        self.fault.get_or_insert(error);
                        return;
                    }
                    s.fad += 1;
                    update_position(s, media);
                    s.hirq |= hirq::CSCT;
                }
                if s.fad >= s.drive.end {
                    s.status = status::PAUSE;
                    s.hirq |= if op == READ_FILE {
                        hirq::EFLS
                    } else {
                        hirq::PEND
                    };
                } else {
                    s.status = status::PLAY;
                    s.drive.motion(op, PERIOD_DOUBLE);
                }
                s.report_clock = 17_712;
            }
            STOP => s.status = status::STANDBY,
            _ => s.status = status::PAUSE,
        }
    }

    pub(super) fn abort_read(&mut self) {
        if matches!(self.state.drive.operation, VOLUME | ROOT) {
            self.state.drive.directory = 0;
            self.state.drive.directory_size = 0;
            self.state.drive.records = 0;
        }
        if matches!(
            self.state.drive.operation,
            VOLUME | ROOT | STREAM | READ_FILE
        ) {
            self.state.drive.motion(0, 0);
            self.state.status = status::PAUSE;
        }
    }

    fn directory_step(&mut self, op: u8) {
        let s = &mut self.state;
        let p = s.drive.reader;
        let Some(media) = self.media.as_ref() else {
            return;
        };
        let data = match Access::Active(&mut self.cache).read(media, s.fad, |raw| {
            let mut data = [0; 2048];
            data.copy_from_slice(&user_data(raw)[..2048]);
            data
        }) {
            Ok(data) => data,
            Err(error) => {
                self.fault.get_or_insert(error);
                return;
            }
        };
        s.hirq |= hirq::CSCT;
        if let Some(block) = data {
            if op == VOLUME && &block[1..6] == b"CD001" {
                if block[0] == 1 {
                    let record = &block[156..190];
                    let start = u32::from_be_bytes(record[6..10].try_into().unwrap())
                        .saturating_add(FAD_OFFSET);
                    let size = u32::from_be_bytes(record[14..18].try_into().unwrap());
                    let sectors = size.div_ceil(2048);
                    if record[0] >= 34
                        && record[25] & 2 != 0
                        && size != 0
                        && sectors <= media.lead_out().saturating_sub(start)
                    {
                        s.drive.directory = start;
                        s.drive.directory_size = size;
                        s.filters[usize::from(p)] = Filter {
                            mode: 0x40,
                            fad_start: start,
                            fad_range: sectors,
                            ..Filter::reset(p)
                        };
                        self.release_blocks(Some(p));
                        self.seek(ROOT, start, start + sectors);
                        return;
                    }
                } else if block[0] != 255 && s.fad + 1 < media.lead_out() {
                    s.fad += 1;
                    s.drive.motion(VOLUME, PERIOD_DOUBLE);
                    return;
                }
            } else if op == ROOT {
                let left = s
                    .drive
                    .directory_size
                    .saturating_sub(s.fad.saturating_sub(s.drive.directory).saturating_mul(2048));
                for _ in files::records(&block[..left.min(2048) as usize]) {
                    s.drive.records = s.drive.records.saturating_add(1);
                }
                s.fad += 1;
                if s.fad < s.drive.end && s.drive.records <= 256 {
                    s.drive.motion(ROOT, PERIOD_DOUBLE);
                    return;
                }
            }
        }
        s.status = status::PAUSE;
        s.drive.motion(FILE_END, 60);
        self.release_blocks(Some(p));
    }

    pub(super) fn delayed_factor(&mut self, step: u32) {
        self.state.drive.delay -= step;
        if self.state.drive.delay == 0 {
            let factor = core::mem::take(&mut self.state.drive.factor);
            self.raise(factor);
            self.resume();
        }
    }

    pub(super) const fn checking(&self) -> bool {
        self.state.drive.operation == CHECK
    }
}
