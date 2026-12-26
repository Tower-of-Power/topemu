<!-- SPDX-License-Identifier: MPL-2.0 -->
# Saturn CD block timing and status reports (R-10)

A command answer, a completed operation and a new drive report are three
different events. For example, after Play, CMOK lets the host read the answer,
CSCT tells it that a data sector has been handled, and PEND marks the end of
the play range after repeats. The host can see many SCDQ updates in between
(CD pp. 28–31, TB #8 pp. 31, 37–38).

## Evidence and units

Under [plan decisions D1 and D7](plan.md#decisions), **official** below means
Sega's documented interface. **M** (Mednafen) and **Y** (Ymir, command model)
are each **single-source** for their timing and undocumented behaviour.
Computed times inherit that confidence. None is a console measurement.
Page numbers are printed pages. For TB #8 they identify the page being amended.

- **CD** — Sega, [System Library User's Guide, ST-162-062094](https://antime.kapsi.fi/sega/files/ST-162-062094.pdf),
  part 3, *CD Communication Interface User's Manual*.
- **TB** — Sega, [Saturn Technical Bulletins](https://antime.kapsi.fi/sega/files/Sattechs.pdf),
  #8, *CD Communication Interface Update*, 2 June 1995. Apply its corrections
  to CD, including the exception for failed drive communication.
- **OV** — Sega, [Saturn Overview Manual, ST-103-R1-040194](https://antime.kapsi.fi/sega/files/ST-103-R1-040194.pdf),
  pp. 6, 12, 43 (tables 2.2, 3.1 and 3.10).
- **M** — [Mednafen 1.32.1 at f0ee9d59](https://github.com/libretro-mirrors/mednafen-git/tree/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ss).
  Line numbers refer to `src/ss/cdb.cpp` unless specified. One tick here is
  1/11,289,600 s (`src/ss/smpc.cpp:700–702`), a model time unit. Sega gives
  the SH-1 clock as 20 MHz (OV pp. 6, 12).
- **Y** — [Ymir at e12c8689](https://github.com/ymir-emu/Ymir/tree/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core).
  Line numbers refer to `src/ymir/hw/cdblock/cdblock.cpp` under that directory
  unless specified. Y uses its own scheduler units.

## Command answers and HIRQ

**Official** (CD pp. 27–32, 73–76). HIRQ bits latch even when masked.
Writing zero clears a bit. Enabled factors share one interrupt line. Wait for
CMOK (bit 0), clear it, issue the command, then wait for CMOK to read the
answer. A WAIT means the block could not accept the work under current
conditions. The drive status and CD report remain valid. REJECT invalidates
the report. Neither calls for a data transfer. On a transfer request wait for
DRDY, move data through DATATRNS and issue End Data Transfer even for zero
words. The library handles this internally for the TOC, subcode and file info.

Before issuing another operation in the same completion group, wait for
and clear its end bit (CD p. 30, table 3.2). The library checks ESEL without
clearing it for the size and search result queries. Software reset and Abort
clear ESEL and EFLS respectively without waiting. Sega limits issue to 30
commands in 6.7 ms and 60 in 16.7 ms, with 34 in 13.3 ms during subcode
acquisition. These are host limits. Use status reports for polling (CD p. 29).

**Reference timing** (M 1648–1671, 1861–1885, 2544–2608, 4145–4158,
4201–4224). A word write to CR4 schedules attention. There is one pending
request. The block samples all four words together at dispatch and spends
84 ticks (7.44 µs) before answering, including WAIT and REJECT. A previous
operation's remaining work can delay dispatch. A premature write can replace
words before sampling or be lost when the answer clears the pending request.
The 500-tick idle wake-up is interruptible by the register write. Y schedules
execution 50 scheduler units after CR4 (Y 624–633, 1728–1736). The actual
write-to-CMOK distribution and overlap behaviour remain
[U-4860](../../unknowns/U-4860-saturn-cd-block-timing.md).

### Command map

All 46 base commands from [the host interface](../../../crates/top-cdblock/src/lib.rs).
Codes are hexadecimal (M 169–223). **Every normal answer raises CMOK**.
The table gives additional factors for successful commands. A dash means
CMOK alone. Bit assignments and completion groups are official (CD pp. 28,
30, 32, 52–53, 74–75). Offsets are **M ticks after that row's answer**,
assuming no intervening command. Drive events run independently. The open
tray exception and the undocumented E0/E1 pair are identified separately.

| Code and operation | Additional HIRQ and timing | Evidence |
|---|---|---|
| 00 status, 01 hardware info, 03 session info | — | M 2606–2621, 2659–2688 |
| 02 TOC, 20 subcode, 73 file info | DRDY (1) +128. End the transfer with 06. | M 2622–2655, 2880–2929, 3805–3861 |
| 04 initialize | Software reset sets ESEL (6) on completion. M also sets CMOK, EHST, ECPY, EFLS and MPED at +8192, possibly deferred to a pending answer. Plain initialization has no such event. | CD pp. 49, 78, M 2692–2721, 3977–3992 |
| 05 open tray | On a top loader, BUSY until opened manually. DCHG (5) and EFLS (9) precede OPEN, including manual opening. M lacks a working 05 handler. | CD pp. 53, 80, M 2722–2729, 3917–3923 |
| 06 end data transfer | For 61/63, EHST (7) +130. For 64, EHST +270 and BFUL (3) if full. No EHST for 02/20/73. | M 2733–2781 |
| 10 play | PEND (4) on final pause outside the range. Repeating seeks back without setting PEND. Sector events below. | TB #8 pp. 37–38, M 2785–2815, 2407–2459 |
| 11 seek, 12 scan | No dedicated completion bit. Outside the range, seek or scan can set PEND on pause if no repeat remains. | TB #8 table 4.5, M 2820–2877 for dispatch |
| 30 set device connection, 40 set range, 42 set subheader, 44 set mode, 46 set filter connection | ESEL +96 | M 2979–2993, 3012–3032, 3057–3079, 3103–3123, 3145–3167 |
| 31 device connection, 32 last destination, 41 range, 43 subheader, 45 mode, 47 filter connection (queries) | — | M 2996–3010, 3035–3055, 3082–3101, 3126–3143, 3170–3193 |
| 48 reset selector | ESEL +150 for one partition. For nonzero flags, +400 if any bit in 0xAC is set, otherwise +300. A pending 31 can delay completion. | M 3195–3243, 3925–3975 |
| 50 buffer size, 51 sector count, 53 actual size, 54 sector info, 56 search results | — | M 3248–3273, 3336–3378, 3435–3440 |
| 52 calculate size, 55 search FAD, 60 set sector length | ESEL +240, +300 and +0 respectively | M 3276–3332, 3380–3431, 3443–3464 |
| 61 get, 63 get and delete, 64 put sectors | DRDY +460 for either get, +300 for put. EHST follows 06. | M 3467–3555, 3560–3605 |
| 62 delete sectors | EHST +485, no host transfer | M 3527–3547 |
| 65 copy, 66 move sectors | ECPY (8) +300 and BFUL if full | M 3609–3667 |
| 67 copy error, 72 file system scope | — | M 3671–3677, 3786–3803 |
| 70 change directory, 71 read directory, 75 abort | EFLS 60 ticks after the file worker finishes or handles abort. For 70 with file ID zero, EFLS +400. | M 1070–1078, 1238–1253, 2568–2575, 3681–3784, 3910–3916 |
| 74 read file | EFLS at file end. M uses this in place of Play's PEND. Fetch buffered sectors separately. | CD p. 52, M 2411–2417, 3865–3906 |
| E0 authenticate CD | EFLS +200 for an audio first track, otherwise 60 ticks after the data check finishes. | M 1085–1116, 2568–2575, 2935–2964 |
| E1 authentication result | — | M 2969–2975 |

**Exceptions worth testing.** Sega describes an unsuccessful sector reservation
with EHST set and DRDY clear (CD p. 32). M returns WAIT for insufficient space
at issue (3571–3574). These observations concern different stages. For tray
removal M sets OPEN and DCHG together, then EFLS 4,000 ticks later (2131–2156).
Y groups all three factors CMOK, DCHG and EFLS for 05 (2012–2026). Y also adds
ESEL to 43 and 45, EFLS to 72, DRDY to 74 and PEND plus EHST to file completion
(Y 2452–2468, 2512–2532, 3229–3241, 3293–3301, 1229–1241). Keep these
differences separate from Sega's end groups.

For 11, M clears the play-end interrupt selection on a position seek, so
the out-of-range PEND described by TB #8 table 4.5 can be missed. The Stop
variant takes 380,000 ticks (33.66 ms) from BUSY to STANDBY in M (149,
1991–1994, 2180–2183, 2411–2417, 2820–2859).

## Seek and first sector

**Official.** OV p. 43 lists 400 ms for a one-third access at double speed,
75 sectors/s at normal speed and 150 at double speed. That single access
point leaves the seek curve open. TB #8 pp. 78–79, 83 disallows selecting
1× for CD-ROM, advises about 1 ms around software reset and warns of extra
latency after Stop. CD-DA plays at 1× (CD p. 78). Sega's
[CD library guide](https://antime.kapsi.fi/sega/files/ST-136-R2-093094.pdf)
p. 42 describes moving the pickup ahead of a file read.

**M prediction for a fresh FAD Play** (M 1887–1956, 1973–2012, 2185–2293,
2317–2332, 2361–2388, 2810–2815). FAD is the logical sector number plus
150 (CD p. 24). Assume a spinning drive, valid Q on the first attempt,
a data track, a free buffer and a sector within range. Count from the BUSY
answer. The target position changes after 500 ticks, included in 256,000
ticks of startup. From there to the first Q check, allow 12 double-speed
sector periods plus 26 ticks per frame forward or 28 backward. Add another
period for any backward move or a forward move of at least 150 frames.
Distance is from the drive's sector cursor to the target.

One period (75,264 ticks) later the block stages the target. Another period
later it processes that sector and raises CSCT. At zero distance this predicts
1,309,696 ticks (116.01 ms) from answer to first CSCT. Invalid Q, track/index
search and Play without moving the pickup take other paths. Y uses a five-step
seek countdown and checks drive readiness (Y 48–52, 859–887, 1000–1033).
Neither gives a measured latency curve.

## Reports and sector visibility

**Official** (CD pp. 28, 31, 39, 59–60, 76 and TB #8 pp. 31, 37–38).
The periodic report carries status with bit 5 set, flags and repeat count,
control/ADR, binary track and index, then a 24-bit FAD. SCDQ (10) marks
Q renewal. The usual update interval is 13.3 ms at 1× play, 6.7 ms at 2×
play and at most 16.7 ms otherwise. Communication trouble can lengthen it.
Command processing and an unread answer protect the response registers.
After the read, the next drive communication can publish a report. Reading
the periodic status issues no command.

**Reference differences** ([U-4861](../../unknowns/U-4861-saturn-cd-block-periodic-report.md)).
M reloads 187,065 ticks (16.570 ms) when idle. Its drive steps during play,
scan and even pause schedule a report 17,712 ticks (1.569 ms) after the step,
recurring at sector cadence (150,528 ticks for audio, 75,264 for data).
So applying the idle period to every non-PLAY state misses this distinction.
M can still raise SCDQ while protecting unread words. It tests whether the
last answer was read, leaving a window before a pending command answers
(M 606, 1861–1884, 2293–2311, 2361–2399, 2483–2510, 4133–4136).
Y uses a nominal 60 Hz idle rate and suppresses both publication and SCDQ
from CR1 write through CR4 read (Y 587–593, 624–633, 1045–1058,
`include/ymir/hw/cdblock/cdblock_defs.hpp:53–62`). Both use the CR4 read
as acknowledgement. [TopEmu's current report clock](../../../crates/top-cdblock/src/report.rs)
keeps SCDQ running, protects pending and unread responses and uses the idle
period outside PLAY.

**Official** (CD pp. 23, 28, 38, 47, 52, 92 and TB #8 pp. 37–38). During
PLAY, FAD N is in flight. N−1 can be fetched if retained. CSCT (2) covers
both storage and discard. A change out of PLAY can leave the last sector
uncertain until BUSY clears. After pause the reported position is one past
the last stored sector. At normal play end it is one past the inclusive end.
The 24 partitions share 200 sectors. Zero reported free sectors alone does
not prove BFUL because the system can reserve space. Full pauses reading
with BFUL. Reading resumes where it stopped when space returns. Selector
changes take effect within one FAD of the response.

**Reference differences** ([U-4862](../../unknowns/U-4862-saturn-cd-block-buffer-timing.md)).
M updates the destination count before CSCT on a retained sector. It checks
for BFUL on that same step, then at report time checks end of range before
entering a full-buffer pause. Freeing space in range can restart seek startup
from a command completion or a later pause update (M 772–794, 1750–1779,
2078–2098, 2317–2332, 2399–2468, 2770–2778, 3543–3547). Y raises CSCT only
on insertion and checks for an already exhausted pool before routing another
sector (Y 988–994, 1110–1149). Neither establishes the physical delay.

## Authentication result

**Official scope.** Sega's [Disc Format Standards, ST-040-R4-051795](https://antime.kapsi.fi/sega/files/ST-040-R4-051795.pdf)
pp. 25–26, 30 distinguish the system ID's 16-byte hardware identifier from
the security code that follows the system ID. CD pp. 74–75 list neither
authentication command. The [SGL reference](https://antime.kapsi.fi/sega/files/ST-238-R1-051795.pdf)
pp. 150–151 covers CD-DA output control and sound command queue capacity.
It supplies no disc-type result or drive timing.

**M** (1085–1116, 1515–1527, 1540–1551, 2317–2331, 2485–2496, 2598–2602,
2935–2975). E1 returns a type in CR2. Power-up or removal leaves 0. E0 assigns
1 for an audio first track. For a data first track M reads FAD 150 and
reports 4 on a matching hardware identifier or 2 otherwise. The check omits
a physical ring seek. While the data check runs, commands including E1
receive an all-ones rejection and periodic reports carry BUSY with invalid
payload. Before authentication, type zero suppresses data routing even
though CSCT can still occur. Y sets 4 for CD authentication regardless of
media and raises EFLS and CSCT in the command handler (Y 3380–3438).

For audio, M signals EFLS 200 ticks (17.7 µs) after answering E0. For data,
allow for the seek and read at FAD 150, the file worker's next opportunity
to process the sector and another 60 ticks before EFLS. The idle worker
wakes every 500 ticks, but pending commands can delay it (M 1650–1658,
2568–2579, 2951–2963).

These are image-model results. Neither identifies how an original and a
ringless disc with the same system area differ on hardware. An initial zero
also leaves E0 with an empty drive untested. The remaining cases and the
console experiment are in [U-4863](../../unknowns/U-4863-saturn-cd-block-authentication-result.md).
