// SPDX-License-Identifier: MPL-2.0
//! Owner-local derived leaves. Nothing in this module implements Pod/Stateful.
use core::cell::Cell;

#[derive(Clone, Copy)]
pub(crate) struct Deadline(pub(crate) Option<u64>);

/// A mutation advances the owner's generation. A hit is valid only in the
/// generation in which it was independently derived. Expiry/floor guards in
/// the query are additional requirements, never substitutes for invalidation.
pub(crate) struct Leaf<T: Copy> {
    generation: Cell<u64>,
    cached: Cell<Option<(u64, T)>>,
}
impl<T: Copy> Default for Leaf<T> {
    fn default() -> Self {
        Self {
            generation: Cell::new(0),
            cached: Cell::new(None),
        }
    }
}
impl<T: Copy> Leaf<T> {
    pub(crate) fn get(&self) -> Option<T> {
        self.cached
            .get()
            .filter(|(g, _)| *g == self.generation.get())
            .map(|(_, v)| v)
    }
    pub(crate) fn set(&self, value: Option<T>) {
        self.cached.set(value.map(|v| (self.generation.get(), v)));
    }
    pub(crate) fn invalidate(&self) {
        let next = self.generation.get().wrapping_add(1);
        if next == 0 {
            self.cached.set(None);
        }
        self.generation.set(next);
    }
}
#[derive(Default)]
pub(crate) struct Calendar {
    pub(crate) dma: Leaf<crate::dma::Selection>,
    pub(crate) sci: Leaf<Deadline>,
    pub(crate) watchdog: Leaf<Deadline>,
}
impl Calendar {
    pub(crate) fn invalidate(&self) {
        self.dma.invalidate();
        self.sci.invalidate();
        self.watchdog.invalidate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn producer_generations_preserve_unaffected_leaves_and_reject_aba() {
        let calendar = Calendar::default();
        calendar.sci.set(Some(Deadline(Some(42))));
        calendar.watchdog.set(Some(Deadline(Some(84))));
        calendar.sci.invalidate();
        assert!(calendar.sci.get().is_none());
        assert_eq!(calendar.watchdog.get().unwrap().0, Some(84));
        calendar.sci.set(Some(Deadline(Some(43))));
        calendar.sci.generation.set(u64::MAX);
        calendar.sci.invalidate();
        assert!(calendar.sci.get().is_none());
        calendar.invalidate();
        assert!(calendar.watchdog.get().is_none());
    }
}
