// SPDX-License-Identifier: MPL-2.0
//! SNES cartridge NEC DSP — `µPD7725` (`µPD77C25`) and `µPD96050`.
//!
//! # Used in
//!
//! Super NES and Super Famicom retail cartridges. The table pairs documented
//! specimens with their port class in note 1. Board numbers omit the SHVC
//! prefix. A title can have several specimens and the labels on the examples
//! do not establish the silicon in every regional printing. Catalogue
//! evidence is consensus where sources agree and is single-source where
//! identified below. \[3]\[6]\[8]\[9]
//!
//! | Chip | Board and port class | Title or specimen |
//! | --- | --- | --- |
//! | DSP-1 | 1B0N-01/-02/-03, `LoROM` upper | Pilotwings |
//! | DSP-1 | 2B3B-01, `LoROM` lower | Super Bases Loaded II, Hanguk Pro Yagu |
//! | DSP-1 | 1K1B-01, `HiROM` with SRAM | Super Mario Kart |
//! | DSP-1 | 1K0N-01, `HiROM` | Super Air Diver (Europe), Michael Andretti's Indy Car Challenge |
//! | DSP-1 family | `HiROM`, consult specimen for PCB and part | Armored Trooper Votoms, Battle Racers, Bike Daisuki! Hashiriya Tamashii (Rider's Spirits), Final Stretch, Super F1 Circus Gaiden, Suzuka 8 Hours (USA) |
//! | DSP-1A | 1K0N-01, `HiROM` | Lock On (USA), Super Air Diver (Japan) |
//! | DSP-1A | 1K1B-01 or 1K1X-01, `HiROM` with SRAM | Suzuka 8 Hours (Japan, 1K1B), Super Mario Kart (PAL, 1K1X) |
//! | DSP-1A | 1B3B-01, `LoROM` upper with SRAM | Super 3D Baseball (Japan) |
//! | DSP-1A | `HiROM`, consult specimen for PCB | Ace o Nerae! |
//! | DSP-1B | 1B0N-10, `LoROM` upper | Pilotwings (UKV specimen, single-source ares) |
//! | DSP-1B | 1K0N-01, `HiROM` | Ballz 3D |
//! | DSP-1B | 1K1X-10, `HiROM` with SRAM | Super Mario Kart (including later Japanese and PAL boards) |
//! | DSP-1B | 2K0N-01 or 2K3X-01/-10, `HiROM` | Super Air Diver 2 (2K0N), Shutokou Battle '94 and Shutokou Battle 2 (2K3X, with SRAM) |
//! | DSP-2 | 1B5B-02, `LoROM` upper with SRAM | Dungeon Master |
//! | DSP-3 | 1B3B-01, `LoROM` upper with SRAM | SD Gundam GX |
//! | DSP-4 | 1B0N-03, `LoROM` upper | Top Gear 3000 (The Planet's Champ TG 3000 in Japan) |
//! | ST010 | 1DS0B-01/-20, SETA `LoROM` | Exhaust Heat II / F1 Race of Champions II |
//! | ST011 | 1DS0B-10, SETA `LoROM` | Hayazashi Nidan Morita Shougi |
//!
//! # Overview
//!
//! A fixed-point processor runs its own mask-ROM instructions alongside the
//! S-CPU. The DSP-1 family provides geometry and arithmetic, DSP-2 handles
//! bitmap operations, DSP-3 assists game logic, DSP-4 provides race-course
//! geometry, and the SETA parts use shared RAM for game-specific commands.
//! These functions come from program and data ROM, with host-visible results
//! through the parallel port or SETA RAM. No audio output or SNES APU
//! connection is involved (single-source nocash \[8], consensus \[2]\[3]\[4]).
//!
//! ```text
//! Module storage (words)     µPD7725          µPD96050
//! Instruction ROM            2048 × 24        16384 × 24
//! Data ROM                   1024 × 16         2048 × 16
//! Data RAM                    256 × 16         2048 × 16
//! PC / RP / DP widths         11 / 10 / 8       14 / 11 / 11 bits
//! Return stack entries         4                 8
//! ```
//!
//! The smaller part's geometry and stack depth are official \[7]. Memory
//! dimensions for both parts are consensus \[2]\[3]\[4]\[5]\[8]. The reference
//! stack depths and observable pointer behavior are in notes 3 and 6.
//!
//! ```text
//! Board class             Oscillator evidence    Mesen2 instruction rate
//! DSP-1/1A/1B/2/3/4       7.600 MHz              7.600 MHz
//! ST010 1DS0B-01/-20      22 MHz, ÷2 reported   11 MHz
//! ST011 1DS0B-10          15 MHz reported       22 MHz
//! ```
//!
//! The console master is the timebase for port ordering, with a separate
//! board-local DSP rate. Clock evidence and divergences are in note 8.
//!
//! # Register / port map
//!
//! ```text
//! DSP register     Width       Function
//! A, B             16 each     ALU accumulators, each with C, Z, OV0, OV1, S0, S1
//! K, L             16 each     Signed multiplier inputs
//! M, N             16 each     High and low halves of the shifted product
//! TR, TRB          16 each     Temporary registers
//! PC, RP, DP       per part    Instruction ROM, data ROM and data RAM word pointers
//! DR, SR           16 each     Parallel payload and status
//! SI, SO           16 each     Serial input/output latches
//!
//! SR bits   Host bits  Meaning
//! 15        7          RQM, request for master
//! 14:13     6:5        USF1:USF0, firmware-defined flags
//! 12        4          DRS, high byte pending in 16-bit DR mode
//! 11        3          DMA, parallel port DMA mode latch
//! 10        2          DRC, DR width (0 = 16-bit, 1 = 8-bit)
//!  9:8      1:0        SOC:SIC, serial output/input width (0 = 16-bit)
//!  7        —          EI, external interrupt enable
//!  6:2      —          Reserved
//!  1:0      —          P1:P0, general-purpose output latches
//!
//! Host select    Read                         Write
//! DR             Next byte of DR              Next byte into DR
//! SR             SR bits 15:8                 Ignored
//! SETA RAM       Selected byte of DSP RAM     Replace selected byte only
//! ```
//!
//! Register layout is official for the smaller part \[7] and common port
//! behavior is consensus \[2]\[3]\[4]\[5]\[8]. Board-specific selects, the
//! transfer state machine and unresolved pin effects follow below.
//!
//! # Behaviour and quirks
//!
//! 1. **Board selects.** The following ranges are inclusive hexadecimal
//!    SNES addresses. The high bank aliases are listed explicitly. For
//!    undisputed windows, the physical board descriptions and emulator
//!    decode agree. For disputed edges, the Mesen2 column defines the
//!    initial reference behavior under D1 (U-3011). \[1]\[2]\[3]\[5]\[6]\[8]
//!
//!    ```text
//!    Class             Banks                  DR          SR
//!    LoROM upper       30–3F / B0–BF          8000–BFFF   C000–FFFF
//!    LoROM upper+SRAM  20–3F / A0–BF          8000–BFFF   C000–FFFF
//!    LoROM lower       60–6F / E0–EF          0000–3FFF   4000–7FFF
//!    HiROM             00–1F / 80–9F          6000–6FFF   7000–7FFF
//!    SETA LLE          60 / E0                even        odd        in 0000–0FFF
//!    SETA LLE RAM      68–6F / E8–EF          0000–0FFF   RAM bytes
//!    ```
//!
//!    Mesen2 maps both `LoROM` upper (30–3F/B0–BF) and `LoROM` lower
//!    on every DSP-n `LoROM`. ares and MAME distinguish the upper and lower
//!    board classes. The 1B5B and 1B3B evidence extends the upper class to
//!    20–3F/A0–BF for Dungeon Master and SD Gundam GX, with cart SRAM on
//!    70–7D/F0–FF according to the board. The starting Mesen2 behavior
//!    uses 30–3F/B0–BF for their upper port window. For 2B3B the named lower
//!    row selects the lower port window, with external SRAM on
//!    70–7D/F0–FF:0000–7FFF. For the upper port windows A14 selects
//!    DR or SR. `HiROM` uses A12 and SETA uses A0. `HiROM` external SRAM
//!    occupies a separate aperture, normally 20–3F/A0–BF:6000–7FFF.
//!    MAD-2 `HiROM` subranges differ in nocash's account. ares extends SETA
//!    register decode to 60–67/E0–E7:0000–3FFF and RAM to
//!    68–6F/E8–EF:0000–7FFF, with additional RAM aliases there. MAME's
//!    SETA handlers use those wider windows, and its high-bank ST011
//!    register read is excluded in the SNES driver. These edges remain
//!    single-source (Mesen2) in the compatibility profile. \[2]\[3]\[5]\[8]
//!
//!    SETA RAM is one shared 4096-byte, battery-backed store, indexed
//!    by the low 12 bits of the byte address. An even address takes the
//!    low byte of a word, an odd address its high byte. DSP accesses are
//!    word-wide and the host aliases share the same words and save image.
//!    DSP-n's private data RAM is volatile. These storage and byte-lane
//!    properties are consensus \[2]\[3]\[4]\[5]\[8].
//!
//! 2. **Instruction fields.** All instructions are one 24-bit word.
//!    The class in bits 23:22 is 00 OP, 01 RT, 10 JP or 11 LD. OP and RT
//!    share the fields below. LD's bits 21:6 are the immediate, bits 5:4
//!    are ignored, and bits 3:0 select a destination. JP's bits 21:13
//!    select a branch, bits 12:2 supply the address within a 2048-word
//!    page, and bits 1:0 are page bits on the larger part. The layout is
//!    official for `µPD7725` and consensus for `µPD96050`. \[2]\[3]\[4]\[5]\[7]\[8]
//!
//!    ```text
//!    OP/RT bits   Meaning
//!    21:20        ALU right operand: RAM[DP], move source, M, N (0–3)
//!    19:16        ALU operation
//!    15           Accumulator: 0 A, 1 B
//!    14:13        DP low nibble: keep, increment, decrement, clear (0–3)
//!    12:9         Mask XORed into DP bits 7:4
//!    8            Decrement RP if set
//!    7:4          Move source
//!    3:0          Move destination (also used by LD)
//!    ```
//!
//!    ```text
//!    Hex   Move source            Move or immediate destination
//!    0     TRB                    Discard
//!    1     A                      A
//!    2     B                      B
//!    3     TR                     TR
//!    4     DP                     DP
//!    5     RP                     RP
//!    6     Data ROM at RP         DR and raise RQM
//!    7     $8000 minus A.S1       SR with writable bits only
//!    8     DR and raise RQM       SO, low-bit-first selector
//!    9     DR                     SO, high-bit-first selector
//!    A     SR                     K
//!    B     SI, high-bit selector  K plus load L from data ROM at RP
//!    C     SI, low-bit selector   L plus load K from RAM at DP with bit 6 set
//!    D     K                      L
//!    E     L                      TRB
//!    F     RAM at DP              RAM at DP
//!    ```
//!
//! 3. **Parallel effects and pointers.** Fetch at the current PC and advance
//!    the PC before execution. OP and RT sample the move source from the
//!    pre-ALU state. The ALU updates the selected accumulator and its flags,
//!    then the sampled word is written to the move destination. Thus a
//!    move to that same accumulator wins the value write while retaining
//!    the ALU flags. A move alone leaves both flag banks intact. ROM and
//!    RAM accesses use the old pointers and wrap at their respective word
//!    capacities, then the pointer fields apply. A DP destination suppresses
//!    both DP modifications and an RP destination suppresses the RP
//!    decrement. LD applies the same destination effects without an ALU
//!    or pointer-update field. The operation order is consensus
//!    \[2]\[3]\[4]\[5]. For DP increment/decrement, carry/borrow stops at
//!    bit 3. The models clear DP bits above 7 for those two actions and
//!    for low-nibble clear. Keep preserves those bits while still applying
//!    the XOR. Pointer register reads use Mesen2's full 16-bit values,
//!    with masked memory addresses. ares/bsnes truncate the pointer
//!    registers to part width. The high DP bank and readback are U-3014.
//!    \[2]\[3]\[4]\[5]\[7]\[8]
//!
//! 4. **ALU and flags.** The left operand is the selected accumulator.
//!    Arithmetic wraps at 16 bits. C input to ADC, SBB and the one-bit left
//!    shift comes from the opposite accumulator's flags. \[2]\[3]\[4]\[5]\[7]
//!
//!    ```text
//!    Hex     Operation
//!    0       Leave accumulator and ALU flags alone
//!    1–3     OR, AND, XOR with the right operand
//!    4–5     Subtract, add the right operand
//!    6–7     Subtract with borrow, add with carry
//!    8–9     Decrement, increment by one
//!    A       Ones' complement
//!    B       Arithmetic right shift by one
//!    C       Left shift by one, inserting opposite C
//!    D–E     Left shift by two or four, filling vacated bits with ones
//!    F       Exchange accumulator bytes
//!    ```
//!
//!    Nonzero operations set S0 from result bit 15 and Z from the
//!    truncated result. S1 takes the new S0 if old OV1 was clear and
//!    otherwise retains its old value. For add/subtract operations
//!    OV0 reports signed overflow and C reports unsigned carry or borrow,
//!    including carry/borrow input. OV1 becomes set on a first overflow.
//!    A later overflow while OV1 is set keeps OV1 only if the new S0
//!    equals the saved S1. Without a new overflow, OV1 persists on
//!    arithmetic. Logical operations, complement, multi-bit shifts and
//!    byte exchange clear C, OV0 and OV1. Single-bit shifts clear both
//!    overflow flags and write the outgoing bit to C. Only the chosen
//!    accumulator's flags change. These transitions follow consensus
//!    \[2]\[3] with \[4]\[5] agreement except for carry/borrow on
//!    ADC/SBB with a wrapped result equal to the original accumulator
//!    (U-3013). NEC documents the auxiliary flags' use for saturation
//!    but leaves S1 unspecified for non-arithmetic operations. \[7]
//!
//! 5. **Multiply pipeline.** Signed 16×16 multiplication is independent
//!    of the ALU. At every instruction boundary, the current K and L
//!    determine the next product. For an unscaled signed product P, the
//!    low 32 bits of 2 × P are split into M (bits 31:16) and N (15:0).
//!    N bit 0 is zero, so the pair carries the 31-bit fixed-point result
//!    in 32 storage bits. The current OP/RT sees the previous M/N even if
//!    it loads a new factor on the same instruction. The emulator model
//!    wraps the exceptional −32768 × −32768 case to M=$8000, N=$0000.
//!    Product layout and pipeline are official for `µPD7725` and consensus
//!    in the emulators. The silicon endpoint remains U-3017. \[2]\[3]\[4]\[5]\[7]\[8]
//!
//! 6. **Control flow.** RT performs OP effects before taking the return
//!    address. A call saves the already advanced PC in a circular return
//!    stack. It writes the entry then advances the stack pointer. RT
//!    retreats the pointer then reads. Use four entries on `µPD7725` and
//!    eight on `µPD96050`, including wrap at depth. ares, bsnes and MAME
//!    expose a 16-entry model. The Mesen2 depths match NEC's `µPD7725`
//!    manual and nocash's part dimensions. \[2]\[3]\[4]\[5]\[7]\[8]
//!
//!    ```text
//!    JP selector        Transfer or condition
//!    000                Jump to SO
//!    080/088/090/098/   Flag-group base, in order C/Z/OV0/OV1/S0/S1
//!    0A0/0A8            base+0: A clear, +2: A set, +4: B clear, +6: B set
//!    0B0,0B1,0B2,0B3    DP low nibble = 0, ≠ 0, = F, ≠ F
//!    0B4 / 0B6          Serial input test clear / set
//!    0B8 / 0BA          Serial output test clear / set
//!    0BC / 0BE          RQM clear / set
//!    100 / 101          Jump to low / high program half
//!    140 / 141          Call in low / high program half
//!    ```
//!
//!    For conditional transfers, the advanced PC supplies bit 13 and the
//!    instruction supplies bits 12:0 (page bits 1:0, then word offset).
//!    Unconditional jumps and calls force bit 13. Only the 11 low bits
//!    reach `µPD7725` instruction ROM. Untaken and unassigned JP selectors
//!    leave the advanced PC in the reference model. Mesen2 accepts jump
//!    via SO and high-half selectors on either part, whereas nocash lists
//!    those selectors only on `µPD96050` (U-3014). Same instruction timing
//!    for a taken branch, call or return as for an untaken branch.
//!    \[2]\[3]\[4]\[5]\[7]\[8]
//!
//! 7. **Host handshaking.** Writing DR from the DSP or using move source
//!    8 sets RQM. Move source 9 reads DR without setting it. Host bytes
//!    use a shared DRS phase for both reads and writes. In 16-bit mode,
//!    the first byte takes or replaces the low lane and sets DRS while
//!    preserving RQM. The second takes or replaces the high lane and
//!    clears DRS and RQM. In 8-bit mode each byte takes or replaces
//!    the low lane and clears RQM. Phase is internal to the port and
//!    independent of the selected address alias. DSP stores to SR preserve
//!    bits 15, 12 and 6:2. An SR read returns the high byte without
//!    acknowledging anything. In the steady 8-bit case DRS starts clear.
//!    Mesen2 preserves and exposes DRS when DRC changes mid-word, while
//!    ares/bsnes mask it on status reads in 8-bit mode (U-3012).
//!    \[2]\[3]\[4]\[5]\[7]\[8]
//!
//!    RQM is a polling handshake. The reference services a selected host
//!    strobe even with RQM clear, with no extra host wait or retry. A
//!    chip DMA mode latch exists but nocash reports that cartridge DRQ
//!    is unwired. SNES DMA/HDMA A-bus accesses to these windows follow
//!    ordinary mapped byte semantics and ordering, including DR phase
//!    changes. They use the S-CPU DMA schedule with no automatic DSP
//!    handshake. Host block-move instructions likewise issue ordinary bus
//!    cycles. External serial, GPIO and INT are outside the cartridge
//!    reference behavior. Mesen2's serial branch tests use SIC/SOC,
//!    while ares, bsnes and MAME use serial acknowledge state. Mesen2
//!    treats both SI selectors alike and both SO selectors alike. MAME
//!    models serial bit reversal and interrupt entry in the standalone
//!    processor. The SNES board pin effects are U-3015. \[2]\[3]\[4]\[5]\[7]\[8]
//!
//! 8. **Run rate, polling loops and reset.** Retire one instruction per
//!    selected DSP clock in the `TopEmu` profile. DSP-n uses 7,600,000 Hz,
//!    ST010 11,000,000 Hz and ST011 22,000,000 Hz. DSP-n agrees between
//!    Mesen2, ares and bsnes v115 at stock settings. ST010 agrees with
//!    both at 11 MHz effective. Where they diverge, ares, bsnes v115 and
//!    MAME configure ST011 for 15 MHz, MAME configures ST010 for 10 MHz
//!    and DSP-n for 8 MHz. MAME's run loop charges one unit per opcode
//!    despite separate metadata reporting a four-cycle min/max. These
//!    are configured reference values. The marked ST010 oscillator
//!    is 22 MHz and the divided execution rate is reported as 11 MHz.
//!    The marked ST011 oscillator is about 15 MHz, with a reported
//!    undivided path. The `TopEmu` ST011 rate is single-source (Mesen2).
//!    U-3010 and U-1576 track physical clock confirmation. \[2]\[3]\[4]\[5]\[8]\[10]
//!
//!    In a reset timing epoch, the Mesen2 model's retired-instruction
//!    budget at console master count t is floor(t × DSP Hz / master Hz).
//!    Use exact integer/rational phase for deterministic `TopEmu` cuts.
//!    Catch up through the budget for a bus strobe before its host-side
//!    effect, for SR and RAM as well as DR. Advance at observation cuts
//!    even in the absence of host accesses. RQM does not halt the core.
//!    A taken self-branch on RQM can keep repeating at normal speed.
//!    Mesen2 skips repeats on later catch-ups when debugging is off
//!    and releases the shortcut on a DR access. A shortcut must be
//!    equivalent at cuts and must not hide stepping or ordered effects.
//!    Ordinary firmware loops (including DP nibble branches) execute
//!    each instruction. This is the Mesen2 time/ordering baseline with
//!    reference agreement on normal opcode cadence and port
//!    synchronization. \[1]\[2]\[3]\[4]
//!
//!    Reset uses PC zero and clears architectural registers and flags
//!    in Mesen2, leaving the allocated stack backing and RAM in place.
//!    Use deterministic zero-filled volatile power-on RAM and stack for
//!    fixtures, restore declared SETA battery RAM, and preserve RAM
//!    across a console reset. Rebase the instruction budget to the reset
//!    master epoch and re-evaluate polling-loop eligibility from the
//!    new instruction stream. Hardware register retention and oscillator
//!    phase at reset remain U-3016. Mid-transfer cuts retain DR/SR including
//!    DRS, both accumulator flag banks, stack state, RAM and DSP time.
//!    This is a `TopEmu` determinism requirement following the reference
//!    state boundaries. \[1]\[2]\[3]\[5]\[7]\[8]
//!
//! 9. **Firmware identity and selection.** D6 requires LLE with separate
//!    verified user-supplied program and data roles. D8 gives precedence
//!    to explicit board selection, then manifest, verified identity and
//!    header heuristic. A header can identify a port family. A firmware
//!    pair explicitly bound to a cartridge identifies its microcode,
//!    while PCB evidence identifies its wiring and can distinguish
//!    DSP-1 from DSP-1A. Merely having a file installed is insufficient
//!    to resolve an ambiguous pairing. Validate both roles for the same
//!    revision before construction. Reject missing, mismatched and
//!    ambiguous bindings with typed diagnostics identifying the affected
//!    role or choice. No HLE fallback, default-to-1B title rule, mixed
//!    pair, or file-length-only admission. \[1]\[2]\[3]\[4]\[6]\[11]
//!
//!    MAME records the same 524288-byte Japanese Super Mario Kart main
//!    ROM (SHA-1 `cbb853bf911255c1d8eb27cd34fc7855a0dda218`) on DSP-1
//!    and DSP-1B builds. The PAL pair likewise shares main ROM SHA-1
//!    `27d9b4f30d39af75075691344b7bdeedbd32ac19`. PCB specimens of
//!    Super Mario Kart show all three package markings. Keep the wiring
//!    and role-pair identities with the main-ROM identity. DSP-1A is a
//!    die shrink with both masks identical to DSP-1, as recorded by
//!    #744 and independently reported by the dump researchers. The
//!    verified common pair answers the canonical identity question in
//!    U-1574. The two hashes cannot label the separate physical part.
//!    Part-to-specimen attribution remains U-1575. \[6]\[9]\[11]\[12]
//!
//!    These are the canonical component identities from the P0 inventory
//!    (single-source `TopEmu` corpus \[11]). A DSP-1A board uses the two
//!    `snes-dsp1-*` roles. Sizes are bytes. Programmable data RAM is
//!    mutable state and has no firmware role.
//!
//!    | Role ID | Bytes | SHA-1 | SHA-256 |
//!    | --- | ---: | --- | --- |
//!    | snes-dsp1-program | 6144 | c5d283604beebb3d832f15a0b3fc60d10dd4bddc | 269584b347a22953a2989494c850a7c1c027f4ca5add517a60e0c7d8833d0fac |
//!    | snes-dsp1-data | 2048 | 589c158685fe3cf88c7ca77cb6083f0e4de9c7c3 | 0b5da6533e55852ee8fc397977ec5576c5b9f1fb2e05656d8f87123a121b076e |
//!    | snes-dsp1b-program | 6144 | 03c6c0bdb40846c42aeff6b716e1ea0e001c3ae3 | 2eccb54a8f89374911f7e2db48f1b4cde855655e28103f7bda2982a5b418a187 |
//!    | snes-dsp1b-data | 2048 | 19d5e822fe15ee6942e9921c3d8275a761a969df | 8546cbac530830446bb8a277f6b139d4ad64d650bdbac7e4e150e2f095665049 |
//!    | snes-dsp2-program | 6144 | 51a274955ef493cfcf2efad7e2ee54738c81eb15 | 62a2ef8d2d7db638f4ec0fbcebf0e5bf18a75ee95be06e885d9519a10487f0da |
//!    | snes-dsp2-data | 2048 | aed9167cc2897cd8d0432f0b8f713fabbc48f5c4 | 3beef9bffdc1e84c9f99f3301d8bd3e520d2e62909a995320f9faeae8f46ec11 |
//!    | snes-dsp3-program | 6144 | 11b7ba3501a8542af4cdfdbd1c9702ae0a0e3fae | aea7b622e7c1de346cb15d16afcbedf92b6798507e179f83ed2a4cff40d0e663 |
//!    | snes-dsp3-data | 2048 | e7ec3da203a4edba2b17c06d9384787304a025a0 | 7fe51796e9c97fee1fa2aab40592b7c78997f67dd00333e69d0f79a12f3cb69f |
//!    | snes-dsp4-program | 6144 | 1abee528a59238fd5668fdcffd598d079cb056c2 | 89b1826e6038be3a0ea0f923e85d589ff6f02dc1a1819fb2ec8c0cea5b333dcd |
//!    | snes-dsp4-data | 2048 | 8f2ffb9c1702aa2f76191e98f3fef43f73e5aab7 | ef3ffb4256dd896a60213269b4e2d3bdd120c97e2fd623bddabbf43c2be422af |
//!    | snes-st010-program | 49152 | 2d0f34074ed3c6dfd61f767ee8b18e699b9769ac | 2c1f74bb5f466d81c64c326e71ac054489efe1abc9a5d6f91aac7747f2ddab67 |
//!    | snes-st010-data | 4096 | bd116501ec41c438fff210fd03233c6c9d15a514 | dc7056a51b53993d7a8ba5bacf9501f785d2fce5e5be748e9ff2737c5938d4a5 |
//!    | snes-st011-program | 49152 | 375eca92592621e83881f3a9d7fd5ea3e5b306dc | d90a5cda380e81cb9ba11a9da7539b173c49b31bedc7a3ac9c3c8b3f97e89e14 |
//!    | snes-st011-data | 4096 | 798ab84110ca93a6e73a540f4146d21f8d9e1442 | b5377d1bebe8adc507a024b6e2b9b8fdf4877e451da84fbad05dff4e4a70311e |
//!
//! 10. **Containers and word order.** The canonical representation is
//!     little-endian within each independently packed word (three bytes
//!     for program, two for data). The canonical split roles are the
//!     sizes in note 9. A packed concatenation stores program followed by
//!     data, with these half-open byte ranges, relative to the firmware
//!     start. Mesen2, ares and bsnes agree on the canonical word order.
//!     The verified No-Intro concatenation digests below are from #744.
//!     Each component uses its own note 9 digest under the same stem.
//!     \[2]\[3]\[4]\[11]
//!
//!     | Stem | Program range | Data range | Bytes | SHA-1 | SHA-256 |
//!     | --- | --- | --- | ---: | --- | --- |
//!     | snes-dsp1 | $0000–$1800 | $1800–$2000 | 8192 | 188d471fefea71eb53f0ee7064697ff0971b1014 | 91e87d11e1c30d172556bed2211cce2efa94ba595f58c5d264809ef4d363a97b |
//!     | snes-dsp1b | $0000–$1800 | $1800–$2000 | 8192 | 78b724811f5f18d8c67669d9390397eb1a47a5e2 | d789cb3c36b05c0b23b6c6f23be7aa37c6e78b6ee9ceac8d2d2aa9d8c4d35fa9 |
//!     | snes-dsp2 | $0000–$1800 | $1800–$2000 | 8192 | 198c4b1c3bfc6d69e734c5957af3dbfa26238dfb | 03ef4ef26c9f701346708cb5d07847b5203cf1b0818bf2930acd34510ffdd717 |
//!     | snes-dsp3 | $0000–$1800 | $1800–$2000 | 8192 | 558da7cb3bd3876a6ca693661ffc6c110e948cf9 | 0971b08f396c32e61989d1067dddf8e4b14649d548b2188f7c541b03d7c69e4e |
//!     | snes-dsp4 | $0000–$1800 | $1800–$2000 | 8192 | af6478aecb6f1b67177e79c82ca04c56250a8c72 | 752d03b2d74441e430b7f713001fa241f8bbcfc1a0d890ed4143f174dbe031da |
//!     | snes-st010 | $0000–$C000 | $C000–$D000 | 53248 | 6472828403de3589433a906e2c3f3d274c0ff008 | fa9bced838fedea11c6f6ace33d1878024bdd0d02cc9485899d0bdd4015ec24c |
//!     | snes-st011 | $0000–$C000 | $C000–$D000 | 53248 | fecbae2cec76c710422486baa186ffa7ca1cf925 | 8b2b3f3f3e6e29f4d21d8bc736b400bc988b7d2214ebee15643f01c1fee2f364 |
//!
//!     Accept explicitly declared packed big-endian roles (including
//!     their program-then-data concatenations) by reversing bytes within
//!     each word before comparing with the canonical component digests.
//!     Apply the declared order independently to program and data. For
//!     example a packed word $123456 is 56 34 12 in canonical order and
//!     12 34 56 in big-endian order. A data word $1234 is 34 12 or 12 34.
//!     In the declared MAME padded big-endian layout, take the three
//!     most significant bytes of each four-byte instruction slot,
//!     omitting the fourth byte, before converting to canonical order.
//!     Its data words remain packed big-endian. DSP-n uses ranges
//!     $0000–$2000 and $2000–$2800 (10240 bytes total). `ST01x` uses
//!     $00000–$10000 and $10000–$11000 (69632 bytes total). MAME ignores
//!     the trailing pad byte and nocash records an FF pad in historical
//!     dumps. Padding never becomes part of either canonical role.
//!     These layout descriptions are single-source for historical
//!     packed big-endian (nocash) and consensus for padded big-endian
//!     (MAME and nocash). \[5]\[8]\[11]
//!
//!     Use the same component checks for a declared firmware tail that
//!     follows the main ROM. Use the specified main-ROM payload size as
//!     its base offset. Require exact total length and verify both
//!     normalized parts before stripping the tail and binding the roles.
//!     Mesen2 and bsnes can consume appended firmware. `TopEmu` takes the
//!     segmentation and layout from the verified recipe or explicit
//!     declaration. An instruction pattern, size residue or filename is
//!     insufficient evidence of order or a valid tail. \[1]\[2]\[4]\[8]
//!
//! # Known unknowns
//!
//! - [U-3010] — SETA oscillator and instruction rates.
//! - [U-3011] — PCB chip selects, aliases and unselected addresses.
//! - [U-3012] — Host strobe edges and DRC changes mid-word.
//! - [U-3013] — Carry/borrow-input boundaries and auxiliary ALU flags.
//! - [U-3014] — Wide pointer updates and reserved flow selectors.
//! - [U-3015] — Serial acknowledgements, GPIO and INT routing.
//! - [U-3016] — Console reset retention and DSP phase.
//! - [U-3017] — Fixed-point multiplier endpoint.
//!
//! [U-3010]: ../../../../../docs/unknowns/U-3010-nec-seta-clocks.md
//! [U-3011]: ../../../../../docs/unknowns/U-3011-nec-board-selects.md
//! [U-3012]: ../../../../../docs/unknowns/U-3012-nec-host-strobes.md
//! [U-3013]: ../../../../../docs/unknowns/U-3013-nec-alu-flags.md
//! [U-3014]: ../../../../../docs/unknowns/U-3014-nec-pointer-widths.md
//! [U-3015]: ../../../../../docs/unknowns/U-3015-nec-sideband-pins.md
//! [U-3016]: ../../../../../docs/unknowns/U-3016-nec-reset.md
//! [U-3017]: ../../../../../docs/unknowns/U-3017-nec-product-endpoint.md
//!
//! # References
//!
//! 1. `TopEmu` [M-SNES epic (#651)](https://github.com/Tower-of-Power/topemu/issues/651)
//!    (D1, D3, D6, D8) and [Stage 1 brief (#908)](https://github.com/Tower-of-Power/topemu/issues/908).
//!    Cartridge/content Stage 1 `crates/top-cart/src/snes/mod.rs:218–304`.
//! 2. `SourMesen`, [Mesen2 pinned source](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb).
//!    `Core/SNES/Coprocessors/DSP/NecDsp.cpp:26–84,95–179,182–273,296–595,632–667`,
//!    `NecDspTypes.h:5–79`, `NecDsp.h:44` in the same directory.
//!    `Core/SNES/BaseCartridge.cpp:309–335,450–487,510–524,934–939`,
//!    `Core/SNES/SnesMemoryManager.cpp:79–85,267–327,345–386`,
//!    `Core/SNES/SnesDmaController.cpp:48–70`,
//!    `Core/SNES/SnesConsole.cpp:67–106,180–188` and
//!    `Core/Shared/FirmwareHelper.h:59–78,130–151`.
//! 3. ares team, [ares pinned source](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558).
//!    Under `ares/component/processor/upd96050/`, `instructions.cpp:1–240`,
//!    `memory.cpp:1–64`, `upd96050.cpp:11–46`, `upd96050.hpp:61–121`.
//!    `ares/sfc/coprocessor/necdsp/necdsp.cpp:20–32`, `memory.cpp:1–27` in
//!    that directory, `ares/sfc/cartridge/load.cpp:375–446` and
//!    `save.cpp:82–93` in the cartridge directory. `mia/medium/super-famicom.cpp:33–60,335–359,392–418,884–907`,
//!    `mia/Database/Super Famicom Boards.bml:162–182,272–281,316–351,440–450,746–755,834–890`.
//!    Specimen entries in `mia/Database/Super Famicom.bml:74–110,3650–3685,5173–5199,5881–5907,6736–6762,8270–8304,8590–8624,10335–10361,10917–10943,12111–12138,13949–13983,14312–14387,14861–14887,15361–15387`.
//! 4. Near, [bsnes v115](https://github.com/bsnes-emu/bsnes/tree/8e80d2f8a43e34a82931e25143b279e5fbcfaedc).
//!    Under `bsnes/processor/upd96050/`, `instructions.cpp:1–245`,
//!    `memory.cpp:1–64`, `upd96050.cpp:11–46`, `upd96050.hpp:59–119`.
//!    `bsnes/sfc/coprocessor/necdsp/necdsp.cpp:20–61`,
//!    `bsnes/sfc/cartridge/load.cpp:476–622`,
//!    `bsnes/heuristics/super-famicom.cpp:109–112,579–603`,
//!    `bsnes/target-bsnes/program/game.cpp:36–72`.
//! 5. `MAMEdev`, [MAME 0.289](https://github.com/mamedev/mame/tree/mame0289).
//!    `src/devices/cpu/upd7725/upd7725.cpp:48–55,140–181,250–288,301–631`,
//!    `src/devices/cpu/upd7725/upd7725.h:92–120`,
//!    `src/devices/bus/snes/upd.cpp:15–23,97–219,228–322,327–357,416–469`,
//!    `src/mame/nintendo/snes.cpp:133–145,190–200,229–239,1218–1229,1258–1262`.
//!    Local `mame-for-ai` revision `38d342ae00aeed50494d00697b8ca14d56c7bdc1`
//!    supplies tooling for installed MAME 0.289. Citations use upstream source.
//! 6. `MAMEdev`, [SNES software list, MAME 0.289](https://github.com/mamedev/mame/blob/mame0289/hash/snes.xml).
//!    `hash/snes.xml:7784–7840,12773–12870,13255–13283,15352–15379,18361–18385,21500–21582,23479–23509,25718–25837,27974–28129,31319–31345,35022–35043,36691–36714,40038–40100,40801–40824,41278–41300,43277–43298,49975–50010,54009–54029,57992–58013,59348–59370,60174–60195,62580–62633,64184–64204`.
//! 7. NEC Electronics, [µPD77C25/77P25 Advanced Product Data Sheet](https://www.cryptomuseum.com/df/telefunken/e2000/files/uPD77C25.pdf).
//!    Architecture and arithmetic, Memory, Interfaces and Communications,
//!    Instruction Set and Reset sections. Applies directly to `µPD77C25`.
//! 8. Martin Korth (nocash), [Fullsnes](https://patrickjohnston.org/ASM/ROM%20data/snestek.htm),
//!    DSP-n/ST010/ST011 overview, register/ALU/JP descriptions, and game
//!    list (mirror text at lines 4841–5246).
//! 9. SNES Central [DSP package survey](https://snescentral.com/chips.php?chiptype=DSPx),
//!    [Super Mario Kart board scans](https://snescentral.com/article.php?id=0166),
//!    [2K3X-01 PCB](https://snescentral.com/pcbboards.php?chip=SHVC-2K3X-01),
//!    and [Super Famicom catalogue, Battle Racers](https://superfamicom.org/info/battle-racers).
//! 10. Martin Korth, [cartridge oscillator survey](https://forums.nesdev.org/viewtopic.php?p=120327),
//!     Fabien Sanglard, [Inside the Super Nintendo cartridges](https://fabiensanglard.net/snes_carts/index.html),
//!     and Near, [ST010/ST011 investigation](https://forums.bannister.org/ubbthreads.php?Board=1&main=6509&type=thread&ubb=printthread).
//! 11. `TopEmu` [firmware inventory (#744)](https://github.com/Tower-of-Power/topemu/issues/744),
//!     section 2 of the inventory comment and
//!     `corpus/firmware/snes-inventory.toml:17–155`.
//! 12. caitsith2 and Near, [NEC DSP dump provenance and digest catalogue](https://caitsith2.com/snes/dsp/),
//!     and Near, [higan firmware documentation](https://bsnes.org/higan/firmware/).
//!
//! Stage 1 author is gpt-6.2-sol and is excluded from implementing #924.
//! Research used source inspection at the pinned revisions. The comparison
//! profiles are stock clocks and board settings, LLE with valid firmware,
//! debugger off except when comparing step semantics, zero-filled configurable
//! power-on RAM, and cheats, overclocking and run-ahead disabled. No runtime
//! comparisons were made. There was no available snes9x black-box run, so no
//! snes9x observations inform the contract. Vendor source and firmware bytes
//! were unopened.
//!
//! ## Fixture list
//!
//! Project-authored microprograms, host probes and synthetic manifests for
//! Stage 2. A fixture with user-supplied firmware, if used for corroboration,
//! identifies it by the two role digests in note 9.
//!
//! - **Decode and ordering.** Seed A=$0002 and a move source from A, then
//!   add one to A while moving its old value to TR. Observe A=$0003 and
//!   TR=$0002. Repeat with A as destination and observe A=$0002 with
//!   the flags from $0003. Verify that class LD reaches the same destination
//!   even with bits 5:4 set, and that RT writes its destination before the
//!   next PC is fetched. Exercise each source/destination pair including
//!   the paired K/L loads and discarded moves that raise RQM.
//! - **ALU and flags.** Cover all 16 operations on both accumulators. From
//!   $7FFF plus one observe $8000 with OV0=OV1=S0=S1=1, C=Z=0.
//!   Add $8000 next and observe $0000 with OV0=1, OV1=0, C=1, Z=1,
//!   S0=0 and S1=1. An ADC with A=$0000, right operand $FFFF and B.C=1
//!   returns $0000 with C=1. The corresponding SBB returns $0000 with
//!   borrow C=1. Walk flag branches for pass/fail and verify the other
//!   accumulator's flags survive. Change A.S1 and observe SGN inputs
//!   $8000 and $7FFF, regardless of which accumulator the OP selects.
//! - **Multiply and pointers.** K=−2 and L=3 yield M=$FFFF, N=$FFF4
//!   on the following instruction. In the OP that changes L, the ALU
//!   still sees the previous product. Probe the two most negative
//!   factors for the reference wrap. Distinguish the last and first
//!   words in each memory, observe RP decrement from zero wrapping on
//!   ROM access, and check DP $AF to $A0 on nibble increment, then
//!   to $F0 for XOR mask 5. On `µPD96050` compare keep with increment
//!   starting at $3AF. The reference keeps $3AF in the first case and
//!   yields $0A0 in the second. A load to DP or RP overrides the
//!   corresponding pointer side effect.
//! - **Control flow.** Exercise both outcomes of each defined condition,
//!   including a counted loop using increment and the DP nibble. For
//!   `µPD96050`, a conditional branch at word $1FFF takes bit 13 from
//!   the advanced PC. Use unique return addresses for calls beyond
//!   depth four and eight, then verify the overwritten oldest entries
//!   and the exact RT target. Check wrapping fetch at each ROM size.
//! - **DR/SR and DMA.** Publish DR=$1234 in 16-bit mode and observe SR
//!   $80, read $34 and observe SR $90, read $12 and observe SR $00.
//!   Reverse direction mid-word to check shared DRS and lane-preserving
//!   writes. In 8-bit mode with clear DRS, a read of $34 clears RQM
//!   in one strobe. An SR write has no effect. Interleave DSP source
//!   selectors 8 and 9 and verify their different RQM effects.
//!   Transfer two bytes from a fixed DR A-bus address via SNES DMA to
//!   a byte-observable B-bus device. With the DSP kept in a safe polling
//!   loop, the destination sees $34 then $12 and DRS returns to zero.
//! - **Board selects and battery.** Probe first and last bytes, mirror
//!   banks and adjacent unmapped addresses for each baseline window in
//!   note 1. Observe the same handshake state via aliases and ordinary
//!   bus decode outside the selected aperture. For SETA, write $CD to
//!   $68:0000 and $AB to $68:0001. Observe $ABCD on DSP RAM word 0,
//!   $CD/$AB via $E8:0000/0001 and the same two bytes after a save/reopen.
//!   Include decodes disputed by the other references as named Mesen2
//!   baseline probes.
//! - **Clock and cuts.** Use a fixed-length instruction sequence ending
//!   in an SR-visible request. At master count t expect the integer
//!   budget in note 8 for NTSC and PAL at all three reference rates.
//!   Compare one large catch-up with irregular cuts, including just
//!   before and at the edge raising RQM. Save after the first DR byte
//!   and inside a polling loop. Restored bus effects, phase and second
//!   byte must match an uninterrupted run. A debug-step trace retains
//!   each loop branch. Reset clears the reference register state while
//!   preserving a seeded SETA RAM word.
//! - **Firmware admission.** Use synthetic words and declared test role
//!   digests to exercise split, packed LE/BE, padded BE and appended
//!   forms at both geometries. Observe identical normalized words and
//!   separate role digests across each encoding. Cross the pair, alter
//!   the split, delete one role and change one word, checking typed
//!   rejection before device construction. Reuse an identical synthetic
//!   main ROM and bind mock DSP-1 or DSP-1B pairs explicitly. Observe
//!   distinct boot identities (with no automatic choice on ambiguity).
//!   Verify that the DSP-1A specimen maps to the same canonical pair
//!   as DSP-1 while retaining the named PCB/part evidence.

use alloc::{boxed::Box, vec::Vec};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_cart::snes::{
    NecBoardSpec, NecBusMap, NecChip, NecFirmwareError, NecFirmwareInput, NecFirmwarePair,
    VerifiedNecFirmware, verify_nec_firmware_with_hasher,
};
use top_state::{MemBlock, MemClass, MemId, pod_struct};
use top_time::{DomainId, Time};
use top_upd77c25::{Core, Memory as NecMemory, Variant, unpack_program_word};

use crate::snes::Board;

/// Pre-allocated volatile Data RAM block ID for DSP-n (`uPD7725`).
///
/// ST010 / ST011 shared battery RAM uses `cart.sram` (`key: 2`).
pub const NEC_DRAM_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 12,
};

/// Map a [`NecChip`] revision to its underlying silicon [`Variant`].
#[must_use]
pub const fn chip_variant(chip: NecChip) -> Variant {
    if chip.is_upd96050() {
        Variant::Upd96050
    } else {
        Variant::Upd7725
    }
}

/// Exact reduced rational ratio `(num, den)` converting elapsed console master
/// clocks to NEC DSP retired instructions (`floor(dt * num / den)`, note 8).
#[must_use]
pub const fn clock_ratio(pal: bool, chip: NecChip) -> (u64, u64) {
    match (pal, chip) {
        (false, NecChip::St010) => (484, 945),
        (false, NecChip::St011) => (968, 945),
        (false, _) => (1_672, 4_725),
        (true, NecChip::St010) => (100_000, 193_467),
        (true, NecChip::St011) => (200_000, 193_467),
        (true, _) => (760_000, 2_128_137),
    }
}

/// Exact retired-instruction budget at a live SNES cut `at` within the timing
/// epoch starting at master edge `epoch_master` (note 8).
#[must_use]
pub fn instruction_budget(board: Board, chip: NecChip, epoch_master: u64, at: Time) -> Option<u64> {
    let (num, den) = clock_ratio(board.pal(), chip);
    match at.domain {
        DomainId::SnesMaster => {
            let dt = at.edge.checked_sub(epoch_master)?;
            let product = u128::from(dt).checked_mul(u128::from(num))?;
            u64::try_from(product / u128::from(den)).ok()
        }
        DomainId::SnesApu => {
            let (r, s) = board.clocks().ratio();
            let at_scaled = u128::from(at.edge) * u128::from(s);
            let epoch_scaled = u128::from(epoch_master) * u128::from(r);
            let dt_scaled = at_scaled.checked_sub(epoch_scaled)?;
            let numerator = dt_scaled.checked_mul(u128::from(num))?;
            let denominator = u128::from(r) * u128::from(den);
            u64::try_from(numerator / denominator).ok()
        }
        _ => None,
    }
}

/// Exact retired-instruction budget at master edge `master` within `epoch_master`.
#[must_use]
pub fn instruction_budget_master(
    board: Board,
    chip: NecChip,
    epoch_master: u64,
    master: u64,
) -> Option<u64> {
    instruction_budget(board, chip, epoch_master, Time::snes_master(master))
}

/// Admit and verify user-supplied NEC DSP firmware against an explicit pair
/// specification (LLE-only, zero HLE fallback, notes 9–10).
///
/// # Errors
/// Returns a typed [`NecFirmwareError`] identifying the missing role, invalid
/// length, invalid split, or digest mismatch.
#[allow(clippy::result_large_err)]
pub fn admit_firmware(
    spec: &NecFirmwarePair,
    input: NecFirmwareInput<'_>,
) -> Result<VerifiedNecFirmware, NecFirmwareError> {
    verify_nec_firmware_with_hasher(spec, input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Admit and verify user-supplied NEC DSP firmware against the canonical
/// inventory pair for `chip` (`DSP-1A` aliases `DSP-1` canonical digests).
///
/// # Errors
/// See [`admit_firmware`].
#[allow(clippy::result_large_err)]
pub fn admit_canonical(
    chip: NecChip,
    input: NecFirmwareInput<'_>,
) -> Result<VerifiedNecFirmware, NecFirmwareError> {
    admit_firmware(chip.canonical_pair(), input)
}

/// Compute a [`NecFirmwarePair`] digest descriptor from canonical little-endian
/// program and data slices (for synthetic test fixtures without retail firmware).
#[must_use]
pub fn digest_firmware_pair(
    stem: &'static str,
    program_role_id: &'static str,
    data_role_id: &'static str,
    program_le: &[u8],
    data_le: &[u8],
) -> NecFirmwarePair {
    let mut concat = Vec::with_capacity(program_le.len() + data_le.len());
    concat.extend_from_slice(program_le);
    concat.extend_from_slice(data_le);
    NecFirmwarePair {
        stem,
        program_role_id,
        data_role_id,
        program_bytes: program_le.len(),
        data_bytes: data_le.len(),
        program_sha1: Sha1::digest(program_le).into(),
        program_sha256: Sha256::digest(program_le).into(),
        data_sha1: Sha1::digest(data_le).into(),
        data_sha256: Sha256::digest(data_le).into(),
        concat_sha1: Sha1::digest(&concat).into(),
        concat_sha256: Sha256::digest(&concat).into(),
    }
}

/// Resolved boot identity of an attached NEC DSP cartridge board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NecBootIdentity {
    pub chip: NecChip,
    pub bus_map: NecBusMap,
    pub pcb: Option<&'static str>,
    pub program_role_id: &'static str,
    pub data_role_id: &'static str,
    pub program_sha256: [u8; 32],
    pub data_sha256: [u8; 32],
}

/// Canonical POD scalar state for an attached NEC DSP core (stored at `Scalars` tag `26`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NecDspScalars {
    pub chip: NecChip,
    pub bus_map: NecBusMap,
    pub core: Core,
    pub epoch_master: u64,
    pub retired: u64,
}

pod_struct!(NecDspScalars {
    1 => chip: NecChip,
    2 => bus_map: NecBusMap,
    3 => core: Core,
    4 => epoch_master: u64,
    5 => retired: u64,
});

impl NecDspScalars {
    /// Cold power-on state at master epoch `0`.
    #[must_use]
    pub const fn cold(chip: NecChip, bus_map: NecBusMap) -> Self {
        Self {
            chip,
            bus_map,
            core: Core::power_on(),
            epoch_master: 0,
            retired: 0,
        }
    }

    /// Rebase the timing epoch on a console warm reset while preserving stack backing.
    pub const fn reset(&mut self, now_master: u64) {
        self.core.reset();
        self.epoch_master = now_master;
        self.retired = 0;
    }

    /// Validate POD scalars against `board`, master frontier `master`, and optional `cut`.
    #[must_use]
    pub fn valid(&self, board: Board, master: u64, cut: Option<Time>) -> bool {
        let variant = chip_variant(self.chip);
        if !self.core.valid(variant) {
            return false;
        }
        if self.chip.is_upd96050() != matches!(self.bus_map, NecBusMap::Seta) {
            return false;
        }
        if self.epoch_master > master {
            return false;
        }
        let budget = match cut {
            Some(at) => instruction_budget(board, self.chip, self.epoch_master, at),
            None => instruction_budget_master(board, self.chip, self.epoch_master, master),
        };
        budget.is_some_and(|limit| self.retired <= limit)
    }
}

/// Runtime NEC DSP device owned by [`crate::snes::Machine`].
pub(crate) struct NecDsp {
    identity: NecBootIdentity,
    prog_bytes: Box<[u8]>,
    prog_words: Box<[u32]>,
    data_bytes: Box<[u8]>,
    data_words: Box<[u16]>,
    /// Volatile Data RAM for DSP-n (`key: 12`, 512 bytes); empty for SETA
    /// (which uses durable `cart.sram` at `key: 2`).
    pub(crate) dram: MemBlock,
}

impl NecDsp {
    pub(crate) fn from_verified(spec: NecBoardSpec, verified: VerifiedNecFirmware) -> Self {
        let prog_words: Vec<u32> = verified
            .program_le
            .chunks_exact(3)
            .map(|chunk| unpack_program_word([chunk[0], chunk[1], chunk[2]]))
            .collect();
        let data_words: Vec<u16> = verified
            .data_le
            .chunks_exact(2)
            .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
            .collect();
        let dram_len = if matches!(spec.bus_map, NecBusMap::Seta) {
            0
        } else {
            spec.chip.ram_bytes()
        };
        Self {
            identity: NecBootIdentity {
                chip: spec.chip,
                bus_map: spec.bus_map,
                pcb: spec.pcb,
                program_role_id: verified.program_role_id,
                data_role_id: verified.data_role_id,
                program_sha256: verified.program_sha256,
                data_sha256: verified.data_sha256,
            },
            prog_bytes: verified.program_le.into_boxed_slice(),
            prog_words: prog_words.into_boxed_slice(),
            data_bytes: verified.data_le.into_boxed_slice(),
            data_words: data_words.into_boxed_slice(),
            dram: MemBlock::new(NEC_DRAM_MEM_ID, MemClass::Volatile, dram_len),
        }
    }

    #[must_use]
    pub(crate) const fn identity(&self) -> NecBootIdentity {
        self.identity
    }

    #[must_use]
    pub(crate) const fn variant(&self) -> Variant {
        chip_variant(self.identity.chip)
    }

    #[must_use]
    pub(crate) fn prog_bytes(&self) -> &[u8] {
        &self.prog_bytes
    }

    #[must_use]
    pub(crate) fn data_bytes(&self) -> &[u8] {
        &self.data_bytes
    }

    #[must_use]
    pub(crate) fn dram_bytes<'a>(&'a self, cart_sram: &'a MemBlock) -> &'a [u8] {
        if matches!(self.identity.bus_map, NecBusMap::Seta) {
            cart_sram.bytes()
        } else {
            self.dram.bytes()
        }
    }

    #[must_use]
    pub(crate) fn prog_word(&self, pc: u16) -> u32 {
        let index = usize::from(pc & self.variant().prog_mask());
        self.prog_words.get(index).copied().unwrap_or(0)
    }

    #[must_use]
    pub(crate) fn is_rqm_self_loop(&self, core: &Core, cart_sram: &MemBlock) -> bool {
        let ram = if matches!(self.identity.bus_map, NecBusMap::Seta) {
            cart_sram.bytes()
        } else {
            self.dram.bytes()
        };
        let view = NecMemReadOnly {
            prog: &self.prog_words,
            data_rom: &self.data_words,
            ram,
        };
        core.is_rqm_self_loop(self.variant(), &view)
    }

    pub(crate) fn step_one(&mut self, core: &mut Core, cart_sram: &mut MemBlock) {
        let variant = self.variant();
        let ram = if matches!(self.identity.bus_map, NecBusMap::Seta) {
            cart_sram
        } else {
            &mut self.dram
        };
        let mut bridge = NecMemBridge {
            prog: &self.prog_words,
            data_rom: &self.data_words,
            ram,
        };
        core.step(variant, &mut bridge);
    }
}

struct NecMemReadOnly<'a> {
    prog: &'a [u32],
    data_rom: &'a [u16],
    ram: &'a [u8],
}

impl NecMemory for NecMemReadOnly<'_> {
    fn read_prog(&self, word_addr: u16) -> u32 {
        self.prog.get(usize::from(word_addr)).copied().unwrap_or(0)
    }

    fn read_data_rom(&self, word_addr: u16) -> u16 {
        self.data_rom
            .get(usize::from(word_addr))
            .copied()
            .unwrap_or(0)
    }

    fn read_ram(&self, word_addr: u16) -> u16 {
        let base = usize::from(word_addr) * 2;
        match self.ram.get(base..base + 2) {
            Some([lo, hi]) => u16::from_le_bytes([*lo, *hi]),
            _ => 0,
        }
    }

    fn write_ram(&mut self, _word_addr: u16, _value: u16) {}
}

struct NecMemBridge<'a> {
    prog: &'a [u32],
    data_rom: &'a [u16],
    ram: &'a mut MemBlock,
}

impl NecMemory for NecMemBridge<'_> {
    fn read_prog(&self, word_addr: u16) -> u32 {
        self.prog.get(usize::from(word_addr)).copied().unwrap_or(0)
    }

    fn read_data_rom(&self, word_addr: u16) -> u16 {
        self.data_rom
            .get(usize::from(word_addr))
            .copied()
            .unwrap_or(0)
    }

    fn read_ram(&self, word_addr: u16) -> u16 {
        let base = usize::from(word_addr) * 2;
        match self.ram.bytes().get(base..base + 2) {
            Some([lo, hi]) => u16::from_le_bytes([*lo, *hi]),
            _ => 0,
        }
    }

    fn write_ram(&mut self, word_addr: u16, value: u16) {
        let base = usize::from(word_addr) * 2;
        let _ = self.ram.write(base, &value.to_le_bytes());
    }
}
