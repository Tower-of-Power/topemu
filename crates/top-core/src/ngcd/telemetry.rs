// SPDX-License-Identifier: MPL-2.0
//! Opt-in bus and interrupt telemetry of the Neo Geo CD (T-NEO-DBG2).
//!
//! # Overview
//!
//! The debugger's "Bus / IRQ" panel needs facts that no bus signal shows: why a master
//! waited, when a request reached the 68000's interrupt pins, and what crossed the
//! 68000 to Z80 mailbox. This module is the board's half of that contract. It
//! turns the state the board has already committed into [`NeoBusEvent`] facts for an
//! observer that asks for them. The host half (rings, totals, the view) is the
//! session's (`crates/top-session/src/debug/neo_bus.rs`).
//!
//! # Observation contract
//!
//! - **Read only.** Every site below reads committed state and writes none. No
//!   timing, scheduling decision, deadline, savestate field, digest or trace record
//!   depends on whether an observer subscribed. The facts travel through the
//!   observer's own `neo_bus` channel, not through `Event`, `Apply`, `Reservation`
//!   or `ProbeEvent`, so the NGCD-BASE0 trace digest, which formats those four,
//!   never sees them.
//! - **Erased in Play.** A site first asks [`NeoBusObserve::wants_neo_bus`], which is a
//!   compile-time false for every observer that does not set
//!   `Observer::NEO_BUS_TELEMETRY` and a runtime false until the panel is on. Play,
//!   profiled Play and every baseline observer take the false branch.
//! - **Rewound with the observer.** A debugger pass that is discarded or replayed
//!   rewinds the observer's facts with its other output (ADR-0013), so a fact is
//!   kept exactly once.
//!
//! # What is reported
//!
//! | Fact | Site | Source of truth |
//! |---|---|---|
//! | `Wait` (68000, DMA hold) | the DMA release edge | the parked 68000 cycle's request edge and the release edge |
//! | `SoundBus` | after the board effects of a tick | the sound-bus request latch (`$FF0127` set, `$FF0147` clear) |
//! | `Ipl` | the tick that moves the 68000's IPL pins | the IPL level and the pending request bits (S-NG-CD board §3) |
//! | `IrqAccept` | the 68000's interrupt-acknowledge cycle | the level on `A3-A1` and the vector the board returned |
//! | `CommandPost`, `ReplyRead` | the 68000's write and read of `$320000` | the mailbox latches |
//! | `CommandRead`, `ReplyPost`, `NmiGate` | the Z80's ports `$00`, `$0C`, `$08`-`$0B`, `$18` | the same latches |
//! | `WatchdogKick`, `WatchdogArm`, `Reset` | `$300000`/`$300001`, `$FF016F`, the expiry edge and the host reset | the watchdog counter |
//! | `CdDma` (T-NGCD-DMA) | the commit of a program DMA start, whatever its outcome | the operand registers, the decoder's transfer latch, the resolved target and the release edge the commit set |
//! | `CdSectorBuffered` (T-NGCD-DMA) | the decoder publishing a sector into its buffer | the decoder's header pointer after the publication and the sector's address relative to the first program sector |
//! | `LspcWrite` (T-NEO-DBG4) | the 68000's even-address writes in `$3C0000`-`$3C000E` | the value the board hands the chip |
//! | `PaletteWrite` (T-NEO-DBG4) | the 68000's writes in `$400000`-`$7FFFFF` | the board's lane rule for a byte |
//! | `YmWrite` (T-NEO-DBG4) | the Z80's port writes `$04`-`$07` | the port and the byte on the bus |
//! | `Dma` (T-NEO-DBG4) | the commit of a program DMA start | the resolved target, mode and count, and the release edge the commit set |
//! | `NeoPcmRead` (RE-NG-22b, own channel `neo_pcm_read`) | the YM2610 service of a tick, for both boards | the address the chip put on its sample bus, through [`PcmTap`] |
//! | `CdSector` (T-NEO-DBG4) | the decoder taking a Mode 1 data sector | the sector's address relative to the first program sector |
//!
//! The address decode here restates the board's own (`board.rs`, §1 and §2). It only
//! classifies an access the board has already decoded and applied.
//!
//! # Known limits
//!
//! - The 68000's interrupt mask is not sampled. At the tick a request reaches the pins
//!   the CPU can be between instructions with `SR` not yet current, so a "masked"
//!   flag would be a guess. The panel reports assertion to acknowledge latency, which
//!   includes any masked time.
//! - A Z80 wait is the sound-bus hold. The Z80 has its own RAM and no arbitration with the 68000
//!   (ADR-0004), so there is no per-cycle Z80 wait to attribute.
//! - Sound provenance sees command clears at `$00` and `$C0`. The bus panel still
//!   counts a command cleared that way as unread until the next post.
//! - The program DMA's bus hold is reported through the cycle it parks. A hold during
//!   which the 68000 posted no cycle charges nobody.
//! - `CdSectorBuffered` says where a sector's header landed, not what the guest later does
//!   with the buffer. A decoder reset through its selector zero-fills the buffer without a
//!   fact, and the guest can write the buffer's pointer registers. The session attributes a
//!   DMA read to the newest sector whose span covers the address, so a read after such a
//!   reset can name a sector that is no longer there until the next publication
//!   overwrites it.
//!
//! # Cartridge board
//!
//! The cartridge `System<NeoGeo>` (I-NG-CORE1) emits the same [`NeoBusEvent`] values
//! from `crates/top-core/src/neogeo/telemetry.rs`: `Ipl` (with `neo_irq::VBLANK`,
//! `TIMER` and `POWER_ON` bits), `IrqAccept`, mailbox and `NmiGate`, `WatchdogKick`,
//! `Reset`, `LspcWrite`, `PaletteWrite` and `YmWrite`. It has no program DMA, no
//! sound-bus request and no decoder, so it emits no `Wait`, `SoundBus`, `Dma`,
//! `CdSector`, `CdDma` or `CdSectorBuffered`.
use super::{MAIN, NgcdMachine, SOUND, decoder::Decoder, dma::Provenance};
use crate::{Exec, Execution};
use core::cell::Cell;
use top_bus::{
    CycleKind, CycleReq, CycleStatus, NeoBusEvent, NeoDmaOutcome, NeoDmaTarget, NeoPcmRead,
    NeoResetCause, NeoWaitCause, Observer, RecordPhase, Size, observe::StoreId,
};
use top_opnb::PcmBus;

/// Delivery of Neo Geo bus and interrupt telemetry, for both Neo Geo boards.
pub(crate) trait NeoBusObserve {
    /// Whether the observer consumes the telemetry. A call site reads and builds a fact
    /// only when this is true, so an observer that does not subscribe costs nothing and
    /// can never see a difference.
    fn wants_neo_bus(&mut self) -> bool;
    fn neo_bus(&mut self, event: NeoBusEvent);
    fn wants_neo_sound(&mut self) -> bool;
    /// Whether the observer consumes the YM2610's sample fetches.
    fn wants_neo_pcm(&mut self) -> bool;
    fn neo_pcm_read(&mut self, read: NeoPcmRead);

    fn sound_reset(&mut self, at: u64, enabled: bool) {
        if self.wants_neo_sound() {
            self.neo_bus(NeoBusEvent::SoundReset { enabled, at });
        }
    }

    // Observed execution advances one tick at a time. Keep the sample
    // edge distinct from the tick on which the CPU commits acceptance.
    fn accepted_nmi(&mut self, sample: u64, edge: u64, at: u64) {
        if self.wants_neo_sound() {
            self.neo_bus(NeoBusEvent::NmiAccepted { edge, sample, at });
        }
    }
}

impl<X: Exec> NeoBusObserve for Execution<'_, X> {
    #[inline]
    fn wants_neo_bus(&mut self) -> bool {
        X::OBSERVED
            && <X::Obs as Observer>::NEO_BUS_TELEMETRY
            && self.observe(|obs| Observer::wants_neo_bus(obs)) == Some(true)
    }

    #[inline]
    fn wants_neo_sound(&mut self) -> bool {
        X::OBSERVED
            && <X::Obs as Observer>::NEO_BUS_TELEMETRY
            && self.observe(|obs| Observer::wants_neo_sound(obs)) == Some(true)
    }

    #[inline]
    fn wants_neo_pcm(&mut self) -> bool {
        X::OBSERVED
            && <X::Obs as Observer>::NEO_BUS_TELEMETRY
            && self.observe(|obs| Observer::wants_neo_pcm(obs)) == Some(true)
    }

    #[inline]
    fn neo_pcm_read(&mut self, read: NeoPcmRead) {
        if X::OBSERVED && <X::Obs as Observer>::NEO_BUS_TELEMETRY {
            self.observe(|obs| Observer::neo_pcm_read(obs, read));
        }
    }

    #[inline]
    fn neo_bus(&mut self, event: NeoBusEvent) {
        if X::OBSERVED && <X::Obs as Observer>::NEO_BUS_TELEMETRY {
            self.observe(|obs| Observer::neo_bus(obs, event));
        }
    }
}

const VOICE_B: usize = 6;

/// The board's sample bus for one YM2610 service, remembering what it was asked.
///
/// A service clocks each engine at most once and a clock fetches at most one byte
/// for each voice, so one cell per voice holds every fetch. The chip gets the
/// board's own byte. A board builds a tap only for a subscribed observer.
pub(crate) struct PcmTap<'a, P: ?Sized> {
    pcm: &'a P,
    reads: [Cell<Option<u32>>; VOICE_B + 1],
}

impl<'a, P: PcmBus + ?Sized> PcmTap<'a, P> {
    pub(crate) fn new(pcm: &'a P) -> Self {
        Self {
            pcm,
            reads: core::array::from_fn(|_| Cell::new(None)),
        }
    }

    fn note(&self, voice: usize, address: u32) {
        if let Some(cell) = self.reads.get(voice) {
            debug_assert!(cell.get().is_none(), "one fetch for each voice");
            cell.set(Some(address & 0xff_ffff));
        }
    }

    /// Report the fetches after the service. `store` names the memory behind an
    /// address of bus A (false) or bus B (true).
    pub(crate) fn report(
        &self,
        exec: &mut impl NeoBusObserve,
        at: u64,
        store: impl Fn(bool, u32) -> Option<StoreId>,
    ) {
        for (voice, cell) in (0_u8..).zip(&self.reads) {
            if let Some(address) = cell.get() {
                let b = usize::from(voice) == VOICE_B;
                exec.neo_pcm_read(NeoPcmRead {
                    voice: (!b).then_some(voice),
                    address,
                    store: store(b, address),
                    at,
                });
            }
        }
    }
}

impl<P: PcmBus + ?Sized> PcmBus for PcmTap<'_, P> {
    fn read_a(&self, address: u32) -> u8 {
        self.pcm.read_a(address)
    }

    fn read_b(&self, address: u32) -> u8 {
        self.note(VOICE_B, address);
        self.pcm.read_b(address)
    }

    fn read_a_for(&self, voice: u8, address: u32) -> u8 {
        self.note(usize::from(voice), address);
        self.pcm.read_a_for(voice, address)
    }
}

/// A control-register slot of the `$FF0000` window, as the board decodes it.
fn writes_slot(addr: usize, word: bool, slot: usize) -> bool {
    if !(0xf0_0000..=0xff_ffff).contains(&addr) {
        return false;
    }
    let at = addr & 0x1ff;
    at == slot || (word && at + 1 == slot)
}

impl NgcdMachine {
    /// The command-NMI counter before a bus effect, when anything listens.
    pub(super) fn telemetry_nmi_mark<X: Exec>(&self, exec: &mut Execution<'_, X>) -> Option<u64> {
        exec.wants_neo_bus().then(|| self.controls.sound.nmi_id())
    }

    /// Report one committed bus effect. `nmi_mark` is [`Self::telemetry_nmi_mark`].
    pub(super) fn telemetry_effect<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        req: &CycleReq,
        (data, status): (u32, CycleStatus),
        nmi_mark: Option<u64>,
        at: u64,
    ) {
        let Some(nmi_before) = nmi_mark else {
            return;
        };
        let sound = self.controls.sound;
        let value = data.to_le_bytes()[0];
        if req.master == MAIN {
            let addr = req.addr as usize & 0xff_ffff;
            let word = req.size == Size::Word;
            let event = match req.kind {
                CycleKind::Iack => Some(NeoBusEvent::IrqAccept {
                    // The same level the board decoded from the address.
                    level: u8::try_from((addr >> 1) & 7).unwrap_or(0),
                    vector: (status == CycleStatus::Ok).then_some(value),
                    at,
                }),
                CycleKind::Pin => None,
                kind if kind.is_write() => match addr {
                    0x30_0000 if word => Some(NeoBusEvent::WatchdogKick { at }),
                    0x30_0001 if !word => Some(NeoBusEvent::WatchdogKick { at }),
                    0x32_0000 => Some(NeoBusEvent::CommandPost {
                        value: sound.command(),
                        nmi: sound.nmi_id() != nmi_before,
                        at,
                    }),
                    _ if writes_slot(addr, word, 0x16f) => Some(NeoBusEvent::WatchdogArm {
                        armed: self.controls.watchdog.is_some(),
                        at,
                    }),
                    0x3c_0000..=0x3c_000e if addr & 1 == 0 => {
                        let [lo, hi, ..] = req.data.to_le_bytes();
                        Some(NeoBusEvent::LspcWrite {
                            port: u8::try_from(addr & 0xf).unwrap_or(0),
                            value: u16::from_be_bytes([if word { hi } else { lo }, lo]),
                            at,
                        })
                    }
                    0x40_0000..=0x7f_ffff => {
                        let [lo, hi, ..] = req.data.to_le_bytes();
                        let offset = u32::try_from(addr - 0x40_0000).unwrap_or(0);
                        // The board's lane rule: a byte lands in both halves.
                        let value = u16::from_be_bytes([if word { hi } else { lo }, lo]);
                        Some(NeoBusEvent::PaletteWrite {
                            offset,
                            value,
                            lanes: 0b11,
                            at,
                        })
                    }
                    _ => None,
                },
                _ if addr == 0x32_0000 && !word => Some(NeoBusEvent::ReplyRead { value, at }),
                _ => None,
            };
            if let Some(event) = event {
                exec.neo_bus(event);
            }
        } else if req.master == SOUND {
            let port = req.addr.to_le_bytes()[0];
            let event = match req.kind {
                CycleKind::IoRead if port == 0 => Some(NeoBusEvent::CommandRead { value, at }),
                CycleKind::IoWrite => match port {
                    0 | 0xc0 if exec.wants_neo_sound() => {
                        Some(NeoBusEvent::CommandClear { port, at })
                    }
                    0x0c => Some(NeoBusEvent::ReplyPost {
                        value: req.data.to_le_bytes()[0],
                        at,
                    }),
                    0x04..=0x07 => Some(NeoBusEvent::YmWrite {
                        port: port - 4,
                        value: req.data.to_le_bytes()[0],
                        at,
                    }),
                    0x08..=0x0b => Some(NeoBusEvent::NmiGate { enabled: true, at }),
                    0x18 => Some(NeoBusEvent::NmiGate { enabled: false, at }),
                    _ => None,
                },
                _ => None,
            };
            if let Some(event) = event {
                exec.neo_bus(event);
            }
        }
        let edge = sound.nmi_id();
        if edge > nmi_before && exec.wants_neo_sound() {
            exec.neo_bus(NeoBusEvent::NmiRaised { edge, at });
        }
    }

    /// The request edge of the 68000 cycle that the DMA hold parks and this tick
    /// releases, when anything listens.
    pub(super) fn telemetry_parked<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        at: u64,
    ) -> Option<u64> {
        if !exec.wants_neo_bus() {
            return None;
        }
        let record = &self.controls.records[usize::from(MAIN)];
        (self.controls.dma.release == Some(at) && record.phase() == RecordPhase::Posted)
            .then(|| record.req().request.edge)
    }

    pub(super) fn telemetry_released<X: Exec>(
        exec: &mut Execution<'_, X>,
        parked: Option<u64>,
        at: u64,
    ) {
        if let Some(request) = parked {
            exec.neo_bus(NeoBusEvent::Wait {
                master: MAIN,
                cause: NeoWaitCause::DmaHold,
                request,
                grant: at,
            });
        }
    }

    /// Report a change of the sound-bus request latch over one tick.
    pub(super) fn telemetry_sound_bus<X: Exec>(
        exec: &mut Execution<'_, X>,
        was_held: bool,
        held: bool,
        at: u64,
    ) {
        if held != was_held && exec.wants_neo_bus() {
            exec.neo_bus(NeoBusEvent::SoundBus { held, at });
        }
    }

    /// Report a move of the 68000's IPL pins to `level`, with the pending request bits.
    pub(super) fn telemetry_ipl<X: Exec>(
        exec: &mut Execution<'_, X>,
        level: u8,
        sources: u8,
        at: u64,
    ) {
        if exec.wants_neo_bus() {
            exec.neo_bus(NeoBusEvent::Ipl { level, sources, at });
        }
    }

    /// Report a program DMA that has just been applied (T-NEO-DBG4). `transfer` is
    /// [`super::dma::Start::telemetry`], taken before the commit consumed the start.
    pub(super) fn telemetry_dma<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        transfer: Option<(NeoDmaTarget, bool, u32)>,
        at: u64,
    ) {
        if let Some((target, from_decoder, words)) = transfer {
            exec.neo_bus(NeoBusEvent::Dma {
                target,
                from_decoder,
                words,
                release: self.controls.dma.release.unwrap_or(at),
                at,
            });
        }
    }

    /// Report a data sector the decoder took (T-NEO-DBG4).
    pub(super) fn telemetry_sector<X: Exec>(exec: &mut Execution<'_, X>, lba: u32, at: u64) {
        if exec.wants_neo_bus() {
            exec.neo_bus(NeoBusEvent::CdSector { lba, at });
        }
    }

    /// Report a program DMA start that has just been committed (T-NGCD-DMA). `provenance`
    /// is [`super::dma::Start::provenance`], taken before the commit consumed the start.
    pub(super) fn telemetry_cd_dma<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        provenance: Option<Provenance>,
        at: u64,
    ) {
        let Some(p) = provenance else {
            return;
        };
        let release = match p.outcome {
            NeoDmaOutcome::Applied => self.controls.dma.release.unwrap_or(at),
            _ => at,
        };
        exec.neo_bus(NeoBusEvent::CdDma {
            outcome: p.outcome,
            mode: p.mode,
            target: p.target,
            source: p.source,
            destination: p.destination,
            programmed: p.programmed,
            words: p.words,
            release,
            at,
        });
    }

    /// Report a sector the decoder has just published into its buffer (T-NGCD-DMA). `lba` is
    /// `None` for a CD-DA block. Nothing is reported when the decoder did not write its
    /// buffer.
    pub(super) fn telemetry_buffered<X: Exec>(
        exec: &mut Execution<'_, X>,
        decoder: &Decoder,
        lba: Option<u32>,
        at: u64,
    ) {
        if !decoder.enabled() || !decoder.writes_buffer() {
            return;
        }
        if super::bus::capturing(exec) {
            let time = exec.time(at);
            exec.observe(|obs| obs.ngcd_buffer(time, Some((decoder.header_position(), lba))));
        }
        if exec.wants_neo_bus() {
            exec.neo_bus(NeoBusEvent::CdSectorBuffered {
                lba,
                position: decoder.header_position(),
                at,
            });
        }
    }

    /// Report a reset of the board.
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
