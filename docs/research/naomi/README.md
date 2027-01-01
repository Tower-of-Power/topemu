<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega NAOMI and NAOMI 2 hardware research

- 2026-12-29 · Arcade · proposed driver `naomi` · [implementation plan](plan.md)
- Scope includes cartridge, GD-ROM, DIMM, NetDIMM, cabinet electronics,
  multiboard and linked systems. [Open measurements](#10-known-unknowns)
  use U-5840..U-5899.
- Research only. No board, emulator, firmware or game was run. No compatibility
  result follows from a set appearing here.

## 1. What constitutes a machine

**Single-source** [N 6–15,32–175,1291–1339,1519–1561,2975–3055,3315–3338],
[D 14–49,1066–1104], [F 502–548]. Start by counting processors *per PCB*.
Both mainboards have **one** Hitachi HD6417091 SH-4. On 171-8082C the
duplicated parts are the 315-6267 CLX2s. The 315-6289 ELAN is a geometry
processor. The second SH-4 in a mainboard plus DIMM configuration runs
the media board's firmware, with its own address space. A linked cabinet
may have several complete mainboards. These cases have different reset,
interrupt and bus relationships.

| Population | Main RAM | Video RAM | Geometry RAM | Sound RAM | Change visible to software |
|---|---:|---:|---:|---:|---|
| NAOMI cartridge | 32 MiB | 16 MiB | — | 8 MiB | G1 word port and cartridge DMA |
| NAOMI 2 cartridge | 32 MiB | 2 × 16 MiB | 32 MiB | 8 MiB | Second register and VRAM bank set, broadcasts and ELAN |
| Either with DIMM | as above | as above | as above | as above | G1 memory backed by daughterboard SDRAM, plus a mailbox |
| Either with NetDIMM | as above | as above | as above | as above | DIMM controller plus network interface and firmware |
| Multiboard | per board | per board | per board if fitted | per board | Role, shared windows, handshake and separate outputs |

[D 14–49] and [NET 857–878] distinguish **16 MiB local**, **4 MiB bridge**
and **256 or 512 MiB game memory** in the proposed DIMM configurations.
The comparison also recognises 128 MiB. An aperture size alone proves
nothing about installed modules. See §5.

**Product boundary** per [ADR-0075](../../adr/0075-arcade-family.md) and
[ADR-0060 §7](../../adr/0060-dreamcast-family.md#7-out-of-scope).
One Arcade library entry, a set recipe per release and explicit hardware
population per position. Keep the console in its own family. Atomiswave
belongs to the separate sibling study, including its cartridge and I/O
logic. Hikaru, Triforce, Chihiro and System SP are outside this driver.
Shared components are potential reuse points only. For example, Hikaru
also uses 315-6154 and Triforce and Chihiro have DIMM interfaces [D 18–24].
The common 837-13551 cabinet board [N 902–945] is another example.

### Evidence convention

Under the [knowledge policy](../../process/CLEAN-ROOM.md), the default
confidence of **every cited hardware paragraph and its table** is
`single-source` for each named source. [N] includes a physical board
survey and a software model. A part marking is stronger evidence of
population than a guessed clock in a configuration. Agreement across
projects with possible shared lineage is recorded conservatively.
`official` below applies only to the cited manufacturer chip or console
contract, via the [Dreamcast survey](../dc/README.md) [DC]. Applying it
to arcade wiring is an inference. No new `hw-measured` or `consensus`
claim. `unknown` points to the ledger. Choices and test stimuli are
proposals. Letters and numbers refer to files and line spans in the
[references](#references). Addresses, offsets, masks and command codes
are hexadecimal. Sizes, clocks, bit positions and counts are decimal.

## 2. Revisions, clock sources and startup

[N 32–107,110–183,195–212]. Record both the assembly sticker and the
etched board number. The early 837-13544-01 / 171-7772F has Altera FLEX
logic, 315-6145 video, a 315-6146 bridge, 315-6232 sound and one CLX2.
171-8183C changes the layout and adds serial selection. 171-8183E
uses Actel logic, 315-6318A, 315-6258A, 315-6146A, 315-6232A and a
later SH-4. Its reported version register is `040206C8`. A version
match alone does not establish support for all SH7750S extensions.
NAOMI 2 837-14009-01 / 171-8082C adds the second graphics path,
a pair of 315-6258 encoders and ELAN. The filter board exposes RGB,
stereo RCA, JVS, Maple, serial, MIDI, test, service and four switches.

[N 64–86,142–157,215–229,3418–3461,3464–3506,3555–3564,3706–3727].
IC27 is a **2 MiB 27C160 EPROM** in the surveyed assemblies. Keep it
read-only. The DIMM's updatable flash is separate. A through H are
boot program revisions with regional differences. Treating them as
eight universal electrical revisions loses information.

| Boot generation | Evidence to use in selecting a fixture |
|---|---|
| Original, A, B | Japanese 1.00, 1.10, 1.20. Other regions can carry a different suffix for the same generation. Early capability table expects X76F100 serial storage. |
| C | Japanese 1.30 adds multiboard support in the survey. |
| D | 1.40 accepts another motherboard ID storage type and M1 cartridges. |
| E | 1.50 adds DIMM. First Japanese NAOMI 2 EPR-23605 is in this group. |
| F | Export EPR-21578F is reported as 1.60. The capability table omits a corresponding Japanese F. Keep the actual region and hash. |
| G | 1.70 includes NetDIMM support. NAOMI 2 EPR-23605A already has this capability, B corresponds to 1.70. |
| H | Japanese EPR-21576H and NAOMI 2 EPR-23605C cover M4. The internal string and the service screen can show different versions. |

[N 9–15,3464–3506,11669–11675]. Preserve separate boot families for
The House of the Dead 2, Airline Pilots and F355. Let the firmware
perform its CPU, media and cabinet checks. Store serial devices, backup
SRAM, RTC and DIP levels independently. A negative test pairs an older
boot revision with a later peripheral and records its last bus access
and visible diagnostic. Avoid promising a universal error number.

### Clocks and raster

[N 43–61,82–85,117–138,1207,2975–3024,3035–3045], [DC 50–72,103–136,164–185],
[A 57–93]. Use these nominal inputs for experiments. Only the SH-4
ratios and programmable chip behaviour are `official` in the shared
manuals. Absolute arcade rates and phase relationships need U-5840.

| Consumer | Initial input or derived rate | Qualification |
|---|---|---|
| Main SH-4 | 33.3333 MHz marking, nominal 200 MHz core, 100 MHz bus, 50 MHz modules | Mode ratios 6×, 3×, 1.5×. Dreamcast's inferred 199.5 MHz belongs to that console. |
| CLX2 display | 27 MHz or 13.5 MHz pixel periods | Programmable totals and interlace. [N 3000–3007] has provisional screen parameters and no measured engine clock. |
| AICA | Onboard 33.8688 MHz, 768 periods per 44.1 kHz stereo pair | JP1 can select an external source. A GD drive need not supply the clock here. |
| ARM7DI | Compare 512 vs 64 cycles per sample | [A 57–69] and [N 2994]. Competing execution budgets, U-5250. |
| AICA RTC | 32.768 kHz | [N 123,3023]. Use a deterministic seconds seed. |
| MIE / JVS | Board markings 32 MHz and 14.7456 MHz, serial comparison 115,200 bit/s [J 181–205] | The Z80-equivalent instruction rate varies by test, U-5860. |
| DIMM and optical link | See sections 5 and 8 | Independent local clocks, U-5851 and U-5881. |

[DC 103–136,158–163], [N 198,1590–1614]. SW1:1 reads through MIE
port 5 bit 0, high for 31 kHz, low for 15 kHz. A switch is an input to
software. Derive the actual scan from the programmed SPG. For the shared
Sega example `SPG_LOAD=020C0359`, add one to each count to obtain 858
periods × 525 lines. At 27 MHz this gives about 31.47 kHz and 59.94
frames/s. Half-rate interlace gives 15.73 kHz and 59.94 **fields**/s.
Check `FB_R_CTRL` bit 23 and `SPG_CONTROL` bit 4 independently. These
are calibration vectors, not measurements of the arcade BIOS. Compare
V-blank entry, exit, H-blank and field parity separately (U-5229).

## 3. Main SH-4 bus and common chips

[N 1291–1339,1566–1579,2975–3034], [DC 50–72,138–185].
Physical addresses below are after SH-4 translation. Use little-endian
accesses. Reset fetch at `A0000000` reaches physical zero. Retain aligned
width, byte enables and initiator in traces. CPU aliases, peripheral
mirrors and chip-local address truncation are three separate operations.

| Physical range or base | Device and access |
|---|---|
| `00000000–001FFFFF` | Boot EPROM, read only |
| `00200000–00207FFF` | 32 KiB battery SRAM. Dreamcast flash commands have no place here. |
| `005F6800–005F69FF` | Holly system control, channel 2, sort and interrupt banks |
| `005F6C00–005F6CFF` | Maple table engine |
| `005F7000–005F70FF` | G1 board ports, low halfword of each four-byte slot |
| `005F7400 / 7800 / 7C00` | G1, G2 and graphics DMA respectively, same `005F` prefix |
| `005F8000–005F9FFF` | CLX2 CORE, TA, SPG, palette, fog and framebuffer controls |
| `00600000–006007FF` | Modem-labelled handler in [N]. No fitted modem inferred. |
| `00700000–00707FFF` | AICA sound registers |
| `00710000` | RTC high, low and write-enable at offsets 0, 4 and 8 |
| `00800000–00FFFFFF` | Full 8 MiB of shared wave RAM |
| `01000000–01FFFFFF` | G2 extension decode depends on the stack |
| `04000000–04FFFFFF`, `05000000–05FFFFFF` | Wide and narrow views of CLX2 A |
| `08000000–0BFFFFFF` | NAOMI 2 changes this area, see §7 |
| `0C000000–0DFFFFFF` | 32 MiB system RAM, repeated at `0E000000` |
| `10000000 / 10800000 / 11000000` | Polygon, YUV and direct texture inputs, 8, 8 and 16 MiB windows |
| `12000000 / 12800000 / 13000000` | Alternate inputs on NAOMI, CLX2 B inputs on NAOMI 2 |

[N 1291–1339,1519–1561]. The first board repeats many register and
video windows at +`02000000`. On the second board resolve explicit
targets **before** folding any image. The ROM and SRAM have their own
decode. U-5841 covers the two VRAM views. Do not equate an unpopulated
socket's erased bytes with a floating bus.

### Interrupts, DMA and rendering

[DC 50–72,80–103,138–163], [S 79–138,156–196], [P 142–193,217–283].
The shared `official` contracts include two 32-byte store queues,
PREF writeback, MMU faults, exception vectors, programmable timers
and channel 2 bursts. Test cached, uncached and translated paths.
A translation or alignment fault must occur before a FIFO write.
Preserve the delay slot across stops. Keep the SH-4 DMAC transfer
count separate from Holly's remaining bytes.

[N 1297–1304,1346–1407], [DC 138–163], [P 250–276], [M 22–70],
[H, interrupt registers 105–176].
Normal, external and error status start at `005F6900`, `+04` and
`+08`. Mask groups at `+10`, `+20` and `+30` select levels 2, 4 and 6.
Sample the highest eligible level at the CPU boundary. The corresponding
SH-4 interrupt codes are `3A0`, `360` and `320`. Preserve external
levels until the peripheral releases them. Normal bits 0/1/2 distinguish
video/ISP/TSP completion, 12/13 Maple completion/overrun, 14 G1 DMA,
15–18 G2 channels and 19/20 channel 2 and sort DMA. End of list,
end of rendering and a scan crossing are independent causes.

[CORE 6–54,84–164] (`official` console register contract), [N 1303–1304].
Start with this subset of the shared CORE map. Qualify the silicon
revision and reserved readback separately under U-5220.

| Offset from `005F8000` | Operation |
|---|---|
| `000,004,008` | Read ID and revision. Soft reset controls TA, pipeline and memory interface. |
| `014,020,02C` | Render start trigger, parameter base and region base respectively. |
| `044,048` | Framebuffer read and write control. Keep display format separate from render format. |
| `050,054,05C` | Read start addresses and size. Width counts words minus one, height counts lines minus one. |
| `060,064` | Write start addresses. Bit 24 selects the wide texture path. |
| `0D0,0D8,10C` | SPG control, totals and live status |
| `144,160` | Initialise a TA list or continue it. Treat these as triggers. |
| `200–3FC,600–F5C,1000–1FFC` | Fog table, read-only object-list pointers and palette |

[DC 80–103], [P 38–82,142–193,217–283], [V 21–34], [N 1313–1320].
TA packets build region and object lists. Traverse tiles, apply coverage,
depth, modifiers, texture, fog and blending, then write guest-visible
framebuffer bytes before display conversion. Use the Dreamcast arithmetic
study for the shared steps, including punch-through equality, translucent
ordering, field selection and writeback. Its render-duration estimate
(U-5228) does not measure NAOMI. [N] stores the two views separately.
[V] retains bit 23 as a page selector and uses bit 22 to distinguish
32-bit banks within each 8 MiB page. Prefer the latter as a coherent
working hypothesis. Narrow offsets `00400000` and `00800000` should
then reach wide offsets `00000004` and `00800000`. A simple doubling
of bank size gives different answers (U-5841).

### Sound and retained state

[A 39–123,124–174,284–371], [DC 164–185], [N 1306–1309,1573–1579,2994–3024].
The shared `official` layout has 64 slots at stride `80`, PCM16, PCM8 and
two ADPCM modes, pitch, loop, envelope, filter, pan and effects sends.
The DSP runs 128 steps per sample. Common offset `2800` includes the
memory-size control. Keep the physical population separate from the
programmed mode. ARM sees wave memory at zero through `007FFFFF` and
registers at `00800000`. SH-4 bit 0 at sound offset `2C00` holds ARM
reset. On release the ARM fetches at zero. Track independent ARM and
host interrupt banks at `289C` and `28B4`, timer overflows, FIQ level
and acknowledgement at `2D00/2D04`. Test DMA, DSP ring, slot and ARM
access to the same upper-memory sample. See U-5250, U-5253 and U-5259.

[N 1221–1239,1590–1614,3033–3054], [B 187–205], [DC 174–185].
The main SH-4 port model drives EEPROM clock, input and select with
bits 2, 3 and 5, reads data at bit 4 and configures a ×16 93C46.
MIE has its own ×8 device. GPIO 3 bit 4 drives its data input, bit 5 its
select and bit 6 its clock, and the data returns at GPIO 5 bit 7
(`single-source` [N 1590–1614]). Cartridge identity uses another interface (§4). Keep
these distinct even when two images have the same size. RTC writes
use enable, low then high, with the low write restarting the fractional
counter. Let reset tests distinguish retention from factory defaults.

## 4. G1 and cartridge families

[B 7–75,95–205], [G 7–27,48–64,117–166], [R 8–41].
At `005F7000` the host sees the selected board. Keep the low 16-bit
lane and a four-byte register stride. For example, a 64-bit trace
can contain two word ports. The upper half of a 32-bit slot is not
a second command. Carry two independent address latches.

| Offset | Function | Observable action |
|---|---|---|
| `00,04` | Programmed I/O address high, low | Either write selects a fresh position. |
| `08` | Data | Word access, low byte first. Bit 31 of the PIO address enables two-byte advance. |
| `0C,10` | DMA source high, low | Independent position and mode. |
| `14` | Board count | Units of 32 bytes. Compare against host byte count. |
| `18–28` | Optional communication board | §8 |
| `3C–4C` | DIMM command interface | §5 |
| `50–5C,6C–74` | Multiboard | §8 |
| `78,7C` | Cartridge ID serial output, input | Output bits 0–3 carry data, clock, select and reset. Sample return on bit 15. |

[G 7–27,48–64,88–166], [B 30–57,105–131], [H 6–35,581–627].
The **second** register block, at `005F7400`, belongs to Holly.
Program the memory address at `04`, length in bytes at `08`, direction
at `0C` (1 toward system memory), enable at `14` and start at `18`.
A rising start while enabled requests service. Read progress separately
at `F4/F8`. G1 timing and access controls occupy `80–B8`. A transfer
has distinct boundaries for endpoint consumption, RAM visibility and
completion interrupt. Record each, including a partially
filled burst. External board requests can remain asserted after DMA ends.

[B 30–57,105–125], [G 117–166]. The reported fixed-address mode repeats
a single word, but the comparison rejects fixed-source DMA. It also
leaves the board limit unenforced, rounds short transfers, copies data
ahead of completion and estimates 50 ns/byte. Its documentation mentions
zero padding as another possibility. **Unknown** U-5842 covers the byte
tail and count conflict, U-5843 covers ownership, busy and timing. A
20 MB/s comparison rate gives 1.6 µs per full burst. Never use disc
sector latency as a cartridge transfer timer.

### PCB population and data paths

[N 231–278,318–345,422–468,475–520,549–580,630–659,701–816,3057–3114],
[B 27–58]. M1, M2 and M4 refer to media interfaces, independent of
the host generation. Keep the controller, ROM wiring and individual
socket population in the recipe. A cartridge can expose both raw
program data and stateful transfers.

| Population | Storage and live devices | Contract to distinguish |
|---|---|---|
| Plain | EPROM or ROM without a protected transfer device | Direct PIO and DMA, socket gaps and address straps. Use project-authored data first. |
| 171-7885A PFSB and 171-7919A | Flash or mask parts, separate 2/4 MiB program socket, optional 315-5881, serial X76F100 and two 32 KiB SRAMs | M2-style mappings. Some stacks have a second PCB selected at cartridge offset `10000000`. Check actual fitted parts. |
| 171-8132B | Larger 16 MiB mask sockets, 315-6319 series decode plus 315-6213, SRAM and optional 315-5881 | Preserve the later M2/3 wiring profile. Socket size and host addressing mode are distinct. |
| 171-7978B | Actel logic, program EPROM, mask pairs, FIFO, SRAM and SPI serial storage | M1. Host ID behaviour can differ from the physical EEPROM protocol. DMA may consume a compressed encrypted stream. |
| 171-7930B NRS | Flash, Actel logic, PIC12C508A, SRAM and MB86604A SCSI-II option | Separate flash programming hardware. Do not infer this cartridge's DB-25 interface on the DIMM drive. |
| 171-8346C NFS | Spartan XC3S50, configuration PROM, optional EPROM and PIC16C621A, up to eight 64 MiB flash sockets | M4. The PIC population affects the header transaction. Keep flash state separate from the optional program socket. |
| Namco MASK-B / MASK-C | Different decode PLDs, mixed flash and mask layouts and cabinet requirements | Specify by PCB and region. Some require a particular Namco I/O board or communication board. |

[B 30–58], [N 267–276,339–344,507–519,648–659,3084–3113].
**Security boundary.** Address bits are also controller inputs. Bit 31
controls advance. DMA bit 30 participates in endpoint selection. On M2,
PIO bit 29 selects 4 or 8 MiB mapping and bit 28 selects the stack.
The 315-5881 path exposes live registers and working storage for
decryption and decompression. M1 processing is associated with DMA,
so raw PIO and DMA need independent tests. M4 uses a PIC-backed
encrypted read path shared by PIO and DMA, with presence reported
through the address interface. There is no evidence here for applying
the M1 decompressor to M4.

**Implementation contract.** Model the authorised device as a participant
in the transfer. Preserve reset, outstanding request, buffered input,
partly delivered output, end and failure. Measure consumed and delivered
counts separately across pauses. The fixed function of a chip is a device
model. Its key is a property of the cartridge and stands in the recipe of
the set with its source, next to the hashes that identify the set (owner's
decision, 2027-01-01). A key is never searched for or derived from the
ROMs, and no ROM contents are in the repository. A readout record does not
establish an executable PIC image. Report unsupported device forms
explicitly.

## 5. GD-ROM, DIMM and NetDIMM

[D 14–49,380–449,523–564,1066–1128], [N 3072–3080,3353–3364].
The DIMM replaces the cartridge at G1. The main processor sees game
memory and a mailbox. The media processor owns the drive and runs
its own boot software. Mainboard memory addresses, daughterboard
addresses and PCI addresses below are different namespaces.

| Bus | Address | Target |
|---|---|---|
| DIMM SH-4 | `00000000–001FFFFF` | Flash, stock and updated halves on NetDIMM |
| DIMM SH-4 | `04000000–040000FF` | 315-6154 PCI bridge and memory controller |
| DIMM SH-4 | `0C000000–0CFFFFFF` | Local RAM |
| DIMM SH-4 | `10000000–103FFFFF` | Bridge RAM |
| DIMM SH-4 | `14000000–1BFFFFFF` | Eight banked apertures onto the internal bus |
| PCI memory | `00000000–000000FF` | 315-6322 memory, DES and host interface |
| PCI memory | `10000000–4FFFFFFF` | Potential SDRAM aperture, bounded by fitted modules and mode |
| PCI memory | `70000000 / 78000000` | Local and bridge RAM views |
| PCI configuration | `1000 / 2000` | Altera FLEX PCI IDE controller and optional AMD Am79C973 PCnet-FAST III |
| PCI peripheral windows | `C00001xx / C00003xx / C000CCxx / C1xxxxxx` | Reported command, control, bus-master IDE and network windows. Keep configuration programmable. |

[D 51–105,523–564,607–626,675–718]. The mailbox pairs mainboard
**word** slots with controller registers. Publish parameter writes
before the signalling edge. Log the originating bus on every read
and acknowledgement.

| Host | Controller offset | Meaning |
|---|---|---|
| `005F703C` | `14` | Command pending in bit 15, command in 14–9, offset high byte in 7–0. All ones is an absence indication in this comparison. |
| `005F7040` | `18` | Low 16 bits of the 24-bit offset |
| `005F7044 / 48` | `1C / 20` | Two parameter halves |
| `005F704C` | `24` | Active-low bit 0 requests DIMM IRL3, bit 8 requests Holly external source 3. |
| Controller only | `28 / 2C` | Bit 0 rising requests host reset, bit 1 selects SDRAM mode programming. Separate SDRAM configuration at `2C`. |

[D 57–68,607–618,675–709]. The descriptive notes question whether the
host can assert its own interrupt. The handlers update both levels on
either side. Use the latter for comparison and test simultaneous writes,
acknowledgement and reset (U-5850). A host reset need not imply loss
of the media processor's progress.

### Load and execution

1. **Bring up the board** [D 26–49,77–86,1066–1104]. The DIMM CPU
   selects the lower or option-board GPIO bank, reads configuration,
   serial EEPROM and module SPD, and configures bridge windows. On the
   upper bank, option straps select IDE and network, with the PIC on
   GPIO. The model's 200 MHz CPU and 20 MHz PIC inputs are provisional
   (U-5851).
2. **Read media** [D 380–449,1088–1096,1124–1128], [DC 187–205].
   FLEX EPF10K30 provides PCI bus-master IDE. The comparison instantiates
   an ATAPI GD drive with IRQ on DIMM IRL2. The connector or a packet
   command resemblance alone does not imply a parallel SCSI bus.
   The console's `official` SPI task file, 12-byte packets, sense,
   density TOCs and high-density frame 45,150 are the starting comparison.
   Verify arcade packet support and drive timing separately (U-5852).
   Keep drive DMA into DIMM distinct from G1 DMA into host RAM.
3. **Authenticate and populate** [D 14–24,77–86,1090–1096],
   [N 9207–9218,10809–10819,10848–10857]. The security module and
   the 315-6322 DES engine belong in the daughterboard model. The GD
   examples identify PIC16C622A, whereas the M4 survey identifies
   PIC16C621A. Bind part and firmware to the board. Only successful
   device transactions can make authenticated data available. Exercise
   absent media, wrong part and interrupted reads as distinct failures.
4. **Expose the image** [B 7–36], [D 51–105,523–564,692–709].
   The controller can request a host reset. Boot code subsequently
   sees the memory through the board ports. Compare the command, IRQ,
   reset, first PIO and first DMA edges. Treat cold start, retained
   image and interrupted reload separately (U-5853). Never commit a
   populated DIMM image or derive readiness from a file being present.

   The driver has one deliberate exception. A GD-ROM set starts as a
   cabinet whose memory already has the whole game, decrypted from the
   disc with the key in the PIC image. Nothing runs on the board and the
   mailbox is idle (U-5855). The model above stays the reference.

### Network and alternate media

[D 14–49,1109–1128], [NET 318–405,447–465,494–513,857–878].
Firmware 1.02 is reported as GD-only. The VxWorks-based NetDIMM
generation adds networking. 3.01 introduces network boot in this
history. 4.01 adds a CompactFlash drive replacement. Preserve installed
firmware, option FPGA, Ethernet device and boot source independently.
The comparison exposes a TCP service on port 10703 with information,
transfer and restart transactions. This is application-level evidence,
not a PCI timing model. For Exact, deliver timestamped Ethernet frames
to the NIC, let guest firmware process them and observe the same
mailbox and reset pins. Test delayed packets, disconnect and exhausted
space. No real network service is required. Cabinet link traffic
in §8 is a different interface.

## 6. Maple, MIE and the cabinet

[M 22–97], [N 82–84,1590–1614,3033–3054], [I 8–73,129–179].
The default path is SH-4 → Holly Maple DMA → port 0 315-6146 MIE
→ differential JVS serial bus → one or more I/O boards. The USB-shaped
connector identifies a cable, not a USB device protocol. The filter
board also exposes Maple ports for direct peripherals [N 195–205,3151–3172].

**Shared host contract** [M 22–97] (`official` register layout).
At `005F6C00`, `04` gives a 32-byte-aligned table pointer, `10/14/18`
select trigger, enable and start/busy. `80` controls rate, timeout and
delay. Hardware start follows blank exit. For ordinary entries consume
the descriptor, destination and N+1 transmitted words. The byte count
on the wire follows the descriptor independently of the payload count.
Keep the raw command byte, endpoints, word count and XOR check. Measure
turnaround and timeout from wire events. A host timeout, a parity
failure and a device error reply are three different outcomes.

### MIE processor view

[I 29–73,108–179,243–294,317–381], [N 1590–1614,3035–3050].
This is a Z80-family controller with firmware. Its storage and interrupts
remain live while a JVS reply is pending.

| Space | Range | First comparison |
|---|---|---|
| Memory | `0000–07FF` | 2 KiB internal program |
| Memory | `0800–6FFF` | Reads `FF` |
| Memory | `7000–7002` | Maple control and status, one 24-bit little-endian word (next table) |
| Memory | `7003` | Words left in the transfer, minus one |
| Memory | `7004–7023` | 32-byte buffer. `7024–703F` reads `00`. |
| Memory | `7040–77FF` | Images of `7000–703F` |
| Memory | `7800–7FFF / 8000–FFFF` | Internal 2 KiB RAM, and the external 32 KiB RAM. The motherboard has the external part [N 41–74,118–150], and the program keeps its stack and the uploaded code there. Check the population of other boards. |
| I/O | `00–07` | GPIO. Port 3 drives the ×8 93C46: bit 4 data, 5 select, 6 clock. Port 5 reads `SW1:1–4` at bits 0–3, active-low test at 4, active-low service at 5, a second active-low service at 6 and the 93C46 output at 7. |
| I/O | `08` | Direction, one bit per port. One makes the port an input, which is also the reset state. |
| I/O | `0F` | ADC channel on write, sample on read |
| I/O | `10,12,13,15` | Serial data, destination, line control and status. Status bits 0, 5 and 6 indicate readable, writable and sent. Line control bit 7 turns `10` into the divisor latch. |
| I/O | `30,50,70` | Interrupt enables, Maple level (`FF` after reset: none) and pending requests. A write to `70` stores the byte. |
| I/O | `90` | Bit 0 enables the RS-485 driver. Its falling edge ends the request. |
| I/O | `91` | Sense: `8D` with no device, `8C` with one that has no address, `8E` with all addressed |

| Control bit | Name | Meaning |
|---|---|---|
| `000001` | TXB | Start a reply, on a rising edge |
| `000002` | CTXB | Continue a reply, on a rising edge |
| `000004` | ENDP | Add the end pattern. This part is the last. |
| `000100` | EMP | Transmit buffer empty |
| `000200` | PERR | Parity error |
| `000800` | BFOV | Buffer overflow |
| `001000` | RXB | Receiving |
| `002000` | RFB | Receive done |
| `004000` | TFB | Transmit done |
| `008000` | HRES | Reset pattern received |

The pins, registers and bits of both tables are `single-source`: only MAME
runs the MIE program. Flycast answers command `86` at a high level [FJ],
so it cannot confirm them.

[I 129–179,264–295,332–381]. On receive, latch data and length, then
set RFB and request the interrupt level in `50`. A reset pattern requests
the same level. The end of a transmit sets status bits and requests nothing.
A reply longer than eight words is sent in parts. `7003` starts with the
whole length and each part lowers it by the words it sent. The comparison
uses a fixed 20 µs delay and seven priority levels, with the lowest enabled
pending index acknowledged first. The acknowledge cycle clears the pending
bit. Its even vector sequence starts at `F2`. U-5863 covers a request longer
than the buffer, the other levels, the end of HRES and a request that meets
a reply.
[N 3035–3045] reports differing Z80-equivalent rates near 12.76–13.50
MHz and uses 16 MHz for boot compatibility. Neither constant settles
the real transfer deadline or instruction timings (U-5860).

[FJ 1865–2069]. Trace Maple command `86` by subcommand. Examples include
`13` for retaining a repeated request, `15` for retrieving replies,
`17` for sending without repetition, `19/21/27` for repeated sends,
`33/35` for receive followed by send, `03/0B` for EEPROM read/write
and `31` for DIP sampling. Keep the channel, node, saved command and
reply cursor distinct. These are comparison points for running the
firmware. A combined transaction can consume an older response before
starting a new poll.

### JVS wire and device contract

[J 181–205], [JH 43–72,117–158], [JD 40–105,107–190],
[IO 105–195,224–247]. Use 115,200 bit/s for comparison. An unescaped
`E0` starts the frame. Sum destination, length and payload modulo
256 for the check byte. Length includes the check byte and excludes
destination and length. Within the body, `D0` introduces a byte sent
one below its value for reserved `D0` or `E0`. Count after unescaping.
Destination `FF` broadcasts and zero addresses the host. A successful
reply carries packet status and then a report per command.

| Command | What to exercise |
|---|---|
| `F0 D9` twice, `F1` plus address | Reset, then assign through the sense chain, beginning at the unassigned far end in [JD]. |
| `10–14` | Identification, command revision, JVS revision, communications revision and terminated function list |
| `20` | System byte followed by requested player rows, high byte first |
| `21,30,31` | Read coin counts, subtract or add a specified amount. Count edges, never repeated polls. |
| `22,23,25` | Analog channels, rotary values and screen coordinates |
| `32,38` | Output bytes or individual output controls. Check the high six bits on a six-output board. |

**Synthetic example.** For a node 1 identity request, the body starts
`01 02 10` and the sum is `13`. A two-node test with a split escape,
a corrupted length and a slow second node should distinguish a link
error from a missing device. U-5861 covers sense timing and recovery.

### Cabinet profiles

| Board or attachment | Observable distinction | Evidence |
|---|---|---|
| 837-13551 Type 1 | TMP90PH44, two 13-bit players, two coin slots, eight analog channels and six outputs. The comparison increments coins modulo 16,384. | [N 902–945], [IO 27–53,105–153] |
| 838-13683 JAMMA converter | Jumper can trade lamp outputs for switch inputs. Keep polarity and panel wiring in the cabinet. | [N 825–899] |
| 837-13844 Type 2 | 315-6146 with external program and RAM, two 12-bit rows, eight analog channels and 22 outputs in one configuration. DIP options include encoders, touch and printer. | [N 993–1035], [IO 219–247] |
| 837-13938 | Trackball and buttons, separate rotary node. Include a second node when the cabinet requires it. | [N 1093–1126,3140–3149] |
| Driving | Sample wheel and pedals as axes. Keep force commands and encoder replies on the independent MIDI drive path. | [N 10778–10781], [FF 181–220] |
| Gun | A Gun Sense board, a JVS coordinate report and direct Maple gun timing are distinct cases. Test off-screen, trigger and calibration separately. | [N 3164–3172], [IO 235–245], [M 50–58] |
| Mahjong | Drive rows with extension outputs 4–8 and read the selected return columns. Exercise two keys on different rows. | [N 1174–1194] |
| Touch | Type 2 can front an ELO-compatible device. A separate serial comparison uses SCIF, status polling and 10-bit axes. | [N 1008–1013], [T 40–65,100–143] |
| Cards | Sanwa reader separates command ACK from later status/data enquiry. Model shutter, presence, busy, track write and eject. Barcode and RFID kits have different converter boards. | [C 94–124,221–310,365–379], [N 676–680] |
| Other | Direct Maple keyboards, hopper controller, prize actuator or additional SH-based sensor board are explicit attachments. | [N 527,541–545,672,699,3116–3162] |

[N 814–816,1006–1013], [C 94–124]. A standard board can enumerate
correctly and still advertise insufficient functions. Expose that
failure. For card transport, distinguish inserted at the shutter,
captured, write in progress and ejected but present. U-5862 tracks
sampling latency for optical and touch peripherals.

## 7. NAOMI 2 graphics and arbitration

[N 110–175,1346–1420,1463–1554,3315–3338], [E 152–232].
There is one host instruction stream. Arbitration here concerns the
SH-4, its DMA, two bus interfaces, ELAN and their memory targets.
Keep one system RAM, one audio subsystem and one G1 assembly.
Each CLX2 has its own CORE, TA, display memory, render state, DMA
requests, interrupt status and masks. Preserve a compatibility path
for original NAOMI programs [N 15]. A disabled second chip must not
silently consume traffic destined for the first.

| Physical address | NAOMI 2 decode |
|---|---|
| `005F6800 / 005F7C00 / 005F8000` | A system, graphics DMA and CORE |
| `025F6800 / 025F7C00 / 025F8000` | B equivalents |
| `06000000 / 07000000` | B wide and narrow VRAM, separate from A |
| `085F6800 / 085F8000` | System and CORE broadcast writes. Read A in [N]. |
| `08800000–088000FF` | ELAN registers, 32-bit slots |
| `09000000–09FFFFFF` | Command ingress |
| `0A000000–0BFFFFFF` | ELAN local memory, visible to the host |
| `12000000 / 12800000 / 13000000` | B TA, YUV and direct writes |

[N 1346–1420,1463–1517]. Compute each CLX2's eligible interrupt level
independently, then present the higher to the main CPU. [N] attributes
V-blank to A and leaves parts of B's DMA unimplemented. Clearing A
must preserve a pending B request. Separate explicit dual-register
writes from ELAN-controlled distribution of VRAM, TA, YUV and direct
writes. Keep one acceptance bit per destination if a burst stalls.
Compare partial writes with broadcast on and off (U-5870).

### ELAN register contract

[E 137–254,271–294,471–542], [EH 53–77], [FE 90–144,168–208].
Both models are leads. Some reads return constants in one or both.

| Offset | Access | Contract or divergence |
|---|---|---|
| `00,04` | R | ID `E1AD0000`, comparison revision `10` |
| `08` | W | Reset control. [E] clears interrupt status on zero. Test reset during a wait. |
| `0C` | R | Command queue occupancy. [E] returns zero and [FE] one. Neither captures backpressure. |
| `10` | R/W | Bit 0 CS1 broadcast, bit 1 channel 2 selection, bit 2 second CLX2 enable |
| `14,1C` | R | Refresh and configuration. Both report `2029` at `14`. [E] reports `A7320961` at `1C`, [FE] `87320961`. |
| `30` | R/W | Macro tiler. Left 29–24, top 23–20, right 17–12, bottom 11–8, vertical/horizontal 5/4, enable 0. [E] resets to `31`. |
| `74,78` | R/W | Status and mask. DMA and command completion bits 0 and 1, bit 4 error in [E]. Clear selected status bits by writing ones. [FE] reads zero for the mask. |

**Unknown** U-5871 covers queue, wait and completion, U-5872 the
configuration readback. Use [E] values for initial comparison with
named revision and reset state. Do not equate constant reads with
a hardware FIFO model.

### Commands and geometry

[E 271–457,477–601,614–754,1189–1305], [EH 59–86],
[FE 1526–1610]. The comparison assembles 32-byte command units and
submits on the high byte of the last word. Test split stores as well
as complete store queues. Bit 27 in the first word distinguishes an
ELAN record from ordinary TA traffic at a record boundary. Continue
an incomplete TA packet before interpreting another header. ELAN
operation is in bits 11–8. Offsets below are relative to the record.

| Code | Input and resulting work |
|---|---|
| `0` | Empty operation. Preserve stream alignment. |
| `3` | Four projection coefficients beginning at `08`, scale and displacement for each axis |
| `4` | Matrix or light state. The 160-byte matrix form includes a 3×3 normal transform at `28`, near at `64`, a 12-float position transform at `68` and far at `98`. Other forms set light masks, ambient values or an indexed source. |
| `5` | 64-byte material state, including gloss, selection, diffuse and specular inputs |
| `7` | Polygon header with ISP, TSP and texture words, vertex layout at `18` and count at `1C`, followed by records |
| `8` | Model reference with local offset at `10` and byte length at `18`. Track clip and modifier state through the call. |
| `E` | Register wait with target at `04` and mask at `0C`. Compare list-end conditions individually. |
| `F` | Link or texture transfer. Source, destination and length at `04,08,0C`. Source flags select channel 2 or local copy. A terminal link can continue a stream. |

[E 754–848,858–1009,1012–1104,1189–1305], [EH 71–86].
For the documented comparison layout, the 16-byte vertex begins with
control and XYZ. Additional fields selected by `004,008,040,100` add
16 bytes of normals, 8 of UV, 8 of colour and 16 of bump data respectively.
Validate extents before walking a model. An unterminated chain cannot
consume unbounded host stack. Preserve the continuation and charge
guest time. Test fan restarts, strip termination at bit 31 and clipped
triangles crossing the near plane.

Position includes translation. Normals use their own matrix. Distinguish
directional from positional lights, distance and cone attenuation,
diffuse and specular masks, ambient terms and routing into base,
offset or alpha. Project with reciprocal depth and pass attributes to
the TA. Compare transformed parameters **before** rasterization.
One triangle spanning the near plane can produce a quad. Rounding,
saturation, fog routing and clipping precision remain U-5873
[E 7–17,858–1104], [FE 1174–1225].

[E 397–408,471–542], [FE 1540–1581]. A register wait in [E] can
clear local state without waiting for a real list completion. [FE]
can raise the selected list interrupt directly. Neither establishes
the number of elapsed clocks. The fixed 512-cycle texture deadline
in [E] likewise needs a size sweep. Observe ELAN status, channel 2
completion and each CLX2's list end as different events.

### Two renderers, one scanout

[N 1439–1461,3315–3338], [E 7–17,222–232,534–544], [F 519–526].
The proposed combiner needs a source decision at scan time. [N] uses
B where only B reports rendered coverage. [E] can feed both TAs the
same packets. [F] allocates only one emulated 16 MiB image for this
platform. These shortcuts cannot establish which tiles were owned,
whether a blank tile switches source or when a changed tiler rectangle
takes effect. Preserve both backing stores, candidate scanlines and
a source trace. U-5874 describes a two-colour test with overlapping
coverage and untouched tiles. Do not hard-code even/odd lines, a
half-screen split or an alpha blend.

## 8. Multiboard, optical links and satellites

**Three wiring diagrams** [N 302–303,358–359,596,611–619,10777–10782],
[MB 275–285,408–448,587–609,628–831], [L 4–16,61–78].
Screen count alone cannot identify the interconnect.

| Installation | Bus between participants | What belongs to one participant |
|---|---|---|
| Airline Pilots three-screen or an F355 multiboard fixture | Role-specific shared memory and status through an expansion board | Complete NAOMI with its own beam, RAM, CPU and video. Preserve configured boot and media sockets per position. |
| Driving Simulator | Three optical communication boards, node ID from DIP 2/3 | Three NAOMI 2 hosts for centre, left and right. Main station has Type 2 I/O and MIDI drive. Optional serial host control. |
| Star Horse installations | 837-13785 ARCNET and I/O board in surveyed sets | Main screen, live, sound/backup and satellite roles can have different software and storage. |
| Other satellite kits | Identify the fitted comm or multiboard device first | A terminal can lack a component present on the main cartridge. Never duplicate a controller by title alone. |

[R 32–41], [MB 44–46,275–285,588–609,628–831]. For multiboard,
G1 offsets `50,54,58,5C` select a word position, auto-advancing
data, DMA position and status. `6C` reports role, `70/74` select
and access a UART register. G2 exposes status at `01008000`,
control space at `01010000` and a main-side RAM window at `01020000`.
The comparison uses 1 MiB split into two 512 KiB banks with opposite
views, 128 KiB per secondary slot. Trace the publish edge, not the
host process barrier. Keep the 16550-style UART distinct from SCIF.
Bank visibility and reset sequencing need U-5880.

[L 4–16,61–78,102–127,201–225,366–432], [FL 22–46,121–157,191–208,249–303].
On 840-0001E / 837-13489 the survey shows a 40 MHz oscillator, 68000,
315-6194A interface and two 315-5917s. [FL] names 837-13691. Keep
the part numbers in the fixture. The 10 MHz 68000 comparison is
explicitly provisional. Local RAM starts at zero, control at `040000`,
a banked 64 KiB window at `080000` and link I/O at `0C0000`.
The host sees G1 offsets `18` control, `1C` byte address, `20` word
data (advance by two), `24/28` status. Control bit 0 selects program
versus communication RAM and bit 5 releases reset. Verify byte order,
bank flip, reset and transfer ownership independently. [FL] includes
a DMA path and vertical callbacks. [L] leaves physical exchange and
IRQ sources open. Do not infer a fixed packet per V-blank (U-5881).

[N 302–303,611–619,693–696]. An ARCNET satellite installation needs
its own station addressing, media distribution and link evidence
(U-5882). A separate backup flash board can accompany the sound
cartridge. Keep a cabinet's writable records local to that station.
Composite a wall of views only at presentation. The NAOMI 2 combiner
in §7 works **inside** one of those views.

## 9. Behaviour and quirks

1. **Identify the boot device first.** Region suffixes diverge, and
   the mainboard and DIMM store firmware separately [N 3418–3458],
   [D 1109–1128].
2. **Decode before aliasing.** The offset that repeats CLX2 A on one
   machine can name B on another [N 1313–1339,1519–1554].
3. **Keep the count units.** A G1 word, cartridge block and Holly byte
   count need different counters [B 7–36], [G 117–166].
4. **Do not consume on inspection.** Cartridge, multiboard and comm
   data reads can advance different positions [B 145–160], [MB 638–650],
   [L 366–391].
5. **Preserve active-low mailbox lines.** A DIMM acknowledgement can
   change one CPU's request while the other remains pending [D 53–61].
6. **Keep two serial timescales.** Maple can fetch a previous JVS reply
   while the next poll is being queued [FJ 1865–1960], [M 71–97].
7. **Count coin edges once.** Repeating a switch poll cannot mint a
   second credit [IO 10–27,105–153].
8. **Separate DMA, TA and render completion.** A texture copy or an
   accepted list does not guarantee pixels ready for display [E 471–542],
   [P 250–276].
9. **Retain both interrupt banks.** A higher request from A can hide
   a lower request from B without clearing it [N 1346–1420].
10. **Distinguish a screen from a board.** Three views can require
    three entire systems, each with a pair of renderers [N 10777–10782].

## 10. Known unknowns

| ID | Measurement | Impact |
|---|---|---|
| [U-5840](../../unknowns/U-5840-naomi-clocks.md) | Which CPU, bus and pixel rates and phases hold on each NAOMI motherboard revision? | high |
| [U-5841](../../unknowns/U-5841-naomi-vram-banks.md) | Which address bits select a bank and a page in the 16 MiB narrow VRAM view? | high |
| [U-5842](../../unknowns/U-5842-naomi-g1-tail.md) | What reaches RAM when cartridge count, Holly length and available words disagree? | high |
| [U-5843](../../unknowns/U-5843-naomi-g1-grant.md) | At what edges do PIO, cartridge DMA and optional communication DMA acquire and release G1? | high |
| [U-5850](../../unknowns/U-5850-naomi-dimm-mailbox.md) | Which side may set or clear each active-low request when the two CPUs write status together? | high |
| [U-5851](../../unknowns/U-5851-naomi-dimm-timing.md) | How are DIMM CPU, option-board controller and PCI transfers clocked and arbitrated during concurrent reads? | high |
| [U-5852](../../unknowns/U-5852-naomi-gd-packets.md) | Which packet, sense and DMA timing differences separate the arcade drive from the console SPI drive? | high |
| [U-5853](../../unknowns/U-5853-naomi-dimm-retention.md) | Which game-memory ranges and validity indicators survive host reset, daughterboard reset and power loss? | medium |
| [U-5860](../../unknowns/U-5860-naomi-mie-timing.md) | Which instruction timings, buffer transitions and reset acknowledgement determine the Maple reply deadline? | high |
| [U-5861](../../unknowns/U-5861-naomi-jvs-sense.md) | How long do address sense, bus turnaround and recovery take after reset or a truncated frame? | medium |
| [U-5862](../../unknowns/U-5862-naomi-pointer-sampling.md) | When are position and validity latched relative to the beam, poll and serial reply on each sensor path? | medium |
| [U-5863](../../unknowns/U-5863-naomi-mie-bridge.md) | What does the MIE do with a request longer than its buffer, what raises its other interrupt levels, and what clears its reset flag? | medium |
| [U-5870](../../unknowns/U-5870-naomi-clx-grant.md) | How are channel 2, ELAN and host broadcasts ordered when only one CLX2 can accept a transfer? | high |
| [U-5871](../../unknowns/U-5871-naomi-elan-queue.md) | How deep is the queue and which events release waits, complete commands and signal texture DMA? | high |
| [U-5872](../../unknowns/U-5872-naomi-elan-config.md) | Which reset values and writable fields appear at ELAN offsets 14 and 1C across revisions? | low |
| [U-5873](../../unknowns/U-5873-naomi-elan-precision.md) | Where do transformation, near clipping, attenuation and colour routing round, clamp or discard a primitive? | high |
| [U-5874](../../unknowns/U-5874-naomi-macro-tiler.md) | What selects the output CLX2 for overlap, empty tiles and changes to the macro tiler during display? | high |
| [U-5880](../../unknowns/U-5880-naomi-multiboard-banks.md) | Which edge publishes a shared bank to secondary boards and how does reset affect unconsumed words? | high |
| [U-5881](../../unknowns/U-5881-naomi-optical-link.md) | Which events clock the 68000, swap communication banks and generate local and host interrupts on the optical link? | high |
| [U-5882](../../unknowns/U-5882-naomi-arcnet.md) | How does the 837-13785 board address stations and signal delivery, loss and rejoining to each role? | high |

Retain Dreamcast's shared questions on instruction timing (U-5204),
TA and rendering (U-5226, U-5228, U-5229), AICA (U-5250, U-5253,
U-5259), optical drive motion (U-5261) and Maple timing (U-5271).
The new numbers cover only the arcade-specific evidence gaps.

## References

The source spans beside each claim use these revisions. The implementation
plan separately pins the TopEmu code audit. For a device implementation,
carry the primary manual section and relevant file and line ranges into
its module header.

TopEmu Dreamcast research at `d79af118325487d6eec73b6ed0bfba3e159c77a5`,
including the Renesas hardware and software manuals, Sega *System
Architecture* ch. 2–5 and 8, Maple specifications and AICA manual
identified in [DC 28–48].

- [DC] [Dreamcast hardware](../dc/README.md)
- [S] [SH-4 timing and exceptions](../dc/sh4.md)
- [P] [PowerVR2 arithmetic and ordering](../dc/pvr2.md)
- [A] [AICA and ARM7DI](../dc/aica.md) and [common registers, lines 5–27](../../../crates/top-aica/src/common.rs#L5-L27)
- [M] [Maple transport](../dc/maple.md)
- [H] [Holly bus DMA](../../../crates/top-holly/src/bus_dma.rs) and [interrupt registers, lines 105–176](../../../crates/top-holly/src/sb.rs#L105-L176)
- [CORE] [Holly CORE registers](../../../crates/top-holly/src/core_regs.rs)

MAME contributors, including Guru's PCB survey in [N] and the board
interface observations credited in [B], revision
`163c0f30944484b8689670514e2d4e06ffbf1f40`.

- [N] [src/mame/sega/naomi.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/naomi.cpp)
- [B] [src/mame/sega/naomibd.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/naomibd.cpp)
- [G] [src/mame/sega/naomig1.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/naomig1.cpp)
- [D] [src/mame/sega/naomigd.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/naomigd.cpp)
- [I] [src/mame/sega/mie.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/mie.cpp)
- [IO] [src/mame/sega/jvs13551.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/jvs13551.cpp)
- [J] [src/devices/bus/jvs/jvs.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/bus/jvs/jvs.cpp)
- [JH] [src/devices/machine/jvshost.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/machine/jvshost.cpp)
- [JD] [src/devices/machine/jvsdev.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/machine/jvsdev.cpp)
- [E] [src/mame/sega/315_6289.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/315_6289.cpp)
- [EH] [src/mame/sega/315_6289.h](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/315_6289.h)
- [L] [src/mame/sega/m3comm.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/m3comm.cpp)

Flycast contributors, revision `fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc`.
The network, JVS and link models describe externally visible behaviour
at a higher level than the physical buses.

- [F] [core/emulator.cpp](https://github.com/flyinghead/flycast/blob/fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc/core/emulator.cpp)
- [V] [core/hw/pvr/pvr_mem.h](https://github.com/flyinghead/flycast/blob/fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc/core/hw/pvr/pvr_mem.h)
- [FE] [core/hw/pvr/elan.cpp](https://github.com/flyinghead/flycast/blob/fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc/core/hw/pvr/elan.cpp)
- [FJ] [core/hw/maple/maple_jvs.cpp](https://github.com/flyinghead/flycast/blob/fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc/core/hw/maple/maple_jvs.cpp)
- [NET] [core/hw/naomi/netdimm.cpp](https://github.com/flyinghead/flycast/blob/fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc/core/hw/naomi/netdimm.cpp)
- [R] [core/hw/naomi/naomi_regs.h](https://github.com/flyinghead/flycast/blob/fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc/core/hw/naomi/naomi_regs.h)
- [MB] [core/hw/naomi/multiboard.cpp](https://github.com/flyinghead/flycast/blob/fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc/core/hw/naomi/multiboard.cpp)
- [FL] [core/hw/naomi/naomi_m3comm.cpp](https://github.com/flyinghead/flycast/blob/fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc/core/hw/naomi/naomi_m3comm.cpp)
- [FF] [core/hw/naomi/midiffb.cpp](https://github.com/flyinghead/flycast/blob/fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc/core/hw/naomi/midiffb.cpp)
- [T] [core/hw/naomi/touchscreen.cpp](https://github.com/flyinghead/flycast/blob/fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc/core/hw/naomi/touchscreen.cpp)
- [C] [core/hw/naomi/card_reader.cpp](https://github.com/flyinghead/flycast/blob/fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc/core/hw/naomi/card_reader.cpp)
