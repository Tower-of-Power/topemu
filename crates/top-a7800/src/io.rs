// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 controllers, light gun and console switches — the two DE-9
//! jacks in 7800 wiring, the RIOT port-B lines that select one-button or
//! two-button (`ProLine`) mode, the XG-1 light gun, the console switches,
//! SNES2Atari and the SaveKey/AtariVox EEPROM (epic #535).
//!
//! # Used in
//!
//! Every Atari 7800 (NTSC and PAL), both with a 7800 cartridge and in 2600
//! mode.
//!
//! # Overview
//!
//! The jacks are the 2600 jacks with one addition. Everything a 2600 does
//! with them stays as specified elsewhere and is **not** repeated here:
//!
//! - jack pin map, SWCHA/SWACNT resolution, timestamped inputs, joystick,
//!   paddle RC model, the INPT4/5 latch, driving wheel, keypad, Trak-Ball,
//!   mice and the other 2600 devices: [`top_a2600::io`]
//!   (`top-a2600/src/io.rs` §1–§13, "2600-IO" below) \[5\];
//! - RIOT registers and port read rules: `top-riot` (behaviours 3 and 4);
//! - INPT read bits, VBLANK D7 dump and D6 latch: `top-tia` §9.
//!
//! The addition: the console can hold pin 6 of either jack at +5 V, under
//! software control through RIOT PB2/PB4. A `ProLine` pad uses that supply to
//! drive its two buttons onto the paddle pins 9 and 5, active high.
//! Consensus, medium \[1\]\[2\]\[3\].
//!
//! Each statement ends with its evidence grade and confidence. Grades:
//! **consensus** (independent references agree), **single (X)**, **A7800**
//! (single-source A7800 \[1\]), **document** (period or community hardware
//! document), **inferred** (derived here), **choice** (project rule where no
//! source exists). No statement here rests on a project measurement. Where
//! references diverge and no consensus exists, A7800 is the contract.
//!
//! # Register / bus map
//!
//! ```text
//!                               Left jack        Right jack
//! pins 1,2,3,4 (RIOT port A)    SWCHA D4..D7     SWCHA D0..D3
//! pin 5 (TIA analog)            INPT0            INPT2
//! pin 9 (TIA analog)            INPT1            INPT3
//! pin 6 (TIA digital/latch)     INPT4            INPT5
//! pin 6 supply control          SWCHB D2         SWCHB D4
//! ```
//!
//! ```text
//! SWCHB ($0282)  Function                 Level
//! D0             Reset                    momentary, 0 while pressed
//! D1             Select                   momentary, 0 while pressed
//! D2             left jack button mode    software: 0 driven = two-button
//! D3             Pause                    momentary, 0 while pressed
//! D4             right jack button mode   software: 0 driven = two-button
//! D5             unconnected              reads 1 as an input
//! D6             left difficulty          1 = A, 0 = B
//! D7             right difficulty         1 = A, 0 = B
//! ```
//!
//! SWBCNT is `$0283`. Consensus, high \[1\]\[2\]\[3\]\[4\].
//!
//! # Behaviour and quirks
//!
//! ## 1. Button mode (PB2, PB4)
//!
//! 1. A jack is in **two-button mode** exactly while its SWCHB pin is driven
//!    low: SWBCNT bit = 1 (output) and port-B latch bit = 0. In every other
//!    state, including power-on (DDR = 0, pin pulled up), it is in
//!    **one-button mode**. The mode follows the pin level, so both SWBCNT
//!    and SWCHB writes change it at the write cycle. Some games only set
//!    SWBCNT and never write SWCHB. Consensus \[2\]\[3\]\[4\], medium.
//!    A7800 instead updates the mode only on a write made while the bit is an
//!    output, so it can stay in two-button mode after the pin returns to
//!    input \[1\] (U-1842).
//! 2. SWCHB reads D2/D4 by the ordinary `top-riot` port-B rule. A read has no
//!    effect on the mode. Consensus, medium \[3\]\[4\].
//!
//! ## 2. `ProLine` two-button pad (CX24/CX78)
//!
//! Directions are pins 1–4 to ground, as the 2600 joystick (2600-IO item 7).
//! The **left button is on pin 9** and the **right button on pin 5**.
//! Consensus, high \[1\]\[2\]\[3\]\[4\].
//!
//! 3. INPT0–3 are **active high**: pin 9 / pin 5 read D7 = 1 while pressed,
//!    0 while released, with no pot charge delay. Consensus, high
//!    \[1\]\[2\]\[3\].
//! 4. **Two-button mode:** INPT4/5 read released (1) whatever the buttons do.
//!    INPT0/1 (left jack) or INPT2/3 (right) report the two buttons
//!    separately. Consensus, high \[1\]\[2\]\[3\]\[4\].
//! 5. **One-button mode:** either button also pulls pin 6 low, so INPT4/5
//!    read 0 while either is held. This is the single-button fallback that
//!    2600 games use. Consensus, high \[1\]\[2\]\[3\]\[4\]. INPT0–3 still
//!    follow the buttons \[1\]\[2\]; `ProSystem` and js7800 force them to 0
//!    \[3\]\[4\] (divergence, A7800 chosen, U-1842).
//! 6. Each change of the resolved pin-6 level, from a button or from a mode
//!    write, is published to the TIA with its timestamp, so the VBLANK D6
//!    latch captures it (`top-tia` §9). A latched press stays latched through
//!    a mode change. Inferred from the two contracts, medium.
//! 7. VBLANK D7 dump still forces INPT0–3 to 0 (`top-tia` §9), and the button
//!    level returns as soon as the dump ends. No 7800 reference models the dump for `ProLine` buttons; keeping the shared TIA rule
//!    is a choice, low (U-1842).
//!
//! ## 3. 2600 controllers on the 7800
//!
//! 8. A CX40 stick (or any 2600 digital stick) works unchanged: its fire
//!    switch grounds pin 6 and INPT4/5 read 0 while pressed **in both button
//!    modes**, since a closed switch to ground wins over the console's supply.
//!    Pins 5 and 9 are open, so INPT0–3 read 0 unless something else drives
//!    them. A7800, medium \[1\].
//! 9. A device that drives pin 6 through a series resistor (SNES2Atari, §6)
//!    cannot pull it low in two-button mode. Document, medium \[6\].
//! 10. Paddles, driving wheel, keypad, Trak-Ball, mice and the rest follow
//!     2600-IO unchanged, in both console modes, including the paddle RC
//!     curve and the 16-bit resistance step. A7800 approximates paddles with
//!     a linear cycle count and several encoder devices with the opposite
//!     polarity or order \[1\]; the 2600 contracts win where their two
//!     references agree (U-1845).
//! 11. An empty jack reads SWCHA lines 1, INPT0–3 0 and INPT4/5 1. Inferred,
//!     medium.
//!
//! ## 4. XG-1 light gun
//!
//! Two independent signals \[1\]\[4\]:
//!
//! - **trigger** on pin 1 (SWCHA D4 left, D0 right): reads **0 at rest and 1
//!   while pulled** — the reverse of a joystick direction. A normally closed
//!   switch to ground reproduces this under the RIOT port rule. Consensus
//!   for the polarity, medium \[1\]\[4\]; the switch form is inferred.
//! - **sensor** on pin 6 (INPT4/5): 0 while the gun sees light, 1 otherwise,
//!   regardless of the trigger and of the button mode. A7800, medium \[1\].
//!
//! Pins 2–4 read 1 and INPT0–3 read 0. A7800, medium \[1\].
//!
//! Sensor model. The host supplies an aim point `(ax, ay)`: a column of the
//! 160-wide picture and an absolute scan line, or "off screen". Time is the
//! MARIA clock (7.16/7.09 MHz, 454 per line; 2 per 160-wide pixel).
//!
//! 12. **Latency.** A read at time `t` reports the pixel the video chip
//!     emitted at `t − 56` MARIA clocks (28 pixels). A7800's aim offset
//!     against its own visible start gives 28 pixels; js7800 gives 26
//!     \[1\]\[4\]. A7800 value, medium (U-1843).
//! 13. **Window.** The sensor can see the pixel `(p, line)` only if
//!     `(p − ax)² + (line − ay)² < 64`, a disc of radius 8 counted in pixels
//!     and lines. A7800 \[1\]; js7800 uses 4 lines from the aim line to the
//!     end of each line \[4\]. A7800 chosen, medium.
//! 14. **Luminance.** Inside the window the sensor is lit only if the colour
//!     actually emitted for that pixel is not black, i.e. the colour byte is
//!     not `$00`. Background colour counts. Choice, low: no reference tests the picture at all
//!     \[1\]\[4\] (U-1843).
//! 15. **Blanking.** Horizontal and vertical blank are dark. Lines with
//!     display DMA off are not. MARIA shows on each line what it built during
//!     the line before, so the first line after DMA goes off can still show
//!     graphics. The lines after it show the background colour. `CTRL` bit 3
//!     can make the borders black. All
//!     five gun games draw the screen of a shot that way, with `CTRL` = `$7F`
//!     and `BACKGRND` = `$0E` or `$0F`, so they need that light. Read from
//!     the cartridges, high. Outside blank the sensor follows the raster
//!     position, so it can only be lit once the beam has reached the window.
//!     Inferred, medium.
//! 16. **Evaluation point.** The level is evaluated at the exact MARIA clock
//!     of the CPU's data sample for each INPT4/5 read. A TIA access runs on the
//!     slow CPU cycle (§7). In 7800 mode sample on its final MARIA dot,
//!     11 master ticks after CPU grant (S-A78-SALLY in `top-6502`, #569).
//!     Gun games poll INPT4/5 in tight loops on the active line and derive
//!     horizontal position from which iteration first reads 0. That requires
//!     a per-access sample (issue #588 addendum, high as a requirement).
//!     The hardware sample aperture is U-1801.
//! 17. **Latch.** With VBLANK D6 = 1, a lit interval captures INPT4/5 low even
//!     if no read falls inside it; D6 = 0 returns the port to the live
//!     sensor (`top-tia` §9). The core must therefore publish every pin-6
//!     transition of the sensor up to the time of a read or a VBLANK write,
//!     not only sample at reads. Consensus for the latch, medium.
//! 18. **2600 mode** (Sentinel also runs as a 2600 title): the same window,
//!     latency (28 colour clocks) and luminance rule apply to the TIA picture
//!     on its 228-clock line. Choice, low (U-1843).
//! 19. The sensor is computed from emulated video state only, never from the
//!     host framebuffer, palette or filters. Aim and trigger are timestamped
//!     inputs like any button. Games may read the trigger before the first
//!     displayed line \[4\]. Choice (determinism).
//!
//! Per-title crosshair offsets carried by `ProSystem` and js7800 databases
//! (up to ±25 pixels/lines, different per region) \[3\]\[4\] are host
//! calibration, not hardware. The core applies none; a host may offer
//! calibration. No single window and latency can replace them: the games
//! share one polling routine and one white screen, and still expect the first
//! light at lines up to 15 apart (the table is in U-6600).
//!
//! ### 4.1 Titles
//!
//! ```text
//! Title              Gun       Evidence
//! Alien Brigade      supports  joystick also; single (ProSystem type 3), low
//! Barnyard Blaster   requires  gun type in [3], peripheral list in [2], medium
//! Meltdown           requires  gun type in [3], peripheral list in [2], medium
//! Sentinel (PAL)     requires  gun type in [3], peripheral list in [2], medium
//! Crossbow           supports  joystick also; issue #588, [3] type 3, medium
//! ```
//!
//! An `.a78` header names each jack's device in bytes 55 and 56 (0 none,
//! 1 joystick, 2 light gun) \[1\] (`a78_slot.cpp`); js7800 enables its gun
//! only when the left jack's value is 2 \[4\]. "Requires" versus "supports" is catalog data and
//! only picks the default device (U-1844).
//!
//! ## 5. Console switches
//!
//! 20. **Power** is the only machine reset; it is not a SWCHB bit (2600-IO
//!     item 65). Consensus, high.
//! 21. **Reset** (D0) and **Select** (D1) are momentary, active-low software
//!     inputs; neither resets hardware. Consensus, high \[1\]\[2\]\[3\].
//! 22. **Pause** (D3) is momentary and active low. It does not stop any chip:
//!     pausing is done by the game's code. Consensus, high, for the input
//!     \[1\]\[2\]\[3\]\[4\]; inferred, medium, for the lack of a hardware halt.
//! 23. **Difficulty** (D6 left, D7 right) is latching; 1 = A. Consensus, high
//!     \[1\]\[2\]. Power-on positions are session configuration, not
//!     hardware.
//! 24. There is no Colour/B&W switch. In **2600 mode** the software reads
//!     Pause where the 2600 has that switch: colour while released, B&W only
//!     while held. Inferred from the shared line, medium (U-1847). D2/D4
//!     keep their button-mode function in 2600 mode (inferred, medium).
//! 25. A press and release between two SWCHB reads in one frame is visible to
//!     a read that falls inside it (2600-IO item 67).
//!
//! ## 6. SNES2Atari adapter
//!
//! A passive cable to a SNES pad, documented for the right jack \[6\]:
//!
//! ```text
//! Jack pin 1 (SWCHA D0 right, D4 left)   SNES CLOCK  (output)
//! Jack pin 2 (SWCHA D1 right, D5 left)   SNES LATCH  (output)
//! Jack pin 6 (INPT5 right, INPT4 left)   SNES DATA   via 1 kΩ
//! Pins 7, 8                              +5 V, ground
//! Pins 3, 4, 5, 9                        not connected
//! ```
//!
//! Document, medium. Left-jack bits are inferred by symmetry, low (U-1846).
//!
//! 26. Software sets the two pins as outputs (SWACNT `$03` for the right
//!     jack), idles both high, and writes 1 to the jack's SWCHB latch bit so
//!     it is in one-button mode and DATA can reach pin 6. The documented
//!     driver does not set SWBCNT: an input pin is already in one-button mode
//!     (item 1). Document, medium \[6\].
//! 27. Pad side (standard SNES shift register): LATCH high loads the buttons
//!     and presents the first bit; after LATCH falls, each rising CLOCK edge
//!     shifts to the next. INPT D7 equals the DATA level: **0 = pressed**.
//!     Order: B, Y, Select, Start, Up, Down, Left, Right, A, X, L, R, then
//!     four identification bits that read 1. From the 17th position on DATA
//!     reads 0. Document for the order \[6\]; the register behaviour is
//!     standard SNES pad knowledge, medium.
//! 28. An absent pad leaves pin 6 high, including at the 17th sample, which
//!     is how the documented driver detects presence. Inferred from \[6\],
//!     low (U-1846).
//! 29. The pad is driven purely by edges, so software may pause between
//!     them. The documented driver reads a pad in about 533 CPU cycles.
//!     Document, low \[6\].
//!
//! ## 7. Clocks per TV standard
//!
//! ```text
//!        MARIA clock    CPU (fast / slow)          colour clock   lines
//! NTSC   7,159,090 Hz   1,789,772 / 1,193,182 Hz   3,579,545 Hz   263
//! PAL    7,093,788 Hz   1,773,447 / 1,182,298 Hz   3,546,894 Hz   313
//! ```
//!
//! A line is 454 MARIA clocks (227 colour clocks) in 7800 mode. Consensus,
//! high for the crystals \[1\]\[2\]. The bus and MARIA specifications own
//! these; the I/O model only uses them to place the sensor. In 2600 mode the
//! TIA generates the picture and 2600-IO §13 applies. No controller here has
//! its own clock.
//!
//! ## 8. `SaveKey` and `AtariVox`
//!
//! 30. The right jack's pins 3 and 4 (SWCHA D2 and D3) carry SDA and SCL.
//!     The same 24LC256 protocol, wired-AND SDA readback, commit on STOP and
//!     5 ms busy interval from 2600-IO §11 apply. Both SWCHA and SWACNT can
//!     change the two lines. Shared device contract \[5\].
//! 31. The 7800 counts the busy interval in board reference ticks, rounded
//!     up from the oscillator rate, so switching CPU access speeds does not
//!     change its duration. Cartridge controller ID 10 fits the EEPROM for
//!     either product. Speech is outside the current model. ADR-0038 choice.
//! 32. The 32 KiB working image starts erased or from the supplied image.
//!     The session can offer only confirmed writes to the independent NTSC
//!     or PAL store. Both console regimes use their board's timing profile.
//!     ADR-0038 durability rule.
//!
//! ## 9. Swapping controllers
//!
//! 33. A controller is unplugged and another plugged in by a timestamped
//!     input, never by rebuilding the machine. The new device starts
//!     released, samples still queued for the old one are dropped, and the
//!     paddle capacitors keep their charge. The jacks are machine state;
//!     the identity binds only the controllers fitted at power-on. Project
//!     choice, the rule of 2600-IO.
//! 34. The EEPROM can be plugged back only into a machine that had it at
//!     power-on, because its store is opened then. Unplugging it resets its
//!     serial interface and keeps the memory. Project choice.
//!
//! # Known unknowns
//!
//! - U-1842 — button-mode edge cases: A7800's held mode, INPT0–3 in
//!   one-button mode, dump against `ProLine` buttons.
//! - U-1843 — light-gun latency, aperture, luminance threshold and 2600 mode.
//! - U-1844 — which titles require the gun; XG-1 electrical form.
//! - U-1845 — Trak-Ball, mouse and paddle divergences of A7800.
//! - U-1846 — SNES2Atari left jack, detection and polarity.
//! - U-1847 — Pause and port-B bits seen by 2600 software.
//!
//! # References
//!
//! 1. [A7800](https://github.com/7800-devtools/a7800) at `4dbf85ea`:
//!    `src/mame/drivers/a7800.cpp:117-118,227-238,272-405,530-544,1208,1253`;
//!    `src/devices/bus/a7800_ctrl/` `joyproline.cpp:21-30`,
//!    `lightgun.cpp:21-32`, `joystick.cpp:21-30`, `paddles.cpp:21-32`,
//!    `trackball.cpp:77-109`, `stmouse.cpp:77-89`, `amigamouse.cpp:77-88`;
//!    `src/devices/bus/a7800/a78_slot.cpp:785-799,892-920`.
//! 2. [MAME](https://github.com/mamedev/mame) at `492ba87b`:
//!    `src/mame/atari/a7800.cpp:217-262,359-388,1405-1431,1441,1454`;
//!    `hash/a7800.xml:306-332,461-491,736-763,1701-1726,2367-2393`.
//! 3. [ProSystem (libretro)](https://github.com/libretro/prosystem-libretro)
//!    at `8a880142`: `core/Riot.c:70-175`, `core/libretro.c:317-335`,
//!    `core/Database.c:88-115,166-192,362-388,1025-1052,1428-1455`,
//!    `core/Cartridge.h:37-39`.
//! 4. [js7800](https://github.com/raz0red/js7800) at `2c1b9146`:
//!    `src/js/prosystem/Riot.js:105-205`,
//!    `src/js/prosystem/ProSystem.js:157-171,271-276`,
//!    `src/js/prosystem/Cartridge.js:1056-1057`,
//!    `src/js/web/mouse.js:28-30,53-77`, `src/js/web/input.js:17-45`.
//! 5. Tower of Power shared contracts: `crates/top-a2600/src/io.rs`,
//!    `crates/top-riot/src/lib.rs`, `crates/top-tia/src/lib.rs` §9.
//! 6. 7800 Development Wiki,
//!    [SNES2Atari](https://7800.8bitdev.org/index.php/SNES2Atari),
//!    revision 1002 (2023-02-01).
