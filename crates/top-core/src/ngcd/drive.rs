// SPDX-License-Identifier: MPL-2.0
//! CD transport and BIOS serial interface (S-NGCD-CD §§1, 3, 5).
use super::{
    Board, Grid,
    options::{CdzBootRecord, PROTECTION_HACK, ProtectionMode, ProtectionRules},
};
use crate::{
    CdMedia, CdTrack, EvidenceHasher, Frame, FrameSource, IndexEvidence, MainChannelEvidence,
    MediaFault, SectorEvidence, SectorKind, SubcodeEvidence, iso9660,
    profile::{Hooks, Stage},
    q_position_index,
};
use sha2::{Digest, Sha256};
use top_bus::{NgcdProtectionLayer, NgcdProtectionReason};
use top_state::pod_enum;
use top_state::pod_struct;

#[derive(Clone, Copy)]
pub(super) struct Link {
    command: [u8; 10],
    response: [u8; 10],
    send: u8,
    receive: u8,
    clock_high: bool,
}

pod_struct!(Link {
    1 => command: [u8; 10], 2 => response: [u8; 10],
    3 => send: u8 => 0..10, 4 => receive: u8 => 0..10, 5 => clock_high: bool,
});

impl Link {
    pub(super) const fn new() -> Self {
        Self {
            command: [0; 10],
            response: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0xa],
            send: 0,
            receive: 9,
            clock_high: true,
        }
    }

    pub(super) fn reset_pointers(&mut self) {
        self.send = 0;
        self.receive = 9;
        self.clock_high = true;
    }

    pub(super) fn read(self) -> u8 {
        self.response[usize::from(self.receive)] | (u8::from(self.clock_high) << 4)
    }

    pub(super) fn write(&mut self, data: u8) {
        self.command[usize::from(self.send)] = data & 0x0f;
    }

    pub(super) fn control(&mut self, data: u8) {
        match data {
            1 => {
                self.send = (self.send + 1) % 10;
            }
            2 => {
                self.receive = (self.receive + 1) % 10;
                self.clock_high = false;
            }
            3 => self.clock_high = true,
            _ => {}
        }
    }

    pub(super) fn completed(&self) -> Option<[u8; 10]> {
        (self.send == 0).then_some(self.command)
    }

    pub(super) fn valid(self) -> bool {
        self.command
            .into_iter()
            .chain(self.response)
            .all(|n| n < 16)
            && checksum(&self.response) == self.response[9]
    }
}

fn checksum(packet: &[u8; 10]) -> u8 {
    !packet[..9].iter().fold(5, |sum, nibble| sum + nibble) & 0x0f
}

const PROGRAM: u32 = 150;
const FRAMES_PER_SECOND: u32 = 75;
pub(super) const PAIRS: u16 = 588;

/// A validated immutable timeline for the NGCD drive.
#[derive(Clone)]
pub struct Disc {
    media: CdMedia,
    identity: [u8; 32],
    evidence_digest: [u8; 32],
    data_user_sha256: Option<[u8; 32]>,
    data_raw_sha1: Option<[u8; 20]>,
}

/// A layout outside the NGCD disc contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscAdmissionError {
    MissingTrackOne,
    ProgramOrigin { absolute: u32 },
    Unbacked,
    DataAfterTrackOne,
}

impl core::fmt::Display for DiscAdmissionError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::MissingTrackOne => f.write_str("NGCD disc has no track one"),
            Self::ProgramOrigin { absolute } => {
                write!(
                    f,
                    "NGCD track one INDEX 01 must be at absolute frame {PROGRAM}, got {absolute}"
                )
            }
            Self::Unbacked => f.write_str("NGCD disc has no readable program area"),
            Self::DataAfterTrackOne => f.write_str("NGCD permits Mode 1 data only on track one"),
        }
    }
}

impl Disc {
    /// Admit an audio-only disc or one Mode 1 track followed by audio.
    /// The provider must supply normalized, little-endian stereo audio.
    ///
    /// # Errors
    /// Rejects a missing program area, an unnormalized track one INDEX 01,
    /// or data tracks after track one. INDEX 01 is the drive's logical sector zero.
    pub fn new(media: CdMedia) -> Result<Self, DiscAdmissionError> {
        let first = media
            .tracks()
            .first()
            .ok_or(DiscAdmissionError::MissingTrackOne)?;
        if first.index_one != PROGRAM {
            return Err(DiscAdmissionError::ProgramOrigin {
                absolute: first.index_one,
            });
        }
        if !media.contains_frame(PROGRAM) {
            return Err(DiscAdmissionError::Unbacked);
        }
        if media.tracks().iter().skip(1).any(|t| t.data) {
            return Err(DiscAdmissionError::DataAfterTrackOne);
        }
        let (evidence_digest, data_user_sha256) = if let Some(ev) = media.evidence() {
            (ev.evidence_digest(), ev.data_track_user_sha256())
        } else {
            let mut ev_hasher = EvidenceHasher::new(media.lead_out());
            let mut data_hasher = first.data.then(Sha256::new);
            let data_end = media
                .tracks()
                .get(1)
                .map_or(media.lead_out(), |next| next.start);
            let mut sector = Frame::default();
            for frame in 0..media.lead_out() {
                let track_idx = media.tracks().partition_point(|t| t.start <= frame);
                let track = &media.tracks()[track_idx - 1];
                let in_gap = frame < track.index_one;
                ev_hasher.push(SectorEvidence {
                    main: if in_gap {
                        MainChannelEvidence::VirtualGap
                    } else {
                        MainChannelEvidence::Unknown
                    },
                    subcode: SubcodeEvidence::Synthesized,
                    index: IndexEvidence::Synthesized(u8::from(!in_gap)),
                });
                if let Some(hasher) = data_hasher.as_mut()
                    && frame >= PROGRAM
                    && frame < data_end
                    && media.read_normalized(frame, &mut sector).is_ok()
                {
                    hasher.update(&sector.raw[16..2064]);
                }
            }
            (ev_hasher.finish(), data_hasher.map(|h| h.finalize().into()))
        };
        let mut hash = Sha256::new();
        hash.update(b"NGCD normalized drive view v2");
        hash.update(media.identity());
        hash.update(media.media_digest());
        hash.update(evidence_digest);
        hash.update(media.lead_out().to_le_bytes());
        for track in media.tracks() {
            hash.update(track.start.to_le_bytes());
            hash.update(track.index_one.to_le_bytes());
            hash.update([u8::from(track.data)]);
        }
        let data_raw_sha1 = media.evidence().and_then(|ev| ev.data_track_raw_sha1());
        Ok(Self {
            media,
            identity: hash.finalize().into(),
            evidence_digest,
            data_user_sha256,
            data_raw_sha1,
        })
    }

    #[must_use]
    pub const fn identity(&self) -> [u8; 32] {
        self.identity
    }

    #[must_use]
    pub const fn evidence_digest(&self) -> [u8; 32] {
        self.evidence_digest
    }

    /// SHA-256 of track 1's 2,048 user bytes from INDEX 01 through its last
    /// program sector in ascending LBA order (`None` for audio-only discs).
    #[must_use]
    pub const fn data_track_user_sha256(&self) -> Option<[u8; 32]> {
        self.data_user_sha256
    }

    /// Redump SHA-1 over track 1's original 2,352-byte program sectors.
    #[must_use]
    pub const fn data_track_raw_sha1(&self) -> Option<[u8; 20]> {
        self.data_raw_sha1
    }

    /// Hash the first full Mode 1 payload of the ISO root CPY.TXT.
    pub(super) fn cpy_record(&self) -> Option<CdzBootRecord> {
        let tracks = self.media.tracks();
        if !tracks[0].data {
            return None;
        }
        let end = tracks
            .get(1)
            .map_or(self.media.lead_out(), |next| next.start);
        let mut read = |lba| {
            let mut sector = Frame::default();
            self.read(PROGRAM + lba, &mut sector).map_err(|_| ())?;
            if sector.kind != SectorKind::Mode1 {
                return Err(());
            }
            Ok(sector.raw[16..2064].try_into().unwrap())
        };
        let mut track = iso9660::DataTrack::new(end.checked_sub(PROGRAM)?, &mut read);
        let volume = iso9660::primary_volume(&mut track).ok()??;
        let mut lba = None;
        let mut ambiguous = false;
        volume
            .visit_root_files(&mut track, |name, extent| {
                if extent.bytes != 0 && name.eq_ignore_ascii_case(b"CPY.TXT") {
                    ambiguous |= lba
                        .replace(extent.start)
                        .is_some_and(|lba| lba != extent.start);
                }
            })
            .ok()?;
        if ambiguous {
            return None;
        }
        let lba = lba?;
        let sha256 = Sha256::digest(track.block(lba).ok()?).into();
        Some(CdzBootRecord { lba, sha256 })
    }

    /// Inspect the NGCD evidence view for one absolute frame (`0..lead_out`).
    ///
    /// # Errors
    /// Reports host I/O, CRC, or bounds faults without inventing bytes.
    pub fn sector_evidence(&self, frame: u32) -> Result<SectorEvidence, MediaFault> {
        if let Some(ev) = self.media.evidence() {
            return ev.sector_evidence(frame);
        }
        let (_, track) = self.track(frame);
        let mut sector = Frame::default();
        self.read(frame, &mut sector)?;
        let mut q = [0u8; 12];
        for (byte, symbols) in q.iter_mut().zip(sector.subcode.chunks_exact(8)) {
            for symbol in symbols {
                *byte = (*byte << 1) | ((symbol >> 6) & 1);
            }
        }
        let in_gap = frame < track.index_one;
        let index = q_position_index(&q).map_or_else(
            || IndexEvidence::Synthesized(u8::from(!in_gap)),
            IndexEvidence::Synthesized,
        );
        Ok(SectorEvidence {
            main: if in_gap {
                MainChannelEvidence::VirtualGap
            } else {
                MainChannelEvidence::Unknown
            },
            subcode: SubcodeEvidence::Synthesized,
            index,
        })
    }

    pub(super) fn tracks(&self) -> &[CdTrack] {
        self.media.tracks()
    }

    pub(super) const fn end(&self) -> u32 {
        self.media.lead_out()
    }

    fn track(&self, frame: u32) -> (u8, &CdTrack) {
        let n = self.tracks().partition_point(|t| t.start <= frame);
        (u8::try_from(n).unwrap(), &self.tracks()[n - 1])
    }

    pub(super) fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        self.media.read_normalized(frame, out)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Status {
    Idle = 0,
    Playing = 1,
    Paused = 4,
    Toc = 9,
    End = 12,
}

pod_enum!(Status: u8 { Idle = 0, Playing = 1, Paused = 4, Toc = 9, End = 12 });

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Stream {
    None,
    Data,
    Audio,
}

pod_enum!(Stream: u8 { None = 0, Data = 1, Audio = 2 });

#[derive(Clone, Copy)]
pub(super) struct Drive {
    pub(super) link: Link,
    pub(super) inserted: Option<u8>,
    pub(super) last_service: u64,
    status: Status,
    stream: Stream,
    head: u32,
    audio_frame: u32,
    audio_pair: u16,
    pub(super) last_data: u64,
    pub(super) recognition_probed: bool,
}

pod_struct!(Drive {
    1 => link: Link, 2 => inserted: Option<u8>, 3 => last_service: u64,
    4 => status: Status, 5 => stream: Stream, 6 => head: u32,
    7 => audio_frame: u32, 8 => audio_pair: u16 => 0..588,
    9 => last_data: u64, 10 => recognition_probed: bool,
});

/// Previous (v2 File) Drive layout without `last_data` and `recognition_probed`.
#[derive(Clone, Copy)]
pub(super) struct V2Drive {
    link: Link,
    inserted: Option<u8>,
    last_service: u64,
    status: Status,
    stream: Stream,
    head: u32,
    audio_frame: u32,
    audio_pair: u16,
}

pod_struct!(V2Drive {
    1 => link: Link, 2 => inserted: Option<u8>, 3 => last_service: u64,
    4 => status: Status, 5 => stream: Stream, 6 => head: u32,
    7 => audio_frame: u32, 8 => audio_pair: u16 => 0..588,
});

impl V2Drive {
    pub(super) const fn seed(current: &Drive) -> Self {
        Self {
            link: current.link,
            inserted: current.inserted,
            last_service: current.last_service,
            status: current.status,
            stream: current.stream,
            head: current.head,
            audio_frame: current.audio_frame,
            audio_pair: current.audio_pair,
        }
    }

    pub(super) const fn upgrade(self) -> Drive {
        Drive {
            link: self.link,
            inserted: self.inserted,
            last_service: self.last_service,
            status: self.status,
            stream: self.stream,
            head: self.head,
            audio_frame: self.audio_frame,
            audio_pair: self.audio_pair,
            last_data: self.last_service,
            recognition_probed: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ReportContext<'a> {
    pub(super) board: Board,
    pub(super) system_sha256: [u8; 32],
    pub(super) protection: ProtectionMode,
    pub(super) rules: &'a ProtectionRules,
}

#[derive(Clone, Copy)]
pub(super) enum DriveReportEvent {
    Substitution {
        reason: NgcdProtectionReason,
        lba: u32,
        request: u8,
    },
    EvidenceUnavailable {
        layer: NgcdProtectionLayer,
        lba: u32,
        query: u8,
    },
}

impl Drive {
    pub(super) const fn new(at: u64) -> Self {
        Self {
            link: Link::new(),
            inserted: None,
            last_service: at,
            status: Status::Idle,
            stream: Stream::None,
            head: PROGRAM,
            audio_frame: PROGRAM,
            audio_pair: 0,
            last_data: at,
            recognition_probed: false,
        }
    }

    pub(super) fn stop(&mut self) {
        self.status = Status::Idle;
        self.stream = Stream::None;
    }

    pub(super) fn reset_position(&mut self) {
        self.stop();
        self.head = PROGRAM;
        self.audio_frame = PROGRAM;
        self.audio_pair = 0;
        self.recognition_probed = false;
    }

    pub(super) fn period(&self, board: Board) -> u64 {
        match (self.status, self.stream) {
            (Status::Playing, Stream::Data) if board == Board::Cdz => Grid::CDZ_DATA_SECTOR,
            (Status::Playing, Stream::Data | Stream::Audio) => Grid::DATA_SECTOR,
            _ => Grid::IDLE_COMM,
        }
    }

    pub(super) const fn is_data_playing(&self) -> bool {
        matches!((self.status, self.stream), (Status::Playing, Stream::Data))
    }

    pub(super) const fn is_audio_playing(&self) -> bool {
        matches!((self.status, self.stream), (Status::Playing, Stream::Audio))
    }

    pub(super) fn data_frame(&self) -> Option<u32> {
        self.is_data_playing().then_some(self.head)
    }

    pub(super) fn audio_cursor(&self) -> Option<(u32, u16)> {
        self.is_audio_playing()
            .then_some((self.audio_frame, self.audio_pair))
    }

    pub(super) fn data_step(&mut self, disc: &Disc) {
        if self.is_data_playing() {
            self.head = (self.head + 1).min(disc.end());
            if self.head == disc.end() {
                self.status = Status::End;
            } else if !disc.track(self.head).1.data {
                self.stream = Stream::Audio;
                self.restart_audio();
            }
        }
    }

    pub(super) fn audio_comm_step(&mut self, disc: &Disc) {
        if self.is_audio_playing() {
            let limit = disc.end().saturating_sub(1);
            self.head = (self.head + 1).min(limit);
        }
    }

    pub(super) fn advance_audio(&mut self, disc: &Disc) {
        self.audio_pair += 1;
        if self.audio_pair == PAIRS {
            self.audio_frame = (self.audio_frame + 1).min(disc.end());
            self.audio_pair = 0;
        }
    }

    pub(super) fn audio_end(&mut self) {
        self.head = self.audio_frame;
        self.status = Status::End;
    }

    pub(super) fn valid(&self, open: bool) -> bool {
        self.link.valid()
            && (PROGRAM..450_000).contains(&self.head)
            && (PROGRAM..450_000).contains(&self.audio_frame)
            && (!open && self.inserted.is_some() || self.status == Status::Idle)
    }

    pub(super) fn valid_media(&self, discs: &[Disc], muted_read: bool) -> bool {
        let Some(id) = self.inserted else {
            return !muted_read;
        };
        discs.get(usize::from(id)).is_some_and(|disc| {
            (!muted_read || (self.stream == Stream::Audio && !disc.tracks()[0].data))
                && self.head <= disc.end()
                && self.audio_frame <= disc.end()
                && (self.data_frame().is_none() || self.head < disc.end())
        })
    }

    fn restart_audio(&mut self) {
        self.audio_frame = self.head;
        self.audio_pair = 0;
    }

    /// Commit a command, returning whether the old CD-DA sample is withdrawn
    /// and any protection event raised by a `$20` report.
    pub(super) fn command(
        &mut self,
        disc: Option<&Disc>,
        cmd: [u8; 10],
        ctx: ReportContext<'_>,
    ) -> Result<(bool, Option<DriveReportEvent>), MediaFault> {
        let [first, second, _, selector, ..] = cmd;
        let mut reply = [0; 10];
        let mut silence = false;
        let mut status = None;
        let mut report_event = None;
        if checksum(&cmd) == cmd[9] {
            match (first, second, disc) {
                (0, 0, _) => reply = self.link.response,
                (1, 0, _) => {
                    self.stop();
                    silence = true;
                }
                (2, 0, disc) => {
                    report_event = self.report(&mut reply, &cmd, selector, disc, ctx)?;
                }
                (3 | 4 | 0xb, 0, Some(disc)) => {
                    let target = if first == 0xb {
                        bcd(&cmd[2..4])
                            .and_then(|n| n.checked_sub(1))
                            .and_then(|n| disc.tracks().get(n as usize))
                            .map(|t| t.index_one)
                    } else {
                        msf_decode(&cmd[2..8])
                            .filter(|&frame| (PROGRAM..disc.end()).contains(&frame))
                    };
                    if let Some(target) = target {
                        self.head = target;
                        silence = true;
                        if first == 4 {
                            self.status = Status::Paused;
                            self.stream = Stream::None;
                            status = Some(2);
                        } else {
                            self.play(disc, &mut reply);
                        }
                    }
                }
                (6, 0, Some(_)) => {
                    self.status = Status::Paused;
                    silence = true;
                }
                (7, 0, Some(disc)) if self.head < disc.end() => {
                    // The CDZ player resumes the retained LBA after recognition Stop.
                    if self.stream == Stream::None
                        && ctx.board == Board::Cdz
                        && matches!(self.status, Status::Idle | Status::Toc)
                        && !disc.tracks()[0].data
                    {
                        self.stream = Stream::Audio;
                    }
                    if self.stream != Stream::None {
                        self.status = Status::Playing;
                        self.restart_audio();
                        silence = true;
                    }
                }
                (8 | 9, 0, Some(disc)) => {
                    let target = if first == 8 {
                        self.head.saturating_add(FRAMES_PER_SECOND)
                    } else {
                        self.head.saturating_sub(FRAMES_PER_SECOND)
                    };
                    self.head = target.clamp(PROGRAM, disc.end() - 1);
                    self.status = if first == 8 && target >= disc.end() - 1 {
                        silence = true;
                        Status::End
                    } else {
                        Status::Playing
                    };
                    status = Some(3);
                }
                _ => {}
            }
        }
        reply[0] = status.unwrap_or(self.status as u8);
        reply[9] = checksum(&reply);
        self.link.response = reply;
        Ok((silence, report_event))
    }

    fn play(&mut self, disc: &Disc, reply: &mut [u8; 10]) {
        let (track, info) = disc.track(self.head);
        self.stream = if info.data {
            Stream::Data
        } else {
            Stream::Audio
        };
        self.status = Status::Playing;
        self.restart_audio();
        reply[1] = 2;
        reply[2..4].copy_from_slice(&digits(u32::from(track)));
    }

    #[allow(clippy::too_many_lines)]
    fn report(
        &mut self,
        reply: &mut [u8; 10],
        cmd: &[u8; 10],
        selector: u8,
        disc: Option<&Disc>,
        ctx: ReportContext<'_>,
    ) -> Result<Option<DriveReportEvent>, MediaFault> {
        if selector > 7 {
            return Ok(None);
        }
        reply[1] = selector;
        let Some(disc) = disc else {
            if selector == 4 {
                reply[3] = 1;
            }
            return Ok(None);
        };
        if self.status == Status::Idle {
            self.status = Status::Toc;
        }
        let (track, info) = disc.track(self.head);
        let extension = u8::from(info.data) * 4;
        let mut event = None;
        match selector {
            0 | 1 => {
                msf(&mut reply[2..8], self.head);
                reply[8] = extension;
            }
            2 => {
                reply[2..4].copy_from_slice(&digits(u32::from(track)));
                let index = if self.head < disc.end() {
                    let evidence = disc.sector_evidence(self.head)?;
                    if info.data {
                        let data_lba = self.head.saturating_sub(PROGRAM);
                        let has_real_index = matches!(
                            evidence.index,
                            IndexEvidence::SuppliedValidQ(_)
                                | IndexEvidence::AuthoredLayout(2..=99)
                        );
                        if has_real_index {
                            evidence.index.value()
                        } else if ctx
                            .rules
                            .match_position_index(disc, ctx.board, ctx.system_sha256, data_lba)
                            .is_some()
                        {
                            if ctx.protection.bypass_enabled() {
                                event = Some(DriveReportEvent::Substitution {
                                    reason: NgcdProtectionReason::PositionIndex,
                                    lba: data_lba,
                                    request: 0x22,
                                });
                                u8::try_from((1 + data_lba / 300).min(99)).unwrap()
                            } else {
                                event = Some(DriveReportEvent::EvidenceUnavailable {
                                    layer: NgcdProtectionLayer::SubcodeQ,
                                    lba: data_lba,
                                    query: 0x22,
                                });
                                evidence.index.value()
                            }
                        } else {
                            evidence.index.value()
                        }
                    } else {
                        evidence.index.value()
                    }
                } else {
                    1
                };
                reply[4..6].copy_from_slice(&digits(u32::from(index)));
                reply[8] = extension;
            }
            3 => msf(&mut reply[2..8], disc.end()),
            4 => {
                reply[3] = 1;
                reply[4..6].copy_from_slice(&digits(u32::try_from(disc.tracks().len()).unwrap()));
            }
            5 => {
                let info = bcd(&cmd[4..6])
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|n| disc.tracks().get(n as usize));
                if let Some(info) = info {
                    msf(&mut reply[2..8], info.index_one);
                    reply[6] |= u8::from(info.data) << 3;
                    reply[8] = cmd[5];
                }
            }
            6 => {
                if self.head >= disc.end() {
                    self.status = Status::End;
                }
                reply[8] = extension;
            }
            7 => {
                self.recognition_probed = true;
                if disc.tracks()[0].data {
                    if ctx.protection.bypass_enabled() {
                        let matched =
                            ctx.rules
                                .match_recognition(disc, ctx.board, ctx.system_sha256);
                        let payload = matched
                            .map(|rule| rule.payload_byte)
                            .or_else(|| (ctx.board == Board::Cdz).then_some(0x02));
                        if let Some(payload) = payload {
                            reply[2] = payload >> 4;
                            reply[3] = payload & 0x0f;
                            event = Some(DriveReportEvent::Substitution {
                                reason: NgcdProtectionReason::Recognition,
                                lba: 0,
                                request: 0x27,
                            });
                        }
                    } else if ctx.board == Board::Cdz {
                        event = Some(DriveReportEvent::EvidenceUnavailable {
                            layer: NgcdProtectionLayer::PhysicalRecognition,
                            lba: 0,
                            query: 0x27,
                        });
                    }
                }
            }
            _ => unreachable!(),
        }
        Ok(event)
    }
}

fn bcd(digits: &[u8]) -> Option<u32> {
    digits.iter().try_fold(0, |n, &digit| {
        (digit < 10).then_some(n * 10 + u32::from(digit))
    })
}

fn msf_decode(n: &[u8]) -> Option<u32> {
    let (minutes, seconds, frames) = (bcd(&n[..2])?, bcd(&n[2..4])?, bcd(&n[4..])?);
    (seconds < 60 && frames < 75).then_some((minutes * 60 + seconds) * FRAMES_PER_SECOND + frames)
}

fn digits(n: u32) -> [u8; 2] {
    [u8::try_from(n / 10).unwrap(), u8::try_from(n % 10).unwrap()]
}

fn msf(out: &mut [u8], frame: u32) {
    for (field, n) in out
        .chunks_exact_mut(2)
        .zip([frame / 4500, frame / 75 % 60, frame % 75])
    {
        field.copy_from_slice(&digits(n));
    }
}

impl crate::DiagnosticMachine for super::NgcdMachine {
    fn set_diagnostics(&mut self, enabled: bool) {
        self.diagnostics.enable(enabled);
    }

    fn suspend_diagnostics(&mut self, suspended: bool) {
        self.diagnostics.suspend(suspended);
    }

    fn drain_diagnostics(&mut self, sink: &mut dyn FnMut(crate::DiagnosticEvent)) -> u64 {
        self.note_drive();
        self.diagnostics.drain(sink)
    }

    fn diagnostic_drive(&self) -> Option<crate::DriveStatus> {
        use crate::DriveState;
        let drive = &self.controls.drive;
        let (state, disc) = if self.controls.open {
            (DriveState::TrayOpen, None)
        } else if let Some(id) = drive.inserted {
            let state = match drive.status {
                Status::Idle => DriveState::Stopped,
                Status::Playing => DriveState::Playing,
                Status::Paused => DriveState::Paused,
                Status::Toc => DriveState::Toc,
                Status::End => DriveState::End,
            };
            (state, Some(&self.config.discs[usize::from(id)]))
        } else {
            (DriveState::NoDisc, None)
        };
        let audio = drive.is_audio_playing();
        let frame = if audio { drive.audio_frame } else { drive.head };
        Some(crate::DriveStatus {
            drive: crate::Drive::NeoGeoCd,
            state,
            track: disc
                .filter(|d| (PROGRAM..d.end()).contains(&frame))
                .map(|d| d.track(frame).0),
            lba: crate::diagnostics::lba(frame),
            audio,
        })
    }
}

fn diagnostic_command(
    disc: Option<&Disc>,
    cmd: &[u8; 10],
    reply: Option<[u8; 10]>,
) -> crate::DiagnosticEvent {
    let op = cmd[0];
    let track = match op {
        0xb => bcd(&cmd[2..4]).and_then(|n| u8::try_from(n).ok()),
        2 if cmd[3] == 5 => bcd(&cmd[4..6]).and_then(|n| u8::try_from(n).ok()),
        _ => None,
    };
    let frame = match op {
        3 | 4 => msf_decode(&cmd[2..8]),
        0xb => track
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| disc?.tracks().get(usize::from(n)).map(|t| t.index_one)),
        _ => None,
    };
    let target = frame.filter(|f| disc.is_some_and(|d| (PROGRAM..d.end()).contains(f)));
    crate::DiagnosticEvent::DriveCommand {
        drive: crate::Drive::NeoGeoCd,
        op,
        query: (op == 2).then_some(cmd[3]),
        track: track.or_else(|| Some(disc?.track(target?).0)),
        lba: frame.map(crate::diagnostics::lba),
        valid_packet: cmd[1] == 0 && checksum(cmd) == cmd[9],
        invalid_target: matches!(op, 3 | 4 | 0xb) && target.is_none(),
        reply_status: reply.filter(|_| matches!(op, 0 | 2)).map(|r| [r[0], r[1]]),
    }
}

impl super::NgcdMachine {
    fn note_drive(&mut self) {
        use crate::DiagnosticMachine as _;
        if self.diagnostics.enabled() {
            let status = self.diagnostic_drive().expect("Neo Geo CD drive");
            self.diagnostics.drive_changed(status);
            self.diagnostics.changed(
                crate::diagnostics::Signal::Mute,
                crate::DiagnosticEvent::CddaMute {
                    drive: crate::Drive::NeoGeoCd,
                    muted: !status.audio || self.audio.muted_read,
                },
            );
        }
    }

    fn note_decoder_sector(
        diagnostics: &mut crate::diagnostics::Ring,
        decoder: &super::decoder::Decoder,
        frame: u32,
    ) {
        if diagnostics.enabled() {
            let drive = crate::Drive::NeoGeoCd;
            let lba = crate::diagnostics::lba(frame);
            diagnostics.push(crate::DiagnosticEvent::SectorRead { drive, lba });
            if let Some(no_sync) = decoder.diagnostic_error() {
                diagnostics.push(crate::DiagnosticEvent::DecoderError {
                    drive,
                    lba,
                    no_sync,
                });
            }
        }
    }

    fn rephase_drive(&mut self, old: u64, was_data: bool, at: u64) {
        let board = self.config.profile.board;
        let speed = self.config.options.speed;
        let c = &mut self.controls;
        let period = c.drive.period(board);
        if period != old {
            c.next_comm = super::later(c.drive.last_service, period);
        }
        let is_data = c.drive.is_data_playing();
        if is_data && !was_data {
            c.drive.last_data = if speed.flow_controlled() {
                at
            } else {
                c.drive.last_service
            };
            c.next_data = super::later(c.drive.last_data, c.publication_interval(board, speed));
        } else if !is_data {
            c.drive.last_data = c.drive.last_service;
            c.next_data = u64::MAX;
        }
    }

    pub(super) fn change_lid(&mut self, open: bool, at: u64) {
        let period = self.controls.drive.period(self.config.profile.board);
        let was_data = self.controls.drive.is_data_playing();
        self.controls.open = open;
        self.controls.drive.reset_position();
        self.audio.muted_read = false;
        self.rephase_drive(period, was_data, at);
        self.audio.set_cdda(at, [0; 2]);
        self.audio_sector = None;
        self.note_drive();
    }

    #[allow(clippy::too_many_lines)] // Command, protection and audio effects share this strobe.
    pub(super) fn drive_strobe<X: crate::Exec>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        req: top_bus::CycleReq,
        at: u64,
    ) -> Result<Option<[u8; 10]>, MediaFault> {
        if !req.kind.is_write() || req.addr & 0xf0_0000 != 0xf0_0000 {
            return Ok(None);
        }
        let hooks = exec.exec.hooks();
        let _drive = hooks.scope(Stage::CdDrive);
        let board = self.config.profile.board;
        let period = self.controls.drive.period(board);
        let was_data = self.controls.drive.is_data_playing();
        let system_sha256 = self.memory.firmware.identity.system_sha256;
        let c = &mut self.controls;
        let mut response = None;
        let word = req.size == top_bus::Size::Word;
        let (mute, report_event, disc_index) = match (req.addr & 0x1ff, word) {
            (0, true) => {
                if self.diagnostics.enabled() {
                    let mut stop = [0; 10];
                    stop[0] = 1;
                    stop[9] = checksum(&stop);
                    self.diagnostics.push(diagnostic_command(None, &stop, None));
                }
                c.drive.stop();
                self.audio.muted_read = false;
                (true, None, None)
            }
            (0x164, true) | (0x165, false) if req.data.to_le_bytes()[0] == 1 => {
                let Some(cmd) = c.drive.link.completed() else {
                    return Ok(None);
                };
                let disc_index = (!c.open).then_some(c.drive.inserted).flatten();
                let disc = disc_index.map(|id| &self.config.discs[usize::from(id)]);
                let ctx = ReportContext {
                    board,
                    system_sha256,
                    protection: self.config.options.protection,
                    rules: &self.config.options.rules,
                };
                let result = c.drive.command(disc, cmd, ctx);
                if self.diagnostics.enabled() {
                    let reply = result.is_ok().then_some(c.drive.link.response);
                    self.diagnostics.drive_command(
                        diagnostic_command(disc, &cmd, reply),
                        cmd,
                        reply,
                    );
                }
                let (mute, report_event) = result?;
                // A final Play retry can arrive after decoder teardown but
                // before Stop. Keep the read muted across retries and
                // Pause/Resume. Stop, Seek and Move clear the selection.
                if mute && matches!(cmd[0], 1 | 3 | 4 | 0xb) {
                    self.audio.muted_read = cmd[0] == 3
                        && c.drive.is_audio_playing()
                        && (self.audio.muted_read
                            || (c.decoder.enabled() && c.decoder.writes_buffer()))
                        && disc.is_some_and(|d| !d.tracks()[0].data);
                }
                response = Some(c.drive.link.response);
                (mute, report_event, disc_index)
            }
            _ => return Ok(None),
        };
        if let (Some(event), Some(id)) = (report_event, disc_index) {
            let disc_id = self.config.discs[usize::from(id)].identity();
            match event {
                DriveReportEvent::Substitution {
                    reason,
                    lba,
                    request,
                } => {
                    self.controls
                        .protection
                        .record_substitution(at, reason, id, lba, request);
                    if X::OBSERVED {
                        exec.event(
                            super::MAIN,
                            &top_bus::Event::HardwareHypothesis {
                                id: PROTECTION_HACK,
                                at,
                            },
                        );
                        exec.event(
                            super::MAIN,
                            &top_bus::Event::NgcdProtectionSubstitution {
                                at,
                                reason,
                                disc: disc_id,
                                lba,
                                request,
                            },
                        );
                    }
                }
                DriveReportEvent::EvidenceUnavailable { layer, lba, query } => {
                    self.controls
                        .protection
                        .record_unavailable(at, layer, id, lba, query);
                    if X::OBSERVED {
                        exec.event(
                            super::MAIN,
                            &top_bus::Event::NgcdProtectionEvidenceUnavailable {
                                at,
                                layer,
                                disc: disc_id,
                                lba,
                                query,
                            },
                        );
                    }
                }
            }
        }
        if mute {
            let _scope = hooks.scope(Stage::NgcdMix);
            self.audio.set_cdda(at, [0; 2]);
        }
        self.rephase_drive(period, was_data, at);
        self.note_drive();
        Ok(response)
    }

    // When both CD sources are in use, DMA may only fill a staging
    // buffer. The guest masks decoder IRQs while draining it. Reopening
    // that mask is the positive readiness signal, even before the next
    // native header slot. No new deadline can precede the selected rate.
    pub(super) fn decoder_reopened(&mut self, at: u64) {
        let speed = self.config.options.speed;
        let c = &mut self.controls;
        if speed.flow_controlled()
            && c.drive.is_data_playing()
            && c.decoder.enabled()
            && c.decoder.irq_enabled()
        {
            let due = super::later(
                c.drive.last_data,
                speed.data_period(self.config.profile.board),
            );
            c.next_data = c
                .next_data
                .min(due.max(super::later(at, super::CdSpeed::BUS_CYCLE)));
        }
    }

    // A late STAT3 acknowledgement can fall just before the next Max
    // slot. Allow time to read HEAD/PT or arm DTTRG, up to Native.
    pub(super) fn polling_acknowledged(&mut self, at: u64) {
        let c = &mut self.controls;
        if c.drive.is_data_playing() {
            let native = c.drive.period(self.config.profile.board);
            let deadline = super::later(c.drive.last_data, native);
            c.next_data = c.next_data.max(super::later(at, native / 16).min(deadline));
        }
    }

    // HEAD/PT and DECI are one-deep. Stock handlers acknowledge both
    // latches *before* capturing PT. Wait until level 2 is serviceable
    // again. Do not preempt a lower-priority handler either: an early
    // decoder IRQ during VBlank can strand a staged copy until the
    // next field, beyond the native deadline. Polling uses STAT3.
    fn ready_for_data(&self, at: u64) -> bool {
        let c = &self.controls;
        c.decoder.ready_for_sector()
            && !c.irq.decoder_pending()
            && c.dma.release.is_none_or(|end| end <= at)
            && (!c.decoder.irq_enabled()
                || (c.irq.decoder_enabled()
                    && self.main.registers().sr & 0x700 == 0
                    && c.irq.level() == 0))
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn service_drive<X: crate::Exec>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        at: u64,
    ) -> Result<(), MediaFault> {
        let board = self.config.profile.board;
        let speed = self.config.options.speed;
        let protection = self.config.options.protection;
        let system_sha256 = self.memory.firmware.identity.system_sha256;
        while self.controls.next_data.min(self.controls.next_comm) <= at {
            let _scope = exec.exec.hooks().scope(Stage::CdDrive);
            let data_at = self.controls.next_data;
            let comm_at = self.controls.next_comm;
            if data_at <= comm_at && data_at <= at {
                if speed.flow_controlled() && self.controls.decoder.enabled() {
                    let native = self.controls.drive.period(board);
                    let deadline = super::later(self.controls.drive.last_data, native);
                    if data_at < deadline && !self.ready_for_data(at) {
                        // Only early publication requires readiness. Even a
                        // masked polling guest gets the native slot, with
                        // exactly the usual overwrite semantics. Space out
                        // retries and skip a known DMA hold.
                        let retry = super::later(data_at, native / 16);
                        let c = &mut self.controls;
                        c.next_data = retry.max(c.dma.release.unwrap_or(0)).min(deadline);
                        continue;
                    }
                }
                let disc_index = self.controls.drive.inserted.expect("data stream has media");
                let disc = &self.config.discs[usize::from(disc_index)];
                let frame = self
                    .controls
                    .drive
                    .data_frame()
                    .expect("scheduled data tick has data stream");
                if self.controls.decoder.enabled() {
                    let mut sector = Frame::default();
                    disc.read(frame, &mut sector)?;
                    if sector.kind == crate::SectorKind::Mode1 {
                        let lba = frame - PROGRAM;
                        let ctrl0 = self.controls.decoder.ctrl0();
                        let recognition_probed = self.controls.drive.recognition_probed;
                        let mut overlay = None;
                        if protection.bypass_enabled() {
                            if !self.controls.decoder.boot_overlay_consumed
                                && self.controls.decoder.writes_buffer()
                            {
                                let candidate = self
                                    .config
                                    .options
                                    .rules
                                    .match_boot_overlay(
                                        disc,
                                        board,
                                        system_sha256,
                                        lba,
                                        ctrl0,
                                        recognition_probed,
                                    )
                                    .map(|rule| {
                                        (
                                            rule.record_sha256,
                                            (
                                                rule.payload_offset,
                                                rule.expected_byte,
                                                rule.replacement_byte,
                                            ),
                                        )
                                    })
                                    .or_else(|| {
                                        // TOP-SPD's exact protection read (U-0727).
                                        let record =
                                            self.config.cdz_boot_records[usize::from(disc_index)]?;
                                        (record.lba == lba && ctrl0 == 0xa7 && recognition_probed)
                                            .then_some((record.sha256, (0x07ff, 0x00, 0x01)))
                                    });
                                if let Some((expected_hash, bytes)) = candidate {
                                    let record_hash: [u8; 32] =
                                        Sha256::digest(&sector.raw[16..2064]).into();
                                    if record_hash == expected_hash {
                                        overlay = Some(bytes);
                                    }
                                }
                            }
                        } else {
                            let evidence = disc.sector_evidence(frame)?;
                            let matched_rule = self
                                .config
                                .options
                                .rules
                                .match_boot_overlay(
                                    disc,
                                    board,
                                    system_sha256,
                                    lba,
                                    ctrl0,
                                    recognition_probed,
                                )
                                .is_some();
                            if evidence.main != MainChannelEvidence::SuppliedRaw
                                && (self.controls.decoder.correction_bypassed() || matched_rule)
                            {
                                self.controls.protection.record_unavailable(
                                    at,
                                    NgcdProtectionLayer::RawMainChannelParity,
                                    disc_index,
                                    lba,
                                    ctrl0,
                                );
                                if X::OBSERVED {
                                    exec.event(
                                        super::MAIN,
                                        &top_bus::Event::NgcdProtectionEvidenceUnavailable {
                                            at,
                                            layer: NgcdProtectionLayer::RawMainChannelParity,
                                            disc: disc.identity(),
                                            lba,
                                            query: ctrl0,
                                        },
                                    );
                                }
                            }
                        }
                        let (irq, overlay_applied) = self.controls.decoder.publish_with_overlay(
                            &sector.raw,
                            &mut self.memory.ram[super::board::DECODER_RAM],
                            overlay,
                        );
                        if overlay_applied {
                            self.controls.protection.record_substitution(
                                at,
                                NgcdProtectionReason::BootRecordOverlay,
                                disc_index,
                                lba,
                                ctrl0,
                            );
                            if X::OBSERVED {
                                exec.event(
                                    super::MAIN,
                                    &top_bus::Event::HardwareHypothesis {
                                        id: PROTECTION_HACK,
                                        at,
                                    },
                                );
                                exec.event(
                                    super::MAIN,
                                    &top_bus::Event::NgcdProtectionSubstitution {
                                        at,
                                        reason: NgcdProtectionReason::BootRecordOverlay,
                                        disc: disc.identity(),
                                        lba,
                                        request: ctrl0,
                                    },
                                );
                            }
                        }
                        if irq {
                            self.controls.irq.decoder();
                        }
                        Self::note_decoder_sector(
                            &mut self.diagnostics,
                            &self.controls.decoder,
                            frame,
                        );
                        if X::OBSERVED {
                            exec.event(super::MAIN, &top_bus::Event::NgcdSector { at, lba });
                        }
                    }
                }
                let c = &mut self.controls;
                let old_period = c.drive.period(board);
                c.drive.last_data = data_at;
                c.drive.data_step(disc);
                if c.drive.is_data_playing() {
                    c.next_data =
                        super::later(c.drive.last_data, c.publication_interval(board, speed));
                } else {
                    c.next_data = u64::MAX;
                    c.drive.last_data = c.drive.last_service;
                    let new_period = c.drive.period(board);
                    if new_period != old_period {
                        c.next_comm = super::later(c.drive.last_service, new_period);
                    }
                }
                if comm_at == data_at {
                    c.drive.last_service = comm_at;
                    if !c.drive.is_data_playing() {
                        c.drive.last_data = comm_at;
                    }
                    c.next_comm = super::later(c.drive.last_service, c.drive.period(board));
                    c.irq.communication();
                    if X::OBSERVED {
                        exec.event(super::MAIN, &top_bus::Event::NgcdCommunication { at });
                    }
                }
            } else {
                let c = &mut self.controls;
                let disc = c
                    .drive
                    .inserted
                    .map(|id| &self.config.discs[usize::from(id)]);
                c.drive.last_service = comm_at;
                if let Some(disc) = disc {
                    c.drive.audio_comm_step(disc);
                }
                if !c.drive.is_data_playing() {
                    c.drive.last_data = comm_at;
                }
                c.next_comm = super::later(c.drive.last_service, c.drive.period(board));
                c.irq.communication();
                if X::OBSERVED {
                    exec.event(super::MAIN, &top_bus::Event::NgcdCommunication { at });
                }
            }
        }
        Ok(())
    }

    pub(super) fn next_audio_pair(&self, from: u64) -> u64 {
        let next = if self.controls.drive.audio_cursor().is_some() {
            from.div_ceil(Grid::CDDA_PAIR)
                .max(1)
                .saturating_mul(Grid::CDDA_PAIR)
        } else {
            u64::MAX
        };
        #[cfg(test)]
        let next = next.min(self.audio.fixture_pair(from));
        next
    }

    pub(super) fn service_cdda<X: crate::Exec>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        at: u64,
    ) -> Result<(), MediaFault> {
        #[cfg(test)]
        if at == self.audio.fixture_pair(at) {
            self.audio.deliver_fixture(at, self.controls.open);
        }
        if at == 0 || at % Grid::CDDA_PAIR != 0 {
            return Ok(());
        }
        let Some((frame, pair)) = self.controls.drive.audio_cursor() else {
            return Ok(());
        };
        let hooks = exec.exec.hooks();
        let _drive = hooks.scope(Stage::CdDrive);
        let id = self
            .controls
            .drive
            .inserted
            .expect("audio stream has media");
        let disc = &self.config.discs[usize::from(id)];
        if frame == disc.end() {
            let old = self.controls.drive.period(self.config.profile.board);
            let was_data = self.controls.drive.is_data_playing();
            self.controls.drive.audio_end();
            {
                let _scope = hooks.scope(Stage::NgcdMix);
                self.audio.set_cdda(at, [0; 2]);
            }
            self.rephase_drive(old, was_data, at);
            self.note_drive();
            return Ok(());
        }
        let new_sector = self
            .audio_sector
            .as_ref()
            .is_none_or(|(disc, at, _)| (*disc, *at) != (id, frame));
        if new_sector {
            let mut sector = Frame::default();
            disc.read(frame, &mut sector)?;
            self.audio_sector = Some((id, frame, sector));
        }
        let sector = &self.audio_sector.as_ref().unwrap().2;
        // A decoder-directed audio read still clocks a block into the
        // decoder every 588 pairs, independently of the output mute.
        if pair == PAIRS - 1
            && self.audio.muted_read
            && sector.kind == crate::SectorKind::Audio
            && self.controls.decoder.inserts_sync_for_capture()
        {
            if self
                .controls
                .decoder
                .publish_audio(&sector.raw, &mut self.memory.ram[super::board::DECODER_RAM])
            {
                self.controls.irq.decoder();
            }
            if self.diagnostics.enabled() {
                self.diagnostics.push(crate::DiagnosticEvent::SectorRead {
                    drive: crate::Drive::NeoGeoCd,
                    lba: crate::diagnostics::lba(frame),
                });
            }
            if X::OBSERVED {
                exec.event(
                    super::MAIN,
                    &top_bus::Event::NgcdSector {
                        at,
                        lba: frame - PROGRAM,
                    },
                );
            }
        }
        // Preserve audio cadence, Q and lead-out during a decoder probe.
        // The meter, mixer and observer all see the same gated pair.
        let sample = if !self.audio.muted_read && sector.kind == crate::SectorKind::Audio {
            let i = usize::from(pair) * 4;
            core::array::from_fn(|ch| {
                let j = i + 2 * ch;
                i16::from_le_bytes([sector.raw[j], sector.raw[j + 1]])
            })
        } else {
            [0; 2]
        };
        self.controls.drive.advance_audio(disc);
        if new_sector {
            self.note_drive();
        }
        {
            let _scope = hooks.scope(Stage::NgcdMix);
            self.audio.set_cdda(at, sample);
        }
        if X::OBSERVED {
            exec.event(
                super::MAIN,
                &top_bus::Event::NgcdCdda {
                    at,
                    lba: frame - PROGRAM,
                    pair,
                    sample,
                },
            );
        }
        Ok(())
    }
}
