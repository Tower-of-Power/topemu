<!-- SPDX-License-Identifier: MPL-2.0 -->
# 32X CD RAM carts for homebrew boot stacks

- System — `32xcd` and cartridge `32x`, M6 R3, reference 798
- Status — draft, 2026-12-12
- Research — Codex, stage one under [CLEAN-ROOM](../../process/CLEAN-ROOM.md).
  A different author implements from this spec and authored tests.

## 1. Scope and evidence

A boot stack starts from CD and copies a program into cartridge memory.
A cartridge can also start first and use a CUE as a soundtrack without
booting a disc. The two paths require different boot selects and media
bindings (R 3–5, 42–45, 112–120, 131–146).

Both profiles here are **emulator-only**.
As the fork cautions, a pass means “the code is right” against its model.
It gives no assurance that the board will work (R 275–288).

M6 D12 and P6 select the
fork as the reference. Follow the executed path when its prose differs.
In particular, **the enabled 32X blocks both boards' mapper writes at
RV=0** (§2). This qualifies the unconditional page-write shorthand in P6.
Keep the [combined machine](system.md) unchanged outside these profiles.

Every cited row or paragraph below is **single-source** for the named
implementation, report or sample unless marked otherwise. Fork accounts
of console tests are reports only. There are no new hardware measurements.
Arithmetic and inferences inherit their premises. Recommendations and
test design are project policy.

| Key | Pin and path |
|---|---|
| F | [MicroNut99/ares_android@9a7010074fadf85f4297e5fb06b016402beb278e](https://github.com/MicroNut99/ares_android/tree/9a7010074fadf85f4297e5fb06b016402beb278e), default settings without diagnostic overrides. Paths start at `ares/md/` unless prefixed with `/` for the repository root |
| R | F [README-CD32X.md](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/README-CD32X.md), line numbers |
| X, P, E, M, I | F `cartridge/board/` files `mega-32x.cpp`, `ram-cart.cpp`, `everdrive-pro.cpp`, `mdp.hpp`, `edio.hpp` respectively |
| B, S | F `m32x/bus-internal.cpp`, `m32x/sh7604.cpp` respectively |
| H, Q | F `/ares/ares/scheduler/thread.cpp`, `/ares/ares/scheduler/scheduler.cpp` respectively |
| D, L, U | F `/desktop-ui/emulator/mega-cd-32x.cpp`, `/desktop-ui/emulator/mega-32x.cpp`, `/desktop-ui/settings/options.cpp` |
| T | Tower `2ecfbffc5e7e0a27c19709ea25381e063e6a1c24`, paths from repository root |
| O | One owner-supplied set and one targeted launch, identified in §7 |

## 2. Which bus cycles reach a board?

Main means the MD 68000. Cart addresses below are offsets in a 4 MiB
aperture. Match the CPU address first, then translate through the adapter,
then select the page or bank. ADEN, BK and RV are respectively D0 at
`$A15100`, D1–D0 at `$A15104` and D0 at `$A15106` (F
`m32x/io-external.cpp:176–213`, X 49–93, P 57–65, E 1351–1360).

**Disc first.** A PCB or PRO slot without a launcher leaves CART_IN
released. SH CART (word bit 8 at `$20004000`) reads 1 even though storage
is present. Main boots CD at `$000000–$3FFFFF`. The SH boot ROMs follow
the [CD handoff](system.md#4-firmware-handoff). Main selects the cart at
`$400000–$7FFFFF`, including the first 256 bytes. There is no 32X
vector overlay at `$400000`. D 48–66, F `cartridge/cartridge.cpp:14–29`,
`cartridge/cartridge.hpp:10–12`, `m32x/io-internal.cpp:4–23`,
`bus/inline.hpp:3–29,73–94`, X 5–17,49–93, R 279–283.

| ADEN | RV | Main at `$400000–$7FFFFF` | Main high windows | Main writes to `$A13000–$A130FF` delivered to child |
|---|---|---|---|---|
| 0 | either | Read/write | Neither | Yes |
| 1 | 0 | Incoming bus data, writes discarded | Enabled | **No** |
| 1 | 1 | Read/write | Neither | Yes |

Table evidence — F `cpu/bus.cpp:1–10`, `bus/inline.hpp:15–39,50–54,85–104,115–120`,
`cartridge/cartridge.cpp:87–101`, X 49–112, `m32x/bus-external.cpp:1–35,37–79`.
The adapter still receives its own I/O writes. Child I/O **reads** lack
this RV gate. Enabled high windows give Main read access to cart offsets
`$000000–$07FFFF` at `$880000–$8FFFFF` and read/write access to the 1 MiB
quarter selected by BK at `$900000–$9FFFFF`. BK selects within the current
map. It cannot itself select a physical page beyond 4 MiB.

**Cartridge first.** With CART_IN asserted, Main selects the cart low.
ADEN=0 passes accesses through. ADEN=1 reserves `$00–$FF` for the adapter
and gates the rest on RV as above. With RV=1 direct Main writes at
`$000100–$07FFFF` bypass storage except `$03F7F6–$03F7FF`. The MD+ port
can still see word cycles (§5). To write other window 0 storage, map its
bank into another window. With CD attached at `$400000–$7FFFFF`, the fork
ANDs CD and cart reads there when ADEN=RV=1. Writes there still target CD.
This contention rule differs from [ordinary Mode 1](system.md#2-main-bus-and-boot-select).
F `bus/inline.hpp:3–30,73–94`, X 49–93, E 1521–1523, R 54–61, 141.

**Both SH-2s.** Cached `$02000000` and cache-through `$22000000` reach
the same read-only cart map. The internal select extends through
`$03FFFFFF` after stripping the area bits, repeating the low 22 bits.
Neither board accepts SH stores. F
`/ares/component/processor/sh2/sh7604/bus.cpp:1–14,36–52,73–89`,
S 146–186, B 39–65,101–142, P 57–65, E 1351–1357.

### SH-2 reads across RV changes

Test RV at entry to **each external 16-bit read**. A long reads the high
word first, then the low word two bytes later. A cache hit skips this test.
A line fill reads eight words in ascending order, each with its own test,
then charges the fill cost. S 146–165, B 39–65, F
`/ares/component/processor/sh2/sh7604/cache.cpp:1–37`.

- **RV=0, either board.** Charge the normal read, then consult the board.
  An RV rise during that charge cannot switch this word to a wait or an
  invalid response. The next word sees the new RV. B 39–65,336–350.
- **RV=1, 16MB-PCB-CD32X.** Wait one SH clock at a time and retest until
  clear, then take the normal path. In the interpreter the retry uses the
  ordinary Main sync countdown (50 SH clocks per reload). In the
  recompiler each retry forces a Main sync check.
  B 6–12,39–65, S 58–102,136–144, H 83–95, X 5–10,38,
  F `cartridge/board/board.hpp:24–26`, P 21–98, R 281.
- **RV=1, Mega EverDrive PRO only.** Fix the word at entry, charge two
  SH clocks and return it even if RV falls during the delay. Skip the
  normal charge and board read, including §4's overlap bookkeeping.
  A long spanning a transition can therefore contain one normal and one
  invalid word in either order. B 6–12,39–65, X 5–10,38, E 1332,1509–1518.

**PRO word (single-source, F).** Let A be the even SH byte address after
removing the top three area bits, **before** the 4 MiB mirror or bank
translation. Let τ be the requesting SH-2's unsigned 64-bit scheduler
clock at that same entry, before either delay clock. Take bits
63–48 of the product of `$9E3779B97F4A7C15` and `τ XOR (A × 2²¹)`,
discarding overflow beyond bit 63. For a byte return the high half of
that word at even addresses and the low half at odd addresses. B 39–47,
S 146–165, H 25–29, F `/ares/component/processor/sh2/sh7604/bus.cpp:1–14,36–52,73–89`.

τ counts scheduler units. One SH cycle adds **K = floor((2⁶³ − 1) / f)**,
where f is three sevenths of the regional master frequency rounded to
whole Hz after scaling. K is 400,818,136,502 NTSC or 404,507,816,639 PAL.
Power seeds each clock with its registration ID (lowest free ID starting
at zero, cartridge before master before slave). At each scheduler exit,
including frame exit, subtract the minimum of (clock − ID) across all
threads from every clock. A lifetime cycle count alone loses this phase.
F `/ares/ares/ares.hpp:66–68`,
`system/system.cpp:122–133,188–203`, `cartridge/cartridge.cpp:73–85`,
`m32x/m32x.cpp:76–84`, `/ares/ares/scheduler/thread.hpp:3–4`,
`vdp/vdp.cpp:121`, S 68–94, H 35–38,48–57,72–74, Q 16–31,43–62,102–108.

Recompute on every read. For adjacent interpreter beats with no other
steps or rebase, the second samples τ + 2K after an invalid first word.
In the recompiler pending cycles do not advance τ until charged, so two
reads can sample the same τ. Equal A and τ always yield the same word.
Use interpreter traces for comparison (R 66–73, B 39–47, S 52–90, H 72–74).
For a synthetic NTSC example, start at τ=1 and hold RV high. A cache-through
long at `$22000000` gives `$3D3C` then `$EE9F` at τ=801,636,273,005.
Repeating the **first** address at that later τ gives `$8040` instead.

**Tower decision for the PRO word (approved by the orchestrator 2026-12-12).**
The fork's value is a hash of the ares scheduler's internal clock units,
seeds and rebasing. It is an artifact of that emulator's scheduler, not a
claimed hardware behaviour, and it cannot be reproduced without copying
the reference scheduler. Tower keeps the observable contract (the word is
fixed at entry, two SH clocks are charged, the normal read and §4 overlap
bookkeeping are skipped, a long spanning an RV change can mix one normal
and one invalid word) and returns **`$FFFF`** (byte reads `$FF`) as the
invalid word. Tests assert the delay, the mixing and the `$FFFF` value,
not the fork's hash. Software that depends on the hash is out of scope.

**PCB check (reference 861).** Both Tower paths wait for release and return mapped
data. Neither uses the PRO response. Play tests each word and resets its
Main countdown on each retry, unlike F's interpreter, but Main already
waits at the outer boundary. Exact also tests RV per 16-bit word. If RV
rises between the two words of a long read, only the second word waits.
Exact schedules each effect eight SH clocks after its aligned select, so
a long takes about 16 SH clocks without an RV stall. Play and F with timing
overrides off charge six clocks per normal word, or 12 per long. B 56–64,144–154,336–350,
F `m32x/m32x.hpp:277–282,298–301`. Tower
`e93a1ff85a6e910c04ff0369644759b294ee16ff` (single-source),
`crates/top-core/src/x32cd/driver.rs:23–42,65–92`,
`crates/top-core/src/x32/cooperative.rs:65–76,370–410`,
`crates/top-core/src/x32/pair/direct.rs:86–98,133–139`,
`crates/top-sh7604/src/play.rs:82–85,159–176,560–629`,
`crates/top-sh7604/src/master.rs:1578–1610,1669–1681`,
`crates/top-core/src/x32/driver.rs:1834–1847,1922–1925,1944–1953,2001–2010,2071–2092`,
`crates/top-core/src/x32/pair.rs:41,3257–3267`, `crates/top-core/src/x32/mod.rs:1672–1674`,
`crates/top-core/src/md/machine.rs:2766–2779,2854–2857`,
`crates/top-core/src/x32cd/ram_cart.rs:108–117`.
Physical RV behavior remains open in §8.

## 3. 16MB-PCB-CD32X

| Cart window | Disc-first Main address | Canonical page port | Power and system reset |
|---|---|---|---|
| 0, `$000000–$1FFFFF` | `$400000–$5FFFFF` | `$A130F0` | Page 0 |
| 1, `$200000–$3FFFFF` | `$600000–$7FFFFF` | `$A130F2` | Page 1 |

P 29–46,57–97, F `system/system.cpp:80,188–195`, X 123–129 and §2.
Each window keeps the low 21 address bits within the selected 2 MiB page.
The two windows can alias the same bytes. Reset restores the first 4 MiB
view and preserves SRAM.

- An **admitted** even-byte or word write with the upper lane selected
  sets the page from D10–D8 (byte bits 2–0). Ignore lower-only writes.
  Within `$A130xx`, A2 must be zero and A1 selects the window. Thus
  `$A13000/$A13002` are aliases and `$A130F4/$A130F6` do nothing.
  The latch has no readback. P 75–86, F
  `/ares/component/processor/m68000/memory.cpp:33–45`.
- At 16 MiB all eight pages are distinct. At 8 MiB only D9–D8 count,
  so 4–7 repeat 0–3. The 4 MiB cart ignores paging. Unsupported size
  settings fall back to 4 MiB in F. P 29–38,57–61,79–92.
- **README divergence.** R 286–288 describes writes with either RV.
  This holds at the latch and with ADEN clear. X 101–112 filters the
  whole /TIME range before P 79–86 with ADEN set. No PCB exception
  appears in that path. Use the §2 table for end-to-end tests.
- SRAM is 16-bit. Write the selected byte lanes independently. The
  hard lock blocks both data strobes, leaving reads and page changes
  available. P 64–86. A save state contains **all SRAM and both page
  latches**. Size and protection come from the mounted configuration.
  P 29–38,88–97, X 123–129, F `system/serialization.cpp:38–45`,
  `cartridge/serialization.cpp:1–4`.

### Shared battery files and desktop controls

The fork offers nine numbered 16 MiB carts **per type**. Each file follows
the slot across discs. Windows defaults to `Systems/` beside the program,
with a configurable home. Other platforms use the media home. Names are
`RAM Cart 16 MB-<n>.ram` and `EverDrive PRO 16 MB-<n>.ram`. Out-of-range
selection falls back to 1. Only a missing PCB slot 1 inherits the old
unnumbered file. D 21–61, R 15–19,27–32,43, U 108–131,185–196.

A missing slot starts filled with `$FF`. Existing bytes replace the prefix
up to capacity. The desktop saves the entire image on save/unload.
PCB words are stored high byte first. The file carries no page selection.
Write protection applies to guest storage writes, without suppressing the
save operation. D 80–105,239–258, P 29–55,68–73, F
`/nall/nall/vfs/file.hpp:38–42,64–66`, R 27–32.

**Create** writes an all-`$FF` cart. Replacing an existing one after
confirmation is how the fork clears it. It refuses creation during a
Mega CD 32X session. Its separate **Clear** control forgets the launcher
path only. Changes apply at next load. U 129–158,174–180, R 15–19.
Keep this storage separate from [regional BRAM and the CD backup cart](system.md#8-persistence-and-control-panel).

Tower's nine numbered batteries live in the Saves folder. A mounted file
has an exclusive lock on its sibling `.ram.lock` file, which remains in the
folder between sessions. Tower coalesces guest changes by 4 KiB page and
waits three seconds before an automatic flush. Hold, explicit save and
unload flush immediately. The I/O worker applies the pages to its image
and atomically replaces the whole battery file.

## 4. Mega EverDrive PRO in the fork

### Extended SSF

Eight consecutive 512 KiB windows address 32 physical banks (16 MiB).
Keep the low 19 bits of the cart offset within the selected bank.
Initially window n selects bank n. A remap affects both SH views and
Main. The controls are write-only. For these ports apply §2 first.
E 69–79,1351–1357,1615–1667,1684–1694, X 95–112.

| Register | Accepted write and effect | Evidence |
|---|---|---|
| CTRL0 `$A130F0`, window 0 `$000000–$07FFFF` | Require P (D15) for **any** change. Latch X (D14, 32X flag), W (D13, storage write enable), L (D12, LED), C (D11, release CART_IN) and bank (D4–D0). X and L have no observed mapping effect | E 69–79,1621–1651,1684–1709, R 47–50 |
| CTRL1–7 `$A130F2/F4/F6/F8/FA/FC/FE` | Window n begins at n × `$80000`, together covering `$080000–$3FFFFF`. A word or odd byte sets D4–D0. An even byte alone does nothing. W and P do not gate these registers | E 1621–1646 |
| CTRL0 byte edge | No lane test in this handler. Main duplicates byte data on both halves. Either byte address with bit 7 set can therefore program control and bank together. An ordinary byte 1 at F1 has no effect | F `/ares/component/processor/m68000/memory.cpp:33–45`, `cpu/bus.cpp:7–10`, E 52–53,1621–1639 |

W=1 and an unlocked slot are both required for ordinary data writes.
Each strobe updates its byte. C=1 immediately removes bootability.
Clearing C reasserts CART_IN only if the mounted image was bootable.
R 60–61 reports no C effect on the console, whereas the fork changes the
live bus select. E 1572–1581,1648–1651, F `cartridge/cartridge.hpp:10–12`,
`bus/inline.hpp:3–29,73–94`. See [U-0821](../../unknowns/U-0821-32xcd-pro-bus.md).

### Boot, reset and persistence

All rows reset X and L to zero and restore the identity map. The frontend
and the board distinguish the following cases (E 1285–1329,1339–1349,
1669–1695, D 45–84, R 42–45,62–65,74–77).

| Attachment | Power/reset | Storage |
|---|---|---|
| Disc first, no launcher | W=1, C=1, non-bootable | Load and save the whole shared slot. Reset keeps its contents |
| Bootable slot with launcher or ROM | W=0, C=0, cart low. A launcher may start the attached CD by software | Load the slot, refill banks 0–29 with the fork's deterministic test pattern, then place the program from offset zero. Repeat refill and placement on reset. Save the whole slot |
| Standalone PRO image without the shared slot | W=0, C=0. Load the program at zero. No menu refill on reset | Start with the pattern, then program, then per-game save in bank 31. Only this 512 KiB bank is exported |

The initial fill pattern starts at word `$5A5A` and advances by `$9E37` modulo 65,536
per physical word. The refill skips banks 30 and 31. Program placement
still covers complete big-endian words up to 16 MiB, so an overlapping
program can overwrite them. Guest write protection does not prevent
this staging. The README's report of a 256 KiB OS save file is distinct
from both emulator file sizes (E 1285–1329,1339–1349, R 62–65).

The fork's ordinary 32X loader infers PRO for a `SEGA SSF` prefix at `$100`
without detected SRAM or EEPROM. The desktop can instead put an SSF
image in the shared PRO slot even with a save declaration. For a CD
attachment it requires the selected PRO. Without CD, a sibling
`mega-pro.rbf` also triggers that path. The CD hint is device `C` in
the header at `$190`. F `/mia/medium/mega-32x.cpp:45–62,98–123`,
L 66–121,154–168. A shared launcher needs at least `$200` bytes.
The frontend looks for the FPGA file and same-stem `.cue` beside it.
The fork identifies configurations by digest, allows a model override
file and falls back to SSF for unknown configurations. It does not
execute a bitstream. D 62–79, E 191–218,1250–1252, R 90–107.

### Concurrent accesses and snapshots

The fork models a destructive overlap. With ADEN=1, RV=0, W=1 and
protection off, a Main write elsewhere can overwrite the last SH-read
cart word with the Main data if the accesses are within 1 µs. Examples
include work RAM, CD and VDP writes. /TIME writes are excluded. Writes
at most 1 µs apart form a burst. An ordinary SH cart read within the
burst or its 1 µs margins returns zero and replaces the addressed word
with the last write data. The read checks the recorded interval even
if W has since changed. This interval is a software approximation.
F `bus/inline.hpp:73–135`, `cartridge/cartridge.hpp:29`, E 10–20,81–87,
1509–1518,1596–1612. Keep it separate from the RV=1 response in §2.

E 1697–1710 saves RAM, banks, X/W/L/C and the recent read and disturbance
history, restoring the live C selection. That list omits the MD+ player
and EDIO file transactions. Tower needs deterministic restore for those
too (§8). No hardware state format is implied.

## 5. PRO MD+ audio

MD+ uses a CUE attached to the cartridge. The desktop passes it on the
bootable slot path (D 62–79). The fork enables the interface after parsing at
least one indexed track. It also has diagnostic force-on without media
and force-off switches (M 42–50,76–108). Without an enabled interface
there is no key response. Ordinary disc-first slots get no such CUE.
R 144–146 calls `$43F7FA` unmodelled. The generic board does mask to
22 bits, so an enabled overlay would recognize any delivered alias.
Do not infer automatic MD+ from the boot disc (E 1301,1359–1360,1521–1536).

| Cart address | Model when enabled | Evidence |
|---|---|---|
| `$03F7FA` | One word `$CD54` opens the overlay. Any other word there closes it. Byte writes do neither. Reads fall through to the mapped bank | M 121–144, E 1521–1536 |
| `$03F7F6/F8` | Open reads give `$5241/$5445` (RATE) | M 136–143 |
| `$03F7FC` | Open response word stays zero | M 116–119,136–166 |
| `$03F7FE` | Open read gives `$FFFF` busy or `$0000` idle. A word starts a command, a second waits, a third is dropped. Closing does not cancel accepted commands | M 121–144,168–175 |
| `$03F800–$03FFFF` | Open data reads give zero. No MD+ buffer writes implemented | M 121–144 |

On a read, open registers take priority over bank translation. On a
write, the command decoder can see a word even with W off or the
slot locked. An ordinary forwarded write can **also** update the
underlying bank if writable, including the direct port exception
in §2. X 74–91, E 1359–1360,1521–1536,1572–1579.

At each VBlank assertion, process at most one command before emitting
audio. Promote the waiting command without an idle gap. Busy tracks
command execution independently of music playback (F `vdp/main.cpp:134–150`,
X 114–117, E 1525–1528, M 168–177).

| Command word | Effect (M 146–166,188–192) |
|---|---|
| `$11tt` / `$12tt` | Start CUE track tt at zero once / repeat the whole track. Clear the paused selection on success. A missing, non-audio or empty entry silences playback |
| `$13xx` | Stop output and retain the current track, cursor and repeat mode for resume. Ignore xx. A second stop while silent clears the saved track |
| `$14xx` | Resume the saved track if any and clear the saved selection |
| Other | Finish without changing playback |

Power closes the overlay, clears busy, queue, answer, active track,
position and sample fraction. The reset routine leaves the paused
selection and repeat flag untouched (M 116–119, E 1669–1671).

The parser associates quoted FILE paths relative to the CUE with TRACK
numbers and INDEX 01. Use 75 sectors/s and 2,352 bytes/sector from file
start or the WAVE data chunk. End at the next indexed track in the same
file or at the payload end. Preserve data-track numbers as unplayable
entries. Mixed BIN/WAVE works. PREGAP and REM loop directives have no
effect in this parser. M 41–94, R 138–140.

Read whole signed 16-bit little-endian stereo pairs at 44,100 Hz.
The fork budgets pairs per VBlank at 59.923 Hz NTSC or 49.701 Hz PAL,
carrying the fraction. Divide samples by 32,768. A short final block
is padded with silence even on repeat, with position reset for the next
block. The per-frame command latency, full gain and zero response are
model choices (M 16–17,96–108,168–204, E 1525–1528, R 144–146).

## 6. SD files and existing Tower support

### EDIO is a separate interface

The PRO can expose a folder as an SD card through a byte FIFO, independent
of the MD+ track table, the launcher image and the battery file. The fork uses
`ARES_EDIO_SD` for the root (unset by default) and `ARES_EDIO_ROM` for
a guest-visible ROM path (default `/SHFX.32X`). It has a single open file.
No root means file opens fail. E 1614–1624, I 1–45,84–98.

Ports are word addresses in `$A130D0–$A130DF`. The §2 write gate applies.
At D0/D1 each write sends one byte, preferring the lower lane. A read
pops one byte duplicated across lanes, zero when empty. D2 reports
empty in D15 and available bytes capped at `$7FF`. D4 returns `$55A1`.
D6 is a wrapping 16-bit read counter starting at zero, despite the
millisecond label. Other reads preserve incoming data. I 28–45.

Send `$2B $D4`, opcode and its ones' complement, then arguments. Ignore
noise until a valid header. Numbers are big-endian. A string is a 16-bit
byte count and those bytes. The parser waits for the full request.
Status starts at zero. Distinguish immediate replies from stored status
(I 10–18,47–83).

| Opcode and payload | Reply or effect | Evidence |
|---|---|---|
| `$10` | Return `$A5` then stored status | I 78 |
| `$C0`, `$C5` byte + path, `$D2` path | Initialize succeeds. Directory load sets status 0 with a root, 4 without. Make-directory reports success without creating anything | I 79–82 |
| `$31` byte | Return ROM path string and set status 0 | I 83 |
| `$C9` mode byte + path | Close previous file. Read only unless bit 1 set. For writes, either bit in `$0C` set truncates/creates, otherwise `$10` set appends/creates, else update existing. Seek to start when mode masked by `$30` equals `$10`. Status 0 on open or 4 on failure | I 84–98 |
| `$CA` count32 | Return 4 without a file, else 0 and exactly count bytes, zero-filling short reads. No stored-status change | I 99–107 |
| `$CC` count32 | Zero count sets status 0 without a reply, even without a file. Nonzero without a file replies 4, stores 4 and expects no data. With a file see below | I 63–71,108–116 |
| `$CE`, `$CF` offset32 | Close succeeds. Absolute seek sets status 0 or 4 | I 117–118 |
| `$D0` path | Return 4 if absent, else 0, size32, five zero bytes and basename string. No stored-status change | I 119–129 |
| Other | Consume header and set success without implementing the operation. File DMA, USB and RTC are outside this model | I 1–9,130–134 |

### EDIO writes at capacity

**Fork (single-source, E 1614–1624, I 10–26,39–45,61–78,84–96,108–118).**
There is **no emulated capacity**. With an open file and nonzero count,
reply 0 before each block of up to 1,024 bytes. Buffer each complete
block before attempting a host write. Count all bytes received toward
completion, even on a short or failed write. Keep the previous status
until the final block, then store 0 and attempt a flush. Neither result
is checked. There is no final reply. A following `$10` returns `$A5 $00`.
The host stream alone determines the resulting position and bytes saved.
The fork neither retries nor rolls back a partial write and specifies no
fixed prefix or cursor on failure ([U-0823](../../unknowns/U-0823-32xcd-edio-capacity.md)).

**Tower decision (C9b, virtual card only; approved by the orchestrator 2026-12-12).**
Proposed rule for a nonzero write to a writable file — check the whole
request before granting the first block. Start at EOF for append or the
current position otherwise. Charge only growth beyond EOF, including
any gap. Use non-wrapping arithmetic. Allow an exact fit and overwrites
on a full card. If the bound would be exceeded, reply `$04` once, store
`$04` (so `$10` gives `$A5 $04`) and return to command parsing immediately.
Grant no blocks, consume no payload and leave the open handle, position,
length and contents unchanged. This reuses the no-file refusal framing
to avoid a partial save. It makes no claim about firmware or hardware.

### Reuse and divergences

- [Large-ROM mappers §3](../md/large-rom-mappers.md#3-what-real-hardware-the-names-describe)
  records Krikzz's **official** five-bit PRO, word writes, P/W/C,
  bank 31 backup and separate guest SSF-FS caching. [§6 and reference 783](../md/large-rom-mappers.md#6-ssfwide8-implementation-contract-partial-bank-amendment)
  define an emulator-only precedent with fixed slot 0, eight-bit banks
  and a special native SRAM window. Neither new profile inherits that
  SRAM exception (T `crates/top-core/src/x32/map.rs:175–194`).
- Tower already has five-bit PRO banks, W, a 512 KiB bank 31 and
  swapped aperture. Its low-byte write can remap window 0 without P.
  Its high-only write cannot set CTRL0. Compare §4. The Mode 1 conflict
  check explicitly refuses this mapper. T `crates/top-cart/src/mapper.rs:125–165,337–350`,
  `crates/top-cart/src/lib.rs:444–456,1168–1177`,
  `crates/top-core/src/mcd/bios.rs:206–223`, `crates/top-core/src/mcd/mod.rs:2978–2981`.
  Current combined disc boot requires an empty slot and no explicit
  board (T `crates/top-core/src/x32cd/mod.rs:614–623,638–654`).
- Tower's PRO transport already has RATE, key, busy, command/acknowledge
  and a writable buffer. An additional command replaces the pending one,
  as in the [PRO reference design K9](../md/cartridge.md) (**official**
  for that design). The fork keeps the first pending command, reads zero data
  and permits write-through. Tower's FIFO has different empty/status
  bits and an emulated-time timer. Those ports alone provide neither
  the file service above nor the PRO music player. T
  `crates/top-cart/src/transport.rs:128–167,212–226,267–330`,
  `crates/top-cart/src/lib.rs:872–895,1387–1394`, M 121–166, I 28–45.
- The [MegaSD player](../../../crates/top-cart/src/megasd.rs) and
  [pack importer](../../../crates/top-content/src/disc/mdplus.rs) supply track metadata,
  resident PCM and clocked playback. MegaSD has BATE, firmware-specific
  fades and CUE loop directives. Its provisional timing and mix belong
  to [HACK-0020](../../hacks/HACK-0020-megasd-command-model.md).
  The player requires a linear MD board without the PRO transport or
  save device. Desktop pairing skips 32X. T `crates/top-cart/src/megasd.rs`,
  `crates/top-content/src/disc/mdplus.rs`,
  `crates/top-cart/src/lib.rs:1593–1600`,
  `crates/top-session/src/settings.rs:935–976`,
  `apps/top-app/src/desktop/mdplus.rs:138–160`. Keep §5's semantics
  separate when reusing PCM facilities.

## 7. One targeted feature check

**O, single-source, 2026-12-12.** The owner's R-Type Leo 32X MD+FX V27
set is a **32X cartridge with PRO MD+ audio and a separate M92 FPGA
dependency**. It supplies no bootable CD32X data track. Only SHA-1
identifies the material here.

| Object | SHA-1 | Observation |
|---|---|---|
| Cartridge | `40be0f7e04bb26dcaa7551f3df7e68fd7ac8b3f2` | 12,058,624 bytes, exactly 23 half-MiB banks. SSF header at `$100`, save declaration at `$1B0`, no C in the device field, 32X module with both SH entry addresses in SDRAM |
| CUE | `f3e6ba467577c35759a81532f5b6ee38f82f3f06` | Track 1 MODE1/2352, then WAVE audio 2–19, explicit two-second pregap before 2 |
| Data track | `cbe29e0bd725ef1194f8c47619dd42078e841de2` | 150 identical-fill sectors, no Sega disc signature or boot program |
| First audio member | `9b47a56485f14bdc3600294faf1181e26ec75170` | 44.1 kHz 16-bit stereo PCM. Header inspection of all 18 WAVs on the source host found the same format, 391,318,416 audio bytes total |
| FPGA configuration | `b97c69dda97fd905129e92978daa588e20feca56` | Local digest comparison matched E 183, the R-Type Leo M92 configuration `$0209` |

The static check found MD+, EverDrive and missing-M92-core diagnostics
and two occurrences of the MD+ key paired with its port, alongside
command-port and mapper references. The scan cannot establish which instructions execute.
Compare F's no-disc selection (L 107–121, D 62–79) and R 107–124.
The matching model provides a bank 26 picture, input and sound interface.
The fork uses a separate host board model for live play. Plain SSF plus music
cannot supply that device. E 174–183,191–218,1264–1265,1458,1543,
F `cartridge/board/m92fx/m92fx_board.h:28–43,67,111–136`.

**Tower result — no partial launch with MD+.** At T, one headless
attempt using the original 32X cartridge and matching CUE via
`top --headless <cart> --device megasd --cue <sheet>` exited 1 at the
first command with “MD+ music requires a Mega Drive cartridge.”
The only exposed MD+ device refuses the 32X family before pack import
or emulation. No audio members were needed for that decision. No frame
ran and cartridge-only progress was not tested. O, T
`apps/top-app/src/main.rs:95–115`,
`apps/top-app/src/headless.rs:365–395,578–610,1435–1462`,
`crates/top-cart/src/identify.rs:425–433,529–540`.

Independent source checks explain the remaining limits. The SSF header
rule at this size selects standard SSF. The 32X session has no MD+
pack argument. Even past family selection, the current MegaSD importer
rejects mixed BIN sets, data tracks and explicit gaps, and the audio
alone exceeds its 256 MiB resident cap. These are separate constraints
(T `crates/top-cart/src/board.rs:371–400`,
`crates/top-session/src/settings.rs:1053–1094`,
`crates/top-content/src/disc/import.rs:319–326`,
`crates/top-content/src/disc/mdplus.rs:253–286`,
`crates/top-content/src/disc/budget.rs:11–20`, O). No M92 or FPGA
configuration loader was found in T's application or crate sources
(search terms `M92`, `m92`, `mega-pro.rbf`).

## 8. Implementation cuts and tests

Project policy per D12/P6 and the SsfWide8 precedent.
Present each choice as a visible emulator-only **board** in per-game
settings and running status. Keep the ordinary empty slot available.
No title-specific switch or hack. Write synthetic tests first, tagged
**single-source (F)** for §§2–6. Never use O as a regression fixture.

**C9a — PCB, slots and state.** Allow a populated non-bootable slot.
Implement §§2–3, including desktop slot management, missing/occupied
indication, protection, create and confirmed clear. Keep replacement
away from mounted files. Bind board, capacity, slot and protection to
session identity. Validate state before changing live SRAM or latches.
Separate snapshot restore from explicit battery persistence.

- Stamp both ends of each page. Write byte 7 to F0 and word `$0601`
  to F2 in each ADEN/RV row. When admitted expect pages 7/6 at
  16 MiB, 3/2 at 8 MiB and 0/1 at 4 MiB. Check the aliases, odd-byte
  rejection, lock with paging, same-page aliasing and both high windows.
- Hold an uncached read on each SH, release RV and compare with Main's
  last write. Attempt SH stores. Save with non-default pages and data
  outside both visible windows. Contrast reset, snapshot restore and
  cold reload. Switch discs in one slot, then slots with one disc.
  Check cancellation and isolation from BRAM and PRO files.

**C9b — PRO on 32X and 32X CD.** Compose §§2 and 4–6 with an explicit
boot mode, slot or per-game backing and independent MD+ pack selection.
Reuse the existing transport and PCM facilities where compatible. Preserve
track numbering, bound media sizes explicitly and diagnose unsupported
FPGA models separately. Model SD access with a bounded, prepared virtual
card and staged writes. Keep live paths, host timing and file handles out
of core. Bind media identity and save the queue, playback cursor and
fraction, paused selection, mapper and contention state, FIFO bytes,
partial transfers, file position and mutable card data.

- Cross P, W, C, byte lanes, protection and RV. Verify bank 31, remapping
  bank 0 elsewhere, direct window 0 suppression, port write-through,
  invalid SH responses, the overlap interval and both launch/reset paths.
- Check the §2 interpreter example, mirrored addresses, both byte lanes
  and RV changes during each kind of read. Restore during the two-clock
  delay and verify both the pending word and the next clock sample.
- Use an authored mixed CUE with a dummy track 1 and short stereo tones.
  Submit play 2, stop and play 3 before VBlank. Expect play 2 then
  silence, followed by continuation of 2 on resume. Verify busy across
  close/reopen, repeat padding, data-track silence and restore mid-command.
  Test a 1,025-byte SD write with two grants, short read, failed open,
  missing root and restore between blocks.
- If the §6 proposal is approved, repeat that write at EOF with 1,025
  then 1,024 bytes free. Expect two grants in the first case and one
  error with no prefix written in the second. Check status and cursor, an
  in-place overwrite on a full card and append after seeking to zero.

### Open hardware questions

- [U-0820](../../unknowns/U-0820-32xcd-pcb-page-delivery.md) — physical PCB latch delivery and RV edges.
- [U-0821](../../unknowns/U-0821-32xcd-pro-bus.md) — PRO byte lanes, C, window 0 and contention.
- [U-0822](../../unknowns/U-0822-32xcd-pro-media.md) — firmware-specific MD+, SD and backup behavior.
- [U-0823](../../unknowns/U-0823-32xcd-edio-capacity.md) — EDIO full-card replies, position and partial writes.

These remain **unknown** on hardware. They do not block tests of the
pinned emulator profiles.
