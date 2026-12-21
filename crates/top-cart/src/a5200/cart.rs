// SPDX-License-Identifier: MPL-2.0
//! The mounted cartridge: the one interface the board drives.

use alloc::sync::Arc;
use top_state::{StateError, pod_struct};

use super::Scheme;

/// Mapper state of any 5200 scheme. Unused registers are zero.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CartState {
    /// CART type ID of the mounted scheme.
    scheme: u8,
    /// Bank registers. Fixed schemes have none.
    banks: [u8; 2],
}

pod_struct!(CartState { 1 => scheme: u8, 2 => banks: [u8; 2] });

/// The ROM mapping behind one CPU address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Window {
    /// Selected bank of this window.
    pub bank: u8,
    /// Number of banks the window selects from.
    pub banks: u8,
    /// Payload offset of the byte at the queried address.
    pub offset: usize,
}

/// An inclusive address range whose accesses switch banks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Hotspot {
    pub first: u16,
    pub last: u16,
    pub on_read: bool,
    pub on_write: bool,
}

/// Side-effect-free cartridge inspection for debuggers.
pub trait Introspect {
    fn scheme(&self) -> Scheme;
    /// `None` when the cart drives nothing at `address`.
    fn window(&self, address: u16) -> Option<Window>;
    fn hotspots(&self) -> &'static [Hotspot];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartridgeError {
    UnsupportedScheme(Scheme),
    Length { scheme: Scheme, len: usize },
}

impl core::fmt::Display for CartridgeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedScheme(scheme) => write!(
                f,
                "Atari 5200 cartridge type {} is not supported yet",
                scheme.cart_type()
            ),
            Self::Length { scheme, len } => write!(
                f,
                "Atari 5200 cartridge type {} cannot hold {len} bytes",
                scheme.cart_type()
            ),
        }
    }
}

impl core::error::Error for CartridgeError {}

/// A mounted cartridge. See the module header for the board contract.
#[derive(Clone, Debug)]
pub struct Cartridge {
    scheme: Scheme,
    rom: Arc<[u8]>,
}

impl Cartridge {
    /// Mount a payload without any transport header.
    ///
    /// # Errors
    /// Refuses a scheme this build does not run and a payload of the wrong size.
    pub fn new(scheme: Scheme, rom: Arc<[u8]>) -> Result<Self, CartridgeError> {
        if scheme.linear_offset(0x8000).is_none() {
            return Err(CartridgeError::UnsupportedScheme(scheme));
        }
        if rom.len() != scheme.payload_len() {
            return Err(CartridgeError::Length {
                scheme,
                len: rom.len(),
            });
        }
        Ok(Self { scheme, rom })
    }

    /// The payload, in its original order.
    #[must_use]
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    /// Reset bank state for a cold start. Fixed schemes have none.
    pub fn power_on(&mut self) {}

    /// A real bus read, including any bank switch it causes.
    pub fn read(&mut self, address: u16) -> Option<u8> {
        self.peek(address)
    }

    /// The byte a read would return, leaving the mapper alone.
    #[must_use]
    pub fn peek(&self, address: u16) -> Option<u8> {
        self.window(address).map(|window| self.rom[window.offset])
    }

    /// A real bus write. Fixed schemes ignore it.
    pub fn write(&mut self, _address: u16, _data: u8) {}

    #[must_use]
    pub fn state(&self) -> CartState {
        CartState {
            // Every CART type ID fits a byte.
            scheme: self.scheme as u8,
            banks: [0; 2],
        }
    }

    /// # Errors
    /// Rejects state from another scheme or with impossible banks, changing nothing.
    pub fn restore(&mut self, state: CartState) -> Result<(), StateError> {
        if state == self.state() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

impl Introspect for Cartridge {
    fn scheme(&self) -> Scheme {
        self.scheme
    }

    fn window(&self, address: u16) -> Option<Window> {
        self.scheme.linear_offset(address).map(|offset| Window {
            bank: 0,
            banks: 1,
            offset,
        })
    }

    fn hotspots(&self) -> &'static [Hotspot] {
        &[]
    }
}

#[cfg(test)]
mod tests {
    use alloc::{sync::Arc, vec::Vec};

    use super::{CartState, Cartridge, CartridgeError, Introspect, Scheme};

    /// Each 8 KiB chunk holds its own index.
    fn rom(len: usize) -> Arc<[u8]> {
        (0..len)
            .map(|i| u8::try_from(i >> 13).unwrap())
            .collect::<Vec<_>>()
            .into()
    }

    #[test]
    fn sixteen_kib_wirings_differ_in_the_middle_windows() {
        for (scheme, chunks) in [
            (Scheme::Linear16OneChip, [0, 1, 0, 1]),
            (Scheme::Linear16TwoChip, [0, 0, 1, 1]),
        ] {
            let mut cart = Cartridge::new(scheme, rom(0x4000)).unwrap();
            for (base, chunk) in [0x4000, 0x6000, 0x8000, 0xa000].into_iter().zip(chunks) {
                cart.write(base, 0xff);
                assert_eq!(cart.read(base), Some(chunk));
                assert_eq!(cart.peek(base), Some(chunk));
            }
            assert_eq!(cart.read(0x3fff), None);
            assert_eq!(cart.read(0xc000), None);
            assert!(cart.hotspots().is_empty());
        }
    }

    #[test]
    fn mounting_and_restore_refusals_are_typed() {
        for scheme in [
            Scheme::BountyBob,
            Scheme::BountyBobFixedFirst,
            Scheme::SuperCart64,
            Scheme::SuperCart512,
        ] {
            assert_eq!(
                Cartridge::new(scheme, rom(scheme.payload_len())).unwrap_err(),
                CartridgeError::UnsupportedScheme(scheme)
            );
        }
        assert!(matches!(
            Cartridge::new(Scheme::Linear8, rom(0x1000)),
            Err(CartridgeError::Length { len: 0x1000, .. })
        ));
        let mut cart = Cartridge::new(Scheme::Linear8, rom(0x2000)).unwrap();
        let state = cart.state();
        assert_eq!(cart.restore(state), Ok(()));
        assert!(cart.restore(CartState::default()).is_err());
    }
}
