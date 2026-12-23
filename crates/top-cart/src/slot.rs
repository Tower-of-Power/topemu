// SPDX-License-Identifier: MPL-2.0
//! Cartridge edge connector and the chain of units behind it (ADR-0041 §2.2).
//!
//! A pass-through board (XBAND modem, lock-on) has its own cartridge edge.
//! It owns the cartridge plugged there by value, so one [`Cartridge`] is the
//! whole chain. A [`SlotPath`] names a unit by its position in that chain.
//! Nothing is plugged or pulled after power-on.

use super::{
    Beat, Box, CartConfig, CartError, CartScalars, Cartridge, CycleReq, Mapper, MemBlock, Stateful,
    lock_on, xband,
};

/// Depth of a unit from the slot that owns the chain. It is bounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SlotPath(u8);

impl SlotPath {
    /// The cartridge in the owning slot.
    pub const EDGE: Self = Self(0);
    /// The cartridge plugged into the one at [`Self::EDGE`].
    pub const THROUGH: Self = Self(1);
    const LAST: Self = Self(2);

    /// The next position away from the console, or `None` past the bound.
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        if self.0 < Self::LAST.0 {
            Some(Self(self.0 + 1))
        } else {
            None
        }
    }
}

/// What sits on one cartridge edge.
pub(super) enum CartSlot {
    Empty,
    Cart(Box<Cartridge>),
}

impl CartSlot {
    pub(super) fn cart(&self) -> Option<&Cartridge> {
        match self {
            Self::Empty => None,
            Self::Cart(cart) => Some(cart),
        }
    }

    pub(super) fn cart_mut(&mut self) -> Option<&mut Cartridge> {
        match self {
            Self::Empty => None,
            Self::Cart(cart) => Some(cart),
        }
    }

    /// Earliest device deadline of the units behind this edge.
    pub(super) fn next_change(&self) -> u64 {
        self.cart().map_or(u64::MAX, Cartridge::fresh_output_change)
    }
}

impl Cartridge {
    /// Fit `cart` to this board's own edge.
    ///
    /// # Errors
    /// Refuses an edge already in use and a chain longer than [`SlotPath`]
    /// can address.
    pub(super) fn plug(&mut self, cart: Self) -> Result<(), CartError> {
        let taken = self.through.cart().is_some();
        if taken || cart.units().any(|(path, _)| path.next().is_none()) {
            return Err(CartError::Board);
        }
        self.through = CartSlot::Cart(Box::new(cart));
        self.refresh_output_change();
        Ok(())
    }

    /// Whether this board leaves `addr` to the unit on its edge.
    pub(super) fn selects_through(&self, addr: u32) -> bool {
        let latches = &self.scalars.mapper;
        match self.config.board.mapper {
            Mapper::Xband => latches.xband_game_selected(),
            Mapper::LockOnUnit { .. } => lock_on::shows_top(latches.control, addr),
            _ => false,
        }
    }

    /// The unit on this board's edge, if it is the one that answers at `addr`.
    pub(super) fn selected_unit(&self, addr: u32) -> Option<&Self> {
        self.through.cart().filter(|_| self.selects_through(addr))
    }

    /// The XBAND selector stays with the modem even while the game is selected.
    pub(super) fn selector_write(&self, beat: Beat, req: &CycleReq) -> bool {
        self.config.board.mapper == Mapper::Xband && xband::selector_write(beat, req)
    }

    /// The units of this chain from the console outwards, with their position.
    pub fn units(&self) -> impl Iterator<Item = (SlotPath, &Self)> {
        core::iter::successors(Some((SlotPath::EDGE, self)), |&(path, unit)| {
            Some((path.next()?, unit.through.cart()?))
        })
    }

    /// The unit at `path`, if the chain reaches it.
    #[must_use]
    pub fn unit(&self, path: SlotPath) -> Option<&Self> {
        self.units()
            .find_map(|(at, unit)| (at == path).then_some(unit))
    }

    /// Edit one unit, then refresh the deadlines of every unit that owns it.
    fn edit_unit<T>(&mut self, path: SlotPath, edit: impl FnOnce(&mut Self) -> T) -> Option<T> {
        let mut unit = &mut *self;
        for _ in 0..path.0 {
            unit = unit.through.cart_mut()?;
        }
        let result = edit(unit);
        // A deadline is recomputed from the chain's scalars, not from the cached
        // value of the next unit, so the order of this walk does not matter.
        let mut owner = Some(self);
        while let Some(unit) = owner {
            unit.refresh_output_change();
            owner = unit.through.cart_mut();
        }
        Some(result)
    }

    /// Restore configuration of the unit at `path`.
    #[must_use]
    pub fn unit_config(&self, path: SlotPath) -> Option<CartConfig> {
        self.unit(path).map(|unit| unit.config)
    }

    /// Mutable device state of the unit at `path`.
    #[must_use]
    pub fn unit_scalars(&self, path: SlotPath) -> Option<CartScalars> {
        self.unit(path).map(|unit| unit.scalars)
    }

    /// Load the device state of the unit at `path`; an absent unit is ignored.
    pub fn load_unit_scalars(&mut self, path: SlotPath, scalars: &CartScalars) {
        self.edit_unit(path, |unit| unit.load_scalars(scalars));
    }

    /// The battery image of the unit at `path`, if it has retained storage.
    #[must_use]
    pub fn unit_save(&self, path: SlotPath) -> Option<&[u8]> {
        self.unit(path)
            .map(Self::export_save)
            .filter(|bytes| !bytes.is_empty())
    }

    /// Import a battery image into the unit at `path`. The other units keep
    /// their own storage.
    ///
    /// # Errors
    /// Refuses a missing battery device or the wrong byte count.
    pub fn import_unit_save(&mut self, path: SlotPath, bytes: &[u8]) -> Result<(), CartError> {
        if self.unit_save(path).is_none() {
            return Err(CartError::NoNativeInterface);
        }
        self.edit_unit(path, |unit| unit.import_save(bytes))
            .ok_or(CartError::NoNativeInterface)?
    }

    /// Visit the memory blocks of every unit from the console outwards.
    pub(super) fn chain_blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        let mut next = Some(self);
        while let Some(unit) = next {
            unit.own_blocks_mut(&mut f);
            next = unit.through.cart_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::{CartError, Cartridge, SlotPath};
    use crate::{Board, Image, Lane, ParallelKind, ParallelSave, Save, SaveGate, Stateful, Time};

    fn unit(path: [u8; 4], fill: u8) -> Cartridge {
        let board = Board {
            save: Save::Parallel(ParallelSave {
                start: 0x20_0000,
                end: 0x20_0003,
                bytes: 4,
                lane: Lane::Both,
                gate: SaveGate::Standard {
                    protect_wired: true,
                },
                kind: ParallelKind::Sram,
                retained: true,
                other_lane_rom: false,
            }),
            ..Board::linear(1000)
        };
        let image = Image::from_raw(vec![fill; 0x400].into_boxed_slice());
        Cartridge::new(image, board, path).unwrap()
    }

    fn chain() -> Cartridge {
        let mut inner = unit(*b"in 1", 1);
        inner.plug(unit(*b"in 2", 2)).unwrap();
        let mut outer = unit(*b"edge", 0);
        outer.plug(inner).unwrap();
        outer
    }

    #[test]
    fn units_are_visited_from_the_console_outwards() {
        let cart = chain();
        let seen = cart.units().map(|(path, unit)| (path.0, unit.rom[0]));
        assert!(seen.eq([(0, 0), (1, 1), (2, 2)]));
        assert_eq!(cart.unit(SlotPath::THROUGH).unwrap().rom[0], 1);
        assert!(unit(*b"edge", 0).unit(SlotPath::THROUGH).is_none());
    }

    #[test]
    fn a_chain_past_the_bound_is_refused() {
        let mut cart = unit(*b"edge", 3);
        assert_eq!(cart.plug(chain()), Err(CartError::Board));
        assert_eq!(cart.units().count(), 1);
        cart.plug(unit(*b"in 1", 1)).unwrap();
        assert_eq!(cart.plug(unit(*b"in 2", 2)), Err(CartError::Board));
        assert_eq!(cart.unit(SlotPath::THROUGH).unwrap().rom[0], 1);
    }

    #[test]
    fn each_unit_keeps_its_own_save_and_blocks() {
        let mut cart = chain();
        cart.import_unit_save(SlotPath::LAST, &[1, 2, 3, 4])
            .unwrap();
        assert_eq!(cart.unit_save(SlotPath::EDGE).unwrap(), &[0; 4]);
        assert_eq!(cart.unit_save(SlotPath::THROUGH).unwrap(), &[0; 4]);
        assert_eq!(cart.unit_save(SlotPath::LAST).unwrap(), &[1, 2, 3, 4]);
        assert_eq!(
            cart.import_unit_save(SlotPath::EDGE, &[0; 3]),
            Err(CartError::SaveLength)
        );

        let mut paths = vec![];
        cart.blocks(|block| paths.push(block.id().path));
        assert_eq!(paths, [*b"edge", *b"in 1", *b"in 2"]);
        let mut mutable = vec![];
        cart.blocks_mut(|block| mutable.push(block.id().path));
        assert_eq!(mutable, paths);
    }

    #[test]
    fn a_nested_deadline_reaches_the_owning_slot() {
        let mut cart = chain();
        let mut scalars = cart.unit_scalars(SlotPath::LAST).unwrap();
        scalars.serial.deadline = Some(77);
        cart.load_unit_scalars(SlotPath::LAST, &scalars);
        assert_eq!(top_bus::Device::next_output_change(&cart), Time::md(77));
    }
}
