<!-- SPDX-License-Identifier: MPL-2.0 -->
# Dreamcast Maple transport and device replies (R-06)

[Plan](plan.md#mpl-top-maple-and-the-transport) · [Issue #2908](https://github.com/Tower-of-Power/topemu/issues/2908)

Holly walks a table in RAM. The port carries only the request and its reply.
A controller and its two accessories share that port but have distinct
addresses, functions and response times. A docked VMU runs a firmware
handler, including between write acknowledgements [1][2][6][9].

**Reading the tables.** Numbers in code spans are hexadecimal unless labelled
otherwise. Commands, lengths, bit numbers and offsets in prose are decimal.
Byte lists follow increasing SH-4 RAM addresses. A function mask or definition
is printed as a big-endian number, so FT0 is `00000001`, bytes `00 00 00 01`,
an SH-4 word load of `01000000`. LE means little-endian. Counts exclude the
header. Confidence applies to the cited behaviour, using the
[clean-room levels](../../process/CLEAN-ROOM.md#confidence-levels).
`official` here refers to Sega sections already checked in the pinned project
headers [1][2]. Firmware observations are `single-source` for the specified
revision unless corroborated.

## Host and DMA

**Registers** at physical `005F6C00`, 32 bits wide. `official` [1].

| Offset | Register | Behaviour |
|---|---|---|
| `04` | MDSTAR | Physical table base in bits 28–5, aligned to 32 bytes. |
| `10`, `14`, `18` | MDTSEL, MDEN, MDST | Bit 0 selects software (0) or end of vertical blank (1), enables DMA, and starts software DMA or reports busy, respectively. |
| `80` | MSYS | Bits 31–16 give the timeout in 20 ns units (reset 15,000 units). Bit 12 selects one shot. Bits 9–8 select 2 or 1 Mbit/s for values 0 or 1. Bits 3–0 delay hardware start in steps of 1.3 ms. |
| `84`, `88` | MST, MSHTCL | Read active in MST bit 31. Write MSHTCL to rearm one shot. |
| `8C` | MDAPRO | Write key `6155` in the high half. First and last allowed MiB are bits 14–8 and 6–0, relative to `08000000`. |
| `E8`, `F4`, `F8`, `FC` | MMSEL, MTXDAD, MRXDAD, MRXDBD | Transfer order selection, last source access and receive addresses. The examples below use normal game byte order. |

1. Configure MDTSEL and MSYS while disabled. With MDEN set, a software
   start needs MDTSEL clear. Hardware start sets busy at blank **exit**,
   then active after the delay. One shot needs rearming after firing.
   Clearing MDEN lets the current frame finish and suppresses completion.
   Normal completion clears busy and raises normal interrupt bit 12.
   Crossing blank **entry** while active raises normal bit 13 and the
   transfer continues. This is separate from an address overrun. `official` [1].
2. Each instruction has last at bit 31, port A–D in 17–16, pattern in
   10–8 and count N in 7–0. Leave other bits zero in fixtures. Pattern 0
   consumes the instruction, a 32-byte-aligned physical reply destination
   (bits 28–5), then N+1 frame words. The next instruction starts **4 ×
   (N+3) bytes** after this one, with no per-entry alignment. The descriptor
   controls transmission. The header independently declares N payload words.
   For example, a final port B condition request uses instruction
   `80010001`, a destination word, header bytes `09 60 40 01` and F.
   It occupies 16 bytes. Only the last eight bytes go on the wire.
   `official` [1][2], `consensus` for the walk [3][4][5].
3. Pattern 2 grants the gun the signal line and must be last. Ordinary
   communication is suppressed until pattern 4 releases it. Pattern 3
   resets the port. Pattern 7 waits about 160 µs. `official` [1][2].
   Treat these as single instruction words, with no frame or destination
   [3][5]. KOS leaves two zeros after its final gun instruction [4], which
   cannot establish a stride. Patterns 1, 5 and 6 are `unknown` [U-5271].
   TopEmu aborts with error bit 11 while Flycast skips a word [1][5].
4. An invalid table base on write or start raises error bit 8. A source
   read past the permitted range raises bit 9. Both terminate without
   normal completion. An illegal destination generates neither address
   interrupt. The host writes in 32-byte groups. Values beyond the reply
   and out-of-range write effects remain [U-5273]. `official` [1][10].
   Reserve 1024 bytes for the largest reply [3].
5. Silence yields the receive word `FFFFFFFF`. Bad parity yields
   `FFFFFF00`. Neither is a device error frame. The documented timeout
   starts with transmission and defaults to 300 µs [1][2][10]. Which
   receive edge satisfies it, how long requests interact with it and the
   exact store/interrupt instants remain [U-5271].

## Frame and timing

**Framing** (`consensus` [2][3][4][6]). Header bytes are command, destination,
source, payload length (0–255 words). An address uses bits 7–6 for port,
bit 5 for the main device and bits 0–4 for individual sockets. The host
has all six low bits clear. A reply reverses endpoints and the main unit
includes occupied sockets in its source. For example, a port A poll with
both sockets occupied has request header `09 20 00 01` and reply header
`08 00 23 03`.

**Wire order** [3][6]. Both lines idle high. Hold A low across four B
pulses to synchronise. Release A and start with A clocking B. During data
the falling clock samples the other line and the lines alternate roles.
Send each group of four RAM bytes in reverse order, even for opaque data,
most significant bit first per byte. Append one byte equal to the XOR of
all header and payload bytes. Terminate with falling edges B, A, A and
release the bus. The envelope and checksum occupy no DMA words.
`hw-measured` for the examples below. For a first data bit of one the VMU
capture goes directly from the four pulses to A falling with B high. Do
not require a fifth falling B edge as part of the preamble.

For W words **including** the header the continuous data portion has
32W+8 bits. At nominal 2 Mbit/s the two-word poll and four-word reply
would take 36 and 68 µs before framing or pauses. At 1 Mbit/s double
these figures. This arithmetic describes a continuous sender. An exchange
also includes both envelopes, turnaround, device clocking and gaps [1][3][6].

### Measurements from a controller with VMU and Jump Pack

`hw-measured` [6], one published capture, no console revision or MSYS
readback. Times in µs. Frame duration runs from the first falling A edge
through the final return to idle. Turnaround runs from that return to
the next falling A. These are wire intervals, excluding table fetch and
interrupt delivery.

| Transaction | Complete pairs sampled | Request | Turnaround | Reply |
|---|---:|---:|---:|---:|
| FT0 condition, main unit | 104 | 39.608–39.612 | 56.212–57.812 | 103.048–103.052 |
| FT1 block read, socket 1 | 10 | 54.996–55.016 | 280.852–282.564 | 5721.508–5803.832 |

To reproduce, use the two digital channels A=0 and B=1 at 250 MS/s
(4 ns resolution). Pair adjacent complete requests and replies with
alternating data clocks, matching lengths and zero XOR including the
checksum. Use uninterrupted sync and end sequences and exclude frames
with extra transitions. The ten selected read requests start at samples
2479462, 10821020, 14983881, 27504301, 40008800, 52529099, 65033559,
69212336, 81716795 and 94237215. These ranges describe only this sample.
Two landmarks, in samples from capture start [6]:

- The first poll spans 21010–30913. Its reply spans 45017–70780. From
  sync onset to the first data clock takes 3.200 and 2.984 µs respectively.
  The last checksum clock to idle takes 2.268 and 1.868 µs.
- The first read spans 2479462–2493212. Its reply spans 2563755–3994132.
  After the header, function and location, the gap between consecutive
  sampling edges is 130.444 µs. Subsequent long gaps recur every 128 bits
  (typically 113.584 µs). This agrees with the firmware sending 16-byte
  chunks [9]. The reply **starts** 337.172 µs after request onset. The
  capture does not establish that the console used reset timeout settings.

**Model differences** (`single-source` per model [1][5][7]). TopEmu currently
charges words and checksum at the selected rate in both directions and
stores a successful reply when the request ends. Flycast budgets three
extra bytes per direction and uses 2 Mbit/s out and 740 kbit/s back for
answered frames. Neither predicts both measured exchanges. In particular,
a single device bit period cannot reproduce the gaps inside a VMU read.
Keep the table cursor, last flag, response start, writeback and interrupt
as separately observable events when testing [U-5271].

## Commands and replies

**Common contract** (`consensus` [2][3][4][9]). Device request 1 returns
5 with 28 words. All-status 2 returns 6 with the fixed status and device
extension (48 words total on the standard pad and US VMU). Reset 3 and
kill 4 acknowledge with 7 and no payload. After power-up or reset the pad
waits for request 1. After kill it needs a port reset (`official` [2]).
The US VMU also learns its address on request 1 and ignores traffic after
kill until reinitialised [9].

| Status byte offsets (inclusive) | Meaning |
|---|---|
| 0–3, 4–15 | Function mask and three definition words, highest set function bit first. |
| 16, 17 | Area mask and connector orientation. |
| 18–47, 48–107 | Product and licence fields, space filled. |
| 108–109, 110–111 | Standby and maximum current in tenths of a mA. LE is the project choice [U-5274]. |

Command 8 carries data. Error bytes `FE`, `FD`, `FC` mean unsupported
function, unknown command and retry respectively. A host `FC` can also
ask the US VMU to rebuild its previous reply [9]. Device-specific errors
`FB` and `FA` are described below. Do not infer the pad's behaviour on
malformed writes from the VMU [U-5274].

**Function requests.** F is one selected function word, L a location word
(partition, phase, block high byte, block low byte), Z a zero word.
D(n) means reply 8 with n words **including F**. ACK means reply 7.
The rows describe successful exchanges. The FT number is the bit index
in F [4]. For example, FT8 selects `00000100` and FT9 selects `00000200`.
Evidence and exceptions follow the table.

| FT | Request and payload | Reply payload or effect | Evidence |
|---|---|---|---|
| 0 controller | 9 F | D(3), F and eight condition bytes | `official` [2] |
| 1 storage | 10 F Z / 11 F L | D(7), F and geometry / D(130), F, L and 512 bytes | `consensus` [6][8][9][11] |
| 1 storage | 12 F L and 128 bytes / 13 F L | ACK for each phase / ACK or file error on completion | `consensus` [8][9] |
| 2 LCD | 10 F Z / 12 F Z and 192 bytes | D(2), F and display parameters / ACK | `consensus` [8][9][11] |
| 3 timer | 11 F Z / 12 F Z and eight bytes | D(3), F and calendar without L / ACK | `consensus` [8][9] |
| 3 timer | 9 F / 14 F and four bytes | D(2), F and keys / ACK and sounder update | `consensus` [8][9] |
| 4 microphone | 15 F and control word | Subcommand 1 returns F, status/gain/reserved/count and sample words. Control 2 and gain 3 ACK. | `single-source` for subcommands [12] |
| 5 AR gun | No verified retail exchange | Separate from FT7. No condition inferred. | `unknown` [4], [U-5276] |
| 6 keyboard | 9 F | D(3), F and eight key bytes | `consensus` [13] |
| 7 gun | Poll FT0 with 9, use pattern 2 for aim | Controller buttons and a separate raster latch | `official` for latch [2], `single-source` for buttons [14] |
| 8 vibration | 14 F and effect / 9 F | ACK / D(2), F and last effect | `consensus` for setting, `single-source` for reading [15] |
| 9 pointing | 9 F | D(6), F and 20 bytes | `consensus` [16] |

## Visual Memory and memory cards

**Who answers** ([U-5270], `single-source` [9]). On the US v1.05 unit,
docking selects the fast oscillator and a dedicated mode. Hardware receives
frames into work RAM. The processor's interrupt handler chooses the reply
and supplies transmit data. A port reset reinitialises the address and
display. The standalone application does not keep running alongside the
handler. A model that commits a whole block on an ACK can be distinguished
from this firmware. Timing while flash programming masks interrupts remains
[U-5275].

**Discovery** (`consensus` [9][11]). Mask `0000000E` has definitions
`7E7E3F40` (timer), `00051000` (LCD), `000F4100` (storage). Standby and
maximum currents on this unit are LE, 12.4 and 13.0 mA. The controller
question [U-5274] remains open. A plain card can advertise storage alone.
Decode its own definition before using VMU geometry. From the most to
least significant byte (increasing RAM address), the storage word gives partitions
minus one, block size in 32-byte units minus one, write/read phase counts
(high/low nibble), then flags including removable bit 7 and CRC bit 6
(`single-source`, DreamPicoPort [8]). This VMU has one partition, 256 blocks of 512 bytes,
one read and four writes per block.

**Storage** [8][9][11].

1. Command 10 selects a partition in byte 0 of the word after F, with
   the other bytes zero (`single-source` [3]). Media info for partition 0
   gives 24 bytes after F. The US firmware
   defaults, as decimal LE halfwords, are last block 255, partition 0,
   root 255, FAT start 254 and length 1, directory start 253 and length 13,
   icon 0, user block count 200, then 31, 0, 128. When the root begins
   with sixteen `55` bytes, bytes 6–23 of this record come from root offsets
   `46`–`57`. Flycast tests a size field instead and its fallback ends in
   zero. Prefer the revision-specific record for that unit (`single-source` [9]).
2. Read at phase 0. For a write keep the block fixed and send phases 0,
   1, 2 and 3 in order. Each carries 34 payload words. Phase p covers
   bytes 128p through 128p+127. Finish with command 13, two words,
   **phase 4**. For block 37 decimal the final L is `00 04 00 25`.
   This confirms the command previously marked recalled [2] (`consensus` [8][9]).
3. The US firmware acknowledges a write before validating the stored
   phase data, programming and verifying it. The first expected phase
   starts an error record. A phase mismatch invalidates the sequence.
   A status or media-info query resets the expected phase to zero, so
   interleaving discovery can disturb an unfinished write.
   Command 13 compares the supplied phase with the expected next one,
   resets the phase counter, then reports accumulated errors. A bad read
   can return `FB` directly. In the one-word error payload the last RAM
   byte holds flags for partition (bit 0), phase (1), invalid or changed
   block (2), verify failure (3) and length (4). A successful phase ACK
   alone proves no persistence. `single-source` [9]. Flycast's unconditional
   final ACK misses these cases [11].

**LCD** (`consensus` [8][9][11] for the normal write). The parameter bytes
are `2F 1F 10 02`, starting with width and height minus one. The bitmap
has 32 rows of six bytes, one bit per dot. In the KOS raw orientation
byte 0 bit 7 is bottom right. Move left through descending bits and
then up a row. A set bit darkens the dot. Rotation for mounting belongs
at the display boundary [8][11]. On this firmware, bad partition,
phase, block or length sets bits 0, 1, 2 or 4 in the last byte of a
one-word `FA` reply. A well-sized FT2 read gets `FE`, whereas Flycast
returns 192 bytes from flash. Do not rely on LCD readback
(`single-source` per behaviour [9][11]).

**Clock, keys and buzzer** [8][9]. The calendar is a binary LE year,
month (1–12), day (1–31), hour (0–23), minute, second and a final byte.
KOS interprets the latter as weekday starting Monday at zero. The US
firmware writes zero on read and ignores it on set. Nonzero locations
get `FC`. Keep the emulated calendar independent of host time.
The condition word starts with active-low up, down, left, right, A, B
(bits 0–5). Mode and Sleep are forced released and the next three bytes
are zero in this revision. The sound word consists of two period/compare
pairs. The mono unit uses only the first pair to drive timer PWM. The
timer reload is 255 minus the period byte. The compare byte is an offset
from reload. KOS sends period minus the requested high time for this
offset and documents `00 00` as silence.
`consensus` for field layout, `single-source` for these firmware details.

## Controllers and other conditions

**FT0** (`official` [2]). After F, bytes 0–1 are an active-low LE mask.
Bits 0–7 are C, B, A, Start, up, down, left, right. Bits 8–15 are Z, Y,
X, D and a second set of up, down, left, right. Bytes 2–7 are analogue
slots 1–6. Definition bits 0–15 advertise buttons, bits 16–21 the slots.
Absent buttons read high. The standard pad advertises `000F06FE`,
consistent with its peripheral sheet and KOS despite the swapped middle
bytes in the system manual [2][17]. Slots are right and left trigger
(0 released to 255), X and Y (0 left/up, 128 centre, 255 right/down),
then two centred bytes. A neutral body is `FF FF 00 00 80 80 80 80` [6].

| Product candidate | FT0 definition | Digital interpretation | Slots 1–6 |
|---|---|---|---|
| ASCII STICK | `000007FF` | First pad, Start, A/B/C/X/Y/Z | No axes |
| Twin Stick | `0000FEFE` or `0000FFFF` | Left and right sticks use first and second pads. Left trigger/turbo X/Y, right trigger/turbo A/B, special D, Start. | No axes |
| Dreamcast Fishing Controller | `003F06FE` | Standard pad bits. Stick excursions can also activate directions. | Reel, acceleration Z, stick X, stick Y, acceleration X, acceleration Y |
| Maracas Controller | `003C090F` | A/B right/left shake, Start/C right/left button, Z/D right/left tracking lost | Zero, zero, first X/Y pair, second X/Y pair |

Masks except Twin Stick are `consensus` [17][18]. Product strings, physical
assignments and filler are `single-source` [18]. Flycast fills all six
unused stick slots with `80` and excludes C and Z on Twin Stick. KOS
includes both in its type mask, which is a capability query, not a bus
capture [17]. For fishing, the proposed positive directions are right,
down and away from the player, with rest near `80`. For maracas keep
the two positions independent of the shake bits. Hand order of the pairs,
calibration, the reel transfer function and exact identification fields
still need measurements [U-5272].

**Gun** [2][3][14]. The Dreamcast Gun profile has mask `00000081`,
definitions zero and `000000FE`. FT0 A is the trigger, with B, Start and
the first pad also present. The six remaining bytes are `00 00 80 80 80 80`
(`single-source`). The sensor pulse captures raster position at
`005F80C4` (SH-4 alias `A05F80C4`). A missed pulse supplies no new
coordinate [3]. Test a trigger with no beam separately from a beam event.

**Keyboard** [13]. The first definition byte identifies the layout
(`consensus`). KOS assigns 1–7 to Japan, US, UK, Germany, France, Italy
and Spain in that order. Flycast follows the layout with a key-count code
(2 for 92 keys, 5 for 104, 6 for 105), zero and `80` for keyboard-controlled
LEDs (`single-source`). In the condition, byte 0 is a pressed-modifier mask, left Ctrl/Shift/Alt/S1
then right Ctrl/Shift/Alt/S2 from bit 0. Byte 1 is LED state (Num, Caps,
Scroll in bits 0–2, Kana, Power, Shift in bits 5–7). Bytes 2–7 are six
simultaneous key codes, zero for unused, 1 for rollover, 4 for A. These
are key identities before layout translation or repeat. Flycast returns
zero for LEDs. `consensus` for layout, `single-source` for bit assignments.

**Mouse** [16]. Flycast advertises definition `000E0700` for three buttons
and three axes. It treats the first four bytes after F as buttons, options,
overflow and reserved space (`single-source`). KOS reads a 16-bit button
field and skips the next two bytes. Eight LE halfwords follow. X, Y and wheel
are relative with zero at 512, so `01 02` means +1. Left and right are
active-low bits 2 and 1 (`consensus`). Flycast clamps to 0–1023, centres
unused channels and names bit 3 as wheel click. KOS names bit 0 middle
and bit 3 side. The two sources do not settle physical switch wiring or
overflow behaviour [U-5276].

**Puru Puru** [15]. The four bytes after F in command 14 are:

| Byte | Meaning |
|---|---|
| 0 | Motor number in bits 7–4 (normally 1), continuous flag in bit 0, intervening bits zero. |
| 1 | Two three-bit powers in bits 2–0 and 6–4, ramp up in bit 3, ramp down in bit 7. |
| 2 | Frequency code. |
| 3 | Cycles per ramp step. |

`consensus` for layout and zero power to stop. KOS calls the lower field
backward and the upper forward. Flycast labels the signs oppositely.
Its pack definition is `01010000`. Command 9 returns the last setting.
Command 10 returns F and capability bytes `10 E0 07 3B`. Command 11 returns
F, Z and `02 00 tt 00`. Command 12 accepts the corresponding auto-stop
setting and ACKs. Flycast interprets tt as (tt + 1) × 250 ms.
These readbacks and scaling are `single-source`. DreamPicoPort estimates
roughly half the frequency code plus one in Hz, whereas Flycast uses the
code directly in duration calculations [U-5276].

## Known unknowns

- [U-5270] resolved for the identified firmware. [U-5275] covers the interval
  in which another command might be delayed or lost during programming.
- [U-5271] covers remaining host timing and illegal patterns. [U-5273]
  covers reply storage and [U-5274] controller status and malformed requests.
- [U-5272] covers special controller identification and sensor mapping.
  [U-5276] covers auxiliary function and switch behaviour.

[U-5270]: ../../unknowns/U-5270-dc-maple-memory-unit-docked-replies.md
[U-5271]: ../../unknowns/U-5271-dc-maple-frame-timing.md
[U-5272]: ../../unknowns/U-5272-dc-maple-special-controllers.md
[U-5273]: ../../unknowns/U-5273-dc-maple-reply-storage.md
[U-5274]: ../../unknowns/U-5274-dc-maple-controller-status-details.md
[U-5275]: ../../unknowns/U-5275-dc-maple-flash-busy.md
[U-5276]: ../../unknowns/U-5276-dc-maple-auxiliary-functions.md

## References

The keys below fix the repository and revision for every file range.
KOS paths start at `kernel/arch/dreamcast/`, with H for
`hardware/maple/` and I for `include/dc/maple/`. Flycast D means
`core/hw/maple/maple_devs.cpp`. Line numbers are inclusive.

- T — [TopEmu](https://github.com/Tower-of-Power/topemu/tree/aeec10cde333051d687173b292070daab19cff13), `aeec10cde333051d687173b292070daab19cff13`.
- K — [KallistiOS](https://github.com/KallistiOS/KallistiOS/tree/bc311e9a9c470a6c61df24e86e1465867d629c6d), `bc311e9a9c470a6c61df24e86e1465867d629c6d`.
- F — [Flycast](https://github.com/flyinghead/flycast/tree/b515623c6a88a10b76417891119cbe5c02faee23), `b515623c6a88a10b76417891119cbe5c02faee23`.
- P — [OrangeFox86, DreamPicoPort](https://github.com/OrangeFox86/DreamPicoPort/tree/ae7ed77e21b825e5126bfa4f33deb82a39aa841c), `ae7ed77e21b825e5126bfa4f33deb82a39aa841c`.
- V — [gyrovorbis, American VMU firmware analysis](https://github.com/gyrovorbis/vmu-bios-disassembly/tree/33343542c051ec85c93835fc770c02b55c42a527), `33343542c051ec85c93835fc770c02b55c42a527`. US v1.05, MD5 `322054c6d7b7ea5fd0388eee7b636fb0` (`american_v1.05.md5:1`).

1. Sega, *Dreamcast / Dev.Box System Architecture*, 2 September 1999,
   §§5.1.1, 5.1.6, 8.4.1.2, 8.5.2 via T `crates/top-holly/src/maple.rs:23–102,125–140,365–370,444–471`
   and `crates/top-holly/src/sb.rs:151–154,199–202`.
2. Sega, *FT0 Controller Function* rev 0.90 §§3–5 and *Dreamcast Controller*
   rev 1.00 §§3–4 via T `crates/top-maple/src/device.rs:4–29`,
   `controller.rs:11–44,52–57`, `frame.rs:4–20`, `function.rs:4–39`
   and `lib.rs:26–57,70–96` in the same directory.
3. Marcus Comstedt, [Maple Bus](https://mc.pp.se/dc/maplebus.html),
   4 February 2001, HTML lines 35–145, 393–491, 549–665, 859–878, and
   [Wire Protocol](https://mc.pp.se/dc/maplewire.html), 20 September 2000,
   lines 31–69, 79–93, 103–144. Unversioned pages.
4. K `include/dc/maple.h:134–181`, `H/maple_queue.c:47–88`.
5. F `core/hw/maple/maple_if.cpp:173–190,229–311`.
6. P `measurements/README.md:1`, [power-up capture](https://github.com/OrangeFox86/DreamPicoPort/blob/ae7ed77e21b825e5126bfa4f33deb82a39aa841c/measurements/Dreamcast-Power-Up-Digital-and-Analog-Player1-Controller-VMU-JumpPack.sal),
   Git blob `3693a75dd748909f8699d78bc2dc27b883291e76`, digital sample
   ranges above. See also P `README.md:84`, `inc/configuration.h:44–67`.
7. T `crates/top-machine-dc/src/lib.rs:51–55`, `maple.rs:61–133`,
   `schedule.rs:249–275` in the same directory.
8. K `H/vmu.c:56–90,104–155,346–419,464–509,542–600,665–672,713–757`,
   `I/vmu.h:246–269,405–452,544–551`. P `src/hostLib/peripherals/DreamcastStorage.hpp:121–131`.
9. V `tools/annotate/annotations.txt:287–312,385–461,473–532,1548–1554`
   and `american_v1.05.s:630–890,959–1048,1051–1199,1201–1323,1331–1442,1451–1646,1652–1896,8659–8690`.
10. T `docs/unknowns/U-5271-dc-maple-frame-timing.md:12–14` and
    `docs/unknowns/U-5273-dc-maple-reply-storage.md:12–13`.
11. F `D:488–524,531–674,679–801`.
12. K `H/sip.c:19–58,132–149,212–260`, `I/sip.h:89–96`, F `D:901–976`.
13. K `I/keyboard.h:74–82,139–146,177–183,195–201,433–441`, `H/keyboard.c:579–604,789–795`,
    F `D:1156–1216`.
14. F `D:1323–1415`, K `H/lightgun.c:13–22`.
15. K `I/purupuru.h:71–95`, `H/purupuru.c:20–33`, F `D:1020–1129`,
    P `src/hostLib/peripherals/DreamcastVibration.cpp:148–171`.
16. K `H/mouse.c:13–62`, `I/mouse.h:37–45`, F `D:1237–1255,1275–1308`.
17. K `I/controller.h:242–317,328–334,400–426,444–462`,
    `H/controller.c:28–38,148–181`.
18. F `D:26–31,77–115,137–212,245–282,289–314,1428–1559`,
    `shell/libretro/libretro.cpp:1855–1869,1896–1920,3303–3375,3450–3474`.
