// SPDX-License-Identifier: MPL-2.0
use alloc::{sync::Arc, vec::Vec};
use top_core::{
    Slot, System,
    lynx::{Lynx, LynxFileTools, LynxRunExt, LynxStateExt, Machine},
};
use top_host_api::{FieldInfo, OptionDef, PortDevice, StateContext, StateError};
use top_state::{HashCache, Scratch, StateHash};

use super::{JOYPAD, LynxCheckpoint, LynxSession, Pcm, option_schema, present::Picture};
use crate::{
    RewindCapture, RewindResult,
    rewind::{RewindPicture, Ring},
    state::{file_error, positional_error},
};

const HEADER: [u8; 8] = [b'L', b'Y', b'N', b'X', 1, super::LYNX_FRAME_CUT, 0, 0];

pub(super) struct States {
    pub(super) recovery: Slot<Machine>,
    pub(super) endpoint: Option<Slot<Machine>>,
    pub(super) pcm: Pcm,
    pub(super) options: Vec<OptionDef>,
    pub(super) ports: [PortDevice; 1],
    scratch: Scratch<Machine>,
    hash: Option<HashCache>,
    file: Option<LynxFileTools>,
    history: Option<Ring<Picture>>,
}

impl States {
    pub(super) fn new(system: &System<Lynx>) -> Self {
        Self {
            recovery: system.slot(),
            endpoint: None,
            pcm: Pcm {
                first: 0,
                frames: Vec::with_capacity(1_201),
            },
            options: option_schema(),
            ports: [PortDevice {
                id: JOYPAD,
                label: "Atari Lynx controls".into(),
            }],
            scratch: system.state_scratch(),
            hash: None,
            file: None,
            history: None,
        }
    }

    fn file(&mut self, system: &System<Lynx>) -> Result<&mut LynxFileTools, StateError> {
        if self.file.is_none() {
            self.file = Some(system.lynx_file_tools().map_err(file_error)?);
        }
        self.file.as_mut().ok_or(StateError::Invalid)
    }
}

impl RewindPicture for Picture {
    fn retained_bytes(&self) -> usize {
        self.retained_bytes()
    }
}

impl LynxSession {
    /// Hash the canonical machine state, including durable memory.
    ///
    /// # Errors
    /// Refuses a provisional or invalid cut.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        let hash = self
            .states
            .hash
            .get_or_insert_with(|| self.system.hash_tools().1);
        self.system
            .state_hash(&mut self.states.scratch, hash)
            .map_err(positional_error)
    }

    /// Take a same-instance Slot and the selected field's retained prefix.
    ///
    /// # Errors
    /// Refuses an invalid cut.
    pub fn checkpoint(&mut self) -> Result<LynxCheckpoint, StateError> {
        let mut slot = self.system.slot();
        self.system.save(&mut slot).map_err(positional_error)?;
        Ok(LynxCheckpoint {
            slot,
            capture: self
                .capture
                .as_ref()
                .map(|capture| (capture.clone(), self.arena.clone())),
            incomplete: self.incomplete,
        })
    }

    /// Restore a Slot atomically and retain its original selected target.
    ///
    /// # Errors
    /// Refuses claims or an incompatible slot.
    pub fn restore_checkpoint(
        &mut self,
        checkpoint: &mut LynxCheckpoint,
    ) -> Result<(), StateError> {
        self.allow_mutation().map_err(|_| StateError::Refused)?;
        self.system
            .load(&mut checkpoint.slot)
            .map_err(positional_error)?;
        self.detach_if_changed();
        self.clear_rewind();
        self.after_restore();
        self.incomplete = checkpoint.incomplete;
        if let Some((capture, arena)) = &checkpoint.capture {
            self.capture = Some(capture.clone());
            self.arena.clone_from(arena);
        }
        Ok(())
    }

    /// Encode state identity and native bytes. Mid-field File bytes omit the
    /// host's observation prefix.
    ///
    /// # Errors
    /// Refuses an invalid machine cut or unsupported state context.
    pub fn save_bytes(&mut self, context: StateContext) -> Result<Vec<u8>, StateError> {
        let mut bytes = HEADER.to_vec();
        bytes.push(u8::from(self.capture.is_some() || self.incomplete));
        let header = bytes.len();
        match context {
            StateContext::File => {
                let tools = self.states.file(&self.system)?;
                bytes.resize(header + tools.bound, 0);
                let used = self
                    .system
                    .lynx_save_file(&mut bytes[header..], tools)
                    .map_err(file_error)?;
                bytes.truncate(header + used);
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                bytes.resize(header + self.system.lynx_positional_len(), 0);
                self.system
                    .lynx_encode(&mut bytes[header..], &mut self.states.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        Ok(bytes)
    }

    /// Install external state atomically and detach its durable bytes from the writer.
    ///
    /// # Errors
    /// Refuses claims and mismatched or invalid state bytes.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        self.allow_mutation().map_err(|_| StateError::Refused)?;
        let bytes = bytes
            .strip_prefix(&HEADER)
            .ok_or(StateError::Incompatible)?;
        let (&partial, bytes) = bytes.split_first().ok_or(StateError::Invalid)?;
        if partial > 1 {
            return Err(StateError::Invalid);
        }
        match context {
            StateContext::File => {
                let tools = self.states.file(&self.system)?;
                self.system
                    .lynx_load_file(bytes, tools)
                    .map_err(file_error)?;
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .lynx_decode(bytes, &mut self.states.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        self.detached = true;
        self.clear_rewind();
        self.after_restore();
        self.incomplete = partial != 0;
        Ok(())
    }

    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if self.allow_mutation().is_err()
            || fields == 0
            || self.system.lynx_positional_len() + 256 > bytes
        {
            return false;
        }
        let fields = fields.min(usize::MAX - 1);
        if let Some(history) = &mut self.states.history {
            history.resize_limits(bytes, fields);
        } else {
            self.states.history = Some(Ring::new(bytes, fields));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.states.history = None;
    }

    pub(super) fn clear_rewind(&mut self) {
        if let Some(history) = &mut self.states.history {
            history.clear();
        }
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.states
            .history
            .as_ref()
            .map_or(0, |history| history.available(self.cut()))
    }

    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.states
            .history
            .as_ref()
            .map_or((0, 0, false), Ring::usage)
    }

    /// Take one confirmed cut for the rewind ring.
    ///
    /// # Errors
    /// Refuses an invalid checkpoint.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        if self.capture.is_some() || self.speculative || self.allow_mutation().is_err() {
            return Ok(None);
        }
        let cut = self.cut();
        let size = self.system.lynx_positional_len();
        let Some(history) = &mut self.states.history else {
            return Ok(None);
        };
        if history.ends_at(cut) {
            return Ok(None);
        }
        let picture = self.picture.frame().map(|_| Arc::new(self.picture.clone()));
        history.capture(
            &mut self.system,
            &mut self.states.scratch,
            (cut.edge, size),
            picture,
        )
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.states
            .history
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    /// # Errors
    /// Refuses claims, an unavailable cut or an invalid rewind image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.allow_mutation().map_err(|_| StateError::Refused)?;
        let cut = self.cut();
        let states = &mut *self.states;
        let history = states.history.as_mut().ok_or(StateError::Unsupported)?;
        let (_, picture) = history.restore_cut(cut, fields, |bytes| {
            self.system
                .lynx_decode(bytes, &mut states.scratch)
                .map_err(positional_error)
        })?;
        self.detach_if_changed();
        self.after_restore();
        if let Some(picture) = picture.filter(|picture| picture.matches(self.presentation)) {
            self.picture.clone_from(&picture);
            self.picture.invalidate_history();
        }
        Ok(())
    }

    fn detach_if_changed(&mut self) {
        self.detached |= !self.saves.matches(&self.system);
    }

    // Only the predicted picture escapes. The save writer, main PCM and fps
    // are observed solely at the authoritative cut.
    pub(super) fn predict_picture(&mut self, info: FieldInfo) {
        let Some((depth, slot)) = &mut self.prediction else {
            return;
        };
        let rendered = crate::run_ahead::with_private_slot(&mut self.system, slot, |system| {
            for index in 1..=depth.get() {
                super::apply_ram(system, &self.patches);
                let field = system.lynx_field();
                let opening_pixel = system.lynx_lcd().pixel();
                let mut writer = self.arena.writer();
                if !matches!(
                    system.run_lynx_until_video(field.target, &mut self.states.recovery, &mut writer),
                    top_core::RunOutcome::Reached(cut) if cut == field.target
                ) {
                    return false;
                }
                if index == depth.get()
                    && let Some(field) = system.finish_lynx_field(field, writer)
                {
                    self.picture.invalidate_history();
                    self.picture.render(
                        &field,
                        info,
                        opening_pixel,
                        self.presentation,
                        super::display_flags(system),
                    );
                    return true;
                }
            }
            false
        });
        if rendered == Some(true) {
            self.picture.invalidate_history();
        }
    }
}
