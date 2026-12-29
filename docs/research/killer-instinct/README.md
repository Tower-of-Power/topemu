<!-- SPDX-License-Identifier: MPL-2.0 -->
# Rare / Midway Killer Instinct arcade hardware

1994 Killer Instinct (KI), 1996 Killer Instinct 2 (KI2), dedicated and
conversion cabinets · [Implementation plan](plan.md) · [Arcade family](../../adr/0075-arcade-family.md)

**Identify the board before tracing the boot.** The same KI2 disk works
with two CPU port maps. The kit keeps the original KI logic, changes nine
EPROMs and interposes a board on the disk cable. The dedicated machine
changes U96. Both use a little-endian R4600 and scan pixels in SRAM.
Sound comes from a second computer on the same board. The cabinet's
“Ultra 64” branding supplies no evidence for an N64 chipset.
[A 34, B 44, C 9–12,44–45, K 13–16,38–72,128–169,523–562,699–741,810–831]

## Reading the evidence

[Confidence policy](../../process/CLEAN-ROOM.md). Bracketed letters point to
[references](#references), followed by PDF pages or source lines. A–C are
**official** for Midway installation, controls and tests, R **official** for
the CPU. K includes a physical survey and reported sync measurements, kept
at **single-source** because the traces and conditions are unavailable.
K, M, D, P, Z, T, W and H are **single-source (MAME)** for behaviour,
L **single-source (Linux)** for software assumptions. Agreement within
one project counts once. No Arcade-wide oracle is selected here. A citation
introducing a table or paragraph applies throughout. Calculations inherit
their inputs' confidence. **Proposal** denotes a model choice. Unsettled
board behaviour has a [ledger entry](#known-unknowns). This is a document
and source study. No game, dump, reference executable or hardware was run.

## 1. Board population and media

Midway's parts lists and the PCB survey distinguish assembly, bare board
and programmed component numbers. The survey describes 5770-14397-03,
a 50 MHz source, an IDT79R4600-100MS at 100 MHz, sixteen 32K × 8 SRAMs,
sixteen 1M × 4 DRAMs, a separate 10 MHz sound clock, three 2K × 8 sound
SRAMs and Altera logic at U92/U96/U103/U104. The SRAM and DRAM sums
match the mapped 512 KiB and 8 MiB respectively. [A 34, B 44, K 38–106,128–141,523–538,699–705]

| Population | Host controls and disk path | Stock U98 SHA-1, one revision per target |
|---|---|---|
| KI, A-19650-40047, `kinst` | U96 A-19489, J6 straight to drive | L1.5D · `607394d4ba1713f38c2cb5159303cace9cde991e` |
| KI2 dedicated, A-20333, `kinst2` | U96 A-20351, rearranged ports, direct drive | L1.4 · `aa7a2a9d72a47dd0ea2ee7b2776b79288060b179` |
| KI2 ROM kit, `kinst2uk` | KI U96 and ports, J6 to J1 of A-20348, J2 to drive. Survey PCB 5772-14668-01, U1 A-20383 | L1.4K · `926dce4bb9016331ea40d3c337a9ace896f07493` |

[A 32,34, B 44–45, C 9,11–12,44–45, K 109–141,148–181,752–831,866–868]
J6 is 44-pin IDE for a 2.5-inch drive. J9 is an unpopulated 40-pin
position on the surveyed board. U98 is a **fixed** 512 KiB bootstrap in
each stock recipe. JP30 selects 4 or 8 Mbit parts electrically. No live
host ROM bank is documented. The other eight 512 KiB EPROMs give **4 MiB
of sound bytes** per set, with the same socket population but changed
contents between games. Both KI2 versions share the sound set. Bank
selection is on the DSP. A page flip changes the scan address only.

| Drive according to K 121–127 | Cylinders × heads × sectors | 512-byte sectors / bytes | CHD header SHA-1 [K 777,806,831] |
|---|---|---|---|
| KI, Seagate ST9150AG | 419 × 13 × 47 | 256,009 / 131,076,608 | `81d833236e994528d1482979261401b198d1ca53` |
| KI2, Seagate ST9420AG | 988 × 16 × 52 | 822,016 / 420,872,192 | `e7c9291b4648eae0012ea0cc230731ed4987d1d5` |

These are surveyed formatted capacities. Check image geometry independently.
CHD is a host container. The cabinet sees ATA sectors. Code and graphics
reside on disk [K 26–33]. The supported data path for streamed animation,
backgrounds, fighters and full-motion sequences is PIO to CPU, guest
buffering and drawing, then SRAM scanout. This is an **inference** from
the ports below. No separate sprite list, video decompressor, IDE bus
master or command to play a movie appears in the map. A sector trace
must establish actual prefetch and reuse [U-6311]. Never schedule a
host movie on a scene transition.

## 2. R4600, MIPS III and the VR4300 boundary

R pp. 1–9,11–13 and L identify the following contract. The comparison
column describes **TopEmu today** [V], including its N64-specific choices.
The [extraction plan](plan.md#2-processor-and-sound-reuse) keeps separate
chip state.

| Concern | R4600 on this board | Existing `top-vr4300` |
|---|---|---|
| Core | Five stages, 32 × 64-bit GPRs, HI/LO, CP1 with 32 × 64-bit FPRs, MIPS III, LL/SC. KI boots little-endian at 100 MHz [K 95,702,753] | Five stages, MIPS III, N64 big-endian at 93.75 MHz |
| ISA | Share standard word/doubleword operations, branches including likely annul, delay-slot exception rules, trap, merge, LL/SC and CP moves as candidates [R 2–4,12–13, L, V]. WAIT enters standby on an idle interface and wakes on interrupt. Illegal coprocessor selectors in R table 10 take RI | No WAIT in decoder. Merge direction, lane shifts, undocumented opcodes and enabled COP2 handling need independent tests |
| Addressing | 40-bit virtual regions, 36-bit physical address, 24-bit PFN. Kernel direct segments 80000000–9fffffff (Config.K0) and a0000000–bfffffff (uncached) alias the low 512 MiB. Preserve privilege and extended addressing | `u32` physical bus, 20-bit stored PFN. An EntryLo readback mask alone overstates translation width |
| Joint TLB | Fully associative 48 pairs, each half 4 KiB to 16 MiB in factors of four. Match VPN, region and ASID/global. Keep invalid, miss and modified faults distinct. Multiple matches cause no TS shutdown. Refill vector depends on address [R 5,11,13, M] | 32 pairs, console-specific mask normalization, first match in lookup |
| Translation timing | Separate 4 KiB microtranslations. Two-entry instruction LRU, miss costs one cycle on branch/jump/ERET, two otherwise. Four-entry data pseudo-LRU, replace LRU within older half, one-cycle miss on joint hit [R 5–6,11] | No equivalent saved pair of micro-TLBs |
| Primary caches | Both 16 KiB, two ways, 256 sets, fixed 32-byte lines. Virtual index 12:5, physical tag 35:12. Index operations and I Fill select way with VA13. D replacement FIFO. I waits for whole line, D restarts on first doubleword [R 6,11–12] | Direct-mapped, 512 lines each, I 16 KiB / 32 bytes, D 8 KiB / 16 bytes |
| Stores and bus | Per-page uncached, noncoherent write-back and write-through with or without allocation. One store buffer, four doubleword write-buffer entries, 64-bit SysAD, one processor request outstanding. Ready and valid handshakes separate acceptance from return [R 5–8,11] | Cached boolean, synchronous big-endian transfers with wait accounting on a 32-bit bus. An entire fill can happen in one call |
| Arithmetic | Load latency two, integer multiply/divide use FP resources, issue occupies four cycles. IDT gives 10/12 cycles to consume 32/64-bit products and 42/74 for divides without stalls. LO leads HI by one for multiply, HI leads LO for divide. MFHI/MFLO latency two [R 3–4,12] | Static multiply 5/8, divide 37/69. Do not equate total instruction cost with dependency latency |
| CP1 | FR selects full register file. FCR0 implementation 20 hex. Full 64-bit integer conversions. Precise exceptions with overlapping add and multiply. S/D latencies add 4/4, multiply 8/8 (issue interval 6), divide 32/61, square root 31/60 [R 4,13] | FCR0 implementation 0a, console-specific subnormal, NaN, odd-register and large conversion rules. FP stalls integer execution |

### Reset, CP0 and interrupts

[R 4–5,8–9,11–13, M, K 699–713] The CPU samples a 256-bit mode stream
at MasterClock/256. Bit 8 selects byte order (zero here), 7:5 the divisor,
4:1 writeback rate, 10:9 write protocol and 11 timer interrupt suppression.
This serial initialization belongs to the processor. The survey provides no
capture of the other bits [U-6300]. Start the reference profile at
`ffffffffbfc00000`, uncached physical `1fc00000`, BEV and ERL set,
Wired zero and reservation cleared. M initializes Count to zero, Compare
to all ones and leaves the compare event disarmed until programmed.

| CP0 register numbers, decimal | Behaviour and limits [R fig. 3, tables 6,8–10, M, L] |
|---|---|
| 0 Index, 1 Random, 2/3 EntryLo, 5 PageMask, 6 Wired, 10 EntryHi | Six index bits. Valid random range Wired through 47. M restarts at 47 on Wired write and counts down with cycles. EntryLo PFN 29:6, cache attribute 5:3, D/V/G 2:0. Keep all attributes. Test TLBP, TLBR, TLBWI and TLBWR through index 47 |
| 4 Context, 8 BadVAddr, 20 XContext | Preserve fault address and page fields. Rev 1.x shares PTEBase storage, 2.0 separates it. Last valid xkseg address c00000ff7fffffff |
| 9 Count, 11 Compare, 12 Status, 13 Cause, 14 EPC, 30 ErrorEPC | M increments Count every two clocks, Compare write clears timer IP7 and arms next match. External input 0 = VBlank (IP2), input 1 = ATA (IP3). Keep levels pending while masked. No Status.TS or RP. Account for the one-cycle CP0 move hazard |
| 15 PRId, 16 Config, 17 LLAddr | Implementation 20 hex. M assumes PRId and FCR0 2020, implying rev 2.0. Config must reflect straps and fixed geometry. Distinguish LLAddr from the reservation |
| 18/19, 26 ECC, 27 CacheErr, 28/29 TagLo/Hi | No WatchLo/Hi or WATCH, VCEI, VCED exceptions. Preserve the supported parity, tag and FIFO state, including TagLo bit 2 and parity on Index Store Tag with Status.CE. Avoid VR readback assumptions |

M's generic CPU accepts Watch register writes and configurable line bits.
R explicitly fixes line size and omits the watch facility. Follow R.
Likewise, M exposes KI through a 32-bit memory handler and notes a width
discrepancy [M `mips3.h:797–802`]. This does not shrink SysAD. CPU
revision, residual CP masks and the board's byte strobes are [U-6300,
U-6301]. Treat M's accelerated polling and its EPROM delay of 128 cycles
per read as comparison limitations [M `mips3.cpp:2543–2562`, K 17–22,505–513].

## 3. Physical map and video

[K 221,332–350,360–414,465–562,699–741] Hexadecimal physical byte
addresses. Normal control ports occupy four bytes at the listed address.
For double-use ports, reads sample inputs and writes change a separate
latch. Partially enabled writes merge before testing an edge.

| Physical range | Function |
|---|---|
| 00000000–0007ffff | SRAM for CPU and scanout |
| 08000000–087fffff | DRAM for program and work data |
| 10000080–100000bb | Sparse cabinet and sound ports below |
| 10000100–1000013f | ATA command block, eight-byte spacing |
| 10000170–10000173 | ATA control block register 6 |
| 1fc00000–1fc7ffff | U98 read-only boot window |

| Read / write | KI and KI2 kit offset from 10000000 | Dedicated KI2 offset |
|---|---|---|
| P1 / display page bit 2 | 80 | 98 |
| P2 / DCS reset release bit 0 | 88 | 90 |
| Volume and sound ready / DCS strobe bit 1 | 90 | 80 |
| Inactive high / stage sound data | 98 | a0 |
| DIP banks / ignored | a0 | 88 |
| No mapped input / coin output | b0 | b8 (b0 ignored) |

Unmapped reads return high in K. Neither adjacent control holes nor all
upper lanes are proven pull-ups [U-6301]. No VBlank acknowledge write
appears. The CPU sees input 0 throughout vertical blank and input 1 from
the drive independently. A read of ATA Status cannot lower input 0.

**Raster.** [K 142–143,348–350,360–381,465–472,710–716] Start on the
lower page as a reference convention. Clear/set bit 2 chooses SRAM
`30000`/`58000`. Each row is 640 bytes. At (x,y) fetch the little-endian
halfword at base + 640y + 2x. Low halfword comes first. Red occupies
bits 4:0, green 9:5, blue 14:10. Bit 15 drops out. Visible bytes end at
`557ff` and `7d7ff` inclusive. Each page slot has 0x2800 bytes beyond
the picture. Leave those bytes available to the CPU.

K divides 50 MHz by eight and scans 406 × 261 clocks, visible x 0–319
and y 0–239. That gives 15.39409 kHz horizontal, 58.98118 Hz vertical
and 21 blank lines. The survey reports 15.3846/15.39090 kHz and
58.9634/58.96258 Hz. Retain the rational model for comparisons. The
discrepancy and effective page-switch/fetch edge remain [U-6320].
The reference changes a pointer on write and draws during refresh. That
alone cannot demonstrate line latching or tearing on hardware.

## 4. IDE, drive identity and the kit

[K 121–141,332–346,392–455,536–561,707–708,842–850, H] The task file
starts at `10000100`. In K, 32-bit accesses at +0 and +4 of each
eight-byte slot select the same register. Only the first four bytes of
the device/head slot are intercepted by the kit model. Preserve this
distinction in comparison tests. Check the physical aliases and wide
transfers separately [U-6301, U-6312].

| Offset from 10000100 | Read | Write |
|---|---|---|
| 00 | Data (one 16-bit PIO word) | Data |
| 08 | Error | Features |
| 10 | Sector count | Sector count |
| 18 | Sector number / LBA 7:0 | Same |
| 20 | Cylinder low / LBA 15:8 | Same |
| 28 | Cylinder high / LBA 23:16 | Same |
| 30 | Device/head, or kit response | Head or LBA 27:24, device bit 4, LBA mode bit 6 |
| 38 | Status, acknowledges selected drive interrupt | Command |
| 70 | Alternate status, leaves IRQ pending | Device control, bit 1 masks IRQ, bit 2 software reset |

**PIO contract [H].** Except for Data, use the low byte. Assert BSY
(80 hex) during work. DRDY = 40, DRQ = 08, ERR = 01. Respect device
selection. Only consume or supply data with BSY clear and DRQ set.
Command EC returns 256 identification words. Command 91 initializes
geometry. For 20/30 (read/write sectors), zero count means 256 sectors.
CHS sector numbers start at one. Convert cylinder and head to a track
number, multiply by sectors per track and add sector minus one. For
LBA28 use the concatenated address fields. Validate against media length.

A read-ready interrupt announces data. Transfer 256 little-endian words
per sector. Between sectors advance address, remaining count and DRQ
phase. The last address stays on the final sector in H. Writes request
their first data block, then signal sector completion and request more
if needed. Distinguish a latched request from its masked pin. Software
reset holds busy and drops interrupt until release and reinitialization.
Check error/abort and partial transfers. H models more commands than this
initial test set. No source establishes the complete factory command mix.
Its generic 10 µs minimum command interval, 400 ns inter-sector interval,
100 µs write delay and cylinder-dependent seek are comparison settings,
not measurements of either Seagate drive [U-6311].

**What is checked.** K reports model-dependent boot. ATA strings place
the earlier character in the high byte of each word. Words 10–19 hold
the serial field, 27–46 the model. In its synthesized IDENTIFY reply K
puts the eight-character KI model designation at word 27 for KI and
word **11** for both KI2 versions. This differs from the KI2 label in
the survey. Neither the padding nor the exact bytes compared by each
stock U98 follow from that simulation. Prefer preserved identification
metadata and document its provenance [U-6310]. Modified universal-drive
boot revisions are excluded from stock evidence.

**Kit bus behaviour [K 277–285,313–322,423–455,557–562].** At
`10000130` all writes still reach ATA device/head. The interposer also
observes the following transactions. The reference starts with both
four-bit latches and the four-bit count zero. It supplies no separate
soft-reset rule.

| Device bit | Bit 6 | Effect on write | Following read at the intercepted port |
|---|---|---|---|
| 0 | either | Select ordinary disk, preserve stored nibbles | ATA device/head |
| 1 | 1 | Capture low four bits in the first latch | High nibble 5 |
| 1 | 0 | Capture low four bits in the second latch and advance count modulo 16 | High nibble 1 |

While selected, the low nibble is the bitwise exclusive-or of both
latches and the current count. Reads leave them unchanged. This is a
**single-source** I/O description of the EPM7032 add-on. Confirm power,
reset and alias behaviour [U-6312]. The dedicated board has no such
interception in K.

**PIC16C57 evidence check.** A 34,37–38, B 44, C 9–12,44–45 and K
38–141,523–562,699–741,752–831 identify neither a KI serial PIC nor
a PIC port, firmware socket, clocked challenge or response line. W
659–662 does attach a serial PIC to a Wolf-Unit configuration. Z
1437–1461 places an explicit PIC16C57 in a different Zeus configuration
from MK4. Those facts cannot supply a KI protocol. Model the evidenced
drive and board transactions only.

## 5. DCS sound computer

[K 44–51,95–106,221,475–495,611–621,718–723,766–775,795–804,820–829,
D 12–34,174–217,273–288,755–790,909–939,2452–2482] KI integrates the
mono 2K DCS design. ADSP-2105KP-40 receives 10 MHz. Three 6116 devices
supply 2,048 **24-bit words**. The serial stream feeds an AD1851 PCM DAC,
with TL084 and TDA7240A on the analogue path. Two cabinet speakers share
one signal.

### DSP memory, bootstrap and paging

Word addresses below are hexadecimal. The program and data spaces are
independent except for the shared SRAM. [D 273–288,476–496,543–599,
769–776,909–939,1812–1827,1866–1886, P 343–352]

| Space and range | KI function |
|---|---|
| PM 0000–03ff | Internal program RAM, boot destination |
| PM 0400–07ff | Reserved |
| PM 0800–1fff | Three views of the same 0x800 external program words |
| DM 0000–1fff | Four views of the same SRAM's bits 23:8. DM stores retain PM bits 7:0 |
| DM 2000–2fff | 4,096-word ROM aperture |
| DM 3000–33ff | Write bank number bits 10:0 |
| DM 3400–37ff | Read command / write reply |
| DM 3800–39ff | Internal data RAM, 512 words |
| DM 3fe0–3fff | Control space. SPORT1 autobuffer at 3fef, frame divider 3ff0, clock divider 3ff1, control 3ff2, timer scale/count/period 3ffb–3ffd, waits 3ffe, system 3fff |

[K 766–775,795–804,820–829, D 476–496,769–776,925–939] In socket
order U10–U13, U33–U36, each chip supplies the **low byte** of successive
words. Each slot spans 0x100000 words, populated for 0x80000.
Thus bank bits 10:8 select a socket, bit 7 selects its upper hole and
bits 6:0 select a populated 4 KiB page when bit 7 is clear. K fills
undriven bytes with ff in a 16 MiB logical region. Keep socket holes
and high bytes distinct from the physical capacity [U-6330].

External reset selects page zero, clears interrupts, marks both latches
empty and resets the transfer and timer state. Releasing reset permits
execution. A DSP reboot request (system bit 9) boots the selected page.
Boot consumes low bytes in groups of four. The first three give one
24-bit instruction most significant byte first. The fourth byte of the
first group encodes the number of eight-instruction groups minus one.
Start at PM zero. Validate boot lengths against internal capacity in
fixtures. Avoid inferring malformed-stream hardware behaviour from a
host array bound. [D 476–496,543–599,1456–1471,1872–1880, P 343–352]

### Handshake and time

1. **Reset** is asserted with host reset bit 0 low. The staged data
   register and the strobe register are separate. Only a 0→1 transition
   of strobe bit 1 transfers the staged low 16 bits in the reference.
   A held high strobe does not send a second command.
   [K 475–495, D 1456–1471,1503–1542]
2. **Ready** is volume port bit 1, high when the DSP input is empty
   (DCS status bit 11). Posting fills a single latch and asserts IRQ2.
   A consuming DM read acknowledges on this revision and clears IRQ2.
   A debug peek has no such effect. A second post before consumption
   replaces the reference latch. Check actual width and collision timing
   [U-6330]. A DSP write fills a distinct reply latch. No KI host read of
   reply data is mapped. [K 221,523–562,611–621, D 174–187,789,1503–1564,1581–1596]
3. **Interrupts** use mask and nesting state. P dispatches host IRQ2 to
   PM 0004, IRQ1/SPORT1 transmit to 0010 and timer to 0018, in that
   priority order among these three. Save PC/status stacks and wake idle
   on accepted interrupt. The timer prescaler uses the low byte plus one.
   [P 276–282,912–934,988–1021, D 1693–1787,1923–1945]
4. **PCM transfer** uses SPORT1 autobuffering. Enable system bit 11 and
   transmit autobuffer bit 1. The autobuffer selects I and matching L
   with bits 11:9, M within the same DAG with bits 8:7. Fetch signed
   16-bit DM samples, advance by M and wrap at the circular boundary.
   The reference raises IRQ1 on wrap. With internal clock (3ff2 bit 14)
   and 16-bit mono frames, the rate is 10 MHz divided by
   `32 × (1 + SCLKDIV)`. Divider 9 yields 31,250 samples/s. D assumes
   31,250 also for external timing. Its half-buffer batching and forced
   pointer alignment are implementation choices. Establish first word,
   wrap and DAC phase on hardware [U-6331]. Disabling transmit or SPORT
   stops delivery. [D 1882–1887,1907–1914,1960–1997,2014–2094]

### What carries to other Midway boards

[D 12–63,306–323,355–386,499–518,797–853,954–1040,2452–2464,2513–2519,
2594–2603, T 643–663, W 645–662, Z 1430–1452]

| Consumer | DSP and output | Reuse boundary |
|---|---|---|
| KI, KI2 and T-Unit MKII | ADSP-2105, 10 MHz, mono, 2K | Share boot, bank, SRAM and latch design. Each host wires reset, commands and status independently. Other T-Unit configurations use different sound hardware |
| Wolf-Unit MK3 | ADSP-2105, mono, 8K variant | DM 0000–07ff independent, 0800–1fff shared with PM. Narrower bank and latch decode, extra PM port in D. Check PM access separately |
| Zeus MK4 | **DCS2**, ADSP-2104 at 16 MHz, stereo, ROM plus SDRC, Midway I/O ASIC | 512-word internal PM, SDRC-selected boot page, DM 0400 command and explicit acknowledge, 0401 reply, 0402 control, 0403 status, 0404–0407 FIFO interface, 0480–0483 SDRC. Qualify actual FIFO wiring and channel routing per host |

The common parts are the DSP family and DCS mechanisms. An MK4 test
must cross its I/O ASIC and exercise SDRC mapping and independent stereo
channels. Substituting KI's strobe or doubling mono cannot test that path.

## 6. Cabinet, persistence and supervision

[A 10–15,24,28,37–38, B 15–20,29,33, C 50–51, K 107–118,498–502,572–688]
The cabinet uses two eight-way sticks, Start per player and two rows of
three attacks. JAMMA 22–24 and Z/a/b carry the upper row. J7, the extra
“kick” harness, carries the lower row on 7–9 and 11–13 respectively.
Both rows run quick, medium, fierce. J3 pins 2/3 are volume down/up,
5 bill, 6 interlock. J8 pins 2/6 are coin 3/4. JAMMA 8/J drive counters.
Coin-door controls require an open door per both manuals. Service credit
should leave paid bookkeeping unchanged.

| Port bits, decimal | Logical assignment from K 572–622. Switch closures are low |
|---|---|
| P1 and P2 0–5, 6–9, 10, 11 | Upper then lower attacks, up/down/left/right, Start, own coin |
| P1 12–15 | Momentary test, coins 3 and 4, candidate door sense |
| P2 12–15 | Slam tilt, service credit, bill, candidate door sense |
| Volume 2, 3 | Up, down. Bit 1 is active-high DCS ready. Leave other lines inactive pending evidence |

**DIP settings.** [A 14, B 19,29, K 623–688] Two banks, switch 1
at the low end of each byte. OFF reads one in K. Factory switches are
all OFF. Bank 1 switches 1–2 encode high/medium/low/none as 3/2/1/0.
Switches 3–5 enable attract audio, finishing moves and the warning when
OFF. Manuals mark 6–8 unused. K assigns KI switch 6 a red/white choice
and leaves it unused on KI2. Preserve the raw contact [U-6321].

Bank 2 switch 1 OFF selects physical pricing, ON selects saved settings.
Switches 2–4 choose a tariff (all ON gives free play), 5–6 country
(OFF/OFF US, ON/OFF Germany, OFF/ON France), 7 one/two counters,
8 game/test. KI2 lists additional German and French tariffs missing
from K. Expose all physical combinations and let the program interpret
them. The operator's DIP test is the acceptance point.

**Retention.** A 14 calls saved pricing disk-based. B 19,29 calls it
CMOS. Both offer bookkeeping utilities [A 28, B 33]. The surveyed parts
and address maps [K 38–141,523–562] identify no battery-backed NVRAM,
RTC or time port. Treat SRAM as working memory, preserve all disk writes
and trace what survives a cold start [U-6313]. No host date seed.

**Supervision.** K 106,117–120 reports a MAX705, JP32 watchdog disable
link, S3 reset and disk/sound activity LEDs. K 498–502,523–562 records a
coin latch and only suggests bit 0. No confirmed watchdog kick address,
period, reset fan-out or meter pulse mapping follows [U-6302, U-6321].

## Behaviour and quirks

1. KI2 kit identification requires the board and U98 as well as the disk.
   A dedicated KI2 port permutation will misroute the kit's video and sound (§1, §3).
2. K reports that the RAM diagnostic overwrites instructions while relying
   on their cached copies [K 17–22]. Test cached execution through an
   uncached rewrite, followed by explicit I invalidation. Do not patch the test.
3. The displayed page need not be the latest page the CPU wrote. A dirty
   data line and backing SRAM can disagree (§2–3).
4. Status consumes an ATA interrupt. Alternate status permits polling
   without losing it. The kit adds readback at device/head only (§4).
5. DM and PM alias at different widths. Boot bank zero and a requested
   in-program reboot can fetch different code (§5).
6. A ready indication reports latch consumption, independently of when
   the speaker produces the requested sound (§5).
7. A service-menu label is insufficient evidence to add a persistent
   chip or clock (§6).

## Known unknowns

- [U-6300](../../unknowns/U-6300-ki-r4600-reset.md) — R4600 revision and boot mode.
- [U-6301](../../unknowns/U-6301-ki-bus.md) — SysAD waits and lane decode.
- [U-6302](../../unknowns/U-6302-ki-watchdog.md) — Watchdog strap and reset domains.
- [U-6310](../../unknowns/U-6310-ki-identify.md) — Factory ATA identification.
- [U-6311](../../unknowns/U-6311-ki-pio.md) — Seagate command and transfer timing.
- [U-6312](../../unknowns/U-6312-ki-interposer.md) — KI2 kit device selection.
- [U-6313](../../unknowns/U-6313-ki-retention.md) — Pricing and audit retention.
- [U-6320](../../unknowns/U-6320-ki-raster.md) — Raster and display-page sampling.
- [U-6321](../../unknowns/U-6321-ki-cabinet.md) — Door, meter and DIP wiring.
- [U-6330](../../unknowns/U-6330-ki-dcs-bus.md) — DCS external bus and handshake.
- [U-6331](../../unknowns/U-6331-ki-sport.md) — SPORT1 and DAC phase.

## References

PDF page numbers count the cover as page one. Each manual link points
to an operator document. No cabinet media are required to read it.

- **A** — Midway, [Killer Instinct Operations Manual](https://arcarc.xmission.com/PDF_Arcade_Manuals_and_Schematics/Killer_Instinct_%2816-40047-101_Nov_1994%29.pdf),
  16-40047-101, November 1994, pp. 10–17,24,28,32,34,37–38.
- **B** — Midway, [Killer Instinct 2 Dedicated Game Operation Manual](https://arcarc.xmission.com/PDF_Arcade_Manuals_and_Schematics/Killer_Instinct_2_%2816-40064-101_Jan_1996%29.pdf),
  16-40064-101, January 1996, pp. 15–22,29,33,44–45.
- **C** — Midway, [Killer Instinct 2 ROM Kit Manual](https://arcarc.xmission.com/PDF_Arcade_Manuals_and_Schematics/Killer_Instinct_2_Rom_Kit_Manual_%2816-45064-101_Feb_1996%29.pdf),
  16-45064-101, February 1996, pp. 9–12,19–22,44–45,50–51.
- **R** — Integrated Device Technology, [IDT79R4600 Fourth Generation 64-bit RISC Microprocessor](http://www.sgistuff.net/hardware/other/documents/R4600_Prod_OV.pdf),
  DSC 9075/1, March 1994, pp. 1–9,11–14, especially tables 1–3 and
  5–10. Its comparison columns describe an R4000PC and an R4600.
  The VR column above comes from V.
- **L** — Linux contributors, [adc218676eef25575469234709c2d87185ca223a](https://github.com/torvalds/linux/tree/adc218676eef25575469234709c2d87185ca223a/arch/mips),
  `arch/mips/include/asm/cpu.h:80`, `arch/mips/kernel/cpu-probe.c:1126–1134`,
  `arch/mips/mm/c-r4k.c:113–129,219–233,305–307,1004–1019`. Software
  recognition, cache geometry and revision-specific precautions.
- **V** — [TopEmu 2e19e69f4257be9a15838d8b08dcaac3ed11185d](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d/crates/top-vr4300/src),
  under `crates/top-vr4300/src/`, `lib.rs:2–130,153–173`,
  `decode.rs:25–330,503–665`, `alu.rs:2–20`, `branch.rs:2–50`,
  `cp0.rs:16–119,459–532`, `tlb.rs:2–73,213–235`,
  `segment.rs:2–30`, `cache.rs:2–48,239–260,311–313`,
  `bus.rs:2–21,57–85,117–150`, `memory.rs:2–20`, `fpu.rs:2–56`,
  `step.rs:2–44,69–104,327–400`. Implementation evidence only.

The remaining references are by MAME contributors, all at
[7713cf7196a5f412c206117ce2c0d01320e5379f](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f/src).
Paths below start at `src/`. K credits Aaron Giles and Bryan McPhail
for the driver and Guru for the PCB survey.

| Key | File and lines | Evidence |
|---|---|---|
| K | [`mame/rare/kinst.cpp:5–181,221–285,295–350,360–455,465–562,572–688,699–741,752–831,842–868`](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/rare/kinst.cpp) | Survey, maps, raster, kit, drive, sockets and set relationships |
| M | `devices/cpu/mips/mips3.h:294,797–802`, `mips3.cpp:170–184,1209–1256,1314–1327,2543–2568,2608–2667`, `mips3com.cpp:18–63,120–138,195–219,246–293,302–319,353–398` | Physical interface limits, CP0, reset, IRQ numbering and TLB |
| H | `devices/machine/atahle.h:110–171`, `atahle.cpp:28–54,91,537–670,729–875`, `atastorage.h:53–54`, `atastorage.cpp:23–28,42–63,76–176,247–295,311–385,387–511,568–676,724–736,794–815,873–903` | ATA model, PIO and drive identity |
| H | `lib/util/chd.h:212–216`, `lib/util/chd.cpp:37,1977–1982` | GDDD geometry and IDNT metadata, authoritative for the container implementation |
| D | [`mame/shared/dcs.cpp:12–63,174–217,273–288,306–323,355–386,476–518,543–599,755–853,909–939,954–1040,1442–1471,1503–1596,1693–1787,1812–1827,1866–1945,1960–2094,2452–2482,2513–2519,2594–2603`](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/shared/dcs.cpp) | Board generations, latch, clock and sample path |
| P | `devices/cpu/adsp2100/adsp2100.cpp:32–52,276–282,343–352,912–934,988–1021,1366–1400,1480–1544,1755–1815`, `devices/cpu/adsp2100/2100ops.hxx:336–354,560–605,727–770,1383–1538,1997–2030` | DSP boot, interrupt and execution evidence |
| T, W, Z | `mame/williams/midtunit.cpp:643–663`, `midwunit.cpp:645–662`, `midzeus.cpp:1430–1461` | MKII, Wolf-Unit, Zeus and MK4 host wiring |
