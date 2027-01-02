// SPDX-License-Identifier: MPL-2.0
//! 32X CD system composition — one MD host with independent 32X and Mega CD links.
//!
//! # Used in
//!
//! `32xcd` (Mega Drive + Mega CD + 32X) in both boot modes. **Main** is the
//! MD 68000, **Sub** the CD 68000; master and slave are the two SH-2s.
//! Mode 2 means CD boot, Mode 1 means cartridge boot with CD attached;
//! these names are independent of CD sector format. The MD bus spec
//! (`crates/top-core/src/md/board.rs`) owns base decoding, arbitration and residue;
//! the 32X system (`crates/top-core/src/x32/mod.rs`) owns the adapter, SH
//! apertures, DREQ and interrupts; the CD gate array, CD boot and Mode 1
//! specs (`crates/top-core/src/mcd/gate.rs`, `crates/top-core/src/mcd/mod.rs`,
//! `crates/top-core/src/mcd/mod.rs`) own CD banking, grants and local resets. This
//! module resolves which board sees a cycle, which firmware runs, which
//! reset reaches which board, and when shared effects and output become
//! visible. It narrows U-0058. Per M6 D1–D9, ares decides composition and
//! 32X behaviour \[1]; Genesis Plus GX decides CD device behaviour \[2].
//! D2 deliberately retains CD line slices in Play. Each emulator observation
//! is **single-source** for that emulator unless marked **consensus**; D and
//! S are single-source reports, including when D summarizes S \[5][6]. No
//! new console measurements. Provenance includes the published boot listing
//! in the 32XDK manual edition \[7]; no binary firmware was inspected here.
//!
//! # Overview
//!
//! Resolve boot select **before** trying a vector, linear ROM, bank, Word
//! RAM or DMA shortcut. In A \[1], bootability selects the low quadrant. A
//! configured 32X supplies the adapter even with no child image; SH CART
//! senses the child image separately. A non-bootable backup cartridge
//! requires separate evidence (§8; U-0806).
//!
//! # Unit inventory
//!
//! This family adds one physical board of its own, the paged RAM cartridge.
//! Everything else joins units owned by `md`, `mcd` and `x32`.
//!
//! ```text
//! Unit or connector            Module                          Kernel
//! Paged RAM cartridge (PCB)    top-cart x32cd::ram_cart        no
//! Mega Drive console           md (MdMachine)                  yes
//! 32X adapter, both SH-2s      x32 (S32xUnit)                  yes
//! Mega CD unit                 mcd (MegaCdUnit)                yes
//! Mega EverDrive PRO board     x32::pro                        no
//! Cartridge slot select        x32::map (CartridgeSlot)        no
//! Stacked bus decode           md::adapter (run_32xcd)         yes
//! Joint run loop               driver                          yes
//! Master and resource maps     ids                             yes
//! Power-on, state, identity    mod                             yes
//! File save                    file                            yes
//! Exact stops, inspection      debugger                        yes
//! Host entry points            session                         yes
//! ```
//!
//! The hand-written combinations are `S32xCd` itself, its `advance` over
//! `CdPlayView::advance_slices` (Play) and `CdPlayView::advance_serial`
//! (Exact), and the two resource projections in `ids`. The Mega CD lends
//! the MC table and maps local slots to combined masters for observation.
//! Session sources are a separate translation at the debugger boundary.
//!
//! # Register / port map
//!
//! ```text
//! SH $20004000  CART word bit 8 (= even byte bit 0); ADEN word bit 9
//! $A10001       version (bit 5 clear in this composition), disk attached
//! $A12000-$A120FF  CD gate array (cartridge side of the adapter I/O range)
//! $A12006       H-INT low-word latch (only this address programs it)
//! $A130EC-$A130EF, $A15100, $A15106  MARS id / adapter control / DREQ control
//! $A15100       adapter control low byte: ADEN bit 0, RES bit 1, FM bit 15
//! $A15104       bank bits 1-0 (selects the MiB for $900000-$9FFFFF)
//! $A15106       DREQ control: RV bit 0, 68S bit 2
//! $A15110/$A15112  DREQ0 count (words; low two bits cleared, 0 = 65536) / data
//! $A15120       _CD_ publish (two words); SH $20004020
//! COMM          $A151xx / SH $20004000-$2000402F (ready tokens at 0 and 4)
//! ```
//!
//! Evidence: R pp. 15, 21–23 (official \[7]), A `m32x/io-external.cpp:1–41,
//! 176–224` \[1].
//!
//! ```text
//! Address/signal          Pure disc, empty adapter   Mode 1, bootable 32X cart
//! SH $20004000            CART=1                     CART=0
//! $000000-$3FFFFF         CD base B=0 (every ADEN/RV) cartridge-side rules,
//!                                                   incl. reset vectors
//! $400000-$7FFFFF         cartridge side, no storage CD base B=$400000
//! B+$000000-$01FFFF /     BIOS $020000 / PRG 128 KiB  BIOS $400000 / PRG
//! B+$020000-$03FFFF       at $020000                   $420000; repeat pair
//!                                                   every $40000 to B+$1FFFFF
//! B+$200000-$3FFFFF       Word RAM $200000            Word RAM $600000;
//!                                                   repeat every $40000
//! ```
//!
//! Evidence: R pp. 17–18, 28 (official \[7]) for CART; H pp. 5–8 (official
//! \[8]) for B and primary windows; H pp. 16–19 (official) for 1M cell
//! mapping; A `bus/inline.hpp:1–32,66–94`,
//! `cartridge/cartridge.cpp:14–37,78–90`, `mega-32x.cpp:5–16`,
//! `m32x/io-internal.cpp:4–22` \[1]; P `32x/32x.c:127–131`,
//! `32x/memory.c:2383–2409` \[3]. In 2M Word RAM require Main ownership; in
//! 1M the lower half is linear and the upper half cell-mapped on Main's
//! bank \[1] (`mcd/bus-external.cpp:17–46,63–87`). `$A10001` and
//! `$A12000–$A120FF` report disk attached and the gate array even if the
//! tray is empty; version bit 5 clear; gate mirror period `$40` in A \[1]
//! (`cpu/io.cpp:5–15`, `mcd/io-external.cpp:1–22,68–73`). The table describes
//! external selects after any MD boot overlay. For CD-first boot keep the
//! TMSS bypass of `crates/top-core/src/mcd/mod.rs` §3; A has a separate TMSS read
//! override ahead of the low select when configured, even for CD \[1]
//! (`cpu/cpu.cpp:107–123`, `bus/inline.hpp:3–12`). Preserve normal MD, Z80,
//! VDP and work RAM targets elsewhere. In the I/O range A offers the access
//! to cartridge/adapter, CD, then MD in order \[1]
//! (`bus/inline.hpp:34–63,96–123`, `mega-32x.cpp:52–62`).
//!
//! ```text
//! Adapter/H-INT: ADEN RV  Mode1 low $00-$FF   Mode1 $100-$3FFFFF  $880000-8FFFFF / $900000-9FFFFF
//! 0           -   child               child              no response
//! 1           0   32X vector ROM,     no response        512 KiB / selected 1 MiB
//!                 writable H-INT
//! 1           1   same 32X overlay    native child       no response
//! ```
//!
//! Evidence \[1]: `mega-32x.cpp:22–50`, `m32x/bus-external.cpp:1–41,65–71`,
//! `m32x/io-external.cpp:201–212`; R pp. 15–16, 22–23, 75 (official \[7]) for
//! the windows. The fixed high window reads; the banked window also forwards
//! writes. Bank bits 1–0 at `$A15104` select the MiB. On pure disc neither
//! high window supplies data even when enabled. RV never redirects either
//! window to CD. An external SH ROM read waits while RV=1 \[1]
//! (`m32x/bus-internal.cpp:12–22`); P deliberately keeps native ROM mapped
//! \[3] (`32x/memory.c:2383–2409`). Keep the existing CPU/DMA distinction at
//! native RV holes in `crates/top-core/src/x32/map.rs`.
//!
//! # Behaviour and quirks
//!
//! 1. **CD vector.** B+`$70/$72` follows the CD aperture and mirrors. Only
//!    `$A12006` programs the low word. In pure disc, writing `$70`/`$72`
//!    cannot program a hidden 32X vector; in Mode 1 the CD copy at `$400070`
//!    cannot redirect the Main autovector at `$70`. A returns `$FFFF` high
//!    and initializes low to `$FFFF`; G at this pin writes **both** words to
//!    ones on hard reset. Tower's existing CD policy uses the BIOS high word
//!    and diagnoses a distinguishing synthetic ROM in strict mode; keep that
//!    device distinction separate from responder selection. H p. 58
//!    (official \[8]) for the latch; A `mcd/bus-external.cpp:1–9,51–62`,
//!    `mcd/io-external.cpp:32–35,127–130`, `mcd/mcd.cpp:207–217` \[1]; G
//!    `cd_hw/scd.c:1801–1807` \[2]; `crates/top-core/src/mcd/mod.rs` §2. Physical
//!    high word and byte writes unknown, U-0222.
//! 2. **32X vector.** Only a selected, enabled cartridge low page directs
//!    `$70–$73` to the adapter's independent four writable bytes; disable
//!    exposes the cartridge again \[1]
//!    (`m32x/bus-external.cpp:1–8,33–42`, `mega-32x.cpp:22–50`). M installs
//!    absolute CD handlers at `$70`, `$020000` and `$200000` in its CD
//!    device — insufficient evidence for a relocated Mode 1 map \[4]
//!    (`megacd.cpp:1709–1750`).
//! 3. **Both modes: adapter windows.** ADEN enables draw RAM at
//!    `$840000–$85FFFF` and its zero-suppressing overwrite alias at
//!    `$860000–$87FFFF`; Main needs FM=0 and an available draw page.
//!    System/COMM/PWM occupy defined offsets in `$A15100–$A1517F`, VDP
//!    `$A15180–$A1518B`, palette `$A15200–$A153FF`. A gates external memory
//!    on ADEN but applies no blanket ADEN check to I/O; preserve
//!    device-specific FM and busy checks. R pp. 15–16, 21–27, 36–45
//!    (official \[7]) for locations; A `m32x/bus-external.cpp:1–15,44–63`,
//!    `m32x/io-external.cpp:1–170,271–383` \[1]. Before ADEN the ID,
//!    adapter control and COMM respond as in `crates/top-core/src/x32/map.rs`;
//!    the other offsets are unknown, U-0201.
//! 4. **Other MD initiators — Z80.** The bank selects a 32 KiB Main page for
//!    `$8000–$FFFF`; preserve the low 15 bits, byte parity and originating
//!    master. Thus bank `$40` reaches Word RAM on pure disc and native
//!    cartridge space in Mode 1, where bank `$C0` reaches Word RAM. A passes
//!    external and `$A1xxxx` accesses through the same map, seeding external
//!    reads with zero versus Main's prefetch. R pp. 73, 76 and Sega MAR-41-R8
//!    items 15, 22 (official \[7]) warn about lockup on adapter writes and
//!    transient bank accesses; A's forwarded write is no proof of safety
//!    \[1] (`apu/bus.cpp:1–76`, `cpu/bus.cpp:1–15`). See U-0206.
//! 5. **Other MD initiators — VDP DMA.** Each external source word takes the
//!    same live select with both lanes. In Mode 1 RV=1 exposes native
//!    cartridge data, including at `$200000` if backed; on pure disc that
//!    address remains CD. Only admitted Word RAM DMA reads get A's one-read
//!    lag (return the previous latch, then capture the current word); G
//!    instead skips the first destination and shortens the transfer in the
//!    selected Word RAM quadrant. Neither is a reason to delay a Main load
//!    \[1][2] (`vdp/dma.cpp:1–18`, `bus/bus.hpp:13`,
//!    `mcd/bus-external.cpp:17–46`; G `vdp_ctrl.c:885–899`). First word and
//!    end state unknown, U-0021; combined pin-level priority unknown, U-0800.
//! 6. **Reset fan-out.** The composed button is **each board's documented
//!    pulse, not the A button action**: Main restarts as on a bare Mega
//!    Drive, both SHs receive the VRES request of the "VRES (documented)"
//!    row with ADEN and RES left as software set them, and the CD side
//!    keeps running (G, the Mega CD reference;
//!    `crates/top-core/src/mcd/mod.rs` §4, U-0550). A instead treats the
//!    button as a second power-on of the whole stack and has no VRES
//!    request at all \[1] (`system/system.cpp:67–72,179–195`,
//!    `mcd/io-external.cpp:72–110`, `m32x/io-external.cpp:176–191`); its
//!    row stays in the table below as the recorded divergence. Reason: the
//!    reference-emulator rule settles what the manuals leave open, and here
//!    they are not silent. R pp. 29, 71, 83–87 (official \[7]) gives the
//!    button a VRES request and a hot path chosen from ADEN and RES still
//!    being set, and TB #33 (official \[9], note 13) writes CD software
//!    obligations for a reset taken with ADEN=1 and names the SH VRES
//!    handler; neither can happen after a re-power. What A adds beyond the
//!    manuals, the state of a pending grant or transfer, is U-0801. Keep an
//!    actual VRES request and software reset writes distinct in traces;
//!    neither a software reset of Sub nor an adapter RES write means a
//!    second button press.
//!
//!    ```text
//!    Event              MD                     CD / 32X
//!    Cold power         init bus, Main, Z80,   Sub held, PRG 0, Main owns 2M
//!                       FM, VDP, PSG; SP/PC    Word RAM, vector latch all
//!                       at 0/4 through §2      ones, comms cleared; G control/
//!                                              memory words 2/1. 32X: clear
//!                                              SDRAM/draw/display/palette/
//!                                              COMM/DREQ/PWM; SHs from own
//!                                              ROMs; ADEN=0, RES=1, REN=1,
//!                                              RV=FM=0
//!    Front reset (A)    restart Main, bus,     CD: Sub into halt, reset I/O,
//!                       Z80, FM; retain work/  counters, LEDs, comms, CDC,
//!                       Z80 RAM; skip VDP/PSG  timer, graphics, PCM, drive;
//!                       init                   clear CDC/PCM RAM; keep PRG,
//!                                              Word RAM, BRAM, CD H-INT;
//!                                              IRQ group cleared whole only
//!                                              on cold power. 32X: repower
//!                                              both SHs, reset IRQ state,
//!                                              clear adapter/memories except
//!                                              saved 32X H-INT; no VRES found
//!    VRES (documented)  Main restarts          CD retained in G (reset only at
//!                                              cold power). 32X: both SHs level
//!                                              14 vector 71; each clears its
//!                                              request at $20004014; hot path
//!                                              with ADEN/RES still set
//!    Adapter RES        Main continues; same   32X: 0 restarts/holds both SHs,
//!    $A15101 bit 1     write updates ADEN      resets SH IRQ; 1 permits
//!                                              execution; A does not clear
//!                                              SDRAM/FIFO/COMM/PWM here
//!    Main SRES          Main continues          CD: 0 holds Sub, requests bus;
//!    $A12001 bit 0                             release starts via PRG 0/4
//!                                              subject to SBRQ bit 1; SBRQ
//!                                              alone halts without
//!                                              re-vectoring; G pulses CPU
//!                                              reset on release, A queues on
//!                                              assertion. No 32X reset/flush
//!    Sub RES0           no reset                CD keeps executing; G resets
//!    $FF8001 bit 0 = 0                         CDC/CDD/graphics/PCM/timer/
//!                                              stopwatch/Sub IRQ/peripherals,
//!                                              keeps ownership/mailboxes/
//!                                              vector/persistent RAM, ready
//!                                              reads one immediately; A resets
//!                                              only the drive path. No 32X reset
//!    ```
//!
//!    Evidence: H pp. 55–57 (official \[8]) for ownership; A
//!    `system/system.cpp:179–195`, `cpu/cpu.cpp:30–38,107–123`,
//!    `vdp/vdp.cpp:124–149`, `mcd/mcd.cpp:207–239`, `cdc.cpp:388–396`,
//!    `pcm.cpp:122–126`, `cdd.cpp:714–727`, `mcd.hpp:82–98`,
//!    `mcd/io-external.cpp:5–21,100–109`, `m32x/m32x.hpp:215–246`,
//!    `m32x/m32x.cpp:46–66`, `m32x/vdp.cpp:13–30`, `m32x/pwm.cpp:70–90`,
//!    `m32x/sh7604.cpp:16–18,117–137`, `bus/bus.cpp:16–18`,
//!    `apu/apu.cpp:82–99` \[1]; G `cd_hw/scd.c:1789–1856,833–841,
//!    1185–1196,1858–1900`, `mem68k.c:710–750,1043–1075`, `genesis.c:276–289`
//!    \[2]; R pp. 29, 71, 83–87 and TB #33 (official \[7][9]); P
//!    `32x/32x.c:241–249` \[3]. H pp. 7–8, 56 (official) for SRES; H
//!    pp. 20–22 (official) describes RES0 at about 100 ms instead. R p. 21
//!    (official) for adapter RES.
//! 7. **SH restart detail.** A takes cold PC/SP from ROM offsets 0 and 4,
//!    warm pair from 8 and 12; both front reset and a low RES write select
//!    warm restart. Tower's button raises VRES and does not restart the SHs
//!    (note 6), so here only a RES write reaches the warm pair. Cache, on-chip DMA and timers are reinitialized even
//!    when the adapter FIFO survives; a subsequent push/pop updates the two
//!    DREQ0 inputs (§10). Restart through RES preserves the SH scheduling
//!    clock \[1] (`m32x/bus-internal.cpp:1–9`, `m32x/sh7604.cpp:117–137`,
//!    `sh2.cpp:32–64`, `exceptions.cpp:1–15`, `thread.cpp:60–64`). REN
//!    reads 1 throughout (`crates/top-core/src/x32/map.rs`, consensus); its
//!    physical rise time remains U-0201. Keep
//!    `crates/top-core/src/mcd/mod.rs` §4 for reset *inside* the CD: Main's forced
//!    gate initialization (word `$FF00` at `$A12002`, then bytes 3, 2, 0 at
//!    `$A12001`) targets Sub functions including refresh, interrupts and
//!    timers; A recognizes a sequence but leaves ordinary CD handling
//!    incomplete (H pp. 56–57, official \[8]; A `mcd/io-external.cpp:72–105`).
//!    Retained state and outstanding grant/transfer behaviour on physical
//!    reset unknown: U-0801, U-0205, U-0550, U-0220.
//! 8. **Firmware handoff.** (1) *CD firmware:* Main starts in the CD BIOS,
//!    initializes MD, uploads the CD system and boot programs into PRG RAM
//!    and releases Sub; Sub firmware reads the system area, transfers the
//!    initial program (IP) to Main and runs the loaded system program (SP)
//!    on Sub; IP/SP are disc software (B pp. 30–31, F §§3-3, 18–19, official
//!    \[8]). (2) *Disc software:* in the documented homebrew path the SP
//!    loads a Sub application, which puts Main code into Word RAM and
//!    returns it; Main runs that code and probes MARS; the file loader and
//!    mailbox protocol are application choices. The 32X 68000 BIOS is a
//!    vector ROM in the firmware set but outside the pure-disc low select,
//!    and does not initialize the adapter on behalf of the IP \[5][1]
//!    (`sega-32x.md:613–625,628–635,642–649`, `m32x/m32x.cpp:17–29`,
//!    `bus/inline.hpp:3–13`, `mega-32x.cpp:22–36`). (3) *Main enables 32X:*
//!    the reported sequence sets ADEN with RES low, waits about 10 ms,
//!    clears the two ready fields, releases both SHs with ADEN still high,
//!    and establishes FM=0; initialize display resources and check for
//!    SDRAM failure (`SDER`); the delay is a software example; master
//!    initializes bus and SDRAM; with CART=1 both boot ROMs take the CD
//!    branch and the cartridge security check/`SQER` path is outside it
//!    (R pp. 81–84, official \[7]; D `sega-32x.md:597–618` \[5]; S lines
//!    44–61, 65–83 \[6]). (4) *Main stages and signals:* write big-endian
//!    longwords in the normal draw page, then publish `_CD_` across the two
//!    words starting at `$A15120` (SH `$20004020`); keep the page stable for
//!    both boot ROMs. Offsets below are from Main `$840000` / SH `$24000000`
//!    \[6] (S lines 65–83; D `sega-32x.md:608–618` \[5]; R pp. 17–18, 25,
//!    33, 81–82, official \[7], for windows and the CD signal):
//!
//!    ```text
//!    Offset   Meaning
//!    $18,$1C  SDRAM destination (example $06000000), byte length
//!    $20,$24  master and slave initial PC
//!    $28,$2C  master and slave VBR
//!    $38      first payload longword (do not pack directly after field 6)
//!    ```
//!
//!    (5) *Entry:* master takes FM, confirms ownership, copies longwords
//!    from the page to SDRAM, publishes `M_OK` at COMM byte offset 0,
//!    installs its VBR and enters its program; slave waits for `_CD_` then
//!    `M_OK`, takes entry/VBR from the same page, publishes `S_OK` at
//!    offset 4 (`$A15124`/`$20004024`) and enters; Main waits for both and
//!    clears the fields for application startup (a wait for that clear can
//!    be in the SH application; preserve separate word accesses) (R
//!    pp. 81–82, official \[7]; S lines 56–83 \[6]; A
//!    `m32x/io-external.cpp:81–84,271–275`, `m32x/io-internal.cpp:73–78,
//!    237–243`, `m32x/sh7604.cpp:199–211,227–232` \[1]).
//!    **Length boundary.** D `sega-32x.md:608–612` \[5] reports a `$1FFE0`
//!    byte limit; the master listing in R (32XDK edition pp. 93–94)
//!    indicates a **copy ceiling** (single-source for that listing): for a
//!    positive multiple of four, copying ends at the earlier of requested
//!    length and ceiling with the same ready path; its end test follows a
//!    longword transfer, so zero or nonmultiples of four would run to the
//!    ceiling; no up-front reject is shown. A 128 KiB page has only
//!    `$20000 − $38 = $1FFC8` contiguous bytes (R pp. 41–45, official \[7]);
//!    the last `$18` bytes of a ceiling-sized copy are beyond that span; A
//!    aliases the next read addresses to page start (`m32x/bus-internal.cpp:
//!    24–29` \[1]). Use aligned in-page fixtures. Stock ROM variants, edge
//!    results and any COMM8 checksum implied by Fig. 5.2 unknown, U-0802. Do
//!    not synthesize an acknowledgement, checksum or payload in the host.
//!    **Mode 1.** The cartridge starts Main, which enables the adapter and
//!    must survive the low-page remap; with CART=0 the SH boot ROMs use
//!    cartridge security, initial data and entry fields; the same ready
//!    tokens apply; no disc IP, SP or `_CD_` is required to start the SHs;
//!    cartridge code can upload its own Sub program or call the mapped BIOS
//!    (R pp. 75, 81–84 and B pp. 29–31, official \[7][8]; D
//!    `sega-32x.md:2753–2773` \[5]). P can substitute SH firmware and adjusts
//!    a delay specifically for the cartridge-with-CD case — keep that timing
//!    out of stock-firmware tests \[3] (`32x/memory.c:2224–2236,2274–2307`).
//! 9. **BIOS and region acceptance.** Rows are resolved machine regions,
//!    columns known regional CD BIOS slots; each cell gives **pure disc /
//!    Mode 1**. “Select” admits a catalog-eligible image to preflight;
//!    “Mismatch” is a typed configuration diagnostic. **All hardware boot
//!    outcomes remain unknown**, including the diagonal, U-0803. Project
//!    policy from M6 D8, `docs/specs/mcd/bios-catalog-launch.md` §§1, 3 and
//!    `crates/top-core/src/mcd/mod.rs`:
//!
//!    ```text
//!    Machine        Japan BIOS         USA BIOS           Europe BIOS
//!    NTSC-J         Select / Select    Mismatch           Mismatch
//!    NTSC-U         Mismatch           Select / Select    Mismatch
//!    PAL Europe     Mismatch           Mismatch           Select / Select
//!    ```
//!
//!    Require a regional 128 KiB CD BIOS and the 32X vector, master and
//!    slave images in both modes (reference sizes 128 KiB, 256 bytes, 2 KiB
//!    and 1 KiB in that order \[1][4]: A `mcd/mcd.cpp:39–51`, M
//!    `mdconsole.cpp:891–907,910–926,929–959`). Keep firmware identities,
//!    machine region and board diagnostics separate from a disc's advertised
//!    territory; carry over catalog auto ranks for Model 1/2,
//!    explicit-only candidates and integrated models, and `LaserActive`
//!    refusal; a matching slot does not certify board or title; do not reject
//!    an auxiliary Mode 1 data disc just because its boot area would not
//!    boot on that machine; a Mode 1 BIOS can be mapped without being
//!    executed. Reference behaviour: A (disc) selects a preferred region
//!    among disc candidates (§12), otherwise the first, using the Mega CD
//!    firmware list in US/Japan/Europe order; the combined loader rejects an
//!    empty BIOS and supplies the same three adapter resources in every
//!    region, with no region challenge or BIOS-byte comparison — firmware
//!    execution remains necessary \[1] (`desktop-ui/emulator/emulator.cpp:
//!    40–60`, `mega-cd.cpp:13–20`, `mega-cd-32x.cpp:48–91,151–155`,
//!    `mia/system/mega-cd-32x.cpp:14–35`). A (Mode 1): cartridge territory at
//!    `$1F0` (letters or bit codes, with a special case and three-region
//!    fallback) determines selection before opening the companion; a
//!    CD-capable cart requires CD firmware; failure to load the companion
//!    can leave an empty tray \[1] (`mia/medium/mega-32x.cpp:123–149`,
//!    `desktop-ui/emulator/mega-32x.cpp:46–99,122–127`). G uses the CD region
//!    heuristic (§12) or cartridge country codes and user override, requires
//!    a regional BIOS file and positive load size, and does model-name
//!    checks; missing BIOS fails CD boot; optional MD cartridge attachment
//!    depends on add-on selection, media and BIOS success; no SH acceptance
//!    result \[2] (`loadrom.c:400–441,719–784,1050–1076,1114–1118,1155–1161`,
//!    `system.h:49–68`). P requests regional firmware from the frontend and
//!    also asks for a companion ROM; CD without either fails; optional
//!    substitute 32X boot ROMs make success weaker evidence \[3] (`media.c:
//!    239–256,287–333`, `32x/memory.c:2224–2236,2274–2307`). M's US, European
//!    and Japanese drivers select regional firmware sets, common adapter
//!    images and filtered disc lists (Japanese default v1.00G has a
//!    menu-specific rationale); all three are marked non-working \[4]
//!    (`mdconsole.cpp:696–753,890–965,998–1001`). D `sega-32x.md:628–649`
//!    \[5] reports a homebrew disc reaching SH output on ares and `PicoDrive`
//!    and stopping at the CD player in MAME 0.288 — single-source software
//!    evidence without a complete firmware-hash set for a matrix cell; no
//!    cross-region or revision sweep was performed.
//! 10. **Synchronization (A's cooperative schedule, single-source).** An
//!     offer means the target may run; it is neither an interrupt nor a
//!     fixed maximum lag \[1] (`system/system.cpp:78–84,92–98,85–91,99–105`,
//!     `desktop-ui/emulator/mega-32x.cpp:59–89`):
//!
//!     ```text
//!     Composition                    Main full-offer reload (Main CPU clocks)
//!     MD or MD + CD                  0 (every wait)
//!     MD + 32X cartridge             14
//!     MD + CD + 32X, either mode     10
//!     ```
//!
//!     Advance each participant in frequency-scaled local clocks. During
//!     ordinary execution resume a live target while strictly behind the
//!     caller, rechecking after return; equal clocks do not switch. Power
//!     starts Main and seeds clocks with distinct registration IDs, so an
//!     oscillator tie need not compare equal. A full pass visits
//!     registration order; among add-ons this is master, slave, PWM, then
//!     CD; a target can itself offer another turn before that pass finishes
//!     \[1] (`thread.cpp:48–64,72–96`, `scheduler.cpp:16–22,43–67`,
//!     `system.cpp:179–195`, `m32x.cpp:46–54`, `sh7604.cpp:117–119`,
//!     `pwm.cpp:70–72`, `mcd.cpp:207–209`). Main runs at MD master ÷7;
//!     charge idle and waits including whole stolen cycles; at a wait offer
//!     Z80, cartridge, FM, MD VDP in that order; if due reload the full
//!     counter and offer all participants; start at zero; drop overshoot on
//!     reload; idle alone never dispatches (e.g. consecutive four-clock
//!     waits after reload 10 check at 4, 8, 12 with the full offer at 12; a
//!     blocked bus can add one-clock waits) \[1] (`cpu.hpp:88`, `cpu.cpp:
//!     75–96,107–110`, `cpu/bus.cpp:1–15`, `m68000/memory.cpp:1–51`). Return
//!     to Main: Z80, cartridge, FM, VDP, PSG and PWM offer Main as they
//!     advance; PWM's unit is its current period \[1] (`apu.cpp:57–63`,
//!     `cartridge.cpp:73–76`, `opn2.cpp:25–37`, `vdp/main.cpp:1–4`,
//!     `vdp/psg.cpp:31–42`, `pwm.cpp:60–71`). Sub is one 12.5 MHz participant
//!     advancing graphics, the 384-clock CDC/CDD/timer/PCM service, six-clock
//!     CDC DMA opportunities and fractional 44.1 kHz audio service; a wait
//!     then offers Main, idle only advances; halted service waits 16 Sub
//!     clocks so devices progress while the CPU is held; a denied 2M Sub
//!     write retries in seven-clock waits unless halted \[1] (`mcd.cpp:
//!     120–122,174–209`, `mcd.hpp:76–80`, `bus-internal.cpp:82–90`). Each SH
//!     runs at three times Main frequency; at charged steps debit two
//!     counters initially zero; offer peer first when due (reload 10 **SH**
//!     clocks), then Main (50 **SH** clocks), dropping overshoot; a
//!     reset-held turn can advance 1,000 SH clocks; ordinary COMM/FIFO
//!     synchronization requests shorten a recompiled run but do not force an
//!     immediate switch in the interpreter; forced retries such as RV can
//!     expire the corresponding recompiler counter and charge pending
//!     clocks \[1] (`m32x.hpp:45–47,71–74`, `sh7604.cpp:16–18,86–168`,
//!     `bus-internal.cpp:12–21`, `io-internal.cpp:64–78,237–243`).
//! 11. **Visibility.** The Sub can write status and return Word RAM; Main
//!     sees the results when its reads execute after those effects — a
//!     mailbox read does not itself run Sub; SHs cannot read that mailbox,
//!     so Main must perform a distinct adapter write; its COMM write updates
//!     selected lanes directly; SH COMM reads sample before requesting
//!     peer/Main service, writes request before updating; an SH FIFO read
//!     requests Main service before consuming; no direct Sub ↔ SH turn or
//!     automatic end-of-line publication was found in these paths \[1]
//!     (`mcd/io-internal.cpp:206–214,244–258`, `mcd/io-external.cpp:50–65,
//!     112–121,145–159`, `mcd/bus-external.cpp:17–46`,
//!     `m32x/io-external.cpp:251–275`, `m32x/io-internal.cpp:64–78,237–243`).
//!     **Deliberate difference:** G runs Main then Sub to line or earlier
//!     timer boundaries \[2] (`cd_hw/scd.c:1902–1969`); P invokes its CD CPU
//!     pair and conditionally catches up SHs on polling \[3] (`32x/32x.c:
//!     646–657`); M chooses the Sub for its scheduling quantum \[4]
//!     (`mdconsole.cpp:696–753`). M6 D2 retains G-style line slices on the CD
//!     side and A's 10-clock Main cadence for 32X, so a Sub reply may miss a
//!     refill opportunity; compare the first differing effect (note 15).
//!     Physical timing unknown, U-0804.
//! 12. **Word RAM → SH DMA.** (1) *Stage:* in 2M mode Main grants Word RAM
//!     by DMNA at `$A12002` bit 1; Sub writes `$080000–$0BFFFF` or arranges
//!     CDC delivery, then returns ownership with RET at `$FF8002` bit 0; in
//!     1M use the Sub linear bank at `$0C0000–$0DFFFF` and exchange banks;
//!     Main reads its own linear window (§Register map). Commands go
//!     Main → Sub at gate offsets `$10–$1F`, status Sub → Main at
//!     `$20–$2F`; establish ownership as well as readiness (H pp. 7–8,
//!     16–25, 26–27, 55–58, official \[8]; A `cdc-transfer.cpp:1–25`,
//!     `bus-internal.cpp:16–42,82–123`, `io-internal.cpp:206–214,244–258`,
//!     `io-external.cpp:50–65,112–121,145–159` \[1]). (2) *Pump:* neither Sub
//!     nor CDC has an SH SDRAM or FIFO destination; Main reads the granted
//!     data and writes words to `$A15112`; program `$A15110` in words (low
//!     two bits cleared, zero encodes 65,536), enable 68S at `$A15106` bit 2
//!     and check FULL bit 7 before each four-word group; source/destination
//!     metadata alone moves nothing (H pp. 7–8, 26–27, R pp. 23–24, 32–33,
//!     85–86 and Supplement 1 §2, official \[8][7]; D `sega-cd.md:215–228`,
//!     `sega-32x.md:747–756` \[5]). (3) *Receive:* arm one SH channel 0 for
//!     external DREQ0, fixed word source `$20004012`, incrementing aligned
//!     SDRAM destination and a separate DMAC count; producer completion
//!     clears 68S on the last accepted write; queued words can remain, so
//!     confirm consumer completion separately (R p. 67, 85–86 and
//!     Supplement 1 §2, official \[7]; A `sh7604.cpp:48–52`,
//!     `dma.cpp:1–34,61–75`, `io-external.cpp:245–262` \[1]; P
//!     `32x/memory.c:404–427` \[3], **consensus** on producer decrement).
//!     **Reference versus documented FIFO:** `crates/top-core/src/x32/dreq.rs`
//!     (DREQ0) describes two four-word blocks; P triggers on groups of four
//!     \[3] (`32x/memory.c:404–427`); M alternates blocks and defers a full
//!     write \[4] (`../shared/mega32x.cpp:425–439,496–535`). For the ares
//!     boundary use one eight-word queue: A drops inactive/full pushes,
//!     asserts both SH DREQ0 inputs on nonempty after a push or pop, and
//!     returns incoming data on empty; explicitly disabling an active
//!     transfer waits one Main clock if Main is executing, then flushes and
//!     clears both requests; natural count exhaustion skips that flush \[1]
//!     (`m32x.hpp:236–246`, `io-external.cpp:33–40,208–224,245–262`,
//!     `io-internal.cpp:31–38,64–71`). Physical abort and multiple consumers
//!     unknown, U-0203 and U-0056. **TB #13 p. 1, official \[9]:** Sega warns
//!     the fetch timing of Word RAM to VRAM **capture DMA** with CD gives
//!     undefined data; keep that warning specific to the named operation —
//!     it supplies neither a corruption pattern nor a prohibition on
//!     CPU-fed DREQ0 or the framebuffer boot copy; preserve the ordinary MD
//!     VDP source model (note 5). Exact affected cycles and values unknown,
//!     U-0805.
//! 13. **Persistence and control panel.** Internal BRAM is the CD unit's
//!     8 KiB store on the Sub low lane at `$FE0000–$FEFFFF` with four
//!     aliases; it survives reset; Main has no direct window (A
//!     `mcd.cpp:39–43,79–82,114–118,207–227`, `bus-internal.cpp:51–56,
//!     130–133` \[1]; G `cd_hw/scd.c:399–431,1789–1900` \[2], **consensus**
//!     on storage and retention). A/ `mia/system/mega-cd-32x.cpp:25–40`
//!     prepares formatted defaults before loading its save. Tower keeps
//!     `crates/top-core/src/mcd/bram.rs` §§1–3 unchanged, including one store
//!     per CD BIOS region shared across standalone CD and both tower modes;
//!     keep game cartridge saves and optional expansion cartridge data
//!     separate. **TB #33 p. 1, official \[9]:** set RV=1 before the CD boot
//!     ROM backup cartridge call (with RV=0 the routine cannot access the
//!     cartridge); reset during logo, title or demo returns to the CD
//!     control panel; set RV=1 before returning, including with ADEN=1.
//!     These are software obligations — do not have the host silently change
//!     RV on reset; CD-ROM software is exempt from the RV=1 SH VRES
//!     workaround required of ROM cartridge software; this gives no RV
//!     requirement for internal BRAM. G installs a 512 KiB backup cartridge
//!     in CD boot and disables it for Mode 1; its low-lane ID, data and
//!     write-enable windows begin at `$400001`, `$600001`, `$700001` \[2]
//!     (`cd_hw/cd_cart.c:42–174,179–244`). A's pure-disc frontend supplies no
//!     child cartridge \[1] (`mega-cd-32x.cpp:151–155`). No combined backup
//!     cartridge select or CART result is established by those two cases;
//!     keep it out of the empty-slot fixture. Unknown, U-0806 and U-0223.
//! 14. **Identification.** Work in **sector-zero user-data offsets** after
//!     container and track decoding (`crates/top-content/src/disc/stream.rs` §1). A
//!     raw Mode 1 sector has 16 bytes before that payload (P `media.c:
//!     218–245` \[3], G `cd_hw/cdd.c:610–635` \[2], **consensus**). Keep the
//!     Sega family, target hint and region evidence independent.
//!
//!     ```text
//!     $000-$00F disc attribute  SEGADISCSYSTEM = Sega system disc;
//!                               SEGADATADISC = data disc; neither
//!                               identifies a 32X (F pp. 18-19, official [8])
//!     $010/$020/$030/$040       volume/system/IP/SP descriptors: names and
//!                               boot-program location, size, entry and
//!                               work-space; no 32X flag specified (F, official)
//!     $100-$10F                 hardware designation: MD/Genesis listed by
//!                               F pp. 20-21; a padded SEGA 32X here on a
//!                               Sega disc is positive target evidence in
//!                               observation O below (single-source)
//!     $180/$190/$1F0            product/version, I/O, territory (F,
//!                               official); a C in a cartridge device list
//!                               is a CD hint in A, not a pure-disc
//!                               requirement [1]
//!                                (mia/medium/mega-32x.cpp:42-50,101-110,175-182)
//!     ```
//!
//!     **O, single-source.** One Mode 1 raw track (CHD SHA-1
//!     `672776292563c691e5dbf76d216946292b72d195`, first 2,048 user bytes
//!     SHA-1 `a54ca19d8e9391c22e63790fb00430e73b74691a`; no media in the
//!     repo) has the system-disc identifier coexisting
//!     with a generic system name, the 32X designation at `$100`,
//!     joystick-only I/O and US territory; the IP starts at `$800` with size
//!     `$800`, SP at `$1000` with size `$7000`; the US boot fingerprint below
//!     matches. S lines 14–23 \[6] describe the same program offsets/sizes in
//!     a homebrew boot block with multi-region metadata; the descriptors
//!     alone do not discriminate; no title, code or sector contents are
//!     needed for this test. Reference readers: A uses a selected combined
//!     system with the ordinary CD reader, checks the Sega prefix then
//!     system/boot-disc identifiers, and tests CRC32 starting at `$200` for
//!     Japanese (340 bytes, `4571F623`), European (1,390, `6FFB4732`) and US
//!     (1,412, `F361AB57`) boot areas — unknown boot gives all three
//!     candidates, and no 32X discriminator was found in this reader; the
//!     cartridge path uses the device list above \[1]
//!     (`mia/medium/mega-cd.cpp:38–61,82–90`, `mega-cd-32x.cpp:48–91`,
//!     `mega-32x.cpp:59–80`). G and P use the Sega system signature in their
//!     direct-image paths and byte `$20B` as a region heuristic (`$64`
//!     Europe, `$A1` Japan, otherwise USA); G also recognizes raw sector
//!     sync; G has no combined target in the inspected system list; P sets
//!     empty-cart state when a CD loads without ROM and can activate 32X on
//!     ADEN; no disc-specific 32X header gate found \[2][3] (G `cdd.c:
//!     602–635`, `loadrom.c:1050–1073`, `system.h:49–60`; P `media.c:
//!     218–256,436–447`, `32x/memory.c:1217–1259,1278–1291,1326–1338`). M uses
//!     explicit combined drivers with a CD drive and cartridge slot (§9);
//!     no disc-header target check found \[4] (`mdconsole.cpp:696–753`); its
//!     two SH status reads leave CART clear even for the empty case, and
//!     enabling the adapter installs low ROM and vector handlers without an
//!     empty-slot branch \[4] (`../shared/mega32x.cpp:605–647,1151–1163,
//!     1194–1205`); this divergence alone does not diagnose the reported
//!     boot failure. **M6 D9 policy:** classify the observed designation as
//!     a 32X CD hint within the Sega family; keep evidence and per-game
//!     override across raw files, cached scans, playlists and tray changes;
//!     do not require a filename, I/O marker or code search. For retail
//!     discs that lack the designation, the content layer also matches a
//!     table of known releases on the disc's own ID fields
//!     (`crates/top-content/src/disc/family.rs`, #2126). Pressings outside
//!     that survey and hybrid fallback unknown, U-0807.
//! 15. **Picture and sound.** *Picture:* the MD raster supplies base pixels
//!     and backdrop; the CD graphics unit writes Word RAM and contributes no
//!     independent video plane. A samples the 32X front page after the MD
//!     active blocks on each rendered line. Disabled or out-of-height 32X
//!     leaves MD unchanged; otherwise 32X wins over MD backdrop, and over MD
//!     artwork with priority 0 it wins for through bit 1, with priority 1
//!     for through bit 0; indexed modes use palette bit 15, direct color the
//!     pixel's. Changing FM controls draw-page access independently of this
//!     priority (R pp. 39–51 and H pp. 41–53, official \[7][8]; A
//!     `vdp/main.cpp:180–191,246–257`, `m32x/vdp.cpp:33–84`,
//!     `m32x/m32x.cpp:69–84`, `mcd/gpu.cpp:13–30,84–106` \[1]). Retain
//!     `crates/top-core/src/x32/video.rs` for placement and native layers.
//!     *Sound:* the levels below describe A's streams at the mixer boundary,
//!     **single-source**, with Fmd the regional MD master frequency; they
//!     specify contributions, not measured output voltages; keep G's CD
//!     device semantics when deriving inputs to this mix \[1].
//!
//!     ```text
//!     Source     Rate and level before stream resampling (A evidence)
//!     YM2612     stereo at Fmd/(7x144); divide signed samples by 32768;
//!                first-order 20 Hz high-pass, 2840 Hz low-pass
//!                (opn2/opn2.cpp:10-15,24-37)
//!     PSG        mono at Fmd/(15x16); level n gives 2^(-n/3) for 0-14,
//!                15 silent; average four amplitudes x 0.625; same filters
//!                as FM (vdp/psg.cpp:1-8,17-49)
//!     RF5C164    stereo at 12,500,000/384 Hz; each signed magnitude x
//!     PCM        envelope x side pan shifted right 5 before summing;
//!                saturate each sum to s16, arithmetic shift right 2, clear
//!                four low bits, divide by 32768; range -0.25 to 8176/32768
//!                (mcd/pcm.cpp:1-6,18-46)
//!     CD-DA      44,100 Hz stereo, silent outside audio playback; scale
//!                signed input by current fader/16384 with truncation,
//!                shift right 1, normalize by 32768; initial coefficient
//!                16384 gives half scale; move one unit toward target after
//!                each sample; optional de-emphasis (mcd/cdd.cpp:176-195,
//!                287-288; cdd-dac.cpp:3-41; io-internal.cpp:278-283)
//!     PWM        stereo at (3xFmd/7)/period; period is the 12-bit cycle
//!                minus one with wrap, minimum 1; cycle 1 inhibits
//!                consumption; route held signed 12-bit samples, divide by
//!                period, remove DC, locally limit each side to +-1
//!                (m32x/pwm.cpp:12-62,92-96; crates/top-audio/src/pwm.rs)
//!     ```
//!
//!     A filters each stream and cubic-resamples to the output rate; at
//!     input rates at least twice the output rate add anti-alias low-pass
//!     before resampling; wait for one pending frame on **every** stream;
//!     sum one frame from each in stereo, duplicating PSG to both sides; no
//!     source-count divisor; at default unity volume and centered balance
//!     clamp each sum to [−1,+1] **after all five contributions** (local PCM
//!     saturation and PWM limiting still apply); the desktop also supports
//!     mute, master volume applied before the clamp, and balance \[1]
//!     (`ares/node/audio/stream.cpp:11–30,103–128`, `stream.hpp:38–47`,
//!     `desktop-ui/program/platform.cpp:1–22,197–233`,
//!     `desktop-ui/settings/settings.hpp:55–56`). G mixes PCM and CD-DA with
//!     a combined FM/PSG stream \[2] (`system.c:203–246`); P adds PCM, CD
//!     audio and PWM into the wide buffer before 16-bit output \[3]
//!     (`sound/sound.c:589–619`); M uses device routes including 0.50 for MD
//!     PSG/FM/CD PCM and 1.00 for 32X at the speaker inputs \[4]
//!     (`megadriv.cpp:866–884`, `megacd.cpp:305–306`, `mdconsole.cpp:447–448,
//!     482–483,517–518`). These gains have different input scales; physical
//!     relative levels and overload unknown, U-0808 and U-0007. No mechanism
//!     inferred for U-0081; achievement identity U-0084 is independent of
//!     the content hint.
//! 16. **Test expectations** (project checks; each inherits its section's
//!     evidence level; authored fixtures; keep observations on stock
//!     firmware separate and bind them to firmware/media hashes):
//!     *Decode:* distinct sentinels in BIOS, cartridge, PRG, Word RAM and
//!     both vector latches; probe MARS before enable and CART as byte and
//!     word on each SH; exercise all ADEN/RV combinations with Main, Z80
//!     and DMA; only the cartridge low page changes vector provider; check
//!     the DMA latch independently of CPU data. *Reset:* assert button,
//!     VRES request, adapter RES, SRES and RES0 separately with a pending
//!     PRG grant and partially filled FIFO; compare retained RAM, both
//!     vectors, IRQ state, counts and first fetches with note 6; record
//!     disputed same-edge results without a hardware golden. *Boot:* no
//!     preloaded SDRAM; trace CD BIOS → IP/SP → staging → both ready tokens
//!     → both entry sentinels; check VBR and payload digest; for Mode 1
//!     verify cartridge entry and the high CD window without a CD token;
//!     separate missing firmware, launcher mismatch, BIOS rejection and
//!     application failure. *Visibility:* run one line with a Sub reply and
//!     RET near a timer edge, Main polling and a stalled SH consumer; trace
//!     offer order, first observed status, grant, first data read, accepted
//!     pushes, DREQ and last DMAC write; compare A and Play at the first
//!     divergence; pause after 1, 4 and 8 pushes, test abort versus natural
//!     completion and compare the final delivered checksum in both modes.
//!     *Storage/detection:* one regional BRAM image survives resets/mode
//!     changes; preserve independent cartridge saves; field-only synthetic
//!     headers, absent/contradictory hints, raw/cooked offsets, playlist
//!     changes and override retention. *Output:* cross backdrop, through
//!     and priority bits in each display mode; isolate each audio source,
//!     then combine all five — at unity gain, normalized contributions
//!     +0.8, +0.5 and −0.4 on one channel with others silent expect +0.9
//!     within projection precision, detecting premature subtotal clipping;
//!     repeat across a CD sector edge and restore.
//!
//! # Known unknowns
//!
//! - [U-0800] — Combined pin-level select priority.
//! - [U-0801] — Reset fan-out retained state and outstanding transfers.
//! - [U-0802] — Boot length ceiling edges and COMM8 checksum.
//! - [U-0803] — Regional BIOS/boot outcomes (all cells, incl. diagonal).
//! - [U-0804] — Cooperative visibility timing vs physical hardware.
//! - [U-0805] — TB #13 capture-DMA affected cycles/values.
//! - [U-0806] — Combined backup-cartridge select/CART result.
//! - [U-0807] — Other disc designations and hybrid fallback.
//! - [U-0808] — Relative audio levels and overload.
//! - [U-0201] — x32 pre-enable decode outside ID, control and COMM; REN rise time.
//! - [U-0203], [U-0056] — DREQ count edge, abort and multiple consumers.
//! - [U-0021] — Word RAM DMA first word/end state; U-0205, U-0550,
//!   U-0220 — reset retention; U-0222 — CD H-INT high word/byte writes;
//!   U-0223 — backup-RAM high lane/cart; U-0206 — Z80 writes to adapter
//!   windows; U-0007 — MD analog audio per board; U-0058 — combined
//!   interaction narrowing this module records.
//!
//! # References
//!
//! 1. ares contributors, [ares reference at f14ca4059b788](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558)
//!    (A), `ares/md/`; A/ paths start at the repository root. Inclusive
//!    ranges; single-source unless marked consensus.
//! 2. Eke-Eke, [Genesis Plus GX at 2499cd3e3d](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0)
//!    (G), `core/` paths.
//! 3. notaz, [PicoDrive at 91a378c503e3](https://github.com/notaz/picodrive/tree/91a378c503e3ae7fa1966b19b55b18f234b98f60)
//!    (P), `pico/` paths.
//! 4. MAME contributors, [MAME at 55479d2b9976](https://github.com/mamedev/mame/tree/55479d2b9976f4116860f10cd951eeeda89597f9)
//!    (M), `src/mame/sega/` paths.
//! 5. Archived project notes at `7928a1d1da4e0d0620e85539629aee9c7418306f`
//!    (D), `knowledge/platforms/` (`sega-32x.md`, `sega-cd.md`); D/ starts at
//!    the repository root (single-source reports, archived).
//! 6. full-throttle-32xcd at `dd5d4ec4b034ffabec8f87f24a7717c39f0ff913`
//!    (S), `docs/design/s1-boot-design.md`, firmware analysis and homebrew
//!    observations (single-source).
//! 7. Sega, 32X Hardware Manual MAR-32-R4-072294 (R), printed pages; the
//!    32XDK-edition master ROM listing (pp. 93–94) is single-source for
//!    that listing.
//! 8. Sega, Mega-CD Hardware Manual v1.0 (H) pp. 5–27, 41–58; BIOS Manual
//!    v2.00 (B) pp. 29–31; Disc Format Specifications v2.00 (F) §§3-3, pp.
//!    18–21 (official).
//! 9. Sega, [32X Technical Bulletin #13](https://drive.google.com/file/d/1z8JABipS0ibNQlEle68WB0sg6emqkavF/view)
//!    and [#33](https://drive.google.com/file/d/1QCZoLXwDU6gc0bS8I5OptI2UOu_ceLux/view),
//!    each p. 1 (official); catalogue at
//!    <https://techdocs.exodusemulator.com/Console/SegaMegaDrive/Documentation.html#32x-documentation>.
//!
//! [U-0800]: archived source
//! [U-0801]: archived source
//! [U-0802]: archived source
//! [U-0803]: archived source
//! [U-0804]: archived source
//! [U-0805]: archived source
//! [U-0806]: archived source
//! [U-0807]: archived source
//! [U-0808]: archived source
//! [U-0201]: archived source
//! [U-0203]: archived source
//! [U-0056]: archived source
//! [U-0021]: archived source
//! [U-0205]: archived source
//! [U-0550]: archived source
//! [U-0220]: archived source
//! [U-0222]: archived source
//! [U-0223]: archived source
//! [U-0206]: archived source
//! [U-0007]: archived source
//! [U-0058]: archived source

pub(crate) mod debugger;
mod driver;
pub(super) mod file;
pub(crate) mod ids;
mod session;

use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;
use sha2::{Digest, Sha256};
use top_bus::{AdapterObservation, RecordPhase, Transaction, av};
use top_state::{
    Form, MachineIdentity, MemBlock, Scratch, Stateful, Synced,
    file::{Error as FileError, FileMachine, Identity, IdentityField, Medium},
    pod_enum, pod_struct,
};
use top_time::{Time, Timebase};

pub(crate) use top_cart::x32cd::ram_cart;

use crate::{
    Board, CdBios, CdLoadError, CdMachine, CdToc, Composition, Exec, Execution, FieldInterval,
    MdCd, MdLoadError, MdOptions, Mode1Config, Observer, ResourceTable, Rewind, RunOutcome,
    S32xFirmware, StateError, System, TableKind,
    cartridge::Image,
    mcd::{self, Boot, CdConfig, CdScalars, MD, MegaCdUnit},
    md,
    profile::{Hooks, Stage},
    x32::{
        S32xUnit, XIsland, XLink, XScalars,
        cooperative::MainService,
        map::{CartridgeSlot, RETIRED_BOOT_BITS},
    },
};

/// The four firmware roles are mandatory in both boot modes.
#[derive(Clone)]
pub struct S32xCdFirmware {
    pub cd: CdBios,
    pub adapter: S32xFirmware,
}

/// Matching firmware does not certify the mounted disc (crates/top-core/src/x32cd/mod.rs note 9).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscAcceptance {
    Unverified,
}

impl S32xCdFirmware {
    #[must_use]
    pub const fn disc_acceptance(&self) -> DiscAcceptance {
        DiscAcceptance::Unverified
    }
}

/// One Mega Drive with both the 32X and Mega CD attached.
pub type S32xCd = md::TowerOf<S32xUnit, MegaCdUnit>;

// 0x32434401 is reserved for the complete C4b contract.
const BEHAVIOUR_EPOCH: u32 = 0x3243_440f;
const PROFILE_CONTRACT: &[u8] = b"32X CD; unwired SCI; default X grid; C4.1";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    Exact,
    Play,
}
pod_enum!(Profile: u8 { Exact = 0, Play = 1 });

impl Profile {
    /// Schedule revision and wiring contract in the 32X CD fingerprint.
    pub const CONTRACT: (u32, &'static [u8]) = (BEHAVIOUR_EPOCH, PROFILE_CONTRACT);

    /// Whether this execution profile can run the composed machine.
    #[must_use]
    pub const fn available(self) -> bool {
        matches!(self, Self::Exact | Self::Play)
    }

    const fn table(self) -> TableKind {
        match self {
            Self::Exact => TableKind::Exact,
            Self::Play => TableKind::Fast,
        }
    }

    const fn identity(self) -> &'static [u8] {
        match self {
            Self::Exact => b"Exact",
            Self::Play => b"Play",
        }
    }
}

/// Configuration for cartridge boot with a Mega CD attached. A `None`
/// selection leaves the tray empty, even when other discs are available.
#[non_exhaustive]
pub struct S32xCdMode1Config {
    pub board: Board,
    pub options: MdOptions,
    pub profile: Profile,
    pub firmware: S32xCdFirmware,
    pub discs: Vec<CdToc>,
    pub inserted: Option<u32>,
}

impl S32xCdMode1Config {
    #[must_use]
    pub fn new(
        board: Board,
        options: MdOptions,
        profile: Profile,
        firmware: S32xCdFirmware,
        discs: Vec<CdToc>,
        inserted: Option<u32>,
    ) -> Self {
        Self {
            board,
            options,
            profile,
            firmware,
            discs,
            inserted,
        }
    }
}

pub(crate) struct Power<'a> {
    pub board: Board,
    pub options: MdOptions,
    pub profile: Profile,
    pub boot: Boot,
    pub cartridge: Option<Image>,
    pub pcb: Option<(ram_cart::PcbConfig, Box<[u8]>)>,
    pub pro: Option<crate::ProMount>,
    pub tmss: Box<[u8]>,
    pub irom: &'a [u8],
    pub save: Option<&'a [u8]>,
    pub firmware: S32xCdFirmware,
    pub discs: Vec<CdToc>,
    pub inserted: Option<u32>,
}

/// A Mega Drive with a 32X and a Mega CD.
pub type Machine = md::Tower<S32xUnit, MegaCdUnit, Config>;

#[derive(Clone)]
pub struct Config {
    cd: CdConfig,
    slot: CartridgeSlot,
    pcb: Option<ram_cart::PcbConfig>,
    pro: Option<crate::x32::pro::Config>,
    overlay: Box<[u8; 256]>,
    strict: bool,
    service: MainService,
    profile: Profile,
    initial_video: crate::x32::InitialVideo,
    adapter_firmware: [([u8; 32], u64); 3],
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum MdLink {
    Local,
    Cd,
    X32,
}
pod_enum!(MdLink: u8 { Local = 0, Cd = 1, X32 = 2 });

// CdScalars contains the sole MD subtree, Sub, CD devices and CD crossings.
// XScalars excludes the MD and the standalone seam harness.
#[derive(Clone, Copy)]
pub struct Scalars {
    host_cd: CdScalars,
    x: XScalars,
    link: XLink,
    profile: Profile,
    projected: u64,
    md_links: [MdLink; 3],
    pcb_pages: Option<[u8; 2]>,
    pro: Option<crate::x32::pro::State>,
}
pod_struct!(Scalars {
    1 => host_cd: CdScalars, 2 => x: XScalars, 3 => link: XLink,
    4 => profile: Profile, 5 => projected: u64, 6 => md_links: [MdLink; 3], 7 => pcb_pages: Option<[u8; 2]>,
    8 => pro: Option<crate::x32::pro::State>,
});

impl Scalars {
    fn validate_links(&self, c: &Config) -> Result<(), StateError> {
        let link = &self.link;
        let md = &self.host_cd.md;
        if !match (c.pcb, self.pcb_pages) {
            (Some(pcb), Some(pages)) => pcb.valid_pages(pages),
            (None, None) => true,
            _ => false,
        } || self.profile != c.profile
            || self.projected != md.audio_edge()
            || self.projected != self.x.edge()
            || !link.map.valid()
            || link.map.vres_at.is_some_and(|at| at >= self.projected)
            || link.map.boot_fired & !RETIRED_BOOT_BITS != 0
            || link
                .irq_edges
                .iter()
                .flatten()
                .any(|&at| at < self.projected || at == u64::MAX)
            || !self
                .x
                .valid_host_state(md, c.cd.md_config(), link.sound_cart_end)
        {
            return Err(StateError::InvalidScalar);
        }
        for (slot, &owner) in self.md_links.iter().enumerate() {
            let cd = md.pending_cd_crossing(slot, c.cd.boot());
            let x = owner == MdLink::X32;
            if cd != (owner == MdLink::Cd)
                || x != (c.profile == Profile::Exact
                    && md.pending_tagged_comm(slot, link.map.aden, x))
            {
                return Err(StateError::InvalidScalar);
            }
        }
        match (&c.pro, self.pro) {
            (Some(config), Some(pro)) if pro.valid(config) => {}
            (None, None) => {}
            _ => return Err(StateError::InvalidScalar),
        }
        match c.profile {
            Profile::Exact => {
                if !md.matches_tagged_comm(&link.comm_cycle, |slot| {
                    self.md_links[slot] == MdLink::X32
                }) || [&link.comm_cycle, &link.pair_comm_cycle]
                    .into_iter()
                    .any(|cycle| {
                        cycle.phase() == RecordPhase::Granted
                            && (cycle.timing().grant >= self.projected
                                || cycle.pending_effect().is_some_and(|at| at < self.projected))
                    })
                {
                    return Err(StateError::InvalidScalar);
                }
                self.x
                    .validate_serial(c.slot, &link.map, &link.pair_comm_cycle)
            }
            Profile::Play => {
                // Direct MD cycles, including COMM and palette waits, remain
                // local to MD. Neither serial link can own a continuation.
                if link.map.sh_read_high.is_some()
                    || link.comm_cycle != Transaction::default()
                    || link.pair_comm_cycle != Transaction::default()
                    || link.sound_cart_end.is_some()
                {
                    return Err(StateError::InvalidScalar);
                }
                self.x.validate_play(c.service, c.initial_video)
            }
        }
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"XCDL";
    const VERSION: u16 = 3; // Schema v1 is reserved for C4b.

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = S32xCd::scalar_seed(self);
    }

    fn load_scalars(&mut self, s: &Scalars) {
        self.expansion
            .restore(&mut self.md, &self.config.cd, &s.host_cd);
        self.slot.island.restore(&mut self.md, &s.x);
        self.slot.link = s.link;
        if let Some(pro) = self.md.pro_mut() {
            pro.restore(s.pro.as_ref().expect("validated PRO board"));
        }
        if let Some(cart) = self.md.pcb_ram_cart_mut() {
            cart.pages = s.pcb_pages.expect("validated PCB pages");
            cart.written_pages.clear();
        }
    }

    fn validate(s: &Scalars, c: &Config) -> Result<(), StateError> {
        CdMachine::validate(&s.host_cd, &c.cd)?;
        s.validate_links(c)
    }

    fn validate_cut(s: &Scalars, c: &Config, cut: Time) -> Result<(), StateError> {
        // CD validates the native Sub, stamp, PCM and drive deadlines at T.
        // Its MD subtree validation uses M(T), including the audio cursor.
        CdMachine::validate_image(&s.host_cd, &c.cd, cut)?;
        let timebase = c.cd.timebase();
        if s.projected != timebase.align_up(&mcd::MD, cut) || !s.host_cd.valid_combined_sub_cut() {
            return Err(StateError::InvalidScalar);
        }
        s.validate_links(c)
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        let mut compared = *s;
        compared.host_cd.md = compared.host_cd.md.compared();
        f(
            [0; 4],
            Self::CHUNK,
            top_state::scalar_hash([0; 4], Self::CHUNK, &compared),
        );
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.md.blocks(&mut f);
        self.slot.island.blocks(&mut f);
        self.expansion.island.blocks(&mut f);
        if let Some(cart) = self.md.pcb_ram_cart() {
            f(&cart.sram);
        }
        if let Some(pro) = self.md.pro() {
            f(&pro.ram);
            f(&pro.sd);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.md.blocks_mut(&mut f);
        self.slot.island.blocks_mut(&mut f);
        self.expansion.island.blocks_mut(&mut f);
        if let Some(cart) = self.md.pcb_ram_cart_mut() {
            f(&mut cart.sram);
        }
        if let Some(pro) = self.md.pro_mut() {
            f(&mut pro.ram);
            f(&mut pro.sd);
        }
    }
}

impl md::Shape for (S32xUnit, MegaCdUnit) {
    type Machine = Machine;
    const SECOND_DOMAIN: Option<top_time::DomainId> = Some(top_time::DomainId::Cd);

    fn console(machine: &Machine) -> &crate::MdMachine {
        &machine.md
    }

    fn table(kind: TableKind) -> &'static ResourceTable {
        ids::tables(kind).0
    }

    fn scalar_seed(m: &Machine) -> Scalars {
        let host_cd = m.expansion.capture(&m.md, &m.config.cd);
        let link = m.slot.link;
        let md_links = core::array::from_fn(|slot| {
            if host_cd.pending_crossing(slot) {
                MdLink::Cd
            } else if link.comm_cycle.phase() == RecordPhase::Granted
                && usize::from(link.comm_cycle.req().master) == slot
            {
                MdLink::X32
            } else {
                MdLink::Local
            }
        });
        Scalars {
            projected: host_cd.md.audio_edge(),
            host_cd,
            x: m.slot.island.capture(&m.md),
            link,
            profile: m.config.profile,
            md_links,
            pcb_pages: m.md.pcb_ram_cart().map(|cart| cart.pages),
            pro: m.md.pro().map(|cart| cart.state),
        }
    }

    fn admits<X: Exec>(machine: &Machine, exec: &X, kind: TableKind) -> bool {
        if machine.config.profile == Profile::Exact {
            return X::STEPPED && kind == TableKind::Exact;
        }
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            return false;
        }
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            return false;
        }
        !X::STEPPED && !X::OBSERVED && !X::COUNTED && exec.table_kind() == TableKind::Fast
    }

    fn state_refusal(machine: &Machine) -> Option<&'static str> {
        machine
            .md
            .pro()
            .and_then(crate::x32::pro::Cart::accelerator)
    }

    fn mark_private_recovery(machine: &mut Machine) -> bool {
        machine
            .md
            .pro_mut()
            .is_some_and(crate::x32::pro::Cart::mark_graphics)
    }

    fn reference_bounds(m: &Machine, from: crate::Time, target: crate::Time) -> Option<(u64, u64)> {
        m.config.cd.reference_bounds(from, target)
    }
    fn joint_order(m: &Machine, a: crate::Time, b: crate::Time) -> Option<core::cmp::Ordering> {
        m.config.cd.joint_order(a, b)
    }

    fn enter<X: Exec>(
        m: &mut Machine,
        exec: &mut Execution<'_, X>,
        from: u64,
        target: crate::Time,
    ) -> Result<(), (crate::Time, crate::RunFault)> {
        m.advance(exec, from, target)
    }
}

fn continuation_identity() -> [u64; 4] {
    let [main, sound] = crate::cpu_identity::continuation_identity();
    let sh = top_sh7604::CONTINUATION_REVISIONS.map(u16::to_be_bytes);
    [
        main,
        sound,
        main,
        u64::from_be_bytes(sh.as_flattened().try_into().unwrap()),
    ]
}

fn adapter_manifest(firmware: &S32xFirmware) -> [([u8; 32], u64); 3] {
    [
        firmware.overlay.as_slice(),
        firmware.master.as_slice(),
        firmware.slave.as_slice(),
    ]
    .map(|bytes| (Sha256::digest(bytes).into(), bytes.len() as u64))
}

impl Config {
    /// Ordered inputs for the machine fingerprint and File identity.
    fn with_identity<T>(
        &self,
        continuations: [u64; 4],
        f: impl FnOnce(&Identity<'_>) -> Result<T, FileError>,
    ) -> Result<T, FileError> {
        self.cd.with_identity(|cd| {
            let epoch = BEHAVIOUR_EPOCH.to_be_bytes();
            let clocks = self.cd.clock_epochs().map(|epoch| {
                let (num, den) = epoch.ratio();
                [
                    num.to_be_bytes(),
                    den.to_be_bytes(),
                    epoch.phase().to_be_bytes(),
                ]
            });
            let boot = self.cd.boot().base().to_be_bytes();
            let slot = [match self.slot {
                CartridgeSlot::Empty => 0,
                CartridgeSlot::Inserted => 1,
                CartridgeSlot::PagedRam => 2,
                CartridgeSlot::Pro => 3,
            }];
            let pcb = self.pcb.map(|pcb| {
                [
                    pcb.capacity.mib(),
                    pcb.slot.number(),
                    u8::from(pcb.write_protected),
                ]
            });
            // Former HACK-0018 and HACK-0019 switches, then strict.
            let policy = [1, 1, u8::from(self.strict)];
            let service = self.service.play_identity(false);
            let tables = [TableKind::Fast, TableKind::Exact]
                .map(|kind| S32xCd::table(kind).fingerprint().to_be_bytes());
            let continuations = continuations.map(u64::to_be_bytes);
            let mut fields: Vec<_> = cd
                .fields
                .iter()
                .map(|field| IdentityField {
                    name: field.name,
                    bytes: field.bytes,
                })
                .collect();
            let extra: [(&str, &[u8]); 11] = [
                ("32X CD composition", PROFILE_CONTRACT),
                ("32X CD behaviour epoch", &epoch),
                ("32X CD profile", self.profile.identity()),
                ("32X CD expansion base", &boot),
                ("32X CD cartridge slot", &slot),
                ("32X CD boot policy", &policy),
                ("32X CD Main service", service.as_bytes()),
                (
                    "32X CD oscillator ratio and phase",
                    clocks[0].as_flattened(),
                ),
                ("32X CD drive ratio and phase", clocks[1].as_flattened()),
                ("32X CD table fingerprints", tables.as_flattened()),
                (
                    "32X CD continuation revisions",
                    continuations.as_flattened(),
                ),
            ];
            fields.extend(
                extra
                    .into_iter()
                    .map(|(name, bytes)| IdentityField { name, bytes }),
            );
            if let Some(bytes) = pcb.as_ref() {
                fields.push(IdentityField {
                    name: "16MB-PCB-CD32X configuration",
                    bytes,
                });
            }
            if let Some(pro) = &self.pro {
                fields.extend([
                    IdentityField {
                        name: crate::x32::pro::SD_IDENTITY_FIELD,
                        bytes: &pro.sd_identity,
                    },
                    IdentityField {
                        name: "Mega EverDrive PRO configuration",
                        bytes: &pro.identity,
                    },
                ]);
            }
            // Mega CD BIOS is the last inherited entry. Append X firmware in
            // 68000, master SH-2, slave SH-2 order.
            let manifest: Vec<_> = cd
                .manifest
                .iter()
                .map(|m| Medium {
                    hash: m.hash,
                    len: m.len,
                })
                .chain(
                    self.adapter_firmware
                        .into_iter()
                        .map(|(hash, len)| Medium { hash, len }),
                )
                .collect();
            f(&Identity {
                fields: &fields,
                manifest: &manifest,
                ..*cd
            })
        })
    }
}

fn fingerprint(id: &Identity<'_>) -> [u8; 16] {
    let mut digest = Sha256::new();
    digest.update(b"32X CD identity");
    digest.update(id.power.seed.to_be_bytes());
    digest.update([id.power.profile as u8]);
    digest.update((id.fields.len() as u64).to_be_bytes());
    for field in id.fields {
        for bytes in [field.name.as_bytes(), field.bytes] {
            digest.update((bytes.len() as u64).to_be_bytes());
            digest.update(bytes);
        }
    }
    digest.update((id.manifest.len() as u64).to_be_bytes());
    for media in id.manifest {
        digest.update(media.hash);
        digest.update(media.len.to_be_bytes());
    }
    digest.finalize()[..16].try_into().unwrap()
}

impl System<S32xCd> {
    /// A PRO renderer with device state outside the checkpoint.
    #[must_use]
    pub fn has_graphics_board(&self) -> bool {
        self.accelerator().is_some()
    }

    /// Name of the mounted board with device-local, noncheckpointable state.
    #[must_use]
    pub fn accelerator(&self) -> Option<&'static str> {
        self.machine()
            .md
            .pro()
            .and_then(crate::x32::pro::Cart::accelerator)
    }

    /// Power on a pure-disc 32X CD machine in the Exact profile.
    ///
    /// # Errors
    /// Refuses incompatible firmware, media, or machine options.
    pub fn power_on_32xcd_disc(
        board: Board,
        options: MdOptions,
        firmware: S32xCdFirmware,
        discs: Vec<CdToc>,
        inserted: Option<u32>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_32xcd_disc_with_profile(
            board,
            options,
            Profile::Exact,
            firmware,
            discs,
            inserted,
            instance,
        )
    }

    /// Power on a pure-disc 32X CD machine with an admitted profile.
    ///
    /// # Errors
    /// Refuses an unavailable profile, incompatible firmware, media, or options.
    pub fn power_on_32xcd_disc_with_profile(
        board: Board,
        options: MdOptions,
        profile: Profile,
        firmware: S32xCdFirmware,
        discs: Vec<CdToc>,
        inserted: Option<u32>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        if !profile.available() {
            return Err(CdLoadError::InvalidProfile);
        }
        Self::power_on_32xcd(
            Power {
                board,
                options,
                profile,
                boot: Boot::Disc,
                cartridge: None,
                pcb: None,
                pro: None,
                tmss: Box::default(),
                irom: &[],
                save: None,
                firmware,
                discs,
                inserted,
            },
            instance,
        )
    }

    /// Power on from a normalized 32X cartridge with the Mega CD attached.
    /// `save` is the cartridge's native save image. The CD's regional BRAM
    /// is loaded separately through `import_cd_bram`.
    ///
    /// # Errors
    /// Refuses an empty cartridge, incompatible firmware or machine options,
    /// a conflicting cartridge board, a wrong save length, or invalid media.
    pub fn power_on_32xcd_mode1(
        config: S32xCdMode1Config,
        cartridge: Image,
        tmss: Box<[u8]>,
        irom: &[u8],
        save: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_32xcd(
            Power {
                board: config.board,
                options: config.options,
                profile: config.profile,
                boot: Boot::Cartridge,
                cartridge: Some(cartridge),
                pcb: None,
                pro: None,
                tmss,
                irom,
                save,
                firmware: config.firmware,
                discs: config.discs,
                inserted: config.inserted,
            },
            instance,
        )
    }

    /// Cold start with a Mega `EverDrive` PRO and an optional boot program.
    ///
    /// # Errors
    /// Refuses unsupported FPGA, incompatible media or invalid machine options.
    pub fn power_on_32xcd_pro(
        config: S32xCdMode1Config,
        cartridge: Option<Image>,
        tmss: Box<[u8]>,
        pro: crate::ProMount,
        save: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_32xcd(
            Power {
                board: config.board,
                options: config.options,
                profile: config.profile,
                boot: if cartridge.is_some() {
                    Boot::Cartridge
                } else {
                    Boot::Disc
                },
                cartridge,
                pcb: None,
                pro: Some(pro),
                tmss,
                irom: &[],
                save,
                firmware: config.firmware,
                discs: config.discs,
                inserted: config.inserted,
            },
            instance,
        )
    }

    /// Read-only view of the 64 KiB Main 68000 work RAM in native big-endian byte order.
    #[must_use]
    pub fn work_ram(&self) -> &[u8] {
        self.machine().md.work_ram()
    }

    /// Order live debugger cuts across the console and CD clocks.
    #[must_use]
    pub fn compare_cd_cuts(&self, a: Time, b: Time) -> Option<core::cmp::Ordering> {
        let t = self.machine().config.cd.timebase();
        (t.is_live(a) && t.is_live(b)).then(|| t.cmp(a, b))
    }

    fn debug_ram_byte(&self, master: u8, address: u32) -> Option<(top_state::MemId, usize)> {
        let m = self.machine();
        let cd = &m.expansion.island;
        let slot = match master {
            0 => crate::MasterSlot::M68000,
            1 => crate::MasterSlot::Z80,
            7 => return cd.debug_sub_ram(address),
            _ => return None,
        };
        m.md.debug_expansion_ram(
            slot,
            address,
            m.config.cd.boot(),
            Some((&m.slot.link.map, m.config.slot)),
            |select, address| {
                (select == crate::x32::decode::MdSelect::CdPort)
                    .then(|| cd.debug_main_ram(&m.config.cd, address))
                    .flatten()
            },
        )
    }

    /// Edit physical Sub PRG RAM at the current cut, bypassing gate-array write protection.
    ///
    /// # Errors
    /// Refuses a provisional cut, invalid range or incompatible in-flight instruction.
    pub fn debug_write_prg_ram(
        &mut self,
        address: usize,
        bytes: &[u8],
    ) -> Result<bool, crate::DebugWriteMemoryError> {
        if self.machine().config.profile != Profile::Exact {
            return Err(crate::DebugWriteMemoryError::Refused);
        }
        crate::mcd::write_prg(
            self,
            address,
            bytes,
            Self::debug_ram_byte,
            Self::debug_cpu_byte,
        )
    }

    /// Read-only view of the 512 KiB Sub-CPU PRG RAM in native big-endian byte order.
    #[must_use]
    pub fn cd_prg_ram(&self) -> &[u8] {
        self.machine().expansion.island.cd_prg_ram()
    }

    /// Side-effect-free read of the lower 128 KiB Main-CPU Word RAM window
    /// (`$200000..$21FFFF`) in native big-endian byte order.
    ///
    /// In 2M mode, returns physical bytes `0..0x20000` regardless of whether
    /// Main or Sub currently holds 2M ownership; in 1M mode, returns the active
    /// 128 KiB Main-CPU bank selected by `RET`.
    #[must_use]
    pub fn cd_main_word_ram_byte(&self, offset: u32) -> Option<u8> {
        self.machine()
            .expansion
            .island
            .cd_main_word_ram_byte(offset)
    }

    /// Native cartridge SRAM, EEPROM or flash save image. Disc boot returns
    /// an empty slice. A mounted PCB uses `x32cd_pcb_battery`.
    #[must_use]
    pub fn export_save(&self) -> &[u8] {
        self.machine().md.export_save().unwrap_or_default()
    }

    /// Import the native cartridge's persistent image at the current cut.
    ///
    /// # Errors
    /// Refuses a length different from that of the native save device.
    pub fn import_save(
        &mut self,
        bytes: &[u8],
    ) -> Result<(), crate::EditError<top_cart::CartError>> {
        self.access(&crate::md::OWNER_KEY).edit(|m| {
            m.md.import_save(bytes)
                .map_err(crate::EditError::Rejected)?;
            Ok(((), true))
        })
    }

    /// Power on from CD with a non-bootable paged PCB. Existing battery bytes
    /// replace the erased prefix up to the configured capacity.
    ///
    /// # Errors
    /// Refuses incompatible firmware, media, or machine options.
    #[allow(clippy::too_many_arguments)] // The existing disc boot inputs plus the mounted board.
    pub fn power_on_32xcd_pcb(
        board: Board,
        options: MdOptions,
        profile: Profile,
        firmware: S32xCdFirmware,
        discs: Vec<CdToc>,
        inserted: Option<u32>,
        instance: NonZeroU64,
        pcb: ram_cart::PcbConfig,
        battery: Box<[u8]>,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_32xcd(
            Power {
                board,
                options,
                profile,
                boot: Boot::Disc,
                cartridge: None,
                pcb: Some((pcb, battery)),
                pro: None,
                tmss: Box::default(),
                irom: &[],
                save: None,
                firmware,
                discs,
                inserted,
            },
            instance,
        )
    }

    /// First MD reference tick at or after the joint machine cut.
    #[must_use]
    pub fn next_md_tick(&self) -> Time {
        Time::md(
            self.machine()
                .config
                .cd
                .timebase()
                .align_up(&MD, self.cut()),
        )
    }

    #[must_use]
    pub fn predict_field(&self) -> Option<FieldInterval> {
        self.machine().md.predict_field_at(self.next_md_tick().edge)
    }

    #[must_use]
    pub fn field_info(&self, index: u64, interval: FieldInterval) -> av::FieldInfo {
        self.machine().md.field_info_at(index, interval)
    }

    /// Deliver the composite, optional unoccluded inputs and audio through the
    /// exclusive MD projection of the retained cut. The second return value
    /// reports the first missing MARS source span.
    ///
    /// A run without steps or an observer takes the MD transparency signal
    /// from the dots themselves, so the VDP can sample them in spans. The other
    /// runs record the palette index of each dot and derive the signal from it.
    pub fn run_32xcd_video<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut crate::Slot<Machine>,
        composite: &mut impl av::FrameSink,
        audio: &mut impl av::AudioSink,
        layers: Option<(&mut dyn av::FrameSink, &mut dyn av::FrameSink)>,
    ) -> (
        RunOutcome<<X::Obs as Observer>::Reason>,
        Option<AdapterObservation>,
    )
    where
        X::Obs: Rewind,
    {
        let spans = !X::STEPPED && !X::OBSERVED;
        self.run_video(exec, target, recovery, (composite, layers), audio, spans)
    }

    fn run_video<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut crate::Slot<Machine>,
        (composite, layers): (
            &mut impl av::FrameSink,
            Option<(&mut dyn av::FrameSink, &mut dyn av::FrameSink)>,
        ),
        audio: &mut impl av::AudioSink,
        spans: bool,
    ) -> (
        RunOutcome<<X::Obs as Observer>::Reason>,
        Option<AdapterObservation>,
    )
    where
        X::Obs: Rewind,
    {
        if exec.stopping() || !S32xCd::admits(self.machine(), exec, exec.table_kind()) {
            return (RunOutcome::InvalidPolicy, None);
        }
        let start = self.next_md_tick().edge;
        self.access(&crate::md::OWNER_KEY).with_auxiliary(|m| {
            m.slot.island.begin_capture(start);
            if spans {
                m.md.begin_mux_output();
            } else {
                m.md.begin_output(crate::MdOutput::default(), true);
            }
        });
        let outcome = self.run_until(exec, target, recovery);
        let hooks = exec.hooks();
        let md = {
            let _audio = hooks.scope(Stage::Mix);
            self.access(&crate::md::OWNER_KEY)
                .with_auxiliary(|m| m.md.publish_output(&outcome, &mut (), audio))
        };
        let _video = hooks.scope(Stage::Video);
        let end = matches!(
            outcome,
            RunOutcome::Reached(_)
                | RunOutcome::Stopped { .. }
                | RunOutcome::DeviceStopped { .. }
                | RunOutcome::UnknownHardware { .. }
                | RunOutcome::MediaFault { .. }
        )
        .then(|| self.next_md_tick().edge);
        let missing = self
            .access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.slot.island.finish_capture(end, md, composite, layers));
        (outcome, missing)
    }

    pub(crate) fn power_on_32xcd(
        power: Power<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_32xcd_with_phases(power, instance, 0, 0)
    }

    #[allow(clippy::too_many_lines)] // Validate one boot plan before composing its islands.
    fn power_on_32xcd_with_phases(
        power: Power<'_>,
        instance: NonZeroU64,
        phase: u64,
        drive_phase: u64,
    ) -> Result<Self, CdLoadError> {
        let Power {
            mut board,
            mut options,
            profile,
            boot,
            cartridge,
            pcb,
            pro,
            tmss,
            irom,
            save,
            firmware,
            discs,
            inserted,
        } = power;
        let pro = pro
            .map(|mount| {
                if mount.fpga == crate::ProFpgaModel::CartFxHur
                    && (profile != Profile::Play || options.strict_video)
                {
                    return Err(MdLoadError::MegaEverDrivePro(
                        crate::ProLoadError::RendererPlayOnly,
                    ));
                }
                if mount.fpga != crate::ProFpgaModel::Ssf
                    && !(mount.fpga == crate::ProFpgaModel::CartFxHur && cartridge.is_some())
                {
                    return Err(MdLoadError::MegaEverDrivePro(
                        crate::ProLoadError::UnsupportedFpga(mount.fpga),
                    ));
                }
                crate::x32::pro::Cart::new(
                    mount,
                    cartridge.as_ref().map(|image| image.bytes().into()),
                    save.unwrap_or_default(),
                    board.pal,
                )
                .map_err(MdLoadError::MegaEverDrivePro)
            })
            .transpose()?;
        let (mut slot, mut image) = match (boot, cartridge) {
            (Boot::Disc, None) if options.cartridge_board.is_none() => {
                board.boot_tmss = false;
                (
                    if pcb.is_some() {
                        CartridgeSlot::PagedRam
                    } else {
                        CartridgeSlot::Empty
                    },
                    Image::from_raw(Box::default()),
                )
            }
            (Boot::Cartridge, Some(image)) if pcb.is_none() && !image.bytes().is_empty() => {
                (CartridgeSlot::Inserted, image)
            }
            _ => return Err(CdLoadError::InvalidProfile),
        };
        if pro.is_some() {
            slot = CartridgeSlot::Pro;
            if boot == Boot::Cartridge {
                image = crate::x32::pro::cartridge_image(&image);
                options = crate::x32::pro::cart_options(options, board.pal);
            }
        }
        mcd::validate_disc_set(&discs, inserted)?;
        let strict = options.strict_video;
        if (profile == Profile::Play && strict)
            || options
                .video_hacks
                .is_some_and(|bits| bits.used(crate::HackId::X32FastCartridgeRom))
        {
            return Err(CdLoadError::InvalidProfile);
        }
        // Older configs and movies can carry the two retired adapter bits.
        options.video_hacks = options.video_hacks.map(|bits| {
            bits.with(crate::HackId::X32PreEnableComm, false)
                .with(crate::HackId::X32ResetEnable, false)
        });
        let (attachment, _) = System::<MdCd>::build_attachment(
            Mode1Config {
                board,
                options,
                bios: firmware.cd,
                toc: CdToc::default(),
                phase,
                drive_phase,
                strict,
                word: crate::WordRamProfile::default(),
            },
            image,
            tmss,
            irom,
            if pro.is_some() { None } else { save },
            (boot, crate::mcd::DiscSet::Cd(discs), inserted),
        )?;
        let CdMachine {
            mut md,
            expansion,
            config,
            ..
        } = attachment;
        let pcb_config = pcb.as_ref().map(|(config, _)| *config);
        if let Some((config, bytes)) = pcb {
            md.mount_pcb_ram_cart(ram_cart::PcbRamCart::new(config, &bytes));
        }
        let pro_config = pro.as_ref().map(|p| p.config.clone());
        if let Some(pro) = pro {
            md.mount_pro(pro);
        }
        md.enable_cd_pwm_mix();
        let service = MainService::CD;
        let play = profile == Profile::Play;
        let adapter_firmware = adapter_manifest(&firmware.adapter);
        let (x, map, overlay) = XIsland::for_cd(&md, slot, firmware.adapter, play);
        let machine = Machine {
            md,
            config: Config {
                initial_video: x.initial_video(),
                cd: config,
                slot,
                pcb: pcb_config,
                pro: pro_config,
                overlay,
                profile,
                strict,
                service,
                adapter_firmware,
            },
            slot: S32xUnit {
                island: x,
                link: XLink::new(map),
                harness: (),
            },
            expansion,
        };
        let continuations = continuation_identity();
        let fingerprint = machine
            .config
            .with_identity(continuations, |id| Ok(fingerprint(id)))
            .expect("hashing the combined identity is infallible");
        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: BEHAVIOUR_EPOCH,
                tables: S32xCd::table(profile.table()).fingerprint(),
                continuations: &continuations,
                host_event_capacity: md::HOST_CAPACITY,
            },
        )
        .map(Self::new)
        .map_err(|e| CdLoadError::Md(MdLoadError::State(e)))
    }
}

impl System<S32xCd> {
    #[must_use]
    pub const fn x32cd_positional_len(&self) -> usize {
        top_state::fixed_size_bound(self.state())
    }

    /// Encode a Positional checkpoint for this combined configuration.
    ///
    /// # Errors
    /// Refuses a provisional cut or a short output.
    pub fn encode_x32cd(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        self.check_state_support()?;
        top_state::encode(self.state(), Form::Positional, out, scratch)
    }

    /// Restore a validated Positional checkpoint.
    ///
    /// # Errors
    /// Refuses an incompatible identity or an invalid machine cut.
    pub fn decode_x32cd(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        self.check_state_support()?;
        self.access(&crate::md::OWNER_KEY).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                Form::Positional,
                input,
                scratch,
                Machine::validate_cut,
            )
        })
    }
}

#[cfg(test)]
#[path = "../../tests/support/x32cd_fixture.rs"]
mod fixture;

#[cfg(test)]
#[path = "../../tests/support/x32cd_differential.rs"]
pub(crate) mod differential;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::MdPass;
    use crate::{CD_BIOS_LEN, CdBiosStatus, CdModel, CdRegion, CdTrack, MemClass, Time};
    use alloc::vec;
    use top_state::Slot;
    use top_time::DomainId;

    pub(super) fn power(boot: Boot, profile: Profile) -> Power<'static> {
        let board = Board::EARLY_NTSC;
        let cd = CdBios::new(
            vec![0; CD_BIOS_LEN].into(),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap();
        let disc = CdToc::new(
            Box::new([CdTrack {
                start: 0,
                index_one: 150,
                data: true,
            }]),
            177,
        )
        .unwrap()
        .with_fingerprint([1; 32]);
        Power {
            board,
            profile,
            boot,
            options: MdOptions::default(),
            firmware: S32xCdFirmware {
                cd,
                adapter: S32xFirmware {
                    overlay: Box::new([0x12; 256]),
                    master: Box::new([0x34; 2048]),
                    slave: Box::new([0x56; 1024]),
                },
            },
            pcb: None,
            pro: None,
            cartridge: (boot == Boot::Cartridge).then(|| Image::from_raw(vec![0; 0x400].into())),
            tmss: Box::default(),
            irom: &[],
            save: None,
            discs: vec![disc],
            inserted: Some(0),
        }
    }

    pub(super) fn build(p: Power<'_>) -> Result<System<S32xCd>, CdLoadError> {
        System::power_on_32xcd(p, NonZeroU64::MIN)
    }

    fn hash(system: &mut System<S32xCd>) -> u64 {
        let (mut scratch, mut cache) = system.hash_tools();
        system.state_hash(&mut scratch, &mut cache).unwrap()
    }

    fn positional(system: &System<S32xCd>) -> Vec<u8> {
        let mut bytes = vec![0; system.x32cd_positional_len()];
        system
            .encode_x32cd(&mut bytes, &mut system.state_scratch())
            .unwrap();
        bytes
    }

    fn assert_refused(
        live: &mut System<S32xCd>,
        slot: &mut Slot<Machine>,
        bytes: &[u8],
        errors: [StateError; 2],
    ) {
        live.machine.sys.blocks_mut(|block| {
            if let Some(byte) = block.get(0) {
                assert!(block.set(0, byte ^ 0xff));
            }
        });
        let before = hash(live);
        let cut = live.cut();
        let debug_epoch = live.debug_epoch;
        assert_eq!(live.load(slot), Err(errors[0]));
        assert_eq!(hash(live), before);
        assert_eq!(live.cut(), cut);
        assert_eq!(live.debug_epoch, debug_epoch);
        assert_eq!(
            live.decode_x32cd(bytes, &mut live.state_scratch()),
            Err(errors[1])
        );
        assert_eq!(hash(live), before);
        assert_eq!(live.cut(), cut);
        assert_eq!(live.debug_epoch, debug_epoch);
    }

    fn with_two_discs(profile: Profile) -> Power<'static> {
        let mut p = power(Boot::Disc, profile);
        p.discs.push(p.discs[0].clone().with_fingerprint([2; 32]));
        p
    }

    #[test]
    fn rejects_inconsistent_slot_media_region_and_profile() {
        for boot in [Boot::Disc, Boot::Cartridge] {
            let mut p = power(boot, Profile::Exact);
            p.boot = if boot == Boot::Disc {
                Boot::Cartridge
            } else {
                Boot::Disc
            };
            assert_eq!(build(p).err(), Some(CdLoadError::InvalidProfile));
            let mut p = power(boot, Profile::Exact);
            p.board.overseas = false;
            assert_eq!(
                build(p).err(),
                Some(CdLoadError::BiosRegionMismatch {
                    board: Some(CdRegion::Japan),
                    bios: CdRegion::Usa
                })
            );
            let mut p = power(boot, Profile::Play);
            p.options.strict_video = true;
            assert_eq!(build(p).err(), Some(CdLoadError::InvalidProfile));
            for profile in [Profile::Play, Profile::Exact] {
                let mut p = power(boot, profile);
                p.options.video_hacks =
                    Some(MdOptions::DEFAULT_HACKS.with(crate::HackId::X32FastCartridgeRom, true));
                assert_eq!(build(p).err(), Some(CdLoadError::InvalidProfile));
            }
            let mut p = power(boot, Profile::Exact);
            p.inserted = Some(1);
            assert_eq!(build(p).err(), Some(CdLoadError::InvalidProfile));
            let mut p = power(boot, Profile::Exact);
            p.discs.push(CdToc::default());
            assert_eq!(build(p).err(), Some(CdLoadError::InvalidProfile));
        }
        let mut p = power(Boot::Cartridge, Profile::Exact);
        p.cartridge = Some(Image::from_raw(Box::default()));
        assert_eq!(build(p).err(), Some(CdLoadError::InvalidProfile));
    }

    #[test]
    fn symbol_overlay_follows_boot_select_and_excludes_the_h_vector_latch() {
        use top_bus::observe::{MdCartByte as Byte, mars, mcd};

        let mut cart = build(power(Boot::Cartridge, Profile::Exact)).unwrap();
        assert!(matches!(
            cart.debug_symbol_byte(0, 4),
            Some(Byte::Program { offset: 4, .. })
        ));
        cart.machine.sys.slot.link.map.aden = true;
        for address in [0, 4, 0x6f, 0x74, 0xff] {
            assert_eq!(
                cart.debug_symbol_byte(0, address),
                Some(Byte::Storage(S32xCd::adapter_store(mars::VECTOR), address))
            );
        }
        for address in 0x70..=0x73 {
            assert_eq!(cart.debug_symbol_byte(0, address), None);
        }

        let mut disc = build(power(Boot::Disc, Profile::Exact)).unwrap();
        disc.machine.sys.slot.link.map.aden = true;
        assert_eq!(
            disc.debug_symbol_byte(0, 4),
            Some(Byte::Storage(mcd::BIOS, 4))
        );
    }

    // Single-source cold adapter levels and CD gate ownership, system.md §§2–3.
    #[test]
    fn cold_pins_follow_the_slot_with_no_disc_inserted() {
        for (boot, slot) in [
            (Boot::Disc, CartridgeSlot::Empty),
            (Boot::Cartridge, CartridgeSlot::Inserted),
        ] {
            let mut p = power(boot, Profile::Exact);
            p.inserted = None;
            let mut system = build(p).unwrap();
            let m = &mut system.machine.sys;
            m.expansion.island.assert_cold(&m.expansion.link);
            m.slot.island.assert_cold(slot);
            assert_eq!(m.config.slot, slot);
            let map = &mut m.slot.link.map;
            assert!(map.released && !map.aden && !map.rv && !map.irq.fm);
            assert_eq!(
                map.read(
                    m.config.overlay.as_slice(),
                    &crate::x32::map::Comm::EMPTY,
                    0x70
                ),
                0x12
            );
            let req = top_bus::CycleReq {
                master: crate::MasterSlot::MasterSh2 as u8,
                addr: 0x2000_4000,
                size: top_bus::Size::Word,
                ..Default::default()
            };
            assert_eq!(
                map.irq.access_with_slot(&req, map.aden, m.config.slot).0 & 0x300,
                if boot == Boot::Disc { 0x100 } else { 0 }
            );
            let port = m.expansion.port(&m.config.cd);
            assert!(port.boot() == boot);
            assert_eq!(
                port.boot().base(),
                if boot == Boot::Disc { 0 } else { 0x40_0000 }
            );
            assert_eq!(system.cut(), Time::md(0));
        }
    }

    #[test]
    fn pro_combined_file_restores_mapper_timer_and_pending_music() {
        use crate::{ProMount, ProMusicPack, ProSdFile, ProTrack, ProVirtualSd};
        use top_bus::{CycleKind, CycleReq, Size};
        let build_pro = |sd| {
            let mut p = power(Boot::Disc, Profile::Play);
            p.pro = Some(ProMount {
                music: Some(
                    ProMusicPack::new(vec![ProTrack {
                        number: 2,
                        samples: vec![[111, -111]; 1000].into(),
                    }])
                    .unwrap(),
                ),
                sd,
                ..ProMount::default()
            });
            build(p).unwrap()
        };
        let sd = ProVirtualSd {
            capacity: 1024,
            rom_path: "/fixture.32x".into(),
            files: vec![ProSdFile {
                path: "/data".into(),
                data: Box::new([1, 2, 3]),
            }],
        };
        let q = |addr, data| CycleReq {
            addr,
            data,
            size: Size::Word,
            kind: CycleKind::Write,
            ..CycleReq::default()
        };
        let mut source = build_pro(Some(sd.clone()));
        let cart = source.machine.sys.md.pro_mut().unwrap();
        cart.time_write(&q(0xa1_30f2, 31));
        assert_eq!(cart.time_read(0xa1_30d6), Some(0));
        cart.write(&q(0x03_f7fa, 0xcd54), 0x03_f7fa, false, 0);
        cart.write(&q(0x03_f7fe, 0x1202), 0x03_f7fe, false, 0);
        cart.write(&q(0x03_f7fe, 0x1300), 0x03_f7fe, false, 0);
        assert_eq!(cart.pcm(0), [0; 2]);

        let mut tools = source.x32cd_file_tools(0).unwrap();
        let mut file = vec![0; tools.size_bound()];
        let length = source.save_x32cd_file(&mut file, &mut tools).unwrap();
        let before = hash(&mut source);
        let mut no_sd = build_pro(None);
        let before_refusal = hash(&mut no_sd);
        let mut no_sd_tools = no_sd.x32cd_file_tools(0).unwrap();
        assert_eq!(
            no_sd
                .load_x32cd_file(&file[..length], &mut no_sd_tools)
                .err(),
            Some(top_state::file::Error::Identity(
                crate::PRO_SD_IDENTITY_FIELD
            )),
        );
        assert_eq!(hash(&mut no_sd), before_refusal);

        let mut restored = build_pro(Some(sd));
        restored
            .load_x32cd_file(&file[..length], &mut tools)
            .unwrap();
        assert_eq!(hash(&mut restored), before);
        let cart = restored.machine.sys.md.pro_mut().unwrap();
        assert_eq!(cart.time_read(0xa1_30d6), Some(1));
        assert_eq!(cart.read(0x03_f7fe, Size::Word), 0xffff);
        cart.vblank(0);
        assert_eq!(cart.pcm(0), [111, -111]);
        assert_eq!(cart.read(0x03_f7fe, Size::Word), 0xffff);
        cart.vblank(10_000_000);
        assert_eq!(cart.pcm(10_000_000), [0; 2]);
        assert_eq!(cart.read(0x03_f7fe, Size::Word), 0);
    }

    fn pro_write_fixture(
        profile: Profile,
        address: u32,
        datum: u16,
        protected: bool,
    ) -> Power<'static> {
        let mut p = power(Boot::Disc, profile);
        p.pro = Some(crate::ProMount {
            write_protected: protected,
            ..crate::ProMount::default()
        });
        let mut bios = vec![0; CD_BIOS_LEN];
        bios[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
        let [hi, mid, lo, end] = address.to_be_bytes();
        let mut code = vec![];
        if address == 0xa0_0000 {
            code.extend([0x33fc, 0x0100, 0x00a1, 0x1100]); // BUSREQ
            code.extend([0x4e71; 16]);
        }
        code.extend([
            0x33fc,
            datum,
            u16::from_be_bytes([hi, mid]),
            u16::from_be_bytes([lo, end]),
            0x60fe,
        ]);
        for (pair, word) in bios[0x200..].chunks_exact_mut(2).zip(code) {
            pair.copy_from_slice(&word.to_be_bytes());
        }
        p.firmware.cd = CdBios::new(
            bios.into_boxed_slice(),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap();
        p
    }

    fn pro_main_write_system(
        profile: Profile,
        address: u32,
        datum: u16,
        protected: bool,
    ) -> System<S32xCd> {
        let mut system = build(pro_write_fixture(profile, address, datum, protected)).unwrap();
        system.machine.sys.slot.link.map.aden = true;
        system
    }

    #[test]
    fn pro_play_rv_returns_invalid_word_and_bytes_to_the_sh() {
        let mut p = pro_write_fixture(Profile::Play, 0xff_0800, 0x5678, false);
        p.firmware.adapter.master[..28].copy_from_slice(&[
            0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, // Reset PC and SP.
            0xd1, 0x03, // Load the cache-through cart address.
            0x60, 0x11, // MOV.W @R1,R0
            0x62, 0x10, // MOV.B @R1,R2
            0x71, 0x01, // ADD #1,R1
            0x63, 0x10, // MOV.B @R1,R3
            0xaf, 0xfe, 0, 9, 0, 0, // BRA to itself, NOP, padding.
            0x22, 0x08, 0, 0,
        ]);
        p.firmware.adapter.slave[..12]
            .copy_from_slice(&[0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, 0xaf, 0xfe, 0, 9]);
        let mut system = build(p).unwrap();
        let map = &mut system.machine.sys.slot.link.map;
        map.aden = true;
        map.rv = true;
        map.released = true;
        let mut slot = system.slot();
        let end = Time::md(2500);
        assert_eq!(
            system.run_until(&mut crate::Play, end, &mut slot),
            RunOutcome::Reached(end)
        );
        let regs = &system.debug_sh_registers()[0].regs;
        assert_eq!([regs.r[0], regs.r[2], regs.r[3]], [u32::MAX; 3]);
    }

    #[test]
    fn pro_overlap_snoops_main_ram_vdp_and_cd_writes() {
        check_pro_overlap(
            Profile::Exact,
            crate::Inspect::trace(crate::Silent, TableKind::Exact),
        );
        check_pro_overlap(Profile::Play, crate::Play);
    }

    fn check_pro_overlap<X: Exec>(profile: Profile, mut exec: X)
    where
        X::Obs: Observer<Reason = core::convert::Infallible> + Rewind,
    {
        use top_bus::Size;
        const OFFSET: u32 = 0x08_0000;
        let read = top_bus::CycleReq {
            size: Size::Word,
            kind: top_bus::CycleKind::Read,
            ..top_bus::CycleReq::default()
        };
        for (addr, datum) in [
            (0xff_0800, 0x5678), // work RAM
            (0xa0_0000, 0x9a9a), // Z80 RAM
            (0xc0_0004, 0x8004), // VDP control
            (0xa1_200e, 0x00cd), // CD gate
        ] {
            let advance = |system: &mut System<S32xCd>, exec: &mut X| {
                let mut slot = system.slot();
                let end = Time::md(6000);
                assert_eq!(
                    system.run_until(exec, end, &mut slot),
                    RunOutcome::Reached(end)
                );
            };
            let mut probe = pro_main_write_system(profile, addr, datum, false);
            advance(&mut probe, &mut exec);
            let (at, written) = probe
                .machine
                .sys
                .md
                .pro()
                .unwrap()
                .last_main_write()
                .unwrap_or_else(|| panic!("Missing {profile:?} Main write to ${addr:06X}"));
            assert_eq!(written, datum, "{profile:?} addr={addr:x}");

            let mut system = pro_main_write_system(profile, addr, datum, false);
            let cart = system.machine.sys.md.pro_mut().unwrap();
            let original = cart.sh_access(&read, OFFSET, at - 1);
            let stored = u32::from(datum);
            assert_ne!(original, stored);
            advance(&mut system, &mut exec);
            let cart = system.machine.sys.md.pro_mut().unwrap();
            assert_eq!(
                cart.read(OFFSET, Size::Word),
                stored,
                "{profile:?} addr={addr:x}"
            );
            assert_eq!(cart.sh_access(&read, OFFSET + 2, at + 1), 0);
            assert_eq!(cart.read(OFFSET + 2, Size::Word), stored);

            if addr == 0xff_0800 {
                let mut protected = pro_main_write_system(profile, addr, datum, true);
                let cart = protected.machine.sys.md.pro_mut().unwrap();
                assert_eq!(cart.sh_access(&read, OFFSET, at - 1), original);
                advance(&mut protected, &mut exec);
                let cart = protected.machine.sys.md.pro().unwrap();
                assert_eq!(cart.read(OFFSET, Size::Word), original);
                assert_eq!(cart.last_main_write(), None);
            }
        }
    }

    #[test]
    #[ignore = "build the authored PRO fixture first"]
    fn pro_authored_mode1_uses_the_same_board_and_keeps_the_tray_attached() {
        extern crate std;
        use crate::{ProMount, ProMusicPack, ProTrack};
        let path = std::env::var_os("TOP_PRO_FIXTURE").expect("path to the authored pro.32x");
        let bytes = std::fs::read(path).unwrap();
        let music = ProMusicPack::new(vec![
            ProTrack {
                number: 2,
                samples: vec![[111, -111]; 1000].into(),
            },
            ProTrack {
                number: 3,
                samples: vec![[222, -222]; 1000].into(),
            },
        ])
        .unwrap();
        let mut power = power(Boot::Cartridge, Profile::Play);
        power.pro = Some(ProMount {
            music: Some(music),
            ..ProMount::default()
        });
        power.cartridge = Some(Image::from_raw(bytes.into()));
        for sh in [
            power.firmware.adapter.master.as_mut_slice(),
            power.firmware.adapter.slave.as_mut_slice(),
        ] {
            sh[..12].copy_from_slice(&[0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, 0xaf, 0xfe, 0x00, 0x09]);
        }
        let mut system = build(power).unwrap();
        let end = Time::md(12_000_000);
        let mut slot = system.slot();
        assert_eq!(
            system.run_until(&mut crate::Play, end, &mut slot),
            RunOutcome::Reached(end)
        );
        assert_eq!(&system.machine.sys.md.work_ram()[0x100..0x104], b"PASS");
        assert_eq!(system.x32cd_media(), (false, Some(0), 1));
        let mut tools = system.x32cd_file_tools(0).unwrap();
        let mut file = vec![0; tools.size_bound()];
        let length = system.save_x32cd_file(&mut file, &mut tools).unwrap();
        system.load_x32cd_file(&file[..length], &mut tools).unwrap();
        assert_eq!(&system.machine.sys.md.work_ram()[0x100..0x104], b"PASS");
    }

    #[test]
    fn blocks_are_unique_with_one_host_and_unseeded_expansion_ram() {
        let system = build(power(Boot::Disc, Profile::Exact)).unwrap();
        let m = &system.machine.sys;
        let mut host = Vec::new();
        m.md.blocks(|b| host.push(b.id()));
        let mut all = Vec::new();
        m.blocks(|b| all.push(b.id()));
        assert!(!host.is_empty() && all.starts_with(&host));
        assert!(all.windows(2).all(|ids| ids[0] < ids[1]));
        let mut x = Vec::new();
        m.slot.island.blocks(|b| {
            if matches!(&b.id().path, b"X32 " | b"XVDP") {
                assert!(b.bytes().iter().all(|&v| v == 0));
                x.push(b.len());
            }
        });
        assert_eq!(x, [262_144, 131_072, 131_072, 512]);
        let mut cd = Vec::new();
        m.expansion.island.blocks(|b| {
            assert_eq!(b.id().path, *b"scd ");
            assert_eq!(b.class() == MemClass::Durable, b.id().key == 5);
            cd.push(b.len());
        });
        assert_eq!(cd, [524_288, 262_144, 16_384, 65_536, 8192]);
    }

    #[test]
    fn exact_rejects_fast_even_at_a_zero_cut() {
        let mut system = build(power(Boot::Disc, Profile::Exact)).unwrap();
        let mut recovery = system.slot();
        assert_eq!(
            system.run_until(&mut crate::Play, Time::md(0), &mut recovery),
            crate::RunOutcome::InvalidPolicy
        );
        assert_eq!(
            system.run_until(&mut crate::Play, Time::md(1), &mut recovery),
            crate::RunOutcome::InvalidPolicy
        );
        assert_eq!(system.cut(), Time::md(0));
    }

    pub(super) fn pending_links_power() -> Power<'static> {
        // Main asserts and releases RES, then polls the CD gate. Both SHs poll COMM
        // independently. Stop with actual physical grants on both links.
        let mut p = power(Boot::Disc, Profile::Exact);
        let mut bios = vec![0; CD_BIOS_LEN];
        bios[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 4, 0]);
        bios[0x400..0x418].copy_from_slice(&[
            0x33, 0xfc, 0, 1, 0, 0xa1, 0x51, 0, // move.w #1,$a15100
            0x33, 0xfc, 0, 3, 0, 0xa1, 0x51, 0, // move.w #3,$a15100
            0x30, 0x39, 0, 0xa1, 0x20, 2, // move.w $a12002,d0
            0x60, 0xf8, // bra.s poll
        ]);
        p.firmware.cd = CdBios::new(
            bios.into(),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap();
        let boot = [
            0, 0, 0, 16, 6, 3, 0xf0, 0, // cold PC, SP
            0, 0, 0, 16, 6, 3, 0xf0, 0, // warm PC, SP
            0xd1, 1, 0x60, 0x11, // load pointer, mov.w @r1,r0
            0xaf, 0xfd, 0, 9, // bra poll, nop
            0x20, 0, 0x40, 0x20,
        ];
        p.firmware.adapter.master[..boot.len()].copy_from_slice(&boot);
        p.firmware.adapter.slave[..boot.len()].copy_from_slice(&boot);
        p
    }

    #[test]
    fn exact_cd_retry_keeps_one_post_until_granted() {
        use top_bus::{Access, CycleReq};
        let mut system = build(pending_links_power()).unwrap();
        let m = &mut system.machine.sys;
        let mut cd = m.expansion.port(&m.config.cd);
        let mut window = crate::mcd::Window::default();
        let mut port = crate::md::CdPort::<false> {
            window: &mut window,
            cd: &mut cd,
        };
        let req = CycleReq {
            addr: 0xa1_2002,
            ..CycleReq::default()
        };
        for _ in 0..2 {
            assert_eq!(port.post(req, req.addr, 0, None), Access::Posted);
        }
        let pending = port.window.post.take().unwrap();
        assert_eq!(pending, (req, req.addr));
        let mut inspect = crate::Inspect::trace(crate::Silent, TableKind::Exact);
        let mut exec = crate::Execution::new(&mut inspect, 1, S32xCd::table(TableKind::Exact));
        port.grant_serial(&m.md, &mut exec, 0, pending);
        assert!(matches!(
            port.post(req, req.addr, 0, None),
            Access::Granted(_)
        ));
        assert!(port.window.post.is_none() && port.window.grant.is_none());
    }

    #[test]
    fn both_links_pending_survive_a_cut() {
        let mut system = build(pending_links_power()).unwrap();
        let mut recovery = system.slot();
        let mut inspect = crate::Inspect::trace(crate::Silent, TableKind::Exact);
        let mut reach = |s: &mut System<S32xCd>, edge| {
            let cut = Time::md(edge);
            assert_eq!(
                s.run_until(&mut inspect, cut, &mut recovery),
                crate::RunOutcome::Reached(cut)
            );
        };
        // Inspect every SH clock from power. The field is a deadlock guard.
        for edge in (0..262 * 10_260).step_by(top_time::SH2_TICKS as usize) {
            reach(&mut system, edge);
            let sys = &system.machine.sys;
            if let (Some(cd), Some(sh)) = (
                sys.expansion.link.main_effect(),
                sys.slot.link.pair_comm_cycle.pending_effect(),
            ) {
                assert!(cd >= edge && sh >= edge);
                let mut saved = system.slot();
                system.save(&mut saved).unwrap();
                let bytes = positional(&system);
                let mut file_tools = system.x32cd_file_tools(0).unwrap();
                let mut file = vec![0; file_tools.size_bound()];
                let len = system.save_x32cd_file(&mut file, &mut file_tools).unwrap();
                for cd in [false, true] {
                    if cd {
                        system.machine.sys.expansion.link.clear_main_grant();
                    } else {
                        system.machine.sys.slot.link.pair_comm_cycle = Transaction::default();
                    }
                    let mut missing_grant = system.slot();
                    system.save(&mut missing_grant).unwrap();
                    let grant_bytes = positional(&system);
                    system.load(&mut saved).unwrap();
                    assert_refused(
                        &mut system,
                        &mut missing_grant,
                        &grant_bytes,
                        [StateError::InvalidScalar; 2],
                    );
                    system.load(&mut saved).unwrap();
                }
                let mut hash = system.hash_tools();
                let end = cd.max(sh) + 1;
                reach(&mut system, end);
                let expected = system.state_hash(&mut hash.0, &mut hash.1).unwrap();
                system.load(&mut saved).unwrap();
                assert_eq!(system.machine.sys.expansion.link.main_effect(), Some(cd));
                assert_eq!(
                    system
                        .machine
                        .sys
                        .slot
                        .link
                        .pair_comm_cycle
                        .pending_effect(),
                    Some(sh)
                );
                reach(&mut system, end);
                assert_eq!(
                    system.state_hash(&mut hash.0, &mut hash.1).unwrap(),
                    expected
                );
                system.decode_x32cd(&bytes, &mut hash.0).unwrap();
                reach(&mut system, end);
                assert_eq!(
                    system.state_hash(&mut hash.0, &mut hash.1).unwrap(),
                    expected
                );
                system
                    .load_x32cd_file(&file[..len], &mut file_tools)
                    .unwrap();
                assert_eq!(system.machine.sys.expansion.link.main_effect(), Some(cd));
                assert_eq!(
                    system
                        .machine
                        .sys
                        .slot
                        .link
                        .pair_comm_cycle
                        .pending_effect(),
                    Some(sh)
                );
                reach(&mut system, end);
                assert_eq!(
                    system.state_hash(&mut hash.0, &mut hash.1).unwrap(),
                    expected
                );
                return;
            }
        }
        panic!("no overlapping CD and SH grants");
    }

    #[test]
    fn cartfx_play_recovers_internally_but_refuses_public_snapshots() {
        let mut p = power(Boot::Cartridge, Profile::Play);
        p.pro = Some(crate::ProMount {
            fpga: crate::ProFpgaModel::CartFxHur,
            ..Default::default()
        });
        let mut system = build(p).unwrap();
        let mut slot = system.slot();
        assert!(system.save(&mut slot).is_err());
        assert!(system.x32cd_file_tools(0).is_err());
        let at = Time::md(210);
        assert_eq!(
            system.run_until(&mut crate::Play, at, &mut slot),
            RunOutcome::Reached(at)
        );
        assert!(system.load(&mut slot).is_err());
    }

    #[test]
    fn play_rejects_serial_link_state_at_an_active_cut() {
        let mut system = build(power(Boot::Disc, Profile::Play)).unwrap();
        let at = Time::md(210);
        assert_eq!(
            system.run_until(&mut crate::Play, at, &mut system.slot()),
            RunOutcome::Reached(at)
        );
        let m = &system.machine.sys;
        let mut s = S32xCd::scalar_seed(m);
        Machine::validate_cut(&s, &m.config, at).unwrap();
        s.md_links[0] = MdLink::X32;
        assert_eq!(
            Machine::validate_cut(&s, &m.config, at),
            Err(StateError::InvalidScalar)
        );
        s.md_links[0] = MdLink::Local;
        s.link.pair_comm_cycle = Transaction::posted(top_bus::CycleReq::default());
        assert_eq!(
            Machine::validate_cut(&s, &m.config, at),
            Err(StateError::InvalidScalar)
        );
    }

    #[test]
    fn play_refuses_debugger_before_mutation_even_at_power() {
        let mut system = build(power(Boot::Disc, Profile::Play)).unwrap();
        let mut recovery = system.slot();
        for edge in [0, 13, 4096] {
            let at = Time::md(edge);
            assert_eq!(
                system.run_until(&mut crate::Play, at, &mut recovery),
                RunOutcome::Reached(at)
            );
            let before = hash(&mut system);
            for kind in [TableKind::Fast, TableKind::Exact, TableKind::Audit] {
                let mut inspect = crate::Inspect::trace(crate::Silent, kind);
                assert_eq!(
                    system.run_until(&mut inspect, at, &mut recovery),
                    RunOutcome::InvalidPolicy
                );
                assert!(!inspect.stopping);
                assert_eq!(
                    system
                        .run_32xcd_video(
                            &mut inspect,
                            Time::md(edge + 1),
                            &mut recovery,
                            &mut (),
                            &mut (),
                            None
                        )
                        .0,
                    RunOutcome::InvalidPolicy
                );
            }
            assert_eq!(system.cut(), at);
            assert_eq!(hash(&mut system), before);
        }
    }

    /// A program that draws tiles of colours 0 and 1 and switches the backdrop
    /// between a transparent and an opaque index inside each line.
    fn backdrop_bars() -> Image {
        let mut code: Vec<u16> = vec![0x41f9, 0x00c0, 4, 0x43f9, 0x00c0, 0];
        for register in [
            0x8004, 0x8144, 0x8230, 0x8407, 0x8578, 0x8700, 0x8c81, 0x8f02, 0x9001,
        ] {
            code.extend([0x30bc, register]);
        }
        for (command, words) in [
            ([0xc000, 0], [0x000e, 0x0eee]),
            ([0xc020, 0], [0x0222, 0x0444]),
        ] {
            code.extend([0x20bc, command[0], command[1]]);
            code.extend([0x22bc, words[0], words[1]]);
        }
        code.extend([0x20bc, 0x4000, 0]);
        code.extend([0x22bc, 0x0011, 0x0101].repeat(8));
        for backdrop in [0x8711, 0x8710] {
            code.extend([0x30bc, backdrop]);
            code.extend([0x4e71; 20]);
        }
        code.push(0x60a6);
        let mut rom = vec![0; 0x400];
        rom[..8].copy_from_slice(&[0, 0xff, 0, 0, 0, 0, 2, 0]);
        for (to, word) in rom[0x200..].chunks_exact_mut(2).zip(code) {
            to.copy_from_slice(&word.to_be_bytes());
        }
        Image::from_raw(rom.into())
    }

    #[test]
    fn spans_deliver_the_dots_and_the_transparency_of_the_palette_track() {
        #[derive(Default, Debug, PartialEq)]
        struct Dots(Vec<(u64, u32)>);
        impl av::FrameSink for Dots {
            fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
                let at = |i: usize| span.start + i as u64 * span.period;
                self.0
                    .extend(codes.iter().enumerate().map(|(i, code)| (at(i), code.0)));
            }
        }
        let run = |spans: bool, cuts: &[u64]| {
            let mut system = build(Power {
                cartridge: Some(backdrop_bars()),
                ..power(Boot::Cartridge, Profile::Play)
            })
            .unwrap();
            let mut slot = system.slot();
            let (mut output, mut md) = (Dots::default(), Dots::default());
            for &cut in cuts {
                let (outcome, _) = system.run_video(
                    &mut crate::Play,
                    Time::md(cut),
                    &mut slot,
                    (&mut output, Some((&mut md, &mut ()))),
                    &mut (),
                    spans,
                );
                assert_eq!(outcome, RunOutcome::Reached(Time::md(cut)));
            }
            (output, md, hash(&mut system))
        };
        let cuts = [13_009, 97_001, 211_843, 400_000];
        let expected = run(false, &cuts);
        let transparent = |code: u32| code & av::PixelCode::MD_TRANSPARENT != 0;
        for (colour, clear) in [(0x222, true), (0x444, false), (0xeee, false)] {
            let mut dots = expected.1.0.iter().filter(|dot| dot.1 & 0xfff == colour);
            assert!(
                dots.any(|dot| transparent(dot.1) == clear),
                "colour {colour:03x}"
            );
        }
        assert_eq!(run(true, &cuts), expected);
        assert_eq!(run(true, &cuts[3..]), expected);
    }

    #[test]
    fn retired_firing_bits_load_and_other_bits_do_not() {
        let system = build(power(Boot::Disc, Profile::Exact)).unwrap();
        let machine = &system.machine.sys;
        let mut s = S32xCd::scalar_seed(machine);
        assert_eq!(s.link.map.boot_fired, 0);
        for bit in 0..32 {
            s.link.map.boot_fired = 1 << bit;
            assert_eq!(
                Machine::validate(&s, machine.config()).is_ok(),
                RETIRED_BOOT_BITS & 1 << bit != 0
            );
        }
    }

    #[test]
    fn cold_slot_restores_memory_and_link_state_in_both_profiles() {
        for boot in [Boot::Disc, Boot::Cartridge] {
            for profile in [Profile::Play, Profile::Exact] {
                let mut system = build(power(boot, profile)).unwrap();
                let mut slot = system.slot();
                system.save(&mut slot).unwrap();
                let bytes = positional(&system);
                let (mut scratch, mut cache) = system.hash_tools();
                let hash = system.state_hash(&mut scratch, &mut cache).unwrap();
                for decode in [false, true] {
                    let m = &mut system.machine.sys;
                    m.slot.link.map.aden = true;
                    m.blocks_mut(|b| {
                        if !b.is_empty() {
                            assert!(b.set(0, b.bytes()[0] ^ 0xff));
                        }
                    });
                    assert_ne!(system.state_hash(&mut scratch, &mut cache).unwrap(), hash);
                    if decode {
                        system.decode_x32cd(&bytes, &mut scratch).unwrap();
                    } else {
                        system.load(&mut slot).unwrap();
                    }
                    assert_eq!(system.state_hash(&mut scratch, &mut cache).unwrap(), hash);
                    assert!(!system.machine.sys.slot.link.map.aden);
                    assert_eq!(system.cut(), Time::md(0));
                }
            }
        }
    }

    #[test]
    fn slot_is_bound_to_profile_firmware_and_ordered_media() {
        let input = || with_two_discs(Profile::Exact);
        let mut system = build(input()).unwrap();
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let bytes = positional(&system);
        for change in 0..7 {
            let mut p = input();
            match change {
                0 => p.profile = Profile::Play,
                1 => p.firmware.adapter.overlay[0] ^= 1,
                2 => p.firmware.adapter.master[0] ^= 1,
                3 => p.firmware.adapter.slave[0] ^= 1,
                4 => {
                    p.firmware.cd = CdBios::new(
                        vec![1; CD_BIOS_LEN].into(),
                        CdRegion::Usa,
                        CdModel::Model1,
                        CdBiosStatus::Candidate,
                    )
                    .unwrap();
                }
                5 => p.discs.reverse(),
                _ => {
                    p.boot = Boot::Cartridge;
                    p.cartridge = Some(Image::from_raw(vec![0; 0x400].into()));
                }
            }
            let positional_error = if change == 0 {
                StateError::Layout
            } else {
                StateError::Identity
            };
            assert_refused(
                &mut build(p).unwrap(),
                &mut slot,
                &bytes,
                [StateError::Identity, positional_error],
            );
        }
    }

    #[test]
    fn both_phases_and_epoch_refuse_without_replacing_live_state() {
        let input = || power(Boot::Disc, Profile::Exact);
        let mut source = build(input()).unwrap();
        let mut slot = source.slot();
        source.save(&mut slot).unwrap();
        let bytes = positional(&source);
        for (clock, drive) in [(1, 0), (0, 1)] {
            let mut live =
                System::power_on_32xcd_with_phases(input(), NonZeroU64::MIN, clock, drive).unwrap();
            assert_refused(&mut live, &mut slot, &bytes, [StateError::Identity; 2]);
        }

        let mut live = build(input()).unwrap();
        let mut old = System::<S32xCd>::new(
            Synced::new(
                source.machine.sys,
                NonZeroU64::MIN,
                &MachineIdentity {
                    fingerprint: live.machine.identity_fingerprint(),
                    behaviour_epoch: BEHAVIOUR_EPOCH - 1,
                    tables: S32xCd::table(TableKind::Exact).fingerprint(),
                    continuations: &continuation_identity(),
                    host_event_capacity: md::HOST_CAPACITY,
                },
            )
            .unwrap(),
        );
        let mut slot = old.slot();
        old.save(&mut slot).unwrap();
        assert_refused(
            &mut live,
            &mut slot,
            &positional(&old),
            [StateError::Layout; 2],
        );
    }

    #[test]
    fn equal_md_projections_preserve_the_fractional_sub_cut() {
        check_fractional_cut(
            Profile::Exact,
            crate::Inspect::trace(crate::Silent, TableKind::Exact),
        );
        check_fractional_cut(Profile::Play, crate::Play);
    }

    fn check_fractional_cut<X: Exec>(profile: Profile, mut inspect: X)
    where
        X::Obs: Observer<Reason = core::convert::Infallible> + Rewind,
    {
        let start = Time {
            domain: DomainId::Cd,
            edge: 4,
        };
        let end = Time::md(13);
        let input = || power(Boot::Disc, profile);
        let mut source = build(input()).unwrap();
        let mut live =
            System::<S32xCd>::power_on_32xcd(input(), NonZeroU64::new(2).unwrap()).unwrap();
        let mut recovery = source.slot();
        assert_eq!(
            source.run_until(&mut inspect, start, &mut recovery),
            crate::RunOutcome::Reached(start)
        );
        let at_start = S32xCd::scalar_seed(&source.machine.sys);
        let mut slot = source.slot();
        source.save(&mut slot).unwrap();
        let bytes = positional(&source);
        let start_hash = hash(&mut source);
        assert_eq!(
            source.run_until(&mut inspect, end, &mut recovery),
            crate::RunOutcome::Reached(end)
        );
        let at_end = S32xCd::scalar_seed(&source.machine.sys);
        let end_hash = hash(&mut source);
        assert_ne!(start_hash, end_hash);
        assert_eq!([at_start.projected, at_end.projected], [13; 2]);
        assert_eq!(
            top_state::scalar_hash(*b"X32 ", *b"X32 ", &at_start.x),
            top_state::scalar_hash(*b"X32 ", *b"X32 ", &at_end.x)
        );
        assert_eq!(
            top_state::scalar_hash(*b"MD  ", *b"MD  ", &at_start.host_cd.md),
            top_state::scalar_hash(*b"MD  ", *b"MD  ", &at_end.host_cd.md)
        );

        assert_eq!(
            source.run_until(&mut inspect, start, &mut recovery),
            crate::RunOutcome::InvalidTarget
        );
        for decode in [false, true] {
            if decode {
                live.decode_x32cd(&bytes, &mut live.state_scratch())
                    .unwrap();
            } else {
                live.load(&mut slot).unwrap();
            }
            assert_eq!(live.cut(), start);
            assert_eq!(hash(&mut live), start_hash);
            let mut recovery = live.slot();
            assert_eq!(
                live.run_until(&mut inspect, end, &mut recovery),
                crate::RunOutcome::Reached(end)
            );
            assert_eq!(hash(&mut live), end_hash);
        }

        // The same MD projection cannot pass validation with the other
        // Sub frontier. Exercise this mismatch in both loaders.
        source.machine.set_cut(start);
        let mut wrong_cut = source.slot();
        source.save(&mut wrong_cut).unwrap();
        assert_refused(
            &mut live,
            &mut wrong_cut,
            &positional(&source),
            [StateError::InvalidScalar; 2],
        );
    }

    #[test]
    fn disc_selection_round_trips_as_state() {
        let mut second = with_two_discs(Profile::Exact);
        second.inserted = Some(1);
        let mut source = build(second).unwrap();
        let mut slot = source.slot();
        source.save(&mut slot).unwrap();
        let bytes = positional(&source);
        let expected = hash(&mut source);
        for inserted in [None, Some(0)] {
            let mut p = with_two_discs(Profile::Exact);
            p.inserted = inserted;
            let mut live =
                System::<S32xCd>::power_on_32xcd(p, NonZeroU64::new(2).unwrap()).unwrap();
            assert_ne!(hash(&mut live), expected);
            if inserted.is_some() {
                live.decode_x32cd(&bytes, &mut live.state_scratch())
                    .unwrap();
            } else {
                live.load(&mut slot).unwrap();
            }
            assert_eq!(hash(&mut live), expected);
        }
    }
}
