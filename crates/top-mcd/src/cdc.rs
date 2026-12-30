// SPDX-License-Identifier: MPL-2.0
//! LC8951 CDC (S-MCD-CD): indexed registers, decoder, SRAM and gate transfer
//! circuit. The baseline is a single-speed drive with an LC8951 and LC7883;
//! mechanism and board revision stay in machine identity. The gate array
//! owns register addresses, lanes, interrupt masks, memory ownership and
//! arbitration (`crate::gate`); the names here identify transactions at
//! that boundary.
//!
//! # Used in
//!
//! Mega Drive / Genesis with a Mega CD attachment. CDD packets, movement and
//! the CD-DA fader are in `crate::cdd`; disc-image supply is in
//! `top-content` (`crates/top-content/src/disc/stream.rs`).
//!
//! # Overview
//!
//! The Sub CPU selects a register through the CDC mode/address port, then
//! accesses the low data byte. Addresses 1-$F advance the selector once per
//! data access; address 0 stays selected. The decoder corrects Mode 1/XA
//! blocks into a wrapping 16 KiB SRAM and hands bytes to the host through
//! the gate DMA destinations (main/sub word latch, PCM wave RAM, PRG-RAM,
//! Word RAM). Sanyo section numbers are from the *LC8950 Real-Time Error
//! Correction & Host Interface Processor Design Manual* as amended by
//! Appendix E for LC8951; Appendix material for the LC89510 is a different
//! part and is not relied on.
//!
//! # Register / port map
//!
//! The indexed-register table (AR 0-$F), decoder control/status registers
//! (CTRL0/1, STAT0-3) and the gate-destination transfer table below are the
//! register map. A citation heading the table applies to its rows unless a
//! row gives an exception.
//!
//! # Behaviour and quirks
//!
//! ## CDC indexed port
//!
//! The sub CPU selects AR at CDC mode/address, then accesses the **low data byte** at CDC register data. Each completed data access to 1–F advances the selector once, F wrapping to 0 on the baseline. Address 0 stays selected on reads and writes. A read-modify-write instruction has multiple effects and Sega prohibits using it here. Main host data is a separate port. S §§10–11.2, H pp.26–27, **official**. G cdc.c:72–85 models a five-bit selector on CDX and Wondermega M2, B lc8951.c:90–105 defaults to five bits, **single-source** per model assignment. Extended registers require a revision-specific spec. The gate exposes only CA3–CA0 (SDM, `$FF8004`), so a five-bit selector would be visible to software only through its wrap behaviour; U-0210.
//!
//! ```text
//! | AR (hex) | Read | Write / effect |
//! | 0 | COMIN, pop oldest byte of eight-byte command FIFO, FF if empty. Emptying deasserts CMDI. | SBOUT, one status byte toward the host. These chip-level channels serve a different interface from CDD packets. |
//! | 1 | IFSTAT, bit order 7→0: /CMDI, /DTEI, /DECI, one, /DTBSY, /STBSY, /DTEN, /STEN. Zero indicates asserted. | IFCTRL: CMDIEN, DTEIEN, DECIEN, CMDBK, DTWAI, STWAI, DOUTEN, SOUTEN. First three gate the shared active-low interrupt; pending sources survive masking. Zero in bits 4,3,2 respectively enables command break, waiting for pending status before data, waiting for pending data before status. |
//! | 2,3 | DBCL, DBCH, remaining count minus one. End indication replicated in high nibble of DBCH at terminal borrow. | Load bits 7:0 then 11:8 of byte count minus one. High nibble of write to 3 ignored. |
//! | 4,5 | HEAD0,1: BCD minute, second or file, channel | DACL,H: 16-bit transfer source byte address, little-endian register order. |
//! | 6 | HEAD2: BCD frame or submode | DTTRG: any value starts enabled idle data output. Busy retrigger prohibited by chip protocol. |
//! | 7 | HEAD3: mode or coding information | DTACK: any value acknowledges DTEI only. |
//! | 8,9 | PTL,H: current decode block pointer | WAL,H: incoming byte write address. |
//! | A,B | WAL,H | CTRL0, CTRL1 (below). |
//! | C,D | STAT0, STAT1 | PTL,H: choose the block for correction. |
//! | E | STAT2 | Unassigned in baseline register table. Do not infer CTRL2 from the later LC89510 table. |
//! | F | STAT3; acknowledge DECI on read | RESET: any byte performs internal reset. |
//! ```
//!
//! Table evidence: S §§10–11, Appendix E, **official**. The physical wiring of external COMIN/SBOUT handshakes on each Sega board is **unknown** (U-0210). G cdc.c:88–118, 745–879 models empty COMIN, zero controls, idle FF IFSTAT, invalid 80 STAT3, HEAD = 00 00 00 01. Treat the last quartet as a **single-source** reset convenience. S §§11.8–11.12 specifies undefined header and write-address contents, controls clear, decoder disabled (**official**). Reset ends active transmission, cancels requests; SRAM data has no established power-on fill (U-0210). Distinguish internal reset from writing gate destination, which resets the gate's DMA address; Sega warns destination survives non-power-on reset and directs software to reselect it (H pp.26–27, **official**).
//!
//! At gate power-on Sega lists CDC mode/address = 0000, the sub interrupt mask = 0000 and CDD control = 0100 (data/mute selected, HOCK/DTS/DRS clear). The CDC data low byte and host latch have unspecified initial data. Keep the reset value of a gate register distinct from the analog volume or physical head position. H, “Initial values of registers after Power ON”, **official**.
//!
//! ### Decoder controls, storage and status
//!
//! S §§11.8–11.16, 12.5–12.6 and Appendix E pp.104–108, **official**:
//!
//! ```text
//! | Register | Bits from 7 to 0 and their effect |
//! | CTRL0 | DECEN master enable; bit 6 unused on LC8951 (EDC is automatic with WRRQ, QRQ or PRQ); E01RQ enables correction of detected errors; AUTORQ selects form from Mode 2 submode; ERAMRQ enables erasure flag reads; WRRQ writes incoming blocks; QRQ and PRQ enable the respective Reed–Solomon passes. |
//! | CTRL1 | SYIEN inserts periodic block sync; SYDEN accepts input sync; DSCREN descrambles the stream; COWREN permits corrected bytes to be written back; MODRQ selects Mode 1 (0) or Mode 2 (1); FORMRQ selects Form 1 (0) or Form 2 (1) when manual; MBCKRQ inhibits EDAC on raw mode mismatch; SHDREN switches HEAD reads to subheader. |
//! | STAT0 | Bits 7..0: EDC passed, illegal sync, missing sync, long block, short input word, short block, erasure present, uncorrectable block. A successful check describes the decoded block during valid status. |
//! | STAT1 | Bits 7..4 flag erroneous minute, second, frame and mode bytes; 3..0 flag erroneous file, channel, submode and coding bytes respectively. |
//! | STAT2 | Bits 7..4 preview the **next** raw mode: low three raw bits plus a high bit for any raw bit 3..7; an erasure forces the preview to F. Bit 3 is decode mode; bit 2 NOCOR indicates correction inhibited, e.g. Form 2, illegal sync or failed mode check; 1..0 preview next submode byte's erasure and form bit. NOCOR has no useful interpretation with both correction passes disabled. |
//! | STAT3 | Bit 7 /VALST is low in the valid window; bit 6 WLONG is an input word-clock length indication; bit 5 CBLK means a correction occurred. Read clears the interrupt request. /VALST itself times out at internal sync independently of that read. |
//! ```
//!
//! With DECEN clear, stop decoder IRQ production. With DECEN set, WRRQ and both correction requests clear, monitor the incoming header with no RAM write or EDAC. With only WRRQ set, capture and check the block. Combining WRRQ and P/Q requests enables streaming correction. Clearing WRRQ while keeping P/Q enabled repeats correction on the block selected by PT; PT holds. Select either pass independently. Use the valid interval for switching to repeat mode. The monitor header is raw; streaming headers can reflect correction. During startup or a switch from disabled, the input/write/correction pipeline must fill before software can rely on all fields (S §§12.5–12.6 and Appendix E, **official**). Appendix E p.107 (LC8951 decoder-mode table) gives explicit counts under the table: after a transition out of WRRQ=0 or DECEN=0, ignore the first block, and for the second listed transition ignore the first two blocks. The desk OCR is damaged at exactly the words naming the transitions, so the pairing of “one” and “two” with the target modes is **official but not legible**. Treat it as a minimum discard and do not model it as the full answer. First reliable field per transition on the console is U-0210.
//!
//! The playable profile publishes monitor status before the next block sync,
//! using the nominal 2750 µs validity window. This leaves time to arm
//! WRRQ before the following header. Capture-only status describes the
//! block just written. In streaming P/Q mode, it captures the incoming
//! block while completing the preceding full block from CDC RAM. The valid
//! HEAD, PT and decoder result all describe that preceding block. STAT2 bits
//! 7..4 and bit 0 preview the incoming block's raw mode and submode form bit.
//! At publication, STAT2 bit 2 (NOCOR) is recomputed from the preceding block's
//! form and mode mismatch. No corrected-block result is published until a
//! complete capture is available. The buffering and pointer
//! meanings follow S §§11.8–11.16, 12.5–12.6 and Appendix E (**official**).
//! The one-block lag and startup choice are **single-source guest evidence**
//! from the USA Rev B BIOS trace
//! with a Mode 1 boot disc. Exact block and interrupt phase for each silicon
//! and control transition remain U-0210.
//!
//! Clearing DECEN releases a pending /DECI immediately: K `test_cdc.c:274–278` expects IFSTAT DECI to read inactive right after CTRL0 is written with DECEN clear, and `test_cdc_new.c:1270–1274` checks the same after turning the decoder off (**single-source**, author's expectations).
//!
//! The 16 KiB SRAM is a wrapping byte array, independent of PRG/Word RAM. Physical address is the low 14 bits of a byte pointer. Retain 16-bit register state. WA advances as bytes arrive when writing is enabled. Software must stop writing before relying on WA readback. PT identifies the minute byte at raw offset 12. In the playable profile, the block-end report sets PT to the reported capture's SRAM start plus 12. It uses the block just written in capture-only mode and the preceding capture in streaming P/Q mode, as described above. In a continuous stream the interval from PT to PT+2351 contains bytes 12..2351 of the reported sector then sync bytes 0..11 **of the following sector**. Seven whole blocks would require 16464 bytes. If the consumer falls behind, data is overwritten without FIFO backpressure. For ordinary Mode 1 payload transfer start DAC at PT+4, for XA at PT+12. S §§11.8–11.10, **official** for register and pointer meanings. Installed capacity G cdc.c:514–571 and A cdc.cpp:29–41, **consensus**. PT and WA are separately programmable. Do not derive the live WA from PT at CPU read time. Software must clear DECEN or WRRQ before writing WA, and WA readback is meaningful only after one of them is cleared (S §11.10, **official**).
//!
//! The four header bytes occupy raw offsets 12..15; duplicated XA subheaders occupy 16..19 and 20..23. Select the first copy independently per byte unless its erasure flag is set, then select the second. If both are flagged select the second and flag the corresponding STAT1 bit. Distinct values alone do not identify a flagged copy. Mode 1 has 2048 user bytes, 4 EDC, 8 reserved and 276 parity after the header. XA Form 1 has 2048 payload, 4 EDC and 276 parity after its two subheaders. Form 2 has 2324 payload and four trailing bytes, without P/Q ECC. Plain Mode 2 can have 2336 bytes without XA structure. Distinguish sector format, programmed decoder mode and physical error indications. S figs.1–3,7–8, Appendix E; E recording format, **official**.
//!
//!
//! ## Host transfers and interrupts
//!
//! Program the gate destination first, then the destination address for DMA, DAC and DBC. Set DOUTEN and write DTTRG. For N bytes, 1 ≤ N ≤ 4096, load N−1. DBC counts bytes passed to the host: one decrement per byte handed over. DAC is a different counter. It advances as the chip loads bytes into its internal two-byte transfer FIFO. Loading and host transfer are asynchronous, so DAC can run up to the FIFO depth ahead of the bytes the host has taken, and its increment count need not match the host reads (S §§11.4–11.5, **official**). DAC is write-only (R4/R5 read as HEAD0/1), so the lead is visible only through which bytes a later transfer delivers when DAC is not reloaded; U-0211. Borrow ends CDC transfer and asserts /DTEI; idle data handshake returns high. Clearing DOUTEN terminates data output. Acknowledge prior DTEI with DTACK before waiting for another falling edge. Distinguish final byte leaving CDC, final word staged by gate, and CPU consumption. S §§11.3–11.7, 12.2, H pp.26–27, **official**.
//!
//! ```text
//! | Gate destination | Observable contract |
//! | 0,1,6 | Sega designates these settings unusable. No defined memory destination. |
//! | 2 main / 3 sub | Assemble two consecutive bytes, high then low, into host data. UBR describes the first byte; DSR advertises a complete word. Reading on the selected CPU consumes it and permits refill. The other CPU can see the latch without consuming it (G cdc.c:885–891 only, **single-source**, not stated in H). DMA destination address holds. With the last word staged EDT and DSR are both 1; its read clears DSR and leaves EDT set. For main, destination/status high byte progresses 02 → 42 → C2 → 82. For sub replace low digit with 3. |
//! | 4 PCM | Gate address register in units of eight bus bytes: initial wave offset = (register × 4) modulo 4096 in selected PCM bank. One wave byte consumes two bus address positions. Nine-byte transfer at register 1 writes exactly nine bytes starting at wave offset 4. |
//! | 5 PRG | Initial byte address = register × 8 modulo 512 KiB. Writes complete words. 2349 and 2351 requested bytes update 2348 and 2350 RAM bytes respectively in K's sentinel tests. Main bus ownership can suspend transfer. |
//! | 7 Word RAM | Initial address = register × 8 modulo 256 KiB in 2M mode or 128 KiB in the sub-owned 1M bank. Word width and odd-length results as for PRG. In 2M mode the main owner blocks DMA. Re-evaluate ownership on handoff. |
//! ```
//!
//! H pp.26–27, **official** for routing and word staging; K `test_cdc_new.c:411–565,566–772,788–970`, **single-source** for exact test expectations; G cdc.c:250–380 and scd.c:117–150, **single-source** for ownership waits. DMA address readback advances in eight-bus-byte units. Programmed destination selects/resets the gate transfer circuit; host reads do not advance that register. K `test_cdc_new.c:700–772`, H p.27. Mid-transfer ownership and unaligned residual address bits need U-0211.
//!
//! The playable profile uses DAC as a byte address for all destinations.
//! The RAM gate pairs consecutive source bytes and writes complete destination
//! words. It preserves DAC bit 0. S §§11.4–11.5 describes the byte-addressed
//! FIFO (**official**). In Tower's
//! Adventures of Batman & Robin trace,
//! the boot software programmed an odd DAC for a Mode 1 payload. Rounding
//! the source down prepended the raw header's mode byte and shifted the
//! directory entries (**single-source guest evidence**). G cdc.c:250–380
//! rounds its RAM source down (**single-source**). Odd-source timing on
//! physical hardware remains open under U-0211.
//!
//! The CDC combines enabled pending sources onto one active-low line. A second source becoming active while the first holds it low does not create a second falling edge. The IFCTRL enables mask only the line: masking does not clear the IFSTAT request, and setting an enable bit while its source is already pending drives /INT low **immediately** (S §11.3.2, **official**). That is a falling edge the gate can capture if its IRQ5 mask is already set. Model the enable write as a line change at the write's effect time. Read STAT3 to release DECI, write DTACK to release DTEI. Poll IFSTAT to distinguish them. Gate interrupt 5 delivers the CDC event, level 4 reports CDD reception and level 6 subcode reception. Each has a separate gate enable. Interrupt acknowledge at the sub CPU and acknowledgment at the CDC are separate effects. S §11.3, H interrupt mask and CDD registers pp.30–33, **official**; G cdc.c:286–315,482–513 **single-source** for falling-edge capture only while the gate mask is set.
//!
//! ```text
//! | Timing evidence | Interval and limits |
//! | S Appendix E p.108, **official** | Approximate uninterrupted /DECI active width: 2750 µs in monitor mode; 1800 µs with any write/correction request for Mode 1 or Mode 2 Form 1; 1500 µs for Mode 2 Form 2. Distinguish pulse width from sector period and from time to first valid data. |
//! | K test_cdc_new.c:1236–1266, **single-source** | FLAGS 40/41 expect 49±1 low polls and 72±1 high polls in that exact program. These are loop counts. G cdc.c:482–493 fits a 267000 CD-clock window (~5340 µs at nominal 50 MHz); its fixed width disagrees with the chip table. Actual board/mode/clock dependency is U-0210. |
//! | K test_cdc.c:326–387, **single-source** | 2048 bytes, trigger to observed IRQ5: expected main-side loop counts 158 (Word), 194 (PRG), 717 (PCM), with absolute error strictly below 10. They include software overhead. |
//! | G cdc.c:66–69,388–471; B lc8951.c:90–111, **single-source** each | G uses a minimum 16 CD oscillator cycles per byte (320 ns at nominal 50 MHz). B starts at 24 and supports changing the multiple. Neither supplies a board-independent refill or bus grant schedule. K's counts constrain destination-dependent total latency; first-byte, UBR→DSR and contested access delays remain U-0211. |
//! ```
//!
//!
//! **Bus captures (hw-measured).** In the published traces, measure the horizontal distance between adjacent like edges on `CDC_HRD` and divide by one full `S68K_CLK` period in the same image. In the Word RAM capture, recurring byte strobes are 4 sub clocks apart (about 199/49.8 pixels), with longer gaps. PRG shows repeated intervals of 4 and 7 sub clocks (~199 and ~348 pixels). PCM has a sustained run of 20 sub clocks (~995 pixels); the sub-host burst shows 4 (~208/52 pixels). At nominal 12.5 MHz those intervals are 320, 560 and 1600 ns. These traces measure the CDC side of the gate; each byte strobe need not coincide with a RAM write or a CPU read. Use the individual traces to compare startup, stalls and burst shape. Logic captures, `dma_wordram.jpg`, `dma_prgram.jpg`, `dma_pcm.jpg`, `dma_sub_read.jpg` <https://github.com/MiSTer-devel/MegaCD_MiSTer/tree/a3a3da81d04b22533def34f26eb9d748be9d2d0c/docs/mcd%20logs>
//!
//!
//! # Known unknowns
//!
//! - U-0210 — CDC pipeline and reset by silicon revision: first valid HEAD/PT/STAT, /DECI width, reset retention, PT-write trigger, external COMIN/SBOUT wiring, extended (five-bit) selector decode.
//! - U-0211 — byte handshake and DMA arbitration: startup/terminal strobes, UBR/DSR visibility, odd-source effects, residual destination bits, refresh/ownership stalls.
//! - U-0019 — CDD packet timing that gates decoder publication; U-0025/U-0121 oscillator and relative phase for the scheduling notes.
//!
//! # References
//!
//! 1. **S** — Sanyo LC8950 manual as amended by Appendix E for LC8951, §§10-12.6, Appendix E pp. 104-108; `official` where the notes say so.
//! 2. **H** — Sega Mega-CD Hardware Manual v1.0, pp. 26-27 and register chapter; **F** — Sanyo LC7883, serial-control mode and attenuation table; **SDM** — Sega Mega-CD Software Development Manual, register chapter; **MM** — Mega-CD Maintenance Manual (export rev. A), CD-board/host interface; **TB** — Sega-CD Technical Bulletins.
//! 3. **G** — [Genesis Plus GX `core/cd_hw`](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0/core/cd_hw) at `2499cd3e3d`; **B** — `BlastEm` at `1935a96634f8`; **A** — [ares `ares/md/mcd`](https://github.com/ares-emulator/ares/tree/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/mcd) at `1875ec6ec4`.
//! 4. **K** — [mcd-verificator](https://github.com/krikzz/MEGA-PRO/tree/20c883bc043da2cfed0a5c3a1c93275140283504/mcd-verificator/src) at `20c883bc`; `single-source` author expectations, not fresh console runs.
//! 5. **E** — [ECMA-130, second edition](https://ecma-international.org/publications-and-standards/standards/ecma-130/), recording format and error coding; `official` for sector formats.
//! 6. CDC bus captures (Word RAM, PRG-RAM, PCM, sub read) in the `MegaCD_MiSTer` logic-analyser archive at `a3a3da81` (URL in the notes); `hw-measured` for those traces.
use super::gate::{Port, Unknown, merge};
use top_bus::{CycleReq, telemetry};
use top_disc::cdrom::{correct, edc};
use top_state::{MemBlock, pod_struct};

const fn status_edges(us: u64) -> u64 {
    (16_934_400 * us).div_ceil(1_000_000)
}

const MONITOR_VALID_US: u16 = 2750;
// End the monitor validity interval near the next normalized block sync.
pub const MONITOR_REPORT_BYTE: usize =
    2352 - (2352 * 75 * MONITOR_VALID_US as usize).div_ceil(1_000_000);

#[derive(Clone, Copy)]
pub struct Cdc {
    ar: u8,
    dest: u8,
    addr: u32,
    dac: u16,
    dbc: u16,
    wa: u16,
    pt: u16,
    ctrl: [u8; 2],
    interface: u8,
    pending: u8,
    head: [u8; 4],
    subhead: [u8; 4],
    status: [u8; 4],
    first: Option<u8>,
    host: u16,
    ready: bool,
    end: bool,
    pub next: Option<u64>,
    pub valid_until: Option<u64>,
    staged: Option<u16>,
    pub grant: Option<u64>,
    fifo: [u8; 2],
    buffered: u8,
    capture_start: Option<u16>,
    captured: Option<u16>,
}
pod_struct!(Cdc {1=>ar:u8=>0..16,2=>dest:u8=>0..8,3=>addr:u32,4=>dac:u16,5=>dbc:u16,
    6=>wa:u16,7=>pt:u16,8=>ctrl:[u8;2],9=>interface:u8,10=>pending:u8,11=>head:[u8;4],
    12=>subhead:[u8;4],13=>status:[u8;4],14=>first:Option<u8>,15=>host:u16,16=>ready:bool,
    17=>end:bool,18=>next:Option<u64>,19=>valid_until:Option<u64>,20=>staged:Option<u16>,21=>grant:Option<u64>,22=>fifo:[u8;2],23=>buffered:u8=>0..3,
    24=>capture_start:Option<u16>,25=>captured:Option<u16>});

/// Register and FIFO state a debugger compares around one operation. Reading
/// it has no side effect, unlike the indexed port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct View {
    pub selected: u8,
    pub destination: u8,
    pub output_enabled: bool,
    /// The ring address of the next FIFO input.
    pub dac: u16,
    /// Bytes still owed, less one.
    pub dbc: u16,
    /// The ring address of the next decoder store.
    pub wa: u16,
    /// The header of the last finished block.
    pub pt: u16,
    pub control: [u8; 2],
    pub header: [u8; 4],
    pub subheader: [u8; 4],
    pub status: [u8; 4],
    /// FIFO bytes fetched ahead of the output.
    pub buffered: u8,
    /// A host word waits for the selected CPU.
    pub ready: bool,
    /// A byte or word waits for its gate DMA slot.
    pub staged: bool,
    /// Drive edge that ends the valid window of the last finished block.
    pub valid_until: Option<u64>,
}

pub enum Beat {
    Pcm(usize, u8),
    Prg(usize, u16),
    Word(usize, u16),
}

impl Cdc {
    pub fn power() -> Self {
        Self {
            status: [0, 0, 0, 128],
            head: [0, 0, 0, 1],
            ar: 0,
            dest: 0,
            addr: 0,
            dac: 0,
            dbc: 0,
            wa: 0,
            pt: 0,
            ctrl: [0; 2],
            interface: 0,
            pending: 0,
            subhead: [0; 4],
            first: None,
            host: 0,
            ready: false,
            end: false,
            next: None,
            valid_until: None,
            staged: None,
            grant: None,
            fifo: [0; 2],
            buffered: 0,
            capture_start: None,
            captured: None,
        }
    }
    /// Gate-array RES0 also resets the mode and host/DMA readback (§4.1).
    pub fn peripheral_reset(&mut self) {
        *self = Self::power();
        self.host = 0xffff;
        self.addr = 0x7fff8;
    }

    pub fn valid(&self, next_sub: u64) -> bool {
        let future_edge = |e: u64| e >= next_sub && e % 4 == 0;
        self.ar < 16
            && self.dest < 8
            && self.addr <= 0x7ffff
            && self.staged.is_some() == self.grant.is_some()
            && self
                .grant
                .is_none_or(|e| future_edge(e) && matches!(self.dest, 4 | 5 | 7))
            && self.next.is_none_or(|e| {
                future_edge(e) && !self.end && !self.ready && matches!(self.dest, 2..=5 | 7)
            })
            && (!self.ready || matches!(self.dest, 2 | 3))
            && (self.dbc <= 0xfff || self.dbc == 0xffff)
            && self.pending & !0x60 == 0
            && self.buffered <= 2
            && (self.capture_start.is_none() || self.writing())
            && (self.captured.is_none() || self.decoding())
    }
    /// The debugger's side-effect-free sample.
    pub const fn view(&self) -> View {
        View {
            selected: self.ar,
            destination: self.dest,
            output_enabled: self.interface & 2 != 0,
            dac: self.dac,
            dbc: self.dbc,
            wa: self.wa,
            pt: self.pt,
            control: self.ctrl,
            header: self.head,
            subheader: self.subhead,
            status: self.status,
            buffered: self.buffered,
            ready: self.ready,
            staged: self.staged.is_some(),
            valid_until: self.valid_until,
        }
    }
    pub const fn irq(&self) -> bool {
        self.interface & self.pending & 0xe0 != 0
    }
    pub const fn destination(&self) -> u8 {
        self.dest
    }
    pub const fn decoding(&self) -> bool {
        self.ctrl[0] & 128 != 0
    }
    pub const fn writing(&self) -> bool {
        self.ctrl[0] & 0x84 == 0x84
    }
    /// Earliest CD oscillator edge at which an active DMA transfer can raise DTEI (IRQ5).
    pub fn dtei_irq_edge(&self) -> Option<u64> {
        if self.interface & 64 == 0 || self.end || self.ready {
            return None;
        }
        let next = self.next?;
        next.checked_add(u64::from(self.dbc).saturating_mul(self.period()))
    }
    const fn correcting_stream(&self) -> bool {
        self.writing() && self.ctrl[0] & 3 != 0
    }

    fn period(&self) -> u64 {
        if self.dest == 4 { 80 } else { 16 }
    }

    pub fn register(
        &mut self,
        port: Port,
        offset: u32,
        req: &CycleReq,
        edge: u64,
        strict: bool,
    ) -> Result<u16, Unknown> {
        let write = req.kind.is_write();
        let (upper, lower) = req.strobes();
        let value = req.data.to_be_bytes()[3];
        let mode = u16::from_be_bytes([
            (u8::from(self.end) << 7) | (u8::from(self.ready) << 6) | self.dest,
            if port == Port::Sub { self.ar } else { 0 },
        ]);
        match offset {
            4 => {
                if write && port == Port::Sub {
                    let [hi, lo] = merge(mode, req).to_be_bytes();
                    if upper {
                        if (self.next.is_some() || self.grant.is_some()) && strict {
                            return Err(Unknown::CdcDma);
                        }
                        self.dest = hi & 7;
                        self.addr = 0;
                        self.ready = false;
                        self.end = false;
                        self.next = None;
                        self.first = None;
                        self.staged = None;
                        self.grant = None;
                        self.buffered = 0;
                    }
                    if lower {
                        self.ar = lo & 15;
                    }
                }
                Ok(mode)
            }
            6 if port == Port::Sub => {
                if !lower {
                    return Ok(0);
                }
                let v = if write {
                    self.write(value, edge, strict)?;
                    0
                } else {
                    self.read(strict)?
                };
                if self.ar != 0 {
                    self.ar = (self.ar + 1) & 15;
                }
                Ok(u16::from(v))
            }
            8 => {
                if !write && self.ready && self.dest == if port == Port::Sub { 3 } else { 2 } {
                    self.ready = false;
                    if !self.end {
                        self.next = edge
                            .checked_next_multiple_of(4)
                            .and_then(|e| e.checked_add(self.period()));
                    }
                }
                Ok(self.host)
            }
            10 if port == Port::Sub => {
                let reg = ((self.addr >> 3) & 0xffff) as u16;
                if write {
                    self.addr = u32::from(merge(reg, req)) * 8;
                }
                Ok(reg)
            }
            _ => Err(Unknown::Reserved),
        }
    }
    fn read(&mut self, strict: bool) -> Result<u8, Unknown> {
        Ok(match self.ar {
            0 => {
                if strict {
                    return Err(Unknown::CdcDecode);
                }
                255
            }
            1 => {
                !(self.pending
                    | if self.next.is_some() || self.ready && !self.end {
                        0x0a
                    } else {
                        0
                    })
            }
            2 => self.dbc.to_le_bytes()[0],
            3 => (self.dbc >> 8) as u8,
            4..=7 => {
                (if self.ctrl[1] & 1 != 0 {
                    self.subhead
                } else {
                    self.head
                })[usize::from(self.ar - 4)]
            }
            8 => self.pt.to_le_bytes()[0],
            9 => (self.pt >> 8) as u8,
            10 => self.wa.to_le_bytes()[0],
            11 => (self.wa >> 8) as u8,
            15 => {
                self.pending &= !32;
                self.status[3]
            }
            ar => self.status[usize::from(ar - 12)],
        })
    }
    fn write(&mut self, v: u8, edge: u64, strict: bool) -> Result<(), Unknown> {
        fn byte(old: u16, high: bool, v: u8) -> u16 {
            let mut b = old.to_le_bytes();
            b[usize::from(high)] = v;
            u16::from_le_bytes(b)
        }
        match self.ar {
            0 | 14 => return Err(Unknown::CdcDecode),
            1 => {
                self.interface = v;
                if v & 2 == 0 {
                    self.next = None;
                    self.first = None;
                    self.staged = None;
                    self.grant = None;
                    self.buffered = 0;
                    self.ready = false;
                }
            }
            2 | 3 => self.dbc = byte(self.dbc, self.ar == 3, v) & 4095,
            4 | 5 => self.dac = byte(self.dac, self.ar == 5, v),
            6 if self.interface & 2 != 0 => {
                if strict || !matches!(self.dest, 2..=5 | 7) || self.next.is_some() || self.ready {
                    return Err(Unknown::CdcDma);
                }
                // DAC is a byte address. The gate pairs the bytes for RAM
                // writes without changing the source (CD-drive, Host transfers).
                self.end = false;
                self.first = None;
                self.buffered = 0;
                self.next = edge
                    .checked_next_multiple_of(4)
                    .and_then(|e| e.checked_add(self.period()));
            }
            6 => {}
            7 => self.pending &= !64,
            8 | 9 => {
                if self.ctrl[0] & 0x84 == 0x84 {
                    return Err(Unknown::CdcDecode);
                }
                self.wa = byte(self.wa, self.ar == 9, v);
            }
            10 => {
                if v & 8 != 0
                    || v & 3 != 0 && v & 4 == 0
                    || strict && v & 128 != 0 && !self.decoding()
                {
                    return Err(Unknown::CdcDecode);
                }
                self.ctrl[0] = v;
                if !self.writing() {
                    self.capture_start = None;
                }
                if !self.decoding() {
                    self.captured = None;
                    self.pending &= !32;
                    self.valid_until = None;
                    self.status[3] = 128;
                }
            }
            11 => self.ctrl[1] = v,
            12 | 13 => self.pt = byte(self.pt, self.ar == 13, v),
            15 => {
                let (dest, addr) = (self.dest, self.addr);
                *self = Self::power();
                self.dest = dest;
                self.addr = addr;
            }
            _ => unreachable!(),
        }
        Ok(())
    }
    pub fn check_mode(&self, index: usize, mode: u8) -> Result<(), Unknown> {
        if self.decoding() && matches!(index, 15 | 2351) && mode != 1 && self.ctrl[0] & 3 != 0 {
            return Err(Unknown::CdcDecode);
        }
        Ok(())
    }
    pub fn incoming(&mut self, index: usize, raw: &[u8; 2352], ram: &mut MemBlock, edge: u64) {
        if !self.decoding() {
            return;
        }
        if index == 0 {
            self.capture_start = self.writing().then_some(self.wa);
        }
        if self.writing() {
            assert!(ram.set(usize::from(self.wa & 0x3fff), raw[index]));
            self.wa = self.wa.wrapping_add(1);
        }
        match index {
            12..=15 => {
                if !self.correcting_stream() {
                    self.head[index - 12] = raw[index];
                }
                if index == 15 {
                    self.status[2] =
                        (self.status[2] & 15) | ((raw[15] & 7) << 4) | (u8::from(raw[15] > 7) << 7);
                }
            }
            16..=19 => {
                if !self.correcting_stream() {
                    self.subhead[index - 16] = raw[index];
                }
                if index == 18 {
                    self.status[2] = (self.status[2] & !1) | ((raw[18] >> 5) & 1);
                }
            }
            MONITOR_REPORT_BYTE if !self.writing() => {
                self.captured = None;
                let (form2, mismatch) = self.block_format(raw);
                self.publish_status(form2, mismatch, false, edge);
            }
            2351 if self.writing() => self.finish_block(raw, ram, edge),
            _ => {}
        }
    }

    fn finish_block(&mut self, incoming: &[u8; 2352], ram: &mut MemBlock, edge: u64) {
        let captured = self.capture_start.take();
        let previous = core::mem::replace(&mut self.captured, captured);
        let correcting = self.correcting_stream();
        // CD-drive spec, "Decoder controls, storage and status". EDAC
        // consumes the preceding captured block while input writes the next.
        let Some(start) = (if correcting { previous } else { captured }) else {
            return;
        };
        let mut stored = [0; 2352];
        let raw = if correcting {
            for (offset, byte) in stored.iter_mut().enumerate() {
                *byte = ram.bytes()[(usize::from(start) + offset) & 0x3fff];
            }
            &stored
        } else {
            incoming
        };
        let (form2, mismatch) = self.block_format(raw);
        let (block, passed, corrected) = self.decode_block(raw, ram, start, form2, mismatch);
        self.pt = start.wrapping_add(12);
        if correcting {
            self.head.copy_from_slice(&block[12..16]);
            self.subhead.copy_from_slice(&block[16..20]);
        }
        self.status[0] = (u8::from(passed) << 7) | u8::from(!passed && self.ctrl[0] & 3 != 0);
        self.publish_status(form2, mismatch, corrected, edge);
    }

    fn block_format(&self, raw: &[u8; 2352]) -> (bool, bool) {
        let mode2 = raw[15] == 2;
        let form2 = mode2
            && (if self.ctrl[0] & 16 != 0 {
                raw[18] & 32 != 0
            } else {
                self.ctrl[1] & 4 != 0
            });
        let mismatch = self.ctrl[1] & 2 != 0 && mode2 != (self.ctrl[1] & 8 != 0);
        (form2, mismatch)
    }

    fn publish_status(&mut self, form2: bool, mismatch: bool, corrected: bool, edge: u64) {
        self.status[2] =
            (self.status[2] & 0xf3) | (self.ctrl[1] & 8) | (u8::from(form2 || mismatch) << 2);
        self.status[3] = u8::from(corrected) << 5;
        self.pending |= 32;
        // S Appendix E nominal valid widths, expressed on the drive clock.
        let us = if !self.writing() {
            u64::from(MONITOR_VALID_US)
        } else if form2 {
            1500
        } else {
            1800
        };
        self.valid_until = edge.checked_add(status_edges(us));
    }

    fn decode_block(
        &self,
        raw: &[u8; 2352],
        ram: &mut MemBlock,
        start: u16,
        form2: bool,
        mismatch: bool,
    ) -> ([u8; 2352], bool, bool) {
        let (begin, end) = if raw[15] == 1 {
            (0, 2064)
        } else if form2 {
            (16, 2348)
        } else {
            (16, 2072)
        };
        let check =
            |bytes: &[u8; 2352]| edc(&bytes[begin..end]).to_le_bytes() == bytes[end..end + 4];
        let mut block = *raw;
        let mut corrected = false;
        let mut passed = check(raw);
        if !form2 && !mismatch && self.ctrl[0] & 0x20 != 0 && self.ctrl[0] & 3 != 0 {
            corrected = correct(&mut block, self.ctrl[0] & 1 != 0, self.ctrl[0] & 2 != 0);
            passed = check(&block);
            if passed && corrected && self.ctrl[1] & 0x10 != 0 {
                for (i, (&new, &old)) in block.iter().zip(raw).enumerate() {
                    if new != old {
                        assert!(ram.set((usize::from(start) + i) & 0x3fff, new));
                    }
                }
            }
        }
        if !passed || !corrected {
            block = *raw;
        }
        (block, passed, corrected)
    }

    pub fn diagnostic_sector(
        &self,
        diagnostics: &mut telemetry::Ring,
        index: usize,
        frame: u32,
        raw: &[u8; 2352],
    ) {
        use telemetry::{DiagnosticEvent, Drive};
        if index == 0 && self.decoding() {
            diagnostics.push(DiagnosticEvent::SectorRead {
                drive: Drive::Cdd,
                lba: telemetry::lba(frame),
            });
        }
        if index == 2351 && self.writing() {
            let no_sync = raw[..12] != [0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0];
            if no_sync || self.status[0] & 1 != 0 {
                diagnostics.push(DiagnosticEvent::DecoderError {
                    drive: Drive::Cdd,
                    lba: telemetry::lba(frame),
                    no_sync,
                });
            }
        }
    }

    pub fn expire(&mut self) {
        self.pending &= !32;
        self.status[3] |= 128;
        self.valid_until = None;
    }
    pub fn strobe(&mut self, edge: u64, ram: &MemBlock) {
        // DAC follows the input of the two-byte FIFO. DBC follows its output.
        let wanted = self.dbc.min(1) as u8 + 1;
        while self.buffered < wanted {
            self.fifo[usize::from(self.buffered)] = ram.bytes()[usize::from(self.dac & 0x3fff)];
            self.dac = self.dac.wrapping_add(1);
            self.buffered += 1;
        }
        let value = self.fifo[0];
        self.fifo[0] = self.fifo[1];
        self.buffered -= 1;
        if self.dest == 4 {
            self.staged = Some(u16::from(value));
        } else if let Some(first) = self.first.take() {
            let word = u16::from_be_bytes([first, value]);
            if self.dest <= 3 {
                self.host = word;
                self.ready = true;
            } else {
                self.staged = Some(word);
            }
        } else {
            self.first = Some(value);
        }
        self.end = self.dbc == 0;
        self.dbc = self.dbc.wrapping_sub(1);
        if self.end {
            self.pending |= 64;
            self.first = None;
        }
        self.grant = self.staged.and_then(|_| edge.checked_add(4));
        self.next = if self.end || self.ready {
            None
        } else {
            edge.checked_add(self.period())
        };
    }
    pub fn commit(&mut self) -> Beat {
        let data = self.staged.take().expect("priced gate beat");
        self.grant = None;
        let address = self.addr as usize;
        self.addr = self.addr.wrapping_add(2) & 0x7ffff;
        match self.dest {
            4 => Beat::Pcm((address / 2) & 4095, data.to_le_bytes()[0]),
            5 => Beat::Prg(address & 0x7fffe, data),
            7 => Beat::Word(address, data),
            _ => unreachable!(),
        }
    }
}
