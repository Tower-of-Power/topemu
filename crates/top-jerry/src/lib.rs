// SPDX-License-Identifier: MPL-2.0
//! Atari Jaguar **Jerry**: DSP host window, timers, interrupt controller,
//! synchronous (I²S) and asynchronous serial ports, joystick and GPIO
//! decodes, and the wave ROM aperture. The board attaches the DSP and the
//! immutable ROM.
//!
//! # Used in
//!
//! Every Atari Jaguar console (NTSC and PAL), with or without the Jaguar CD
//! unit. `CoJag` arcade boards use the same chip with different wiring and are
//! out of scope. The manuals describe silicon "revision code 2" \[1].
//!
//! Scope limits. The DSP processor (ISA, pipeline, `D_*` bit semantics,
//! local RAM) belongs to `top-jrisc` (issue #545). Controller protocols and
//! the cartridge EEPROM command set belong to issue #571. Bus arbitration and
//! access cost belong to `top-core::jag::bus` (#541), clock ratios and Tom's
//! interrupt registers to the system spec (#537), and the CD unit (Butch,
//! serial data order, drive speed) to `top-butch` (#562).
//!
//! # Overview
//!
//! Jerry owns the 64 KiB window `$F10000..$F1FFFF` as a 16-bit port
//! (official \[1] p.17, p.83). It runs on the system clock: 26,590,906 Hz
//! NTSC, 26,593,900 Hz PAL (single-source (Virtual Jaguar)
//! \[5] `src/core/jaguar.h:60-61`; the exact ratios are #537's). It contains:
//!
//! - the DSP, a second RISC processor, with its registers, 8 KiB of RAM and
//!   the wave ROM in one window (official \[1] pp.97-98);
//! - two programmable timers, a six-source interrupt controller with one
//!   output (`DINT`) to Tom, and three clock-synthesis dividers;
//! - a synchronous serial port that feeds the console's audio DAC and
//!   receives the CD unit's data, an asynchronous serial port, the joystick
//!   decodes and six general-purpose I/O decodes (official \[1] p.83).
//!
//! Audio output is the serial stream. Jerry does not filter or mix it.
//!
//! # Register / port map
//!
//! ```text
//! address  dir  name      bits
//! $F10000  W    JPIT1     15:0 timer 1 pre-scaler N
//! $F10002  W    JPIT2     15:0 timer 1 divider M
//! $F10004  W    JPIT3     15:0 timer 2 pre-scaler N
//! $F10006  W    JPIT4     15:0 timer 2 divider M
//! $F10010  W    CLK1       9:0 processor clock divider   (reset 1)
//! $F10012  W    CLK2       9:0 video clock divider       (reset 0)
//! $F10014  W    CLK3       5:0 chroma divider, 15 osc enable (reset $3F)
//! $F10020  R    JINTCTRL   5:0 pending: 0 EXT 1 DSP 2 TIM1 3 TIM2 4 ASI 5 SSI
//! $F10020  W    JINTCTRL   5:0 enables, 13:8 clear pending (same order)
//! $F10030  RW   ASIDATA    7:0 data; 15:8 read as 0
//! $F10032  W    ASICTRL   14 TXBRK 6 CLRERR 5 RINTEN 4 TINTEN
//!                          3 RXIPOL 2 TXOPOL 1 PAREN 0 ODD
//! $F10032  R    ASISTAT   15 ERROR 14 TXBRK 13 SERIN 11 OE 10 FE 9 PE
//!                          8 TBE 7 RBF 5:0 copy of ASICTRL 5:0
//! $F10034  RW   ASICLK    15:0 baud divider N
//! $F10036  R    JPIT1      live pre-scaler count
//! $F10038  R    JPIT2      live divider count
//! $F1003A  R    JPIT3      live pre-scaler count
//! $F1003C  R    JPIT4      live divider count
//!
//! $F14000  RW   JOYSTICK  W: 15 output enable, 8 see note 24, 7:0 latch
//!                         R: 16 joystick inputs (bit 0 also EEPROM DO)
//! $F14002  R    JOYBUTS    3:0 button inputs, 4 video standard, 7 zero
//! $F14800..$F14FFF  GPIO0  CD interface decode; cartridge EEPROM DI/clock
//! $F15000..$F15FFF  GPIO1  DMA acknowledge decode; cartridge EEPROM CS
//! $F16000..$F16FFF  GPIO2  cartridge
//! $F17000..$F177FF  GPIO3  unused
//! $F17800..$F17BFF  GPIO4  unused
//! $F17C00..$F17FFF  GPIO5  paddle interface (early boards only)
//!
//! $F1A100..$F1A123  DSP control (D_FLAGS, D_MTXC, D_MTXA, D_END, D_PC,
//!                   D_CTRL, D_MOD, D_REMAIN/D_DIVCTRL, D_MACHI); see #545
//! $F1A140  W    DAC1      15:2 left PWM DAC
//! $F1A144  W    DAC2      15:2 right PWM DAC
//! $F1A148  W    LTXD      15:0 first transmit word ("R_DAC", note 17)
//! $F1A14C  W    RTXD      15:0 second transmit word ("L_DAC", note 17)
//! $F1A148  R    LRXD      15:0 first receive word
//! $F1A14C  R    RRXD      15:0 second receive word
//! $F1A150  W    SCLK       7:0 serial clock divider N
//! $F1A150  R    SSTAT      1 "left", 0 word strobe level
//! $F1A154  W    SMODE      5 EVERYWORD 4 FALLING 3 RISING 2 WSEN
//!                          1 reserved (MODE32) 0 INTERNAL
//! $F1B000..$F1CFFF  DSP local RAM (8 KiB)
//! $F1D000..$F1DFFF  wave ROM (read only)
//! ```
//!
//! Addresses of 32-bit registers in the DSP window are the address of the
//! long word; on the 16-bit port the significant half is at address + 2
//! (official \[1] p.91).
//!
//! # Behaviour and quirks
//!
//! ## DSP host window
//!
//! 1. Other bus masters see `$F1A000..$F1FFFF` as 16-bit memory. A 32-bit
//!    access is two 16-bit transfers, low address first (official \[1]
//!    p.100). 68000 `clr.l` and `move.l <ea>,-(An)` transfer in another order
//!    and do not work on DSP registers and RAM (official \[2] p.6).
//! 2. Slave reads from DSP space are valid only with Tom's `IOSPEED` at its
//!    6-clock setting (JERRY bug 2) \[1] p.141 (official). Whether a wrong
//!    setting returns bad data in the model is the bus spec's decision; the
//!    reference always returns valid data (single-source (Virtual Jaguar)).
//!    This cut ignores host byte writes to DSP control and RAM (U-2859).
//! 3. `D_CTRL` carries the host handshake: bit 0 starts the DSP; writing bit
//!    1 makes the DSP raise Jerry source 1 (`DSP`); writing bit 2 raises DSP
//!    interrupt 0 (`CPU`). Bits 1 and 2 are strobes and read back as 0
//!    (consensus \[5] `src/jerry/dsp.c:1352`, \[6]).
//!    The reference latches DSP interrupt 0 only while the DSP is running,
//!    otherwise the request is lost (single-source (Virtual Jaguar)).
//!    `top-jrisc` owns that latch and its unknown (U-2830).
//! 4. DSP interrupts from Jerry: 1 serial port, 2 timer 1, 3 timer 2,
//!    4 external 0, 5 external 1 (official \[1] p.98). They latch in the DSP
//!    and are gated by DSP flags, not by `JINTCTRL` (consensus \[5]
//!    `src/jerry/jerry.c:275`, \[6] `jaguar_a.cpp:293`).
//!
//! ## Timers
//!
//! 5. Each timer is two down counters in series. The pre-scaler divides the
//!    system clock by N + 1 and the divider divides that by M + 1, so the
//!    period is `(N+1)*(M+1)` system clocks and the timer reloads itself
//!    (official \[1] pp.85-86). The pre-scaler runs at the full system
//!    clock, not the 68000 clock (consensus \[5] `jerry.c:240`, \[6]).
//! 6. Writing a register presets the counters, so a write restarts the
//!    period from the write (official \[1] p.85; consensus). With N and M
//!    both zero the timer is stopped; with either nonzero it runs
//!    (consensus \[5] `jerry.c:240-269`, \[6] `jaguar_a.cpp:272`, U-2856).
//!    Nothing fires after reset until a register is written; the reference
//!    holds `$FFFF` in all four (single-source (Virtual Jaguar)).
//! 7. The read addresses return the live counts (official \[1] pp.85-86).
//!    With `k` clocks left in the period (`1..=(N+1)*(M+1)`), the divider
//!    reads `(k-1)/(N+1)` and the pre-scaler `(k-1)%(N+1)`; a stopped timer
//!    reads its programmed values (single-source (Virtual Jaguar)
//!    \[5] `jerry.c:319`; MAME does not model readback).
//! 8. Byte writes to `$F10000..$F10007` are ignored (single-source (Virtual
//!    Jaguar)). The manual's write address for `JPIT4` in one table
//!    (`$F10002`) is a misprint; it is `$F10006` \[2] p.71, \[5].
//! 9. `CLK1..CLK3` program the external clock synthesis (official \[1]
//!    pp.83-85). They are stored and do not change emulated clocks
//!    (consensus \[5] \[6]).
//!
//! ## Interrupt controller
//!
//! 10. `JINTCTRL` is split: a write sets the six enables from bits 5:0 and
//!     clears pending latches where bits 13:8 are 1; a read returns the
//!     pending latches (official \[1] pp.86-87; consensus). Timer, DSP,
//!     UART and serial (source 5) events latch only while their enable is
//!     set; the external source latches regardless (single-source (Virtual
//!     Jaguar) \[5] `jerry.c:275`, `src/cd/cdrom.c:1098`; the reference
//!     never raises source 5, so its gating follows the others; MAME latches
//!     every source regardless \[6] `jaguar_a.cpp:293`; U-2850). A byte
//!     write to `$F10020` clears latches, to `$F10021` sets the enables.
//! 11. `DINT` is asserted while any latched source is enabled. It reaches
//!     two places: Tom's interrupt 4 (`JERRY`) towards the 68000 IPL 2, and
//!     GPU interrupt 1 (official \[1]; Tom's side is #537 and #545). Each has
//!     its own enable and latch, so a handler clears Jerry and the taker's
//!     latch. Leaving an enabled Jerry source pending keeps DINT asserted.
//!     Tom detects its rising edge and the level-2 CPU acknowledge releases
//!     its CPU request independently, per S-JAG-SYS note 7 and ADR-0035
//!     (U-2805). The reference also gates
//!     the *latching* of timer events on Tom's enable; this spec does not
//!     adopt that: Jerry's latch depends only on Jerry's enable (U-2850).
//!     It also wires only the CD request to the GPU; the manual's wiring of
//!     every source to `DINT` is the contract.
//! 12. External source 0 is a rising edge on `EINT[0]` (official \[1] p.86),
//!     driven by the CD unit (\[5] `src/cd/cdrom.c:1098`).
//! 13. **Redirected serial interrupt.** Because `DINT` also feeds GPU
//!     interrupt 1, software can have the GPU service a Jerry source without
//!     the 68000 or the DSP. The CD BIOS read routine does this, and Atari
//!     warns that its GPU handler cannot tell sources apart, so no other
//!     `JINTCTRL` enable may be set while it is armed (official \[3] p.7).
//!     That manual calls the source Jerry's I²S interrupt (enable 5); the
//!     reference delivers the CD unit's request as external source 0
//!     (enable 0) (divergence, U-2853). For the initial contract, use
//!     EINT0 for Butch FIFO/DSA service per #562 and ADR-0035. Serial
//!     shifter events retain their independent SSI source 5.
//!
//! ## Synchronous serial port (I²S)
//!
//! 14. **Clock ownership.** With `INTERNAL` set Jerry is master and drives
//!     the serial clock and word strobe; cleared, both are inputs from the
//!     attached device (official \[1] p.90). Master clock is
//!     `system/(2*(N+1))`, N = `SCLK` (official \[1] p.91, \[2] p.72). The
//!     strobe is high 16 clocks and low 16, so a stereo frame lasts
//!     `64*(N+1)` system clocks and the sample rate is that reciprocal
//!     (official \[1] p.91; consensus \[5] `jerry.c:356`, \[6]
//!     `jaguar_a.cpp:410`). N = 8 gives about 46.2 kHz NTSC.
//! 15. The CD boot ROM leaves `SMODE` = `$15` (master, strobe, falling edge);
//!     a DSP program reading the CD sets `$14` (the same without
//!     `INTERNAL`) and restores `$15` afterwards (official \[3] p.7). As
//!     slave the frame clock comes from the CD unit: 44,100 frames per
//!     second at single speed and for CD-DA, and 88,200 for 2× data per
//!     ADR-0035 (U-2867). Butch and the mechanism own that cadence. With no
//!     device driving the pins a slave port sees no edges and raises no
//!     interrupt.
//! 16. **Frame format.** The mode described is 16-bit I²S: MSB first, the
//!     strobe leads the data by one bit, data and strobe change on the
//!     falling clock edge and are sampled on the rising edge. Extra clocks
//!     carry zeros; missing clocks read as zero bits (official \[1]
//!     pp.90-91). `LTXD`/`RTXD` are holding registers copied to the shifter
//!     once per half frame: `RTXD` after the rising strobe edge, `LTXD`
//!     after the falling edge. `LRXD` takes the word of the high half, which
//!     the CD unit sends first and `SSTAT` calls "left", and `RRXD` the word
//!     of the low half. Atari's table lists the update edges the other way
//!     round (\[1] p.92), but the retail CD boot code interrupts on the
//!     falling edge and matches the disc's `ATRI` marker as `RRXD:LRXD`,
//!     with `RRXD` one word older, and its player copies `LRXD` to the left
//!     DAC of note 17 (black-box observation). The shifter publishes
//!     the completed receive word after sampling its trailing bit on the
//!     following rising bit clock (phase choice, U-2851). A second write before
//!     the copy replaces the first; with no write the last value is sent
//!     again (single-source (Virtual Jaguar) \[5] `src/jerry/dac.c:251`).
//!     A 16-bit write to either half of the long word reaches the register
//!     (single-source (Virtual Jaguar) \[5] `dac.c:438`).
//! 17. **Channel wiring.** Atari's table names `$F1A148` `R_DAC` and
//!     `$F1A14C` `L_DAC` and says right and left are swapped on purpose
//!     \[2] p.72. So on the console's DAC `$F1A148` (`LTXD`) is the **right**
//!     speaker and `$F1A14C` (`RTXD`) the **left** (official; MAME agrees
//!     \[6] `jaguar_a.cpp:444`; Virtual Jaguar outputs `$F1A148` on the left
//!     \[5] `dac.c:251`; U-2852).
//! 18. `MODE32` (bit 1) sends 32-bit words framed by the rising strobe edge
//!     \[1] pp.91-92; the later manual marks the bit reserved, set to zero
//!     \[2] p.72. Not modelled: store the bit and behave as 16-bit mode.
//! 19. **Interrupts.** `RISING` and `FALLING` raise the port interrupt on
//!     those strobe edges and `EVERYWORD` at the MSB of every word
//!     (official \[1] pp.91-92). `RISING` comes at frame start, `FALLING`
//!     half a frame later. With no enable bit set there is no interrupt
//!     (the reference ignores the three bits and interrupts once per frame,
//!     single-source (Virtual Jaguar); the manual wins). The request goes to
//!     DSP interrupt 1 and Jerry source 5.
//! 20. Writing `SCLK` restarts the frame; the first interrupt comes a full
//!     frame later, never inside the store (single-source (Virtual Jaguar)
//!     \[5] `jerry.c:356`).
//! 21. `SSTAT` bit 0 is the word strobe pin (official \[1] p.92): high in the
//!     first half of a frame, low in the second. Bit 1 tracks the word in
//!     transfer in `MODE32`; it reads 0 here. Do not use bit 0 as a data
//!     ready flag (official \[2] p.73). Phase and reset values: U-2851.
//! 22. The PWM DACs at `$F1A140/4` take their pulse rate from timer 1's
//!     pre-scaler and stay idle until it is programmed (official \[1] p.88).
//!     The console's audio goes through the serial port, so writes are
//!     accepted and produce no sound (consensus \[5] \[6], U-2854).
//!
//! ## Audio output contract (`TopEmu` choice, ADR-0005 §4)
//!
//! 23. Jerry emits, for each serial frame, the pair held for that frame with
//!     the frame's exact start time, mapped to speakers by note 17, as signed
//!     16-bit values. This frame-start projection takes both holding registers
//!     at the rising strobe. The pin shifter still copies each half separately.
//!     It does this in master and slave mode. The pair is held
//!     until the next frame; with no frame clock the last pair holds. Silence
//!     is the value at power-on. `top-audio` projects this piecewise-constant
//!     signal onto the 48,000 Hz grid anchored at power-on: each output frame
//!     is the exact integer average of the signal over its interval, with one
//!     final saturation. `SCLK` changes take effect at their own time, so the
//!     rate may change mid-field. The unfinished interval and held pair are
//!     machine state. No host rate, field length or interpolation policy
//!     enters. The analogue stage is not modelled. (Virtual Jaguar
//!     interpolates linearly; that is a host choice, not hardware.)
//! 24. `JOYSTICK` write bit 8 is described by both emulators' register notes
//!     as an audio enable; neither mutes on it and neither manual lists it.
//!     Do not mute (consensus \[5] `src/jerry/joystick.c:306`, \[6]
//!     `jaguar.cpp:731`; U-2854).
//!
//! ## Asynchronous serial port (`JagLink` / `CatBox`)
//!
//! `JagLink` cables and the `CatBox` expansion use these two pins; they add
//! no register.
//!
//! 25. Baud rate is `system/(16*(N+1))`, N = `ASICLK` (official \[1] p.93).
//!     A character is start, 8 data bits LSB first, a parity slot and stop,
//!     11 bit times. With `PAREN` clear the slot carries the value of `ODD`
//!     (official \[1] pp.93-94).
//! 26. Both directions are double buffered. `TBE` means the holding register
//!     is free; `RBF` is set when a character arrives and cleared by reading
//!     `ASIDATA`. `ERROR` is the OR of `PE`, `FE`, `OE`; `CLRERR` clears
//!     them. A character arriving while `RBF` is set raises `OE`
//!     (official \[1] pp.94-95); the old byte is kept and the new one lost
//!     (single-source (Virtual Jaguar) \[5] `src/jerry/uart.c:222`).
//! 27. Receive events (errors, `RBF`) with `RINTEN`, and `TBE` with `TINTEN`,
//!     raise Jerry source 4 (official \[1] p.93). The reference raises the
//!     transmit request only on the edge where the holding register empties
//!     into the shifter (single-source (Virtual Jaguar) \[5] `uart.c:198`,
//!     U-2857).
//! 28. `SERIN` shows the input pin; with nothing connected it reads 1 (idle)
//!     and no character arrives, while transmission still takes its full time
//!     (single-source (Virtual Jaguar) \[5] `uart.c:247`). `TXBRK` holds the
//!     output active; `TXOPOL` and `RXIPOL` invert the pins (official \[1]
//!     p.94).
//! 29. Silicon bug: a start bit seen at one phase of the divide-by-16 counter
//!     is shifted in twice, moving the byte left one bit (official \[2] p.6).
//!     No reference models it; do not model it (U-2857).
//!
//! ## Joystick, GPIO and EEPROM pins
//!
//! 30. `JOYSTICK` bit 15 enables the eight output drivers (cleared by reset)
//!     and bits 7:0 are latched on write; inputs are pulled up, so pressed or
//!     asserted reads 0. With outputs disabled the controller lines read
//!     high. Row-latch and EEPROM DO readback follow S-JAG-IO (#571), which
//!     owns the complete word, including port-device selection and buttons.
//! 31. A general-purpose decode asserts for reads and writes of its range;
//!     Jerry provides no data for it (official \[1] p.96).
//! 32. Cartridge EEPROM pins: data out is bit 0 of a `$F14000` read; each
//!     accepted access to the cartridge's GPIO0 strobe clocks once, and a
//!     write drives data in from bit 0 for that clock. The cartridge's GPIO1
//!     strobe cycles chip select (consensus \[5] `src/jerry/eeprom.c:99-160`,
//!     \[6] `jaguar.cpp:1087-1120`). S-JAG-IO (#571) owns exact strobe
//!     addresses, lane eligibility and the 93Cxx protocol.
//! 33. `LP0`/`LP1` share button inputs and latch Tom's light-pen counters
//!     (official \[1] p.95).
//!
//! ## Wave ROM: a firmware role, not code
//!
//! 34. 4 KiB of the address space holds eight tables of 128 signed 16-bit
//!     values, sign-extended to 32-bit big-endian words (2 KiB of
//!     significant data) (official \[1] p.98). In order from `$F1D000`, each
//!     `$200` long: `TRI`, `SINE`, `AMSINE`, `SINE12W`, `CHIRP16`, `NTRI`,
//!     `DELTA`, `NOISE`. Writes are ignored (single-source (Virtual Jaguar)).
//! 35. Six tables follow formulas. With `u` = 1..=128 (entry `u-1`), results
//!     truncated toward zero, `s(x) = sin(2*pi*x/128)`, compared against the
//!     dump of note 36 (measured by this research, host double precision):
//!
//!     ```text
//!     TRI      d = u-32 (u<=64) or 96-u; 0 if d=0, else sign(d)*(512|d|-1)   128/128
//!     SINE     32767 * s(u)                                                  128/128
//!     AMSINE   32767 * s(u) * u / 100                                        128/128
//!     SINE12W  16383.5 * (s(u) + s(2u))                                      128/128
//!     CHIRP16  32767 * sin(2*pi * u*(128+15u) / 16384)                       127/128
//!     DELTA    max(0, 32767 - 8192*|u-64|)                                   128/128
//!     NTRI     TRI plus an unexplained residual                              none
//!     NOISE    no definition found                                           none
//!     ```
//!
//!     The `CHIRP16` miss is entry 68, one unit off. `NTRI` and `NOISE` are
//!     256 values with no known generator, so the ROM **cannot** be produced
//!     from a verified mathematical definition (U-2855).
//! 36. Decision: the wave ROM is a required **firmware role**, supplied by
//!     the user and identified by hash: 4096 bytes, SHA-1
//!     `58117e11fd6478c521fbd3fdbe157f39567552f0`, CRC32 `7a25ee5b` (MAME
//!     `jagwave.rom` \[6] `jaguar.cpp:1918`; Virtual Jaguar's built-in table
//!     \[5] `src/jerry/wavetable.c:20` is byte-identical). A missing or
//!     different file gets a diagnostic. No table bytes and no partial
//!     synthesis are part of the default machine. The family ADR requires
//!     the wave ROM before power-on in both profiles (ADR-0035).
//!
//! # Known unknowns
//!
//! - U-2850: do disabled sources set `JINTCTRL` pending bits?
//! - U-2851: `SCLK`/`SMODE` reset values and word-strobe phase.
//! - U-2852: which speaker `$F1A148` drives.
//! - U-2853: which Jerry source the CD BIOS GPU handler takes.
//! - U-2854: PWM DACs and the `JOYSTICK` audio-enable bit on retail boards.
//! - U-2855: origin of `NTRI`, `NOISE` and the chirp outlier; ROM revisions.
//! - U-2856: timer zero values, restart and readback phase.
//! - U-2857: UART transmit-interrupt condition and the start-bit bug phase.
//! - U-2858: Idle UART launch timing and baud stores during transmission.
//! - U-2859: DSP host byte writes to the halfword latch and SRAM.
//! - U-3700: UART control, UART baud and serial input pin reset values.
//!
//! # References
//!
//! 1. Atari, *Jaguar Technical Reference Manual, Tom & Jerry*, revision 8,
//!    28 February 2001 (M. Brennan, T. Dunn, J. Mathieson). Public developer
//!    documentation; copy from
//!    <https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf>. Page
//!    numbers are the printed ones, including the bug list (p.141).
//! 2. Atari, *Jaguar Software Reference Manual*, version 2.4, 7 June 1995,
//!    and its *Hardware Bugs & Warnings* section, 26 April 1995; scans in
//!    `SoftRef.pdf` and `HWBugs.pdf` inside
//!    <https://www.hillsoftware.com/files/atari/jaguar/jagdox.zip>.
//! 3. Atari, *Jaguar CD-ROM* developer manual, 15 June 1995; `CD-ROM.pdf`
//!    in the archive of \[2].
//! 4. Project issues #537, #541, #545, #562, #571, #575.
//! 5. Virtual Jaguar libretro v3.16.0, commit
//!    `128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`,
//!    <https://github.com/libretro/virtualjaguar-libretro>.
//! 6. MAME, commit `492ba87b59b1c76884736f05c209c36cf4d59270`,
//!    `src/mame/atari/jaguar.cpp`, `jaguar_a.cpp`,
//!    <https://github.com/mamedev/mame>.
//!
//! Provenance: written by a research agent that read \[5] and \[6]; it does
//! not implement this component.

#![no_std]
#![forbid(unsafe_code)]

mod peripheral;
mod serial;

pub use peripheral::{ChipSelect, DspIrqs, Jerry, Sample, chip_select};
pub use serial::{SerialInput, SerialOutput, SerialRun};

#[cfg(test)]
mod tests;
