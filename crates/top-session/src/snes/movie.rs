// SPDX-License-Identifier: MPL-2.0
//! Deterministic input recording and replay for [`super::SnesSession`].
//!
//! Movies bind the complete [`SnesReplayIdentity`] (board row, clocks, mapper,
//! IPL kind and SHA-256, power-on policy/seed, normalized media digest, initial
//! SRAM digest, controller/multitap wiring, and cheat/enhancement flags) along
//! with a starting `File` checkpoint and timestamped input entries using explicit
//! stable wire tags (ADR-0003 §10, ADR-0028 §8).

use alloc::vec::Vec;
use core::cmp::Ordering;
use top_core::snes::{
    Board, IplIdentity, RtcBootPolicy, RtcChipKind, RtcPersistRecord, cart::Mapper,
};
use top_host_api::{
    CoreSession, DomainId, EventError, StateContext, StateError, StateSource, Time,
    clock::{CivilTime, ClockAct},
};

use super::{
    SnesFirmwareClass, SnesGunInput, SnesMouseInput, SnesPeripheral, SnesReplayIdentity,
    SnesSession,
};

const MAGIC: &[u8; 8] = b"TOPSNESM";
const VERSION: u16 = 2;

const TAG_PAD: u8 = 0x01;
const TAG_PORT2_MULTITAP: u8 = 0x02;
const TAG_MULTITAP_PAD: u8 = 0x03;
const TAG_RESET: u8 = 0x04;
const TAG_PERIPHERAL: u8 = 0x05;
const TAG_MOUSE: u8 = 0x06;
const TAG_GUN: u8 = 0x07;
const TAG_CLOCK: u8 = 0x08;

/// One deterministic guest-visible SNES input event with explicit stable wire tags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesInputEvent {
    /// Standard pad on port `0` or `1` (`None` = disconnected).
    Pad { port: u8, buttons: Option<u16> },
    /// Attach or detach the Port-2 Super Multitap.
    Port2Multitap { enabled: bool },
    /// Pad plugged into Port-2 Super Multitap sub-port `0..4` (`None` = disconnected).
    MultitapPad { subport: u8, buttons: Option<u16> },
    /// Select a physical device on port 0 or 1.
    Peripheral { port: u8, kind: SnesPeripheral },
    /// Add raw mouse motion and update its button levels.
    Mouse { port: u8, input: SnesMouseInput },
    /// Set aim and buttons for a Port-2 gun.
    Gun {
        secondary: bool,
        input: SnesGunInput,
    },
    /// Console warm reset button.
    Reset,
    /// The player changed the clocks (ADR-0069 A5).
    Clock(ClockAct),
}

/// One timestamped movie entry recorded at acceptance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesMovieEntry {
    /// Canonical cut at which the session accepted this input.
    pub cut: Time,
    /// Target edge at which the input takes effect.
    pub at: Time,
    pub event: SnesInputEvent,
}

/// Error decoding a serialized [`SnesMovie`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesMovieError {
    BadMagic,
    UnsupportedVersion(u16),
    Truncated,
    InvalidTag(u8),
    InvalidDomain(u8),
    InvalidBoard(u8),
    InvalidMapper(u8),
    InvalidRtc,
    TrailingBytes,
}

/// Complete SNES input recording: replay identity, starting File checkpoint,
/// and ordered input entries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesMovie {
    pub identity: SnesReplayIdentity,
    pub checkpoint: Vec<u8>,
    pub entries: Vec<SnesMovieEntry>,
}

impl SnesMovie {
    /// Restore the movie's starting cut after verifying complete replay identity.
    ///
    /// # Errors
    /// Refuses an identity mismatch before mutating the session, or propagates
    /// `File` load errors.
    pub fn restore_start(&self, session: &mut SnesSession) -> Result<(), StateError> {
        if self.identity != *session.replay_identity() {
            return Err(StateError::Incompatible);
        }
        session.load_state(StateContext::File, StateSource::Bytes(&self.checkpoint))
    }

    /// Feed all inputs recorded for the session's current cut, advancing
    /// `cursor`. Call once before each field during replay or `Verify`.
    ///
    /// # Errors
    /// Refuses an identity mismatch, an entry already passed by the current
    /// cut, or an event rejected by the session.
    pub fn replay_due(
        &self,
        session: &mut SnesSession,
        cursor: &mut usize,
    ) -> Result<(), EventError> {
        // The checkpoint verifies the starting topology. Entries may change it.
        let mut current = session.replay_identity().clone();
        current.multitap_port2 = self.identity.multitap_port2;
        current.peripherals = self.identity.peripherals;
        if self.identity != current {
            return Err(EventError::Refused);
        }
        let cut = session.cut();
        let grid = session.board().clocks();
        while let Some(entry) = self.entries.get(*cursor) {
            let Some(ord) = grid.compare(entry.cut, cut) else {
                return Err(EventError::Unsupported);
            };
            match ord {
                Ordering::Less => return Err(EventError::Past),
                Ordering::Greater => break,
                Ordering::Equal => {
                    session.apply_recorded_input(entry.at, entry.event)?;
                    *cursor += 1;
                }
            }
        }
        Ok(())
    }

    /// Serialize this movie to a deterministic big-endian binary blob.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(256 + self.checkpoint.len() + self.entries.len() * 24);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_be_bytes());
        encode_identity(&self.identity, &mut out);
        let cp_len = u32::try_from(self.checkpoint.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&cp_len.to_be_bytes());
        out.extend_from_slice(&self.checkpoint);
        let entry_len = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&entry_len.to_be_bytes());
        for entry in &self.entries {
            encode_time(entry.cut, &mut out);
            encode_time(entry.at, &mut out);
            encode_event(entry.event, &mut out);
        }
        out
    }

    /// Deserialize a movie from bytes produced by [`Self::encode`].
    ///
    /// # Errors
    /// Rejects malformed headers, unsupported versions, invalid enum tags,
    /// truncated payloads, or trailing garbage.
    pub fn decode(bytes: &[u8]) -> Result<Self, SnesMovieError> {
        let mut r = Reader { bytes, pos: 0 };
        if r.take(8)? != MAGIC {
            return Err(SnesMovieError::BadMagic);
        }
        let version = r.u16()?;
        if !matches!(version, 1 | VERSION) {
            return Err(SnesMovieError::UnsupportedVersion(version));
        }
        let identity = decode_identity(&mut r, version)?;
        let cp_len = usize::try_from(r.u32()?).map_err(|_| SnesMovieError::Truncated)?;
        let checkpoint = r.take(cp_len)?.to_vec();
        let count = usize::try_from(r.u32()?).map_err(|_| SnesMovieError::Truncated)?;
        let mut entries = Vec::with_capacity(count.min(4096));
        for _ in 0..count {
            let cut = decode_time(&mut r)?;
            let at = decode_time(&mut r)?;
            let event = decode_event(&mut r, version)?;
            entries.push(SnesMovieEntry { cut, at, event });
        }
        if r.pos != r.bytes.len() {
            return Err(SnesMovieError::TrailingBytes);
        }
        Ok(Self {
            identity,
            checkpoint,
            entries,
        })
    }
}

fn encode_identity(id: &SnesReplayIdentity, out: &mut Vec<u8>) {
    out.extend_from_slice(&id.machine_fingerprint);
    out.extend_from_slice(&id.behaviour_epoch.to_be_bytes());
    out.extend_from_slice(&id.schema_digest.to_be_bytes());
    out.push(encode_board(id.board));
    out.push(id.mapper.identity());
    let (ipl_kind, ipl_sha256) = match id.ipl {
        IplIdentity::OpenIpl(hash) => (0u8, hash),
        IplIdentity::StockIpl(hash) => (1u8, hash),
    };
    out.push(ipl_kind);
    out.extend_from_slice(&ipl_sha256);
    out.extend_from_slice(&id.power_seed.to_be_bytes());
    out.push(id.power_profile);
    out.extend_from_slice(&id.normalized_media_sha256);
    out.extend_from_slice(&id.initial_sram_sha256);
    out.push(u8::from(id.multitap_port2));
    out.extend(id.peripherals.map(encode_peripheral));
    out.push(u8::from(id.cheats_active));
    out.push(u8::from(id.machine_altering_active));
    if let Some(policy) = id.rtc_boot {
        encode_rtc(policy, out);
    }
}

fn decode_identity(r: &mut Reader<'_>, version: u16) -> Result<SnesReplayIdentity, SnesMovieError> {
    let mut machine_fingerprint = [0u8; 16];
    machine_fingerprint.copy_from_slice(r.take(16)?);
    let behaviour_epoch = r.u32()?;
    let schema_digest = r.u64()?;
    let board = decode_board(r.u8()?)?;
    let mapper = decode_mapper(r.u8()?)?;
    let ipl_kind = r.u8()?;
    let mut ipl_sha256 = [0u8; 32];
    ipl_sha256.copy_from_slice(r.take(32)?);
    let (ipl, firmware) = match ipl_kind {
        0 => (IplIdentity::OpenIpl(ipl_sha256), SnesFirmwareClass::OpenIpl),
        1 => (
            IplIdentity::StockIpl(ipl_sha256),
            SnesFirmwareClass::StockIpl,
        ),
        other => return Err(SnesMovieError::InvalidTag(other)),
    };
    let power_seed = r.u64()?;
    let power_profile = r.u8()?;
    let mut normalized_media_sha256 = [0u8; 32];
    normalized_media_sha256.copy_from_slice(r.take(32)?);
    let mut initial_sram_sha256 = [0u8; 32];
    initial_sram_sha256.copy_from_slice(r.take(32)?);
    let multitap_port2 = decode_bool(r.u8()?)?;
    let peripherals = if version >= 2 {
        let a = decode_peripheral(r.u8()?)?;
        let b = decode_peripheral(r.u8()?)?;
        if !matches!(a, SnesPeripheral::Pad | SnesPeripheral::Mouse) {
            return Err(SnesMovieError::InvalidTag(encode_peripheral(a)));
        }
        if (b == SnesPeripheral::Multitap) != multitap_port2 {
            return Err(SnesMovieError::InvalidTag(encode_peripheral(b)));
        }
        [a, b]
    } else {
        [
            SnesPeripheral::Pad,
            if multitap_port2 {
                SnesPeripheral::Multitap
            } else {
                SnesPeripheral::Pad
            },
        ]
    };
    let cheats_active = decode_bool(r.u8()?)?;
    let machine_altering_active = decode_bool(r.u8()?)?;
    let rtc_boot = match mapper {
        Mapper::Spc7110 { rtc: true } => Some(decode_rtc(r, RtcChipKind::EpsonRtc4513)?),
        Mapper::SharpRtc => Some(decode_rtc(r, RtcChipKind::SharpSrtc)?),
        _ => None,
    };
    Ok(SnesReplayIdentity {
        machine_fingerprint,
        behaviour_epoch,
        schema_digest,
        board,
        mapper,
        ipl,
        firmware,
        power_seed,
        power_profile,
        normalized_media_sha256,
        initial_sram_sha256,
        rtc_boot,
        multitap_port2,
        peripherals,
        cheats_active,
        machine_altering_active,
    })
}

fn encode_rtc(policy: RtcBootPolicy, out: &mut Vec<u8>) {
    match policy {
        RtcBootPolicy::FactoryCold => out.push(0),
        RtcBootPolicy::FixedEpoch => out.push(1),
        RtcBootPolicy::ExplicitSeed {
            record,
            offline_elapsed_secs,
        } => {
            out.push(2);
            out.push(record.version);
            out.extend_from_slice(&record.nibbles);
            out.extend_from_slice(&record.subsecond_ticks.to_be_bytes());
            out.extend_from_slice(&offline_elapsed_secs.to_be_bytes());
        }
    }
}

fn decode_rtc(r: &mut Reader<'_>, chip: RtcChipKind) -> Result<RtcBootPolicy, SnesMovieError> {
    match r.u8()? {
        0 => Ok(RtcBootPolicy::FactoryCold),
        1 => Ok(RtcBootPolicy::FixedEpoch),
        2 => {
            let version = r.u8()?;
            let mut nibbles = [0; 16];
            nibbles.copy_from_slice(r.take(16)?);
            let record = RtcPersistRecord {
                version,
                chip,
                nibbles,
                subsecond_ticks: r.u16()?,
            };
            if !record.valid_for(chip) {
                return Err(SnesMovieError::InvalidRtc);
            }
            Ok(RtcBootPolicy::ExplicitSeed {
                record,
                offline_elapsed_secs: r.u64()?,
            })
        }
        other => Err(SnesMovieError::InvalidTag(other)),
    }
}

const fn encode_board(board: Board) -> u8 {
    match board {
        Board::Ntsc3Chip213 => 0,
        Board::NtscShvc111 => 1,
        Board::NtscShvc211 => 2,
        Board::Ntsc3Chip212 => 3,
        Board::Ntsc1Chip213 => 4,
        Board::NtscJr213 => 5,
        Board::Ntsc3Chip21332040 => 6,
        Board::Pal3Chip213 => 7,
        Board::Pal1Chip213 => 8,
        Board::Pal3Chip21332040 => 9,
    }
}

const fn decode_board(tag: u8) -> Result<Board, SnesMovieError> {
    match tag {
        0 => Ok(Board::Ntsc3Chip213),
        1 => Ok(Board::NtscShvc111),
        2 => Ok(Board::NtscShvc211),
        3 => Ok(Board::Ntsc3Chip212),
        4 => Ok(Board::Ntsc1Chip213),
        5 => Ok(Board::NtscJr213),
        6 => Ok(Board::Ntsc3Chip21332040),
        7 => Ok(Board::Pal3Chip213),
        8 => Ok(Board::Pal1Chip213),
        9 => Ok(Board::Pal3Chip21332040),
        other => Err(SnesMovieError::InvalidBoard(other)),
    }
}

const fn decode_mapper(tag: u8) -> Result<Mapper, SnesMovieError> {
    match tag {
        0 => Ok(Mapper::LoRom {
            lower_rom: false,
            full_sram: false,
        }),
        1 => Ok(Mapper::LoRom {
            lower_rom: true,
            full_sram: false,
        }),
        2 => Ok(Mapper::LoRom {
            lower_rom: false,
            full_sram: true,
        }),
        3 => Ok(Mapper::LoRom {
            lower_rom: true,
            full_sram: true,
        }),
        4 => Ok(Mapper::HiRom),
        5 => Ok(Mapper::ExHiRom),
        0x20 => Ok(Mapper::Sa1 { battery: false }),
        0x21 => Ok(Mapper::Sa1 { battery: true }),
        0x50 => Ok(Mapper::Sdd1),
        0x51 => Ok(Mapper::Spc7110 { rtc: false }),
        0x52 => Ok(Mapper::Spc7110 { rtc: true }),
        0x53 => Ok(Mapper::Obc1 { mirrors: false }),
        0x54 => Ok(Mapper::Obc1 { mirrors: true }),
        0x55 => Ok(Mapper::SharpRtc),
        other => {
            if let Some(mapper) = Mapper::from_cx4_identity(other) {
                Ok(mapper)
            } else if let Some(mapper) = Mapper::from_super_fx_identity(other) {
                Ok(mapper)
            } else if let Some(mapper) = Mapper::from_st018_identity(other) {
                Ok(mapper)
            } else if let Some(mapper) = Mapper::from_bsx_identity(other) {
                Ok(mapper)
            } else if let Some(mapper) = Mapper::from_sufami_turbo_identity(other) {
                Ok(mapper)
            } else if let Some(mapper) = Mapper::from_sgb_identity(other) {
                Ok(mapper)
            } else {
                Err(SnesMovieError::InvalidMapper(other))
            }
        }
    }
}

const fn decode_bool(tag: u8) -> Result<bool, SnesMovieError> {
    match tag {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(SnesMovieError::InvalidTag(other)),
    }
}

fn encode_time(time: Time, out: &mut Vec<u8>) {
    let domain = match time.domain {
        DomainId::SnesMaster => 10u8,
        DomainId::SnesApu => 11u8,
        _ => 0xFFu8,
    };
    out.push(domain);
    out.extend_from_slice(&time.edge.to_be_bytes());
}

fn decode_time(r: &mut Reader<'_>) -> Result<Time, SnesMovieError> {
    let domain = match r.u8()? {
        10 => DomainId::SnesMaster,
        11 => DomainId::SnesApu,
        other => return Err(SnesMovieError::InvalidDomain(other)),
    };
    let edge = r.u64()?;
    Ok(Time { domain, edge })
}

fn encode_opt_u16(value: Option<u16>, out: &mut Vec<u8>) {
    match value {
        None => out.push(0),
        Some(bits) => {
            out.push(1);
            out.extend_from_slice(&bits.to_be_bytes());
        }
    }
}

fn decode_opt_u16(r: &mut Reader<'_>) -> Result<Option<u16>, SnesMovieError> {
    match r.u8()? {
        0 => Ok(None),
        1 => Ok(Some(r.u16()?)),
        other => Err(SnesMovieError::InvalidTag(other)),
    }
}

fn encode_event(event: SnesInputEvent, out: &mut Vec<u8>) {
    match event {
        SnesInputEvent::Pad { port, buttons } => {
            out.push(TAG_PAD);
            out.push(port);
            encode_opt_u16(buttons, out);
        }
        SnesInputEvent::Port2Multitap { enabled } => {
            out.push(TAG_PORT2_MULTITAP);
            out.push(u8::from(enabled));
        }
        SnesInputEvent::MultitapPad { subport, buttons } => {
            out.push(TAG_MULTITAP_PAD);
            out.push(subport);
            encode_opt_u16(buttons, out);
        }
        SnesInputEvent::Reset => out.push(TAG_RESET),
        SnesInputEvent::Peripheral { port, kind } => {
            out.extend([TAG_PERIPHERAL, port, encode_peripheral(kind)]);
        }
        SnesInputEvent::Mouse { port, input } => {
            out.extend([TAG_MOUSE, port]);
            encode_mouse(input, out);
        }
        SnesInputEvent::Gun { secondary, input } => {
            out.extend([TAG_GUN, u8::from(secondary)]);
            encode_gun(input, out);
        }
        SnesInputEvent::Clock(act) => {
            let (tag, seconds) = match act {
                ClockAct::Set(date) => (1, date.seconds()),
                ClockAct::Advance(seconds) => (2, seconds),
            };
            out.extend([TAG_CLOCK, tag]);
            out.extend(seconds.to_be_bytes());
        }
    }
}

fn decode_event(r: &mut Reader<'_>, version: u16) -> Result<SnesInputEvent, SnesMovieError> {
    match r.u8()? {
        TAG_PAD => Ok(SnesInputEvent::Pad {
            port: r.u8()?,
            buttons: decode_opt_u16(r)?,
        }),
        TAG_PORT2_MULTITAP => Ok(SnesInputEvent::Port2Multitap {
            enabled: decode_bool(r.u8()?)?,
        }),
        TAG_MULTITAP_PAD => Ok(SnesInputEvent::MultitapPad {
            subport: r.u8()?,
            buttons: decode_opt_u16(r)?,
        }),
        TAG_RESET => Ok(SnesInputEvent::Reset),
        TAG_PERIPHERAL if version >= 2 => Ok(SnesInputEvent::Peripheral {
            port: r.u8()?,
            kind: decode_peripheral(r.u8()?)?,
        }),
        TAG_MOUSE if version >= 2 => Ok(SnesInputEvent::Mouse {
            port: r.u8()?,
            input: r.mouse()?,
        }),
        TAG_GUN if version >= 2 => Ok(SnesInputEvent::Gun {
            secondary: decode_bool(r.u8()?)?,
            input: r.gun()?,
        }),
        TAG_CLOCK if version >= 2 => {
            let tag = r.u8()?;
            let seconds = r.u64()?;
            Ok(SnesInputEvent::Clock(match tag {
                1 => ClockAct::Set(CivilTime::new(seconds).ok_or(SnesMovieError::InvalidRtc)?),
                2 => ClockAct::Advance(seconds),
                other => return Err(SnesMovieError::InvalidTag(other)),
            }))
        }
        other => Err(SnesMovieError::InvalidTag(other)),
    }
}

const fn encode_peripheral(kind: SnesPeripheral) -> u8 {
    match kind {
        SnesPeripheral::Pad => 0,
        SnesPeripheral::Multitap => 1,
        SnesPeripheral::Mouse => 2,
        SnesPeripheral::SuperScope => 3,
        SnesPeripheral::Justifier => 4,
        SnesPeripheral::DualJustifier => 5,
    }
}

const fn decode_peripheral(tag: u8) -> Result<SnesPeripheral, SnesMovieError> {
    match tag {
        0 => Ok(SnesPeripheral::Pad),
        1 => Ok(SnesPeripheral::Multitap),
        2 => Ok(SnesPeripheral::Mouse),
        3 => Ok(SnesPeripheral::SuperScope),
        4 => Ok(SnesPeripheral::Justifier),
        5 => Ok(SnesPeripheral::DualJustifier),
        other => Err(SnesMovieError::InvalidTag(other)),
    }
}

pub(super) fn encode_mouse(input: SnesMouseInput, out: &mut Vec<u8>) {
    out.extend(input.dx.to_be_bytes());
    out.extend(input.dy.to_be_bytes());
    out.push(input.buttons);
}

pub(super) fn encode_gun(input: SnesGunInput, out: &mut Vec<u8>) {
    out.push(input.buttons);
    out.push(u8::from(input.aim.is_some()));
    if let Some([x, y]) = input.aim {
        out.extend(x.to_be_bytes());
        out.extend(y.to_be_bytes());
    }
}

pub(super) struct Reader<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) pos: usize,
}

impl<'a> Reader<'a> {
    pub(super) fn mouse(&mut self) -> Result<SnesMouseInput, SnesMovieError> {
        Ok(SnesMouseInput {
            dx: i32::from_be_bytes(self.u32()?.to_be_bytes()),
            dy: i32::from_be_bytes(self.u32()?.to_be_bytes()),
            buttons: self.u8()?,
        })
    }

    pub(super) fn gun(&mut self) -> Result<SnesGunInput, SnesMovieError> {
        let buttons = self.u8()?;
        let aim = if decode_bool(self.u8()?)? {
            Some([self.u16()?, self.u16()?])
        } else {
            None
        };
        Ok(SnesGunInput { aim, buttons })
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], SnesMovieError> {
        let end = self.pos.checked_add(len).ok_or(SnesMovieError::Truncated)?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or(SnesMovieError::Truncated)?;
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, SnesMovieError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, SnesMovieError> {
        let bytes = self.take(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, SnesMovieError> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn u64(&mut self) -> Result<u64, SnesMovieError> {
        let bytes = self.take(8)?;
        Ok(u64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtc_movie_wire_reconstructs_boot_seed() {
        for chip in [RtcChipKind::EpsonRtc4513, RtcChipKind::SharpSrtc] {
            for policy in [
                RtcBootPolicy::FactoryCold,
                RtcBootPolicy::FixedEpoch,
                RtcBootPolicy::ExplicitSeed {
                    record: RtcPersistRecord {
                        version: 1,
                        chip,
                        nibbles: [0; 16],
                        subsecond_ticks: 32_767,
                    },
                    offline_elapsed_secs: 86_400,
                },
            ] {
                let mut wire = Vec::new();
                encode_rtc(policy, &mut wire);
                let mut reader = Reader {
                    bytes: &wire,
                    pos: 0,
                };
                assert_eq!(decode_rtc(&mut reader, chip), Ok(policy));
                assert_eq!(reader.pos, wire.len());
            }
        }
        for mapper in [
            Mapper::Cx4 { two_rom: false },
            Mapper::Cx4 { two_rom: true },
            Mapper::St018,
            Mapper::Sdd1,
            Mapper::Spc7110 { rtc: false },
            Mapper::Spc7110 { rtc: true },
            Mapper::Obc1 { mirrors: false },
            Mapper::Obc1 { mirrors: true },
            Mapper::SharpRtc,
            Mapper::SufamiTurbo {
                slot_a: false,
                slot_b: false,
            },
            Mapper::SufamiTurbo {
                slot_a: true,
                slot_b: false,
            },
            Mapper::SufamiTurbo {
                slot_a: false,
                slot_b: true,
            },
            Mapper::SufamiTurbo {
                slot_a: true,
                slot_b: true,
            },
            Mapper::Sgb { sgb2: false },
            Mapper::Sgb { sgb2: true },
        ] {
            assert_eq!(decode_mapper(mapper.identity()), Ok(mapper));
        }
    }
}
