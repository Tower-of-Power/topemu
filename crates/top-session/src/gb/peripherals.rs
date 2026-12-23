// SPDX-License-Identifier: MPL-2.0
//! Deterministic session API and movie recording/replay for Game Boy
//! peripherals (Barcode Boy 13-digit swipes and Pocket Sonar water-column profiles).

use alloc::vec::Vec;
use top_core::{
    SubmitError,
    gb::{BARCODE_DIGITS, GbExt, SONAR_MAX_PROFILE_BYTES, valid_barcode_digits},
};
use top_host_api::{EventError, Time};

use super::{GbMovie, GbSession};

/// Stable explicit movie tag for a Barcode Boy 13-digit EAN/JAN swipe event.
pub const GB_MOVIE_TAG_BARCODE_SWIPE: u16 = 0x0101;

/// Stable explicit movie tag for a Pocket Sonar `0..=256`-byte water-column profile event.
pub const GB_MOVIE_TAG_SONAR_PROFILE: u16 = 0x0102;

/// Owned Game Boy peripheral event payload whose lifetime spans movie replay,
/// rewind, and savestate restore without revisiting live host sources.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GbPeripheralEventKind {
    /// Barcode Boy swipe carrying target seat and verbatim 13 ASCII digits.
    BarcodeSwipe {
        seat: u8,
        digits: [u8; BARCODE_DIGITS],
    },
    /// Pocket Sonar water-column profile carrying target seat and `0..=256` owned sample bytes.
    SonarProfile { seat: u8, samples: Vec<u8> },
}

impl GbPeripheralEventKind {
    /// Stable explicit movie event tag independent of Rust enum discriminant order.
    #[must_use]
    pub const fn movie_tag(&self) -> u16 {
        match self {
            Self::BarcodeSwipe { .. } => GB_MOVIE_TAG_BARCODE_SWIPE,
            Self::SonarProfile { .. } => GB_MOVIE_TAG_SONAR_PROFILE,
        }
    }
}

/// One recorded peripheral host event inside [`GbMovie`], preserving admission
/// cut, resolved `DomainId::Gb` effect timestamp, stable tag, admission order,
/// and owned payload bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbPeripheralMovieEntry {
    pub tag: u16,
    pub accepted_at: Time,
    pub at: Time,
    pub order: u64,
    pub kind: GbPeripheralEventKind,
}

impl GbPeripheralMovieEntry {
    /// Append a deterministic little-endian binary encoding of this movie entry.
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.tag.to_le_bytes());
        out.extend_from_slice(&self.accepted_at.edge.to_le_bytes());
        out.extend_from_slice(&self.at.edge.to_le_bytes());
        out.extend_from_slice(&self.order.to_le_bytes());
        match &self.kind {
            GbPeripheralEventKind::BarcodeSwipe { seat, digits } => {
                out.push(*seat);
                out.extend_from_slice(digits);
            }
            GbPeripheralEventKind::SonarProfile { seat, samples } => {
                out.push(*seat);
                let len = u16::try_from(samples.len()).unwrap_or(u16::MAX);
                out.extend_from_slice(&len.to_le_bytes());
                out.extend_from_slice(samples);
            }
        }
    }

    /// Decode and validate one binary peripheral movie entry, returning the
    /// decoded entry and total bytes consumed.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<(Self, usize)> {
        if bytes.len() < 27 {
            return None;
        }
        let tag = u16::from_le_bytes(bytes[0..2].try_into().ok()?);
        let accepted_edge = u64::from_le_bytes(bytes[2..10].try_into().ok()?);
        let at_edge = u64::from_le_bytes(bytes[10..18].try_into().ok()?);
        let order = u64::from_le_bytes(bytes[18..26].try_into().ok()?);
        let seat = bytes[26];
        let rest = &bytes[27..];
        let (kind, payload_len) = match tag {
            GB_MOVIE_TAG_BARCODE_SWIPE => {
                let digits: [u8; BARCODE_DIGITS] = rest.get(..BARCODE_DIGITS)?.try_into().ok()?;
                if !valid_barcode_digits(&digits) {
                    return None;
                }
                (
                    GbPeripheralEventKind::BarcodeSwipe { seat, digits },
                    BARCODE_DIGITS,
                )
            }
            GB_MOVIE_TAG_SONAR_PROFILE => {
                let len = usize::from(u16::from_le_bytes(rest.get(..2)?.try_into().ok()?));
                if len > SONAR_MAX_PROFILE_BYTES {
                    return None;
                }
                let samples = rest.get(2..2 + len)?.to_vec();
                (
                    GbPeripheralEventKind::SonarProfile { seat, samples },
                    2 + len,
                )
            }
            _ => return None,
        };
        Some((
            Self {
                tag,
                accepted_at: Time::gb(accepted_edge),
                at: Time::gb(at_edge),
                order,
                kind,
            },
            27 + payload_len,
        ))
    }
}

impl GbMovie {
    /// Replay all recorded peripheral events admitted at the session's current
    /// cut in recorded order using their owned payloads and resolved timestamps.
    ///
    /// # Errors
    /// Refuses active recording, wrong frame convention, missed cuts, or
    /// invalid guest peripheral inputs.
    pub fn replay_peripherals_due(
        &self,
        session: &mut GbSession,
        cursor: &mut usize,
    ) -> Result<(), EventError> {
        if self.frame_convention != super::GB_FRAME_CONVENTION || session.movie.is_some() {
            return Err(EventError::Refused);
        }
        let cut = session.cut();
        while let Some(entry) = self.peripheral_entries.get(*cursor) {
            if entry.accepted_at.domain != cut.domain || entry.tag != entry.kind.movie_tag() {
                return Err(EventError::Unsupported);
            }
            match entry.accepted_at.edge.cmp(&cut.edge) {
                core::cmp::Ordering::Less => return Err(EventError::Past),
                core::cmp::Ordering::Greater => break,
                core::cmp::Ordering::Equal => {
                    session.dispatch_peripheral(entry.at, &entry.kind)?;
                    *cursor += 1;
                }
            }
        }
        Ok(())
    }

    /// Encode all recorded peripheral entries into a deterministic binary stream
    /// with explicit `GB_MOVIE_TAG_*` tags.
    #[must_use]
    pub fn encode_peripheral_entries(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let count = u32::try_from(self.peripheral_entries.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&count.to_le_bytes());
        for entry in &self.peripheral_entries {
            entry.encode_into(&mut out);
        }
        out
    }

    /// Decode and validate a deterministic binary stream produced by
    /// [`Self::encode_peripheral_entries`].
    #[must_use]
    pub fn decode_peripheral_entries(bytes: &[u8]) -> Option<Vec<GbPeripheralMovieEntry>> {
        let count = usize::try_from(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?)).ok()?;
        let mut cursor = &bytes[4..];
        let mut entries = Vec::with_capacity(count.min(256));
        for _ in 0..count {
            let (entry, used) = GbPeripheralMovieEntry::decode(cursor)?;
            entries.push(entry);
            cursor = &cursor[used..];
        }
        cursor.is_empty().then_some(entries)
    }
}

impl GbSession {
    /// Attach and power on the standalone Barcode Boy serial endpoint on seat 0.
    ///
    /// # Errors
    /// Refuses locked integrity sessions or provisional cuts.
    pub fn attach_barcode_boy(&mut self) -> Result<(), EventError> {
        self.gate.check()?;
        self.system.gb_attach_barcode_boy().map_err(submit_error)?;
        self.display.invalidate();
        Ok(())
    }

    /// Detach the standalone Barcode Boy serial endpoint, cancelling any active
    /// send and releasing the serial wire.
    ///
    /// # Errors
    /// Refuses locked integrity sessions or provisional cuts.
    pub fn detach_barcode_boy(&mut self) -> Result<(), EventError> {
        self.gate.check()?;
        self.system.gb_detach_barcode_boy().map_err(submit_error)?;
        self.display.invalidate();
        Ok(())
    }

    /// Whether the standalone Barcode Boy serial endpoint is currently attached.
    #[must_use]
    pub const fn barcode_boy_attached(&self) -> bool {
        self.system.machine().barcode_boy().is_attached()
    }

    /// Submit a Barcode Boy 13-digit ASCII swipe event through the session gate.
    ///
    /// Resolves `at` once at the current cut when omitted, validates and queues
    /// the owned 13-digit payload atomically, and records the resolved timestamp,
    /// stable tag, admission order and owned digits when a movie is active.
    ///
    /// # Errors
    /// Refuses locked integrity sessions, wrong domain/seat/topology, past
    /// timestamps, non-13-digit or non-ASCII-digit payloads, and full queues.
    pub fn submit_barcode_swipe(
        &mut self,
        at: Option<Time>,
        seat: u8,
        digits: &[u8],
    ) -> Result<Time, EventError> {
        self.gate.check()?;
        let accepted_at = self.cut();
        let resolved = at.unwrap_or(accepted_at);
        let payload: [u8; BARCODE_DIGITS] =
            digits.try_into().map_err(|_| EventError::Unsupported)?;
        if !valid_barcode_digits(&payload) {
            return Err(EventError::Unsupported);
        }
        self.system
            .gb_submit_barcode_swipe(resolved, seat, &payload)
            .map_err(submit_error)?;
        if let Some(movie) = &mut self.movie {
            let order = movie.next_peripheral_order;
            movie.next_peripheral_order = order.wrapping_add(1);
            movie.peripheral_entries.push(GbPeripheralMovieEntry {
                tag: GB_MOVIE_TAG_BARCODE_SWIPE,
                accepted_at,
                at: resolved,
                order,
                kind: GbPeripheralEventKind::BarcodeSwipe {
                    seat,
                    digits: payload,
                },
            });
        }
        Ok(resolved)
    }

    /// Submit a Pocket Sonar `0..=256`-byte water-column profile through the session gate.
    ///
    /// Resolves `at` once at the current cut when omitted, validates and queues
    /// the owned sample bytes atomically, and records the resolved timestamp,
    /// stable tag, admission order and owned bytes when a movie is active.
    ///
    /// # Errors
    /// Refuses locked integrity sessions, non-sonar cartridges, wrong seat,
    /// foreign/past timestamps, payloads above 256 bytes, and full queues.
    pub fn submit_sonar_profile(
        &mut self,
        at: Option<Time>,
        seat: u8,
        samples: &[u8],
    ) -> Result<Time, EventError> {
        self.gate.check()?;
        let accepted_at = self.cut();
        let resolved = at.unwrap_or(accepted_at);
        if samples.len() > SONAR_MAX_PROFILE_BYTES {
            return Err(EventError::Unsupported);
        }
        self.system
            .gb_submit_sonar_profile(resolved, seat, samples)
            .map_err(submit_error)?;
        if let Some(movie) = &mut self.movie {
            let order = movie.next_peripheral_order;
            movie.next_peripheral_order = order.wrapping_add(1);
            movie.peripheral_entries.push(GbPeripheralMovieEntry {
                tag: GB_MOVIE_TAG_SONAR_PROFILE,
                accepted_at,
                at: resolved,
                order,
                kind: GbPeripheralEventKind::SonarProfile {
                    seat,
                    samples: samples.to_vec(),
                },
            });
        }
        Ok(resolved)
    }

    pub(super) fn dispatch_peripheral(
        &mut self,
        at: Time,
        kind: &GbPeripheralEventKind,
    ) -> Result<(), EventError> {
        self.gate.check()?;
        match kind {
            GbPeripheralEventKind::BarcodeSwipe { seat, digits } => self
                .system
                .gb_submit_barcode_swipe(at, *seat, digits)
                .map_err(submit_error),
            GbPeripheralEventKind::SonarProfile { seat, samples } => self
                .system
                .gb_submit_sonar_profile(at, *seat, samples)
                .map_err(submit_error),
        }
    }
}

const fn submit_error(error: SubmitError) -> EventError {
    match error {
        SubmitError::Past => EventError::Past,
        SubmitError::Full => EventError::Full,
        SubmitError::Invalid => EventError::Unsupported,
    }
}
