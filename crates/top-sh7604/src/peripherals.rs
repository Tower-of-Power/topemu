// SPDX-License-Identifier: MPL-2.0
//! On-chip registers: FRT, WDT, SCI, DIVU window and peripheral control fields.
//!
//! Time is counted on the nominal SH7604 clock. The DIVU section separates
//! the documented contract (official) from the adopted undocumented-window
//! behaviour (owner ruling: follow ares until hardware measurement).
//!
//! #### On-chip register access widths
//!
//! **Official.** Hitachi SH7604 Hardware Manual, ADE-602-085C rev. 4.0
//! (\[2] below), fig. 2.5 p. 18, §4.3.1 p. 71, table 5.2 p. 82,
//! §5.3.8 pp. 95–96 and appendix B.1 pp. 565–567.
//!
//! 1. In the FFFFFE page, IPRB and VCRA–D (60h–69h), ICR, IPRA and
//!    VCRWDT (E0h–E5h) take bytes and aligned words. The even address
//!    selects bits 15–8 and the odd address selects bits 7–0. A byte
//!    write preserves the other half. In particular ICR.NMIE is in the
//!    even byte and ICR.VECMD in the odd byte. This describes lane
//!    selection only. Word readback and reserved-bit handling are unchanged.
//! 2. In the FFFFFF page, bytes cause an address error. UBC address,
//!    mask and data pairs take a longword or either 16-bit half (table 6.1
//!    p. 109 and appendix B.1 pp. 568–569). The individual bus-cycle and
//!    control registers have distinct addresses. For DIVU see table 10.1
//!    below. BSC word reads are at the longword address plus two and
//!    writes require a keyed longword (table 7.2).
//! 3. Other interfaces have their own rules. DMAC uses byte DRCRs and
//!    longwords elsewhere (table 9.2 p. 235). FRT uses separate byte
//!    ports (table 11.2). WDT uses byte reads and keyed word writes
//!    (§12.2.4). CCR is a byte (§8). None is a pair of INTC lanes.
//!
//! #### Division-unit window, FFFFFF00–FFFFFF3F
//!
//! Research amendment, 2026-12-09. This section separates the documented contract
//! from undocumented register evidence. **No hardware run was performed.**
//!
//! **Official · H:** Hitachi *SH7604 Hardware Manual*, ADE-602-085C, Rev. 4.0,
//! [public PDF](https://antime.kapsi.fi/sega/files/sh7604.pdf), §10.1.3 table 10.1,
//! printed p.289 (PDF page 305), §§10.2–10.4, printed pp.289–294. Page numbers below
//! are printed numbers. H does **not** list DVDNTUH/DVDNTUL or the 20–3F mirror.
//! Those names are reference-emulator terminology, not official Hitachi names.
//! Owner ruling (2026-12-09): consolidated emulator behavior is the baseline;
//! where these references diverge, this contract follows ares, the designated
//! 32X reference, until hardware measurement supersedes it. Confidence labels
//! describe evidence, not optionality.
//!
//! #### Documented register map and access sizes
//!
//! **Official · \[2] table 10.1 p.289, §§10.2.1–10.2.6 pp.289–292.** Offsets are
//! from FFFFFF00. Each row inherits this citation and confidence.
//!
//! | Offset | Register | Access | Read/write meaning |
//! |---|---|---|---|
//! | 00 | DVSR | 32-bit R/W | Signed divisor; writing does not start division |
//! | 04 | DVDNT | 32-bit R/W | Write starts signed 32÷32, copies dividend into DVDNTL and sign-extends into DVDNTH; read returns quotient after completion |
//! | 08 | DVCR | 16/32-bit R/W | OVF bit 0, OVFIE bit 1; bits 31:2 reserved, read zero, write zero |
//! | 0C | VCRDIV | 16/32-bit R/W | Interrupt vector bits 6:0; bits 31:7 reserved, read zero, write zero |
//! | 10 | DVDNTH | 32-bit R/W | High dividend before start; remainder after completion; writing does not start division |
//! | 14 | DVDNTL | 32-bit R/W | Write starts signed 64÷32 using DVDNTH as high half; quotient after completion |
//!
//! **Official · \[2] §10.4.1 p.293 and table 10.1 p.289.** Use longword accesses
//! for all operand registers. Word accesses to operands read/write undefined
//! values. Byte accesses are outside the permitted sizes, including for DVCR and
//! VCRDIV. For a CPU byte access the page rule in §4.3.1 p. 71 applies.
//! DVCR/VCRDIV permit word accesses under the DIVU-specific table 10.1,
//! which refines the 32-bit VCRDIV entry in the INTC summary (table 5.2).
//! Their active bits are in the low halfword (big-endian addresses FF0A/FF0E,
//! respectively; address placement derived from H register bit diagrams and the
//! big-endian programmer model). Upper-half reserved bits read zero. The same operand-width restriction applies to 18/1C and their mirrors
//! (**single-source (Ymir)** register declarations, Y below). Unsupported narrow
//! accesses have undefined values/effects; they must not be used as golden
//! byte-lane-merging tests. U-0536 tracks silicon confirmation.
//!
//! **Official · \[2] §§10.2.1–10.2.6 pp.289–292.** DVCR resets to zero on power-on
//! or manual reset. Operand register reset values are undefined. VCRDIV's reset
//! image is 0000**** (upper half zero, lower half undefined). Do not use reset
//! values as an alias-detection test.
//!
//! #### Completion, overflow, and busy access
//!
//! **Official · \[2] §§10.3.1–10.3.2 p.292.** Both signed operation sizes finish in
//! 39 SH-2 clocks from the start-register write. Completion writes the remainder
//! to DVDNTH and the quotient to DVDNTL; DVDNT also exposes the quotient for the
//! 32-bit form (§10.2.2 p.290). Rounding direction and normal remainder sign
//! remain U-0184.
//!
//! **Official · \[2] §10.4.1 p.293.** A read **or write** to a DIVU register while
//! dividing waits until completion. Thus a CPU read issued early observes the
//! completed result, not a software-visible sequence of intermediate values.
//! Independent instructions overlap division. A read immediately after a DIVU
//! write extends one extra clock. A DIVU write in the instruction immediately
//! after a start write may corrupt the startup value; software must insert an
//! instruction that does not write DIVU. Register access cost is distinct from
//! the 39-clock operation. This is the contract for the documented registers;
//! The adopted full-window decode below extends this rule to 18/1C and 20–3F;
//! that extension has lower confidence than the documented rule.
//!
//! **Official · \[2] §§10.3.3–10.4.2 pp.293–294, table 10.2 p.294.** Overflow ends
//! the operation after six clocks (three internal flag-setup clocks and three
//! division clocks). It occurs for divisor zero or an out-of-range signed result;
//! use H's stated overflow condition rather than assuming host integer division
//! covers every edge case. OVF becomes set and stays set until software clears
//! it; starting or completing a later normal division does not clear it, and an
//! already-set OVF does not change arithmetic. DVCR marks both low bits R/W
//! (§10.2.3 p.290); this is not a documented read-before-write-to-clear protocol.
//!
//! | OVFIE programmed before start | Overflow result and request (official, same citations) |
//! |---|---|
//! | 0 | DVDNTH retains the intermediate result at overflow detection; DVDNTL and DVDNT saturate to 7FFFFFFF for positive overflow, 80000000 for negative overflow; no overflow interrupt request |
//! | 1 | DVDNTH, DVDNTL and DVDNT retain the intermediate result at overflow detection; OVFI is requested through VCRDIV, subject to INTC priority/masking |
//!
//! **Official · \[2] §10.2.3 p.290.** Program OVFIE before starting when overflow
//! interrupt handling is desired. The cited chapter does not specify the
//! interrupt transition when software enables OVFIE after OVF is already set;
//! the adopted interrupt contract follows Ymir: OVFI is asserted when both
//! OVF and OVFIE are set, including late enable; clearing either withdraws it
//! (**single-source (Ymir)**, Y register write citation below plus
//! `ref: Ymir@1526ade4ca3970002a1b6668fbd1d7f4674f62a5:libs/ymir-core/include/ymir/hw/sh2/sh2.hpp:629-629`).
//! U-0536 tracks hardware confirmation of that transition. Exact intermediate bit patterns are separately tracked
//! in U-0046. Do not equate OVFIE=1
//! with saturation or invent a final mathematical remainder on overflow.
//!
//! #### Undocumented offsets: adopted behavior and divergences
//!
//! The following contract adopts emulator behavior under the owner ruling above.
//! No code or algorithm is imported. Citations use immutable revisions:
//!
//! - **Y:** `ref: Ymir@1526ade4ca3970002a1b6668fbd1d7f4674f62a5:libs/ymir-core/src/ymir/hw/sh2/sh2.cpp:1213-1236,1653-1692`;
//!   result update evidence: same revision,
//!   `libs/ymir-core/include/ymir/hw/sh2/sh2_divu.hpp:86-120,158-168,230-242`.
//! - **A:** `ref: ares@99a40a48677075c4b6b120ef69c656fe48fbed98:ares/component/processor/sh2/sh7604/io.cpp:245-255,802-835`.
//! - **Pico:** `ref: PicoDrive@91a378c503e3ae7fa1966b19b55b18f234b98f60:pico/32x/sh2soc.c:350-367,499-535`.
//!
//! | Address or event | Required behavior and confidence |
//! |---|---|
//! | 18 / 1C after ordinary division, with no intervening writes | Return completed remainder / quotient matching 10 / 14. **Consensus**: Y, A and Pico agree |
//! | Storage at 18 / 1C | Direct 32-bit R/W aliases of DVDNTH/DVDNTL. **Single-source (ares)** A; Ymir diverges with separate result latches |
//! | Before any division | Return the ordinary H/L operand storage; reset values remain undefined under H. No separate reset or result latches. **Single-source (ares)** A; Ymir diverges |
//! | Operand write at 10 / 14 / 04 | The aliases expose the same H/L storage, including a high-operand write before a new division. Start and completion follow the documented operand paths. **Single-source (ares)** A; Ymir diverges by retaining previous shadow results |
//! | Write 18 | Update DVDNTH without starting division, exactly like 10. **Single-source (ares)** A; Ymir diverges by updating its shadow only |
//! | Write 1C | Update DVDNTL and start 64÷32, exactly like 14. **Single-source (ares)** A; Ymir diverges with a shadow-only write that does not start |
//! | Read or write during busy, including 18 / 1C | Stall until division completes, then perform the access. An early alias read returns the new completed result; a low-alias write waits and then starts the next division. **Derived from the adopted alias decode plus official \[2] §10.4.1**; timing qualification below |
//! | Read 18 / 1C after overflow | Expose final DVDNTH/DVDNTL directly. With OVFIE=0 these are intermediate remainder / saturated quotient; with OVFIE=1 both are the retained intermediates. **Single-source (ares)** A for alias storage; **official** \[2] table 10.2 for the underlying documented results |
//! | 20–3F | Mirror 00–1F for reads and writes: subtract 20 from the offset and use the same storage, widths, stalls and side effects. In particular 24 starts 32÷32, 34/3C start 64÷32, and 38 updates H without starting. **Single-source (Ymir)** Y for mirror decode, combined with the owner-selected ares alias contract. Pico instead indexes separate storage there |
//!
//! **Single-source baseline, derived · Y + \[2] §10.4.1 p.293.** Decode the whole
//! 00–3F window as DIVU for busy stalls and the immediate-write/read extra cycle.
//! The ordinary/overflow operation still takes the official 39/six clocks;
//! the H/L storage visible through all result aliases updates at completion.
//! Important divergence:
//! the inspected Ymir and ares revisions calculate immediately, so neither
//! provides a measured busy-window implementation. This contract combines the
//! adopted register decode with Hitachi's timing rule, rather than importing immediate
//! calculation. The full-window stall coverage is an adopted inference, **not**
//! an official statement about undocumented offsets or a hardware measurement.
//!
//! U-0536 tracks the
//! absence of hardware confirmation for the adopted alias/mirror model,
//! full-window stalls, unsupported widths and late interrupt enable. It does not
//! leave the implementation choice open: follow this contract and tag focused
//! tests with the confidence given here. Exact overflow partial bit patterns stay
//! in U-0046; this amendment does not invent an arithmetic algorithm for them.
//!
//! #### For the implementer: synthetic SH-2 tests
//!
//! These are proposed measurements, not published results. Use register-only
//! synthetic inputs, preserve both CPUs' results separately, and publish the
//! program hash, named board/CPU, raw output and cycle-measurement method.
//!
//! 1. Start 32÷32 with 100/7 and 64÷32 with H:L=1:0, divisor 00010000.
//!    After independent work, compare 10/14 against 18/1C and 30/34/38/3C;
//!    positive expected results are remainder 2, quotient 14 and remainder 0,
//!    quotient 00010000 respectively (ordinary arithmetic examples). Compare
//!    DVDNT for the 32-bit form. Tag completed-result equality consensus and mirror equality single-source (Ymir).
//! 2. Seed a completed result, then write a distinct DVDNTH without starting.
//!    Read 10/18/30/38. The adopted expectation is that 10/18/30/38 all change together (**single-source (ares)**; Ymir diverges).
//! 3. Write only 1C (and separately 3C) with a new low operand, after a safe
//!    non-DIVU instruction gap. Record H/L, all aliases, OVF and elapsed clocks.
//!    Separately test writes at 18/38, 24 and 34. Expect no start at 18/38, and starts at 1C/3C/24/34 (**single-source (ares)** for 1C/3C; Ymir diverges).
//! 4. Sweep the delay before each DIVU read/write from zero through 40 clocks,
//!    with matched timing controls. Include 18/1C/38/3C and DVSR/DVCR so stalls
//!    can be distinguished from old-result reads; expect stalls through completion
//!    across the full window. Repeat for six-clock overflow.
//! 5. Test divisor zero, positive/negative out-of-range 64÷32, and signed
//!    boundary inputs with OVFIE both ways. Capture all result addresses,
//!    OVF, interrupt vector and latency; do not assert undocumented partial bits.
//!    Follow an overflow with a normal divide to check sticky OVF. Separately
//!    enable OVFIE with preexisting OVF and record the interrupt transition.
//! 6. Probe each byte lane and aligned halfword separately, restoring a known
//!    state each time. Defined word DVCR/VCRDIV cases are official controls;
//!    operand and undocumented narrow accesses are measurements of undefined
//!    or unresolved behavior, not portable programming requirements.
//!
//! #### Peripheral control fields
//!
//! **Official · \[2] §§6.2, 9.3.7, 11.2–11.4, 12.2–12.3, 13.2–13.4, 14.2–14.4.** All offsets below refer to the module addresses above.
//!
//! | Register or event | Decode and timing |
//! |---|---|
//! | FRT | FTCSR bits 7,3,2,1 latch input capture, compare A, compare B and overflow. The corresponding TIER bits gate requests. TCR[1:0] selects clock and bit 7 capture edge. TOCR bit 4 selects OCRB when set. Use paired high/low byte accesses to the 16-bit registers, staging the high byte on writes and sampling the low byte when reading the high byte. OCRA/OCRB reads bypass the temporary latch. Preserve the latch across instruction boundaries |
//! | SCI | SMR bits 7:3 choose sync, 7-bit character, parity enable, odd parity, two stops respectively. SCR bits 7:4 are TIE/RIE/TE/RE, bit 2 enables transmit-end interrupt. SSR bits 7:2 are TDRE/RDRF/ORER/FER/PER/TEND. Serialize LSB first. For internal clock with n=SMR[1:0] (source φ/4, φ/16, φ/64, φ/256, \[2] table 13.5; the text extract misprints φ/64 as "φ/164"), a bit lasts (BRR+1)×4^n×128 φ clocks asynchronous and (BRR+1)×4^n×16 φ clocks synchronous. φ is the CPU clock. Source: \[2] §13.2.8, the formulas under table 13.4, N = φ×10⁶/(256×2^(2n−1)×B) − 1 asynchronous and N = φ×10⁶/(32×2^(2n−1)×B) − 1 synchronous. Tables 13.3, 13.4 and 13.6 reproduce with these factors (for example the 28.7 MHz asynchronous maximum of 224 218 bit/s = φ/128). A ×32 / ×4 formula does not fit the SH7604 (ruling). An external asynchronous clock runs at 16× the bit rate (\[2] §13.3.1). External synchronous operation clocks the receiver from SCK |
//! | Watchdog | WTCSR bits 7/6/5 select overflow flag, watchdog vs interval, and enable. Power-on WTCSR=18, WTCNT=0, RSTCSR=1F. On a watchdog-mode overflow (WTCNT H'FF→H'00): WOVF←1; WDTOVF is asserted for 128 φ clocks whatever RSTE is (\[2] §12.3.1, fig. 12.4). The pin is active-low, idle high (\[2] table A.1); tWOVD ≤ 70 ns from CKIO (\[2] table 15.12). WTCNT←H'00 and WTCSR←H'18, so the counter stops until software re-arms it. With RSTE=0 this is the WDT's own reset ("WTCNT and WTCSR reset within WDT", \[2] §12.2.3 RSTE table, §12.4.5); with RSTE=1 it is the chip reset (\[2] §§12.2.1–12.2.2, 4.2.1). The exact clock is a reading. With RSTE=1 an internal reset of the RSTS type (0 power-on, 1 manual) starts on the same clock and lasts 512 φ clocks. It initializes the peripherals per \[2] table 4.5 **except RSTCSR**, so WOVF=1, RSTE and RSTS survive and software can tell a watchdog reset from a RES reset (\[2] §§12.2.3, 12.3.1). The WDTOVF pulse runs its 128 clocks inside the internal reset; the reset does not cut it short (fig. 12.4). A RES-pin reset initializes RSTCSR (WOVF←0) and takes priority over a simultaneous watchdog reset (\[2] §12.3.1). Standby initializes RSTCSR and WTCSR bits 7–5, and retains WTCSR bits 2–0 and WTCNT (\[2] table 14.3). Interval mode sets OVF, requests ITI and keeps counting. Open: retriggering during a live pulse, the self-reset clock, and a RES cutting a pulse in flight (U-0330). \[2] §12.4.4 forbids feeding WDTOVF straight into the same chip's RES. Board wiring of the pin is the system spec's, U-0041 and U-0205 (ruling) |
//! | User break | BBRA/B low byte consists of four two-bit selectors high to low: CPU/peripheral, fetch/data, read/write, size. In the first three fields 0 disables, 1 selects first, 2 second, 3 either. Size 0/1/2/3 selects any/byte/word/long. BRCR bits 13/12 enable external monitoring/SH7604 mode, 10 and 2 select break-after A/B, 4 sequences A then B, 3 enables B data comparison. Match flags distinguish CPU/peripheral (15:14 for A, 7:6 for B) |
//! | Standby | SBYCR (FFFFFE91) resets to H'00 (\[2] §14.2.1 and the bit diagram). Table 14.2 prints H'60, which contradicts that diagram and the rule that reserved bit 5 reads 0. Use H'00. Bit 7 selects standby on SLEEP, bits 4..0 gate DMA, multiply, divide, FRT and SCI respectively. Module-stop initializes FRT and SCI register state, leaving their INTC vectors intact. On full standby retain INTC/UBC/BSC, clear DMA control and operation registers, initialize FRT/SCI and leave DIVU registers undefined. On NMI wake include WDT-selected stabilization time |
//! | External DMA | Sample DREQ normally on rising CKIO. The earliest DMA bus cycle is three clocks after detection (\[2] §9.3.7). In cycle-steal edge mode the next request is reliably detectable two clocks after DACK. Earlier edges may be missed depending on internal state. The 32X FIFO uses **edge** detection. A held level must not generate repeated rising edges |
//!
//! #### Watchdog and interval timer overflow acknowledgement
//!
//! **Official.** On an interval overflow, WTCSR.OVF becomes 1 and the WDT requests ITI. Hitachi specifies a read of OVF followed by a write of zero to clear it. A WTCSR write is a word at FFFFFE80 with A5 in the high byte. Disabling the counter clears WTCNT. Watchdog-mode expiry sets a different flag, RSTCSR.WOVF. Its documented acknowledgement is a read of WOVF followed by the word A500 at FFFFFE82. [Hitachi SH7604 Hardware Manual, Rev. 4.0, §§12.2.1–12.2.4, pp.321–326](https://antime.kapsi.fi/sega/files/sh7604.pdf#page=337)
//!
//! **Single-source, black-box reference.** Tower accepts a keyed write of zero to OVF without a WTCSR read when the timer stays in interval mode. This clears ITI whether the write stops the counter or leaves it enabled. Both ares engines at `99a40a486770` returned WTCSR bytes `A0` after expiry, `00` after a keyed stop and `20` after a keyed write that kept counting. Only bits 7 and 5 are compared across implementations. The retail slave timer handler in Star Wars Arcade uses the stop sequence. Tower follows the reference for this case under the 2026-12-09 owner rule. The watchdog-mode rule comes from the manual. A hardware capture for both modes is queued. Probe and reference results · U-0760
//! Manual citations: \[1] P (SH-1/SH-2 Programming Manual), \[2] H (SH7604 Hardware
//! Manual), \[3] S (Sega MAR-32-R4); the numbered reference list is in the crate
//! root header (`crates/top-sh7604/src/lib.rs`). Board-specific bus behaviour
//! owned by the 32X system is in `crates/top-core/src/x32/mod.rs` and its
//! sibling module headers.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
use top_bus::Size;
use top_state::pod_struct;
use top_time::SH2_TICKS;

#[derive(Clone, Copy, Debug)]
pub struct Frt {
    tier: u8,
    status: u8,
    count: u16,
    compare: [u16; 2],
    control: u8,
    output: u8,
    capture: u16,
    temp: u8,
    seen: u8,
    phase: u8,
}
pod_struct!(Frt {
    1 => tier: u8,
    2 => status: u8,
    3 => count: u16,
    4 => compare: [u16; 2],
    5 => control: u8,
    6 => output: u8,
    7 => capture: u16,
    8 => temp: u8,
    9 => seen: u8,
    10 => phase: u8,
});
impl Frt {
    const POWER: Self = Self {
        tier: 1,
        status: 0,
        count: 0,
        compare: [0xffff; 2],
        control: 0,
        output: 0xe0,
        capture: 0,
        temp: 0,
        seen: 0,
        phase: 0,
    };
    /// Clocks for each count in a turn, as a power of two.
    #[inline]
    fn play_shift(&self) -> u32 {
        // A static, so that no call builds the table.
        static SHIFT: [u8; 4] = [3, 5, 7, 0];
        u32::from(SHIFT[usize::from(self.control & 3)])
    }
    /// Count through `clocks`, equal to as many one-clock steps.
    #[inline]
    fn play_step(&mut self, clocks: u16) {
        let shift = self.play_shift();
        let elapsed = u16::from(self.phase) + clocks;
        let ticks = elapsed >> shift;
        // Most steps are one issue and reach no count.
        if ticks == 0 {
            self.phase = elapsed as u8;
            return;
        }
        // Most others end before the counter wraps or matches.
        let old = self.count;
        let [a, b] = self.compare;
        if ticks <= !old
            && ticks <= a.wrapping_sub(old).wrapping_sub(1)
            && ticks <= b.wrapping_sub(old).wrapping_sub(1)
        {
            self.phase = (elapsed & ((1 << shift) - 1)) as u8;
            self.count = old + ticks;
        } else {
            self.play_count(clocks);
        }
    }
    #[inline(never)]
    fn play_count(&mut self, clocks: u16) {
        let mut left = clocks;
        if self.status & 1 != 0 {
            // Compare A clears the counter: end a part of the step there.
            while let Some(part) = self.play_clear_within(left) {
                self.play_advance(part);
                left -= part;
            }
        }
        self.play_advance(left);
    }
    /// Count through `clocks`, in which compare A clears at most at the end.
    #[inline]
    fn play_advance(&mut self, clocks: u16) {
        let shift = self.play_shift();
        let elapsed = u16::from(self.phase) + clocks;
        self.phase = (elapsed & ((1 << shift) - 1)) as u8;
        let ticks = elapsed >> shift;
        if ticks == 0 {
            return;
        }
        let old = self.count;
        self.count = old.wrapping_add(ticks);
        if self.count < old {
            self.status |= 2;
        }
        if self.compare[1].wrapping_sub(old).wrapping_sub(1) < ticks {
            self.status |= 4;
        }
        if self.compare[0].wrapping_sub(old).wrapping_sub(1) < ticks {
            self.status |= 8;
            if self.status & 1 != 0 {
                self.count = 0;
            }
        }
    }
    /// The clocks to the next match of compare A, if it comes before the end
    /// of `clocks`.
    fn play_clear_within(&self, clocks: u16) -> Option<u16> {
        let ticks = u32::from(self.compare[0].wrapping_sub(self.count).wrapping_sub(1)) + 1;
        // A faster clock can find more than one of its periods in the phase.
        let part = (ticks << self.play_shift())
            .saturating_sub(u32::from(self.phase))
            .max(1);
        (part < u32::from(clocks)).then_some(part as u16)
    }
    pub fn capture_edge(&mut self, rising: bool) {
        if rising == (self.control & 0x80 != 0) {
            self.capture = self.count;
            self.status |= 0x80;
        }
    }
    pub fn external_rising(&mut self) {
        if self.control & 3 == 3 {
            self.increment(1);
        }
    }
    fn clocks_to(&self, value: u16) -> u64 {
        let div = [8, 32, 128, 0][usize::from(self.control & 3)];
        if div == 0 {
            return u64::MAX;
        }
        (self.matches_after(value) * div).saturating_sub(u64::from(self.phase))
    }
    fn matches_after(&self, v: u16) -> u64 {
        u64::from(v.wrapping_sub(self.count)) + 1
    }
    fn advance(&mut self, clocks: u64) {
        // The prescaler taps are powers of two (H table 11.3).
        let shift = match self.control & 3 {
            0 => 3,
            1 => 5,
            2 => 7,
            _ => return,
        };
        let total = clocks + u64::from(self.phase);
        self.phase = (total & ((1 << shift) - 1)) as u8;
        // Most instructions end inside one prescaler period: no count edge.
        if total >> shift != 0 {
            self.increment(total >> shift);
        }
    }
    fn increment(&mut self, ticks: u64) {
        // Both compares and overflow occur at the same increment at
        // these compare values. Clearing on A is also an ordinary wrap.
        if self.compare == [u16::MAX; 2] {
            if ticks >= 0x1_0000 - u64::from(self.count) {
                self.status |= 0x0e;
            }
            self.count = self.count.wrapping_add(ticks as u16);
            return;
        }
        let first = self.matches_after(self.compare[0]);
        let clear = self.status & 1 != 0 && ticks >= first;
        let linear = if clear { first } else { ticks };
        if linear >= self.matches_after(self.compare[1]) {
            self.status |= 4;
        }
        if linear >= self.matches_after(u16::MAX) {
            self.status |= 2;
        }
        if ticks >= first {
            self.status |= 8;
        }
        if clear {
            let period = u64::from(self.compare[0]) + 1;
            let rest = ticks - first;
            let b = u64::from(self.compare[1]) + 1;
            if b <= period && rest >= b {
                self.status |= 4;
            }
            self.count = (rest % period) as u16;
        } else {
            self.count = self.count.wrapping_add(ticks as u16);
        }
    }
    fn access(&mut self, offset: u32, write: bool, value: u8) -> u8 {
        let sel = usize::from((self.output >> 4) & 1);
        if write {
            match offset {
                0 => self.tier = (value & 0x8e) | 1,
                1 => {
                    self.status = (self.status & !(self.seen & !value) & 0x8e) | (value & 1);
                    self.seen &= self.status;
                }
                2 | 4 => self.temp = value,
                3 => self.count = u16::from_be_bytes([self.temp, value]),
                5 => self.compare[sel] = u16::from_be_bytes([self.temp, value]),
                6 => self.control = value & 0x83,
                7 => self.output = (value & 0x13) | 0xe0,
                _ => {}
            }
            return 0;
        }
        match offset {
            0 => self.tier,
            1 => {
                self.seen = self.status;
                self.status
            }
            2 | 8 => {
                let [hi, lo] = if offset == 2 {
                    self.count
                } else {
                    self.capture
                }
                .to_be_bytes();
                self.temp = lo;
                hi
            }
            3 | 9 => self.temp,
            4 => self.compare[sel].to_be_bytes()[0],
            5 => self.compare[sel].to_be_bytes()[1],
            6 => self.control,
            7 => self.output,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Wdt {
    pulse: u16,
    reset_clocks: u16,
    reset_pending: bool,
    control: u8,
    count: u8,
    reset: u8,
    phase: u16,
    seen: u8,
}
pod_struct!(Wdt {
    1 => control: u8,
    2 => count: u8,
    3 => reset: u8,
    4 => phase: u16,
    5 => seen: u8,
    6 => pulse: u16,
    7 => reset_clocks: u16,
    8 => reset_pending: bool,
});
/// U-0330 profile: retrigger at overflow, reset the timer on that clock,
/// and end an active pulse when the external RES pin is accepted.
pub const WATCHDOG_PROFILE: &str = "U-0330/1";

impl Wdt {
    // Separate read latches for WTCSR.OVF and RSTCSR.WOVF in the saved byte.
    const READ_OVF: u8 = 0x80;
    const READ_WOVF: u8 = 0x01;

    const POWER: Self = Self {
        control: 0x18,
        pulse: 0,
        reset_clocks: 0,
        reset_pending: false,
        count: 0,
        reset: 0x1f,
        phase: 0,
        seen: 0,
    };
    const DIVISORS: [u64; 8] = [2, 64, 128, 256, 512, 1024, 4096, 8192];

    fn divisor(self) -> u64 {
        Self::DIVISORS[usize::from(self.control & 7)]
    }

    fn clocks_to_wrap(self) -> u64 {
        ((256 - u64::from(self.count)) * self.divisor())
            .saturating_sub(u64::from(self.phase))
            .max(1)
    }

    fn clocks_to_output_change(self) -> Option<u64> {
        let pulse = u64::from(self.pulse);
        if self.control & 0x60 != 0x60 {
            return (pulse != 0).then_some(pulse);
        }

        let wrap = self.clocks_to_wrap();
        Some(if pulse == 0 {
            wrap
        } else if pulse < wrap {
            pulse
        } else {
            // U-0330/1. This includes a programmed wrap at release.
            wrap + 128
        })
    }

    fn advance(&mut self, clocks: u64) {
        let elapsed = u16::try_from(clocks).unwrap_or(u16::MAX);
        self.pulse = self.pulse.saturating_sub(elapsed);
        self.reset_clocks = self.reset_clocks.saturating_sub(elapsed);
        if self.control & 0x20 == 0 {
            return;
        }
        let div = self.divisor();
        let time = clocks.saturating_add(u64::from(self.phase));
        let count = u64::from(self.count).saturating_add(time / div);
        if count >= 256 && self.control & 0x40 != 0 {
            // H §12.3, fig. 12.4. The timer stops after the first
            // watchdog-mode wrap. Elapsed time is measured from that wrap.
            let elapsed =
                u16::try_from(clocks.saturating_sub(self.clocks_to_wrap())).unwrap_or(u16::MAX);
            let reset = self.reset | 0x80;
            *self = Self {
                reset,
                pulse: 128_u16.saturating_sub(elapsed),
                reset_pending: reset & 0x40 != 0,
                reset_clocks: if reset & 0x40 == 0 {
                    0
                } else {
                    512_u16.saturating_sub(elapsed)
                },
                ..Self::POWER
            };
        } else {
            self.phase = (time % div) as u16;
            self.count = count as u8;
            if count >= 256 {
                self.control |= 0x80;
            }
        }
    }

    pub(crate) fn retain_during_self_reset(self) -> Self {
        Self {
            reset: self.reset,
            pulse: self.pulse,
            reset_clocks: self.reset_clocks,
            ..Self::POWER
        }
    }
    fn access(&mut self, addr: u32, write: bool, value: u32) -> u32 {
        if write {
            match (addr, value >> 8) {
                (0x80, 0xa5) => {
                    // U-0760: the reference accepts a keyed OVF=0 without a
                    // read when both the old and new mode are interval.
                    let interval = (self.control | value as u8) & 0x40 == 0;
                    let mut flag = self.control & 0x80;
                    if value & 0x80 == 0 && (interval || self.seen & Self::READ_OVF != 0) {
                        flag = 0;
                        self.seen &= !Self::READ_OVF;
                    }
                    self.control = (value as u8 & 0x67) | 0x18 | flag;
                    if self.control & 0x20 == 0 {
                        self.count = 0;
                        self.phase = 0;
                    }
                }
                (0x80, 0x5a) => self.count = value as u8,
                (0x82, 0xa5) if value == 0xa500 && self.seen & Self::READ_WOVF != 0 => {
                    self.reset &= 0x7f;
                    self.seen &= !Self::READ_WOVF;
                }
                (0x82, 0x5a) => self.reset = (self.reset & 0x80) | (value as u8 & 0x60) | 0x1f,
                _ => {}
            }
            return 0;
        }
        u32::from(match addr {
            0x80 => {
                self.seen |= self.control & Self::READ_OVF;
                self.control
            }
            0x81 => self.count,
            0x83 => {
                if self.reset & 0x80 != 0 {
                    self.seen |= Self::READ_WOVF;
                }
                self.reset
            }
            _ => self.reset,
        })
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Divu {
    divisor: u32,
    dividend: u32,
    high: u32,
    low: u32,
    control: u32,
    vector: u32,
    remaining: u8,
    result: [u32; 2],
    overflow: bool,
    short: bool,
}
pod_struct!(Divu {
    1 => divisor: u32,
    2 => dividend: u32,
    3 => high: u32,
    4 => low: u32,
    5 => control: u32,
    6 => vector: u32,
    7 => remaining: u8,
    8 => result: [u32; 2],
    9 => overflow: bool,
    10 => short: bool,
});
impl Divu {
    const POWER: Self = Self {
        divisor: 0,
        dividend: 0,
        high: 0,
        low: 0,
        control: 0,
        vector: 0,
        remaining: 0,
        result: [0; 2],
        overflow: false,
        short: false,
    };
    fn start(&mut self, short: bool, floor: bool, partial: [u32; 2]) {
        let a = i128::from(((u64::from(self.high) << 32) | u64::from(self.low)) as i64);
        let b = i128::from(self.divisor as i32);
        let q = a.checked_div(b).map(|v| {
            if floor && a % b != 0 && (a < 0) != (b < 0) {
                v - 1
            } else {
                v
            }
        });
        self.short = short;
        if let Some(v) = q.and_then(|q| i32::try_from(q).ok()) {
            self.result = [(a - i128::from(v) * b) as u32, v as u32];
            self.remaining = 39;
            self.overflow = false;
        } else {
            self.result = partial;
            if self.control & 2 == 0 {
                self.result[1] = if (a < 0) == (b < 0) {
                    0x7fff_ffff
                } else {
                    0x8000_0000
                };
            }
            self.remaining = 6;
            self.overflow = true;
        }
    }
    fn advance(&mut self, clocks: u64) {
        if self.remaining == 0 {
            return;
        }
        self.remaining = self.remaining.saturating_sub(clocks.min(255) as u8);
        if self.remaining == 0 {
            [self.high, self.low] = self.result;
            if self.short || self.overflow {
                self.dividend = self.low;
            }
            self.control |= u32::from(self.overflow);
        }
    }
    fn access(
        &mut self,
        addr: u32,
        write: bool,
        value: u32,
        floor: bool,
        partial: [u32; 2],
    ) -> u32 {
        // S-SH2 division-unit window: direct H/L aliases (ares, U-0536).
        // A low-alias write follows the ordinary 64/32 start path.
        let addr = match addr & 0x1f {
            24 => 16,
            28 => 20,
            offset => offset,
        };
        if write {
            match addr {
                0 => self.divisor = value,
                4 => {
                    self.dividend = value;
                    self.high = if value >> 31 != 0 { u32::MAX } else { 0 };
                    self.low = value;
                    self.start(true, floor, partial);
                }
                8 => self.control = (self.control & value & 1) | (value & 2),
                12 => self.vector = value & 0x7f,
                16 => self.high = value,
                20 => {
                    self.low = value;
                    self.start(false, floor, partial);
                }
                _ => {}
            }
        }
        match addr {
            0 => self.divisor,
            4 => self.dividend,
            8 => self.control,
            12 => self.vector,
            16 => self.high,
            20 => self.low,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PeripheralState {
    pub serial: crate::serial::Sci,
    pub ubc: crate::ubc::Ubc,
    pub dma: crate::dma::Dma,
    pub frt: Frt,
    pub wdt: Wdt,
    pub divu: Divu,
    standby: u8,
    ipr: [u16; 2],
    icr: u16,
    vectors: [u16; 5],
    bsc: [u16; 7],
    pub clock: u64,
    frt_ready: [u64; 4],
}
pod_struct!(PeripheralState {
    1 => frt: Frt,
    2 => wdt: Wdt,
    3 => divu: Divu,
    4 => standby: u8,
    5 => ipr: [u16; 2],
    6 => icr: u16,
    7 => vectors: [u16; 5],
    8 => bsc: [u16; 7],
    9 => clock: u64,
    10 => dma: crate::dma::Dma,
    11 => serial: crate::serial::Sci,
    12 => ubc: crate::ubc::Ubc,
    13 => frt_ready: [u64; 4],
});
impl PeripheralState {
    pub(crate) const POWER: Self = Self {
        serial: crate::serial::Sci::POWER,
        ubc: crate::ubc::Ubc::POWER,
        dma: crate::dma::Dma::POWER,
        frt: Frt::POWER,
        wdt: Wdt::POWER,
        divu: Divu::POWER,
        standby: 0,
        ipr: [0; 2],
        icr: 0,
        vectors: [0; 5],
        bsc: [0x03f0, 0x00fc, 0xaaff, 0, 0, 0, 0],
        clock: 0,
        frt_ready: [u64::MAX; 4],
    };
    pub(crate) fn advance(&mut self, edge: u64, sleep: bool) {
        let time = edge / u64::from(SH2_TICKS);
        let clocks = time.saturating_sub(self.clock);
        if clocks == 0 {
            return;
        }
        self.clock = time;
        if sleep && self.standby & 0x80 != 0 {
            return;
        }
        // The WDT clock runs through its own reset hold. The remaining
        // peripherals start from reset at the release edge.
        let hold = if self.watchdog_holding() {
            u64::from(self.wdt.reset_clocks)
        } else {
            0
        };
        self.wdt.advance(clocks);
        let clocks = clocks.saturating_sub(hold);
        if clocks == 0 {
            return;
        }
        if self.standby & 2 == 0 {
            let before = self.frt;
            self.frt.advance(clocks);
            if before.status != self.frt.status {
                for (i, (bit, value)) in [
                    (8, before.compare[0]),
                    (4, before.compare[1]),
                    (2, u16::MAX),
                ]
                .into_iter()
                .enumerate()
                {
                    if before.status & bit == 0 && self.frt_requests() & bit != 0 {
                        // A clear on A can bring a lower B value within range
                        // sooner than a full 16-bit wrap.
                        let mut after = before.clocks_to(value);
                        if bit == 4 && before.status & 1 != 0 && value <= before.compare[0] {
                            let reset = Frt {
                                count: 0,
                                phase: 0,
                                ..before
                            };
                            after = after.min(
                                before
                                    .clocks_to(before.compare[0])
                                    .saturating_add(reset.clocks_to(value)),
                            );
                        }
                        self.frt_ready[i] = (time - clocks).saturating_add(after).saturating_add(2);
                    }
                }
            }
        }
        if self.standby & 4 == 0 {
            self.divu.advance(clocks);
        }
        if self.standby & 1 == 0 {
            self.serial.advance(clocks);
        }
    }

    pub(crate) fn clock_edge(&self, clocks: u64) -> Option<u64> {
        self.clock
            .checked_add(clocks)?
            .checked_mul(u64::from(SH2_TICKS))
    }

    pub(crate) fn next_watchdog_output_change(&self) -> Option<u64> {
        self.clock_edge(self.wdt.clocks_to_output_change()?)
    }
    // At most the FRT needs a clock update, and it cannot timestamp an
    // interrupt request. These conditions persist until a control change
    // or a peripheral input; the master invalidates its horizon on both.
    pub(crate) fn boundary_frt_only(&self) -> bool {
        !(self.frt_internal_clock() && self.ipr[1] & 0x0f00 != 0 && self.frt.tier & 0x0e != 0
            || self.wdt.control & 32 != 0
            || self.wdt.pulse != 0
            || self.wdt.reset_clocks != 0
            || self.standby & 4 == 0 && self.divu.remaining != 0
            || !self.stop_sci() && self.serial.clocking())
    }

    fn frt_internal_clock(&self) -> bool {
        !self.stop_frt() && self.frt.control & 3 != 3
    }

    pub(crate) fn advance_boundary(&mut self, edge: u64, frt_only: bool) {
        let time = edge / u64::from(SH2_TICKS);
        let clocks = time.saturating_sub(self.clock);
        if clocks == 0 {
            return;
        }
        if frt_only || self.boundary_frt_only() {
            // The clock is serialized even when no peripheral can change.
            self.clock = time;
            if self.frt_internal_clock() {
                self.frt.advance(clocks);
            }
        } else {
            self.advance(edge, false);
        }
    }
    pub(crate) fn finish_frt_write(&mut self, end: u64, addr: u32) -> bool {
        let clocks = (end / u64::from(SH2_TICKS)).saturating_sub(self.clock);
        let clearing = !self.stop_frt()
            && self.frt.status & 1 != 0
            && self.frt.clocks_to(self.frt.compare[0]) <= clocks;
        let old = self.frt.status;
        let inhibit = if addr == 0xffff_fe15 {
            if self.frt.output & 0x10 == 0 { 8 } else { 4 }
        } else {
            0
        };
        if inhibit == 8 {
            self.frt.status &= !1;
        }
        self.advance(end, false);
        self.frt.status = (self.frt.status & !inhibit) | (old & (inhibit | 1));
        self.sync_frt_requests();
        !(addr == 0xffff_fe13 && clearing)
    }
    pub(crate) fn stop_dma(&self) -> bool {
        self.standby & 16 != 0
    }
    pub(crate) fn stop_multiplier(&self) -> bool {
        self.standby & 8 != 0
    }
    pub(crate) fn stop_frt(&self) -> bool {
        self.standby & 2 != 0
    }
    pub(crate) fn stop_sci(&self) -> bool {
        self.standby & 1 != 0
    }
    pub(crate) fn next_watchdog_reset(&self) -> Option<u64> {
        if self.wdt.reset_pending {
            self.clock_edge(0)
        } else if self.wdt.control & 0x60 == 0x60 && self.wdt.reset & 0x40 != 0 {
            self.clock_edge(self.wdt.clocks_to_wrap())
        } else {
            None
        }
    }

    pub(crate) fn watchdog_holding(&self) -> bool {
        self.wdt.reset_clocks != 0 && !self.wdt.reset_pending
    }

    pub(crate) fn reset_watchdog_pin(&mut self) {
        self.wdt = Wdt::POWER;
    }

    pub(crate) fn watchdog_reset(&self) -> Option<(bool, u16)> {
        self.wdt
            .reset_pending
            .then_some((self.wdt.reset & 32 != 0, self.wdt.reset_clocks))
    }
    #[must_use]
    pub fn watchdog_output(&self) -> bool {
        self.wdt.pulse != 0
    }

    /// RSTCSR.RSTS: the reset of the watchdog is a manual one, which keeps
    /// the bus controller (H table 4.5). The bit survives that reset.
    #[must_use]
    pub const fn watchdog_reset_is_manual(&self) -> bool {
        self.wdt.reset & 32 != 0
    }
    pub(crate) fn wdt_selector(&self) -> usize {
        usize::from(self.wdt.control & 7)
    }
    pub(crate) fn standby(&self) -> bool {
        self.standby & 128 != 0
    }
    pub(crate) fn enter_sleep(&mut self) {
        if self.standby() {
            self.frt = Frt::POWER;
            self.serial = crate::serial::Sci::POWER;
            self.divu = Divu::POWER;
            self.wdt.control &= 0x1f;
            self.wdt.reset = Wdt::POWER.reset;
            self.wdt.reset_pending = false;
            self.wdt.reset_clocks = 0;
            self.wdt.seen = 0;
        }
    }
    /// Earliest nominal clock at which a clocked source needs reconsideration.
    /// An enabled comparator may initially hit an already-set flag, which
    /// produces an earlier, conservative bound.
    #[must_use]
    pub fn next_edge(&self) -> u64 {
        let mut delta = u64::MAX;
        if self.standby & 2 == 0 && self.frt.tier & 0x0e != 0 && self.frt.control & 3 != 3 {
            let div = [8, 32, 128, 1][usize::from(self.frt.control & 3)];
            for (bit, v) in [
                (8, self.frt.compare[0]),
                (4, self.frt.compare[1]),
                (2, u16::MAX),
            ] {
                if self.frt.tier & bit != 0 || bit == 8 && self.frt.status & 1 != 0 {
                    delta = delta.min(
                        (self.frt.matches_after(v) * div)
                            .saturating_sub(u64::from(self.frt.phase))
                            .max(1),
                    );
                }
            }
        }
        for ready in self.frt_ready {
            if ready > self.clock {
                delta = delta.min(ready - self.clock);
            }
        }
        if self.wdt.control & 32 != 0 {
            delta = delta.min(self.wdt.clocks_to_wrap());
        }
        if self.standby & 4 == 0 && self.divu.remaining > 0 {
            delta = delta.min(u64::from(self.divu.remaining));
        }
        if self.standby & 1 == 0 {
            delta = delta.min(self.serial.next_bit());
        }
        self.clock
            .saturating_add(delta)
            .saturating_mul(u64::from(SH2_TICKS))
    }
    pub(crate) fn reset(&mut self, manual: bool) {
        let old_bsc = self.bsc;
        let old_ubc = self.ubc;
        *self = Self {
            dma: self.dma,
            ..Self::POWER
        };
        if manual {
            self.bsc = old_bsc;
            self.ubc = old_ubc;
        }
    }
    /// Raw BCR2 area widths. The board supplies the area 0 mode pins (H §7).
    #[must_use]
    pub const fn bcr2(&self) -> u16 {
        self.bsc[1]
    }

    /// Raw WCR wait and idle fields, before board WAIT and arbitration (H §7).
    #[must_use]
    pub const fn wcr(&self) -> u16 {
        self.bsc[2]
    }

    #[must_use]
    pub fn frt_count_capture(&self) -> (u16, u16) {
        (self.frt.count, self.frt.capture)
    }

    #[must_use]
    pub fn serial_register(&self, index: usize) -> u8 {
        self.serial.peek(index)
    }

    pub(crate) fn external_vectors(&self) -> bool {
        self.icr & 1 != 0
    }
    pub(crate) fn nmi_rising(&self) -> bool {
        self.icr & 0x100 != 0
    }
    pub(crate) fn stalled(&self, addr: u32) -> u8 {
        if (0xffff_ff00..=0xffff_ff3f).contains(&addr) {
            self.divu.remaining
        } else {
            0
        }
    }
    fn frt_requests(&self) -> u8 {
        if self.ipr[1] & 0x0f00 == 0 {
            0
        } else {
            self.frt.status & self.frt.tier
        }
    }
    pub(crate) fn sync_frt_requests(&mut self) {
        let flags = self.frt_requests();
        for (i, bit) in [8, 4, 2, 128].into_iter().enumerate() {
            if flags & bit == 0 {
                self.frt_ready[i] = u64::MAX;
            } else if self.frt_ready[i] == u64::MAX {
                self.frt_ready[i] = self.clock.saturating_add(2);
            }
        }
    }
    pub(crate) fn irq(&self, external: u8) -> (u8, u8) {
        self.irq_at(external, self.clock)
    }
    pub(crate) fn irq_at(&self, external: u8, clock: u64) -> (u8, u8) {
        let mut best = (external, 64 + external / 2);
        let mut accept = |level: u16, vector: u16| {
            let level = (level & 15) as u8;
            if level > best.0 {
                best = (level, (vector & 127) as u8);
            }
        };
        if self.divu.control & 3 == 3 {
            accept(self.ipr[0] >> 12, self.divu.vector as u16);
        }
        if let Some(vector) = self.dma.irq() {
            accept(self.ipr[0] >> 8, u16::from(vector));
        }
        if self.wdt.control & 0xc0 == 0x80 {
            accept(self.ipr[0] >> 4, self.vectors[4] >> 8);
        }
        if let Some(i) = self.serial.irq() {
            let vector = self.vectors[i / 2] >> if i % 2 == 0 { 8 } else { 0 };
            accept(self.ipr[1] >> 12, vector);
        }
        let mut flags = self.frt_requests();
        for (i, bit) in [8, 4, 2, 128].into_iter().enumerate() {
            if clock < self.frt_ready[i] {
                flags &= !bit;
            }
        }
        if flags & 0x80 != 0 {
            accept(self.ipr[1] >> 8, self.vectors[2] >> 8);
        }
        if flags & 0x0c != 0 {
            accept(self.ipr[1] >> 8, self.vectors[2]);
        }
        if flags & 2 != 0 {
            accept(self.ipr[1] >> 8, self.vectors[3] >> 8);
        }
        best
    }
    pub(crate) fn access(
        &mut self,
        address: u32,
        size: Size,
        write: bool,
        value: u32,
        floor: bool,
        partial: [u32; 2],
    ) -> Option<u32> {
        if (0xffff_ff80..=0xffff_ffb0).contains(&address)
            || (0xffff_fe71..=0xffff_fe72).contains(&address)
        {
            self.dma
                .synchronize(self.clock.saturating_mul(u64::from(SH2_TICKS)));
        }
        if let Some(v) = self.dma.access(address, write, value) {
            return Some(v);
        }
        let offset = address.wrapping_sub(0xffff_fe00);
        let data = match offset {
            0..=5 => u32::from(self.serial.access(offset as usize, write, value as u8)),
            0x140..=0x178 => return self.ubc.access(offset - 0x100, size, write, value),
            0x10..=0x19 => u32::from(self.frt.access(offset - 0x10, write, value as u8)),
            0x80..=0x83 => self.wdt.access(offset, write, value),
            0x91 => {
                if write {
                    self.standby = value as u8 & 0x9f;
                    if self.standby & 1 != 0 {
                        self.serial = crate::serial::Sci::POWER;
                    }
                    if self.standby & 2 != 0 {
                        self.frt = Frt::POWER;
                    }
                }
                u32::from(self.standby)
            }
            // DVCR and VCRDIV (also in the U-0536 mirror). Word writes
            // to their reserved upper half must not touch the live bits.
            0x108..=0x10f | 0x128..=0x12f if size == Size::Word => {
                if offset & 2 == 0 {
                    0
                } else {
                    self.divu
                        .access(offset & 0x1c, write, value, floor, partial)
                }
            }
            0x100..=0x13c if offset.trailing_zeros() >= 2 => {
                self.divu
                    .access(offset - 0x100, write, value, floor, partial)
            }
            0x60..=0x69 | 0xe0..=0xe5 => {
                let reg = match offset & !1 {
                    0xe2 => &mut self.ipr[0],
                    0x60 => &mut self.ipr[1],
                    0xe0 => &mut self.icr,
                    0xe4 => &mut self.vectors[4],
                    _ => &mut self.vectors[((offset - 0x62) / 2) as usize],
                };
                if size == Size::Byte {
                    let mut bytes = reg.to_be_bytes();
                    let lane = (offset & 1) as usize;
                    if write {
                        bytes[lane] = value as u8;
                        *reg = u16::from_be_bytes(bytes);
                    }
                    u32::from(bytes[lane])
                } else {
                    if write {
                        *reg = value as u16;
                    }
                    u32::from(*reg)
                }
            }
            0x1e0..=0x1fa => {
                let reg = &mut self.bsc[((offset - 0x1e0) / 4) as usize];
                if write && offset.trailing_zeros() >= 2 && value >> 16 == 0xa55a {
                    *reg = value as u16;
                }
                u32::from(*reg)
            }
            _ => return None,
        };
        if write {
            self.sync_frt_requests();
        }
        Some(data)
    }
}

impl PeripheralState {
    #[inline]
    pub(crate) fn play_interrupts_enabled(&self) -> bool {
        self.ipr != [0; 2]
    }

    /// Whether no source above `mask` can request an interrupt before the next
    /// access to a register or the next DMA transfer.
    ///
    /// Time alone raises only the flags of the two timers. The DMAC and the
    /// serial port of a board without a serial link change with an access.
    #[inline]
    pub(crate) fn play_interrupts_quiet(&self, mask: u8) -> bool {
        let frt = (self.ipr[1] >> 8) as u8 & 15;
        let wdt = (self.ipr[0] >> 4) as u8 & 15;
        (frt <= mask || self.frt.tier & 0x8e == 0)
            && (wdt <= mask || self.wdt.control & 0x60 != 0x20)
            && self.play_irq(mask, 0).is_none()
    }

    /// A charged step, equal to as many one-clock steps.
    #[inline]
    pub(crate) fn play_step(&mut self, clocks: u16) {
        self.clock += u64::from(clocks);
        self.frt.play_step(clocks);
        if self.wdt.control & 0x60 == 0x20 {
            self.wdt.advance(u64::from(clocks));
        }
    }

    #[inline]
    pub(crate) fn play_irq(&self, mask: u8, start: u8) -> Option<(u8, u8, u8)> {
        let flags = self.frt.status & self.frt.tier & 0x8e;
        let frt = (self.ipr[1] >> 8) as u8 & 15;
        if start == 0 && flags != 0 && frt > mask {
            let vector = if flags & 0x80 != 0 {
                self.vectors[2] >> 8
            } else if flags & 0x0c != 0 {
                self.vectors[2]
            } else {
                self.vectors[3] >> 8
            };
            return Some((frt, vector as u8 & 127, 1));
        }
        let dma = (self.ipr[0] >> 8) as u8 & 15;
        if start <= 1
            && dma > mask
            && let Some(v) = self.dma.irq()
        {
            return Some((dma, v & 127, 2));
        }
        let wdt = (self.ipr[0] >> 4) as u8 & 15;
        if start <= 2 && wdt > mask && self.wdt.control & 0xc0 == 0x80 {
            return Some((wdt, (self.vectors[4] >> 8) as u8 & 127, 3));
        }
        let sci = (self.ipr[1] >> 12) as u8;
        if start <= 3
            && sci > mask
            && let Some(i @ (1 | 2)) = self.serial.irq()
        {
            return Some((
                sci,
                (self.vectors[i / 2] >> if i == 2 { 8 } else { 0 }) as u8 & 127,
                4,
            ));
        }
        None
    }

    pub(crate) fn play_access(&mut self, address: u32, size: Size, write: bool, value: u32) -> u32 {
        let frt = &mut self.frt;
        let sel = usize::from((frt.output >> 4) & 1);
        let reg = match address {
            0xffff_fe12..=0xffff_fe13 => Some(&mut frt.count),
            0xffff_fe14..=0xffff_fe15 => Some(&mut frt.compare[sel]),
            _ => None,
        };
        if let Some(reg) = reg {
            let shift = if address & 1 == 0 { 8 } else { 0 };
            if write {
                *reg = (*reg & !(255 << shift)) | ((value as u16 & 255) << shift);
            }
            return u32::from(*reg >> shift & 255);
        }
        if address == 0xffff_fe11 && write {
            frt.seen = 0xff;
        }
        let data = self
            .access(address, size, write, value, false, [0; 2])
            .unwrap_or(0);
        if write && address == 0xffff_fe04 {
            self.serial.finish_unwired();
        }
        if write && self.divu.remaining != 0 {
            self.divu.advance(39);
        }
        data
    }
}

#[cfg(test)]
mod tests {
    use super::{Frt, PeripheralState};

    #[test]
    fn coincident_compares_and_overflow_set_all_flags_on_the_wrap() {
        for clear_on_a in [0, 1] {
            for (ticks, count, flags) in [
                (0, u16::MAX - 1, 0),
                (1, u16::MAX, 0),
                (2, 0, 0x0e),
                (3, 1, 0x0e),
                (0x1_0003, 1, 0x0e),
            ] {
                let mut timer = Frt {
                    count: u16::MAX - 1,
                    status: 0x80 | clear_on_a,
                    ..Frt::POWER
                };
                timer.increment(ticks);
                assert_eq!(timer.count, count);
                assert_eq!(timer.status, 0x80 | clear_on_a | flags);
            }
        }
    }

    #[test]
    fn separate_compare_edges_keep_their_own_flags_and_clear_point() {
        for (compare, flags, count) in [
            ([0, u16::MAX], 8, 0),
            ([u16::MAX, 0], 4, 1),
            ([0, 1], 8, 0),
            ([1, 0], 4, 1),
        ] {
            let mut timer = Frt {
                compare,
                status: 1,
                ..Frt::POWER
            };
            timer.increment(1);
            assert_eq!(timer.count, count);
            assert_eq!(timer.status, flags | 1);
        }
    }

    #[test]
    fn boundary_clock_checks_each_clocked_source() {
        let power = PeripheralState::POWER;
        assert!(power.boundary_frt_only());
        let mut state = power;
        state.frt.tier |= 8;
        state.ipr[1] = 0x0100;
        assert!(!state.boundary_frt_only());
        state.frt.control = 3;
        assert!(state.boundary_frt_only());
        state.frt.control = 0;
        // Each interrupt enable bit counts on its own, overflow included.
        state.frt.tier = 2;
        assert!(!state.boundary_frt_only());
        state.standby = 2;
        assert!(state.boundary_frt_only());
        state = power;
        state.wdt.control |= 32;
        assert!(!state.boundary_frt_only());
        state = power;
        state.wdt.pulse = 2;
        assert!(!state.boundary_frt_only());
        state = power;
        state.wdt.reset_clocks = 2;
        assert!(!state.boundary_frt_only());
        state = power;
        state.divu.remaining = 2;
        assert!(!state.boundary_frt_only());
        state.divu.remaining = 1;
        assert!(!state.boundary_frt_only());
        state.standby = 4;
        assert!(state.boundary_frt_only());
        state = power;
        state.access(0xffff_fe02, top_bus::Size::Byte, true, 32, false, [0; 2]);
        state.access(0xffff_fe04, top_bus::Size::Byte, false, 0, false, [0; 2]);
        state.access(0xffff_fe04, top_bus::Size::Byte, true, 0, false, [0; 2]);
        assert!(state.serial.clocking());
        assert!(!state.boundary_frt_only());
        state.standby = 1;
        assert!(state.boundary_frt_only());
    }
}

#[cfg(test)]
mod play_step_tests {
    use super::PeripheralState;

    #[test]
    fn a_step_equals_single_clocks() {
        for select in 0..4 {
            // Interval mode at every rate, stopped, and watchdog mode.
            for wdt in (0x38..=0x3f).chain([0x18, 0x78, 0x7f]) {
                for compare in [0, 1, 5, 0xffff] {
                    for clear in [0, 1] {
                        let mut batch = PeripheralState::POWER;
                        batch.frt.control = select;
                        batch.frt.compare = [compare, 3];
                        batch.frt.status = clear;
                        batch.wdt.control = wdt;
                        batch.wdt.count = 0xfe;
                        let mut single = batch;
                        for step in 0..1000_usize {
                            let count = [9, 1, 5, 200, 8, 3, 12, 97, 2][step % 9];
                            batch.play_step(count);
                            for _ in 0..count {
                                single.play_step(1);
                            }
                            let (mut a, mut b) = (Bytes::default(), Bytes::default());
                            top_state::Pod::put(&batch, &mut a);
                            top_state::Pod::put(&single, &mut b);
                            assert!(a.0 == b.0, "{select} {wdt} {compare} {clear} {step}");
                        }
                    }
                }
            }
        }
    }

    #[derive(Default)]
    struct Bytes(alloc::vec::Vec<u8>);
    impl top_state::Put for Bytes {
        fn put(&mut self, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }
}
