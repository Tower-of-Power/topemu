// SPDX-License-Identifier: MPL-2.0
//! LD-ROM² — the `LaserActive` NEC PAC (PAC-N1, PAC-N10, PCE-LP1): the
//! `LaserDisc` register bank, the head shared with CD-ROM², the video
//! overlay, disc sound and firmware rows.
//!
//! # Used in
//!
//! Pioneer CLD-A100 `LaserActive` with a NEC PAC: PAC-N10 (US), PAC-N1
//! (Japan) and the PCE-LP1 (Japan). NTSC only.
//!
//! # Overview
//!
//! The PAC is a Super CD-ROM² class PC Engine (Duo feature set: 512 KiB boot
//! ROM, 192 KiB SRAM, 64 KiB CD RAM, backup RAM, ADPCM, CD registers) plus a
//! player interface in the unused part of the CD register window. That
//! interface is 32 input bytes `I[n]` and 32 output bytes `O[n]` with the
//! same layout as the Sega PAC's (`top_mld::bridge`). The CD-ROM² SCSI
//! commands and the `LaserDisc` registers drive **one** head: the digital
//! track is the CD, and the analog picture and sound follow the same
//! position. The player's picture is mixed under the VCE output, and its
//! sound is mixed with CD-DA.
//!
//! **Tags.** Every rule carries one of:
//!
//! - **\[N\]** read in the reference's NEC implementation, where it differs
//!   from the Sega one or has no Sega counterpart.
//! - **\[S\]** a Sega PAC fact assumed to carry over. The reference keeps two
//!   copies of the register logic, one per PAC, and they agree; its hardware
//!   notes were mostly taken with Sega software and were not repeated on a
//!   NEC unit unless a rule says so.
//!
//! Everything is **single-source (ares)** \[1\] unless marked otherwise.
//! Geargrafx \[2\] was written from ares, so its agreement does not make a
//! fact consensus. Hex values are prefixed `$`; bit numbers are decimal.
//! `I0D.4` is bit 4 of `I[$0D]`; `I01.7-6` is bits 7–6 of `I[$01]`.
//!
//! # Register / port map
//!
//! ```text
//! Offsets in the HuC6280 I/O page (bank $FF, physical $1FE000 + offset)
//! $1800-$180F  CD-ROM² registers (CD spec), mirrored up to $191F (quirk 1) except
//! $18C0-$18C3  Super CD-ROM² signature / RAM unlock (board spec)
//! $1920-$193F  I[$00-$1F]  R/W, one byte per register
//! $1940-$195F  O[$00-$1F]  R/W, one byte per register
//! $1960-$1BFF  not driven by the PAC (a HuCard device may still answer)
//! ```
//!
//! ```text
//! Input    Meaning (cold value 00 unless stated)
//! I00      .7 live(1)/staging(0), .6 snapshot outputs, .0 trigger edge
//! I01      .7-6 mix mode: 0 console only, 1 overlay without field choice,
//!          2/3 overlay with field choice and both sounds
//! I02      .3-0 mechanism request: 0 and 7 pause/resume only, 1 open,
//!          2 close, 3 stop, 4 load, 5 play; .4 pause; .5 arm seeking
//! I03      .7-4 movement: 0 play, 1 picture skip, 2 step, 3 scan (4-F
//!          invalid); .3 reverse; .2-0 rate
//! I05      TOC query selector
//! I06      .1-0 0 keep, 1 track-relative, 2 absolute, 3 stop point;
//!          .2 address domain; .7 repeat at the stop point
//! I07-I0B  BCD track, hours or high digits, minutes or middle digits,
//!          seconds or low digits, frames. I07=$FF cancels a stop
//! I0C      .7 ignore picture stop, .5 hold, .3 sync, .2 blank,
//!          .1 digital memory, .0 field
//! I0D      .7-6 digital sound route, .4 analog select (mode 1),
//!          .1-0 channel route
//! I0E      .7 analog mute, .1-0 analog channel route
//! I0F      digital level
//! I19      .0 near-black key (stored, no effect)
//! I1A      .7-2 sprite weight       (cold $FF)   [N]
//! I1B      .7-2 background weight   (cold $FF)   [N]
//! I1C      .7-2 backdrop weight     (cold $FF)   [N]
//! I1D      .7-2 blanking weight     (cold $FF)   [N]
//! I1E      analog attenuation control: .3 mute, .2 one channel, .1 enable,
//!          .0 right
//! I1F      analog attenuation value
//! others   stored, no established effect
//! ```
//!
//! ```text
//! Output    Value ("running" = mechanism 5 with a disc)
//! O00       .7=1, .6=0, .5-1 retain writes, .0 = I00.0
//! O01       $80
//! O02       tray open $00, empty $10, CD $20; LD $80 until loaded, then
//!           $C5 (CAV) or $C6 (CLV)
//! O03       0 with tray open; kept in states 2-3; from state 4: .3 disc
//!           present, .7-6 LD side (1 for side 1, 2 above; 0 for CD)
//! O04       quirk 9
//! O05       panel/remote key code; $7F idle
//! O06       .3-0 reported mechanism state, .4 pause, .5 seeking, .7 busy
//! O07       .7-4 movement, .3 reverse, .2-0 rate; $20 at a stop or still
//! O08       .7 running LD, .6 CD present (state 2+) or LD loaded (4+),
//!           .0 loaded (4+)
//! O09       $00 ok, $10 bad request, $11 bad seek, $12 no disc,
//!           $01 picture stop, $03 programmed stop
//! O0A-O0F   live I06-I0B;  O10 live I05
//! O11-O14   TOC reply to I05: control/1, then three BCD bytes
//! O15       running: BCD track; else $01 with a disc, $00 without
//! O16-O19   running only, else 0: CAV five-digit picture number (high,
//!           middle, low, 00); CLV H, M, S, F; CD $01 then track-relative
//!           M, S, F
//! O1A-O1F   programmed stop as stored, flag O1F=$01; a cancel fills O1A-O1E
//!           with $FF and keeps O1F=$01, a stop-mode hit also clears O1F
//! ```
//!
//! # Behaviour and quirks
//!
//! ## Registers
//!
//! 1. **\[N\] Access.** Both banks are plain byte ports at the offsets above;
//!    there is no strobe, lane or bank-alias decode (the Sega PAC's Sub-bus
//!    window has all three). Reading `I[n]` returns the last value written,
//!    the staged copy while staging \[1\] (`io.cpp:40–49,160–167`,
//!    `ldrom2.cpp:185–218`). On a PAC,
//!    `$1810–$191F` also mirror `$1800–$180F` (reads of `$18C0–$18C3` give
//!    the signature instead). This is the reference's `LaserActive` decode
//!    only; the board spec (`top_core::pce::board`) gives the other boards no
//!    aliases there \[1\] (`io.cpp:40–49`).
//! 2. **\[N\] Power.** Power-on only: every byte of I and O is 0 except
//!    I1A–I1D = `$FF`; mechanism closed (2); not staging, no snapshot, no
//!    echo, no error, no seek or stop saved; stored picture discarded. There
//!    is no gate array, so the Mega CD forced reset of
//!    `top_mld::bridge` §12 has no counterpart. The reference does not
//!    reset this bank from anything the console program writes, including
//!    the SCSI reset line at `$1804` \[1\]
//!    (`ldrom2.cpp:3022–3084`, `pcd.cpp:199–222`; U-1686).
//! 3. **\[S\] Staging, snapshot and commit.** `top_mld::bridge` §§1–5 apply
//!    unchanged: clearing I00.7 copies the live inputs and stages writes to
//!    I00–I18, while I19–I1F also act at once; I00.6 freezes the outputs;
//!    on release I06–I0B are published together and a target latched, then
//!    I02, then I03, then all 32 bytes in order, then the I00 byte (on NEC
//!    the ascending pass already starts at I00, so that last step changes
//!    nothing). An effective change of I00.0 is the trigger \[1\]
//!    (`ldrom2.cpp:220–353`).
//! 4. **\[S\] Output writes.** Bridge §6: a live write is echoed by the next
//!    five reads of that `O[n]`; a frozen write edits the snapshot. The
//!    reference's author states that the **NEC** PAC firmware needs the echo
//!    to boot **\[N\]** \[1\] (`ldrom2.cpp:196–204,325–352`).
//! 5. **\[S\] Mechanism and movement requests.** Bridge §§7–9. Only a change
//!    of I02.5-0 reissues a request and clears errors; the reference's
//!    author notes that LD-ROM² software relies on this so a suspended and
//!    restored bank does not clear a stop **\[N\]** \[1\]
//!    (`ldrom2.cpp:1366–1377`).
//! 6. **\[S\] Busy delay.** Bridge §10: after a mechanism change O06 shows
//!    the old state with busy set for ten live evaluations. At least one
//!    firmware routine requires to see busy \[1\] (`ldrom2.cpp:542–620`).
//! 7. **\[S\] TOC query.** Bridge §11, including BCD decode of I05 below
//!    `$99` and the `$A0/$A1/$B0/$B1/$FF` selectors \[1\]
//!    (`ldrom2.cpp:808–945,1671–1704`).
//! 8. **\[S\] Addresses, stops and movement.** `top_laseractive::transport` §§5, 7
//!    and 9–11 apply: ABA = LBA + 150, CAV/CLV picture conversion, seek
//!    decode, play/skip/step/scan strides, the programmed stop with repeat,
//!    and the CAV picture stop code `$82CFFF` on coded lines 16/17 and
//!    279/280 (ignored with I0C.7 set, or in step mode at rate 0 or 1) \[1\]
//!    (`drive.cpp:58–150`, `ldrom2.cpp:2261–2576,2720–2800`).
//! 9. **\[N\] O04.** `.7` = I0D.4, but 0 when a CD is in a closed drive
//!    (state 2+). `.5` = 1 unless an LD is loaded (4+). `.3-0`: a loaded CD
//!    (4+) reads `$2`; a CD in states 2–3 reads 0; everything else (no disc,
//!    tray open, an LD in any state) reads `$C` when the track at the head is
//!    audio, else `$E`, so an empty drive reads `$E`. The reference's NEC code
//!    would also report `$C/$E` for a loaded CD, which contradicts its own
//!    hardware note (`$2`) and its Sega code; follow the note for that cell.
//!    The Sega code reads 0 with no disc or an unloaded LD, unlike the NEC
//!    code \[1\] (`ldrom2.cpp:467–495`, `megald.cpp:467–495`; U-1681).
//! 10. **\[N\] O07 when not running.** The reference returns the movement
//!     fields in every mechanism state (cold `$00`) and `$20` only at a stop
//!     or for a finished still. `top_mld::bridge` returns `$20` whenever
//!     the mechanism is not running; do not reuse that branch for NEC \[1\]
//!     (`ldrom2.cpp:621–662`; U-1681).
//! 11. **\[S\] Tray open.** I02=1 reports state 1 and ejects the medium as in
//!     the Sega model. The reference's NEC path reports state 1 but leaves
//!     the disc inserted, marked unfinished there **\[N\]** \[1\]
//!     (`ldrom2.cpp:1405–1413`; U-1685).
//!
//! ## The shared head
//!
//! 12. **\[N\] One head, two controllers.** Position and motion (seeking,
//!     reading, playing, paused, stopped) are one state. LD registers and
//!     SCSI commands both write it, the latest writer wins, and SCSI commands
//!     work whatever the LD mechanism state is. Issuing a SCSI command does
//!     not change the reported mechanism nibble, trigger bit, error flags or
//!     armed stop. The head's motion still shows: while the mechanism reports
//!     5, a SCSI seek sets O06 busy (.7) and seeking (.5) as a register seek
//!     does, and head movement can consume a stop (quirk 15) \[1\]
//!     (`drive.cpp:44–175`, `scsi.cpp:207–321`, `ldrom2.cpp:610–619`).
//! 13. **\[N\] SCSI ownership of movement.** READ(6) `$08` and audio set
//!     start `$D8` / set stop `$D9` give the head a finite end sector.
//!     While one is set the head advances one sector at a time: I03 step and
//!     scan strides are ignored (picture skip and the step-mode mute still
//!     apply). Any LD register seek, including the spin-up seek, removes the
//!     end and restores I03. I02 pause and play do not. The reference saw a
//!     title depend on this \[1\] (`drive.cpp:58–66,222–232`,
//!     `scsi.cpp:207–312`).
//! 14. **\[N\] Delivery.** Audio and LD playback move one sector per 588
//!     stereo pairs (75 Hz). A SCSI data read moves only as the host drains
//!     each 2,048-byte block (raw sector bytes 16–2,063); the picture follows
//!     the delivered sector. On a data track under audio playback the pair
//!     position still advances, the digital output is silent and the analog
//!     sound continues. `$DA` pauses, `$DD` reports the sub-Q of the current
//!     sector, `$DE` the TOC; the CD spec owns their bytes \[1\]
//!     (`scsi.cpp:9–22,314–412`, `cdda.cpp:12–49`, `pcd.cpp:157–170`).
//! 15. **\[N\] Following.** The picture, the programmed stop and the picture
//!     stop act on every movement of the head, whoever started it; a stop hit
//!     during a SCSI read or audio play pauses it \[1\] (`drive.cpp:152–166`,
//!     `ldrom2.cpp:2529–2576`; U-1682).
//! 16. **\[S\]/\[N\] Seek latency and arrival.** Every seek on a `LaserActive`,
//!     SCSI or register, waits `floor(20 + 10·|r(old) − r(new)|)` ticks of
//!     the 75 Hz sector clock, `r` as in transport §8 **\[S\]**. The NEC
//!     reference keeps the **old** position (O12–O19, picture and analog
//!     sound address) until arrival, unlike transport §8 **\[N\]**. Land
//!     exactly on the target; the reference's extra one-sector step on the
//!     arrival tick is treated as an artefact \[1\]\[2\]
//!     (`drive.cpp:1–25,43–50`, `laseractive.cpp:652–677`; U-1682).
//!
//! ## Video mix and key
//!
//! 17. **\[S\] Modes.** I01.7-6 = 0: the VCE output is shown untouched, not
//!     shifted, and all weights are ignored; the disc still moves and stops.
//!     Modes 1–3 composite. Field choice needs mode 2 or 3 and I0C.1 or .3
//!     \[1\] (`ldrom2.cpp:3142–3154,2737–2752`).
//! 18. **\[N\] Key classes.** The "key" is the origin of each VCE dot, never
//!     its colour. Each dot takes exactly one weight:
//!
//!     ```text
//!     Dot                                              Weight  VCE entry
//!     outside the active display (horizontal or        I1D     $100
//!       vertical), background or sprites enabled
//!     burst mode: background and sprites both off at   I1D     $000
//!       vertical sync (whole frame)
//!     sprite pixel: opaque, and either high priority   I1A     sprite
//!       or over transparent background
//!     otherwise opaque background pixel                I1B     tile
//!     otherwise (active-display backdrop)              I1C     $000
//!     ```
//!
//!     Treating burst as blanking is needed by fades in one title and a
//!     pre-mission screen in another. The VCE black-and-white filter applies
//!     before the mix. A missing VCE sample counts as blanking \[1\]
//!     (`vdc.cpp:13–50`, `vdp.cpp:79–107`, `ldrom2.cpp:3261–3284`; U-1683).
//! 19. **\[S\] Weight arithmetic.** With `k` = register bits 7–2 (0–63), the
//!     VCE coefficient is `k` repeated to 16 bits (`k<<10 | k<<4 | k>>2`),
//!     the disc takes 65,536 minus it, and each channel is rounded exactly as
//!     in `top_mld::video` §6. `k` = 0 is disc only, 63 console only. All
//!     four registers act at line composition, staged or not \[1\]
//!     (`ldrom2.cpp:3186–3199,3268–3298`).
//! 20. **\[N\] Geometry.** The composite is 1,176 columns × 263 lines, in
//!     master-clock samples (a VDC dot covers 4, 3 or 2 of the 1,365 per
//!     line). Column `x` takes VCE sample `x + 26`, counted from the start of
//!     the VDC horizontal sync/start period. Composite line `L` = `(v + 3)`
//!     mod 263, `v` counting lines from the vertical sync line; `v` = 262 is
//!     not composited. Disc row = `min(L + 263·field, 524)` of the 910 × 525
//!     picture; drop columns 0–117 and area-scale the other 792 onto 1,176,
//!     with the last output column black (same integer method as
//!     `top_mld::video` §4, width 1,176). The reference's normal view is
//!     columns 72–1,103 of lines 33–250; overscan shows everything. The
//!     26-sample offset is empirical, checked there against players
//!     \[1\] (`ldrom2.cpp:3086–3137,3202–3256`, `vdp.cpp:102–118`; U-1683).
//! 21. **\[S\] Picture, field, hold and blank.** `top_mld::video` §§1–2
//!     apply: pending pictures swap at composite line 0; the automatic field
//!     toggles only with I0C.5, .3 and .1 clear; I0C.5 holds; I0C.2, or a
//!     player pause without hold, gives black disc input while the weights
//!     still apply. I19.0 (near-black key) is stored and not applied \[1\]
//!     (`ldrom2.cpp:2578–2803,3114–3140`).
//!
//! ## Disc sound
//!
//! 22. **\[N\] Order.** Digital = the CD-DA pair while the drive plays an
//!     audio track, else 0; the CD-ROM² fader (`$180F`) applies to it
//!     **first**, then the LD routing. ADPCM and PSG are untouched by LD
//!     registers. `$1805/$1806` read the raw digital sample before both
//!     \[1\] (`cdda.cpp:34–53`, `io.cpp:35–153`).
//! 23. **\[S\] Routing** (audio `top_mld::audio` §2):
//!
//!     ```text
//!     digital off    mode≠0 and (I0D.7-6 = 2, or mode 1 and I0D.4)
//!     digital gain   I0F/255, except mode 0 or I0D.7-6 = 3
//!     digital route  mode≠0 and I0D.1-0 = 3: halve each; else .0: right=left;
//!                    else .1: left=right
//!     analog off     mode 0, or mode 1 without I0D.4, or I0E.7,
//!                    or I0E.1-0 = 3
//!     analog route   I0E.0: right=left; I0E.1: left=right
//!     analog gain    (256−a)/256 per channel, a from I1E/I1F; then mute
//!     step mode      I03.7-4 = 2 silences both sources
//!     output         digital + analog, saturated
//!     ```
//!
//!     The I1E control-byte-as-attenuation quirk (audio §3) is present, and
//!     the fade-to-mute flag mutes at once (U-1684) \[1\]
//!     (`cdda.cpp:55–148`, `ldrom2.cpp:2186–2258`).
//! 24. **\[N\] Routing does not depend on the mechanism.** CD-DA started by
//!     SCSI, from an LD or an audio CD, passes this routing with the
//!     mechanism in any state; cold registers pass it unchanged. The analog
//!     pair is addressed by `ABA·588 + pair + lead-in pairs` (the existing
//!     `LdSide::analog` timeline) and is still emitted while the head is
//!     stationary \[1\] (`cdda.cpp:55–102`; U-1684).
//!
//! ## Firmware and media
//!
//! 25. **\[N\] Boot ROM rows.** 512 KiB ([`NEC_PAC_BIOS_LEN`]) mapped at
//!     banks `$00–$3F` in place of the System Card ROM; identify by SHA-256
//!     ([`NEC_PACS`]) \[1\]. Lengths and CRC32 are single-source (Geargrafx)
//!     \[2\] (`media.cpp:584–590,670–686`, `defines.h:55`); no dump was
//!     available to re-hash (U-1680). Project choice: PAC-N10 for a US
//!     console, PAC-N1 for Japan, PCE-LP1 if PAC-N1 is absent.
//! 26. **\[N\] `HuCard` in the slot.** It answers ahead of the PAC ROM. Some
//!     software is reported to need System Card 1.0 (256 KiB) or a Games
//!     Express card (32 KiB); their rows belong to the board spec. The
//!     reference names the two by SHA-256 \[1\] (`pc-engine-ld.cpp:21–23`):
//!     `afe9f27f91ac918348555b86298b4f984643eafa2773196f2c5441ea84f0c3bb`
//!     and
//!     `4b86bb96a48a4ca8375fc0109631d0b1d64f255a03b01de70594d40788ba6c3d`.
//!     Dumps with those SHA-256 values have SHA-1
//!     `a39a66da7de6ba94ab84d04eef7afeec7d4ee66a` and
//!     `014881a959e045e00f4db8f52955200865d40280`; the lengths agree with
//!     \[2\] (`defines.h:53–54`). LD media metadata names no required card
//!     \[1\] (`cpu/io.cpp:5–12`; U-1680).
//! 27. **\[N\] Media.** An LD set is an MMI with root `system` `LDROM2` or
//!     `LD`, medium `type` `LD`, and the same three streams and side rules as
//!     Mega LD (`top-content` `mmi`). The PAC also plays CDs as CD-ROM² media
//!     (CD spec). The reference's loader additionally accepts MMI `system`
//!     `CDROM2`, `SuperCDROM2`, `ArcadeCDROM2` and `CD`, and treats a set as
//!     `LaserDisc` or CD by the first medium's type. Admitting those MMI
//!     systems is left to the media import work; LD playback does not need it
//!     \[1\] (`pc-engine-ld.cpp (mia):7–51`, `pcd.cpp:94–137`).
//!
//! # Reuse of the Mega LD work
//!
//! ```text
//! Module or item                  NEC use
//! top-content mmi: ZIP, QON/QOI2, reuse; `manifest.rs` admits MegaLD
//!   analog timeline, VBI import     and LDROM2, plus generic LD
//! top-mmi-synth                   reuse; set `system` to LDROM2
//! top_laseractive LdSide,         reuse as is
//!   LdFormat,
//!   LdRegions, manifest_digest
//! CdMedia, CdTrack, FrameSource,  reuse as is (`top_disc`;
//!   VbiTable                      `VbiTable` in `top_laseractive`)
//! top_laseractive::transport (bcd, reuse as is
//!   picture, video_aba, landing_track, seek latency)
//! ...::transport::Transport       generalise: SCSI as second writer with a
//!                                 linear end sector; 75 Hz seek ticks
//!                                 instead of the Mega CD service count;
//!                                 position installed on arrival
//! mld::bridge::Bridge             generalise: expose indexed input/output
//!                                 access without the Sega lane decode;
//!                                 gate_reset and word_switch are Mega CD
//!                                 only; four weights; O04/O07 (9, 10)
//! mld::audio                      Sound latches reusable; levels() requires
//!                                 a loaded, ticking mechanism, so NEC needs
//!                                 the routing without that gate and with the
//!                                 CD fader applied before it
//! mld::video Tracks, LdMix        generalise: two weights and a one-bit
//!                                 backdrop plane tied to the MD output;
//!                                 NEC needs four weights and a two-bit class
//!                                 per dot from the video chips
//! top-session mld compositor      area sample and blend reusable with width
//!                                 1,176; alignment, palette and digest are MD
//! top-session/runtime/app mld     reuse compositing arithmetic with PCE routing
//! mld::firmware::SegaPacBios      not used
//! ```
//!
//! Mega LD savestate layouts are append-only and versioned; share logic
//! without changing the `MLD ` chunk.
//!
//! # Known unknowns
//!
//! - U-1680 — NEC PAC and required-card identity.
//! - U-1681 — O04 and O07 outside a running LD.
//! - U-1682 — Head arbitration between SCSI and LD registers.
//! - U-1683 — Overlay classes, burst colour and alignment.
//! - U-1684 — Sound routing while stationary, fade-to-mute timing.
//! - U-1685 — Guest tray open on the NEC PAC.
//! - U-1686 — What resets the player bank.
//!
//! Electrical and timing questions shared with the Sega PAC stay in
//! U-0861, U-0864 – U-0869.
//!
//! # References
//!
//! 1. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98):
//!    `ares/pce/pcd/{ldrom2,drive,cdda,scsi,io,pcd}.cpp`,
//!    `ares/pce/vdp/{vdp,vdc}.cpp`, `ares/pce/cpu/io.cpp`,
//!    `desktop-ui/emulator/pc-engine-ld.cpp`,
//!    `mia/medium/pc-engine-ld.cpp` (marked `(mia)` above),
//!    `nall/nall/cd/session.hpp`, and for the comparison
//!    `ares/md/mcd/{megald,cdd}.cpp`.
//! 2. Geargrafx contributors, [Geargrafx at 9e871983493275](https://github.com/drhelius/Geargrafx/tree/9e871983493275a77c56829a33d432d940e18f39):
//!    `src/laseractive.cpp`, `src/media.cpp`, `src/defines.h`,
//!    `src/huc6260_inline.h` (derived from ares for this device).
//!
//! Mesen2, the family reference, Mednafen and MAME have no NEC PAC model.
//!
//! **Provenance.** The research session that wrote this header read the
//! sources above and may also implement this component.
use alloc::boxed::Box;

use sha2::{Digest, Sha256};
use top_disc::CdMedia;
use top_laseractive::LdSide;

use crate::profile::{PceBase, PceMapper, PceProfile, PceRegion, PceRevision};

/// I/O-page offset of `I[$00]`; `I[n]` is at this plus `n`.
pub const LD_INPUT_OFFSET: u16 = 0x1920;
/// I/O-page offset of `O[$00]`; `O[n]` is at this plus `n`.
pub const LD_OUTPUT_OFFSET: u16 = 0x1940;
/// Registers in each bank.
pub const LD_REGISTER_COUNT: u16 = 32;

pub use crate::cd::NEC_PAC_BIOS_LEN;

/// Composite raster width in master-clock samples.
pub const COMPOSITE_WIDTH: usize = 1176;
/// Composite raster height in lines.
pub const COMPOSITE_LINES: usize = 263;
/// VCE line sample shown at composite column 0.
pub const COMPOSITE_VCE_SAMPLE: usize = 26;
/// Composite line minus the line counted from vertical sync, modulo the height.
pub const COMPOSITE_LINE_OFFSET: usize = 3;

/// Market of a NEC PAC. PACs exist for the US and Japan only, so other
/// regions have no value here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NecPacRegion {
    Japan = 0,
    Usa = 1,
}

/// One boot ROM row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NecPac {
    pub name: &'static str,
    pub region: NecPacRegion,
    pub crc32: u32,
    pub sha256: [u8; 32],
}

/// Known NEC PAC boot ROMs, in the preference order of quirk 25.
pub const NEC_PACS: [NecPac; 3] = [
    NecPac {
        name: "PAC-N10",
        region: NecPacRegion::Usa,
        crc32: 0x0122_3dd5,
        sha256: [
            0x0e, 0x87, 0xa3, 0x38, 0x5a, 0x27, 0xb3, 0xa4, 0xca, 0xc5, 0x19, 0x34, 0x81, 0x9b,
            0x7e, 0xef, 0xa5, 0xb3, 0xd6, 0x90, 0x76, 0x8d, 0x24, 0x95, 0x63, 0x38, 0x38, 0x48,
            0x8c, 0xd0, 0xe2, 0xe4,
        ],
    },
    NecPac {
        name: "PAC-N1",
        region: NecPacRegion::Japan,
        crc32: 0xa8cb_694c,
        sha256: [
            0x45, 0x93, 0x25, 0x69, 0x0a, 0x45, 0x8b, 0xae, 0xbd, 0x77, 0x49, 0x5c, 0x91, 0xe3,
            0x7c, 0x4d, 0xdd, 0xfd, 0xd5, 0x42, 0xba, 0x13, 0xa8, 0x21, 0xce, 0x95, 0x4e, 0x5b,
            0xb2, 0x45, 0x62, 0x7f,
        ],
    },
    NecPac {
        name: "PCE-LP1",
        region: NecPacRegion::Japan,
        crc32: 0x7611_6a02,
        sha256: [
            0x3f, 0x43, 0xb3, 0xb5, 0x77, 0x11, 0x7d, 0x84, 0x00, 0x2e, 0x99, 0xcb, 0x0b, 0xae,
            0xb9, 0x7b, 0x0d, 0x65, 0xb1, 0xd7, 0x0b, 0x4a, 0xda, 0xdc, 0x68, 0x81, 0x71, 0x85,
            0xc6, 0xa6, 0x87, 0xf0,
        ],
    },
];

mod player;

pub use player::{PATH, Pac, PacState, TAG, VERSION};

/// Installed media. Each LD side has digital, analog and VBI streams.
pub enum LdBootMedia {
    LaserDisc(Box<[LdSide]>),
    Cd(Box<[CdMedia]>),
}

/// NEC PAC boot inputs.
pub struct LdBoot<'a> {
    pub firmware: Option<&'a [u8]>,
    pub media: LdBootMedia,
    /// Optional CPU-order linear `HuCard` in the physical slot.
    pub hucard: Option<&'a [u8]>,
}

/// Identify a headerless NEC PAC boot image by content.
#[must_use]
pub fn identify_nec_pac(rom: &[u8]) -> Option<NecPac> {
    if rom.len() != NEC_PAC_BIOS_LEN {
        return None;
    }
    let sha: [u8; 32] = Sha256::digest(rom).into();
    NEC_PACS.into_iter().find(|row| row.sha256 == sha)
}

/// Console wiring selected by the fitted NEC PAC. Every PAC that is not the US
/// one selects the Japanese console.
#[must_use]
pub fn nec_pac_profile(region: NecPacRegion) -> PceProfile {
    let (base, region, revision) = if region == NecPacRegion::Usa {
        (
            PceBase::TurboGrafx16,
            PceRegion::UnitedStates,
            PceRevision::Huc6280A,
        )
    } else {
        (PceBase::PcEngine, PceRegion::Japan, PceRevision::Huc6280)
    };
    PceProfile {
        base,
        region,
        revision,
        mapper: PceMapper::LinearFlat512,
        ..PceProfile::default()
    }
}
