// SPDX-License-Identifier: MPL-2.0
//! Fail a stalled scheduler regression by dispatch count, without wall-clock timing.
use core::num::NonZeroU32;
use top_core::{Counters, Exec, ProbeEvent, ResumeSet, TableKind};

pub struct Bounded<'a, X> {
    inner: &'a mut X,
    remaining: u32,
}

impl<'a, X> Bounded<'a, X> {
    pub fn new(inner: &'a mut X) -> Self {
        Self {
            inner,
            remaining: 1_000_000,
        }
    }
}

impl<X: Exec> Exec for Bounded<'_, X> {
    type Obs = X::Obs;
    const STEPPED: bool = X::STEPPED;
    const COUNTED: bool = true;

    fn counters(&mut self) -> Option<&mut Counters> {
        assert!(
            self.remaining != 0,
            "scheduler regression exceeded its dispatch cap"
        );
        self.remaining -= 1;
        self.inner.counters()
    }
    fn observer(&mut self) -> Option<&mut Self::Obs> {
        self.inner.observer()
    }
    fn table_kind(&self) -> TableKind {
        self.inner.table_kind()
    }
    fn steps(&self) -> NonZeroU32 {
        self.inner.steps()
    }
    fn stopping(&self) -> bool {
        self.inner.stopping()
    }
    fn resumed(&self, event: &ProbeEvent) -> bool {
        self.inner.resumed(event)
    }
    fn resume_set(&self) -> Option<&ResumeSet> {
        self.inner.resume_set()
    }
}
