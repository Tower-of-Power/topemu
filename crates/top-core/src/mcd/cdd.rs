// SPDX-License-Identifier: MPL-2.0
//! CDD packet and position state (cd-drive.md, "CDD mailbox and movement").
use super::gate::{Unknown, merge};
use alloc::{boxed::Box, string::String, sync::Arc, vec::Vec};
use sha2::{Digest, Sha256};
use top_bus::CycleReq;
use top_state::pod_struct;
use top_time::DriveClock;

/// Positions are absolute 75 Hz frames, including the 150-frame MSF bias.
#[derive(Clone, Copy, Debug)]
pub struct CdTrack {
    pub start: u32,
    pub index_one: u32,
    pub data: bool,
}

/// One normalized timeline frame, including any materialized pregap.
#[derive(Clone)]
pub struct CdSector {
    /// Raw Mode 1/XA bytes or little-endian interleaved stereo PCM.
    pub raw: [u8; 2352],
    /// The 96 packed P–W symbols following the two sync symbols.
    pub subcode: [u8; 96],
}

/// Main-channel interpretation supplied by the normalized frame source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SectorKind {
    Mode1,
    Audio,
}

/// One normalized frame. Sources must fill every byte on success.
#[derive(Clone)]
pub struct Frame {
    pub raw: [u8; 2352],
    pub subcode: [u8; 96],
    pub kind: SectorKind,
}
impl Default for Frame {
    fn default() -> Self {
        Self {
            raw: [0; 2352],
            subcode: [0; 96],
            kind: SectorKind::Audio,
        }
    }
}

/// Host failure, never guest data or serialized machine state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MediaFault {
    pub frame: u32,
    pub container: String,
    pub path: String,
    pub code: u32,
    pub reason: String,
}

/// Immutable normalized media. Reads may block the host thread; guest time
/// cannot advance until the entire requested frame is available. The host
/// must validate container CRCs before returning success.
pub trait FrameSource: Send + Sync {
    /// Canonical disc-canon-v1 identity of the admitted source.
    fn identity(&self) -> [u8; 32];
    /// SHA-256 of raw bytes followed by subcode, computed with the identity pass.
    fn media_digest(&self) -> [u8; 32];
    /// Read one absolute timeline frame, including materialized gaps.
    /// # Errors
    /// Reports host I/O, CRC or identity failures without inventing bytes.
    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault>;
}

/// Shared immutable timeline, identity and normalized frame provider.
/// `CdToc` remains the resident import API's compatibility name.
#[derive(Clone, Default)]
pub struct CdMedia {
    pub(super) tracks: Box<[CdTrack]>,
    pub(super) lead_out: u32,
    /// `Arc<Vec<_>>` so `Box<[CdSector]>` → `Vec` → `Arc` keeps the same
    /// sector allocation. `Arc<[CdSector]>` would copy every byte.
    pub(super) sectors: Arc<Vec<CdSector>>,
    pub(super) media_digest: [u8; 32],
    pub(super) fingerprint: Option<[u8; 32]>,
    source: Option<Arc<dyn FrameSource>>,
    evidence: Option<Arc<dyn crate::SectorEvidenceSource>>,
}
/// Compatibility name for resident CUE/BIN callers.
pub type CdToc = CdMedia;
impl CdMedia {
    #[must_use]
    /// Admission requires the first track to start at frame zero: importers
    /// must materialize the initial pregap, rather than faulting on its reads.
    pub fn new(tracks: Box<[CdTrack]>, lead_out: u32) -> Option<Self> {
        Self::try_new(tracks, lead_out).ok()
    }

    /// Admit a timeline with a contextual explanation on failure.
    /// # Errors
    /// Refuses missing initial pregap or invalid track/index/lead-out bounds.
    pub fn try_new(tracks: Box<[CdTrack]>, lead_out: u32) -> Result<Self, &'static str> {
        if tracks.first().is_some_and(|track| track.start != 0) {
            return Err("first track must start at frame 0; materialize the initial pregap");
        }
        if tracks.is_empty()
            || tracks.len() > 99
            || lead_out >= 450_000
            || tracks[0].index_one != 150
            || tracks.iter().enumerate().any(|(i, t)| {
                t.start > t.index_one
                    || t.index_one >= tracks.get(i + 1).map_or(lead_out, |next| next.start)
            })
        {
            return Err("invalid CD timeline: tracks, INDEX 01 or lead-out");
        }
        Ok(Self {
            tracks,
            lead_out,
            ..Self::default()
        })
    }
    /// Attach contiguous normalized sectors, beginning at the first track start.
    #[must_use]
    pub fn with_sectors(mut self, sectors: Box<[CdSector]>) -> Option<Self> {
        let start = self.tracks.first()?.start;
        if sectors.len() != (self.lead_out - start) as usize {
            return None;
        }
        let mut hash = Sha256::new();
        for sector in &sectors {
            hash.update(sector.raw.as_slice());
            hash.update(sector.subcode.as_slice());
        }
        self.source = None;
        self.evidence = None;
        self.media_digest = hash.finalize().into();
        self.fingerprint = None;
        self.sectors = Arc::new(Vec::from(sectors));
        Some(self)
    }

    /// Attach an admitted immutable host provider. Both hashes come from the
    /// provider's full timeline pass or its host-metadata identity cache. This
    /// method trusts those hashes; it does not read or verify the source itself.
    #[must_use]
    pub fn with_frame_source(mut self, source: Arc<dyn FrameSource>) -> Option<Self> {
        let fingerprint = source.identity();
        if self.tracks.is_empty() || self.fingerprint.is_some_and(|id| id != fingerprint) {
            return None;
        }
        self.fingerprint = Some(fingerprint);
        self.media_digest = source.media_digest();
        self.source = Some(source);
        self.evidence = None;
        self.sectors = Arc::new(Vec::new());
        Some(self)
    }

    /// Attach an immutable NGCD sector-evidence view alongside the normalized media.
    #[must_use]
    pub fn with_evidence(mut self, evidence: Arc<dyn crate::SectorEvidenceSource>) -> Self {
        self.evidence = Some(evidence);
        self
    }

    /// Immutable NGCD sector-evidence view, when supplied by the importer.
    #[must_use]
    pub fn evidence(&self) -> Option<&Arc<dyn crate::SectorEvidenceSource>> {
        self.evidence.as_ref()
    }

    pub(crate) fn contains_frame(&self, frame: u32) -> bool {
        self.tracks
            .first()
            .is_some_and(|t| t.start <= frame && frame < self.lead_out)
            && (self.source.is_some() || self.sector(frame).is_some())
    }

    pub(super) fn read_frame(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        self.read_normalized(frame, out)?;
        let data = self.tracks[self.track(frame) - 1].data;
        if data != (out.kind == SectorKind::Mode1) {
            return Err(normalized_fault(
                frame,
                "frame kind disagrees with admitted timeline",
            ));
        }
        Ok(())
    }

    /// Read an absolute timeline frame. The stored type of a CHD pregap may
    /// differ from its program track.
    ///
    /// # Errors
    /// Reports an invalid position or a media source failure.
    ///
    /// # Panics
    /// Panics if a resident extent violates the validated media layout.
    pub fn read_normalized(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        if !self.contains_frame(frame) {
            return Err(normalized_fault(frame, "frame outside admitted media"));
        }
        if let Some(source) = &self.source {
            if Some(source.identity()) != self.fingerprint {
                return Err(normalized_fault(frame, "media identity changed"));
            }
            source.read(frame, out).map_err(|mut error| {
                error.frame = frame;
                error
            })?;
        } else {
            // The existing resident CUE path is a frame source too.
            let sector = self.sector(frame).expect("validated resident extent");
            out.raw = sector.raw;
            out.subcode = sector.subcode;
            out.kind = if self.tracks[self.track(frame) - 1].data {
                SectorKind::Mode1
            } else {
                SectorKind::Audio
            };
        }
        Ok(())
    }

    /// Absolute frame where the lead-out starts.
    #[must_use]
    pub const fn lead_out(&self) -> u32 {
        self.lead_out
    }

    /// Tracks in number order.
    #[must_use]
    pub fn tracks(&self) -> &[CdTrack] {
        &self.tracks
    }

    /// SHA-256 of each sector's raw bytes followed by its packed subcode.
    #[must_use]
    pub const fn media_digest(&self) -> [u8; 32] {
        self.media_digest
    }

    /// Attach the `disc-canon-v1` canonical fingerprint computed by the host
    /// importer after all sectors have been finalized.
    #[must_use]
    pub fn with_fingerprint(mut self, fingerprint: [u8; 32]) -> Self {
        self.fingerprint = Some(fingerprint);
        self
    }

    /// Canonical `disc-canon-v1` fingerprint, when supplied by a host importer.
    #[must_use]
    pub const fn fingerprint(&self) -> Option<[u8; 32]> {
        self.fingerprint
    }

    /// Resident sectors, beginning at the first track start. Empty for an
    /// external frame source; use `FrameSource::read` for container-independent reads.
    #[must_use]
    pub fn sectors(&self) -> &[CdSector] {
        self.sectors.as_slice()
    }
    pub(crate) fn pcm_frame(&self, position: u64) -> Option<[i16; 2]> {
        let sector = u32::try_from(position / 588).ok()?;
        let offset = usize::try_from(position % 588).ok()? * 4;
        let raw = &self.sector(sector)?.raw;
        Some([
            i16::from_le_bytes([raw[offset], raw[offset + 1]]),
            i16::from_le_bytes([raw[offset + 2], raw[offset + 3]]),
        ])
    }
    pub(super) fn sector(&self, pos: u32) -> Option<&CdSector> {
        self.sectors
            .get(pos.checked_sub(self.tracks.first()?.start)? as usize)
    }
    fn track(&self, pos: u32) -> usize {
        self.tracks.partition_point(|t| t.start <= pos)
    }
}

fn normalized_fault(frame: u32, reason: &str) -> MediaFault {
    MediaFault {
        frame,
        container: String::from("normalized"),
        path: String::new(),
        code: 0,
        reason: String::from(reason),
    }
}

impl FrameSource for CdMedia {
    fn identity(&self) -> [u8; 32] {
        self.fingerprint.unwrap_or(self.media_digest)
    }
    fn media_digest(&self) -> [u8; 32] {
        self.media_digest
    }
    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        self.read_frame(frame, out)
    }
}

fn seek_frame(command: &[u8; 10]) -> Option<u32> {
    let pair = |i: usize| command[i] * 10 + command[i + 1];
    let (minutes, seconds, frames) = (pair(2), pair(4), pair(6));
    (command[2..8].iter().all(|n| *n <= 9) && seconds < 60 && frames < 75)
        .then(|| u32::from(minutes) * 4500 + u32::from(seconds) * 75 + u32::from(frames))
}

fn checksum(packet: &[u8; 10]) -> u8 {
    !packet[..9].iter().sum::<u8>() & 15
}
fn digits(n: u32) -> [u8; 2] {
    [u8::try_from(n / 10).unwrap(), (n % 10) as u8]
}
fn msf(out: &mut [u8], frames: u32) {
    for (field, n) in out
        .chunks_exact_mut(2)
        .zip([frames / 4500, frames / 75 % 60, frames % 75])
    {
        field.copy_from_slice(&digits(n));
    }
}
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent mailbox and DAC pins.
pub(super) struct Cdd {
    tx: [u8; 10],
    rx: [u8; 10],
    packet: [u8; 10],
    hock: bool,
    sending: bool,
    receiving: bool,
    pub(super) ssf: bool,
    pub(super) deemphasis: u8,
    pub(super) gain_target: u16,
    pub(super) audio: bool,
    nibble: u8,
    pub(super) state: u8,
    format: u8,
    track_query: u8,
    pub(super) pos: u32,
    target: u32,
    seek_left: u8,
    after_seek: u8,
    next: Option<u64>,
    sector: Option<u64>,
    commanded: bool,
}
pod_struct!(Cdd {1=>tx:[u8;10],2=>rx:[u8;10],3=>packet:[u8;10],4=>hock:bool,5=>sending:bool,
    6=>receiving:bool,7=>ssf:bool,8=>nibble:u8=>0..10,9=>state:u8=>0..16,10=>format:u8=>0..16,
    11=>track_query:u8,12=>pos:u32,13=>target:u32,14=>seek_left:u8,15=>after_seek:u8,
    16=>audio:bool,17=>next:Option<u64>,18=>sector:Option<u64>,19=>gain_target:u16,20=>commanded:bool,21=>deemphasis:u8=>0..4});

const FIRST: u64 = 121_600;
const STEP: u64 = 616;
const PERIOD: u64 = DriveClock::SECTOR_EDGES;
impl Cdd {
    #[cfg(test)]
    pub(super) fn acquiring(&mut self, pos: u32, edge: u64) {
        self.target = pos;
        self.state = 2;
        self.seek_left = 1;
        self.after_seek = 1;
        self.sector = Some(edge);
    }
    pub(super) fn valid_without_disc(&self) -> bool {
        !matches!(self.state, 1..=4 | 8 | 9 | 12)
            && !self.audio
            && self.sector.is_none()
            && self.seek_left == 0
    }
    pub(super) fn valid(&self) -> bool {
        self.tx
            .iter()
            .chain(&self.rx)
            .chain(&self.packet)
            .all(|n| *n < 16)
            && self.gain_target <= 1024
            && self.deemphasis < 4
            && self.nibble < 10
            && self.next.is_some() == self.hock
            && self.pos < 450_000
            && self.target < 450_000
            && matches!(self.after_seek, 0 | 1 | 4 | 8 | 9)
    }
    pub(super) fn register(
        &mut self,
        offset: u32,
        req: &CycleReq,
        first_drive: u64,
        strict: bool,
    ) -> Result<u16, Unknown> {
        let write = req.kind.is_write();
        let (_, lower) = req.strobes();
        match offset {
            0x34 => {
                if strict {
                    return Err(Unknown::Fader);
                }
                if write {
                    let old = self.gain_target << 4
                        | u16::from(self.deemphasis) << 2
                        | u16::from(self.ssf) << 1;
                    let data = merge(old, req);
                    let gain = (data >> 4) & 0x7ff;
                    if gain > 1024 {
                        return Err(Unknown::Fader);
                    }
                    // disc-media.md §4: retain DEF without filtering on the default board.
                    self.deemphasis = ((data >> 2) & 3) as u8;
                    self.gain_target = gain;
                    self.ssf = data & 2 != 0;
                }
                Ok(0)
            }
            0x36 => {
                if write && lower {
                    let enable = req.data & 4 != 0;
                    if strict && enable != self.hock {
                        return Err(Unknown::Cdd);
                    }
                    if enable && !self.hock {
                        self.next = Self::first_exchange(first_drive);
                    } else if !enable {
                        self.next = None;
                        self.nibble = 0;
                    }
                    self.hock = enable;
                    self.sending &= enable && req.data & 1 != 0;
                    self.receiving &= enable && req.data & 2 != 0;
                }
                Ok(u16::from(!self.audio) << 8
                    | u16::from(self.hock) << 2
                    | u16::from(self.receiving) << 1
                    | u16::from(self.sending))
            }
            0x38..=0x40 | 0x42..=0x4a => {
                let cmd = offset >= 0x42;
                let i = (offset - if cmd { 0x42 } else { 0x38 }) as usize;
                let bank = if cmd { &mut self.tx } else { &mut self.rx };
                let old = u16::from_be_bytes([bank[i], bank[i + 1]]);
                if cmd && write {
                    if strict && i == 8 && lower && matches!(bank[0], 3 | 4) {
                        return Err(Unknown::Seek);
                    }
                    if self.sending {
                        return Err(Unknown::Cdd);
                    }
                    if i == 8
                        && lower
                        && ((!matches!(bank[0],0..=4|6..=10|12|13) || strict && bank[0] == 10)
                            || (bank[0] == 2 && !matches!(bank[3], 0..=6 | 15)))
                    {
                        return Err(Unknown::Cdd);
                    }
                    let data = (merge(old, req) & 0x0f0f).to_be_bytes();
                    bank[i..i + 2].copy_from_slice(&data);
                    if i == 8 && lower {
                        self.sending = true;
                    }
                }
                Ok(old)
            }
            _ => Err(Unknown::Reserved),
        }
    }

    pub(super) fn reset(&mut self, toc: &CdToc) {
        let open = self.state == 5;
        *self = Self::power(toc);
        if open {
            self.state = 5;
        }
    }

    /// Instant baseline mechanism (disc-media.md §3.2; U-0570).
    pub(super) fn tray(&mut self, toc: &CdToc, open: bool) {
        self.state = if open {
            5
        } else if toc.tracks.is_empty() {
            11
        } else {
            9
        };
        self.audio = false;
        self.seek_left = 0;
        self.sector = None;
        if !open {
            self.pos = 150;
        }
        self.commanded = true;
        // The next RS0 starts a fresh reply. Never rewrite a packet whose
        // earlier nibbles may already have reached the Sub CPU.
    }

    fn command(&mut self, toc: &CdToc) -> Result<(), Unknown> {
        let c = self.tx;
        if c[9] != checksum(&c) {
            if self.state != 5 {
                self.state = 6;
            }
            return Ok(());
        }
        if c[1] != 0 {
            if self.state != 5 {
                self.state = 7;
            }
            return Ok(());
        }
        if self.state == 5 && !matches!(c[0], 0 | 2 | 0xc | 0xd) {
            return Ok(());
        }
        match c[0] {
            0 => {}
            1 => {
                // cd-boot.md §7.1, disc-present replies (single-source G).
                // Stop replies once with RS0=0, then parks a loaded drive in TOC.
                self.state = if toc.tracks.is_empty() { 11 } else { 9 };
                self.seek_left = 0;
            }
            2 => {
                self.format = c[3];
                self.track_query = c[4] * 10 + c[5];
            }
            3 | 4 => {
                if let Some(pos) = seek_frame(&c).filter(|pos| *pos < toc.lead_out) {
                    self.target = pos;
                    self.state = 2;
                    self.after_seek = if c[0] == 3 { 1 } else { 4 };
                    // disc-media.md §4.1, single-source (G); U-0020 stays open.
                    self.seek_left = u8::try_from(12 + self.pos.abs_diff(pos) * 120 / 270_000)
                        .expect("disc extent bounds seek latency");
                } else {
                    self.state = 7;
                }
            }
            // CD-drive spec, "Command and status space": pause can
            // reaffirm an in-flight seek whose destination is already paused.
            6 if self.state == 2 && self.after_seek == 4 => {}
            6 | 7 if self.state == 1 || self.state == 4 => {
                self.state = if c[0] == 6 { 4 } else { 1 }
            }
            8 | 9 if !toc.tracks.is_empty() && self.state != 5 => {
                self.state = 3;
                self.after_seek = c[0];
            }
            6..=9 => self.state = 8,
            0xa => {
                if self.state != 5 {
                    self.state = if toc.tracks.is_empty() { 11 } else { 4 };
                    self.seek_left = 0;
                }
            }
            0xc => {
                self.state = if toc.tracks.is_empty() { 11 } else { 9 };
                self.pos = 150;
                self.seek_left = 0;
            }
            0xd => {
                self.state = 5;
                self.seek_left = 0;
            }
            _ => return Err(Unknown::Cdd),
        }
        Ok(())
    }

    fn report(&mut self, toc: &CdToc) -> Result<(), Unknown> {
        let index = toc.track(self.pos);
        let track = index.checked_sub(1).and_then(|i| toc.tracks.get(i));
        self.audio = self.state == 1 && track.is_some_and(|t| !t.data);
        let mut r = [0; 10];
        r[0] = self.state;
        r[1] = if matches!(self.state, 2 | 5 | 11)
            || self.state == 9 && !matches!(self.format, 3..=5)
        {
            15
        } else {
            self.format
        };
        match r[1] {
            0 | 1 => {
                msf(
                    &mut r[2..8],
                    if self.format == 0 {
                        self.pos
                    } else {
                        track.map_or(0, |t| t.index_one.abs_diff(self.pos))
                    },
                );
                r[8] = u8::from(track.is_some_and(|t| t.data)) * 4;
            }
            2 => r[2..4].copy_from_slice(&if self.state == 12 {
                [10, 10]
            } else {
                digits(u32::try_from(index).unwrap())
            }),
            3 => msf(&mut r[2..8], toc.lead_out),
            4 => {
                r[3] = 1;
                r[4..6].copy_from_slice(&digits(u32::try_from(toc.tracks.len()).unwrap()));
            }
            5 => {
                if let Some(t) = usize::from(self.track_query)
                    .checked_sub(1)
                    .and_then(|i| toc.tracks.get(i))
                {
                    msf(&mut r[2..8], t.index_one);
                    r[6] |= u8::from(t.data) * 8;
                    r[8] = self.track_query % 10;
                } else {
                    r[1] = 15;
                }
            }
            6 | 15 => {}
            _ => return Err(Unknown::Cdd),
        }
        r[9] = checksum(&r);
        self.packet = r;
        Ok(())
    }

    fn refresh_reply(&mut self, toc: &CdToc) -> Result<(), Unknown> {
        if self.state == 9 || toc.tracks.is_empty() && self.state != 5 {
            // Idle TOC and no-disc replies retain the last report payload.
            self.packet[0] = self.state;
            self.packet[9] = checksum(&self.packet);
            Ok(())
        } else {
            self.report(toc)
        }
    }

    /// The profile phases are the single-source MCD2 estimates in U-0019.
    pub(super) fn diagnostic_status(&self, toc: &CdToc) -> crate::DriveStatus {
        use crate::DriveState;
        let state = match self.state {
            0 => DriveState::Stopped,
            1 => DriveState::Playing,
            2 => DriveState::Seeking,
            3 => DriveState::Scanning,
            4 => DriveState::Paused,
            5 => DriveState::TrayOpen,
            6 => DriveState::ChecksumError,
            7 | 8 => DriveState::CommandError,
            9 => DriveState::Toc,
            11 => DriveState::NoDisc,
            12 => DriveState::End,
            n => DriveState::Other(n),
        };
        let frame = if self.state == 2 {
            self.target
        } else {
            self.pos
        };
        crate::DriveStatus {
            drive: crate::Drive::Cdd,
            state,
            track: u8::try_from(toc.track(frame)).ok().filter(|n| *n > 0),
            lba: crate::diagnostics::lba(frame),
            audio: self.audio,
        }
    }

    pub(super) fn tick_diagnostic(
        &mut self,
        toc: &CdToc,
        diagnostics: &mut crate::diagnostics::Ring,
    ) -> Result<bool, Unknown> {
        if !diagnostics.enabled() {
            return self.tick(toc);
        }
        let command =
            (self.sector != self.deadline() && self.nibble == 0 && self.sending).then_some(self.tx);
        let result = self.tick(toc);
        if let Some(packet) = command {
            let op = packet[0];
            let valid_packet = packet[1] == 0 && checksum(&packet) == packet[9];
            let seek = matches!(op, 3 | 4);
            let frame = seek.then(|| seek_frame(&packet)).flatten();
            let target = frame.filter(|f| *f < toc.lead_out);
            let track = if op == 2 && packet[3] == 5 {
                Some(packet[4] * 10 + packet[5])
            } else {
                target
                    .and_then(|f| u8::try_from(toc.track(f)).ok())
                    .filter(|n| *n > 0)
            };
            let reply = result.is_ok().then_some(self.packet);
            diagnostics.drive_command(
                crate::DiagnosticEvent::DriveCommand {
                    drive: crate::Drive::Cdd,
                    op,
                    query: (op == 2).then_some(packet[3]),
                    track,
                    lba: frame.map(crate::diagnostics::lba),
                    valid_packet,
                    invalid_target: seek && target.is_none(),
                    reply_status: reply.filter(|_| matches!(op, 0 | 2)).map(|r| [r[0], r[1]]),
                },
                packet,
                reply,
            );
        }
        let irq = result?;
        self.note_drive(toc, diagnostics);
        Ok(irq)
    }

    pub(super) fn note_drive(&self, toc: &CdToc, diagnostics: &mut crate::diagnostics::Ring) {
        let status = self.diagnostic_status(toc);
        diagnostics.drive_changed(status);
        diagnostics.changed(
            crate::diagnostics::Signal::Mute,
            crate::DiagnosticEvent::CddaMute {
                drive: crate::Drive::Cdd,
                muted: !status.audio || self.gain_target == 0,
            },
        );
    }

    pub(super) fn note_fader(&self, diagnostics: &mut crate::diagnostics::Ring) {
        diagnostics.changed(
            crate::diagnostics::Signal::Fader,
            crate::DiagnosticEvent::Fader {
                gain: self.gain_target,
                deemphasis: self.deemphasis,
                soft: self.ssf,
            },
        );
    }

    pub(super) fn tick(&mut self, toc: &CdToc) -> Result<bool, Unknown> {
        let edge = self.deadline().expect("scheduled drive event");
        if self.sector == Some(edge) {
            match self.state {
                1 => {
                    self.pos += 1;
                    if self.pos >= toc.lead_out {
                        self.state = 12;
                    }
                }
                2 if self.seek_left > 0 => {
                    self.seek_left -= 1;
                    if self.seek_left == 0 {
                        self.pos = self.target;
                        self.state = self.after_seek;
                    }
                }
                3 if self.after_seek == 8 => {
                    self.pos = self.pos.saturating_add(30).min(toc.lead_out);
                    if self.pos == toc.lead_out {
                        self.state = 12;
                    }
                }
                3 => self.pos = self.pos.saturating_sub(30),
                _ => {}
            }
            self.sector = if matches!(self.state, 1..=3) {
                edge.checked_add(PERIOD)
            } else {
                None
            };
            self.audio = self.state == 1
                && toc
                    .track(self.pos)
                    .checked_sub(1)
                    .is_some_and(|i| !toc.tracks[i].data);
            return Ok(false);
        }
        if self.nibble == 0 {
            if self.sending {
                self.command(toc)?;
                self.commanded = true;
                let op = self.tx[0];
                let valid = self.tx[1] == 0 && self.tx[9] == checksum(&self.tx);
                if valid && op == 1 && self.state != 5 {
                    self.packet = [0; 10];
                    self.packet[9] = 15;
                    self.audio = false;
                } else if valid
                    && toc.tracks.is_empty()
                    && (matches!(op, 0..=2) || op == 0xa && self.state != 5)
                {
                    if self.state != 5 {
                        self.state = 11;
                    }
                    if op == 1 {
                        self.packet = [0; 10];
                    }
                    self.packet[0] = self.state;
                    self.packet[9] = checksum(&self.packet);
                    self.audio = false;
                } else if valid && op == 0 {
                    self.refresh_reply(toc)?;
                } else {
                    self.report(toc)?;
                }
                let close = valid && op == 0xc;
                self.sector = if matches!(self.state, 1..=3) {
                    (edge / PERIOD + 1).checked_mul(PERIOD)
                } else {
                    None
                };
                if close {
                    self.packet[0] = 0; // CB §7: stopped once on a guest close.
                    self.packet[9] = checksum(&self.packet);
                }
                self.sending = false;
            } else if self.commanded {
                self.refresh_reply(toc)?;
            }
            self.receiving = true;
        }
        let i = usize::from(self.nibble);
        if self.receiving {
            self.rx[i] = self.packet[i];
        }
        let irq = self.receiving && i == 7;
        self.nibble = (self.nibble + 1) % 10;
        let spacing = if self.nibble == 0 {
            self.receiving = false;
            if self.commanded && toc.tracks.is_empty() && self.packet[0] == 0 {
                self.packet[0] = 11;
                self.packet[9] = checksum(&self.packet);
            }
            PERIOD - 9 * STEP
        } else {
            STEP
        };
        self.next = edge.checked_add(spacing);
        Ok(irq)
    }
    pub(super) fn delivery(&self, toc: &CdToc) -> Option<u32> {
        if self.sector.is_none() || self.sector != self.deadline() {
            return None;
        }
        let pos = match self.state {
            1 => self.pos + 1,
            2 if self.seek_left == 1 && self.after_seek == 1 => self.target,
            _ => return None,
        };
        (pos < toc.lead_out).then_some(pos)
    }
    pub(super) fn deadline(&self) -> Option<u64> {
        match (self.sector, self.next) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
    fn first_exchange(first_drive: u64) -> Option<u64> {
        let frame = first_drive.saturating_sub(FIRST).div_ceil(PERIOD);
        frame.checked_mul(PERIOD).and_then(|v| v.checked_add(FIRST))
    }

    pub(super) const fn pac_clock(&self) -> bool {
        self.hock
    }

    pub(super) const fn pac_reply_pending(&self) -> bool {
        self.hock && self.sending
    }

    // The PAC bridge owns movement. The mailbox consumes a pending request
    // and publishes its reply on the independently clocked service edge.
    pub(super) fn pac_reply(&mut self, toc: &CdToc, state: u8, aba: i32) -> Result<bool, Unknown> {
        if !self.pac_reply_pending() {
            return Ok(false);
        }
        self.state = state;
        self.pos = u32::try_from(aba.max(0)).unwrap();
        let packet = self.tx;
        if packet[9] != checksum(&packet) {
            self.state = 6;
        } else if packet[1] != 0 {
            self.state = 7;
        } else if packet[0] == 2 {
            self.format = packet[3];
            self.track_query = packet[4] * 10 + packet[5];
        }
        self.report(toc)?;
        self.rx = self.packet;
        self.sending = false;
        self.commanded = true;
        Ok(true)
    }

    pub(super) fn power_pac(first_drive: u64) -> Self {
        let mut cdd = Self::power(&CdToc::default());
        cdd.next = Self::first_exchange(first_drive);
        cdd.hock = cdd.next.is_some();
        cdd
    }

    pub(super) fn power(toc: &CdToc) -> Self {
        Self {
            tx: [15; 10],
            rx: [0, 0, 0, 0, 0, 0, 0, 0, 0, 15],
            packet: [0, 0, 0, 0, 0, 0, 0, 0, 0, 15],
            hock: false,
            sending: false,
            receiving: false,
            ssf: false,
            deemphasis: 0,
            gain_target: 1024,
            nibble: 0,
            state: if toc.tracks.is_empty() { 11 } else { 9 },
            format: 0,
            track_query: 0,
            pos: 150,
            target: 0,
            seek_left: 0,
            after_seek: 0,
            audio: false,
            next: None,
            commanded: false,
            sector: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_bus::{CycleKind, Size};

    #[test]
    fn unknown_report_replays_to_the_drive_edge() {
        use crate::{Inspect, Play, RunOutcome, Silent, TableKind, Time};
        use core::num::NonZeroU32;
        // A restored exchange can contain a reserved report selector.
        let build = |id| {
            let mut s = transport(&fixture_toc(), id);
            let drive = &mut s.machine.sys.c.cdd;
            drive.hock = true;
            drive.next = Some(80);
            drive.format = 7;
            drive.state = 0;
            drive.sector = None;
            drive.sending = true;
            drive.tx = [0; 10];
            drive.tx[9] = 15;
            s
        };
        let mut play = build(1);
        let mut exact = build(2);
        let mut inspect = Inspect::trace(Silent, TableKind::Exact);
        inspect.steps = NonZeroU32::MIN;
        let expected = RunOutcome::UnknownHardware {
            cut: Time::drive(80),
            evidence: Unknown::Cdd.evidence(),
        };
        let end = Time::md(1000);
        assert_eq!(play.run_until(&mut Play, end, &mut play.slot()), expected);
        assert_eq!(
            exact.run_until(&mut inspect, end, &mut exact.slot()),
            expected
        );
        assert_eq!(
            super::super::tests::digest(&mut play),
            super::super::tests::digest(&mut exact)
        );
        let mut tools = play.cd_file_tools().unwrap();
        let mut bytes = alloc::vec![0; tools.size_bound()];
        let n = play.save_cd_file(&mut bytes, &mut tools).unwrap();
        let mut copy = build(3);
        copy.load_cd_file(&bytes[..n], &mut tools).unwrap();
        assert_eq!(copy.cut(), Time::drive(80));
        assert_eq!(copy.run_until(&mut Play, end, &mut copy.slot()), expected);
    }
    fn send(drive: &mut Cdd, mut packet: [u8; 10], strict: bool) -> Result<(), Unknown> {
        packet[9] = checksum(&packet);
        for (i, pair) in packet.chunks_exact(2).enumerate() {
            let req = CycleReq {
                kind: CycleKind::Write,
                size: Size::Word,
                data: u32::from(pair[0]) * 256 + u32::from(pair[1]),
                ..CycleReq::default()
            };
            drive.register(0x42 + 2 * u32::try_from(i).unwrap(), &req, 0, strict)?;
        }
        Ok(())
    }

    /// Pins the U-0019 profile phases in absolute drive edges: the
    /// Play/Exact gate cannot see a phase change both modes share.
    #[test]
    fn exchange_phase_nibble_spacing_and_irq_nibble_are_absolute() {
        let toc = CdToc::new(
            alloc::vec![CdTrack {
                start: 0,
                index_one: 150,
                data: true
            }]
            .into_boxed_slice(),
            200,
        )
        .unwrap();
        let hock = CycleReq {
            kind: CycleKind::Write,
            size: Size::Word,
            data: 4,
            ..CycleReq::default()
        };
        for (enable_at, rs0) in [(0, 121_600), (121_600, 121_600), (121_601, 347_392)] {
            let mut drive = Cdd::power(&toc);
            assert_eq!(drive.deadline(), None); // The loaded TOC needs no sector tick.
            drive.register(0x36, &hock, enable_at, false).unwrap();
            for frame in 0..2 {
                for k in 0..10 {
                    let edge = rs0 + frame * 225_792 + k * 616;
                    assert_eq!(drive.deadline(), Some(edge), "RS{k}, frame {frame}");
                    assert_eq!(drive.tick(&toc), Ok(k == 7), "RS{k}, frame {frame}");
                }
            }
        }
    }

    #[test]
    fn seek_acquires_the_audio_track_with_host_clock_disabled() {
        let toc = CdToc::new(
            alloc::vec![
                CdTrack {
                    start: 0,
                    index_one: 150,
                    data: true
                },
                CdTrack {
                    start: 166,
                    index_one: 169,
                    data: false
                }
            ]
            .into_boxed_slice(),
            177,
        )
        .unwrap();
        let mut drive = Cdd::power(&toc);
        let control = |data| CycleReq {
            kind: CycleKind::Write,
            size: Size::Word,
            data,
            ..CycleReq::default()
        };
        drive.register(0x36, &control(4), 0, false).unwrap();
        let seek = [3, 0, 0, 0, 0, 2, 1, 9, 0, 0];
        assert_eq!(send(&mut drive, seek, true), Err(Unknown::Seek));
        send(&mut drive, seek, false).unwrap();
        drive.tick(&toc).unwrap(); // TC9 accepted at first exchange
        assert_eq!((drive.state, drive.packet[1]), (2, 15));
        drive.register(0x36, &control(0), 0, false).unwrap();
        drive.register(0x34, &control(2), 0, false).unwrap();
        for n in 1..=12 {
            assert_eq!(drive.deadline(), Some(n * PERIOD));
            drive.tick(&toc).unwrap();
            assert_eq!(drive.audio, n == 12);
        }
        assert_eq!((drive.pos, drive.state), (169, 1));
        drive.tick(&toc).unwrap();
        assert_eq!(drive.pos, 170);
    }

    /// cd-boot.md §7.1: consensus initial/poll/report packets; stop is single-source G.
    #[test]
    fn no_disc_exchanges_are_command_replies_and_reset_zeroes_them() {
        let toc = CdToc::default();
        let control = CycleReq {
            kind: CycleKind::Write,
            size: Size::Word,
            data: 4,
            ..CycleReq::default()
        };
        let exchange = |drive: &mut Cdd| {
            for _ in 0..10 {
                drive.tick(&toc).unwrap();
            }
            drive.rx
        };
        let zero = [0, 0, 0, 0, 0, 0, 0, 0, 0, 15];
        let empty = [11, 0, 0, 0, 0, 0, 0, 0, 0, 4];
        let mut drive = Cdd::power(&toc);
        drive.register(0x36, &control, 0, false).unwrap();
        assert_eq!(exchange(&mut drive), zero);
        assert_eq!(exchange(&mut drive), zero);
        send(&mut drive, [0; 10], false).unwrap();
        assert_eq!(exchange(&mut drive), empty);
        assert_eq!(exchange(&mut drive), empty);
        let mut report = [0; 10];
        report[0] = 2;
        report[3] = 4;
        send(&mut drive, report, false).unwrap();
        assert_eq!(exchange(&mut drive), empty);
        // Poll/report preserve the prior payload rather than fabricate a TOC.
        drive.packet = [11, 3, 1, 2, 3, 4, 5, 6, 7, 0];
        drive.packet[9] = checksum(&drive.packet);
        let previous = drive.packet;
        send(&mut drive, report, false).unwrap();
        assert_eq!(exchange(&mut drive), previous);
        send(&mut drive, [0; 10], false).unwrap();
        assert_eq!(exchange(&mut drive), previous);
        let mut stop = [0; 10];
        stop[0] = 1;
        send(&mut drive, stop, false).unwrap();
        assert_eq!(exchange(&mut drive), zero);
        assert_eq!(exchange(&mut drive), empty);
        drive.reset(&toc);
        drive.register(0x36, &control, 10 * PERIOD, false).unwrap();
        assert_eq!(exchange(&mut drive), zero);
    }

    pub(super) fn fixture_toc() -> CdToc {
        let t = |start, index_one, data| CdTrack {
            start,
            index_one,
            data,
        };
        let tracks = alloc::vec![t(0, 150, true), t(158, 160, true), t(166, 169, false)];
        CdToc::new(tracks.into_boxed_slice(), 177).unwrap()
    }

    /// cd-boot.md §7.1: reset packets, loaded STOP and TOC replies.
    #[test]
    fn loaded_disc_reports_toc_after_first_command_and_after_stop() {
        let toc = fixture_toc();
        let mut drive = Cdd::power(&toc);
        let control = CycleReq {
            kind: CycleKind::Write,
            size: Size::Word,
            data: 4,
            ..CycleReq::default()
        };
        let exchange = |drive: &mut Cdd| {
            for _ in 0..10 {
                assert_eq!(drive.deadline(), drive.next);
                drive.tick(&toc).unwrap();
            }
            drive.rx
        };
        for first in [0, 10 * PERIOD] {
            if first != 0 {
                drive.reset(&toc);
            }
            drive.register(0x36, &control, first, false).unwrap();
            let zero = [0, 0, 0, 0, 0, 0, 0, 0, 0, 15];
            assert_eq!(exchange(&mut drive), zero);
            assert_eq!(exchange(&mut drive), zero);
            send(&mut drive, [0; 10], false).unwrap();
            let reading_toc = [9, 0, 0, 0, 0, 0, 0, 0, 0, 6];
            assert_eq!(exchange(&mut drive), reading_toc);
            assert_eq!(exchange(&mut drive), reading_toc);

            // The BIOS asks for count, lead-out and track start in this order.
            for (format, track, expected) in [
                (4, 0, [9, 4, 0, 1, 0, 3, 0, 0, 0, 14]),
                (3, 0, [9, 3, 0, 0, 0, 2, 2, 7, 0, 8]),
                (5, 1, [9, 5, 0, 0, 0, 2, 8, 0, 1, 6]),
            ] {
                send(&mut drive, [2, 0, 0, format, 0, track, 0, 0, 0, 0], false).unwrap();
                assert_eq!(exchange(&mut drive), expected);
                send(&mut drive, [0; 10], false).unwrap();
                assert_eq!(exchange(&mut drive), expected);
            }

            send(&mut drive, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0], false).unwrap();
            assert_eq!(exchange(&mut drive), zero);
            assert_eq!(exchange(&mut drive), reading_toc);
        }
    }

    #[test]
    fn admission_requires_materialized_initial_pregap() {
        let error = CdToc::try_new(
            alloc::vec![CdTrack {
                start: 150,
                index_one: 150,
                data: true
            }]
            .into_boxed_slice(),
            200,
        )
        .err()
        .unwrap();
        assert_eq!(
            error,
            "first track must start at frame 0; materialize the initial pregap"
        );
    }

    /// One data track whose lead-out lies beyond every BCD bound under test.
    fn long_toc() -> CdToc {
        let track = CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        };
        CdToc::new(alloc::vec![track].into_boxed_slice(), 400_000).unwrap()
    }

    /// cd-drive.md "Report formats" (consensus rows) and the rule that all
    /// ten nibbles sum to F modulo 16.
    #[test]
    fn report_payloads_follow_the_spec_table() {
        let toc = fixture_toc();
        let mut drive = Cdd::power(&toc);
        let mut report = |state, pos, format, track| {
            (drive.state, drive.pos, drive.format, drive.track_query) = (state, pos, format, track);
            drive.report(&toc).unwrap();
            let sum: u32 = drive.packet.iter().map(|&n| u32::from(n)).sum();
            assert_eq!(sum % 16, 15, "checksum of {:?}", drive.packet);
            (drive.packet, drive.audio)
        };
        // Absolute MSF; RS8 bit 2 marks data. D/M follows playing audio.
        assert_eq!(report(1, 169, 0, 0), ([1, 0, 0, 0, 0, 2, 1, 9, 0, 2], true));
        assert_eq!(report(1, 160, 0, 0).0[..9], [1, 0, 0, 0, 0, 2, 1, 0, 4]);
        assert!(!report(4, 169, 0, 0).1);
        // Track-relative magnitude from INDEX 01, counting down in the pregap.
        assert_eq!(report(4, 167, 1, 0).0[..9], [4, 1, 0, 0, 0, 0, 0, 2, 0]);
        assert_eq!(report(1, 176, 1, 0).0[..9], [1, 1, 0, 0, 0, 0, 0, 7, 0]);
        // The materialized initial gap belongs to track 1; later tracks
        // start at INDEX 00, and lead-out reports AA.
        assert_eq!(report(0, 100, 2, 0).0[..4], [0, 2, 0, 1]);
        assert_eq!(report(0, 158, 2, 0).0[..4], [0, 2, 0, 2]);
        assert_eq!(report(12, 177, 2, 0).0[..4], [12, 2, 10, 10]);
        // Lead-out MSF, then first and last track.
        assert_eq!(report(0, 150, 3, 0).0[..9], [0, 3, 0, 0, 0, 2, 2, 7, 0]);
        assert_eq!(report(0, 150, 4, 0).0[..9], [0, 4, 0, 1, 0, 3, 0, 0, 0]);
        // INDEX 01 of a requested track; RS6 bit 3 marks data, RS8 repeats
        // the units digit, and an absent track reports format F.
        assert_eq!(report(0, 150, 5, 2).0[..9], [0, 5, 0, 0, 0, 2, 9, 0, 2]);
        assert_eq!(report(0, 150, 5, 3).0[..9], [0, 5, 0, 0, 0, 2, 1, 9, 3]);
        assert_eq!(report(0, 150, 5, 4).0[1], 15);
        assert_eq!(report(0, 150, 6, 0).0[..9], [0, 6, 0, 0, 0, 0, 0, 0, 0]);
        // Position unavailable while seeking, open, reading TOC or empty.
        for state in [2, 5, 9, 11] {
            assert_eq!(report(state, 150, 0, 0).0[1], 15, "state {state}");
        }
    }

    fn exec(toc: &CdToc, state: u8, pos: u32, mut tx: [u8; 10]) -> Cdd {
        let mut drive = Cdd::power(toc);
        (drive.state, drive.pos, drive.seek_left) = (state, pos, 5);
        tx[9] = checksum(&tx);
        drive.tx = tx;
        drive.command(toc).unwrap();
        drive
    }

    #[test]
    fn host_tray_events_publish_at_rs0_without_tearing_an_in_flight_reply() {
        let toc = fixture_toc();
        let mut drive = Cdd::power(&toc);
        drive
            .register(
                0x36,
                &CycleReq {
                    kind: CycleKind::Write,
                    size: Size::Word,
                    data: 4,
                    ..CycleReq::default()
                },
                0,
                false,
            )
            .unwrap();
        drive.commanded = true;
        for _ in 0..5 {
            drive.tick(&toc).unwrap();
        }
        let prior = drive.packet;
        drive.tray(&toc, true);
        for _ in 5..10 {
            drive.tick(&toc).unwrap();
        }
        assert_eq!(drive.rx, prior);
        for _ in 0..10 {
            drive.tick(&toc).unwrap();
        }
        assert_eq!(drive.rx[0], 5);
        assert_eq!(drive.rx[9], checksum(&drive.rx));
        let open = drive.packet;
        for _ in 0..5 {
            drive.tick(&toc).unwrap();
        }
        let empty = CdToc::default();
        drive.tray(&empty, false);
        for _ in 5..10 {
            drive.tick(&empty).unwrap();
        }
        assert_eq!(drive.rx, open);
        for _ in 0..10 {
            drive.tick(&empty).unwrap();
        }
        assert_eq!(drive.rx[0], 11);
        assert_eq!(&drive.rx[1..9], &open[1..9]);
        assert_eq!(drive.rx[9], checksum(&drive.rx));
    }

    /// cd-drive.md "Command and status space"; the error states are the
    /// U-0019 placeholder recovery.
    /// disc-media.md §3.2: instant host mechanism, fresh TOC on close (single-source G).
    #[test]
    fn host_tray_mutes_stops_and_reads_the_selected_toc_again() {
        let first = fixture_toc();
        let second = long_toc();
        let mut drive = Cdd::power(&first);
        drive.state = 1;
        drive.audio = true;
        drive.pos = 169;
        drive.tray(&first, true);
        assert!(!drive.audio);
        assert!(drive.sector.is_none());
        drive.reset(&first);
        assert_eq!(drive.state, 5);
        assert!(!drive.commanded);
        assert_eq!(drive.packet, [0, 0, 0, 0, 0, 0, 0, 0, 0, 15]);
        drive.report(&first).unwrap();
        assert_eq!(drive.packet[0], 5);
        let head = drive.pos;
        for op in [0, 1, 2, 3, 4, 6, 7, 8, 9, 10] {
            let mut command = [0; 10];
            command[0] = op;
            send(&mut drive, command, false).unwrap();
            drive.tx[9] = checksum(&drive.tx);
            drive.command(&first).unwrap();
            assert_eq!((drive.state, drive.pos), (5, head));
            drive.sending = false;
        }
        drive.tx = [15; 10]; // malformed packets cannot close a physical open tray
        drive.command(&first).unwrap();
        assert_eq!(drive.state, 5);
        drive.tray(&second, false);
        assert_eq!(drive.state, 9);
        assert_eq!(drive.deadline(), None);
        drive.format = 3;
        drive.report(&second).unwrap();
        let mut expected = [0; 6];
        msf(&mut expected, second.lead_out);
        assert_eq!(drive.packet[2..8], expected);
        drive.tray(&second, true);
        drive.tray(&CdToc::default(), false);
        assert_eq!((drive.state, drive.sector, drive.audio), (11, None, false));
    }

    #[test]
    fn commands_follow_the_spec_table() {
        let toc = fixture_toc();
        let long = long_toc();
        let state =
            |toc: &CdToc, state: u8, pos: u32, tx: [u8; 10]| exec(toc, state, pos, tx).state;
        let mut damaged = exec(&toc, 1, 160, [0; 10]);
        damaged.tx[9] ^= 1;
        damaged.command(&toc).unwrap();
        assert_eq!(damaged.state, 6);
        assert_eq!(state(&toc, 1, 160, [0, 1, 0, 0, 0, 0, 0, 0, 0, 0]), 7);
        let stop = exec(&toc, 2, 160, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!((stop.state, stop.seek_left), (9, 0));
        let select = exec(&toc, 0, 150, [2, 0, 0, 5, 1, 2, 0, 0, 0, 0]);
        assert_eq!((select.format, select.track_query), (5, 12));
        for (op, after) in [(3, 1), (4, 4)] {
            let seek = exec(&toc, 0, 150, [op, 0, 0, 0, 0, 2, 1, 9, 0, 0]);
            let got = (seek.state, seek.target, seek.after_seek, seek.seek_left);
            assert_eq!(got, (2, 169, after, 12));
        }
        // Invalid BCD, seconds, frames, lead-out and an open tray are rejected.
        for tx in [
            [3, 0, 0, 0, 0, 2, 1, 10, 0, 0],
            [3, 0, 0, 0, 6, 0, 0, 0, 0, 0],
            [3, 0, 0, 0, 0, 0, 7, 5, 0, 0],
        ] {
            assert_eq!(state(&long, 0, 150, tx), 7, "{tx:?}");
        }
        assert_eq!(state(&toc, 0, 150, [3, 0, 0, 0, 0, 2, 2, 7, 0, 0]), 7);
        assert_eq!(state(&toc, 5, 150, [3, 0, 0, 0, 0, 2, 1, 9, 0, 0]), 5);
        // Reaffirm a seek-to-pause without losing its destination or countdown.
        let mut seeking = exec(&toc, 1, 200, [4, 0, 0, 0, 0, 1, 7, 0, 0, 0]);
        seeking.tx = [6, 0, 0, 0, 0, 0, 0, 0, 0, 9];
        seeking.command(&toc).unwrap();
        assert_eq!(
            (
                seeking.state,
                seeking.target,
                seeking.after_seek,
                seeking.seek_left
            ),
            (2, 145, 4, 12)
        );
        seeking.sector = Some(0);
        for _ in 0..12 {
            seeking.tick(&toc).unwrap();
        }
        assert_eq!((seeking.state, seeking.pos, seeking.sector), (4, 145, None));

        // The usual play/pause commands still apply in settled states.
        assert_eq!(state(&toc, 1, 160, [6, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 4);
        assert_eq!(state(&toc, 4, 160, [7, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 1);
        assert_eq!(state(&toc, 0, 160, [6, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 8);
        assert_eq!(state(&toc, 0, 160, [7, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 8);
        let scan = exec(&toc, 0, 160, [9, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!((scan.state, scan.after_seek), (3, 9));
        assert_eq!(state(&toc, 5, 160, [8, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 5);
        assert_eq!(state(&toc, 5, 160, [12, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 9);
        let empty = CdToc::default();
        assert_eq!(state(&empty, 5, 150, [12, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 11);
        let open = exec(&toc, 2, 160, [13, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!((open.state, open.seek_left), (5, 0));
    }

    /// One sector per frame while playing, lead-out on the last frame, the
    /// single-source G scan step of 30 sectors, and idle TOC timing.
    #[test]
    fn sector_clock_moves_the_head() {
        let toc = fixture_toc();
        let long = long_toc();
        let at = |toc: &CdToc, state: u8, after_seek: u8, pos: u32| {
            let mut drive = Cdd::power(toc);
            (drive.state, drive.after_seek, drive.pos) = (state, after_seek, pos);
            drive.sector = Some(0);
            drive.tick(toc).unwrap();
            drive
        };
        let play = at(&toc, 1, 0, 175);
        assert_eq!(
            (play.pos, play.state, play.sector, play.audio),
            (176, 1, Some(PERIOD), true)
        );
        let end = at(&toc, 1, 0, 176);
        assert_eq!((end.pos, end.state, end.sector), (177, 12, None));
        assert_eq!(at(&long, 3, 8, 150).pos, 180);
        assert_eq!(at(&long, 3, 9, 300).pos, 270);
        let scan_end = at(&toc, 3, 8, 160);
        assert_eq!(
            (scan_end.pos, scan_end.state, scan_end.audio),
            (177, 12, false)
        );
        // The guest close acknowledges once, without starting the sector clock.
        let mut close = Cdd::power(&toc);
        (close.state, close.hock, close.next, close.sending) = (5, true, Some(FIRST), true);
        close.tx = [12, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        close.tx[9] = checksum(&close.tx);
        assert_eq!(close.tick(&toc), Ok(false));
        assert_eq!((close.state, close.sector, close.packet[0]), (9, None, 0));
        // DRS falls after RS9 until the next exchange.
        for _ in 1..10 {
            assert!(close.receiving);
            close.tick(&toc).unwrap();
        }
        assert!(!close.receiving);
        assert_eq!(close.deadline(), Some(FIRST + PERIOD));
        close.tick(&toc).unwrap();
        assert_eq!(close.packet[0], 9);
    }

    /// `$FF8036` and the command words (H pp. 32-33, SDM, official).
    #[test]
    fn mailbox_control_and_command_registers() {
        let toc = fixture_toc();
        let req = |kind, size, addr, data| CycleReq {
            kind,
            size,
            addr,
            data,
            ..CycleReq::default()
        };
        let write = |data| req(CycleKind::Write, Size::Word, 0, data);
        let read = req(CycleKind::Read, Size::Word, 0, 0);
        let mut drive = Cdd::power(&toc);
        (drive.audio, drive.sending, drive.receiving) = (true, true, true);
        assert_eq!(drive.register(0x36, &read, 0, false), Ok(3));
        drive.register(0x36, &write(4), 0, false).unwrap();
        assert!(
            !drive.sending && !drive.receiving,
            "writing 0 terminates DTS and DRS"
        );
        drive.receiving = true;
        assert_eq!(drive.register(0x36, &write(6), 0, false), Ok(6));
        assert!(drive.receiving);
        drive.audio = false;
        assert_eq!(drive.register(0x36, &read, 0, false), Ok(0x106));
        drive.nibble = 5;
        assert_eq!(drive.register(0x36, &write(0), 0, true), Err(Unknown::Cdd));
        drive.register(0x36, &write(0), 0, false).unwrap();
        assert_eq!(
            (drive.nibble, drive.next, drive.receiving),
            (0, None, false)
        );
        // SSF is bit 1 of the fader word.
        drive.register(0x34, &write(2), 0, false).unwrap();
        assert!(drive.ssf);
        drive.register(0x34, &write(1), 0, false).unwrap();
        assert!(!drive.ssf);
        // One nibble per byte lane; only a low-byte TC9 write sends.
        drive.register(0x42, &write(0xffff), 0, false).unwrap();
        assert_eq!(drive.tx[..2], [15, 15]);
        drive.register(0x42, &write(0), 0, false).unwrap();
        let upper = req(CycleKind::Write, Size::Byte, 0xff_804a, 0);
        drive.register(0x4a, &upper, 0, false).unwrap();
        assert!(!drive.sending);
        for (tc0, tc3) in [(5, 0), (2, 7)] {
            drive.tx[0] = tc0;
            drive.tx[3] = tc3;
            assert_eq!(drive.register(0x4a, &write(0), 0, false), Err(Unknown::Cdd));
        }
        drive.tx[0] = 4;
        assert_eq!(drive.register(0x4a, &write(0), 0, true), Err(Unknown::Seek));
        drive.register(0x4a, &write(0), 0, false).unwrap();
        assert!(drive.sending);
        assert_eq!(drive.register(0x42, &write(0), 0, false), Err(Unknown::Cdd));
    }

    pub(super) fn transport(toc: &CdToc, id: u64) -> crate::System<crate::MdCd> {
        transport_with(toc, id, super::super::tests::loop_rom())
    }

    fn transport_with(
        toc: &CdToc,
        id: u64,
        rom: alloc::vec::Vec<u8>,
    ) -> crate::System<crate::MdCd> {
        crate::System::<crate::MdCd>::power_on_cd_transport(
            crate::Board::EARLY_NTSC,
            rom.into_boxed_slice(),
            0,
            false,
            core::num::NonZeroU64::new(id).unwrap(),
            super::super::WordRamProfile::default(),
            0,
            toc.clone(),
        )
        .unwrap()
    }

    /// RS7 requests level 4 only through IEN4 (`$FF8033` bit 4), and one
    /// RS7 is one request: an acknowledge leaves nothing pending until the
    /// next exchange.
    #[test]
    fn drive_interrupt_needs_ien4_and_is_one_request() {
        use crate::{Play, RunOutcome, Time};
        let toc = fixture_toc();
        for ien4 in [false, true] {
            let mut s = transport(&toc, 1);
            let board = &mut s.machine.sys;
            (board.c.cdd.hock, board.c.cdd.next) = (true, Some(FIRST));
            let mask = CycleReq {
                kind: CycleKind::Write,
                size: Size::Word,
                data: u32::from(ien4) * 16,
                ..CycleReq::default()
            };
            let port = super::super::gate::Port::Sub;
            board.c.gate.register(port, 0x32, &mask, 0).unwrap();
            let drive = board.config.drive;
            let after_rs7 = Time::md(drive.md_ceiling(FIRST + 7 * STEP) + 64);
            assert_eq!(
                s.run_until(&mut Play, after_rs7, &mut s.slot()),
                RunOutcome::Reached(after_rs7)
            );
            assert_eq!(s.machine.sys.c.gate.level(), if ien4 { 4 } else { 0 });
            // A request while masked is not latched for a later enable.
            let enable = CycleReq { data: 16, ..mask };
            s.machine
                .sys
                .c
                .gate
                .register(port, 0x32, &enable, 0)
                .unwrap();
            assert_eq!(s.machine.sys.c.gate.level(), if ien4 { 4 } else { 0 });
            s.machine.sys.c.gate.iack(4);
            let before_next = Time::md(drive.md_ceiling(FIRST + PERIOD) - 1);
            assert_eq!(
                s.run_until(&mut Play, before_next, &mut s.slot()),
                RunOutcome::Reached(before_next)
            );
            assert_eq!(s.machine.sys.c.gate.level(), 0);
        }
    }

    /// A run ends with every drive edge before its cut applied, so a File
    /// taken there is valid. An image whose drive deadline lies behind its
    /// cut is rejected.
    #[test]
    fn drive_edges_before_a_cut_are_applied_and_checked_on_load() {
        use crate::{Composition, MdCd, Play, RunOutcome, Time};
        use top_state::file::FileMachine;
        let toc = fixture_toc();
        let mut s = transport(&toc, 1);
        (s.machine.sys.c.cdd.hock, s.machine.sys.c.cdd.next) = (true, Some(80));
        let cut = Time::md(s.machine.sys.config.drive.md_ceiling(80));
        assert_eq!(
            s.run_until(&mut Play, cut, &mut s.slot()),
            RunOutcome::Reached(cut)
        );
        let drive = &s.machine.sys.c.cdd;
        assert_eq!((drive.nibble, drive.next), (1, Some(80 + STEP)));
        let mut tools = s.cd_file_tools().unwrap();
        let mut bytes = alloc::vec![0; tools.size_bound()];
        let n = s.save_cd_file(&mut bytes, &mut tools).unwrap();
        let mut copy = transport(&toc, 2);
        copy.load_cd_file(&bytes[..n], &mut tools).unwrap();
        let config = &s.machine.sys.config;
        let mut image = MdCd::scalar_seed(&s.machine.sys);
        assert!(super::super::CdMachine::validate_image(&image, config, cut).is_ok());
        image.board.cdd.next = Some(80);
        assert!(super::super::CdMachine::validate_image(&image, config, cut).is_err());
        // HOCK and a scheduled exchange go together; the seek continuation
        // is play, pause or scan.
        let seed = MdCd::scalar_seed(&s.machine.sys);
        for forge in [|d: &mut Cdd| d.next = None, |d: &mut Cdd| d.after_seek = 2] {
            let mut image = seed;
            forge(&mut image.board.cdd);
            assert!(
                <super::super::CdMachine as top_state::Stateful>::validate(&image, config).is_err()
            );
        }
    }

    /// A Sub stopped at mask 0 wakes on every RS7 and counts it. Play cut on
    /// both sides of every drive edge of two exchanges matches one-step
    /// Exact cut at the same instants, a File reload and an uncut run.
    #[test]
    fn stopped_sub_wakes_on_rs7_across_drive_edge_cuts() {
        use crate::{Inspect, Play, RunOutcome, Silent, TableKind, Time};
        use core::num::NonZeroU32;
        let toc = fixture_toc();
        let build = |id| {
            // Main: MOVE.B #1,$A12001 releases the Sub; BRA.S *.
            let mut rom = super::super::tests::loop_rom();
            rom[0x100..0x10a].copy_from_slice(&[0x13, 0xfc, 0, 1, 0, 0xa1, 0x20, 1, 0x60, 0xfe]);
            let mut s = transport_with(&toc, id, rom);
            let sub: [(usize, &[u16]); 4] = [
                (0, &[0x0007, 0xfff0, 0, 0x0200]),
                (0x70, &[0, 0x0300]),
                // MOVE.W #$10,$FF8032 (IEN4); MOVE.W #4,$FF8036 (HOCK);
                // STOP #$2000; BRA.S to the STOP.
                (
                    0x200,
                    &[
                        0x33fc, 0x0010, 0x00ff, 0x8032, 0x33fc, 0x0004, 0x00ff, 0x8036, 0x4e72,
                        0x2000, 0x60fa,
                    ],
                ),
                // ADDQ.W #1,$0400.W; RTE.
                (0x300, &[0x5278, 0x0400, 0x4e73]),
            ];
            for (at, words) in sub {
                for (i, word) in words.iter().enumerate() {
                    assert!(s.machine.sys.c.ram.set16(at + 2 * i, *word));
                }
            }
            s
        };
        let mut play = build(1);
        let mut exact = build(2);
        let mut uncut = build(3);
        let mut inspect = Inspect::trace(Silent, TableKind::Exact);
        inspect.steps = NonZeroU32::MIN;
        let drive = play.machine.sys.config.drive;
        let mut cuts: alloc::vec::Vec<u64> = (0..2)
            .flat_map(|k| (0..10).map(move |i| FIRST + k * PERIOD + i * STEP))
            .flat_map(|edge| {
                let c = drive.md_ceiling(edge);
                [c - 1, c, c + 1]
            })
            .collect();
        let end = drive.md_ceiling(FIRST + 2 * PERIOD) - 1;
        cuts.push(end);
        for (i, md) in cuts.into_iter().enumerate() {
            let cut = Time::md(md);
            assert_eq!(
                play.run_until(&mut Play, cut, &mut play.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact.run_until(&mut inspect, cut, &mut exact.slot()),
                RunOutcome::Reached(cut)
            );
            let tests = super::super::tests::digest;
            assert_eq!(tests(&mut play), tests(&mut exact), "cut {md}");
            if i % 5 == 4 {
                let mut tools = play.cd_file_tools().unwrap();
                let mut bytes = alloc::vec![0; tools.size_bound()];
                let n = play.save_cd_file(&mut bytes, &mut tools).unwrap();
                play = build(10 + md);
                play.load_cd_file(&bytes[..n], &mut tools).unwrap();
            }
        }
        let cut = Time::md(end);
        assert_eq!(
            uncut.run_until(&mut Play, cut, &mut uncut.slot()),
            RunOutcome::Reached(cut)
        );
        let digest = super::super::tests::digest;
        assert_eq!(digest(&mut play), digest(&mut uncut));
        assert_eq!(play.machine.sys.c.ram.bytes()[0x400..0x402], [0, 2]);
    }

    #[test]
    fn ngcd_admission_rejects_a_noncanonical_program_origin() {
        use crate::ngcd::{Disc, DiscAdmissionError};
        let track = CdTrack {
            start: 0,
            index_one: 150,
            data: false,
        };
        let mut media = CdMedia::try_new(Box::new([track]), 152).unwrap();
        // Exercise the NGCD boundary independently of the shared constructor.
        media.tracks[0].index_one = 151;
        assert!(matches!(
            Disc::new(media),
            Err(DiscAdmissionError::ProgramOrigin { absolute: 151 })
        ));
    }

    /// Track 1 starts its program at INDEX 01 = 00:02:00, INDEX 00 never
    /// follows INDEX 01, and each INDEX 01 precedes the next track and the
    /// lead-out.
    #[test]
    fn toc_rejects_inconsistent_layouts() {
        let t = |start, index_one| CdTrack {
            start,
            index_one,
            data: true,
        };
        let toc =
            |tracks: alloc::vec::Vec<CdTrack>, end| CdToc::new(tracks.into_boxed_slice(), end);
        assert!(toc(alloc::vec![t(0, 150), t(158, 160)], 170).is_some());
        assert!(toc(alloc::vec![t(0, 151)], 170).is_none());
        assert!(toc(alloc::vec![t(0, 150), t(161, 160)], 170).is_none());
        assert!(toc(alloc::vec![t(0, 150), t(150, 160)], 170).is_none());
        assert!(toc(alloc::vec![t(0, 150), t(158, 170)], 170).is_none());
    }
}

#[cfg(test)]
#[path = "cdd_media_tests.rs"]
mod media_tests;

#[cfg(test)]
#[path = "cdd_player_tests.rs"]
mod player_tests;
