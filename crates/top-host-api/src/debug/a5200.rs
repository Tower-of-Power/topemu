// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 rule event selectors shared by debugger clients.

use super::RuleTrigger;
pub use top_bus::a5200::Interrupt as A5200Interrupt;

pub const A5200_NMI_DLI: u16 = 0x5200;
pub const A5200_NMI_VBI: u16 = 0x5201;
pub const A5200_IRQ_POKEY: u16 = 0x5202;
pub const A5200_NMI: u16 = 0x5203;

/// Interrupt events accepted by the Atari 5200 probe.
pub const A5200_INTERRUPTS: &[(&str, RuleTrigger)] = &[
    (
        "DLI NMI",
        RuleTrigger::Event {
            kind: A5200_NMI_DLI,
            claim: None,
        },
    ),
    (
        "VBI NMI",
        RuleTrigger::Event {
            kind: A5200_NMI_VBI,
            claim: None,
        },
    ),
    (
        "POKEY IRQ",
        RuleTrigger::Event {
            kind: A5200_IRQ_POKEY,
            claim: None,
        },
    ),
    (
        "Any NMI",
        RuleTrigger::Event {
            kind: A5200_NMI,
            claim: None,
        },
    ),
];

/// Retained costs for one interrupt source and handler address in its mapped bank.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A5200InterruptProfile {
    pub source: A5200Interrupt,
    pub entry: super::ProfileAddress,
    pub entries: u64,
    pub inclusive: super::ProfileCost,
}
