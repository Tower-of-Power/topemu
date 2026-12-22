# Game Boy Advance open BIOS specification

The deliverable for the implementation stage is an original 16 KiB
little-endian ARM7TDMI image mapped at `00000000–00003FFF`. Reset, hardware
exceptions and SWIs run as guest instructions. The core owns timing, access
gating, DMA and pin state. See the [firmware header](../../crates/top-core/src/gba/firmware.rs)
and [SIO header](../../crates/top-core/src/gba/sio.rs). All addresses and SWI
numbers below are hexadecimal unless otherwise indicated.

This is a clean-room research specification for #474. Sources are
published behavior notes, an external test suite and emulator system/SIO
observations. The author used public interfaces and behavioral observations only. Unless designated as a project choice, each behavior below has
single-source confidence from GBATEK [1]. Values from the mGBA suite [2] are
embedded expectations, with no named-console run log available here. Vectors
marked synthetic are derived from the indicated contract.

## Reset, vectors and memory

1. **Boot paths.** On hardware reset the CPU takes the ARM reset vector in
   SVC with IRQ and FIQ masked. Initialize the stacks and IWRAM fields
   before enabling any interrupt. See the firmware header for the stock
   intro and board distinctions. The open image can omit the intro, use
   native cartridge presence/header metadata to select valid ARM entry,
   and wait for cable boot on absent media or Start+Select. If a valid GBA
   cartridge wins, initialize the direct-entry state in the firmware header,
   set POSTFLG bit 0, and transfer to `08000000` in ARM/System state.
   Set CPSR to `0000001F` for the open handoff and zero scratch GPRs
   as a deterministic open-image policy. Leave IME clear until game code
   installs its handler. On multiboot, initialize the extended header
   fields and use its EWRAM entry instead. Leave the slot compatibility
   switch and the video, DMA and audio reset machinery to the core.
2. **Vector roles and open-image exception policy.** The vector slots
   below hold ARM instructions. IRQ and SWI use architectural exception
   entry and return. The recovery policy for all other vectors is an
   open-image choice pending U-2670.

   | Address | Exception | Action |
   |---|---|---|
   | 00 | Reset | Cold boot or full-restart entry |
   | 04 | Undefined instruction | Enter deterministic exception stop |
   | 08 | SWI | Use the saved caller state and dispatch below |
   | 0C | Prefetch abort | Enter deterministic exception stop |
   | 10 | Data abort | Enter deterministic exception stop |
   | 14 | Reserved | Enter deterministic exception stop |
   | 18 | IRQ | Dispatch through the IWRAM pointer and return |
   | 1C | FIQ/debug | Enter deterministic exception stop; native retail FIQ line is inactive |

   Exception stop is an ARM loop at a known firmware address with IRQ/FIQ
   masked. The loop stays inspectable and keeps the normal system clock.
3. **Fixed IWRAM allocation.** Addresses below also appear at
   `03FFFFxx` through IWRAM mirroring. Stacks grow downward. Initialize
   the banked exception stack pointers before changing to the corresponding
   execution path.

   | Address | Purpose |
   |---|---|
   | `03007F00` | Initial SYS/USR shared SP, game stack grows below it |
   | `03007FA0` | Initial IRQ SP, IRQ reservation `03007F00–03007F9F` |
   | `03007FE0` | Initial SVC SP, SVC reservation `03007FA0–03007FDF` |
   | `03007FE0–03007FEF` | Stock debug reservation with top `03007FF0` |
   | `03007FF0` | Word, sound driver work-area pointer |
   | `03007FF4–03007FF6` | Reserved |
   | `03007FF7` | Boot presentation scratch, reserved after entry |
   | `03007FF8` | Halfword, software interrupt-seen flags |
   | `03007FFA` | Byte, SoftReset entry selector |
   | `03007FFB` | Boot/multiboot scratch, reserved after entry |
   | `03007FFC` | Word, game IRQ handler address |

   FIQ, ABT and UND SP have no verified stock game-facing values. For the
   open image initialize their SPs to `03007FF0`. These unused exception
   paths share the reservation and enter the exception stop without
   pushing a frame or permitting nesting, so they never access the
   sound pointer or its neighboring fields. Reserve the entire top 512
   bytes for SoftReset. A game can move the other stacks after entry.
4. **IRQ callback ABI.** Hardware enters IRQ/ARM, masks IRQ, saves
   interrupted CPSR in SPSR_irq and puts the resume address plus four in
   LR_irq. The firmware stacks interrupted r0–r3, r12 and LR_irq on
   SP_irq, then calls the word at `03007FFC` as ARM, with
   r0=`04000000` and LR_irq pointing to its ARM return continuation.
   Treat r1–r3/r12 as caller scratch at callback entry. The callback
   preserves r4–r11 and SP_irq, saves SPSR_irq if allowing nested IRQs,
   and returns via LR_irq. A Thumb callback needs an ARM veneer.
   Firmware restores the six stacked values, restores CPSR from SPSR_irq
   and resumes at saved LR_irq minus four. The callback identifies
   enabled requests with IE & IF, writes ones to acknowledge handled IF
   bits and ORs the same handled bits into `03007FF8` if it uses the wait
   services. Firmware does not acknowledge devices or update wait flags
   on behalf of an installed handler. Open-image policy for a null
   pointer is to acknowledge the enabled pending bits and return, without
   setting BIOS wait flags. Synthetic vector: enabled pending VBlank
   and Timer0, game handles VBlank only; IF retains Timer0, the BIOS
   flag halfword gains bit 0 and interrupted CPSR/GPRs are restored.
5. **SWI entry and clobber convention.** The ARM immediate's bits 16–23
   select the call, so the ARM assembler operand is `number << 16`.
   Thumb uses its immediate byte. On vector entry use SPSR_svc.T and the
   return address to select a 16-bit fetch at LR_svc−2 or a 32-bit fetch
   at LR_svc−4. Use the four-word SVC frame (SPSR_svc, r11, r12, LR_svc)
   documented by GBATEK [1, section How BIOS Processes SWIs] before
   switching to System mode. Preserve the caller's System/User LR
   and balance both stacks on a normal return. Invoke the service using
   the shared User/System stack, allowing IRQ delivery in services that
   sleep on IRQ. Return to the instruction after the SWI with SPSR_svc
   restored to CPSR, including NZCV, mode and T. Within a returning call,
   the public volatile set is r0–r3 unless a row specifies a narrower
   preservation guarantee. In the open image, a dash in the output
   column means preserve r0–r3. For other rows, preserve any of
   those registers that the row does not name as a result or clobber.
   ARM math vectors report r2 equal to the ARM SWI instruction word
   where listed. That is a caller opcode, distinct from firmware data.
   Thumb scratch is U-2673. Unsupported numbers `2B–FF` enter the
   exception stop as an open-image choice; the stock dispatcher has
   no documented safe return on those encodings.

## SWI lookup and acceptance vectors

All rows use the entry convention above. Memory addresses, counts and
strides are in bytes except where stated. A dash in the register results
means no public register result, with the shared clobber convention
above. Synthetic vectors specify inputs and output assertions, rather
than full pre/post machine states.

### Reset, wait and arithmetic

| SWI | Name | Inputs | Outputs, clobbers and acceptance vectors |
|---|---|---|---|
| 00 | SoftReset | Byte at `03007FFA` | No return. Read selector, clear `03007E00–03007FFF`, restore SYS/IRQ/SVC stacks, zero r0–r12, LR_irq/LR_svc and SPSR_irq/SPSR_svc. Enter ARM/System with LR equal to entry. Selector 0 → `08000000`, nonzero → `02000000`. Synthetic: selector 1, IRQ pointer nonzero → RAM entry, pointer 0, unrelated EWRAM retained. |
| 01 | RegisterRamReset | r0 mask | —. Forced blank `DISPCNT=0080` even with mask 0. Bit 0 clears all EWRAM, bit 1 IWRAM below `03007E00`, bits 2/3/4 palette/VRAM/OAM respectively, bit 5 serial, bit 6 sound, bit 7 other I/O. Synthetic: mask 12 hex zeros IWRAM up to `03007DFF` and 1 KiB OAM, preserving the IRQ pointer, and sets forced blank. See write effects below. |
| 02 | Halt | — | No outputs, preserve r0–r3. Write HALTCNT=00. Synthetic: IME=0, IE=IF=0008 → wake without vectoring, retain IF. |
| 03 | Stop | — | —. Write HALTCNT=80. Synthetic: a timer alone cannot wake STOP, an enabled KEYCNT event can. |
| 04 | IntrWait | r0 discard old if nonzero, r1 IRQ mask | —. Set IME=1. Clear selected old software flags when requested, otherwise test immediately. While no selected flag, HALT and let the game IRQ handler run. Test/consume matching bits atomically relative to the IRQ handler, retaining other bits. r1=0 never matches. Synthetic: `flags=0009, r0=0, r1=1` returns immediately with flags=0008; r0=1 waits for a new bit 0. |
| 05 | VBlankIntrWait | — | Shorthand for setting r0=r1=1 and applying 04. Synthetic: discard pending old software bit 0, return after the handler ORs bit 0 from a new VBlank, keep unrelated flags. |
| 06 | Div | r0 numerator, r1 denominator (signed 32) | r0 quotient toward zero, r1 remainder signed like numerator, r3 unsigned quotient magnitude, r2 ARM SWI opcode in suite. `(-1234,10) → (-123,-4,123)` for r0/r1/r3. Denominator zero returns quotient +1 for nonnegative numerator, −1 for negative, remainder equals numerator and magnitude 1. `(INT_MIN,-1) → (80000000,0,80000000)`. Suite [2] settles these inputs against GBATEK's tentative hang description. |
| 07 | DivArm | r0 denominator, r1 numerator | Same outputs and edge behavior as 06, ARM opcode with 07 when tested under equivalent entry. Synthetic: `(10,-1234) → (-123,-4,123)` in r0/r1/r3. |
| 08 | Sqrt | r0 unsigned 32-bit radicand | r0=floor integer square root, zero-extended. Synthetic: 0→0, 15→3, 16→4, FFFFFFFF→FFFF. |
| 09 | ArcTan | r0 signed Q14 ratio | r0 signed angle (65536 units per turn), r1 polynomial input described below, r3 final coefficient, r2 ARM SWI opcode in suite. `4000 → (2000,FFFFC000,8000)`; `4001 → (1FFF,FFFFBFFE,7FFE)` for r0/r1/r3 [2]. |
| 0A | ArcTan2 | r0 X, r1 Y, signed Q14 | r0 unsigned turn angle; r1 unchanged on axes, polynomial input otherwise; r3=0170 in the suite, r2 ARM SWI opcode. `(0,0)→0`, `(−1,0)→8000`, `(0,−1)→C000`, `(1,1)→2000`, `(−1,1)→6000` [2]. |
| 0D | GetBiosChecksum | — | r0. Stock sums all image words modulo 2³², with IRQ/FIQ masked during the scan. Stock AGB/AGS return BAAE187F. For the open image return its own wrapping word sum, with a reproducible build value. Synthetic four-word checksum arithmetic: `FFFFFFFF + 2 + 0 + 1 → 2`. |
| 26 | HardReset | — | No return. Re-enter firmware's power-on path, including its boot selection. Stock replays the intro. Synthetic: with valid media and no boot chord, entry reaches `08000000` again. Preserve external cartridge/save state. |
| 27 | CustomHalt | low byte of r2 | —. Write byte to HALTCNT; 00 is HALT, 80 is STOP. Other values reserved. Synthetic: r2=80 pauses internal serial shift progress until a STOP wake. |

6. **RegisterRamReset I/O.** Use real bus effects: bit 5 resets the serial
   control/data group and selects GPIO with RCNT high bit set. Low
   SIODATA32 is clobbered even for mask zero. Bit 6 resets audio including
   channel enables and controls, FIFO state and wave RAM, with midpoint
   SOUNDBIAS. Bit 7 disables DMA before resetting addresses/counts and
   stops timers before resetting counters/configuration. Clear IE and
   IME, acknowledge IF, reset WAITCNT, KEYCNT and LCD controls, offsets,
   window and blend state. Seed BG2/BG3 matrices with unit diagonals and
   zero off-diagonals and clear reference points for the open image.
   Forced blank survives every mask. CPU execution, POSTFLG and cartridge
   save state are outside this reset. Exact write set, masks and ordering
   beyond those published effects are U-2673.
7. **ArcTan fixed-point rule.** Let `a = -(low32(r0*r0) ASR 14)`.
   The polynomial is evaluated in signed 32-bit wraparound arithmetic.
   Starting with coefficient `A9`, fold in
   `390, 91C, FB6, 16AA, 2081, 3651, A2F9`, high order first, by
   adding each coefficient to `low32(a*previous) ASR 14`. Return
   `low32(input*polynomial) ASR 16`, a in r1 and the polynomial value
   in r3. Quantize at every stage. This arithmetic model matches the
   boundary expectations from [2]. For ArcTan2, check Y=0 then X=0
   first (axis vectors above, positive Y gives 4000). Where abs(X) is
   at least abs(Y), use ArcTan((Y<<14)/X) plus 8000 for negative X.
   Otherwise use 4000−ArcTan((X<<14)/Y) for positive Y and
   C000−ArcTan((X<<14)/Y) for negative Y. Reduce the angle modulo 65536.
   Use signed truncating division and 32-bit shift/multiply intermediates.
   Exact selection/wrap at extreme out-of-domain coordinates is U-2673.

### Copy and affine math

| SWI | Name | Inputs | Outputs, clobbers and acceptance vectors |
|---|---|---|---|
| 0B | CpuSet | r0 source, r1 destination, r2 count in bits 0–20, fixed-source bit 24, word size bit 26 | —. Copy forward in halfwords when bit 26=0 and words when 1. Fixed mode samples one unit and repeats it. Natural alignment. Synthetic: r2=01000003 and halfword 1234 → three 1234 halfwords. |
| 0C | CpuFastSet | r0 source, r1 destination, r2 word count bits 0–20, fixed-source bit 24 | —. Word-aligned, round count upward to eight words. Copy reads one eight-word block before storing that block. Fill reads one word. Synthetic: count 9 programs 16 words, zero count stores none. |
| 0E | BgAffineSet | r0 input records, r1 packed output, r2 record count | —. Synthetic: texture center `(3<<8,4<<8)`, screen center `(1,2)`, scales `0100,0100`, angle 0000 → `PA/PB/PC/PD=0100/0/0/0100`, X=0200, Y=0200. |
| 0F | ObjAffineSet | r0 input records, r1 output, r2 count, r3 byte stride | —. Synthetic: scales 0100/0100, angle 4000, stride 8 → (0,-256,256,0) at offsets 0,8,16,24; intervening bytes are untouched. |

8. **Copy edge rules.** Source start/end in the BIOS area are rejected
   without writing. Alignment violations, unusual source addresses and
   undocumented pointer/scratch outputs are U-2673. These are forward bus
   transfers, so test overlap using sequential access or whole blocks
   respectively. A zero count makes no writes.
9. **Affine record layout.** BG input stride 20, fields at offsets
   0/4 (signed 24.8 texture center), 8/10 (signed integer screen center),
   12/14 (signed 8.8 scale), 16 (turn angle), padded to 20. OBJ input
   stride 8, offsets 0/2 for scales and 4 for the angle. Quantize the
   angle to its high byte; table values are signed Q14 sine at multiples
   of 1/256 turn (cosine is sine advanced by 64). Use truncation toward
   zero to generate the table including exact cardinal entries. Form
   PA=(sx·cos)>>14, PB=−((sx·sin)>>14), PC=(sy·sin)>>14,
   PD=(sy·cos)>>14 using signed products and arithmetic shifts.
   BG stores four halfwords at offsets 0,2,4,6, then words
   `texture_x−PA·screen_x−PB·screen_y` and
   `texture_y−PC·screen_x−PD·screen_y` at 8,12. OBJ writes the same
   four matrix terms separated by r3 bytes and advances the next
   record by 4·r3. Zero records writes nothing. Fractional negative
   rounding and stock table ties are U-2673.

### Bit unpacking and stream expansion

Every row uses r0=source and r1=destination, r2 additionally for 10.
No public register result. Headers for 11–18 are 32-bit aligned and
contain expanded byte length in bits 8–31. Supply padding for word
reads. WRAM variants write bytes, VRAM variants emit little-endian pairs
through aligned 16-bit stores. Huffman and BitUnPack use aligned 32-bit
stores. Keep caller buffers valid through the rounded store width. When
a defined stream ends short of a full store, use zero high bytes in that
final store as the open-image policy pending U-2674. The hex bytes below
are synthetic data.

| SWI | Name | Behavior and acceptance vector |
|---|---|---|
| 10 | BitUnPack | Descriptor at r2: u16 source byte count, u8 source width (1/2/4/8), u8 destination width (1/2/4/8/16/32), u32 offset and zero flag. Consume fields low bits first in each source byte. Add offset bits 0–30 to nonzero fields, or also to zero fields if bit 31 is set. Pack fields low bits first. Width/offset must fit; expanded length must be a whole word. Input 1B, two-bit fields to eight-bit with offset 1 and zero flag clear → `04 03 02 00`. |
| 11 | LZ77UnCompWram | Header type 10. Each flag byte describes eight tokens MSB-first: zero copies the next byte, one reads bytes a,b then copies `(a>>4)+3` bytes forward from output minus `1+((a&15)<<8)+b`. Overlap repeats bytes as written. Header `10 04 00 00`, body `40 41 00 00` → `41 41 41 41`. |
| 12 | LZ77UnCompVram | Same token grammar with 16-bit stores. Avoid distance 1: a pending low byte in an uncommitted pair is unavailable from VRAM. Header `10 06 00 00`, body `20 41 42 10 01` → `41 42 41 42 41 42` (three halfwords). |
| 13 | HuffUnComp | Header type 2 in bits 4–7, symbol width 4 or 8 in low nibble. A size byte N follows at source+4. Tree extent including that byte is `2*(N+1)`, root at source+5. From a nonleaf at byte address p and path bit b, read child at `(p&~1)+2*((node&3F)+1)+b`. A parent whose bit 7−b is 1 designates that child as a symbol. Restart at root after each symbol. Read stream words little-endian, first path bit is bit 31. Four-bit symbols pack low nibble first. Header `28 04 00 00`, tree `01 C0 41 42`, word `00 00 00 50` → `41 42 41 42`. |
| 14 | RLUnCompWram | Type 30. Control high bit clear → copy (low 7 bits)+1 literal bytes; set → repeat next byte (low 7 bits)+3 times. Header `30 06 00 00`, body `80 41 02 42 43 44` → `41 41 41 42 43 44`. |
| 15 | RLUnCompVram | Same token grammar with 16-bit stores. Same vector, writes halfwords `4141 4241 4443`. |
| 16 | Diff8bitUnFilterWram | Type 81; accumulating unsigned bytes modulo 256 with initial zero, including first source value. Header `81 04 00 00`, body `FF 02 FE 04` → `FF 01 FF 03`. |
| 17 | Diff8bitUnFilterVram | Same byte accumulation with 16-bit stores. Same vector → `01FF 03FF` halfwords. |
| 18 | Diff16bitUnFilter | Type 82. Initial zero, accumulate little-endian halfword differences modulo 65536. Header `82 06 00 00`, body `FF FF 02 00 FE FF` → `FFFF 0001 FFFF` halfwords. |

10. **Stream boundaries.** Decode against expanded byte length, never
    terminate by a token marker. Zero output needs no stores. Contract
    inputs have valid types, complete runs not crossing that length,
    valid tree offsets and an initialized look-behind window. Malformed
    streams, exact trailing VRAM lane behavior, range guards and register
    endpoints are U-2674. Open-image policy for a recognized invalid
    header is return with no data writes. An invalid token or tree
    edge terminates at the last committed whole store; do not read before
    the LZ output window.

### Sound and cable boot

The initial open implementation has functional SoundBias and MidiKey2Freq
services plus a minimal sound-driver compatibility profile. The latter is
silent and preserves the ABI needed to initialize, request mode changes and
call the periodic services safely. The application can still drive PSG and
Direct Sound directly. Actual BIOS-driver music is deferred under U-2675.

| SWI | Name | Level and inputs | Outputs, clobbers and acceptance vectors |
|---|---|---|---|
| 19 | SoundBias | Functional. r0=0 selects 000, nonzero selects 200 | —. Change SOUNDBIAS bias toward the target one step at a time with the GBA's fixed delay count of eight, retaining the non-bias bits. Synthetic: SOUNDBIAS=C200, r0=0 → C000. |
| 1A | SoundDriverInit | Minimal. r0 points to aligned, writable SoundArea | —. Store r0 at `03007FF0`. Clear the public DmaCount and reverb fields at offsets 4 and 5, and initialize the work-area identification word to the project value 68736D53. Initialize one driver instance. Synthetic: area at `02001000` makes `[03007FF0]=02001000`, `[02001000]=68736D53`, with no DMA enabled. |
| 1B | SoundDriverMode | Minimal. r0 mode word | —. If initialized and bit 7 set, apply reverb bits 0–6 at work-area offset 5. Zero field values leave other settings at their defaults. See the functional driver's fields below. Synthetic: r0=85 sets reverb byte to 05. |
| 1C | SoundDriverMain | Minimal. No inputs | —. Stock mixes a frame's PCM, updates envelopes and advances voices. Silent profile returns without enabling DMA or modifying caller buffers. Synthetic: can be called once per frame after 1D even before initialization. |
| 1D | SoundDriverVSync | Minimal. No inputs | —. Stock services buffer wrap and sound DMA at VBlank. Silent profile returns without touching DMA or timers. Synthetic: unrelated DMA1 configuration survives. |
| 1E | SoundChannelClear | Minimal. No inputs | —. Stock stops its direct-sound voices. In the silent profile there are no active BIOS voices. Leave application-owned sound registers and DMA intact. Synthetic: call with null SoundArea pointer returns. |
| 1F | MidiKey2Freq | Functional. r0 WaveData pointer, r1 MIDI key, r2 fine fractional semitone, key/fine are u8 inputs | r0 unsigned playback frequency. See formula below. Synthetic: `[r0+4]=00010000`, r1=168, r2=0 → 00008000. |
| 20 | MusicPlayerOpen / SoundWhatever0 | Minimal. Conventionally r0 player, r1 tracks, r2 track count | —. Reserved safe return in the silent profile, with no guest writes. Synthetic: null pointers are safe. |
| 21 | MusicPlayerStart / SoundWhatever1 | Minimal. Conventionally r0 player, r1 song header | —. Safe return with no guest writes. Synthetic: caller player-state canary survives. |
| 22 | MusicPlayerStop / SoundWhatever2 | Minimal. Conventionally r0 player | —. Safe return with no guest writes. Synthetic: caller player-state canary survives. |
| 23 | MusicPlayerContinue / SoundWhatever3 | Minimal. Conventionally r0 player | —. Safe return with no guest writes. Synthetic: caller player-state canary survives. |
| 24 | MusicPlayerFadeOut / SoundWhatever4 | Minimal. Conventionally r0 player, r1 fade interval | —. Safe return with no guest writes. Synthetic: r1=0 causes no delay loop. |
| 25 | MultiBoot | Functional over Normal32 and Multiplayer. r0 aligned parameter structure, r1 mode | r0=0 success, 1 failure. Use the already-negotiated cable participants and protocol below. Synthetic: invalid mode or zero length returns 1 without starting payload transport. |
| 28 | SoundDriverVSyncOff | Minimal. No inputs | —. Stock stops the driver's sound DMA. Silent profile has no driver-owned DMA, so application audio ownership is unaffected. Synthetic: calling twice safely returns. |
| 29 | SoundDriverVSyncOn | Minimal. No inputs | —. Stock re-enables the driver's VSync servicing; it expects a VBlank service within two frames. Silent profile starts no DMA. Synthetic: 28,29,1D completes with DMA disabled if initially disabled. |
| 2A | SoundGetJumpList | Minimal. r0 aligned output with 120 hex bytes reserved | —. Write 36 valid ARM callable addresses in the first 90 hex bytes, preserving the rest. In this profile they may all target one return veneer that preserves r0–r3. Synthetic: all 36 callable words return to their caller, a canary at offset 90 survives. |

11. **Sound work area and mode.** The stock driver expects an
    identification word at offset 0 and frame bookkeeping beginning at
    offset 4. GBATEK describes software voices with a status byte (write
    80 to trigger, OR 40 for release), independent L/R gains, 8-bit
    attack/decay/sustain/release, a playback step and a wave pointer.
    WaveData has u16 type/status at 0/2, u32 frequency, loop index and
    sample count at 4/8/C, and signed mono PCM bytes at 10. Type is
    normally zero, status 4000 permits forward looping; the caller
    supplies an extra guard sample for interpolation. A functional
    driver advances attack by its parameter per frame, then decay
    and release multiply the level by their parameter/256 with sustain
    as the decay floor. Scale the output by voice and master gain and
    sum each side into its DMA buffer. Mode bits 8–11 choose channel
    count (1–12, default 8), 12–15 volume (1–15, default 15), 16–19
    frequency selector 1–12 (5734, 7884, 10512, 13379, 15768, 18157,
    21024, 26758, 31536, 36314, 40137, 42048 Hz, default selector 4),
    and 20–23 bias resolution selector (8–11 maps to 9–6 DAC bits,
    default 9). Minimal services never read voice arrays or execute
    work-area callback pointers. Working SoundArea offsets for
    extension hooks, channel internals, stock jump-list entries and
    20–24 effects remain U-2675. MusicPlayer labels and input shapes
    are conventional [3], with only the minimal behavior above required.
12. **Pitch rule.** From WaveData's u32 base frequency at offset 4,
    compute `base × 2^((key − 180 + fine/256)/12)` and return the
    truncated nonnegative integer. Compute deterministically in the
    open image (fixed-point ratios and wide unsigned intermediate).
    For excluded or out-of-range input there is no stock overflow
    guarantee; the open image saturates outputs that exceed u32.
    Stock fixed-point coefficient rounding and high-key results are
    U-2675. Verify octave boundaries using base 65536, fine=0 and
    keys 156/168/180, which yield 16384/32768/65536 for this contract.
13. **MultiBoot SWI caller context.** The game performs the prefix
    handshake below; the SWI starts at the length exchange. r1=0/1/2
    selects Normal32 slow, Multiplayer at 115200, or Normal32 fast.
    r0 points to a little-endian block of 4C hex bytes. The fields
    needed by this contract are:

    | Offset | Field |
    |---|---|
    | 14 | u8 handshake, hh |
    | 19–1B | u8 client bytes cc1,cc2,cc3 (FF for missing) |
    | 1C | u8 palette, pp |
    | 1E | u8 participant mask, bits 1–3 |
    | 20 | u32 inclusive payload start |
    | 24 | u32 exclusive payload end |

    Require aligned payload with length divisible by 10 hex, in
    `0100–3FF40`, start/end in valid ascending order and at least one
    participant. Normal32 has one participant (mask 02). PP is
    `81+16*color+8*direction+2*speed` or `F1+2*color` for static
    color (color 0–6, speed 0–3, direction 0–1).
14. **Discovery and header, before the SWI.** A receiver without an
    eligible cartridge or with Start+Select enters cable wait. The
    sender uses SIOCNT busy/complete, with about 36 µs (604 cycles)
    between completed exchanges. At the prefix/control stages, in
    Normal32 transmit command in low halfword with zero high; receive
    slave reply in high halfword and the previous command echo in low.
    In Multiplayer send one halfword and read the appropriate 1–3
    receive slots. Missing replies read FFFF. Each child is represented
    by a one-hot mask x=02/04/08 and y is their OR.

    | Send | Required response or transition |
    |---|---|
    | Repeated 6200 | FFFF while unattached, 0000 on mode entry, then 7200+x. Require 15 probes. On failure pause 1/16 s before restarting. |
    | 6100+y | 7200+x confirms selection. |
    | 60 hex header halfwords, ascending address, low byte first | NN00+x, with NN counting down 60 hex through 01. Write the header at `02000000–020000BF`. Use the usual cartridge header structure and header checksum. |
    | 6200, then 6200+y | Connect through replies 0000+x, then 7200+x. |
    | Repeated 6300+pp | Transition from 7200+x to 7300+cc for each selected child. |
    | 6400+hh | hh is `(11+cc1+cc2+cc3) mod 256` in hex. Verify response class 73xx. |

15. **Payload and integrity exchange.** Wait 1,048,576 cycles
    (1/16 s nominal), send `length/4−34` hex, and read each reply's
    random-byte field rr from 73rr (FF for absent). Sender and receiver use
    the byte order below to produce identical wire words from the payload,
    beginning at slave `020000C0`.

    | Mode | CRC initial | Feedback polynomial | Wire XOR constant |
    |---|---|---|---|
    | Normal32 | C387 | C37B | 43202F2F |
    | Multiplayer | FFF8 | A517 | 6465646F |

    Pack pp,cc1,cc2,cc3 into a little-endian 32-bit wire state. Pack
    hh,rr1,rr2,rr3 into a separate final integrity word. Before each
    transfer word advance wire state by multiplying by `6F646573`
    and adding one, modulo 2³². XOR plaintext with state, mode
    constant and the arithmetic negation of the slave destination
    address modulo 2³² (for example 020000C0 becomes FDFFFF40).
    Send the result as one Normal32 word or two Multiplayer halfwords
    (low then high). A receiver applies the same XORs and stores the
    plaintext. During the data phase use the low 16 bits of the
    receiver's advancing destination address for progress replies.
    For each plaintext word, XOR it into the CRC accumulator, then
    do 32 steps of logical right shift by one, XORing the polynomial
    after a shift that discarded a one. Apply the same update once
    with the final integrity word after the last payload word.
    Send 0065 until children advance from 0074 to 0075, then one 0066
    with expected reply 0075, then exchange the 16-bit CRC. Report
    failure on CRC mismatch, bad reply, lost participant, or expired
    deadline. The receiver only launches after successful confirmation.
    Clear/reseed state on retry; keep the incoming-byte source and
    deadline deterministic. U-2676 covers exact per-state deadlines
    and cycle-phase details. Open-image fallback is a 1/16 s timeout
    for an individual exchange or wait stage, excluding the explicit
    1/16 s quiet delay before the length exchange.
16. **Entrypoints and vectors.** After success, enter ARM at
    `020000C0` for Normal32/Multiplayer. Write mode at `020000C4`
    (02 Normal, 03 Multiplayer) and receiver ID at `020000C5` (1
    through 3). The separate JOY Bus receiver entry is `020000E0`;
    write mode 01 and preserve the uploaded ID for that transport. The GBA SWI sender cannot
    act as a JOY Bus host. Any optional post-boot exchange is between
    applications. Synthetic payload-only vector: 100 hex bytes of
    zeros, pp=81, cc=(02,FF,FF), rr=(03,FF,FF). hh=11, length field
    000C, initial destination `020000C0`. First encoded word and
    final CRC are `3A30D49B,AADD` in Normal32 or
    `1D759FDB,0763` in Multiplayer. This payload is a wire test and
    is not executable. Flip one transferred data bit and require
    checksum failure and no EWRAM launch.

## Implementation

`openbios.s` is the image and `tables.inc` holds its sine and MIDI pitch
tables, generated by `gen-tables.py`. It was written from this specification
and the ARM architecture, by an author other than the specification author.

### Build

```sh
tools/build-gba-binutils.sh        # once: pinned GNU Binutils 2.44
out=$(mktemp -d "$HOME/.cache/topemu-scratch/openbios-check.XXXXXXXX")
firmware/gba-openbios/build.sh "$out/openbios.bin"
sha256sum "$out/openbios.bin"      # compare with ./sha256
rm -r "$out"
```

The output is exactly 16,384 bytes and is a build artifact, never committed.
`sha256` records its digest; two builds give the same bytes. GetBiosChecksum
returns `05D46F1D` for this revision. A source change updates both values.

### How the application obtains the image

The core embeds project-authored bytes as a Rust array in
[`openbios.rs`](../../crates/top-core/src/gba/openbios.rs), following
the [SNES IPL](../snes-ipl/README.md). Cargo has no Arm binutils dependency.
The array stores the image through its last nonzero byte and zero-pads to
16 KiB. Regenerate it with the same pinned assembler and compare the
resulting image with the recorded digest before updating the embedded array.

```sh
firmware/gba-openbios/build.sh --rust crates/top-core/src/gba/openbios.rs
```

Direct multiboot preset 1 loads the supplied image at `02000000`,
sets mode and ID at `020000C4–C5` to Multiplayer child 1, and enters ARM
at `020000C0`. It sets the SoftReset selector to EWRAM as part of the preset.

### Cable sender

[`mbsender.s`](mbsender.s) is the Game Pak program of the synthetic host that
uploads a `.mb` image (notes 14 and 15, then SWI 25). It is embedded in
[`multiboot/sender.rs`](../../crates/top-core/src/gba/multiboot/sender.rs):

```sh
firmware/gba-openbios/build.sh --sender crates/top-core/src/gba/multiboot/sender.rs
```

### Tests

`crates/top-arm/tests/gba_openbios.rs` runs the image on the ARM core with a
flat bus and a scripted serial cable. It reads the image from
`TOP_GBA_OPENBIOS` and skips when the variable is unset:

```sh
TOP_GBA_OPENBIOS="$out/openbios.bin" cargo test -p top-arm --test gba_openbios
```

The board-level tests in `top-core` use the embedded image. Set
`TOP_GBA_BIOS` to a local stock image to enable the same-board SWI oracle.
The oracle checks the approved stock digest before running.

### Open-image choices

These fill points that the contract above leaves open.

- A GBA cartridge is one with WAITCNT.15 clear, `96` at `080000B2` and a
  correct header checksum. Anything else, or Start+Select, enters cable wait.
- The cable receiver does not know the sender's mode. It listens in Normal32
  and Multiplayer in turn, about 1/8 s each, until it reads a `62xx` probe.
  Its client byte is always `5A` and its reply byte `A5`.
- JOY Bus upload is absent: the contract names its entry point and defines no
  transfer protocol (U-2676).
- Cable timeouts and delays are counted loops in the image, so they assume the
  BIOS region's one-cycle fetch.
- CpuSet and CpuFastSet align pointers down to the unit. The halfword-store
  unpacking calls align the destination down. CpuSet, CpuFastSet and SWI 10-18
  reject sources in regions `00` and `01`.
- HuffUnComp reads a stream word that starts on a halfword boundary (even tree
  size byte) as two halfwords.
- SoundBias moves the level in bits 1-9 by one unit per step.
- Each SWI uses 48 bytes of the caller's System/User stack and 16 bytes of
  the SVC stack. RegisterRamReset steps over its own System/User frame.

## Known unknowns and qualification

- U-2670 covers the exact stock post-intro snapshot and unexpected exception paths.
- U-2671 covers STOP asynchronous wake and interrupt ordering.
- U-2672 covers the legacy slot switch and GBP board handoff.
- U-2673 covers remaining register scratch, register reset side effects,
  affine rounding and extreme arithmetic operands.
- U-2674 covers malformed streams, odd tails and data mover boundaries.
- U-2675 covers stock sound-driver internals and MIDI rounding.
- U-2676 covers multiboot retry/timeout, metadata and reply timing.
- U-2677 through U-2679 cover pin and serial mode timing in the SIO header.

Qualification should run the mGBA BIOS Math, SIO Read and SIO Timing suites
against the guest firmware and the hardware core. Add synthetic ARM and
Thumb register sentinels, wait/IRQ ordering, decompression access-width
vectors, and loopback multiboot vectors for the implementation. Keep test
media external and identify it by hash.

## References

1. Martin Korth, [GBATEK GBA-only mirror](https://rust-console.github.io/gbatek-gbaonly/),
   pinned 1d9af549ebad29afe012f50ebeb510b145089b3f,
   `index.md:3704–3760,4146–4215,10144–10963,11089–11518,11773–11790`.
   The newer local `gbatek.htm` snapshot has the GBA I/O and cable material;
   its BIOS Functions index does not resolve to the older SWI writeup.
2. endrift, [mGBA suite](https://github.com/mgba-emu/suite),
   e6942030d25f, `src/bios-math.c:28–152,160–187`,
   `src/sio-read.c:20–115,124–154`, `src/sio-timing.c:25–34,52–98`.
3. [gbadoc built-in functions](https://gbadev.net/gbadoc/bios.html),
   conventional music-player names, and [libtonc BIOS declarations](https://gbadev.net/libtonc/group__grpBiosMain.htm),
   public API names and parameter shapes.
