<!-- SPDX-License-Identifier: MPL-2.0 -->
# S-NGCD-CD — Neo Geo CD drive, sector decoder and media

Draft hardware behaviour spec for M-NGCD, 2026-12-11. The author read emulator
source for research only. Implementation is a separate assignment under the
[clean-room policy](../../process/CLEAN-ROOM.md). S-NGCD-SYS (`system.md`) owns
68000 address decoding, DMA, CPU stall and board IRQ arbitration. This spec
owns the serial exchange, sector and sample timelines, and the decoder end of
the transfer. **Project policy** marks an emulator decision. Confidence labels
apply to the cited behaviour, and a table's evidence applies to its rows unless
an exception is stated.

## 0. Evidence and first profiles

| Reference | Pinned revision |
|---|---|
| Geolith, primary | [b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43](https://github.com/libretro/geolith-libretro/tree/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43) |
| neocd_libretro | [b1e04c738cb48a1dae0574b8877f6a116d270ca1](https://github.com/libretro/neocd_libretro/tree/b1e04c738cb48a1dae0574b8877f6a116d270ca1) |
| MAME | [7713cf7196a5f412c206117ce2c0d01320e5379f](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f) |
| FBNeo | [c6e0c6995e71524e90757740645c857257cefd44](https://github.com/finalburnneo/FBNeo/tree/c6e0c6995e71524e90757740645c857257cefd44) |
| S15 | [Sanyo LC89515K No. 4272, pp. 1–5][S15] |
| S13 | [Sanyo LC89513K preliminary No. 4853A, pp. 1–4][S13] |
| S | [Sanyo LC8950 & LC8951 Design Manual][S], printed pages, as amended by Appendix E for LC8951 |
| MCD | [S-MCD-CD](../../../crates/top-core/src/mcd/cdd.rs) and `crates/top-core/src/mcd/cdc.rs` at `c08cb917d5b0b4dacd6202b42b1209877f757f1a` |
| Desk | `archived project notes@7928a1d1da4e0d0620e85539629aee9c7418306f`, `knowledge/platforms/{neo-geo-cd,neo-geo}.md` and `references/text/neogeodev-wiki/Memory_mapped_registers.txt` |
| Owner fixtures | Local `archived Neo Geo CD homebrew reference@0fc8cef97b705b71084c2ef0189ed3e093791dff` and `archived Neo Geo CD port reference@bf74576a5fc2f258d3ff4b73f6f3f0464b020cb4`. The cited validation records used MAME 0.285. |

| Board profile | Decoder assignment | Nominal native data | Nominal CD-DA |
|---|---|---:|---:|
| Front loader | LC89515 ([CDROM-2 board], single-source (NeoGeoDev)) | 75 sectors/s | 75 sectors/s |
| Early top loader (CDM3-2) | LC89515 ([LC89515], single-source (NeoGeoDev)) | 75 sectors/s | 75 sectors/s |
| Late top loader (CDM4-2) | LC89515 ([CDM4-2 board], single-source (NeoGeoDev)) | 75 sectors/s | 75 sectors/s |
| CDZ | LC89513 ([CDZ], single-source (NeoGeoDev)) | 150 sectors/s | 75 sectors/s |

The nominal rates agree in Geolith and NeoCD LLE. MAME uses 75 Hz for all
board rows and FBNeo runs its CDZ scheduler at a higher compatibility rate
(§3). Use the rates above as **single-source (Geolith)** where the reference
implementations diverge. CDZ-capable silicon and a nominal console rate are
separate evidence. **Project policy (D3/D4).** Firmware and region are separate
from the board profile. Choose data cadence by board, including when a Universe
BIOS is accepted for that board. Geolith treats its Universe BIOS system type
as CDZ for timing, and NeoCD takes the rate from BIOS family. Evidence: `ref: geolith@b165a0d:src/geo_cd.c:231-234,1759-1776`,
`ref: neocd_libretro@b1e04c7:src/timergroup.cpp:165-185`, `ref: neocd_libretro@b1e04c7:src/neogeocd.h:106-109` and [CDZ].

Geolith evidence is source inspection with these optional settings treated
as **disabled**: CD Speed Hack, CD DMA Length Limit and Skip CD Loading.
Its sector payload substitution, synthetic recognition and synthetic index
are present even with those settings disabled. They inform §5's compatibility
mode. The ordinary drive and decoder contract uses the paths without these
substitutions. M-NGCD plan, `ref: geolith@b165a0d:libretro/libretro_core_options.h:338-381`,
`ref: geolith@b165a0d:src/geo_cd.c:404-430,474-480,617-625`,
`ref: geolith@b165a0d:src/geo_lc8951.c:61-103` (single-source (Geolith)).

## 1. Drive communication

### 1.1 Exchange at the board boundary

The 68000 drives HOCK and the direction through the CD interface and reads
CDCK and the drive nibble. A drive IRQ requests an exchange. In the top
loader trace, the host first receives ten status nibbles. With receive
direction selected, HOCK low requests the next nibble, CDCK low marks it ready,
and HOCK high accompanies the host read and release of CDCK. The host then
selects transmit direction, presents each of ten command nibbles, and drives
HOCK low for sampling and high for the next cycle. The trace shows firmware
turnaround time between the two packet halves. Use [Drive control] and [Drive
pins] as **hw-measured** for the observed top-loader edge order and approximate
idle rate. Pin inventory and front/top wiring differences are **single-source
(NeoGeoDev)**. Physical inter-edge delays, watchdog timeouts and CDZ edge
phases are [U-0715].

**Project contract for the BIOS-facing exchange** (single-source (Geolith)
for the access rules, with NeoCD agreement):

- A response read returns the selected low nibble plus CDCK in bit 4. A
  command-data write changes the selected command nibble. Repeated reads hold
  the same nibble. Start with command index 0, response index 9 and CDCK high.
- Control `$02` advances response modulo 10 and sets CDCK low, `$03` raises
  CDCK, `$00` leaves the pointers alone and `$01` advances command modulo 10.
  The tenth command advance commits the command and builds the response for
  the next receive half. A write to the communication reset/enable latch
  restores both pointers and high CDCK. S-NGCD-SYS owns access widths and masks.
- MAME and FBNeo use one shared word counter on the rising clock edge and
  qualify processing by send direction. Geolith and NeoCD use separate
  command and response pointers. Model the latter for partial exchanges.
  `ref: geolith@b165a0d:src/geo_cd.c:318-355,999-1006,1149-1178,1186-1194`,
  `ref: neocd_libretro@b1e04c7:src/lc8951.cpp:267-309`,
  `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:1031-1059,1160-1199`,
  `ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:3221-3264`.

Each packet is five bytes sent high nibble first. Nibble 9 is the complement
of the low four bits of the sum of nibbles 0–8 plus 5. All-zero status request
ends in `$A`. This checksum and the packet size are **consensus**. On a bad
command checksum retain transport state, return the current status with zero
payload and rebuild the checksum (**consensus** (Geolith, NeoCD)). The wiki's
status `$6` for communication error is a hardware lead, [U-0715]. `ref: geolith@b165a0d:src/geo_cd.c:318-355`, `ref: neocd_libretro@b1e04c7:src/lc8951.cpp:267-337`,
`ref: neocd_libretro@b1e04c7:src/cdromcontroller.cpp:35-44`, `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:222-260`, [Drive control].

### 1.2 Commands and state transitions

Packed command byte 0 is shown below. Nibbles 2–7 hold BCD MSF for Play/Seek
and nibbles 2–3 hold a BCD track for `$B0`. Convert valid absolute MSF at 75
frames/s with `LBA = absolute_frames − 150` for the program area. LBA 0 is
`00:02:00`. BCD addressing remains 75 frames per represented second at either
mechanism speed. Geolith leaves values below 150 unadjusted in Play/Seek.
**Project policy.** Keep that divergence outside the valid program-address
path. Validate malformed BCD and out-of-range/empty media at the boundary,
prevent wraparound or phantom sectors, and use [U-0716]'s provisional reply
for unresolved cases. [ECMA-130] §§14–15, 20 (official for format), `ref: geolith@b165a0d:src/geo_cd.c:360-637`, `ref: neocd_libretro@b1e04c7:src/cdromcontroller.cpp:20-335`, `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:474-562,882-908`, [Drive commands].

| Command | BIOS-facing result | Confidence |
|---|---|---|
| `$00` Status | Replace the high nibble of the existing reply with current state. Preserve its low nibble and payload. | consensus (Geolith, NeoCD) |
| `$10` Stop | Stop data and audio, enter state `$0`, clear result payload. | consensus (Geolith, NeoCD) for `$0`. MAME exports `$E`. FBNeo sets a delayed `$9` for the next TOC query. |
| `$20` TOC / position | Nibble 3 selects the report below. With a disc, the first query from idle moves the Geolith state to `$9`. | consensus (Geolith, NeoCD) for the idle transition |
| `$30` Play | Commit target position immediately and start the track's data or audio path. Reply state `$1`, report `$2`, BCD track, remaining payload zero. First data block waits for decoder service (§3). | consensus (Geolith, NeoCD) |
| `$40` Seek | Move the head immediately, disable both stream paths. First reply is `$20` with zero payload. A later Status reports paused `$4`. | single-source (Geolith). NeoCD returns the same status transition and leaves the head at its old position. MAME moves immediately. |
| `$50` | Respond with current state. | consensus (Geolith, NeoCD) for stub, physical operation unknown |
| `$60` Pause | Enter `$4`, suspend position and decode advancement, and mute CD-DA. Retain the selected stream kind. | consensus (Geolith, NeoCD) for outcome |
| `$70` Resume | Resume the retained stream and report `$1`. On CDZ with an audio-only disc, Resume from idle or TOC state can reselect audio at the retained drive LBA after Stop. Start audio at pair 0 of that sector. A preceding Seek leaves the drive paused with no selected stream, so use Play to start there. | single-source (Geolith) for retained streams, single-source (NeoCD) for starting at the retained position after Stop, with the stock CDZ player as behavioural evidence (below). |
| `$80` / `$90` Scan | Change head by +75 / −75 sectors per command and return first reply state `$3`. Backward clamps at 0. Forward clamps at last sector and sets subsequent state `$C` there, otherwise `$1`. Keep the prior stream selection. | single-source (Geolith). NeoCD also steps by 75, with different end status and an audio reseek. |
| `$B0` Move to track | Play from INDEX 01 of the requested track. Reply as for `$30`. | consensus (Geolith, NeoCD) for valid requests |
| `$02`, `$13`, `$23`, `$33`, `$43`, `$53`, `$63`, `$E2` | Return current state and zero payload. Protection-related interpretations are unresolved (§5). | consensus (Geolith, NeoCD) for stub only |
| `$A0`, `$C0`, `$D0`, any other byte | Use current state and zero payload on the demo serial path. The wiki describes `$A0` as possible initialization and `$C0`/`$D0` as close/open on the motorized front loader. Physical tray/idle behaviour is [U-0716]. | single-source (Geolith) for fallback, single-source (NeoGeoDev) for tray commands |

Stop and pause divergences: `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:304-319,529-562,599-613`,
`ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2731-2751,2879-2960`.
Geolith requires a selected stream for Resume. NeoCD restarts at the
retained position even after Stop. The stock CDZ BIOS sends repeated
`$70` commands when the user selects Play after recognition has stopped
the drive. Front and Top send `$B0` to start a track. The CDZ audio-only
case follows NeoCD for that sequence. `ref: geolith@b165a0d:src/geo_cd.c:551-587`,
`ref: neocd_libretro@b1e04c7:src/cdromcontroller.cpp:249-289`,
prior discussion BIOS trace review,
[U-0717].

Status nibble `$0` idle, `$1` active, `$2` seek reply, `$3` scan reply,
`$4` pause, `$9` stopped with TOC and `$C` end are the Geolith contract
(**single-source (Geolith)**). The wiki also reports `$5` tray open, `$6`
checksum error, `$7` command error, `$8` function error, `$9` reading TOC,
`$A` sled moving, `$B` focus failure/no disc, `$C` end/edge, `$E` moving tray
and `$F` test, **single-source (NeoGeoDev)**. Treat additional states as
provisional outside the demo. [Drive control], `ref: geolith@b165a0d:src/geo_cd.c:114-120,344-637`, [U-0716].

### 1.3 TOC and position reports

The first reply nibble is state. The second is the report selector when a
listed report is recognized. `MSF` and track/index pairs are BCD and use six
or two nibbles, respectively. E is the extension at nibble 8. Unused payload
nibbles are zero for these queries. `ref: geolith@b165a0d:src/geo_cd.c:377-488`, `ref: neocd_libretro@b1e04c7:src/cdromcontroller.cpp:56-191`, `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:326-470`, `ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2752-2875` and [Drive commands].

| Selector | Nibbles 2–7 | E | Evidence and divergence |
|---|---|---|---|
| `$0` | Absolute MSF | `$4` for data, `$0` for audio | consensus (Geolith, NeoCD) for reply. The wiki lists E=0. |
| `$1` | Same absolute MSF as `$0` | As `$0` | single-source (Geolith). Wiki, NeoCD, MAME and FBNeo use relative MSF. NeoCD counts down INDEX 00. Follow Geolith for the demo and measure [U-0717]. |
| `$2` | Track, index, zero pair | As `$0` | consensus (Geolith, NeoCD, FBNeo) for fields. For index derivation use §5's mode-specific rule. MAME's shared controller returns track alone. |
| `$3` | Lead-out absolute MSF | `$0` | consensus (Geolith, NeoCD) including reply selector `$3`. The wiki table gives `$2`. |
| `$4` | First track, last track, zero pair | `$0` | consensus (Geolith, NeoCD) for fields. Geolith assumes tracks contiguous from 1. Use that supported layout. |
| `$5` | Requested track's absolute INDEX 01 MSF. Bit 3 of nibble 6 marks data. Requested BCD track is in nibbles 4–5 of the command. | Requested track's units digit | consensus (Geolith, NeoCD, FBNeo) for valid tracks. |
| `$6` | All zero. Set drive state `$C` if at or beyond lead-out. | As `$0` | consensus (Geolith, NeoCD). MAME treats 6 as track type. The wiki calls it last error. |
| `$7` | Recognition result (§5) | `$0` | compatibility response `$02` in first byte of payload in Geolith/NeoCD. On-mode semantics unknown [U-0723]. |

### 1.4 CD-DA

Play, seek and track selection determine the stream position. Audio sample
transport emits 588 signed 16-bit stereo pairs per 2,352-byte audio sector at
44,100 pairs/s. Keep a sample cursor separate from the firmware's polled
position. While paused, stopped, reading data or beyond audio lead-out, emit
silence. The demo bounds reads at lead-out and switches stream kind at track
boundaries. On pause/resume use Geolith's sector-boundary restart. A scan
updates the reported head and the reference mixer can retain its previous
audio cursor. **Project policy.** Use that cursor behavior for the demo.
Whether an actual mechanism repositions audible playback is an open test.
The exact transition, lead-out status and subcode phase are [U-0717]. The BIOS's meter reads are the current pair
with the bits of each 16-bit word reversed. Geolith uses the currently indexed pair in its
audio cache and returns zero during non-playing intervals or between cached
blocks (**single-source (Geolith)**). `ref: geolith@b165a0d:src/geo_cd.c:1046-1053`. Mixer gain, de-emphasis and final
resampling belong with S-NG-OPNB. [ECMA-130] §20 / IEC 908 (official for audio
framing), [CDDA levels], `ref: geolith@b165a0d:src/geo_cd.c:492-614,1759-1815,1829-1865`
(single-source (Geolith) for playhead and mixer rules), `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:485-562` (single-source (MAME) for
its pause and single-track CD-DA model).

**Audio-disc recognition (provisional project policy, [U-0751]).** On an audio-only
disc, take a valid `$30` with both DECEN and WRRQ set as a request to read
data. Keep the audio track's position, 75 Hz communication and lead-out,
mute the meter and mix, and feed the decoder as described in §2.3.
Latch this routing at stream selection. Clearing DECEN before Stop must not
release a fragment of music. All three BIOSes can issue a queued Play
retry after disabling the decoder. Keep the mute across Play retries and
Pause/Resume until Stop, Seek or Move to track. A new Play after Stop or
Seek without a data request, a Move to track, or a CDZ Resume after Stop
selects normal playback. FBNeo adds CD-DA only
when the decoder is in audio mode (single-source (FBNeo),
`ref: FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:5283-5286`,
[OPNB §6.2](../neogeo/ym2610.md#62-cd-da-routing-mute-and-transitions)).
The project applies that rule to audio-only recognition. The physical
mute, the phase of inserted sync and whether to apply the same gate
during mixed-mode reads remain open.

Before sync insertion (single-source, firmware on Tower of Power `cf98fe66`):
stock FRONT-SP1, TOP-SP1 and TOP-SPD ([system §8](system.md#8-firmware-inventory-and-region-rows)),
Japan, Native, Protection Off, cold boot without input, three 12-second
audio tracks. Each BIOS sets $FF0017 bit 0, programs IFCTRL/CTRL0/CTRL1
to `$E2/$A7/$F0`, then asks for `00:02:13` (LBA 13) with `$30`. The
drive returns active, track 01. No Mode 1 block arrives. First Play to first
Stop spans fields 702–1248 on Front, 702–1227 on Top and 913–1515 on CDZ
(zero-based). Front and Top issue one Play each. CDZ sends 17 including
retries. Returning `$02` instead of zero for report 7 reduced CDZ's 74
queries to one without moving either endpoint. Keep §5's protection policy
and the guest's own timeouts. These timings describe the emulator only.

## 2. Sector decoder

### 2.1 Storage and publication

**LC89515.** Sanyo specifies external 64 KiB, a 16-bit SRAM address and up to
27 complete 2,352-byte blocks. It buffers the descrambled input including
sync, header and parity. With optional C2 erasure storage it requires nine
bits per buffer entry. After input buffering, ECC and EDC run in a pipeline
and the decoder sets completion after checking the block. The NeoGeoDev
CDM3-2 report describes two 32 KiB chips and no C2 erasure correction. S15
pp. 2–3 (**official** for chip), [LC89515] (**single-source (NeoGeoDev)** for
board, [U-0718] for wiring and revision coverage).

**LC89513.** Sanyo describes the same complete 2,352-byte input blocks in
external eight-bit SRAM, programmable serial framing, pattern and interpolated
sync, one error-detection/correction pass per buffered block, a CPU interrupt
after correction and pipelined input/decoding/output. The separate output
byte port remains, while the chip combines the LC8951 control and host-side CPU
interfaces. It includes a C2 input pin. The published pin list has RA0–RA13
and RA13B, with no RA14 or RA15. S13 gives no fitted CDZ SRAM capacity or RA13B
truth table. Even interpreting RA13B as a further independent address bit
would account for only 32 KiB, absent additional board logic. Use the Geolith
64 KiB *logical model* for CDZ bring-up and keep the mask profile-specific.
A physical 64 KiB CDZ cache is **unknown**. S13 pp. 1–4 (**official** for
chip), [CDZ] (**single-source (NeoGeoDev)** for board), [U-0718].

Geolith models both profiles with a 64 KiB wrapping array and receives only
Mode 1 payload from its media adapter. When the decoder is enabled, it puts
four synthetic header bytes at the old WA followed by 2,048 payload bytes,
captures PT from old WA and advances WA by 2,352 modulo 65,536. It leaves the
other 300 bytes of each stride alone. NeoCD LLE stages one 2,048-byte payload
and translates DAC relative to PT. FBNeo stages one raw sector. MAME uses a
32 KiB address mask with synthetic header and cooked data for the usual
buffered data path. These disagree on ring capacity and visible prior contents.
Use Geolith PT/WA publication and ring geometry for the normal bring-up path.
**Single-source (Geolith)** for that path. `ref: geolith@b165a0d:src/geo_lc8951.h:37-66`, `ref: geolith@b165a0d:src/geo_lc8951.c:47-124`, `ref: neocd_libretro@b1e04c7:src/lc8951.cpp:339-381`, `ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2647-2684,3266-3303`, `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:1304-1375`.

**Evidence-preserving path.** For a mounted stream carrying original main-channel bytes, apply the Sanyo
full-block model to those sectors in both protection modes. Cooked Mode 1
can use the same placement with explicitly reconstructed fields. An initial
ordinary Mode 1 bring-up can qualify the Geolith header and payload subset
independently of the full-block path. Define PT at the first header byte (raw
byte 12), so payload begins at `PT+4` for Mode 1. Place that block's sync at
`PT−12` and all following bytes through parity after PT, using wraparound.
Latch the header from the selected input block on publication. Advance WA by
one stride when capture is enabled and retain the old readable block until
its bytes are overwritten. Under the Geolith ordinary data model the
publishable bytes are only header and payload. Geolith leaves the remaining bytes alone. The full-block placement is **project policy** derived from
S15/S13's input ordering and the Geolith BIOS convention. Physical WA/PT
phase and offset beyond the normal transfer are [U-0719]. ADR-0016 must define
how to expose this approximation and preserve a single deterministic layout
across Native and enhanced speeds. (S15 p. 3 and S13 p. 1, **official** for
byte order. `ref: geolith@b165a0d:src/geo_lc8951.c:80-103`, **single-source
(Geolith)** for PT-relative readout.)

### 2.2 Indexed register comparison

S15 pp. 4–5 is **official** for the LC89515 map. S13 p. 1 promises the indirect
LC8951 programming interface and names CDIF0/1, but has no address/bit table.
The LC89513 column is the *CDZ demo subset* (**single-source (Geolith)**),
with extension semantics **unknown**, [U-0720]. The Mega CD column compares
both [S-MCD-CD](../../../crates/top-core/src/mcd/cdd.rs) and its implementation (MCD reference above,
`cdc.rs:148-161,184-287,295-387,389-424`). Geolith models one decoder register
bank for all boards, at `ref: geolith@b165a0d:src/geo_lc8951.c:127-247`.

| Index | LC89515 read / write | LC89513 CDZ demo | Mega CD LC8951 spec and code |
|---|---|---|---|
| AR | Select low four bits | Same selector | Same low four bits in the board's combined destination/selector access. |
| `$0` | COMIN command FIFO / SBOUT status FIFO | Read 0, ignore write as Geolith does on both profiles | Spec covers host command/status FIFOs. Code returns `$FF` for the non-strict read and leaves writes unsupported. |
| `$1` | IFSTAT / IFCTRL | Same visible handshake subset | Same bit assignments. Code models pending decode and data end, busy and enable. DOUTEN clear terminates its transfer path. |
| `$2` | DBCL / DBCL, count bits 7–0 | Same | Same byte count minus one. |
| `$3` | DBCH / DBCH, count bits 11–8, high read nibble repeats `/DTEI` in S15 | Use Geolith's low nibble, zero high nibble | The MCD spec gives terminal-borrow sign extension. Code decrements DBC through 16-bit borrow and exposes its upper byte. |
| `$4` | HEAD0 minute or file / DACL | BCD minute or zero / DAC low | Same mux and source register. Code picks the latched head or subhead. |
| `$5` | HEAD1 second or channel / DACH | BCD second or zero / DAC high | Same mux and source register. Physical MCD SRAM uses the low 14 address bits. |
| `$6` | HEAD2 frame or submode / DTTRG | BCD frame or zero / start with DOUTEN set | Same logical operation. MCD code starts its timed byte path, checks destination and busy, and forces the DMA address even (it does not reject a misaligned one). |
| `$7` | HEAD3 mode or coding / DTACK | Mode 1 or zero / clear transfer-end request | Same logical mux and acknowledgment. |
| `$8` | PTL / WAL | Same | Same register split. Code rejects WA writes while enabled and buffering. |
| `$9` | PTH / WAH | Same | Same split and write restriction. |
| `$A` | WAL / CTRL0 | Same read. Geolith write chiefly gates decode on DECEN | Same read. Code uses WRRQ, mode/form and ECC controls, and clears decode pending on disable. |
| `$B` | WAH / CTRL1 | Same read. Write selects header mux and status mode bits | Same read and standard controls. Code uses the subheader and mode/form/check fields. |
| `$C` | STAT0 / PTL | Geolith reports `$80` on ordinary Mode 1 / set low byte | Same split. Code evaluates EDC and reports failure, with supported corrections. |
| `$D` | STAT1 / PTH | Geolith reports zero / set high byte | Same split. Code does not model C2 erasures. |
| `$E` | STAT2 / CTRL2 | Geolith reflects programmed mode/form and ignores the write. CDIF0/1 locations unknown | STAT2 previews next raw mode/form and reports current decoder mode/correction inhibition. MCD LC8951 baseline leaves the write unassigned and code reports it unsupported. |
| `$F` | STAT3 / RESET | Read releases `/DECI` per Geolith. A write resets internal state | Same roles. Code also expires valid status on a timer and preserves the gate destination/address across a chip reset. |

Geolith holds AR=0 on ordinary data accesses, increments 1–E, and wraps F to
1 on read. Reset write F ends at AR=0. NeoCD and the wiki use F→0 and hold
zero. FBNeo counts through zero and increments after reset. Retain the
Geolith rule for the demo. F→1 is **single-source (Geolith)**, and physical
chip wrapping and cold/soft reset are [U-0720]. Reset values for the Geolith
shim include WA=`$0930`, PT=0, flags idle `$FF`, zero data ring and zero
header/status. NeoCD starts WA at the same value and initializes its header
from LBA 0. MAME starts its buffer pointers differently and FBNeo initializes
invalid status. `ref: geolith@b165a0d:src/geo_lc8951.c:120-179,228-247`,
`ref: neocd_libretro@b1e04c7:src/lc8951.cpp:51-85,251-265`, `ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2703-2715,3315-3336,3397-3431`,
`ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:627-653`, [LC89515].

### 2.3 Controls, errors and interrupt boundary

| Register | Chip-level meaning and evidence |
|---|---|
| IFSTAT | Bits 7→0 are active-low command, data end, decode complete, fixed one, data busy, status busy, data enable and status enable (S15 p. 4, **official**). |
| IFCTRL | Bits 7→0 enable command/end/decode interrupts, control command break and data/status waits, then enable data and status output (S15 p. 5, **official** for decode. See MCD §§ indexed port and host transfers for LC8951 wait polarities). |
| CTRL0 | Decode enable (7), correction of detected errors (5), auto form (4), erasure RAM request (3), buffer write request (2) and Q/P correction requests (1/0). Use S15's R10 table for LC89515. The wiki calls bit 6 an EDC request, while the S15 register table has no such named field, [U-0720]. |
| CTRL1 | Sync insert/detect, descramble, correction writeback, mode, form, mode check and header/subheader selection (bits 7→0, S15 p. 5, **official**). |
| CTRL2 | S15 adds BCKSL input edge selection, DLAEN to finish buffering at the next sync when WRRQ drops, and STENCTL/STENTRG to publish a group of status bytes. S15 pp. 4–5 (**official**). Geolith ignores the write. Retain that demo behaviour for serial input/status extensions pending [U-0720]. |
| STAT0 | Check passed, illegal sync, missing sync, long block, short serial word, short block, erasure, uncorrectable (bits 7→0, S15 p. 4, **official**). |
| STAT1 | Minute, second, frame and mode erasures (bits 7–4), then erasures in the four subheader fields (bits 3–0, S15 p. 4, **official**). |
| STAT2 | Raw mode field in bits 7–4, decoder mode in bit 3, correction inhibited in bit 2 and raw form field in bits 1–0 (S15 p. 4, **official** for names). Geolith instead reflects CTRL1 mode/form through the AUTORQ selection, no preview. |
| STAT3 | Active-low validity, long serial word and corrected block (bits 7–5, S15 p. 4, **official**). Geolith publishes zero, with no validity expiry before the next block. |

S15 documents separate header/subheader latching and Mode 1/Mode 2 Form
1/Form 2 support. Mode 1 raw offsets 12–15 are MSF and mode. XA uses duplicate
four-byte subheaders at 16–19 and 20–23, each describing file, channel,
submode and coding. The published LC8951 manual gives per-byte duplicate selection. Use the first
copy unless its C2 erasure is set, then the second. Flag an erasure if both
are marked (MCD § decoder controls, **official** for LC8951). Exact LC89515/13 duplicate preference and
status under conflicting unflagged copies are [U-0721]. In the Mode 1 demo the
header mux gives zero for the subheader, agreeing with NeoCD. Mode 2 is outside
the initial importer capability (§4). S15 pp. 1, 3–5 and [ECMA-130]/[ECMA-168]
(**official** for format/chip), `ref: geolith@b165a0d:src/geo_lc8951.c:80-118,138-165`,
`ref: neocd_libretro@b1e04c7:src/lc8951.cpp:124-136,339-373` (**consensus**
for normal Mode 1 demo readout).

Keep raw input, CRC result and corrected bytes separate. In a protection
read that bypasses correction, return supplied data as-is at the decoder
boundary. For ordinary EDC/ECC-enabled reads, preserve the original frame for
evidence and allow correction of the delivered copy per the programmed
controls. Treat C2 erasures as unknown unless supplied by a trace or fixture.
Synthetic Mode 1 inputs can exercise deterministic EDC pass/fail, one
correctable P/Q error and failure beyond the supported correction subset.
Geolith and NeoCD set `STAT0=$80` regardless of payload integrity. That preset
applies to ordinary valid Mode 1 bring-up and cannot establish flags for a
malformed sector. Geolith ignores WRRQ for ordinary payload publication.
Gate the evidence-preserving path on the decoder's buffering controls. Exact
mode transitions, flag validity and no-write monitor timing remain [U-0721].
S15 p. 3 and S13 p. 1 (**official** for correction/IRQ pipeline), `ref: geolith@b165a0d:src/geo_lc8951.c:76-118`, `ref: neocd_libretro@b1e04c7:src/lc8951.cpp:339-373` (**consensus** for preset status
only).

Decoder publication clears `/DECI` in IFSTAT. The demo observes this new
pending state after publishing, then requests board vector 21 if DECEN, DECIEN and the decoder mask permit
it. A communication event requests vector 22 through its own masks and enable.
Reading STAT3 releases the chip’s request. Geolith clears interrupt delivery
at CPU acknowledgment and keeps a separate board-visible acknowledgment
status, which the board write clears. S-NGCD-SYS owns that arbitration. DOUTEN plus DTTRG enables the
transfer endpoint. On completion Geolith advances DAC by `DBC+1`, zeroes DBC,
sets idle `/DTBSY` and asserts `/DTEI`. DTACK releases `/DTEI`. The reference
does not route that completion flag as another decode IRQ. NeoCD samples
pending before publication, uses different STAT3 handling and leaves DTEI
unchanged when ending the transfer. MAME's DTEI assertion is conditional and
its Neo CD callback differs. These are **single-source (Geolith)** where they
diverge. The LC89513 `INT` output, transfer strobes and one-pass completion
are **official** at the chip. Board-level DTEI routing, exact DECI lifetime
and ordering remain [U-0722]. `ref: geolith@b165a0d:src/geo_cd.c:1075-1091,1793-1813`,
`ref: geolith@b165a0d:src/geo_m68k.c:1342-1359`,
`ref: geolith@b165a0d:src/geo_lc8951.c:114-117,155-165,193-204,236-247`,
`ref: neocd_libretro@b1e04c7:src/lc8951.cpp:168-174,376-381`,
`ref: neocd_libretro@b1e04c7:src/timergroup.cpp:165-213`, `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:1256-1301`, S15 p. 3, S13 pp. 1–4.

**No input sync during audio-disc recognition.** [S] §§11.12–11.13,
12.7–12.7.2 (pp. 44–49, 64–65, Appendix E pp. 104–108, **official** for
LC8951) distinguishes sync hunt (SYDEN only) from protected sync (SYDEN
and SYIEN). In protected sync the internal counter supplies a boundary
every 2,352 bytes. If no pattern arrived by word count 1,175, set STAT0
bit 5 (NOSYNC). S p. 65 explicitly identifies NOSYNC on successive decoder
interrupts with SYDEN set as the case of absent CD-ROM/CD-I data. ILSYNC
requires a detected pattern at the wrong phase. Insertion supplies timing
and preserves the input bytes in the sync field. S15 pp. 1, 3–5 and S13
p. 1 (**official**) specify LC8951 compatibility, programmable interpolation,
complete block buffering after descrambling and an interrupt on completion.
Applying S's no-sync rule to both successors is an **inference from those official sources**.
Neither the ordinary Mode 1 paths in §2.1 nor the Mega CD implementation
establishes this case. MCD `cdc.rs` at `70610215`, `finish_block`, consumes
already framed input without testing SYIEN/SYDEN.

**Project policy.** For the §1.4 audio-only data request with DECEN, WRRQ
and SYIEN still set, use the end of each 588-pair frame as the inserted
boundary, even on CDZ. Feed the original audio bytes to the decoder before
mix gating. With DSCREN, XOR bytes 12–2351 with the [ECMA-130] §15,
Annex B sequence (pp. 16, 31, **official** for the scrambling transform).
Use normal SRAM, HEAD, P/Q and EDC processing and /DECI acknowledgement.
Do not invent a Mode 1 header or successful CRC. Keep input phase, the first
valid completion after enabling, and mid-block false syncs open [U-0751].

**Firmware check (single-source, Tower of Power traces).** Repeat §1.4
with three 12-second stereo tones (440, 660, 880 Hz), starting at power-on.
On `70610215`, all three BIOSes write board mask `$0550` and
IFCTRL/CTRL0/CTRL1 `$E2/$A7/$F0`. This enables DECI, streaming P/Q with
WRRQ, protected sync, descrambling and writeback in Mode 1. They poll
drive reports 0, 1, 2 and 6 without reading the decoder during the wait.
With insertion, each reads IFSTAT and acknowledges the first completion
via STAT3. Each then checks STAT1 and HEAD on 512 blocks, rewriting CTRL0
after each group of 64. No STAT0 reads occur. All three clear DECEN before
a final queued Play reaches the drive. On the Puzzle Bobble data disc,
the Top BIOS reads STAT0–3 and programs a transfer after HEAD
reaches `00:02:16`, Mode 1. No evidence supports a STAT0 value that
immediately ends the audio probe. Leave retries and Stop to the firmware.

First Play to first Stop, zero-based fields, with the same settings as
§1.4. These timings describe the emulator only.

| Stock BIOS | Before (`70610215`) | With insertion (epoch 9) | Play commands with insertion |
|---|---|---|---|
| Front | 702–1248 (546) | 702–1112 (410) | 9 |
| Top | 702–1227 (525) | 702–1112 (410) | 9 |
| CDZ | 913–1515 (602) | 913–1327 (414) | 20 |

**Normal sector read at the decoder boundary.** After DECI, the guest can
read HEAD for address/mode, then PT to locate that block. For a full Mode 1
payload transfer it programs DAC=`PT+4`, DBC=`$07FF` (2,048 bytes minus one),
enables data output, and triggers the transfer. Reading STAT3 and writing
DTACK acknowledge different chip flags. Exercise an indexed walk through
HEAD, PT, WA and STAT, followed by a transfer that crosses the ring wrap.
Independently exercise STOP and PLAY across an idle exchange and leave enough
emulated time for the response half before checking the next status. Use
S-NGCD-SYS for the board-side DMA and vector timing. `ref: geolith@b165a0d:src/geo_lc8951.c:88-103,127-165,187-204,236-247`,
`ref: neocd_libretro@b1e04c7:src/lc8951.cpp:339-381` (**consensus** for the
ordinary Mode 1 payload transfer shape).

**Reuse boundary for ADR-0016.** Share sector format, deterministic EDC and
P/Q helpers, index/mask-independent byte storage primitives and CD time/address
conversions where they preserve each test suite's observations. A register
layout can share constants for the common subset. Keep decoder profiles
explicit for extent, offset, addressing and reset/wrap, write and monitor
controls, transfer termination, status and IRQ timing. The existing MCD CDC
embeds Sega gate destinations, word staging, timing and a 14-bit RAM mask.
Use a separate NGCD board adapter and transfer scheduler. A wholesale reuse
of MCD CDC changes observable behaviour on both systems. [MCD decoder
spec](../../../crates/top-core/src/mcd/cdd.rs), `cdc.rs:109-179,295-387,389-436` at the pinned MCD
revision. This is a project design conclusion.

## 3. Timing and the owner speed question

| Event | 1× front/top | 2× CDZ | What can constrain it |
|---|---:|---:|---|
| Successive data sectors in a sustained read | 75/s (13⅓ ms) | 150/s (6⅔ ms) | 150 or 300 KiB/s of Mode 1 payload, 176,400 or 352,800 raw bytes/s. |
| Sector address units | 75 MSF frames per address second | Same | Address labels, even when 150 sectors arrive in one emulated second. |
| Drive communication at idle | Nominal 64 exchanges/s in Geolith | Same | Separate board enable and guest service. |
| Drive communication while reading | 75 exchanges/s in Geolith | 150 exchanges/s in Geolith | Geolith couples it to data delivery, with decoder first and communication second at the same tick. |
| Drive communication while playing CD-DA | 75 exchanges/s in Geolith | Same | Sanyo storage rate and CPU copy time do not determine audio time. |
| CD-DA | 75 sectors/s, 44,100 stereo pairs/s | Same | 588 pairs per sector. Pause freezes the drive position. |

Data and audio cadence are the baseline in §0. Active communication coupling
and phase are **single-source (Geolith)** across all references. NeoCD's idle
constant is 64.64 Hz, also with a single timer. The top-loader logic trace
supports roughly 64 Hz for the exchange it shows. MAME's shared timer uses
75 Hz for communication and reading and dispatches communication first.
FBNeo calls decoder work and then runs four 68000 cycles before communication
when both masks allow it. The pinned FBNeo source defines its 225 Hz CDZ
scheduler branch. These are models, with physical cross-phase and lid/idle
transitions tracked in [U-0715] and [U-0722]. `ref: geolith@b165a0d:src/geo_cd.c:231-234,1759-1815`, `ref: neocd_libretro@b1e04c7:src/timer.h:13-35`, `ref: neocd_libretro@b1e04c7:src/timergroup.cpp:165-213`, `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:1117-1152`, `ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:100-104,4712-4738,4929-4933`, [Drive control].

Geolith's divider constants are 375,000/320,000/160,000 ticks on its
24 MHz basis. Its accumulator carries elapsed ticks across command or rate
changes, drains due ticks, publishes a data block before advancing head LBA,
then offers the communication IRQ. NeoCD arms the next callback at its
current period and samples IRQ state before publishing. **Project policy.**
Use an integer/rational time conversion from the selected board's time domain,
with the nominal rates above, carry elapsed phase across mode changes for the
Geolith baseline, and keep each event distinguishable in traces and saved
state. Timestamp the 68000 control strobe, nibble response, sector arrival,
publication, IRQ assertion and acknowledgment, transfer completion and
sample edge. ADR-0016 owns rounding and tiebreaks against S-NGCD-SYS, and
must avoid coupling audio samples to the data clock. `ref: geolith@b165a0d:src/geo_cd.c:231-234,1759-1815`, `ref: geolith@b165a0d:src/geo.c:797-808`, `ref: neocd_libretro@b1e04c7:src/timergroup.cpp:165-213` (single-source per model).

### 3.1 Seek, latency and practical CDZ gains

| Reference | Seek and first-sector model | Load acceleration |
|---|---|---|
| Geolith | Play immediately commits the target, and a sector waits for the next due read event. Seek commits the head position immediately and gives one seek response before paused state. No distance, spindle or rotational term. | Optional busy loops become `STOP` plus padding. Universe system type disables that option. Skip Loading runs extra emulated frames in one host callback until 20 decoder-quiet frames. Optional DMA length correction also changes firmware bookkeeping. Ordinary transfers have their own DBC bound even with that option disabled. |
| neocd_libretro | Play immediately moves the media cursor, with decoder delivery on the periodic timer. Seek `$40` stops the stream and reports seek/paused without moving the cursor. | LLE CD Speed Hack patches polling sites to the core’s intercepted instruction that yields the current CPU slice. The disc timer keeps its nominal schedule. Current V2 option defaults are Speed Hack Off, Skip Loading On. Skip Loading runs additional emulated frames and suppresses audio presentation while decoder activity continues. Its separate HLE fallback directly loads files and is outside this LLE comparison. |
| MAME | Shared Mega CD controller immediately commits Play/Seek target and uses a fixed 75 Hz timer. It models some CPU idle costs on board DMA. | The pinned driver has no NGCD data multiplier, BIOS STOP toggle or loading-screen skip. Global host throttling is outside the drive. |
| FBNeo | Play is immediate. Command 4 pauses. Sector work is tied to the CDZ timer. | Source-selected 225 Hz CDZ tick and separate Super Speed option that runs extra frames during data I/O. It also has sector/DMA compatibility workarounds. |

Evidence is **single-source** per implementation: `ref: geolith@b165a0d:src/geo_cd.c:492-545,740-785,816-841,1912-1978`, `ref: geolith@b165a0d:libretro/libretro.c:775-802,1151-1172`, `ref: neocd_libretro@b1e04c7:README.md:69-77`, `ref: neocd_libretro@b1e04c7:src/bios.cpp:52-53,78-85,209-279`,
`ref: neocd_libretro@b1e04c7:src/m68kintf.cpp:140-150`, `ref: neocd_libretro@b1e04c7:src/cdromcontroller.cpp:199-243`, `ref: neocd_libretro@b1e04c7:src/libretro.cpp:270-299`, `ref: neocd_libretro@b1e04c7:src/libretro_bios.cpp:109-143`, `ref: neocd_libretro@b1e04c7:src/hlebios.cpp:581-607`, `ref: neocd_libretro@b1e04c7:src/libretro_variables.cpp:173-179,205-210`, `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:485-526,1117-1152`, `ref: mame@7713cf7:src/mame/snk/neogeocd.cpp:527-544,600-636,1082-1113`, `ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2879-2913,4929-4933,5283-5296`,
`ref: fbneo@c6e0c69:src/burn/drv/neogeo/d_neogeo.cpp:1040-1048`.

The CDZ's 2× data stream halves the ideal transfer time for a contiguous
extent. It does not halve the time spent issuing file requests, seeking,
copying bytes to their destination or waiting on screen transitions. The
wiki quotes fixed and per-file costs and rough whole-disc seek bounds. Its
figures lack a board/firmware trace suitable for a drive timing constant.
Sanyo rates LC89513 at double and quadruple CD input speeds with appropriate
clock and RAM. That says nothing about a particular SNK firmware's sustained
service ceiling. Model immediate seek plus next-sector phase for the demo. Track physical seek/TOC/spin-up curves to [U-0724]. S13 p. 1 (**official** for
chip), [CDZ], [Loading time] and [Razoola interview] (**single-source** each
for qualitative board/loading observations), source citations above for models.

### 3.2 Safe speed selection and qualification

**Project policy.** Offer native speed only at first. `1× native` means 75/s
for front/top and 150/s for CDZ. No source establishes an above-native lossless
ceiling for a specific unpatched BIOS on a timed DMA implementation. In
particular MAME's working 75 Hz CDZ path and FBNeo's 225 Hz compatibility
scheduler cannot establish either an upper or lower lossless bound for all
BIOSes. The owner's FMV run consumed about 9,020 sectors near frame 1,800 in
MAME's CDZ machine at an intended 75 sectors/s. Its application-level ring
pauses at 128 sectors and resumes at 48. This is a useful stress fixture,
and is **single-source (owner, emulator-measured)**. It does not qualify 2×
data delivery or unmodified BIOS service time. FMV player `docs/benchmarks.md:19-39` and
`docs/architecture.md:71-86`.

| Firmware family on a supported board | Initial exposed rate | Candidate tests in order (multiples of that board's native data rate) |
|---|---:|---|
| Original FRONT-SP1 | 75/s | 1.25× (93.75/s), 1.5× (112.5/s), 2× (150/s) |
| Original TOP-SP1 and later TOP-SP1 variants | 75/s | Same candidates, qualify each firmware hash and board combination independently |
| Original CDZ TOP-SPD | 150/s | 1.25× (187.5/s), 1.5× (225/s), 2× (300/s) |
| Universe BIOS CD (each supported hash and board) | Native board rate | Same candidate ladder for each board. Keep the two stock ceilings independent |

These rates are unpaced test candidates. The separate flow-controlled
2×, 4×, 8× and As fast as possible choices follow the enhancement policy
in [ADR-0016](../../adr/0016-neo-geo-cd-family.md#amendment--flow-controlled-fast-cd-2026-12-12).
Expose an unpaced candidate only after sustained and
adversarial tests pass for that exact board and BIOS hash. Select a conservative
point at or below the measured failure threshold with slack across phases and
workloads. Universe BIOS's reported copy improvements and sector-check setting
are firmware behaviour. [System ROM], [Razoola interview], M-NGCD plan,
[U-0725].

The useful limit is the slower of production and consumption under a finite
ring, plus the time between requests. A 64 KiB ring holds 27 complete raw
strides before new bytes overlap old bytes. The live notification and PT
register can already be replaced at the *next* publication. Pending is a
latch, so two sectors can coalesce into one service even though the old
bytes survive. Measure decode publication → IRQ service → PT capture → last
required transfer byte and copy completion separately. At 75 and 150/s,
a one-publication deadline is 13⅓ and 6⅔ ms respectively. At 225/s it is
about 4.444 ms. At 300/s it is 3⅓ ms. A service bound of `L` seconds and native
rate `R` gives a necessary one-deep condition `multiplier × R × L < 1` for the
path that consumes one publication per IRQ. CPU/DMA overlap and guest buffering
can change which milestone is the deadline. The formula bounds the model. The deadline still needs measurement. `ref: geolith@b165a0d:src/geo_lc8951.c:88-117`, `ref: geolith@b165a0d:src/geo_cd.c:169-185,1793-1813` (**single-source (Geolith)**
for storage/notification structure), S15 p. 3 (**official** for chip capacity).

Scale only delivery of data sectors in the speed enhancement. For native
mode preserve the reference's communication schedule. For enhancement mode
keep communication at the native mode's rate even if its phase now differs
from publication. Keep the same seek model, time for register strobes, DMA
and CPU copies, and audio clock in both modes. Keep these knobs independent
so a future measured seek model can replace one of them. Trace native mode
without artificial ready/ack pacing. If enhancement introduces consumer
backpressure, retain the unread sector and head address until eligible, cap
buffered work, deliver it on an eligible future tick, and avoid a catch-up
burst. That pacing changes the guest-visible timeline and needs an explicit
registered policy. An overrun test must also run with pacing disabled. Record
policies and properly resolved rates in savestates, movies and netplay, and
have ADR-0016 specify integrity admission under ADR-0005. M-NGCD plan
(D4), [U-0725].

Proposed acceptance tests (a later implementation assignment):

1. Run a synthetic disc with thousands of consecutively numbered data sectors,
   wrapping the decoder buffer repeatedly. Load through the real BIOS, then
   compare a destination digest and the complete published and consumed LBA
   sequences. Exercise small files, multiple file types, and same- and
   different-position requests in the BIOS. For each profile record wall time
   separately from emulated time, the complete firmware/media hashes and
   option state, then repeat with host throttling changed.
2. Exercise IRQ mask holds, long competing interrupts, phase around a sector
   boundary, transfers in flight, wrap, explicit pause/resume, track changes
   and save/restore before acknowledgment. Compare earliest overwrite versus
   final consumer use, decoder-latch coalescing versus dropped DMA bytes,
   retried reads and lead-out. Force starvation to distinguish a paced hold
   from ring overwrite. Require zero unexpected missing/duplicate sectors at
   each exposed rate and stable state and audio digests across restores.
3. Run audio-only and mixed-mode fixtures with known sample ramps and track
   boundaries. Require unchanged sample count, pitch, pause/seek position and
   CD-DA digest for a fixed audio-only emulated interval at every data speed.
   Run the owner's FMV and CD-DA homebrew after the synthetic probes. Exercise
   CD player track skip, and report retail boot-to-load time separately from
   sustained throughput. FMV player `docs/architecture.md:71-86` and Hong Kong 97 `docs/verification.md:26-29`.

## 4. Disc media contract

Each sector is on a normalized timeline with track type, track/index,
INDEX 01 origin, stored and virtual gaps, control bits and lead-out. For
M-NGCD's initial integration, use one Mode 1 data track at track 1 followed by
zero or more CD-DA tracks, or an audio-only layout. Maintain a conventional
absolute 150-frame program origin and distinguish LBA from importer absolute
frames. Keep host decompression latency outside emulated time. [Burning CDs]
(**single-source (NeoGeoDev)** for supported game-disc layout), [ECMA-130]
(**official** for frame/address conventions), [disc-media](../../../crates/top-content/src/disc/stream.rs)
for current project transport.

| Source | Preserved by the format / current import | What this can establish |
|---|---|---|
| Raw CUE/BIN `MODE1/2352` | All 2,352 supplied main-channel bytes, including sync, header, EDC, reserved bytes and P/Q error-correction parity. CUE gives declared indices, gaps and control flags. An ordinary 2352 BIN supplies no 96-byte subcode. The repo preserves raw header anomalies and generates position P/Q from the layout. | A mismatch of supplied bytes and expected EDC/ECC, or an unusual header, is observable. A valid sector still may come from a rip already corrected upstream. Explicit CUE indices can carry a position-index pattern without any original Q CRC or lead-in. |
| Cooked CUE/BIN/ISO `MODE1/2048` | User bytes only. Construct consistent Mode 1 sync, BCD header, EDC/reserve/ECC and ordinary position P/Q. A formerly malformed byte in the user field can still be present. | ISO filesystem and supplied user bytes. The source cannot establish original parity, flags, whether the drive corrected it, or subcode outside declared layout. |
| CHD v5, `MODE1_RAW` or `MODE1` | 2,448-byte CHD units contain a main-channel field and a 96-byte subcode field. Interpret per track metadata. `MODE1_RAW` preserves the input raw main channel. `MODE1` authoring supplies only the cooked user bytes. The loader reconstructs the rest. Use the metadata for pregaps/postgaps and skip hunk/track padding. | A raw CHD can preserve exactly the malformed main-channel bytes of its source. Its CD codec can omit/regenerate verified sync/ECC, so malformed ECC does not disappear merely because of compression. Authoring from a cooked/corrected source cannot recover what was lost. |
| CHD `RW`, `RW_RAW`, `NONE` | Current importer unpacks channel-major `RW`, keeps packed `RW_RAW`, and synthesizes P/Q for `NONE`. For stored subcode, current `merge_sub` keeps stored P/Q with valid Q CRC, otherwise replaces P/Q with synthesized position and keeps stored R–W. CHD track metadata represents INDEX 00/01. Higher index positions require preserved Q or extra evidence, unlike explicit CUE indices. | Valid supplied Q can carry original index transitions and CONTROL. Bad Q cannot be observed through current normalized frames. 96-byte field capacity or zero-filled subcode alone is no evidence of an original Q stream. |
| CD-DA | 2,352 audio bytes per raw sector, normalized to 588 stereo pairs. Board playback uses the normalized audio timeline, including stored/virtual gaps where represented. | Sample values and track boundaries. The guest can play audio with synthesized ordinary Q when metadata suffices. |

Format evidence: [ECMA-130] §§14–15, 20 and Annex C (**official**),
`ref: mame@7713cf7:src/lib/util/chdcodec.cpp:344-389,423-451` (single-source
(MAME) for codec behaviour), [chdman]. Current importer at `c08cb917`:
`crates/top-content/src/disc/cue.rs:53-81`, `model.rs:32-55`,
`import.rs:1156-1192`, `chd.rs:350-392,466-482,591-695`, and
[disc-content](../../../crates/top-content/src/disc/mod.rs). The importer accepts Mode 1 and audio
for CUE/CHD. Plain Mode 2, XA, rips carrying C2 flags, CD-R ATIP, a physical
lead-in, and ordinary raw 2448-byte BIN as a CUE track are beyond this demo.
Keep missing evidence explicit. CD-ROM ECC P/Q parity is distinct from CD
subchannels P and Q.

**Project policy.** The protection path needs provenance at the individual
sector or range: supplied versus reconstructed main-channel bytes, supplied
valid or invalid Q versus layout-derived Q, and explicit layout indices
versus synthesized index defaults. Full byte preservation for invalid stored
Q requires an NGCD evidence view alongside the existing merged Mega CD view.
Keep supplied raw headers and anomalous bytes available to decoder modes that
read them. A raw header/EDC mismatch alone is insufficient to identify either
an original pressing or an intentional malformed sector. Include the consumed
evidence view in media identity when it affects guest results. [U-0726].

## 5. Owner question — copy protection

### 5.1 Three observable checks

1. **Drive recognition.** The firmware asks TOC report `$7`. Geolith and NeoCD
   reply with payload first byte `$02`, irrespective of sector evidence.
   FBNeo returns `$0F` for Twinkle Star Sprites and `$02` otherwise. Its source
   mentions `$02`, `$05`, `$0E` and `$0F` as accepted values. MAME's temporary
   controller lacks a dedicated report `$7` branch. Native generation of the
   code from the disc, and the operations behind the extra command bytes in
   §1.2, remain **unknown** [U-0723]. `ref: geolith@b165a0d:src/geo_cd.c:474-480,617-625`, `ref: neocd_libretro@b1e04c7:src/cdromcontroller.cpp:171-179,309-322`, `ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2857-2875`, `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:326-338` (single-source per model).
2. **CDZ firmware boot check.** The reported TOP-SPD path reads whole sectors
   for `CPY.TXT`, `BIB.TXT` and `ABS.TXT` into consecutive 2 KiB work areas.
   The wiki reports a 16-bit additive checksum beginning after the stored
   first word in the check record and a `NEO-GEO` NUL-terminated marker before
   its flags. It describes deliberately malformed contents with a checksum
   for the *corrected* result. Equality can reject the copy. A likely
   prerequisite is reading the original altered contents with correction
   bypassed. The available wiki description gives an ambiguous checksum end
   and is inconsistent about a record at the start versus appended to
   copyright text. It cannot determine exact extents and ECC controls for
   every pressing. Keep the BIOS's own decisions in guest code. The flag byte
   selects a region check (bit 0, with a special failing console mode 5), an
   auxiliary-sector read into a cleared scratch area (bit 1), and a flag
   visible to the game (bit 2). The firmware calls disc-supplied 68000 logic
   following the flags and region byte and treats a nonzero result as
   failure. The reported `track XX+3` does not identify a reproducible LBA
   rule. Art of Fighting 3 is the worked example for the flag and callback
   path. **Single-source (NeoGeoDev)** for the BIOS algorithm. Independent
   historical patch reports support the failure symptoms. Exact extents,
   ECC switch, region/mode values and additional-sector mapping are
   [U-0727]. [Copy protection], [Strider], [Patch catalogue].
3. **Game-side checks after boot.** The game can stop later, including in
   attract mode. Geolith simulates a rising data-track position index in
   report `$2`: `min(99, 1 + floor(data_lba / 300))` for its zero-based
   disc LBA, encoded as BCD. FBNeo contains the same four-second calculation on the image-position
   branch before the first track address. Its other branch returns index 1. NeoCD reads the represented index
   and contains a comment with a different example formula. Exact physical
   index origins, reached values and other game-side checks are still
   [U-0728]. The position-index workaround is emulator behaviour. The
   reported auxiliary data and firmware flags could serve additional checks.
   Fatal Fury 3 is a concrete later failure in two MAME software-list entries.
   **Single-source (Geolith)** for the selected compatibility formula where
   sources differ. **Single-source (MAME)** for the reproduction. `ref: geolith@b165a0d:src/geo_cd.c:404-430`, `ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2786-2798`, `ref: fbneo@c6e0c69:src/intf/cd/cd_img.inc:1739-1748,1784-1819`, `ref: neocd_libretro@b1e04c7:src/cdromcontroller.cpp:101-113`, `ref: mame@7713cf7:hash/neocd.xml:530-555`, [Copy protection], [Patch catalogue].

### 5.2 Boards, BIOSes and affected titles

TOP-SPD on the CDZ is the firmware with the documented advanced boot check.
Original FRONT-SP1 and TOP-SP1 generally accept ordinary properly mastered
CD-Rs. NeoCD patches recognition branches in all three families. This
establishes that its emulator needs accommodations in those paths, and
leaves the scope of any factory front/top recognition check unresolved.
A game-side check runs in the title's program and can be affected by BIOS and
drive reports even on a board without TOP-SPD. Strider reports that their copies
worked on their top loader. This is a witness for that board and media set,
while exact firmware/game/pressing combinations are [U-0728]. Universe BIOS
CD runs on front/top/CDZ per its author. Its documented sector-check
suppression option can weaken guest checks independently of the emulator's
setting. Preserve that firmware behaviour and report its implications for
On-mode and integrity, including any claim that a particular Universe
configuration enforces the stock check. [System ROM], [Copy protection],
[Strider], [Razoola interview], [Universe BIOS], `ref: neocd_libretro@b1e04c7:src/bios.cpp:72-75,102-105,120-123,209-279`, `ref: mame@7713cf7:src/mame/snk/neogeocd.cpp:1125-1176` (**single-source** per report).

Reported title groups, **single-source (NeoGeoDev/Strider)**, derived from the
shared historical list and a pressing-by-pressing audit remains open. Use content hashes for any title-specific policy.

| Reported checks | Titles |
|---|---|
| CDZ boot and in-game | Art of Fighting 3 (Strider also lists the Japan box set), Real Bout Fatal Fury, Real Bout Fatal Fury Special, Real Bout Fatal Fury 2, The King of Fighters '96, '96 Neo Geo Collection, '97, '98 and '99, The Last Blade and The Last Blade 2, Samurai Shodown III, IV and RPG |
| CDZ boot only | Breakers, Ironclad/Brikin'Ger, Pleasure Goal/Futsal, Magical Drop II, Metal Slug 2, Neo Drift Out, Neo Turf Masters, Ninja Master's, Ragnagard, Stakes Winner and Twinkle Star Sprites |
| CDZ boot list discrepancy | Strider lists Metal Slug. The wiki instead lists Metal Slug X. Treat the identity and affected pressings as open [U-0728]. |
| In-game only | Fatal Fury 3, The King of Fighters '95, Neo Geo CD Special, Robo Army, Soccer Brawl and Super Sidekicks 3 |

**Catalogue coverage.** The [Redump SNK – Neo Geo CD DAT](http://redump.org/datfile/ngcd/) (2026-05-06, single-source catalogue metadata) identifies 24 distinct track-1 programs for the two groups with reported in-game checks. OPT-RULES uses those raw SHA-1 values for position-index rules on stock FRONT-SP1 and TOP-SP1, and on stock TOP-SPD for the combined boot and in-game group. A catalogue match identifies the program. Individual rows carry their runtime verification status. Generic CDZ recognition also applies to the boot-only group. The CDZ boot-record overlay derives its LBA from root `CPY.TXT` with a known first-sector digest and requires the observed recognition and decoder-mode sequence (U-0727).

**Protection Removed sets.** The documented patch types change the protected
`CPY.TXT` sector's checksum outcome and sometimes its embedded conditionals,
or change a loaded `.PRG` routine so gameplay does not execute its later
originality check. Some types can be applied independently. ISO rebuilds may
also change layout, indices and EDC/ECC. This describes published methods,
with no claim about the unnamed contents of a specific release. The patch
catalogue describes distinct CDZ and in-game patches for particular source
revisions. The patch inventory and exact differences remain open. [U-0729]. [Copy protection], [Strider], [Patch catalogue] (**single-source**
per documentation report).

### 5.3 Reference behaviour and implementation choices

| Reference | Compatibility behaviour and limits |
|---|---|
| Geolith | Fixed recognition `$02`, synthetic position index and a conditional first matching sector substitution in each decoder-reset epoch. The substitution changes a payload byte before it reaches the buffer while STAT0 reports successful decode. No evidence that this reproduces the physical malformed sector. |
| neocd_libretro | With a real BIOS it patches recognition branches for front/top/CDZ unconditionally when the signatures match, with separate optional speed patches and selected firmware checksum patches. `$7` is also fixed at `$02`. Its data path extracts 2,048 payload bytes and `$2` uses the image index, so supplied index entries can matter. No Geolith-style payload change was found in the pinned `cdrom.cpp` and `lc8951.cpp` data path. |
| MAME | Neo CD buffered read stages cooked payload and conditionally changes the matching copyright-record payload byte before transfer. It does this on the Neo CD shared-controller path with no strict toggle there. The shared TOC current-track result lacks the synthetic index, and Fatal Fury 3 can fail after boot. |
| FBNeo | Uses the same style of matching sector change and a generated index on its first-index lookup path. It also supplies `$0F` for Twinkle Star Sprites using game ID and `$02` for other titles. Its CCD/SUB adapter can read some Q fields from media, while the report's index still uses the computed first-index path. |

**Single-source** per implementation. `ref: geolith@b165a0d:src/geo_lc8951.c:61-118`,
`ref: geolith@b165a0d:src/geo_cd.c:404-430,474-480`, `ref: neocd_libretro@b1e04c7:src/bios.cpp:72-75,102-105,120-123,209-279`, `ref: neocd_libretro@b1e04c7:src/cdrom.cpp:213-238`, `ref: neocd_libretro@b1e04c7:src/lc8951.cpp:339-373`, `ref: neocd_libretro@b1e04c7:src/cdromcontroller.cpp:101-113,171-179`, `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:373-381,1322-1375`, `ref: mame@7713cf7:hash/neocd.xml:530-555`, `ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2786-2798,2857-2875,3284-3296`,
`ref: fbneo@c6e0c69:src/intf/cd/cd_img.inc:1739-1748,1784-1819`.

**Project policy.** Prefer a registered drive/decoder compatibility policy for
**Protection Off (default)**. Keep the image and loaded BIOS read-only.
Give the supported CDZ/firmware recognition path the Geolith response and
use a verified hash-scoped exception only if a title proves it needs an
alternate. Prefer real Q or explicit positions when equivalent to the
expected index, with the Geolith synthetic index available for missing
evidence on known affected data tracks. Allow a narrowly scoped `CPY.TXT`
read overlay for a known protection record found in the ISO root (ADR-0016), with the Geolith one-read
substitution as evidence for the compatibility result. Preserve ordinary
homebrew files and unrelated malformed sectors. Test a valid unprotected
CD-R-style image with ordinary descriptor files and its original payload
at Native speed through real BIOS boot. Passing just the recognition packet
cannot satisfy a checksum or game callback that examines loaded bytes.

Firmware patching is a possible fallback when the native recognition response
cannot be reconstructed. It can selectively bypass a known firmware check
and leaves media bytes alone, but is firmware-hash-specific, may interact with
firmware self-checks, and cannot directly fix title-owned logic. A game patch
can address a confirmed later check beyond the drive interface, but changes
executed code and needs a revision-specific hash and a separate ledger entry.
Prefer each fallback only on a demonstrated need. Log actually applied
changes, retain option/evidence identity across restores, and let ADR-0016
resolve allowed combinations under ADR-0005. M-NGCD plan (D5),
[Hacks](../../process/HACKS.md), [U-0723], [U-0727], [U-0728].

**Protection On** exposes the mounted evidence without the compatibility
substitutions, allowing the selected firmware/game to enforce its own checks.
Use supplied main-channel bytes with correction controlled by the decoder,
and supplied Q or explicitly authored index positions where supported.
On an ordinary unprotected disc, ordinary synthesized transport fields are
sufficient for normal data/audio use. If a protection probe requires evidence
the image lacks, expose only what can be reconstructed by ordinary media
semantics. A cooked sector can still carry authored user bytes, but gives no
original parity provenance. For a known protection-specific probe with no
supported response, report a typed evidence-unavailable result to the host
and allow the guest's own rejection from the actual bytes/Q or a provisional
non-success recognition reply. Do not silently switch to Off, manufacture a
malformed sector, or report a verified pass. Whether an unknown recognition
reply has a specific physical status is [U-0723]. The recommended provisional
failure is a current-state reply with zero recognition payload. Do not reject
all cooked media at mount. Where a user-selected firmware already suppresses
a check, On still passes through its behaviour and cannot attest to stock
firmware enforcement. This is policy, with [U-0726]–[U-0729] for remaining
physical and corpus questions.

Proposed acceptance includes a matching-checksum failure versus a deliberately
malformed raw fixture, preserved versus missing INDEX evidence, valid versus
bad stored Q, and an identifiable homebrew boot with protection Off. Force the
normal data read of the same synthetic anomalous sector to prove Off changes
only the verified protection access. Exercise a game-side-style check after
boot and require diagnostic evidence when On cannot reproduce the requested
probe. Real protected-title qualification needs a documented source hash and a
real-hardware comparison of both acceptance and rejection.

## 6. Disc family identification

**Project policy.** Run one resolver after opening a normalized disc in the
library, desktop launch, headless and libretro paths. Read logical data
payloads relative to track 1 INDEX 01. A valid ISO 9660 volume and root
`IPL.TXT` are the Neo Geo CD signal. Check directory extents and volume bounds,
strip ISO file-version suffixes for lookup, and recognize the IPL record
shape (8.3 file, bank and hex offset, CR/LF and terminating `$1A`). Check
`ABS.TXT`, `BIB.TXT` and `CPY.TXT` and PVD file references as boot diagnostics.
Their contents or spelling alone cannot identify the platform or prove
protection. The desk's otherwise identical Hong Kong 97 boot fell through to
CD-player mode in MAME 0.285 without the three ancillary entries. Both owner
projects package those files with IPL. This supports a high-confidence family probe plus a separate
loader diagnostic, with board-specific minimum boot requirements still
[U-0716]. [IPL file], [Game CD structure] (**single-source (NeoGeoDev)**),
Desk `neo-geo-cd.md:26-43` and Hong Kong 97 `docs/verification.md:26-29` (**single-source (owner,
emulator-measured)**), FMV player `Makefile:55-70` and Hong Kong 97 `tools/mkipl.py:31-44`,
`tools/mkdisc.py:57-76`.

Read `SEGADISCSYSTEM` from the Mega CD boot sector payload (at byte 0,
equivalent to raw Mode 1 offset 16). Keep 32X CD composition checks in the
Sega resolver. A generic `.iso`, CUE, CHD, Mode 1 sync and the `CD001` volume
marker establish a container/format only. For a two-signature conflict,
propose a typed ambiguity requiring explicit family selection. For valid
unidentified data, offer explicit launch and let the BIOS decide. An
audio-only disc is neutral and can be presented to the selected CD player
without a game IPL. Booting with an empty drive uses explicit board selection. The
resolver classifies media and does not execute either BIOS. Current code
`crates/top-content/src/classify.rs:26-52,83-93` at `c08cb917` is a prefix probe,
not a substitute for this resolver. [Mega CD boot contract](../../../crates/top-core/src/mcd/mod.rs),
[ECMA-119] §§8–9, M-NGCD plan (ADR-0016 scope).

## 7. ADR-0016 decisions and unknowns

ADR-0016 needs to fix the time grid and event ordering, the decoder/profile and
shared helper boundary, exact versus compatibility exposure for unresolved
chip behavior, the tested data-speed list and pacing policy, evidence layers
and media identity, protection Off's registered mechanisms and integrity
admission, what a "verified" protection record matches on (content signature, disc hash or both), and one family resolver with conflict/explicit-launch rules.

- [U-0715] / [U-0716] / [U-0717] — Serial timing, mechanism states, Q and CD-DA transitions.
- [U-0718] / [U-0719] / [U-0720] / [U-0721] / [U-0722] — Fitted SRAM, pointer layout, register extensions, EDAC and IRQ lifetime.
- [U-0723] / [U-0724] / [U-0725] — Recognition signal, mechanical latency and per-BIOS sustained data ceiling.
- [U-0726] / [U-0727] / [U-0728] / [U-0729] — Media evidence, firmware check coverage, later checks and corpus variants.

[S]: https://drive.google.com/open?id=1GgCrO7hf846cfpiuOOCu4DU-bykYsjv9
[S15]: https://dtsheet.com/doc/309863/sanyo-lc89515k
[S13]: https://www.bitsavers.org/components/sanyo/_dataSheets/LC89513K.pdf
[CDROM-2 board]: https://wiki.neogeodev.org/index.php/CDROM-2_board
[CDM4-2 board]: https://wiki.neogeodev.org/index.php?title=NEO-CDM4-2_board&oldid=5320
[LC89515]: https://wiki.neogeodev.org/index.php?title=LC89515&oldid=5416
[CDZ]: https://wiki.neogeodev.org/index.php?title=CDZ&oldid=4971
[Drive control]: https://wiki.neogeodev.org/index.php?title=CD_drive_control&oldid=8312
[Drive commands]: https://wiki.neogeodev.org/index.php?title=CD_drive_commands&oldid=8456
[Drive pins]: https://wiki.neogeodev.org/index.php/CD_drive
[CDDA levels]: https://wiki.neogeodev.org/index.php?title=Reading_CDDA_sound_levels&oldid=8302
[Loading time]: https://wiki.neogeodev.org/index.php?title=Loading_time&oldid=4396
[System ROM]: https://wiki.neogeodev.org/index.php/System_ROM
[Copy protection]: https://wiki.neogeodev.org/index.php?title=Copy_protection&oldid=5847
[Strider]: https://neogeocdworld.info/html/aide/protections.htm
[Patch catalogue]: https://github.com/d4NY0H/neo-geo-cd-copy-protection-patches#readme
[Razoola interview]: https://neogeocdworld.info/html/interview/interview_Razoola.htm
[Universe BIOS]: https://consolemods.org/wiki/Neo_Geo:UNIVERSE_BIOS_(UniBIOS)#Neo_Geo_CD_Features
[Burning CDs]: https://wiki.neogeodev.org/index.php/Burning_CDs
[IPL file]: https://wiki.neogeodev.org/index.php?title=IPL_file&oldid=5748
[Game CD structure]: https://wiki.neogeodev.org/index.php?title=Game_CD_structure&oldid=9271
[ECMA-119]: https://ecma-international.org/publications-and-standards/standards/ecma-119/
[ECMA-130]: https://ecma-international.org/publications-and-standards/standards/ecma-130/
[ECMA-168]: https://www.ecma-international.org/wp-content/uploads/ECMA-168_2nd_edition_december_1994.pdf
[chdman]: https://docs.mamedev.org/tools/chdman.html#createcd
[U-0715]: ../../unknowns/U-0715-serial-handshake-timing.md
[U-0716]: ../../unknowns/U-0716-mechanism-states-and-boot.md
[U-0717]: ../../unknowns/U-0717-subq-position-and-cdda-edges.md
[U-0718]: ../../unknowns/U-0718-decoder-sram-capacity-and-c2.md
[U-0719]: ../../unknowns/U-0719-decoder-sector-buffer-layout.md
[U-0720]: ../../unknowns/U-0720-decoder-indexed-controls-and-reset.md
[U-0721]: ../../unknowns/U-0721-error-correction-flags-and-xa.md
[U-0722]: ../../unknowns/U-0722-decoder-irq-lifetime.md
[U-0723]: ../../unknowns/U-0723-disc-recognition-queries.md
[U-0724]: ../../unknowns/U-0724-mechanical-latency-model.md
[U-0725]: ../../unknowns/U-0725-per-bios-data-speed-ceiling.md
[U-0726]: ../../unknowns/U-0726-media-protection-evidence.md
[U-0727]: ../../unknowns/U-0727-cdz-checksum-and-auxiliary-sector.md
[U-0728]: ../../unknowns/U-0728-in-game-checks-and-pressings.md
[U-0729]: ../../unknowns/U-0729-protection-removed-corpus-provenance.md

[U-0751]: ../../unknowns/U-0751-ngcd-cdda-mute-and-transitions.md
