// SPDX-License-Identifier: MPL-2.0
//! SMS/GG CPU windows, memory control and per-model I/O decode, plus the mapper/WRAM responder contract. Citations refer to the numbered references in `crates/top-core/src/sms/mod.rs`.
//!
//! #### 1.1 CPU address windows
//!
//! | Address | What responds | Evidence |
//! |---|---|---|
//! | $0000–$3FFF | Media slot 0. The Sega mapper fixes its first 1 KiB at ROM offset zero. Codemasters and 4-Pak can switch that part too. Nemesis has a different fixed start (§2.3). | \[5], “ROM mapping” and board sections (single-source) |
//! | $4000–$7FFF, $8000–$BFFF | Media slots 1 and 2. A cartridge can select ROM or provide RAM or a serial interface in its own window (§2.3). | \[1] §2, \[5] (consensus for slot boundaries) |
//! | $C000–$DFFF, $E000–$FFFF | The same 8 KiB of enabled console WRAM appears twice. Only writes at $FFFC–$FFFF also strobe the selected Sega mapper. Writes at the $DFFC–$DFFF aliases reach enabled RAM only. Reads and writes with multiple devices selected follow §2.3. | \[1] §2, \[5] “Registers” (consensus for mirror and strobe addresses) |
//! | $0000–$03FF on a GG with BIOS | BIOS when enabled, otherwise cartridge. $0400–$BFFF stays on cartridge in both cases. | \[1] §4, lines 294–300 (single-source) |
//!
//! #### 1.2 Memory control ($3E, write)
//!
//! A zero enables each implemented function. Bits 7 through 2 denote expansion, cartridge, card, internal WRAM, BIOS and controller I/O respectively. Bits 1 and 0 have no reported effect in `MacDonald`'s tests. The cold latch is unresolved in [U-0441]. \[1] §4, \[7] (single-source for revision-specific observations).
//!
//! | System | Effective bits and slot arbitration |
//! |---|---|
//! | Mark III | No $3E. A cartridge takes priority over an inserted card via connector wiring. \[7], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:763-784` (consensus) |
//! | SMS1 | Bits 7–2. On the tested machine the cartridge wins when both it and BIOS are enabled. Empty media slots resembled the last instruction fetch. \[1] §4, lines 268–274 (hw-measured for that setup) |
//! | Japanese SMS | Use bits 7–2. Other simultaneously selected slot combinations remain [U-0441]. \[7], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:763-839` (single-source for model) |
//! | SMS2 | Bits 6, 4, 3 and 2. The tested BIOS and cartridge drove a bitwise AND when simultaneously selected. Card and expansion enables had no effect. \[1] §4, lines 276–283 (hw-measured on tested SMS2) |
//! | Game Gear | The demo accepts bits 4 and 3. MAME questions whether native mode decodes even the exact $3E address (§1.4, [U-0443]). The cartridge and controller ports stay selected regardless of bits 6 and 2. \[1] §4, lines 294–303 (single-source) |
//! | MD in /M3 mode with PBC | Use bit 4 for WRAM. Bits 7, 6, 5, 3 and 2 gave no effect in the reported configuration. Card selection was untested. \[1] §4, lines 285–292, [U-0442] (single-source) |
//!
//! The card slot accepts Sega Cards and the 3D glasses adaptor. Mark III also has a rear expansion connector for the FM Sound Unit. SMS2 and GG lack card and expansion slots. [Card slot](https://www.smspower.org/Development/CardSlot), \[1] §1 lines 42–53 (single-source for inventory).
//! #### 1.4 Port decode by model
//!
//! Use the low eight address bits. All rows share $40–$7F (writes PSG, reads even live V and odd latched H) and $80–$BF (even reads/writes VDP data, odd reads status and writes control). These two quadrants decode A7, A6 and A0. The remaining operations are below. “Exact” compares all eight bits. An unlisted write has no effect. On rows with a controller I/O gate, disabling it suppresses pad reads. \[4] pp. 12–14 and \[3] pp. 16–20, 33–35 (official for the primary ports), \[1] §3 and [FluBBa’s mirror tests](https://github.com/FluBBaOfWard/SmsVdpTest/blob/490c00b38c83012dee5a7a582097f080c210a3e7/README.md#L115-L122) (single-source for mirror extent).
//!
//! | Model | $00–$3F | $C0–$FF and special devices | Unclaimed read and evidence |
//! |---|---|---|---|
//! | Export SMS1 | Even writes memory control, odd writes I/O control | Even reads $DC, odd reads $DD, subject to I/O gate. FM absent by default (§6.2). | Last fetch for the tested immediate port read. Other instruction forms open in [U-0440]. \[1] §§3–4 (hw-measured for tested form) |
//! | Export SMS2 demo | Same even/odd writes | Same gated even/odd reads, including $F2 (§6.2). | $FF. \[1] §§3–4 (single-source for this map). ares reports odd low-port latch readback on export CRT SMS only with I/O enabled. `ref: ares@99a40a4:ares/ms/cpu/memory.cpp:99-116`, [U-0440] |
//! | Korean SMS | Exact $3E/$3F writes | Same gated pad mirrors as SMS2 | $FF. MAME associates this decode with Korean Bubble Bobble. `ref: mame@14a711c:src/mame/sega/sms.cpp:326-341` (single-source) |
//! | Japanese SMS | Exact $3E/$3F writes | Gated pad reads at $C0/$DC and $C1/$DD only. Exact $F0/$F1 writes and $F2 reads/writes independent of pad gate. | Exact control and pad decode agree (consensus). MAME uses $FF. GPGX takes its unused-port path, which models the last fetch for SMS1-class hardware (single-source each). `ref: mame@14a711c:src/mame/sega/sms.cpp:344-363`, `ref: Genesis-Plus-GX@2499cd3:core/memz80.c:238-243,468-484,584-609` |
//! | Mark III | No memory or pin control | Select peripheral register by low three bits in $C0–$FF (mask $C7, matches $C0–$C7). The fitted expansion has priority for each read/write offset it claims. Otherwise even/odd reads select pads and writes are ignored. FM assignments in §6.2. | $FF in MAME. `ref: mame@14a711c:src/mame/sega/sms.cpp:299-309`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:735-760` (single-source) |
//! | Native GG demo | Exact $00–$06 (§5) and $3E write. Ignore all other low writes. | Exact $C0/$DC and $C1/$DD pad/EXT reads. | $FF. Demo selects MAME's exact control decode. MAME flags native $3E itself as uncertain and reports a G-LOC failure with control mirrors enabled. `MacDonald` instead maps even/odd writes throughout $07–$3F. \[1] §3, `ref: mame@14a711c:src/mame/sega/sms.cpp:366-395`, [U-0443] (single-source each) |
//! | GG SMS mode | Provisional exact $3E/$3F writes. No native Start, link or stereo access at $00–$06. | Same four exact pad addresses | $FF. MAME's exact writes differ from \[1] §3's even/odd writes across $00–$3F. [U-0443] (unknown) |
//! | MD with PBC | Even/odd writes memory/I/O control | Same four exact pad reads, writes ignored | $FF. \[1] §3 lines 228–243 (single-source) |
//! | Bare MD in /M3 mode | Same even/odd writes | Same four exact pad reads, writes ignored | `MacDonald` reports zero or unstable data at $00–$3F and other unclaimed addresses. \[1] §3 lines 211–226 (single-source) |
//!
//! **PROFILES1 project choice (reference 480).** Export NTSC SMS1 starts its bus latch at $FF. Each Z80 opcode fetch or memory read replaces it with the byte read. Unclaimed port reads and reads of gated-off pads return that latch. I/O cycles and writes leave it alone. For `IN A,(n)`, the operand fetch makes the result n. The other PROFILES1 boards return $FF on unclaimed port reads. The byte driven during indirect and block input on SMS1 remains [U-0440] (unknown).
//! ## Sega mapper bus contract (demo)
//!
//! * On SMS2 the cartridge participates only with $3E bit 6 clear. On GG it always participates. With cartridge deselected there are no cartridge reads, writes or mapper strobes. With BIOS absent and no selected medium, $0000–$BFFF reads $FF.
//! * In slot 2, a selected cartridge with control bit 3 set directs reads/writes to its selected SRAM bank. Without fitted SRAM that aperture reads $FF and drops writes. With bit 3 clear it reads the selected ROM page and drops writes.
//! * In $C000–$FFFF select internal WRAM if $3E bit 4 is clear. Independently select SRAM bank zero if the cart participates, has SRAM and mapper control bit 4 is set. With a single responder, read/write that RAM. With neither, read $FF and drop the storage write. With both, read WRAM and store the byte in both RAMs. This deterministic read priority models an unresolved electrical case.
//! * At every write, determine storage responders from the **pre-write** state. Store once in each, then latch the value in the selected cartridge only at the four exact addresses $FFFC–$FFFF. This also applies when neither RAM responded. Reads there follow the upper-window rule. Writes at $DFFC–$DFFF can update RAM but never strobe the mapper. WRAM mirrors every 8 KiB, while a 16 KiB SRAM bank distinguishes those two address ranges.
//!
//!
//! [U-0440]: archived source
//! [U-0441]: archived source
//! [U-0442]: archived source
//! [U-0443]: archived source
//!
//! SG/SC I/O decode: bare SG $00–$FF quadrants and the SC-3000 independent strobe selects. Citations refer to the numbered references in the SG/SC section of `crates/top-core/src/sms/mod.rs`.
//!
//! ### I/O decode
//!
//! Select on the low eight I/O address bits. For a bare SG or early II, $00–3F has no base device, writes to $40–7F reach the PSG, reads/writes at $80–BF select VDP data (even) or status/control (odd), and reads at $C0–FF select the pads by A0. $7F, $BE/$BF and $DC/$DD are convenient canonical addresses. Writes to the pad area have no base latch. The $DE mirror of $DC was exercised on an SG-1000 II. A keyboard expansion changes peripheral routing. \[3] lines 193–219, 225–241 (`single-source`), \[9] (`hw-measured` for the tested mirror, `single-source` for full decode). The narrower $DC–DF model in the driver misses schematic mirrors.
//!
//! SC strobes are independent. A7 low selects PSG on writes, A6 low selects VDP (A0 selects port), A5 low selects PPI (A1:A0 select A/B/C/control). Thus $00–1F selects all three, $20–3F sound+video, $40–5F sound+PPI, $60–7F sound, $80–9F video+PPI, $A0–BF video, $C0–DF PPI, $E0–FF none onboard. A write reaches each selected device. A simultaneous VDP/PPI read can have both side effects and electrical contention. PSG never drives the read bus. `MacDonald` observed refresh-related read residue with his test cartridge. A universal AND or constant value is [U-0521]. \[1] §2-9 (`official`), \[2] §4 (`hw-measured` for that board and cartridge).
//!
//!
//! [U-0521]: archived source
use top_bus::{
    Access, Apply, Bus, Class, CycleKind, CycleReq, CycleStatus, Event, Finish, HackId, Limit,
    Master, ProbeEvent, Reservation, SampleAt, Size, SourceId, Stop, Timing, Transaction,
};
use top_cart::sms::Cartridge;
use top_time::Time;
use top_vdp::ti::{self, PortAccess};
use top_z80::{Z80, Z80Inputs};

use super::{BoardVideo, BusState, CPU, ScIo, SmsBios, SmsBoard, TIMEBASE};
use crate::{ArbiterId, Exec, Execution, exec::Boundary};
use top_sms::link::{Endpoint, GgRxErrorClear};
use top_state::MemBlock;

const BUS_RESOURCE: u16 = 0;
pub(super) const HOST_RESOURCE: u16 = 1;
const VDP_RESOURCE: u16 = Target::Open as u16 + 1;
pub(super) const VDP_IRQ_RESOURCE: u16 = VDP_RESOURCE + 1;
pub(super) const LINK_RESOURCE: u16 = Target::FmData as u16 + 1;
pub(super) const LINK_NMI: u16 = LINK_RESOURCE + 1;

pub(super) const fn resource<const MASTER: u8>(local: u16) -> u16 {
    (MASTER as u16) << 8 | local
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub(super) enum Target {
    Cartridge = 2,
    Wram,
    MemoryControl,
    PinControl,
    Handheld,
    PadEven,
    PadOdd,
    VCounter,
    HLatch,
    Psg,
    VdpData,
    VdpControl,
    Acknowledge,
    Open,
    FmControl = VDP_IRQ_RESOURCE + 1,
    FmData,
    ScIo = LINK_NMI + 1,
}

impl Target {
    fn decode(board: SmsBoard, req: &CycleReq) -> Self {
        let port = req.addr.to_le_bytes()[0];
        let odd = port & 1 != 0;
        if board.is_discrete_ti() {
            return match req.kind {
                CycleKind::Fetch | CycleKind::Read | CycleKind::Write => {
                    if address(req) < 0xc000 {
                        Self::Cartridge
                    } else {
                        Self::Wram
                    }
                }
                CycleKind::IoRead | CycleKind::IoWrite if board.is_sc() => Self::ScIo,
                CycleKind::IoRead | CycleKind::IoWrite if (0x80..=0xbf).contains(&port) => {
                    if odd {
                        Self::VdpControl
                    } else {
                        Self::VdpData
                    }
                }
                CycleKind::IoWrite if (0x40..=0x7f).contains(&port) => Self::Psg,
                CycleKind::IoRead if port >= 0xc0 => {
                    if odd {
                        Self::PadOdd
                    } else {
                        Self::PadEven
                    }
                }
                CycleKind::Iack => Self::Acknowledge,
                _ => Self::Open,
            };
        }
        match req.kind {
            CycleKind::Fetch | CycleKind::Read | CycleKind::Write => {
                if address(req) < 0xc000 {
                    Self::Cartridge
                } else {
                    Self::Wram
                }
            }
            CycleKind::IoRead => match port {
                0..=6 if board.is_gg() => Self::Handheld,
                0x40..=0x7f if odd => Self::HLatch,
                0x40..=0x7f => Self::VCounter,
                0x80..=0xbf if odd => Self::VdpControl,
                0x80..=0xbf => Self::VdpData,
                0xf2 if board.has_fm() => Self::FmControl,
                0xc0..=0xff if (board.export_sms() || board == SmsBoard::Mark3Ntsc) && odd => {
                    Self::PadOdd
                }
                0xc0..=0xff if board.export_sms() || board == SmsBoard::Mark3Ntsc => Self::PadEven,
                0xc0 | 0xdc => Self::PadEven,
                0xc1 | 0xdd => Self::PadOdd,
                _ => Self::Open,
            },
            CycleKind::IoWrite => match port {
                1..=6 if board.is_gg() => Self::Handheld,
                0x3e if board != SmsBoard::Mark3Ntsc => Self::MemoryControl,
                0x3f if board == SmsBoard::SmsJapanNtsc => Self::PinControl,
                0..=0x3f if board.export_sms() && odd => Self::PinControl,
                0..=0x3f if board.export_sms() => Self::MemoryControl,
                0xf0..=0xf1 if board.has_fm() => Self::FmData,
                0xf2 if board.has_fm() => Self::FmControl,
                0x40..=0x7f => Self::Psg,
                0x80..=0xbf if odd => Self::VdpControl,
                0x80..=0xbf => Self::VdpData,
                _ => Self::Open,
            },
            CycleKind::Iack => Self::Acknowledge,
            CycleKind::Pin | CycleKind::RmwRead | CycleKind::RmwWrite => Self::Open,
        }
    }

    pub(super) fn valid(board: SmsBoard, record: &Transaction) -> bool {
        let req = record.req();
        let (timing, clocks) = cycle_timing(board, req);
        !record.is_abandoned()
            && req.size == Size::Byte
            && !matches!(
                req.kind,
                CycleKind::Pin | CycleKind::RmwRead | CycleKind::RmwWrite
            )
            && u16::try_from(req.addr).is_ok()
            && Self::decode(board, req) as u16 == record.target()
            && timing == record.timing()
            && clocks == record.charged()
    }
}

// SC's independently decoded strobes (S-SG-SYS, I/O decode).
#[derive(Clone, Copy)]
struct ScSelect(u8);

impl ScSelect {
    fn new(req: &CycleReq) -> Self {
        Self(req.addr.to_le_bytes()[0])
    }

    fn psg(self) -> bool {
        self.0 & 0x80 == 0
    }
    fn vdp(self) -> bool {
        self.0 & 0x40 == 0
    }
    fn ppi(self) -> bool {
        self.0 & 0x20 == 0
    }
    fn odd(self) -> bool {
        self.0 & 1 != 0
    }
}

pub(super) fn sc_psg_write(req: &CycleReq) -> bool {
    req.kind == CycleKind::IoWrite && ScSelect::new(req).psg()
}

pub(super) fn sc_read_requires_hack(req: &CycleReq) -> bool {
    let select = ScSelect::new(req);
    req.kind == CycleKind::IoRead && select.vdp() == select.ppi()
}

/// Port strobes that use the connected model, shared by dispatch and strict preflight.
pub(super) fn linked_strobe(req: &CycleReq) -> bool {
    let port = req.addr.to_le_bytes()[0];
    match req.kind {
        CycleKind::IoRead => matches!(port, 1..=5 | 0xc0 | 0xc1 | 0xdc | 0xdd),
        CycleKind::IoWrite => matches!(port, 1..=3 | 5),
        _ => false,
    }
}

/// Store through the pre-strobe mapping, then clock the selected mapper once.
pub(crate) fn store_and_strobe(
    wram: Option<&mut MemBlock>,
    cart: Option<&mut Cartridge>,
    address: u16,
    value: u8,
) {
    if let Some(wram) = wram {
        assert!(wram.set(usize::from(address) & (wram.len() - 1), value));
    }
    if let Some(cart) = cart {
        cart.store(address, value);
        cart.strobe(address, value);
    }
}

fn address(req: &CycleReq) -> u16 {
    let [lo, hi, ..] = req.addr.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

fn cycle_timing(board: SmsBoard, req: &CycleReq) -> (Timing, u32) {
    // Shared Z80 cycle lengths (ADR-0004 §4 and crates/top-z80/src/lib.rs §9). Use the
    // scheduler's provisional effect convention (U-0120), with a byte
    // supplied before the last-T sample for data-timed Fetch and Iack.
    let nominal = match req.kind {
        CycleKind::Fetch | CycleKind::IoRead | CycleKind::IoWrite => 4,
        CycleKind::Iack => 6,
        _ => 3,
    };
    let clocks = nominal + u32::from(req.extra_clocks);
    let period = board.cpu_period();
    let at = |t| req.request.edge.saturating_add(u64::from(t) * period);
    let effect = if matches!(req.kind, CycleKind::Fetch | CycleKind::Iack) {
        clocks - 2
    } else {
        clocks
    };
    (
        Timing {
            grant: req.request.edge,
            sample: SampleAt::At(at(clocks - 1)),
            effect: Some(at(effect)),
            end: Some(at(clocks)),
        },
        clocks,
    )
}

pub(super) struct LinkPort<'a> {
    pub(super) endpoint: &'a mut Endpoint,
    pub(super) delivered: u8,
    pub(super) error_clear: GgRxErrorClear,
}

pub(super) struct SmsBus<'a, 'e, X: Exec, const MASTER: u8 = CPU> {
    board: SmsBoard,
    bios: Option<&'a SmsBios>,
    cartridge: &'a mut Cartridge,
    wram: &'a mut MemBlock,
    state: &'a mut BusState,
    vdp: &'a mut BoardVideo,
    pub(super) sc: Option<&'a mut ScIo>,
    exec: &'a mut Execution<'e, X>,
    at: u64,
    pub(super) link: Option<LinkPort<'a>>,
}

impl<'a, 'e, X: Exec, const MASTER: u8> SmsBus<'a, 'e, X, MASTER> {
    pub(super) fn new(
        (board, bios): (SmsBoard, Option<&'a SmsBios>),
        cartridge: &'a mut Cartridge,
        wram: &'a mut MemBlock,
        state: &'a mut BusState,
        vdp: &'a mut BoardVideo,
        exec: &'a mut Execution<'e, X>,
        at: u64,
    ) -> Self {
        Self {
            board,
            bios,
            cartridge,
            wram,
            state,
            vdp,
            exec,
            at,
            link: None,
            sc: None,
        }
    }

    pub(super) fn advance_video(
        &mut self,
        mut output: Option<&mut alloc::vec::Vec<top_vdp::sms::VideoSample>>,
    ) -> Result<(), (Time, &'static str)> {
        let vdp = match self.vdp {
            BoardVideo::Sega(vdp) => vdp,
            BoardVideo::Ti(vdp) => {
                let at = self.at - self.state.reset_at;
                return vdp
                    .advance_through(at, |event| match event {
                        ti::Event::Video(sample) => {
                            if let Some(output) = &mut output {
                                output.push(sample);
                            }
                        }
                        ti::Event::HackActivated { tick, id } if X::OBSERVED => {
                            self.exec.event(
                                MASTER,
                                &Event::HardwareHypothesis {
                                    id,
                                    at: self.state.reset_at + tick,
                                },
                            );
                        }
                        ti::Event::HackActivated { .. } => {}
                    })
                    .map_err(|error| ti_stop(error, self.at));
            }
        };
        let mut latch = false;
        let event = vdp.advance_dot_with_video(|sample| {
            latch = self.state.io.sample_video(self.board, sample, self.at);
            if let Some(output) = output {
                output.push(sample);
            }
        });
        if latch {
            vdp.latch_h_counter();
        }
        if let Some(dot) = event.filter(|_| X::OBSERVED) {
            self.trace_video(VDP_RESOURCE, u32::from(dot), 0);
        }
        Ok(())
    }

    fn ti_access(&mut self, req: &CycleReq, odd: bool) -> Result<Option<u8>, (Time, &'static str)> {
        let BoardVideo::Ti(vdp) = self.vdp else {
            unreachable!("TI board")
        };
        let byte = req.data.to_le_bytes()[0];
        let op = match (req.kind.is_write(), odd) {
            (false, false) => PortAccess::ReadData,
            (false, true) => PortAccess::ReadStatus,
            (true, false) => PortAccess::WriteData(byte),
            (true, true) => PortAccess::WriteControl(byte),
        };
        vdp.access(self.at - self.state.reset_at, op, |event| {
            if let ti::Event::HackActivated { tick, id } = event
                && X::OBSERVED
            {
                self.exec.event(
                    MASTER,
                    &Event::HardwareHypothesis {
                        id,
                        at: self.state.reset_at + tick,
                    },
                );
            }
        })
        .map_err(|error| ti_stop(error, self.at))
    }

    fn sc_access(&mut self, req: &CycleReq) -> Result<Option<u8>, (Time, &'static str)> {
        let pins = ScSelect::new(req);
        let vdp = if pins.vdp() {
            self.ti_access(req, pins.odd())?
        } else {
            None
        };
        let ppi = self.sc.as_deref_mut().expect("SC-3000 PPI");
        if req.kind.is_write() {
            if pins.ppi() {
                ppi.write(pins.0, req.data.to_le_bytes()[0]);
            }
            return Ok(None);
        }
        let ppi_data = pins.ppi().then(|| {
            ppi.read(
                pins.0,
                self.state.io.sg_pads(),
                self.cartridge.board().cont_low(),
            )
        });
        if sc_read_requires_hack(req)
            && !core::mem::replace(&mut ppi.bus_read_fired, true)
            && X::OBSERVED
        {
            self.exec.event(
                MASTER,
                &Event::HardwareHypothesis {
                    id: HackId::ScBusRead,
                    at: self.at,
                },
            );
        }
        // Q-13. An unselected driver contributes all ones to the AND.
        Ok(Some(vdp.unwrap_or(0xff) & ppi_data.unwrap_or(0xff)))
    }

    fn trace_video(&mut self, target: u16, addr: u32, level: u32) {
        self.exec.apply(
            resource::<MASTER>(target),
            &Apply {
                source: SourceId::Device(resource::<MASTER>(VDP_RESOURCE)),
                class: Class::Change,
                at: Time::md(self.at),
                order: 0,
                addr,
                written: level,
                sampled: 0,
                status: CycleStatus::Ok,
            },
        );
    }

    pub(super) fn apply_effect(&mut self) -> Result<(), (Time, &'static str)> {
        debug_assert_eq!(self.state.transaction.pending_effect(), Some(self.at));
        let req = *self.state.transaction.req();
        let target = Target::decode(self.board, &req);
        // The grant records the window. Storage responders are resolved at
        // the effect, using the memory control and mapper latches then.
        debug_assert_eq!(target as u16, self.state.transaction.target());
        if let Some(link) = &mut self.link
            && linked_strobe(&req)
            && link.endpoint.activate_model()
            && X::OBSERVED
        {
            self.exec.event(
                MASTER,
                &Event::HardwareHypothesis {
                    id: HackId::GgLinkModel,
                    at: self.at,
                },
            );
        }
        let data = if target == Target::ScIo {
            self.sc_access(&req)?.map_or(req.data, u32::from)
        } else if self.board.is_discrete_ti()
            && matches!(target, Target::VdpData | Target::VdpControl)
        {
            self.ti_access(&req, target == Target::VdpControl)?
                .map_or(req.data, u32::from)
        } else if req.kind.is_write() {
            self.write(target, &req);
            req.data
        } else {
            let byte = self.read(target, &req);
            // The instruction operand is a memory read, not an M1 fetch.
            // U-0440 leaves unclaimed port data for other input forms open.
            if self.board.has_reset_button()
                && matches!(req.kind, CycleKind::Fetch | CycleKind::Read)
            {
                self.state.io.last_memory_read = byte;
            }
            u32::from(byte)
        };
        let status = if matches!(target, Target::Open | Target::Acknowledge)
            || target == Target::ScIo
                && req.kind == CycleKind::IoRead
                && !ScSelect::new(&req).vdp()
                && !ScSelect::new(&req).ppi()
        {
            CycleStatus::OpenBus
        } else {
            CycleStatus::Ok
        };
        self.state.transaction.mark_sample_taken();
        assert!(self.state.transaction.apply_effect(data, status));

        if X::OBSERVED {
            self.exec.apply(
                resource::<MASTER>(target as u16),
                &Apply {
                    source: SourceId::Master(MASTER),
                    class: if req.kind.is_write() {
                        Class::Change
                    } else {
                        Class::Sample
                    },
                    at: Time::md(self.at),
                    order: MASTER,
                    addr: req.addr,
                    written: req.data,
                    sampled: data,
                    status,
                },
            );
            if self.exec.exec.stopping() {
                self.exec.probe(&ProbeEvent::After {
                    master: MASTER,
                    addr: req.addr,
                    size: req.size,
                    pc: None,
                    kind: req.kind,
                    data,
                    at: self.at,
                });
            }
        }
        Ok(())
    }

    fn seat_probe(event: ProbeEvent) -> ProbeEvent {
        // The CPU and its retained transaction use local IDs. Only the
        // execution records cross the board boundary.
        if MASTER == CPU {
            return event;
        }
        let mut event = event;
        match &mut event {
            ProbeEvent::Insn { master, .. }
            | ProbeEvent::HandlerEntry { master, .. }
            | ProbeEvent::InsnEnd { master, .. }
            | ProbeEvent::Before { master, .. }
            | ProbeEvent::After { master, .. }
            | ProbeEvent::AfterWithStatus { master, .. }
            | ProbeEvent::Accept { master, .. } => *master = MASTER,
            ProbeEvent::AddressError { attempted, .. } => attempted.master = MASTER,
        }
        event
    }

    fn cart_enabled(&self) -> bool {
        self.board.is_gg() || self.state.io.memory_control & 0x40 == 0
    }

    fn wram_enabled(&self) -> bool {
        !self.wram.is_empty() && self.state.io.memory_control & 0x10 == 0
    }

    fn bios_enabled(&self) -> bool {
        self.bios.is_some() && self.state.io.memory_control & 8 == 0
    }

    fn read_media(&self, addr: u16) -> u8 {
        read_media(self.board, self.bios, self.cartridge, &self.state.io, addr)
    }

    fn read(&mut self, target: Target, req: &CycleReq) -> u8 {
        match target {
            Target::Wram if self.wram_enabled() => {
                self.wram.bytes()[usize::from(address(req)) & (self.wram.len() - 1)]
            }
            Target::Cartridge | Target::Wram => self.read_media(address(req)),
            Target::Handheld => {
                let port = req.addr.to_le_bytes()[0];
                if let Some(link) = &mut self.link
                    && (1..=5).contains(&port)
                {
                    let data = link.endpoint.peek(port, link.delivered);
                    if port == 4 && link.endpoint.consume_rx(link.error_clear) && X::OBSERVED {
                        self.exec.event(
                            MASTER,
                            &Event::HardwareHypothesis {
                                id: HackId::GgRxErrorClear,
                                at: self.at,
                            },
                        );
                    }
                    data
                } else {
                    self.state.io.read_gg(port)
                }
            }
            Target::PadEven | Target::PadOdd => {
                let odd = target == Target::PadOdd;
                if self.board.is_discrete_ti() {
                    let byte = self.state.io.sg_pads()[usize::from(odd)];
                    return if odd && self.cartridge.board().cont_low() {
                        byte & !0x10
                    } else {
                        byte
                    };
                }
                let local = self.state.io.read_pad(self.board, odd, self.at);
                self.link
                    .as_ref()
                    .map_or(local, |link| link.endpoint.pad(odd, local, link.delivered))
            }
            Target::VCounter => self.vdp.sega_mut().read_v_counter(),
            Target::HLatch => self.vdp.sega_mut().read_h_counter(),
            Target::VdpData => self.vdp.sega_mut().read_data(),
            Target::VdpControl => self.vdp.sega_mut().read_status(),
            Target::FmControl => {
                // U-0445: provisional C-Sync divider, one increment per raster line.
                let line = (self.at - self.state.reset_at)
                    / (super::DOT_TICKS * u64::from(super::DOTS_PER_LINE));
                let sync = ((line >> 4) & 0x80) | ((line >> 1) & 0x40) | ((line << 2) & 0x20);
                self.state.io.fm_control | sync.to_le_bytes()[0]
            }
            Target::Open => self.state.io.open_bus(self.board),
            Target::Acknowledge
            | Target::MemoryControl
            | Target::PinControl
            | Target::Psg
            | Target::FmData => 0xff,
            Target::ScIo => unreachable!("SC strobes use independent responders"),
        }
    }

    fn write(&mut self, target: Target, req: &CycleReq) {
        let value = req.data.to_le_bytes()[0];
        match target {
            Target::Cartridge | Target::Wram => {
                let address = address(req);
                if !self.board.is_gg()
                    && !self.board.is_discrete_ti()
                    && (0xfff8..=0xfffb).contains(&address)
                {
                    self.state.io.shutter = Some(if value & 1 == 0 {
                        super::ShutterEye::Right
                    } else {
                        super::ShutterEye::Left
                    });
                }
                if self.bios_enabled()
                    && let 0xfffd..=0xffff = address
                {
                    self.state.io.bios_pages[usize::from(address - 0xfffd)] = value;
                }
                let wram = target == Target::Wram && self.wram_enabled();
                let cart = self.cart_enabled();
                store_and_strobe(
                    wram.then_some(&mut *self.wram),
                    cart.then_some(&mut *self.cartridge),
                    address,
                    value,
                );
            }
            Target::FmControl => self.state.io.fm_control = value & 3,
            Target::MemoryControl => self.state.io.memory_control = value,
            Target::PinControl => {
                if self.state.io.write_control(value, self.at) {
                    self.vdp.sega_mut().latch_h_counter();
                }
            }
            Target::Handheld => {
                let port = req.addr.to_le_bytes()[0];
                if let Some(link) = &mut self.link
                    && (1..=5).contains(&port)
                {
                    link.endpoint.write(port, value);
                } else {
                    self.state.io.write_gg(port, value);
                }
            }
            Target::VdpData => self.vdp.sega_mut().write_data(value),
            Target::VdpControl => self.vdp.sega_mut().write_control(value),
            // The composition advances sound and presents PSG and FM writes.
            _ => (),
        }
    }

    pub(super) fn settle_irq(&mut self) {
        let level = u8::from(match &self.vdp {
            BoardVideo::Sega(vdp) => vdp.irq_asserted(),
            BoardVideo::Ti(vdp) => vdp.irq_asserted(),
        });
        if level != self.state.irq.level {
            self.state.irq.drive(
                &TIMEBASE,
                &self.board.irq_receiver(),
                level,
                Time::md(self.at),
            );
            if X::OBSERVED {
                self.trace_video(VDP_IRQ_RESOURCE, 0, u32::from(level));
            }
        }
    }

    pub(super) fn run_cpu(&mut self, cpu: &mut Z80) {
        let inputs = Z80Inputs {
            int: self
                .state
                .irq
                .sample(&TIMEBASE, &self.board.irq_receiver(), self.at),
            // The pair settles new request levels after both CPUs have
            // sampled this tick. Any edge in this image precedes the sample.
            nmi: self
                .link
                .as_ref()
                .map_or(self.state.io.pause, |link| link.endpoint.nmi),
            ..Z80Inputs::default()
        };
        let limit = Limit {
            until: self.until(),
            steps: self.exec.steps(),
        };
        let stop = cpu.run(self, &inputs, limit);
        debug_assert_eq!(stop, Stop::Bound);
    }
}

fn ti_stop(error: ti::Error, at: u64) -> (Time, &'static str) {
    let evidence = match error {
        ti::Error::DisabledHack { .. } => "Discrete TI VDP requires HACK-0016 (U-0525)",
        ti::Error::DeadlineOverflow => "Discrete TI VDP deadline overflow",
        ti::Error::Past => unreachable!("board drove the TI VDP out of order"),
    };
    (Time::md(at), evidence)
}

pub(super) fn read_media(
    board: SmsBoard,
    bios: Option<&SmsBios>,
    cartridge: &Cartridge,
    io: &super::io::Io,
    addr: u16,
) -> u8 {
    let cart = (board.is_gg() || io.memory_control & 0x40 == 0).then(|| cartridge.read(addr));
    let bios = bios
        .filter(|_| io.memory_control & 8 == 0)
        .and_then(|bios| bios.read(addr, io.bios_pages));
    match (board, cart, bios) {
        (SmsBoard::Sms2ExportNtsc | SmsBoard::Sms2ExportPal, Some(cart), Some(bios)) => cart & bios,
        (SmsBoard::Sms1ExportNtsc | SmsBoard::Sms1ExportPal, Some(cart), _) => cart,
        (_, cart, bios) => bios.or(cart).unwrap_or_else(|| {
            if addr < 0xc000 {
                io.open_bus(board)
            } else {
                0xff
            }
        }),
    }
}

impl<X: Exec, const MASTER: u8> Bus for SmsBus<'_, '_, X, MASTER> {
    const OBSERVED: bool = X::OBSERVED;
    const COUNT_STEPS: bool = X::COUNTED;

    fn cycle(&mut self, req: &CycleReq) -> Access {
        debug_assert_eq!(req.master, CPU);
        debug_assert_eq!(req.request, Time::md(self.at));
        debug_assert_eq!(self.state.transaction.phase(), top_bus::RecordPhase::Idle);
        let target = Target::decode(self.board, req);
        let (timing, clocks) = cycle_timing(self.board, req);
        let mut record = Transaction::posted(*req);
        assert!(record.grant(target as u16, timing, clocks));
        self.state.transaction = record;
        self.exec.reserve(
            resource::<MASTER>(BUS_RESOURCE),
            &Reservation {
                master: MASTER,
                seq: req.seq,
                grant: Time::md(timing.grant),
                end: timing.end.map(Time::md),
            },
        );
        self.exec.count(|c| {
            c.masters[usize::from(MASTER)].cycles += 1;
            c.masters[usize::from(MASTER)].grants += 1;
            let arbiter = match (&self.link, MASTER) {
                (Some(_), CPU) => ArbiterId::GgSeatA,
                (Some(_), _) => ArbiterId::GgSeatB,
                (None, _) => ArbiterId::Main,
            };
            c.buses[arbiter as usize].grants += 1;
        });
        Access::Granted(timing)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        let record = &mut self.state.transaction;
        if !record.granted(master, seq) {
            return Finish::Pending;
        }
        let req = *record.req();
        let target = record.target();
        let Some(cycle) = record.retire() else {
            return Finish::Pending;
        };
        debug_assert_eq!(cycle.effect, self.at);
        if X::OBSERVED {
            self.exec.event(
                MASTER,
                &Event::Cycle {
                    seq,
                    target: resource::<MASTER>(target),
                    kind: req.kind,
                    addr: req.addr,
                    data: cycle.data,
                    status: cycle.status,
                    request: req.request.edge,
                    grant: cycle.grant,
                    effect: cycle.effect,
                    end: cycle.end,
                },
            );
        }
        Finish::Done(cycle)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        // BUS1 never drives RESET or BUSREQ.
        self.state.transaction.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.state.transaction.granted(master, seq)
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }

    fn until(&self) -> u64 {
        self.at + 1
    }

    fn step(&mut self) {
        self.exec
            .count(|c| c.masters[usize::from(MASTER)].steps += 1);
    }

    fn instruction_retired(&mut self, at: u64) {
        if let Some(link) = &mut self.link {
            link.endpoint.instruction_retired(at);
        }
    }

    fn interrupt_at(&mut self, accepted: Option<u64>) {
        self.exec.irq_at[usize::from(MASTER)] = accepted.map(Time::md);
    }

    fn committed(&mut self, at: u64) {
        self.exec.last_commit[usize::from(MASTER)] = at;
    }

    fn boundary_horizon(&self) -> u64 {
        self.exec.target
    }

    fn retain_boundary(&mut self, master: u8, at: u64, handler_pc: Option<u32>) {
        debug_assert_eq!(master, CPU);
        let index = usize::from(MASTER) * 2 + usize::from(handler_pc.is_some());
        self.exec.boundaries[index] = Some(Boundary::new(
            MASTER,
            at,
            handler_pc,
            self.exec.irq_at[usize::from(MASTER)],
        ));
    }

    fn probe(&mut self, event: &ProbeEvent) {
        if !Self::OBSERVED {
            return;
        }
        if !self.exec.exec.stopping()
            || !matches!(
                event,
                ProbeEvent::After { .. } | ProbeEvent::AfterWithStatus { .. }
            )
        {
            self.exec.probe(&Self::seat_probe(*event));
        }
    }

    fn probe_boundary(&mut self, event: &ProbeEvent, commit: u64) {
        self.exec
            .probe_committed(&Self::seat_probe(*event), Some(commit));
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        Sms, System, TABLE,
        tests::{Entry, Trace, hash, read_mem, run, write_mem},
    };
    use super::*;
    use crate::{Inspect, Play, Rewind, TableKind};
    use alloc::{vec, vec::Vec};
    use top_cart::sms::{Board, SegaWiring, SramSize};
    use top_state::StateError;

    const SMS: SmsBoard = SmsBoard::Sms2ExportNtsc;
    const GG: SmsBoard = SmsBoard::GameGear3155378Ntsc;

    fn boot(board: SmsBoard, rom: &[u8]) -> System<Sms> {
        System::sms_direct_boot(board, rom.into(), 1.try_into().unwrap()).unwrap()
    }

    fn patterned_rom(pages: u8) -> Vec<u8> {
        (0..pages).flat_map(|page| [page; 0x4000]).collect()
    }

    fn test_bus(system: &mut System<Sms>, verify: impl FnOnce(&mut SmsBus<'_, '_, Play>)) {
        let board = system.sms_board();
        let m = &mut system.machine.sys;
        let mut play = Play;
        let mut exec = Execution::new(&mut play, 1, &TABLE);
        verify(&mut SmsBus::new(
            (board, m.bios.as_ref()),
            &mut m.cartridge,
            &mut m.wram,
            &mut m.bus,
            &mut m.vdp,
            &mut exec,
            0,
        ));
    }

    fn sample(bus: &mut SmsBus<'_, '_, Play>, addr: u16) -> u8 {
        let req = CycleReq {
            kind: CycleKind::Read,
            addr: u32::from(addr),
            ..CycleReq::default()
        };
        bus.read(Target::decode(bus.board, &req), &req)
    }

    fn strobe(bus: &mut SmsBus<'_, '_, Play>, kind: CycleKind, addr: u16, value: u8) {
        let req = CycleReq {
            kind,
            addr: u32::from(addr),
            data: u32::from(value),
            ..CycleReq::default()
        };
        bus.write(Target::decode(bus.board, &req), &req);
    }

    fn store(bus: &mut SmsBus<'_, '_, Play>, addr: u16, value: u8) {
        strobe(bus, CycleKind::Write, addr, value);
    }

    fn memory_control(bus: &mut SmsBus<'_, '_, Play>, value: u8) {
        strobe(bus, CycleKind::IoWrite, 0x3e, value);
    }

    #[test]
    fn exact_mapper_strobes_are_distinct_from_wram_aliases() {
        let mut system = boot(SMS, &patterned_rom(8));
        test_bus(&mut system, |bus| {
            assert_eq!(sample(bus, 0xfffc), 0xf0);
            store(bus, 0xdffc, 8);
            assert_eq!(sample(bus, 0x8000), 2);
            for (register, slot, before, page) in [
                (0xfffd, 0x0400, 0, 3),
                (0xfffe, 0x4000, 1, 4),
                (0xffff, 0x8000, 2, 5),
            ] {
                let alias = register - 0x2000;
                store(bus, alias, 7);
                assert_eq!(sample(bus, register), 7);
                assert_eq!(sample(bus, slot), before);
                store(bus, register, page);
                assert_eq!(sample(bus, alias), page);
                assert_eq!(sample(bus, slot), page);
            }
            assert_eq!(sample(bus, 0x03ff), 0);
        });
    }

    #[test]
    fn memory_control_gates_wram_and_selected_cart_independently() {
        let rom = patterned_rom(8);
        for board in [SMS, GG] {
            let mut system = boot(board, &rom);
            test_bus(&mut system, |bus| {
                memory_control(bus, 0x40);
                store(bus, 0xffff, 5);
                assert_eq!(sample(bus, 0x8000), if board == GG { 5 } else { 0xff });
                assert_eq!(sample(bus, 0xffff), 5);
                memory_control(bus, 0);
                assert_eq!(sample(bus, 0x8000), if board == GG { 5 } else { 2 });
                memory_control(bus, 0x10);
                store(bus, 0xffff, 7);
                assert_eq!(sample(bus, 0x8000), 7);
                assert_eq!(sample(bus, 0xffff), 0xff);
                memory_control(bus, 0);
                assert_eq!(sample(bus, 0xffff), 5);

                store(bus, 0xfffc, 8);
                store(bus, 0x8000, 0x66);
                memory_control(bus, 0x40);
                store(bus, 0x8000, 0x99);
                memory_control(bus, 0);
                assert_eq!(sample(bus, 0x8000), if board == GG { 0x99 } else { 0x66 });
            });
        }
    }

    #[test]
    fn firmware_overlay_arbitrates_by_board_and_leaves_gg_upper_cartridge_visible() {
        let payload = vec![0x5a; 0x8000];
        let firmware = vec![0xa5; 0x400];
        for (board, both_selected) in [(SMS, 0), (SmsBoard::Sms1ExportNtsc, 0x5a), (GG, 0xa5)] {
            let bios = SmsBios::new(board, firmware.clone().into()).unwrap();
            let mut system = System::sms_boot_with_firmware(
                board,
                payload.clone().into(),
                None,
                None,
                Some(bios),
                1.try_into().unwrap(),
            )
            .unwrap();
            test_bus(&mut system, |bus| {
                assert_eq!(sample(bus, 0), 0xa5);
                assert_eq!(sample(bus, 0x03ff), 0xa5);
                assert_eq!(sample(bus, 0x0400), if board.is_gg() { 0x5a } else { 0xff });
                memory_control(bus, 0);
                assert_eq!(sample(bus, 0), both_selected);
                assert_eq!(sample(bus, 0x0400), 0x5a);
                memory_control(bus, 8);
                assert_eq!(sample(bus, 0), 0x5a);
            });
        }
    }

    #[test]
    fn upper_ram_uses_pre_strobe_responders_and_wram_read_priority() {
        let mut system = boot(SMS, &patterned_rom(8));
        test_bus(&mut system, |bus| {
            store(bus, 0xfffc, 0x18);
            assert_eq!(sample(bus, 0xbffc), 0xff); // Enable write saw no upper SRAM.
            assert_eq!(sample(bus, 0xfffc), 0x18);
            memory_control(bus, 0x10);
            assert_eq!(sample(bus, 0xfffc), 0xff);
            store(bus, 0xdffc, 0x63);
            assert_eq!(sample(bus, 0x9ffc), 0x63);
            assert_eq!(sample(bus, 0xbffc), 0xff); // SRAM has no 8 KiB alias.
            store(bus, 0xc120, 0x4d);

            memory_control(bus, 0);
            assert_eq!(sample(bus, 0xc120), 0xf0);
            assert_eq!(sample(bus, 0x8120), 0x4d);
            store(bus, 0xc120, 0x55);
            assert_eq!(sample(bus, 0xc120), 0x55);
            assert_eq!(sample(bus, 0x8120), 0x55);
            store(bus, 0xfffc, 8);
            assert_eq!(sample(bus, 0xdffc), 8);
            assert_eq!(sample(bus, 0xbffc), 8); // Disable write still reached SRAM.
        });
    }

    #[test]
    fn mapper_latches_and_sram_replay_across_write_cuts() {
        let mut rom = vec![];
        write_mem(&mut rom, 0xfffc, 0x19); // Pending +24, SRAM in both windows.
        write_mem(&mut rom, 0x8000, 0x32);
        write_mem(&mut rom, 0xfffe, 5); // Apply shift to all slots.
        read_mem(&mut rom, 0x4000, 0);
        write_mem(&mut rom, 0xfffc, 0x08); // Different pending shift, leave +24 applied.
        read_mem(&mut rom, 0x4000, 1);
        write_mem(&mut rom, 0xfffd, 3); // Apply pending shift zero.
        read_mem(&mut rom, 0x4000, 2);
        rom.push(0x76);
        let mut payload = patterned_rom(32);
        payload[..rom.len()].copy_from_slice(&rom);
        let mut whole = boot(SMS, &payload);
        let mut whole_slot = whole.slot();
        let mut expected = Inspect::trace(Trace::default(), TableKind::Fast);
        let end = 240 * super::super::Z;
        run(&mut whole, &mut expected, end, &mut whole_slot);
        assert_eq!(&whole.sms_wram()[0x100..0x103], &[29, 29, 5]);
        assert_eq!(whole.sms_battery_save().unwrap().bytes[0], 0x32);
        let events: Vec<_> = expected
            .obs
            .0
            .iter()
            .filter_map(|entry| match entry {
                Entry::Event(Event::Cycle {
                    kind: CycleKind::Write,
                    addr,
                    grant,
                    effect,
                    ..
                }) if (0xfffc..=0xffff).contains(addr) => Some((*grant, *effect)),
                _ => None,
            })
            .collect();
        assert_eq!(events.len(), 4);
        for (grant, effect) in events {
            let mut split = boot(SMS, &payload);
            let mut recovery = split.slot();
            let mut saved = split.slot();
            let mut actual = Inspect::trace(Trace::default(), TableKind::Exact);
            for cut in [grant - 1, grant, grant + 1, effect - 1, effect] {
                run(&mut split, &mut actual, cut, &mut recovery);
            }
            let at_cut = hash(&mut split);
            split.save(&mut saved).unwrap();
            let mark = actual.obs.mark();
            run(&mut split, &mut actual, effect + 1, &mut recovery);
            run(&mut split, &mut actual, end, &mut recovery);
            assert_eq!(actual.obs.0, expected.obs.0);
            assert_eq!(hash(&mut split), hash(&mut whole));

            split.load(&mut saved).unwrap();
            assert_eq!(hash(&mut split), at_cut);
            actual.obs.rewind(&mark);
            run(&mut split, &mut actual, end, &mut recovery);
            assert_eq!(actual.obs.0, expected.obs.0);
            assert_eq!(hash(&mut split), hash(&mut whole));
        }
    }

    #[test]
    fn codemasters_sram_and_latches_survive_file_and_positional_restore() {
        let payload = patterned_rom(8);
        let load = |wiring| {
            System::sms_boot_cartridge(
                SMS,
                payload.clone().into(),
                Some(wiring),
                None,
                2.try_into().unwrap(),
            )
            .unwrap()
        };
        let mut saved = load(Board::codemasters(true));
        test_bus(&mut saved, |bus| {
            store(bus, 0x4000, 4);
            store(bus, 0x4000, 0x80);
            store(bus, 0x8000, 5);
            store(bus, 0xa011, 0x6a);
        });
        let mut tools = saved.sms_file_tools().unwrap();
        let mut file = vec![0; tools.size_bound()];
        let length = saved.sms_save_file(&mut file, &mut tools).unwrap();
        let mut scratch = saved.state_scratch();
        let mut positional = vec![0; saved.sms_positional_len()];
        saved.sms_encode(&mut positional, &mut scratch).unwrap();

        let mut file_restore = load(Board::codemasters(true));
        file_restore
            .sms_load_file(&file[..length], &mut tools)
            .unwrap();
        let mut positional_restore = load(Board::codemasters(true));
        positional_restore
            .sms_decode(&positional, &mut scratch)
            .unwrap();
        for system in [&mut file_restore, &mut positional_restore] {
            test_bus(system, |bus| {
                assert_eq!(sample(bus, 0x4000), 4);
                assert_eq!(sample(bus, 0x8000), 5);
                assert_eq!(sample(bus, 0xa011), 0x6a);
            });
        }
        let mut other_board = load(Board::codemasters(false));
        let mut other_tools = other_board.sms_file_tools().unwrap();
        assert!(
            other_board
                .sms_load_file(&file[..length], &mut other_tools)
                .is_err()
        );
    }

    #[test]
    fn battery_reopen_keys_system_full_payload_and_sram_geometry() {
        let mut payload = patterned_rom(8);
        let mut first = boot(SMS, &payload);
        test_bus(&mut first, |bus| {
            store(bus, 0xfffc, 0x0c);
            store(bus, 0x8423, 0x5c);
        });
        let save = first.sms_battery_save().unwrap();
        assert_eq!(save.bytes[0x4423], 0x5c);
        assert_eq!(save.bytes.len(), 0x8000);
        let load = |board, payload: &[u8], wiring| {
            System::sms_boot_cartridge(
                board,
                payload.into(),
                wiring,
                Some(save),
                2.try_into().unwrap(),
            )
        };
        let mut reopened = load(SMS, &payload, None).unwrap();
        assert_eq!(reopened.sms_battery_save().unwrap().key, save.key);
        test_bus(&mut reopened, |bus| {
            assert_eq!(sample(bus, 0x8423), 2);
            store(bus, 0xfffc, 0x0c);
            assert_eq!(sample(bus, 0x8423), 0x5c);
        });
        let gg = boot(GG, &payload);
        assert_ne!(gg.sms_battery_save().unwrap().key, save.key);
        assert_eq!(load(GG, &payload, None).err(), Some(StateError::Identity));
        let smaller = Board::sega(SegaWiring::Pages3, Some(SramSize::KiB16));
        assert_eq!(
            load(SMS, &payload, Some(smaller)).err(),
            Some(StateError::Identity)
        );
        *payload.last_mut().unwrap() ^= 1;
        assert_eq!(load(SMS, &payload, None).err(), Some(StateError::Identity));
    }
}
