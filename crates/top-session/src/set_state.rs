// SPDX-License-Identifier: MPL-2.0
//! Saved states, slots and rewind. A state file is the machine's own, with
//! the label and thumbnail of a slot as session chunks.

macro_rules! set_state {
    ($session:ident,$machine:ident,$requirements:ident,$save:ident,$load:ident,$fingerprint:ident,$size:ident,$encode:ident,$decode:ident) => {
        use alloc::{sync::Arc, vec, vec::Vec};

        use sha2::{Digest, Sha256};

        use top_host_api::{StateContext, StateError};
        use top_state::file::{Directory, SessionChunk};

        use $crate::{
            HostedRewindPicture, RewindCapture, RewindResult,
            history::History,
            hosted_rewind::StoredPicture,
            save_set::Lineage,
            state::{encode_slot, file_error, positional_error, thumbnail},
        };

        /// Directory entries kept for session chunks.
        const SESSION_CHUNKS: usize = 8;

        pub(super) type Timeline = History<$machine, StoredPicture<()>>;

        impl $session {
            /// Whether a slot can name a picture at the current cut.
            #[must_use]
            pub const fn slot_ready(&self) -> bool {
                self.cut().edge != 0
            }

            fn file(&self, chunks: &[SessionChunk<'_>]) -> Result<Vec<u8>, StateError> {
                let mut scratch = self.system.state_scratch();
                let (bound, _) = self
                    .system
                    .$requirements(&mut scratch)
                    .map_err(file_error)?;
                let mut bytes = vec![0; bound];
                let used = self
                    .system
                    .$save(&mut bytes, &mut scratch, chunks)
                    .map_err(file_error)?;
                bytes.truncate(used);
                Ok(bytes)
            }

            /// A state file with the label and the picture of the current cut.
            ///
            /// # Errors
            /// Refuses the power-on cut.
            pub fn save_named_slot(&self, label: &str) -> Result<Vec<u8>, StateError> {
                if !self.slot_ready() {
                    return Err(StateError::Invalid);
                }
                let mut scratch = self.system.state_scratch();
                let (bound, _) = self
                    .system
                    .$requirements(&mut scratch)
                    .map_err(file_error)?;
                encode_slot(
                    (self.cut().edge - 1) / self.frame_ticks,
                    Sha256::digest(self.system.$fingerprint()).into(),
                    label,
                    &thumbnail(self.video.frame()),
                    bound,
                    |out, chunks| self.system.$save(out, &mut scratch, chunks),
                )
            }

            pub(super) fn save_bytes(&self, context: StateContext) -> Result<Vec<u8>, StateError> {
                match context {
                    StateContext::File => self.file(&[]),
                    StateContext::SameInstance
                    | StateContext::SameBinary
                    | StateContext::Netplay => {
                        let mut bytes = Vec::new();
                        self.image(&mut bytes)?;
                        Ok(bytes)
                    }
                    StateContext::SameInstanceManaged => Err(StateError::Unsupported),
                }
            }

            fn image(&self, bytes: &mut Vec<u8>) -> Result<(), StateError> {
                bytes.clear();
                bytes.resize(self.system.$size(), 0);
                self.system
                    .$encode(bytes, &mut self.system.state_scratch())
                    .map_err(positional_error)
            }

            pub(super) fn load_bytes(
                &mut self,
                context: StateContext,
                bytes: &[u8],
            ) -> Result<(), StateError> {
                self.restore(context, bytes)?;
                self.forget_rewind();
                Ok(())
            }

            /// Replaces the machine's state, or changes nothing on an error.
            pub(super) fn restore(
                &mut self,
                context: StateContext,
                bytes: &[u8],
            ) -> Result<(), StateError> {
                let mut scratch = self.system.state_scratch();
                match context {
                    StateContext::File => {
                        let (_, entries) = self
                            .system
                            .$requirements(&mut scratch)
                            .map_err(file_error)?;
                        let mut directory = Directory::new(entries + SESSION_CHUNKS);
                        self.system
                            .$load(bytes, &mut scratch, &mut directory)
                            .map_err(file_error)?;
                    }
                    StateContext::SameInstance
                    | StateContext::SameBinary
                    | StateContext::Netplay => {
                        self.system
                            .$decode(bytes, &mut scratch)
                            .map_err(positional_error)?;
                    }
                    StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
                }
                self.restored(None);
                self.restored_nvram(match context {
                    StateContext::SameInstance => Lineage::Retained,
                    _ => Lineage::Foreign,
                });
                Ok(())
            }

            /// Picture and sound follow a machine that is at another cut.
            fn restored(&mut self, picture: Option<&HostedRewindPicture>) {
                self.video.samples.clear();
                self.restore_picture(picture);
            }

            pub(super) fn forget_rewind(&mut self) {
                if let Some(history) = &mut self.history {
                    history.forget();
                }
            }

            /// Sets the largest number of bytes and of frames kept for rewind, and
            /// keeps the history that fits. Refuses limits that cannot hold one state.
            pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
                if fields == 0 || self.system.$size() >= bytes {
                    self.history = None;
                    return false;
                }
                if let Some(history) = &mut self.history {
                    history.set_limits(bytes, fields);
                } else {
                    self.history = Some(History::new(&self.system, bytes, fields));
                }
                true
            }

            pub fn disable_rewind(&mut self) {
                self.history = None;
            }

            #[must_use]
            pub fn rewind_available(&self) -> usize {
                let history = self.history.as_ref();
                history.map_or(0, |history| history.available(self.cut()))
            }

            #[must_use]
            pub fn rewind_storage(&self) -> (usize, usize, bool) {
                let history = self.history.as_ref();
                history.map_or((0, 0, false), History::usage)
            }

            /// Keeps the current cut and gives a job that makes it smaller.
            ///
            /// # Errors
            /// The state could not be written.
            pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
                if !self.slot_ready() {
                    return Ok(None);
                }
                let cut = self.cut();
                let history = self.history.as_mut();
                let Some(history) = history.filter(|history| !history.ends_at(cut)) else {
                    return Ok(None);
                };
                let picture = StoredPicture::new(Arc::new(self.video.store()), ());
                history.capture(&mut self.system, Some(Arc::new(picture)))
            }

            pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
                let history = self.history.as_mut();
                history.is_some_and(|history| history.accept(result))
            }

            /// Goes back to an earlier frame.
            ///
            /// # Errors
            /// The frame is not kept.
            pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
                let history = self.history.as_mut().ok_or(StateError::Invalid)?;
                let stored = history.rewind(&mut self.system, fields)?;
                // A damaged picture loses only itself: the machine is right.
                let picture = stored.and_then(|stored| stored.pixels().ok());
                self.restored(picture.as_deref());
                self.restored_nvram(Lineage::Retained);
                Ok(())
            }
        }
    };
}
pub(crate) use set_state;
