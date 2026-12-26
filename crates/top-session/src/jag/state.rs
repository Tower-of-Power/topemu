// SPDX-License-Identifier: MPL-2.0
use alloc::{collections::VecDeque, sync::Arc, vec, vec::Vec};
use sha2::{Digest, Sha256};
use top_core::{
    Slot,
    jag::{Controller, JagMachine, SaveKind},
};
use top_host_api::{StateContext, StateError, StateSink, StateToken, Time};
use top_state::{
    Put,
    file::{self, Directory, Key, SessionChunk},
};

use super::{
    FieldRun, INPUT_LIMIT, Input, InputQueue, JagSession, MOTION_LIMIT, movie::Playback,
    presentation,
};
use crate::state::{encode_slot, file_error, positional_error, thumbnail};

const KEY: Key = Key {
    tag: *b"JHST",
    path: [0; 4],
    kind: 0x80,
};
const LEGACY_MAGIC: &[u8; 4] = b"JHS1";
const MAGIC: &[u8; 4] = b"JHS2";
const PRIVATE: u8 = 8;
const MANAGED_LIMIT: usize = 16;

/// A same-session Slot with its queued inputs and retained raster prefix.
/// During movie replay this also holds the movie and its next input cursor.
pub struct JagCheckpoint {
    owner: Arc<()>,
    slot: Slot<JagMachine>,
    events: InputQueue,
    field: Option<FieldRun>,
    video: presentation::Video,
    playback: Option<Playback>,
    save_digests: [[u8; 32]; 3],
    save_policy: u8,
}

/// The queued inputs and the open field of a cut, which the machine's state
/// does not hold.
#[derive(Clone)]
pub(super) struct Journal {
    events: InputQueue,
    field: Option<FieldRun>,
    save_policy: u8,
}

impl Journal {
    fn check_cut(&self, cut: Time, max_field: u64) -> Result<(), top_state::StateError> {
        if self
            .events
            .front()
            .is_some_and(|(at, _)| at.edge < cut.edge)
            || self.field.is_some_and(|field| {
                field.start.edge > cut.edge
                    || cut.edge >= field.cap
                    || field.cap == u64::MAX
                    || field.cap - field.start.edge > max_field
                    || field.count > field.start.edge
            })
        {
            return Err(top_state::StateError::InvalidScalar);
        }
        Ok(())
    }
}
const EVENT_SIZE: usize = 11;
/// Journal port byte of the first pad's keypad; 0 and 1 are the pads'
/// buttons, 2 is reset, 3 the CD tray and 4 the selected disc.
const KEYPAD_PORT: u8 = 5;
/// First of the two ports' device changes; the level is the device code.
const ATTACH_PORT: u8 = 7;
/// Tap socket changes: `socket << 1 | connected`.
const SOCKET_PORT: u8 = 9;
/// Tap pad buttons, four sockets per port.
const TAP_PAD_PORT: u8 = 16;
/// Tap pad keypads, four sockets per port.
const TAP_KEYPAD_PORT: u8 = 24;
/// Motion, four mouse button states per port; `dx` is the low level byte.
const MOTION_PORT: u8 = 32;
/// Same header as a controller event, then the declared number of line bytes.
const SKUNKBOARD_LINE: u8 = 40;

fn file(context: StateContext) -> Result<bool, StateError> {
    match context {
        StateContext::File | StateContext::Netplay => Ok(true),
        StateContext::SameInstance | StateContext::SameBinary => Ok(false),
        StateContext::SameInstanceManaged => Err(StateError::Unsupported),
    }
}

impl JagSession {
    /// Whether a desktop slot can name a completed field at the live cut.
    #[must_use]
    pub fn slot_ready(&self) -> bool {
        self.cut().edge != 0 && self.field.is_none()
    }

    /// Encode a completed field with the desktop slot metadata and thumbnail.
    ///
    /// # Errors
    /// The session is inside a field or its state cannot be encoded.
    pub fn save_named_slot(&self, label: &str) -> Result<Vec<u8>, StateError> {
        if !self.slot_ready() {
            return Err(StateError::Invalid);
        }
        let (width, height) = crate::SlotInfo::THUMBNAIL_SIZE;
        let thumb = self
            .video
            .native_frame()
            .map_or_else(|| vec![0; width * height * 3], thumbnail);
        let mut tools = self.system.jag_file_tools().map_err(file_error)?;
        let payload = self.journal_bytes()?;
        let journal = journal_chunk(&payload);
        let bound = tools
            .bound
            .checked_add(journal.encoded_len().map_err(file_error)?)
            .ok_or(StateError::BufferTooSmall)?;
        let identity = self.replay_identity();
        let mut digest = Sha256::new();
        digest.update(identity.machine);
        for save in identity.initial_saves {
            digest.update(save);
        }
        encode_slot(
            self.system.jag_fields_completed().saturating_sub(1),
            digest.finalize().into(),
            label,
            &thumb,
            bound,
            |out, chunks| {
                self.system.jag_save_file_with_session(
                    out,
                    &mut tools,
                    &[chunks[0], chunks[1], journal],
                )
            },
        )
    }

    pub(super) fn save_bytes(
        &self,
        context: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<(), StateError> {
        let journal = self.journal_bytes()?;
        if file(context)? {
            let mut tools = self.system.jag_file_tools().map_err(file_error)?;
            let chunk = journal_chunk(&journal);
            let bound = tools
                .bound
                .checked_add(chunk.encoded_len().map_err(file_error)?)
                .ok_or(StateError::BufferTooSmall)?;
            let mut bytes = vec![0; bound];
            let used = self
                .system
                .jag_save_file_with_session(&mut bytes, &mut tools, &[chunk])
                .map_err(file_error)?;
            sink.write(&bytes[..used])
        } else {
            let mut bytes = Vec::new();
            self.append_positional(&journal, &mut bytes)?;
            sink.write(&bytes)
        }
    }

    fn append_positional(&self, journal: &[u8], bytes: &mut Vec<u8>) -> Result<(), StateError> {
        let machine = self.system.jag_positional_len();
        bytes.reserve(journal.len() + machine + 8);
        bytes.extend_from_slice(journal);
        bytes.resize(journal.len() + machine, 0);
        self.system
            .jag_encode(
                &mut bytes[journal.len()..],
                &mut self.system.state_scratch(),
            )
            .map_err(positional_error)?;
        let mut checksum = top_state::Xxh64::new(0);
        checksum.put(bytes);
        bytes.extend_from_slice(&checksum.finish().to_le_bytes());
        Ok(())
    }

    fn journal_bytes(&self) -> Result<Vec<u8>, StateError> {
        let count = u16::try_from(self.events.len()).map_err(|_| StateError::Invalid)?;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC);
        for digest in self.initial_save_digests() {
            bytes.extend_from_slice(&digest);
        }
        bytes.push(self.save_policy());
        if let Some(field) = self.field {
            bytes.push(1);
            bytes.extend_from_slice(&field.start.edge.to_le_bytes());
            bytes.extend_from_slice(&field.count.to_le_bytes());
            bytes.extend_from_slice(&field.cap.to_le_bytes());
        } else {
            bytes.push(0);
        }
        bytes.extend_from_slice(&count.to_le_bytes());
        encode_events(&self.events, &mut bytes);
        Ok(bytes)
    }

    pub(super) fn load_bytes(
        &mut self,
        context: StateContext,
        bytes: &[u8],
    ) -> Result<(), StateError> {
        self.load_image(context, bytes, context == StateContext::Netplay, None)?;
        self.forget_rewind();
        Ok(())
    }

    pub(super) fn load_image(
        &mut self,
        context: StateContext,
        bytes: &[u8],
        force_private: bool,
        movie_start: Option<Time>,
    ) -> Result<(), StateError> {
        let is_file = file(context)?;
        let (journal, core) = if is_file {
            let mut directory = Directory::new(128);
            let chunk = file::session_chunks(bytes, &mut directory)
                .map_err(file_error)?
                .find(|chunk| chunk.key == KEY)
                .ok_or(StateError::Incompatible)?;
            let magic = match (chunk.version, chunk.layout) {
                (1, 0) => LEGACY_MAGIC,
                (2, 0) => MAGIC,
                _ => return Err(StateError::Incompatible),
            };
            let (journal, tail) = self.read_journal(chunk.payload, *magic, 0)?;
            if !tail.is_empty() {
                return Err(StateError::Invalid);
            }
            (journal, bytes)
        } else {
            let (body, checksum) = bytes.split_last_chunk().ok_or(StateError::Invalid)?;
            if top_state::xxh64(0, body) != u64::from_le_bytes(*checksum) {
                return Err(StateError::Invalid);
            }
            self.read_journal(body, *MAGIC, self.system.jag_positional_len())?
        };

        let max_field = 2 * self.system.jag_nominal_field_ticks();
        let check_cut = |cut| {
            if movie_start.is_some_and(|start| {
                start != cut || !journal.events.is_empty() || journal.field.is_some()
            }) {
                return Err(top_state::StateError::InvalidScalar);
            }
            journal.check_cut(cut, max_field)
        };
        if is_file {
            let mut tools = self.system.jag_file_tools().map_err(file_error)?;
            self.system
                .jag_load_file_checked(core, &mut tools, check_cut)
                .map_err(|error| match error {
                    file::Error::Identity(top_core::jag::STATE_SETTINGS) => {
                        StateError::IncompatibleOption(super::STATE_SETTINGS)
                    }
                    _ => file_error(error),
                })?;
        } else {
            if core.len() != self.system.jag_positional_len() {
                return Err(StateError::Invalid);
            }
            let mut scratch = self.system.state_scratch();
            self.system
                .jag_decode_checked(core, &mut scratch, check_cut)
                .map_err(|error| match error {
                    top_state::StateError::Identity => {
                        StateError::IncompatibleOption(super::STATE_SETTINGS)
                    }
                    _ => positional_error(error),
                })?;
        }

        self.follow(journal, force_private);
        Ok(())
    }

    pub(super) fn journal(&self) -> Journal {
        Journal {
            events: self.events.clone(),
            field: self.field,
            save_policy: self.save_policy(),
        }
    }

    /// The machine is at another cut, and this is the session's part of it.
    pub(super) fn follow(&mut self, journal: Journal, force_private: bool) {
        self.restored(journal.save_policy, force_private);
        self.events = journal.events;
        self.field = journal.field;
        self.video.invalidate_prefix();
    }

    pub(super) fn forget_rewind(&mut self) {
        if let Some(history) = &mut self.history {
            history.forget();
        }
    }

    fn save_policy(&self) -> u8 {
        let mut policy = if self.private { PRIVATE } else { 0 };
        for kind in SaveKind::ALL {
            if self.saves[kind as usize]
                .as_ref()
                .is_some_and(super::saves::Journal::is_detached)
            {
                policy |= 1 << (kind as u8);
            }
        }
        policy
    }

    fn restored(&mut self, policy: u8, force_private: bool) {
        self.draws.begin(None);
        self.prediction = None;
        self.debug
            .restored(self.cut(), self.system.jag_debug_bus_hold());
        self.recording = None;
        self.playback = None;
        let _ = self.pause.take_debug_pause();
        let _ = self.pause.take_field_pause();
        self.private = force_private || policy & PRIVATE != 0;
        for kind in SaveKind::ALL {
            if let Some(journal) = &mut self.saves[kind as usize]
                && let Some(image) = self.system.jag_save_image(kind)
            {
                if policy & (1 << (kind as u8)) != 0 {
                    journal.detach();
                }
                if !self.private {
                    journal.restored(image);
                }
            }
        }
    }

    fn read_journal<'a>(
        &self,
        bytes: &'a [u8],
        magic: [u8; 4],
        core_len: usize,
    ) -> Result<(Journal, &'a [u8]), StateError> {
        let mut bytes = bytes.strip_prefix(&magic).ok_or(StateError::Incompatible)?;
        for expected in self.initial_save_digests() {
            let (digest, remaining) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
            if *digest != expected {
                return Err(StateError::IncompatibleOption(super::STATE_SAVES));
            }
            bytes = remaining;
        }
        let (save_policy, field) = if magic == *MAGIC {
            let (&policy, rest) = bytes.split_first().ok_or(StateError::Invalid)?;
            let (&has_field, rest) = rest.split_first().ok_or(StateError::Invalid)?;
            if policy & !0x0f != 0 {
                return Err(StateError::Invalid);
            }
            bytes = rest;
            let field = match has_field {
                0 => None,
                1 => {
                    let (field, rest) = take_field(bytes)?;
                    bytes = rest;
                    Some(field)
                }
                _ => return Err(StateError::Invalid),
            };
            (policy, field)
        } else {
            // The old format did not record whether its save bytes came
            // from retained execution or a private branch.
            (PRIVATE, None)
        };
        let (count, bytes) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
        let count = usize::from(u16::from_le_bytes(*count));
        if count > INPUT_LIMIT {
            return Err(StateError::Invalid);
        }
        let len = bytes
            .len()
            .checked_sub(core_len)
            .ok_or(StateError::Invalid)?;
        let (events, tail) = bytes.split_at(len);
        let skunk = magic == *MAGIC && self.system.jag_skunkboard_input_space().is_some();
        let max_extra =
            top_core::jag::HOST_FILES_MAX_INPUT_LINES * top_core::jag::HOST_FILES_MAX_LINE_LEN;
        if events.len() > count * EVENT_SIZE + max_extra {
            return Err(StateError::Invalid);
        }
        let events = decode_events(
            events,
            self.system.jag_cd_tray().is_some(),
            self.disc_count,
            skunk,
        )?;
        if events.len() != count
            || events
                .iter()
                .filter(|(_, event)| matches!(event, Input::SkunkboardLine(_)))
                .count()
                > top_core::jag::HOST_FILES_MAX_INPUT_LINES
        {
            return Err(StateError::Invalid);
        }
        Ok((
            Journal {
                events,
                field,
                save_policy,
            },
            tail,
        ))
    }

    /// Take a reusable, same-session snapshot at the current exclusive cut.
    ///
    /// # Errors
    /// Refuses a provisional cut or an active recording.
    pub fn checkpoint(&mut self) -> Result<JagCheckpoint, StateError> {
        if self.recording.is_some() {
            return Err(StateError::Refused);
        }
        let mut slot = self.system.slot();
        self.system.save(&mut slot).map_err(positional_error)?;
        Ok(JagCheckpoint {
            owner: Arc::clone(&self.slot_owner),
            slot,
            events: self.events.clone(),
            field: self.field,
            video: self.video.checkpoint(),
            playback: self.playback.clone(),
            save_digests: self.initial_save_digests(),
            save_policy: self.save_policy(),
        })
    }

    /// Restore a Slot and its matching output prefix and movie cursor.
    ///
    /// # Errors
    /// Refuses a foreign or incompatible checkpoint before changing state.
    pub fn restore_checkpoint(&mut self, checkpoint: &mut JagCheckpoint) -> Result<(), StateError> {
        if !Arc::ptr_eq(&self.slot_owner, &checkpoint.owner)
            || self.initial_save_digests() != checkpoint.save_digests
        {
            return Err(StateError::Incompatible);
        }
        self.system
            .load(&mut checkpoint.slot)
            .map_err(positional_error)?;
        self.restored(checkpoint.save_policy, checkpoint.playback.is_some());
        self.events.clone_from(&checkpoint.events);
        self.field = checkpoint.field;
        self.video = checkpoint.video.checkpoint();
        self.playback.clone_from(&checkpoint.playback);
        self.forget_rewind();
        Ok(())
    }

    pub(super) fn save_managed(&mut self) -> Result<StateToken, StateError> {
        if self.slots.len() >= MANAGED_LIMIT {
            return Err(StateError::BufferTooSmall);
        }
        let id = self.next_slot;
        let next = id.checked_add(1).ok_or(StateError::BufferTooSmall)?;
        let checkpoint = self.checkpoint()?;
        let mut token = [0; 16];
        token[..8].copy_from_slice(&self.instance.get().to_be_bytes());
        token[8..].copy_from_slice(&id.to_be_bytes());
        self.slots.insert(token, checkpoint);
        self.next_slot = next;
        Ok(StateToken::Managed(token))
    }

    pub(super) fn load_managed(&mut self, token: [u8; 16]) -> Result<(), StateError> {
        let mut slot = self.slots.remove(&token).ok_or(StateError::Invalid)?;
        let result = self.restore_checkpoint(&mut slot);
        self.slots.insert(token, slot);
        result
    }
}

fn take_field(bytes: &[u8]) -> Result<(FieldRun, &[u8]), StateError> {
    let (start, bytes) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
    let (count, bytes) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
    let (cap, bytes) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
    Ok((
        FieldRun {
            start: Time::jag(u64::from_le_bytes(*start)),
            count: u64::from_le_bytes(*count),
            cap: u64::from_le_bytes(*cap),
        },
        bytes,
    ))
}

fn journal_chunk(payload: &[u8]) -> SessionChunk<'_> {
    SessionChunk {
        key: KEY,
        version: 2,
        layout: 0,
        payload,
    }
}

pub(super) fn encode_events<'a>(
    events: impl IntoIterator<Item = &'a (Time, Input)>,
    bytes: &mut Vec<u8>,
) {
    for (at, event) in events {
        let (port, buttons) = match *event {
            Input::SkunkboardLine(ref line) => (
                SKUNKBOARD_LINE,
                u16::try_from(line.len()).expect("validated Skunkboard line length"),
            ),
            Input::Pad { port, buttons } => (port, buttons),
            Input::Reset => (2, 0),
            Input::Keypad { port, keys } => (KEYPAD_PORT + port, keys),
            Input::Tray(open) => (3, u16::from(open)),
            Input::Disc(disc) => (4, disc.unwrap_or(u16::MAX)),
            Input::Attach { port, device } => (ATTACH_PORT + port, u16::from(device as u8)),
            Input::Socket {
                port,
                socket,
                connected,
            } => (
                SOCKET_PORT + port,
                u16::from(socket) << 1 | u16::from(connected),
            ),
            Input::SocketPad {
                port,
                socket,
                buttons,
            } => (TAP_PAD_PORT + 4 * port + socket, buttons),
            Input::SocketKeypad { port, socket, keys } => {
                (TAP_KEYPAD_PORT + 4 * port + socket, keys)
            }
            Input::Motion {
                port,
                dx,
                dy,
                buttons,
            } => (
                MOTION_PORT + 4 * port + buttons,
                u16::from_le_bytes([dx.to_le_bytes()[0], dy.to_le_bytes()[0]]),
            ),
        };
        bytes.extend_from_slice(&at.edge.to_le_bytes());
        bytes.push(port);
        bytes.extend_from_slice(&buttons.to_le_bytes());
        if let Input::SkunkboardLine(line) = event {
            bytes.extend_from_slice(line);
        }
    }
}

pub(super) fn decode_events(
    mut bytes: &[u8],
    cd: bool,
    disc_count: u32,
    skunk: bool,
) -> Result<InputQueue, StateError> {
    let mut pending = VecDeque::new();
    while !bytes.is_empty() {
        let (record, rest) = bytes
            .split_at_checked(EVENT_SIZE)
            .ok_or(StateError::Invalid)?;
        bytes = rest;
        let (edge, rest) = record.split_first_chunk().ok_or(StateError::Invalid)?;
        let (&port, buttons) = rest.split_first().ok_or(StateError::Invalid)?;
        let edge = u64::from_le_bytes(*edge);
        let buttons = u16::from_le_bytes(buttons.try_into().map_err(|_| StateError::Invalid)?);
        if edge == u64::MAX
            || pending
                .back()
                .is_some_and(|(time, _): &(Time, Input)| edge < time.edge)
        {
            return Err(StateError::Invalid);
        }
        let event = match port {
            SKUNKBOARD_LINE => {
                if !skunk {
                    return Err(StateError::Incompatible);
                }
                let (line, tail) = bytes
                    .split_at_checked(usize::from(buttons))
                    .ok_or(StateError::Invalid)?;
                bytes = tail;
                Input::skunkboard_line(line).ok_or(StateError::Invalid)?
            }
            0 | 1 => Input::Pad { port, buttons },
            2 if buttons == 0 => Input::Reset,
            3 if cd && buttons <= 1 => Input::Tray(buttons == 1),
            4 if cd && buttons == u16::MAX => Input::Disc(None),
            4 if cd && u32::from(buttons) < disc_count => Input::Disc(Some(buttons)),
            5 | 6 if buttons < 0x1000 => Input::Keypad {
                port: port - KEYPAD_PORT,
                keys: buttons,
            },
            7 | 8 => {
                let port = port - ATTACH_PORT;
                let device = u8::try_from(buttons)
                    .ok()
                    .and_then(Controller::from_code)
                    .filter(|device| device.fits(port))
                    .ok_or(StateError::Invalid)?;
                Input::Attach { port, device }
            }
            9 | 10 if buttons < 8 => Input::Socket {
                port: port - SOCKET_PORT,
                socket: buttons.to_le_bytes()[0] >> 1,
                connected: buttons & 1 != 0,
            },
            16..=23 => Input::SocketPad {
                port: (port - TAP_PAD_PORT) / 4,
                socket: (port - TAP_PAD_PORT) % 4,
                buttons,
            },
            24..=31 if buttons < 0x1000 => Input::SocketKeypad {
                port: (port - TAP_KEYPAD_PORT) / 4,
                socket: (port - TAP_KEYPAD_PORT) % 4,
                keys: buttons,
            },
            32..=39 => {
                let [dx, dy] = buttons.to_le_bytes();
                let (dx, dy) = (i8::from_le_bytes([dx]), i8::from_le_bytes([dy]));
                if [dx, dy]
                    .iter()
                    .any(|&states| i32::from(states).abs() > MOTION_LIMIT)
                {
                    return Err(StateError::Invalid);
                }
                Input::Motion {
                    port: (port - MOTION_PORT) / 4,
                    dx,
                    dy,
                    buttons: (port - MOTION_PORT) % 4,
                }
            }
            _ => return Err(StateError::Invalid),
        };
        pending.push_back((Time::jag(edge), event));
    }
    Ok(pending)
}

#[cfg(test)]
mod tests {
    use top_core::jag::Pad;

    use super::super::input;
    use super::*;

    #[test]
    fn skunkboard_journal_rejects_bad_lines_and_other_boards() {
        let mut bytes = 0_u64.to_le_bytes().to_vec();
        bytes.extend([SKUNKBOARD_LINE, 2, 0, b'A']);
        assert_eq!(
            decode_events(&bytes, false, 0, true),
            Err(StateError::Invalid)
        );
        bytes.push(0);
        assert_eq!(
            decode_events(&bytes, false, 0, true),
            Err(StateError::Invalid)
        );
        *bytes.last_mut().unwrap() = b'B';
        assert_eq!(
            decode_events(&bytes, false, 0, false),
            Err(StateError::Incompatible)
        );
        assert_eq!(decode_events(&bytes, false, 0, true).unwrap().len(), 1);
        bytes[9..11].copy_from_slice(&256_u16.to_le_bytes());
        bytes.resize(EVENT_SIZE + 256, b'C');
        assert_eq!(
            decode_events(&bytes, false, 0, true),
            Err(StateError::Invalid)
        );
    }

    #[test]
    fn a_recorded_journal_replays_the_same_port_state() {
        // Tick, journal port byte and levels: buttons on both pads, keypad
        // keys on both, then a release that leaves the other group held.
        let records: [(u64, u8, u16); 6] = [
            (8, 0, 0x0118),
            (8, 5, 0x0001),
            (16, 1, 0x0007),
            (24, 6, 0x0800),
            (32, 0, 0),
            (40, 2, 0),
        ];
        let mut journal = Vec::new();
        for (edge, port, levels) in records {
            journal.extend_from_slice(&edge.to_le_bytes());
            journal.push(port);
            journal.extend_from_slice(&levels.to_le_bytes());
        }
        let events = decode_events(&journal, false, 0, false).unwrap();
        let mut encoded = Vec::new();
        encode_events(&events, &mut encoded);
        assert_eq!(encoded, journal);

        let mut pads = [Pad::default(); 2];
        for (_, event) in events {
            match event {
                Input::Pad { port, buttons } => {
                    let pad = &mut pads[usize::from(port)];
                    *pad = input::with_buttons(*pad, buttons);
                }
                Input::Keypad { port, keys } => {
                    let pad = &mut pads[usize::from(port)];
                    *pad = input::with_keypad(*pad, keys);
                }
                _ => {}
            }
        }
        // Port 1 keeps keypad 1 (J11, row 1). Port 2 holds B, C, Option
        // and keypad # (J8, row 3).
        assert_eq!(pads[0].rows, [0, 0x08, 0, 0]);
        assert_eq!(pads[1].rows, [0, 0x10, 0x10, 0x11]);
    }

    #[test]
    fn device_tap_and_motion_records_round_trip() {
        let events: InputQueue = [
            Input::Attach {
                port: 1,
                device: Controller::MouseAmiga,
            },
            Input::Socket {
                port: 0,
                socket: 3,
                connected: false,
            },
            Input::SocketPad {
                port: 1,
                socket: 3,
                buttons: 0x3fff,
            },
            Input::SocketKeypad {
                port: 0,
                socket: 2,
                keys: 0xfff,
            },
            Input::Motion {
                port: 1,
                dx: -64,
                dy: 64,
                buttons: 3,
            },
        ]
        .into_iter()
        .map(|input| (Time::jag(8), input))
        .collect();
        let mut journal = Vec::new();
        encode_events(&events, &mut journal);
        assert_eq!(decode_events(&journal, false, 0, false).unwrap(), events);
        // A mouse does not fit the first port.
        let mut refused = 8_u64.to_le_bytes().to_vec();
        refused.extend_from_slice(&[ATTACH_PORT, Controller::MouseSt as u8, 0]);
        assert_eq!(
            decode_events(&refused, false, 0, false),
            Err(StateError::Invalid)
        );
    }

    #[test]
    fn a_keypad_record_with_a_fourth_column_bit_is_refused() {
        let mut journal = 8_u64.to_le_bytes().to_vec();
        journal.push(KEYPAD_PORT);
        journal.extend_from_slice(&0x1000_u16.to_le_bytes());
        assert_eq!(
            decode_events(&journal, false, 0, false),
            Err(StateError::Invalid)
        );
    }
}
