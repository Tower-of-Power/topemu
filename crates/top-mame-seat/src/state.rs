// SPDX-License-Identifier: MPL-2.0
//! Ephemeral host buffers only. No TOPB or native state layout. The keyed
//! checksum catches corrupt buffers. Each hard reset increments the epoch.
//! As with the executable, the same-instance caller must be trusted.

use std::hash::BuildHasher;

use top_host_api::{StateContext, StateError, StateSink, StateSource, StateToken};

use crate::{Fault, Inputs, MameSession, Position, Reader, wire};

// Generation, reset epoch, staged controls, position and checksum.
const OVERHEAD: usize = 8 + 8 + 5 + 40 + 8;

impl MameSession {
    pub(super) fn save(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        if ctx != StateContext::SameInstance {
            return Err(StateError::Unsupported);
        }
        let bytes = self
            .exchange(wire::SAVE, &[], wire::MAX_STATE + 24)
            .map_err(|error| {
                if error == Fault::Unavailable {
                    StateError::Unsupported
                } else {
                    StateError::Invalid
                }
            })?;
        let mut reader = Reader(&bytes);
        let stamp = self
            .validate(reader.stamp())
            .map_err(|_| StateError::Invalid)?;
        if stamp != self.position.stamp || reader.0.is_empty() {
            return self
                .validate(Err(Fault::BadCut))
                .map_err(|_| StateError::Invalid);
        }

        let mut image = Vec::new();
        image.extend(self.peer.generation().to_le_bytes());
        image.extend(self.reset_epoch.to_le_bytes());
        image.extend(self.inputs.encode());
        self.position.encode(&mut image);
        image.extend(reader.0);
        let check = self.state_check.hash_one(&image[..]);
        image.extend(check.to_le_bytes());
        sink.write(&image)?;
        Ok(StateToken::Unmanaged)
    }

    pub(super) fn load(
        &mut self,
        ctx: StateContext,
        src: StateSource<'_>,
    ) -> Result<(), StateError> {
        let (StateContext::SameInstance, StateSource::Bytes(bytes)) = (ctx, src) else {
            return Err(StateError::Unsupported);
        };
        if bytes.len() <= OVERHEAD || bytes.len() > wire::MAX_STATE + OVERHEAD {
            return Err(StateError::Invalid);
        }
        let (image, check) = bytes.split_at(bytes.len() - 8);
        let mut reader = Reader(image);
        if reader.number() != Ok(self.peer.generation())
            || reader.number() != Ok(self.reset_epoch)
            || self.state_check.hash_one(image).to_le_bytes() != check
        {
            return Err(StateError::Incompatible);
        }
        let [soft, a, b, c, d] = reader.take().map_err(|_| StateError::Invalid)?;
        let inputs = Inputs {
            soft_reset: soft != 0,
            pads: [u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])],
        };
        let request = reader.0;
        let position = Position::decode(&mut reader).map_err(|_| StateError::Invalid)?;
        let reply = self
            .exchange(wire::LOAD, request, 24 + 20)
            .map_err(|_| StateError::Invalid)?;
        let mut reader = Reader(&reply);
        if reader.stamp() != Ok(position.stamp) {
            return self
                .validate(Err(Fault::BadCut))
                .map_err(|_| StateError::Invalid);
        }
        let grid = self
            .validate(reader.grid())
            .map_err(|_| StateError::Invalid)?;
        self.position = position;
        self.grid = grid;
        self.inputs = inputs;
        self.pixels.clear();
        self.blocks.clear();
        // PcmBatch counts delivered samples, even across a hosted load.
        Ok(())
    }
}
