// SPDX-License-Identifier: MPL-2.0
//! The machine's file is also the session image. The only extra input level
//! is Sound, which has no readable bit in the key matrix.

use alloc::{vec, vec::Vec};

use top_core::wswan::WswanExt;
use top_host_api::{StateContext, StateError};
use top_state::file::{self, Directory, Key, SessionChunk};

use super::WswanSession;
use crate::{save_set::Lineage, state::file_error};

const SOUND: Key = Key {
    tag: *b"WSSB",
    path: [0; 4],
    kind: 0x80,
};

impl WswanSession {
    pub(super) fn save_bytes(&self, ctx: StateContext) -> Result<Vec<u8>, StateError> {
        if ctx == StateContext::SameInstanceManaged {
            return Err(StateError::Unsupported);
        }
        let chunk = SessionChunk {
            key: SOUND,
            version: 1,
            layout: 0,
            payload: &[u8::from(self.sound_down)],
        };
        let mut scratch = self.system.state_scratch();
        let (bound, _) = self
            .system
            .wswan_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = vec![0; bound + chunk.encoded_len().map_err(file_error)?];
        let used = self
            .system
            .wswan_save_file(&mut bytes, &mut scratch, &[chunk])
            .map_err(file_error)?;
        bytes.truncate(used);
        Ok(bytes)
    }

    pub(super) fn load_bytes(&mut self, ctx: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        if ctx == StateContext::SameInstanceManaged {
            return Err(StateError::Unsupported);
        }
        let mut scratch = self.system.state_scratch();
        let (_, count) = self
            .system
            .wswan_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::new(count + 8);
        let sound = file::session_chunks(bytes, &mut directory)
            .map_err(file_error)?
            .find(|chunk| chunk.key == SOUND);
        let down = match sound {
            None => false,
            Some(SessionChunk {
                version: 1,
                layout: 0,
                payload: [level @ 0..=1],
                ..
            }) => *level != 0,
            Some(_) => return Err(StateError::Invalid),
        };
        self.system
            .wswan_load_file(bytes, &mut scratch, &mut directory)
            .map_err(file_error)?;
        self.sound_down = down;
        self.step_ticks = None;
        self.video
            .restore(self.system.machine().board.picture.bytes());
        self.restored(if ctx == StateContext::SameInstance {
            Lineage::Retained
        } else {
            Lineage::Foreign
        });
        Ok(())
    }
}
