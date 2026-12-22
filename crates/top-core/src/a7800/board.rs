// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 board: memory map, `INPTCTRL`, BIOS behaviour, cartridge
//! signature and Atari 2600 mode.
//!
//! # Used in
//!
//! Atari 7800 `ProSystem`, NTSC and PAL consoles, in 7800 and 2600 mode.
//! SALLY execution and halting, the MARIA display engine, cartridge mappers,
//! sound chips and controllers have their own specifications.
//!
//! # Overview
//!
//! SALLY (a 6502C), MARIA, the TIA, a 6532 RIOT, two 2 KiB static RAMs and
//! the cartridge port share a 16-bit address bus (period document \[1]\[9]).
//! MARIA decodes the chip selects and generates the CPU clock. One
//! write-only control latch, `INPTCTRL`, chooses between the BIOS and the
//! cartridge, turns MARIA on, picks the video source and locks itself. It is
//! how one board is both a 7800 and a 2600.
//!
//! Each statement ends with a **confidence** (high, medium, low) and an
//! **evidence grade**:
//!
//! - *consensus*: independent sources agree. A7800 and MAME share their
//!   lineage and count once, as do `ProSystem` and js7800;
//! - *single-source (X)*: only X says it, or only X models it;
//! - *period document*: Atari documentation or a transcription of it;
//! - *measurement*: a hardware measurement reported by a source;
//! - *BIOS-observed*: the real BIOS, run as a black box under MAME on
//!   2026-12-21 with only its bus activity logged \[14]. It shows what the
//!   BIOS asks of a board. MAME does not model slow cycles, so durations are
//!   approximate and nothing here is a hardware measurement.
//!
//! Where sources disagree the text says so and names the value chosen for the
//! implemented profile: A7800 \[2], except where A7800 takes no position or
//! does not model the feature at all.
//!
//! ## Clocks
//!
//! The times below are in periods of the master crystal. The scheduler grid
//! is decided by the family ADR, not here.
//!
//! ```text
//! Clock                    NTSC (Hz)     PAL (Hz)      Master periods
//! Master                   14,318,180    14,187,576     1
//! TIA colour clock          3,579,545     3,546,894     4
//! CPU cycle, fast           1,789,772     1,773,447     8
//! CPU cycle, slow           1,193,182     1,182,298    12
//! ```
//!
//! The CPU rates are high confidence, consensus \[1]\[2]\[6]. The PAL master
//! value is derived from A7800's PAL CPU rate (medium, single-source).
//!
//! # Register / port map
//!
//! ## CPU address map, 7800 mode (MARIA enabled)
//!
//! ```text
//! Address                        Selects                              Cycle
//! $0000-$001F                    TIA, and INPTCTRL while unlocked     slow
//! $0020-$003F                    MARIA                                fast
//! $0040-$00FF                    RAM, same cells as $2040-$20FF       fast
//! $0100-$011F $0200-$021F        TIA mirrors                          slow
//! $0300-$031F
//! $0120-$013F $0220-$023F        MARIA mirrors                        fast
//! $0320-$033F
//! $0140-$01FF                    RAM, same cells as $2140-$21FF       fast
//! $0280-$02FF $0380-$03FF        RIOT ports and timer                 slow
//! $0480-$04FF $0580-$05FF        RIOT RAM, 128 bytes                  slow
//! $1800-$1FFF                    RAM, first 2 KiB chip                fast
//! $2000-$27FF                    RAM, second 2 KiB chip               fast
//! $0240-$027F $0340-$037F        nothing internal; offered to the     fast
//! $0400-$047F $0500-$057F        cartridge and expansion
//! $0600-$17FF $2800-$3FFF
//! $4000-$BFFF                    cartridge                            fast
//! $C000-$FFFF                    BIOS or cartridge (reads),           fast
//!                                cartridge (writes)
//! ```
//!
//! The internal selects are high confidence, consensus \[1]\[2]\[3]\[6]\[8]
//! (`drivers/a7800.cpp:503-521`, `a7800.cpp:333-347`,
//! `rtl/Maria/control.sv:68-103`). The disputed rows are quirks 2, 3 and 12.
//!
//! ## `INPTCTRL` (write only, conventionally `$0001`)
//!
//! ```text
//! Bit  Name         0 (power-on)                  1
//! 0    lock         latch accepts writes          latch frozen until power off
//! 1    MARIA        MARIA off, 2600 decode        MARIA on, 7800 decode, NMI
//! 2    BIOS off     BIOS overlays its window      cartridge everywhere
//! 3    TIA video    MARIA drives the picture      TIA drives the picture
//! 7-4  none         ignored                       ignored
//!
//! Value  Written by (BIOS-observed)                                   Meaning
//! $02    both BIOSes, first write                                     BIOS, MARIA
//! $16    both BIOSes; state handed to a 7800 game                     cart, MARIA
//! $17    the games tried                                              $16 + lock
//! $FD    both BIOSes, rejecting a cartridge                           2600 mode
//! $13    PAL BIOS with no cartridge                                   built-in game
//! ```
//!
//! All four bits change together at the write and take effect immediately and
//! independently (high, consensus \[1]\[2]\[6]\[8]). Power-on value is 0 and
//! only a power cycle clears the lock (high, consensus \[1]\[2]\[6]).
//! Bits 7-4 have no effect (medium, consensus \[1]\[6]).
//!
//! # Behaviour and quirks
//!
//! ## Decode and bus
//!
//! 1. **RAM aliases.** `$0040-$00FF` and `$0140-$01FF` are the same cells as
//!    `$2040-$20FF` and `$2140-$21FF`, in both directions, so zero page and
//!    stack live in the second RAM chip. `$0000-$003F` and `$0100-$013F` are
//!    not RAM. High, consensus \[1]\[2]\[4]\[5]\[6]
//!    (`drivers/a7800.cpp:506-507`, `core/Memory.c:165-172`).
//! 2. **`$2800` is not a mirror** in the profile. Sources disagree: the
//!    Software Guide and Boris describe `$2000-$27FF` repeating above
//!    `$27FF`, and js7800 mirrors `$2800-$2FFF` \[1]\[5]\[8]; A7800 reports
//!    that hardware tests show only page `$2700` at `$2800`, on some
//!    revisions and unreliably, and the FPGA core gives the range to the
//!    cartridge (`drivers/a7800.cpp:512-517`, `rtl/Maria/control.sv:83-84`).
//!    Profile: not decoded internally. Medium, single-source (A7800). See
//!    [U-1821].
//! 3. **BIOS overlay.** While bit 2 is 0 the BIOS answers reads in its window
//!    ahead of the cartridge; writes there still reach the cartridge. The
//!    profile window is `$C000-$FFFF`. The NTSC 4 KiB ROM sits at
//!    `$F000-$FFFF` and `$C000-$EFFF` reads `$FF`. The PAL 16 KiB ROM fills
//!    the window (`drivers/a7800.cpp:491-497,518-520,1364-1412`). Guides and
//!    the FPGA core describe a select covering `$8000-$FFFF`
//!    \[1]\[6]\[8] (`rtl/top.sv:326`). Neither BIOS was seen to read
//!    `$8000-$BFFF` of its own ROM during start-up. Medium, single-source
//!    (A7800). See [U-1820].
//! 4. **Priority.** RAM, TIA, RIOT and MARIA selects win over everything
//!    else. The BIOS comes next, for reads only. The cartridge and expansion
//!    get every other cycle, with its address and `R/W` lines (high, consensus
//!    \[2]\[6]; `rtl/Maria/control.sv:68-103`, `rtl/top.sv:325`).
//! 5. **Slow cycles.** A CPU cycle that addresses the TIA or the RIOT, through
//!    any mirror, lasts 12 master periods; every other cycle lasts 8. The
//!    select is by address, so reads, writes and dummy accesses count alike.
//!    High for TIA `$00-$1F` and RIOT, consensus \[1]\[5]\[6]
//!    (`rtl/Maria/control.sv:64`, `Memory.js:143-148`). js7800 does not count
//!    the `$0380` and `$0580` RIOT mirrors; the FPGA core does, and the
//!    profile follows it (medium, single-source (FPGA)). A7800 uses a
//!    fixed CPU clock and approximates the TIA penalty only when a light
//!    gun is attached (`drivers/a7800.cpp:240–260,407–425,1200–1208`).
//!    See the Atari 7800 clock section in `top-6502` (#569) for the phase
//!    of the transfer and transitions between rates.
//! 6. **Open bus.** A read that no chip drives returns the byte last on the
//!    data bus: unassigned ranges, unpopulated cartridge space and the lines
//!    a chip does not drive, so TIA reads supply at most D7-D6 (medium,
//!    consensus \[5]\[6]; `rtl/top.sv:344-361`, `Memory.js:128-131,308-311`).
//!    A7800 returns fixed placeholders that it marks as unknown
//!    (`video/maria.cpp:461-472`), so it takes no position here. MARIA register
//!    reads are the exception and belong to the MARIA specification
//!    (`top-maria`): `MSTAT` is vertical blank in D7 over zeros and every other
//!    register reads `$00` (single-source (A7800), its U-1804). The FPGA core
//!    leaves those bits undriven instead (`rtl/Maria/control.sv:158-167`). See
//!    [U-1822].
//! 7. **MARIA's view.** MARIA reads DMA data through the same map as the CPU:
//!    RAM and its aliases, BIOS and cartridge. A7800 returns 0 for DMA reads
//!    below `$0020`; the profile does the same. The FPGA core deselects TIA,
//!    RIOT and MARIA during DMA, so those addresses read open bus there. Low,
//!    single-source (A7800) (`video/maria.cpp:58-59`,
//!    `rtl/Maria/control.sv:72-94`). The cartridge connector carries `HALT`,
//!    so a cartridge can tell MARIA's reads from SALLY's (high, period
//!    document \[9]): the cartridge read interface must carry the bus master.
//!    See [U-1825].
//!
//! ## `INPTCTRL`
//!
//! 8. **Write window.** While unlocked, a write anywhere in `$0000-$001F` or
//!    its mirrors sets the latch from data bits 3-0, not only a write to
//!    `$0001`. Both BIOSes rely on it: they reject a cartridge with one write
//!    of `$FD` to `$0008`. High, consensus \[1]\[2]\[3]\[6], BIOS-observed
//!    (`drivers/a7800.cpp:427-441`, `a7800.cpp:267-281`,
//!    `rtl/top.sv:1273-1280`). js7800 limits the window to `$00-$0F` and
//!    `ProSystem` to `$01` (`Memory.js:399`, `core/Memory.c:95-100`); the
//!    profile does not follow them. While MARIA is off and the latch is
//!    unlocked, the FPGA core lets every TIA select of the 2600 decode write
//!    the latch; the profile keeps the `$001F` window and its mirrors.
//! 9. **After the lock** the same addresses are ordinary TIA writes and the
//!    latch ignores them (high, consensus \[1]\[2]\[6]).
//! 10. **TIA writes in 7800 mode.** A write in the window reaches the latch
//!     while unlocked. In the profile the TIA audio registers accept writes
//!     only once the latch holds lock and MARIA (bits 0 and 1 both set);
//!     `VBLANK` (`$01`, which also grounds the paddle capacitors) always
//!     does (low, single-source (A7800), `drivers/a7800.cpp:443-454`). MAME,
//!     `ProSystem`, js7800 and the FPGA core forward writes without that gate.
//!     The gate applies to 7800 mode only: it must not block the TIA after
//!     the `$FD` lock. The profile also gives TIA `WSYNC` no stall in 7800
//!     mode (low, a project choice). See [U-1823].
//! 11. **`HALT` gate.** MARIA cannot halt SALLY until the latch has been
//!     written twice since power-on, whatever the data. No emulator read
//!     here models it; a correct BIOS writes many times before MARIA DMA is
//!     on. Medium, consensus \[1]\[6]\[8] (`rtl/top.sv:301,1279-1280`). The
//!     profile adds no CPU clock stall when MARIA is first enabled, which the
//!     FPGA core has (low, a project choice). See [U-1825].
//! 12. **MARIA enable also gates the map.** With bit 1 clear the board
//!     decodes like a 2600 (quirk 24): base RAM, its aliases and MARIA's
//!     registers are absent. Set, the map above applies (medium for the RAM,
//!     consensus \[1]\[6]). MARIA also raises no NMI and the CPU runs slow
//!     (medium, single-source (FPGA);
//!     `rtl/Maria/control.sv:64,97-102`, `rtl/Maria/maria.sv:146-149`).
//!     A7800 keeps one map and does not implement 2600 mode.
//! 13. **MARIA timing while disabled.** In the profile MARIA's line and frame
//!     counters run from power-on whether or not bit 1 is set, and `MSTAT`
//!     D7 follows vertical blank (medium, single-source per model family
//!     \[2]\[4]\[5]; `video/maria.cpp:111,388-397`). The FPGA core instead
//!     holds MARIA's video timing in reset while MARIA is disabled
//!     (`rtl/Maria/maria.sv:329-333`). The NTSC BIOS enables MARIA about 15
//!     cycles after reset, so the difference hardly shows at cold boot. See
//!     [U-1824].
//!
//! ## BIOS as a black box
//!
//! The NTSC BIOS is 4 KiB, SHA-1 `d9d134bb6b36907c615a594cc7688f7bfcef5b43`.
//! The PAL BIOS is 16 KiB, SHA-1 `5a140136a16d1d83e4ff32a19409ca376a8df874`.
//! They are user-supplied firmware: nothing is emulated in their place and
//! their code is not described here. A test may assert what follows with the
//! real image. Quirks 14-19 are BIOS-observed: high confidence for what the
//! BIOS does on a board modelled like MAME's, low for elapsed time.
//!
//! 14. **NTSC start.** Writes `$02` within about 15 cycles; fills and tests
//!     `$1800-$27FF` until about 0.24 s; clears the TIA window with zeros
//!     (which also writes the latch) and writes `$02` again; at about 0.25 s
//!     maps the cartridge (`$16`) from code running in RAM, reads the vectors
//!     and page `$FD00-$FFFF`, and returns to `$02`.
//! 15. **Cartridge footer.** Both BIOSes reject to 2600 mode, before any
//!     signature work, a cartridge that breaks one of:
//!     - `$FFF8` has high nibble `$F` and bit 0 set;
//!     - `$FFF9` has low nibble `$3` or `$7`;
//!     - `$FFF9` high nibble, the first 4 KiB page covered by the signature,
//!       is 4 or more;
//!     - the reset vector is not below that page.
//!
//!     NMI and IRQ vectors are not checked. No cartridge with a valid footer
//!     was rejected for mirrored or identical pages.
//! 16. **NTSC signature.** A cartridge that passes the footer plays the logo
//!     animation while the signature is transformed (hashing starts near
//!     2.0 s for a genuine signature; the duration depends on the signature
//!     value), then hashes the covered pages in steps of about 0.18 s per
//!     4 KiB. A genuine 16 KiB game is handed over at about 2.6-2.7 s. With a
//!     flipped signature bit or an altered covered byte it locks 2600 mode at
//!     about that time instead.
//! 17. **State at an NTSC 7800 hand-off.** `INPTCTRL` = `$16`, **not locked**;
//!     control reaches the cartridge reset vector from RAM. X = `$16`, SP =
//!     `$16`, P = `$3D` (interrupts off, **decimal mode on**); A and Y vary
//!     with the cartridge. MARIA `CTRL` = `$60` (DMA off), display list list
//!     pointer `$1F84`, palettes hold logo leftovers. RAM is not cleared and
//!     the RIOT has not been written. Games lock the latch themselves.
//! 18. **PAL.** First write `$02`. At about 4 ms maps the cartridge (`$16`)
//!     from code in RAM to decide between 7800 and 2600, by the footer rules
//!     of quirk 15 and with **no signature check**. A rejected cartridge is
//!     locked into 2600 mode at about 6 ms. An accepted one waits about three
//!     frames on `MSTAT` and is handed over at about 61 ms with `INPTCTRL` =
//!     `$16`, not locked: A = `$60`, X = `$16`, Y = `$FF`, SP = `$16`, P =
//!     `$3D`, `CTRL` = `$60`, pointer `$2707`, palettes zero, RAM mostly zero.
//! 19. **No cartridge.** An all-`$FF` cartridge image stood in for an empty
//!     slot. The PAL BIOS writes `$13` at about 5 ms and runs its built-in
//!     game (Asteroids) from its own ROM. The NTSC BIOS has no game and locks
//!     2600 mode. Medium: a truly empty slot reads open bus, not `$FF`. See
//!     [U-1827].
//!
//! ## 2600 mode
//!
//! 20. **Entry.** Every rejected cartridge gets the same lock: a short routine
//!     in RIOT RAM writes `$FD` to `$0008` and jumps through `$FFFC`. At the
//!     lock A = `$FD`, X = `$FF`, SP = `$FF`, P = `$B5`; Y varies with the
//!     path. BIOS-observed, high. The routine and other bytes it leaves in
//!     RIOT RAM are visible to the game, because `$0480-$04FF` here is the
//!     2600's `$0080-$00FF`; they come from running the BIOS, never from a
//!     table.
//! 21. **Hand-off interval.** The hardware has no frame: the lock changes the
//!     routing at the bus write and resets neither the TIA, the RIOT nor the
//!     CPU. At the exclusive cut one reference tick after the strobe,
//!     close a short, unaligned interval. The bounded VSYNC detector starts
//!     with the current pin level, unarmed and with zero wraps. Its first
//!     qualified fall or 675th real wrap ends the next interval. This is
//!     the deterministic publication convention in ADR-0038. See [U-1824].
//!
//! 22. **Picture and sound.** With bit 3 set the TIA drives the picture and
//!     MARIA none (high, consensus \[1]\[6]). The TIA has been clocked since
//!     power-on, so its beam position at the lock is whatever it reached.
//! 23. **Clock.** Every CPU cycle is slow, 12 master periods or three colour
//!     clocks, as on a 2600 (high, consensus \[1]\[6]\[9]).
//! 24. **Decode.** The effective bus is A12-A0 and matches the 2600 board in
//!     [`crate::a2600`]: A12 high is the cartridge; A12 and A7 low is the TIA;
//!     A12 low and A7 high is the RIOT, A9 choosing registers or RAM. A13-A15
//!     do not decode (high, consensus \[6]\[15];
//!     `rtl/Maria/control.sv:97-102`). The cartridge's A12 is gated by bit 2,
//!     so it cannot be selected while the BIOS is mapped (low, single-source
//!     (FPGA), `rtl/top.sv:1019-1021`).
//! 25. **Console controls.** The pause button is a momentary switch on
//!     `SWCHB` bit 3, where a 2600 has its colour switch (medium,
//!     single-source (Stella), `Switches.cxx:58-72,214-221`). Bit 3 of
//!     `INPTCTRL` also turns off the two-button joystick mode (medium, period
//!     document \[1]).
//! 26. **Revisions.** No rule for differences between console revisions in
//!     2600 mode is established by the sources read here. The profile behaves
//!     as quirks 20-25 on every revision (low, a project choice). See [U-1826].
//!
//! ## Cartridge signature (NTSC)
//!
//! This is what a signer for project-authored test cartridges needs. It was
//! checked by verifying two retail NTSC games with an independent script
//! written from these words. High, BIOS-observed and consensus \[10]\[11]\[12].
//!
//! - **Footer.** `$FFF8` = `$FF`. `$FFF9` = (first covered page's high nibble)
//!   and low nibble `$3` or `$7` (3 also turns off the rainbow logo, per
//!   \[10]). `$FFFA-$FFFF` are the vectors, reset inside the covered range.
//! - **Signature** `S`: the 120 bytes `$FF80-$FFF7` read as one big-endian
//!   integer, `$FF80` most significant.
//! - **Public values**: a 960-bit modulus `n` and a 264-byte substitution
//!   table `T`. Both are vendor data and **must not enter the repository**.
//!   A tool reads them at run time from a user-supplied NTSC BIOS with the
//!   SHA-1 above, where `T` is the 264 bytes at CPU `$F52E` and `n` the 120
//!   bytes at `$FED5` (big-endian), or takes throwaway values for tests.
//! - **Verify**: `D = S^2 mod n` as 120 big-endian bytes; then `D[0] &= $07`
//!   and `D[4] = 0`. The signature is good when `D` equals `H`.
//!
//! `H` is computed over pages `first..=$FE`, where `first` is
//! `$FFF9 & $F0` taken as a page number, plus page `$FF`:
//!
//! 1. Working buffer `W` (256 bytes) starts as page `$FF`, with
//!    `W[$80..=$F7]` set to 0 and `W[$F8]` set to `$FF` whatever `$FFF8`
//!    holds. State: accumulator `a = 0`, carry `c = 1`.
//! 2. A *page step* over page `p` with table offset `o` runs `i` from 0 to
//!    255: `t = a + W[i] + c`, `c = t >> 8`; `t = (t & $FF) + mem[p:i] + c`,
//!    `c = t >> 8`; `a = T[o + (t & $FF)]`; `W[i] = a`.
//! 3. First pass: page steps with `o = 0` over `first` up to `$FE`, setting
//!    `c = 0` after each page.
//! 4. Set `c = 1`. Twice, rotate the whole of `W` left by one bit through the
//!    carry, from `i = 0` to 255: `t = (W[i] << 1) | c`, `W[i] = t & $FF`,
//!    `c = t >> 8`. The carry is kept between the two rotations and into the
//!    next step.
//! 5. Second pass: page steps with `o = 8` over `$FE` down to `first`,
//!    setting `c = 1` after each page. `a` is never reset in either pass.
//! 6. `H[i] = W[i] ^ W[i + $50] ^ W[i + $88]` for `i` in `0..120`; then
//!    `H[0] &= $07` and `H[4] = 0`.
//!
//! **Signing** needs the factors `p` and `q` of `n`, read from outside the
//! repository (environment variable or local firmware pool). Never commit,
//! print or embed them. Take `H` and try values of byte 4 from 0 to 255 until
//! the result is a square modulo both `p` and `q`; take a square root modulo
//! each, combine them with the Chinese remainder theorem, store the root as
//! `S`, and confirm with the verification above.
//!
//! **A deliberately invalid signature** keeps a valid footer and flips any
//! byte of `S` or of the covered data: the NTSC BIOS does all the work and
//! then locks 2600 mode. An invalid footer is rejected at once instead. The
//! PAL BIOS ignores the signature, so it cannot reject either case. Bytes
//! below `first` and the real value of `$FFF8` are not covered.
//!
//! ## Side expansion port
//!
//! 27. This 18-pin connector is separate from the cartridge slot: it was
//!     populated on early NTSC consoles only and no module for it was
//!     released. It carries video, sync, audio, clock and control signals
//!     rather than the address and data buses (medium, single-source
//!     \[13]). The profile leaves it unconnected; expansion modules such as
//!     the XM plug into the **cartridge** slot. See [U-1826].
//!
//! # Known unknowns
//!
//! - [U-1820] — Extent of the BIOS window and what `$C000-$EFFF` reads on NTSC.
//! - [U-1821] — What answers in the internally unassigned ranges and at `$2800`.
//! - [U-1822] — Undriven data bits and unpopulated reads.
//! - [U-1823] — TIA writes and `WSYNC` in 7800 mode.
//! - [U-1824] — MARIA timing while disabled and the frame cut at the 2600 lock.
//! - [U-1825] — `HALT` gate corner cases, MARIA's view of I/O and clock stall
//!   at MARIA enable.
//! - [U-1826] — 2600 mode across console revisions, and the side port.
//! - [U-1827] — BIOS timing, hand-off state and rejection rules on hardware.
//!
//! [U-1820]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1820-a7800-bios-window.md
//! [U-1821]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1821-a7800-unassigned-addresses.md
//! [U-1822]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1822-a7800-open-bus.md
//! [U-1823]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1823-a7800-tia-window-writes.md
//! [U-1824]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1824-a7800-maria-off-and-frame-cut.md
//! [U-1825]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1825-a7800-halt-gate-and-dma-view.md
//! [U-1826]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1826-a7800-revisions-and-side-port.md
//! [U-1827]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1827-a7800-bios-on-hardware.md
//!
//! # References
//!
//! Source `file:line` paths are relative to the directory named in each entry.
//!
//! 1. Atari, [7800 Software Guide](https://7800.8bitdev.org/index.php/7800_Software_Guide),
//!    community transcription, read 2026-12-21 (period document).
//! 2. [A7800 at 4dbf85ea90](https://github.com/7800-devtools/a7800/tree/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2),
//!    `src/mame/`: `drivers/a7800.cpp`, `video/maria.cpp`.
//! 3. [MAME at 492ba87b59](https://github.com/mamedev/mame/tree/492ba87b59b1c76884736f05c209c36cf4d59270),
//!    `src/mame/atari/a7800.cpp`.
//! 4. [prosystem-libretro at 8a88014287](https://github.com/libretro/prosystem-libretro/tree/8a88014287c7a01cd568067e5a557d0a2b2a051f):
//!    `core/Memory.c`, `core/ProSystem.c`, `core/Bios.c`.
//! 5. [js7800 at 2c1b91468a](https://github.com/raz0red/js7800/tree/2c1b91468a63dc56b6a2350c5dd3e585ed10dffe),
//!    `src/js/prosystem/`: `Memory.js`, `ProSystem.js`.
//! 6. [Atari7800 `MiSTer` FPGA core at 7bd1fde6a0](https://github.com/MiSTer-devel/Atari7800_MiSTer/tree/7bd1fde6a0c17afcbff4c6a22536432bd16d7a29):
//!    `rtl/top.sv`, `rtl/Maria/`.
//! 7. [Stella at 56a6dda7ee](https://github.com/stella-emu/stella/tree/56a6dda7eea057c8432fee68f78f828b50a6197b),
//!    `src/emucore/Switches.cxx`.
//! 8. Dan Boris, [7800 memory map](http://www.atarihq.com/danb/files/78map.txt)
//!    and [control register](https://sites.google.com/site/atari7800wiki/control-register).
//! 9. [Atari 7800 technical notes](https://www.atariage.com/7800/archives/tech_doc.txt).
//! 10. 7800 developer wiki,
//!     [ROM footer](https://sites.google.com/site/atari7800wiki/rom-footer).
//! 11. [7800basic public signer at e7c18d2ecd](https://github.com/7800-devtools/7800basic/blob/e7c18d2ecdc6c208974048299597e8be2c7dd3ff/7800sign.c),
//!     lines 457-623 and 738-757. That file embeds vendor key material:
//!     nothing is copied from it and an implementer does not need it.
//! 12. Jim Pragit, [7800 encryption](https://www.atariage.com/7800/archives/encryption.html).
//! 13. `AllPinouts`,
//!     [Atari 7800 expansion](https://allpinouts.org/pinouts/connectors/cartridges_expansions/atari-7800-expansion).
//! 14. Project black-box runs, 2026-12-21: a distribution build of MAME 0.289
//!     (not the commit of \[3]) run headless with the two BIOS images above; retail NTSC Centipede (SHA-1
//!     `c8377ad7fb6afec5c88c14a23a68e2ecebba4e5a`) and Asteroids
//!     (`d96ec4e043fcdacab367d8a69d29904b3b2896f1`), PAL Centipede
//!     (`323f9fc4fde9aa6fcbaac8ae300aaa06bafa745a`), and copies of them with
//!     bytes altered.
//! 15. ADR-0020, *Amendment to ADR-0005 §2.1*,
//!     `docs/adr/0020-atari-2600-family.md:176-202`, and the 2600 board header
//!     `crates/top-core/src/a2600/mod.rs`.

use alloc::boxed::Box;

use sha1::{Digest, Sha1};
use top_bus::av::VideoStandard;
use top_riot::Riot;
use top_state::Pod;
use top_tia::{Revision, TriggerInputs, audio::Audio};
use top_time::A7800TimingProfile;

use super::{BiosRole, PowerOnError, cart::Slot, decode::Control, ports::Ports};

pub(super) struct Bios(Box<[u8]>);

impl Bios {
    pub(super) fn resolve(
        region: A7800TimingProfile,
        candidates: &[&[u8]],
    ) -> Result<Self, PowerOnError> {
        let role = BiosRole::for_region(region);
        let mut matching = candidates
            .iter()
            .copied()
            .filter(|bytes| bytes.len() == role.len() && Sha1::digest(bytes)[..] == role.sha1());
        let Some(bytes) = matching.next() else {
            return Err(if candidates.is_empty() {
                PowerOnError::BiosMissing(role)
            } else {
                PowerOnError::BiosWrong(role)
            });
        };
        if matching.next().is_some() {
            return Err(PowerOnError::BiosAmbiguous(role));
        }
        Ok(Self(Box::from(bytes)))
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub(super) fn read(&self, address: u16) -> u8 {
        let start = 0x1_0000 - self.0.len();
        usize::from(address)
            .checked_sub(start)
            .and_then(|offset| self.0.get(offset).copied())
            .unwrap_or(0xff)
    }

    #[cfg(any(test, feature = "native-bench"))]
    pub(super) fn synthetic(bytes: &[u8]) -> Self {
        Self(Box::from(bytes))
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Tia {
    #[id(1)]
    pub(super) video: top_tia::Tia,
    #[id(2)]
    pub(super) audio: Audio,
    #[id(3)]
    pub(super) pending: Option<[u8; 2]>,
    #[id(4)]
    pub(super) trigger: TriggerInputs,
}

impl Tia {
    pub(super) const COLD: Self = Self {
        video: top_tia::Tia::COLD,
        audio: Audio::COLD,
        pending: None,
        trigger: {
            let mut trigger = TriggerInputs::COLD;
            trigger.vblank(0);
            trigger
        },
    };

    pub(super) fn next_boundary(self, at: u64) -> Option<top_tia::FieldBoundary> {
        let mut timing = self.video.timing;
        let write = self.pending.map(|[register, value]| (register, value));
        timing.end_clock(at, write)
    }

    pub(super) fn clock(&mut self, at: u64) -> top_bus::av::PixelCode {
        let write = self
            .pending
            .take()
            .map(|[register, value]| (register, value));
        if at != 0 {
            self.video.timing.end_clock(at, write);
        }
        if let Some((1, value)) = write {
            self.trigger.vblank(value);
        }
        self.audio.clock(write);
        self.video.start_clock(write, Revision::default())
    }
}

pub(super) struct Bus {
    pub(super) control: Control,
    pub(super) residue: u8,
    pub(super) ram: top_state::MemBlock,
    pub(super) riot: Riot,
    pub(super) tia: Tia,
    pub(super) ports: Ports,
    pub(super) serial: super::eeprom::Serial,
    pub(super) eeprom: Option<top_state::MemBlock>,
    /// Fixed by the cartridge region; times the paddle capacitors.
    pub(super) standard: VideoStandard,
    pub(super) cart: Slot,
    pub(super) compat_cart: Option<top_a2600::cart::Mapper>,
    pub(super) hsc: Option<super::expansion::HighScore>,
    pub(super) xm: Option<Box<super::expansion::Xm>>,
    pub(super) sound: super::sound::ConnectorSound,
    pub(super) bios: Bios,
    #[cfg(test)]
    pub(super) test_pokey: Option<(top_pokey::Pokey, bool)>,
}

impl Bus {
    pub(super) fn swcha(&self) -> u8 {
        self.ports.swcha() & self.serial.pins()
    }

    /// Apply a queued input. Unplugging the save device resets its interface,
    /// and plugging it back sees the lines as the guest holds them.
    pub(super) fn apply_input(&mut self, edge: super::ports::InputEdge) {
        let held = self.ports.holds_eeprom();
        let outputs = self.riot.port_a_outputs();
        self.ports.apply(edge, outputs);
        if held != self.ports.holds_eeprom() {
            self.serial = if held {
                super::eeprom::Serial::COLD
            } else {
                super::eeprom::Serial::attached(outputs)
            };
        }
    }

    pub(super) fn port_a_changed(
        &mut self,
        before: u8,
        at: u64,
        timebase: top_time::A7800Timebase,
    ) {
        let after = self.riot.port_a_outputs();
        if before == after {
            return;
        }
        self.ports.port_a_changed(before, after);
        if self.ports.holds_eeprom()
            && let Some(image) = &mut self.eeprom
        {
            self.serial
                .publish(after, at, super::eeprom::busy_ticks(timebase), image);
        }
        self.publish_jacks(at);
    }

    // The slot calendar visits both connector edges in granted and held slots.
    pub(super) fn clock_connector_half(&mut self) {
        if self.control.fallback() {
            return;
        }
        self.sound.clock_half();
        #[cfg(test)]
        if let Some((pokey, _)) = &mut self.test_pokey {
            pokey.clock_half(|_| (false, false));
        }
    }

    #[cfg(test)]
    pub(super) fn connector_irq(&self) -> bool {
        let asserted = self
            .test_pokey
            .as_ref()
            .is_some_and(|(pokey, connected)| *connected && pokey.irq_asserted());
        self.control.maria() && asserted
    }

    pub(super) fn publish_triggers(&mut self) {
        self.tia.trigger.publish(
            self.ports
                .trigger_pins(self.riot.registers, self.control.tia_video()),
            self.tia.video.timing.vblank_pins(),
        );
    }

    /// One TIA colour clock, with the jacks following a VBLANK dump change.
    pub(super) fn clock_tia(&mut self, at: u64) -> top_bus::av::PixelCode {
        let blank = self.tia.video.timing.vblank_pins();
        let code = self.tia.clock(at);
        if (blank ^ self.tia.video.timing.vblank_pins()) & 0x80 != 0 {
            self.publish_jacks(at);
        }
        code
    }

    /// Follow a jack input or a VBLANK dump change.
    pub(super) fn publish_jacks(&mut self, at: u64) {
        let dumped = self.tia.video.timing.vblank_pins() & 0x80 != 0;
        self.ports
            .publish(self.riot.port_a_outputs(), dumped, at, self.standard);
    }

    pub(super) fn tia_read(&self, address: u16, at: u64) -> u8 {
        let register = address.to_le_bytes()[0] & 15;
        let vblank = self.tia.video.timing.vblank_pins();
        if register < 8 {
            return self.tia.video.read(address, self.residue);
        }
        let high = match register {
            8..=11 => vblank & 0x80 == 0 && self.ports.analog(register - 8, at, self.standard),
            12..=13 => self.tia.trigger.levels(vblank) & (1 << (register - 12)) != 0,
            _ => false,
        };
        (u8::from(high) << 7) | (self.residue & 0x3f)
    }
}

pub(super) const fn maria_region(profile: A7800TimingProfile) -> top_maria::Region {
    match profile {
        A7800TimingProfile::Ntsc => top_maria::Region::Ntsc,
        A7800TimingProfile::Pal => top_maria::Region::Pal,
    }
}
