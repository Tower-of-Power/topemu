// SPDX-License-Identifier: MPL-2.0
//! Marks where a field spends its host time, for the performance panel.
//!
//! ARM60 and MADAM CEL have separate stages. DSPP includes CLIO audio DMA
//! transfers and active DAC edges. Only awake clocks count as DSPP work.
//! Video includes VDL/SAM fetches and CLIO scanout. The session counts
//! displayed dots once, when it renders the field. Deadlines, timers, the
//! matrix engine, bus arbitration, XBUS, the drive and PBUS stay in Scheduler.
//!
//! The schedule asks the CEL engine and the DSPP on almost every edge, mostly to
//! find nothing due. A mark on such a visit would cost more than the visit, so a
//! stage opens only where its component has work. The time of a DSPP that sleeps
//! until the next audio frame stays with the caller. Plain Play runs with the
//! empty hooks, which erase the test and the mark.

use top_dspp::Dspp;

use top_core::profile::{Hooks, Stage};

/// Open `stage` while measuring, if `works` says the component has work.
pub(super) fn enter<H: Hooks>(
    hooks: H,
    stage: Stage,
    works: impl FnOnce() -> bool,
) -> Option<H::Guard> {
    (!hooks.is_noop() && works()).then(|| hooks.scope(stage))
}

/// Open the DSPP stage for `clocks` clocks of a program that is awake.
pub(super) fn enter_dspp<H: Hooks>(hooks: H, dspp: &Dspp, clocks: u64) -> Option<H::Guard> {
    let guard = enter(hooks, Stage::TdoDspp, || {
        dspp.running() && !dspp.peek_pipeline().sleeping()
    });
    if guard.is_some() {
        hooks.work(Stage::TdoDspp, clocks);
    }
    guard
}
