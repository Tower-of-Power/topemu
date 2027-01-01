// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 cartridge bus, mapper schemes and media identification.
//!
//! # Used in
//!
//! Atari Video Computer System / 2600 and 2600 Jr. Atari, third-party and
//! aftermarket boards share the connector, with different address decoders,
//! latches and memories. DPC is Activision's Pitfall II display processor.
//! AR is the Arcadia/Starpath Supercharger cassette interface. \[1]\[9]\[10]\[11]
//!
//! # Overview
//!
//! The connector carries A0–A12 and D0–D7. It has no CPU R/W, clock or
//! separate cartridge select pin. The cartridge sees address activity outside
//! its 4 KiB window, including TIA, RIOT and stack cycles. The board model
//! allows cartridge data to drive CPU reads with A12 high and observes the
//! resolved data bus on snooped cycles. DPC has its own oscillator. AR
//! distinguishes a cassette waveform at the cartridge input and derives its
//! RAM write timing from address transitions. \[1]\[4]\[9]\[10]\[11] (high).
//!
//! Research only. The baseline uses Stella's player profile with bank/RAM
//! randomization and random hotspot data disabled and no debugger lock or
//! probing. Gopher2600 and MAME comparisons are static source inspection
//! under their ordinary defaults. The AR cassette path follows MAME and
//! hardware documentation under D7. D10 supplies seeded power-on state.
//!
//! # Register / port map
//!
//! Addresses are physical 13-bit addresses in hex. Bank indices start at zero;
//! 'last' is the last ROM bank. A is any access, R is a read, W is a write.
//! Dummy cycles qualify whenever their direction and address qualify. Start
//! means the stock reference power-on bank configuration. Physical power-on
//! values for ordinary latch and RAM state are undefined unless established
//! (U-1435). R and W in the RAM column are the decoded data ports.
//!
//! ```text
//! ID         Image (KiB)       Window / bank selection                 RAM ports                      Start
//! 2K         <=2; mirror 4     2 KiB repeated, no hotspot               —                              fixed
//! 4K         4; mirror 8       4 KiB fixed, no hotspot                  —                              fixed
//! 4KSC       4                4 KiB fixed, no hotspot                  SC                             fixed
//! F8/F8SC    8                2 x 4 KiB, A $1FF8–1FF9                  — / SC                         1
//! F6/F6SC    16               4 x 4 KiB, A $1FF6–1FF9                  — / SC                         0
//! F4/F4SC    32               8 x 4 KiB, A $1FF4–1FFB                  — / SC                         0
//! FA         12               3 x 4 KiB, A $1FF8–1FFA                  RAM+                           2
//! FE         8                2 x 4 KiB, A $01FE then next-cycle D7–D5  —                              0
//! E0         8                8 x 1 KiB, A $1FE0–1FF7, see note 3      —                              4/5/6/7
//! E7         8/12/16          2 KiB halves, A $1FE0–1FEB, see note 3    E7                             0/last; RAM 0
//! 3F         8–512            2 KiB halves, W $0000–003F, data         —                              0/last
//! UA/UASW    8                2 x 4 KiB, A $0220/$0240 + aliases       —                              0
//! 0840       8                2 x 4 KiB, A $0800/$0840 + aliases       —                              0
//! CV         <=2 or 4         fixed ROM at $1800–1FFF                  R $1000–13FF W $1400–17FF      fixed
//!
//! 3E / 3EX   8–512            2 KiB halves, W $3F ROM/$3E RAM          R $1000–13FF W $1400–17FF (*)  0/last
//! 3E+        8–64              four 1 KiB windows, W $3F ROM/$3E RAM    R low 512 W high 512 (*)      undef/undef/undef/0
//! EF/EFSC    64               16 x 4 KiB, A $1FE0–1FEF                 — / SC                         1 / 15
//! DF/DFSC    128              32 x 4 KiB, A $1FC0–1FDF                 — / SC                         15
//! BF/BFSC    256              64 x 4 KiB, A $1F80–1FBF                 — / SC                         1 / 15
//! F0         64               16 x 4 KiB, A $1FF0 increments           —                              15
//! FA2        24/28/29/32      6/7 x 4 KiB, A $1FF5–1FFB; $1FF4 flash    RAM+                           0
//! CM         16               4 x 4 KiB, SWCHA W $0280                $1800–1FFF R if D4=0,          3
//!                                                                    W if D4=0 and D5=1
//! FC         4/8/16/32        4 KiB, W $1FF8/$1FF9, R $1FFC commit      —                              0
//! MDM        >=8              4 KiB, A $0800–0BFF, see note 6          —                              0
//! WD/WDSW    8 (+3 for WDSW)  four 1 KiB windows, R $0030–003F delayed  R $1000–103F W $1040–107F      layout 0
//! SB         128/256          32/64 x 4 KiB, A $0800–0FFF             —                              last
//! X07        64               16 x 4 KiB, decoded A12=0, see note 4     —                              0
//! 4A50       32/64/128        four windows, A, see note 8              32 KiB mapped in place (*)     ROM offsets 0
//! DPC        10 + 0–256 B     F8 program banking + 2 KiB display data   registers below               1
//! AR         n * 8448 B       two 2 KiB windows, A $1FF8 control        3 x 2 KiB, delayed write       mode 0 / BIOS
//!
//! SC           R $1080–10FF, W $1000–107F, 128 bytes shared across ROM banks
//! RAM+         R $1100–11FF, W $1000–10FF, 256 bytes shared across ROM banks
//! E7           R $1400–17FF / W $1000–13FF when low RAM selected (1 KiB)
//!              R $1900–19FF / W $1800–18FF (256 bytes from selected high RAM bank)
//! (*)          Where the corresponding RAM mapping is enabled
//!
//! DPC address     Direction      Function (i = low three address bits)
//! $1000–1003      R              PRNG output
//! $1004–1007      R              Music DAC value encoded on D3–D0
//! $1008+i         R              Display data selected by fetcher i
//! $1010+i         R              Selected display data AND fetcher flag
//! $1018–1037      R              Zero on the baseline, see U-1439
//! $1038+i         R              Fetcher flag ($00 or $FF)
//! $1040+i         W              Top threshold, clear flag
//! $1048+i         W              Bottom threshold
//! $1050+i         W              Counter low byte
//! $1058+i         W              D2–D0 = counter high bits, D4 = music (i=5–7)
//! $1060–106F      W              Unused on baseline
//! $1070–1077      W              Reset PRNG to 1
//! $1078–107F      W              Unused on baseline
//! $1080–1FFF      R              Selected program ROM, with F8 hotspots
//!
//! AR address      Direction      Function
//! $1000–10FF      R              Latch A7–A0 as next control or RAM data, see note 12
//! $1000–17FF      R              Lower RAM, D7–D0
//! $1800–1FFF      R              Upper RAM or BIOS, D7–D0
//! $1FF8           A              Commit held byte: D7–5 delay; D4–2 map;
//!                                 D1 RAM write enable; D0 BIOS power off
//! $1FF9           R              Tape comparator in D0 when BIOS is mapped and powered
//! ```
//!
//! Scheme IDs and sizes come from Stella's scheme list and actual loaders.
//! Variable-size ranges give ordinary images; explicit CV/2K loaders also
//! tile short images. DPC and AR detail overrides generic mapper rules.
//! \[2]\[3]\[4]\[5]\[6] (high for reference behavior).
//!
//! # Behaviour and quirks
//!
//! 1. **Cycle ordering and power-on.** Deliver address, access direction and
//!    resolved data at the appropriate phase of every cycle. Device selection
//!    below $1000 still belongs to the board. Address-only switches in the
//!    active cartridge window take effect before ROM data is returned in
//!    Stella. MAME's read taps usually change the mapping after the data read.
//!    Use Stella's same-cycle result. RAM W ports store the write byte, or
//!    the current open-bus value on a read, including RMW dummy reads. A
//!    split-port read from W returns that bus value, and a write to R leaves
//!    RAM alone. Stella injects address-indexed seeded test data at a W-port
//!    read. `TopEmu` uses D10's bus state, preserving the shared side effect.
//!    Debugger observations leave latches, timing counters and RAM intact.
//!    Persist mapper latches, pending accesses, RAM and clock residues in
//!    deterministic state. Use known boot selections first, with seeded RAM
//!    (CV's preloaded bytes are media) and the developer bank-randomization
//!    option for eligible switches. A title-specific Stella `StartBank`
//!    property can be evidence for a boot override. \[1]\[2]\[7]\[8]\[12]
//!    (high, single-source (Stella) on hot read ordering).
//!
//! 2. **Flat, Atari, RAM+ and large ROM windows.** 2K repeats the image in
//!    a power-of-two block up to 2 KiB, padding short non-power-of-two
//!    payloads with zeros before mirroring. An 8 KiB image
//!    consisting of identical 4 KiB halves can resolve to 4K. On linear
//!    hotspots, subtract the first hotspot to get the selected bank; all
//!    writes to ordinary ROM are ignored. F0 adds one modulo 16. MAME calls
//!    this incrementing design DC, and uses F0 for the four-bank Tarzan
//!    scheme that Stella calls JANE. For CV, a 4 KiB preloaded form
//!    initializes RAM from the first 1 KiB and takes ROM from the last 2 KiB.
//!    \[2]\[3]\[7]\[8] (consensus on basic ROM layout and port ranges; high,
//!    single-source (Stella) on reference IDs and power-on defaults).
//!
//! 3. **Segmented banks.** E0 has three 1 KiB selectors at $1FE0–1FE7,
//!    $1FE8–1FEF, and $1FF0–1FF7, mapping $1000, $1400 and $1800
//!    respectively. Their low three address bits select the bank. $1C00–1FFF
//!    always uses bank 7. E7 maps the final ROM bank into the top half minus
//!    the high RAM ports. For 16 KiB, $1FE0–1FE7 select indices 0–7 in the
//!    lower half. At 12 KiB, the eight addresses select 0,1,0,1,2,3,4,5.
//!    At 8 KiB, $1FE4–1FE7 select 0–3. The last index maps 1 KiB of RAM
//!    in place of low ROM. $1FE8–1FEB select one of four high RAM banks.
//!    This high RAM window operates independently of the low mapping.
//!    \[2]\[7]\[8] (consensus for E0 and 16 KiB E7; high, single-source
//!    (Stella) for the short E7 images).
//!
//! 4. **Address-only snooping and FE.** For UA, address masked by $1260
//!    equals $0220 (0) or $0240 (1). UASW reverses these selections. For
//!    0840, address masked by $1840 equals $0800 (0) or $0840 (1).
//!    For SB, A12=0 and A11=1 select a bank from low five bits (128 KiB)
//!    or six bits (256 KiB). For X07, address masked by $180F equal to
//!    $080D selects from A7–A4. Otherwise, when A12/A11/A7 are all zero
//!    and the bank is already 14 or 15, A6 selects between them. The real
//!    TIA/RIOT cycle still completes. For FE, a cycle at $01FE arms a
//!    one-cycle latch. Resolve the following cycle using the old mapping,
//!    then, if observed D7 and D6 are both high, set bank 0 if D5 is high
//!    or bank 1 if it is low. Any other byte keeps the bank. That cycle
//!    consumes the arm, even if its address is $01FE again.
//!    This captures target PCH in a JSR or stacked PCH in an RTS. The next
//!    cycle may be anywhere on the bus. Gopher2600 accepts only D7–D5
//!    values 111/110. MAME ignores the first $01FE during reset; Stella
//!    uses D5 alone, starts in bank 0 and its CPU does not perform that
//!    reset sequence. The reset bus cycles reach the latch here: with S
//!    at $00 the third one is $01FE, and the next byte is the low half of
//!    the vector. That byte is $00 in Decathlon, and its bank 1 has no
//!    valid vector, so $00 must not select bank 1 (U-1436).
//!    \[2]\[7]\[8] (consensus on FE's one-cycle delay and X07 decode;
//!    medium on FE's D7/D6 condition; high, single-source (Stella) on UA
//!    mirrors).
//!
//! 5. **Tigervision and its RAM extensions.** A 3F write in $0000–003F
//!    selects the lower 2 KiB ROM bank by data modulo bank count. The top
//!    2 KiB is the last ROM bank. MAME agrees on write-only decode but
//!    starts with the last ROM bank in both halves. Gopher2600 instead
//!    uses a passive low-to-high A12 edge after a cycle with A6 and A7
//!    low and derives the bank from the preceding cycle. Stella wins
//!    pending the board-level comparison in U-1437. For 3E, W $003F
//!    selects low ROM and W $003E selects one of 32 x 1 KiB RAM banks
//!    (D4–D0), with ROM held in the higher window. 3EX extends the RAM
//!    selector to a header-defined number of 1 KiB banks (1–256), equal
//!    to one plus the byte six bytes from the end of the image. For 3E+,
//!    both commands use
//!    D7–D6 to select a 1 KiB CPU segment in increasing address order,
//!    and D5–D0 to select a ROM or one of 64 x 512-byte RAM banks. The
//!    four segments can all be remapped. Initialize segment 3 to ROM
//!    bank 0; seed the others independently. When a ROM command requests
//!    an absent bank, Stella's shared selector wraps the overflow into
//!    RAM: index minus ROM-bank count, modulo RAM-bank count (U-1445).
//!    For 3E and 3EX, the RAM command always selects modulo RAM count.
//!    Switch writes also reach the TIA. \[2]\[7]\[8] (consensus for 3E/3E+
//!    port layouts; high, single-source (Stella) on 3F strobe and starting bank).
//!
//! 6. **FC, MDM and WD.** FC stages its bank selection: W $1FF8 sets
//!    a two-bit low part. W $1FF9 adds four times its byte to the staged
//!    index modulo bank count if that shift fits the image. Otherwise use
//!    the raw second byte modulo bank count. R $1FFC commits the index
//!    before returning data. At the pinned revision, the write path masks
//!    A12 before calling a selector that tests $1FFC, so only reads commit.
//!    A known static signature includes a write to that port, hence U-1441.
//!    MDM selects using A7–A0 anywhere in $0800–0BFF. A selection of
//!    128–255 also locks out subsequent selections, after committing the
//!    bank modulo bank count. The byte can address at most 256 banks.
//!    Start at bank 0 with lock clear on a fresh power-on. A WD read at
//!    $0030–003F saves the low address nibble and CPU time. Reduce the
//!    nibble modulo the ROM bank count (eight) when applying the layout.
//!    Commit on the first read cycle strictly more than three CPU cycles
//!    after the hotspot read, including a TIA-space read, before sourcing
//!    its data. Writes never commit the pending layout. An earlier hotspot
//!    read replaces the pending selection and timestamp. The sequence
//!    begins with a TIA read and uses the old ROM
//!    mapping through the three intervening cycles. The following lists
//!    ROM banks in ascending CPU address order for layouts 0 through 7.
//!
//!     ```text
//!     0  0 0 1 3     1  0 1 2 3     2  4 5 6 7     3  7 4 2 3
//!     4  0 0 6 7     5  0 1 7 6     6  2 3 4 5     7  6 0 5 1
//!     ```
//!
//!    WDSW's 8195-byte form swaps dump blocks 2 and 3 of the first 8 KiB;
//!    its last three bytes carry no mapped ROM. Gopher2600 models WD
//!    snooping both directions and a different time origin/layout 0.
//!    \[2]\[3]\[7] (high, single-source (Stella); U-1442).
//!
//! 7. **FA2 and `CompuMate`.** FA2 uses six banks in a 24 KiB file and
//!    seven in a 28 KiB file. A 29 or 32 KiB container places those seven
//!    banks at offsets 1024 through 29695. Stella wraps bank selection
//!    modulo six on the 24 KiB image; Gopher2600 leaves $1FFB inert there.
//!    With seven banks, any $1FF4 access triggers or polls an operation.
//!    RAM offset 255 requests read (1) or write (2) of all 256 bytes.
//!    A read at the hotspot takes D6 from busy status and the other bits
//!    from selected ROM. From the first access, budget 0.5 ms for reading
//!    or 101 ms for writing, using emulated time per D10. Completion at
//!    a poll clears the command byte. Persist guest flash through the
//!    host save mechanism. Error behavior is U-1443. CM uses SWCHA low
//!    two output bits to select its ROM bank. With SWCHA D4 high the whole
//!    window is ROM. D4 low maps upper 2 KiB RAM for reads; D5 high
//!    additionally enables writes. Lower 2 KiB always comes from ROM.
//!    Stella snoops writes to exactly $0280; an input on D7 carries the
//!    keyboard cassette signal. D5 resets the column counter, D6 advances
//!    it, with both operations in that order if asserted together. A D6
//!    transition in either direction on an SWCHA write also sends a cassette
//!    clock event timestamped at that CPU cycle.
//!    \[2]\[7]\[8] (high, single-source (Stella) on FA2 wrapping and
//!    flash status and CM banking; MAME only installs a ROM window for CM).
//!
//! 8. **4A50.** Treat a short image as mirrored to 128 KiB. Denote the
//!    lower 64 KiB ROM by L and upper 64 KiB by H. The four CPU windows are
//!    $1000–17FF (2 KiB slice of L or RAM), $1800–1DFF (first 1.5 KiB of a
//!    2 KiB slice of H or RAM), $1E00–1EFF (256-byte page of H or RAM), and
//!    $1F00–1FFF (final page of H). RAM, when selected, reads and writes
//!    at the same addresses. Reset selects offset zero for all movable
//!    windows, all in ROM. A console-space cycle with previous address in
//!    $0000–01FF or $1000–1FFF and previous D7–D5 = 011 can switch banks.
//!
//!     ```text
//!     Current A masked by   equals     Action (selector from current A)
//!     $0F00                 $0C00      high page H, A7–A0
//!     $0F00                 $0D00      high page RAM, A6–A0
//!     $0F40                 $0E00      low slice L, A4–A0
//!     $0F40                 $0E40      low slice RAM, A3–A0
//!     $0F40                 $0F00      middle slice H, A4–A0
//!     $0F50                 $0F40      middle slice RAM, A3–A0
//!     $0F00                 $0400      toggle low slice offset bit 11
//!     $0F00                 $0500      toggle low slice offset bit 12
//!     $0F00                 $0800      toggle middle slice offset bit 11
//!     $0F00                 $0900      toggle middle slice offset bit 12
//!     ```
//!
//!    With the same prior-cycle condition, a fixed-page access also
//!    replaces the high selection's bits 3–0 with A3 as bit 3 and A6–A4
//!    as bits 2–0, while keeping the memory type. Additionally, a decoded
//!    console-space access with A masked by $0F75 equal to $0074 or $0075
//!    selects high H or RAM respectively, using current D7–D0 or D6–D0.
//!    Console addresses with A masked by $0F7C equal to $0078 use D7–D4
//!    values 0,4,9,C to select low L, low RAM, middle H, or middle RAM.
//!    D3–D0 select the slice, with 16 added for middle H. Resolve the
//!    current operation against the mapping active at its data phase,
//!    then apply any decoded change before the following access. Stella
//!    explicitly dispatches this selector on console-space accesses, with
//!    a special fixed-page path; apply that decode (U-1444).
//!    \[2]\[13] (high, single-source (Stella) on emulated aliases).
//!
//! 9. **Multicart wrappers.** Stella names 2IN1, 4IN1, 8IN1, 16IN1, 32IN1,
//!    64IN1 and 128IN1. Recognize N equal contiguous slices of the image;
//!    ordinary total sizes in KiB are 4–64, 8–64, 16–64, 32–128,
//!    64–128, 128–256 and 256–512 respectively. A selected slice of up to
//!    2 KiB maps as 2K, 4 KiB as 4K, and 8/16/32/64/128 KiB is classified
//!    separately. Require exact divisibility and a supported slice size.
//!    No common in-game hotspot exists for the outer selection. Stella
//!    advances a host game index when loading; MAME models physical
//!    reset-cycling for 4IN1 (4 KiB), 8IN1 (F8 per 8 KiB slice), and
//!    32IN1 (mirrored 2 KiB). Start the host selector at slice 0 on a fresh
//!    mount and store its index in replayable media state. An explicit media
//!    selection sets the index. A host power cycle with the same multicart
//!    mounted advances the index once modulo N before booting the new slice.
//!    The Game Reset switch is a RIOT input and leaves it alone. For distinct
//!    menu and address-decoded multicarts use their own scheme (MDM, SB,
//!    X07, F0). \[2]\[3]\[8] (high, single-source (Stella) for image wrapper).
//!
//! 10. **DPC fetchers and random data.** Two 4 KiB program banks and an
//!     independent 2 KiB display ROM occupy the first 10 KiB. Ignore the
//!     permitted trailing 0–256 bytes. Each of eight fetchers has an
//!     11-bit down-counter, two 8-bit thresholds and a flag. At power-on
//!     all fetcher registers and flags are zero, music mode is off, and the
//!     PRNG seed is 1. On a fetcher register read, compare the
//!     pre-decrement low byte to top (set flag)
//!     and bottom (clear flag), with top taking priority on a tie. Use that
//!     flag for the selected function. Display index is 2047 minus the
//!     counter. The same read decrements the selected counter modulo 2048,
//!     except fetchers 5–7 in music mode. Top writes clear the flag. Low
//!     counter writes select the top value in music mode. High counter
//!     writes preserve the low bits and set music enable on fetchers 5–7.
//!     The PRNG shifts left in eight bits with the complement of the XOR
//!     of old bits 7,5,4,3 entering bit 0. With seed 1, the first clock
//!     produces 3. A $1070–1077 write reloads 1 after the access clock.
//!     The Stella profile clocks on cartridge writes, $1000–107F reads
//!     and last 64-byte program-page reads ($1FC0–1FFF). Ordinary program
//!     reads use Stella's direct ROM path and omit PRNG clocks. Its comment
//!     describes hardware clocking on every cartridge access. Gopher2600
//!     and MAME seed zero and implement more of the patent's graphics
//!     operations, including transformations in $1018–1037; Stella returns
//!     zero there. Draw-line movement is also outside Stella's subset.
//!     \[2]\[4]\[7]\[8]\[9] (high, single-source (Stella) on exact profile;
//!     U-1438 and U-1439).
//!
//! 11. **DPC music and audio path.** Music fetchers count with a separate
//!     oscillator. The default 20,000 Hz is an emulation profile, independent
//!     of the console master clock. Convert elapsed emulated time to whole
//!     oscillator clocks and carry the fractional remainder with an integer
//!     rational accumulator. Stella updates at a $1004–1007 read, retaining
//!     its phase across reads. For an enabled channel, decrement the low
//!     byte on that oscillator, wrapping in the range 0 through top, with
//!     top zero holding zero. Preserve the counter's upper three bits.
//!     For the updated low count, clear the gate at or below bottom, and
//!     set it above bottom through top. The amplitude nibble sums gated
//!     weights 4, 5 and 6 for fetchers 5, 6 and 7 respectively. The CPU
//!     reads this nibble and writes the TIA volume port (AUDV), making the
//!     TIA channel the DAC. The cartridge connector has no separate
//!     analog sound feed. A debugger audio stem may expose the DPC state,
//!     while canonical audio includes the sound once, through TIA.
//!
//!     Stella uses the oscillator whenever D4 is set for a music fetcher.
//!     Gopher2600 and MAME implement high-register D5 as oscillator select;
//!     Gopher2600 approximates 20 kHz at integer CPU-cycle intervals, MAME
//!     has a separate 18.4 kHz timer, and Crane's patent gives 42 kHz for a
//!     preferred embodiment. Use the Stella update profile, with the
//!     oscillators derived from guest time and the boot/reset phase stored.
//!     \[4]\[7]\[8]\[9]\[14] (high, single-source (Stella) on clock choice
//!     and sampling; U-1438).
//!
//! 12. **Supercharger mapper and BIOS.** Three banks of 2 KiB RAM and the
//!     2 KiB BIOS fill the two address windows as follows (0–2 are RAM).
//!
//!     ```text
//!      D4–D2       0       1       2       3       4       5       6       7
//!      Lower       2       0       2       0       2       1       2       1
//!      Upper       BIOS    BIOS    0       2       BIOS    BIOS    1       2
//!     ```
//!
//!     Power-on selects mode 0, write disabled, BIOS powered. Use the BIOS
//!     reset vector and execute the real 6507 loader. A read at $1000–10FF
//!     supplies the byte in A7–A0 when writes are disabled or no write is
//!     pending. With writes enabled, capturing a byte also arms a
//!     transaction. A CPU write in that range leaves the held byte and
//!     armed state alone, apart from address-transition accounting. This
//!     read-only latch follows MAME. Stella can latch on either direction.
//!     Count five changes of the physical address after the latch cycle,
//!     including A12=0 cycles and excluding repeated unchanged addresses.
//!     If the destination is mapped RAM and
//!     the cycle is a read, store the held byte before returning RAM data;
//!     otherwise the pending write expires. A destination in $1000–10FF does
//!     not latch its own address: Communist Mutants from Space (SHA-1
//!     9a113bacc576d1d1f80a26622359c49df97b16bc) clears $F000–F07F in a loop
//!     of two reads, and a latch there would write over the loop itself
//!     (high). Save the hold register, address
//!     history and phase. A $1FF8 access applies the held byte and cancels
//!     the pending write. A control read returns the byte from the old
//!     window before applying the new mapping, as in MAME. Stella applies
//!     the mapping first and reads from the new window.
//!
//!     A $1FF9 read cancels a pending write and supplies the sampled level
//!     in D0 (D7–D1 zero) when the powered BIOS is mapped. With upper RAM
//!     selected it is an ordinary RAM read, including ordinary delayed-write
//!     behavior. With the BIOS selected but powered off it returns $FF.
//!     This comparator gate follows the Cuttle Cart manual, with MAME's
//!     powered-off upper-window value. MAME's separately installed $1FF9
//!     handler actually returns the sampled bit regardless of the mapping
//!     or the power bit. Retain the five-transition MAME timing profile and
//!     latch D7–D5. Silicon pulse calibration, latch direction, control
//!     read ordering and tape gating remain open under U-1440.
//!     \[5]\[8]\[10]\[11] (high for control map, medium for timing and gating).
//!
//!     Recognize the 2048-byte BIOS by digest. MAME lists the NTSC SHA-1
//!     cd9d030a59f5bdcc88f1f80a6cc9fc2cd932f7db (CRC32 c3a3f073).
//!     Gopher2600 verifies NTSC MD5 4565c1a7abce773e53c75b35414adefd and
//!     PAL MD5 4a8c743396b8ad69d97e6fd3dd3e3132. PAL SHA-1 still needs
//!     independent confirmation for a SHA-1-only firmware registry.
//!     Select the ROM revision using console region. A missing matching
//!     BIOS is a firmware error. Byte size, archive name and embedded
//!     placeholders are insufficient firmware identity. \[5]\[7]\[8]
//!     (high for NTSC SHA-1/verifier values, U-1446).
//!
//! 13. **Supercharger tape and images.** Each bit is one complete bipolar
//!     period. A zero is the shorter period and a one is the longer period;
//!     maintain the same starting phase and send consecutive bits without
//!     gaps, most significant bit first per byte. The compatible manual
//!     suggests nominal cassette tones of 2.94 kHz for zero and 2.10 kHz
//!     for one, preceded by at least 0.1 s of clearing tone and roughly a
//!     second of alternating bits. MAME's synthesized .a26 waveform uses
//!     44,100 samples/s, 10 samples for zero and 15 for one, giving
//!     periods of 226.76 and 340.14 us (4410 and 2940 Hz). Its stream
//!     starts with one second of silence, 2755 pairs of (0,1), and (0,0)
//!     to end the leader. A duplicate leader pattern acts as the footer.
//!     Use that MAME waveform timing for synthesized media. A sign
//!     comparator supplies the input register; use an integer timebase
//!     and persist the tape cursor and fractional sample phase.
//!
//!     An .a26 load block is 8448 bytes. Payload pages occupy the beginning
//!     of the block, each 256 bytes. The conventional 6 KiB RAM area is
//!     followed by a reserved 2 KiB area, then a 256-byte header at $2000.
//!     The reserved area has no role as BIOS. Emit these eight header bytes
//!     in order: execution address low/high, control, page count, checksum,
//!     load ID, and loader progress pacing low/high. At $2010 and $2040
//!     are parallel page-map and checksum arrays. For each page from zero
//!     through count minus one, emit its map byte, checksum byte, then
//!     its 256 payload bytes. For AR, map bits 1–0 are destination RAM
//!     bank 0–2 and bits 4–2 are page 0–7. Validate the map before using it
//!     and take at most 24 pages per load. Both the header sum and each
//!     map/checksum/payload sum are $55 modulo 256. Preserve published
//!     checksums on transmission. Only pages present in the new load may
//!     overwrite RAM. Bare 6 KiB is a Stella convenience that needs a
//!     title-qualified header before synthesis (U-1447).
//!
//!     Multiload files concatenate complete blocks in tape order. The
//!     initial expected ID is normally 0. Later, the guest maps and powers
//!     the BIOS, keeps delay bits in RIOT RAM $80, writes the desired ID
//!     to RIOT RAM $FA, and jumps to $F800 (physical $1800). The BIOS
//!     waits for that ID, applies the decoded control and jumps to the
//!     requested start address. Treat the guest handoff as a transport
//!     cue. Play, rewind and choose the next load through `MediaControl`.
//!     Select by block position plus header ID, since several independent
//!     games on one tape image may all use ID zero. Dragonstomper's
//!     IDs are 0,4,5 and Survival Island's are 0,6,7. Party Mix uses 0
//!     for each of its three blocks. These were checked statically in
//!     the corpus, including their header and page checksums. For real
//!     .wav input, advance the recorded waveform under explicit tape
//!     control. Keep the general ROM scanner's RIFF/WAVE rejection.
//!
//!     MAME pairs a BIOS cartridge entry with a separate stopped cassette
//!     and accepts one 8448-byte .a26 load in its waveform reader. Extend
//!     that synthesis per block. Stella's binary AR path runs a stub and
//!     copies pages in bulk, as does Gopher2600 fast loading. Both also
//!     have separate sound-load modes with real firmware. Normal `TopEmu`
//!     AR uses the real loader for synthetic and recorded tapes under D7.
//!     \[5]\[7]\[8]\[10]\[12] (high for framing, medium for real tape
//!     thresholds and pending write behavior; U-1440, U-1447).
//!
//! 14. **Later CPU-assisted boards.** DPC+ adds an ARM-assisted driver
//!     with shared graphics and audio state. CDF, CDFJ and CDFJ+ use
//!     related ARM-driven data streams and coordination with the 6507.
//!     Stella exposes one CDF scheme and detects driver variants inside
//!     it; the catalogue can retain the more specific CDFJ/CDFJ+ labels.
//!     Phase 6 needs the Harmony/Melody `LPC210x` ARM7TDMI-S (`ARMv4T`, Thumb
//!     and the expected cartridge memory/timing model). ELF is a
//!     relocatable little-endian ARM object loaded with a cartridge bus
//!     service ABI. The reference baseline uses Cortex-M0 (ARMv6-M Thumb
//!     subset), while Phase 7 must qualify the Cortex-M ISA required by
//!     its chosen targets before promising broader Thumb-2 coverage.
//!     Recognize them and return a typed unsupported-scheme result until
//!     the necessary CPU path exists. DPC+, CDF, CDFJ and CDFJ+ run on
//!     the shared ARM7TDMI core (`top-arm`) since I-ARMCART (#420); the
//!     `tier1::arm` module header lists the readings. ELF still returns
//!     the typed result. \[3]\[7]\[12]\[15] (high).
//!
//! 15. **Identification order.** `TopEmu` resolves the explicit user choice,
//!     then full uncompressed SHA-1, then explicit mapper extension, then
//!     heuristics. The canonical suffix is a dot followed by the lowercased
//!     scheme ID, including any `+`. Compare the final extension
//!     case-insensitively and use the inner member's name for ZIPs.
//!     `AUTO` and `NONE` are metadata values. The generic cartridge
//!     extensions `.bin`, `.a26` and `.rom` provide no mapper hint.
//!     Accept these Stella mapper aliases:
//!
//!     ```text
//!     .03e    → 03E0          .084    → 0840          .0fa    → 0FA0
//!     .2n1    → 2IN1          .4n1    → 4IN1          .8n1    → 8IN1
//!     .16n, .16n1 → 16IN1    .32n, .32n1 → 32IN1    .64n, .64n1 → 64IN1
//!     .128, .128n1 → 128IN1   .3ep    → 3E+           .4a5    → 4A50
//!     .4ks    → 4KSC          .bfs    → BFSC          .dfs    → DFSC
//!     .dpp, .dpcp → DPC+     .e78, .e78k → E7       .efs    → EFSC
//!     .f4s    → F4SC          .f6s    → F6SC          .f8s    → F8SC
//!     .jan    → JANE          .tvb    → TVBOY
//!     ```
//!
//!     All other suffixes provide no mapper hint, including Stella's generic
//!     `.cu`. Route `.wav` to AR only through the explicit Supercharger
//!     tape path. Recognize `.mp3` as tape media there, returning an
//!     unsupported encoding error under D7's WAV-only scope. Exclude both
//!     audio extensions and RIFF/WAVE content from general cartridge
//!     scanning regardless of filename hints. If a forced decoder is
//!     unsupported, return `UnsupportedScheme`. If a supported forced
//!     type fails its register-map size or structure checks, return an
//!     invalid-image error without retrying heuristics.
//!
//!     Stella gives the final extension precedence over its MD5
//!     properties and offers an information mode that forces detection.
//!     Gopher2600 similarly accepts forced final extensions. MAME uses
//!     software list slot/RAM metadata and plain-ROM content probes, with
//!     a separate .a26 cassette extension on the AR cassette device.
//!     Preserve media identities for unsupported schemes and do not infer
//!     a large board from a digest of a prefix. \[3]\[5]\[7]\[8]\[12] (high).
//!
//! 16. **Stella size and signature probes.** On an unknown file apply
//!     structure gates for ELF and AR first. For fallback candidate order
//!     this is the reference behavior, with rare/out-of-phase IDs retained
//!     to distinguish them from supported boards. Validate the candidate's
//!     shape separately. Every instruction probe below refers to a literal
//!     6507 instruction byte sequence anywhere in the indicated image or
//!     range, with no control-flow proof. \[3] (high for reference behavior).
//!
//!     ```text
//!      Input size              First matching probe wins; final size fallback
//!      n*8448 B or 6144 B      AR (6144 + LDA $0CB8 is GL)
//!      Up to 2 KiB / mirror   CV, then 2K
//!      4 KiB                  CV / 4KSC / FC / GL, then 4K
//!      8 KiB                  F8SC / mirrored 4K / E0 / 3EX / 3E / 3F / UA / 0FA0 /
//!                             FE unless F8 signature / 0840 / E7 short / WD / FC / 03E0 / F8
//!      8195 B                 WDSW
//!      10240–10496 B          DPC
//!      12 KiB                 E7, else FA
//!      16 KiB                 F6SC / E7 / FC / 3EX / 3E / JANE, else F6
//!      24 or 28 KiB           DEVC or FA2
//!      29 KiB                 ARM loader prefix implies FA2, otherwise DPC+
//!      32 KiB                 CTY / CDF / DPC+ / F4SC / 3EX / 3E / 3F / BUS / FA2 / FC / F4
//!      60 KiB                 CTY, else Stella fallback F4
//!      64 KiB                 EFF / CDF / 3EX / 3E / 3F / 4A50 / EF(SC) / X07 / F0
//!      128 KiB                CDF / 3EX / 3E / DF(SC) / 3F / 4A50 / SB
//!      256 KiB                CDF / 3EX / 3E / BF(SC) / 3F / SB
//!      512 KiB                TVBOY / CDF / 3EX / 3E / 3F
//!      Other                  3EX / 3E / 3F if signature, else unresolved
//!     ```
//!
//!     Stella can override a size decision with TJ3E (3E+), MDMC in the
//!     first 8 KiB (MDM), or the `MovieCart` header. It falls back to 4K if
//!     nothing matches. For `TopEmu`, report a typed unresolved or invalid
//!     result if an unmatched image cannot be accepted as a flat ROM.
//!     Do not treat a switch instruction as a file header. Keep the
//!     reference tests for collision-prone signatures in this order.
//!
//!     SC inference compares bytes 0–127 to 128–255 within each 4 KiB
//!     bank. For standalone 4KSC require constant first 256 bytes and
//!     SC at the unused NMI vector. Plain 2K and 4K mirrored overdumps
//!     have identical halves. CV probes stores indexed to $F3FF,X or
//!     $F400,Y. For 3E look for STA $3E plus two STA $3F sequences.
//!     For 3F use two STA $3F sequences alone. For 3EX look for two
//!     ASCII 3EX markers. 4A50 has an unused NMI vector value $4A50 at
//!     file end minus six, or a reset target in a mirror of $1F00–1FFF
//!     starting with an absolute NOP to $6Exx/$6Fxx. For the latter,
//!     Stella interprets the 16-bit target directly as a file offset.
//!
//!     E0 probes absolute STA/LDA/NOP to $1FE0, STA to $5FE0, STA/LDA
//!     to $FFE9, and LDA to $FFED or $BFF3. E7 probes LDA $FFE2/$FFE5/
//!     $1FE5/$1FE7, NOP $1FE7, and STA $FFE7/$1FE7. On 8 KiB E7 the
//!     probes are LDA $FFE4/$FFE5/$FFE6. UA probes STA or LDA $0240,
//!     LDA $021F,X, BIT/STA/LDA $02C0, or two BIT $0FB0 sequences.
//!     0840 looks for two copies of a candidate switch instruction
//!     (LDA $0800/$0840 or BIT $0800), or two copies of NOP $0800 or
//!     $0FFF followed by JMP. F8 evidence is two STA $1FF9 or two
//!     STA $FFF9 sequences. FE probes JSR $D000 followed by DEC $C5,
//!     JSR $F8C3 followed by LDA $82, BNE with displacement -5 followed
//!     by JSR $FE73 or $FE68, or JSR $F000 followed by STY $D6.
//!     WD probes zero-page LDA $39
//!     followed by JMP. FC probes STA $1FF8 + two accumulator LSRs
//!     and absolute STA, STA $FFF8 + STA $FFFC, or STY $FFF9 +
//!     LDA $FFFC. X07 probes LDA or absolute NOP to $080D, $081D or
//!     $082D. A 128/256 KiB SB size fallback needs no code hit in
//!     Stella, although it has a helper for LDA $0800 with or without X.
//!
//!     Near the end of large images (last eight bytes), EFEF or EFSC,
//!     DFDF or DFSC, and BFBF or BFSC encode their respective schemes.
//!     LDA/NOP $1FE0 or $FFE0 is also EF evidence at 64 KiB, refined by
//!     the SC test.
//!     At 32 KiB, the FA2 test requires zero padding from 29 KiB to the
//!     end. At 29 KiB it searches the first KiB for either ARM loader
//!     word $E01FC1A0 or $E0028000 in little-endian order.
//!     Identify driver tags DPC+ (two hits) and CDF (three hits or PLUSCDFJ).
//!     Additional disambiguators are the explicit type for CM, known
//!     hashes for multicart layouts and subtype preferences. The fixed
//!     ARM ELF header identifies a relocatable little-endian ARM ELF32
//!     with enough bytes for its header. \[3]\[7] (high).
//!
//!     Retain these additional detector results as distinct scheme IDs.
//!     Return `UnsupportedScheme` until their board models are available.
//!     The probes are classification evidence, with the size gates shown
//!     here taken from the pinned detector. \[3]\[7] (high).
//!
//!     ```text
//!     03E0   8 KiB: ORA $03E0 then an absolute ORA opcode, or LDA $03E0 then absolute LDA.
//!     0FA0   8 KiB: BIT/STA/LDA $0FC0, or BIT $EFC0.
//!     GL     4 or 6 KiB: LDA $0CB8.
//!     JANE   16 KiB: LDA $FFF1 immediately followed by RTS.
//!     DEVC   24 or 28 KiB: LDA #$FD immediately followed by STA $08.
//!     BUS    32 KiB: at least two ASCII BUS markers.
//!     CTY    32 or 60 KiB: ASCII LENIN marker.
//!     EFF    64 KiB: EFFB in the last eight bytes, or all three probes
//!            NOP $FFE0, NOP $1FF0 and LDA $1FF4 anywhere in the image.
//!     TVBOY  512 KiB: STA ($82),Y immediately followed by JMP ($FFFC).
//!     WF8    8 KiB: explicit suffix or a known catalogue digest. Gopher2600 uses
//!            exact MD5 matches, with no general signature.
//!     MVC    Variable: ASCII MVC followed by a zero byte at offset 0 or 1.
//!            The image consists of 4 KiB fields, two fields per frame.
//!     ```
//!
//! 17. **Comparison detectors.** Gopher2600 checks ELF/ACE, embedded
//!     drivers, AR (including tape input), 3E+/3PO, then 3E before size
//!     cases. It recognizes 3E by STA $3E followed by LDA #0 and 3F by
//!     more than two STA $3F sequences. Its 8 KiB probes include hash
//!     matches for WF8 then 3F, E0, E7, WD, FE and UA before F8. E7 uses
//!     absolute LDA to the $1FE0–1FE7 and $FFE0–FFE7 mirrors. It checks
//!     DPC+ for a fixed little-endian $10ADAB1E loader marker at offset
//!     $20 plus two DPC+ hits. It searches only the first 2 KiB for
//!     PLUSCDFJ, CDFJ, or repeated versioned CDF tags; it detects FA2 by
//!     loader layout/size. It uses 10240/10495/10496 B for DPC, 12 KiB
//!     for FA, and defaults 16/32 KiB to F6/F4 after its probes. Large
//!     cases look for EF at 64 KiB, then DF/SB at 128 KiB or BF/SB at
//!     256 KiB. SB there requires the $0800 load signature. SC uses
//!     the mirrored-half test. Gopher2600 can report unrecognized.
//!
//!     MAME's loose-file probes use STA $FFF0 for DC; 3E and AR use
//!     small-ROM setup/bootstrap sequences. It shares the classic FE,
//!     E0, CV, E7 and UA opcode-pattern approach with Stella. FV and
//!     JVP have separate 8/16 KiB title patterns. Its 8 KiB 3F gate looks
//!     for both known immediate-bank stores to $3F. At 32 KiB and up
//!     it asks for repeated LDA #$0E / STA $3F sequences. For SC it
//!     checks the first 256 bytes match across all 4 KiB banks and
//!     the reset vector stays outside the SC page, or accepts known
//!     16 KiB game signatures. Its fallback table is 2/4 KiB flat,
//!     8 KiB F8, 10495/10496 B DPC, 12 KiB FA, 16 KiB F6, 32 KiB F4,
//!     64 KiB 32IN1 and 512 KiB 3F. The legacy F8-swapped hint recognizes
//!     the tail of an 8 KiB Snow White prototype and shares F8 handlers
//!     at this pin. It is distinct from Stella's data-bit Coleco WF8.
//!     \[7]\[8] (high for detector comparison).
//!
//! 18. **Catalogue and boot milestones.** The fact table in
//!     crates/top-cart/src/a2600_catalogue.tsv has one row per full SHA-1.
//!     There are 915 unique members in 910 archives across all three
//!     requested sets. Seven rows identify Kid Vid audio with no cartridge
//!     scheme. Use the per-field provenance and uncertainty marks. Explicit
//!     Stella properties took precedence, then MAME slot/region entries,
//!     then static classification. Controller fallback uses input polling
//!     signatures or tentative joystick defaults. Region tags and markets
//!     can imply different clocks and presentation and remain provisional.
//!     Historical Stella crop data is advisory, because its scanline origin
//!     and crop defaults are version-dependent. Use D4's adaptive crop
//!     where there is no absolute measurement. No title was executed for
//!     this classification pass. \[3]\[6]\[7]\[8]\[12]\[16] (mixed
//!     confidence by field; U-1448).
//!
//!     ```text
//!      Scheme   Suggested boot target                  SHA-1
//!      2K       3-D Tic-Tac-Toe (USA)                   21d983f2f52b84c22ecae84b0943678ae2c31c10
//!      4K       Adventure (USA)                         e07e48d463d30321239a8acc00c490f27f1f7422
//!      F8       Asteroids (Japan, USA)                  d68937e57a367e61eaa4b44550ae8b9d69456661
//!      F8SC     Stargate (USA)                          4f87be0ef16a1d0389226d1fbda9b4c16b06e13e
//!      F6       Commando (USA)                          68a7cb3ff847cd987a551f3dd9cda5f90ce0a3bf
//!      F6SC     Dig Dug (USA)                           79e746524520da546249149c33614fc23a4f2a51
//!      F4       AVGN K.O. Boxing (NTSC, Aftermarket)     bbcac5c5b2384ab6aa83574e6b9486c4b60822d4
//!      F4SC     Fatal Run (USA)                         59d004547e693aa05bb3333f055163ade2c9ea95
//!      FE       Robot Tank (USA)                        21a3ee57cb622f410ffd51986ab80acadb8d44b7
//!      FE       The Activision Decathlon (USA), reset    e0d47565df935c064bc4055636f37a0432ab3727
//!      E0       Gyruss (USA)                            4bd87ba8b3b6d7850e3ea41b4d494c3b12659f27
//!      E7       Bump 'n' Jump (USA)                     f3a61be1e29b42c0675db51c01f80852ad31d915
//!      E7       BurgerTime (USA, 12 KiB)                54a44dc9b2145f40bb7398e7d031ea4c8d091afe
//!      3F       Espial (USA)                            5db168bb450dc82f618dfa60b9f271ade3a057c7
//!      FA       Tunnel Runner (USA)                     fc1a0b58765a7dcbd8e33562e1074ddd9e0ac624
//!      UA       Funky Fish (USA prototype)               fba461d2a2d1395945806c883f4dca925712885e
//!      CV       MagiCard (USA)                          4c66b84ab0d25e46729bbcf23f985d59ca8520ad
//!      DPC      Pitfall II (USA)                        920cfbd517764ad3fa6a7425c031bd72dc7d927c
//!      AR       Phaser Patrol (USA)                    21c255e489d126475c3744cdd0d6e8a8e618e3eb
//!      AR       Dragonstomper (USA), next-load handoff   d0777b4572903756c25559538ecde1a301a0b003
//!      F0       MegaBoy                                46977baf0e1ee6124b524258879c46f80d624fae
//!      WDSW     Pursuit of the Pink Panther (bad dump)   b1d552d77add00d1e75af3f122cbcd9e547948fb
//!      FC       3-D Havoc (USA prototype)               ce616d66d4ed90ddc972ea22555df73f6b41af8c
//!      32IN1    32 in 1 Game Cartridge (Europe/Australia) 97ffc252438a5c9361096a1151bdbf79bd717cb3
//!     ```
//!
//!     MAME lists these independent milestone candidates outside the
//!     downloaded corpus: Boulder Dash demo v2 (3E)
//!     adcb4b38413ad6851a1562cacd376dbf25a4dd00, `CompuMate` NTSC (CM)
//!     1947b26419fadfc6b2c9b5d552fd3d2bd220bc61, Stella's Stocking 2008 (X07)
//!     4d9c06940754ba03e2eca2d88ea4201b8d9e7805, Bitcorp 4 Game in One (4IN1)
//!     b6193826df511f39077013369e625e56577f2f36, and 8 in 1 prototype (8IN1)
//!     c066942446c3fc7075ee8430a381d5da4adaec41. \[8] (medium, metadata).
//!
//!     No verified title SHA-1 was found for 0840, 3E+, 3EX, 4KSC, UASW,
//!     EF, EFSC, BF, BFSC, DF, DFSC, FA2, SB, 4A50, native WD, MDM, or
//!     2/16/64/128IN1 in the three sets. Start with a synthetic boot
//!     fixture per scheme, with a reset vector in the intended boot
//!     mapping and a unique payload in each bank. Exercise the last and
//!     first switch, dummy cycles, RAM aliasing and any special latch.
//!     Toyshop Trouble (4A50) and Homestar Runner (EF) are leads; Stella's
//!     Toyshop Trouble F8 emulator release uses another board. Use both
//!     native WD and WDSW normalization vectors even though the corpus
//!     carries only the WDSW dump. \[2]\[3]\[6]\[8]\[13] (U-1449).
//!
//! 19. **Implemented boards and the choices they rest on.** The code covers
//!     4KSC, 3E, 3EX, 3E+, EF/EFSC, DF/DFSC, BF/BFSC, F0, FC, MDM, SB, X07,
//!     FA2, CM, WD, WDSW, 4A50, DPC, DPC+, CDF, CDFJ, CDFJ+, AR and the seven
//!     multicart wrappers, besides the tier-1 boards. ELF still returns
//!     `UnsupportedScheme`. These readings fill places where notes 2 to 13
//!     leave room. None changes a stated rule.
//!
//!     - Start banks follow the table: EF 1, EFSC 15, DF and DFSC 15, BF 1,
//!       BFSC 15, F0 15, SB last, CM 3, all others 0. The SC variants put the
//!       128-byte RAM at $1000–10FF, so ROM starts at $1100 in every bank.
//!     - 3E decodes only W $003E and W $003F, with no TIA mirrors. 3F keeps
//!       its wider $0000–003F write decode. The 3E and 3EX low window is RAM
//!       read at $1000–13FF and written at $1400–17FF, the reverse of E7.
//!       The 3E+ window half read is the low 512 bytes, as in the table.
//!       3E+ boots with ROM bank 0 in segment 3 and each other segment on a
//!       ROM bank drawn from the D10 power-on byte stream.
//!     - FC `fits` means the byte shifted left by two is below the bank
//!       count. A write to $1FF9 stages `low + 4 * byte` in that case and the
//!       raw byte otherwise, both modulo the bank count. Writes never commit.
//!     - MDM decodes $0800–0BFF and SB $0800–0FFF, any address with A12
//!       low and the stated bits set. The MDM lock flag is part of the state.
//!     - A multicart runs the board its slice size names: 2 KiB flat 2K,
//!       4 KiB 4K, then 8, 16 and 32 KiB as F8, F6 and F4. Larger slices are
//!       not accepted. `Config::game` mounts the first slice. Each host power
//!       cycle advances it, and the index is saved with the other latches.
//!     - WD counts CPU cycles from power-on. A hotspot read at cycle t
//!       commits at the first later read at cycle t + 4 or beyond. A request
//!       that has expired is committed before a newer hotspot read is
//!       recorded. The 64-byte RAM ports overlay the first 128 bytes of
//!       window 0 in every layout, and the debugger lists the four ROM
//!       windows only. WDSW's `dump blocks` are the 1 KiB windows: blocks 2
//!       and 3 of the first 8 KiB trade places on load.
//!     - FA2 budgets are fixed CPU-cycle counts at the NTSC clock, 597 for a
//!       read and 120,512 for a write, so a PAL console takes about one per
//!       cent longer in real time. The first access to $1FF4 with a command
//!       in RAM offset 255 starts the clock, any access once it has run out
//!       completes the command and clears that byte, and a flash write copies
//!       the whole RAM, command byte included, before the clear. The flash
//!       is a 256-byte durable block that starts erased ($FF); wiring it to
//!       the host's save files is open. A six-bank image has no flash port.
//!     - CM models the SWCHA bank select and the RAM window only. The
//!       keyboard column counter and cassette clock of note 7 are not
//!       modelled. Power-on leaves the RAM unmapped and ROM in every window.
//!     - 4A50 applies the three console aliases ($0074, $0075 and $0078) on
//!       every console-space access, and the table and fixed-page decodes
//!       only after an arming cycle. RAM is 32 KiB, addressed in 2 KiB
//!       slices for the low and middle windows and 256-byte pages for the
//!       high window. A short image is mirrored to 128 KiB.
//!     - DPC keeps the first 10,240 bytes: banks 0 and 1 then the display
//!       ROM, which a fetcher addresses at 2047 minus its counter before the
//!       read decrements it. Bank 1 is
//!       mapped at power-on. Every access with A12 high that note 10 names
//!       clocks the generator before anything else happens: a read of
//!       $1000–1003 returns the value after that clock, and a write to
//!       $1070–1077 reseeds after it. Writes to $1078–107F and $1060–106F
//!       clock it and do nothing else. A read of $1040–107F returns the
//!       resolved bus value, and a write of $1080 and up changes nothing but
//!       the generator.
//!     - Every read of $1008–103F updates its fetcher's flag from the
//!       pre-decrement low byte and then decrements the counter, including
//!       the zero functions of $1018–1037, which return zero. A fetcher in
//!       music mode keeps its counter. The gate of note 11 is that same flag
//!       bit: a top write clears it, and the oscillator sets and clears it.
//!       The amplitude nibble sums the gates of the fetchers whose music
//!       mode is on. D4 of a high-counter write sets or clears the mode of
//!       fetchers 5 to 7, and a low-counter write in music mode loads the
//!       top value rather than the data byte.
//!     - The oscillator runs on guest time. The board hook `clock` gives each
//!       cycle's master-clock tick and the console's tick rate before the
//!       cycle starts. A $1004–1007 read converts the ticks since the last
//!       one into whole clocks at 20,000 Hz and keeps the remainder in the
//!       cartridge state, in ticks times hertz, so any split of the same
//!       elapsed time gives the same counters. A debugger peek runs nothing.
//!       The cartridge chunk `A26C` is version 6 (ARM boards add the music, register,
//!       stall and debugger state of the `tier1::arm` module). Version 5 holds fetcher registers, flags,
//!       music modes, generator, last update tick and the remainder.
//!     - AR needs two media the generic constructors cannot supply, so they
//!       refuse it with a missing-firmware error. `Mapper::supercharger` takes
//!       the 2,048-byte BIOS, whose digest the host has already checked against
//!       the firmware catalogue, and the cassette. The board keeps no state
//!       beside the shared cartridge latches, so the `A26C` layout is unchanged.
//!       Power-on is mode 0, writes disabled, the BIOS powered and a zero held
//!       byte (the BIOS always latches before it commits). RAM starts from the
//!       seed. D7–D5 of the control byte are stored and not used (U-1440). A
//!       powered-off BIOS reads $FF across the whole upper window, a rule the
//!       notes give only for $1FF9.
//!     - The held byte is the low address byte of a read in $1000–10FF. It is
//!       captured when writes are disabled or no write is pending, and with
//!       writes enabled the capture arms the transaction. The latching cycle
//!       itself does not count. The transaction lands on the fifth cycle whose
//!       address differs from the one before it, and only if that cycle is a
//!       read of mapped RAM, which stores the held byte before it returns the
//!       RAM data. That read captures nothing, also in $1000–10FF. Any other
//!       fifth cycle lets it expire, and a $1FF8 access or
//!       a $1FF9 read with the BIOS mapped cancels it earlier. With upper RAM
//!       mapped a $1FF9 read is an ordinary RAM cycle: it counts, and it can
//!       be the destination. A $1FF8 access applies the held byte after the
//!       old window answered, whatever its direction.
//!     - The comparator is the level of the tape sample under the head. A deck
//!       that is stopped, or past the end of its tape, delivers no signal and
//!       reads low, and a deck that reaches the end keeps its play state
//!       (U-1447 leaves the boundary open). The sample is the anchor sample plus the whole samples in
//!       the ticks since the anchor, taken from the anchor each time, so any
//!       split of the same elapsed time reads the same level. A debugger peek of
//!       $1FF9 reports the level at the last bus cycle.
//!     - A synthesized `.a26` tape sends, per load, one second of silence, the
//!       leader, the eight header bytes, each page as map byte, checksum byte
//!       and 256 payload bytes, and the leader again. A bit is high for half
//!       its samples (rounded down) then low. The header sum covers all eight
//!       header bytes. A page map byte has bits 7–5 clear and a bank of 0 to
//!       2, and a load has 1 to 24 pages. An image that is not whole loads,
//!       including a bare 6 KiB payload, is refused (U-1447). A `.wav` tape
//!       takes 8 or 16-bit one-channel PCM and is one load.
//!     - The deck keys Play, Stop, Rewind and Cue (a load by position in file
//!       order) are console-switch inputs stamped at their tick, so movies and
//!       netplay carry them. Rewind and Cue stop the deck. A power cycle leaves
//!       the cassette where it is. The guest's jump to $F800 with the powered
//!       BIOS mapped counts as a loader entry the host can poll, with the load
//!       ID the guest left in RIOT RAM $FA. A boot that enters the loader at
//!       $F800 counts too. A `.mp3` has no tape variant and is refused as not
//!       a recording.
//!     - The cassette and the BIOS enter the state identity as one manifest
//!       hash. Fast load, which replaces the loader's work, is an option of
//!       the console, off by default: note 20 is its contract and its
//!       implementation paragraph says what the code does.
//!
//! 20. **Supercharger finished load and fast load.** This note is the
//!     contract for the machine-altering option "fast tape load" of ADR-0020
//!     ("Options and claims") and for issue #1098. It says what the BIOS loader
//!     has done to the machine at the moment it hands over, so that a
//!     replacement can leave the same state without running the loader or the
//!     tape. Provenance: the author of this note read the NTSC BIOS (note 12
//!     digest) statically, never ran it and reproduces none of its bytes. An
//!     implementer needs neither the BIOS source nor any emulator's. BIOS
//!     addresses are CPU addresses in $F800–FFFF and are given only to cite.
//!     Tags: \[17] Starpath developer notes (official, second-hand
//!     transcription), \[18] the 8,448-byte layout (single-source), \[19] the
//!     BIOS reading (high where it states a fixed instruction path, medium
//!     where the path depends on tape data), \[5]\[7]\[8] the emulators.
//!
//!     **Entries.** The loader has two documented entries. A guest's
//!     `JMP $F800` is "press play": the BIOS masks RIOT RAM $80 to D7–D5
//!     itself, then shows its prompt and waits for the tape. `JMP $F80A` is
//!     "rewind tape": it does not mask $80, which the guest must have done
//!     (\[17] "MULTILOAD FORMATS"; \[19] at $F800 and $F80A; high). The
//!     reset vector of the BIOS points at its power-on test, which zeroes RIOT
//!     RAM and the TIA registers, calibrates the write delay (U-3102), then
//!     falls into $F80A (\[19]; high). Note 19's loader cue counts only an
//!     opcode fetch at $1800, so it sees neither a first load nor a `JMP $F80A`.
//!     The fast load therefore has its own trigger, evaluated before every
//!     opcode fetch and independent of that cue, which stays as it is. A first
//!     load is the first opcode fetch at the BIOS reset-vector target after
//!     power-on (the target is read from the BIOS image, $FDC1 in the NTSC
//!     image), with the BIOS mapped and powered. A multi-load is an opcode
//!     fetch at $1800 or $180A with the BIOS mapped in the upper window and
//!     powered, taken at the instruction boundary before the fetch. The wanted
//!     load ID is the byte in RIOT RAM $FA at that moment: the BIOS compares
//!     every header ID with it and nothing is found to write $FA before the
//!     handoff stub does (\[19]; medium, a static search). \[17] asks the guest to keep its stack
//!     pointer above $FD at the jump, because the BIOS's first call pushes on
//!     the guest's stack before it resets S. A first load wants ID 0, because
//!     the power-on test cleared $FA.
//!
//!     **The handoff instant.** The loader ends with a jump to RIOT RAM $FA
//!     (BIOS $FA1A, \[7] `bios.go:148`, \[19]). The contract below is the
//!     machine state at the first opcode fetch of $00FA, after the preceding
//!     instruction has completed. A fast load applies it at one instruction
//!     boundary, as a function of the machine state at the trigger, the
//!     selected load and the session seed. It charges the guest no cycles for
//!     the skipped time and never reads host time.
//!
//!     **6507 registers at $00FA** (\[17] "REGISTERS"; \[19]). PC $00FA, X $FF,
//!     Y $00, S $FF and V clear (high; the loader resets S, so the guest's
//!     stack contents are lost). D clear and I set on a first load, because the
//!     power-on path executes CLD and SEI. A multi-load leaves D and I as the
//!     guest had them, and the loader's arithmetic needs D clear (medium; a
//!     6507 has no interrupt pin, so only PHP can see I). A is an arbitrary
//!     byte that Starpath's notes call a random-number seed. By a static
//!     reading it is the completion screen's frame counter, and the loader
//!     draws that screen until it has gone five frames without recognising
//!     tape signal, so the value follows the tape's trailing signal (medium;
//!     U-3103). Stella randomises it. The fast load draws A from the session
//!     seed (ADR-0020, D10) unless the differential run of the test plan below
//!     shows a rule. Do not set N, Z or C: the first instruction of the stub,
//!     below, compares A with the byte at the control hotspot and sets them.
//!
//!     **RIOT RAM at $00FA** (\[17] "MEMORY": "$81–$9D zeroed", $FA–$FF as
//!     below; \[19]; \[7] `fastload.go:197–221`; \[5] `CartAR.cxx:471–473`):
//!
//!     ```text
//!      $80         final control byte: header control byte OR the delay bits;
//!                  the delay bits are D7–D5 of $80 on entry (first load: the
//!                  calibrated value, U-3102)
//!      $81–$9D     zero (Gopher2600 clears $82–$9D only)
//!      $9E–$F9     multi-load: untouched; first load: zero
//!      $FA–$FD     the instructions CMP $FFF8 then the opcode of JMP absolute
//!      $FE, $FF    execution address low and high, header bytes 0 and 1
//!     ```
//!
//!     The BIOS writes the execution address by pushing it, so it appears at
//!     $01FE and $01FF, which are the same RAM bytes as $FE and $FF (RIOT RAM
//!     is mirrored through the stack page, \[1]); S $FF is consistent with that. The
//!     stub is `CMP $FFF8`, not `LDA` as the Starpath transcription says: that
//!     is what the BIOS holds and what Gopher2600 pokes, and `LDA` would
//!     replace A (high; \[19], \[7] `fastload.go:211–221`). Nothing else in
//!     RIOT RAM changes: the loader's own stack use and variables fall inside
//!     $81–$9D and $FA–$FF (medium, static; the differential run checks it). A
//!     first load clears the rest because the power-on test zeroes the whole
//!     RIOT RAM and the BIOS zeroes $81–$FF again (\[19]; high). A multi-load
//!     keeps the guest's variables, so a title may keep state across loads.
//!     The BIOS was not found to write SWACNT or SWBCNT, so the RIOT port
//!     directions stay as at power-on (medium, \[19], a static search).
//!
//!     **Mapper and RAM at $00FA.** Control: D7–D5 delay bits only, so mode 0
//!     (RAM bank 2 in the lower window, the BIOS in the upper window), writes
//!     disabled, BIOS powered. The held byte is the final control byte, the
//!     same as $80, with no write pending, because the BIOS last read the
//!     latch range to put it there and no read of $1000–10FF was found in its
//!     completion frames (\[19]; medium, a static search). The stub's compare then reads $FFF8, which
//!     applies the held byte, so the guest starts with the header's mode,
//!     write enable and BIOS power as in \[17], \[18]. Under the old-window rule
//!     of note 12 the compare reads from the BIOS in the upper window, so
//!     N, Z and C are those of A against that BIOS byte, a fixed value for the
//!     NTSC image (U-1440 stays open on which window answers). The fast load
//!     should therefore set the state above and let the 6507 execute the stub
//!     through the normal bus, as Gopher2600's full bootstrap does
//!     (`fastload.go:156,226–237`, not its shortcut). If an implementation
//!     skips the stub it must set the held byte, address history, control,
//!     the three flags and cycle counts as the stub would. RAM: each page of
//!     the selected load goes to the bank and page of its map byte (note 13) in
//!     tape order, so a duplicate page overwrites an earlier one. A
//!     load writes only its own pages. Other pages hold what they held, with
//!     two exceptions (U-3100). The loader draws its star field in page 7 of the
//!     bank that the loader's own entry control puts in the lower window (RAM
//!     bank 0, whatever the handoff mapping is) every time it is entered,
//!     so that page is overwritten on a multi-load too unless the load
//!     rewrites it (\[17] "MEMORY"; \[19]; medium-high). The first-load power-on
//!     test also writes pages 1–7 of each bank, so those pages are not
//!     seed-random after a first load (\[19]; medium). Stella, Gopher2600 and
//!     MAME model neither effect (high).
//!
//!     **TIA and RIOT at $00FA** (\[19]; high unless noted). The loader's last
//!     act before the stub is to write zero to TIA $04–$2C once, in descending
//!     address order. That clears sizes, colours, playfield, reflect, both
//!     audio channels, graphics, enables, motion, vertical delays and missile
//!     reset flags. Those writes are the strobes too: in that order CXCLR (so
//!     no collisions are latched), HMCLR, HMOVE, and last the position resets
//!     of the missiles, ball and players, one write each. The picture and the sound are therefore off and
//!     silent. VSYNC and VBLANK are left as the last frame wrote them: both off
//!     (medium). Object positions come from the instant of those strobes and
//!     the beam phase (U-3101). The timer runs in the 64-cycle divider, its
//!     expiry flag clear, with `INTIM` near $0A and about 31 cycles left in the
//!     current interval (\[7] `fastload.go:239–244`; medium; a static count of
//!     the BIOS agrees within a count, \[19]). Gopher2600 resets only vertical
//!     delay, sizes and ball motion and leaves $81 untouched (\[7]
//!     `fastload.go:246–261`); that is a subset, not a contract.
//!
//!     **First load against multi-load.** Differences that a game can see:
//!
//!     ```text
//!                       first load                   multi-load
//!      RIOT RAM         all zero but $80, $FA–$FF    only $81–$9D, $FA–$FF change
//!      $80 delay bits   calibrated (U-3102)          kept from entry
//!      RAM pages        test residue, then the load  guest's RAM, star page, load
//!      I flag           set                          as the guest left it
//!      wanted ID        0                            RIOT RAM $FA
//!      tape             user cues the load           scan forward, below
//!     ```
//!
//!     **Load selection.** A fast load takes the wanted ID, then scans the
//!     tape's loads forward from the deck position (the cursor), as the BIOS
//!     does with the signal
//!     (\[19]; high). A load whose ID is lower is skipped without writing RAM.
//!     The first whose ID equals the wanted ID is selected. A load whose ID is
//!     higher makes the real loader abandon the attempt and wait to be rewound,
//!     so the fast load declines and the real loader runs. A first load starts
//!     at the load the user cued and needs ID 0. Before any RAM write, header
//!     and page checksums must hold (note 13). The real loader refuses a bad
//!     block and restarts; the fast load must decline and not repair it, which
//!     is what the fast loads of the references do differently: Gopher2600
//!     silently rewrites bad checksums (\[7] `fastload.go:116–119`; high) and
//!     Stella reports them and loads on (\[5] `CartAR.cxx:430–457`; high). A
//!     page map byte whose bank is 3 is refused, as the tape synthesis of note
//!     19 does, so the fast load declines it. The BIOS has the same control
//!     entry for bank 3 as for bank 2 and would write bank 2 (\[19]; medium).
//!     After a fast load the deck position is the end of the consumed load
//!     (U-3105): a later multi-load scans on from there, and a Cue puts the
//!     position back at the start of the cued load. The cassette latches of
//!     note 19 hold the consumed load's index in `seg[0]`. The entry the fast
//!     load consumed does not increment the cue counter `seg[1]`, so the host
//!     is not asked to offer a load and nothing else records the event; an
//!     entry the fast load declines counts as before.
//!
//!     **What a fast load must reproduce and what it may skip.** Reproduce
//!     everything above that a program can read: the registers, RIOT RAM
//!     contents, the stub, RAM and control state, TIA register state and
//!     collision latches, the timer, the beam phase and the residue pages. The
//!     tape timeline, the BIOS screens and progress bars, the loading sound and
//!     the elapsed guest time may be skipped. The 6507 state after the skip
//!     cannot carry anything that depended on them. A title that measures time
//!     since power-on sees a shorter boot, which is unavoidable and belongs to
//!     the machine-altering class. Stella exposes a "fast BIOS" that only skips
//!     the progress bars (`CartAR.cxx:399`).
//!
//!     **Identity, savestates, rewind, movies and claims** (ADR-0020
//!     "Options and claims", "Power, input and identity", the determinism
//!     rules; ADR-0005 §§10.3 and 10.5). Fast load is machine-altering. It is
//!     recorded in the identity with the other machine-altering settings, so a
//!     savestate, a movie and a netplay session made with it never match one
//!     made without it. The identity is fixed at power-on and power is the
//!     only reset, so changing the option means a power cycle and a new
//!     identity. Hardcore, Ranked and Verify refuse the option, and the
//!     machine-altering entries of an epoch are empty. Entering a claim with
//!     the option on, or turning it on while a claim is held, is refused. The
//!     state after a fast load is ordinary machine state (RIOT RAM, TIA and
//!     RIOT, CPU, mapper and RAM) plus the cassette fields of note 19, so a
//!     savestate holds no marker of it. The trigger is a function of state
//!     already in the savestate, so any cut before the trigger, a rewind slot
//!     or a loaded state reproduces the same fast load, and a rewind across it
//!     restores the state before it exactly. A movie replays it from the
//!     recorded deck operations (cue, play, stop) and the seed, without a
//!     second record. Any extra state the implementation adds to the cartridge
//!     chunk follows the append-only rule (bump the `A26C` version, update
//!     `schemas/a2600.lock` and `standalone_ids.rs`).
//!
//!     **Tests.** (1) A media-gated differential test (`#[ignore]`, real BIOS
//!     fetched per task, nothing committed): for synthesised loads of 24
//!     pages, fewer than 24 pages, each map mode, and multi-loads with IDs 0,
//!     4, 5 including skip and a higher ID, run the real loader to the first
//!     fetch of $00FA, snapshot the machine, run the fast load from the same
//!     power-on state and compare. Equal: registers but A and flags, RIOT RAM,
//!     RAM, control, held byte, TIA registers and collision latches. Equal
//!     where U-3101 and U-3100 fix them: timer, beam phase and residue pages.
//!     Free: A, N, Z, C and the elapsed time. Checked: V, D and I as above. (2) Pure tests of the state
//!     function without BIOS: the zero-page table, the stub, a multi-load
//!     keeping $9E–$F9, a first load zeroing them, unwritten pages left alone,
//!     checksum failure declining, ID selection. (3) Identity and claim tests:
//!     the option changes the identity; a claim refuses it; with it off the
//!     machine and its hashes are unchanged. (4) Rewind and movie tests: a
//!     rewind across the fast load and a replayed movie reproduce every
//!     per-cut hash. The unknowns that bind the numbers are U-3100 to U-3105.
//!
//!     **Implementation (issue #1098).** The option is `Config::fast_tape_load`
//!     of `top-core`. With it off nothing about the console, its state or its
//!     identity changes. With it on the identity carries one extra field, so no
//!     state, movie or session of the one is accepted by the other. The code
//!     keeps note 20's contract and fills these places:
//!
//!     - *Where it runs.* The console checks the trigger once per instruction
//!       boundary, after the previous cycle has retired and before the next
//!       opcode fetch is granted, so the trigger fetch never reaches the bus
//!       and the cue counter does not see it. The check lives in a separate
//!       copy of the render loop that only a Supercharger on an NTSC console
//!       with the option on runs; every other console runs the loop it always
//!       did. A PAL or SECAM console with the option on keeps the real loader
//!       (U-3104) and records the option in its identity all the same. The
//!       chips are run up to the boundary first, so the effect does not
//!       depend on how a run was cut.
//!     - *When it stands aside.* The trigger is not taken while the 6507 is
//!       mid-instruction, in a reset or interrupt entry or held by WSYNC. A
//!       TIA write in flight does not stand in its way: the TIA is run up to
//!       the boundary first, which applies the write, and the loader's own
//!       writes supersede it, so a cut cannot change the decision. The fast
//!       load declines (the real loader runs) for a
//!       recording, a load that is not ahead of the head, a higher ID, a bad
//!       header, a bad page checksum, bits 7–5 set in a map byte and a map
//!       byte of bank 3. A decline changes nothing. The first load is
//!       whichever fetch at the reset target finds the BIOS mapped, so a
//!       declined attempt repeats at the next one; likewise a loader entry.
//!     - *Selection.* The head is the deck position at the trigger: where it
//!       was cued or left, advanced by the ticks since it was set playing. A
//!       load is ahead of it while the head has not passed the load's
//!       lead-in, which is one second after the load's start. The scan runs in
//!       file order without wrapping, takes the first load whose ID is not
//!       below the wanted one, and uses it only if the ID is equal. A first
//!       load wants ID 0.
//!     - *The cassette.* After a fast load `seg[0]` holds the consumed load,
//!       the head stands at the next load's start (the end of the tape after
//!       the last), the deck keeps its Play or Stop state and `seg[1]` is not
//!       touched (U-3105).
//!     - *The cartridge.* Each page is written in tape order. The control
//!       register holds the delay bits of the final control byte and the held
//!       byte holds all of it, with no write pending and the address history
//!       at `$1A1C`, the high operand byte of the loader's final jump (U-3106).
//!       Pages a load does not supply keep their bytes. After a first load the
//!       real loader leaves its power-on test's pattern in pages 1–7 of each
//!       bank and the star field in page 7 of bank 0, which the differential
//!       test measured and the fast load does not write. After a later load
//!       the pages keep the guest's bytes, which differs from the real loader
//!       only in the star-field page, rewritten on every entry and not
//!       isolated by the test (U-3100).
//!     - *RIOT.* RAM is written as the table above says. The timer is loaded
//!       in the 64-cycle divider and clocked 33 cycles, which leaves `INTIM`
//!       at `$0A` with 32 cycles of its interval and the expiry flag clear,
//!       and 31 after the fetch of the stub's first opcode, as the real loader
//!       leaves it (U-3101). The port registers and PA7 are not touched.
//!     - *TIA.* Zero is written to `$2C` down to `$04` in one instant, each
//!       write taking effect at once, so every position reset takes the beam
//!       position of the handoff and nothing is in flight afterwards. Audio
//!       registers are zeroed the same way, and the mixer falls silent at its
//!       next closure (U-3101). VSYNC and VBLANK are left alone.
//!     - *The 6507.* PC, X, Y and S as the note says. V is cleared. A first
//!       load sets I and clears D. A later load leaves D and I as they were.
//!       N, Z and C stay as they were for the stub to overwrite. A is `$62`,
//!       which the real loader leaves after every tape a fast load can read
//!       (U-3103). The first load's delay bits are `$60` (U-3102).
//!
//!     The differential test is `the_real_bios_and_the_fast_load_leave_the_same_state`
//!     in `top-core` (media-gated, `#[ignore]`). It asserts what the note
//!     calls equal, with the timer, the accumulator and the delay bits now
//!     included, for 24 pages, 5 pages, each control mode and multi-loads with
//!     IDs 0, 4 and 5, in order and skipping 4. It prints the RAM residue per
//!     page for U-3100.
//!
//!     **Divergences from the references.** Stella's stub copies a load on a
//!     read of a hotspot at $1850 and takes the load number from $80
//!     (\[5] `CartAR.cxx:202–205`; high); the real BIOS compares against $FA (\[19],
//!     \[7]). Stella
//!     pokes $80 with the header control and $FE/$FF with the address
//!     (`CartAR.cxx:471–473`) and agrees with the BIOS there. Gopher2600
//!     applies the control through the stub, clears $82–$9D only, resets a
//!     partial TIA subset and does not zero the rest of RIOT RAM on a first
//!     load. MAME has no fast
//!     load. This note follows the BIOS reading wherever they differ, and the
//!     differential test is the arbiter.
//!
//! # Known unknowns
//!
//! - U-1435 — Physical power-on bank/volatile state and write-port bus capture.
//! - U-1436 — FE reset trigger and Decathlon recovery on the actual 6507 bus.
//! - U-1437 — 3F latch strobe and behavior on dummy reads and TIA mirrors.
//! - U-1438 — DPC oscillator frequency, phase and PRNG clock/reset.
//! - U-1439 — DPC unused graphics transforms and draw-line arithmetic.
//! - U-1440 — AR calibrated delay, comparator gating and RAM destination cycle.
//! - U-1441 — FC commit on writes and out-of-range latch behavior.
//! - U-1442 — WD delay, selector 0 and access direction on a production board.
//! - U-1443 — FA2 flash fault/status semantics and completion timing.
//! - U-1444 — 4A50 board revisions and console-space decode mirrors.
//! - U-1445 — Absent-bank selections for 3E-family boards.
//! - U-1446 — PAL Supercharger BIOS SHA-1 and other BIOS revisions.
//! - U-1447 — Headerless AR conversion and transport behavior at tape boundaries.
//! - U-1448 — Per-digest controller, clock/display and visible window evidence.
//! - U-1449 — Boot milestone hashes for schemes absent from the corpus.
//! - U-1459 — Padding and mirroring for non-power-of-two CV images.
//! - U-3100 — Supercharger RAM the loader leaves outside the pages a load supplies.
//! - U-3101 — RIOT timer and TIA phase at the loader handoff.
//! - U-3102 — Write-pulse delay bits the loader calibrates.
//! - U-3103 — Accumulator, flags and completion-frame count at the handoff.
//! - U-3104 — Supercharger finished-load state of the PAL BIOS.
//! - U-3105 — Tape deck state after a fast load.
//! - U-3106 — Cartridge address history at the loader handoff.
//!
//! # References
//!
//! 1. Atari, *2600/2600A VCS Domestic Field Service Manual*, FD100133
//!    Rev. 02, connector signal tables and system schematics (official).
//!    <https://www.atarimania.com/2600/files/vcs_domestic_field_service_manual.pdf>.
//!    See Atari Compendium VCS cartridge pinout for the connector table
//!    <https://www.ataricompendium.com/faq/faq.html>.
//! 2. Stella team, mapper behavior, commit
//!    [d3b63f664e7a9ea77f19bd7d568ac2fef88d0137][stella].
//!    Files below are in src/emucore/ at this pin.
//!    `Cart.cxx:30–38,109–145,332–365`; `CartEnhanced.cxx:26–159,166–248`,
//!    255–339 and `CartEnhanced.hxx:321–347`; `System.hxx:53–66`.
//!    `Cart2K.cxx:22–56`; `CartCV.cxx:22–76`; `Cart4KSC.cxx:21–27`;
//!    `CartF8.cxx:27–45` and `CartF8.hxx:73–78`; `CartF6.cxx:28–39`;
//!    `CartF4.cxx:28–39`; `CartFA.cxx:27–44` and `CartFA.hxx:78–87`;
//!    `CartF0.cxx:27–39` and `CartF0.hxx:73–77`; `CartEF.cxx:32–47` and
//!    `CartEF.hxx:81–86`; `CartBF.cxx:28–44` and `CartBF.hxx:76–81`;
//!    `CartDF.cxx:26–42` and `CartDF.hxx:76–81`; `CartEFSC.hxx:69–79`;
//!    `CartBFSC.hxx:68–78`; `CartDFSC.cxx:21–28`.
//!    `CartE0.cxx:22–70`; `CartE7.cxx:30–79,119–248,259–310`;
//!    `CartFE.cxx:31–104`; `Cart3F.cxx:22–52`; `Cart3E.cxx:23–85` and
//!    `Cart3E.hxx:130–139`; `Cart3EX.cxx:21–29`; `Cart3EPlus.cxx:22–58`;
//!    `CartUA.cxx:32–112`; `Cart0840.cxx:31–99`; `CartSB.cxx:32–97` and
//!    `CartSB.hxx:103–107`; `CartX07.cxx:31–88`; `CartFC.cxx:21–77`;
//!    `CartMDM.cxx:22–101`; `CartWD.cxx:24–115` and `CartWD.hxx:173–200`;
//!    `CartFA2.cxx:22–67,77–152` and `CartFA2.hxx:105–113`;
//!    `CartCM.cxx:23–107,127–179` and `CartCM.hxx:34–68`;
//!    `Cart4A50.cxx:24–185,258–324` and `Cart4A50.hxx:180–224`.
//! 3. Stella team, scheme IDs, size selection and signatures, same [pin][stella].
//!    `src/emucore/Bankswitch.hxx:39–143,151–216,269–413`;
//!    `src/emucore/CartDetector.cxx:28–198,202–360,364–789`;
//!    `src/emucore/CartCreator.cxx:94–150,169–198,505–595`;
//!    `src/emucore/CartMVC.hxx:45–48`;
//!    `src/common/bspf.hxx:546–578`. [Stella user guide][stella-guide],
//!    bankswitch extensions and ROM properties.
//! 4. Stella team, DPC, same [pin][stella].
//!    `src/emucore/CartDPC.cxx:24–133,139–247,251–335`;
//!    `src/emucore/CartDPC.hxx:45–51,165–181`;
//!    `src/common/AudioSettings.hxx:52–65`.
//! 5. Stella team, AR loader, same [pin][stella].
//!    `src/emucore/CartAR.cxx:40–126,143–218,224–320,416–480`;
//!    `src/emucore/CartCreator.cxx:372–427,510–512`; `CartAR.cxx:91–110,202–205,389–414,419–481`;
//!    `src/emucore/CartAR.hxx:60–72`.
//! 6. Stella team, catalogue properties, same [pin][stella].
//!    `src/emucore/DefProps.hxx:30–3825`; `src/emucore/Props.hxx:183–247`;
//!    `src/emucore/PropsSet.cxx:40–123`; `src/emucore/Console.cxx:152–207`,
//!    249–307,325–386,489–515,843–867,894–955;
//!    `src/emucore/ControllerDetector.cxx:26–104,105–224,380–469,634–644`.
//! 7. `JetSetIlly`, Gopher2600 commit
//!    [ad4c8d52bc797dff10d2a2c8e95a0de679235fa2][gopher].
//!    Relative to hardware/memory/cartridge/: `fingerprint.go:32–76`,
//!    100–122,125–201,204–369,431–637,645–738; `mapper_atari.go:132–152`,
//!    250–310,615–658,725–773,841–888; `mapper_scabs.go:139–191`;
//!    `mapper_tigervision.go:115–127,205–234`; `mapper_3e.go:132–195`,
//!    284–306; `mapper_3eplus.go:121–196,267–286`; `mapper_ua.go:166–182`;
//!    `mapper_mnetwork.go:125–251`; `mapper_superbank.go:101–155`;
//!    `mapper_wickstead_design.go:130–180,300–322`; `mapper_fa2.go:126–259`;
//!    `mapper_dpc.go:114–245,247–295,375–408`;
//!    `supercharger/bios.go:28–59,118–166`; `supercharger/registers.go:50–125`;
//!    `supercharger/supercharger.go:150–256,374–381`;
//!    `supercharger/fastload.go:49–62,81–95,116–119,156–264`;
//!    `supercharger/fastload_block.go:23–95`;
//!    `supercharger/soundload.go:108–139,178–249,240–291`; `supercharger/bios.go:44–47,148`;
//!    `supercharger/registers.go:50–56`. Controller database access
//!    at `properties/properties.go:28–58` and loader TV hints at
//!    `cartridgeloader/loader.go:194–201`.
//! 8. MAME contributors, commit [c94e98df8fa5e863db1cd7eca379200a96936d6a][mame].
//!    `src/mame/atari/a2600.cpp:564–601,603–665`;
//!    `src/devices/bus/vcs/rom.cpp:75–228,251–301,325–405,425–601`,
//!    613–638,738–913; `vcs_slot.cpp:211–313,334–685,694–764` (same
//!    directory); `dpc.cpp:32–225,251–262`; `compumat.cpp:25–52`;
//!    `scharger.cpp:73–218` and `scharger.h:28–42`. Tape framing:
//!    `src/lib/formats/a26_cas.cpp:12–25,52–120,143–166`.
//!    Software entries in `hash/a2600.xml:342–393,11708–11740`,
//!    16476–16484,18780–18846 and SHA-1-keyed cartridge entries;
//!    `hash/a2600_cass.xml:6–29` and cassette entries.
//! 9. David P. Crane / Activision, *Video memory system*, US patent
//!    4,644,495, figures 2–5 and description columns 4–9 (official for
//!    the disclosed design). <https://patents.google.com/patent/US4644495A/en>.
//! 10. Chad Schell, *Cuttle Cart User's Manual*, programmer's section,
//!     PDF pp. 11–14, 16, 18–22 (official for Cuttle Cart and
//!     single-source hardware documentation for Supercharger compatibility).
//!     <https://www.ataricompendium.com/archives/manuals/vcs/cuttle_cart.pdf>.
//! 11. Stephen Landrum, interview by James Hague, *2600 Connection* #14,
//!     Supercharger cassette and BIOS playback (first-hand developer).
//!     <https://www.ataricompendium.com/archives/interviews/stephen_landrum/interview_stephen_landrum.html>.
//! 12. `TopEmu`, [M-A26 plan][plan], D1, D4–D7, D9–D10, D14. Local corpus
//!     evidence: full uncompressed SHA-1, header/page checksums and
//!     static instruction scans, recorded in the TSV. The archives
//!     belong to the No-Intro Atari - Atari 2600 main, Aftermarket
//!     and Private sets supplied for R-CART.
//! 13. John Payson, *4A50 Banking*, register/bit-decode tables
//!     <https://www.haerdin.se/files/vcs/4a50.html>; Atari Compendium,
//!     *Longevity*, VCS cartridge board survey
//!     <https://www.ataricompendium.com/archives/articles/longevity/longevity.html>.
//! 14. David Crane and batari, `AtariAge` DPC discussion, May 2009
//!     <https://forums.atariage.com/topic/144075-how-exactly-does-the-pitfall-2-dpc-work/>;
//!     TIA-volume routing discussion
//!     <https://forums.atariage.com/topic/28149-pitfall-2-how-does-the-sound-travel-from-the-cart/>.
//! 15. Stella team, ARM cart architecture, same [pin][stella].
//!     `src/emucore/CartARM.cxx:33–59`; `src/emucore/CartCDF.cxx:746–842`;
//!     `src/emucore/CartELF.hxx:34–52`; `src/emucore/CartELF.cxx:537–550`,
//!     592–657; Gopher2600 `hardware/memory/cartridge/arm/doc.go:16–46`,
//!     at [its pin][gopher].
//! 16. Stella 3.9.3 [8ab9090451a850b001bc102306ced492ee41c1ac][stella-old],
//!     historical controller and crop properties. src/emucore/DefProps.hxx
//!     per-MD5 rows; `Props.cxx:308–327`; `Console.cxx:566–590` and
//!     `TIA.cxx:158–214,546–577` (same directory).
//! 17. Christopher Salomon, *Some notes about Starpath's Supercharger for
//!     Atari VCS 2600*, 1997, transcribing Starpath developer documents
//!     `tapedocs.txt`, `cntlbyte.doc` ("MULTILOAD FORMATS", "MEMORY",
//!     "REGISTERS") and `excal48a.asm` (official period documents, second-hand
//!     transcription). The sections "The Supercharger tape format", "Bank
//!     Configuration" and "Loading a second (third, fourth...) part".
//!     <https://web.archive.org/web/19990210092458/https://www.primenet.com/~nickb/sctech.txt>.
//! 18. Eckhard Stolberg, "Re: \[stella] Supercharger BIN format", Stella
//!     mailing list, 8 January 1999, the 8,448-byte load layout (single-source,
//!     second-hand). <https://www.biglist.com/lists/stella/archives/199901/msg00026.html>.
//! 19. The NTSC Supercharger BIOS image (2,048 bytes, SHA-1
//!     `cd9d030a59f5bdcc88f1f80a6cc9fc2cd932f7db`, as in \[8]), read statically
//!     by the author of note 20 from the firmware pool and never executed.
//!     No bytes are reproduced. Cited by BIOS CPU address, for example
//!     $FA06–FA1A (end of load, stub copy and jump), $FD96 (register clear),
//!     $FCAE–FCD7 (final control and execution address), $FDC1–FF4F
//!     (power-on test) and $F800–F83E (loader entry). The loader code is an
//!     independent reading of a firmware image, a primary source for what the
//!     machine does and no emulator's work.
//!
//! [stella]: https://github.com/stella-emu/stella/tree/d3b63f664e7a9ea77f19bd7d568ac2fef88d0137
//! [stella-old]: https://github.com/stella-emu/stella/tree/8ab9090451a850b001bc102306ced492ee41c1ac
//! [stella-guide]: https://stella-emu.github.io/docs/
//! [gopher]: https://github.com/JetSetIlly/Gopher2600/tree/ad4c8d52bc797dff10d2a2c8e95a0de679235fa2
//! [mame]: https://github.com/mamedev/mame/tree/c94e98df8fa5e863db1cd7eca379200a96936d6a
//! [plan]: https://plans.paulo.dev/p/m-a26-atari-2600-bb8cffbe

pub mod elf;
pub mod fastload;
pub mod tape;
mod tier1;

use alloc::collections::VecDeque;
use top_6502::Proposal;

pub use elf::{
    CAPACITY as ELF_QUEUE_CAPACITY, ElfDebug, ElfError, ElfOptions, Fault as ElfFault,
    FaultCause as ElfFaultCause, Stage as ElfStage,
};
pub use tier1::{ArmDebug, ArmExit, FastLoad, Mapper};
pub use tier1::{Geometry, Latches};
pub use top_cart::{A2600MapperError as MapperError, A2600Scheme as Scheme};

/// A mapped bank and its CPU-visible window, or a separately selected RAM bank.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Bank {
    Rom(u8),
    Ram(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BankWindow {
    pub start: u16,
    pub end: u16,
    pub bank: Bank,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Hotspot {
    pub cycle: Proposal,
    pub window: BankWindow,
}

/// Two-phase observation of a single physical bus transfer. The proposal's
/// pin address is the connector address and direction and kind are metadata.
pub trait Cartridge {
    fn address(&mut self, _cycle: Proposal) {}

    /// Polled only for reads with A12 high after address observation.
    fn read(&mut self, address: u16, residue: u8) -> u8;

    /// Read the currently mapped A12-high byte without observing a cycle,
    /// activating a hotspot, or updating the supplied bus residue.
    fn peek(&self, address: u16, residue: u8) -> u8;

    /// Called before every cycle with its master-clock time and the tick rate
    /// of the video standard, for boards with their own oscillator.
    fn clock(&mut self, _at: u64, _ticks_per_second: u64) {}

    /// Called once with the resolved bus byte, also for A12-low cycles.
    fn data(&mut self, _cycle: Proposal, _byte: u8) {}

    /// Enumerate the currently mapped ROM and RAM windows in address order.
    fn banks(&self) -> [Option<BankWindow>; 4] {
        [None; 4]
    }

    /// Physical cartridge RAM in bank order, including currently unmapped RAM.
    fn ram(&self) -> &[u8] {
        &[]
    }

    /// Recent bank selections in bus order, when logging is enabled.
    fn hotspots(&self) -> Option<&VecDeque<Hotspot>> {
        None
    }

    /// The byte the cartridge drives onto D7..D0 right now, after [`Cartridge::address`] has run.
    /// The board ORs it into every cycle except a read with A12 high, which the cartridge
    /// answers through [`Cartridge::read`]: CPU writes and reads of TIA, RIOT and RAM. Only the
    /// ELF cartridge drives the bus on cycles it does not answer. A peek never calls it.
    fn drive(&self) -> Option<u8> {
        None
    }
}

#[cfg(test)]
mod supercharger_tests;
#[cfg(test)]
mod tests;
