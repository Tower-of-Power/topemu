// SPDX-License-Identifier: MPL-2.0
//! Opt-in bus and interrupt telemetry of the Neo Geo AES and MVS cartridge boards.
//!
//! # Overview
//!
//! The debugger's "Bus / IRQ" panel (`crates/top-session/src/debug/neo_bus.rs`) and
//! line × dot event viewer (`crates/top-session/src/debug/neo_events.rs`) share the
//! [`NeoBusEvent`] stream with the Neo Geo CD. This module is the cartridge board's
//! half of that contract: it turns committed board state into [`NeoBusEvent`] facts
//! for an observer that subscribes via [`Observer::NEO_BUS_TELEMETRY`](top_bus::Observer::NEO_BUS_TELEMETRY)
//! and [`Observer::wants_neo_bus`](top_bus::Observer::wants_neo_bus).
//!
//! # Observation contract
//!
//! - **Read only.** Every helper reads committed state and writes none. No timing,
//!   scheduling decision, deadline, savestate field, digest or trace record depends
//!   on whether an observer subscribed.
//! - **Erased in Play.** Every site first checks [`NeoBusObserve::wants_neo_bus`],
//!   which constant-folds to `false` when `Observer::NEO_BUS_TELEMETRY` is false and
//!   returns `false` at runtime until a collector is enabled.
//! - **Rewound with the observer.** Facts ride on the observer's `neo_bus` channel
//!   and truncate with its `Rewind` mark (ADR-0013).
//!
//! # What is reported
//!
//! | Fact | Site | Source of truth |
//! |---|---|---|
//! | `Ipl` | tick 0 if asserted, after a reset if still asserted, and any tick that moves the 68000's IPL pins | `regs.irq.level()` and `regs.irq.flops()` mapped to `neo_irq::{VBLANK, TIMER, POWER_ON}` |
//! | `IrqAccept` | 68000 interrupt-acknowledge cycle | level on `A3-A1` and `Interrupts::autovector(level)` |
//! | `CommandPost` | 68000 even-address write in `$320000`-`$33FFFF` | command byte written and `link.nmi_id()` delta |
//! | `ReplyRead` | 68000 even-address read in `$320000`-`$33FFFF` | reply byte returned (high lane for a word read) |
//! | `CommandRead` | Z80 `IN` from port `$00` | command byte taken |
//! | `ReplyPost` | Z80 `OUT` to port `$0C` | reply byte written |
//! | `NmiGate` | Z80 `OUT` to port `$08` (enable) or `$18` (disable) | command NMI gate |
//! | `YmWrite` | Z80 `OUT` to ports `$04`-`$07` | port offset (`0..=3`) and byte written |
//! | `NeoPcmRead` (own channel `neo_pcm_read`) | the YM2610 service of a tick | the sample-bus address and the active slot's V region ([`PcmTap`](crate::ngcd::PcmTap)) |
//! | `WatchdogKick` | 68000 odd-byte or word write in `$300000`-`$31FFFF` | watchdog kick |
//! | `Reset` | watchdog expiry or host reset | `NeoResetCause::Watchdog` or `NeoResetCause::Host` |
//! | `LspcWrite` | 68000 even-address write in `$3C0000`-`$3DFFFF` | port offset (`0..=14`, even) and 16-bit value handed to LSPC (registers and VRAM port `$3C0002`) |
//! | `PaletteWrite` | 68000 write in `$400000`-`$7FFFFF` | aperture byte offset (`addr - $400000`), lane-aligned value and lane mask (`0b11`, `0b10` or `0b01`) |
//!
//! Cartridge boards have no program DMA hold, no sound-bus request latch and no CD
//! decoder, so they emit no `Wait`, `SoundBus`, `Dma`, `CdSector`, `CdDma` or
//! `CdSectorBuffered`.
//!
//! # Known limits
//!
//! - The 68000's interrupt mask (`SR`) is not sampled; latency runs from pin
//!   assertion to acknowledge and includes masked time.
//! - A Z80 write to port `$00` reports a command clear to sound provenance.
//! - A debugger sound-test hold (`hold_68000`) auto-kicks the watchdog silently;
//!   it is not a guest 68000 kick and emits no `WatchdogKick`.
//! - A soft reset keeps `regs.irq` flops set (`top-neogeo/src/regs.rs`), so if a
//!   flop remains set after a reset the board emits `Ipl` after `Reset` at that
//!   tick to keep the live pin level accurate.
//! - The watchdog is always armed on AES/MVS from power-on and reset with no
//!   disarm register, so no `WatchdogArm` fact is emitted.
//! - On a `$380021` slot switch, the Z80, YM2610 and sound link restart without
//!   a board `Reset` fact (only a full board reset emits `Reset`).
//!
//! # References
//!
//! - `crates/top-core/src/neogeo/memory.rs:680-905` (68000 and Z80 decode and effects)
//! - `crates/top-core/src/neogeo/mod.rs:920-1260` (tick ordering, reset, IPL)
//! - `crates/top-neogeo/src/irq.rs:14-75` (flop bits and autovectors)
//! - `crates/top-neogeo/src/link.rs:60-145` (mailbox and NMI edges)
//! - `crates/top-neogeo/src/regs.rs:140-165` (register write decode)

use super::{MAIN, NeoGeoMachine, SOUND};
use crate::ngcd::NeoBusObserve;
use crate::{Exec, Execution};
use top_bus::{CycleKind, CycleReq, CycleStatus, NeoBusEvent, NeoResetCause, Size, neo_irq};
use top_neogeo::{
    irq::{self, Interrupts},
    map::{self, Region},
};

/// Map cartridge `top_neogeo::irq` flop bits to shared `top_bus::neo_irq` bits.
/// Note that `POWER_ON` and `VBLANK` occupy swapped bit positions between the two.
pub(super) const fn irq_sources(flops: u8) -> u8 {
    let mut sources = 0;
    if flops & irq::VBLANK != 0 {
        sources |= neo_irq::VBLANK;
    }
    if flops & irq::RASTER != 0 {
        sources |= neo_irq::TIMER;
    }
    if flops & irq::POWER_ON != 0 {
        sources |= neo_irq::POWER_ON;
    }
    sources
}

impl NeoGeoMachine {
    /// The command-NMI edge counter before a bus effect, when anything listens.
    pub(super) fn telemetry_nmi_mark<X: Exec>(&self, exec: &mut Execution<'_, X>) -> Option<u64> {
        exec.wants_neo_bus()
            .then(|| self.controls.regs.link.nmi_id())
    }

    /// Report one committed bus effect. `nmi_mark` is [`Self::telemetry_nmi_mark`].
    pub(super) fn telemetry_effect<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        master: u8,
        req: &CycleReq,
        (data, status): (u32, CycleStatus),
        nmi_mark: Option<u64>,
        at: u64,
    ) {
        let Some(nmi_before) = nmi_mark else {
            return;
        };
        let [lo, hi, ..] = req.data.to_le_bytes();
        if master == MAIN {
            let addr = req.addr & 0xff_ffff;
            let word = req.size == Size::Word;
            let value = if word {
                u16::from_be_bytes([hi, lo])
            } else {
                u16::from(lo)
            };
            let event = match req.kind {
                CycleKind::Iack => {
                    let level = u8::try_from((addr >> 1) & 7).unwrap_or(0);
                    Some(NeoBusEvent::IrqAccept {
                        level,
                        vector: (status == CycleStatus::Ok).then(|| Interrupts::autovector(level)),
                        at,
                    })
                }
                CycleKind::Pin => None,
                kind if kind.is_write() => match map::decode(addr) {
                    Region::Inputs300 if addr & 1 != 0 || word => {
                        Some(NeoBusEvent::WatchdogKick { at })
                    }
                    Region::Link320 if addr & 1 == 0 => {
                        let cmd = if word { hi } else { lo };
                        Some(NeoBusEvent::CommandPost {
                            value: cmd,
                            nmi: self.controls.regs.link.nmi_id() != nmi_before,
                            at,
                        })
                    }
                    Region::Lspc if addr & 1 == 0 => Some(NeoBusEvent::LspcWrite {
                        port: u8::try_from(addr & 15).unwrap_or(0),
                        value: if word {
                            value
                        } else {
                            u16::from_be_bytes([lo, lo])
                        },
                        at,
                    }),
                    Region::Palette => {
                        let (value, lanes) = if word {
                            (value, 0b11)
                        } else if addr & 1 == 0 {
                            (value << 8, 0b10)
                        } else {
                            (value, 0b01)
                        };
                        Some(NeoBusEvent::PaletteWrite {
                            offset: addr - 0x40_0000,
                            value,
                            lanes,
                            at,
                        })
                    }
                    _ => None,
                },
                _ if map::decode(addr) == Region::Link320
                    && addr & 1 == 0
                    && status == CycleStatus::Ok =>
                {
                    let bytes = data.to_le_bytes();
                    let reply = if word { bytes[1] } else { bytes[0] };
                    Some(NeoBusEvent::ReplyRead { value: reply, at })
                }
                _ => None,
            };
            if let Some(event) = event {
                exec.neo_bus(event);
            }
        } else if master == SOUND {
            Self::sound_telemetry(exec, req, data, at);
        }
        let edge = self.controls.regs.link.nmi_id();
        if edge > nmi_before && exec.wants_neo_sound() {
            exec.neo_bus(NeoBusEvent::NmiRaised { edge, at });
        }
    }

    fn sound_telemetry<X: Exec>(exec: &mut Execution<'_, X>, req: &CycleReq, data: u32, at: u64) {
        let lo = req.data.to_le_bytes()[0];
        let port = req.addr.to_le_bytes()[0];
        let event = match req.kind {
            CycleKind::IoRead if port == 0 => Some(NeoBusEvent::CommandRead {
                value: data.to_le_bytes()[0],
                at,
            }),
            CycleKind::IoWrite => match port {
                0 if exec.wants_neo_sound() => Some(NeoBusEvent::CommandClear { port, at }),
                0x04..=0x07 => Some(NeoBusEvent::YmWrite {
                    port: port - 4,
                    value: lo,
                    at,
                }),
                0x08 => Some(NeoBusEvent::NmiGate { enabled: true, at }),
                0x0c => Some(NeoBusEvent::ReplyPost { value: lo, at }),
                0x18 => Some(NeoBusEvent::NmiGate { enabled: false, at }),
                _ => None,
            },
            _ => None,
        };
        if let Some(event) = event {
            exec.neo_bus(event);
        }
    }

    /// Report the 68000's IPL pin level with pending `neo_irq` source bits.
    pub(super) fn telemetry_ipl<X: Exec>(
        exec: &mut Execution<'_, X>,
        level: u8,
        flops: u8,
        at: u64,
    ) {
        if exec.wants_neo_bus() {
            exec.neo_bus(NeoBusEvent::Ipl {
                level,
                sources: irq_sources(flops),
                at,
            });
        }
    }

    /// Report a full board reset.
    pub(super) fn telemetry_reset<X: Exec>(
        exec: &mut Execution<'_, X>,
        cause: NeoResetCause,
        at: u64,
    ) {
        if exec.wants_neo_bus() {
            exec.neo_bus(NeoBusEvent::Reset { cause, at });
        }
    }
}
