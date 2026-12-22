// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;
use core::any::Any;

use top_core::{Time, a7800::BoardEvent};
use top_host_api::{A7800Page, A7800Probe};

use super::{audio, cpu_bus, display_list, dma_budget, graphics, guest, memory, symbols};

pub(super) trait Collect: Sized {
    const LIMIT: usize;
    fn capture(event: BoardEvent) -> Option<Self>;
}

/// A page can replace its capture with a collector that also journals
/// derived state. Its mark must restore anything changed by event delivery.
pub(super) trait Collector: Default {
    type Mark;

    fn active(&self) -> bool;
    fn set_enabled(&mut self, enabled: bool, at: Time);
    fn page(&self) -> Option<&dyn Any>;
    fn clear(&mut self, at: Time);
    fn record(&mut self, event: BoardEvent);
    fn mark(&self) -> Self::Mark;
    fn rewind(&mut self, mark: &Self::Mark);
}

/// A page's retained records in board order. The coverage starts at the
/// attach or restore cut, or at the first cut of a subsequent field.
pub struct Capture<T> {
    events: Vec<T>,
    since: Option<Time>,
    dropped: usize,
}

impl<T> Default for Capture<T> {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            since: None,
            dropped: 0,
        }
    }
}

impl<T> Capture<T> {
    #[must_use]
    pub fn events(&self) -> &[T] {
        &self.events
    }

    #[must_use]
    pub const fn since(&self) -> Option<Time> {
        self.since
    }

    #[must_use]
    pub const fn dropped(&self) -> usize {
        self.dropped
    }
}

impl<T: Collect + 'static> Collector for Capture<T> {
    type Mark = Mark;

    fn active(&self) -> bool {
        self.since.is_some()
    }

    fn set_enabled(&mut self, enabled: bool, at: Time) {
        if enabled != self.since.is_some() {
            if enabled {
                self.since = Some(at);
            } else {
                *self = Self::default();
            }
        }
    }

    fn page(&self) -> Option<&dyn Any> {
        self.since.map(|_| self as &dyn Any)
    }

    fn clear(&mut self, at: Time) {
        if self.since.is_some() {
            self.events.clear();
            self.dropped = 0;
            self.since = Some(at);
        }
    }

    fn mark(&self) -> Mark {
        Mark {
            len: self.events.len(),
            dropped: self.dropped,
        }
    }

    fn rewind(&mut self, mark: &Mark) {
        self.events.truncate(mark.len);
        self.dropped = mark.dropped;
    }

    fn record(&mut self, event: BoardEvent) {
        if self.since.is_some()
            && let Some(record) = T::capture(event)
        {
            if self.events.len() < T::LIMIT {
                self.events.push(record);
            } else {
                self.dropped = self.dropped.saturating_add(1);
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Mark {
    len: usize,
    dropped: usize,
}

pub(super) fn page_capture<T: 'static>(
    probe: &dyn A7800Probe,
    page: A7800Page,
) -> Option<&Capture<T>> {
    probe.page(page)?.downcast_ref()
}

macro_rules! collectors {
    ($($page:ident => $module:ident),+ $(,)?) => {
        #[derive(Default)]
        pub(super) struct Collectors {
            $(pub(super) $module: $module::Collector,)+
        }

        pub(super) struct Marks {
            $($module: <$module::Collector as Collector>::Mark,)+
        }

        impl Collectors {
            pub(super) fn active(&self) -> bool {
                $(self.$module.active())||+
            }

            pub(super) fn set_enabled(&mut self, page: A7800Page, enabled: bool, at: Time) {
                match page {
                    $(A7800Page::$page => self.$module.set_enabled(enabled, at),)+
                }
            }

            pub(super) fn page(&self, page: A7800Page) -> Option<&dyn Any> {
                match page {
                    $(A7800Page::$page => self.$module.page(),)+
                }
            }

            pub(super) fn clear(&mut self, at: Time) {
                $(self.$module.clear(at);)+
            }

            pub(super) fn record(&mut self, event: BoardEvent) {
                if matches!(event, BoardEvent::Guest { .. }) {
                    self.guest.record(event);
                    self.cpu_bus.record(event);
                    return;
                }
                $(self.$module.record(event);)+
            }

            pub(super) fn mark(&self) -> Marks {
                Marks { $($module: self.$module.mark(),)+ }
            }

            pub(super) fn rewind(&mut self, mark: &Marks) {
                $(self.$module.rewind(&mark.$module);)+
            }
        }
    };
}

collectors! {
    CpuBus => cpu_bus,
    DisplayList => display_list,
    DmaBudget => dma_budget,
    Graphics => graphics,
    Audio => audio,
    Memory => memory,
    Symbols => symbols,
    Guest => guest,
}
