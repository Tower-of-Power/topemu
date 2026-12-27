// SPDX-License-Identifier: MPL-2.0
//! Ephemeral buffers for a trusted host. The keyed checksum covers both the
//! host observations and opaque bytes. Its key changes on every launch and
//! reset. Nothing in this envelope becomes part of the TPB1 protocol.

use std::hash::BuildHasher;

use serde_json::json;
use top_host_api::{StateContext, StateError, StateSink, StateSource, StateToken};

use crate::{
    Fault, TpbSession,
    process::MAX_BINARY,
    wire::{Observation, Size},
};

// Frame, width, height, pads, raster length and trailing checksum.
const OVERHEAD: usize = 8 + 4 + 4 + 2 + 2 + 4 + 8;

fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N], StateError> {
    let (word, rest) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
    *bytes = rest;
    Ok(*word)
}

impl TpbSession {
    pub(super) fn save(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        if ctx != StateContext::SameInstance || !self.hello.state {
            return Err(StateError::Unsupported);
        }
        let opaque = self
            .peer
            .call(&json!({"cmd":"save_state"}), vec![], |reply| {
                Ok(reply.binary)
            })
            .map_err(|error| match error {
                Fault::Refused(_) => StateError::Unsupported,
                _ => StateError::Invalid,
            })?;
        let current = &self.current;
        let length = u32::try_from(current.pixels.len()).map_err(|_| StateError::Invalid)?;
        let mut bytes = Vec::with_capacity(OVERHEAD + current.pixels.len() + opaque.len());
        bytes.extend(current.frame.to_le_bytes());
        bytes.extend(current.size.width.to_le_bytes());
        bytes.extend(current.size.height.to_le_bytes());
        for buttons in self.held {
            bytes.extend(buttons.to_le_bytes());
        }
        bytes.extend(length.to_le_bytes());
        bytes.extend_from_slice(&current.pixels);
        bytes.extend(opaque);
        let check = self.state_check.hash_one(&bytes[..]);
        bytes.extend(check.to_le_bytes());
        sink.write(&bytes)?;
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
        if !self.hello.state {
            return Err(StateError::Unsupported);
        }
        if !(OVERHEAD..=OVERHEAD + 8_847_360 * 4 + MAX_BINARY).contains(&bytes.len()) {
            return Err(StateError::Invalid);
        }
        let (mut data, check) = bytes.split_at(bytes.len() - 8);
        if self.state_check.hash_one(data).to_le_bytes() != check {
            return Err(StateError::Incompatible);
        }
        let frame = u64::from_le_bytes(take(&mut data)?);
        let size = Size {
            width: u32::from_le_bytes(take(&mut data)?),
            height: u32::from_le_bytes(take(&mut data)?),
        };
        let held = [
            u16::from_le_bytes(take(&mut data)?),
            u16::from_le_bytes(take(&mut data)?),
        ];
        let length = u32::from_le_bytes(take(&mut data)?) as usize;
        let (cached, opaque) = data.split_at_checked(length).ok_or(StateError::Invalid)?;
        let stride = self.hello.stride;
        let restored = self
            .peer
            .call(&json!({"cmd":"load_state"}), opaque.to_vec(), |reply| {
                Observation::decode(reply, stride, frame, Some((size, cached)))
            })
            .map_err(|_| StateError::Invalid)?;
        self.current = restored;
        self.held = held;
        // The delivered-sample count belongs to the host and never rewinds.
        Ok(())
    }
}
