<!-- SPDX-License-Identifier: MPL-2.0 -->
# Coleco Mini-Arcade (1981–1983) — hardware inventory

- Date 2026-12-27. Initial research for a home tabletop family. See the
  [implementation plan](plan.md). The working family key is `colecomini`.
- Scope covers the licensed miniature cabinets, the other tabletop hardware
  sold under the same banner and the designs advertised but never confirmed
  in production. ColecoVision and the coin-operated boards are separate.
- **UNVERIFIED on hardware.** This is a reading of manuals, component books,
  teardown reports and pinned reference sources. No ROM, display file or
  machine was run. No unknown numbers or ADR numbers have been allocated.

## Summary

Five single-glass VFD games have six identifiable program images. Pac-Man
alone accounts for two of them. Four games use Hitachi HMCS40 parts and
Frogger uses Mitsubishi MELPS 4. A sixth VFD game, Zaxxon, combines two
displays optically and has only a mask identification in the reference.
The seventh retail tabletop, Donkey Kong Jr., is an LCD clock game. See
[the inventory](#1-lineup-and-hardware) and [image identities](#6-media-and-artwork).

Start with Pac-Man revision 2. A single port write can change the selected
joystick, the emitting electrodes and the sound output together. Emulate
the pins once and let all three circuits see that change at the same tick.
A screenful of on/off flags sampled at 60 Hz would lose most of the picture.

## Sources and confidence

[Clean-room levels](../../process/CLEAN-ROOM.md#confidence-levels) apply
throughout. **official** covers the stated model, document and page only.
**single-source** covers a reference model or a collector report, including
an identification repeated by a site with unclear independence. **unknown**
marks the missing observation. No result here qualifies as **hw-measured**
or **consensus**. Calculations inherit their inputs' confidence. The proposed
contracts and ticket choices below are engineering decisions.

### Coleco and component manufacturers

The seven Coleco *Instructions and Game Rules* guides are scanned at the
[Handheld Museum](https://www.handheldmuseum.com/Manuals/index.html).
Page numbers count PDF leaves from 1, including the cover. Dates in the
inventory are guide copyrights, which need not be first shipment dates.
These are **official** for the operator's controls, visible behaviour and
battery requirements. The [1983 Toy Fair catalog](https://www.handheldmuseum.com/Coleco/Coleco1983/index.html)
shows the range on leaves 2 and 4–9. Catalog evidence establishes an offer,
not the internals or survival of a production sample.

| Key | Guide | Pages used |
|---|---|---|
| P | [Pac-Man, 76879A](https://www.handheldmuseum.com/Manuals/Coleco-PacMan.pdf) | 1–4, 7–8, power, selection, colour key and two sticks |
| G | [Galaxian, 76881](https://www.handheldmuseum.com/Manuals/Coleco-Galaxian.pdf) | 1–6, 9, switch, demonstration and games |
| D | [Donkey Kong, 78247](https://www.handheldmuseum.com/Manuals/Coleco-DonkeyKong.pdf) | 1–4, power and shared start/jump button |
| F | [Frogger, 78256C](https://www.handheldmuseum.com/Manuals/Coleco-Frogger.pdf) | 1–5, skill switch, reset and homes |
| M | [Ms. Pac-Man, 91758](https://www.handheldmuseum.com/Manuals/Coleco-MsPacman.pdf) | 1–4, 6–7, stick assignments and selection |
| Z | [Zaxxon, 96232A, Canada](https://www.handheldmuseum.com/Manuals/Coleco-Zaxxon.pdf) | 1–4, two fire buttons, demo, climb and dive |
| J | [Donkey Kong Junior, 12230, Canada](https://www.handheldmuseum.com/Manuals/Coleco-DonkeyKongJr.pdf) | 1–4, 7, 9, LCD, time, alarm, controls and power |
| H | Hitachi, [*4-Bit Single-Chip Microcomputer Data Book*, AP1, Feb 1985](https://archive.org/details/bitsavers_hitachidatChipMicrocomputerDataBookFeb85_13885044), printed pp. 38, 44–47, 53–54, 60, 66–69, 76 | HMCS44C/CL and 45C/CL. The contents page retires new 44A/45A designs. Use as an architectural comparison only. |
| L | Mitsubishi, [*LSI Data Book*, 1982](https://archive.org/details/bitsavers_mitsubishiishiLSI_41459114), M58846-XXXSP, printed pp. 4-41 to 4-47, figs. 1–5 | Organization, port options, interrupts, timers, fluorescent drive, reset and oscillator. The marked Coleco suffix is 701P. |
| V | Noritake, [*VFD Operation*](https://www.noritake-elec.com/technology/general-technical-information/vfd-operation), §§1, 3.1.2, 4.1–4.2, 5.1, 6.1 | General tube operation, multiplexing, blanking and luminance. No values specific to Futaba or Itron. |

### Boards, decapsulation and reference model

- **[R]** Sean Riddle, [*Decapping Chips*](https://seanriddle.com/decap.html),
  microscope and image assembly notes including the September 2016 update,
  and [COP400 family](https://seanriddle.com/cop400.html), Head to Head
  Basketball section. Useful for acquisition provenance and distinguishing
  Coleco's sports hardware. No named Mini-Arcade die read was established
  from those pages. Do not assign these dumps to Riddle.
- **[B]** [Handheld Museum, Coleco](https://www.handheldmuseum.com/Coleco/),
  individual title entries linked below, [Pac-Man teardown](https://www.handheldmuseum.com/Coleco/ColecoRepair/index.html)
  (base and cone, photos 08–09), [inside views](https://www.handheldmuseum.com/Guts/index.html)
  (Coleco Galaxian and Zaxxon) and [proposals](https://www.handheldmuseum.com/Coleco/Proto.html).
  **single-source** for construction, release status and variations.
- **[A]** [MAME at `83e7f7b5b91124bb5ce351468b944e8415277726`](https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726/src).
  All following source keys denote this revision. **single-source (MAME)**
  for physical assignments, image hashes, model behaviour and gaps.
  Registrations, comments and processor models in that tree count as one
  witness. The ranges below also define the short citations used in the text.

| Key | File and lines relative to `src/` | Evidence |
|---|---|---|
| A0 | `mame/handheld/hh_hmcs40.cpp:1-7,24-39,53-64,101,113-125,223-260,5360-5365` | Mask list, dump legend, missing factory pages, brightness, interrupt and switch conventions, dates |
| A1 | `mame/handheld/hh_hmcs40.cpp:2689-2705,2726-2777,2781-2824` | Pac-Man revisions and Japanese relative |
| A2 | `mame/handheld/hh_hmcs40.cpp:2549-2560,2584-2646,2650-2681` | Galaxian |
| A3 | `mame/handheld/hh_hmcs40.cpp:2402-2407,2445-2499,2503-2541` | Donkey Kong |
| A4 | `mame/handheld/hh_hmcs40.cpp:2832-2843,2864-2915,2919-2953` | Ms. Pac-Man |
| A5 | `mame/handheld/hh_melps4.cpp:1-10,85-101,113-123,145-196,200-231,365` | Coleco and Gakken Frogger |
| A6 | `mame/handheld/hh_hmcs40.cpp:64,101,922-926,1035-1041,2276-2281,2961-2969,5348` | Coleco and Bandai Zaxxon, Alien Attack and Entex Galaxian 2 |
| A7 | `mame/handheld/hh_sm510.cpp:89-99,3196-3205,3227-3245,3470-3476,12381,12398` | Three Nintendo Donkey Kong Jr. forms and the licence |
| A8 | `mame/handheld/hh_tms1k.cpp:125,155-173,188-190,211,2911-2924,17782-17791`, `hh_cop400.cpp:268-278,2871-2873`, `hh_ucom4.cpp:31-33,1098-1109,2823-2833` in the same directory | Other Coleco products and same-name third-party games |
| A9 | `devices/cpu/hmcs40/hmcs40.cpp:24,43-52,76-89,113-137,180-218,273-285,324-344,353-358,378-424,460-493,551-624,632-681`, `hmcs40.h:113-114`, `hmcs40op.cpp:668-689` in the same directory | PMOS variants, address spaces, reset, ports, counters and pattern transfer |
| A10 | `devices/cpu/melps4/melps4.cpp:10-16,30-35,47-48,230-255,364-396,424-453`, `melps4.h:18-23,100-101`, `m58846.cpp:16-32,51-55,63-103` in the same directory | M58846 memory, reset, page sequence, timers and unresolved enables |

## 1. Lineup and hardware

The left column follows the guides (**official**). Board numbers, glass,
mask assignments and program coverage are **single-source** [A0–A7].
A populated set in that revision establishes a comparison target only.

| Model, guide year | Board and processor | Display and coverage |
|---|---|---|
| 2390 Pac-Man, 1981 [P] | 75690, Hitachi HD38820A28 rev. 1 or HD38820A29 rev. 2 (HMCS45A) | Futaba DM-34Z 2A, one tube, two masks [A1] |
| 2380 Galaxian, 1981 [G] | Rev A 75718, Hitachi HD38800A70 (HMCS44A) | Futaba DM-36Z 2H, one mask, partial sound [A0,A2] |
| 2391 Donkey Kong, 1982 [D] | Rev C 75790 DK, Hitachi HD38820A45 (HMCS45A) | Futaba DM-47ZK 2K, one mask [A3] |
| 2393 Frogger, 1982 [F] | 01-81543, KS-003282, Mitsubishi M58846-701P (MELPS 4) | Itron CP5090GLR R1B, one mask [A5] |
| 2395 Ms. Pac-Man, 1983 [M] | 911171, Hitachi HD38820A61 (HMCS45A) | Futaba DM-60Z 3I, one mask [A4] |
| 2396 Zaxxon, 1983 [Z] | Hitachi HD38820A62 (HMCS45A) listed, **undumped in this revision** [A0,A6] | Two VFDs, one reflected [B](https://www.handheldmuseum.com/Coleco/Zaxxon.htm). Tube markings, wiring and additional driver parts **unknown**. |
| 2398 Donkey Kong Jr., 1983 [J] | Nintendo tabletop relative CJ-71. Sharp SM511 is a **lead only** [A7]. Exact Coleco part and mask **unknown**. | Ambient-light colour LCD, game and alarm clock [J] and [B](https://www.handheldmuseum.com/Coleco/DKJr.htm). Separate hardware track. |

### Variants and exclusions

1. **Catalog only.** [Berzerk 2394](https://www.handheldmuseum.com/Coleco/Berzerk.htm)
   and [Omega Race 2392](https://www.handheldmuseum.com/Coleco/OmegaRace.htm)
   are reported 1982 Toy Fair VFD proposals, with no established retail
   release. The [early 2398](https://www.handheldmuseum.com/Coleco/Coleco1983/1983Cat7.htm)
   also appears in the conventional arcade shell. [B] describes the change
   to Nintendo hardware before sale. **single-source** for prototype history,
   **unknown** whether any contained working electronics. Assign no CPU,
   contacts, hashes or runnable profile to a mock-up.
2. **Dates and regional presentation.** [A0] dates Galaxian to 1982.
   [G] is ©1981. [B] dates [Frogger](https://www.handheldmuseum.com/Coleco/Frogger.htm)
   to 1981, while [F,A5] give 1982. [B] reports black and green top labels
   and a possible play variation, and a French panel sticker for Canadian
   [Pac-Man](https://www.handheldmuseum.com/Coleco/PacMan.htm). **single-source**
   for variants, **unknown** whether these imply further mask changes.
   [A1] also associates Gakken Super Puck Monster with Pac-Man. [A5] gives
   Gakken/Konami KH-8201D a different M58846-700P and filter. Keep regional
   equivalence unclaimed until readouts and wiring match.
3. **Name collisions.** [A6] identifies Bandai Zaxxon as HD38800B19 with
   one divided NEC tube and Entex Galaxian 2 as HD38820A13. Neither can
   supply missing Coleco evidence. [A7] marks CJ-71 tentative, identifies
   SM511 on Panorama CJ-93 and SM510 on New Wide Screen DJ-101. Never bind
   those images to 2398 on title alone. [A8,R] put TMS1000/TMS1100 and
   COP420L in other toys, including LED sports games, and µPD553C in
   Bandai Galaxian and Tomy Pac Man. No affirmative evidence for COP444,
   µPD650, any TI, COP400 or NEC MCU, or an LED playfield in this licensed
   VFD line appeared in [A0–A8,B,R]. **single-source** assignments.
4. **Adjacent hardware.** [Alien Attack 2370](https://www.handheldmuseum.com/Coleco/AlienAttack.htm)
   is an earlier related VFD design (HD38800A25, Futaba DM-19Z 1J [A6]).
   Coleco places it under family action games in the
   [1981 Toy Fair contents](https://www.handheldmuseum.com/Coleco/Coleco1981/1981Cat03.htm)
   (**official**). Keep it as a possible chip reuse case outside the licensed
   lineup. The [Frogger arcade board](../frogger/README.md) runs two Z80s.
   Its clocks, assets and controls say nothing about model 2393.

## 2. Clocks, memory and reset

In the five single-glass machines [A1–A5], the fitted MCU owns program
fetch and nibble RAM. No external cartridge or BIOS appears in these models.
The rates below are the comparison settings for the five modeled games
(**single-source** [A1–A5,A9,A10]). No measured frequency is claimed.

| Part | External rate → machine cycle | Program and separate data spaces |
|---|---|---|
| HD38800A70, HD38820A28/A29/A45/A61 | approximately 400 kHz ÷ 4 → 10 µs | 2,048 × 10-bit program, 128 × 10-bit additional pattern words, 160 × 4-bit RAM |
| M58846-701P | 600 kHz ÷ 6 → 10 µs | 2,048 × 9-bit program, 128 × 4-bit RAM |

### Hitachi

1. **Fetch.** The 11-bit PC chooses one of 32 pages of 64 words. Only
   the low six bits run through the polynomial sequence. No carry advances
   the page. A page load takes effect after the following instruction.
   Four return levels. Pattern transfer takes a second cycle and uses a
   12-bit lookup address. The result can feed the accumulator pair, R2/R3
   or both, so a table read can change the display. [A9] **single-source**,
   compare [H] pp. 44–47, 66–69, tables 1–2 and figs. 1–5 (**official**
   for the C parts).
2. **Data.** Addresses 00–7f select 128 distinct nibbles. Within each
   of 80–bf and c0–ff only the low four address bits select one of 16
   nibbles. The two banks are distinct. The 44A brings out four R nibbles
   and has two more internal registers. The 45A brings out seven, with
   R6 output only. Both expose 16 individually addressable D lines. For
   PMOS bidirectional pins a set latch reads high, a released latch reads
   the external level. [A9] **single-source**.
3. **Reset.** Begin at word 7ff. Disable interrupts, clear pending requests,
   select timer mode and set both external inhibit flags and the timer
   inhibit flag. Release PMOS I/O with zero latches. Distinguish cold
   initialization from asserting reset again. The latter does not reload
   RAM. [A9] **single-source**. [H] pp. 53–54, 76 explicitly set the
   CMOS latches to ones. Applying that polarity to these boards would
   start the display and input selects in the opposite state.
4. **Interrupts.** A rising edge on an armed INT input sets an external
   request and inhibits another until rearmed. Both lines use 07f, ahead
   of timer vector 03f. A four-bit counter advances every 64 cycles in
   timer mode or on INT1 rises in counter mode. Overflow can request an
   interrupt. Preserve the edge history across stops. [A9] **single-source**.

### Mitsubishi

1. **Fetch and reset.** Sixteen 128-word pages, three return levels,
   two data pointers, four K inputs. Sequential fetch wraps in the page.
   The SP sheet specifies RESET high for at least three machine cycles
   (30 µs at 600 kHz), then release to start at word 000. Interrupts are
   disabled, requests, V and pointer selection cleared, and D/F/S/G/U/T
   outputs low. No RAM-clear guarantee. [L] pp. 4-41–4-46 **official**
   for SP, [A10] **single-source** for the 701P model. [A5] selects a
   600 kHz crystal model. [L] pp. 4-43, 4-47 allow oscillator alternatives.
   The actual component and reset pulse width on 2393 are **unknown**.
2. **Timers.** [L] pp. 4-44–4-46 (**official** for SP) put external,
   timer 1 and timer 2 interrupts at page 1 offsets 0, 2 and 4. Timer 1
   divides by 127. Timer 2 is eight bits with reload. The text describes
   timer 1 or external T as a source and an overflow pulse at T. [A10]
   advances enabled timer 2 every machine cycle and changes the T level
   on each wrap. It uses V bit 3 for counting, V bit 0 for timer 1 IRQs,
   leaves the other enables uncertain and defers interrupts through skips.
   Adopt that **single-source** timing for comparison on 701P. Check the
   source, waveform and interrupts independently (Q3). A timer 1 overflow
   period is 1.27 ms. That is not a measured tone period.

### Power and operators

The five upright units specify four C cells [P,G,D,F,M] p. 1. Zaxxon uses
four D cells [Z] pp. 1–3. The LCD unit uses two C cells, an all-clear
control, Game A/B, time, alarm, stick and jump [J] pp. 1–4, 7, 9. All
**official**. Exact 2398 clock, RAM, program, possible additional ROM,
LCD waveforms and contact pins remain **unknown** [A7]. Its time display
will need [ADR-0069](../../adr/0069-session-clock.md) review if identified.

For the VFD machines, capture the switch detent and held controls at
power-on, before the first instruction. Off removes drive. Model a new
power-on separately from a live player-switch change or the reset pin.
Use a documented deterministic cold fill pending Q2. Pac-Man and Ms. Pac-Man
remember best scores during the powered session [P,M] p. 2 (**official**).
No persistent save medium is proposed.

## 3. Contacts and shared pins

These are logical high levels, in ascending bit order. R1.3 means bit 3 of
R port 1. On a scan, combine the closed contacts on **all** asserted
selects by OR. With all selects inactive the matrix returns zero. Preserve
fixed inputs and MCU readback separately. Pin evidence is **single-source**
[A0–A5,A9,A10].
User actions are **official** where specified by the guides.

| Board | Input path | Operation |
|---|---|---|
| Pac-Man [A1] | D13 selects skill on R0.0 (low 1, high 2). D14 selects P1, D15 P2. Each stick presents up, right, down, left on R0.0–3. | Skill 1/off/2. Left stick is P1. Right starts regular play, left head-to-head, up Eat & Run, down demo [P] pp. 2–4, 7–8. |
| Ms. Pac-Man [A4] | Same D13 and bit order. D14 selects P2, D15 P1. | **Right** stick is P1. Left starts regular play, down head-to-head, up demo [M] pp. 2–4, 6–7. |
| Galaxian [A2] | R1.0 selects P2 left/right then P1 left/right on R0.0–3. R1.1 selects R0.0 high for one player, low for two. P1 fire drives INT0, P2 fire INT1. | Off/1/2. In 1, demo then left stick left for Galaxian, right for Midway's Attackers. In 2, right stick left/right selects short/long [G] pp. 4–6, 9. |
| Donkey Kong [A3] | Direct D0 up, D1 right, D2 down, D15 left. Start/jump drives INT0. | Off/on then press the same button used for jumping [D] pp. 2–4. |
| Frogger [A5] | F0 selects up/right on K0/K1, F1 selects left/down. K2 unconnected, K3 continuously reads skill (low 1, high 2). Reset holds the MCU in reset. | Skill 1/off/2, then press reset [F] pp. 2, 4–5. Four homes on 1, six on 2. |
| Zaxxon [Z] pp. 2–4 | Eight directions and two fire buttons. [B] reports eight contacts. Electrical encoding and whether fire contacts are common are **unknown**. | Level 1/off/2. Hold either fire button while powering for demo. From power-on move to begin. Pull to climb, push to dive. |

The direction-to-mode mapping comes from the respective [A1,A2,A4] where
a manual just names the label. Software samples the switches. No input
command should start a particular game internally. [P] p. 3 describes a
lit maze at power-on. [A1] reports incomplete initial illumination on A28.
Keep distinct boot traces before attributing a missing segment to the glass.

## 4. Light and optics

A heated cathode supplies electrons. A conducting grid admits them to
selected phosphor-coated anodes. Multiple grids share anode connections.
The same drive line can therefore light different shapes at different
times. Blanking between selections limits ghosting. [V] §§1, 3.1.2, 4.1–4.2
(**official** general principle). Distinguish electrical duty, the phosphor's
decay and the viewer's integration time. No measured decay curve or scan
rate for these glasses follows from a reference screen refresh setting.

The following dimensions bound the **drive matrix**, not the number of
drawn shapes or a pixel resolution. Each R group lists its four bits low
first. These connections and colour regions are **single-source** [A1–A5].

| Title | Grids × anode positions | Signal order | Emission and film |
|---|---|---|---|
| Pac-Man | 11 × 26 | D5–15. R1–6 followed by D1, D2 | Cyan/red. Orange field and pink status regions |
| Ms. Pac-Man | 11 × 26 | D5–15. R1–6 followed by D0, D1 | Cyan/red. Orange field and lives, pink best, yellow fruit |
| Donkey Kong | 11 × 28 | D4–14. R0–6, including a position shared with the volume control | Cyan/red. Two red filter regions for field and figures |
| Galaxian | 12 × 15 | R1–3. D2–15 plus a line enabled directly in two-player mode for the corners | Cyan/red. Orange upper row and end indicator, pink aliens |
| Frogger | 12 × 16 | D0–11. S0–7, F0–3, G0–3 | Cyan/red/green. Blue goal row 2 and yellow rows 3–6 |

1. In the proposed model, close the preceding interval before changing **any** grid, plate or
   directly wired switch. Accumulate elapsed ticks at each selected
   intersection. Simultaneous changes cost zero ticks between them. Blank
   intervals add nothing. A contact scan also drives the tube. Galaxian's
   explosion brightness is a reason to preserve duty [A0] **single-source**.
2. Keep the matrix independent of glass geometry. One pair can have no
   visible shape or several pieces. In particular, avoid inventing a lit
   shape for every Donkey Kong R1.3 intersection. Colour the emitting
   regions first. [P] p. 4 labels the *viewed* dots yellow and barriers
   red (**official**). This does not establish a yellow emitter.
3. Proposed presentation order is dark backing, lit paths, fitted colour
   film, then optional legends and bezel. For Zaxxon align the direct
   ground plane with the reflected aircraft plane before the front mask
   [B,Z]. These are two optical depths in one picture. Geometry, mirror
   transmission, parallax and segment assignment remain **unknown**.
   Start with linear duty and no added phosphor tail. A measured response
   can later drive a versioned presentation profile. Never synthesize
   extra drive edges for glow or blanking.

## 5. Sound

[A1–A5] give the **single-source** logical sound paths. [B] shows a piezo
element coupled to a removable plastic cone in Pac-Man. Other transducers,
resonance, gain and filters need evidence per board. A one-bit waveform
alone does not identify a piezo.

| Board | Signal and model |
|---|---|
| Pac-Man / Ms. Pac-Man | D0 / D2 respectively. Preserve each transition alongside the display change. |
| Donkey Kong | D3 carries the signal. R1.3 restores gain. When released, the reference attenuates by a factor of 1/1.02 each millisecond, about 50.5 ms to 1/e. This is a comparison envelope, not a component measurement [A3]. |
| Galaxian | D0 direct. D1 triggers a separate analog attack sweep. [A0,A2] do not supply a working sweep model or establish edge polarity. Keep the trigger observable and label sound incomplete. |
| Frogger | Timer output T drives sound. Compare overflow edges before judging pitch [A5,A10,L]. |
| Zaxxon / 2398 | Drive pin, waveform and coupling **unknown** [A6,A7,Z,J]. |

Project timed edges to a mono signal using integer elapsed time within
each 48 kHz sample. Preserve fractional area and any envelope/filter state
across stops. Duplicate into the two canonical channels. Use synthetic
pulses to compare electrical timing, gain and silence. No sound recording
or replacement tune is an input to emulation.

## 6. Media and artwork

### Identifying the program

These are SHA-1 fingerprints of individual **raw input files** at [A1–A5]
(**single-source**). Each Hitachi image is 4,352 bytes and the Mitsubishi
image is 4,096 bytes. An image is identified before any address expansion.
A filename, cabinet label or same-sized image cannot establish a match.

| Mask | CRC32 | SHA-1 | Source |
|---|---|---|---|
| HD38820A28 | `d2ed57e5` | `f56f1341485ac28ea9e6cc4d162fab18d8a4c977` | A1 lines 2817–2820 |
| HD38820A29 | `1082d577` | `0ef73132bd41f6ca1e4c001ae19f7f7c97eaa8d1` | A1 lines 2808–2811 |
| HD38800A70 | `a4c5ed1d` | `0f647cb78437d7e62411febf7c9ce3c5b6753a80` | A2 lines 2674–2677 |
| HD38820A45 | `196b8070` | `da85d1eb4b048b77f3168630662ab94ec9baa262` | A3 lines 2534–2537 |
| HD38820A61 | `76276318` | `9d6ff3f49b4cdaee5c9e238c1ed638bfb9b99aa7` | A4 lines 2946–2949 |
| M58846-701P | `ba52a242` | `7fa53b617f4bb54be32eb209e9b88131e11cb518` | A5 lines 225–227 |

1. **Layout.** Interpret little-endian 16-bit containers in address order.
   For Hitachi, the first 0x1000 bytes occupy words 000–7ff. The final
   0x100 bytes occupy f40–fbf (byte offset 1e80 in an expanded 0x2000-byte
   view). Pages 61 and 62 supply the extra patterns. Do not pack the tail
   immediately after executable memory. For Mitsubishi use words 000–7ff.
   Decode only ten or nine significant bits respectively **after** matching
   the complete file [A1–A5,A9,A10,H]. No automatic byte swap, padding,
   PC resequencing or truncation.
2. **Completeness.** [A0] notes missing factory code in the HMCS40 reads.
   [A9] distinguishes normal execution from test mode and allows table
   access beyond the executable range. Preserve the reference's zero
   fill for absent locations on ordinary lookup with a diagnostic.
   Keep the holes distinct from measured zeroes. Do not claim test-mode
   coverage. A new complete read needs a reviewed layout and identity.
3. **Provenance.** For a new legal read record specimen, board, package
   legend, acquisition method (electrical or optical), bit orientation,
   unobserved areas, repeat-read agreement and raw and normalized lengths
   and hashes. For a decap, independently check the row/column and word
   mapping before admitting a profile. [R] documents how die images are
   assembled. [A0,A5] credit Kevin Horton but do not establish the method
   used for every file. Mark the method **unknown** unless documented.
4. **Proposed identity.** Treat the game-bearing mask as the title's sole
   program payload, like a fixed board set [ADR-0075 §3](../../adr/0075-arcade-family.md).
   Ratify the role `program` in the family ADR. Under
   [ADR-0066 §§2.1–2.4](../../adr/0066-content-identity-and-media-list.md)
   use scheme 1, SHA-256 of those exact bytes plus size in the media row,
   profile `coleco.miniarcade` and key `colecomini-program-<64 hex>`.
   It is physically internal, so no detachable slot or independent system
   firmware is implied. A separate firmware image, if discovered later,
   would bind as firmware. Bind resolved wiring to boot/state identity.
   A rename or repack preserves the key. A28 and A29 remain distinct.
5. **Admission.** Accept a verified raw file or one matching program in a
   local directory/archive. Require length, CRC32 and SHA-1 for the
   inventory, recompute SHA-256 at launch and compare with any recorded
   identity. Decline unrelated input. For an explicit selection report
   missing, conflicting, ambiguous, unsupported or mismatched members
   before starting. Never choose between revisions by archive order.
   Keep a separate explicit synthetic-fixture route. No retail fallback
   for unknown files.

### Identifying the panel

The following **single-source** SVG fingerprints are useful for checking a
player's own comparison bundle. They identify particular drawings. They
are neither specifications of the glass nor evidence of permission to
distribute the files.

| Glass application | Bytes | SHA-1 | Source |
|---|---:|---|---|
| Pac-Man, both revisions | 359763 | `3ddb04f8d0671e1696f0a048c4064d4d9858db59` | A1 lines 2813–2814, 2822–2823 |
| Galaxian | 712225 | `de55011338deca7fb7f1a06040492b897ce2cadb` | A2 lines 2679–2680 |
| Donkey Kong | 359187 | `32d77aa05620127e346f07a64f1fe102ecdd960e` | A3 lines 2539–2540 |
| Ms. Pac-Man | 849283 | `8bb27f23e3dbecbb4c6d31553732cfdc850da067` | A4 lines 2951–2952 |
| Frogger | 786254 | `d1b3f504a649c29b2f47ee1715d47dfd0f3eca05` | A5 lines 229–230 |

Proposed **host-only** contract for local geometry bundles and captures
that need a repeatable visual comparison:

- Version the manifest. Name the glass revision, accepted board profiles,
  orientation, view box and each plane's transform and depth. Give every
  geometry or fixed filter member a relative name, role, byte length,
  SHA-256 and provenance/licence. Pin the manifest digest separately in
  a comparison report. Explicitly map each (plane, grid, anode) to zero
  or more path IDs and an emission class. Declare unused intersections.
  A hash match alone cannot supply this map.
- Verify all members and limits before rasterizing. Reject duplicate or
  escaping paths, external resources, scripts, entities, embedded images,
  fonts, animation, unbounded expansion, invalid transforms and out-of-range,
  duplicate or missing bindings. Accept a bounded static path subset.
  Surface errors on a selected bundle. With no geometry, offer a labelled
  matrix for diagnostics and headless tests. Count a title as playable
  only with an intelligible mapped panel.
- Distribute no mask bytes, die images, screens, extracted paths, logos,
  cabinet scans, traces of commercial drawings or recordings. For CI draw
  new abstract shapes. Redistribution of an independently designed panel
  requires documented rights to all its elements and a compatible licence.
  Keep unreviewed drawings local. Never retrieve a missing member.
- Extra user film follows [ADR-0074](../../adr/0074-screen-overlay.md).
  That optional PNG stays at its path, unhashed and outside the bundle.
  Switching geometry, decorative backing, bezel or sheet changes no
  machine input, state, movie or canonical digest. Keep diagnostic captures
  of the drive matrix separate from screenshots of rendered glass.

## 7. Fit in TopEmu

These are proposals against TopEmu `34fae6dddc09aebd9e27c32ef57a6676b628dbb6`.
The [contribution rules](../../../CONTRIBUTING.md) and
[ADR process](../../adr/README.md) govern the later implementation.
No new crate or interface is present in this research change.

### Crate map

| Layer | Responsibility |
|---|---|
| Chips | New `top-hmcs40` for the two PMOS variants, new `top-melps4` for M58846. Each owns instruction state, internal memory, timers, pins and reset. Neither knows the selected game or calls another chip. |
| Display | New `top-segment-display` as a chip for timed grid/plate integration. The family supplies each transition and the cut. Derive a reusable VFD model here before considering a separate `top-vfd`. LCD polarity and persistence need their own evidence. |
| Family | `top-colecomini` owns board profiles, harnesses, routing, sound networks, switch semantics and image facts. It composes the active chips by value. Use foundation crates and `top-audio` for integer audio projection where useful. No dependency on another family, kernel or host. |
| Machine | `top-machine-colecomini` joins the family to `top-core`. Match one closed board variant per run, with one active MCU master for each evidenced single-glass unit. Own time conversion, stop boundaries, state adapters and output. Re-export through `top-systems`. |
| Host | `top-content` and `top-runtime` handle file access and admission. `top-session` maps light to a software picture. `top-host-api` carries frames, controls and debugger access. Desktop owns decorative layers. Consumers above machines import through the facade. |

No match in the crate inventory for those two MCU families or a timed VFD
integrator. Defer `top-tms1000`, `top-cop400`, `top-upd55x` and Sharp SM5xx
work without a corresponding board (§1). The existing `top-sm85` is an
8-bit SM8500 core (`crates/top-sm85/src/lib.rs:2-8`). The tabletop line
belongs outside the cabinet family under [ADR-0075 §1](../../adr/0075-arcade-family.md)
and outside the [ColecoVision family](../../adr/0045-colecovision-family.md).

### Kernel gaps and decisions to record

1. **Family ADR.** Ratify `colecomini`, board IDs, stable system key,
   resource paths and the mask-as-content rule. Family files, localizations
   and lock stem must agree (`crates/top-families/src/lib.rs:2-16`,
   `crates/top-families/build/files.rs:24-47`). Use the
   [ADR-0064 §2.4](../../adr/0064-family-declaration.md) naming rule when
   registering the family. This initial research directory uses the project
   title. Move it to the agreed slug and update links in the registration
   work. Use the family declarations and
   `FamilyRuntime` scan, whole-set and prepare paths. The current member
   selection helper recognizes merged Arcade children only
   (`crates/top-runtime/src/family.rs:64-108`). One program per entry
   avoids changing that rule. A merged-archive picker would need shared
   work. A hardware facts extension would follow
   [ADR-0077](../../adr/0077-content-facts.md).
2. **Time.** Reuse `DomainId::Pcfx` at 26,460,000,000 ticks/s following
   [ADR-0046](../../adr/0046-virtual-boy-family.md) and
   `crates/top-time/src/pcfx.rs:9-20,58-80`. Define the clock periods in
   this machine. The Hitachi oscillator takes 66,150 ticks, Mitsubishi
   44,100, either machine cycle 264,600 and a PCM sample 551,250. Choose
   441,000,000 ticks per frame step (60 Hz, 800 stereo samples). No new
   domain or time codec is needed. This is an observation interval under
   [ADR-0063 §12](../../adr/0063-video-frame-contract-views-interlace-rasters.md),
   independent of firmware scanning. The frame edge can bisect a machine
   cycle. Carry the remaining phase. For a corrected rate retain exact
   integer phase and bind the changed model to a new epoch.
3. **Order.** For the exclusive interval ending at tick T, integrate the
   old drive and audio up to T. Close any window ending there. Events at T
   belong to the next interval. Apply admitted controls first, including
   reset, then advance the due MCU phase, resolve its pin changes together
   and latch the new drive. Compare timer/port ties against the reference
   (Q2–Q3). A debugger stop, muted host or skipped presentation must never
   lose the held level or charge the interval twice.
4. **Segment presentation ADR.** The current `Field` describes timed raster
   rows (`crates/top-bus/src/av.rs:210-265,655-666,704-739`). Odyssey
   still has line timing (`crates/top-machine-odyssey/src/output.rs:2-45`).
   A VFD has no horizontal position clock. Propose a canonical light matrix
   at each cut. Accumulate exact asserted ticks per intersection. For
   the 24-bit `Light` payload, divide each total by 22,050 once at the cut,
   rounding down. One unit is 1/1,200,000 s. Codes range from dark (0)
   through 20,000. Nominal oscillator edges align exactly. Sub-unit
   contributions from asynchronous switches still count in the total.
   Append a source tag in `top_bus::av` (`av.rs:28-37,84-110,470-570`).
   Use [ADR-0063 §§3,6](../../adr/0063-video-frame-contract-views-interlace-rasters.md)
   snapshot rows in plane/grid order, one span per grid and one code per
   anode. Every row shares the window end as origin, with relative start
   zero and index step one. The pin trace supplies actual change times.
   Ratify this mapping, source metadata and digest coverage in the ADR.
   A dedicated non-raster payload instead needs its own versioned digest,
   stop/rollback rules and movie comparison tests. Never reinterpret an
   existing digest. No change to old source tags or other families' output.
5. **Picture.** Rasterize the lit paths in the session with deterministic
   integer coverage at a declared host resolution. Reuse
   `VideoOut::Software(FrameRef)` (`crates/top-host-api/src/av.rs:12-24,40-83`)
   and `AudioSink` (`crates/top-bus/src/av.rs:950-960`). A new integration
   window yields a complete picture even in darkness. No pixel comparison
   to infer repeats. A later vector backend must agree with the software
   reference. Zaxxon needs neither stereo views nor a docked auxiliary
   screen ([ADR-0063 §§2,6,12](../../adr/0063-video-frame-contract-views-interlace-rasters.md),
   [ADR-0078 §§1–3](../../adr/0078-auxiliary-screen-parts.md)).
   Reuse Odyssey's final film path (`crates/top-ui/src/screen_overlay/film.rs:18-65`).
   That pass is clipped to the picture. A bezel outside it or a backdrop
   behind it needs a separate presenter decision. No code in `top-odyssey`
   loads the mask or paints the glass.
6. **State and input.** Bind board and mask revision, program digest and
   size, clock, resource table, reset/fill policy, behaviour epoch and
   initial controls affecting boot. Save only active devices. Include PC
   sequence and deferred operations, stack, registers, RAM, phase, timer
   and IRQ state, contacts, pin latches, current integration window, audio
   cursor, partial sample and envelope. Retain the last completed light
   values for a still picture across rewind. Keep ROM, host caches and
   presentation choices outside state. Version chunks or bump the behaviour
   epoch as appropriate. Append to `schemas/colecomini.lock` and
   `schemas/shared.lock` for shared chips, with cold identity witnesses in
   `crates/top-systems/tests/standalone_ids/colecomini.rs`. Follow
   [ADR-0003](../../adr/0003-state-model.md) and
   [ADR-0042](../../adr/0042-movie-container.md). Use stable device actions
   and panel samples under [ADR-0065](../../adr/0065-controls-pointers-and-vibration.md)
   (`crates/top-host-api/src/controls.rs:2-42`). Record later switch changes
   as events. Family-only pin and electrode inspection goes in
   `crates/top-host-api/src/debug/family/colecomini.rs`. Register the new
   family module and extension row once, in sorted order
   (`crates/top-host-api/src/debug/family.rs:2-20`).

## 8. Open questions

All unanswered parts below are **unknown**. Evidence levels refer to the
current lead. These are local question labels. The first implementation
ticket reserves a range and files individual entries under the
[ledger rules](../../unknowns/README.md). No generated index changes.

| ID, impact | What remains open and why | Evidence and interim choice | How to settle it |
|---|---|---|---|
| Q1 high | Actual oscillators, variation between masks and supply dependence affect play and pitch | [A1–A5] **single-source** nominal rates, [L] **official** SP limits. Use §2. | Read component markings and measure clock and a scan period on each identified PCB at recorded supply voltages. |
| Q2 high | Power ramp, retained RAM, reset width, pin phase and priority when an input changes with a write | [H,L] **official** related parts, [A9,A10] **single-source**. Separate cold fill and reset. | Compare repeated cold starts, warm pulses and held controls with synchronized reset, clock, grid and interrupt traces. |
| Q3 high | Does 701P match SP for timer 2 source, V enables, T pulse width, skip/IRQ ordering and S decoder option? | [L] pp. 4-41, 4-45–4-46 **official** SP, [A5,A10] **single-source** 701P model. Use §2. | Obtain the exact mask sheet. Trace T against clock and S/F transitions and compare timer test cases. |
| Q4 medium | Physical electrode map, unpopulated pairs, switch isolation, simultaneous closures and the DK gain pin | [A1–A5] **single-source**. Preserve all logical lines. | Trace continuity with power removed and correlate driven pairs with illuminated shapes on each glass revision. |
| Q5 medium | Filter transmission, phosphor decay, drive overlap and brightness at different duty | [V] **official** principle, [A0–A5] **single-source** colours. Use linear duty. | Record isolated pulses with photodiode and colour target, film present and removed. |
| Q6 medium | Galaxian discrete sweep and trigger edge, DK envelope, cone coupling and per-board transfer | [A0,A2,A3,B] **single-source**. Preserve edges and report missing sweep. | Trace D1 to the analog network. Measure electrical and acoustic step response and release times. |
| Q7 high | Zaxxon A62 read, board population, dual glass multiplexing, contacts and optics | [Z] **official** controls, [A6,B] **single-source**. No runnable profile. | Match package and PCB photos to a verified read, then capture both planes independently and align visible landmarks. |
| Q8 medium | Which 2398 chip and LCD, and does it share any mask with CJ-71 or CJ-93? | [J] **official** product, [A7,B] **single-source** comparison. Keep separate. | Inspect Coleco PCB, measure clock and LCD commons, compare verified program and any auxiliary ROM hashes. |
| Q9 low | Do further regional masks, factory pages or working canceled designs survive? | [A0,A1,A5,B,R] **single-source** leads. No inferred aliases. | Record package, case and board provenance, compare independent read hashes and boot observations. |

## 9. Proposed reference rows

For a later baseline decision under [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md).
Both rows use [A]'s exact revision. If adopted, update the similarity
manifest in the same change. The existing general MAME entry is at a
different revision (`tools/similarity_references.toml:97-101`).

| Scope | Reference | Then compare with |
|---|---|---|
| Coleco Mini-Arcade, HD38800/HD38820 and single-glass VFD boards | MAME [A0–A4,A9], both Pac-Man masks, Galaxian, Donkey Kong, Ms. Pac-Man | Coleco guides, exact PMOS sheets when found, measured pins, glass and audio. [H] for architectural comparison. Galaxian sweep excluded. |
| Coleco Mini-Arcade, M58846-701P and 2393 VFD | MAME [A5,A10], Coleco Frogger | [F,L] within their documented scope, measured reset, K scan and T edges. Resolve Q3 before claiming timer fidelity. |

No independent accuracy-focused implementation was established in this
survey. A front end running the same core is one witness. No behavioural
baseline is proposed for A62, 2398, Gakken substitutes or catalog designs.
