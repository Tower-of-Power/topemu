# Game Boy boot ROMs

Stage 1 research for [R-BOOT #766]. The [boot module] specifies the board
interface. [R-SYS #761] owns reset and handover state on the board side. The
tables below use the same cut and units so both specifications can use the
same measurements. [#793] covers the DMG/MGB open firmware and [#804] covers
the CGB/AGB open firmware. The R-BOOT research author is ineligible to implement
either issue. This directory is reserved for project-authored RGBDS source and
build metadata.

## Firmware roles and identity

An official identity is the role plus the SHA-1 of the user's complete
unmodified image. Resolve it by digest, independent of filename. A role,
layout, or digest mismatch fails firmware resolution. A request to use
official firmware must report missing or mismatched media. When the firmware
selection policy permits the open fallback, select the independently built
image for that role. Never substitute firmware from another role.

| Role | Official revision | User-supplied official SHA-1 | Open SHA-1 |
| --- | --- | --- | --- |
| `gb-dmg0` | Early DMG | `8bd501e31921e9601788316dbd3ce9833a97bcbc` | Pending build |
| `gb-dmg` | Mainline DMG | `4ed31ec6b0b175bb109c0eb5fd3d193da823339f` | `a2e1be3adea245c9164ddc60faf26fa3f8f8a97b` |
| `gb-mgb` | Game Boy Pocket | `4e68f9da03c310e84c523654b9026e51f26ce7f0` | `df981097b8dcbb3ded4aaedeefd99ddbbb1e5010` |
| `gb-sgb` | Super Game Boy | `aa2f50a77dfb4823da96ba99309085a3c6278515` | Pending build |
| `gb-sgb2` | Super Game Boy 2 | `93407ea10d2f30ab96a314d8eca44fe160aea734` | Pending build |
| `gb-cgb0` | Early CGB | `df5a0d2d49de38fbd31cc2aab8e62c8550e655c0` | Pending build |
| `gb-cgb` | Mainline CGB | `1293d68bf9643bc4f36954c1e80e38f39864528d` | `89aab3e8fc7dced10685e5b7cc32972738d89a6d` |
| `gb-agb` | Later AGB, running in GB mode | `fa5287e24b0fa533b3b5ef2b28a81245346c1a0f` | `27deaba0b17127731b36090e7233f708257bf322` |

The public [GB-CTR] and [GBDev hash catalogue] agree on the monochrome hashes.
The GBDev catalogue supplies the colour hashes. AGB0 and CGB-E are separately
catalogued vendor images outside these eight identities. The boot ROM revision
and the silicon revision are separate attributes.

The five monochrome roles use 256-byte images. For the colour roles, the decoded
image has 2,048 mapped bytes. The table identifies the conventional 2,304-byte
dump format with an unused 256-byte hole. Hash the entire file before mapping
only the two visible ranges. A packed 2,048-byte representation would need
its own recognized digest. It must never be hashed as though it were the
conventional image.

Every open image must have its own SHA-1, distinct from all official images
and the other open roles. Publish the digest of the final reproducible RGBDS
image when that role ships. The build's SHA-256 manifest is a separate
reproducibility check, following [open TMSS]. Vendor images remain user
supplied and reference material stays on the research side. Identify any
ROM or capture used as evidence by SHA-1.

## Official boot sequence

The cut is the end of the instruction at `$00FE` that writes `$FF50`, with
PC already `$0100` and before any cartridge opcode fetch. Count elapsed
normal-speed SM83 T-cycles from the first instruction at `$0000`. One M-cycle
is four T-cycles. A full LCD frame is 70,224 dots; report VBlank edges as well
as elapsed T-cycles. SGB wall time is host-clock dependent. Failed checks
have no successful cut. Timing entries describe the evidence available in
Stage 1, with the remaining cycle-level measurements tracked below.

| Role | Observable order and failure path | Timing and sound |
| --- | --- | --- |
| DMG0 | Clears VRAM and sets up APU and BGP. Checks all 48 cartridge logo bytes, then header checksum, before unpacking or showing the logo. Failure stays in boot and alternates the blank display between black and white. Success draws and scrolls the cartridge logo without the registered-mark tile. | 100 scroll steps then 32 stationary steps. The LY polling is revision-specific. CH1 triggers on scroll steps 98 and 100. |
| DMG | Clears VRAM, expands the cartridge logo for a 2× display and adds the registered-mark tile. Scrolls from SCY 100 to 0, holds the splash, then rereads and compares all 48 logo bytes before the header checksum. Either failure freezes the splash in a software loop with the overlay still mapped. | 100 scroll steps then 32 stationary steps. The main scroll usually takes alternating two and three frames per pixel because the LY polling sometimes consumes the remainder of an already observed line. About 330 LCD frame intervals across the splash. CH1 triggers on steps 98 and 100. |
| MGB | DMG sequence and checks. The last write differs and leaves A at `$FF`. | DMG timing and chime. |
| SGB | Clears VRAM, stages the complete header in WRAM, expands the logo and puts it in a static map. Sends six JOYP packets to the SNES host before handover. The GB firmware does no logo or header validation. The SNES BIOS can reject either check and repeatedly reset the GB CPU. | Six waits of four observed VBlanks after the packets. One bits transmit one M-cycle faster than zero bits. Exact cut depends on the header including global checksum. GB-side boot is silent: the CH1 period is set without a trigger. The SNES-side presentation is separate. |
| SGB2 | SGB sequence and host validation. The final write leaves A at `$FF`. | Same GB-side timing in CPU cycles for the same starting phase and header. |
| CGB0 | Colour sequence below. Leaves wave RAM at reset contents and leaves extra scratch stores in WRAM bank 2. | 68 iterations of two VBlank waits, then 38 fade steps and two more VBlank waits for graphics cleanup and mode selection. The two CH1 notes are triggered during the colour sweep. |
| CGB | Colour sequence below. Initializes wave RAM with alternating `$00` and `$FF`, starting at `$FF30` with `$00`. | Same nominal counts as CGB0. Setup and the cut phase differ by revision. |
| AGB | CGB sequence and wave initialization. Uses the same captured logo for both rendering paths and the first-half comparison. Increments the final B for model detection. | Same nominal waits and two-note trigger sequence as CGB. Use the AGB board's audio and clock profile for output. |

**Colour sequence.** The firmware clears both VRAM banks, WRAM bank 2 and
OAM, prepares CH1, expands the cartridge logo into bank 0, and buffers the
48 cartridge bytes at `$FF80–$FFAF`. Bank 1 holds the animated big wordmark
and the small unscaled cartridge logo. CGB0 and CGB reread the cartridge
for the small logo. On the scoped AGB revision that read comes from HRAM.
It builds the tile/attribute maps and selects compatibility colours for
monochrome titles. It reveals the small logo, cycles the large wordmark's
colours and plays the chime. Once the animation ends, it compares only the
first 24 buffered bytes (cartridge `$0104–$011B`), then checks the header
checksum. A mismatch in either checked range ends progress before fade or
handover. The second 24 bytes still affect the picture. On success it fades
BG palettes to white, clears the animation map/tiles by GDMA, waits for VBlank
and performs mode selection. It writes the raw `$0143` value to KEY0 for a
colour-capable cartridge. For a DMG cartridge it writes KEY0=`$04`, then
OPRI=`$01`, then installs BG0/OBJ0/OBJ1 and optionally the DMG-style
logo tilemap. Colour-only boot leaves OPRI at its reset priority. WRAM and
VRAM bank selection returns to the ordinary cartridge mapping before
`$FF50`.

**Chime.** DMG0/DMG/MGB and the colour family use CH1 at 50% duty with period
codes `$783` then `$7C1` (about 1.05 and 2.08 kHz at the nominal handheld
clock). The digital setup is NR12=`$F3`, NR50=`$77`, NR51=`$F3`, with CH1
audible on both outputs. The envelope decays between triggers. Match the
writes and native audio rather than imposing a host waveform.

**Header reads.** DMG0/DMG/MGB and the colour roles validate
`($19 + sum($0134..$014C) + [$014D]) mod 256 = 0` after their respective
logo checks. The DMG family reads `$0143`, `$0144–$0145`, `$0146` and
`$014B` as checksum inputs. The colour profiles additionally use `$0143`
for mode and palette polling, and `$014B` and optionally `$0144–$0145`
for automatic colourisation. `$0146` has no independent colour-boot branch.
SGB/SGB2 stage `$0104–$014F`, including `$0146` and both global checksum
bytes. P1 sends IDs `$F1,$F3,$F5,$F7,$F9,$FB` in order, followed in each
packet by the sum of its fourteen payload bytes modulo 256 and the payload.
The last eight payload bytes are padding. The SGB flag is for the host.
[Pan Docs power-up], [observed DMG scroll], and the independent annotations
[DMG], [SGB] and [colour boot] are single-source circuit/ROM observations
where no silicon capture is supplied. Pan Docs and the annotations agree on
the validation order.

## Handover reference for R-SYS

All successful cases have PC=`$0100`, SP=`$FFFE`, IME and pending EI clear,
overlay disabled, and IE=`$00`. Flags use the SM83 packed byte with the low
nibble zero. `s` is the gated 8-bit title sum described below. The AGB
compatibility flags are those of incrementing `s`: Z if the result is zero,
H if the low nibble wrapped, N=C=0. `h` is `$991A` for `s=$43` or `$58`,
otherwise `$007C`. The timing fingerprint values below use `whichboot.gb`'s
hexadecimal notation, DIV byte followed by the fractional M-cycle phase
(`00–3F`). Colour fingerprints here describe that probe's native-colour
cartridge and input, not a universal boot phase.

| Boot path | AF | BC | DE | HL | FF50 write | Published timing fingerprint |
| --- | --- | --- | --- | --- | --- | --- |
| DMG0 | `0100` | `FF13` | `00C1` | `8403` | `01` | LY `91`, DIV `18.0D` |
| DMG | `0180` if checksum byte is zero, else `01B0` | `0013` | `00D8` | `014D` | `01` | LY `00`, DIV `AB.34` |
| MGB | `FF80` if checksum byte is zero, else `FFB0` | `0013` | `00D8` | `014D` | `FF` | Same as DMG |
| SGB | `0100` | `0014` | `0000` | `C060` | `01` | Probe reports LY `00`, DIV `D8.12–D8.19` across SGB profiles and headers |
| SGB2 | `FF00` | `0014` | `0000` | `C060` | `FF` | Same reported probe range |
| CGB0, native | `1180` | `0000` | `FF56` | `000D` | `11` | LY `90`, DIV `20.2B` |
| CGB, native | `1180` | `0000` | `FF56` | `000D` | `11` | LY `90`, DIV `1E.28` |
| AGB, native | `1100` | `0100` | `FF56` | `000D` | `11` | LY `90`, DIV `1E.29` |
| CGB0 / CGB, DMG compatibility | `1180` | `s:00` | `0008` | `h` | `11` | Header- and input-dependent |
| AGB, DMG compatibility | `11` : increment flags | `(s+1):00` | `0008` | `h` | `11` | Header- and input-dependent |

CPU values use [Pan Docs power-up] and the decoded instruction effects
(single-source where only one trace is documented). [Whichboot] supplies
hardware timing fingerprints and independently confirms the principal
register pairs. Its AGB AF line reports `1180`; the final zeroing of A and
increment of B yield `1100` in native mode, consistent with Pan Docs and
SameBoy's native AGB boot. Carry this conflict into the acceptance trace
([U-2048]).

| Subsystem | Readback and internal state at the cut |
| --- | --- |
| Mapping | `$FF50=$FF` readback with bit 0 latched high. Both split ranges, including `$0200–$08FF`, now read from cartridge. `$0100–$01FF` remains cartridge-visible throughout. |
| Timer / serial / IRQ | TIMA=TMA=SB=`$00`, TAC=`$F8`, IF=`$E1`, IE=`$00`. SC is `$7E` on monochrome. Pan Docs reports `$7F` for native colour and the Mooneye compatibility fixture reads `$7E`. JOYP commonly reads `$CF`, with `$C7` also observed on SGB/colour. Compare raw select bits and supplied input as well. DIV comparison includes the hidden low bits. |
| PPU | LCDC=`$91`, SCX=SCY=LYC=WX=WY=`$00`, BGP=`$FC`. DMG0 LY/STAT=`$91/$81`, DMG/MGB `$00/$85`. SGB and colour LY/STAT are phase-dependent. OBP0/OBP1 are untouched. DMA reads `$FF` on monochrome, `$00` on colour. No transfer remains active. |
| Colour I/O | Native mode is normal speed (KEY1 `$7E`), VBK `$FE`, SVBK `$F8` with bank 1 effective, HDMA1–5 `$FF`, RP `$3E` where present. In DMG mode CGB-only data ports such as BGPD/OBPD read `$FF`. SameBoy leaves the palette index ports observable, with bit 6 high. Compare KEY0 and OPRI write order and internal mode/priority, plus palette index latches and contents. In native mode all BG colours are white and the low byte of OBJ0 colour 0 is zero. Other OBJ entries are reset-dependent. |
| APU | NR10/11/12/13/14 read `80 BF F3 FF BF`. NR21/22/23/24 read `3F 00 FF BF`. NR30/31/32/33/34 read `7F FF 9F FF BF`. NR41/42/43/44 read `FF 00 00 BF`. NR50/51=`77/F3`. NR52=`F0` on SGB/SGB2 and `F1` elsewhere. Compare wave RAM, channel 1 period, envelope and phase, frame sequencer position and other channel enables separately from masked readback ([U-2049]). |
| RAM and VRAM | Monochrome retains the expanded logo at `$8010–$819F`, the mark tile where applicable, and the two-row monochrome map. SGB also retains its packet workspace at `$C000–$C05F`. Colour retains the expanded bank-0 tiles and buffered logo in HRAM, clears animation tiles and map/attributes, and may restore the DMG map for `s=$43/$58`. Colour OAM is cleared. Compare only firmware-written spans against the same starting memory. Reset-owned RAM and unwritten palette entries remain seed-dependent. |

I/O masks and documented values come from [Pan Docs power-up] and
[GB-CTR]. Palette reset observations come from [Pan Docs palettes]. On colour
hardware `$FF4C` is locked by `$FF50`. The live post-boot effects of unusual SYS/PGB and OPRI writes belong to R-SYS.
Absolute clocks, full raster and APU phases and complete touched-byte
coverage are open where no calibrated cut trace exists ([U-2046], [U-2047],
[U-2048] and [U-2049]).

For phase qualification use the same Mooneye witnesses as R-SYS. For
DMG0, DMG/MGB, and the fixed SGB header, the first DIV rollover occurs
in the data-read M-cycle of a three-M-cycle LDH after 45, 6, or 33
entry NOPs respectively. On the alternate SGB fixture use 37 NOPs.
The CGB0, CGB and AGB/AGS compatibility witnesses use 24, 27 and 26 NOPs
respectively and must be compared with their own fixture, separately from
the native-colour fingerprints above. These checks constrain phase to one
M-cycle. Compare the full counter at the same board cut in differential
runs. [Mooneye tests].

## DMG colourisation on CGB hardware

This selection applies when bit 7 of `$0143` is clear. Automatic selection
requires old licensee `$014B=$01` or `$014B=$33` with new licensee ASCII
`"01"` at `$0144–$0145`. For an eligible cart, sum all sixteen bytes from
`$0134` through `$0143` modulo 256 to get `s`. For an ineligible cart,
`s=0` and the default configuration applies. If a sum is ambiguous, match
the fourth title byte at `$0137` literally, including ASCII space and hyphen.
An absent checksum or unmatched fourth byte selects ID `00`, keeping the
computed `s` for the CPU handover. The logo tilemap exception is keyed on the
gated sum `$43` or `$58` even with a manual override.

The **ID** below is the official selector slot, in hex. The **configuration**
is the published triplet ID and reassignment flags (`entry/flags`, both hex).
The data is expressed as observable palette RAM, in BG0 / OBJ0 / OBJ1 order.
Each cell lists four RGB555 values in colour-index order. Bits 0–4 are red,
5–9 green, and 10–14 blue. OBJ colour 0 is stored even though sprite
rendering treats it as transparent. BGP and OBP0/1 choose indices within
these installed palettes.

Provenance is the independent [colour boot] analysis of the official
image and [File Formats], which compared the original ROM running on the
SameBoy and mGBA cores, and republished the observational [TCRF] tables.
The selector and collision facts follow the published bytes interpreted as
header predicates. Palette RAM values are resolved into their visible
destinations, including groups that cross an underlying colour-table
boundary. The tables below contain the hardware facts in a layout independent
of a firmware's internal data representation. Scope is CGB0, CGB and the
listed AGB; the cited exhaustive automatic-colour comparison was run on CGB.
Colour output correction for AGB LCD is a board presentation concern.

### Automatic selector

| ID | Checksum, unambiguous | Configuration |
| --- | --- | --- |
| `00` | `00` | `1C/3` |
| `37` | `01` | `0F/5` |
| `30` | `0C` | `12/0` |
| `23` | `10` | `0F/5` |
| `16` | `14` | `10/1` |
| `1D` | `15` | `07/0` |
| `02` | `16` | `12/0` |
| `22` | `17` | `0E/5` |
| `13` | `19` | `06/3` |
| `10` | `1D` | `08/3` |
| `31` | `29` | `0F/5` |
| `1B` | `34` | `04/3` |
| `14` | `35` | `12/0` |
| `03` | `36` | `03/5` |
| `24` | `39` | `0F/3` |
| `07` | `3C` | `0B/2` |
| `0A` | `3D` | `05/3` |
| `0E` | `3E` | `06/4` |
| `3F` | `3F` | `1C/3` |
| `2A` | `43` | `0F/3` |
| `28` | `49` | `08/5` |
| `20` | `4B` | `0E/3` |
| `29` | `4E` | `0B/5` |
| `36` | `52` | `0F/5` |
| `0C` | `58` | `16/0` |
| `11` | `59` | `00/5` |
| `0B` | `5C` | `08/5` |
| `3C` | `5D` | `0F/5` |
| `3E` | `67` | `12/0` |
| `2B` | `68` | `0F/5` |
| `12` | `69` | `07/4` |
| `40` | `6B` | `0C/5` |
| `3D` | `6D` | `0F/5` |
| `1C` | `6F` | `1B/0` |
| `0F` | `70` | `11/5` |
| `39` | `71` | `06/0` |
| `18` | `75` | `12/0` |
| `34` | `86` | `01/5` |
| `01` | `88` | `08/0` |
| `2D` | `8B` | `0E/5` |
| `08` | `8C` | `00/1` |
| `21` | `90` | `0E/3` |
| `09` | `92` | `12/0` |
| `19` | `95` | `05/4` |
| `1F` | `97` | `0F/3` |
| `1A` | `99` | `12/0` |
| `35` | `9A` | `0E/3` |
| `3A` | `9C` | `0C/2` |
| `38` | `9D` | `0D/5` |
| `27` | `A2` | `12/5` |
| `15` | `A8` | `01/5` |
| `17` | `AA` | `1C/1` |
| `33` | `B7` | `12/0` |
| `3B` | `BD` | `0E/3` |
| `0D` | `C9` | `09/5` |
| `2F` | `CE` | `02/5` |
| `04` | `D1` | `02/5` |
| `05` | `DB` | `07/0` |
| `2C` | `E0` | `06/4` |
| `32` | `E8` | `13/0` |
| `2E` | `F0` | `02/5` |
| `06` | `F2` | `07/4` |
| `26` | `F6` | `0F/5` |
| `25` | `F7` | `12/5` |
| `1E` | `FF` | `06/0` |

### Fourth-byte collision table

Each cell gives the exact fourth byte, selector ID and configuration. An
empty cell has no match. `SP` is the ASCII space byte `$20`.

| Checksum | First match candidate | Second match candidate | Third match candidate |
| --- | --- | --- | --- |
| `0D` | `R` → `4D` → `07/4` | `E` → `5B` → `0C/3` |  |
| `18` | `K` → `49` → `0C/5` | `I` → `57` → `1C/3` |  |
| `27` | `B` → `47` → `08/5` | `N` → `55` → `0E/5` |  |
| `28` | `F` → `43` → `0E/3` | `A` → `51` → `13/0` |  |
| `46` | `E` → `42` → `0A/3` | `R` → `50` → `14/5` |  |
| `61` | `E` → `48` → `0B/1` | `A` → `56` → `0E/5` |  |
| `66` | `E` → `4A` → `04/3` | `L` → `58` → `1C/3` |  |
| `6A` | `K` → `4B` → `0C/5` | `I` → `59` → `05/3` |  |
| `A5` | `A` → `44` → `13/0` | `R` → `52` → `12/3` |  |
| `B3` | `B` → `41` → `08/5` | `U` → `4F` → `00/3` | `R` → `5D` → `05/4` |
| `BF` | `SP` → `4C` → `0D/3` | `C` → `5A` → `02/5` |  |
| `C6` | `A` → `45` → `00/5` | `SP` → `53` → `1C/3` |  |
| `D3` | `R` → `46` → `0D/1` | `I` → `54` → `15/5` |  |
| `F4` | `-` → `4E` → `1C/5` | `SP` → `5C` → `04/3` |  |

### Manual selection

Hold the exact combination during the logo animation, through a joypad
poll. The official poll runs once per two VBlank waits, during the
monochrome branch of the animation. A new valid selection or direction
change latches the last matching choice and reloads a 30-iteration holdoff
(two VBlank waits per iteration). This can keep the final animation step
active while the counter runs down. Releasing buttons keeps the palette.
A and B together, multiple directions, or any extra pressed button do not
match an official combination. Preview values give the two colours shown
during selection. [Colour boot] and [TCRF].

| Held | Configuration | Preview | BG0 | OBJ0 | OBJ1 |
| --- | --- | --- | --- | --- | --- |
| Up | `12/0` | `531E 00D0` | `7FFF 32BF 00D0 0000` | `7FFF 32BF 00D0 0000` | `7FFF 32BF 00D0 0000` |
| Up + A | `10/5` | `421F 001C` | `7FFF 421F 1CF2 0000` | `7FFF 1BEF 0200 0000` | `7FFF 7E8C 7C00 0000` |
| Up + B | `19/3` | `2A14 194D` | `639F 4279 15B0 04CB` | `7FFF 32BF 00D0 0000` | `7FFF 32BF 00D0 0000` |
| Left | `18/5` | `7E8C 7C00` | `7FFF 7E8C 7C00 0000` | `7FFF 421F 1CF2 0000` | `7FFF 1BEF 0200 0000` |
| Left + A | `0D/5` | `6E31 454A` | `7FFF 6E31 454A 0000` | `7FFF 421F 1CF2 0000` | `7FFF 32BF 00D0 0000` |
| Left + B | `16/0` | `4A52 0000` | `7FFF 5294 294A 0000` | `7FFF 5294 294A 0000` | `7FFF 5294 294A 0000` |
| Down | `17/0` | `53FF 7C1F` | `53FF 4A5F 7E52 0000` | `53FF 4A5F 7E52 0000` | `53FF 4A5F 7E52 0000` |
| Down + A | `07/0` | `03FF 001F` | `7FFF 03FF 001F 0000` | `7FFF 03FF 001F 0000` | `7FFF 03FF 001F 0000` |
| Down + B | `1A/5` | `1FFF 00A7` | `7FFF 03FF 012F 0000` | `7FFF 7E8C 7C00 0000` | `7FFF 1BEF 0200 0000` |
| Right | `05/0` | `1BEF 001F` | `7FFF 03EA 011F 0000` | `7FFF 03EA 011F 0000` | `7FFF 03EA 011F 0000` |
| Right + A | `1C/3` | `1BEF 7C00` | `7FFF 1BEF 6180 0000` | `7FFF 421F 1CF2 0000` | `7FFF 421F 1CF2 0000` |
| Right + B | `13/0` | `0000 03FF` | `0000 4200 037F 7FFF` | `0000 4200 037F 7FFF` | `0000 4200 037F 7FFF` |

### RGB555 by configuration

Join an automatic selector ID through its configuration above. The
following includes the manual-only configurations too.

| Configuration | BG0 | OBJ0 | OBJ1 |
| --- | --- | --- | --- |
| `00/1` | `7FFF 42B5 3DC8 0000` | `7FFF 01DF 0112 0000` | `7FFF 42B5 3DC8 0000` |
| `00/3` | `7FFF 42B5 3DC8 0000` | `7FFF 01DF 0112 0000` | `7FFF 01DF 0112 0000` |
| `00/5` | `7FFF 42B5 3DC8 0000` | `7FFF 01DF 0112 0000` | `7FFF 7EEB 001F 7C00` |
| `01/5` | `4FFF 7ED2 3A4C 1CE0` | `231F 035F 00F2 0009` | `7FFF 421F 1CF2 0000` |
| `02/5` | `03ED 7FFF 255F 0000` | `7FFF 7FFF 7E8C 7C00` | `7FFF 32BF 00D0 0000` |
| `03/5` | `036A 021F 03FF 7FFF` | `7FFF 7FFF 7E8C 7C00` | `7FFF 421F 1CF2 0000` |
| `04/3` | `7FFF 03EF 01D6 0000` | `7FFF 421F 1CF2 0000` | `7FFF 421F 1CF2 0000` |
| `05/0` | `7FFF 03EA 011F 0000` | `7FFF 03EA 011F 0000` | `7FFF 03EA 011F 0000` |
| `05/3` | `7FFF 03EA 011F 0000` | `7FFF 421F 1CF2 0000` | `7FFF 421F 1CF2 0000` |
| `05/4` | `7FFF 03EA 011F 0000` | `7FFF 03EA 011F 0000` | `7FFF 7EEB 001F 7C00` |
| `06/0` | `7FFF 027F 001F 0000` | `7FFF 027F 001F 0000` | `7FFF 027F 001F 0000` |
| `06/3` | `7FFF 027F 001F 0000` | `7FFF 421F 1CF2 0000` | `7FFF 421F 1CF2 0000` |
| `06/4` | `7FFF 027F 001F 0000` | `7FFF 027F 001F 0000` | `7FFF 7EEB 001F 7C00` |
| `07/0` | `7FFF 03FF 001F 0000` | `7FFF 03FF 001F 0000` | `7FFF 03FF 001F 0000` |
| `07/4` | `7FFF 03FF 001F 0000` | `7FFF 03FF 001F 0000` | `7FFF 7EEB 001F 7C00` |
| `08/0` | `7E74 03FF 0180 0000` | `7E74 03FF 0180 0000` | `7E74 03FF 0180 0000` |
| `08/3` | `7E74 03FF 0180 0000` | `299F 001A 000C 0000` | `299F 001A 000C 0000` |
| `08/5` | `7E74 03FF 0180 0000` | `299F 001A 000C 0000` | `7C00 7FFF 3FFF 7E00` |
| `09/5` | `67FF 77AC 1A13 2D6B` | `7FFF 01DF 0112 0000` | `7FFF 7E8C 7C00 0000` |
| `0A/3` | `7ED6 4BFF 2175 0000` | `0000 7FFF 421F 1CF2` | `0000 7FFF 421F 1CF2` |
| `0B/1` | `7FFF 7E8C 7C00 0000` | `7FFF 421F 1CF2 0000` | `7FFF 7E8C 7C00 0000` |
| `0B/2` | `7FFF 7E8C 7C00 0000` | `7FFF 7E8C 7C00 0000` | `7FFF 421F 1CF2 0000` |
| `0B/5` | `7FFF 7E8C 7C00 0000` | `7FFF 421F 1CF2 0000` | `7FFF 3FFF 7E00 001F` |
| `0C/2` | `7FFF 6E31 454A 0000` | `7FFF 6E31 454A 0000` | `231F 035F 00F2 0009` |
| `0C/3` | `7FFF 6E31 454A 0000` | `231F 035F 00F2 0009` | `231F 035F 00F2 0009` |
| `0C/5` | `7FFF 6E31 454A 0000` | `231F 035F 00F2 0009` | `7FFF 7EEB 001F 7C00` |
| `0D/1` | `7FFF 6E31 454A 0000` | `7FFF 421F 1CF2 0000` | `7FFF 6E31 454A 0000` |
| `0D/3` | `7FFF 6E31 454A 0000` | `7FFF 421F 1CF2 0000` | `7FFF 421F 1CF2 0000` |
| `0D/5` | `7FFF 6E31 454A 0000` | `7FFF 421F 1CF2 0000` | `7FFF 32BF 00D0 0000` |
| `0E/3` | `7FFF 1BEF 0200 0000` | `7FFF 421F 1CF2 0000` | `7FFF 421F 1CF2 0000` |
| `0E/5` | `7FFF 1BEF 0200 0000` | `7FFF 421F 1CF2 0000` | `7FFF 7E8C 7C00 0000` |
| `0F/3` | `7FFF 32BF 00D0 0000` | `7FFF 7E8C 7C00 0000` | `7FFF 7E8C 7C00 0000` |
| `0F/5` | `7FFF 32BF 00D0 0000` | `7FFF 7E8C 7C00 0000` | `7FFF 1BEF 0200 0000` |
| `10/1` | `7FFF 421F 1CF2 0000` | `7FFF 1BEF 0200 0000` | `7FFF 421F 1CF2 0000` |
| `10/5` | `7FFF 421F 1CF2 0000` | `7FFF 1BEF 0200 0000` | `7FFF 7E8C 7C00 0000` |
| `11/5` | `7FFF 421F 1CF2 0000` | `7FFF 03E0 0206 0120` | `7FFF 7E8C 7C00 0000` |
| `12/0` | `7FFF 32BF 00D0 0000` | `7FFF 32BF 00D0 0000` | `7FFF 32BF 00D0 0000` |
| `12/3` | `7FFF 32BF 00D0 0000` | `7FFF 1BEF 0200 0000` | `7FFF 1BEF 0200 0000` |
| `12/5` | `7FFF 32BF 00D0 0000` | `7FFF 1BEF 0200 0000` | `7FFF 7E8C 7C00 0000` |
| `13/0` | `0000 4200 037F 7FFF` | `0000 4200 037F 7FFF` | `0000 4200 037F 7FFF` |
| `14/5` | `7FFF 7E8C 7C00 0000` | `03FF 001F 000C 0000` | `7FFF 1BEF 0200 0000` |
| `15/5` | `7FFF 42B5 3DC8 0000` | `7FFF 32BF 00D0 0000` | `7FFF 7E8C 7C00 0000` |
| `16/0` | `7FFF 5294 294A 0000` | `7FFF 5294 294A 0000` | `7FFF 5294 294A 0000` |
| `17/0` | `53FF 4A5F 7E52 0000` | `53FF 4A5F 7E52 0000` | `53FF 4A5F 7E52 0000` |
| `18/5` | `7FFF 7E8C 7C00 0000` | `7FFF 421F 1CF2 0000` | `7FFF 1BEF 0200 0000` |
| `19/3` | `639F 4279 15B0 04CB` | `7FFF 32BF 00D0 0000` | `7FFF 32BF 00D0 0000` |
| `1A/5` | `7FFF 03FF 012F 0000` | `7FFF 7E8C 7C00 0000` | `7FFF 1BEF 0200 0000` |
| `1B/0` | `7FFF 033F 0193 0000` | `7FFF 033F 0193 0000` | `7FFF 033F 0193 0000` |
| `1C/1` | `7FFF 1BEF 6180 0000` | `7FFF 421F 1CF2 0000` | `7FFF 1BEF 6180 0000` |
| `1C/3` | `7FFF 1BEF 6180 0000` | `7FFF 421F 1CF2 0000` | `7FFF 421F 1CF2 0000` |
| `1C/5` | `7FFF 1BEF 6180 0000` | `7FFF 421F 1CF2 0000` | `7FFF 7E8C 7C00 0000` |

## Open firmware contract

Use the same reset overlay and final `$FF50` bus write as the corresponding
official role. The cartridge enters through the first fetch at `$0100`.
Use bytes read at runtime from cartridge `$0104–$0133` as the sole source
of the Nintendo wordmark's pixels. Expand each nibble left-to-right into
four source pixels, then double both axes when preparing the family-standard
8×8 tiles. Two successive cartridge bytes make one source 4×4 tile. Place
the resulting 24 tiles in two rows of twelve. Where an unscaled colour
version is displayed, use those same captured cartridge bytes. Any extra
art, including an optional colour-splash wordmark, is project-original.
DMG0 omits the mark tile. If another profile needs the mark tile location
for compatibility, use a project-drawn glyph.

The open policy accepts a readable cartridge's logo and header regardless
of either checksum or logo content. Never embed a vendor logo, canonical
logo comparison data, or vendor artwork. A malformed logo or checksum takes the same entry path as a valid header.
No strict-check policy ships under these identities. The header checksum
byte still determines DMG/MGB carry and half carry at entry, even for an
invalid header. Use the same CGB flag and gated title sum for malformed
headers as for ordinary inputs. Open SGB roles, when implemented, must
send the real header to the SGB host. The SNES BIOS still decides whether the host accepts or resets the cartridge.

For successful headers the handover table is the target per role.
Preserve CPU flags and register pairs, memory/overlay mapping, the FF50
write value, IRQ state, divider and raster phase, APU state, touched
memory, KEY0/OPRI order and mode, and CGB compatibility palettes. Implement
time through deterministic CPU/board events, including input sampling.
In particular a visually faster sequence is compatible with the target
only if it waits sufficiently to match the cut, or it is recorded as a
measured difference. Unknown reset-owned bytes use R-SYS deterministic
power-on policy. No synthetic snapshot is injected into the official path.

| Difference | Contract and measurement when the firmware lands |
| --- | --- |
| Malformed logo or header checksum | The open firmware reaches the normal cut with output derived from that cartridge; the recorded official result can be a lock-up. Measure the first diverging event and the open cut. SGB acceptance checks the GB cut and host decision separately. |
| Original artwork | Compare splash fields separately from the retained header-derived tile footprint, and report any mark-tile or colour-splash differences in the build's manifest documentation. |
| Animation or chime | No shorter timing or alternate chime is assumed by this specification. Any chosen departure requires measured frame/event and native stereo audio deltas, with elapsed cycles and phase at handover recorded separately. |
| Unresolved internal state | A handover row without calibrated silicon evidence is a differential target against the user-supplied official image on the pinned SameBoy core. Document the first differing event and the affected fields. |

Acceptance for [#793] and [#804] records, per role and case, the cartridge
and firmware SHA-1, board and initial memory seed, deterministic joypad
schedule, reset and cut timestamp, total T-cycles, VBlank edges and
`$FF50`/KEY0/OPRI bus events. At the cut capture CPU registers and IME,
I/O readback, the full internal DIV counter, PPU line/dot/mode, native
APU state (including the sequencer and channel phase), palette RAM and
bank selectors. Compare firmware-written memory region hashes and
frame/audio digests without publishing memory or ROM contents. Include
a successful header, independently malformed logo and checksum, both
malformed together, and zero/nonzero DMG header checksum cases.
The colour matrix also covers first-half and second-half logo changes,
native/dual-mode flags, gated-out and unlisted carts, each selector and
collision slot, the `$43`/`$58` map cases, all twelve overrides and a late
palette change. Check that release retains the last valid choice.
Keep the official and open results for identical inputs paired. The
implementation issues will fill in the measured deltas as part of acceptance.

Under [ADR-0005], the gate records firmware identity at cold boot.
Open firmware remains ineligible for Hardcore, Ranked and Verify claims until
the gate qualifies the specific firmware hash and policy. Fast boot is a
separate machine-altering path and is refused for claims. A failure to qualify
any firmware must not silently switch boot identity during a claim.

## Open DMG and MGB firmware (#793)

The project-authored monochrome open boot ROMs live in this directory:

- `dmg.asm` (`gb-dmg`, `BOOT_A = $01`) and `mgb.asm` (`gb-mgb`, `BOOT_A = $FF`),
  both including the shared clean-room body `mono.inc`.
- `build.sh` assembles deterministic 256-byte images with pinned RGBDS 1.0.4
  (`TOP_RGBDS` or `~/.local/opt/top-rgbds-1.0.4`, falling back to `PATH`).
- `sha1` and `sha256` record the reproducible image manifests. Generated `.bin`
  files are never committed, matching [open TMSS].

### Rebuilding

```sh
firmware/gb-boot/build.sh dmg /path/to/dmg.bin
firmware/gb-boot/build.sh mgb /path/to/mgb.bin
# Or assemble both images into one directory:
firmware/gb-boot/build.sh all /path/to/out-dir
```

Hosts without RGBDS can supply pre-built images via `TOP_OPEN_GB_DMG_BUILD`
and `TOP_OPEN_GB_MGB_BUILD`, verified against [sha256](sha256) and [sha1](sha1).

### Manifest and identity

Both images are 256 bytes, differ solely in the final `A` immediate (`$01` vs
`$FF`), carry zero Nintendo logo or vendor bytes, and stay **ineligible for
ADR-0005 claims** until separately qualified by the gate:

| Role | Size | SHA-1 | SHA-256 | Claim status |
| --- | --- | --- | --- | --- |
| `gb-dmg` | 256 B | `a2e1be3adea245c9164ddc60faf26fa3f8f8a97b` | `714a84ad03bcd47aad0a2c392e7697df09ad9e7c8f752694697744b1cc6f59d3` | Open (ineligible) |
| `gb-mgb` | 256 B | `df981097b8dcbb3ded4aaedeefd99ddbbb1e5010` | `ef458889365b1fd540debef0c1d7e49c87df9a4663c5cc96e268e46c10f2426d` | Open (ineligible) |

### Handover state and remaining intentional differences

Both `gb-dmg` and `gb-mgb` clear VRAM (`$8000–$9FFF`) while the LCD is off,
expand cartridge `$0104–$0133` live in a constant-time loop into 24 doubled
2bpp tiles at `$8010–$818F`, install a project-original open-boot mark glyph
at tile `$19` (`$8190–$819F`), populate the centered two-row tilemap
(`$9904–$9910`, `$9924–$992F`), initialize APU registers (`$FF26=$80`,
`$FF11=$80`, `$FF24=$77`, `$FF25=$F3`, `$FF12=$F3`), scroll `SCY` from `$60`
to `$00` over 16 VBlanks while triggering the two-note CH1 chime (`$783` on
step 15, `$7C1` on step 16), hold 4 VBlanks, synchronize into line 153 (`LY=0`,
`STAT=$85`, `IF=$E1`), derive `F` (`$80` when `[$014D]==0`, else `$B0`) in
constant time without locking up, load `BC=$0013`, `DE=$00D8`, `HL=$014D`,
and execute `ldh [$ff50], a` at `$00FE–$00FF` to hand off at `PC=$0100`.

| Aspect | Official DMG / MGB target | Open `gb-dmg` / `gb-mgb` (`#793`) | Status |
| --- | --- | --- | --- |
| CPU registers & flags (`AF`, `BC`, `DE`, `HL`, `SP`, `PC`, `IME`) | `A=$01/$FF`, `F=$80` (`[$014D]==0`) or `$B0`, `BC=$0013`, `DE=$00D8`, `HL=$014D`, `SP=$FFFE`, `PC=$0100`, `IME=0` | Exact match on all valid and malformed headers | Matched |
| Overlay & `$FF50` unmap | `$FF50` written `$01`/`$FF` at `$00FE`, reads `$FF`, one-way unmap to `$0100` | Exact match | Matched |
| PPU, IRQ, Timer/Serial/Joypad I/O | `LCDC=$91`, `STAT=$85`, `SCY=SCX=LY=LYC=WY=WX=$00`, `BGP=$FC`, `OBP0/1/DMA=$FF`, `IF=$E1`, `IE=$00`, `TIMA=TMA=SB=$00`, `TAC=$F8`, `SC=$7E`, `P1=$CF` | Exact match (handover lands on line 153 inside the `LY=0`, `STAT=$85` window) | Matched |
| APU registers (`$FF10–$FF26`) | `NR10–NR51` per R-SYS table, `NR52=$F1` (CH1 active) | Exact match on `$FF10–$FF25`; `NR52` reads `$F1` with full APU (`#788`) and `$F0` under CORE1's provisional APU latches | Matched (APU1 updates `NR52.0`) |
| VRAM logo tiles & tilemap | `$8010–$818F` expanded from `$0104–$0133`, mark tile `$19` at `$8190–$819F`, centered two-row map at `$9904–$9910` and `$9924–$992F` | Header logo tiles & map layout match; tile `$19` is an original TopEmu hollow-circle mark glyph rather than `®` | Intentional (original artwork) |
| Malformed logo or `$014D` checksum | Official DMG/MGB freeze inside boot with overlay mapped | No comparison or lock-up; identical constant-time boot to `$0100` with live-decoded header pixels and `F` derived from `[$014D]` | Intentional (R-BOOT contract) |
| Animation, chime cadence & elapsed time | 100 scroll steps + 32 hold steps (~330 frames, ~23.2 M T-cycles), CH1 on steps 98 & 100 | 16 scroll steps (6 px/frame from `SCY=$60` to `$00`) + 4 hold frames (20 VBlanks, `1,670,472` T-cycles / `417,618` M-cycles on CORE1 provisional PPU), CH1 `$783`/`$7C1` on VBlanks 15 & 16 | Intentional (measured shorter splash) |
| `DIV` counter phase at handover | `AB.34` (`$ABD0`) | `7D.12` (`$7D48` on CORE1 provisional PPU; identical across DMG, MGB, zero/nonzero `$014D`, and malformed logos; final exact dot/DIV re-verified once `#786` PPU1 integrates) | Intentional (shorter elapsed time; U-2046) |

### License

The open boot ROM sources (`dmg.asm`, `mgb.asm`, `mono.inc`, `cgb.asm`,
`agb.asm`, `color.inc`, `color_tables.inc`), mark and wordmark glyphs,
manifests, and `build.sh` are licensed under [MPL-2.0](../../LICENSE).

## Open CGB and AGB firmware (#804)

The project-authored colour open boot ROMs live in this directory:

- `cgb.asm` (`gb-cgb`, `IS_AGB = 0`) and `agb.asm` (`gb-agb`, `IS_AGB = 1`),
  including the shared clean-room body `color.inc` and the DMG colourisation
  fact tables in `color_tables.inc`.
- `build.sh` assembles deterministic 2,304-byte conventional colour images
  (`$0000–$00FF` lower overlay, `$0100–$01FF` zero-filled header hole,
  `$0200–$08FF` upper overlay) with pinned RGBDS 1.0.4.
- `sha1` and `sha256` record the reproducible image manifests. Generated `.bin`
  files are never committed, matching [open TMSS].

### Rebuilding CGB and AGB images

```sh
firmware/gb-boot/build.sh cgb /path/to/cgb.bin
firmware/gb-boot/build.sh agb /path/to/agb.bin
# Or assemble all four open images into one directory:
firmware/gb-boot/build.sh all /path/to/out-dir
```

Hosts without RGBDS can supply pre-built images via `TOP_OPEN_GB_CGB_BUILD`
and `TOP_OPEN_GB_AGB_BUILD`, verified against [sha256](sha256) and [sha1](sha1).

### Colour manifest and identity

Both images are 2,304 bytes, carry zero Nintendo logo or vendor bytes, and stay
**ineligible for ADR-0005 claims** until separately qualified by the gate:

| Role | Size | SHA-1 | SHA-256 | Claim status |
| --- | --- | --- | --- | --- |
| `gb-cgb` | 2,304 B | `89aab3e8fc7dced10685e5b7cc32972738d89a6d` | `815dbc8870978c4f826a982b05e62c8fc1311000cb3641822d64839ef430dac9` | Open (ineligible) |
| `gb-agb` | 2,304 B | `27deaba0b17127731b36090e7233f708257bf322` | `1b9b580f05a0da4e98319253526bf609ae0e322a125e239c600baf797eab6a29` | Open (ineligible) |

### Colour handover state and intentional differences

Both `gb-cgb` and `gb-agb` clear VRAM bank 0, VRAM bank 1, WRAM bank 2, and OAM
while the LCD is off, initialize APU registers and alternating `$00`/`$FF` Wave
RAM (`$FF30–$FF3F`), buffer cartridge `$0104–$0133` into HRAM `$FF80–$FFAF`,
expand the 2× doubled cartridge logo tiles (`$01–$18`) and project-original
hollow-circle mark glyph (`$19`) into VRAM bank 0 (`$8010–$819F`), and render
an unscaled 1× cartridge logo (reread from `$0104–$0133` on `gb-cgb`, read from
HRAM `$FF80–$FFAF` on `gb-agb`) alongside a project-original `TOPEMU` wordmark
in VRAM bank 1. They evaluate `$0143.7`, the licensee-gated 16-byte title sum
`s`, all 94 automatic colourisation selectors (65 unambiguous + 29 fourth-byte
`$0137` collisions), and during DMG-mode animation poll `P1` once per
two-VBlank iteration for the 12 exact manual button combinations (updating BG0
preview colours, extending holdoff by 4 two-VBlank iterations on a new valid
selection, ignoring invalid combinations, and retaining the last choice on
release). After 6 nominal two-VBlank animation iterations with the two-note CH1
chime (`$783` then `$7C1`), they fade all 8 BG palettes smoothly to white
(`$7FFF`) over 4 VBlanks, clear the splash tiles/maps via CGB GDMA from zeroed
WRAM bank 2, restore `VBK = 0`, `SVBK = 0`, and `P1 = $00`, wait for VBlank,
configure `KEY0`/`OPRI`/palettes (plus the DMG logo tilemap for gated sum `$43`
or `$58`), and execute `ldh [$ff50], a` (`A = $11`) at `$00FE–$00FF`.

| Aspect | Official CGB / AGB target | Open `gb-cgb` / `gb-agb` (`#804`) | Status |
| --- | --- | --- | --- |
| Native CPU handover (`[$0143].7 = 1`) | CGB: `AF=$1180`, `BC=$0000`, `DE=$FF56`, `HL=$000D`, `SP=$FFFE`, `PC=$0100`; AGB: `AF=$1100`, `BC=$0100` | Exact match on valid and malformed headers (`LY=$90`, `IF=$E1`, `SC=$7F`) | Matched |
| DMG compat CPU handover (`[$0143].7 = 0`) | CGB: `AF=$1180`, `BC=s:00`; AGB: `AF=11:g`, `BC=(s+1):00`; both `DE=$0008`, `HL=$991A` (`s=$43/$58`) or `$007C`, `SP=$FFFE`, `PC=$0100` | Exact match across all valid, gated-out, unlisted, collision, override, and malformed headers | Matched |
| `KEY0`, `OPRI`, palettes, and `$FF50` order | Native: raw `[$0143]` -> `KEY0`, `OPRI` untouched (`$FE`), BG palettes white (`$7FFF`), OBJ0.0 low byte `$00`; Compat: `KEY0=$04` -> `OPRI=$01` -> BG0/OBJ0/OBJ1 (`BCPS=$C8`, `OCPS=$D0`) -> `$43`/`$58` DMG map; `$FF50=$11` at `$00FE` | Exact match on order, registers, latches, and all 94 automatic + 12 manual + 51 RGB555 configurations | Matched |
| APU & Wave RAM (`$FF10–$FF3F`) | CH1 chime (`$783`/`$7C1`), `NR10–NR52` per R-SYS (`NR52=$F1`), alternating `$00`/`$FF` Wave RAM | Exact match | Matched |
| Memory footprint (VRAM0/1, OAM, WRAM2, HRAM) | VRAM0 retains expanded logo `$8010–$818F` (and DMG map for `$43`/`$58`), VRAM1 cleared via GDMA, OAM cleared, WRAM2 cleared, HRAM retains `$0104–$0133` at `$FF80–$FFAF` | Exact match; mark tile `$19` is the project-original hollow-circle glyph | Matched / intentional artwork |
| Malformed logo or `$014D` checksum | Official CGB/AGB lock up before fade/handover | No logo or header-checksum lock-up; reaches normal handover with live-decoded header pixels and identical `$0143`/title-sum rules | Intentional (R-BOOT contract) |
| Splash artwork, animation & holdoff cadence | Official wordmark, 68 two-VBlank iterations, 30-iteration override holdoff, 38 fade steps | Project-original `TOPEMU` rainbow wordmark + unscaled cart logo; 6 two-VBlank iterations (chime on steps 4 & 6), 4-iteration override holdoff, 4 fade steps, 2 GDMA VBlanks + 1 handover VBlank (19 VBlanks nominal / 25 VBlanks with late override) | Intentional (measured shorter splash; U-2048) |
| `DIV` counter phase at handover | `1E.28` (CGB native), `1E.29` (AGB native), fixture-dependent compat | Deterministic open-splash phase (~1.96 M T-cycles nominal); final exact `DIV` phase tracked under U-2048 | Intentional (shorter elapsed time; U-2048) |

## Divergences and limits of evidence

SameBoy is the reference core for execution, overlay and register semantics.
Its project-authored SameBoot firmware has a separate identity and supplies
comparison evidence about an alternative boot flow. The observable official
program behaviour comes from public documentation and traces of the official
image. Conflicting evidence falls under the cited unknown.

| Compared with SameBoy | Observed difference | TopEmu contract |
| --- | --- | --- |
| Pan Docs / official analysis | SameBoot's DMG reads an internal logo, runs its own shorter animation and uses fixed `F=$B0`. Colour SameBoot offers four additional A+B selections and may enter compatibility mode on a colour-capable cart via input. Its override holdoff is 48 wait steps. The official branch admits only the twelve rows, polls for `$0143.7=0`, and uses a separate 30-iteration counter. Pan Docs describes 30 frames; the annotated firmware decrements once per two-wait iteration. | Preserve official behaviour when running an official image. Implement the documented twelve open selections with official polling and handover targets. Measure the holdoff on silicon ([U-2048]). [SameBoot colour]. |
| GB-CTR | The monochrome BANK bit, masks and one-way transition agree with SameBoy. GB-CTR explicitly describes suppression of external writes within the active DMG overlay. SameBoy's cartridge read overlay and FF50 implementation establish the read and latch behaviour. | Use GB-CTR's measured monochrome bus behaviour alongside the SameBoy latch; the colour overlay uses the split read ranges, with write-strobe suppression specified by R-SYS pending silicon confirmation in U-2046. |
| Gambatte | Inserts the cartridge header into a shadow boot window. Its GBA path patches CGB firmware to synthesize B=1. | Use live cartridge reads and the exact role/hash. Preserve supplied images. [Gambatte boot loader]. |
| mGBA | Snapshots a cartridge header inside the colour overlay buffer. The skip path synthesizes DIV and registers, and its normal unmap path can force B=1 in AGB mode. It applies the KEY0 mode transition on BANK unmap; SameBoy updates its internal mode on the KEY0 write and allows boot-time palette access until FF50. | Use SameBoy's mode and latch semantics with a real AGB image. Preserve title-dependent B in compatibility mode. [mGBA loader] and [mGBA I/O]. |
| ares | Uses a packed colour image addressed across the split ranges. Its FF50 handler unmaps on any write and returns undriven data on read. | Accept the recognized conventional file for these roles, keep the split mapping, and use the bit-0 latch and read mask. [ares cartridge bus]. |
| TCRF / File Formats | TCRF's reproduced Radar Mission row (`8C`, `01/0`) conflicts with the official selector (`00/1`) and with the later exhaustive execution comparison. An older SameBoot comparison in File Formats flags the Kirby OBJ1 colour and the `$43` tilemap case. The pinned SameBoy data resolves the Kirby triplet via a cross-boundary palette and flags both `$43` and `$58`. | Use the official selector and resulting visible triplets. The 94 automatic RGB555 triplets and twelve overrides match the pinned SameBoy palette data when the offsets and flags are resolved, independent of animated presentation. |
| Whichboot | Reports the native AGB AF as `$1180` despite the official path's final increment and the independent Pan Docs table. Provides relative divider fingerprints with finite range, rather than total elapsed clocks. | Use the documented increment contract and confirm against the calibrated AGB trace ([U-2048]). |

[R-BOOT #766]: https://github.com/Tower-of-Power/topemu/issues/766
[R-SYS #761]: https://github.com/Tower-of-Power/topemu/issues/761
[#793]: https://github.com/Tower-of-Power/topemu/issues/793
[#804]: https://github.com/Tower-of-Power/topemu/issues/804
[boot module]: ../../crates/top-core/src/gb/boot.rs
[open TMSS]: ../md-tmss/README.md
[ADR-0005]: ../../docs/adr/0005-presentation-enhancement-integrity.md#102-entering-holding-leaving
[GB-CTR]: https://github.com/Gekkio/gb-ctr/blob/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21/chapter/peripherals/boot-rom.typ#L3-L58
[GBDev hash catalogue]: https://gbdev.gg8.se/files/roms/bootroms/?S=A
[Pan Docs power-up]: https://github.com/gbdev/pandocs/blob/728441ad545534989550d3f6c39782af43800b3b/src/Power_Up_Sequence.md
[DMG]: https://codeberg.org/ISSOtm/gb-bootroms/src/commit/e10154ee7962873d9fa7ec02be6a6d4299bad208/src/dmg.asm
[SGB]: https://codeberg.org/ISSOtm/gb-bootroms/src/commit/e10154ee7962873d9fa7ec02be6a6d4299bad208/src/sgb.asm
[colour boot]: https://codeberg.org/ISSOtm/gb-bootroms/src/commit/e10154ee7962873d9fa7ec02be6a6d4299bad208/src/cgb.asm
[observed DMG scroll]: https://blog.gg8.se/wordpress/2015/04/08/you-learn-something-new-everyday/
[Whichboot]: https://github.com/nitro2k01/whichboot.gb/blob/137c95da733c68f3aa4f835446f5ef658fe6117c/README.md#reference-values-for-hardware
[TCRF]: https://tcrf.net/Notes:Game_Boy_Color_Bootstrap_ROM
[File Formats]: https://fileformats.org/code/firmware/gb/palettes/#the-real-boot-roms-palette-data-tcrf
[U-2046]: ../../docs/unknowns/U-2046-gb-boot-overlay-and-monochrome-cut.md
[U-2047]: ../../docs/unknowns/U-2047-gb-sgb-boot-header-timing.md
[U-2048]: ../../docs/unknowns/U-2048-gb-colour-boot-cut-and-polling.md
[U-2049]: ../../docs/unknowns/U-2049-gb-boot-internal-handover-state.md

[Pan Docs palettes]: https://github.com/gbdev/pandocs/blob/728441ad545534989550d3f6c39782af43800b3b/src/Palettes.md#compatibility
[SameBoot colour]: https://github.com/LIJI32/SameBoy/blob/ea667ad79aa28409f034b1fd6da7304e1844750d/BootROMs/cgb_boot.asm#L237
[Gambatte boot loader]: https://github.com/libretro/gambatte-libretro/blob/c29be25df4e65241cb91830f138e2ef93a4cbdbd/libgambatte/src/bootloader.cpp#L23-L64
[mGBA loader]: https://github.com/mgba-emu/mgba/blob/568c431e0dbd32c1a1ef24230a423d6414178195/src/gb/gb.c#L713-L895
[mGBA I/O]: https://github.com/mgba-emu/mgba/blob/568c431e0dbd32c1a1ef24230a423d6414178195/src/gb/io.c#L441-L459
[ares cartridge bus]: https://github.com/paulomanrique/ares-for-ai/blob/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558/ares/gb/cartridge/memory.cpp#L1-L39
[Mooneye tests]: https://github.com/Gekkio/mooneye-test-suite/tree/31510e12eea6286d36eea060a6adde755e1067aa
