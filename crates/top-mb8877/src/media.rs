// SPDX-License-Identifier: MPL-2.0

use super::{
    CRC_ERROR, Command, HEAD_LOADED, Mb8877, PROTECTED, Phase, SEEK_ERROR_OR_RNF, StatusLayout,
    VERIFY_INDEX_LIMIT, VERIFY_SETTLE_CLOCKS, pod_enum, pod_struct,
};

const SIDE: u8 = 0x08;
const HEAD_DELAY: u8 = 0x04;
const COMPARE_SIDE: u8 = 0x02;
const DELETED_MARK: u8 = 0x01;
const MULTIPLE: u8 = 0x10;
const LOST_DATA: u8 = 0x04;
const TYPE_OR_FAULT: u8 = HEAD_LOADED;

const ID_MARK: u8 = 0xfe;
const INDEX_MARK: u8 = 0xfc;
const DATA_MARK: u8 = 0xfb;
const DELETED_DATA_MARK: u8 = 0xf8;
const ID_BYTES: u16 = 4;
const ADDRESS_BYTES: u16 = ID_BYTES + 2;
const SECTOR_INDEX_LIMIT: u8 = 5;
const ADDRESS_INDEX_LIMIT: u8 = 6;
const CRC_INITIAL: u16 = 0xffff;
const CRC_POLYNOMIAL: u16 = 0x1021;
const MFM_SYNC: u8 = 0xa1;
const MFM_INDEX_SYNC: u8 = 0xc2;
const MFM_PRIMER: u16 = crc_byte(
    crc_byte(crc_byte(CRC_INITIAL, MFM_SYNC), MFM_SYNC),
    MFM_SYNC,
);

/// A decoded track byte with its physical missing-clock flag.
///
/// In FM the mark byte itself has missing clocks. In MFM the preceding
/// A1/C2 sync bytes have missing clocks and the following mark byte is ordinary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrackByte {
    /// Decoded value in this byte cell.
    pub value: u8,
    /// The cell uses the density's special missing-clock encoding.
    pub missing_clock: bool,
}

impl TrackByte {
    const fn plain(value: u8) -> Self {
        Self {
            value,
            missing_clock: false,
        }
    }

    const fn marked(value: u8) -> Self {
        Self {
            value,
            missing_clock: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TrackPhase {
    Inactive = 1,
    FindId,
    Id,
    FindData,
    ReadData,
    ReadCrc,
    SectorGap,
    SectorSync,
    SectorMark,
    SectorData,
    SectorCrc,
    SectorTail,
    PrimeTrack,
    WaitIndex,
    RawRead,
    RawWrite,
    RawCrcLow,
}

pod_enum!(TrackPhase: u8 {
    Inactive = 1, FindId = 2, Id = 3, FindData = 4, ReadData = 5, ReadCrc = 6,
    SectorGap = 7, SectorSync = 8, SectorMark = 9, SectorData = 10, SectorCrc = 11,
    SectorTail = 12, PrimeTrack = 13, WaitIndex = 14, RawRead = 15, RawWrite = 16,
    RawCrcLow = 17
});

impl TrackPhase {
    pub(super) const fn awaiting_index(self) -> bool {
        matches!(self, Self::WaitIndex)
    }

    const fn writing(self) -> bool {
        matches!(
            self,
            Self::SectorSync
                | Self::SectorMark
                | Self::SectorData
                | Self::SectorCrc
                | Self::SectorTail
                | Self::RawWrite
                | Self::RawCrcLow
        )
    }

    const fn raw(self) -> bool {
        matches!(self, Self::RawRead | Self::RawWrite | Self::RawCrcLow)
    }

    const fn searching(self) -> bool {
        matches!(self, Self::FindId | Self::Id | Self::FindData)
    }

    const fn cell(self) -> bool {
        !matches!(self, Self::Inactive | Self::WaitIndex | Self::PrimeTrack)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Media {
    pub(super) stage: TrackPhase,
    pub(super) mfm: bool,
    cursor: u16,
    length: u16,
    crc: u16,
    id: [u8; 4],
    sync: u8,
    pub(super) indices: u8,
    closing_index: bool,
}

pod_struct!(Media {
    1 => stage: TrackPhase,
    2 => mfm: bool,
    3 => cursor: u16,
    4 => length: u16,
    5 => crc: u16,
    6 => id: [u8; 4],
    7 => sync: u8,
    8 => indices: u8,
    9 => closing_index: bool,
});

impl Media {
    pub(super) const IDLE: Self = Self {
        stage: TrackPhase::Inactive,
        mfm: false,
        cursor: 0,
        length: 0,
        crc: CRC_INITIAL,
        id: [0; 4],
        sync: 0,
        indices: 0,
        closing_index: false,
    };

    pub(super) fn inactive(self) -> bool {
        self == Self {
            mfm: self.mfm,
            ..Self::IDLE
        }
    }

    pub(super) fn valid(self, chip: &Mb8877, command: Command) -> bool {
        let verify = chip.phase == Phase::Verify;
        let address = command == Command::ReadAddress;
        let read = command == Command::ReadSector;
        let write = command == Command::WriteSector;
        let write_track = command == Command::WriteTrack;
        let index_limit = chip.index_limit();
        if self.sync > 3
            || (self.sync != 0
                && (!self.mfm || !matches!(self.stage, TrackPhase::FindId | TrackPhase::FindData)))
            || self.indices > index_limit
            || (self.stage == TrackPhase::FindId && self.indices == index_limit)
            || (!self.stage.searching() && self.indices != 0)
            || (self.closing_index && (!self.stage.raw() || !chip.cell_due()))
            || (verify && chip.result & !CRC_ERROR != 0)
            || !matches!(self.length, 0 | 128 | 256 | 512 | 1024)
        {
            return false;
        }
        if self.stage.cell() && chip.remaining > self.period() {
            return false;
        }
        let has_length = self.length != 0;
        match self.stage {
            TrackPhase::Inactive => false,
            TrackPhase::FindId => {
                (verify || address || read || write) && self.length == 0 && self.cursor == 0
            }
            TrackPhase::Id => {
                (verify || address || read || write)
                    && self.length == 0
                    && self.cursor < ADDRESS_BYTES
            }
            TrackPhase::FindData => read && has_length && self.cursor < self.mark_window(),
            TrackPhase::ReadData => read && self.cursor < self.length,
            TrackPhase::ReadCrc => read && has_length && self.cursor < 2,
            TrackPhase::SectorGap => write && has_length && self.cursor < self.gap(),
            TrackPhase::SectorSync => write && has_length && self.cursor < self.sync_len(),
            TrackPhase::SectorMark | TrackPhase::SectorTail => {
                write && has_length && self.cursor == 0
            }
            TrackPhase::SectorData => write && self.cursor < self.length,
            TrackPhase::SectorCrc => write && has_length && self.cursor < 2,
            TrackPhase::PrimeTrack => {
                write_track
                    && self.length == 0
                    && self.cursor == 0
                    && (1..=3 * self.period()).contains(&chip.remaining)
            }
            TrackPhase::WaitIndex => {
                (write_track || command == Command::ReadTrack)
                    && self.length == 0
                    && self.cursor == 0
                    && chip.remaining == 0
                    && !chip.drq
            }
            TrackPhase::RawRead => {
                command == Command::ReadTrack && self.length == 0 && self.cursor == 0
            }
            TrackPhase::RawWrite | TrackPhase::RawCrcLow => {
                write_track && self.length == 0 && self.cursor == 0
            }
        }
    }

    const fn period(self) -> u32 {
        if self.mfm { 32 } else { 64 }
    }

    const fn gap(self) -> u16 {
        if self.mfm { 22 } else { 11 }
    }

    const fn sync_len(self) -> u16 {
        if self.mfm { 15 } else { 6 }
    }

    const fn mark_window(self) -> u16 {
        if self.mfm { 43 } else { 30 }
    }

    fn set_stage(&mut self, stage: TrackPhase) {
        self.stage = stage;
        self.cursor = 0;
        self.sync = 0;
    }

    fn mark(&mut self, byte: TrackByte) -> bool {
        if !self.mfm {
            return byte.missing_clock;
        }
        if byte.missing_clock && byte.value == MFM_SYNC {
            self.sync = self.sync.saturating_add(1).min(3);
            return false;
        }
        let mark = self.sync == 3 && !byte.missing_clock;
        self.sync = 0;
        mark
    }

    fn mark_crc(&mut self, value: u8) {
        self.crc = crc_byte(if self.mfm { MFM_PRIMER } else { CRC_INITIAL }, value);
    }
}

impl Mb8877 {
    pub(super) fn valid_transfer_status(&self, command: Command) -> bool {
        let mask = match (self.status_layout, command) {
            (StatusLayout::Motion, _) => SEEK_ERROR_OR_RNF | CRC_ERROR,
            (StatusLayout::Transfer, Command::WriteSector | Command::ForceInterrupt) => {
                SEEK_ERROR_OR_RNF | CRC_ERROR | TYPE_OR_FAULT | LOST_DATA | PROTECTED
            }
            (StatusLayout::Transfer, Command::WriteTrack) => TYPE_OR_FAULT | LOST_DATA | PROTECTED,
            (StatusLayout::Transfer, Command::ReadSector) => {
                SEEK_ERROR_OR_RNF | CRC_ERROR | TYPE_OR_FAULT | LOST_DATA
            }
            (StatusLayout::Transfer, Command::ReadAddress) => {
                SEEK_ERROR_OR_RNF | CRC_ERROR | LOST_DATA
            }
            (StatusLayout::Transfer, Command::ReadTrack) => LOST_DATA,
            (
                StatusLayout::Transfer,
                Command::Restore
                | Command::Seek
                | Command::Step
                | Command::StepIn
                | Command::StepOut,
            ) => return false,
        };
        let write = matches!(command, Command::WriteTrack | Command::WriteSector);
        self.result & !mask == 0 && (!write || self.phase != Phase::Idle || !self.drq)
    }

    /// Clocks per media byte cell, using the density sampled for an active command.
    #[must_use]
    pub const fn byte_clocks(&self) -> u32 {
        if matches!(self.phase, Phase::Idle) {
            if self.inputs.double_density { 32 } else { 64 }
        } else {
            self.media.period()
        }
    }

    /// The controller is waiting for the board to supply a track byte cell.
    #[must_use]
    pub const fn cell_due(&self) -> bool {
        self.media.stage.cell() && self.remaining == 0
    }

    /// Whether a track write has opened the write gate.
    #[must_use]
    pub const fn write_gate(&self) -> bool {
        self.media.stage.writing()
    }

    /// Exchange one track cell at a deadline reported by [`Self::cell_due`].
    ///
    /// Apply coincident index and drive levels first with [`Self::set_inputs`].
    /// The board supplies the decoded byte, or `None` if no byte was decoded.
    /// A returned byte replaces this cell on the medium. Early calls have
    /// no effect. A track command schedules its first cell one byte after
    /// the starting index edge. If the closing index coincides with a due
    /// cell, this exchange finishes the revolution before INTRQ is asserted.
    pub fn track_cell(&mut self, input: Option<TrackByte>) -> Option<TrackByte> {
        if !self.cell_due() {
            return None;
        }
        if self.write_gate() && self.inputs.write_fault {
            self.write_failed();
            return None;
        }
        self.remaining = self.media.period();
        let output = match self.media.stage {
            TrackPhase::FindId | TrackPhase::FindData => {
                self.find_mark(input);
                None
            }
            TrackPhase::Id => {
                self.read_id(input);
                None
            }
            TrackPhase::ReadData | TrackPhase::ReadCrc => {
                self.read_sector_cell(input);
                None
            }
            TrackPhase::SectorGap => {
                self.advance_gap();
                None
            }
            TrackPhase::SectorSync
            | TrackPhase::SectorMark
            | TrackPhase::SectorData
            | TrackPhase::SectorCrc
            | TrackPhase::SectorTail => Some(self.write_sector_cell()),
            TrackPhase::RawRead => {
                if let Some(byte) = input {
                    self.read_byte(byte.value);
                } else {
                    self.result |= LOST_DATA;
                }
                None
            }
            TrackPhase::RawWrite | TrackPhase::RawCrcLow => Some(self.write_raw_cell()),
            TrackPhase::Inactive | TrackPhase::PrimeTrack | TrackPhase::WaitIndex => None,
        };
        if self.media.closing_index {
            self.finish_raw();
        }
        output
    }

    pub(super) fn start_transfer(&mut self) {
        self.status_layout = StatusLayout::Transfer;
        if !self.inputs.ready {
            self.finish();
            return;
        }
        self.head_load = true;
        if self.command & HEAD_DELAY == 0 {
            self.wait_for_head();
        } else {
            self.phase = Phase::Settle;
            self.remaining = VERIFY_SETTLE_CLOCKS;
        }
    }

    pub(super) fn wait_for_head(&mut self) {
        if self.inputs.head_engaged {
            self.start_track_io();
        } else {
            self.phase = Phase::WaitHead;
        }
    }

    pub(super) fn start_track_io(&mut self) {
        if self.status_layout == StatusLayout::Motion {
            self.phase = Phase::Verify;
            self.media.set_stage(TrackPhase::FindId);
            self.remaining = self.media.period();
            return;
        }

        let command = Command::decode(self.command);
        if matches!(command, Command::WriteSector | Command::WriteTrack)
            && self.inputs.write_protect
        {
            self.result |= PROTECTED;
            self.finish();
            return;
        }

        self.phase = Phase::Transfer;
        match command {
            Command::WriteTrack => {
                self.drq = true;
                self.media.set_stage(TrackPhase::PrimeTrack);
                self.remaining = 3 * self.media.period();
            }
            Command::ReadTrack => {
                self.media.set_stage(TrackPhase::WaitIndex);
                self.remaining = 0;
            }
            Command::ReadSector | Command::WriteSector | Command::ReadAddress => {
                self.media.set_stage(TrackPhase::FindId);
                self.remaining = self.media.period();
            }
            Command::Restore
            | Command::Seek
            | Command::Step
            | Command::StepIn
            | Command::StepOut
            | Command::ForceInterrupt => {}
        }
    }

    pub(super) fn complete_track_prime(&mut self) {
        if self.drq {
            self.abort_lost_data();
        } else {
            self.media.set_stage(TrackPhase::WaitIndex);
        }
    }

    pub(super) fn media_index(&mut self) {
        match self.media.stage {
            TrackPhase::WaitIndex => {
                let stage = if Command::decode(self.command) == Command::WriteTrack {
                    TrackPhase::RawWrite
                } else {
                    TrackPhase::RawRead
                };
                self.media.set_stage(stage);
                self.remaining = self.media.period();
            }
            TrackPhase::RawRead | TrackPhase::RawWrite | TrackPhase::RawCrcLow => {
                if self.cell_due() {
                    self.media.closing_index = true;
                } else {
                    self.finish_raw();
                }
            }
            TrackPhase::FindId | TrackPhase::Id | TrackPhase::FindData => {
                let limit = self.index_limit();
                self.media.indices = self.media.indices.saturating_add(1).min(limit);
                if self.media.stage == TrackPhase::FindId && self.media.indices == limit {
                    self.find_next_id();
                }
            }
            TrackPhase::Inactive
            | TrackPhase::ReadData
            | TrackPhase::ReadCrc
            | TrackPhase::SectorGap
            | TrackPhase::SectorSync
            | TrackPhase::SectorMark
            | TrackPhase::SectorData
            | TrackPhase::SectorCrc
            | TrackPhase::SectorTail
            | TrackPhase::PrimeTrack => {}
        }
    }

    fn finish_raw(&mut self) {
        if self.write_gate() {
            self.drq = false;
        }
        self.finish();
    }

    fn index_limit(&self) -> u8 {
        if self.verifying() {
            VERIFY_INDEX_LIMIT
        } else if Command::decode(self.command) == Command::ReadAddress {
            ADDRESS_INDEX_LIMIT
        } else {
            SECTOR_INDEX_LIMIT
        }
    }

    fn find_next_id(&mut self) {
        if self.media.indices >= self.index_limit() {
            self.result |= SEEK_ERROR_OR_RNF;
            self.finish();
        } else {
            self.media.length = 0;
            self.media.set_stage(TrackPhase::FindId);
        }
    }

    pub(super) fn write_failed(&mut self) {
        self.result |= TYPE_OR_FAULT;
        self.drq = false;
        self.finish();
    }

    fn abort_lost_data(&mut self) {
        self.result |= LOST_DATA;
        self.drq = false;
        self.finish();
    }

    fn find_mark(&mut self, input: Option<TrackByte>) {
        if let Some(byte) = input {
            if self.media.mark(byte) {
                if byte.value == ID_MARK {
                    if self.media.stage == TrackPhase::FindData
                        && self.media.indices >= self.index_limit()
                    {
                        self.find_next_id();
                        return;
                    }
                    self.media.length = 0;
                    self.media.set_stage(TrackPhase::Id);
                    self.media.mark_crc(ID_MARK);
                    return;
                }
                if self.media.stage == TrackPhase::FindData
                    && matches!(byte.value, DATA_MARK | DELETED_DATA_MARK)
                {
                    self.result &= !TYPE_OR_FAULT;
                    if byte.value == DELETED_DATA_MARK {
                        self.result |= TYPE_OR_FAULT;
                    }
                    self.media.indices = 0;
                    self.media.set_stage(TrackPhase::ReadData);
                    self.media.mark_crc(byte.value);
                    return;
                }
            }
        } else {
            self.media.sync = 0;
        }
        if self.media.stage == TrackPhase::FindData {
            self.media.cursor += 1;
            if self.media.cursor == self.media.mark_window() {
                self.find_next_id();
            }
        }
    }

    fn read_id(&mut self, input: Option<TrackByte>) {
        let Some(byte) = input else {
            self.find_next_id();
            return;
        };
        let address =
            self.phase == Phase::Transfer && Command::decode(self.command) == Command::ReadAddress;
        if self.media.cursor < ID_BYTES {
            self.media.id[usize::from(self.media.cursor)] = byte.value;
        }
        self.media.crc = crc_byte(self.media.crc, byte.value);
        if address {
            self.read_byte(byte.value);
        }
        self.media.cursor += 1;
        if self.media.cursor == ADDRESS_BYTES {
            self.finish_id(address);
        }
    }

    fn finish_id(&mut self, address: bool) {
        let [track, side, sector, length] = self.media.id;
        let good_crc = self.media.crc == 0;
        if address {
            self.sector = track;
            self.set_crc_status(good_crc);
            self.finish();
            return;
        }

        if track != self.track {
            self.find_next_id();
            return;
        }
        if self.verifying() {
            self.set_crc_status(good_crc);
            if good_crc {
                self.finish();
            } else {
                self.find_next_id();
            }
            return;
        }

        let side_matches =
            self.command & COMPARE_SIDE == 0 || (side & 1 != 0) == (self.command & SIDE != 0);
        if sector != self.sector || !side_matches {
            self.find_next_id();
            return;
        }
        self.set_crc_status(good_crc);
        if !good_crc || length > 3 {
            self.find_next_id();
            return;
        }
        self.media.length = 128 << length;
        let stage = if Command::decode(self.command) == Command::WriteSector {
            self.media.indices = 0;
            TrackPhase::SectorGap
        } else {
            TrackPhase::FindData
        };
        self.media.set_stage(stage);
    }

    fn set_crc_status(&mut self, valid: bool) {
        self.result &= !CRC_ERROR;
        if !valid {
            self.result |= CRC_ERROR;
        }
    }

    fn read_byte(&mut self, value: u8) {
        if self.drq {
            self.result |= LOST_DATA;
        }
        self.data = value;
        self.drq = true;
    }

    fn read_sector_cell(&mut self, input: Option<TrackByte>) {
        let value = input.map_or(0, |byte| byte.value);
        self.media.crc = crc_byte(self.media.crc, value);
        if input.is_none() {
            self.result |= LOST_DATA;
        }
        self.media.cursor += 1;
        if self.media.stage == TrackPhase::ReadData {
            self.read_byte(value);
            if self.media.cursor == self.media.length {
                self.media.set_stage(TrackPhase::ReadCrc);
            }
        } else if self.media.cursor == 2 {
            let good_crc = self.media.crc == 0;
            self.set_crc_status(good_crc);
            if good_crc {
                self.finish_sector();
            } else {
                self.finish();
            }
        } else if self.drq {
            self.result |= LOST_DATA;
        }
    }

    fn finish_sector(&mut self) {
        if self.command & MULTIPLE == 0 {
            self.finish();
        } else {
            self.sector = self.sector.wrapping_add(1);
            self.media.indices = 0;
            if Command::decode(self.command) == Command::WriteSector && self.inputs.write_protect {
                self.result |= PROTECTED;
                self.finish();
            } else {
                self.find_next_id();
            }
        }
    }

    fn advance_gap(&mut self) {
        self.media.cursor += 1;
        if self.media.cursor == 2 {
            self.drq = true;
        }
        if self.media.cursor == 10 && self.drq {
            self.abort_lost_data();
        } else if self.media.cursor == self.media.gap() {
            self.media.set_stage(TrackPhase::SectorSync);
            if self.inputs.write_fault {
                self.write_failed();
            }
        }
    }

    fn write_sector_cell(&mut self) -> TrackByte {
        match self.media.stage {
            TrackPhase::SectorSync => {
                let byte = if self.media.mfm && self.media.cursor >= 12 {
                    TrackByte::marked(MFM_SYNC)
                } else {
                    TrackByte::plain(0)
                };
                self.media.cursor += 1;
                if self.media.cursor == self.media.sync_len() {
                    self.media.set_stage(TrackPhase::SectorMark);
                }
                byte
            }
            TrackPhase::SectorMark => {
                let mark = if self.command & DELETED_MARK != 0 {
                    DELETED_DATA_MARK
                } else {
                    DATA_MARK
                };
                self.media.mark_crc(mark);
                self.media.set_stage(TrackPhase::SectorData);
                if self.media.mfm {
                    TrackByte::plain(mark)
                } else {
                    TrackByte::marked(mark)
                }
            }
            TrackPhase::SectorData => {
                let byte = self.write_byte();
                self.media.crc = crc_byte(self.media.crc, byte);
                self.media.cursor += 1;
                if self.media.cursor == self.media.length {
                    self.drq = false;
                    self.media.set_stage(TrackPhase::SectorCrc);
                } else {
                    self.drq = true;
                }
                TrackByte::plain(byte)
            }
            TrackPhase::SectorCrc => {
                let [high, low] = self.media.crc.to_be_bytes();
                if self.media.cursor == 0 {
                    self.media.cursor = 1;
                    TrackByte::plain(high)
                } else {
                    self.media.set_stage(TrackPhase::SectorTail);
                    TrackByte::plain(low)
                }
            }
            TrackPhase::SectorTail => {
                self.finish_sector();
                TrackByte::plain(0xff)
            }
            TrackPhase::Inactive
            | TrackPhase::FindId
            | TrackPhase::Id
            | TrackPhase::FindData
            | TrackPhase::ReadData
            | TrackPhase::ReadCrc
            | TrackPhase::SectorGap
            | TrackPhase::PrimeTrack
            | TrackPhase::WaitIndex
            | TrackPhase::RawRead
            | TrackPhase::RawWrite
            | TrackPhase::RawCrcLow => unreachable!(),
        }
    }

    fn write_byte(&mut self) -> u8 {
        if self.drq {
            self.result |= LOST_DATA;
            0
        } else {
            self.data
        }
    }

    fn write_raw_cell(&mut self) -> TrackByte {
        if self.media.stage == TrackPhase::RawCrcLow {
            self.media.set_stage(TrackPhase::RawWrite);
            self.drq = true;
            return TrackByte::plain(self.media.crc.to_be_bytes()[1]);
        }
        let value = self.write_byte();
        if value == 0xf7 {
            self.media.set_stage(TrackPhase::RawCrcLow);
            return TrackByte::plain(self.media.crc.to_be_bytes()[0]);
        }

        self.drq = true;
        match (self.media.mfm, value) {
            (true, 0xf5) => {
                self.media.crc = MFM_PRIMER;
                TrackByte::marked(MFM_SYNC)
            }
            (true, 0xf6) => {
                self.media.crc = crc_byte(self.media.crc, MFM_INDEX_SYNC);
                TrackByte::marked(MFM_INDEX_SYNC)
            }
            (false, ID_MARK | 0xf8..=0xfb) => {
                self.media.mark_crc(value);
                TrackByte::marked(value)
            }
            (false, INDEX_MARK) => TrackByte::marked(value),
            (_, value) => {
                self.media.crc = crc_byte(self.media.crc, value);
                TrackByte::plain(value)
            }
        }
    }
}

const fn crc_byte(crc: u16, byte: u8) -> u16 {
    let mut crc = crc ^ ((byte as u16) << 8);
    let mut bit = 0;
    while bit < 8 {
        crc = if crc & 0x8000 != 0 {
            (crc << 1) ^ CRC_POLYNOMIAL
        } else {
            crc << 1
        };
        bit += 1;
    }
    crc
}
