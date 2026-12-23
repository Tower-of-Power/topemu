// SPDX-License-Identifier: MPL-2.0
//! The mounted cartridge: the one interface the board drives.

use alloc::sync::Arc;
use top_state::{StateError, pod_struct};

use super::Scheme;

/// Mapper state of any 5200 scheme. Unused registers are zero. Bounty Bob
/// keeps the `$4000` and `$5000` window banks, `SuperCart` its bank in the first.
///
/// There is no scheme-independent cold value: [`Cartridge::state`] reports the
/// mounted cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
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

const fn hotspot(first: u16, last: u16) -> Hotspot {
    Hotspot {
        first,
        last,
        on_read: true,
        on_write: true,
    }
}

static BOUNTY_BOB_HOTSPOTS: [Hotspot; 2] = [hotspot(0x4ff6, 0x4ff9), hotspot(0x5ff6, 0x5ff9)];
static SUPER_CART_HOTSPOTS: [Hotspot; 1] = [hotspot(0xbfc0, 0xbfff)];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartridgeError {
    Length { scheme: Scheme, len: usize },
}

impl core::fmt::Display for CartridgeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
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
    patches: Arc<[(usize, u8)]>,
    /// Live bank registers, laid out as in [`CartState`].
    banks: [u8; 2],
    // Payload base for each 4 KiB CPU page. An undriven page starts past ROM.
    page_base: [usize; 16],
    first_hotspot: u32,
}

impl Cartridge {
    /// Mount a payload without any transport header.
    ///
    /// # Errors
    /// Refuses a payload of the wrong size.
    pub fn new(scheme: Scheme, rom: Arc<[u8]>) -> Result<Self, CartridgeError> {
        if rom.len() != scheme.payload_len() {
            return Err(CartridgeError::Length {
                scheme,
                len: rom.len(),
            });
        }
        let mut cart = Self {
            scheme,
            rom,
            patches: Arc::default(),
            banks: [0; 2],
            page_base: [0; 16],
            first_hotspot: 0,
        };
        cart.first_hotspot = cart
            .hotspots()
            .iter()
            .map(|pin| u32::from(pin.first))
            .min()
            .unwrap_or(0x1_0000);
        cart.map_pages();
        Ok(cart)
    }

    /// The payload, in its original order.
    #[must_use]
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    /// The live bank selectors in window order.
    #[must_use]
    pub const fn banks(&self) -> [u8; 2] {
        self.banks
    }

    /// Reset bank state for a cold start: every register selects bank 0.
    pub fn power_on(&mut self) {
        self.banks = [0; 2];
        self.map_pages();
    }

    /// Whether a selecting read drives the newly selected bank.
    #[must_use]
    pub const fn reads_from_switched_bank(&self) -> bool {
        self.super_cart_banks().is_some()
    }

    /// A real bus read, including any bank switch it causes.
    #[inline]
    pub fn read(&mut self, address: u16) -> Option<u8> {
        if u32::from(address) >= self.first_hotspot {
            return self.read_with_switch(address);
        }
        self.peek(address)
    }

    fn read_with_switch(&mut self, address: u16) -> Option<u8> {
        if self.reads_from_switched_bank() {
            // The byte comes from the newly selected bank.
            self.access(address);
            self.peek(address)
        } else {
            // Bounty Bob still drives the old bank during the selecting read.
            let byte = self.peek(address);
            self.access(address);
            byte
        }
    }

    /// The byte a read would return, leaving the mapper alone.
    #[must_use]
    #[inline]
    pub fn peek(&self, address: u16) -> Option<u8> {
        let offset = self.page_base[usize::from(address >> 12)] + usize::from(address & 0x0fff);
        let byte = self.rom.get(offset).copied()?;
        if !self.patches.is_empty()
            && let Ok(index) = self.patches.binary_search_by_key(&offset, |&(key, _)| key)
        {
            return Some(self.patches[index].1);
        }
        Some(byte)
    }

    fn map_pages(&mut self) {
        for page in 0..16u16 {
            self.page_base[usize::from(page)] = self
                .window(page << 12)
                .map_or(self.rom.len(), |window| window.offset);
        }
    }

    /// Atomically replace byte overlays, validating each logical window and bank.
    /// The immutable payload and live bank registers retain their original values.
    pub fn replace_patches(&mut self, writes: impl IntoIterator<Item = (u16, u8, u8)>) -> bool {
        let mut probe = self.clone();
        let mut patches = alloc::collections::BTreeMap::new();
        for (address, bank, value) in writes {
            probe.banks = [bank; 2];
            // Introspection reads the probe's selectors directly.
            let Some(window) = probe.window(address).filter(|window| bank < window.banks) else {
                return false;
            };
            patches.insert(window.offset, value);
        }
        self.patches = patches.into_iter().collect::<alloc::vec::Vec<_>>().into();
        true
    }

    /// A real bus write. Only the address matters. Fixed schemes ignore it.
    pub fn write(&mut self, address: u16, _data: u8) {
        self.access(address);
    }

    #[must_use]
    pub fn state(&self) -> CartState {
        CartState {
            // Every CART type ID fits a byte.
            scheme: self.scheme as u8,
            banks: self.banks,
        }
    }

    /// # Errors
    /// Rejects state from another scheme or with impossible banks, changing nothing.
    pub fn restore(&mut self, state: CartState) -> Result<(), StateError> {
        let limits = match self.scheme {
            Scheme::BountyBob | Scheme::BountyBobFixedFirst => [4, 4],
            _ => [self.super_cart_banks().unwrap_or(1), 1],
        };
        if state.scheme != self.state().scheme
            || state.banks[0] >= limits[0]
            || state.banks[1] >= limits[1]
        {
            return Err(StateError::InvalidScalar);
        }
        self.banks = state.banks;
        self.map_pages();
        Ok(())
    }

    /// Bank count of a `SuperCart`, `None` for every other scheme.
    const fn super_cart_banks(&self) -> Option<u8> {
        match self.scheme {
            Scheme::SuperCart64 => Some(2),
            Scheme::SuperCart128 => Some(4),
            Scheme::SuperCart256 => Some(8),
            Scheme::SuperCart512 => Some(16),
            _ => None,
        }
    }

    /// The bank switch caused by a real access to `address`.
    fn access(&mut self, address: u16) {
        let previous = self.banks;
        if let Some(count) = self.super_cart_banks() {
            // Address bits 3:2 carry the two bank bits being replaced.
            let [bank, _] = self.banks;
            let bits = address.to_le_bytes()[0] & 0x0c;
            let selected = match address {
                0xbfc0..=0xbfcf => (bank & 0x03) | bits,
                0xbfd0..=0xbfdf => (bank & 0x0c) | (bits >> 2),
                0xbfe0..=0xbfff => count - 1,
                _ => return,
            };
            // Bank counts are powers of two.
            self.banks[0] = selected & (count - 1);
        } else if matches!(self.scheme, Scheme::BountyBob | Scheme::BountyBobFixedFirst) {
            let window = match address {
                0x4ff6..=0x4ff9 => 0,
                0x5ff6..=0x5ff9 => 1,
                _ => return,
            };
            // The low nibble of each group runs 6 to 9.
            self.banks[window] = (address.to_le_bytes()[0] & 0x0f) - 6;
        }
        if self.banks != previous {
            self.map_pages();
        }
    }

    /// The two 4 KiB windows and the fixed 8 KiB of types 7 and 159.
    fn bounty_bob_window(&self, address: u16) -> Option<Window> {
        // Payload offsets of the fixed extent and of the two bank groups.
        let (fixed, groups) = if self.scheme == Scheme::BountyBobFixedFirst {
            (0x0000, [0x2000, 0x6000])
        } else {
            (0x8000, [0x0000, 0x4000])
        };
        let window = match address {
            0x4000..=0x4fff => 0,
            0x5000..=0x5fff => 1,
            0x8000..=0xbfff => {
                return Some(Window {
                    bank: 0,
                    banks: 1,
                    offset: fixed + usize::from(address & 0x1fff),
                });
            }
            _ => return None,
        };
        let bank = self.banks[window];
        Some(Window {
            bank,
            banks: 4,
            offset: groups[window] + usize::from(bank) * 0x1000 + usize::from(address & 0x0fff),
        })
    }
}

impl Introspect for Cartridge {
    fn scheme(&self) -> Scheme {
        self.scheme
    }

    fn window(&self, address: u16) -> Option<Window> {
        if matches!(self.scheme, Scheme::BountyBob | Scheme::BountyBobFixedFirst) {
            return self.bounty_bob_window(address);
        }
        if let Some(banks) = self.super_cart_banks() {
            let bank = self.banks[0];
            return (0x4000..0xc000).contains(&address).then(|| Window {
                bank,
                banks,
                offset: usize::from(bank) * 0x8000 + usize::from(address - 0x4000),
            });
        }
        self.scheme.linear_offset(address).map(|offset| Window {
            bank: 0,
            banks: 1,
            offset,
        })
    }

    fn hotspots(&self) -> &'static [Hotspot] {
        match self.scheme {
            Scheme::BountyBob | Scheme::BountyBobFixedFirst => &BOUNTY_BOB_HOTSPOTS,
            _ if self.super_cart_banks().is_some() => &SUPER_CART_HOTSPOTS,
            _ => &[],
        }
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
        assert!(matches!(
            Cartridge::new(Scheme::Linear8, rom(0x1000)),
            Err(CartridgeError::Length { len: 0x1000, .. })
        ));
        let mut cart = Cartridge::new(Scheme::Linear8, rom(0x2000)).unwrap();
        let state = cart.state();
        assert_eq!(cart.restore(state), Ok(()));
        let foreign = CartState {
            scheme: 0,
            banks: [0; 2],
        };
        assert!(cart.restore(foreign).is_err());
    }

    /// Each 4 KiB chunk holds its own index.
    fn chunked(scheme: Scheme) -> Cartridge {
        let rom = (0..scheme.payload_len())
            .map(|i| u8::try_from(i >> 12).unwrap())
            .collect::<Vec<_>>();
        Cartridge::new(scheme, rom.into()).unwrap()
    }

    fn uncached_byte(cart: &Cartridge, address: u16) -> Option<u8> {
        let offset = cart.window(address)?.offset;
        Some(
            cart.patches
                .binary_search_by_key(&offset, |&(key, _)| key)
                .map_or_else(|_| cart.rom[offset], |index| cart.patches[index].1),
        )
    }

    #[test]
    fn page_lookup_matches_uncached_windows_for_every_scheme() {
        for scheme in (0..=255).filter_map(Scheme::from_cart_type) {
            let rom = (0..scheme.payload_len())
                .map(|offset| {
                    let chunk = (offset >> 12).to_le_bytes()[0];
                    let [low, high, ..] = offset.to_le_bytes();
                    chunk.wrapping_mul(3) ^ low ^ high.rotate_left(4)
                })
                .collect::<Vec<_>>();
            let mut cart = Cartridge::new(scheme, rom.into()).unwrap();
            let first = cart.window(0x4000).unwrap().banks;
            let second = if first == 4 && !cart.reads_from_switched_bank() {
                4
            } else {
                1
            };
            for active in 0..first {
                for other in 0..second {
                    let mut state = cart.state();
                    state.banks = [active, other];
                    cart.restore(state).unwrap();
                    for address in 0..=u16::MAX {
                        assert_eq!(
                            cart.peek(address),
                            uncached_byte(&cart, address),
                            "{scheme:?} at {address:04x}"
                        );
                    }
                }
            }

            let [lower, upper] = cart.banks();
            let upper = if second == 1 { lower } else { upper };
            assert!(cart.replace_patches([(0x4abc, lower, 0x5a), (0x5def, upper, 0xa5)]));
            for address in 0..=u16::MAX {
                let before = uncached_byte(&cart, address);
                let actual = cart.read(address);
                let expected = if cart.reads_from_switched_bank() {
                    uncached_byte(&cart, address)
                } else {
                    before
                };
                assert_eq!(actual, expected, "{scheme:?} at {address:04x}");
            }
        }
    }

    #[test]
    fn bounty_bob_reads_the_old_bank_then_switches() {
        // First chunk of each bank group and of the fixed 8 KiB.
        for (scheme, first, second, fixed) in [
            (Scheme::BountyBob, 0, 4, 8),
            (Scheme::BountyBobFixedFirst, 2, 6, 0),
        ] {
            let mut cart = chunked(scheme);
            for (base, group) in [(0x4000, first), (0x5000, second)] {
                let mut old = 0;
                for bank in [3, 1, 2, 0] {
                    let hotspot = base + 0x0ff6 + u16::from(bank);
                    let before = cart.state();
                    assert_eq!(cart.peek(hotspot), Some(group + old));
                    assert_eq!(cart.state(), before);
                    assert_eq!(cart.read(hotspot), Some(group + old));
                    assert_eq!(cart.read(base), Some(group + bank));
                    old = bank;
                }
                cart.write(base + 0x0ff9, 0);
                assert_eq!(cart.peek(base), Some(group + 3));
                for near in [0x0ff5, 0x0ffa] {
                    cart.write(base + near, 0xff);
                    cart.read(base + near);
                    assert_eq!(cart.peek(base), Some(group + 3));
                }
            }
            for (address, chunk) in [(0x8000, 0), (0x9000, 1), (0xa000, 0), (0xbfff, 1)] {
                assert_eq!(cart.read(address), Some(fixed + chunk));
            }
            for undriven in [0x3fff, 0x6000, 0x7fff, 0xc000] {
                assert_eq!(cart.read(undriven), None);
            }

            let saved = cart.state();
            cart.power_on();
            assert_eq!(cart.peek(0x4000), Some(first));
            assert_eq!(cart.peek(0x5000), Some(second));
            assert_eq!(cart.restore(saved), Ok(()));
            assert_eq!(cart.peek(0x4000), Some(first + 3));
            assert_eq!(cart.peek(0x5000), Some(second + 3));
            let mut bad = saved;
            bad.banks[1] = 4;
            assert!(cart.restore(bad).is_err());
            assert_eq!(cart.state(), saved);
        }
    }

    #[test]
    fn super_cart_reads_the_newly_selected_bank() {
        for (scheme, count) in [
            (Scheme::SuperCart64, 2u8),
            (Scheme::SuperCart128, 4),
            (Scheme::SuperCart256, 8),
            (Scheme::SuperCart512, 16),
        ] {
            let mut cart = chunked(scheme);
            let bank = |cart: &Cartridge| cart.window(0x4000).unwrap().bank;
            // The top chunk of each 32 KiB bank.
            let last_chunk = |bank: u8| bank * 8 + 7;
            assert_eq!(bank(&cart), 0);
            assert_eq!(cart.peek(0xbffd), Some(last_chunk(0)));
            assert_eq!(bank(&cart), 0);
            // The first boot read already selects the last bank.
            assert_eq!(cart.read(0xbffd), Some(last_chunk(count - 1)));
            assert_eq!(cart.read(0x4000), Some((count - 1) * 8));

            // From all ones: clear the low pair, then set the high pair.
            assert_eq!(cart.read(0xbfd0), Some(last_chunk((count - 1) & 0x0c)));
            assert_eq!(cart.read(0xbfc4), Some(last_chunk(4 & (count - 1))));
            cart.write(0xbfdc, 0);
            assert_eq!(bank(&cart), 7 & (count - 1));
            cart.write(0xbfc8, 0xff);
            assert_eq!(bank(&cart), 0x0b & (count - 1));
            cart.read(0xbfbf);
            assert_eq!(bank(&cart), 0x0b & (count - 1));

            let saved = cart.state();
            cart.power_on();
            assert_eq!(bank(&cart), 0);
            cart.write(0xbfe0, 0);
            assert_eq!(bank(&cart), count - 1);
            assert_eq!(cart.restore(saved), Ok(()));
            assert_eq!(bank(&cart), 0x0b & (count - 1));
            let mut bad = saved;
            bad.banks[0] = count;
            assert!(cart.restore(bad).is_err());
            assert_eq!(cart.state(), saved);
        }
    }
}
