// SPDX-License-Identifier: MPL-2.0
//! Mega Drive FM — YM2612 (OPN2) and YM3438 (OPN2C), plus integrated FM in
//! FC1004-class and later ASICs (`consensus` for the shared part numbers,
//! single-source board survey for the matrix \[8\]).
//!
//! # Used in
//!
//! Mega Drive / Genesis boards. The factory FM family per board is a
//! single-source `SEGAChips` survey \[8], except where a Sega service
//! document names the part \[10] (official):
//!
//! - Model 1 VA0–VA3, VA4–VA6.8 (except VA7) and Model 2 VA2/VA2.3:
//!   discrete YM2612. Model 1 VA7, Model 2 VA0/VA1/VA1.8/VA3/VA4 and
//!   Genesis 3 VA1/VA2: integrated FM (FC1004-class, FC1004/FF1004,
//!   FJ3002, FQ8007). Nomad: FF1004. Teradrive is reported with a discrete
//!   YM3438 beside a YM7101 \[8]. Per-board audio paths, connectors and
//!   filters are in the [top-audio mixer][audio]; the chip/pin profile,
//!   board and output connector must stay individually selectable, with a
//!   chip-only output available for boards still awaiting characterization.
//!   Analogue transfer per board/connector is U-0007.
//!
//! # Overview
//!
//! This specification defines digital state, output pin codes and the
//! documented parts of the board signal paths. The slot schedule uses the
//! die-derived YM3438 baseline \[1] (`hw-measured` for the die schedule);
//! YM2612 observations and model differences are applied explicitly
//! (divergences in the behaviour notes below).
//!
//! One MD master tick is one board oscillator period. One FM input clock
//! takes 7 MD ticks. A slot takes 6 FM input clocks (42 MD ticks). An FM
//! frame takes 24 slots (144 FM input clocks, 1,008 MD ticks). Each operator
//! advances once per FM frame. With master clocks of 53,693,175 Hz NTSC and
//! 53,203,424 Hz PAL, the per-channel rates are 53,267.039 and 52,781.175 Hz.
//! One slot is about 0.782 and 0.789 µs respectively. The divisor 7 from the
//! board master is `consensus` \[3]. Number channels 1–6 and use musical
//! operator numbers O1–O4. Slot arithmetic wraps at 24 and channel arithmetic
//! wraps at six \[1].
//!
//! ```text
//! Slot    Channel sequence    Operator
//! 0–5     1, 2, 3, 4, 5, 6    O1
//! 6–11    1, 2, 3, 4, 5, 6    O3
//! 12–17   1, 2, 3, 4, 5, 6    O2
//! 18–23   1, 2, 3, 4, 5, 6    O4
//! ```
//!
//! The observable pipeline phases in slot `c` (entries at distinct phases
//! use the state available at each phase; a write at the end of a slot cannot
//! change a phase that has already occurred; persist intermediate latches,
//! slot phase and clock remainder in save states) \[1\]:
//!
//! ```text
//! Phase  Work in slot c
//! 1      Advance EG timing and diagnostic shifters. At 0 latch LFO PM/AM for this frame.
//! 2      Sample write strobes and busy state. Advance timers, then sample key input for operator c.
//! 3      Update the output pins from the multiplexer, then process the carrier contribution from c-6.
//! 4      Prepare modulation for c+6 using old histories. Update histories with the result at c-6.
//!        Generate the operator result for c-5 using its phase before this slot's phase step.
//! 5      Mask the increment for c-4 on phase reset. Reset/step phase for c-5. Compute the increment for c.
//! 6      Update raw ADSR and phase-reset latch for c-2 (SSG latches from slot c-2). Produce
//!        effective EG attenuation for c-1. Compute SSG flags/polarity/enable latch for c.
//!        Convert the prior slot's rate inputs to an increment, then prepare rate inputs,
//!        AM, TL and SL for c.
//! 7      Latch frequency and key code for c+1. Advance LFO. Apply the matching rotating
//!        register write, then accept new address/data strobes and mode writes. Advance slot.
//! ```
//!
//! # Register / port map
//!
//! The chip bus is eight bits. Board decoding and Z80 bus ownership are in
//! the Z80 spec (§14, archived source). Part I is bank 0 and Part II bank 1;
//! the written byte supplies all eight address or data bits \[1\]\[4\]
//! (`official` port map \[4], `hw-measured` die decode \[1\]).
//!
//! ```text
//! Offset  Z80 base  68000 base  Write          Read YM2612 baseline  Read YM3438 baseline
//! 0       $4000     $A04000     Part I address Live                  Live
//! 1       $4001     $A04001     Part I data    No live decode        Live
//! 2       $4002     $A04002     Part II addr   No live decode        Live
//! 3       $4003     $A04003     Part II data   No live decode        Live
//! ```
//!
//! Part I globals (complete; unlisted globals including `$00–$20,$23,$29,`
//! `$2D–$2F` are unused, and all Part II globals `$00–$2F` are unused, but a
//! data strobe can still signal busy) \[1\]\[4\]:
//!
//! ```text
//! Addr  Bits 7 to 0
//! $21   7 diagnostic byte select, 6 diagnostic read enable, 5 EG force,
//!       4 operator sign test, 3 phase force, 2 timer fast clock,
//!       1 LFO fast clock, 0 EG diagnostic source
//! $22   7:4 unused, 3 LFO enable, 2:0 LFO period select
//! $24   7:0 Timer A preload bits 9:2
//! $25   7:2 unused, 1:0 Timer A preload bits 1:0
//! $26   7:0 Timer B preload
//! $27   7:6 CH3 mode, 5 B flag clear, 4 A flag clear, 3 B flag enable,
//!       2 A flag enable, 1 B load/run, 0 A load/run
//! $28   7 O4, 6 O3, 5 O2, 4 O1 key states, 3 unused, 2:0 channel selector
//! $2A   7:0 offset-binary PCM, forms DAC bits 8:1 after sign conversion
//! $2B   7 channel 6 PCM substitution, 6:0 unused
//! $2C   7 TEST pin output select, 6 envelope timer TEST input gate,
//!       5 global DAC test, 4 channel/operator diagnostic select,
//!       3 DAC bit 0, 2:0 unused
//! ```
//!
//! In `$28`, selector 0/1/2 addresses channels 1/2/3 and 4/5/6 addresses
//! channels 4/5/6; values 3 and 7 select no channel. Each write sets all
//! four requested key states of the addressed channel \[1\]\[4\].
//!
//! Operator rows, both parts: for a row base add J plus `0, 4, 8, 12` for
//! O1, O3, O2, O4 respectively (J = channel index within the bank, 0–2).
//! Offsets with low two bits 3 are holes. For channel 2, Part I row `$30`
//! maps `$31` O1, `$35` O3, `$39` O2, `$3D` O4; the same offsets in Part II
//! address channel 5 \[1\]\[4\]:
//!
//! ```text
//! Base  Bits 7 to 0
//! $30   7 unused, 6:4 DT (sign/magnitude), 3:0 MUL (0 means 1/2, 1-15 literal)
//! $40   7 unused, 6:0 total level (TL)
//! $50   7:6 key scale (KS, also RS), 5 unused, 4:0 attack rate (AR)
//! $60   7 AM gate, 6:5 unused, 4:0 decay rate (DR / D1R)
//! $70   7:5 unused, 4:0 sustain rate (SR / D2R)
//! $80   7:4 sustain level (SL / D1L), 3:0 release rate (RR)
//! $90   7:4 unused, 3 SSG-EG enable, 2 attack polarity, 1 alternate, 0 hold
//! ```
//!
//! Pitch and channel rows, both parts (add J to the row base; all other
//! addresses, including holes with J=3 and `$B8–$FF`, have no assigned
//! register effect). High normal pitch writes update a single shared
//! six-bit latch across both parts and all channels; the low write commits
//! that latch and its own byte. Special pitch has its own shared six-bit
//! high latch. A high-only write changes no running pitch. In the
//! FC1004/Nuked decode, Part II special addresses can write rotating
//! storage with no selected pitch consumer, and Part II `$AC–$AE` can
//! change the shared special high latch used by a subsequent Part I low
//! write \[1\]\[2\] (`hw-measured` die decode, U-0152 for the discrete part):
//!
//! ```text
//! Base  Bits 7 to 0                                            Destination
//! $A0   7:0 FNUM bits 7:0                                      Normal pitch commit
//! $A4   7:6 unused, 5:3 BLOCK, 2:0 FNUM bits 10:8              Normal high latch
//! $A8   7:0 FNUM bits 7:0                                      Special pitch commit
//! $AC   7:6 unused, 5:3 BLOCK, 2:0 FNUM bits 10:8              Special high latch
//! $B0   7:6 unused, 5:3 feedback level, 2:0 algorithm          Channel
//! $B4   7 left, 6 right, 5:4 AMS, 3 unused, 2:0 PMS/FMS        Channel
//! ```
//!
//! `$B4` bit 1 enables that side. See [`Opn2::write`] and the register
//! module for write capture, busy and commit timing.
//!
//! # Behaviour and quirks
//!
//! 1. **Status reads.** Normal live status is D7 busy, D1 B overflow, D0 A
//!    overflow, D6–D2 zero in the die-derived model \[1\] (`hw-measured`).
//!    A read does not acknowledge an overflow. Timer flags are held while a
//!    read is asserted in the FC1004 gate model \[2\]. With diagnostic read
//!    enabled (`$21.6`), the diagnostic byte replaces D7 and the timer
//!    flags (note 8). Reads never read back the selected register. For
//!    unsupported read addresses the YM2612 model returns the last driven
//!    byte from a valid read before decay; before the first valid read or
//!    after expiration the fallback is zero. The binary expiration is
//!    300,000 slots (about 235 ms NTSC) for the discrete profile and a
//!    40,000,000-slot retention constant for the CMOS configuration with
//!    restricted decode, although all four offsets are live in its standard
//!    YM3438 configuration \[1\] (`single-source` for the decay model). On
//!    one PAL MD1600, Nemesis read the same status byte from all four ports
//!    regardless of the latched address \[6\] (`hw-measured`, one board);
//!    keep the profile split until a per-board trace chooses one. Sega's
//!    Sound Software Manual recommends any port and swaps the flag labels
//!    in its status diagram, while the 1991 Software Development Manual
//!    requires `$4000` for reliable busy \[4\] (`official`, both, divergence
//!    D1 in the notes below). `BlastEm` uses the same decode split with a
//!    225,000-slot decay, ymfm returns immediate zero from non-live ports
//!    and rejects mismatched data banks, and GPGX's wrapper returns zero
//!    immediately at offsets 1–3 on the discrete profile \[12\]\[13\]\[14\]
//!    (`single-source` each). Kabuto measured lost writes when sending
//!    address/data or successive registers too fast even with busy polling
//!    \[7\] (`hw-measured`). Physical decay and board bus interaction are
//!    U-0008/U-0009.
//! 2. **Write capture, rotating commit and busy.** One shared address
//!    selection carries the address byte and bank from the address strobe;
//!    a data strobe supplies the payload. Ordinary FM registers take their
//!    bank from the address selection, including a mismatched data port in
//!    the die-derived model. Global registers require a Part I address and
//!    Part I data strobe. Any address strobe cancels the pending rotating
//!    write. A data strobe captures the byte for a selected address with
//!    nonzero upper nibble; captured address/data stay eligible until
//!    superseded and deposit at the matching rotating write opportunity
//!    (phase 7) \[1\]\[2\]. The FC1004 gate model holds the FM payload in a
//!    separate data latch clocked on data strobes, and global writes target
//!    the mode latches immediately on strobe acceptance at the end of the
//!    slot \[2\]. Let B be the bank and J the channel index in the bank:
//!    channel-value rows commit at slots matching channel index `J+3B`
//!    modulo 6; operator-value rows commit at the slot matching `J+3B`
//!    modulo 12 for O1/O2 or `6+J+3B` modulo 12 for O3/O4, each paired
//!    operator having its own write select. The old pending write gets its
//!    commit opportunity before a new strobe takes effect; successive data
//!    writes may replace the pending value before the match. After
//!    accepting data the next match is 1–6 slots (channel rows) or 1–12
//!    slots (operator rows). Busy starts after any data strobe — including
//!    DAC, unused selections, mismatched-bank writes, a zero-upper-nibble
//!    latched address, and no armed address (the last two do not capture a
//!    register); address-only strobes do not start busy. If data is accepted
//!    in slot `c` with busy clear, D7 is 1 after slots `c+1`–`c+32` and 0
//!    after `c+33` (192 FM input clocks, 1,344 MD ticks, 25.03 µs NTSC /
//!    25.26 µs PAL). A strobe during busy does not restart a full 32 slots;
//!    it sets the busy latch while the five-bit counter keeps counting, and
//!    a strobe on the counter wrap continues busy for a further 32 slots.
//!    Busy reflects the port circuit independently of rotating commit
//!    \[1\]\[2\] (`hw-measured` die schedule). The host slot API accepts a
//!    strobe kind on the first sampled-high slot only and needs a sampled-low
//!    slot to rearm (`single-source` model API). Electrical setup/hold and
//!    sub-slot races are U-0009.
//! 3. **Phase generator.** Each operator input is one 11-bit FNUM and one
//!    3-bit BLOCK, latched with the five-bit key code at the end of the
//!    preceding slot. Except in CH3 special/CSM mode, all operators use the
//!    channel's normal pitch. Key code is `4×BLOCK + note`, note derived
//!    from the unmodulated `FNUM >> 7`: 0 for 0–6, 1 for 7, 2 for 8, 3 for
//!    9–15. The increment computation (12-bit `2×FNUM` plus signed LFO PM
//!    offset wrapped modulo 4096, shifted left by BLOCK then right by two;
//!    detune by DT magnitude with key code clamped to 28, mantissa table
//!    and shift `9 − floor(x/2)`, register bit 6 subtracting detune;
//!    multiply by MUL with MUL=0 meaning half truncated, low 20 bits kept)
//!    is in the synthesis module (`phase_increment`) \[1\]\[2\]
//!    (`hw-measured`). The 20-bit running phase updates once per frame at
//!    its phase stage. On real key-on or SSG phase restart the increment
//!    is zeroed first, then phase cleared; test `$21.3` instead clears
//!    phase before each addition without masking the increment.
//! 4. **LFO.** Seven-bit phase Q plus a divider: with test disabled the
//!    divider advances once at slot 23; at every slot compare
//!    `(divider & mask) == mask` before incrementing, on match clear the
//!    divider and advance Q. Mask Q to seven bits when enabled, force zero
//!    when disabled; the divider continues while disabled and changing
//!    speed preserves it. Latch AM/PM at slot 0 before that slot's divider
//!    update. Fast-clock test mode takes mask+1 slots per step. Masks are
//!    108, 77, 71, 67, 62, 44, 8, 5 for `$22.2:0` 0–7 (frames per Q step;
//!    NTSC wave rates 3.853–83.230 Hz over 128 steps) \[1\] (`hw-measured`;
//!    Sega's manual nominal 48.1/72.2 Hz for selections 6/7 is divergence
//!    D7). AM is `2×(63−Q)` for Q=0..63, `2×(Q−64)` for Q=64..127; the AM
//!    gate adds AM shifted right by 7/3/1/0 for AMS 0–3 (peaks 0, 15, 63,
//!    126 EG units). A disabled LFO settles to Q=0 and can leave a fixed AM
//!    attenuation with the gate still set. PM depth/shape table is in the
//!    synthesis module (`pm_offset`) \[1\]\[2\] (`hw-measured`).
//! 5. **Envelope and SSG-EG.** Raw EG attenuation E is unsigned ten-bit,
//!    0 loudest; one unit is 3/32 dB. TL adds eight units per count
//!    (0.75 dB). SL maps 0–14 to `32×SL` and SL 15 to 992 (`E >> 4` = 62);
//!    with zero sustain rate the die model holds there. Nemesis's later
//!    samples describe SL 15 as forced to 1023 \[6\] (`hw-measured`, one
//!    board, divergence D4) — keep 992 as the die baseline. AM and TL are
//!    added after any SSG inversion; the output feeds the operator log sum
//!    as four log-ROM units per EG unit. The global rate clock, key/level
//!    transitions, attack/linear steps and the SSG-EG shape table are in
//!    the envelope module \[1\] (`hw-measured` die schedule; Exodus
//!    follows the measured YM2612 key/SSG edges but is a core, not the
//!    measurement \[15\]). The pipeline holds two stages of TL/SL: raw
//!    ADSR uses two-slot-old TL/SL, effective output one-slot-old TL/AM
//!    \[1\]. The SSG enable used by ADSR is latched at the SSG phase and
//!    used two slots later, so a `$90` write landing at the end of the
//!    operator's own slot still leaves that visit on the old enable
//!    \[1\] (`hw-measured` die schedule, C12 in the source spec).
//! 6. **Operator output, algorithms and accumulator.** Signed 14-bit
//!    result from the quarter-wave/exponent formulas (reproducing all 512
//!    pinned ROM entries; formulas in the synthesis module and
//!    `tools/gen_opn2_tables.py`) \[1\] (`hw-measured`). Modulator sources
//!    and the per-algorithm routing table (direct vs saved histories,
//!    O1 self-feedback arithmetic shift `(10−FB)`, arithmetic `>>1` on
//!    non-O1 inputs) are in the synthesis module (`route_modulation`).
//!    Each channel keeps a signed nine-bit accumulator and published
//!    output: at O1 retirement publish the previous accumulator, start
//!    from zero, add each carrier's arithmetic `result >> 5` saturating
//!    immediately into [−256,255] in table order. There is no final
//!    chip-domain sum of all six channels. Exodus clamps once per channel
//!    and GPGX's older core clamps the final result instead \[13\]\[15\]
//!    (`single-source` each, divergence D5); use per-addition clamping.
//! 7. **DAC multiplexer and pin transfer.** Six sequential four-slot cells
//!    per frame (slots 0–3 CH2, 4–7 CH6, 8–11 CH4, 12–15 CH1, 16–19 CH5,
//!    20–23 CH3), capturing published value and pan at the cell's first
//!    slot before that slot's retirement. PCM substitutes in the CH6 cell
//!    while CH6 FM continues internally when `$2B.7` is set; a `$2A`
//!    write stores bits 8:1 as `(D ^ 0x80) << 1` preserving the low bit
//!    from `$2C.3` (with bit 0 clear, D=00/7F/80/FF give codes
//!    −256/−2/0/254), and the DAC byte is writable with PCM disabled
//!    \[1\]\[2\]. YM3438 drives the signed code for the last three slots
//!    of each cell, 0 otherwise; YM2612 drives it for the last slot only
//!    plus 1 on nonnegative codes, −1/+1 pedestal otherwise, with a
//!    two-step jump between codes −1 and 0 (resistor-string crossover;
//!    the DAC follows the sign at minimum magnitude in blank/masked slots,
//!    adding crossover distortion and apparent leakage). Nuked scales
//!    YM2612 pin codes by three as an unverified output normalization
//!    (`single-source` as quantitative pin normalization) \[1\]. Kabuto
//!    measured once-per-frame effective PCM sampling varying between MD1
//!    and MD2 hardware \[7\] (`hw-measured`, divergence D3); exact mid-cell
//!    aperture is U-0151. A DAC sample occupies one FM channel's output
//!    range (`consensus`): each byte step is two signed nine-bit codes
//!    (64 units in a 14-bit working representation); DAC `$FF` is +254
//!    against a saturated FM channel at +255, both through the same
//!    per-side transfer. The canonical PCM level adopted from this is in
//!    the [top-audio mixer][audio]. Apply the pin transfer before the
//!    board filter.
//! 8. **Test registers, diagnostic word and pins.** `$21` bits: 7 selects
//!    the diagnostic byte (clear = high byte), 6 substitutes the diagnostic
//!    byte for live status, 5 forces the raw EG contribution to zero before
//!    AM/TL and clears the currently scanned EG-timer bit, 4 inverts bit 13
//!    of operator magnitude before phase sign, 3 forces phase origin before
//!    the addition, 2 increments both timers every slot bypassing regular
//!    clock enables, 1 advances the LFO divider every slot (a match still
//!    takes precedence), 0 makes diagnostic bit 14 take the EG serial
//!    output bit instead of the nonzero-increment indicator. `$2C` bits:
//!    7 drives TEST as output (high from end of slot 22 to end of slot 23;
//!    in a row captured after a slot, high on rows whose just-executed slot
//!    is 22), 6 gates the external TEST input into the scanned EG timer
//!    input (with bit 7 set, FC1004 gate-model differences in D6), 5 feeds
//!    PCM in every cell regardless of `$2B` and forces the pin phase active
//!    in all four slots while the channel sample latch is not refreshed
//!    (pan latch still refreshes each cell; on FM accumulation suppress
//!    carrier input and accumulator clear, add 1 saturated, publish the
//!    prior accumulator each slot), 4 uses the channel output latch for
//!    diagnostic data, 3 sets PCM bit 0, 2:1:0 unused. Clear both registers
//!    for normal synthesis \[1\]\[2\] (`hw-measured` die decode). The
//!    diagnostic word snapshots shifters at slot 2 (phase bits 9:0 of slot
//!    21, last effective EG bits 9:0 of slot 0), serializes low-bit-first
//!    shifting right at the beginning of each other slot until next
//!    capture; bits 15/14 are the two serializer sources, 13:9 upper
//!    operator bits (0 when `$2C.4` set), 8:0 low operator bits or the
//!    latched nine-bit channel output. Board TEST wiring, late-ASIC
//!    diagnostic phase and floating-input pin behaviour are U-0008.
//! 9. **Channel 3 mode, timers, CSM and IRQ.** `$27.7:6`: mode 0 all normal
//!    pitch/keying off; mode 1 CH3 split pitch, keying off; mode 2 CH3
//!    split plus CSM; mode 3 split, keying off (`official` manual wording
//!    differs for CH6/operator numbering — divergence D2, die decode
//!    wins). Special pitch pairs: CH3 O3 from `$A8/$AC`, O1 from `$A9/$AD`,
//!    O2 from `$AA/$AE`; O4 keeps `$A2/$A6`; the selected frequency supplies
//!    both phase and EG key scaling; no CH6 operator takes a supplemental
//!    pitch \[1\]\[4\]\[5\]. Timer A increments every FM frame at slot 1 if
//!    running (period `(1024−A)×144` FM input clocks, 18.773 µs–19.224 ms
//!    NTSC); Timer B every 16th FM frame at slot 1 (period
//!    `(256−B)×2304`, 300.373 µs–76.896 ms). The B prescaler keeps ticking
//!    while its load is low. Slot-boundary reload/overflow and sticky-flag
//!    rules are in the register module (`advance_timers`) \[1\]\[2\]. The
//!    IRQ pin is the real-time OR of the two sticky overflow flags,
//!    IRQ pin is the real-time OR of the two sticky overflow flags,
//!    asserted until the matching clear bit (die-derived equation, also
//!    Nemesis's corrected report; his earlier handshake — assert only when
//!    the overflow bit was clear, a further overflow negates the pin — was
//!    withdrawn as a bad test and must not be implemented) \[6\]. On that
//!    Mega Drive the pin is not connected to either CPU \[6\]; Maxim's
//!    notes agree stock software must poll the status byte \[16\]
//!    (`single-source`). Do not deliver Timer A/B interrupts to the 68000
//!    or Z80 on a stock board. Whether the pin is unconnected on every
//!    stock revision is U-0153; the 68000 `RESET` instruction is separate
//!    (U-0086, digits in the unknowns index). CSM trigger split: the
//!    die-derived YM3438 model and FC1004 gate model pulse CSM on Timer A
//!    overflow **or** the load edge (sampled into a pulse held to the next
//!    slot 2, `ORed` with the manual key per operator; contiguous pulses or
//!    a held manual key make no new phase reset; the marker also ORs TL×8
//!    into raw EG even with the manual key high), while Nemesis's discrete
//!    YM2612 measurements follow Timer A overflow only, keep the manual
//!    key and the CSM flag as two flags `ORed` together (manual high masks
//!    CSM edges; holding Timer A at `0x3FF` then releasing the manual key
//!    leaves the operator on) \[1\]\[2\]\[6\]. Mode `10` is CSM and mode
//!    `11` is not on both accounts. Use overflow-only for the discrete
//!    YM2612 profile (`Config::YM2612`/`CsmTrigger::Overflow`); do not
//!    treat the load-edge pulse or TL×8 OR as measured NMOS behaviour
//!    (U-0152, U-0008). Nuked-OPN2's ym2612 chip-type flag does not select
//!    the overflow-only trigger — it selects ladder and status residual
//!    only \[1\].
//! 10. **Reset.** The documented MD Z80 reset path also clears the FM
//!     source \[4\] (`official`). In the slot-model reset, start at slot 0
//!     and zero key state, phase, pitch, feedback, accumulators, PCM code,
//!     mode/test registers, timers, LFO, busy/status and their latches;
//!     each EG starts in release with raw and effective level 1023; all six
//!     channels have L/R enabled and MUL field 0 gives ½; DAC starts
//!     disabled with stored signed code zero (equivalent to `$2A=$80`,
//!     `$2C.3=0`) \[1\]\[2\] (`single-source` for the full simultaneous
//!     Nuked reset image). Board reset-line and synchronous internal-reset
//!     propagation delays, cold analogue charge and state after undersized
//!     reset pulses are open (U-0150).
//! 11. **Board analogue profiles** are in the [top-audio mixer][audio]
//!     (board paths, schematic values, empirical-fit method); the chip
//!     family per board is in "Used in" above. A factory preset binds the
//!     documented chip to that board, a schematic supplies topology and
//!     nominal values, and an `MDFourier` recording supplies an empirical
//!     response for a specific unit and jack — keep those provenance
//!     levels visible.
//!
//! Divergences kept from the source spec: D1 status/busy (note 1), D2
//! CH3/CH6 pitch naming and shared latches (note 9; Sega's manual mentions
//! split pitch for CH6 and numbers CH3 operator pairs differently
//! — `official` wording, die decode is the functional baseline), D3 PCM
//! sampling (note 7), D4 SSG-EG/EG clock (note 5; GPGX's older core's
//! 12-bit EG clock skipping zero on wrap is verified in hardware per
//! \[13\] but the die model uses its split scan/carry timeline — capture
//! a full wrap to compare), D5 intermediate clipping (note 6), D6 timer/
//! TEST corner cases (notes 8–9; FC1004 zeros stopped counters, holds the
//! last timer flag read during an asserted read strobe, uses its internal
//! TEST output at `$2C.7:6=11` vs external pin at `01`, and updates its
//! diagnostic channel latch in DAC test, where Nuked-OPN2 holds the normal
//! latch; `BlastEm` schedules its initial counter reload on an enable edge
//! \[12\] — variant hypotheses except where gate/waveform evidence
//! identifies the part), D7 LFO rates (note 4).
//!
//! # Known unknowns
//!
//! - [U-0007] — Board transfer functions and calibrated gains by connector
//!   and revision (see the [top-audio mixer][audio]).
//! - [U-0008] — YM2612 vs YM3438/ASIC digital differences: status decode,
//!   diagnostic behaviour, CSM load edge, Part II latch, TL injection.
//! - [U-0009] — FM/PSG register timing truth: write races, EG boundary
//!   cases, DAC response, sub-slot setup/hold.
//! - [U-0150] — External `/IC` reset: minimum width, first usable bus-write
//!   edge and first valid FM frame per part family.
//! - [U-0151] — PCM effective aperture inside each four-slot CH6 cell, for
//!   `$2A` and `$2B` separately (refines U-0009).
//! - [U-0152] — Part II `$AC–$AE` shared high latch, load-edge CSM, and
//!   whether the die's TL×8 OR and CH3 output TL-omit happen on a discrete
//!   part (refines U-0008; the key-flag OR and mode-10-only rule agree).
//! - [U-0153] — Whether the IRQ pin is unconnected on every stock board
//!   (the pin equation itself is the OR of the sticky flags).
//! - [U-0086] — 68000 `RESET` instruction peripherals (separate question).
//!
//! # References
//!
//! 1. nukeykt, [Nuked-OPN2 at 335747d78cb0](https://github.com/nukeykt/Nuked-OPN2/tree/335747d78cb0),
//!    `README.md:8–25`, `ym3438.c` (die-derived YM3438 model; `hw-measured`
//!    for the die schedule, cycle labels are a model coordinate system).
//! 2. nukeykt, [Nuked-MD at 594ca2a49410](https://github.com/nukeykt/Nuked-MD/tree/594ca2a49410),
//!    `fm.c` (FC1004 gate model; `hw-measured` for derived gate behaviour).
//! 3. MAME contributors, [MAME at 812ca3447c89](https://github.com/mamedev/mame/tree/812ca3447c89fea656da0767368123609b712b0d),
//!    `src/mame/sega/megadriv.cpp:866–921` (MD input clock = master/7;
//!    `consensus` with the Z80 spec B-01).
//! 4. Sega, [Genesis Sound Software Manual, 1992-02-21, pp. 2, 7–16](https://gendev.spritesmind.net/files/md/tech/Genesis%20Sound%20Software%20Manual%20%5B1992-02-21%5D.pdf)
//!    (`official`); [1991 Software Development Manual v2.0, p. 18](https://gendev.spritesmind.net/files/md/tech/Genesis%20Software%20Development%20Manual%20%5BVersion%202.0%5D%20%5B1991-07-09%5D.pdf)
//!    (`official` for `$4000` busy requirement).
//! 5. Sega, Japanese YM2612 application documentation §§1-5–1-7, 2-1–2-7,
//!    archive ID `segaretro-hardware-programming-ym2612-manual` (`official`).
//! 6. Nemesis, [SpritesMind CSM/status/SSG experiments, pp. 6 and 28](https://gendev.spritesmind.net/forum/viewtopic.php?start=405&t=386)
//!    on one PAL MD1600 (`hw-measured` for those experiments; the SSG
//!    shapes thread is at page 105 of the same topic).
//! 7. Kabuto, [Mega Drive hardware notes](https://plutiedev.com/mirror/kabuto-hardware-notes)
//!    (`hw-measured` for write-spacing loss and PCM sampling).
//! 8. `SEGAChips` contributors, [SEGAChips at 1b378b45c8](https://github.com/emu-russia/SEGAChips/tree/1b378b45c8),
//!    `MDRevisions/Models.md:5–45` (`single-source` full matrix).
//! 9. `MDFourier` project, [measurement report](https://junkerhq.net/MDFourier/files/mdfourier.pdf)
//!    and [recordings](https://junkerhq.net/MDFourier/) (`hw-measured`).
//! 10. Sega service documents (`official`): [PAL-G maintenance manual](https://gamesx.com/files/Mega_Drive_Maintenance_Manual_-_PAL-G%2C_August%2C_1992%2C_Rev._A.pdf),
//!     [Manual 010, April 1994](https://manual.fixim.ru/doc_file/3/man3698-Sega_Service_Manual_-_Genesis__Mega_Drive_PAL__Mega_CD_-_Sega_CD__No_010__April__1994.pdf),
//!     [Model 2 VA0](https://consolemods.org/wiki/images/b/b5/Sega_Genesis_Model_2_VA0_Service_Manual.pdf),
//!     [VA1](https://consolemods.org/wiki/images/9/9e/Sega_Genesis_Model_2_VA1_Service_Manual.pdf),
//!     [VA3](https://gamesx.com/files/SEGA_Genesis_model2_VA3_Service_ManualOCR.pdf);
//!     Sega MD2 supplement lists the separate YM2612 for the Toshiba board.
//! 11. `ConsoleMods`, [board comparison](https://consolemods.org/wiki/Genesis:Motherboard_Differences)
//!     and [audio output comparison](https://consolemods.org/wiki/Genesis:Audio_Output_Comparison)
//!     (`hw-measured` recorded specimens, `single-source` generalizations).
//! 12. Michael Pavone, [BlastEm at 1935a96634f8](https://www.retrodev.com/repos/blastem/file/1935a96634f8/ym2612.c)
//!     (`single-source` for its decode/decay/reload choices).
//! 13. Eke-Eke, [Genesis Plus GX at 2499cd3e3d](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0),
//!     `core/sound/ym2612.c` and `sound.c` (`single-source` each path).
//! 14. yamamotsu / ymfm, [ymfm at 81aec25ccbb9](https://github.com/aaronsnoswell/ymfm),
//!     `src/ymfm_opn.cpp`; modern MAME delegates to ymfm (`single-source`),
//!     so it is not independent confirmation.
//! 15. Exodus authors, [Exodus at 08f388f77040](https://github.com/Exodus-Emu/Exodus),
//!     `Devices/YM2612/YM2612.cpp` (a core following measured edges, not the
//!     measurement).
//! 16. Eke and Sauraen, `SpritesMind` pin-capture and resistor-string analyses
//!     in the Nemesis thread pp. 28+ and
//!     [ladder discussion](https://gendev.spritesmind.net/forum/viewtopic.php?t=386&start=705)
//!     (`hw-measured` for duty and ladder mechanism per \[1\] C9 evidence);
//!     Maxim, [YM2612 notes](https://www.smspower.org/maxim/Documents/YM2612)
//!     (`single-source` for the stock-polling remark).
//! 17. Tower of Power, [top-audio mixer][audio] (canonical level, board
//!     paths, reference-output comparison) and [ADR-0005][canonical].
//!
//! [audio]: archived source
//! [canonical]: archived source
//! [U-0007]: archived source
//! [U-0008]: archived source
//! [U-0009]: archived source
//! [U-0086]: archived source
//! [U-0150]: archived source
//! [U-0151]: archived source
//! [U-0152]: archived source
//! [U-0153]: archived source
//!
#![no_std]
#![forbid(unsafe_code)]

mod envelope;
mod registers;
mod state;
mod synthesis;
mod tables;

pub use state::{EnvelopeStage, Opn2State};
use top_state::{MemBlock, StateError, Stateful};
use top_time::MCLK_TICKS;

/// Length of one OPN2 slot in MD-domain reference ticks (ADR-0002).
pub const SLOT_TICKS: u32 = 42 * MCLK_TICKS;

/// Silicon identity. Both parts share the same slot engine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Variant {
    Ym2612,
    Ym3438,
}

/// Selects the measured discrete or die-derived CSM trigger (behaviour
/// note 9 in the crate header).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CsmTrigger {
    Overflow,
    LoadAndOverflow,
}

/// Immutable chip identity and model options. Include all fields in the
/// board's machine identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub variant: Variant,
    pub csm_trigger: CsmTrigger,
    pub all_status_ports: bool,
}

impl Config {
    pub const YM2612: Self = Self {
        variant: Variant::Ym2612,
        csm_trigger: CsmTrigger::Overflow,
        all_status_ports: false,
    };

    pub const YM3438: Self = Self {
        variant: Variant::Ym3438,
        csm_trigger: CsmTrigger::LoadAndOverflow,
        all_status_ports: true,
    };
}

// Operator pipeline positions relative to this slot.
#[derive(Clone, Copy)]
struct SlotOffsets {
    accumulate: u8,
    operator: u8,
    envelope: u8,
    attenuation: u8,
    pitch: u8,
}

impl SlotOffsets {
    const fn new(slot: u8) -> Self {
        Self {
            accumulate: (slot + 18) % 24,
            operator: (slot + 19) % 24,
            envelope: (slot + 22) % 24,
            attenuation: (slot + 23) % 24,
            pitch: (slot + 1) % 24,
        }
    }
}

// Keep the runtime selection at the pipeline boundary. Each stage then receives
// constant slot coordinates, while the reference uses the saved slot directly.
const SLOT_PIPELINES: [fn(&mut Opn2) -> [i16; 2]; 24] = {
    macro_rules! pipelines {
        ($($slot:literal),*) => {
            [$(Opn2::slot_pipeline::<$slot, true>),*]
        };
    }
    pipelines!(
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23
    )
};

pub struct Opn2 {
    #[cfg(any(test, feature = "path-coverage"))]
    hits: [u64; 37],
    config: Config,
    state: Opn2State,
    // Only the pending write can change its destination or the shared pitch
    // latches. Repeating a deposit is therefore idempotent until new data or
    // an address selection arrives. The hardware pending latch stays saved.
    write_retired: bool,
    // Pure function memo, indexed by operator. A stale entry is safe even
    // across a reset or restore because the key contains every input.
    increments: [(u32, u32); 24],
}

impl Opn2 {
    /// Per-instance test counts in this order: idle host, active host, phase miss, phase hit,
    /// full/silent operator output, full/released envelope, skipped/clocked timer stage,
    /// waiting/retired rotating write, idle with a retired write, slots 0 through 23.
    #[cfg(any(test, feature = "path-coverage"))]
    #[must_use]
    pub fn path_counts(&self) -> [u64; 37] {
        self.hits
    }

    #[must_use]
    pub const fn new(config: Config) -> Self {
        Self {
            #[cfg(any(test, feature = "path-coverage"))]
            hits: [0; 37],
            config,
            state: Opn2State::RESET,
            write_retired: false,
            increments: [(u32::MAX, 0); 24],
        }
    }

    /// Reset internal latches while keeping chip identity and external TEST.
    pub fn reset(&mut self) {
        let test_input = self.state.test_input;
        self.state = Opn2State::RESET;
        self.write_retired = false;
        self.state.test_input = test_input;
    }

    /// Read-only inspection at a scheduler cut.
    #[must_use]
    pub const fn state(&self) -> &Opn2State {
        &self.state
    }

    pub fn set_test_input(&mut self, high: bool) {
        self.state.test_input = high;
    }

    /// TEST output at the current slot boundary, after the previous slot.
    #[must_use]
    pub const fn test_output(&self) -> bool {
        self.state.test2c & 0x80 != 0 && self.state.slot == 23
    }

    #[must_use]
    pub const fn irq(&self) -> bool {
        self.state.timer_a.flag || self.state.timer_b.flag
    }

    /// Coming slots before each timer can raise its flag, unless a port is
    /// written first. The count is exact for a timer that runs to its
    /// overflow. `None` while a write, a carry or a reload is on its way.
    fn flag_slots(&self) -> Option<[u64; 2]> {
        let s = &self.state;
        let (a, b) = (&s.timer_a, &s.timer_b);
        let moving = s.host.address_strobe
            || s.host.data_strobe
            || s.test21 & 4 != 0
            || s.timer_control & 0x30 != 0
            || a.carry
            || a.reload
            || b.carry
            || b.reload
            || a.running != (s.timer_control & 1 != 0)
            || b.running != (s.timer_control & 2 != 0);
        if moving {
            return None;
        }
        // Both timers count at slot 1, B at the wrap of its divider. The
        // flag follows the carry by a slot.
        let first = (25 - u64::from(s.slot)) % 24 + 1;
        let mut quiet = [u64::MAX; 2];
        if a.running && s.timer_control & 4 != 0 {
            quiet[0] = first + 24 * (0x3ff - u64::from(a.count));
        }
        if b.running && s.timer_control & 8 != 0 {
            let frames = 16 * (0xff - u64::from(b.count)) + 15 - u64::from(s.b_divider);
            quiet[1] = first + 24 * frames;
        }
        Some(quiet)
    }

    /// Coming slots in which the interrupt output keeps its level, unless a
    /// port is written first. A board can let the chip fall that far behind.
    /// The count is exact for a timer that runs to its overflow, and zero
    /// while a write, a carry or a reload is on its way.
    #[must_use]
    pub fn quiet_irq_slots(&self) -> u64 {
        match self.flag_slots() {
            None => 0,
            Some(_) if self.irq() => u64::MAX,
            Some([a, b]) => a.min(b),
        }
    }

    /// The live status byte, and the coming slots in which busy and both
    /// timer flags keep their levels unless a port is written first. A
    /// program that only polls the status sees nothing new until then. The
    /// question changes nothing. `None` while the chip is busy, a write or a
    /// carry is on its way, or a test mode shows other bits there.
    #[must_use]
    pub fn still_status(&self) -> Option<(u8, u64)> {
        let s = &self.state;
        if s.host.busy || s.host.busy_latch || s.test21 & 0x40 != 0 {
            return None;
        }
        let [a, b] = self.flag_slots()?;
        let wait = |raised: bool, slots: u64| if raised { u64::MAX } else { slots };
        let quiet = wait(s.timer_a.flag, a).min(wait(s.timer_b.flag, b));
        Some((
            (u8::from(s.timer_b.flag) << 1) | u8::from(s.timer_a.flag),
            quiet,
        ))
    }

    /// Advance by MD-domain reference ticks. Each completed slot emits one
    /// stereo pin sample. The board mixer converts this stream to the ADR-0005
    /// 48 kHz grid. Call this up to each bus boundary before accessing a port.
    pub fn advance(&mut self, ticks: u64, mut output: impl FnMut([i16; 2])) {
        self.advance_channels(ticks, |_, pins| output(pins));
    }

    /// Attribute each stereo pin sample to FM 0–5 or DAC 6 before the
    /// slot retires its register write. DAC test drives all six cells.
    pub fn advance_channels(&mut self, mut ticks: u64, mut output: impl FnMut(usize, [i16; 2])) {
        let mut remaining = u64::from(SLOT_TICKS) - u64::from(self.state.remainder);
        while ticks >= remaining {
            ticks -= remaining;
            let channel = synthesis::OUTPUT_CHANNELS[usize::from(self.state.slot / 4)];
            let source =
                if self.state.test2c & 0x20 != 0 || (channel == 5 && self.state.dac_enabled) {
                    6
                } else {
                    channel
                };
            output(source, self.clock_slot());
            remaining = u64::from(SLOT_TICKS);
        }
        self.state.remainder = (u64::from(SLOT_TICKS) - remaining + ticks).to_le_bytes()[0];
    }

    fn clock_slot(&mut self) -> [i16; 2] {
        SLOT_PIPELINES[usize::from(self.state.slot)](self)
    }

    #[allow(clippy::needless_bitwise_bool)] // Combine latch bits before branching.
    fn slot_pipeline<const SLOT: u8, const FAST: bool>(&mut self) -> [i16; 2] {
        let slot = if FAST { SLOT } else { self.state.slot };
        let c = usize::from(slot);
        let offsets = SlotOffsets::new(slot);
        #[cfg(any(test, feature = "path-coverage"))]
        if FAST {
            self.hits[13 + c] += 1;
        }
        self.advance_envelope_clock(c);
        if c == 0 {
            let q = self.state.q;
            self.state.pm = q >> 2;
            self.state.am = (if q < 64 { 63 - q } else { q - 64 }) * 2;
        }

        let h = &self.state.host;
        let active = !FAST
            || ((h.pending & !self.write_retired)
                | h.address_strobe
                | h.data_strobe
                | h.address_high
                | h.data_high
                | h.busy
                | h.busy_latch);
        #[cfg(any(test, feature = "path-coverage"))]
        if FAST {
            self.hits[usize::from(active)] += 1;
            self.hits[12] += u64::from(!active && h.pending);
        }
        if active {
            self.sample_host();
        }
        // Outside the divider tick and load sample, a timer can change only
        // on a fast-test increment, flag clear, or carry/reload in flight.
        let s = &self.state;
        let clock_timers = !FAST
            || matches!(c, 1 | 2)
            || ((s.test21 & 4 != 0)
                | (s.timer_control & 0x30 != 0)
                | s.timer_a.carry
                | s.timer_a.reload
                | s.timer_b.carry
                | s.timer_b.reload);
        #[cfg(any(test, feature = "path-coverage"))]
        if FAST {
            self.hits[8 + usize::from(clock_timers)] += 1;
        }
        if clock_timers {
            self.advance_timers(c);
        }
        self.sample_key(c);

        let pins = self.output_pins(c);
        self.accumulate(usize::from(offsets.accumulate));
        self.route_modulation(c);
        self.operator_output::<FAST>(usize::from(offsets.operator));
        self.advance_phase::<FAST>(c);

        self.update_envelope::<FAST>(usize::from(offsets.envelope));
        self.envelope_output(usize::from(offsets.attenuation));
        self.update_ssg(c);
        self.prepare_envelope(c);

        self.latch_pitch(usize::from(offsets.pitch));
        self.advance_lfo(c);
        if active {
            self.commit_write::<FAST>(c);
        }
        self.state.slot = (slot + 1) % 24;
        self.state.host.retention = self.state.host.retention.saturating_sub(1);
        pins
    }
}

impl Stateful for Opn2 {
    type Config = Config;
    type Scalars = Opn2State;
    const CHUNK: [u8; 4] = *b"OPN2";
    const VERSION: u16 = 2;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Opn2State) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &Opn2State) {
        self.state = *src;
        // A saved pending write might still be on its way to the register.
        self.write_retired = false;
    }

    fn validate(s: &Opn2State, _: &Config) -> Result<(), StateError> {
        if s.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

#[cfg(test)]
mod tests;
