// SPDX-License-Identifier: MPL-2.0
use alloc::{collections::VecDeque, vec};
use top_core::jag::SaveKind;
use top_host_api::{StateContext, StateError, StateSink, Time};

use super::{INPUT_LIMIT, Input, JagSession};
use crate::state::{file_error, positional_error};

const MAGIC: &[u8; 4] = b"JHS1";
const EVENT_SIZE: usize = 11;

fn file(context: StateContext) -> Result<bool, StateError> {
    match context {
        StateContext::File => Ok(true),
        StateContext::SameInstance | StateContext::SameBinary => Ok(false),
        _ => Err(StateError::Unsupported),
    }
}

impl JagSession {
    pub(super) fn save_bytes(
        &self,
        context: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<(), StateError> {
        let bytes = if file(context)? {
            let mut tools = self.system.jag_file_tools().map_err(file_error)?;
            let mut bytes = vec![0; tools.bound];
            let used = self
                .system
                .jag_save_file(&mut bytes, &mut tools)
                .map_err(file_error)?;
            bytes.truncate(used);
            bytes
        } else {
            let mut bytes = vec![0; self.system.jag_positional_len()];
            self.system
                .jag_encode(&mut bytes, &mut self.system.state_scratch())
                .map_err(positional_error)?;
            bytes
        };
        sink.write(MAGIC)?;
        for save in &self.saves {
            sink.write(&save.as_ref().map_or([0; 32], |save| save.initial_digest))?;
        }
        let count = u16::try_from(self.events.len()).map_err(|_| StateError::Invalid)?;
        sink.write(&count.to_le_bytes())?;
        for (at, event) in &self.events {
            let (port, buttons) = match *event {
                Input::Pad { port, buttons } => (port, buttons),
                Input::Reset => (2, 0),
            };
            sink.write(&at.edge.to_le_bytes())?;
            sink.write(&[port])?;
            sink.write(&buttons.to_le_bytes())?;
        }
        sink.write(&bytes)
    }

    pub(super) fn load_bytes(
        &mut self,
        context: StateContext,
        bytes: &[u8],
    ) -> Result<(), StateError> {
        let is_file = file(context)?;
        let mut bytes = bytes.strip_prefix(MAGIC).ok_or(StateError::Incompatible)?;
        for save in &self.saves {
            let (digest, remaining) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
            if *digest != save.as_ref().map_or([0; 32], |save| save.initial_digest) {
                return Err(StateError::Incompatible);
            }
            bytes = remaining;
        }
        let (count, bytes) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
        let count = usize::from(u16::from_le_bytes(*count));
        if count > INPUT_LIMIT {
            return Err(StateError::Invalid);
        }
        let (journal, core) = bytes
            .split_at_checked(count * EVENT_SIZE)
            .ok_or(StateError::Invalid)?;
        let pending = decode_events(journal)?;

        self.system
            .save(&mut self.recovery)
            .map_err(positional_error)?;
        if is_file {
            let mut tools = self.system.jag_file_tools().map_err(file_error)?;
            self.system
                .jag_load_file(core, &mut tools)
                .map_err(file_error)?;
        } else {
            let mut scratch = self.system.state_scratch();
            self.system
                .jag_decode(core, &mut scratch)
                .map_err(positional_error)?;
        }
        if pending
            .front()
            .is_some_and(|(at, _)| at.edge < self.cut().edge)
        {
            self.system
                .load(&mut self.recovery)
                .map_err(positional_error)?;
            return Err(StateError::Invalid);
        }

        self.events = pending;
        self.field = None;
        self.video.invalidate_prefix();
        let _ = self.pause.take_debug_pause();
        let _ = self.pause.take_field_pause();
        for kind in SaveKind::ALL {
            if let Some(journal) = &mut self.saves[kind as usize]
                && let Some(image) = self.system.jag_save_image(kind)
            {
                journal.restored(image);
            }
        }
        self.private = false;
        Ok(())
    }
}

fn decode_events(bytes: &[u8]) -> Result<VecDeque<(Time, Input)>, StateError> {
    let mut pending = VecDeque::new();
    for record in bytes.chunks_exact(EVENT_SIZE) {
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
            0 | 1 => Input::Pad { port, buttons },
            2 if buttons == 0 => Input::Reset,
            _ => return Err(StateError::Invalid),
        };
        pending.push_back((Time::jag(edge), event));
    }
    Ok(pending)
}
