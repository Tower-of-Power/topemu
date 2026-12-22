// SPDX-License-Identifier: MPL-2.0
//! Confirmed PC-FX backup generations and private working copies (ADR-0037 §9).

use alloc::vec::Vec;
use top_core::{
    System,
    pcfx::{Pcfx, PcfxSaveStore},
};

use super::WriteAck;

/// Stable raw image name shared across every PC-FX game and BIOS revision.
#[must_use]
pub const fn pcfx_backup_filename(store: PcfxSaveStore) -> &'static str {
    match store {
        PcfxSaveStore::Internal => "pcfx-internal.bkp",
        PcfxSaveStore::FxBmp => "pcfx-fxbmp.bkp",
    }
}

struct Store {
    confirmed: Vec<u8>,
    confirmed_generation: u64,
    persisted_generation: u64,
    observed_generation: u64,
    pending: Option<(u64, u64)>,
    next_id: u64,
    dirty: bool,
    detached: bool,
    notice: bool,
}

impl Store {
    fn new(image: &[u8], generation: u64) -> Self {
        Self {
            confirmed: image.to_vec(),
            confirmed_generation: generation,
            persisted_generation: generation,
            observed_generation: generation,
            pending: None,
            next_id: 0,
            dirty: false,
            detached: false,
            notice: false,
        }
    }

    fn confirm(&mut self, image: &[u8], generation: u64) {
        if self.detached || self.observed_generation == generation {
            return;
        }
        self.observed_generation = generation;
        self.confirmed_generation = generation;
        self.confirmed.copy_from_slice(image);
        self.dirty = true;
    }

    fn restore(&mut self, image: &[u8]) {
        if self.confirmed != image {
            self.detach();
        }
    }

    fn detach(&mut self) {
        if !self.detached {
            self.detached = true;
            self.notice = true;
        }
    }

    fn offer(&mut self) -> Option<(u64, Vec<u8>)> {
        if self.detached || !self.dirty || self.pending.is_some() {
            return None;
        }
        let id = self.next_id;
        self.next_id = id.wrapping_add(1);
        self.pending = Some((id, self.confirmed_generation));
        self.dirty = false;
        Some((id, self.confirmed.clone()))
    }

    fn acknowledge(&mut self, id: u64, ack: WriteAck) -> bool {
        let Some((_, generation)) = self.pending.take_if(|(pending, _)| *pending == id) else {
            return false;
        };
        match ack {
            WriteAck::Complete => self.persisted_generation = generation,
            WriteAck::Incomplete => self.dirty = true,
        }
        true
    }
}

pub(crate) struct PcfxBackups([Option<Store>; 2]);

impl PcfxBackups {
    pub(crate) fn new(system: &System<Pcfx>) -> Self {
        Self(PcfxSaveStore::ALL.map(|store| {
            system
                .pcfx_backup(store)
                .map(|(image, generation)| Store::new(image, generation))
        }))
    }

    pub(crate) fn confirm(&mut self, system: &System<Pcfx>) {
        self.visit(system, Store::confirm);
    }

    pub(crate) fn restore(&mut self, system: &System<Pcfx>) {
        self.visit(system, |state, image, _| state.restore(image));
    }

    pub(crate) fn rebase(&mut self, system: &System<Pcfx>) {
        self.visit(system, |state, _, generation| {
            state.observed_generation = generation;
        });
    }

    pub(crate) fn detach(&mut self, store: PcfxSaveStore) {
        if let Some(state) = &mut self.0[store as usize] {
            state.detach();
        }
    }

    pub(crate) fn take_notice(&mut self) -> Option<PcfxSaveStore> {
        PcfxSaveStore::ALL.into_iter().find(|&store| {
            self.0[store as usize]
                .as_mut()
                .is_some_and(|state| core::mem::take(&mut state.notice))
        })
    }

    pub(crate) fn offer(&mut self, store: PcfxSaveStore) -> Option<(u64, Vec<u8>)> {
        self.0[store as usize].as_mut()?.offer()
    }

    pub(crate) fn acknowledge(&mut self, store: PcfxSaveStore, id: u64, ack: WriteAck) -> bool {
        self.0[store as usize]
            .as_mut()
            .is_some_and(|state| state.acknowledge(id, ack))
    }

    pub(crate) fn persisted_generation(&self, store: PcfxSaveStore) -> Option<u64> {
        Some(self.0[store as usize].as_ref()?.persisted_generation)
    }

    fn visit(&mut self, system: &System<Pcfx>, mut update: impl FnMut(&mut Store, &[u8], u64)) {
        for store in PcfxSaveStore::ALL {
            if let Some(state) = &mut self.0[store as usize]
                && let Some((image, generation)) = system.pcfx_backup(store)
            {
                update(state, image, generation);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledgement_tracks_the_offered_generation_and_retries_the_latest_confirmation() {
        let mut store = Store::new(&[0], 0);
        assert!(store.offer().is_none());

        store.confirm(&[1], 1);
        let (first, image) = store.offer().unwrap();
        assert_eq!(image, [1]);
        store.confirm(&[2], 2);
        assert!(store.offer().is_none());
        assert!(!store.acknowledge(first.wrapping_add(1), WriteAck::Complete));
        assert!(store.acknowledge(first, WriteAck::Complete));
        assert_eq!(store.persisted_generation, 1);

        let (second, image) = store.offer().unwrap();
        assert_eq!(image, [2]);
        store.confirm(&[3], 3);
        assert!(store.acknowledge(second, WriteAck::Incomplete));
        assert_eq!(store.persisted_generation, 1);
        let (retry, image) = store.offer().unwrap();
        assert_eq!(image, [3]);
        assert!(store.acknowledge(retry, WriteAck::Complete));
        assert_eq!(store.persisted_generation, 3);
        assert!(store.offer().is_none());
    }

    #[test]
    fn private_restore_is_permanent_even_after_loading_the_shared_image() {
        let mut store = Store::new(&[2], 0);
        store.restore(&[1]);
        assert!(store.notice);
        store.restore(&[2]);
        store.confirm(&[3], 1);
        assert!(store.offer().is_none());
        assert_eq!(store.persisted_generation, 0);
    }
}
