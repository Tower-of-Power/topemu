// SPDX-License-Identifier: MPL-2.0
//! Slots: the files a player's saves are listed from.
//!
//! A slot is a session's File state with a label, the number of the pictured
//! field, a content hash and a small picture. [`inspect_slot`] reads those
//! without a machine. They come in one of two forms:
//!
//! - A session that encodes its own slots adds the session chunks `META` and
//!   `THMB` to its `TOPS` image (`docs/specs/STATE-FILE-FORMAT.md`).
//! - Any other file is put in an envelope by [`wrap_slot`]. Its bytes are not
//!   changed, so the session may start them with a magic of its own.
//!
//! # Envelope, version 1
//!
//! All integers are big-endian.
//!
//! ```text
//! magic    8 bytes   "TOPWRAP" and a zero
//! version  u16       1
//! field    u64       number of the pictured field
//! content  32 bytes  content hash; all zeros: the session names none
//! length   u32       bytes of the label
//! label    UTF-8
//! picture  96 * 72 * 3 bytes of RGB8, top row first, as in `THMB`
//! file     the session's file, up to the checksum
//! checksum u64       XXH64 with seed 0 of everything before it
//! ```
//!
//! A cut with no picture yet has a black one. Nothing here comes from the host's
//! clock. [`slot_file`] gives the session's file back. A file without an envelope
//! is its own content, so files from before the envelope still load. A reader
//! refuses a version it does not know as incompatible.
use alloc::{vec, vec::Vec};
use top_core::{
    CdFileTools, CdMachine, Md, MdCd, MdFileTools, MdMachine, S32xCd, S32xCdFileTools,
    S32xCdMachine, Slot, System,
};
use top_host_api::{
    CoreSession, FrameRef, PixelFormat, StateContext, StateError, StateSink, StateSource,
    StateToken,
};
use top_state::{
    Scratch,
    file::{self, Directory, Key, LoadReport, SessionChunk},
};

use crate::NativeSession;

const fn key(tag: [u8; 4]) -> Key {
    Key {
        tag,
        path: [0; 4],
        kind: 0x80,
    }
}
const META: Key = key(*b"META");
const THMB: Key = key(*b"THMB");
// THMB v1: tightly packed RGB8, top row first, sampled from the resolved surface.
const WIDTH: usize = 96;
const HEIGHT: usize = 72;
const PICTURE: usize = WIDTH * HEIGHT * 3;

const ENVELOPE: &[u8; 8] = b"TOPWRAP\0";
const ENVELOPE_VERSION: u16 = 1;

#[derive(Debug, PartialEq, Eq)]
pub struct SlotInfo<'a> {
    /// Index of the field pictured in the slot.
    pub field: u64,
    /// The session's hash of the game. All zeros mean that it is unknown. The
    /// session's own file still refuses another game.
    pub content: [u8; 32],
    pub label: &'a str,
    pub thumbnail_rgb: &'a [u8],
}

impl SlotInfo<'_> {
    pub const THUMBNAIL_SIZE: (usize, usize) = (WIDTH, HEIGHT);
}

/// Read a slot listing without constructing or loading a machine. The supplied
/// directory bounds the number of File frames accepted by the embedder.
/// # Errors
/// Refuses malformed containers, missing chunks and invalid metadata.
pub fn inspect_slot<'a>(
    input: &'a [u8],
    directory: &'a mut Directory,
) -> Result<SlotInfo<'a>, StateError> {
    if let Some((info, _)) = open_envelope(input)? {
        return Ok(info);
    }
    metadata(file::session_chunks(input, directory).map_err(file_error)?)
}

/// The metadata and the session's file of an envelope. `None` for a file that
/// has none.
fn open_envelope(input: &[u8]) -> Result<Option<(SlotInfo<'_>, &[u8])>, StateError> {
    let Some(rest) = input.strip_prefix(ENVELOPE) else {
        return Ok(None);
    };
    let (version, rest) = rest.split_first_chunk().ok_or(StateError::Invalid)?;
    if u16::from_be_bytes(*version) != ENVELOPE_VERSION {
        return Err(StateError::Incompatible);
    }
    let (sealed, sum) = input.split_last_chunk().ok_or(StateError::Invalid)?;
    if top_state::xxh64(0, sealed) != u64::from_be_bytes(*sum) {
        return Err(StateError::Invalid);
    }
    let parts = || {
        let (field, rest) = rest.split_first_chunk()?;
        let (content, rest) = rest.split_first_chunk()?;
        let (length, rest) = rest.split_first_chunk()?;
        let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
        let (label, rest) = rest.split_at_checked(length)?;
        let (thumbnail_rgb, rest) = rest.split_at_checked(PICTURE)?;
        let file = &rest[..rest.len().checked_sub(sum.len())?];
        let info = SlotInfo {
            field: u64::from_be_bytes(*field),
            content: *content,
            label: core::str::from_utf8(label).ok()?,
            thumbnail_rgb,
        };
        Some((info, file))
    };
    parts().map(Some).ok_or(StateError::Invalid)
}

/// The session's file in a slot: what is inside an envelope, or all of a file
/// that has none.
/// # Errors
/// Refuses a damaged envelope and one of an unknown version.
pub fn slot_file(input: &[u8]) -> Result<&[u8], StateError> {
    Ok(open_envelope(input)?.map_or(input, |(_, file)| file))
}

/// Put a session's file in an envelope that [`inspect_slot`] can list. Without
/// a picture the slot has a black one.
/// # Errors
/// Refuses a label too long for the format.
pub fn wrap_slot(
    field: u64,
    content: [u8; 32],
    label: &str,
    picture: Option<FrameRef<'_>>,
    file: &[u8],
) -> Result<Vec<u8>, StateError> {
    let thumbnail_rgb = &picture
        .filter(|frame| frame.width != 0 && frame.height != 0)
        .map_or_else(|| vec![0; PICTURE], thumbnail);
    let info = SlotInfo {
        field,
        content,
        label,
        thumbnail_rgb,
    };
    envelope(&info, file)
}

/// An envelope with what a list shows of a slot, and no file. It can stand
/// before a slot that is packed on disk.
/// # Errors
/// Refuses a label too long for the format.
pub fn slot_front(info: &SlotInfo<'_>) -> Result<Vec<u8>, StateError> {
    envelope(info, &[])
}

fn envelope(info: &SlotInfo<'_>, file: &[u8]) -> Result<Vec<u8>, StateError> {
    let length = u32::try_from(info.label.len()).map_err(|_| StateError::Invalid)?;
    let version = ENVELOPE_VERSION.to_be_bytes();
    let (field, length) = (info.field.to_be_bytes(), length.to_be_bytes());
    let parts: [&[u8]; 8] = [
        ENVELOPE,
        &version,
        &field,
        &info.content,
        &length,
        info.label.as_bytes(),
        info.thumbnail_rgb,
        file,
    ];
    let size = parts.iter().map(|part| part.len()).sum::<usize>();
    let mut bytes = Vec::with_capacity(size + size_of::<u64>());
    for part in parts {
        bytes.extend_from_slice(part);
    }
    let sum = top_state::xxh64(0, &bytes);
    bytes.extend_from_slice(&sum.to_be_bytes());
    Ok(bytes)
}

fn metadata<'a>(
    chunks: impl Iterator<Item = SessionChunk<'a>>,
) -> Result<SlotInfo<'a>, StateError> {
    let mut meta = None;
    let mut thumbnail = None;
    for chunk in chunks {
        if chunk.key != META && chunk.key != THMB {
            continue;
        }
        if chunk.version != 1 || chunk.layout != 0 {
            return Err(StateError::Incompatible);
        }
        if chunk.key == META {
            meta = Some(chunk.payload);
        } else {
            thumbnail = Some(chunk.payload);
        }
    }
    let (field, rest) = meta
        .and_then(|m| m.split_first_chunk::<8>())
        .ok_or(StateError::Invalid)?;
    let (hash, label) = rest.split_first_chunk::<32>().ok_or(StateError::Invalid)?;
    Ok(SlotInfo {
        field: u64::from_be_bytes(*field),
        content: *hash,
        label: core::str::from_utf8(label).map_err(|_| StateError::Invalid)?,
        thumbnail_rgb: thumbnail
            .filter(|t| t.len() == PICTURE)
            .ok_or(StateError::Invalid)?,
    })
}

pub(crate) fn encode_slot(
    field: u64,
    content: [u8; 32],
    label: &str,
    thumb: &[u8],
    file_bound: usize,
    encode: impl FnOnce(&mut [u8], &[SessionChunk<'_>]) -> Result<usize, file::Error>,
) -> Result<Vec<u8>, StateError> {
    let mut meta = field.to_be_bytes().to_vec();
    meta.extend_from_slice(&content);
    meta.extend_from_slice(label.as_bytes());
    let chunks = [(META, meta.as_slice()), (THMB, thumb)].map(|(key, payload)| SessionChunk {
        key,
        version: 1,
        layout: 0,
        payload,
    });
    let bound = chunks.iter().try_fold(file_bound, |n, c| {
        n.checked_add(c.encoded_len().map_err(file_error)?)
            .ok_or(StateError::BufferTooSmall)
    })?;
    let mut bytes = vec![0; bound];
    let used = encode(&mut bytes, &chunks).map_err(file_error)?;
    bytes.truncate(used);
    Ok(bytes)
}

pub(crate) fn thumbnail(frame: FrameRef<'_>) -> Vec<u8> {
    let size = if frame.format == PixelFormat::Xrgb8888 {
        4
    } else {
        2
    };
    let mut rgb = Vec::with_capacity(PICTURE);
    for y in 0..HEIGHT {
        let row = y * frame.height as usize / HEIGHT * frame.pitch as usize;
        for x in 0..WIDTH {
            let at = row + x * frame.width as usize / WIDTH * size;
            rgb.extend(rgb8(frame.format, &frame.pixels[at..at + size]));
        }
    }
    rgb
}

/// One pixel in the host's byte order.
fn rgb8(format: PixelFormat, pixel: &[u8]) -> [u8; 3] {
    let green_bits = match format {
        PixelFormat::Xrgb8888 => {
            let [_, red, green, blue] = u32::from_ne_bytes(pixel.try_into().unwrap()).to_be_bytes();
            return [red, green, blue];
        }
        PixelFormat::Rgb565 => 6,
        PixelFormat::Rgb1555 => 5,
    };
    let word = u16::from_ne_bytes(pixel.try_into().unwrap());
    let widen = |shift: u32, bits: u32| {
        let most = (1 << bits) - 1;
        let value = (u32::from(word) >> shift) & most;
        (value * 255 / most).to_le_bytes()[0]
    };
    [widen(5 + green_bits, 5), widen(5, green_bits), widen(0, 5)]
}

/// Whether a 32X picture covers a whole field, so its cut can become a slot.
///
/// `complete` also requires the mux to have a qualified 32X source on every
/// active row. A game can leave the qualified raster phase, such as by selecting
/// H32, for as long as it likes (U-0051). That withholds the digests. The
/// machine state is still exact at the cut.
fn whole_x32_field(info: &top_host_api::FieldInfo) -> bool {
    info.complete || info.aligned
}

pub(crate) fn positional_error(error: top_state::StateError) -> StateError {
    match error {
        top_state::StateError::IncompatibleOption(option) => StateError::IncompatibleOption(option),
        top_state::StateError::Identity | top_state::StateError::Layout => StateError::Incompatible,
        _ => StateError::Invalid,
    }
}

pub(crate) fn file_error(error: file::Error) -> StateError {
    match error {
        file::Error::Identity(top_core::PRO_SD_IDENTITY_FIELD) => {
            StateError::IncompatibleOption(top_core::PRO_SD_IDENTITY_FIELD)
        }
        file::Error::Scalar(top_state::StateError::IncompatibleOption(option)) => {
            StateError::IncompatibleOption(option)
        }
        file::Error::Capacity => StateError::BufferTooSmall,
        file::Error::OlderFormat(_)
        | file::Error::Newer
        | file::Error::Major
        | file::Error::SchemaDrift(_)
        | file::Error::MissingMigration(_, _)
        | file::Error::Identity(_)
        | file::Error::Manifest(_)
        | file::Error::MediaUnavailable(_)
        | file::Error::Continuation(_, _) => StateError::Incompatible,
        _ => StateError::Invalid,
    }
}

#[derive(Default)]
pub(crate) struct X32CdStates {
    file: Option<S32xCdFileTools>,
    pub(crate) rewind: Option<crate::cd_rewind::CdHistory<S32xCdMachine>>,
    pub(crate) undo: Option<(Slot<S32xCdMachine>, u64)>,
}

impl X32CdStates {
    fn tools(&mut self, system: &System<S32xCd>) -> Result<&mut S32xCdFileTools, StateError> {
        if self.file.is_none() {
            self.file = Some(system.x32cd_file_tools(2).map_err(file_error)?);
        }
        Ok(self.file.as_mut().unwrap())
    }
}

impl NativeSession<S32xCd> {
    #[must_use]
    pub fn slot_ready(&self) -> bool {
        !self.system.has_graphics_board() && self.slot_field().is_some()
    }

    fn slot_field(&self) -> Option<top_host_api::FieldInfo> {
        self.field_info
            .filter(|i| whole_x32_field(i) && i.end == self.cut())
    }

    /// Encode a whole field as a desktop slot, including its picture.
    ///
    /// # Errors
    /// Refuses a mounted graphics board, a cut that does not end a whole field,
    /// or a failed File encode.
    pub fn save_slot(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.check_x32cd_board()?;
        let info = self.slot_field().ok_or(StateError::Invalid)?;
        let content = self.system.x32cd_identity().1;
        let thumb = thumbnail(self.staging.picture.frame(&info));
        let tools = self.staging.states.tools(&self.system)?;
        encode_slot(
            info.index,
            content,
            label,
            &thumb,
            tools.size_bound(),
            |out, chunks| self.system.save_x32cd_file_with_session(out, tools, chunks),
        )
    }

    /// Restore a compatible slot, including the tray and selected disc.
    ///
    /// # Errors
    /// Refuses gated loads, invalid metadata and incompatible Files.
    pub fn load_slot(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.check_x32cd_load()?;
        self.stage_live_pcb_battery();
        let tools = self.staging.states.tools(&self.system)?;
        let info = metadata(tools.session_chunks(bytes).map_err(file_error)?)?;
        if info.content != self.system.x32cd_identity().1 {
            return Err(StateError::Incompatible);
        }
        let next = info.field.wrapping_add(1);
        let mut before = self.system.slot();
        self.system.save(&mut before).map_err(positional_error)?;
        let report = self
            .system
            .load_x32cd_file(bytes, tools)
            .map_err(file_error)?;
        self.integrity_gate.record_load_report(report);
        self.staging.states.undo = Some((before, self.next_index));
        self.next_index = next;
        self.clear_rewind();
        self.restore_x32cd_timeline();
        Ok(())
    }

    /// Restore the cut before the last successful slot load.
    ///
    /// # Errors
    /// Refuses gated loads, missing undo state and incompatible snapshots.
    pub fn undo_load(&mut self) -> Result<(), StateError> {
        self.check_x32cd_load()?;
        self.stage_live_pcb_battery();
        let (slot, index) = self
            .staging
            .states
            .undo
            .as_mut()
            .ok_or(StateError::Invalid)?;
        self.system.load(slot).map_err(positional_error)?;
        self.integrity_gate.invalidate_cold_boot();
        self.next_index = *index;
        self.staging.states.undo = None;
        self.clear_rewind();
        self.restore_x32cd_timeline();
        Ok(())
    }

    pub(crate) fn save_x32cd_bytes(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<(), StateError> {
        self.check_x32cd_board()?;
        if ctx != StateContext::File {
            return Err(StateError::Unsupported);
        }
        let tools = self.staging.states.tools(&self.system)?;
        let mut bytes = vec![0; tools.size_bound()];
        let used = self
            .system
            .save_x32cd_file(&mut bytes, tools)
            .map_err(file_error)?;
        sink.write(&bytes[..used])
    }

    pub(crate) fn load_x32cd_bytes(
        &mut self,
        ctx: StateContext,
        src: StateSource<'_>,
    ) -> Result<(), StateError> {
        self.check_x32cd_load()?;
        let (StateContext::File, StateSource::Bytes(bytes)) = (ctx, src) else {
            return Err(StateError::Unsupported);
        };
        self.stage_live_pcb_battery();
        let tools = self.staging.states.tools(&self.system)?;
        let report = self
            .system
            .load_x32cd_file(bytes, tools)
            .map_err(file_error)?;
        self.integrity_gate.record_load_report(report);
        self.staging.states.undo = None;
        self.clear_rewind();
        self.restore_x32cd_timeline();
        Ok(())
    }

    /// A graphics board keeps state outside the checkpoint, so no save or load
    /// is possible while one is mounted, whatever the cut.
    fn check_x32cd_board(&self) -> Result<(), StateError> {
        if self.has_graphics_board() {
            return Err(StateError::Unsupported);
        }
        Ok(())
    }

    pub(crate) fn check_x32cd_load(&self) -> Result<(), StateError> {
        self.check_x32cd_board()?;
        self.integrity_gate.check().map_err(|_| StateError::Refused)
    }

    pub(crate) fn restore_x32cd_timeline(&mut self) {
        self.port_movie = None;
        self.confirm_cartridge_save();
        self.staging.bram.restore(
            self.system.export_cd_bram(),
            self.system.cd_bram_generation(),
        );
        self.discard_x32cd_output();
    }
}

pub(crate) struct MdStates {
    file: Option<MdFileTools>,
    pub(crate) scratch: Scratch<MdMachine>,
    pub(crate) rewind: Option<crate::history::History<MdMachine>>,
    bytes: Vec<u8>,
    pub(crate) undo: Option<(Slot<MdMachine>, u64)>,
}

impl MdStates {
    pub(crate) fn new(system: &System<Md>) -> Self {
        Self {
            file: None,
            scratch: system.state_scratch(),
            rewind: None,
            bytes: Vec::new(),
            undo: None,
        }
    }
    fn tools(&mut self, system: &System<Md>) -> Result<&mut MdFileTools, StateError> {
        if self.file.is_none() {
            self.file = Some(system.file_tools(2).map_err(file_error)?);
        }
        Ok(self.file.as_mut().unwrap())
    }
}

impl NativeSession<Md> {
    /// Whether the cut is on a field boundary, independently of whether a
    /// completed picture is retained (a load clears that picture).
    #[must_use]
    pub fn at_field_boundary(&self) -> bool {
        self.system
            .predict_field()
            .is_some_and(top_core::FieldInterval::starts_at_field_edge)
    }

    /// Whether [`Self::save_slot`] can encode here: the cut is the end of a
    /// complete field. A slot records that field's number and picture, so a
    /// stop inside a field, or a machine with no field yet, cannot be saved.
    #[must_use]
    pub fn slot_ready(&self) -> bool {
        self.slot_field(self.sealed_video().as_deref()).is_some()
    }

    fn slot_field(&self, sealed: Option<&crate::SealedField>) -> Option<top_host_api::FieldInfo> {
        sealed
            .map(|p| p.info)
            .or(self.field_info)
            .filter(|i| i.complete && i.end == self.cut())
    }

    /// Encode a user slot at the end of a complete field. If no such picture
    /// is available yet, the caller can retry at the next field boundary.
    /// [`Self::slot_ready`] answers whether this cut is one.
    /// # Errors
    /// Refuses a missing field, an unrepresentable size or a failed core encode.
    pub fn save_slot(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        let sealed = self.sealed_video();
        let info = self
            .slot_field(sealed.as_deref())
            .ok_or(StateError::Invalid)?;
        let thumb = if let Some(packet) = sealed {
            thumbnail(packet.resolve(&mut crate::Surface::md()))
        } else {
            thumbnail(self.surface.frame(&info))
        };
        let tools = self.staging.states.tools(&self.system)?;
        encode_slot(
            info.index,
            self.system.content_hash(),
            label,
            &thumb,
            tools.size_bound(),
            |out, chunks| self.system.save_file_with_session(out, tools, chunks),
        )
    }

    /// The fixed buffer a host must offer for any state of this
    /// configuration: the larger of the File size bound and the Positional
    /// length (frontend plan 3.2). It does not change until the session is
    /// dropped.
    ///
    /// # Errors
    /// Refuses a configuration whose File bound is not representable.
    pub fn host_state_size(&mut self) -> Result<usize, StateError> {
        let bound = self.staging.states.tools(&self.system)?.size_bound();
        Ok(bound.max(self.system.positional_len()))
    }

    /// The one length of a Positional image of this configuration. A host
    /// buffer passes exactly this many bytes to a Positional load.
    #[must_use]
    pub const fn positional_len(&self) -> usize {
        self.system.positional_len()
    }

    /// Validate the slot and replace the machine. Keep one undo only when the
    /// new load succeeds. The host can reassert `levels()` at the restored cut.
    /// # Errors
    /// Refuses disallowed loads, invalid metadata and incompatible File images.
    pub fn load_slot(&mut self, bytes: &[u8]) -> Result<LoadReport, StateError> {
        self.check_load()?;
        let tools = self.staging.states.tools(&self.system)?;
        let info = metadata(tools.session_chunks(bytes).map_err(file_error)?)?;
        if info.content != self.system.content_hash() {
            return Err(StateError::Incompatible);
        }
        let next = info.field.wrapping_add(1);
        let mut before = self.system.slot();
        self.system.save(&mut before).map_err(positional_error)?;
        let (report, _) = self
            .system
            .load_file_with_session(bytes, tools)
            .map_err(file_error)?;
        self.staging.states.undo = Some((before, self.next_index));
        self.next_index = next;
        self.integrity_gate.record_load_report(report);
        self.clear_rewind();
        self.restored_timeline(false);
        self.note_user_load();
        Ok(report)
    }

    /// Restore the machine and field numbering before the last user load.
    /// # Errors
    /// Refuses when gated, when no undo exists or if the Slot is invalid.
    pub fn undo_load(&mut self) -> Result<(), StateError> {
        self.check_load()?;
        let (slot, index) = self
            .staging
            .states
            .undo
            .as_mut()
            .ok_or(StateError::Invalid)?;
        self.system.load(slot).map_err(positional_error)?;
        self.integrity_gate.invalidate_cold_boot();
        self.next_index = *index;
        self.staging.states.undo = None;
        self.clear_rewind();
        self.restored_timeline(true);
        self.note_user_load();
        Ok(())
    }

    pub(crate) fn check_load(&self) -> Result<(), StateError> {
        self.integrity_gate.check().map_err(|_| StateError::Refused)
    }

    /// Native MD treats a user-selected cut as the source of the battery
    /// file. PBC publishes only SRAM changed by a completed retained field.
    pub(crate) fn restored_timeline(&mut self, check_prefix: bool) {
        self.staging.confirm_xband_game_save(&self.system);
        if !self.system.is_pbc()
            && let Ok(bytes) = self.system.export_save()
        {
            self.staging.saves.confirm(bytes);
        }
        self.loaded(check_prefix);
    }

    /// User-rewind timeline (§6): like a load, except locks and freezes
    /// persist with their admitted images; the transcript still becomes
    /// historical, and the next boundary reasserts any drifted bytes.
    pub(crate) fn restored_rewind_timeline(&mut self) {
        self.staging.confirm_xband_game_save(&self.system);
        if !self.system.is_pbc()
            && let Ok(bytes) = self.system.export_save()
        {
            self.staging.saves.confirm(bytes);
        }
        self.loaded_inner(false, true);
    }

    pub(crate) fn loaded(&mut self, check_prefix: bool) {
        self.loaded_inner(check_prefix, false);
    }

    fn loaded_inner(&mut self, check_prefix: bool, rewind: bool) {
        self.port_movie = None;
        self.system.set_board_filter(self.settings.board_filter());
        // A converter's pad is state: its option names the pad just loaded.
        self.settings
            .show_converter_pad(self.system.accessory(top_core::PortId::One));
        self.staging.missing_prefix = check_prefix
            && self.cut().edge != 0
            && self
                .system
                .predict_field()
                .is_some_and(|p| !p.starts_at_field_edge());
        self.staging.deferred.latest = None;
        self.staging.deferred.published = false;
        self.capture.view = None;
        if let Some(palette) = &mut self.palette {
            palette.reset();
        }
        self.staging.partial = None;
        let cut = self.cut();
        if rewind {
            self.staging.debug.loaded(cut);
        } else {
            // Savestate load / undo-load / content reload clears the
            // lock table (§6); rewind keeps it.
            self.staging.debug.loaded_clearing(cut);
        }
        self.staging.debug.reset_writers(self.cut());
        self.field_info = None;
        self.digests = None;
        self.surface.clear();
        if let Some(run_ahead) = &mut self.staging.run_ahead {
            run_ahead.published = false;
        }
    }

    pub(crate) fn save_bytes(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<(), StateError> {
        let states = &mut self.staging.states;
        match ctx {
            StateContext::File => {
                let bound = states.tools(&self.system)?.size_bound();
                states.bytes.resize(bound, 0);
                let used = self
                    .system
                    .save_file(&mut states.bytes, states.file.as_mut().unwrap())
                    .map_err(file_error)?;
                sink.write(&states.bytes[..used])
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
            _ => {
                states.bytes.resize(self.system.positional_len(), 0);
                self.system
                    .encode(&mut states.bytes, &mut states.scratch)
                    .map_err(positional_error)?;
                sink.write(&states.bytes)
            }
        }
    }

    pub(crate) fn load_bytes(
        &mut self,
        ctx: StateContext,
        src: StateSource<'_>,
    ) -> Result<(), StateError> {
        self.check_load()?;
        let StateSource::Bytes(input) = src else {
            return Err(StateError::Unsupported);
        };
        let states = &mut self.staging.states;
        match ctx {
            StateContext::File => {
                let tools = states.tools(&self.system)?;
                let report = self.system.load_file(input, tools).map_err(file_error)?;
                self.integrity_gate.record_load_report(report);
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
            _ => {
                if !self.system.is_pbc() && input.len() != self.system.positional_len() {
                    return Err(StateError::Invalid);
                }
                self.system
                    .decode(input, &mut states.scratch)
                    .map_err(positional_error)?;
                self.integrity_gate.invalidate_cold_boot();
            }
        }
        // The undo names the state before the last slot load. Any later
        // load replaced the machine again, so restoring it would skip one.
        self.staging.states.undo = None;
        self.clear_rewind();
        self.loaded(true);
        self.note_user_load();
        Ok(())
    }
}

pub(crate) struct CdStates {
    file: Option<CdFileTools>,
    pub(crate) scratch: Scratch<CdMachine>,
    pub(crate) rewind: Option<crate::cd_rewind::CdHistory<CdMachine>>,
    bytes: Vec<u8>,
    pub(crate) undo: Option<(Slot<CdMachine>, u64)>,
}

impl CdStates {
    pub(crate) fn new(system: &System<MdCd>) -> Self {
        Self {
            file: None,
            scratch: system.state_scratch(),
            rewind: None,
            bytes: Vec::new(),
            undo: None,
        }
    }
    fn tools(&mut self, system: &System<MdCd>) -> Result<&mut CdFileTools, StateError> {
        if self.file.is_none() {
            self.file = Some(system.cd_file_tools_with_session(2).map_err(file_error)?);
        }
        Ok(self.file.as_mut().unwrap())
    }
}

impl NativeSession<MdCd> {
    #[must_use]
    pub fn at_field_boundary(&self) -> bool {
        self.system
            .predict_field()
            .is_some_and(top_core::FieldInterval::starts_at_field_edge)
    }

    #[must_use]
    pub fn slot_ready(&self) -> bool {
        self.slot_field().is_some()
    }

    fn slot_field(&self) -> Option<top_host_api::FieldInfo> {
        self.field_info
            .filter(|i| i.complete && i.end == self.cut())
    }

    /// Encode a user slot at the end of a complete field.
    /// # Errors
    /// Refuses a missing field or a failed core encode.
    pub fn save_slot(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        let info = self.slot_field().ok_or(StateError::Invalid)?;
        let thumb = if self.system.cd_board() == top_core::CdBoard::SegaPac {
            self.mld_result().and_then(Result::ok).map_or_else(
                || alloc::vec![0; WIDTH * HEIGHT * 3],
                |projection| thumbnail(projection.frame()),
            )
        } else {
            thumbnail(self.picture().ok_or(StateError::Invalid)?)
        };
        let tools = self.staging.states.tools(&self.system)?;
        encode_slot(
            info.index,
            self.system.content_hash(),
            label,
            &thumb,
            tools.size_bound(),
            |out, chunks| self.system.save_cd_file_with_session(out, tools, chunks),
        )
    }

    /// # Errors
    /// Refuses a configuration whose File bound is not representable.
    pub fn host_state_size(&mut self) -> Result<usize, StateError> {
        let bound = self.staging.states.tools(&self.system)?.size_bound();
        Ok(bound.max(self.system.cd_positional_len()))
    }

    #[must_use]
    pub const fn positional_len(&self) -> usize {
        self.system.cd_positional_len()
    }

    /// Validate the slot against the fixed mounted-media descriptor and
    /// replace the machine. A wrong disc fingerprint or BIOS is refused
    /// before any mutation (the File identity carries both).
    /// # Errors
    /// Refuses disallowed loads, invalid metadata and incompatible images.
    pub fn load_slot(&mut self, bytes: &[u8]) -> Result<LoadReport, StateError> {
        self.check_load()?;
        let tools = self.staging.states.tools(&self.system)?;
        let info = metadata(tools.session_chunks(bytes).map_err(file_error)?)?;
        if info.content != self.system.content_hash() {
            return Err(StateError::Incompatible);
        }
        let next = info.field.wrapping_add(1);
        let mut before = self.system.slot();
        self.system.save(&mut before).map_err(positional_error)?;
        let (report, _) = self
            .system
            .load_cd_file_with_session(bytes, tools)
            .map_err(file_error)?;
        self.staging.states.undo = Some((before, self.next_index));
        self.next_index = next;
        self.integrity_gate.record_load_report(report);
        self.clear_rewind();
        self.restored_timeline(false);
        Ok(report)
    }

    /// # Errors
    /// Refuses when gated, when no undo exists or if the Slot is invalid.
    pub fn undo_load(&mut self) -> Result<(), StateError> {
        self.check_load()?;
        let (slot, index) = self
            .staging
            .states
            .undo
            .as_mut()
            .ok_or(StateError::Invalid)?;
        self.system.load(slot).map_err(positional_error)?;
        self.integrity_gate.invalidate_cold_boot();
        self.next_index = *index;
        self.staging.states.undo = None;
        self.clear_rewind();
        self.restored_timeline(true);
        Ok(())
    }

    pub(crate) fn check_load(&self) -> Result<(), StateError> {
        self.integrity_gate.check().map_err(|_| StateError::Refused)
    }

    pub(crate) fn restored_timeline(&mut self, check_prefix: bool) {
        // A state/slot/undo load breaks the recorded swap input timeline.
        self.staging.swap_movie = None;
        self.staging.saves.confirm(self.system.export_save());
        self.staging.restore_cd_bram(&self.system);
        self.loaded(check_prefix);
    }

    pub(crate) fn loaded(&mut self, check_prefix: bool) {
        self.port_movie = None;
        self.system.set_board_filter(self.settings.board_filter());
        self.staging.missing_prefix = check_prefix
            && self.cut().edge != 0
            && self
                .system
                .predict_field()
                .is_some_and(|p| !p.starts_at_field_edge());
        self.capture.view = None;
        if let Some(palette) = &mut self.palette {
            palette.reset();
        }
        if let Some(ld) = &mut self.staging.ld {
            ld.invalidate();
        }
        if let Some(hd) = &mut self.staging.hd {
            hd.clear();
        }
        if let Some(debug) = &mut self.staging.debug {
            debug.reset_timeline(self.system.cut());
            debug.cdc.reset_timeline(self.system.cut());
            debug.chains.reset_timeline(self.system.cut());
        }
        self.staging.partial = None;
        self.staging.rewound = None;
        self.field_info = None;
        self.digests = None;
        self.surface.clear();
    }

    pub(crate) fn save_bytes(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<(), StateError> {
        let states = &mut self.staging.states;
        match ctx {
            StateContext::File => {
                let bound = states.tools(&self.system)?.size_bound();
                states.bytes.resize(bound, 0);
                let used = self
                    .system
                    .save_cd_file(&mut states.bytes, states.file.as_mut().unwrap())
                    .map_err(file_error)?;
                sink.write(&states.bytes[..used])
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
            _ => {
                states.bytes.resize(self.system.cd_positional_len(), 0);
                self.system
                    .encode_cd(&mut states.bytes, &mut states.scratch)
                    .map_err(positional_error)?;
                sink.write(&states.bytes)
            }
        }
    }

    pub(crate) fn load_bytes(
        &mut self,
        ctx: StateContext,
        src: StateSource<'_>,
    ) -> Result<(), StateError> {
        self.check_load()?;
        self.decode_cd_bytes(ctx, src)?;
        self.staging.states.undo = None;
        self.clear_rewind();
        self.restored_timeline(true);
        Ok(())
    }

    pub(crate) fn decode_cd_bytes(
        &mut self,
        ctx: StateContext,
        src: StateSource<'_>,
    ) -> Result<(), StateError> {
        let StateSource::Bytes(input) = src else {
            return Err(StateError::Unsupported);
        };
        match ctx {
            StateContext::File => {
                let tools = self.staging.states.tools(&self.system)?;
                let report = self.system.load_cd_file(input, tools).map_err(file_error)?;
                self.integrity_gate.record_load_report(report);
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
            _ => {
                if input.len() != self.system.cd_positional_len() {
                    return Err(StateError::Invalid);
                }
                self.system
                    .decode_cd(input, &mut self.staging.states.scratch)
                    .map_err(positional_error)?;
                self.integrity_gate.invalidate_cold_boot();
            }
        }
        Ok(())
    }
}

impl<C: top_core::Composition> NativeSession<C>
where
    System<C>: crate::SessionSystem,
{
    /// The state hash of the machine at the current cut (ADR-0003 §7). It
    /// reads the machine and changes nothing.
    ///
    /// # Errors
    /// Refuses a provisional cut.
    pub fn state_hash(&mut self) -> Result<top_core::StateHash, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system
            .state_hash(&mut scratch, &mut cache)
            .map_err(positional_error)
    }
}

pub(crate) struct Buffer(pub(crate) Vec<u8>);
impl StateSink for Buffer {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuardError {
    Backup(StateError),
    Load(StateError),
    /// Recovery failed too. The caller must stop using the damaged session.
    Restore {
        load: StateError,
        restore: StateError,
    },
}

/// Q19 load path for a driver hosting an arbitrary core. Make an independent
/// File backup when that core cannot guarantee transactional refusal.
/// # Errors
/// Distinguishes a refused load from a failure to prepare or restore the guard.
pub fn guarded_load(
    core: &mut dyn CoreSession,
    ctx: StateContext,
    src: StateSource<'_>,
) -> Result<(), GuardError> {
    if core.caps().preserves_state_on_load_failure {
        return core.load_state(ctx, src).map_err(GuardError::Load);
    }
    let mut backup = Buffer(Vec::new());
    let token = core
        .save_state(StateContext::File, &mut backup)
        .map_err(GuardError::Backup)?;
    if token != StateToken::Unmanaged {
        core.release_state(token);
        return Err(GuardError::Backup(StateError::Unsupported));
    }
    if let Err(load) = core.load_state(ctx, src) {
        core.load_state(StateContext::File, StateSource::Bytes(&backup.0))
            .map_err(|restore| GuardError::Restore { load, restore })?;
        return Err(GuardError::Load(load));
    }
    Ok(())
}

use top_core::sms::{Sms, SmsExt, SmsFileTools, SmsMachine, SmsStateExt};

pub(crate) struct SmsStates {
    pub(crate) scratch: Scratch<SmsMachine>,
    pub(crate) rewind: Option<crate::sms::SmsHistory>,
    file: Option<SmsFileTools>,
    bytes: Vec<u8>,
}

impl SmsStates {
    pub(crate) fn new(system: &System<Sms>) -> Self {
        Self {
            scratch: system.state_scratch(),
            rewind: None,
            file: None,
            bytes: Vec::new(),
        }
    }

    fn tools(&mut self, system: &System<Sms>) -> Result<&mut SmsFileTools, StateError> {
        if self.file.is_none() {
            self.file = Some(system.sms_file_tools().map_err(file_error)?);
        }
        Ok(self.file.as_mut().unwrap())
    }
}

impl crate::SmsSession {
    #[must_use]
    pub fn slot_ready(&self) -> bool {
        self.slot_field().is_some()
    }

    pub(crate) fn slot_field(&self) -> Option<top_host_api::FieldInfo> {
        self.field_info
            .filter(|info| info.complete && info.end == self.cut())
    }

    /// Encode a desktop slot, including its label and picture.
    ///
    /// # Errors
    /// Refuses a cut without a complete picture or an unencodable core state.
    pub fn save_named_slot(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        let info = self.slot_field().ok_or(StateError::Invalid)?;
        let thumb = thumbnail(self.shown_frame(&info));
        let tools = self.staging.states.tools(&self.system)?;
        encode_slot(
            info.index,
            self.system.sms_content_hash(),
            label,
            &thumb,
            tools.size_bound(),
            |out, chunks| self.system.sms_save_file_with_session(out, tools, chunks),
        )
    }

    /// Restore a user-selected File as the retained timeline, including SRAM.
    ///
    /// # Errors
    /// Refuses incompatible or invalid states before replacing the machine.
    pub fn load_named_slot(&mut self, input: &[u8]) -> Result<(), StateError> {
        self.sms_load_bytes(StateContext::File, StateSource::Bytes(input))?;
        self.staging.saves.confirm(self.system.sms_save_bytes());
        Ok(())
    }

    /// The fixed buffer size for either byte format of this configuration.
    ///
    /// # Errors
    /// Refuses a configuration whose File bound is not representable.
    pub fn host_state_size(&mut self) -> Result<usize, StateError> {
        let bound = self.staging.states.tools(&self.system)?.size_bound();
        Ok(bound.max(self.positional_len()))
    }

    #[must_use]
    pub fn new_slot(&self) -> Slot<SmsMachine> {
        self.system.slot()
    }

    /// # Errors
    /// Refuses a provisional or incompatible Slot.
    pub fn save_slot(&mut self, slot: &mut Slot<SmsMachine>) -> Result<(), StateError> {
        self.system.save(slot).map_err(positional_error)
    }

    /// Restore an in-process snapshot, keeping the presentation eye history
    /// across speculative execution.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid Slot before committing.
    pub fn load_slot(&mut self, slot: &mut Slot<SmsMachine>) -> Result<(), StateError> {
        self.integrity_gate
            .check()
            .map_err(|_| StateError::Refused)?;
        self.system.load(slot).map_err(positional_error)?;
        self.integrity_gate.cold_boot_invalidated = true;
        self.staging.debug.clear_palette_edits();
        self.port_movie = None;
        self.sms_discard_output();
        Ok(())
    }

    #[must_use]
    pub fn positional_len(&self) -> usize {
        self.system.sms_positional_len()
    }

    /// Start a new timeline here, without the rewind history.
    pub(crate) fn sms_discard_output(&mut self) {
        self.clear_rewind();
        self.sms_restored();
    }

    pub(crate) fn sms_restored(&mut self) {
        self.sync_port_settings();
        self.staging.debug.loaded();
        self.staging.speaker = crate::sms::speaker_level(&self.system);
        self.staging.partial = None;
        self.staging.rewound = None;
        self.field_info = None;
        self.digests = None;
        self.surface.clear();
    }

    pub(crate) fn sms_save_bytes(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<(), StateError> {
        let states = &mut self.staging.states;
        match ctx {
            StateContext::File => {
                let bound = states.tools(&self.system)?.size_bound();
                states.bytes.resize(bound, 0);
                let used = self
                    .system
                    .sms_save_file(&mut states.bytes, states.file.as_mut().unwrap())
                    .map_err(file_error)?;
                sink.write(&states.bytes[..used])
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                states.bytes.resize(self.system.sms_positional_len(), 0);
                self.system
                    .sms_encode(&mut states.bytes, &mut states.scratch)
                    .map_err(positional_error)?;
                sink.write(&states.bytes)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    pub(crate) fn sms_load_bytes(
        &mut self,
        ctx: StateContext,
        src: StateSource<'_>,
    ) -> Result<(), StateError> {
        self.sms_restore_bytes(ctx, src, false)
    }

    /// Restore a positional run-ahead snapshot while keeping the eye history
    /// used by the frontend's presentation sequence.
    ///
    /// # Errors
    /// Refuses incompatible or invalid states before replacing the machine.
    pub fn load_runahead_state(&mut self, input: &[u8]) -> Result<(), StateError> {
        self.sms_restore_bytes(StateContext::SameBinary, StateSource::Bytes(input), true)
    }

    fn sms_restore_bytes(
        &mut self,
        ctx: StateContext,
        src: StateSource<'_>,
        keep_eyes: bool,
    ) -> Result<(), StateError> {
        self.integrity_gate
            .check()
            .map_err(|_| StateError::Refused)?;
        let StateSource::Bytes(input) = src else {
            return Err(StateError::Unsupported);
        };
        let states = &mut self.staging.states;
        match ctx {
            StateContext::File => {
                let tools = states.tools(&self.system)?;
                let report =
                    self.system
                        .sms_load_file(input, tools)
                        .map_err(|error| match error {
                            file::Error::Identity("Enhanced PSG") => {
                                StateError::IncompatibleOption("Enhanced PSG")
                            }
                            _ => file_error(error),
                        })?;
                self.integrity_gate.record_load_report(report);
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .sms_decode(input, &mut states.scratch)
                    .map_err(positional_error)?;
                self.integrity_gate.invalidate_cold_boot();
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        self.staging.debug.clear_palette_edits();
        if !keep_eyes {
            self.port_movie = None;
            self.staging.eyes.clear();
        }
        self.sms_discard_output();
        Ok(())
    }
}

use top_core::sms::{GgPair, GgPairExt, GgPairFileTools, GgPairMachine, GgPairStateExt};

pub(crate) struct PairStates {
    pub(crate) scratch: Scratch<GgPairMachine>,
    pub(crate) rewind: Option<crate::rewind::PairHistory>,
    cache: top_state::HashCache,
    file: Option<GgPairFileTools>,
    bytes: Vec<u8>,
}

impl PairStates {
    pub(crate) fn new(system: &System<GgPair>) -> Self {
        let (scratch, cache) = system.hash_tools();
        Self {
            scratch,
            cache,
            rewind: None,
            file: None,
            bytes: Vec::new(),
        }
    }

    fn tools(&mut self, system: &System<GgPair>) -> Result<&mut GgPairFileTools, StateError> {
        if self.file.is_none() {
            self.file = Some(system.gg_pair_file_tools().map_err(file_error)?);
        }
        Ok(self.file.as_mut().unwrap())
    }
}

impl crate::GgPairSession {
    #[must_use]
    pub fn slot_ready(&self) -> bool {
        self.slot_frame().is_some()
    }

    fn slot_frame(&self) -> Option<FrameRef<'_>> {
        let top_host_api::VideoOut::Software(frame) = self.presentation.frame() else {
            return None;
        };
        frame
            .field
            .filter(|info| info.complete && info.end == self.cut())?;
        Some(frame)
    }

    /// Encode a desktop slot with a thumbnail of both screens.
    ///
    /// # Errors
    /// Refuses cuts without a complete picture and unencodable states.
    pub fn save_named_slot(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        let frame = self.slot_frame().ok_or(StateError::Invalid)?;
        let index = frame.field.ok_or(StateError::Invalid)?.index;
        let thumb = thumbnail(frame);
        let tools = self.states.tools(&self.system)?;
        encode_slot(
            index,
            self.system.gg_pair_content_hash(),
            label,
            &thumb,
            tools.size_bound(),
            |out, chunks| {
                self.system
                    .gg_pair_save_file_with_session(out, tools, chunks)
            },
        )
    }

    /// Restore a desktop slot and select both of its battery images.
    ///
    /// # Errors
    /// Refuses invalid or incompatible states.
    pub fn load_named_slot(&mut self, input: &[u8]) -> Result<(), StateError> {
        self.load_pair_bytes(StateContext::File, StateSource::Bytes(input))?;
        self.saves.confirm(&self.system);
        Ok(())
    }

    /// Size of one rollback image, including both machines and the cable.
    #[must_use]
    pub fn positional_len(&self) -> usize {
        self.system.gg_pair_positional_len()
    }

    /// Hash both boards and cable state at the common cut.
    ///
    /// # Errors
    /// Refuses a provisional or incompatible state.
    pub fn state_hash(&mut self) -> Result<top_state::StateHash, StateError> {
        self.system
            .state_hash(&mut self.states.scratch, &mut self.states.cache)
            .map_err(positional_error)
    }

    pub(crate) fn discard_pair_output(&mut self) {
        self.presentation.discard();
        self.prediction = None;
    }

    pub(crate) fn save_pair_bytes(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<(), StateError> {
        let len = self.positional_len();
        let states = &mut self.states;
        match ctx {
            StateContext::File => {
                let bound = states.tools(&self.system)?.size_bound();
                states.bytes.resize(bound, 0);
                let used = self
                    .system
                    .gg_pair_save_file(&mut states.bytes, states.file.as_mut().unwrap())
                    .map_err(file_error)?;
                sink.write(&states.bytes[..used])
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                states.bytes.resize(len, 0);
                self.system
                    .gg_pair_encode(&mut states.bytes, &mut states.scratch)
                    .map_err(positional_error)?;
                sink.write(&states.bytes)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    pub(crate) fn load_pair_bytes(
        &mut self,
        ctx: StateContext,
        src: StateSource<'_>,
    ) -> Result<(), StateError> {
        self.gate.check().map_err(|_| StateError::Refused)?;
        let StateSource::Bytes(input) = src else {
            return Err(StateError::Unsupported);
        };
        match ctx {
            StateContext::File => {
                let tools = self.states.tools(&self.system)?;
                let report = self
                    .system
                    .gg_pair_load_file(input, tools)
                    .map_err(file_error)?;
                self.gate.record_load_report(report);
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .gg_pair_decode(input, &mut self.states.scratch)
                    .map_err(positional_error)?;
                self.gate.invalidate_cold_boot();
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        self.clear_rewind();
        self.discard_pair_output();
        Ok(())
    }
}
pub(crate) struct MarsStates<const PEER: bool> {
    pub(crate) rewind:
        Option<crate::cd_rewind::CdHistory<top_core::S32xMachine<false, true, PEER>>>,
    file: Option<top_core::S32xFileTools<false, true, PEER>>,
    pub(crate) scratch: Scratch<top_core::S32xMachine<false, true, PEER>>,
    bytes: Vec<u8>,
    pub(crate) undo: Option<(Slot<top_core::S32xMachine<false, true, PEER>>, u64)>,
}

impl<const PEER: bool> MarsStates<PEER> {
    pub(crate) fn new(system: &System<top_core::S32xProfile<false, true, PEER>>) -> Self {
        Self {
            rewind: None,
            file: None,
            scratch: system.state_scratch(),
            bytes: Vec::new(),
            undo: None,
        }
    }
    fn tools(
        &mut self,
        system: &System<top_core::S32xProfile<false, true, PEER>>,
    ) -> Result<&mut top_core::S32xFileTools<false, true, PEER>, StateError> {
        if self.file.is_none() {
            self.file = Some(system.file_tools(2).map_err(file_error)?);
        }
        Ok(self.file.as_mut().unwrap())
    }
}

impl<const PEER: bool> NativeSession<top_core::S32xProfile<false, true, PEER>> {
    #[must_use]
    pub fn at_field_boundary(&self) -> bool {
        self.system
            .predict_field()
            .is_some_and(top_core::FieldInterval::starts_at_field_edge)
    }

    #[must_use]
    pub fn slot_ready(&self) -> bool {
        self.slot_field().is_some()
    }

    fn slot_field(&self) -> Option<top_host_api::FieldInfo> {
        self.field_info
            .filter(|i| !self.has_accelerator() && whole_x32_field(i) && i.end == self.cut())
    }

    /// Encode a user slot at the end of a whole field.
    /// # Errors
    /// Refuses a missing field or a failed core encode.
    pub fn save_slot(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        if self.has_accelerator() {
            return Err(StateError::Unsupported);
        }
        let info = self.slot_field().ok_or(StateError::Invalid)?;
        let thumb = thumbnail(self.staging.picture.frame(&info));
        let tools = self.staging.states.tools(&self.system)?;
        encode_slot(
            info.index,
            self.system.content_hash(),
            label,
            &thumb,
            tools.size_bound(),
            |out, chunks| self.system.save_file_with_session(out, tools, chunks),
        )
    }

    /// # Errors
    /// Refuses a configuration whose File bound is not representable.
    pub fn host_state_size(&mut self) -> Result<usize, StateError> {
        let bound = self.staging.states.tools(&self.system)?.size_bound();
        Ok(bound.max(self.system.positional_len()))
    }

    #[must_use]
    pub fn positional_len(&self) -> usize {
        self.system.positional_len()
    }

    /// Validate the cartridge, firmware and board identity before restoring.
    /// # Errors
    /// Refuses disallowed loads, invalid metadata and incompatible images.
    pub fn load_slot(&mut self, bytes: &[u8]) -> Result<LoadReport, StateError> {
        self.check_load()?;
        let tools = self.staging.states.tools(&self.system)?;
        let info = metadata(tools.session_chunks(bytes).map_err(file_error)?)?;
        if info.content != self.system.content_hash() {
            return Err(StateError::Incompatible);
        }
        let next = info.field.wrapping_add(1);
        let mut before = self.system.slot();
        self.system.save(&mut before).map_err(positional_error)?;
        let (report, _) = self
            .system
            .load_file_with_session(bytes, tools)
            .map_err(file_error)?;
        self.staging.states.undo = Some((before, self.next_index));
        self.next_index = next;
        self.integrity_gate.record_load_report(report);
        self.clear_rewind();
        self.restored_timeline();
        Ok(report)
    }

    /// # Errors
    /// Refuses when gated, when no undo exists or if the Slot is invalid.
    pub fn undo_load(&mut self) -> Result<(), StateError> {
        self.check_load()?;
        let (slot, index) = self
            .staging
            .states
            .undo
            .as_mut()
            .ok_or(StateError::Invalid)?;
        self.system.load(slot).map_err(positional_error)?;
        self.integrity_gate.invalidate_cold_boot();
        self.next_index = *index;
        self.staging.states.undo = None;
        self.clear_rewind();
        self.restored_timeline();
        Ok(())
    }

    pub(crate) fn check_load(&self) -> Result<(), StateError> {
        if self.has_accelerator() {
            return Err(StateError::Unsupported);
        }
        self.integrity_gate.check().map_err(|_| StateError::Refused)
    }

    pub(crate) fn restored_timeline(&mut self) {
        self.port_movie = None;
        self.system.set_board_filter(self.settings.board_filter());
        self.staging.prefix = None;
        self.staging.debugger.reset_timeline();
        self.staging.debugger.reset_dma(self.system.cut());
        self.staging
            .debugger
            .chains
            .reset_timeline(self.system.cut());
        self.staging.saves.confirm(self.system.export_save());

        self.staging.layers = None;
        self.capture.view = None;
        if let Some(palette) = &mut self.palette {
            palette.reset();
        }

        self.field_info = None;
        self.digests = None;
        self.surface.clear();
    }

    pub(crate) fn save_bytes(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<(), StateError> {
        if self.has_accelerator() {
            return Err(StateError::Unsupported);
        }
        let states = &mut self.staging.states;
        match ctx {
            StateContext::File => {
                let bound = states.tools(&self.system)?.size_bound();
                states.bytes.resize(bound, 0);
                let used = self
                    .system
                    .save_file(&mut states.bytes, states.file.as_mut().unwrap())
                    .map_err(file_error)?;
                sink.write(&states.bytes[..used])
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
            _ => {
                states.bytes.resize(self.system.positional_len(), 0);
                self.system
                    .encode(&mut states.bytes, &mut states.scratch)
                    .map_err(positional_error)?;
                sink.write(&states.bytes)
            }
        }
    }

    pub(crate) fn load_bytes(
        &mut self,
        ctx: StateContext,
        src: StateSource<'_>,
    ) -> Result<(), StateError> {
        self.check_load()?;
        let StateSource::Bytes(input) = src else {
            return Err(StateError::Unsupported);
        };
        match ctx {
            StateContext::File => {
                let tools = self.staging.states.tools(&self.system)?;
                let report = self.system.load_file(input, tools).map_err(file_error)?;
                self.integrity_gate.record_load_report(report);
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
            _ => {
                if input.len() != self.system.positional_len() {
                    return Err(StateError::Invalid);
                }
                self.system
                    .decode(input, &mut self.staging.states.scratch)
                    .map_err(positional_error)?;
                self.integrity_gate.invalidate_cold_boot();
            }
        }
        self.staging.states.undo = None;
        self.clear_rewind();
        self.restored_timeline();
        Ok(())
    }
}
