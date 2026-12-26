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
use top_bus::{CycleKind, CycleReq, SampleAt, Size, Timing, Transaction};
use top_cart::sms::Cartridge;
use top_state::MemBlock;

use crate::{bios::SmsBios, board::SmsBoard, io::Io};

pub const VDP_RESOURCE: u16 = Target::Open as u16 + 1;
pub const VDP_IRQ_RESOURCE: u16 = VDP_RESOURCE + 1;
pub const LINK_RESOURCE: u16 = Target::FmData as u16 + 1;
pub const LINK_NMI: u16 = LINK_RESOURCE + 1;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum Target {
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
    #[must_use]
    pub fn decode(board: SmsBoard, req: &CycleReq) -> Self {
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

    #[must_use]
    pub fn valid(board: SmsBoard, record: &Transaction) -> bool {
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

/// SC's independently decoded strobes (S-SG-SYS, I/O decode).
#[derive(Clone, Copy)]
pub struct ScSelect(pub u8);

impl ScSelect {
    #[must_use]
    pub fn new(req: &CycleReq) -> Self {
        Self(req.addr.to_le_bytes()[0])
    }

    #[must_use]
    pub fn psg(self) -> bool {
        self.0 & 0x80 == 0
    }
    #[must_use]
    pub fn vdp(self) -> bool {
        self.0 & 0x40 == 0
    }
    #[must_use]
    pub fn ppi(self) -> bool {
        self.0 & 0x20 == 0
    }
    #[must_use]
    pub fn odd(self) -> bool {
        self.0 & 1 != 0
    }
}

#[must_use]
pub fn sc_psg_write(req: &CycleReq) -> bool {
    req.kind == CycleKind::IoWrite && ScSelect::new(req).psg()
}

#[must_use]
pub fn sc_read_requires_hack(req: &CycleReq) -> bool {
    let select = ScSelect::new(req);
    req.kind == CycleKind::IoRead && select.vdp() == select.ppi()
}

/// Port strobes that use the connected model, shared by dispatch and strict preflight.
#[must_use]
pub fn linked_strobe(req: &CycleReq) -> bool {
    let port = req.addr.to_le_bytes()[0];
    match req.kind {
        CycleKind::IoRead => matches!(port, 1..=5 | 0xc0 | 0xc1 | 0xdc | 0xdd),
        CycleKind::IoWrite => matches!(port, 1..=3 | 5),
        _ => false,
    }
}

/// Store through the pre-strobe mapping, then clock the selected mapper once.
///
/// # Panics
/// Panics if the work RAM size is not a power of two.
pub fn store_and_strobe(
    wram: Option<&mut MemBlock>,
    cart: Option<&mut Cartridge>,
    address: u16,
    value: u8,
    at: u64,
    ticks_per_second: u64,
) {
    if let Some(wram) = wram {
        assert!(wram.set(usize::from(address) & (wram.len() - 1), value));
    }
    if let Some(cart) = cart {
        cart.store(address, value);
        cart.strobe_at(address, value, at, ticks_per_second);
    }
}

#[must_use]
pub fn address(req: &CycleReq) -> u16 {
    let [lo, hi, ..] = req.addr.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

#[must_use]
pub fn cycle_timing(board: SmsBoard, req: &CycleReq) -> (Timing, u32) {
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

/// Resolve a media read from the enabled cartridge and firmware responders.
#[must_use]
pub fn read_media(
    board: SmsBoard,
    bios: Option<&SmsBios>,
    cartridge: &Cartridge,
    io: &Io,
    addr: u16,
    at: u64,
) -> u8 {
    let cart =
        (board.is_gg() || io.memory_control & 0x40 == 0).then(|| cartridge.read_at(addr, at));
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
