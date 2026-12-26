# Saturn SMPC command timing and peripheral IDs (R-09)

Sega gives **minimum** times for the short commands. Only INTBACK has
a stated maximum, and that covers the command as a whole. A pad read has
no fixed interval from the command write to the last interrupt. It depends
on the raster phase, the devices and how quickly software asks for more
data ([U-4850](../../unknowns/U-4850-saturn-smpc-command-durations.md)).

## Command durations

**Official.** Page numbers refer to the printed pages of Sega's
[SMPC User's Manual, ST-169-R1-072694](https://antime.kapsi.fi/sega/files/ST-169-R1-072694.pdf)
(add 10 for PDF page numbers). Tables 2.1–2.3 on p. 12 put the short
times under *min*. The individual sheets below reverse the column order
and mark the missing bound `XXX`. Page 18 gives a floor of 100 ms for
the three long commands and leaves the additional time α unspecified.

**Model.** The last column gives TopEmu's budget from dispatch, in
4 MHz SMPC periods and elapsed time (T1–T2). The short commands and
INTBACK follow Mednafen (single-source, M1–M3). The three 100 ms
budgets are board choices. None of these budgets is a console measurement.

| COMREG | Command | Sega execution time | Page | Board periods and time |
|---|---|---|---:|---|
| `00` | MSHON | ≥ 30 µs | 22 | 92 = 23 µs |
| `02` | SSHON | ≥ 30 µs | 23 | 92 = 23 µs |
| `03` | SSHOFF | ≥ 30 µs | 24 | 92 = 23 µs |
| `06` | SNDON | ≥ 30 µs | 25 | 92 = 23 µs |
| `07` | SNDOFF | ≥ 30 µs | 26 | 92 = 23 µs |
| `08` | CDON | ≥ 40 µs | 27 | 92 = 23 µs |
| `09` | CDOFF | ≥ 40 µs | 28 | 92 = 23 µs |
| `0D` | SYSRES | 100 ms + α | 29 | 400,000 = 100 ms |
| `0E` | CKCHG352 | 100 ms + α | 30 | 400,000 = 100 ms |
| `0F` | CKCHG320 | 100 ms + α | 31 | 400,000 = 100 ms |
| `10` | INTBACK | ≤ 320 ms | 36 | 1,044 = 261 µs to status, or 92 = 23 µs to decode without status. Collection below |
| `16` | SETTIME | ≥ 70 µs | 46 | 472 = 118 µs |
| `17` | SETSMEM | ≥ 40 µs | 44 | 326 = 81.5 µs |
| `18` | NMIREQ | ≥ 30 µs | 32 | 92 = 23 µs |
| `19` | RESENAB | ≥ 30 µs | 33 | 92 = 23 µs |
| `1A` | RESDISA | ≥ 30 µs | 34 | 92 = 23 µs |

For a legal issue, wait for SF to clear, set SF, supply the parameters,
then write COMREG. SF clears on completion. OREG31 identifies the command
when processing begins and peripheral data can overwrite it. RTC and
reset-button work can add delay (official, pp. 13–16, 19, 21, 35, 41, 45).
The table in `top-smpc` named `MAXIMUM_MICROSECONDS` mislabels the
minimums. The separate board budgets drive execution. In particular,
23 µs falls below even the 30 µs minimum (T1).

This comparison covers the two software references in
[plan D1](plan.md#decisions). It uses no FPGA timing data.

- **Mednafen (M1–M2)** echoes codes below `20` after 92 periods. Changing
  the slave state can add a wait for the handover. SYSRES waits on the
  reset path and CKCHG waits on video and clock events. TopEmu writes
  the echo at the end of the budget, before any INTBACK collection
  (T1–T2). See [R-03](timing.md#clock-change) for the clock sequence.
- **Ymir (single-source, Y1)** schedules 200 cycles for ordinary commands,
  8,000 for INTBACK and 200,000 for reset and clock changes. These are
  scheduler delays, distinct from SMPC periods. CDON and CDOFF fall
  through its unimplemented-command path.
- **Outside the protocol.** Sega warns that double issue can deadlock
  (p. 19). Mednafen and TopEmu keep one pending command, with the last
  write winning. Undefined codes consume 92 periods and only codes below
  `20` echo. Ymir ignores a write while a command event is scheduled and
  echoes even undefined codes when dispatched (M1–M2, T1–T2, Y1).
  Hardware behaviour remains unknown.

## INTBACK against vertical blank

**Official.** V-blank-in ends display and V-blank-out starts it. The
following windows constrain software. They do not establish that the
hardware queues an early write until the window opens.

1. Leave the first 300 µs after V-blank-in free for internal work. Issue
   other commands before the next V-blank-in. For peripheral collection,
   issue INTBACK before V-blank-out, including when it follows another
   command in the same frame. After SYSRES or CKCHG finishes, wait for
   the next V-blank-in and respect the guard again (pp. 17–19, figs.
   2.5–2.7). The opening “300 ms” on p. 17 and “prior to” on p. 56
   conflict with those figures. Sega's electronic manual confirms the
   300 µs interval **after** the edge in both [§2.2](https://www.infochunk.com/saturn/segahtml_en/hard/smpc/hon/p02_20.htm)
   and [§3.1](https://www.infochunk.com/saturn/segahtml_en/hard/smpc/hon/p03_12.htm).
2. Select status with IREG0 = `01` or skip it with `00`. IREG1 bit 3
   (PEN) requests peripherals. Set IREG2 = `F0`. Status alone ends
   with an interrupt and SF clear. With both requested, the status
   interrupt leaves SF set and SR bit 5 (PDE) announces peripherals.
   Allow time to read status and continue before V-blank-out. Page 17
   estimates about 300 µs to status **from issue**. Pages 42–43 leave
   the exact range open. Peripheral-only skips this first handshake
   (pp. 37–39, 42–43, 53–54).
3. IREG1 bit 1 (OPE) = 1 starts collection at V-blank-out. OPE = 0
   measures a first collection from that same edge. Subsequent reads
   start late enough to leave the measured duration plus 1 ms before
   the next V-blank-in. The measurement includes waits for continue
   during collection. A timeout forces a fresh measurement from
   V-blank-out next time (pp. 55–57, fig. 3.5).
4. Read up to 32 bytes per peripheral interrupt. SR bit 7 identifies
   peripheral data, bit 6 (PDL) marks its first pass and bit 5 (NPE)
   says more remains. Toggle IREG0 bit 7 to continue or set bit 6 to
   break. Requesting both has no guaranteed result. The command ends
   on completion, break or timeout at V-blank-in (pp. 5–6, 49–53,
   58, 66). The 320 ms ceiling gives no per-pass deadline.

### What determines a pass in the model

Mednafen and TopEmu wait for any initial continue and for blank to end.
They use a 5,000-period (1.25 ms) margin in place of Sega's 1 ms.
With neither status nor peripherals requested they finish without an
interrupt. A break or a new blank during collection costs another 87
periods once detected (single-source Mednafen, M2–M3, T2). Ymir clears
SF on each report, schedules an unoptimised continue after 8,000 cycles
and uses a video callback for optimised reads (single-source Ymir, Y2).

For a timing example, count from collection start. Mednafen charges 120
periods once and 380 for each port, even a skipped one. A digital pad
takes four 50-period samples, 30 periods of processing, eight output
nibbles at 21 periods each and 26 periods to release the port. Two pads
therefore take **1,728 periods (432 µs)** to the peripheral interrupt,
excluding the wait for the start. Handshake devices add 50 periods per
input nibble plus any wait for acknowledgement. The model pauses before
writing past OREG31 and resumes at OREG0 on continue. Device delays and
software response time thus change the next interrupt (M3, T2).

An empty or unrecognised port changes the comparison. TopEmu charges
two 21-period writes for the port status byte. Mednafen emits both
nibbles without that delay. Allow for a difference of 42 periods
(10.5 µs) per such port when comparing traces (T2, M3).

## Peripheral identifiers

**Official.** Parse enabled ports in order. IREG1 bits 5–4 and 7–6
select ports 1 and 2 respectively. Modes `00` and `01` allow 15 and
255 bytes per device, `10` is reserved and `11` omits the entire port
(pp. 37–38, 61–66). Bytes below are hexadecimal. Their position matters.

| Port status | What follows | Manual pages |
|---|---|---|
| `F0` | Empty port, no device ID | 67–68 |
| `F1` | One directly attached device ID and its data | 67–69 |
| `04` | SEGA Tap, four connector reports | 68, 82 |
| `16` | Saturn 6P multitap, six connector reports, 15-byte mode | 68, 72, 85 |
| `x0` for an unrecognised device | High nibble is the initial Mega Drive ID, no device report | 67–68, 87–88 |

A device ID gives the type in the high nibble and the payload length
in the low nibble. A zero length for types `0`–`E` introduces a size byte
for an extended report, capped at `0F` in 15-byte mode. A tap emits
`FF` for an empty socket or `Fx` for an unknown device with initial ID
`x` from `0` to `E`. Neither carries data (pp. 69–73, figs. 3.15–3.20).
The initial four-bit ID sampled on the pins is a separate quantity
(table 3.24, p. 88). For example, a standard pad probes as `B` and
the SMPC returns `F1 02` before its two switch bytes.

| Peripheral or mode | Device ID | Payload bytes | Official evidence |
|---|---|---:|---|
| Standard digital pad | `02` | 2 | p. 82, table 3.18 |
| Twin Stick | `02` | 2 | [STN-50, Twin Stick data format](https://www.infochunk.com/saturn/segahtml_en/info/hon/stn50.htm) |
| 3D Control Pad, digital | `02` | 2 | [STN-43, digital mode](https://www.infochunk.com/saturn/segahtml_en/info/hon/stn43.htm) |
| 3D Control Pad, analogue | `16` | 6 | [STN-43, analogue mode](https://www.infochunk.com/saturn/segahtml_en/info/hon/stn43.htm) |
| Racing wheel | `13` | 3 | [STN-38, racing controller data format](https://www.infochunk.com/saturn/segahtml_en/info/hon/stn38.htm) |
| Mission Stick, three axes | `15` | 5 | p. 83, table 3.19 and [STN-34, three-axis mode](https://www.infochunk.com/saturn/segahtml_en/info/hon/stn34.htm) |
| Mission Stick, six axes | `19` | 9 | [STN-34, six-axis mode](https://www.infochunk.com/saturn/segahtml_en/info/hon/stn34.htm) |
| Shuttle Mouse | `E3` | 3 | p. 82, table 3.16 and [bulletin 44, p. 1](https://antime.kapsi.fi/sega/files/ST-TECH-44.pdf) |
| Keyboard | `34` | 4 | p. 83, table 3.20 and [bulletin 45, p. 1](https://antime.kapsi.fi/sega/files/ST-TECH-45.pdf) |
| Mega Drive three-button pad | `E1` | 1 | p. 81, table 3.14 |
| Mega Drive six-button pad | `E2` | 2 | p. 81, table 3.15 |
| Virtua Gun | None | 0 | [STN-41, ID acquisition](https://www.infochunk.com/saturn/segahtml_en/info/hon/stn41.htm) and [bulletin 42, p. 1](https://antime.kapsi.fi/sega/files/ST-TECH-42.pdf) |

- The gun gives port status `A0` in SMPC control mode. Direct mode
  identifies it as `A` and uses the VDP2 external latch (STN-41).
  The generic pointing format on pp. 77–78 would give `23` for three
  bytes. The Shuttle Mouse explicitly uses the Mega Drive type `E`.
- In six-axis mode, the second stick's axes occupy bytes 7–9. STN-34
  marks the high nibble of byte 6 undefined and shows ones below it.
  Both references emit zero for the whole byte (consensus on length,
  discrepancy on data, M4 and Y3). Discarding that byte would shift
  the next report.
- Two full 6P taps with digital pads give 38 bytes, twice
  `1 + 6 × (1 + 2)`. Expect passes of 32 and 6 bytes. A parser must
  carry its position across interrupts. In contrast, `F1 16` starts
  a single analogue 3D pad report (pp. 49, 62, 68–69, STN-43).

The table describes Sega's formats. The current collector recognises
the digital pad and the handshake paths for initial IDs `3` and `5`.
It does not decode the Mega Drive pad or SEGA Tap probes in table 3.24,
or consume an extended size byte (T2, compare M3).

### Shuttle Mouse vertical direction

Sega shows positive X to the right and **positive Y down** in both
[preliminary bulletin 44, p. 2](https://antime.kapsi.fi/sega/files/ST-TECH-44.pdf#page=2)
and the [STN-44 movement diagram](https://www.infochunk.com/saturn/segahtml_en/info/grp/stn44_1.gif)
(official). TopEmu follows that convention. Its negative overflow test
checks the sign bit for a supplied delta, without measuring physical
direction (T3).

Mednafen and Ymir both negate a downward-positive input before encoding
the report, making **positive Y up** (emulator consensus, M5, Y4).
For one count down with no buttons or horizontal motion, Sega's table
1.2 and diagram give `E3 00 00 01` starting at the device ID. The two
references give `E3 20 00 FF`, with bit 5 of the first data byte set.
Capture the sign and Y byte for small movements in each direction on
a console to distinguish the two readings. The physical sign remains
unverified.

## Reference readings

Sega's STN links above use the [1997 electronic edition](https://www.infochunk.com/saturn/segahtml_en/info/index.htm)
and its section titles. Source ranges below identify model behaviour.

[Mednafen 1.32.1, f0ee9d59](https://github.com/libretro-mirrors/mednafen-git/tree/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ss),
relative to `src/ss/`

- M1 — `smpc.cpp:684–701,787–808,1089–1100,1139–1211`.
- M2 — `smpc.cpp:1212–1253,1524–1589`.
- M3 — `smpc.cpp:1095–1099,1252–1522,1597–1614`.
- M4 — `input/mission.cpp:161–185`.
- M5 — `input/mouse.cpp:47–52,106–137,160–163`.

[Ymir, e12c8689](https://github.com/StrikerX3/Ymir/tree/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core/src/ymir/hw/smpc),
relative to `libs/ymir-core/src/ymir/hw/smpc/`

- Y1 — `smpc.cpp:495–535,608–630`.
- Y2 — `smpc.cpp:376–397,738–800,870–897`.
- Y3 — `peripheral/peripheral_impl_mission_stick.cpp:59–86`.
- Y4 — `peripheral/peripheral_impl_shuttle_mouse.cpp:9–42` and
  [the input convention](https://github.com/StrikerX3/Ymir/blob/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core/include/ymir/hw/smpc/peripheral/peripheral_report.hpp#L51-L58)
  in `libs/ymir-core/include/ymir/hw/smpc/peripheral/peripheral_report.hpp:51–58`.

[TopEmu, dd5bbe39](https://github.com/Tower-of-Power/topemu/tree/dd5bbe395456f475263d1dcbbd79954f0e97323f/crates),
relative to `crates/`

- T1 — `top-saturn/src/profile.rs:23–29`, `top-smpc/src/lib.rs:193–257,594–607,621–628,700–740`.
- T2 — `top-smpc/src/intback.rs:14–31,124–417,435–440`.
- T3 — `top-saturn/src/controller.rs:206–229`, `top-saturn/src/tests.rs:274–275`.
