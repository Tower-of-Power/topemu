// SPDX-License-Identifier: MPL-2.0
//! Toshiba TMP95C061 (TLCS-900/H) — internal peripherals and SNK console connections.
//!
//! # Used in
//!
//! Neo Geo Pocket (K1GE) and Neo Geo Pocket Color (K2GE). The discrete
//! TMP95C061 is the programming model for the integrated part. The console
//! adds a clock divider, battery-backed calendar and system I/O \[2]\[3]\[4].
//! Firmware observations below are for the Color image \[4] only.
//!
//! # Overview
//!
//! The interrupt controller arbitrates pin changes, timer events, serial
//! traffic and conversion results. A request can cause a CPU exception or
//! move one DMA unit. Timer outputs can change without either happening.
//! Toshiba calls the oscillator frequency fc. On the discrete part a state
//! spans two fc periods (official \[1] pp. 16, 156). Here a **master tick**
//! is one 6.144 MHz board clock (consensus \[2]\[3]), or two ticks on the
//! [system](super) 12.288 MHz scheduler grid (item 12). CPU states scale
//! with gear (item 16). For serial, watchdog and warm-up only, provisionally
//! count one fc period per master tick. Timer taps and ADC have separate
//! console timings (items 7 and 12).
//!
//! # Register / port map
//!
//! Generic MCU, hex byte addresses $000000–$00007F. Official \[1] pp. 29–58,
//! 95–101, 126–132, 173–187. Reset shows implemented bits, with unused bits
//! omitted or padded with zero. It describes latches, not pin voltages.
//! `x` means indeterminate, `–` a command or external input. Words are low
//! byte first. Omitted addresses are unassigned. Avoid read-modify-write
//! on W or mixed command registers. Neither W nor a reserved slot implies
//! a defined read value (console fallback below).
//!
//! ```text
//! Addr   Access Reset       Register and fields (bits high to low unless noted)
//! 01     RW     00          P1, D15..8 in 16-bit bus mode
//! 04     W      00          P1CR
//! 06     RW     FF          P2, output only, A23..16
//! 09     W      00          P2FC
//! 0D     RW     3D          P5.5..2 R/W, BUSAK, BUSRQ, HWR and bit 0 RDE
//! 10–11  W      00 00       P5CR, P5FC (bits 5..2)
//! 12     RW     3B          P6.5..0 output, REFOUT/RAS/CS3 or CAS/CS2/CS1/CS0
//! 13     RW     FF          P7, high PG1 and low PG0
//! 15–17  W      00 each     P6FC, P7CR, P7FC
//! 18     RW     3F          P8.5..0 SCLK1 RX1 TX1 CTS0/SCLK0 RX0 TX0
//! 19     R      –           P9.3..0 AN3..0
//! 1A–1B  W      00 00       P8CR, P8FC (FC mask 2D)
//! 1E     RW     0F          PA.3..0 TO3 TO1 TI0 WAIT
//! 1F     RW     FF          PB.7..0 INT0 TO6 TI7 TI6 TO5 TO4 TI5 TI4
//! 20     RW     00          TRUN prescaler:7, timer enables:5..0
//! 22–23  W      xx xx       TREG0, TREG1
//! 24     RW     00          T01MOD mode:2 PWM:2 clock1:2 clock0:2
//! 25     RW/W   00          TFFCR FF3/FF1 command pairs read 11 (read CC)
//! 26–27  W      xx xx       TREG2, TREG3
//! 28     RW     00          T23MOD as for 24
//! 29     RW     00          TRDC buffer TREG2:1, TREG0:0
//! 2C–2F  W      00 each     PACR, PAFC (0C), PBCR, PBFC (4C)
//! 30–33  W      xxxx xxxx   TREG4, TREG5
//! 34–37  R      xxxx xxxx   CAP1, CAP2
//! 38     RW/W   20          T4MOD FF5 triggers, software capture, capture, clear, clock
//! 39     RW/W   00          T4FFCR FF5/FF4 commands read 11 (read C3)
//! 3A     RW     00          T45CR PG1/0 triggers:3..2, TREG6/4 buffers:1..0
//! 3C–3F  RW     FF each     MSAR0, MAMR0, MSAR1, MAMR1
//! 40–43  W      xxxx xxxx   TREG6, TREG7
//! 44–47  R      xxxx xxxx   CAP3, CAP4
//! 48     RW/W   20          T5MOD as for 38 without FF5
//! 49     RW/W   00          T5FFCR FF6 command reads 11 (read 03)
//! 4C–4D  W/RW   0x 0x       PG0REG, PG1REG output nibble / shift nibble
//! 4E     RW     00          PG01CR PG1/PG0 write width, direction, step, enable
//! 50/54  R/W    xx          SC0BUF/SC1BUF receive/transmit
//! 51/55  R/RW   x0000000b   SC0CR/SC1CR RB8, parity, errors, clock
//! 52/56  RW     x0000000b   SC0MOD/SC1MOD TB8, CTS0 only, RXE, wake, mode, source
//! 53/57  RW     00          BR0CR/BR1CR clock:5..4, divisor:3..0
//! 58     RW     00          ODE open drain TX1:1, TX0:0
//! 5A     RW     00          DREFCR dummy, interval:3, width:3, refresh
//! 5B     W/RW   80          DMEMCR release self-refresh:7, bus/mux/access:5..0
//! 5C–5F  RW     FF each     MSAR2, MAMR2, MSAR3, MAMR3
//! 60–67  R      x each      ADREG0..3, ten result bits above six constant ones
//! 68–6C  W      00 00 10    B0CS..B3CS, BEXCS enable/mode/width/waits
//!               00 00
//! 6D     R/RW   00          ADMOD end busy repeat scan slow start channel:2
//! 6E     RW     80          WDMOD enable period:2 warm standby:2 reset drive
//! 6F     W      –           WDCR service/disable command
//! 70–7A  RW/W   00 each     INTE pairs below, request:1 level:3 per nibble
//! 7B     W      00          IIMC INT0 enable:2, level:1, extra NMI edge:0
//! 7C–7F  W      00 each     DMA0V..DMA3V start selector:4..0
//! ```
//!
//! For P2FC and P5 the register figures on pp. 33 and 36 and the summary
//! on pp. 175–176 take precedence over conflicting prose on pp. 32 and 34.
//! `SCnMOD` reset uses the conservative TB8 indication in the summary on
//! p. 182 (p. 126 instead gives zero). For T2 use pp. 71, 77 over the
//! stray TI2 label on p. 178. The programmable polarity and direction
//! fields above are independent of any BIOS initialization \[1]\[4].
//!
//! Interrupt register lookup \[1] pp. 10–12, 17–21, 184–185 (official).
//! Each entry gives source, offset from $FFFF00 and DMA selector in hex.
//! The vector slot contains a handler address. A dash excludes DMA.
//!
//! ```text
//!         low nibble       high nibble
//! 70      INT0    28 0A    INTAD   70 1C
//! 71      INT4    2C 0B    INT5    30 0C
//! 72      INT6    34 0D    INT7    38 0E
//! 73      INTT0   40 10    INTT1   44 11
//! 74      INTT2   48 12    INTT3   4C 13
//! 75      INTTR4  50 14    INTTR5  54 15
//! 76      INTTR6  58 16    INTTR7  5C 17
//! 77      INTRX0  60 18    INTTX0  64 19
//! 78      INTRX1  68 1A    INTTX1  6C 1B
//! 79      INTTC0  74 –     INTTC1  78 –
//! 7A      INTTC2  7C –     INTTC3  80 –
//! fixed   NMI     20 –     INTWD   24 –
//! ```
//!
//! SWI 0..7 occupy $00..1C in steps of four, with reset sharing $00 and
//! undefined instruction sharing $08. $3C and $84..FC are reserved \[1]
//! p. 12. The console alarm uses $28. Do not assign it to $3C \[3]\[4].
//!
//! ## Console extensions
//!
//! These registers share the low I/O page, outside Toshiba's $00–7F.
//! Addresses are hex. Parenthesized numbers in the tables identify
//! references. Reset observations are model defaults or BIOS actions,
//! never assumed silicon power-on values. Firmware accesses are official
//! for that image alone. Use single-source (ares) \[2] for emulated defaults
//! and readback where the references differ. For example, MAME sends both
//! main PSG addresses to one port and gates writes on $B8/$B9 \[3].
//!
//! ```text
//! Addr   Access   Console function                                    Evidence
//! 80     RW       clock gear bits 2..0, ares initializes to 4         (2,4)
//! 90     RW       RTC control bit 0 run, bit 1 alarm arm              (2 bit 0, 4)
//! 91–96  RW       BCD year, month, day, hour, minute, second          (2–5)
//! 97     RW       weekday low, year phase high                        (2,4,5)
//! 98–9B  W seen   alarm day of month, hour, minute, weekday           (4)
//! A0–A3  W        PSG right/left, DAC right/left                      (2,3)
//! B0     R        bits 0..6 up down left right A B Option, active high (2,3)
//! B1     R        bits 0..2 power released, backup OK, link idle      (2–4,7)
//! B2     RW       bit 0 RTS, high blocks peer                         (2,4,7)
//! B3     RW       bit 2 power NMI gate, ares starts disabled          (2–4)
//! B4–B7  RW       ares byte latches, power sequencing use              (2–4)
//! B8     W        55 PSG, AA DAC path in ares                         (2,3)
//! B9     W        55 reset and run Z80, AA stop, initially stopped    (2,3)
//! BA     W        any write strobes Z80 NMI                           (2,3,5)
//! BC     RW       bidirectional byte shared with Z80 $8000            (2,3,5,6)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Request and acknowledgement.** Each source has one pending latch.
//!    Multiple events coalesce. Masking prevents service and leaves the latch
//!    intact. Read bits 3 and 7 for pending. Write zero there to clear, one
//!    to preserve. The level fields are write-only. ares reads them as zero,
//!    MAME returns stored levels (single-source (ares) \[2]\[3], U-1313).
//!    Reset and accepted vector fetch clear the request. RETI restores SR
//!    and PC and decrements INTNEST. Clearing during vector fetch can select
//!    the fallback $28 vector, hence Toshiba's DI-before-clear warning
//!    (official \[1] pp. 11, 17, 22). Acknowledging a latch does not itself
//!    deassert an external wire.
//! 2. **Priority.** Pick the highest enabled level, then the lowest vector
//!    offset. Levels 0 and 7 disable ordinary requests. Levels 1..6 pass
//!    when at least IFF, including equality (EI 3 example and table on pp.
//!    9, 28 resolve ambiguous wording on p. 11). Reset/DI sets IFF=7.
//!    NMI and watchdog have fixed level 7. Save PC then SR on the system
//!    stack, raise IFF to min(level+1,7), increment INTNEST and load the
//!    vector. Requests arriving during entry are sampled after the first
//!    handler instruction. EI takes effect immediately on this part
//!    (official \[1] pp. 9–12, 17). Mednafen's direct calls via the game
//!    table in RAM bypass the firmware \[5].
//! 3. **External sensitivity.** NMI falls, or accepts both edges if IIMC.0
//!    is set. INT0 needs IIMC.2 and detects rising edges unless IIMC.1
//!    selects high level. INT5/7 rise. INT4/6 rise except in capture
//!    mode 2 of T4/T5 respectively, where they fall (official \[1] p. 20).
//!    In level mode ares retains pending on acceptance while asserted,
//!    but software clear removes it and a static line creates no fresh
//!    edge. MAME follows line changes and clears on service (single-source
//!    (ares) \[2]\[3], U-1313). PB input setup applies to the
//!    discrete pins. See the console routes below for the integrated part.
//! 4. **Micro-DMA (HDMA).** Program channel 0..3 through CPU control
//!    registers before writing its start byte. DMAS and DMAD are 32-bit
//!    addresses with 24 external bits, DMAC a 16-bit count and DMAM an
//!    8-bit mode. LDC control IDs for channel n are $00, $10, $20 and
//!    $22 respectively plus 4n (consensus \[2]\[6]). These are separate
//!    from I/O addresses. A valid selector equals vector offset divided by
//!    four. Zero disarms the channel. A match routes the event at level 6
//!    regardless of the INTE level, including disabled. DI blocks it.
//!    Nonmaskable events precede HDMA, which precedes ordinary maskable
//!    service. Simultaneous HDMA requests use lowest channel first,
//!    including duplicate selectors. A duplicate remains shadowed until
//!    the earlier channel disarms.
//!    Official \[1] pp. 10, 12, 14–17, 21. ares can instead pick the smaller
//!    source vector across channels. MAME tests channels in order \[2]\[3].
//! 5. **One request, one unit.** Clear the request before the bus operation.
//!    No ISR for that occurrence, no frame, IFF or INTNEST change. DMAM bits
//!    1..0 select 1, 2 or 4 bytes (3 reserved). Bits 4..2 select, in order,
//!    destination increment/decrement, source increment/decrement, both
//!    fixed. Read then write and post-adjust only the selected address by
//!    width. $14 counts events by incrementing DMAS by one without bus data.
//!    Other encodings are reserved. Minimum costs are 8 states for byte or
//!    word, 12 for long, 5 for counter. Decrement DMAC once, wrapping from
//!    zero to $FFFF (initial zero means 65,536). At zero after decrement,
//!    clear `DMAxV` and pend `INTTCx` at its own programmable priority. Re-arm
//!    explicitly. Official \[1] pp. 10, 14–16, 21. Mednafen skips initial
//!    zero and directly enters a completion handler. RACE can also queue
//!    the original IRQ \[5]\[6].
//!    A reserved mode, or a read byte the board leaves unspecified, is
//!    fatal here: the board stops the run as unknown hardware, and the
//!    CPU/MCU pair left behind is never resumed or restored. A completed
//!    beat never repeats its bus effect (`TopEmu` policy, not hardware).
//! 6. **CPU ordering.** Resolve at the instruction boundary, run the winning
//!    DMA unit instead of issuing an opcode, then arbitrate again before
//!    issuing one. A now-eligible completion can therefore enter immediately.
//!    Single-source (ares) \[2], U-1314. MAME checks DMA after stepping timers
//!    at instruction end \[3]. Keep the accepted source separate from new
//!    arrivals during the unit. HDMA start cannot release HALT (official
//!    \[1] p. 23). ares checks requests before testing HALT, performs a
//!    matched transfer and clears HALT even without terminal count in
//!    every mode (single-source (ares) \[2]). It pends `INTTCx` on completion
//!    and tests it on the next arbitration, with the CPU already awake.
//!    Use the mode rules in item 14 instead (U-1314).
//! 7. **Timer clocks.** TRUN bit n enables counter n. Clearing it stops and
//!    zeroes that counter. Bit 7 runs the shared prescaler, clear stops and
//!    zeroes its phase. An external event needs no prescaler. For either
//!    pair, bits 1..0 select TI0 rising (T0 only, no source for T2), φT1,
//!    φT4, φT16. Bits 3..2 select lower compare, φT1, φT16, φT256 for
//!    the upper timer. The four taps divide fc by 8, 32, 128, 2048 on the
//!    discrete part (official \[1] pp. 71–84). **Console** periods in master
//!    ticks are 128, 512, 2048, 32768 from falling edges of divider bits
//!    6, 8, 10, 14 (single-source (ares) \[2], U-1312).
//!    MAME also uses a 128-tick base \[3].
//!    Mednafen starts at 256 except T2's first tap at 128. RACE uses a
//!    240 base \[5]\[6]. Do not substitute CPU gear for the timer divider.
//! 8. **T0/T1 and T2/T3.** Bits 7..6 choose the following modes (official
//!    \[1] pp. 74–91). TFFCR's lower/upper nibble controls FF1/3. Bit 0
//!    selects lower/upper match in independent mode, bit 1 enables automatic
//!    inversion. Bits 3..2 command invert, set, clear or hold. Outputs are
//!    TO1/3. TRDC bits 0/1 redirect lower TREG writes into buffers, otherwise
//!    both active and buffer update. Seed before enabling.
//!    - 0: Eight-bit up-counters compare after increment. Equality raises the
//!      matching INTT and clears that counter. Zero compares on wrap. An
//!      upper counter can count lower matches independently of CPU service.
//!    - 1: Lower overflow clocks upper regardless of its clock field. Write
//!      low then high, comparison suspended between writes. Only full equality
//!      resets the pair and raises the upper interrupt.
//!    - 2: PPG uses the lower counter with both compares. Each match toggles
//!      the enabled FF and raises its own IRQ. Upper match sets the period,
//!      clears the counter and commits buffered duty. No separate upper timer.
//!    - 3: PWM leaves upper available. Bits 5..4 values 1,2,3 set periods
//!      63,127,255. Lower duty must be nonzero and below period. Invert at
//!      duty and overflow. Overflow raises the lower IRQ, restarts the period
//!      and loads the buffer. ares also restarts on duty match \[2]. Follow
//!      the waveform on p. 88.
//! 9. **T4/T5.** A capture on the same external edge that clocks the
//!    counter latches the pre-edge count (provisional, U-1318). Each independent 16-bit up-counter has two compares
//!    (4/5 or 6/7) and two captures (1/2 or 3/4). MOD bits 1..0 select
//!    rising TI4/TI6 or φT1, φT4, φT16. Each equality raises its own INTTR.
//!    Bit 2 permits clear on second match, otherwise free-run. Second match
//!    also commits buffered first compare when T45CR.0/.1 is enabled.
//!    Write low then high. For interval use second compare for the period,
//!    for PPG toggle on both with first smaller, for external event counting
//!    read a capture. MOD bits 4..3 select no capture, respective rising
//!    edges of TI4/5 or TI6/7, both edges of the first input (rise then fall),
//!    or both edges of FF1. These measure input separation, pulse width
//!    or frequency against a known FF1 interval, respectively. Write zero
//!    to bit 5 to capture the current count into CAP1/3. FFCR bits 2..5
//!    enable inversion of FF4/6 on first and second compare then first
//!    and second capture respectively. Bits 1..0 command as above.
//!    FF5 uses T4MOD.6/.7 for compare 5 and capture 2,
//!    T4FFCR bits 7..6 for commands. These drive TO4/5/6 (official \[1]
//!    pp. 92–104, 179–180). Follow the paired captures on pp. 96, 99 over
//!    ares' TI5 to CAP1 and mixed CAP3/4 byte reads \[2].
//! 10. **Serial channels.** On each channel `SCnMOD` bits 3..2 choose
//!     synchronous 8-bit or UART 7/8/9-bit. UART source bits 1..0 select
//!     T2 match, baud generator, internal φ1 or reserved (use the register
//!     figures and T2 formula over the T0 mention on p. 136). `BRnCR` selects
//!     fc divided by 4,16,64,256 then by 2..15 or 16 for code 0 (avoid 1).
//!     MAME stops at code 0 \[3], contrary to p. 128.
//!     Run the prescaler. UART divides that by 16, synchronous output by 2.
//!     `SCnCR`.0 selects external synchronous clock, bit 1 falling instead of
//!     rising. No incoming edges means no external shift. Synchronous TX/RX
//!     requests follow the last shift. Official \[1] pp. 124–143.
//!     Console bit periods (provisional, unknown gear coupling, U-1320) in
//!     master ticks are `divider × divisor × 16` for generator UART and
//!     `divider × divisor × 2` for synchronous output (\[1] pp. 134–136).
//!     Thus `BR0CR`=$05 gives 320 ticks, matching SNK's official 19,200
//!     bit/s and firmware setup \[4]\[9]. For UART on φ1 use 32 ticks, on
//!     T2 use 16 match intervals. Take all three sources as independent
//!     of gear. External shifts follow the peer clock.
//! 11. **UART.** Start low, send least significant bit first, stop high.
//!     `SCnCR`.5 adds parity in 7/8-bit modes, .6 selects even. `SCnMOD`.7
//!     supplies the ninth bit, .5 enables RX, .4 filters nine-bit RX
//!     interrupts to ninth bit set. SC0MOD.6 lets high CTS stall the next
//!     frame. Writing `SCnBUF` starts TX when permitted. Request TX just
//!     before the last bit goes out. RX uses majority samples 7/8/9 of 16.
//!     Request RX at the stop midpoint (last data/parity midpoint for
//!     9 bits or 8 plus parity). An unread byte survives overrun. Reading
//!     `SCnBUF` clears RX pending. `SCnCR`.7 holds RB8 and reading CR clears
//!     overrun, parity and framing flags (bits 4..2). Framing may arrive a
//!     bit later than RX. Official \[1] pp. 126–145. ares' byte storage
//!     alone does not model these events \[2]. No peer supplies no RX frame.
//! 12. **ADC.** Set ADMOD.2 (reads zero) to start while idle. Select AN0..3
//!     with bits 1..0, or set .4 to scan from AN0 through that index. Busy
//!     is .6. Toshiba specifies 160 states per channel, 320 with .3 set
//!     on the discrete part (official \[1] pp. 149–152). Store the
//!     ten-bit result left-aligned at $60+2n. End of single or last scan
//!     channel clears busy, sets .7 and requests INTAD. Reading any result
//!     clears .7, high byte of an active channel also clears INTAD pending.
//!     Bit 5 repeats, clear to finish the conversion in progress. Toshiba
//!     advises masking INTAD during repeat (official \[1] pp. 148–152, 183).
//!     Console duration per channel is 160 master ticks with .3 clear or
//!     320 with .3 set, independent of gear (single-source (ares) \[2],
//!     U-1315). Multiply by channel count for a scan. ares samples only
//!     the selected channel even in scan. Follow Toshiba for scan order.
//!     Request once per completed sequence in repeat, as ares and MAME
//!     do for repeated single conversions \[2]\[3].
//! 13. **Watchdog.** Enabled at reset. WDMOD bits 6..5 choose 2^16, 2^18,
//!     2^20 or 2^22 fc periods. Overflow asserts INTWD and active-low
//!     watchdog output, internally wired to reset if .1 is set. Service
//!     with $4E to WDCR. To disable, clear WDMOD.7 then write $B1 to WDCR.
//!     Set .7 to re-enable. Official \[1] pp. 154–160, 181. Firmware uses
//!     this sequence \[4]. ares starts disabled and uses a fixed second
//!     independent of period selection \[2]. Use 65,536, 262,144, 1,048,576
//!     or 4,194,304 master ticks independent of gear (unknown, U-1316).
//!     A period change while running keeps the elapsed phase modulo the
//!     new period (provisional, U-1316).
//!     The example durations on p. 158 agree with pp. 155–157 despite
//!     the smaller exponents in the lower part of the figure.
//! 14. **HALT.** WDMOD bits 3..2 select the following states. Official
//!     \[1] pp. 23–28, 160, 181. Code 3 is unspecified. ares continues
//!     stepping peripherals in a common halt loop \[2]. Use the documented
//!     gates, with external domains tracked separately (U-1316).
//!     The following DMA rules are provisional (unknown, U-1314). Toshiba
//!     gives `INTTCx` ordinary maskable priority (\[1] p. 14) but omits it
//!     from the HALT release table (p. 28). In each mode an independent
//!     wake source such as INT0 keeps its own wake path.
//!     - 0 RUN: CPU in dummy cycles. Oscillator, ports, timers, pattern
//!       generation, serial, ADC, watchdog, DRAM and interrupt controller
//!       continue. An eligible HDMA match transfers one unit during RUN
//!       and leaves the CPU halted (\[1] pp. 23–24, 28). A serviceable
//!       `INTTCx` then wakes and vectors like any other enabled maskable
//!       interrupt. A masked completion stays pending without waking.
//!       INT0 can also wake masked.
//!     - 2 IDLE: oscillator and port state remain, system clock and clocked
//!       peripherals stop. Only NMI, INT0 and reset wake. Wake request is
//!       asynchronous, restart synchronous. An HDMA match performs no
//!       transfer and leaves the CPU halted. `INTTCx` cannot wake it
//!       (\[1] pp. 25, 28).
//!     - 1 STOP: oscillator also stops. Most pins float unless .0 retains
//!       drive. Only NMI, INT0 and reset wake. An HDMA match performs no
//!       transfer and leaves the CPU halted. `INTTCx` cannot wake it
//!       (\[1] pp. 26, 28). On interrupt wake, `WDMOD`.4 selects 2^14 or
//!       2^16 fc periods (0 or 1, official \[1] pp. 26, 158). Use 16,384
//!       or 65,536 master ticks independent of gear (unknown, U-1316).
//!       Reset bypasses warm-up. In all modes masked INT0 wake continues
//!       after HALT without vectoring. Re-arbitrate any retained requests
//!       only once the system clock runs again.
//! 15. **Pins and external bus.** CR bits select input (0) or output (1).
//!     FC selects alternate outputs with one. Inputs on P5/7/8/A/B start
//!     pulled up. P5.0 clear extends RD to internal accesses. PG0/1 can
//!     shift patterns to P7 from T0/1 or T2/3 respectively via T45CR.
//!     MSAR selects A23..16 and MAMR ones suppress comparisons. `BnCS`.4
//!     enables decode, B2CS.3 clear makes CS2 cover $80..FFFFFF, B3CS.3
//!     selects CAS. Width bit 2 selects byte over word if the bus strap
//!     permits. Wait codes 0..3 give two, one, one extended by low WAIT,
//!     or zero states. BEXCS covers unmatched accesses. Official \[1]
//!     pp. 29–59, 112–116, 175–187. These are generic controls. The SNK
//!     memory decoder belongs to the system spec. MAME preselects PA2/3
//!     at reset, ares initializes several alternate functions and both
//!     differ from the discrete reset table. Color firmware programs PA
//!     and PB explicitly \[2]\[3]\[4]. For unassigned console reads use
//!     zero as in ares, ignoring unassigned writes (single-source (ares)
//!     \[2], U-1317).
//!
//! ## Console wiring
//!
//! ```text
//! Source                      → sink                            Route evidence
//! Power button, gated B3.2    → NMI, also B1.0 active low       consensus (2–4)
//! RTC alarm                   → PB7 INT0, vector $28           official (firmware vector $28) + single-source (MAME) (4,3)
//! K1GE/K2GE VBlank, $8000.7   → PB0 INT4                       consensus (2–5)
//! Z80 write $C000             → PB1 INT5                       consensus (2,3,5,6)
//! K1GE/K2GE HBlank, $8000.6   → PA1 TI0 external T0 clock      consensus (2,3,5)
//! FF3 via PA3 TO3 rising      → Z80 maskable IRQ latch         single-source (ares) (2,3,5,6)
//! Z80 OUT low port FF         → clear Z80 IRQ and lower INT5   single-source (ares) (2,3,5,6)
//! Main battery                → P90 AN0                        consensus (2–4)
//! Backup battery              → B1.1                           consensus (2–4)
//! SIO0 TX/RX, CTS0 and B2.0   ↔ link partner, sense B1.2       single-source (7), (2,4)
//! Main BA strobe              → Z80 edge NMI                   consensus (2,3,5)
//! Main $7000–7FFF             ↔ Z80 $0000–0FFF shared RAM      consensus (2,3)
//! ```
//!
//! The INT4/5, TI0 and TO3 → Z80 IRQ routes ignore `PBCR`, `PBFC`, `PACR`
//! and `PAFC` (single-source (ares) \[2], U-1318/U-1319).
//! Apply the same rule provisionally to alarm → INT0
//! (unknown, U-1322). Source enables, edge selection and `IIMC` still apply.
//!
//! 16. **Clock gear.** Codes 0..4 divide CPU frequency by 1,2,4,8,16.
//!     Color firmware clamps larger requests to 4 and steps toward 0 on
//!     wake (official vendor behaviour \[4]). Direct 5..7 writes, readback
//!     and reset are provisional. Use ares' three-bit power-of-two divider.
//!     A CPU clock takes `2^gear` master ticks, so one CPU state takes
//!     `2^(gear+1)` master ticks, or 4/8/16/32/64 scheduler ticks at gears
//!     0..4 (official state length \[1] pp. 16, 156, board divider \[2]\[9]).
//!     Timers, ADC and watchdog advance in elapsed master time in RUN.
//!     Video, Z80 at master/2 and RTC retain their rates
//!     (single-source (ares) \[2], U-1312, U-1316).
//!     A DMA write latches the byte at its strobe. Change the CPU divider
//!     on the last effect of that unit, before scheduling the next poll
//!     (provisional, U-1314).
//! 17. **Blanking edges.** Follow ares \[2] (single-source (ares), U-1318).
//!     With enables set, INT4 goes low entering line 152 and high wrapping
//!     to line 0. BIOS T4MOD=$30 selects falling detection \[4]. MAME
//!     asserts high on entry and detects rising only. Mednafen dispatches
//!     on entry \[3]\[5]. These agree on the normal event but differ after
//!     reprogramming. TI0 goes low at tick 480 on lines 0..150 and returns
//!     high at the 515-tick line boundary. It also goes low on entry to
//!     the programmed last line and high at wrap. Count the return edge.
//!     MAME drives high at selected line starts and low at 480 \[3].
//!     Generic PB multiplexing permits capture, but ares drives interrupt
//!     inputs directly. Do not infer simultaneous TI4/TI5 capture from
//!     an interrupt trace (U-1318).
//! 18. **Z80 handshake.** Enabling resets execution and interrupt latches,
//!     retaining shared RAM and the separate mailbox. Stopping gates
//!     instruction issue. A mailbox access does not signal either CPU.
//!     ares coalesces BA strobes until the next enabled Z80 boundary and
//!     checks NMI before level IRQ. A TO3 rise latches IRQ until OUT,
//!     independent of a later fall. Writing $C000 raises INT5, so another
//!     write while high supplies no second edge. CPU vector acknowledge
//!     clears pending only. OUT with low byte $FF both releases IRQ and
//!     lowers INT5 without clearing a captured pending edge. MAME accepts
//!     any OUT and calls INT5 release uncertain. Mednafen clears Z80 IRQ
//!     on any OUT and treats $C000 as an event. RACE and Mednafen shortcut
//!     timer 3 events to Z80 interrupts. Use ares where disputed
//!     (single-source (ares) \[2]\[3]\[5]\[6], U-1319).
//! 19. **Power, batteries and link.** A press takes the gated NMI line low.
//!     ares polls per line and also synthesizes a BIOS wake press. The
//!     latter is frontend convenience. Use timestamped Power transitions.
//!     MAME's callback uses the opposite logical assertion convention.
//!     ares and MAME give a healthy AN0 sample of 1023. Firmware starts
//!     channel 0, reads the word and shifts by six. AN1..3 also return
//!     1023 in ares. Use B1.1 high for healthy backup and B1.2 high with
//!     no peer. Color link initialization sets SC0MOD=$49, SC0CR=0,
//!     BR0CR=5, then enables RX separately. No unsolicited peer bytes.
//!     Wiring as above, disputed inputs single-source (ares) \[2]\[3]\[4]\[7],
//!     U-1317, U-1320. SIO1 has no established console route here.
//! 20. **Calendar.** Advance by emulated time, one second per 6,144,000
//!     master ticks regardless of gear (single-source (ares) \[2]).
//!     Preserve subsecond phase across saves and continue
//!     the battery domain through STOP. Never sample host time in the
//!     core \[8]. Accept an initial calendar from the profile or fixed seed.
//!     Record that input for replay and restore phase and alarm on load.
//!     ares leaves the divider running while bit 0 is clear,
//!     suppressing carries (single-source (ares) \[2]). Read live fields.
//!     The BIOS checks for rollover while reading. Mednafen instead
//!     snapshots on year read \[4]\[5]. Use packed decimal and 24 hours.
//!     ares increments weekday modulo seven and exposes the packed year's
//!     low two bits in the high nibble of $97. Its month-length selection
//!     uses the day, and its year wrap compares a truncated nibble. These
//!     are suspect, including the leap calculation after BCD decade changes
//!     (single-source (ares) \[2], U-1321). Firmware explicitly writes $97,
//!     clears run before setting time and sets $90 bits 7..5 afterwards.
//!     The BIOS initializes calendar and alarm bytes on its initialization
//!     paths. Normal wake retention follows \[8] (firmware actions \[4]).
//! 21. **Alarm.** Color firmware multiplexes system and application alarms
//!     onto one register group. It clears $90.1, sets .0, then writes
//!     selected fields in BCD (day 01..31, hour 00..23, minute 00..59,
//!     weekday 0..6) and sets .1. See [system](super) items 8–9 for
//!     `VECT_ALARMSET` (running) and `VECT_ALARMDOWNSET` (powered off).
//!     Both share one setting. $FF is a BIOS wildcard for day, hour or
//!     minute (official \[9]). Firmware skips that write \[4]. This does
//!     not establish a hardware wildcard. The INT0 handler can reprogram
//!     the next alarm or clear .1 and set .0. The game callback at $6FC8
//!     depends on firmware state including $6F83.6 (official for \[4]).
//!     No reference models the complete comparator \[2]\[3]\[5]\[6].
//!
//!     **Provisional firing rule (unknown, U-1322).** A write clearing
//!     $90.1 disarms, lowers INT0 and clears the field selection. Each
//!     write to $98–9B selects that field until disarm. Setting $90.1
//!     arms the alarm. On each minute carry with $90.0 set (seconds become
//!     $00), after calendar rollover, compare the selected day, hour,
//!     minute and weekday with $93, $94, $95 and the low nibble of $97.
//!     Require equality for every selected field. An empty selection
//!     matches every minute. A literal $FF compares as data. Neither
//!     arming nor setting time triggers an immediate comparison.
//!     A match while armed latches the alarm and drives INT0 high until
//!     $90.1 is cleared. Further matches while high create no new edge.
//!     Apply items 1–3 and 14 to that line. CPU acknowledgement does
//!     not release it. Preserve selection, arm and line state with the
//!     RTC independently of the interrupt controller's pending bit \[8].
//!     Firmware owns cartridge validation and game dispatch \[4]\[9].
//!
//! # Known unknowns
//!
//! - U-1312 — What are the timer tap periods and gear-switch phase on each console?
//! - U-1313 — What survives INT0 acknowledgement with a held level, and do priority bits read back?
//! - U-1314 — How do DMA arbitration, transfers during HALT and completion wake interact?
//! - U-1315 — How do gear, repeat and scan affect ADC duration and request timing?
//! - U-1316 — Which console clocks continue in standby and how is watchdog time scaled?
//! - U-1317 — Which port latches, unmapped reads and power-control bits differ on the integrated part?
//! - U-1318 — Which blank transitions reach TI0 and INT4, including at wrap, and do shared pins latch captures?
//! - U-1319 — Which OUT addresses release IRQ and INT5 and can a repeated $C000 write retrigger without OUT?
//! - U-1320 — How do Power gating, spare ADC inputs, link sense and serial clocks behave?
//! - U-1321 — How do $90 high bits, $97 phase, invalid BCD and decade or month rollover behave?
//! - U-1322 — When does alarm matching assert INT0, which fields qualify it and what releases it?
//!
//! # References
//!
//! 1. Toshiba, [TMP95C061 CMOS 16-bit Microcontrollers](https://bitsavers.trailing-edge.com/components/toshiba/_dataSheet/TMP95c061-ds.pdf),
//!    1996, printed pages cited above. Includes 900/H interrupt and HDMA
//!    flowcharts, register figures and pin tables. Official for the MCU.
//! 2. ares team, [ares](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ngp),
//!    under `ares/ngp/`: `system/system.hpp:47`, `cpu/cpu.cpp:43–75,100–251,253–325`,
//!    `cpu/cpu.hpp:604–632,720–740`, `cpu/interrupts.cpp:1–171`,
//!    `cpu/io.cpp:1–188,199–298,313–383,435–684,865–970,998–1010,1099–1106,1304–1526`,
//!    `cpu/timers.cpp:1–362`, `cpu/ports.cpp:97–269`, `cpu/adc.cpp:3–21`,
//!    `cpu/watchdog.cpp:1–7`, `cpu/serial.cpp:1–7`, `cpu/rtc.cpp:1–71`,
//!    `apu/apu.cpp:33–81`, `apu/memory.cpp:1–43`, `kge/kge.cpp:40–81`,
//!    `kge/memory.cpp:13–14,106–107`. Under `ares/component/processor/tlcs900h/`:
//!    `dma.cpp:1–38`, `tlcs900h.hpp:346–371`.
//! 3. MAME contributors, [MAME](https://github.com/mamedev/mame/tree/c94e98df8fa5e863db1cd7eca379200a96936d6a/src),
//!    `src/mame/snk/ngp.cpp:11–32,227–333,570–655,841–864`,
//!    `src/mame/snk/k1ge.cpp:68–71,368–412`. Under `src/devices/cpu/tlcs900/`:
//!    `tmp95c061.cpp:245–284,316–489,493–630,681–855,872–949,1240–1288`,
//!    `tlcs900.cpp:285–323`, `tmp95c061_serial.cpp:55–95`.
//! 4. SNK, Pocket Color firmware SHA-1 `edc13192054a59be49c6d55f83b70e2510968e86`.
//!    Static inspection with unidasm, CPU addresses in hex. Gear and shutdown
//!    FF1034–1052, FF109F–1127, FF1821–1859. Calendar writes and reads
//!    FF1335–1375, FF1392–13EF, FF1440–1486, FF1AC5–1AF1, FF20FA–2126.
//!    Alarm entries FF1487–1541, selection FF1542–15DA, programming
//!    FF1742–17BD, INT0 vector FFFF28, handler FF2856–2897, FF2AC5–2B24.
//!    Ports FF2378–2390, timer and priority setup FF2433–247A, batteries
//!    FF2B26–2B9E, FF2DD1–2DDF, FF2E61–2E75, serial FF2BC6–2BCC,
//!    FF2C44–2C4D, FF2D27–2D38. Official for firmware actions only.
//! 5. Mednafen team, [Mednafen NGP](https://github.com/libretro-mirrors/mednafen-git/tree/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ngp),
//!    under `src/ngp/`: `interrupt.h:26–31`, `interrupt.cpp:42–95,163–220,232–312,368–457`,
//!    `dma.cpp:83–195`, `gfx.cpp:158–168`, `rtc.cpp:24–67`,
//!    `Z80_interface.cpp:58–97`, `mem.cpp:223–237,385–396`, `biosHLE.cpp:356–388`.
//! 6. RACE contributors, [RACE](https://github.com/libretro/RACE/tree/c660d9ab5aafb47aefff90182ca90d319ad9b077),
//!    `race-memory.c:105–159`, `tlcs900h.c:5786–5790,7165–7259,7331–7374,7391–7420`.
//! 7. Tixul, NGPC Dev Wiki, [Link Cable §§2–5](https://tixul.github.io/NgpCraft_dev_ref/05_Systems/Link-Cable/)
//!    and [BIOS §§5.6–5.7](https://tixul.github.io/NgpCraft_dev_ref/01_Hardware/BIOS/).
//!    Secondary evidence for the link pins and BIOS calls.
//! 8. `TopEmu`, [M-NGP v4](https://plans.paulo.dev/p/m-ngp-neo-geo-pocket-e-pocket-color-b1adcf98),
//!    D6–D8, deterministic RTC and profile policy, not hardware evidence.
//! 9. SNK, [System Call Reference Manual](https://neogeopocket.es/articles/desarrollo-docs/system-calls/),
//!    `VECT_CLOCKGEARSET`, `VECT_ALARMSET`, `VECT_ALARMDOWNSET` and the $FF
//!    setting, and [Serial Communication Reference Manual](https://neogeopocket.es/articles/desarrollo-docs/serial-communication/),
//!    “Serial Communication Specification” (official BIOS interface).
//!
//! **Clean-room provenance.** Research read ares NGP CPU, DMA, GPIO, APU
//! and KGE connections, MAME TLCS-900, TMP95C061 including serial and
//! NGP/K1GE drivers, Mednafen NGP and RACE CPU, memory, sound interface,
//! graphics event and firmware substitutes as cited. Also searched the
//! [Beetle NGP fork](https://github.com/libretro/beetle-ngp-libretro/tree/a50d5ac288a81f2104ddf43195a4efdd15c72227)
//! for source locations and inspected the SNK binary identified in \[4].
//! The researcher may also implement the components examined. No hardware
//! run or ROM material accompanies this specification.

mod adc;
mod dma;
mod interrupt;
mod serial;
#[cfg(test)]
mod tests;
mod timers;
pub mod view;

use super::link::Link;
use crate::profile::{Hooks, Stage};
use dma::Unit;
use interrupt::Interrupts;
pub use interrupt::Source;
pub(super) use serial::Receive;
use timers::Timers;
use top_state::{MemBlock, Pod, StateError, Stateful};
use top_tlcs900::{Bus, Cpu, Offer, Stop};

/// The board owns the address decoder and the main slot. Forward the CPU's
/// `sample`, `int0_wake`, `gated_halt` and `acknowledge` calls to the MCU below.
/// Advance deadlines through the change phase before committing strobes,
/// and present pre-change state for samples (ADR-0019).
pub trait MainBus: Bus {
    fn mcu(&mut self) -> &mut Mcu;
    /// Host profiling hooks for the micro-DMA transitions of [`advance`]. A
    /// bus with none brackets nothing.
    fn dma_hooks(&self) -> impl Hooks + use<Self> {}
}

/// Every fault the NGP board maps (`ngp/mod.rs`) is terminal for the run:
/// the board reports unknown hardware and nothing resumes from the
/// CPU/MCU pair it leaves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    ReservedStandby,
    ReservedDma(u8),
    InvalidBoundary,
    TimeOverflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Mcu {
    #[id(1)]
    irq: Interrupts,
    #[id(2)]
    timers: Timers,
    #[id(3)]
    unit: Unit,
    #[id(4)]
    gear: u8,
    #[id(5)]
    wdmod: u8,
    #[id(6)]
    watchdog: bool,
    #[id(7)]
    elapsed: u32,
    #[id(8)]
    reset: bool,
    #[id(9)]
    now: u64,
    #[id(10)]
    gated: bool,
    #[id(11)]
    restart: u64,
    #[id(12)]
    wake_id: u64,
    #[id(13)]
    warm_until: u64,
    #[id(14)]
    adc: adc::Adc,
    #[id(15)]
    serial: [serial::Serial; 2],
    #[id(16)]
    ode: u8,
}

impl Default for Mcu {
    fn default() -> Self {
        Self {
            irq: Interrupts::RESET,
            timers: Timers::RESET,
            unit: Unit::default(),
            gear: 4,
            wdmod: 0x80,
            watchdog: true,
            elapsed: 0,
            reset: false,
            now: 0,
            gated: false,
            restart: 0,
            wake_id: 0,
            warm_until: 0,
            adc: adc::Adc::RESET,
            serial: [serial::Serial::RESET; 2],
            ode: 0,
        }
        .cold_pins()
    }
}
impl Mcu {
    fn cold_pins(mut self) -> Self {
        // Released Power and blank lines. No synthetic cold edge.
        self.irq.pins = (1 << Source::Nmi as u8) | (1 << Source::Int4 as u8);
        self.timers.inputs = 1;
        self
    }
    #[must_use]
    pub fn read(&self, addr: u8) -> u8 {
        self.read_link(addr, None)
    }
    pub(super) fn read_link(&self, addr: u8, link: Option<&Link>) -> u8 {
        match addr {
            0x18 => u8::from(link.is_none_or(|peer| peer.inputs.cts_high)) << 2,
            0x50 => link.map_or(0, |peer| peer.wire.buffer),
            0x51..=0x57 => self.serial[usize::from(addr >= 0x54)].read(addr),
            0x58 => self.ode,
            0x60..=0x67 | 0x6d => self.adc.read(addr),
            0x6e => self.wdmod,
            0x70..=0x7a => self.irq.read(addr),
            0x80 => self.gear,
            _ => self.timers.read(addr),
        }
    }
    /// Apply read strobes only at commit, after same-tick device deadlines.
    pub fn commit_read(&mut self, addr: u8) {
        match addr {
            0x50..=0x57 => self.serial[usize::from(addr >= 0x54)].commit_read(&mut self.irq, addr),
            0x60..=0x67 => self.adc.commit_read(&mut self.irq, addr),
            _ => {}
        }
    }
    /// One committed main-bus byte. The CPU wrapper applies gear before
    /// another transition can issue. DMA applies it at unit completion.
    pub fn write(&mut self, addr: u8, value: u8) {
        self.write_link(addr, value, None);
    }
    pub(super) fn write_link(&mut self, addr: u8, value: u8, link: Option<&mut Link>) {
        match addr {
            0x50..=0x53 => self.serial[0].write(addr, value, link, &self.timers),
            0x54..=0x57 => self.serial[1].write(addr, value, None, &self.timers),
            0x58 => self.ode = value & 3,
            0x6d => self.adc.write(value),
            0x6e => {
                self.wdmod = value;
                if value & 128 != 0 {
                    self.watchdog = true;
                }
                self.elapsed %= self.period();
            }
            0x6f => match value {
                0x4e => self.elapsed = 0,
                0xb1 if self.wdmod & 0x80 == 0 => {
                    self.watchdog = false;
                    self.elapsed = 0;
                }
                _ => {}
            },
            0x70..=0x7a => self.irq.write(addr, value),
            0x7b => self.irq.iimc = value & 7,
            0x7c..=0x7f => self.irq.selectors[usize::from(addr - 0x7c)] = value & 31,
            0x80 => self.gear = value & 7,
            _ => self.timers.write(addr, value),
        }
    }
    // U-1320. Track the physical level even behind the closed gate,
    // so reopening it never creates an edge or loses the next press.
    pub(super) fn power_pin(&mut self, down: bool, enabled: bool) {
        if enabled {
            self.pin(Source::Nmi, !down);
        } else {
            let mask = 1 << Source::Nmi as u8;
            self.irq.pins = (self.irq.pins & !mask) | if down { 0 } else { mask };
        }
    }
    pub fn pin(&mut self, src: Source, high: bool) {
        self.irq.pin(src, high, self.timers.falling(src));
    }
    /// TI0, TI4–7 are distinct from the console's direct INT4/5 wiring.
    pub fn timer_input(&mut self, pin: u8, high: bool) {
        self.timers.input(&mut self.irq, pin, high, self.gated);
    }
    #[must_use]
    pub fn output(&self, pin: u8) -> bool {
        self.timers.output(pin)
    }
    #[must_use]
    pub fn z80_irq(&self) -> bool {
        self.timers.z80_irq
    }
    pub fn clear_z80_irq(&mut self) {
        self.timers.z80_irq = false;
    }
    pub fn request(&mut self, src: Source) {
        self.irq.request(src);
    }
    pub fn clear(&mut self, src: Source) {
        self.irq.clear(src);
    }
    /// Change one maskable interrupt's priority while preserving its pending
    /// request and nibble partner (`VECT_INTLVSET`).
    pub(super) fn set_priority(&mut self, src: Source, level: u8) {
        self.irq.set_priority(src, level);
    }
    /// Current IIMC interrupt mode control byte (`$7B`).
    #[must_use]
    pub(super) fn iimc(&self) -> u8 {
        self.irq.iimc
    }
    #[must_use]
    pub fn pending(&self, src: Source) -> bool {
        self.irq.pending(src)
    }
    #[must_use]
    pub fn int0_wake(&self) -> bool {
        self.irq.wake()
    }
    #[must_use]
    pub fn gated_halt(&self) -> bool {
        self.wdmod & 0x0c != 0
    }
    /// The clocks are gated in STOP mode (`WDMOD` HALTM = 01).
    #[must_use]
    pub(super) fn stopped(&self) -> bool {
        self.gated && self.wdmod & 0x0c == 4
    }
    /// The level of an input pin, `true` for high.
    #[must_use]
    pub(super) fn level(&self, src: Source) -> bool {
        self.irq.pins & (1 << src as u8) != 0
    }
    #[must_use]
    pub fn sample(&mut self) -> Offer {
        self.irq.sample()
    }
    pub fn acknowledge(&mut self, offer: Offer) -> u8 {
        self.irq.acknowledge(offer)
    }
    /// Consume the reset output in the board's reset phase. INTWD has its
    /// own pending latch, independent of service and of this signal.
    pub fn take_reset(&mut self) -> bool {
        core::mem::take(&mut self.reset)
    }
    fn period(&self) -> u32 {
        1 << (17 + 2 * (self.wdmod >> 5 & 3))
    }
    pub(super) fn poll_link(&mut self, link: &mut Link, rts_high: bool) {
        link.wire.poll = None;
        if !self.gated {
            self.serial[0].start(Some(link), &self.timers);
            if !link.paired && !rts_high {
                self.serial[0].begin_receive(link, None, &self.timers);
            }
        }
    }

    /// A physical start is lost if the receiver is busy, disabled or gated.
    /// RTS inhibits flow-controlled transmitters, never the receive shifter.
    pub(super) fn cable_start(&mut self, at: u64, link: &mut Link, byte: u8) {
        self.advance_link(at, Some(link));
        if !self.gated {
            self.serial[0].begin_receive(link, Some(byte), &self.timers);
        }
    }

    fn delta(&self, link: Option<&Link>) -> u64 {
        let watchdog = if self.watchdog {
            u64::from(self.period() - self.elapsed)
        } else {
            u64::MAX
        };
        let running = self.timers.prescaler();
        self.timers
            .next()
            .min(watchdog)
            .min(self.adc.next())
            .min(self.serial[0].next(running))
            .min(self.serial[1].next(running))
            .min(
                link.and_then(|l| l.wire.receiving)
                    .map_or(u64::MAX, |rx| rx.next(running)),
            )
    }
    #[must_use]
    pub fn next_deadline(&self) -> Option<u64> {
        self.link_deadline(None)
    }
    pub(super) fn link_deadline(&self, link: Option<&Link>) -> Option<u64> {
        if self.gated {
            return (self.restart != 0).then_some(self.restart);
        }
        let delta = self.delta(link);
        if delta == u64::MAX {
            None
        } else {
            self.now.checked_add(delta)
        }
    }
    /// Process the clocked MCU change phase through tick t inclusive.
    /// For an exclusive cut T, stop at T−1. Never step through a board
    /// interaction (in particular a watchdog reset) without settling it.
    pub fn advance_to(&mut self, t: u64) {
        self.advance_link(t, None);
    }
    #[allow(clippy::cast_possible_truncation)] // Enabled watchdog bounds delta to at most 2^23 ticks.
    pub(super) fn advance_link(&mut self, t: u64, mut link: Option<&mut Link>) {
        if self.gated {
            if self.restart == 0 || t < self.restart {
                self.now = self.now.max(t);
                return;
            }
            self.now = self.restart;
            self.gated = false;
            self.restart = 0;
        }
        while self.now < t {
            let delta = self.delta(link.as_deref()).min(t - self.now);
            self.now += delta;
            let t2 = self.timers.elapse(&mut self.irq, delta);
            let running = self.timers.prescaler();
            if self.serial[0].elapse(&mut self.irq, Source::Tx0, delta, running, t2) {
                if let Some(peer) = link.as_deref_mut() {
                    peer.transmitted(self.now);
                }
                self.serial[0].start(link.as_deref_mut(), &self.timers);
            }
            if let Some(peer) = link.as_deref_mut() {
                self.serial[0].receive(peer, &mut self.irq, delta, running, t2);
            }
            if self.serial[1].elapse(&mut self.irq, Source::Tx1, delta, running, t2) {
                self.serial[1].start(None, &self.timers);
            }
            self.adc.elapse(&mut self.irq, delta);
            if self.watchdog {
                self.elapsed += delta as u32;
                if self.elapsed == self.period() {
                    self.elapsed = 0;
                    self.request(Source::Watchdog);
                    self.reset |= self.wdmod & 2 != 0;
                }
            }
        }
    }
    /// Settle asynchronous lines after changes at t, also on gate entry.
    /// # Errors
    /// Rejects unrepresentable deadlines or inconsistent CPU boundaries.
    pub fn settle_wake(&mut self, cpu: &mut Cpu, t: u64) -> Result<(), Fault> {
        if !self.gated || self.restart != 0 {
            return Ok(());
        }
        let source = if self.pending(Source::Nmi) {
            Source::Nmi
        } else if self.int0_wake() {
            Source::Int0
        } else {
            return Ok(());
        };
        let delay = if self.wdmod & 0x0c == 4 {
            if self.wdmod & 16 == 0 { 32768 } else { 131_072 }
        } else {
            0
        };
        let deadline = t.checked_add(delay).ok_or(Fault::TimeOverflow)?;
        if !cpu.restart_after(deadline) {
            return Err(Fault::InvalidBoundary);
        }
        self.wake_id = self.irq.id(source);
        self.warm_until = deadline;
        self.restart = cpu.resume_at().ok_or(Fault::InvalidBoundary)?;
        Ok(())
    }
    fn gate(&mut self, cpu: &mut Cpu) -> Result<(), Fault> {
        if self.wdmod & 0x0c == 12 {
            return Err(Fault::ReservedStandby);
        }
        if !cpu.gate() {
            return Err(Fault::InvalidBoundary);
        }
        self.advance_to(cpu.time());
        self.gated = true;
        self.wake_id = 0;
        self.warm_until = 0;
        self.settle_wake(cpu, cpu.time())
    }
}

/// One transition on the shared main slot. A DMA acceptance consumes the
/// sampled occurrence in this transition, even if the first beat is delayed.
/// # Errors
/// Reports reserved modes, inconsistent ownership or overflow.
pub fn advance(cpu: &mut Cpu, bus: &mut impl MainBus, limit: u64) -> Result<Stop, Fault> {
    if bus.mcu().unit.active() {
        // The unit is the MCU's, not the CPU's: its time is the peripherals' time.
        let hooks = bus.dma_hooks();
        hooks.work(Stage::NgpMcu, 1);
        let _scope = hooks.scope(Stage::NgpMcu);
        return dma::step(cpu, bus, limit);
    }
    // A board-side strobe at a previous bound must precede issue. A
    // CPU strobe in this transition must precede the following commit.
    cpu.set_gear(bus.mcu().gear);
    let result = cpu.advance(bus, limit);
    let mcu = bus.mcu();
    if result == Stop::Boundary && mcu.gated {
        mcu.advance_to(cpu.time());
    }
    cpu.set_gear(mcu.gear);
    if matches!(
        result,
        Stop::Retired | Stop::Standby | Stop::Element | Stop::Boundary
    ) {
        if cpu.accepted().dma {
            mcu.start_dma(cpu)?;
        } else if result == Stop::Retired && cpu.halted() && mcu.gated_halt() {
            mcu.gate(cpu)?;
        }
    }
    Ok(result)
}

impl Stateful for Mcu {
    type Scalars = Self;
    type Config = ();
    const CHUNK: [u8; 4] = *b"NMCU";
    const VERSION: u16 = 2;
    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }
    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }
    fn validate(s: &Self, (): &()) -> Result<(), StateError> {
        if !s.irq.valid()
            || !s.adc.valid()
            || !s.serial.iter().all(|port| port.valid())
            || s.ode > 3
            || s.gear > 7
            || s.elapsed >= s.period()
            || !s.unit.valid()
            || s.gated && (s.unit.active() || !matches!(s.wdmod & 0x0c, 4 | 8))
            || s.restart != 0
                && (!s.gated || s.restart <= s.now || s.restart <= s.warm_until || s.wake_id == 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

impl Mcu {
    pub(super) fn reset_at(now: u64) -> Self {
        Self {
            now,
            ..Self::default()
        }
    }
    pub(super) fn sample_before(&mut self, mut prior: Self) -> Offer {
        let offer = prior.sample();
        self.irq.sampled_channel = prior.irq.sampled_channel;
        offer
    }
    pub(super) fn valid_at(&self, cut: u64) -> bool {
        self.now == cut.saturating_sub(1)
    }
}
