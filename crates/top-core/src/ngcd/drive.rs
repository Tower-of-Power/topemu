// SPDX-License-Identifier: MPL-2.0
//! Neo Geo CD drive, sector decoder and media — LC89515 (front/early/late top) and LC89513 (CDZ) CD-ROM decoder with the serial drive link.
//!
//! # Used in
//!
//! Neo Geo CD front loader (LC89515), early top loader CDM3-2 (LC89515), late
//! top loader CDM4-2 (LC89515) and CDZ (LC89513). Board address decoding, DMA
//! and IRQ arbitration are in `crates/top-core/src/ngcd/board.rs`; the indexed
//! decoder endpoint is `crates/top-core/src/ngcd/decoder.rs`; copy-protection
//! policy and speed qualification are in `crates/top-core/src/ngcd/options.rs`.
//!
//! # Overview
//!
//! Draft hardware behaviour spec for M-NGCD, 2026-12-11. The author read
//! emulator source to learn the behaviour, and may also implement it under
//! the clean-room policy (`docs/process/CLEAN-ROOM.md`). The NGCD
//! board module (`crates/top-core/src/ngcd/board.rs`)  owns 68000 address
//! decoding, DMA, CPU stall and board IRQ arbitration. This spec owns the
//! serial exchange, sector and sample timelines, and the decoder end of the
//! transfer. **Project policy** marks an emulator decision. Confidence labels
//! apply to the cited behaviour, and a table's evidence applies to its rows
//! unless an exception is stated.
//!
//! ## 0. Evidence and first profiles
//!
//! ```text
//! Reference         Pinned revision
//! Geolith, primary  [b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43](https://github.com/libretro/geolith-libretro/tree/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43)
//! neocd_libretro    [b1e04c738cb48a1dae0574b8877f6a116d270ca1](https://github.com/libretro/neocd_libretro/tree/b1e04c738cb48a1dae0574b8877f6a116d270ca1)
//! MAME              [7713cf7196a5f412c206117ce2c0d01320e5379f](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f)
//! FBNeo             [c6e0c6995e71524e90757740645c857257cefd44](https://github.com/finalburnneo/FBNeo/tree/c6e0c6995e71524e90757740645c857257cefd44)
//! S15               [Sanyo LC89515K No. 4272, pp. 1–5][1]
//! S13               [Sanyo LC89513K preliminary No. 4853A, pp. 1–4][2]
//! S                 [Sanyo LC8950 & LC8951 Design Manual][3], printed pages, as amended by Appendix E for LC8951
//! MCD               S-MCD-CD — the Mega CD drive spec (`crates/top-core/src/mcd/cdd.rs`) and `crates/top-core/src/mcd/cdc.rs` at `c08cb917d5b0b4dacd6202b42b1209877f757f1a`
//! Desk              `archived project notes@7928a1d1da4e0d0620e85539629aee9c7418306f`, `knowledge/platforms/{neo-geo-cd,neo-geo}.md` and `references/text/neogeodev-wiki/Memory_mapped_registers.txt`
//! Owner fixtures    Local `archived Neo Geo CD homebrew reference@0fc8cef97b705b71084c2ef0189ed3e093791dff` and `archived Neo Geo CD port reference@bf74576a5fc2f258d3ff4b73f6f3f0464b020cb4`. The cited validation records used MAME 0.285.
//! ```
//!
//! ```text
//! Board profile              Decoder assignment                        Nominal native data  Nominal CD-DA
//! Front loader               LC89515 ([4], single-source (NeoGeoDev))  75 sectors/s         75 sectors/s
//! Early top loader (CDM3-2)  LC89515 ([5], single-source (NeoGeoDev))  75 sectors/s         75 sectors/s
//! Late top loader (CDM4-2)   LC89515 ([6], single-source (NeoGeoDev))  75 sectors/s         75 sectors/s
//! CDZ                        LC89513 ([7], single-source (NeoGeoDev))  150 sectors/s        75 sectors/s
//! ```
//!
//! The nominal rates agree in Geolith and `NeoCD` LLE. MAME uses 75 Hz for all
//! board rows and `FBNeo` runs its CDZ scheduler at a higher compatibility rate
//! (§3). Use the rates above as **single-source (Geolith)** where the reference
//! implementations diverge. CDZ-capable silicon and a nominal console rate are
//! separate evidence. **Project policy (D3/D4).** Firmware and region are
//! separate from the board profile. Choose data cadence by board, including
//! when a Universe BIOS is accepted for that board. Geolith treats its Universe
//! BIOS system type as CDZ for timing, and `NeoCD` takes the rate from BIOS
//! family. Evidence: `ref: geolith@b165a0d:src/geo_cd.c:231-234,1759-1776`,
//! `ref: neocd_libretro@b1e04c7:src/timergroup.cpp:165-185`, `ref:
//! neocd_libretro@b1e04c7:src/neogeocd.h:106-109` and \[7].
//!
//! Geolith evidence is source inspection with these optional settings treated
//! as **disabled**: CD Speed Hack, CD DMA Length Limit and Skip CD Loading. Its
//! sector payload substitution, synthetic recognition and synthetic index are
//! present even with those settings disabled. They inform §5's compatibility
//! mode. The ordinary drive and decoder contract uses the paths without these
//! substitutions. M-NGCD plan, `ref:
//! geolith@b165a0d:libretro/libretro_core_options.h:338-381`, `ref:
//! geolith@b165a0d:src/geo_cd.c:404-430,474-480,617-625`, `ref:
//! geolith@b165a0d:src/geo_lc8951.c:61-103` (single-source (Geolith)).
//!
//! # Behaviour and quirks
//!
//! ## 1. Drive communication
//!
//! ### 1.1 Exchange at the board boundary
//!
//! The 68000 drives HOCK and the direction through the CD interface and reads
//! CDCK and the drive nibble. A drive IRQ requests an exchange. In the top
//! loader trace, the host first receives ten status nibbles. With receive
//! direction selected, HOCK low requests the next nibble, CDCK low marks it
//! ready, and HOCK high accompanies the host read and release of CDCK. The host
//! then selects transmit direction, presents each of ten command nibbles, and
//! drives HOCK low for sampling and high for the next cycle. The trace shows
//! firmware turnaround time between the two packet halves. Use \[8] and \[9] as
//! **hw-measured** for the observed top-loader edge order and approximate idle
//! rate. Pin inventory and front/top wiring differences are **single-source
//! (`NeoGeoDev`)**. Physical inter-edge delays, watchdog timeouts and CDZ edge
//! phases are [U-0715].
//!
//! **Project contract for the BIOS-facing exchange** (single-source (Geolith)
//! for the access rules, with `NeoCD` agreement):
//!
//! - A response read returns the selected low nibble plus CDCK in bit 4. A
//!   command-data write changes the selected command nibble. Repeated reads
//!   hold the same nibble. Start with command index 0, response index 9 and
//!   CDCK high.
//!
//! - Control `$02` advances response modulo 10 and sets CDCK low, `$03` raises
//!   CDCK, `$00` leaves the pointers alone and `$01` advances command modulo
//!   10. The tenth command advance commits the command and builds the response
//!   for the next receive half. A write to the communication reset/enable
//!   latch restores both pointers and high CDCK. the NGCD board module
//!   (`crates/top-core/src/ngcd/board.rs`) owns access widths and masks.
//!
//! - MAME and `FBNeo` use one shared word counter on the rising clock edge and
//!   qualify processing by send direction. Geolith and `NeoCD` use separate
//!   command and response pointers. Model the latter for partial exchanges.
//!   `ref: geolith@b165a0d:src/geo_cd.c:318-355,999-1006,1149-1178,1186-1194`,
//!   `ref: neocd_libretro@b1e04c7:src/lc8951.cpp:267-309`, `ref:
//!    mame@7713cf7:src/mame/shared/megacdcd.cpp:1031-1059,1160-1199`, `ref:
//!    fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:3221-3264`.
//!
//! Each packet is five bytes sent high nibble first. Nibble 9 is the complement
//! of the low four bits of the sum of nibbles 0–8 plus 5. All-zero status
//! request ends in `$A`. This checksum and the packet size are **consensus**.
//! On a bad command checksum retain transport state, return the current status
//! with zero payload and rebuild the checksum (**consensus** (Geolith, `NeoCD`)).
//! The wiki's status `$6` for communication error is a hardware lead, [U-0715].
//! `ref: geolith@b165a0d:src/geo_cd.c:318-355`, `ref:
//! neocd_libretro@b1e04c7:src/lc8951.cpp:267-337`, `ref:
//! neocd_libretro@b1e04c7:src/cdromcontroller.cpp:35-44`, `ref:
//! mame@7713cf7:src/mame/shared/megacdcd.cpp:222-260`, \[8].
//! ### 1.2 Commands and state transitions
//!
//! Packed command byte 0 is shown below. Nibbles 2–7 hold BCD MSF for Play/Seek
//! and nibbles 2–3 hold a BCD track for `$B0`. Convert valid absolute MSF at 75
//! frames/s with `LBA = absolute_frames − 150` for the program area. LBA 0 is
//! `00:02:00`. BCD addressing remains 75 frames per represented second at
//! either mechanism speed. Geolith leaves values below 150 unadjusted in
//! Play/Seek. **Project policy.** Keep that divergence outside the valid
//! program-address path. Validate malformed BCD and out-of-range/empty media at
//! the boundary, prevent wraparound or phantom sectors, and use [U-0716]'s
//! provisional reply for unresolved cases. \[10] §§14–15, 20 (official for
//! format), `ref: geolith@b165a0d:src/geo_cd.c:360-637`, `ref:
//! neocd_libretro@b1e04c7:src/cdromcontroller.cpp:20-335`, `ref:
//! mame@7713cf7:src/mame/shared/megacdcd.cpp:474-562,882-908`, \[11].
//!
//! ```text
//! Command                                                 BIOS-facing result                                                                                                                                                                                                                                                                                      Confidence
//! `$00` Status                                            Replace the high nibble of the existing reply with current state. Preserve its low nibble and payload.                                                                                                                                                                                                  consensus (Geolith, NeoCD)
//! `$10` Stop                                              Stop data and audio, enter state `$0`, clear result payload.                                                                                                                                                                                                                                            consensus (Geolith, NeoCD) for `$0`. MAME exports `$E`. FBNeo sets a delayed `$9` for the next TOC query.
//! `$20` TOC / position                                    Nibble 3 selects the report below. With a disc, the first query from idle moves the Geolith state to `$9`.                                                                                                                                                                                              consensus (Geolith, NeoCD) for the idle transition
//! `$30` Play                                              Commit target position immediately and start the track's data or audio path. Reply state `$1`, report `$2`, BCD track, remaining payload zero. First data block waits for decoder service (§3).                                                                                                         consensus (Geolith, NeoCD)
//! `$40` Seek                                              Move the head immediately, disable both stream paths. First reply is `$20` with zero payload. A later Status reports paused `$4`.                                                                                                                                                                       single-source (Geolith). NeoCD returns the same status transition and leaves the head at its old position. MAME moves immediately.
//! `$50`                                                   Respond with current state.                                                                                                                                                                                                                                                                             consensus (Geolith, NeoCD) for stub, physical operation unknown
//! `$60` Pause                                             Enter `$4`, suspend position and decode advancement, and mute CD-DA. Retain the selected stream kind.                                                                                                                                                                                                   consensus (Geolith, NeoCD) for outcome
//! `$70` Resume                                            Resume the retained stream and report `$1`. On CDZ with an audio-only disc, Resume from idle or TOC state can reselect audio at the retained drive LBA after Stop. Start audio at pair 0 of that sector. A preceding Seek leaves the drive paused with no selected stream, so use Play to start there.  single-source (Geolith) for retained streams, single-source (NeoCD) for starting at the retained position after Stop, with the stock CDZ player as behavioural evidence (below).
//! `$80` / `$90` Scan                                      Change head by +75 / −75 sectors per command and return first reply state `$3`. Backward clamps at 0. Forward clamps at last sector and sets subsequent state `$C` there, otherwise `$1`. Keep the prior stream selection.                                                                              single-source (Geolith). NeoCD also steps by 75, with different end status and an audio reseek.
//! `$B0` Move to track                                     Play from INDEX 01 of the requested track. Reply as for `$30`.                                                                                                                                                                                                                                          consensus (Geolith, NeoCD) for valid requests
//! `$02`, `$13`, `$23`, `$33`, `$43`, `$53`, `$63`, `$E2`  Return current state and zero payload. Protection-related interpretations are unresolved (§5).                                                                                                                                                                                                          consensus (Geolith, NeoCD) for stub only
//! `$A0`, `$C0`, `$D0`, any other byte                     Use current state and zero payload on the demo serial path. The wiki describes `$A0` as possible initialization and `$C0`/`$D0` as close/open on the motorized front loader. Physical tray/idle behaviour is [U-0716].                                                                                  single-source (Geolith) for fallback, single-source (NeoGeoDev) for tray commands
//! ```
//!
//! Stop and pause divergences: `ref:
//! mame@7713cf7:src/mame/shared/megacdcd.cpp:304-319,529-562,599-613`, `ref:
//! fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2731-2751,2879-2960`. Geolith
//! requires a selected stream for Resume. `NeoCD` restarts at the retained
//! position even after Stop. The stock CDZ BIOS sends repeated `$70` commands
//! when the user selects Play after recognition has stopped the drive. Front
//! and Top send `$B0` to start a track. The CDZ audio-only case follows `NeoCD`
//! for that sequence. `ref: geolith@b165a0d:src/geo_cd.c:551-587`, `ref:
//! neocd_libretro@b1e04c7:src/cdromcontroller.cpp:249-289`, prior discussion
//! BIOS trace review, [U-0717].
//!
//! Status nibble `$0` idle, `$1` active, `$2` seek reply, `$3` scan reply, `$4`
//! pause, `$9` stopped with TOC and `$C` end are the Geolith contract
//! (**single-source (Geolith)**). The wiki also reports `$5` tray open, `$6`
//! checksum error, `$7` command error, `$8` function error, `$9` reading TOC,
//! `$A` sled moving, `$B` focus failure/no disc, `$C` end/edge, `$E` moving
//! tray and `$F` test, **single-source (`NeoGeoDev`)**. Treat additional states
//! as provisional outside the demo. \[8], `ref:
//! geolith@b165a0d:src/geo_cd.c:114-120,344-637`, [U-0716].
//! ### 1.3 TOC and position reports
//!
//! The first reply nibble is state. The second is the report selector when a
//! listed report is recognized. `MSF` and track/index pairs are BCD and use six
//! or two nibbles, respectively. E is the extension at nibble 8. Unused payload
//! nibbles are zero for these queries. `ref:
//! geolith@b165a0d:src/geo_cd.c:377-488`, `ref:
//! neocd_libretro@b1e04c7:src/cdromcontroller.cpp:56-191`, `ref:
//! mame@7713cf7:src/mame/shared/megacdcd.cpp:326-470`, `ref:
//! fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2752-2875` and \[11].
//!
//! ```text
//! Selector  Nibbles 2–7                                                                                                                   E                              Evidence and divergence
//! `$0`      Absolute MSF                                                                                                                  `$4` for data, `$0` for audio  consensus (Geolith, NeoCD) for reply. The wiki lists E=0.
//! `$1`      Same absolute MSF as `$0`                                                                                                     As `$0`                        single-source (Geolith). Wiki, NeoCD, MAME and FBNeo use relative MSF. NeoCD counts down INDEX 00. Follow Geolith for the demo and measure [U-0717].
//! `$2`      Track, index, zero pair                                                                                                       As `$0`                        consensus (Geolith, NeoCD, FBNeo) for fields. For index derivation use §5's mode-specific rule. MAME's shared controller returns track alone.
//! `$3`      Lead-out absolute MSF                                                                                                         `$0`                           consensus (Geolith, NeoCD) including reply selector `$3`. The wiki table gives `$2`.
//! `$4`      First track, last track, zero pair                                                                                            `$0`                           consensus (Geolith, NeoCD) for fields. Geolith assumes tracks contiguous from 1. Use that supported layout.
//! `$5`      Requested track's absolute INDEX 01 MSF. Bit 3 of nibble 6 marks data. Requested BCD track is in nibbles 4–5 of the command.  Requested track's units digit  consensus (Geolith, NeoCD, FBNeo) for valid tracks.
//! `$6`      All zero. Set drive state `$C` if at or beyond lead-out.                                                                      As `$0`                        consensus (Geolith, NeoCD). MAME treats 6 as track type. The wiki calls it last error.
//! `$7`      Recognition result (§5)                                                                                                       `$0`                           compatibility response `$02` in first byte of payload in Geolith/NeoCD. On-mode semantics unknown [U-0723].
//! ```
//!
//! ### 1.4 CD-DA
//!
//! Play, seek and track selection determine the stream position. Audio sample
//! transport emits 588 signed 16-bit stereo pairs per 2,352-byte audio sector
//! at 44,100 pairs/s. Keep a sample cursor separate from the firmware's polled
//! position. While paused, stopped, reading data or beyond audio lead-out, emit
//! silence. The demo bounds reads at lead-out and switches stream kind at track
//! boundaries. On pause/resume use Geolith's sector-boundary restart. A scan
//! updates the reported head and the reference mixer can retain its previous
//! audio cursor. **Project policy.** Use that cursor behavior for the demo.
//! Whether an actual mechanism repositions audible playback is an open test.
//! The exact transition, lead-out status and subcode phase are [U-0717]. The
//! BIOS's meter reads are the current pair with the bits of each 16-bit word
//! reversed. Geolith uses the currently indexed pair in its audio cache and
//! returns zero during non-playing intervals or between cached blocks
//! (**single-source (Geolith)**). `ref:
//! geolith@b165a0d:src/geo_cd.c:1046-1053`. Mixer gain, de-emphasis and final
//! resampling belong with this OPNB module. \[10] §20 / IEC 908 (official for
//! audio framing), \[12], `ref:
//! geolith@b165a0d:src/geo_cd.c:492-614,1759-1815,1829-1865` (single-source
//! (Geolith) for playhead and mixer rules), `ref:
//! mame@7713cf7:src/mame/shared/megacdcd.cpp:485-562` (single-source (MAME) for
//! its pause and single-track CD-DA model).
//!
//! **Audio-disc recognition (provisional project policy, [U-0751]).** On an
//! audio-only disc, take a valid `$30` with both DECEN and WRRQ set as a
//! request to read data. Keep the audio track's position, 75 Hz communication
//! and lead-out, mute the meter and mix, and feed the decoder as described in
//! §2.3. Latch this routing at stream selection. Clearing DECEN before Stop
//! must not release a fragment of music. All three BIOSes can issue a queued
//! Play retry after disabling the decoder. Keep the mute across Play retries
//! and Pause/Resume until Stop, Seek or Move to track. A new Play after Stop or
//! Seek without a data request, a Move to track, or a CDZ Resume after Stop
//! selects normal playback. `FBNeo` adds CD-DA only when the decoder is in audio
//! mode (single-source (`FBNeo`), `ref:
//! FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:5283-5286`, OPNB §6.2 of the
//! OPNB module (`crates/top-opnb/src/lib.rs`)). The project applies that rule to audio-only
//! recognition. The physical mute, the phase of inserted sync and whether to
//! apply the same gate during mixed-mode reads remain open.
//! The model skips decoder capture on mixed-mode audio tracks. See
//! `decoder.rs` §2.3 for the LC8951 manual's implications for `NOSYNC`.
//!
//! Before sync insertion (single-source, firmware on Tower of Power
//! `cf98fe66`): stock FRONT-SP1, TOP-SP1 and TOP-SPD (system §8), Japan,
//! Native, Protection Off, cold boot without input, three 12-second audio
//! tracks. Each BIOS sets $FF0017 bit 0, programs IFCTRL/CTRL0/CTRL1 to
//! `$E2/$A7/$F0`, then asks for `00:02:13` (LBA 13) with `$30`. The drive
//! returns active, track 01. No Mode 1 block arrives. First Play to first Stop
//! spans fields 702–1248 on Front, 702–1227 on Top and 913–1515 on CDZ
//! (zero-based). Front and Top issue one Play each. CDZ sends 17 including
//! retries. Returning `$02` instead of zero for report 7 reduced CDZ's 74
//! queries to one without moving either endpoint. Keep §5's protection policy
//! and the guest's own timeouts. These timings describe the emulator only.
//! ## 3. Timing and the owner speed question
//!
//! ```text
//! Event                                        1× front/top                         2× CDZ                      What can constrain it
//! Successive data sectors in a sustained read  75/s (13⅓ ms)                        150/s (6⅔ ms)               150 or 300 KiB/s of Mode 1 payload, 176,400 or 352,800 raw bytes/s.
//! Sector address units                         75 MSF frames per address second     Same                        Address labels, even when 150 sectors arrive in one emulated second.
//! Drive communication at idle                  Nominal 64 exchanges/s in Geolith    Same                        Separate board enable and guest service.
//! Drive communication while reading            75 exchanges/s in Geolith            150 exchanges/s in Geolith  Geolith couples it to data delivery, with decoder first and communication second at the same tick.
//! Drive communication while playing CD-DA      75 exchanges/s in Geolith            Same                        Sanyo storage rate and CPU copy time do not determine audio time.
//! CD-DA                                        75 sectors/s, 44,100 stereo pairs/s  Same                        588 pairs per sector. Pause freezes the drive position.
//! ```
//!
//! Data and audio cadence are the baseline in §0. Active communication coupling
//! and phase are **single-source (Geolith)** across all references. `NeoCD`'s
//! idle constant is 64.64 Hz, also with a single timer. The top-loader logic
//! trace supports roughly 64 Hz for the exchange it shows. MAME's shared timer
//! uses 75 Hz for communication and reading and dispatches communication first.
//! `FBNeo` calls decoder work and then runs four 68000 cycles before
//! communication when both masks allow it. The pinned `FBNeo` source defines its
//! 225 Hz CDZ scheduler branch. These are models, with physical cross-phase and
//! lid/idle transitions tracked in [U-0715] and [U-0722]. `ref:
//! geolith@b165a0d:src/geo_cd.c:231-234,1759-1815`, `ref:
//! neocd_libretro@b1e04c7:src/timer.h:13-35`, `ref:
//! neocd_libretro@b1e04c7:src/timergroup.cpp:165-213`, `ref:
//! mame@7713cf7:src/mame/shared/megacdcd.cpp:1117-1152`, `ref:
//! fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:100-104,4712-4738,4929-4933`,
//! \[8].
//!
//! Geolith's divider constants are 375,000/320,000/160,000 ticks on its 24 MHz
//! basis. Its accumulator carries elapsed ticks across command or rate changes,
//! drains due ticks, publishes a data block before advancing head LBA, then
//! offers the communication IRQ. `NeoCD` arms the next callback at its current
//! period and samples IRQ state before publishing. **Project policy.** Use an
//! integer/rational time conversion from the selected board's time domain, with
//! the nominal rates above, carry elapsed phase across mode changes for the
//! Geolith baseline, and keep each event distinguishable in traces and saved
//! state. Timestamp the 68000 control strobe, nibble response, sector arrival,
//! publication, IRQ assertion and acknowledgment, transfer completion and
//! sample edge. ADR-0016 owns rounding and tiebreaks against the NGCD board
//! module (`crates/top-core/src/ngcd/board.rs`), and must avoid coupling audio
//! samples to the data clock. `ref:
//! geolith@b165a0d:src/geo_cd.c:231-234,1759-1815`, `ref:
//! geolith@b165a0d:src/geo.c:797-808`, `ref:
//! neocd_libretro@b1e04c7:src/timergroup.cpp:165-213` (single-source per
//! model).
//!
//! **Start of a data stream, project policy.** This covers every command that
//! starts one on any board: Play (`$30`), Move to track (`$B0`) and Resume
//! (`$70`). No sector is decoded while the drive idles or is paused (§1.2,
//! consensus). One data period at 75/s, or two at 150/s, fit in one 64 Hz idle
//! exchange. Publishing those elapsed slots at the strobe puts two sectors of
//! one read closer than a sector period. Two at once replace HEAD/PT before
//! the CPU can observe the first completion, consistent with the guest-visible
//! gaps in \[18] and \[19] (emulator observations). Keep elapsed communication
//! ticks. The first LBA uses the first data slot strictly after the strobe, on
//! the same divider phase, and each later one follows a whole period after it.
//! Ordinary overwrite behaviour applies once running. Flow-controlled speeds
//! count from the strobe. The physical start phase is unknown [U-0755].
//!
//! ### 3.1 Seek, latency and practical CDZ gains
//!
//! ```text
//! Reference       Seek and first-sector model                                                                                                                                                                                                Load acceleration
//! Geolith         Play immediately commits the target, and a sector waits for the next due read event. Seek commits the head position immediately and gives one seek response before paused state. No distance, spindle or rotational term.  Optional busy loops become `STOP` plus padding. Universe system type disables that option. Skip Loading runs extra emulated frames in one host callback until 20 decoder-quiet frames. Optional DMA length correction also changes firmware bookkeeping. Ordinary transfers have their own DBC bound even with that option disabled.
//! neocd_libretro  Play immediately moves the media cursor, with decoder delivery on the periodic timer. Seek `$40` stops the stream and reports seek/paused without moving the cursor.                                                       LLE CD Speed Hack patches polling sites to the core’s intercepted instruction that yields the current CPU slice. The disc timer keeps its nominal schedule. Current V2 option defaults are Speed Hack Off, Skip Loading On. Skip Loading runs additional emulated frames and suppresses audio presentation while decoder activity continues. Its separate HLE fallback directly loads files and is outside this LLE comparison.
//! MAME            Shared Mega CD controller immediately commits Play/Seek target and uses a fixed 75 Hz timer. It models some CPU idle costs on board DMA.                                                                                   The pinned driver has no NGCD data multiplier, BIOS STOP toggle or loading-screen skip. Global host throttling is outside the drive.
//! FBNeo           Play is immediate. Command 4 pauses. Sector work is tied to the CDZ timer.                                                                                                                                                 Source-selected 225 Hz CDZ tick and separate Super Speed option that runs extra frames during data I/O. It also has sector/DMA compatibility workarounds.
//! ```
//!
//! Evidence is **single-source** per implementation: `ref:
//! geolith@b165a0d:src/geo_cd.c:492-545,740-785,816-841,1912-1978`, `ref:
//! geolith@b165a0d:libretro/libretro.c:775-802,1151-1172`, `ref:
//! neocd_libretro@b1e04c7:README.md:69-77`, `ref:
//! neocd_libretro@b1e04c7:src/bios.cpp:52-53,78-85,209-279`, `ref:
//! neocd_libretro@b1e04c7:src/m68kintf.cpp:140-150`, `ref:
//! neocd_libretro@b1e04c7:src/cdromcontroller.cpp:199-243`, `ref:
//! neocd_libretro@b1e04c7:src/libretro.cpp:270-299`, `ref:
//! neocd_libretro@b1e04c7:src/libretro_bios.cpp:109-143`, `ref:
//! neocd_libretro@b1e04c7:src/hlebios.cpp:581-607`, `ref:
//! neocd_libretro@b1e04c7:src/libretro_variables.cpp:173-179,205-210`, `ref:
//! mame@7713cf7:src/mame/shared/megacdcd.cpp:485-526,1117-1152`, `ref:
//! mame@7713cf7:src/mame/snk/neogeocd.cpp:527-544,600-636,1082-1113`, `ref:
//! fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2879-2913,4929-4933,5283-5296`,
//! `ref: fbneo@c6e0c69:src/burn/drv/neogeo/d_neogeo.cpp:1040-1048`.
//!
//! The CDZ's 2× data stream halves the ideal transfer time for a contiguous
//! extent. It does not halve the time spent issuing file requests, seeking,
//! copying bytes to their destination or waiting on screen transitions. The
//! wiki quotes fixed and per-file costs and rough whole-disc seek bounds. Its
//! figures lack a board/firmware trace suitable for a drive timing constant.
//! Sanyo rates LC89513 at double and quadruple CD input speeds with appropriate
//! clock and RAM. That says nothing about a particular SNK firmware's sustained
//! service ceiling. Model immediate seek plus next-sector phase for the demo.
//! Track physical seek/TOC/spin-up curves to [U-0724]. S13 p. 1 (**official**
//! for chip), \[7], \[13] and \[14] (**single-source** each for qualitative
//! board/loading observations), source citations above for models.
//! ### 3.2 Safe speed selection and qualification
//!
//! **Project policy.** Offer native speed only at first. `1× native` means 75/s
//! for front/top and 150/s for CDZ. No source establishes an above-native
//! lossless ceiling for a specific unpatched BIOS on a timed DMA
//! implementation. In particular MAME's working 75 Hz CDZ path and `FBNeo`'s 225
//! Hz compatibility scheduler cannot establish either an upper or lower
//! lossless bound for all BIOSes. The owner's FMV run consumed about 9,020
//! sectors near frame 1,800 in MAME's CDZ machine at an intended 75 sectors/s.
//! Its application-level ring pauses at 128 sectors and resumes at 48. This is
//! a useful stress fixture, and is **single-source (owner,
//! emulator-measured)**. It does not qualify 2× data delivery or unmodified
//! BIOS service time. FMV player `docs/benchmarks.md:19-39` and
//! `docs/architecture.md:71-86`.
//!
//! ```text
//! Firmware family on a supported board              Initial exposed rate  Candidate tests in order (multiples of that board's native data rate)
//! Original FRONT-SP1                                75/s                  1.25× (93.75/s), 1.5× (112.5/s), 2× (150/s)
//! Original TOP-SP1 and later TOP-SP1 variants       75/s                  Same candidates, qualify each firmware hash and board combination independently
//! Original CDZ TOP-SPD                              150/s                 1.25× (187.5/s), 1.5× (225/s), 2× (300/s)
//! Universe BIOS CD (each supported hash and board)  Native board rate     Same candidate ladder for each board. Keep the two stock ceilings independent
//! ```
//!
//! These rates are unpaced test candidates. The separate flow-controlled 2×,
//! 4×, 8× and As fast as possible choices follow the enhancement policy in
//! ADR-0016 (`docs/adr/0016-neo-geo-cd-family.md`). Expose an unpaced candidate
//! only after sustained and adversarial tests pass for that exact board and
//! BIOS hash. Select a conservative point at or below the measured failure
//! threshold with slack across phases and workloads. Universe BIOS's reported
//! copy improvements and sector-check setting are firmware behaviour. \[15],
//! \[14], M-NGCD plan, [U-0725].
//!
//! The useful limit is the slower of production and consumption under a finite
//! ring, plus the time between requests. A 64 KiB ring holds 27 complete raw
//! strides before new bytes overlap old bytes. The live notification and PT
//! register can already be replaced at the *next* publication. Pending is a
//! latch, so two sectors can coalesce into one service even though the old
//! bytes survive. Measure decode publication → IRQ service → PT capture → last
//! required transfer byte and copy completion separately. At 75 and 150/s, a
//! one-publication deadline is 13⅓ and 6⅔ ms respectively. At 225/s it is about
//! 4.444 ms. At 300/s it is 3⅓ ms. A service bound of `L` seconds and native
//! rate `R` gives a necessary one-deep condition `multiplier × R × L < 1` for
//! the path that consumes one publication per IRQ. CPU/DMA overlap and guest
//! buffering can change which milestone is the deadline. The formula bounds the
//! model. The deadline still needs measurement. `ref:
//! geolith@b165a0d:src/geo_lc8951.c:88-117`, `ref:
//! geolith@b165a0d:src/geo_cd.c:169-185,1793-1813` (**single-source (Geolith)**
//! for storage/notification structure), S15 p. 3 (**official** for chip
//! capacity).
//!
//! Scale only delivery of data sectors in the speed enhancement. For native
//! mode preserve the reference's communication schedule. For enhancement mode
//! keep communication at the native mode's rate even if its phase now differs
//! from publication. Keep the same seek model, time for register strobes, DMA
//! and CPU copies, and audio clock in both modes. Keep these knobs independent
//! so a future measured seek model can replace one of them. Trace native mode
//! without artificial ready/ack pacing. If enhancement introduces consumer
//! backpressure, retain the unread sector and head address until eligible, cap
//! buffered work, deliver it on an eligible future tick, and avoid a catch-up
//! burst. That pacing changes the guest-visible timeline and needs an explicit
//! registered policy. An overrun test must also run with pacing disabled.
//! Record policies and properly resolved rates in savestates, movies and
//! netplay, and have ADR-0016 specify integrity admission under ADR-0005.
//! M-NGCD plan (D4), [U-0725].
//!
//! Proposed acceptance tests (a later implementation assignment):
//!
//! 1. Run a synthetic disc with thousands of consecutively numbered data
//!    sectors, wrapping the decoder buffer repeatedly. Load through the real
//!    BIOS, then compare a destination digest and the complete published and
//!    consumed LBA sequences. Exercise small files, multiple file types, and
//!    same- and different-position requests in the BIOS. For each profile
//!    record wall time separately from emulated time, the complete
//!    firmware/media hashes and option state, then repeat with host throttling
//!    changed.
//!
//! 2. Exercise IRQ mask holds, long competing interrupts, phase around a sector
//!    boundary, transfers in flight, wrap, explicit pause/resume, track changes
//!    and save/restore before acknowledgment. Compare earliest overwrite versus
//!    final consumer use, decoder-latch coalescing versus dropped DMA bytes,
//!    retried reads and lead-out. Force starvation to distinguish a paced hold
//!    from ring overwrite. Require zero unexpected missing/duplicate sectors at
//!    each exposed rate and stable state and audio digests across restores.
//!
//! 3. Run audio-only and mixed-mode fixtures with known sample ramps and track
//!    boundaries. Require unchanged sample count, pitch, pause/seek position
//!    and CD-DA digest for a fixed audio-only emulated interval at every data
//!    speed. Run the owner's FMV and CD-DA homebrew after the synthetic probes.
//!    Exercise CD player track skip, and report retail boot-to-load time
//!    separately from sustained throughput. FMV player
//!    `docs/architecture.md:71-86` and Hong Kong 97
//!    `docs/verification.md:26-29`.
//!
//! ## 4. Disc media contract
//!
//! Each sector is on a normalized timeline with track type, track/index, INDEX
//! 01 origin, stored and virtual gaps, control bits and lead-out. For M-NGCD's
//! initial integration, use one Mode 1 data track at track 1 followed by zero
//! or more CD-DA tracks, or an audio-only layout. Maintain a conventional
//! absolute 150-frame program origin and distinguish LBA from importer absolute
//! frames. Keep host decompression latency outside emulated time. \[16]
//! (**single-source (`NeoGeoDev`)** for supported game-disc layout), \[10]
//! (**official** for frame/address conventions), the disc media spec
//! (`crates/top-content/src/disc/stream.rs`) for current project transport.
//!
//! ```text
//! Source                           Preserved by the format / current import                                                                                                                                                                                                                                                                                                                                                     What this can establish
//! Raw CUE/BIN `MODE1/2352`         All 2,352 supplied main-channel bytes, including sync, header, EDC, reserved bytes and P/Q error-correction parity. CUE gives declared indices, gaps and control flags. An ordinary 2352 BIN supplies no 96-byte subcode. The repo preserves raw header anomalies and generates position P/Q from the layout.                                                                                A mismatch of supplied bytes and expected EDC/ECC, or an unusual header, is observable. A valid sector still may come from a rip already corrected upstream. Explicit CUE indices can carry a position-index pattern without any original Q CRC or lead-in.
//! Cooked CUE/BIN/ISO `MODE1/2048`  User bytes only. Construct consistent Mode 1 sync, BCD header, EDC/reserve/ECC and ordinary position P/Q. A formerly malformed byte in the user field can still be present.                                                                                                                                                                                                                  ISO filesystem and supplied user bytes. The source cannot establish original parity, flags, whether the drive corrected it, or subcode outside declared layout.
//! CHD v5, `MODE1_RAW` or `MODE1`   2,448-byte CHD units contain a main-channel field and a 96-byte subcode field. Interpret per track metadata. `MODE1_RAW` preserves the input raw main channel. `MODE1` authoring supplies only the cooked user bytes. The loader reconstructs the rest. Use the metadata for pregaps/postgaps and skip hunk/track padding.                                                                   A raw CHD can preserve exactly the malformed main-channel bytes of its source. Its CD codec can omit/regenerate verified sync/ECC, so malformed ECC does not disappear merely because of compression. Authoring from a cooked/corrected source cannot recover what was lost.
//! CHD `RW`, `RW_RAW`, `NONE`       Current importer unpacks channel-major `RW`, keeps packed `RW_RAW`, and synthesizes P/Q for `NONE`. For stored subcode, current `merge_sub` keeps stored P/Q with valid Q CRC, otherwise replaces P/Q with synthesized position and keeps stored R–W. CHD track metadata represents INDEX 00/01. Higher index positions require preserved Q or extra evidence, unlike explicit CUE indices.  Valid supplied Q can carry original index transitions and CONTROL. Bad Q cannot be observed through current normalized frames. 96-byte field capacity or zero-filled subcode alone is no evidence of an original Q stream.
//! CD-DA                            2,352 audio bytes per raw sector, normalized to 588 stereo pairs. Board playback uses the normalized audio timeline, including stored/virtual gaps where represented.                                                                                                                                                                                                                        Sample values and track boundaries. The guest can play audio with synthesized ordinary Q when metadata suffices.
//! ```
//!
//! Format evidence: \[10] §§14–15, 20 and Annex C (**official**), `ref:
//! mame@7713cf7:src/lib/util/chdcodec.cpp:344-389,423-451` (single-source
//! (MAME) for codec behaviour), \[17]. Current importer at `c08cb917`:
//! `crates/top-content/src/disc/cue.rs:53-81`, `model.rs:32-55`,
//! `import.rs:1156-1192`, `chd.rs:350-392,466-482,591-695`, and the disc
//! content spec (`crates/top-content/src/disc/mod.rs`). The importer accepts Mode 1
//! and audio for CUE/CHD. Plain Mode 2, XA, rips carrying C2 flags, CD-R ATIP,
//! a physical lead-in, and ordinary raw 2448-byte BIN as a CUE track are beyond
//! this demo. Keep missing evidence explicit. CD-ROM ECC P/Q parity is distinct
//! from CD subchannels P and Q.
//!
//! **Project policy.** The protection path needs provenance at the individual
//! sector or range: supplied versus reconstructed main-channel bytes, supplied
//! valid or invalid Q versus layout-derived Q, and explicit layout indices
//! versus synthesized index defaults. Full byte preservation for invalid stored
//! Q requires an NGCD evidence view alongside the existing merged Mega CD view.
//! Keep supplied raw headers and anomalous bytes available to decoder modes
//! that read them. A raw header/EDC mismatch alone is insufficient to identify
//! either an original pressing or an intentional malformed sector. Include the
//! consumed evidence view in media identity when it affects guest results.
//! [U-0726].
//! ## 7. ADR-0016 decisions and unknowns
//!
//! ADR-0016 needs to fix the time grid and event ordering, the decoder/profile
//! and shared helper boundary, exact versus compatibility exposure for
//! unresolved chip behavior, the tested data-speed list and pacing policy,
//! evidence layers and media identity, protection Off's registered mechanisms
//! and integrity admission, what a "verified" protection record matches on
//! (content signature, disc hash or both), and one family resolver with
//! conflict/explicit-launch rules.
//!
//! - [U-0715] / [U-0716] / [U-0717] — Serial timing, mechanism states, Q and
//!   CD-DA transitions.
//!
//! - [U-0718] / [U-0719] / [U-0720] / [U-0721] / [U-0722] — Fitted SRAM,
//!   pointer layout, register extensions, EDAC and IRQ lifetime.
//!
//! - [U-0723] / [U-0724] / [U-0725] — Recognition signal, mechanical latency
//!   and per-BIOS sustained data ceiling.
//!
//! - [U-0726] / [U-0727] / [U-0728] / [U-0729] — Media evidence, firmware check
//!   coverage, later checks and corpus variants.
//!
//! # Known unknowns
//!
//! - [U-0715] — serial handshake timing
//! - [U-0755] — Data start phase after Play, Move to track and Resume
//! - [U-0716] — mechanism states and boot
//! - [U-0717] — subq position and cdda edges
//! - [U-0723] — disc recognition queries
//! - [U-0751] — CD-DA mute, transition and de-emphasis
//! - [U-0722] — decoder irq lifetime
//! - [U-0724] — mechanical latency model
//! - [U-0725] — per bios data speed ceiling
//! - [U-0726] — media protection evidence
//! - [U-0718] — decoder sram capacity and c2
//! - [U-0719] — decoder sector buffer layout
//! - [U-0720] — decoder indexed controls and reset
//! - [U-0721] — error correction flags and xa
//! - [U-0727] — cdz checksum and auxiliary sector
//! - [U-0728] — in game checks and pressings
//! - [U-0729] — protection removed corpus provenance
//!
//! # References
//!
//! 1. S15, [S15](https://dtsheet.com/doc/309863/sanyo-lc89515k)
//!
//! 2. S13,
//!    [S13](https://www.bitsavers.org/components/sanyo/_dataSheets/LC89513K.pdf)
//!
//! 3. S,
//!    [S](https://drive.google.com/open?id=1GgCrO7hf846cfpiuOOCu4DU-bykYsjv9)
//!
//! 4. CDROM-2 board, [CDROM-2
//!    board](https://wiki.neogeodev.org/index.php/CDROM-2_board)
//!
//! 5. LC89515,
//!    [LC89515](https://wiki.neogeodev.org/index.php?title=LC89515&oldid=5416)
//!
//! 6. CDM4-2 board, [CDM4-2
//!    board](https://wiki.neogeodev.org/index.php?title=NEO-CDM4-2_board&oldid=5320)
//!
//! 7. CDZ, [CDZ](https://wiki.neogeodev.org/index.php?title=CDZ&oldid=4971)
//!
//! 8. Drive control, [Drive
//!    control](https://wiki.neogeodev.org/index.php?title=CD_drive_control&oldid=8312)
//!
//! 9. Drive pins, [Drive pins](https://wiki.neogeodev.org/index.php/CD_drive)
//!
//! 10. ECMA-130,
//!     [ECMA-130](https://ecma-international.org/publications-and-standards/standards/ecma-130/)
//!
//! 11. Drive commands, [Drive
//!     commands](https://wiki.neogeodev.org/index.php?title=CD_drive_commands&oldid=8456)
//!
//! 12. CDDA levels, [CDDA
//!     levels](https://wiki.neogeodev.org/index.php?title=Reading_CDDA_sound_levels&oldid=8302)
//!
//! 13. Loading time, [Loading
//!     time](https://wiki.neogeodev.org/index.php?title=Loading_time&oldid=4396)
//!
//! 14. Razoola interview, [Razoola
//!     interview](https://neogeocdworld.info/html/interview/interview_Razoola.htm)
//!
//! 15. System ROM, [System
//!     ROM](https://wiki.neogeodev.org/index.php/System_ROM)
//!
//! 16. Burning CDs, [Burning
//!     CDs](https://wiki.neogeodev.org/index.php/Burning_CDs)
//!
//! 17. chdman, [chdman](https://docs.mamedev.org/tools/chdman.html#createcd)
//!
//! 18. [CDZ Pause/Resume reports](https://github.com/Tower-of-Power/topemu/issues/5165).
//!
//! 19. [Sector lost after Play](https://github.com/Tower-of-Power/topemu/issues/5463).
//!
//! [U-0755]: ../../../../docs/unknowns/U-0755-ngcd-cdz-data-resume-phase.md
//! [U-0715]: archived source
//! [U-0716]: archived source
//! [U-0717]: archived source
//! [U-0723]: archived source
//! [U-0751]: archived source
//! [U-0722]: archived source
//! [U-0724]: archived source
//! [U-0725]: archived source
//! [U-0726]: archived source
//! [U-0718]: archived source
//! [U-0719]: archived source
//! [U-0720]: archived source
//! [U-0721]: archived source
//! [U-0727]: archived source
//! [U-0728]: archived source
//! [U-0729]: archived source
use super::{
    Board, Grid,
    options::{CdzBootRecord, PROTECTION_HACK, ProtectionMode, ProtectionRules},
};
use crate::{
    CdMedia, CdTrack, EvidenceHasher, Frame, FrameSource, IndexEvidence, MainChannelEvidence,
    MediaFault, SectorEvidence, SectorKind, SubcodeEvidence, iso9660,
    profile::{Hooks, Stage},
    q_position_index,
};
use sha2::{Digest, Sha256};
use top_bus::{NgcdProtectionLayer, NgcdProtectionReason};
use top_state::pod_enum;
use top_state::pod_struct;

#[derive(Clone, Copy)]
pub(super) struct Link {
    command: [u8; 10],
    response: [u8; 10],
    send: u8,
    receive: u8,
    clock_high: bool,
}

pod_struct!(Link {
    1 => command: [u8; 10], 2 => response: [u8; 10],
    3 => send: u8 => 0..10, 4 => receive: u8 => 0..10, 5 => clock_high: bool,
});

impl Link {
    pub(super) const fn new() -> Self {
        Self {
            command: [0; 10],
            response: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0xa],
            send: 0,
            receive: 9,
            clock_high: true,
        }
    }

    pub(super) fn reset_pointers(&mut self) {
        self.send = 0;
        self.receive = 9;
        self.clock_high = true;
    }

    pub(super) fn read(self) -> u8 {
        self.response[usize::from(self.receive)] | (u8::from(self.clock_high) << 4)
    }

    pub(super) fn write(&mut self, data: u8) {
        self.command[usize::from(self.send)] = data & 0x0f;
    }

    pub(super) fn control(&mut self, data: u8) {
        match data {
            1 => {
                self.send = (self.send + 1) % 10;
            }
            2 => {
                self.receive = (self.receive + 1) % 10;
                self.clock_high = false;
            }
            3 => self.clock_high = true,
            _ => {}
        }
    }

    pub(super) fn completed(&self) -> Option<[u8; 10]> {
        (self.send == 0).then_some(self.command)
    }

    pub(super) fn valid(self) -> bool {
        self.command
            .into_iter()
            .chain(self.response)
            .all(|n| n < 16)
            && checksum(&self.response) == self.response[9]
    }
}

fn checksum(packet: &[u8; 10]) -> u8 {
    !packet[..9].iter().fold(5, |sum, nibble| sum + nibble) & 0x0f
}

const PROGRAM: u32 = 150;
const FRAMES_PER_SECOND: u32 = 75;
pub(super) const PAIRS: u16 = 588;

/// A validated immutable timeline for the NGCD drive.
#[derive(Clone)]
pub struct Disc {
    media: CdMedia,
    identity: [u8; 32],
    evidence_digest: [u8; 32],
    data_user_sha256: Option<[u8; 32]>,
    data_raw_sha1: Option<[u8; 20]>,
}

/// A layout outside the NGCD disc contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscAdmissionError {
    MissingTrackOne,
    ProgramOrigin { absolute: u32 },
    Unbacked,
    DataAfterTrackOne,
}

impl core::fmt::Display for DiscAdmissionError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::MissingTrackOne => f.write_str("NGCD disc has no track one"),
            Self::ProgramOrigin { absolute } => {
                write!(
                    f,
                    "NGCD track one INDEX 01 must be at absolute frame {PROGRAM}, got {absolute}"
                )
            }
            Self::Unbacked => f.write_str("NGCD disc has no readable program area"),
            Self::DataAfterTrackOne => f.write_str("NGCD permits Mode 1 data only on track one"),
        }
    }
}

impl Disc {
    /// Admit an audio-only disc or one Mode 1 track followed by audio.
    /// The provider must supply normalized, little-endian stereo audio.
    ///
    /// # Errors
    /// Rejects a missing program area, an unnormalized track one INDEX 01,
    /// or data tracks after track one. INDEX 01 is the drive's logical sector zero.
    pub fn new(media: CdMedia) -> Result<Self, DiscAdmissionError> {
        let first = media
            .tracks()
            .first()
            .ok_or(DiscAdmissionError::MissingTrackOne)?;
        if first.index_one != PROGRAM {
            return Err(DiscAdmissionError::ProgramOrigin {
                absolute: first.index_one,
            });
        }
        if !media.contains_frame(PROGRAM) {
            return Err(DiscAdmissionError::Unbacked);
        }
        if media.tracks().iter().skip(1).any(|t| t.data) {
            return Err(DiscAdmissionError::DataAfterTrackOne);
        }
        let (evidence_digest, data_user_sha256) = if let Some(ev) = media.evidence() {
            (ev.evidence_digest(), ev.data_track_user_sha256())
        } else {
            let mut ev_hasher = EvidenceHasher::new(media.lead_out());
            let mut data_hasher = first.data.then(Sha256::new);
            let data_end = media
                .tracks()
                .get(1)
                .map_or(media.lead_out(), |next| next.start);
            let mut sector = Frame::default();
            for frame in 0..media.lead_out() {
                let track_idx = media.tracks().partition_point(|t| t.start <= frame);
                let track = &media.tracks()[track_idx - 1];
                let in_gap = frame < track.index_one;
                ev_hasher.push(SectorEvidence {
                    main: if in_gap {
                        MainChannelEvidence::VirtualGap
                    } else {
                        MainChannelEvidence::Unknown
                    },
                    subcode: SubcodeEvidence::Synthesized,
                    index: IndexEvidence::Synthesized(u8::from(!in_gap)),
                });
                if let Some(hasher) = data_hasher.as_mut()
                    && frame >= PROGRAM
                    && frame < data_end
                    && media.read_normalized(frame, &mut sector).is_ok()
                {
                    hasher.update(&sector.raw[16..2064]);
                }
            }
            (ev_hasher.finish(), data_hasher.map(|h| h.finalize().into()))
        };
        let mut hash = Sha256::new();
        hash.update(b"NGCD normalized drive view v2");
        hash.update(media.identity());
        hash.update(media.media_digest());
        hash.update(evidence_digest);
        hash.update(media.lead_out().to_le_bytes());
        for track in media.tracks() {
            hash.update(track.start.to_le_bytes());
            hash.update(track.index_one.to_le_bytes());
            hash.update([u8::from(track.data)]);
        }
        let data_raw_sha1 = media.evidence().and_then(|ev| ev.data_track_raw_sha1());
        Ok(Self {
            media,
            identity: hash.finalize().into(),
            evidence_digest,
            data_user_sha256,
            data_raw_sha1,
        })
    }

    #[must_use]
    pub const fn identity(&self) -> [u8; 32] {
        self.identity
    }

    #[must_use]
    pub const fn evidence_digest(&self) -> [u8; 32] {
        self.evidence_digest
    }

    /// SHA-256 of track 1's 2,048 user bytes from INDEX 01 through its last
    /// program sector in ascending LBA order (`None` for audio-only discs).
    #[must_use]
    pub const fn data_track_user_sha256(&self) -> Option<[u8; 32]> {
        self.data_user_sha256
    }

    /// Redump SHA-1 over track 1's original 2,352-byte program sectors.
    #[must_use]
    pub const fn data_track_raw_sha1(&self) -> Option<[u8; 20]> {
        self.data_raw_sha1
    }

    /// Hash the first full Mode 1 payload of the ISO root CPY.TXT.
    pub(super) fn cpy_record(&self) -> Option<CdzBootRecord> {
        let tracks = self.media.tracks();
        if !tracks[0].data {
            return None;
        }
        let end = tracks
            .get(1)
            .map_or(self.media.lead_out(), |next| next.start);
        let mut read = |lba| {
            let mut sector = Frame::default();
            self.read(PROGRAM + lba, &mut sector).map_err(|_| ())?;
            if sector.kind != SectorKind::Mode1 {
                return Err(());
            }
            Ok(sector.raw[16..2064].try_into().unwrap())
        };
        let mut track = iso9660::DataTrack::new(end.checked_sub(PROGRAM)?, &mut read);
        let volume = iso9660::primary_volume(&mut track).ok()??;
        let mut lba = None;
        let mut ambiguous = false;
        volume
            .visit_root_files(&mut track, |name, extent| {
                if extent.bytes != 0 && name.eq_ignore_ascii_case(b"CPY.TXT") {
                    ambiguous |= lba
                        .replace(extent.start)
                        .is_some_and(|lba| lba != extent.start);
                }
            })
            .ok()?;
        if ambiguous {
            return None;
        }
        let lba = lba?;
        let sha256 = Sha256::digest(track.block(lba).ok()?).into();
        Some(CdzBootRecord { lba, sha256 })
    }

    /// Inspect the NGCD evidence view for one absolute frame (`0..lead_out`).
    ///
    /// # Errors
    /// Reports host I/O, CRC, or bounds faults without inventing bytes.
    pub fn sector_evidence(&self, frame: u32) -> Result<SectorEvidence, MediaFault> {
        if let Some(ev) = self.media.evidence() {
            return ev.sector_evidence(frame);
        }
        let (_, track) = self.track(frame);
        let mut sector = Frame::default();
        self.read(frame, &mut sector)?;
        let mut q = [0u8; 12];
        for (byte, symbols) in q.iter_mut().zip(sector.subcode.chunks_exact(8)) {
            for symbol in symbols {
                *byte = (*byte << 1) | ((symbol >> 6) & 1);
            }
        }
        let in_gap = frame < track.index_one;
        let index = q_position_index(&q).map_or_else(
            || IndexEvidence::Synthesized(u8::from(!in_gap)),
            IndexEvidence::Synthesized,
        );
        Ok(SectorEvidence {
            main: if in_gap {
                MainChannelEvidence::VirtualGap
            } else {
                MainChannelEvidence::Unknown
            },
            subcode: SubcodeEvidence::Synthesized,
            index,
        })
    }

    pub(super) fn tracks(&self) -> &[CdTrack] {
        self.media.tracks()
    }

    pub(super) const fn end(&self) -> u32 {
        self.media.lead_out()
    }

    fn track(&self, frame: u32) -> (u8, &CdTrack) {
        let n = self.tracks().partition_point(|t| t.start <= frame);
        (u8::try_from(n).unwrap(), &self.tracks()[n - 1])
    }

    pub(super) fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        self.media.read_normalized(frame, out)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Status {
    Idle = 0,
    Playing = 1,
    Paused = 4,
    Toc = 9,
    End = 12,
}

pod_enum!(Status: u8 { Idle = 0, Playing = 1, Paused = 4, Toc = 9, End = 12 });

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Stream {
    None,
    Data,
    Audio,
}

pod_enum!(Stream: u8 { None = 0, Data = 1, Audio = 2 });

#[derive(Clone, Copy)]
pub(super) struct Drive {
    pub(super) link: Link,
    pub(super) inserted: Option<u8>,
    pub(super) last_service: u64,
    status: Status,
    stream: Stream,
    head: u32,
    audio_frame: u32,
    audio_pair: u16,
    pub(super) last_data: u64,
    pub(super) recognition_probed: bool,
}

pod_struct!(Drive {
    1 => link: Link, 2 => inserted: Option<u8>, 3 => last_service: u64,
    4 => status: Status, 5 => stream: Stream, 6 => head: u32,
    7 => audio_frame: u32, 8 => audio_pair: u16 => 0..588,
    9 => last_data: u64, 10 => recognition_probed: bool,
});

/// Previous (v2 File) Drive layout without `last_data` and `recognition_probed`.
#[derive(Clone, Copy)]
pub(super) struct V2Drive {
    link: Link,
    inserted: Option<u8>,
    last_service: u64,
    status: Status,
    stream: Stream,
    head: u32,
    audio_frame: u32,
    audio_pair: u16,
}

pod_struct!(V2Drive {
    1 => link: Link, 2 => inserted: Option<u8>, 3 => last_service: u64,
    4 => status: Status, 5 => stream: Stream, 6 => head: u32,
    7 => audio_frame: u32, 8 => audio_pair: u16 => 0..588,
});

impl V2Drive {
    pub(super) const fn seed(current: &Drive) -> Self {
        Self {
            link: current.link,
            inserted: current.inserted,
            last_service: current.last_service,
            status: current.status,
            stream: current.stream,
            head: current.head,
            audio_frame: current.audio_frame,
            audio_pair: current.audio_pair,
        }
    }

    pub(super) const fn upgrade(self) -> Drive {
        Drive {
            link: self.link,
            inserted: self.inserted,
            last_service: self.last_service,
            status: self.status,
            stream: self.stream,
            head: self.head,
            audio_frame: self.audio_frame,
            audio_pair: self.audio_pair,
            last_data: self.last_service,
            recognition_probed: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ReportContext<'a> {
    pub(super) board: Board,
    pub(super) system_sha256: [u8; 32],
    pub(super) protection: ProtectionMode,
    pub(super) rules: &'a ProtectionRules,
}

#[derive(Clone, Copy)]
pub(super) enum DriveReportEvent {
    Substitution {
        reason: NgcdProtectionReason,
        lba: u32,
        request: u8,
    },
    EvidenceUnavailable {
        layer: NgcdProtectionLayer,
        lba: u32,
        query: u8,
    },
}

impl Drive {
    pub(super) const fn new(at: u64) -> Self {
        Self {
            link: Link::new(),
            inserted: None,
            last_service: at,
            status: Status::Idle,
            stream: Stream::None,
            head: PROGRAM,
            audio_frame: PROGRAM,
            audio_pair: 0,
            last_data: at,
            recognition_probed: false,
        }
    }

    pub(super) fn stop(&mut self) {
        self.status = Status::Idle;
        self.stream = Stream::None;
    }

    pub(super) fn reset_position(&mut self) {
        self.stop();
        self.head = PROGRAM;
        self.audio_frame = PROGRAM;
        self.audio_pair = 0;
        self.recognition_probed = false;
    }

    pub(super) fn period(&self, board: Board) -> u64 {
        match (self.status, self.stream) {
            (Status::Playing, Stream::Data) if board == Board::Cdz => Grid::CDZ_DATA_SECTOR,
            (Status::Playing, Stream::Data | Stream::Audio) => Grid::DATA_SECTOR,
            _ => Grid::IDLE_COMM,
        }
    }

    pub(super) const fn is_data_playing(&self) -> bool {
        matches!((self.status, self.stream), (Status::Playing, Stream::Data))
    }

    pub(super) const fn is_audio_playing(&self) -> bool {
        matches!((self.status, self.stream), (Status::Playing, Stream::Audio))
    }

    pub(super) fn data_frame(&self) -> Option<u32> {
        self.is_data_playing().then_some(self.head)
    }

    pub(super) fn audio_cursor(&self) -> Option<(u32, u16)> {
        self.is_audio_playing()
            .then_some((self.audio_frame, self.audio_pair))
    }

    pub(super) fn data_step(&mut self, disc: &Disc) {
        if self.is_data_playing() {
            self.head = (self.head + 1).min(disc.end());
            if self.head == disc.end() {
                self.status = Status::End;
            } else if !disc.track(self.head).1.data {
                self.stream = Stream::Audio;
                self.restart_audio();
            }
        }
    }

    pub(super) fn audio_comm_step(&mut self, disc: &Disc) {
        if self.is_audio_playing() {
            let limit = disc.end().saturating_sub(1);
            self.head = (self.head + 1).min(limit);
        }
    }

    pub(super) fn advance_audio(&mut self, disc: &Disc) {
        self.audio_pair += 1;
        if self.audio_pair == PAIRS {
            self.audio_frame = (self.audio_frame + 1).min(disc.end());
            self.audio_pair = 0;
        }
    }

    pub(super) fn audio_end(&mut self) {
        self.head = self.audio_frame;
        self.status = Status::End;
    }

    pub(super) fn valid(&self, open: bool) -> bool {
        self.link.valid()
            && (PROGRAM..450_000).contains(&self.head)
            && (PROGRAM..450_000).contains(&self.audio_frame)
            && (!open && self.inserted.is_some() || self.status == Status::Idle)
    }

    pub(super) fn valid_media(&self, discs: &[Disc], muted_read: bool) -> bool {
        let Some(id) = self.inserted else {
            return !muted_read;
        };
        discs.get(usize::from(id)).is_some_and(|disc| {
            (!muted_read || (self.stream == Stream::Audio && !disc.tracks()[0].data))
                && self.head <= disc.end()
                && self.audio_frame <= disc.end()
                && (self.data_frame().is_none() || self.head < disc.end())
        })
    }

    fn restart_audio(&mut self) {
        self.audio_frame = self.head;
        self.audio_pair = 0;
    }

    /// Commit a command, returning whether the old CD-DA sample is withdrawn
    /// and any protection event raised by a `$20` report.
    pub(super) fn command(
        &mut self,
        disc: Option<&Disc>,
        cmd: [u8; 10],
        ctx: ReportContext<'_>,
    ) -> Result<(bool, Option<DriveReportEvent>), MediaFault> {
        let [first, second, _, selector, ..] = cmd;
        let mut reply = [0; 10];
        let mut silence = false;
        let mut status = None;
        let mut report_event = None;
        if checksum(&cmd) == cmd[9] {
            match (first, second, disc) {
                (0, 0, _) => reply = self.link.response,
                (1, 0, _) => {
                    self.stop();
                    silence = true;
                }
                (2, 0, disc) => {
                    report_event = self.report(&mut reply, &cmd, selector, disc, ctx)?;
                }
                (3 | 4 | 0xb, 0, Some(disc)) => {
                    let target = if first == 0xb {
                        bcd(&cmd[2..4])
                            .and_then(|n| n.checked_sub(1))
                            .and_then(|n| disc.tracks().get(n as usize))
                            .map(|t| t.index_one)
                    } else {
                        msf_decode(&cmd[2..8])
                            .filter(|&frame| (PROGRAM..disc.end()).contains(&frame))
                    };
                    if let Some(target) = target {
                        self.head = target;
                        silence = true;
                        if first == 4 {
                            self.status = Status::Paused;
                            self.stream = Stream::None;
                            status = Some(2);
                        } else {
                            self.play(disc, &mut reply);
                        }
                    }
                }
                (6, 0, Some(_)) => {
                    self.status = Status::Paused;
                    silence = true;
                }
                (7, 0, Some(disc)) if self.head < disc.end() => {
                    // The CDZ player resumes the retained LBA after recognition Stop.
                    if self.stream == Stream::None
                        && ctx.board == Board::Cdz
                        && matches!(self.status, Status::Idle | Status::Toc)
                        && !disc.tracks()[0].data
                    {
                        self.stream = Stream::Audio;
                    }
                    if self.stream != Stream::None {
                        self.status = Status::Playing;
                        self.restart_audio();
                        silence = true;
                    }
                }
                (8 | 9, 0, Some(disc)) => {
                    let target = if first == 8 {
                        self.head.saturating_add(FRAMES_PER_SECOND)
                    } else {
                        self.head.saturating_sub(FRAMES_PER_SECOND)
                    };
                    self.head = target.clamp(PROGRAM, disc.end() - 1);
                    self.status = if first == 8 && target >= disc.end() - 1 {
                        silence = true;
                        Status::End
                    } else {
                        Status::Playing
                    };
                    status = Some(3);
                }
                _ => {}
            }
        }
        reply[0] = status.unwrap_or(self.status as u8);
        reply[9] = checksum(&reply);
        self.link.response = reply;
        Ok((silence, report_event))
    }

    fn play(&mut self, disc: &Disc, reply: &mut [u8; 10]) {
        let (track, info) = disc.track(self.head);
        self.stream = if info.data {
            Stream::Data
        } else {
            Stream::Audio
        };
        self.status = Status::Playing;
        self.restart_audio();
        reply[1] = 2;
        reply[2..4].copy_from_slice(&digits(u32::from(track)));
    }

    #[allow(clippy::too_many_lines)]
    fn report(
        &mut self,
        reply: &mut [u8; 10],
        cmd: &[u8; 10],
        selector: u8,
        disc: Option<&Disc>,
        ctx: ReportContext<'_>,
    ) -> Result<Option<DriveReportEvent>, MediaFault> {
        if selector > 7 {
            return Ok(None);
        }
        reply[1] = selector;
        let Some(disc) = disc else {
            if selector == 4 {
                reply[3] = 1;
            }
            return Ok(None);
        };
        if self.status == Status::Idle {
            self.status = Status::Toc;
        }
        let (track, info) = disc.track(self.head);
        let extension = u8::from(info.data) * 4;
        let mut event = None;
        match selector {
            0 | 1 => {
                msf(&mut reply[2..8], self.head);
                reply[8] = extension;
            }
            2 => {
                reply[2..4].copy_from_slice(&digits(u32::from(track)));
                let index = if self.head < disc.end() {
                    let evidence = disc.sector_evidence(self.head)?;
                    if info.data {
                        let data_lba = self.head.saturating_sub(PROGRAM);
                        let has_real_index = matches!(
                            evidence.index,
                            IndexEvidence::SuppliedValidQ(_)
                                | IndexEvidence::AuthoredLayout(2..=99)
                        );
                        if has_real_index {
                            evidence.index.value()
                        } else if ctx
                            .rules
                            .match_position_index(disc, ctx.board, ctx.system_sha256, data_lba)
                            .is_some()
                        {
                            if ctx.protection.bypass_enabled() {
                                event = Some(DriveReportEvent::Substitution {
                                    reason: NgcdProtectionReason::PositionIndex,
                                    lba: data_lba,
                                    request: 0x22,
                                });
                                u8::try_from((1 + data_lba / 300).min(99)).unwrap()
                            } else {
                                event = Some(DriveReportEvent::EvidenceUnavailable {
                                    layer: NgcdProtectionLayer::SubcodeQ,
                                    lba: data_lba,
                                    query: 0x22,
                                });
                                evidence.index.value()
                            }
                        } else {
                            evidence.index.value()
                        }
                    } else {
                        evidence.index.value()
                    }
                } else {
                    1
                };
                reply[4..6].copy_from_slice(&digits(u32::from(index)));
                reply[8] = extension;
            }
            3 => msf(&mut reply[2..8], disc.end()),
            4 => {
                reply[3] = 1;
                reply[4..6].copy_from_slice(&digits(u32::try_from(disc.tracks().len()).unwrap()));
            }
            5 => {
                let info = bcd(&cmd[4..6])
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|n| disc.tracks().get(n as usize));
                if let Some(info) = info {
                    msf(&mut reply[2..8], info.index_one);
                    reply[6] |= u8::from(info.data) << 3;
                    reply[8] = cmd[5];
                }
            }
            6 => {
                if self.head >= disc.end() {
                    self.status = Status::End;
                }
                reply[8] = extension;
            }
            7 => {
                self.recognition_probed = true;
                if disc.tracks()[0].data {
                    if ctx.protection.bypass_enabled() {
                        let matched =
                            ctx.rules
                                .match_recognition(disc, ctx.board, ctx.system_sha256);
                        let payload = matched
                            .map(|rule| rule.payload_byte)
                            .or_else(|| (ctx.board == Board::Cdz).then_some(0x02));
                        if let Some(payload) = payload {
                            reply[2] = payload >> 4;
                            reply[3] = payload & 0x0f;
                            event = Some(DriveReportEvent::Substitution {
                                reason: NgcdProtectionReason::Recognition,
                                lba: 0,
                                request: 0x27,
                            });
                        }
                    } else if ctx.board == Board::Cdz {
                        event = Some(DriveReportEvent::EvidenceUnavailable {
                            layer: NgcdProtectionLayer::PhysicalRecognition,
                            lba: 0,
                            query: 0x27,
                        });
                    }
                }
            }
            _ => unreachable!(),
        }
        Ok(event)
    }
}

fn bcd(digits: &[u8]) -> Option<u32> {
    digits.iter().try_fold(0, |n, &digit| {
        (digit < 10).then_some(n * 10 + u32::from(digit))
    })
}

fn msf_decode(n: &[u8]) -> Option<u32> {
    let (minutes, seconds, frames) = (bcd(&n[..2])?, bcd(&n[2..4])?, bcd(&n[4..])?);
    (seconds < 60 && frames < 75).then_some((minutes * 60 + seconds) * FRAMES_PER_SECOND + frames)
}

fn digits(n: u32) -> [u8; 2] {
    [u8::try_from(n / 10).unwrap(), u8::try_from(n % 10).unwrap()]
}

fn msf(out: &mut [u8], frame: u32) {
    for (field, n) in out
        .chunks_exact_mut(2)
        .zip([frame / 4500, frame / 75 % 60, frame % 75])
    {
        field.copy_from_slice(&digits(n));
    }
}

impl crate::DiagnosticMachine for super::NgcdMachine {
    fn set_diagnostics(&mut self, enabled: bool) {
        self.diagnostics.enable(enabled);
    }

    fn suspend_diagnostics(&mut self, suspended: bool) {
        self.diagnostics.suspend(suspended);
    }

    fn drain_diagnostics(&mut self, sink: &mut dyn FnMut(crate::DiagnosticEvent)) -> u64 {
        self.note_drive();
        self.diagnostics.drain(sink)
    }

    fn diagnostic_drive(&self) -> Option<crate::DriveStatus> {
        use crate::DriveState;
        let drive = &self.controls.drive;
        let (state, disc) = if self.controls.open {
            (DriveState::TrayOpen, None)
        } else if let Some(id) = drive.inserted {
            let state = match drive.status {
                Status::Idle => DriveState::Stopped,
                Status::Playing => DriveState::Playing,
                Status::Paused => DriveState::Paused,
                Status::Toc => DriveState::Toc,
                Status::End => DriveState::End,
            };
            (state, Some(&self.config.discs[usize::from(id)]))
        } else {
            (DriveState::NoDisc, None)
        };
        let audio = drive.is_audio_playing();
        let frame = if audio { drive.audio_frame } else { drive.head };
        Some(crate::DriveStatus {
            drive: crate::Drive::NeoGeoCd,
            state,
            track: disc
                .filter(|d| (PROGRAM..d.end()).contains(&frame))
                .map(|d| d.track(frame).0),
            lba: top_bus::telemetry::lba(frame),
            audio,
        })
    }
}

fn diagnostic_command(
    disc: Option<&Disc>,
    cmd: &[u8; 10],
    reply: Option<[u8; 10]>,
) -> crate::DiagnosticEvent {
    let op = cmd[0];
    let track = match op {
        0xb => bcd(&cmd[2..4]).and_then(|n| u8::try_from(n).ok()),
        2 if cmd[3] == 5 => bcd(&cmd[4..6]).and_then(|n| u8::try_from(n).ok()),
        _ => None,
    };
    let frame = match op {
        3 | 4 => msf_decode(&cmd[2..8]),
        0xb => track
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| disc?.tracks().get(usize::from(n)).map(|t| t.index_one)),
        _ => None,
    };
    let target = frame.filter(|f| disc.is_some_and(|d| (PROGRAM..d.end()).contains(f)));
    crate::DiagnosticEvent::DriveCommand {
        drive: crate::Drive::NeoGeoCd,
        op,
        query: (op == 2).then_some(cmd[3]),
        track: track.or_else(|| Some(disc?.track(target?).0)),
        lba: frame.map(top_bus::telemetry::lba),
        valid_packet: cmd[1] == 0 && checksum(cmd) == cmd[9],
        invalid_target: matches!(op, 3 | 4 | 0xb) && target.is_none(),
        reply_status: reply.filter(|_| matches!(op, 0 | 2)).map(|r| [r[0], r[1]]),
    }
}

impl super::Controls {
    fn start_data(&mut self, board: Board, speed: super::CdSpeed, at: u64) {
        let interval = self.publication_interval(board, speed);
        self.drive.last_data = if speed.flow_controlled() {
            at
        } else {
            // Keep the divider phase, but no decoder slots accrued before the stream.
            at - (at - self.drive.last_service) % interval
        };
        self.next_data = super::later(self.drive.last_data, interval);
    }
}

impl super::NgcdMachine {
    fn note_drive(&mut self) {
        use crate::DiagnosticMachine as _;
        if self.diagnostics.enabled() {
            let status = self.diagnostic_drive().expect("Neo Geo CD drive");
            self.diagnostics.drive_changed(status);
            self.diagnostics.changed(
                top_bus::telemetry::Signal::Mute,
                crate::DiagnosticEvent::CddaMute {
                    drive: crate::Drive::NeoGeoCd,
                    muted: !status.audio || self.audio.muted_read,
                },
            );
        }
    }

    fn note_decoder_sector(
        diagnostics: &mut top_bus::telemetry::Ring,
        decoder: &super::decoder::Decoder,
        frame: u32,
    ) {
        if diagnostics.enabled() {
            let drive = crate::Drive::NeoGeoCd;
            let lba = top_bus::telemetry::lba(frame);
            diagnostics.push(crate::DiagnosticEvent::SectorRead { drive, lba });
            if let Some(no_sync) = decoder.diagnostic_error() {
                diagnostics.push(crate::DiagnosticEvent::DecoderError {
                    drive,
                    lba,
                    no_sync,
                });
            }
        }
    }

    fn rephase_drive(&mut self, old: u64) {
        let board = self.config.profile.board;
        let c = &mut self.controls;
        let period = c.drive.period(board);
        if period != old {
            c.next_comm = super::later(c.drive.last_service, period);
        }
        if !c.drive.is_data_playing() {
            c.drive.last_data = c.drive.last_service;
            c.next_data = u64::MAX;
        }
    }

    pub(super) fn change_lid(&mut self, open: bool, at: u64) {
        let period = self.controls.drive.period(self.config.profile.board);
        self.controls.open = open;
        self.controls.drive.reset_position();
        self.audio.muted_read = false;
        self.rephase_drive(period);
        self.audio.set_cdda(at, [0; 2]);
        self.audio_sector = None;
        self.note_drive();
    }

    #[allow(clippy::too_many_lines)] // Command, protection and audio effects share this strobe.
    pub(super) fn drive_strobe<X: crate::Exec>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        req: top_bus::CycleReq,
        at: u64,
    ) -> Result<Option<[u8; 10]>, MediaFault> {
        if !req.kind.is_write() || req.addr & 0xf0_0000 != 0xf0_0000 {
            return Ok(None);
        }
        let hooks = exec.policy().hooks();
        let _drive = hooks.scope(Stage::CdDrive);
        let board = self.config.profile.board;
        let period = self.controls.drive.period(board);
        let was_data = self.controls.drive.is_data_playing();
        let system_sha256 = self.memory.firmware.identity.system_sha256;
        let c = &mut self.controls;
        let mut response = None;
        let word = req.size == top_bus::Size::Word;
        let (mute, report_event, disc_index) = match (req.addr & 0x1ff, word) {
            (0, true) => {
                if self.diagnostics.enabled() {
                    let mut stop = [0; 10];
                    stop[0] = 1;
                    stop[9] = checksum(&stop);
                    self.diagnostics.push(diagnostic_command(None, &stop, None));
                }
                c.drive.stop();
                self.audio.muted_read = false;
                (true, None, None)
            }
            (0x164, true) | (0x165, false) if req.data.to_le_bytes()[0] == 1 => {
                let Some(cmd) = c.drive.link.completed() else {
                    return Ok(None);
                };
                let disc_index = (!c.open).then_some(c.drive.inserted).flatten();
                let disc = disc_index.map(|id| &self.config.discs[usize::from(id)]);
                let ctx = ReportContext {
                    board,
                    system_sha256,
                    protection: self.config.options.protection,
                    rules: &self.config.options.rules,
                };
                let result = c.drive.command(disc, cmd, ctx);
                if self.diagnostics.enabled() {
                    let reply = result.is_ok().then_some(c.drive.link.response);
                    self.diagnostics.drive_command(
                        diagnostic_command(disc, &cmd, reply),
                        cmd,
                        reply,
                    );
                }
                let (mute, report_event) = result?;
                if !was_data && c.drive.is_data_playing() {
                    c.start_data(board, self.config.options.speed, at);
                }
                // A final Play retry can arrive after decoder teardown but
                // before Stop. Keep the read muted across retries and
                // Pause/Resume. Stop, Seek and Move clear the selection.
                if mute && matches!(cmd[0], 1 | 3 | 4 | 0xb) {
                    self.audio.muted_read = cmd[0] == 3
                        && c.drive.is_audio_playing()
                        && (self.audio.muted_read
                            || (c.decoder.enabled() && c.decoder.writes_buffer()))
                        && disc.is_some_and(|d| !d.tracks()[0].data);
                }
                response = Some(c.drive.link.response);
                (mute, report_event, disc_index)
            }
            _ => return Ok(None),
        };
        if let (Some(event), Some(id)) = (report_event, disc_index) {
            let disc_id = self.config.discs[usize::from(id)].identity();
            match event {
                DriveReportEvent::Substitution {
                    reason,
                    lba,
                    request,
                } => {
                    self.controls
                        .protection
                        .record_substitution(at, reason, id, lba, request);
                    if X::OBSERVED {
                        exec.event(
                            super::MAIN,
                            &top_bus::Event::HardwareHypothesis {
                                id: PROTECTION_HACK,
                                at,
                            },
                        );
                        exec.event(
                            super::MAIN,
                            &top_bus::Event::NgcdProtectionSubstitution {
                                at,
                                reason,
                                disc: disc_id,
                                lba,
                                request,
                            },
                        );
                    }
                }
                DriveReportEvent::EvidenceUnavailable { layer, lba, query } => {
                    self.controls
                        .protection
                        .record_unavailable(at, layer, id, lba, query);
                    if X::OBSERVED {
                        exec.event(
                            super::MAIN,
                            &top_bus::Event::NgcdProtectionEvidenceUnavailable {
                                at,
                                layer,
                                disc: disc_id,
                                lba,
                                query,
                            },
                        );
                    }
                }
            }
        }
        if mute {
            let _scope = hooks.scope(Stage::NgcdMix);
            self.audio.set_cdda(at, [0; 2]);
        }
        self.rephase_drive(period);
        self.note_drive();
        Ok(response)
    }

    // When both CD sources are in use, DMA may only fill a staging
    // buffer. The guest masks decoder IRQs while draining it. Reopening
    // that mask is the positive readiness signal, even before the next
    // native header slot. No new deadline can precede the selected rate.
    pub(super) fn decoder_reopened(&mut self, at: u64) {
        let speed = self.config.options.speed;
        let c = &mut self.controls;
        if speed.flow_controlled()
            && c.drive.is_data_playing()
            && c.decoder.enabled()
            && c.decoder.irq_enabled()
        {
            let due = super::later(
                c.drive.last_data,
                speed.data_period(self.config.profile.board),
            );
            c.next_data = c
                .next_data
                .min(due.max(super::later(at, super::CdSpeed::BUS_CYCLE)));
        }
    }

    // A late STAT3 acknowledgement can fall just before the next Max
    // slot. Allow time to read HEAD/PT or arm DTTRG, up to Native.
    pub(super) fn polling_acknowledged(&mut self, at: u64) {
        let c = &mut self.controls;
        if c.drive.is_data_playing() {
            let native = c.drive.period(self.config.profile.board);
            let deadline = super::later(c.drive.last_data, native);
            c.next_data = c.next_data.max(super::later(at, native / 16).min(deadline));
        }
    }

    // HEAD/PT and DECI are one-deep. Stock handlers acknowledge both
    // latches *before* capturing PT. Wait until level 2 is serviceable
    // again. Do not preempt a lower-priority handler either: an early
    // decoder IRQ during VBlank can strand a staged copy until the
    // next field, beyond the native deadline. Polling uses STAT3.
    fn ready_for_data(&self, at: u64) -> bool {
        let c = &self.controls;
        c.decoder.ready_for_sector()
            && !c.irq.decoder_pending()
            && c.dma.release.is_none_or(|end| end <= at)
            && (!c.decoder.irq_enabled()
                || (c.irq.decoder_enabled()
                    && self.main.registers().sr & 0x700 == 0
                    && c.irq.level() == 0))
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn service_drive<X: crate::Exec>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        at: u64,
    ) -> Result<(), MediaFault> {
        let board = self.config.profile.board;
        let speed = self.config.options.speed;
        let protection = self.config.options.protection;
        let system_sha256 = self.memory.firmware.identity.system_sha256;
        while self.controls.next_data.min(self.controls.next_comm) <= at {
            let _scope = exec.policy().hooks().scope(Stage::CdDrive);
            let data_at = self.controls.next_data;
            let comm_at = self.controls.next_comm;
            if data_at <= comm_at && data_at <= at {
                if speed.flow_controlled() && self.controls.decoder.enabled() {
                    let native = self.controls.drive.period(board);
                    let deadline = super::later(self.controls.drive.last_data, native);
                    if data_at < deadline && !self.ready_for_data(at) {
                        // Only early publication requires readiness. Even a
                        // masked polling guest gets the native slot, with
                        // exactly the usual overwrite semantics. Space out
                        // retries and skip a known DMA hold.
                        let retry = super::later(data_at, native / 16);
                        let c = &mut self.controls;
                        c.next_data = retry.max(c.dma.release.unwrap_or(0)).min(deadline);
                        continue;
                    }
                }
                let disc_index = self.controls.drive.inserted.expect("data stream has media");
                let disc = &self.config.discs[usize::from(disc_index)];
                let frame = self
                    .controls
                    .drive
                    .data_frame()
                    .expect("scheduled data tick has data stream");
                if self.controls.decoder.enabled() {
                    let mut sector = Frame::default();
                    disc.read(frame, &mut sector)?;
                    if sector.kind == crate::SectorKind::Mode1 {
                        let lba = frame - PROGRAM;
                        let ctrl0 = self.controls.decoder.ctrl0();
                        let recognition_probed = self.controls.drive.recognition_probed;
                        let mut overlay = None;
                        if protection.bypass_enabled() {
                            if !self.controls.decoder.boot_overlay_consumed
                                && self.controls.decoder.writes_buffer()
                            {
                                let candidate = self
                                    .config
                                    .options
                                    .rules
                                    .match_boot_overlay(
                                        disc,
                                        board,
                                        system_sha256,
                                        lba,
                                        ctrl0,
                                        recognition_probed,
                                    )
                                    .map(|rule| {
                                        (
                                            rule.record_sha256,
                                            (
                                                rule.payload_offset,
                                                rule.expected_byte,
                                                rule.replacement_byte,
                                            ),
                                        )
                                    })
                                    .or_else(|| {
                                        // TOP-SPD's exact protection read (U-0727).
                                        let record =
                                            self.config.cdz_boot_records[usize::from(disc_index)]?;
                                        (record.lba == lba && ctrl0 == 0xa7 && recognition_probed)
                                            .then_some((record.sha256, (0x07ff, 0x00, 0x01)))
                                    });
                                if let Some((expected_hash, bytes)) = candidate {
                                    let record_hash: [u8; 32] =
                                        Sha256::digest(&sector.raw[16..2064]).into();
                                    if record_hash == expected_hash {
                                        overlay = Some(bytes);
                                    }
                                }
                            }
                        } else {
                            let evidence = disc.sector_evidence(frame)?;
                            let matched_rule = self
                                .config
                                .options
                                .rules
                                .match_boot_overlay(
                                    disc,
                                    board,
                                    system_sha256,
                                    lba,
                                    ctrl0,
                                    recognition_probed,
                                )
                                .is_some();
                            if evidence.main != MainChannelEvidence::SuppliedRaw
                                && (self.controls.decoder.correction_bypassed() || matched_rule)
                            {
                                self.controls.protection.record_unavailable(
                                    at,
                                    NgcdProtectionLayer::RawMainChannelParity,
                                    disc_index,
                                    lba,
                                    ctrl0,
                                );
                                if X::OBSERVED {
                                    exec.event(
                                        super::MAIN,
                                        &top_bus::Event::NgcdProtectionEvidenceUnavailable {
                                            at,
                                            layer: NgcdProtectionLayer::RawMainChannelParity,
                                            disc: disc.identity(),
                                            lba,
                                            query: ctrl0,
                                        },
                                    );
                                }
                            }
                        }
                        let (irq, overlay_applied) = self.controls.decoder.publish_with_overlay(
                            &sector.raw,
                            &mut self.memory.ram[super::board::DECODER_RAM],
                            overlay,
                        );
                        if overlay_applied {
                            self.controls.protection.record_substitution(
                                at,
                                NgcdProtectionReason::BootRecordOverlay,
                                disc_index,
                                lba,
                                ctrl0,
                            );
                            if X::OBSERVED {
                                exec.event(
                                    super::MAIN,
                                    &top_bus::Event::HardwareHypothesis {
                                        id: PROTECTION_HACK,
                                        at,
                                    },
                                );
                                exec.event(
                                    super::MAIN,
                                    &top_bus::Event::NgcdProtectionSubstitution {
                                        at,
                                        reason: NgcdProtectionReason::BootRecordOverlay,
                                        disc: disc.identity(),
                                        lba,
                                        request: ctrl0,
                                    },
                                );
                            }
                        }
                        if irq {
                            self.controls.irq.decoder();
                        }
                        Self::note_decoder_sector(
                            &mut self.diagnostics,
                            &self.controls.decoder,
                            frame,
                        );
                        Self::telemetry_buffered(exec, &self.controls.decoder, Some(lba), at);
                        if X::OBSERVED {
                            exec.event(super::MAIN, &top_bus::Event::NgcdSector { at, lba });
                        }
                        Self::telemetry_sector(exec, lba, at);
                    }
                }
                let c = &mut self.controls;
                let old_period = c.drive.period(board);
                c.drive.last_data = data_at;
                c.drive.data_step(disc);
                if c.drive.is_data_playing() {
                    c.next_data =
                        super::later(c.drive.last_data, c.publication_interval(board, speed));
                } else {
                    c.next_data = u64::MAX;
                    c.drive.last_data = c.drive.last_service;
                    let new_period = c.drive.period(board);
                    if new_period != old_period {
                        c.next_comm = super::later(c.drive.last_service, new_period);
                    }
                }
                if comm_at == data_at {
                    c.drive.last_service = comm_at;
                    if !c.drive.is_data_playing() {
                        c.drive.last_data = comm_at;
                    }
                    c.next_comm = super::later(c.drive.last_service, c.drive.period(board));
                    c.irq.communication();
                    if X::OBSERVED {
                        exec.event(super::MAIN, &top_bus::Event::NgcdCommunication { at });
                    }
                }
            } else {
                let c = &mut self.controls;
                let disc = c
                    .drive
                    .inserted
                    .map(|id| &self.config.discs[usize::from(id)]);
                c.drive.last_service = comm_at;
                if let Some(disc) = disc {
                    c.drive.audio_comm_step(disc);
                }
                if !c.drive.is_data_playing() {
                    c.drive.last_data = comm_at;
                }
                c.next_comm = super::later(c.drive.last_service, c.drive.period(board));
                c.irq.communication();
                if X::OBSERVED {
                    exec.event(super::MAIN, &top_bus::Event::NgcdCommunication { at });
                }
            }
        }
        Ok(())
    }

    pub(super) fn next_audio_pair(&self, from: u64) -> u64 {
        let next = if self.controls.drive.audio_cursor().is_some() {
            from.div_ceil(Grid::CDDA_PAIR)
                .max(1)
                .saturating_mul(Grid::CDDA_PAIR)
        } else {
            u64::MAX
        };
        #[cfg(test)]
        let next = next.min(self.audio.fixture_pair(from));
        next
    }

    pub(super) fn service_cdda<X: crate::Exec>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        at: u64,
    ) -> Result<(), MediaFault> {
        #[cfg(test)]
        if at == self.audio.fixture_pair(at) {
            self.audio.deliver_fixture(at, self.controls.open);
        }
        if at == 0 || at % Grid::CDDA_PAIR != 0 {
            return Ok(());
        }
        let Some((frame, pair)) = self.controls.drive.audio_cursor() else {
            return Ok(());
        };
        let hooks = exec.policy().hooks();
        let _drive = hooks.scope(Stage::CdDrive);
        let id = self
            .controls
            .drive
            .inserted
            .expect("audio stream has media");
        let disc = &self.config.discs[usize::from(id)];
        if frame == disc.end() {
            let old = self.controls.drive.period(self.config.profile.board);
            self.controls.drive.audio_end();
            {
                let _scope = hooks.scope(Stage::NgcdMix);
                self.audio.set_cdda(at, [0; 2]);
            }
            self.rephase_drive(old);
            self.note_drive();
            return Ok(());
        }
        let new_sector = self
            .audio_sector
            .as_ref()
            .is_none_or(|(disc, at, _)| (*disc, *at) != (id, frame));
        if new_sector {
            let mut sector = Frame::default();
            disc.read(frame, &mut sector)?;
            self.audio_sector = Some((id, frame, sector));
        }
        let sector = &self.audio_sector.as_ref().unwrap().2;
        // A decoder-directed audio read still clocks a block into the
        // decoder every 588 pairs, independently of the output mute.
        if pair == PAIRS - 1
            && self.audio.muted_read
            && sector.kind == crate::SectorKind::Audio
            && self.controls.decoder.inserts_sync_for_capture()
        {
            if self
                .controls
                .decoder
                .publish_audio(&sector.raw, &mut self.memory.ram[super::board::DECODER_RAM])
            {
                self.controls.irq.decoder();
            }
            Self::telemetry_buffered(exec, &self.controls.decoder, None, at);
            if self.diagnostics.enabled() {
                self.diagnostics.push(crate::DiagnosticEvent::SectorRead {
                    drive: crate::Drive::NeoGeoCd,
                    lba: top_bus::telemetry::lba(frame),
                });
            }
            if X::OBSERVED {
                exec.event(
                    super::MAIN,
                    &top_bus::Event::NgcdAudioSector {
                        at,
                        lba: frame - PROGRAM,
                    },
                );
            }
        }
        // Preserve audio cadence, Q and lead-out during a decoder probe.
        // The meter, mixer and observer all see the same gated pair.
        let sample = if !self.audio.muted_read && sector.kind == crate::SectorKind::Audio {
            let i = usize::from(pair) * 4;
            core::array::from_fn(|ch| {
                let j = i + 2 * ch;
                i16::from_le_bytes([sector.raw[j], sector.raw[j + 1]])
            })
        } else {
            [0; 2]
        };
        self.controls.drive.advance_audio(disc);
        if new_sector {
            self.note_drive();
        }
        {
            let _scope = hooks.scope(Stage::NgcdMix);
            self.audio.set_cdda(at, sample);
        }
        if X::OBSERVED {
            exec.event(
                super::MAIN,
                &top_bus::Event::NgcdCdda {
                    at,
                    lba: frame - PROGRAM,
                    pair,
                    sample,
                },
            );
        }
        Ok(())
    }
}
