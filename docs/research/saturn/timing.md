<!-- SPDX-License-Identifier: MPL-2.0 -->
# Saturn system timing (R-03)

This reading covers the 15 kHz modes of [the Saturn plan](plan.md).
It uses [the clean-room confidence levels](../../process/CLEAN-ROOM.md#confidence-levels).
Sega's explicit rules are **official**. Where they leave a gap, D1 selects
Mednafen (**single-source**) and we compare Ymir and the MiSTer core.
Each implementation's timing is **single-source** unless explicitly
marked **consensus**.
The [source pins](#sources) identify the exact readings. No console
measurement is claimed.

## System clocks

[U-4800](../../unknowns/U-4800-saturn-system-clock-rationals.md) narrows
to the clock generator's actual divider settings. Start in 320 mode
(**official**, S1). Keep the line period constant when changing width
(**single-source**, M1, derived from S1 and S2).

| Standard | 352 mode, Hz | 320 mode, Hz | System clocks per line, 352 / 320 |
|---|---:|---:|---:|
| NTSC | 315,000,000 / 11 | 3,843,000,000 / 143 | 1820 / 1708 |
| PAL | 28,437,500 | 26,687,500 | 1820 / 1708 |

These are nominal board values (T1). The shorter line takes
1708/1820 = 61/65 as many clocks. Multiplying the 352 rate by that
fraction gives the 320 rate, including exactly 15,625 lines/s in both
PAL modes. Mednafen divides a common rate by 61 or 65. Its PAL numerator
is 1,734,687,500 Hz. Its NTSC numerator is 1,746,818,182 Hz, rounded
from 61 × 315,000,000 / 11. That rounding accounts for the tiny difference
from T1. The emulator's common rate is a time base, **unknown** as a
physical PLL frequency (M1).

The 352 values agree to Sega's precision. For 320, S1 gives 26.8741 and
26.6875 MHz (NTSC, PAL), also the nominal rates implied by MiSTer's
sound-clock conversion (F1). S2 p. 134 instead gives 26.8426 and
26.6564 MHz. Ymir scales by 15/16, about 26.846591 and 26.660156 MHz
(Y1, **single-source**). Each alternative changes the line duration at
1708 clocks. A paired frequency measurement on one board can discriminate
the ratios even with crystal error. Ymir predicts a 320 line lasting
976/975 of a 352 line, an extra line period every 975 lines.

## Blanking and interrupts

[U-4802](../../unknowns/U-4802-saturn-blanking-and-interrupt-dots.md)
concerns the **source edge**. An SCU request can be pending before the
master takes it. Masks, priority, acknowledge and SH-2 entry latency must
be accounted for separately. Only vectors 40h–44h have raster causes.
The remaining sources depend on device activity (S3, M4).

Count from dot zero at the start of horizontal active time. One timing
dot is four system clocks, or two picture elements in 640/704 modes.
Line numbers start at zero and a vertical event names the line **entered**
at the step, during the previous picture row's H-blank. Let A be the
active height per field (224 or 240, also 256 on PAL) and L the progressive
field length (263 NTSC, 313 PAL). These are linear coordinates (M2, M3,
Y2, **consensus** for lengths and active size).

| Event with display enabled | 320 / 640 dot | 352 / 704 dot | Line or condition |
|---|---:|---:|---|
| TVSTAT bit 2 rises, SCU H-blank-in (42h) | 320 | 352 | Every line, including vertical blank |
| Vertical counter advances | 347 | 375 | Every line, 80 dots before dot zero |
| TVSTAT bit 3 rises, SCU V-blank-in (40h) | 347 | 375 | Enter A |
| SCU V-blank-out (41h), timer 0 cleared | 347 | 375 | Enter L − 1, one line still blank |
| TVSTAT bit 3 falls | 347 | 375 | Enter 0 |
| TVSTAT bit 2 falls | 0 after 427 dots | 0 after 455 dots | Each horizontal wrap |

The flags are **official** (S4). The dot positions and split between the
vertical output and status are **single-source** (M2–M4). Clearing DISP
forces the status high immediately. Setting it again lets the next entry
to line zero clear it. The vertical output keeps running independently.
Thus at V-blank-out a poll can still see **both** blank bits set. The
slave sees level 6 during vertical blank, otherwise 2 during horizontal
blank and 0 during active time (M3, M4).

In Mednafen interlace moves the start of vertical sync one line earlier.
The field bit flips there and the counter skips a line when entering odd
parity, giving alternating 262/263 or 312/313 physical lines. The last
internal count remains L − 1. For a latch trace, HCNT in M2 advances in
steps of two and jumps to 864 at the step in either width, since 80 dots
remain in a 512-count space. From vertical sync add 512 − L to the
internal line for VCNT. Double-density interlace then doubles that value
and adds one in the even field (M2, M3, **single-source**).

**Comparison.** Ymir also starts H-blank at 320/352. It clears HBLANK
and advances the line at the left border, dot 400/432. It clears the
vertical status and signals V-blank-out together on entry to the last
line with DISP enabled (**single-source**, Y2, Y3). MiSTer's TVSTAT
HBLANK transitions correspond to counter values 324/356 and 4. It has a
separate pipeline for the horizontal output (**single-source**, F2).
Equating the status read with an interrupt pin would hide the disagreement.

### Timers

- **Timer 0 (43h, official, S3, S5 item 30).** With timers enabled,
  compare zero at V-blank-out. Increment and compare on each H-blank-in.
  In the 263-line, 224-active example, compare 1 hits at dot 320/352
  of line 262, before row 0. Compare 224 precedes row 223, 225 follows
  it and 263 precedes the next V-blank-out. Values 264–1023 never match.
  The dots follow M2–M4. S3 pp. 29–30 and S5 settle the reset edge
  despite the mention of V-blank-in on S3 p. 11.
- **Timer 1 (44h, official, S3, S5 item 31).** A stopped timer loads on
  H-blank-in. Count down once per normal dot, even in high resolution.
  Zero in T1S means 512 ticks. At expiry T1MD bit 8 selects all lines
  (clear) or only a timer 0 match (set). The documented every-line
  ranges are 1–426 and 1–454. A running count can cross H-blank-in.
- **Phase after a load (single-source, M4).** Advance by the programmed
  count from dot 320/352, wrapping at 427/455 and advancing the vertical
  count at 347/375. For example, 27 ticks in 320 mode expire on the
  line step. A load of zero expires at dot 405 of the following horizontal
  period in 320 mode or 409 in 352 mode. In either case two vertical
  steps have passed. This calculation assumes a permitted interrupt.

**Boundary cases remain unknown.** Mednafen checks timer 0 before
expiry and can reload on the very H-blank-in that matches timer 1.
It waits for a qualifying expiry before reloading. From power-on the
initial zero count can therefore run for 512 ticks before the first
reload (M4). Ymir schedules a stopped timer for four clocks per count
plus one clock and tests the line at expiry (Y4). MiSTer tests whether
the timer is already stopped at H-blank-in and tracks a timer 0 match
separately (F3). TopEmu processes the raster edge before expiring an
already running timer (T2). In particular, test a count exactly equal to
one line and a suppressed match separately from the ordinary short counts.

## Clock change

[U-4851](../../unknowns/U-4851-saturn-clock-change-settling.md) separates
the software contract from electrical settling.

**Official (S1).** Software calls the boot ROM routine. CKCHG352 (0Eh)
or CKCHG320 (0Fh) belongs in the interval from 300 µs after V-blank-in
until the next V-blank-in. Allow **at least 100 ms**. Table 2.1 gives
100 ms plus an unspecified term and figure 2.6 gives no finite maximum.
Defer INTBACK until the next V-blank-in after completion. The master
returns from the routine, the slave is off and VDP1, VDP2, SCU and SCSP
have power-on defaults. Work RAM and the CD block survive. VRAM contents
are unspecified. OREG31 returns the command code. There is no ordinary
SMPC completion interrupt for either command.

**Mednafen (single-source, M1, M3–M5).** The following ordering describes
the model's observable milestones.

1. After dispatch and 92 SMPC clocks, OREG31 already has the code. A
   running slave gets a stop request, handled separately. The sound CPU
   is stopped and the sound system, VDP1, VDP2 and SCU receive soft
   resets. These are discrete events with no measured reset pulse widths.
   For example, the VDP2 vertical count restarts at zero but horizontal
   phase survives, and the SCU's soft reset leaves timer state intact.
2. The new divisor takes effect at the next emulation frame start.
   Command completion requires two entries into vertical blank, each
   preceded by a nonblank level, and confirmation of the divisor change.
   The change can already have happened by the second entry.
3. After another nonblank interval and third blank entry, the first
   observation of vertical sync triggers a master NMI, then SF clears.
   The model polls for sync. This does not locate NMI on a particular
   dot or establish Sega's 100 ms minimum.

**Ymir (single-source, Y5)** intentionally shortens the wait to 200,000
scheduler cycles. Its completion event resets video, SCU and sound,
disables the slave and sound CPUs, requests NMI before selecting the rate
and clears SF. Neither model supplies the PLL lock time or a per-chip
release sequence. Keep Sega's duration constraint. TopEmu uses 400,000
periods at 4 MHz and reports one effect at completion, with the board
handling resets, rate handover and master NMI (T3). The additional time
and the actual position of NMI relative to SF are **unknown**.

## Sources

Sega manuals (**official**, printed page numbers)

- S1 — [SMPC, ST-169-R1](https://antime.kapsi.fi/sega/files/ST-169-R1-072694.pdf), pp. 3, 12, 18, 30–31.
- S2 — [VDP1, ST-013-R3](https://antime.kapsi.fi/sega/files/ST-013-R3-061694.pdf), pp. 49, 134.
- S3 — [SCU, ST-097-R5](https://antime.kapsi.fi/sega/files/ST-097-R5-072694.pdf), pp. 11, 27, 29–32, 55–56.
- S4 — [VDP2, ST-058-R2](https://antime.kapsi.fi/sega/files/ST-058-R2-060194.pdf), pp. 22–24.
- S5 — [SCU Final Specifications, ST-210](https://antime.kapsi.fi/sega/files/ST-210-110194.pdf), items 30–31.

[Mednafen 1.32.1, f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc](https://github.com/libretro-mirrors/mednafen-git/tree/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ss),
relative to `src/ss/`

- M1 — `ss.cpp:865–869,1405,1507–1510`, `smpc.cpp:62–65,516–517,684–711`.
- M2 — `vdp2.cpp:181–211,293–343,472–491,561–604`.
- M3 — `vdp2.cpp:362–372,384–439,467–469,623–635,715–739,920–940,970–986`.
- M4 — `scu.inc:311–333,340–401,472–502,2045–2070`.
- M5 — `smpc.cpp:460–469,672–682,937–946,961–972,1139–1146,1177–1211,1576–1578,1597–1614`, `ss.cpp:708`.

[Ymir, e12c8689a1fb8d85d679315abc815a6add9fd310](https://github.com/StrikerX3/Ymir/tree/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core),
relative to `libs/ymir-core/`

- Y1 — `include/ymir/sys/clocks.hpp:11–15,88–152`.
- Y2 — `src/ymir/hw/vdp/vdp.cpp:539–554,588–595,626–667,682–692,753–770,788–794,826–828,868–893,932–943`.
- Y3 — `include/ymir/hw/vdp/vdp2_regs.hpp:425–441`, `src/ymir/hw/scu/scu.cpp:179–215`.
- Y4 — `include/ymir/hw/scu/scu.hpp:277–296`, `src/ymir/hw/scu/scu.cpp:179–190,516–519,1175–1185`.
- Y5 — `src/ymir/hw/smpc/smpc.cpp:505–513,691–704,933–940`, `src/ymir/sys/saturn.cpp:924–944`.

[Saturn MiSTer, 964714a0655ca10321c735da2dfb7d828d9966e0](https://github.com/MiSTer-devel/Saturn_MiSTer/tree/964714a0655ca10321c735da2dfb7d828d9966e0)

- F1 — `Saturn.sv:681–701`.
- F2 — `rtl/Saturn/VDP2/VDP2.sv:222–231,286–317,333–343,3502–3504,3535–3550,4108`.
- F3 — `rtl/Saturn/SCU/SCU.sv:2604–2643`.

TopEmu at `aeec10cde333051d687173b292070daab19cff13`, relative to `crates/`
(current choices only)

- T1 — `top-saturn/src/timing.rs:4–11,55–102`.
- T2 — `top-vdp2/src/lib.rs:136–147`, `top-scu/src/lib.rs:635–667`, `top-machine-saturn/src/devices.rs:455–460,481–484,488–530`.
- T3 — `top-saturn/src/profile.rs:23–29`, `top-smpc/src/lib.rs:240–250,700–720`, `top-machine-saturn/src/machine.rs:582–628`, `top-machine-saturn/src/devices.rs:776–803`.
