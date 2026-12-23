// SPDX-License-Identifier: MPL-2.0
//! Mount the resolved primary cartridge and encode its local mapper latch.

use sha2::{Digest, Sha256};
use top_cart::a8::{Cartridge, Claims, Resolution, Scheme, Slot};
use top_state::{Pod, StateError, file::Medium};

use crate::LaunchError;

#[derive(Clone, Copy, Default)]
pub(super) struct CartIdentity {
    pub(super) scheme: Option<Scheme>,
    hash: [u8; 32],
    len: u64,
}

impl CartIdentity {
    pub(super) fn mount(resolved: &Resolution<'_>) -> Result<(Self, Slot), LaunchError> {
        let cart = Cartridge::new(resolved.scheme, resolved.payload.into())
            .map_err(LaunchError::Cartridge)?;
        let identity = Self {
            scheme: Some(resolved.scheme),
            // Hash original file-order bytes, before any rewiring.
            hash: Sha256::digest(resolved.payload).into(),
            len: resolved.payload.len() as u64,
        };
        Ok((identity, Slot::Mounted(cart)))
    }

    pub(super) const fn medium(self) -> Medium {
        Medium {
            hash: self.hash,
            len: self.len,
        }
    }

    pub(super) fn type_id(self) -> u32 {
        self.scheme.map_or(0, Scheme::cart_type)
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct MapperState {
    #[id(1)]
    type_id: u32,
    #[id(2)]
    latch: u8,
}

impl MapperState {
    pub(super) fn capture(slot: &Slot) -> Self {
        match slot {
            Slot::Empty => Self {
                type_id: 0,
                latch: 0,
            },
            Slot::Mounted(cart) => Self {
                type_id: cart.scheme().cart_type(),
                latch: cart.mapper_latch(),
            },
        }
    }

    pub(super) fn restore(self, slot: &mut Slot) {
        if let Slot::Mounted(cart) = slot {
            cart.restore_mapper_latch(self.latch)
                .expect("validated cartridge latch");
        }
    }

    pub(super) fn claims(self, identity: CartIdentity) -> Result<Claims, StateError> {
        if self.type_id != identity.type_id() {
            return Err(StateError::InvalidScalar);
        }
        match identity.scheme {
            Some(scheme) => scheme.mapper_claims(self.latch),
            None if self.latch == 0 => Ok(Claims::default()),
            None => Err(StateError::InvalidScalar),
        }
    }
}
