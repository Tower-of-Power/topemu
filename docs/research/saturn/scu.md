# Saturn SCU DMA and DSP (R-07)

For [SCU-07 and the DSP interpreter](plan.md), use Sega's final precautions
(P) where they amend the manual (S). The [sources](#sources) below use
printed pages, bulletin item numbers and pinned source lines. **Official**
describes Sega's programming contract. **Consensus** means independent
models agree without contrary evidence. A named model's behaviour is
**single-source** unless marked otherwise. **Unknown** marks a hardware
question. None of the timings below is a console measurement.

## DMA legality

For levels 0, 1 and 2, check both the route and the address controls.
The same route restrictions apply to a direct transfer and to the **payload**
of each indirect entry. A is the external bus, B serves the video and sound
chips, and C here means high work RAM. The DSP has a separate path to each
bus (S pp. 16–18, figs. 2.2–2.3).

| Source → destination | Software rule | Direct request in the references |
|---|---|---|
| A → B or C | Permitted, subject to device and add rules (official S p. 17) | Accepted (consensus M1, Y1) |
| C → B | Permitted, including VDP2 writes (official S p. 17, P2, P18) | Accepted (consensus M1, Y1) |
| B → C | Permitted from readable SCSP and VDP1 areas. VDP2 reads prohibited (official S p. 17, P2) | Both accept even VDP2 as a B source (M1, M3, Y1). Returned data on a forbidden read is unknown |
| B or C → A | Prohibited (official P1, supersedes S fig. 2.2) | Both attempt writes (M1, M3, Y1). Device effects unknown |
| A → A, B → B, C → C | Outside the routes in S fig. 2.2, including transfers between different B devices | No payload write or normal end. DMA-illegal instead (consensus M1–M2, Y1, F1) |
| Low work RAM, CPU peripherals or SCU registers on either side | High RAM is the only work RAM allowed (official P4). Other endpoints outside S fig. 2.2 | Same direct rejection (consensus M1–M2, Y1, F1) |

DMA-illegal is vector `4C`, level 3, IST bit 12. Normal ends for levels
2, 1, 0 use `49`, `4A`, `4B` respectively (official S pp. 27, 33, 59).
The check above predicts the request, independent of interrupt masking.
Mednafen validates before fetching data. Ymir can fetch the first aligned
source word before rejecting a direct request (M1, Y1). A side-effecting
source therefore still needs a test.

The software models classify 27-bit addresses as A `02000000–058FFFFF`,
B `05A00000–05FBFFFF`, C `06000000–07FFFFFF` (M1, Y1). These ranges
include holes and mirrors. MiSTer extends B up to `05FDFFFF` and recognises
only `06xxxxxx` for C (F1). Decode at those fringes is unknown. Passing
a bus check alone cannot establish that the device accepts the access.

### Adds, updates and starts

| Field or combination | Allowed setting (official S pp. 41–46, P3, P16–19) |
|---|---|
| Read add, DnAD bit 8 | 1 advances four bytes. Only external area 4 (A I/O) permits 0, fixed. Read update requires 1 even there |
| Write add, DnAD bits 2–0 | Codes 0–7 mean 0, 2, 4, 8, 16, 32, 64, 128 bytes. C requires 2. B permits all eight without update |
| Write update enabled | B requires code 1, C code 2. P19 lists 2 for A as well. Without update P18 lists 2 for A and also 0 in area 4. P1 still bars A writes |
| B destination | Apply the stride per 16-bit write. Code 1 places the two halves consecutively. VDP1 registers require word accesses |

Byte counts can have unaligned ends (official S p. 16). For example, four
bytes to aligned B RAM with code 2 put the halves at offsets 0 and 4,
leaving bytes 2–3 intact (S pp. 43–45, Y1). Neither software model rejects
all forbidden adds. Mednafen selects writes by alignment, remaining length
and stride. Ymir adjusts individual edge writes and suppresses writes to
VDP1 registers even on its paired path (M1, M3, Y1). Exact odd-address
effects and register writeback outside the contract remain
[U-4830](../../unknowns/U-4830-saturn-scu-dma-legal-setups.md).

- **Official** (P20–23, P35, S pp. 41–42, 45–48). Enable gates each
  level. Factors 0–6 select V-blank-in, V-blank-out, H-blank-in, timer 0,
  timer 1, sound request or sprite draw end. Factor 7 additionally requires
  the start bit. One retrigger waits for completion. Never rewrite an active
  level's registers. P23 warns of a hang for DnMD or DnAD.
- **Official** (S pp. 41, 47–48). Service order is **2, 1, 0**. A higher level waits for
  hand-over, interrupts the lower transfer and releases it to resume.
  Priority is guaranteed for at most two channels including DSP DMA.
  Starting 2 during 1 risks malfunction. Three channels lose the priority
  guarantee. Neither warning specifies an illegal interrupt (P20, P35).
- **Model differences**. Mednafen queues one start and services 2 first.
  Ymir also chooses 2 first but skips active channels on event triggers.
  MiSTer takes pending DSP, 0, 1, 2 in that order when idle (M2, M4, Y2,
  F2). Arbitration with DSP and the exact preemption boundary are unknown.
  P13–15 withdraw status functions and forced stop and disallow count
  readback. Mednafen's forced stop drops active and queued requests (M2).

### Direct and indirect completion

Direct mode runs one byte count from DnR to DnW. DnMD bits 16 and 8
select read and write address update independently (official S pp. 18,
22, 41–46). A zero count selects the maximum for the register width,
1 MiB at level 0 and 4 KiB at levels 1 and 2 (consensus M1–M2, Y1–Y2).

In indirect mode put the table in high work RAM and point DnW at its
start. Align the whole table to a power of two covering its length, at
least 32 bytes. Two entries need 32-byte alignment, three need 64.
Each entry contains three long words in order, **byte count, destination,
source**. Set source bit 31 on the last entry. Fetch successive words
four bytes apart. With write update, DnW ends just past the last entry,
otherwise it retains the table base. Only the completed list earns a
normal end (official S pp. 19–20, 23–25, 41, P4, P25, consensus M2, M4,
Y1–Y2). DnR has no defined payload role in this mode.

| Case | Evidence and confidence |
|---|---|
| Entry count on levels 1 and 2 | All three models load 20 bits. Both software models expand zero to 1 MiB on **every** level (consensus M2, Y1, F2). An entry of `1004` hex distinguishes this from a 12-bit count of four |
| Table walk | Mednafen clears the low two pointer bits and can fetch on any decoded bus. Both software models use read add even for descriptor fetches, so fixed read repeats one word. MiSTer steps by four and has B and C table paths (M2, Y1–Y2, F2). None establishes safe misalignment |
| Read update | Mednafen leaves DnR alone, Ymir can store the final payload read position (M4, Y2). Unknown on hardware |
| Invalid route in a list | **Official P24** says DMA-illegal does not occur during indirect execution and warns against relying on IST bit 12. It does not specify progress or normal end |
| Bad first entry | Mednafen never activates the level and signals neither end nor illegal. An undecodable table pointer also prevents start. Ymir explicitly raises illegal on a bad first route, even with more entries (M2, Y2) |
| Bad later entry | Mednafen ignores the failed setup result. That path gives no reliable completion rule. Ymir skips a bad middle entry and raises illegal on a bad last one. MiSTer terminates on route error and sets the illegal request even in list mode (M4, Y1, F1). These exceptions cannot override P24 |

## Duration and bus ownership

**Official** (P8, P12, S pp. 47–48). Continuous CPU writes on A or B
can postpone the start of A → B. Once it starts, CPU accesses to those
buses wait. Sega forbids such accesses because the wait can prevent
SDRAM refresh and hang the machine. A trigger, first grant, last write and
end interrupt are distinct observations.

**Single-source model** (M3–M4). For an aligned long word with ordinary
increments, Mednafen overlaps the read with the writes. Charge the slower
side, carrying any uncovered read time to refill or completion. The
following are system clocks for the data path, excluding startup, table
fetches, contention and interrupt delivery.

| Side | Per 16-bit access | Example for four bytes |
|---|---|---|
| A, CS0/CS1 | In the selected ASR0 half, nonzero bits 3–2 select 2 plus bits 11–8. Otherwise 5 plus bits 7–4 plus bit 13 for reads or 14 for writes | Two accesses. CS0 with a zero half costs 10 |
| A, dummy or CS2 | 16 or 8 respectively | CS2 → C costs 16 |
| B, VDP1 RAM or VDP2 | 1 plus any extra VDP2 write wait | C → VDP1 RAM normally costs 2. CS2 → VDP1 RAM costs 16 |
| B, sound | 13 | C ↔ sound costs 26. CS2 → sound also costs 26 |
| C, high RAM | No ordinary charge. Every 31st long read adds 6 to the read side | Affected C → VDP1 RAM word costs 6 instead of 2 |

Mednafen asserts external halt on both SH-2s when the highest active
payload uses C. It does not assert it for A → B, even over a suspended C
transfer. It can also force early completion (M4). Ymir drains transfers
subject to bus waits and approximates immediate-start interrupt latency
separately (Y2). MiSTer waits on the CPU bus grant and on participating
bus controllers before starting or finishing (F1–F2). None supplies a
verified startup constant or a measured CPU stall. For
[U-4831](../../unknowns/U-4831-saturn-scu-dma-duration.md), compare two
lengths per route, time the first and last write separately from the ISR,
and count slave progress in cache and in high RAM. Repeat with a pending
lower C transfer and with a table in C.

## DSP flags

An operation word runs the ALU alongside X, Y and D1. The ALU sees the
old accumulator and P. A 32-bit result keeps AC bits 47–32 for a wide
move. Y can copy the result into AC, while D1 can take bits 31–0 or
47–16 of that same result. Flags change even without a copy to AC
(S pp. 91–104, 114, 119, consensus M5, Y3, F3).

Here A and P denote their low 32 bits except for AD2. S is the indicated
result bit, Z tests all indicated result bits for zero. Carry and borrow
are unsigned. **Keep** preserves the previous flag. **Latch** sets V
on signed overflow at the given width and otherwise preserves it.

| Code | Operation | S | Z width | C | V | Evidence |
|---|---|---|---|---|---|---|
| 0 | NOP | keep | keep | keep | keep | official S p. 93 |
| 1 | AND | 31 | 32 | 0 | keep | official S p. 94, consensus M5 Y3 F3 |
| 2 | OR | 31 | 32 | 0 | keep | official S p. 95, consensus M5 Y3 F3 |
| 3 | XOR | 31 | 32 | 0 | keep | official S p. 96, consensus M5 Y3 F3 |
| 4 | ADD, A + P | 31 | 32 | carry out of bit 31 | latch 32 | S p. 97, M5 Y3 F3, disputed V |
| 5 | SUB, A − P | 31 | 32 | 1 if A < P | latch 32 | S p. 98, M5 Y3 F3, disputed V |
| 6 | AD2, full AC + P | 47 | 48 | carry out of bit 47 | latch 48 | S p. 99, M5 Y3 F3, disputed V |
| 8 | SR, arithmetic right | 31 | 32 | old A bit 0 | keep | official S p. 100, consensus M5 Y3 F3 |
| 9 | RR, rotate right | 31 | 32 | old A bit 0 | keep | official S p. 101, consensus M5 Y3 F3 |
| A | SL, left with zero fill | 31 | 32 | old A bit 31 | keep | official S p. 102, consensus M5 Y3 F3 |
| B | RL, rotate left | 31 | 32 | old A bit 31 | keep | official S p. 103, consensus M5 Y3 F3 |
| F | RL8, rotate left eight | 31 | 32 | old A bit 24 | keep | official S p. 104, consensus M5 Y3 F3 |

**Arithmetic confidence.** S/Z widths and unsigned carry or borrow follow
M5, Y3 and F3 (consensus). S pp. 97–99 describe V as zero otherwise,
and p. 97 mentions 48 bits even for low-word ADD. S p. 51 and P36 specify
read-clear. All three models latch signed overflow until read. Treat each
as single-source against the conflicting text, with silicon **unknown**.
For addition, equal-sign inputs producing the opposite sign overflow.
For subtraction, opposite signs and a result sign different from A do.
Try `7FFFFFFF + 1` then `0 + 0` before reading the port. The models
predict Z and V both set. Contrast `0 − 1` (S and C, no new V) and
`0000FFFFFFFF + 1` under AD2 (Z clear despite the zero low word).

### Execution and RAM

- **Official** (S pp. 77–79, 85–86, 89–91, 122, 154–155). Program RAM is
  256 long words. A taken JMP, MVI to PC or taken BTM executes the
  prefetched word. MVI to PC saves its successor in TOP. BTM branches
  to TOP for nonzero LOP. LPS repeats the following word LOP + 1 times.
  The software models budget one instruction per two system clocks
  (consensus M6, Y4). On BTM, both and MiSTer decrement LOP from zero
  to `FFF` despite S p. 154 specifying no action at zero (disputed,
  M6, Y4, F4). Documented
  conditions test Z, S, C or T0. ZS accepts either flag, NZS requires
  both clear (S pp. 122–131, 143–152, M6, Y4).
- **Consensus** (M5–M6, Y3–Y4). A signed RX × RY uses the old inputs.
  A move from RAM to AC or P sign-extends 32 bits. Each of four 64-word
  banks uses its own six-bit CT. M reads in place, MC requests a post-
  increment. Multiple reads of one bank see the same word and advance
  at most once. Explicit CT writes override that increment. A D1 store
  into a bank read in parallel is suppressed. Test counter side effects
  separately, especially with an odd CT and an immediate store.
- **Conflicts** (M5, Y3, F4). On simultaneous X and D1 writes to RX or P,
  Mednafen gives D1 the last write. Ymir and MiSTer protect X. Undefined ALU codes
  7, C, D and E pass AC through with flags unchanged and leave the other
  fields active in both. Unassigned D1 destinations 8 and 9 discard the
  write, but a source can still advance CT. Both supply all ones for
  unused D1 sources. For class `01`, Mednafen consumes a no-op word.
  Ymir fetches but dispatches no command to advance PC (M6, Y4).
  Reserved encodings remain **unknown** on hardware.

### DSP DMA, control and interrupts

**Official** (S pp. 51–54, 79, 87–89, 133–140, P16, P18, P27). T0 marks D0 DMA.
RA0 and WA0 hold external addresses in four-byte units.
Each ready long word advances the selected CT. DMAH preserves the starting
external address and count. B → DSP data RAM requires add code 2. END
stops execution with the following PC and lets data DMA finish. M7 and Y5
use an eight-bit word count (zero gives 256), increment B reads by four
bytes and split B writes high half first with a stride per half. Both
serialise a second transfer. Mednafen budgets two clocks per high RAM
word. Ymir can move the entire block before the next instruction. T0
duration and competing bank accesses are **unknown**.

For program RAM, S p. 89 pairs DMA with MVI to PC. Mednafen buffers
incoming words until a synchronising instruction such as MVI to PC, then
writes from the selected PC, flushes prefetch and resumes at TOP. Ymir
can write from the fetch PC before the following instruction executes
and also restarts at TOP (M6–M7, Y4–Y5). First visible word, overlap
with fetch and END during a program load remain **unknown**.

| CPU or DSP action | Rule and evidence |
|---|---|
| PPAF `+80`, 32-bit write | EX (16) starts or stops. EP (25) pauses and PR (26) releases an executing program. ES (17) steps and LE (15) loads PC from bits 7–0 only when stopped (official S pp. 51–52) |
| Combined write while running | All three give EP precedence over PR and bypass the normal EX/ES update on pause commands. Mednafen applies LE independently after the step decision. Ymir checks LE first and refuses it while running unpaused. MiSTer requires old EX clear for both step and PC load (M8, Y6, F4). Exact ordering unknown |
| Paused readback | All three report EX clear while paused. A paused DSP can retain its execution state for PR to resume (consensus M8, Y6, F4) |
| PPD `+84`, PDA `+88`, PDD `+8C` | With execution stopped, PPD writes and increments PC. PDA selects bank in bits 7–6 and word in 5–0. PDD reads or writes then increments the port address. Running accesses are prohibited (official S pp. 53–54). Both models ignore running PPD/PDD writes, return all ones on PDD reads and still accept PDA (M8, Y6) |
| END versus ENDI | Both clear EX in ordinary execution. ENDI sets E and requests vector `45`, level A. Starting with E still set prevents another end interrupt (official S pp. 27, 52, 88, 157–158, P26, M6, M8, Y4) |
| PPAF read | Returns T0, S, Z, C, V, E in bits 23–18, EX in 16 and PC in 7–0. Clears V and E. Reading during execution may lose the end interrupt (official S pp. 51–52, P36). Mednafen drops the DSP request line on read. MiSTer drives it from E. Ymir clears the two flags separately from SCU interrupt status (M8, Y6, F4) |

For [U-4832](../../unknowns/U-4832-saturn-scu-dsp-flags-and-control.md),
capture flags after stopping. Run a separate interrupt experiment without
polling PPAF, then add a single read at successive offsets around ENDI.

## Sources

- **S** Sega, [SCU User's Manual](https://antime.kapsi.fi/sega/files/ST-097-R5-072694.pdf),
  third version, ST-097-R5-072694. **P** Sega,
  [SCU Final Specifications: Precautions](https://antime.kapsi.fi/sega/files/ST-210-110194.pdf),
  ST-210-110194. P numbers are items, not pages.
- [Mednafen 1.32.1](https://github.com/libretro-mirrors/mednafen-git/tree/abd5d335af13e4b29b0ce05e1bb205f34b971f47/src/ss)
  at `abd5d335af13e4b29b0ce05e1bb205f34b971f47`, relative to `src/ss/`.
  The cited files match the [release](https://mednafen.github.io/releases/files/mednafen-1.32.1.tar.xz).
  - **M1** `scu.inc:553–596,1285–1398,1550–1633`.
  - **M2** `scu.inc:598–653,1400–1421,1485–1547`.
  - **M3** `scu.inc:56–62,840–988,1010–1182,1285–1317`.
  - **M4** `scu.inc:1445–1481,1550–1747`.
  - **M5** `scu_dsp_gen.cpp:38–217,219–341`,
    `scu_dsp_gentab.inc:1920–1924,3290–3294,3564–3568,3838–3842`.
  - **M6** `scu.inc:1754–1783`, `scu_dsp_common.inc:154–238`,
    `scu_dsp_jmp.cpp:33–40`, `scu_dsp_mvi.cpp:35–85`, `scu_dsp_misc.cpp:33–68`.
  - **M7** `scu.inc:64–70,1851–2021`.
  - **M8** `scu.inc:311–338,655–713,787–813`, `scu_dsp_common.inc:62–77`.
- [Ymir](https://github.com/StrikerX3/Ymir/tree/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core)
  at `e12c8689a1fb8d85d679315abc815a6add9fd310`. Under `libs/ymir-core/`,
  source files are in `src/ymir/hw/scu/`, headers in `include/ymir/hw/scu/`.
  - **Y1** `scu_defs.hpp:81–99`, `scu_dma.hpp:64–78`,
    `scu.cpp:264–294,627–674,701–841,886–1042`.
  - **Y2** `scu.cpp:142–174,676–700,1049–1173`.
  - **Y3** `scu_dsp.hpp:108–255`, `scu_dsp.cpp:352–495`.
  - **Y4** `scu_dsp.hpp:258–310,332–333`, `scu_dsp.cpp:80–136,339–350,498–531,600–641`.
  - **Y5** `scu_dsp.hpp:382–389`, `scu_dsp.cpp:142–253,545–598`.
  - **Y6** `scu.cpp:233–238,1271–1301,2137–2158`, `scu_dsp.hpp:45–103`.
- [Saturn MiSTer](https://github.com/MiSTer-devel/Saturn_MiSTer/tree/964714a0655ca10321c735da2dfb7d828d9966e0/rtl/Saturn/SCU)
  at `964714a0655ca10321c735da2dfb7d828d9966e0`, relative to `rtl/Saturn/SCU/`.
  - **F1** `SCU.sv:1941–2049,2205–2241,2756`.
  - **F2** `SCU.sv:731–735,761,794,1536–1575,1795–1939,2292–2317`.
  - **F3** `DSP.sv:118–190,204–207,248`.
  - **F4** `DSP.sv:231–260,334–401,549–626`.
