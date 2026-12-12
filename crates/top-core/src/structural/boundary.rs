// SPDX-License-Identifier: MPL-2.0
//! Units for comparing the arbitrated and cooperative board drivers.
use alloc::collections::BTreeMap;

pub const ORIGINS: [&str; 7] = [
    "md",
    "z80",
    "vdp-dma",
    "master",
    "slave",
    "master-dma",
    "slave-dma",
];

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum BoundaryEvent {
    PeriodicCheck,
    OrdinaryExit,
    ForcedFlush,
    Switch,
    MdBusWait,
    OpenWait,
    Retry,
    Resolver,
    PrivateWords,
    RasterEdge,
    PwmPeriod,
    Entry,
    Retirement,
    /// An access with an exit hint in the new contract, observed on the current board.
    RequestSite,
}

pub type BoundaryCounts = BTreeMap<(BoundaryEvent, &'static str, &'static str), u64>;

fn sh_request_target(addr: u32, write: bool) -> Option<&'static str> {
    match addr & !0x2000_0001 {
        0x4020..=0x402e => Some("peer+md"),
        0x4004 if !write => Some("peer"),
        0x4012 | 0x410a if !write => Some("md"),
        _ => None,
    }
}

pub(crate) fn sh_access<X: crate::Exec>(exec: &crate::Execution<'_, X>, req: &top_bus::CycleReq) {
    if X::STRUCTURAL
        && let Some(target) = sh_request_target(req.addr, req.kind.is_write())
    {
        exec.structural(super::Record::Boundary(
            BoundaryEvent::RequestSite,
            ORIGINS[usize::from(req.master)],
            target,
            1,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::sh_request_target;

    #[test]
    fn request_sites_distinguish_the_sampled_resource_direction_and_byte_lane() {
        for alias in [0, 0x2000_0000] {
            for addr in 0x4020..=0x402f {
                for write in [false, true] {
                    assert_eq!(sh_request_target(alias | addr, write), Some("peer+md"));
                }
            }
            for (addr, target) in [(0x4005, "peer"), (0x4013, "md"), (0x410a, "md")] {
                assert_eq!(sh_request_target(alias | addr, false), Some(target));
                assert_eq!(sh_request_target(alias | addr, true), None);
            }
            assert_eq!(sh_request_target(alias | 0x4030, false), None);
        }
    }
}
