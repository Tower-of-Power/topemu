// SPDX-License-Identifier: MPL-2.0
//! Session stop translation. Shared observer staging belongs here in #735.

use alloc::vec;
use top_core::{
    Time,
    a7800::{RunError, Stop},
};
use top_host_api::{DeviceFault, Diagnostic, SourceId, StopReason};

pub(super) fn board_stop(error: RunError, cut: Time, target: Time, finalized: bool) -> StopReason {
    let (code, evidence) = match error {
        RunError::Stopped {
            reason: Stop::Atari2600Mode,
            ..
        } => (1, "Atari 7800 locked into Atari 2600 mode"),
        RunError::Stopped {
            reason: Stop::TiaVideo,
            ..
        } => (2, "Atari 7800 selected TIA video"),
        RunError::Stopped {
            reason: Stop::TimeExhausted,
            ..
        } => (3, "Atari 7800 reference time exhausted"),
        RunError::Stopped {
            reason: Stop::MariaDmaRead,
            ..
        } => (4, "Atari 7800 stopped between MARIA DMA reads"),
        RunError::InvalidTarget => (5, "Invalid Atari 7800 target cut"),
        RunError::State(_) => (6, "Invalid Atari 7800 continuation"),
    };
    StopReason {
        field_finalized: finalized,
        device_errors: vec![DeviceFault {
            source: SourceId::from(top_host_api::A7800Device::Maria),
            code,
            diagnostics: vec![Diagnostic::Evidence(evidence)],
        }],
        ..crate::system::stopped(cut, target)
    }
}
