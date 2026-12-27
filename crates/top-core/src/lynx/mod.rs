// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx board I/O — Mikey (Hayato on Atari's Lynx II drawing), Suzy and `ComLynx`.
//!
//! ## Used in
//!
//! Retail Atari Lynx I (Atari drawing C104019 rev C) and Lynx II (Hayato
//! drawing C104247 rev 1, production boards including C104471-001). Select
//! the Lynx I or Lynx II profile explicitly in reference runs. \[1\] \[3\]
//!
//! ## Overview
//!
//! Both models use a 16 MHz crystal. Mikey houses the 65SC02-family CPU (up
//! to 4 MHz, one cycle per four master ticks on the fast path), LCD DMA,
//! palette, timers, audio and UART. Suzy runs at the master clock and reads
//! the controls. Both share 64 KiB of DRAM. The LCD shows 160 × 102 colour
//! triads. Each 4-bit pen selects one of 16 programmable 12-bit colours.
//! `ComLynx` joins the UARTs on one bidirectional data line. Official for board
//! layout and nominal rates, hw-measured for the CPU fast path. \[2\] \[3\] \[6\]
//!
//! ## Physical units
//!
//! | Physical unit | Implementation | Needs the kernel? |
//! | --- | --- | --- |
//! | Lynx I / II console board, including cartridge slot routing, controls and power | `board.rs` | Yes |
//! | Mikey (timers, audio, LCD DMA, ComLynx UART) and its 65SC02 CPU | `top-mikey`, `top-6502` | No |
//! | Suzy (sprite, math and input hardware) | `top-suzy` | No |
//! | Built-in LCD and audio output | `video.rs`, `top-mikey` (LCD), `top_lynx::audio` (PCM) | LCD output wiring only |
//! | Cartridge, including on-cart RAM and Microwire EEPROM variants | `top_cart::lynx::cart` | No |
//! | ComLynx port and cable | `top-mikey` (UART), `link.rs` (wire and linked assembly) | Linked assembly only |
//!
//! `link.rs` assembles two to eight consoles on one wire. It keeps the
//! connected-seat mask, sampled wire level, staged drives and pending edge
//! with the linked state. Each Mikey holds its own UART state. The linked
//! assembly uses the kernel to advance all seats on the same timeline and
//! preserve tie order and recovery across cuts.
//!
//! The standalone assembly uses only the public kernel API. `System<Lynx>`
//! belongs to the kernel, so its methods are the traits declared in `ext`:
//! `LynxExt` (implemented in `board`), `LynxRunExt` and `LynxDebugExt`
//! (`system`) and `LynxStateExt` (`state`). Changes to a running machine go
//! through `System::access` with the family's owner key. The linked assembly
//! in `link.rs` still uses crate-private kernel items.
//!
//! ## Register / port / signal map
//!
//! The map lists board-facing fields. R and W indicate the documented CPU
//! access. The direction names in the JOYSTICK row use the provisional
//! Gearlynx convention with LEFTHAND clear. \[1\] \[2\] \[4\]
//!
//! ```text
//! Address     Name          R/W  Board-facing fields
//! $FC88       SUZYHREV      R    Suzy hardware ID
//! $FC92       SPRSYS        R/W  b3 LEFTHAND, reverses both D-pad axes
//! $FCB0       JOYSTICK      R    b7..0 Up Down Left Right Opt1 Opt2 B A
//! $FCB1       SWITCHES      R    b2 CART1 inactive, b1 CART0 inactive, b0 Pause
//! $FD87       SYSCTL1       W    b1 power hold (1 = on), b0 cart address strobe
//! $FD88       MIKEYHREV     R    Mikey hardware ID
//! $FD8A/8B    IODIR/IODAT   W/RW b2 NOEXP when configured as input
//! $FD8C       SERCTL        W    b3 RESETERR, b2 TXOPEN, b1 TXBRK
//! $FD8C       SERCTL        R    b7..0 TXRDY RXRDY TXEMPTY PARERR OVERRUN FRAMERR RXBRK PARBIT
//! $FD8D       SERDAT        R/W  RX buffer on read, TX buffer on write
//! $FD92       DISPCTL       W    b3 colour, b2 4 bpp, b1 FLIP, b0 LCD DMA enable
//! $FD94/95    DISPADR       W    LCD source base, low two address bits ignored
//! $FDA0..AF   GREEN         R/W  one pen per address, green in b3..0
//! $FDB0..BF   BLUERED       R/W  one pen per address, blue in b7..4, red in b3..0
//! $FFF9       MAPCTL        R/W  b3..0 RAM in place of vectors, ROM, Mikey, Suzy
//!                                b7 disables CPU sequential accesses on write
//! ComLynx     2.5 mm TRS    pin  tip +5 V, ring shared data, sleeve ground
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Buttons and Pause.** Button bits are active high. In the reference
//!    convention with LEFTHAND clear, Up/Down/Left/Right read
//!    `$80/$40/$20/$10`, Option 1/2 read `$08/$04`, and B/A read
//!    `$02/$01` (inner/outer fire, respectively). The duplicate pair of
//!    fire buttons presents the same A and B functions. Pause is the level at
//!    `SWITCHES.0`. Repeated reads while held still return 1, release reads
//!    0, and CPU writes to either input port are ignored. Gearlynx clears its
//!    input state on reset until input is supplied again. A physically held
//!    switch across reset still needs a hardware probe. Pause and Option
//!    chords are guest input, including the conventional Option 2 + Pause
//!    flip request. Power is the only `TopEmu` reset (D11). Button polarity
//!    and encoding are corroborated by Felix. Gearlynx preserves synthetic
//!    diagonals and opposite pairs without prioritizing a direction
//!    (Up + Down = `$C0`, Left + Right = `$30`), a single-source
//!    (Gearlynx) baseline for the physical opposite-contact question.
//!    Gearlynx returns zero in `SWITCHES.7:1` for ordinary inputs. Epyx
//!    assigns bits 2 and 1 to the inactive cartridge strobes and Felix and
//!    Holani expose those bits. Use the Gearlynx value provisionally pending
//!    a strobe/readback capture. \[1\] \[2\] \[3\] \[4\] \[5\] \[8\]
//!
//! 2. **Handedness and rotation.** `SPRSYS.3` is readable and writable and
//!    affects the direction bits only. Gearlynx resets it clear and, when
//!    set, swaps Up with Down and Left with Right. The Epyx appendix labels
//!    the pictured normal orientation with LEFTHAND set, and Mednafen
//!    applies its directional reversal when the bit is clear. Use the
//!    Gearlynx convention pending a physical orientation/readback test.
//!    Apply the bit to the sampled pad level in the core. Gearlynx applies
//!    the permutation when host key events arrive, so its held-key
//!    behaviour across a control write is weaker evidence than the register
//!    description. `DISPCTL.1` independently changes the DMA source
//!    from the beginning of the buffer to its end. At the initial flipped
//!    fetch, the reference sets the two low bits of the aligned source,
//!    decrements the byte address and reads the low nibble before the high
//!    nibble. Normal scan increments and reads high nibble first. This
//!    yields a 180° reversal and changes the time at which source pixels
//!    reach the panel. Epyx documents reverse scan and Holani independently
//!    models the reverse byte and nibble order (consensus). Felix's pinned
//!    display generator stores the flip flag without applying it. Mid-frame
//!    flip sampling is provisional (Gearlynx reads the flag at each fetch,
//!    Holani latches the direction with the display base). \[1\] \[2\] \[4\] \[5\] \[7\]
//!
//! 3. **Portrait presentation (D9/D11).** Landscape is 160 × 102 with the
//!    canonical raster upright. The LNX header values 0, 1 and 2 mean no
//!    rotation, clockwise (right) and counterclockwise (left). A portrait
//!    view is 102 × 160. For a clockwise view, displayed Up/Down/Left/Right
//!    bind to physical Left/Right/Down/Up, respectively. For a
//!    counterclockwise view they bind to Right/Left/Up/Down. The session
//!    uses the catalog or header and accepts a user override. Inverse
//!    rotation belongs to input policy. The core applies LEFTHAND to the
//!    resulting pad once. A follow-flip policy must account for the swap
//!    the guest already requested and avoid applying it twice. The
//!    presentation transforms have no effect on timed core video output.
//!    Single-source (Gearlynx) for the rotation convention, with MAME as
//!    legacy comparison. D9 and D11 define the product boundary. \[1\] \[7\] \[8\]
//!
//! 4. **`ComLynx` pin and cable.** An open-collector transmitter pulls the
//!    line low for a 0 and releases it for a 1. The pull-up produces idle
//!    high when every seat releases the line. A transmitting break holds
//!    the line low, dominating any released 1. The Epyx UART chapter
//!    documents TTL-high at reset and directs software to set
//!    `SERCTL.TXOPEN` before using the shared bus. Gearlynx contributes
//!    frames and breaks to peers only in open-collector mode but still
//!    models local transmit levels. Use that digital baseline for the
//!    unresolved TTL and powered-off cases. The connector is straight
//!    wired, with one shared TX/RX data conductor and common ground.
//!    `NOEXP` is separate from the data level. With `IODIR.2=0`, Gearlynx
//!    reads `IODAT.2` high for no plug, low for a plug, even at idle.
//!    D12 supports 2–8 local seats. Atari's hint book describes up to
//!    18 physical consoles within driver loading specifications, and the
//!    owner's manual leaves game player limits to the game. Epyx reports
//!    that an attached, unpowered unit can block the physical link.
//!    Connector and open-collector mode are official, NOEXP polarity and
//!    the digital non-open-collector policy are single-source (Gearlynx).
//!    \[1\] \[2\] \[3\] \[8\] \[11\]
//!
//! 5. **Contention and local echo.** Resolve all drive intents at a common
//!    emulated tick before receivers sample. An isolated transmitter hears
//!    its own frame through the local wire, and linked transmitters sample
//!    the same resolved level as listeners. For aligned equal-rate frames
//!    with valid common start/stop, the sampled data is their bitwise AND.
//!    With a shifted frame or break overlapping the stop or parity slot,
//!    receivers can report framing or parity errors, break, or changed data.
//!    There is no dedicated collision bit. An altered frame can still be
//!    legal, so a clean status does not establish that only one sender
//!    drove the line. Open-collector resolution is official and independently
//!    corroborated by Felix's low-dominant line. Felix handles multiple
//!    simultaneous pulls as a framing error during reception and transfers
//!    a whole coarse byte, so this does not corroborate Gearlynx's bit-level
//!    collision results. Use the latter provisionally. The Epyx UART chapter
//!    specifies 24 bit periods for break detection and distinguishes a
//!    nonzero bad stop from break. The Gearlynx receiver can mark break on
//!    a zero frame with a low stop, and also supplies the low-stop framing
//!    condition. Use the Gearlynx sampling and status baseline until shown
//!    otherwise on hardware. D12 requires ordered seats, common wire state
//!    and UART phases to survive save/load and replay. \[1\] \[2\] \[4\] \[8\]
//!
//! 6. **Power-on versus boot-ROM writes.** Hardware reset enables the chip
//!    and ROM overlays (`MAPCTL` latch = `$00`), leaves Suzy and display
//!    DMA disabled, and fetches the reset vector at `$FFFC/$FFFD`. Epyx
//!    specifies `SYSCTL1.1:0=10`, `IODIR=$00`, `DISPCTL=$00`, and all
//!    UART control bits clear with the transmit holding register ready.
//!    Gearlynx returns `SERCTL=$A0` for the initially empty UART. The
//!    published stock-ROM initialization analysis reports a reset entry of
//!    `$FF80`, early writes of `IODAT=$02`, `IODIR=$03`, and
//!    `MAPCTL=$03`, followed by a software clear of most then-visible RAM
//!    (including `$0000/$0001`, skipping `$0002` in that pass). The
//!    documented initialization sets 4-bpp colour DMA (`DISPCTL=$0D`),
//!    starts display RAM at `$2000`, sets Timer 0/PBKUP/Timer 2 backups to
//!    158/41/104, and writes pen 0 black and pen 15 `$E3E`. These writes
//!    occur as the stock ROM runs. Its later paths and cartridge code can
//!    change them. Official for the reset controls, single-source (Gearlynx)
//!    for the complete initial UART read, single-source (Programming Atari
//!    Lynx) for the ROM write observations. \[1\] \[2\] \[10\]
//!
//! 7. **Undefined state and determinism.** Raw DRAM, the CPU's undefined
//!    registers/status bits and the relative Mikey prescaler phase have no
//!    documented constant at cold start. Derive their initial values from
//!    the session's durable seed, set defined bits explicitly (CPU IRQ
//!    disable set and decimal clear), then execute the real boot ROM.
//!    Gearlynx uses seeded DRAM, A/X/Y/S, undefined status bits and an
//!    initial timer phase in 1..7 master ticks. Its stand-alone default seed
//!    comes from the host clock. For `TopEmu` and comparison traces the seed
//!    is fixed by the session or test, so the same seed and boot inputs
//!    reproduce the run. Epyx marks palette and display-address fields
//!    unchanged by reset. Gearlynx uses `$FFF` in every pen entry and
//!    `$00` for display-address and PBKUP latches as provisional device
//!    defaults. These values are single-source (Gearlynx), with no measured
//!    silicon values implied. \[1\] \[2\] \[8\]
//!
//! 8. **Model differences.** Both profiles use the same nominal 16 MHz
//!    master clock and programmable LCD timing. Atari documents mono on I
//!    and stereo headphone output on II, with the console speaker still
//!    mono. Both have ON and OFF controls. II adds a power indicator and a
//!    backlight switch that can darken the LCD while the game continues.
//!    Atari's Lynx I manual describes automatic switch-off after inactivity.
//!    The later Lynx II manual insert says the feature was removed. Use
//!    the explicit power event and `SYSCTL1.1` power hold for the provisional
//!    core model. Gate only the display light for the II backlight control.
//!    Hardware timer and power-latch variants remain open. The reference
//!    reports `MIKEYHREV=$01/$02` for I/II and `SUZYHREV=$01` for both.
//!    Both use the same `MAPCTL` write semantics. Measured I readback
//!    echoes the latch. II preserves bits 3..0, reads 4..6 high and inverts
//!    bit 7. The reference uses the profile without Rockwell bit instructions
//!    for I and enables the bit operations for II. See #379 for opcode and
//!    bus timing, #380 for Mikey timers, UART, stereo attenuation and LCD
//!    timing, and #382 for Suzy. I/II revision IDs are provisional
//!    (Gearlynx) beyond the original documented ID, MAPCTL examples are
//!    hw-measured, and the audio and physical controls are official.
//!    \[1\] \[2\] \[3\] \[6\] \[8\]
//!
//! 9. **Digital colour and LCD response (D9).** Emit canonical timed colour
//!    codes as `$GBR` (green high nibble, blue middle, red low). Each
//!    component has 16 digital levels. Examples are `$000` black,
//!    `$00F` red, `$F00` green, `$0F0` blue, and `$FFF` white in
//!    the uncalibrated RGB view. A RAM write takes effect only if visible at
//!    the pen fetch. A palette write can change the colour of an already
//!    fetched pen before emission. Preserve partial fetch and transfer
//!    state for save/load. Digital component placement is official and
//!    corroborated by Felix. Published Lynx II logic traces measure digital
//!    transfer timing, including about 120 µs active transfer per line at
//!    the 159 µs line setting. The traces sample clocks and data and provide
//!    no optical rise/fall constants, calibrated colour palette, or basis
//!    for assigning TFT to one stock model and STN to the other. Qualitative
//!    accounts report persistence and viewing-angle effects. The reference
//!    RGB8 view expands each nibble by 17 and offers optional frame blending.
//!    Use the linear RGB conversion provisionally and leave calibrated
//!    persistence disabled pending panel measurements. Any LCD filter is
//!    integer fixed-point presentation with history invalidated on load,
//!    rewind and run-ahead. Scaling, grid and rotation also belong to
//!    presentation. The digest uses the canonical output. \[1\] \[2\] \[4\] \[6\] \[8\] \[9\] \[12\]
//!
//! ### Required fixtures
//!
//! Add project-authored probes under [testroms/lynx](../../../../testroms/lynx/README.md),
//! using its mailbox convention or time-stamped traces. Resolve external
//! release 1.4.9 media by the hashes in
//! [corpus/testroms/lynx.sha1](../../../../corpus/testroms/lynx.sha1).
//! Record the board, firmware and fixture hashes, explicit Gearlynx model
//! with `LegacySpriteRendering=false`, and the seed where power-on state
//! is observable. Audio, CPU and timer instructions remain covered by
//! their own specs. \[1\] \[6\] \[8\] \[9\]
//!
//! | Fixture | Inputs and expected observations | Hardware backing |
//! |---|---|---|
//! | Pad and Pause probe, new | Each button and release, diagonals, opposite pairs, Pause held across reads and cold start, and cart strobe sampling. Check masks from note 1, unchanged level on repeated reads, and no restart on an input chord. | Register definitions and wiring docs. Need named-board captures for held reset, opposite contacts and strobe bits. |
//! | Asymmetric raster and held D-pad probe, new | Four distinct corners, alternating nibbles, aligned start/end and all four FLIP/LEFTHAND combinations. Check reversed memory/pen order separately from directional readback. Repeat while held across bit changes and with clockwise/counterclockwise presentation and follow-flip. Digests are invariant under presentation rotation with identical core inputs. | Epyx reverse scan and Holani. Need I/II input and mid-display flip captures. |
//! | UART baseline and echo | `uart.lnx` and `uart2.lnx` check TX readiness, IRQ, break release, parity and overrun. `uart3.lnx` checks isolated echo, echo timing, ninth bit and slow-reader overrun. | Release expectations are same-author evidence. No verified ROM-hash-linked captures. |
//! | Link contention and replay | `uart4.lnx` checks bursts, overlap recovery and receiver parity on two consoles. Add an aligned `$AA/$CC` even-parity case with `$88` on both receivers, offset sends, low stop, phased break and TXOPEN/NOEXP tests. Fan out to 8 seats and restore within a contended frame with the same wire and byte/status trace. | Epyx pin spec and Atari cable docs. Capture data line and guest status on dissimilar I/II boards. |
//! | Power trace and mailbox | Trace cold start with real boot ROM through the early CPU vector and I/O writes. Run the stock-boot `mailbox.lnx` through completion and compare identical seeded runs. With a different seed, only the documented undefined inputs may differ initially. Check both models' ID and MAPCTL readback, guest power-off, and the II backlight switch. | Published ROM initialization analysis and MAPCTL observations. Need reset/rail captures. |
//! | Palette and LCD timing | `memio.lnx` checks 4/8-bit readback. Set 158/41/104 in `refresh-rate.lnx` (Option 1), then vary the timing and compare digital edges. New probe writes RAM and palette before/during/after a 16-pen fetch and during transfer, checking the timed codes, including after save/load during a line. | Published Lynx II capture set backs the digital timing at named settings, with no verified exact ROM hash in the capture. |
//! | Optical step and palette probes, new | Hold black, white, greys and RGB ramps, toggle known pixel patches at fixed scan timing and measure light relative to the LCD clock. Record panel ID, brightness/bias, backlight, viewing geometry and temperature. | Need stock-panel photodiode and colourimeter captures. |
//!
//! ## Known unknowns
//!
//! - U-2260 — Physical opposite contacts and pad transition timing.
//! - U-2261 — Pause held at power-on and cartridge strobe readback.
//! - U-2262 — LEFTHAND convention on retail boards and live FLIP sampling.
//! - U-2263 — Receiver status under overlap and the break threshold.
//! - U-2264 — Connector load, TTL mode and powered-off links.
//! - U-2265 — Cold DRAM, undefined latches and clock phase.
//! - U-2266 — Board-level identification and timing across revisions.
//! - U-2267 — Stock LCD type and optical rise/fall response.
//! - U-2268 — Stock LCD colour measurements.
//! - U-2269 — Power latch, timeout and backlight behaviour by PCB.
//!
//! ## References
//!
//! \[1\] drhelius, [Gearlynx](https://github.com/drhelius/Gearlynx/tree/29d44b8045c45575d1b587188a3d3d2b8dc56ea9).
//! `src/types.h:87–105`, `src/input.cpp:38–42`, `src/input_inline.h:28–137`,
//! `src/suzy.cpp:314–325`, `src/suzy_inline.h:345–382,730–746`,
//! `src/media.cpp:792–811,1168–1183`, `src/lcd_screen.cpp:27–52,96–121`,
//! `src/lcd_screen_inline.h:86–99,144–199`, `src/defines.h:45`,
//! `src/memory.cpp:87–102,256–290`, `src/memory_inline.h:64–69,125–132`,
//! `src/m6502.cpp:147–166`, `src/gearlynx_core.cpp:83–89,239–244,1265–1275`,
//! `src/mikey.cpp:623–703,761–801,825–829`,
//! `src/mikey_inline.h:98–175,286–298,352–387,603–624,937–976,1692–1737,1745–1786,1807–1914`,
//! `src/comlynx.h:25–28`, `platforms/shared/desktop/comlynx/comlynx_wire.h:90–111`,
//! `platforms/shared/desktop/shaders/ghosting.glsl:22–60`. Reference settings
//! and trace procedure in [LYNX-ORACLE.md](../../../../docs/tools/LYNX-ORACLE.md).
//!
//! \[2\] Epyx/Atari, Handy hardware specification, as transcribed at the
//! Gearlynx revision in \[1\], under `platforms/shared/desktop/mcp/resources/hardware/`.
//! `hardware_addresses.md:29–57,176–198,200–256,524–591,602–625,671–685,714–733`,
//! `lynx5_display.md:13–33,49–64,78–92`,
//! `lynx8a_uart.md:5–13,33–73`, `lynx9_other_hardware.md:126–166`,
//! `lynx10_system_reset.md:1–21`.
//!
//! \[3\] Atari Corporation, [schematics and owner's manuals](https://retrotechwiki.com/Atari_Lynx_Documentation),
//! C104019 rev C and C104247 rev 1 sheet 1 (power, controls, clock, sound
//! and LCD), Lynx I manual C301139-001 rev B pp. 1–5, Lynx II manual
//! pp. 2–6, 10–11 and its switch-off erratum. [Atari Lynx Hint Book](https://www.digitpress.com/library/books/book_atari_lynx_hint_book.pdf),
//! 19 March 1993, printed Lynx .2–.4 and .7.
//!
//! \[4\] laoo, [Felix](https://github.com/laoo/Felix/tree/f5a9cda3d056ac5484fc0a3600dae4d574c62dc9).
//! `libFelix/Suzy.cpp:6–8,173–188,423`, `libFelix/IInputSource.hpp:8–44`,
//! `libFelix/DisplayGenerator.cpp:7–21,80–106`,
//! `libFelix/ComLynxWire.hpp:6–26`, `libFelix/ComLynx.cpp:143–155,210–251`.
//!
//! \[5\] `LLeny`, [Holani](https://github.com/LLeny/holani/tree/7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338).
//! `src/suzy/registers.rs:47–69,150–159`, `src/mikey/mod.rs:106–139,376–386`.
//! Stage 1 comparison only, with no Lynx I/II split.
//!
//! \[6\] drhelius, [lynx-tests](https://github.com/drhelius/lynx-tests/tree/a920f01164d37edff94939993fbc0551e5b7000b),
//! `lynx-video-timing.md:11,33–54,74–96,151–164`,
//! `lynx-page-mode.md:19,87–99,162–169`. [Release 1.4.9](https://github.com/drhelius/lynx-tests/tree/b583dc43d532d3c41563a6fa35420614fbcead89)
//! `README.md:63,84–105,254–306`. Agreement with Gearlynx alone does
//! not establish consensus.
//!
//! \[7\] Legacy comparison. [Mednafen 1.32.1](https://mednafen.github.io/releases/files/mednafen-1.32.1.tar.xz),
//! `src/lynx/susie.cpp:2072–2094`. [MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663),
//! `src/mame/atari/lynx.cpp:45–55`, `src/mame/atari/lynx_m.cpp:911–945,2109–2116`.
//!
//! \[8\] `TopEmu`, [M-LYNX plan r2](https://plans.paulo.dev/p/m-lynx-atari-lynx-138d033b),
//! decisions D3, D6, D7, D9–D12, D14. [Board I/O issue #386](https://github.com/Tower-of-Power/topemu/issues/386).
//!
//! \[9\] drhelius, [Lynx II DSLogic capture set](https://github.com/drhelius/Gearlynx/tree/29d44b8045c45575d1b587188a3d3d2b8dc56ea9/tests/logic-analyzer),
//! including `lynx2-mikey-refresh_rate-158_041_104.dsl`,
//! `lynx2-lcd-laoo_slope_test-60hz.vcd` and `lynx2-mikey-page_mode.dsl`.
//!
//! \[10\] Programming Atari Lynx, [Startup process](https://book.atarilynx.dev/045-startup.html#initialization-of-mikey),
//! sections Mikey boot process and Initialization of Mikey. Only the
//! published reset vector and initialization observations are used here.
//!
//! \[11\] Robert Schaffner, [DOITLYNX §6, ComLynx cable](https://mikrosk.github.io/doitarchive/doitlynx/06.htm),
//! connector and straight-through wiring.
//!
//! \[12\] [Atari Lynx Vault, LCD replacement kits](https://atarilynxvault.com/pages/lcd-replacement-mod-kits-for-atari-lynx)
//! and [RetroTechCollection, Atari Lynx LCD and backlight](https://retrotechwiki.com/Atari_Lynx_LCD_%26_Backlight_Mod),
//! qualitative stock-panel comparisons. TFT/IPS replacement kit descriptions
//! refer to the aftermarket panels.

pub mod cart;
pub mod link;

mod board;
mod debug;
mod ext;
mod mutation;
mod state;
mod system;
mod video;

pub use board::{
    Lynx, LynxBoot, LynxClaim, LynxConfig, LynxError, LynxInput, LynxModel, Machine,
    check_lynx_claim, check_lynx_hle_claim,
};
pub use cart::{LynxDurableSnapshot, LynxSaveError};
pub use debug::{
    LYNX_APPLY_AUDIO_MONITOR, LYNX_APPLY_AUDIO_STEMS, LYNX_APPLY_CART_ACCESS, LYNX_APPLY_CPU_CYCLE,
    LYNX_APPLY_EVENT_BUS, LYNX_APPLY_EVENT_IRQ, LYNX_APPLY_FIELD_EDGE, LYNX_APPLY_IRQ_WAKE,
    LYNX_APPLY_LCD_DMA, LYNX_APPLY_MIKEY_TIMER, LYNX_APPLY_PALETTE_WRITE, LYNX_APPLY_SUZY_DONE,
    LYNX_APPLY_UART_TICK, LynxCartDebugView, LynxCpuDebugView, LynxMapDebugView, LynxMappedTarget,
    LynxMixerDebugView, lynx_event_trace, lynx_guest_trace, lynx_scb_trace,
};
pub use ext::{LynxDebugExt, LynxExt, LynxRunExt, LynxStateExt};
pub use mutation::{
    DebugPokeError as LynxDebugPokeError, DebugRegister as LynxDebugRegister, LynxMemoryChange,
    LynxMemorySpace, LynxMemoryWrite, LynxMutationError, LynxRegisterChange,
};
pub use state::LynxFileTools;
pub use system::{FIELD_MAX, LynxField};
use top_lynx::audio;
pub use top_lynx::audio::{MIXER_REV, boundary as lynx_pcm_boundary};
pub use top_lynx::hle::{HleBootError, HleCartLayout, HleDirectoryEntry};
pub use top_mikey::{
    AudioChannelView, AudioDebugView, MikeyDebugView, MikeyTimerView, UartDebugView,
};
pub use top_suzy::SuzyDebugView;
pub use video::{
    LYNX_HEIGHT, LYNX_PIXEL_BLANK, LYNX_PIXEL_PERIOD, LYNX_VIDEO_CODES_CAP, LYNX_VIDEO_LINES_CAP,
    LYNX_VIDEO_SPANS_CAP, LYNX_WIDTH, LynxRetain, LynxVideoArena, lynx_gbr_pixel,
};

mod owner {
    /// Proves that a caller belongs to the Atari Lynx assembly.
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl crate::MachineOwner for Lynx {
    type Key = owner::Key;
}

/// The extension traits of `System<Lynx>`, for a glob import.
pub mod prelude {
    pub use super::{LynxDebugExt, LynxExt, LynxRunExt, LynxStateExt};
}

#[cfg(test)]
mod audio_tests;
#[cfg(test)]
mod cart_tests;
#[cfg(test)]
mod ownership_tests;
#[cfg(test)]
mod suzy_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod video_tests;
