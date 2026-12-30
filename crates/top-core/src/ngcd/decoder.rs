// SPDX-License-Identifier: MPL-2.0
//! LC89515 / LC89513 sector decoder endpoint on Neo Geo CD — indexed registers, SRAM ring publication and /DECI//DTEI transfer signalling.
//!
//! # Used in
//!
//! Neo Geo CD front and top loaders (LC89515) and CDZ (LC89513). The serial
//! drive link and media timeline are in `crates/top-core/src/ngcd/drive.rs`;
//! board DMA that consumes decoder transfers is in
//! `crates/top-core/src/ngcd/dma.rs`.
//!
//! # Overview
//!
//! Indexed register endpoint behind the $FF0101/$FF0103 board registers:
//! control, status, HEAD/PT/WA/DAC/DBC and the sector ring buffer.
//!
//! # Behaviour and quirks
//!
//! ## 2. Sector decoder
//!
//! ### 2.1 Storage and publication
//!
//! **LC89515.** Sanyo specifies external 64 KiB, a 16-bit SRAM address and up
//! to 27 complete 2,352-byte blocks. It buffers the descrambled input including
//! sync, header and parity. With optional C2 erasure storage it requires nine
//! bits per buffer entry. After input buffering, ECC and EDC run in a pipeline
//! and the decoder sets completion after checking the block. The `NeoGeoDev`
//! CDM3-2 report describes two 32 KiB chips and no C2 erasure correction. S15
//! pp. 2–3 (**official** for chip), \[1] (**single-source (`NeoGeoDev`)** for
//! board, [U-0718] for wiring and revision coverage).
//!
//! **LC89513.** Sanyo describes the same complete 2,352-byte input blocks in
//! external eight-bit SRAM, programmable serial framing, pattern and
//! interpolated sync, one error-detection/correction pass per buffered block, a
//! CPU interrupt after correction and pipelined input/decoding/output. The
//! separate output byte port remains, while the chip combines the LC8951
//! control and host-side CPU interfaces. It includes a C2 input pin. The
//! published pin list has RA0–RA13 and RA13B, with no RA14 or RA15. S13 gives
//! no fitted CDZ SRAM capacity or RA13B truth table. Even interpreting RA13B as
//! a further independent address bit would account for only 32 KiB, absent
//! additional board logic. Use the Geolith 64 KiB *logical model* for CDZ
//! bring-up and keep the mask profile-specific. A physical 64 KiB CDZ cache is
//! **unknown**. S13 pp. 1–4 (**official** for chip), \[2] (**single-source
//! (`NeoGeoDev`)** for board), [U-0718].
//!
//! Geolith models both profiles with a 64 KiB wrapping array and receives only
//! Mode 1 payload from its media adapter. When the decoder is enabled, it puts
//! four synthetic header bytes at the old WA followed by 2,048 payload bytes,
//! captures PT from old WA and advances WA by 2,352 modulo 65,536. It leaves
//! the other 300 bytes of each stride alone. `NeoCD` LLE stages one 2,048-byte
//! payload and translates DAC relative to PT. `FBNeo` stages one raw sector. MAME
//! uses a 32 KiB address mask with synthetic header and cooked data for the
//! usual buffered data path. These disagree on ring capacity and visible prior
//! contents. Use Geolith PT/WA publication and ring geometry for the normal
//! bring-up path. **Single-source (Geolith)** for that path. `ref:
//! geolith@b165a0d:src/geo_lc8951.h:37-66`, `ref:
//! geolith@b165a0d:src/geo_lc8951.c:47-124`, `ref:
//! neocd_libretro@b1e04c7:src/lc8951.cpp:339-381`, `ref:
//! fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2647-2684,3266-3303`, `ref:
//! mame@7713cf7:src/mame/shared/megacdcd.cpp:1304-1375`.
//!
//! **Evidence-preserving path.** For a mounted stream carrying original
//! main-channel bytes, apply the Sanyo full-block model to those sectors in
//! both protection modes. Cooked Mode 1 can use the same placement with
//! explicitly reconstructed fields. An initial ordinary Mode 1 bring-up can
//! qualify the Geolith header and payload subset independently of the
//! full-block path. Define PT at the first header byte (raw byte 12), so
//! payload begins at `PT+4` for Mode 1. Place that block's sync at `PT−12` and
//! all following bytes through parity after PT, using wraparound. Latch the
//! header from the selected input block on publication. Advance WA by one
//! stride when capture is enabled and retain the old readable block until its
//! bytes are overwritten. Under the Geolith ordinary data model the publishable
//! bytes are only header and payload. Geolith leaves the remaining bytes alone.
//! The full-block placement is **project policy** derived from S15/S13's input
//! ordering and the Geolith BIOS convention. Physical WA/PT phase and offset
//! beyond the normal transfer are [U-0719]. ADR-0016 must define how to expose
//! this approximation and preserve a single deterministic layout across Native
//! and enhanced speeds. (S15 p. 3 and S13 p. 1, **official** for byte order.
//! `ref: geolith@b165a0d:src/geo_lc8951.c:80-103`, **single-source (Geolith)**
//! for PT-relative readout.)
//! ### 2.2 Indexed register comparison
//!
//! S15 pp. 4–5 is **official** for the LC89515 map. S13 p. 1 promises the
//! indirect LC8951 programming interface and names CDIF0/1, but has no
//! address/bit table. The LC89513 column is the *CDZ demo subset*
//! (**single-source (Geolith)**), with extension semantics **unknown**,
//! [U-0720]. The Mega CD column compares both S-MCD-CD — the Mega CD drive spec
//! (`crates/top-mcd/src/cdd.rs`) and its implementation (MCD reference above,
//! `cdc.rs:148-161,184-287,295-387,389-424`). Geolith models one decoder
//! register bank for all boards, at `ref:
//! geolith@b165a0d:src/geo_lc8951.c:127-247`.
//!
//! ```text
//! Index  LC89515 read / write                                                   LC89513 CDZ demo                                                                        Mega CD LC8951 spec and code
//! AR     Select low four bits                                                   Same selector                                                                           Same low four bits in the board's combined destination/selector access.
//! `$0`   COMIN command FIFO / SBOUT status FIFO                                 Read 0, ignore write as Geolith does on both profiles                                   Spec covers host command/status FIFOs. Code returns `$FF` for the non-strict read and leaves writes unsupported.
//! `$1`   IFSTAT / IFCTRL                                                        Same visible handshake subset                                                           Same bit assignments. Code models pending decode and data end, busy and enable. DOUTEN clear terminates its transfer path.
//! `$2`   DBCL / DBCL, count bits 7–0                                            Same                                                                                    Same byte count minus one.
//! `$3`   DBCH / DBCH, count bits 11–8, high read nibble repeats `/DTEI` in S15  Use Geolith's low nibble, zero high nibble                                              The MCD spec gives terminal-borrow sign extension. Code decrements DBC through 16-bit borrow and exposes its upper byte.
//! `$4`   HEAD0 minute or file / DACL                                            BCD minute or zero / DAC low                                                            Same mux and source register. Code picks the latched head or subhead.
//! `$5`   HEAD1 second or channel / DACH                                         BCD second or zero / DAC high                                                           Same mux and source register. Physical MCD SRAM uses the low 14 address bits.
//! `$6`   HEAD2 frame or submode / DTTRG                                         BCD frame or zero / start with DOUTEN set                                               Same logical operation. MCD code starts its timed byte path, checks destination and busy, and forces the DMA address even (it does not reject a misaligned one).
//! `$7`   HEAD3 mode or coding / DTACK                                           Mode 1 or zero / clear transfer-end request                                             Same logical mux and acknowledgment.
//! `$8`   PTL / WAL                                                              Same                                                                                    Same register split. Code rejects WA writes while enabled and buffering.
//! `$9`   PTH / WAH                                                              Same                                                                                    Same split and write restriction.
//! `$A`   WAL / CTRL0                                                            Same read. Geolith write chiefly gates decode on DECEN                                  Same read. Code uses WRRQ, mode/form and ECC controls, and clears decode pending on disable.
//! `$B`   WAH / CTRL1                                                            Same read. Write selects header mux and status mode bits                                Same read and standard controls. Code uses the subheader and mode/form/check fields.
//! `$C`   STAT0 / PTL                                                            Geolith reports `$80` on ordinary Mode 1 / set low byte                                 Same split. Code evaluates EDC and reports failure, with supported corrections.
//! `$D`   STAT1 / PTH                                                            Geolith reports zero / set high byte                                                    Same split. Code does not model C2 erasures.
//! `$E`   STAT2 / CTRL2                                                          Geolith reflects programmed mode/form and ignores the write. CDIF0/1 locations unknown  STAT2 previews next raw mode/form and reports current decoder mode/correction inhibition. MCD LC8951 baseline leaves the write unassigned and code reports it unsupported.
//! `$F`   STAT3 / RESET                                                          Read releases `/DECI` per Geolith. A write resets internal state                        Same roles. Code also expires valid status on a timer and preserves the gate destination/address across a chip reset.
//! ```
//!
//! Geolith holds AR=0 on ordinary data accesses, increments 1–E, and wraps F to
//! 1 on read. Reset write F ends at AR=0. `NeoCD` and the wiki use F→0 and hold
//! zero. `FBNeo` counts through zero and increments after reset. Retain the
//! Geolith rule for the demo. F→1 is **single-source (Geolith)**, and physical
//! chip wrapping and cold/soft reset are [U-0720]. Reset values for the Geolith
//! shim include WA=`$0930`, PT=0, flags idle `$FF`, zero data ring and zero
//! header/status. `NeoCD` starts WA at the same value and initializes its header
//! from LBA 0. MAME starts its buffer pointers differently and `FBNeo`
//! initializes invalid status. `ref:
//! geolith@b165a0d:src/geo_lc8951.c:120-179,228-247`, `ref:
//! neocd_libretro@b1e04c7:src/lc8951.cpp:51-85,251-265`, `ref:
//! fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2703-2715,3315-3336,3397-3431`,
//! `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:627-653`, \[1].
//! ### 2.3 Controls, errors and interrupt boundary
//!
//! ```text
//! Register  Chip-level meaning and evidence
//! IFSTAT    Bits 7→0 are active-low command, data end, decode complete, fixed one, data busy, status busy, data enable and status enable (S15 p. 4, **official**).
//! IFCTRL    Bits 7→0 enable command/end/decode interrupts, control command break and data/status waits, then enable data and status output (S15 p. 5, **official** for decode. See MCD §§ indexed port and host transfers for LC8951 wait polarities).
//! CTRL0     Decode enable (7), correction of detected errors (5), auto form (4), erasure RAM request (3), buffer write request (2) and Q/P correction requests (1/0). Use S15's R10 table for LC89515. The wiki calls bit 6 an EDC request, while the S15 register table has no such named field, [U-0720].
//! CTRL1     Sync insert/detect, descramble, correction writeback, mode, form, mode check and header/subheader selection (bits 7→0, S15 p. 5, **official**).
//! CTRL2     S15 adds BCKSL input edge selection, DLAEN to finish buffering at the next sync when WRRQ drops, and STENCTL/STENTRG to publish a group of status bytes. S15 pp. 4–5 (**official**). Geolith ignores the write. Retain that demo behaviour for serial input/status extensions pending [U-0720].
//! STAT0     Check passed, illegal sync, missing sync, long block, short serial word, short block, erasure, uncorrectable (bits 7→0, S15 p. 4, **official**).
//! STAT1     Minute, second, frame and mode erasures (bits 7–4), then erasures in the four subheader fields (bits 3–0, S15 p. 4, **official**).
//! STAT2     Raw mode field in bits 7–4, decoder mode in bit 3, correction inhibited in bit 2 and raw form field in bits 1–0 (S15 p. 4, **official** for names). Geolith instead reflects CTRL1 mode/form through the AUTORQ selection, no preview.
//! STAT3     Active-low validity, long serial word and corrected block (bits 7–5, S15 p. 4, **official**). Geolith publishes zero, with no validity expiry before the next block.
//! ```
//!
//! S15 documents separate header/subheader latching and Mode 1/Mode 2 Form
//! 1/Form 2 support. Mode 1 raw offsets 12–15 are MSF and mode. XA uses
//! duplicate four-byte subheaders at 16–19 and 20–23, each describing file,
//! channel, submode and coding. The published LC8951 manual gives per-byte
//! duplicate selection. Use the first copy unless its C2 erasure is set, then
//! the second. Flag an erasure if both are marked (MCD § decoder controls,
//! **official** for LC8951). Exact LC89515/13 duplicate preference and status
//! under conflicting unflagged copies are [U-0721]. In the Mode 1 demo the
//! header mux gives zero for the subheader, agreeing with `NeoCD`. Mode 2 is
//! outside the initial importer capability (§4). S15 pp. 1, 3–5 and \[3]/\[4]
//! (**official** for format/chip), `ref:
//! geolith@b165a0d:src/geo_lc8951.c:80-118,138-165`, `ref:
//! neocd_libretro@b1e04c7:src/lc8951.cpp:124-136,339-373` (**consensus** for
//! normal Mode 1 demo readout).
//!
//! Keep raw input, CRC result and corrected bytes separate. In a protection
//! read that bypasses correction, return supplied data as-is at the decoder
//! boundary. For ordinary EDC/ECC-enabled reads, preserve the original frame
//! for evidence and allow correction of the delivered copy per the programmed
//! controls. Treat C2 erasures as unknown unless supplied by a trace or
//! fixture. Synthetic Mode 1 inputs can exercise deterministic EDC pass/fail,
//! one correctable P/Q error and failure beyond the supported correction
//! subset. Geolith and `NeoCD` set `STAT0=$80` regardless of payload integrity.
//! That preset applies to ordinary valid Mode 1 bring-up and cannot establish
//! flags for a malformed sector. Geolith ignores WRRQ for ordinary payload
//! publication. Gate the evidence-preserving path on the decoder's buffering
//! controls. Exact mode transitions, flag validity and no-write monitor timing
//! remain [U-0721]. S15 p. 3 and S13 p. 1 (**official** for correction/IRQ
//! pipeline), `ref: geolith@b165a0d:src/geo_lc8951.c:76-118`, `ref:
//! neocd_libretro@b1e04c7:src/lc8951.cpp:339-373` (**consensus** for preset
//! status only).
//!
//! Decoder publication clears `/DECI` in IFSTAT. The demo observes this new
//! pending state after publishing, then requests board vector 21 if DECEN,
//! DECIEN and the decoder mask permit it. A communication event requests vector
//! 22 through its own masks and enable. Reading STAT3 releases the chip’s
//! request. Geolith clears interrupt delivery at CPU acknowledgment and keeps a
//! separate board-visible acknowledgment status, which the board write clears.
//! the NGCD board module (`crates/top-core/src/ngcd/board.rs`) owns that
//! arbitration. DOUTEN plus DTTRG enables the transfer endpoint. On completion
//! Geolith advances DAC by `DBC+1`, zeroes DBC, sets idle `/DTBSY` and asserts
//! `/DTEI`. DTACK releases `/DTEI`. The reference does not route that
//! completion flag as another decode IRQ. `NeoCD` samples pending before
//! publication, uses different STAT3 handling and leaves DTEI unchanged when
//! ending the transfer. MAME's DTEI assertion is conditional and its Neo CD
//! callback differs. These are **single-source (Geolith)** where they diverge.
//! The LC89513 `INT` output, transfer strobes and one-pass completion are
//! **official** at the chip. Board-level DTEI routing, exact DECI lifetime and
//! ordering remain [U-0722]. `ref:
//! geolith@b165a0d:src/geo_cd.c:1075-1091,1793-1813`, `ref:
//! geolith@b165a0d:src/geo_m68k.c:1342-1359`, `ref:
//! geolith@b165a0d:src/geo_lc8951.c:114-117,155-165,193-204,236-247`, `ref:
//! neocd_libretro@b1e04c7:src/lc8951.cpp:168-174,376-381`, `ref:
//! neocd_libretro@b1e04c7:src/timergroup.cpp:165-213`, `ref:
//! mame@7713cf7:src/mame/shared/megacdcd.cpp:1256-1301`, S15 p. 3, S13 pp. 1–4.
//!
//! **No input sync during audio-disc recognition.** \[5] §§11.12–11.13,
//! 12.7–12.7.2 (pp. 44–49, 64–65, Appendix E pp. 104–108, **official** for
//! LC8951) distinguishes sync hunt (SYDEN only) from protected sync (SYDEN and
//! SYIEN). In protected sync the internal counter supplies a boundary every
//! 2,352 bytes. If no pattern arrived by word count 1,175, set STAT0 bit 5
//! (NOSYNC). S p. 65 explicitly identifies NOSYNC on successive decoder
//! interrupts with SYDEN set as the case of absent CD-ROM/CD-I data. ILSYNC
//! requires a detected pattern at the wrong phase. Insertion supplies timing
//! and preserves the input bytes in the sync field. S15 pp. 1, 3–5 and S13 p. 1
//! (**official**) specify LC8951 compatibility, programmable interpolation,
//! complete block buffering after descrambling and an interrupt on completion.
//! Applying S's no-sync rule to both successors is an **inference from those
//! official sources**. Neither the ordinary Mode 1 paths in §2.1 nor the Mega
//! CD implementation establishes this case. MCD `cdc.rs` at `70610215`,
//! `finish_block`, consumes already framed input without testing SYIEN/SYDEN.
//!
//! **Project policy.** For the §1.4 audio-only data request with DECEN, WRRQ,
//! SYDEN and SYIEN still set, use the end of each 588-pair frame as the
//! inserted boundary, even on CDZ. Feed the original audio bytes to the
//! decoder before mix gating. With DSCREN, XOR bytes 12–2351 with the \[3] §15,
//! Annex B sequence (pp. 16, 31, **official** for the scrambling transform).
//! Use normal SRAM, HEAD, P/Q and EDC processing and /DECI acknowledgement.
//! Do not invent a Mode 1 header or successful CRC. Keep input phase, the
//! first valid completion after enabling, and mid-block false syncs open
//! [U-0751].
//! The LC8951 manual implies `NOSYNC` also fires on audio tracks of mixed-mode
//! discs. This model limits audio-recognition capture to audio-only discs
//! (`!disc.tracks()[0].data`) and skips audio tracks on mixed-mode discs.
//!
//! **Firmware check (single-source, Tower of Power traces).** Repeat §1.4 with
//! three 12-second stereo tones (440, 660, 880 Hz), starting at power-on. On
//! `70610215`, all three BIOSes write board mask `$0550` and IFCTRL/CTRL0/CTRL1
//! `$E2/$A7/$F0`. This enables DECI, streaming P/Q with WRRQ, protected sync,
//! descrambling and writeback in Mode 1. They poll drive reports 0, 1, 2 and 6
//! without reading the decoder during the wait. With insertion, each reads
//! IFSTAT and acknowledges the first completion via STAT3. Each then checks
//! STAT1 and HEAD on 512 blocks, rewriting CTRL0 after each group of 64. No
//! STAT0 reads occur. All three clear DECEN before a final queued Play reaches
//! the drive. On the Puzzle Bobble data disc, the Top BIOS reads STAT0–3 and
//! programs a transfer after HEAD reaches `00:02:16`, Mode 1. No evidence
//! supports a STAT0 value that immediately ends the audio probe. Leave retries
//! and Stop to the firmware.
//!
//! First Play to first Stop, zero-based fields, with the same settings as §1.4.
//! These timings describe the emulator only.
//!
//! ```text
//! Stock BIOS  Before (`70610215`)  With insertion (epoch 9)  Play commands with insertion
//! Front       702–1248 (546)       702–1112 (410)            9
//! Top         702–1227 (525)       702–1112 (410)            9
//! CDZ         913–1515 (602)       913–1327 (414)            20
//! ```
//!
//! **Normal sector read at the decoder boundary.** After DECI, the guest can
//! read HEAD for address/mode, then PT to locate that block. For a full Mode 1
//! payload transfer it programs DAC=`PT+4`, DBC=`$07FF` (2,048 bytes minus
//! one), enables data output, and triggers the transfer. Reading STAT3 and
//! writing DTACK acknowledge different chip flags. Exercise an indexed walk
//! through HEAD, PT, WA and STAT, followed by a transfer that crosses the ring
//! wrap. Independently exercise STOP and PLAY across an idle exchange and leave
//! enough emulated time for the response half before checking the next status.
//! Use the NGCD board module (`crates/top-core/src/ngcd/board.rs`) for the
//! board-side DMA and vector timing. `ref:
//! geolith@b165a0d:src/geo_lc8951.c:88-103,127-165,187-204,236-247`, `ref:
//! neocd_libretro@b1e04c7:src/lc8951.cpp:339-381` (**consensus** for the
//! ordinary Mode 1 payload transfer shape).
//!
//! **Reuse boundary for ADR-0016.** Share sector format, deterministic EDC and
//! P/Q helpers, index/mask-independent byte storage primitives and CD
//! time/address conversions where they preserve each test suite's observations.
//! A register layout can share constants for the common subset. Keep decoder
//! profiles explicit for extent, offset, addressing and reset/wrap, write and
//! monitor controls, transfer termination, status and IRQ timing. The existing
//! MCD CDC embeds Sega gate destinations, word staging, timing and a 14-bit RAM
//! mask. Use a separate NGCD board adapter and transfer scheduler. A wholesale
//! reuse of MCD CDC changes observable behaviour on both systems. MCD decoder
//! spec — the Mega CD drive spec (`crates/top-mcd/src/cdd.rs`),
//! `cdc.rs:109-179,295-387,389-436` at the pinned MCD revision. This is a
//! project design conclusion.
//!
//! # Known unknowns
//!
//! - [U-0718] — decoder sram capacity and c2
//! - [U-0719] — decoder sector buffer layout
//! - [U-0720] — decoder indexed controls and reset
//! - [U-0721] — error correction flags and xa
//! - [U-0722] — decoder irq lifetime
//! - [U-0751] — CD-DA mute, transition and de-emphasis
//!
//! # References
//!
//! 1. LC89515,
//!    [LC89515](https://wiki.neogeodev.org/index.php?title=LC89515&oldid=5416)
//!
//! 2. CDZ, [CDZ](https://wiki.neogeodev.org/index.php?title=CDZ&oldid=4971)
//!
//! 3. ECMA-130,
//!    [ECMA-130](https://ecma-international.org/publications-and-standards/standards/ecma-130/)
//!
//! 4. ECMA-168,
//!    [ECMA-168](https://www.ecma-international.org/wp-content/uploads/ECMA-168_2nd_edition_december_1994.pdf)
//!
//! 5. S,
//!    [S](https://drive.google.com/open?id=1GgCrO7hf846cfpiuOOCu4DU-bykYsjv9)
//!
//! [U-0718]: archived source
//! [U-0719]: archived source
//! [U-0720]: archived source
//! [U-0721]: archived source
//! [U-0722]: archived source
//! [U-0751]: archived source
use super::Board;
use top_disc::cdrom::{correct, edc};
use top_state::{MemBlock, pod_struct};

pub(super) const DECODER_LEN: usize = 0x1_0000;

#[derive(Clone, Copy)]
pub(super) struct DecoderTransfer {
    pub(super) dac: u16,
    pub(super) dbc: u16,
    pub(super) armed: bool,
    pub(super) end: bool,
}

pod_struct!(DecoderTransfer {
    1 => dac: u16, 2 => dbc: u16 => 0..0x1000, 3 => armed: bool, 4 => end: bool,
});

impl DecoderTransfer {
    pub(super) const fn new() -> Self {
        Self {
            dac: 0,
            dbc: 0,
            armed: false,
            end: false,
        }
    }

    pub(super) fn end(&mut self, mask: u16) {
        self.dac = self.dac.wrapping_add(self.dbc).wrapping_add(1) & mask;
        self.dbc = 0;
        self.armed = false;
        self.end = true;
    }
}

const LC89515_MASK: u16 = 0xffff;
const LC89513_MASK: u16 = 0xffff; // Provisional logical SRAM extent (U-0718).
const DECI: u8 = 0x20;
const DTEI: u8 = 0x40;
const DOUTEN: u8 = 0x02;
const DECEN: u8 = 0x80;
const ECOR: u8 = 0x20;
const WRRQ: u8 = 0x04;
const SYIEN: u8 = 0x80;
const SYDEN: u8 = 0x40;
const DSCREN: u8 = 0x20;

#[derive(Clone, Copy)]
pub(super) struct Decoder {
    pub(super) transfer: DecoderTransfer,
    is_89513: bool,
    ar: u8,
    ifctrl: u8,
    ctrl0: u8,
    ctrl1: u8,
    deci: bool,
    head: [u8; 4],
    pt: u16,
    wa: u16,
    stat0: u8,
    stat2: u8,
    stat3: u8,
    pub(super) boot_overlay_consumed: bool,
}

pod_struct!(Decoder {
    1 => transfer: DecoderTransfer, 2 => is_89513: bool, 3 => ar: u8 => 0..16,
    4 => ifctrl: u8, 5 => ctrl0: u8, 6 => ctrl1: u8, 7 => deci: bool,
    8 => head: [u8; 4], 9 => pt: u16, 10 => wa: u16, 11 => stat0: u8,
    12 => stat2: u8, 13 => stat3: u8, 14 => boot_overlay_consumed: bool,
});

/// Previous (v2 File) Decoder layout without `boot_overlay_consumed`.
#[derive(Clone, Copy)]
pub(super) struct V2Decoder {
    transfer: DecoderTransfer,
    is_89513: bool,
    ar: u8,
    ifctrl: u8,
    ctrl0: u8,
    ctrl1: u8,
    deci: bool,
    head: [u8; 4],
    pt: u16,
    wa: u16,
    stat0: u8,
    stat2: u8,
    stat3: u8,
}

pod_struct!(V2Decoder {
    1 => transfer: DecoderTransfer, 2 => is_89513: bool, 3 => ar: u8 => 0..16,
    4 => ifctrl: u8, 5 => ctrl0: u8, 6 => ctrl1: u8, 7 => deci: bool,
    8 => head: [u8; 4], 9 => pt: u16, 10 => wa: u16, 11 => stat0: u8,
    12 => stat2: u8, 13 => stat3: u8,
});

impl V2Decoder {
    pub(super) const fn seed(current: &Decoder) -> Self {
        Self {
            transfer: current.transfer,
            is_89513: current.is_89513,
            ar: current.ar,
            ifctrl: current.ifctrl,
            ctrl0: current.ctrl0,
            ctrl1: current.ctrl1,
            deci: current.deci,
            head: current.head,
            pt: current.pt,
            wa: current.wa,
            stat0: current.stat0,
            stat2: current.stat2,
            stat3: current.stat3,
        }
    }

    pub(super) const fn upgrade(self) -> Decoder {
        Decoder {
            transfer: self.transfer,
            is_89513: self.is_89513,
            ar: self.ar,
            ifctrl: self.ifctrl,
            ctrl0: self.ctrl0,
            ctrl1: self.ctrl1,
            deci: self.deci,
            head: self.head,
            pt: self.pt,
            wa: self.wa,
            stat0: self.stat0,
            stat2: self.stat2,
            stat3: self.stat3,
            boot_overlay_consumed: false,
        }
    }
}

impl Decoder {
    pub(super) const fn new(board: Board) -> Self {
        Self::power_on(matches!(board, Board::Cdz))
    }

    const fn power_on(is_89513: bool) -> Self {
        Self {
            transfer: DecoderTransfer::new(),
            is_89513,
            ar: 0,
            ifctrl: 0,
            ctrl0: 0,
            ctrl1: 0,
            deci: false,
            head: [0; 4],
            pt: 0,
            wa: 0x0930,
            stat0: 0,
            stat2: 0,
            stat3: 0,
            boot_overlay_consumed: false,
        }
    }

    pub(super) fn restore_legacy(&mut self, transfer: DecoderTransfer, ar: u8) {
        *self = Self::power_on(self.is_89513);
        self.transfer = transfer;
        self.ar = ar;
        if transfer.armed {
            self.ifctrl = DOUTEN;
        }
    }

    pub(super) const fn matches(self, board: Board) -> bool {
        self.is_89513 == matches!(board, Board::Cdz)
    }

    pub(super) const fn mask(self) -> u16 {
        if self.is_89513 {
            LC89513_MASK
        } else {
            LC89515_MASK
        }
    }

    pub(super) fn reset(&mut self, ram: &mut MemBlock) {
        *self = Self::power_on(self.is_89513);
        assert!(ram.fill(0, DECODER_LEN, 0));
    }

    pub(super) const fn enabled(&self) -> bool {
        self.ctrl0 & DECEN != 0
    }

    pub(super) const fn ready_for_sector(&self) -> bool {
        !self.deci && !self.transfer.armed
    }

    pub(super) const fn irq_enabled(&self) -> bool {
        self.ifctrl & DECI != 0
    }

    pub(super) const fn ctrl0(&self) -> u8 {
        self.ctrl0
    }

    pub(super) const fn writes_buffer(&self) -> bool {
        self.ctrl0 & WRRQ != 0
    }

    /// The buffer address of the header of the sector the last publication wrote, which
    /// is where the pointer register points until the guest moves it (T-NGCD-DMA).
    pub(super) const fn header_position(&self) -> u16 {
        self.pt
    }

    pub(super) const fn correction_bypassed(&self) -> bool {
        self.ctrl0 & ECOR == 0 || self.ctrl0.trailing_zeros() >= 2 || self.ctrl1 & 0x10 == 0
    }

    pub(super) const fn reset_selected(&self) -> bool {
        self.ar == 15
    }

    pub(super) fn select(&mut self, value: u8) {
        self.ar = value & 15;
    }

    fn advance(&mut self) -> u8 {
        let index = self.ar;
        if index != 0 {
            self.ar = index % 15 + 1;
        }
        index
    }

    pub(super) fn read(&mut self) -> u8 {
        match self.advance() {
            0 | 13 => 0, // No command FIFO or C2 erasure input.
            1 => self.ifstat(),
            2 => self.transfer.dbc.to_le_bytes()[0],
            3 => {
                let high = if !self.is_89513 && !self.transfer.end {
                    0xf0
                } else {
                    0
                };
                high | self.transfer.dbc.to_le_bytes()[1]
            }
            index @ 4..=7 => {
                if self.ctrl1 & 1 == 0 {
                    self.head[usize::from(index - 4)]
                } else {
                    0 // Mode 1 has no XA subheader.
                }
            }
            8 => self.pt.to_le_bytes()[0],
            9 => self.pt.to_le_bytes()[1],
            10 => self.wa.to_le_bytes()[0],
            11 => self.wa.to_le_bytes()[1],
            12 => self.stat0,
            14 => self.stat2,
            15 => {
                self.deci = false;
                self.stat3
            }
            _ => unreachable!("decoder selector is four bits"),
        }
    }

    pub(super) fn debug_snapshot(&self) -> super::NgcdDecoder {
        super::NgcdDecoder {
            ar: self.ar,
            ifctrl: self.ifctrl,
            ifstat: self.ifstat(),
            ctrl0: self.ctrl0,
            ctrl1: self.ctrl1,
            head: self.head,
            pt: self.pt,
            wa: self.wa,
            dac: self.transfer.dac,
            dbc: self.transfer.dbc,
            armed: self.transfer.armed,
            end: self.transfer.end,
            deci: self.deci,
        }
    }

    fn ifstat(&self) -> u8 {
        let pending = (u8::from(self.deci) * DECI) | (u8::from(self.transfer.end) * DTEI);
        !(pending | (u8::from(self.transfer.armed) << 3) | (self.ifctrl & 3))
    }

    pub(super) fn write(&mut self, value: u8, ram: &mut MemBlock) {
        match self.advance() {
            0 | 14 => {}
            1 => {
                self.ifctrl = value;
                if value & DOUTEN == 0 {
                    self.transfer.armed = false;
                }
            }
            2 => set_byte(&mut self.transfer.dbc, 0, value),
            3 => set_byte(&mut self.transfer.dbc, 1, value & 15),
            4 => set_byte(&mut self.transfer.dac, 0, value),
            5 => set_byte(&mut self.transfer.dac, 1, value),
            6 => self.transfer.armed = self.ifctrl & DOUTEN != 0,
            7 => self.transfer.end = false,
            8 => set_byte(&mut self.wa, 0, value),
            9 => set_byte(&mut self.wa, 1, value),
            10 => self.ctrl0 = value,
            11 => self.ctrl1 = value,
            12 => set_byte(&mut self.pt, 0, value),
            13 => set_byte(&mut self.pt, 1, value),
            15 => self.reset(ram),
            _ => unreachable!("decoder selector is four bits"),
        }
    }

    pub(super) const fn inserts_sync_for_capture(&self) -> bool {
        self.enabled() && self.writes_buffer() && self.ctrl1 & (SYIEN | SYDEN) == (SYIEN | SYDEN)
    }

    /// §2.3 of this module's header. Insert a boundary, not a sync pattern. Unlike
    /// normalized Mode 1 input, PCM has not passed through a descrambler.
    pub(super) fn publish_audio(&mut self, pcm: &[u8; 2352], ram: &mut MemBlock) -> bool {
        let mut block = *pcm;
        if self.ctrl1 & DSCREN != 0 {
            // ECMA-130 Annex B, x^15 + x + 1, least significant bit first.
            let mut shift = 1u16;
            for byte in &mut block[12..] {
                *byte ^= shift.to_le_bytes()[0];
                for _ in 0..8 {
                    let feedback = (shift ^ (shift >> 1)) & 1;
                    shift = (shift >> 1) | (feedback << 14);
                }
            }
        }
        self.publish_with_overlay(&block, ram, None).0
    }

    /// Returns `(irq_requested, overlay_applied)`.
    pub(super) fn publish_with_overlay(
        &mut self,
        incoming: &[u8; 2352],
        ram: &mut MemBlock,
        overlay: Option<(u16, u8, u8)>,
    ) -> (bool, bool) {
        if !self.enabled() {
            return (false, false);
        }
        let mut delivered = *incoming;
        let mut passed = valid_edc(incoming);
        let mut corrected = false;
        let correction_requested = self.ctrl0 & 3 != 0;
        if !passed && self.ctrl0 & ECOR != 0 && correction_requested {
            corrected = correct(&mut delivered, self.ctrl0 & 1 != 0, self.ctrl0 & 2 != 0)
                && valid_edc(&delivered);
            if corrected {
                passed = true;
            }
        }
        let mut block = if corrected && self.ctrl1 & 0x10 != 0 {
            delivered
        } else {
            *incoming
        };
        let mut overlay_applied = false;
        if let Some((offset, expected, replacement)) = overlay
            && !self.boot_overlay_consumed
            && self.ctrl0 & WRRQ != 0
        {
            let pos = 16 + usize::from(offset);
            if pos < 2064 && block[pos] == expected {
                block[pos] = replacement;
                passed = true;
                self.boot_overlay_consumed = true;
                overlay_applied = true;
            }
        }
        let sync = block[..12]
            == [
                0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0,
            ];
        self.head.copy_from_slice(&block[12..16]);
        self.stat0 = if passed && sync {
            0x80
        } else {
            u8::from(!passed && correction_requested) | (u8::from(!sync) << 5)
        };
        self.stat2 =
            (self.head[3] << 4) | (self.ctrl1 & 8) | (u8::from(self.ctrl0 & ECOR == 0) << 2);
        // The validity latch persists until the next publication/reset.
        self.stat3 = u8::from(corrected) << 5;
        if self.ctrl0 & WRRQ != 0 {
            let at = usize::from(self.wa.wrapping_sub(12) & self.mask());
            let first = (usize::from(self.mask()) + 1 - at).min(block.len());
            assert!(ram.write(at, &block[..first]));
            assert!(ram.write(0, &block[first..]));
            self.pt = self.wa;
            self.wa = self.wa.wrapping_add(2352) & self.mask();
        }
        self.deci = true;
        (self.irq_enabled(), overlay_applied)
    }

    #[cfg(test)]
    pub(super) fn publish(&mut self, incoming: &[u8; 2352], ram: &mut MemBlock) -> bool {
        self.publish_with_overlay(incoming, ram, None).0
    }

    pub(super) fn diagnostic_error(&self) -> Option<bool> {
        (self.stat0 & 0x21 != 0).then_some(self.stat0 & 0x20 != 0)
    }

    pub(super) fn word(&self, ram: &MemBlock, address: u16) -> [u8; 2] {
        [address, address.wrapping_add(1)].map(|byte| ram.bytes()[usize::from(byte & self.mask())])
    }

    pub(super) fn end_transfer(&mut self) {
        self.transfer.end(self.mask());
    }
}

fn set_byte(word: &mut u16, i: usize, value: u8) {
    let mut bytes = word.to_le_bytes();
    bytes[i] = value;
    *word = u16::from_le_bytes(bytes);
}

fn valid_edc(block: &[u8; 2352]) -> bool {
    edc(&block[..2064]) == u32::from_le_bytes(block[2064..2068].try_into().unwrap())
}
