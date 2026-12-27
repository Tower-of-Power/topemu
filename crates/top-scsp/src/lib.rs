// SPDX-License-Identifier: MPL-2.0
//! # Saturn Custom Sound Processor (SCSP, Yamaha YMF292-F, Sega 315-5687)
//!
//! ## Used in
//!
//! Sega Saturn, all console models. Its registers and its 512 KiB sound RAM
//! are on the private bus of the 68EC000 sound processor and are also
//! reached by the main processors through the B-bus.
//!
//! ## Overview
//!
//! 32 slots, each a PCM player (8-bit or 16-bit samples from sound RAM, with
//! forward, reverse and alternating loops) that can also act as an FM
//! operator: the output of other slots, taken from a short history buffer
//! (the sound stack), modulates its phase. Each slot has an envelope
//! generator, a low-frequency oscillator, a total level, a direct send with
//! pan and an effect send into a 128-step DSP that uses sound RAM as delay
//! memory. The chip also has three timers, a MIDI port, a DMA function for
//! sound RAM and two interrupt systems: one towards the sound processor and
//! one towards the SCU ("sound request"). CD audio enters as the external
//! input of the DSP mixer. Official \[1].
//!
//! Clock: 22.5792 MHz = 512 x 44,100 Hz; one output sample every 512 clocks.
//! The 68EC000 runs at half the chip clock. Official \[1].
//!
//! ## Register / port map
//!
//! Offsets from the SCSP register base (CPU address `05B0_0000h`, sound
//! processor address `10_0000h`); 16-bit registers. Official \[1].
//!
//! ```text
//! Slot n at n * 20h, n = 0..31:
//! 00  bit 12 KYONEX, bit 11 KYONB, bits 10..9 SBCTL, bits 8..7 SSCTL,
//!     bits 6..5 LPCTL, bit 4 PCM8B, bits 3..0 SA 19..16
//! 02  SA 15..0 (start address)
//! 04  LSA (loop start)            06  LEA (loop end)
//! 08  bits 15..11 D2R, bits 10..6 D1R, bit 5 EGHOLD, bits 4..0 AR
//! 0A  bit 14 LPSLNK, bits 13..10 KRS, bits 9..5 DL, bits 4..0 RR
//! 0C  bit 9 STWINH, bit 8 SDIR, bits 7..0 TL
//! 0E  bits 15..12 MDL, bits 11..6 MDXSL, bits 5..0 MDYSL
//! 10  bits 14..11 OCT, bits 9..0 FNS
//! 12  bit 15 LFORE, bits 14..10 LFOF, bits 9..8 PLFOWS, bits 7..5 PLFOS,
//!     bits 4..3 ALFOWS, bits 2..0 ALFOS
//! 14  bits 6..3 ISEL, bits 2..0 IMXL
//! 16  bits 15..13 DISDL, bits 12..8 DIPAN, bits 7..5 EFSDL, bits 4..0 EFPAN
//!
//! Common, from 400h:
//! 400  bit 9 MEM4MB, bit 8 DAC18B, bits 7..4 VER, bits 3..0 MVOL
//! 402  bits 8..7 RBL, bits 6..0 RBP (DSP ring buffer length and position)
//! 404  read MOFULL 12, MOEMP 11, MIOVF 10, MIFULL 9, MIEMP 8, MIBUF 7..0
//! 406  write MOBUF 7..0 (MIDI output)
//! 408  write MSLC 15..11, read CA 10..7, stage 6..5 and level 4..0
//! 412  DMEA 15..1 (sound RAM byte address, write only)
//! 414  DMEA 19..16 in 15..12, DRGA 11..1 (register byte address, write only)
//! 416  read/write DGATE 14, DDIR 13, DEXE 12
//!      write only DTLG 11..1 (byte count)
//! 418  bits 10..8 TACTL, bits 7..0 TIMA   41A  timer B   41C  timer C
//! 41E  SCIEB  420  SCIPD  422  SCIRE (sound processor interrupts)
//! 424  SCILV0  426  SCILV1  428  SCILV2 (interrupt level bits)
//! 42A  MCIEB  42C  MCIPD  42E  MCIRE (main processor interrupts)
//!
//! Sound stack:
//! 600..67F  SOUS, 64 R/W words: two generations of the 32 slot outputs
//!
//! DSP, from 700h:
//! 700  COEF, 64 words (13 bits used)   780  MADRS, 32 words
//! 800  MPRO, 128 steps of 4 words      C00  TEMP, 128 entries of 2 words
//! E00  MEMS, 32 entries of 2 words     E80  MIXS, 16 entries of 2 words
//! EC0  EFREG, 16 words                 EE0  EXTS, EX0 (left), EX1 (right)
//!
//! MPRO word 0 holds program bits 63..48. In TEMP, MEMS and MIXS the low part
//! comes first: bits 7..0 of a 24-bit value in the first word and bits 23..8
//! in the second; for the 20-bit MIXS, bits 3..0 and then bits 19..4.
//!
//! MPRO controls by word, local bit numbers (single-source \[10]\[11]):
//! 0  14..8 TRA, 7 TWT, 6..0 TWA
//! 1  15 XSEL, 14..13 YSEL, 11..6 IRA, 5 IWT, 4..0 IWA
//! 2  15 TABLE, 14 MWT, 13 MRD, 12 EWT, 11..8 EWA, 7 ADRL, 6 FRCL,
//!    5..4 SHIFT, 3 YRL, 2 NEGB, 1 ZERO, 0 BSEL
//! 3  14..9 COEF, 8 NOFL, 6..2 MASA, 1 ADREB, 0 NXADR
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Key on is latched.** Writing KYONB only stores the request; a write
//!    with KYONEX set applies the stored requests of all 32 slots, at the
//!    next sample period. A slot in release starts again when its request is
//!    set, any other slot goes to release when its request is clear, and the
//!    rest keep playing. Official \[1] p. 35; KYONEX is not stored.
//! 2. **Pitch.** The phase step of a slot is `(1024 + FNS)` shifted by OCT,
//!    a signed octave from -8 to +7, relative to 44.1 kHz at OCT 0 and FNS 0.
//!    Official \[1]. The fraction has 14 bits, of which the upper 6 mix the
//!    two neighbouring samples. Reading of \[3].
//! 3. **Envelope.** Attack, first decay, second decay and release, with a
//!    10-bit attenuation, a decay level DL and key rate scaling KRS. A rate
//!    of 0 never moves. KRS = Fh turns scaling off. EGHOLD presents zero
//!    attenuation during attack. LPSLNK ends attack at loop entry even
//!    if the attack finished early or has yet to reach full volume. Decay 1
//!    ends on equality of the upper five bits with DL. A linked attack can
//!    miss DL altogether. Official \[1] pp. 35, 40–45, 73.
//!    - Exact timing follows \[18] (single-source, Mednafen, U-4840).
//!      Scaling adds KRS + signed OCT clamped to 0..Fh and ignores FNS.
//!      Key-on starts at 280h, or zero for a scaled attack rate of 32 or
//!      more. Crossing 32 during attack stops further steps. All slots
//!      share the sample clock. For a decay increment g the attack removes
//!      ceil((level + 1) × g / 16). Test the old level and loop flag for
//!      segment changes, then apply keys and detect loops (rule 11).
//!    - At 3FFh the slot no longer fetches waveform data (\[1] p. 21).
//!      The model cuts off earlier. With the envelope enabled, 3BFh is
//!      the last starting level that allows a fetch, even with SDIR set.
//!      The envelope keeps running after fetches stop \[18].
//! 4. **Low-frequency oscillator.** Each slot has one periodic phase for
//!    pitch and amplitude, with independent waveforms and depths. Noise
//!    ignores LFOF and LFORE. Official \[1] pp. 76–79. The following
//!    integer rules use \[6] (single-source, U-4841), derived in \[7].
//!    - The first sample advances phase. For LFOF = 4q + r the next step
//!      comes after (8 − r) × 2^(7 − q) − 4 samples. Reload on expiry,
//!      even in idle slots. LFORE forces phase zero on every sample between
//!      pitch and amplitude reads, even when the divider has yet to expire.
//!      The divider keeps running. Key events leave the oscillator alone.
//!    - At phase p (0..255), saw is p rounded down to even. Square gives
//!      0 then 254 for amplitude and +126 then −128 for pitch. Triangle
//!      gives twice the distance to the nearer endpoint for amplitude.
//!      For pitch, advance that triangle by 64 positions and subtract 128.
//!      Noise uses the even part of the low byte of the shared register.
//!      Interpret saw and noise as signed bytes for pitch.
//!    - Read pitch before stepping phase and noise, amplitude afterwards.
//!      Depth zero disables its path. Otherwise shift right by 7 − depth,
//!      rounding down. Multiply pitch by `floor(mantissa / 16)`, divide
//!      by 64 rounding down, and add the result to the mantissa before
//!      octave scaling. Amplitude adds to the attenuation in rule 10.
//! 5. **FM through the sound stack.** SOUS has two banks of 32 signed
//!    words. CPU accesses address them directly. A carrier adds each
//!    six-bit selector to its own position in the ring, modulo 64.
//!    The position advances once per slot, starting at zero. Official
//!    \[1] pp. 30, 46, 56–60, 65–68. Reset and timing follow \[8]
//!    (single-source, Mednafen).
//!    - After reading the inputs, publish the output from four slots
//!      earlier at that producer's position, unless its STWINH is set.
//!      This is the attenuated word before either send. The first
//!      carrier to see it is five slots later. For self-feedback 20h
//!      selects the previous sample and 00h the one before that.
//!    - MDL 0..4 gives zero displacement. At depth m = 5..15, for the
//!      full signed sum S, add 2 × floor(S × 2^(m − 11)) to the six-bit
//!      interpolation fraction. The low six bits weight the second
//!      sample. The next eleven bits, signed, offset the first address
//!      before the short-wave mask. Offset the second address (base + 1)
//!      the same way using the following slot's fraction for the carry.
//!      Complement the fraction of each backward slot independently.
//!      Slot 31 sees slot 0 after its advance. The phase accumulators
//!      themselves are unaffected. Single-source \[8], derived in \[9].
//!      Ymir drops an odd sum bit and wraps before the carry (U-4842).
//! 6. **Effect DSP.** Run all 128 steps each sample, even when muted.
//!    Storage and signal widths are official \[1] pp. 11, 31–33, 103,
//!    106–107. The following timing and arithmetic use \[10] (single-source,
//!    Mednafen), derived in \[11]. See U-4843 for unresolved cases.
//!    - Consume the previous MIXS, then clear it for the new slot outputs.
//!      IMXL 0 mutes. Otherwise accumulate each signed slot word times 16
//!      divided by 2^(7 − IMXL), rounded down, on bus ISEL modulo 2^20.
//!      CPU accesses see that sum between passes. EXTS reads expose the
//!      external words, writes have no effect. COEF uses bits 15..3.
//!    - IRA selects MEMS (00..1Fh), MIXS × 16 (20..2Fh), EXTS × 256
//!      (30..31h) or the held input. X selects TEMP or this input. Y
//!      selects the fraction, coefficient, saved input bits 23..11 or
//!      its bits 15..4 with a leading zero. YRL saves input for later.
//!      Add floor(X × Y / 4096), signed 24 by 13 bits, to TEMP or the
//!      previous accumulator, optionally negated. ZERO overrides both
//!      B controls. Keep the signed low 26 bits of the sum.
//!    - SHIFT uses the previous accumulator. Modes 1 and 2 double it.
//!      Modes 0 and 1 saturate to signed 24 bits, 2 and 3 wrap. TWT
//!      stores this output and EWT stores its upper word. FRCL and ADRL
//!      latch the low and high 12 bits in mode 3. Otherwise latch output
//!      bits 23..11 and the signed high byte of input. Both take effect
//!      on the next step. TEMP indices include the descending counter.
//!    - Delay addresses start at MADRS plus optional signed 12-bit address
//!      and optional one. TABLE wraps at 65536 words. Ring mode adds
//!      the counter and wraps at 8192 × 2^RBL words. Add RBP × 4096
//!      modulo 2^19. Only the lower half has RAM. The counter starts at
//!      zero and counts down once per pass, reloading at zero from RBL.
//!    - Service requests one step later. IWT copies the last read result
//!      after input selection and before servicing RAM, so latency is two
//!      steps even across passes. A simultaneous read wins and leaves
//!      a write pending on the shared address latch (U-4843).
//!    - NOFL transfers the upper word with zero fill on expansion. Float
//!      words hold sign, four-bit exponent and eleven payload bits. Count
//!      up to twelve repeated sign bits below the sign for the exponent.
//!      Omit the next opposite bit and truncate to eleven bits. At twelve
//!      keep the low eleven directly. Larger exponents decode as twelve.
//! 7. **Timers.** Three 8-bit up-counters, each clocked every 1, 2, 4 .. 128
//!    samples. A write of the count takes effect at the next clock of the
//!    timer. Bits 6, 7 and 8 of the pending registers are set when a counter
//!    becomes `FFh`. Official \[1] pp. 92-94 for the clocks and bits; the
//!    moment of the load and of the request is a reading of \[3].
//! 8. **Interrupts.** SCIPD / SCIEB / SCIRE serve the sound processor, with
//!    the level of each source built from one bit of each SCILV register;
//!    sources 7 to 10 share a level. MCIPD / MCIEB / MCIRE serve the main
//!    side through the SCU. A source is recorded on both sides whether it is
//!    enabled or not. Software can set only bit 5 of the pending registers.
//!    Official \[1] pp. 96-100.
//! 9. **Loops.** A slot plays from SA to LSA once and then between LSA and
//!    LEA. The reverse loop turns at LSA and continues downwards from LEA.
//!    The alternating loop changes its direction at both points. Without a
//!    loop the slot goes silent at LEA. Official \[1]; the overshoot at a
//!    loop point is carried over, a reading of \[3].
//! 10. **Attenuation.** Add the envelope, four times TL and amplitude
//!     modulation, up to 3FFh. 40h is 6 dB and the steps between are
//!     linear. SDIR bypasses this sum. Reading of \[3]\[6].
//! 11. **Sample period.** Latch EXTS, run MIDI, timers and DSP, then all
//!     envelopes, key requests and loop points, then each slot in turn. The
//!     noise source is a 17-bit shift register that moves once per slot.
//!     Reading of \[3]. The hardware spreads the slots over the period.
//! 12. **Write-only registers** of the common block read as 0. Official
//!     \[1] for which can be read; the 0 is a reading of \[3].
//! 13. **Stereo routing.** DISDL and DIPAN control the direct output of
//!     each of the 32 slots. EFSDL and EFPAN in slots 0 to 15 control the
//!     corresponding EFREG returns. Slots 16 and 17 control EXTS 0 and 1.
//!     The two paths add independently. Send 0 mutes, 7 passes at full
//!     level and each step down costs 6 dB. Pan 00h and 10h are centre.
//!     Each step towards 0Fh lowers the left side by 3 dB, towards 1Fh
//!     the right. The last step mutes that side. Official \[1] pp. 84–88.
//! 14. **DAC words.** Each 6 dB halves the sample. An extra 3 dB gives
//!     three quarters of that. Round down once per send per side. MVOL 0
//!     mutes the sum and 15 passes it unchanged, with 3 dB per step.
//!     Clip after MVOL to signed 16 bits. DAC18B selects 18-bit words
//!     with two low zeros. Width selection is official \[1] p. 88. The
//!     arithmetic follows \[4] and \[5]. The overflow warning in \[1]
//!     suggests clipping earlier. See U-4845.
//! 15. **Sound RAM DMA.** A write of one to DEXE starts a block using
//!     the newly written control and length. DDIR clear copies RAM to
//!     registers, set copies registers to RAM. DGATE supplies zero in
//!     either direction. Both offsets advance by two per 16-bit word.
//!     On completion DEXE clears and bit 4 latches in both pending
//!     registers, independently of their enables. Official \[1] pp. 97–98,
//!     101–102. The largest documented block is `EE4h` bytes. The manual
//!     prohibits accessing the DMA controls by DMA.
//!     - The block completes at the initiating write. The working offsets
//!       wrap at 1 MiB and 4 KiB, leaving the programmed offsets and
//!       length intact. Zero length completes without transferring data.
//!       Single-source \[12]. No CPU waits are added (U-4844).
//!     - Use the register read masks and write effects of a CPU access.
//!       Unmapped registers and unfitted RAM supply zero and drop writes.
//!       Skip words addressing `412h` through `417h` in either direction
//!       even during zero fill, so a block cannot restart itself. Results
//!       outside documented ranges and the completion time need measurement
//!       (U-4846). Reference \[13] updates the programmed counters.
//! 16. **Slot monitor.** MSLC selects one of 32 slots. CA counts groups
//!     of 4096 samples from SA, independent of sample width (official
//!     \[1] p. 89). Capture after keys and loop handling, before the next
//!     phase advance. An inactive slot shows CA zero. Append the two
//!     stage bits and the upper five attenuation bits after attack hold
//!     and envelope bypass, before TL and amplitude modulation. A change
//!     of selection leaves the old reading until the next sample.
//!     Single-source \[12]. Reference \[13] reads live state (U-4846).
//! 17. **MIDI on a console without a connector.** No input ever arrives.
//!     The input FIFO stays empty and never raises interrupt 3. The output
//!     FIFO holds four bytes. Writing the low byte of MOBUF queues one byte
//!     and cancels interrupt 9 on both sides. When the FIFO becomes empty,
//!     both pending registers latch bit 9. Official \[1] pp. 90–92, 97–98.
//!     - Power on with both empty flags set, zero input data and no
//!       interrupt. Ignore writes to a full FIFO. The transmitter takes
//!       a byte at the start of its ten-bit frame, freeing a FIFO entry
//!       immediately. Acknowledging an empty request clears it until the
//!       next transition to empty. Single-source \[14].
//!     - Clock 32 bit periods per 45 samples, even at idle, starting at
//!       phase zero. This follows \[14] at 31,360 bit/s. The nominal
//!       31,250 bit/s in \[1] would give different polling times (U-4848).
//!       Reference \[15] sends packets to a host instead.
//! 18. **External input.** EXTS holds two 16-bit digital inputs. The
//!     low bytes of words 216h and 236h set EFSDL and EFPAN for separate
//!     paths to the output mixer (official \[1] pp. 80, 87–88, 107).
//!     These controls leave the DSP operands in rule 6 at full level.
//!     - On Saturn, latch one signed CD-DA pair per 44.1 kHz period,
//!       left in EX0 and right in EX1, or two zeros with no input.
//!       DSP step zero and the mixer see the same pair, even when the
//!       previous slot sends are still in MIXS. Single-source \[16].
//!       Reference \[17] loads the next pair after output. Both apply
//!       rule 14 to the combined sum (U-4849).
//!     - The manual calls EXTS inaccessible. As in \[16], expose the
//!       last pair for reads between samples and ignore writes (U-4849).
//! 19. **Reset.** The manual specifies no full register reset table and
//!     prohibits accesses for about 30 µs after reset release (official
//!     \[1] §1.2, pp. 4–5, 35). SMPC `SNDON` and `SNDOFF` and the 68EC000
//!     `RESET` instruction act only on the sound processor and leave the
//!     SCSP and sound RAM intact (official \[1] §1.2, \[19] pp. 25–26).
//!     `SYSRES` and the clock-change commands reset the SCSP and hold the
//!     sound processor in reset (official \[19] pp. 30–31).
//!     - Warm / SMPC chip reset ([`Scsp::reset`]) clears all registers,
//!       slot playback states (envelope to release at `3FFh`), LFO
//!       dividers, sound stack, DSP memories and pipeline latches, timers,
//!       DMA, MIDI, interrupts and `EXTS`, restores `noise = 1` and
//!       `time = 0`, and retains the 512 KiB sound RAM. Cold reset
//!       ([`Scsp::cold_reset`]) also clears sound RAM (board power-on
//!       replaces the zero fill with the ADR-0003 §9 seeded fill).
//!       Single-source \[20]; reference \[21] clears sound RAM on warm
//!       reset too (U-4871).
//!
//! ## Known unknowns
//!
//! - U-4840: envelope timing, key rate scaling and waveform fetch cutoff.
//! - U-4841: divider timing across reset and frequency writes, noise polarity.
//! - U-4842: FM rounding and the reverse-loop carry from slot 0 into slot 31.
//! - U-4843: DSP bus arbitration, RAM collisions and unused exponent codes.
//! - U-4844: waits on the sound processor bus during DMA.
//! - U-4845: mixer rounding, clipping order and the low bits of the DAC.
//! - U-4846: DMA completion, address limits and slot monitor timing.
//! - U-4848: MIDI bit clock and the edge that frees an output entry.
//! - U-4849: CD input latch phase, port visibility and overload.
//! - U-4871: SCSP reset register values, 30 µs window and sound RAM retention.
//!
//! ## References
//!
//! 1. Sega, *SCSP User's Manual*, document ST-077-R2-052594: register map,
//!    slot, DSP, timer and interrupt chapters.
//! 2. Tower of Power, `docs/research/saturn/README.md` §6.
//! 3. Mednafen, Saturn module, `src/ss/scsp.inc` and `src/ss/scsp.h`: read for
//!    behaviour that \[1] leaves open.
//! 4. Mednafen at `f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc`,
//!    `src/ss/scsp.inc:328–348,479–480,509–531,1666–1699` (mixer).
//! 5. Ymir at `e12c8689a1fb8d85d679315abc815a6add9fd310`,
//!    `libs/ymir-core/src/ymir/hw/scsp/scsp.cpp:990–1035,1071–1100` (mixer).
//! 6. Mednafen 1.32.1, `src/ss/scsp.inc:113–125,152,451–465,1072–1149,1615–1638`.
//! 7. Tower of Power, `docs/research/saturn/scsp.md` (R-08, Low-frequency
//!    oscillator). Ymir at the revision of \[5] uses a different live
//!    divider and noise sign in `libs/ymir-core/src/ymir/hw/scsp/scsp.cpp:1144–1185,1288–1336`
//!    and `libs/ymir-core/include/ymir/hw/scsp/scsp_slot.hpp:647–680`.
//! 8. Mednafen 1.32.1, `src/ss/scsp.inc:131–132,153,440–449,787–795,`
//!    `1556–1617,1628–1655,1677` (stack, displacement and interpolation).
//! 9. Tower of Power, `docs/research/saturn/scsp.md` (R-08, FM displacement).
//!    Ymir at the revision of \[5], `libs/ymir-core/src/ymir/hw/scsp/scsp.cpp:1204–1227,1240–1257,1279`.
//! 10. Mednafen 1.32.1, `src/ss/scsp.inc:40–44,176–180,538–544,800–943,`
//!     `1158–1406,1452–1455,1662–1670` (DSP ports, pipeline and sends).
//! 11. Tower of Power, `docs/research/saturn/scsp.md` (R-08, Effect DSP).
//!     Ymir at the revision of \[5], `libs/ymir-core/include/ymir/hw/scsp/`
//!     `scsp_dsp_instr.hpp:7–45`, `scsp_dsp.hpp:21–182`.
//! 12. Mednafen at the revision of \[4], `src/ss/scsp.inc:49,580–590,`
//!     `622–673,958–1003,1540–1562,1615–1634,1658–1659` (DMA and monitor).
//! 13. Ymir at the revision of \[5], `libs/ymir-core/src/ymir/hw/scsp/scsp.cpp:849–869`
//!     and `libs/ymir-core/include/ymir/hw/scsp/scsp.hpp:747–771,977–1064`.
//! 14. Mednafen at the revision of \[4], `src/ss/scsp.h:208–215` and
//!     `src/ss/scsp.inc:155,184–187,199–224,249–318,550–578,714–717,758–761,1419`.
//! 15. Ymir at the revision of \[5],
//!     `libs/ymir-core/include/ymir/hw/scsp/scsp.hpp:779–826` and
//!     `libs/ymir-core/src/ymir/hw/scsp/scsp.cpp:314–356`.
//! 16. Mednafen at the revision of \[4], `src/ss/cdb.cpp:2100–2120,2514–2525`,
//!     `src/ss/sound.cpp:257–263` and `src/ss/scsp.inc:938–943,1275,1452,1666–1699`.
//! 17. Ymir at the revision of \[5],
//!     `libs/ymir-core/src/ymir/hw/scsp/scsp.cpp:989–1058`.
//! 18. Tower of Power, `docs/research/saturn/scsp.md` (R-08, Envelope).
//!     Mednafen at the revision of \[4], `src/ss/scsp.inc:1006–1065,1415–1416,`
//!     `1464–1506,1549,1629–1644,1677`.
//! 19. Sega, *SMPC User's Manual*, document ST-169-R1-072694, pp. 25–26, 30–31.
//! 20. Mednafen at the revision of \[4], `src/ss/scsp.inc:107–194` and
//!     `src/ss/sound.cpp:208–222` (reset).
//! 21. Ymir at the revision of \[5],
//!     `libs/ymir-core/src/ymir/hw/scsp/scsp.cpp:64–140` and
//!     `libs/ymir-core/src/ymir/sys/saturn.cpp:932–936` (reset).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

use alloc::boxed::Box;

mod dma;
mod dsp;
mod lfo;
mod midi;
mod mix;
mod slot;
mod timer;

pub use dsp::Dsp;
pub use lfo::Lfo;
pub use mix::DacSample;
pub use slot::{LEVEL_MAX, SlotState, stage};

use top_state::{
    MemBlock, MemClass, MemId, StateError, Stateful, file, ordered_blocks, pod_struct,
};

/// Number of slots.
pub const SLOTS: usize = 32;
/// 16-bit registers per slot that exist (offsets 00h to 16h).
pub const SLOT_WORDS: usize = 12;
/// Bytes between two slots in the register map.
pub const SLOT_STRIDE: u32 = 0x20;
/// Sound RAM size in bytes.
pub const SOUND_RAM_BYTES: usize = 0x8_0000;
/// Chip clocks per output sample.
pub const CLOCKS_PER_SAMPLE: u32 = 512;
/// DSP steps per sample.
pub const DSP_STEPS: usize = 128;
/// 16-bit common registers, from offset `400h` to `42Eh`.
pub const COMMON_WORDS: usize = 24;

/// Register offsets from the SCSP register base.
pub mod reg {
    /// First common register.
    pub const COMMON: u32 = 0x400;
    pub const RING: u32 = 0x402;
    pub const MIDI_IN: u32 = 0x404;
    pub const MIDI_OUT: u32 = 0x406;
    pub const MONITOR: u32 = 0x408;
    pub const DMEAL: u32 = 0x412;
    pub const DMEAH: u32 = 0x414;
    pub const DGATE: u32 = 0x416;
    pub const TIMER_A: u32 = 0x418;
    pub const TIMER_B: u32 = 0x41A;
    pub const TIMER_C: u32 = 0x41C;
    pub const SCIEB: u32 = 0x41E;
    pub const SCIPD: u32 = 0x420;
    pub const SCIRE: u32 = 0x422;
    pub const SCILV0: u32 = 0x424;
    pub const SCILV1: u32 = 0x426;
    pub const SCILV2: u32 = 0x428;
    pub const MCIEB: u32 = 0x42A;
    pub const MCIPD: u32 = 0x42C;
    pub const MCIRE: u32 = 0x42E;
    /// The sound stack.
    pub const SOUS: u32 = 0x600;
    pub const COEF: u32 = 0x700;
    pub const MADRS: u32 = 0x780;
    pub const MPRO: u32 = 0x800;
    pub const TEMP: u32 = 0xC00;
    pub const MEMS: u32 = 0xE00;
    pub const MIXS: u32 = 0xE80;
    pub const EFREG: u32 = 0xEC0;
    pub const EXTS: u32 = 0xEE0;
    /// One past the last register.
    pub const END: u32 = 0xEE4;
}

/// Interrupt source bits of the pending, enable and reset registers.
/// Official \[1].
pub mod interrupt {
    pub const EXTERNAL0: u16 = 1 << 0;
    pub const EXTERNAL1: u16 = 1 << 1;
    pub const EXTERNAL2: u16 = 1 << 2;
    pub const MIDI_IN: u16 = 1 << 3;
    pub const DMA_END: u16 = 1 << 4;
    /// Set by software (the CPU-manual interrupt).
    pub const MANUAL: u16 = 1 << 5;
    pub const TIMER_A: u16 = 1 << 6;
    pub const TIMER_B: u16 = 1 << 7;
    pub const TIMER_C: u16 = 1 << 8;
    pub const MIDI_OUT: u16 = 1 << 9;
    /// Raised once per sample.
    pub const SAMPLE: u16 = 1 << 10;
    /// Every bit that exists.
    pub const ALL: u16 = 0x07FF;
}

/// Loop mode, slot word 00 bits 6..5. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Loop {
    Off,
    Forward,
    Reverse,
    Alternating,
}

/// Sound source, slot word 00 bits 8..7. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    /// Samples from sound RAM.
    SoundRam,
    /// The internal noise generator.
    Noise,
    /// Silence (all zero), useful for a pure FM operator.
    Zero,
    /// Code 3, which \[1] does not define.
    Undefined,
}

/// The registers of one slot, as written. Word `i` is the register at
/// offset `2 * i`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlotRegisters {
    pub words: [u16; SLOT_WORDS],
}

pod_struct!(SlotRegisters {
    1 => words: [u16; SLOT_WORDS],
});

impl SlotRegisters {
    /// The stored key-on request (KYONB).
    #[must_use]
    pub const fn key_on(&self) -> bool {
        self.words[0] & 0x0800 != 0
    }

    #[must_use]
    pub const fn source(&self) -> Source {
        match (self.words[0] >> 7) & 3 {
            0 => Source::SoundRam,
            1 => Source::Noise,
            2 => Source::Zero,
            _ => Source::Undefined,
        }
    }

    #[must_use]
    pub const fn loop_mode(&self) -> Loop {
        match (self.words[0] >> 5) & 3 {
            0 => Loop::Off,
            1 => Loop::Forward,
            2 => Loop::Reverse,
            _ => Loop::Alternating,
        }
    }

    /// Samples are 8 bits wide (otherwise 16).
    #[must_use]
    pub const fn pcm8(&self) -> bool {
        self.words[0] & 0x0010 != 0
    }

    /// Start address in sound RAM, 20 bits.
    #[must_use]
    pub fn start_address(&self) -> u32 {
        (u32::from(self.words[0] & 0xF) << 16) | u32::from(self.words[1])
    }

    /// Loop start and loop end, in samples from the start address.
    #[must_use]
    pub const fn loop_points(&self) -> (u16, u16) {
        (self.words[2], self.words[3])
    }

    /// Attack, first decay, second decay and release rates, 5 bits each.
    #[must_use]
    pub const fn rates(&self) -> (u16, u16, u16, u16) {
        (
            self.words[4] & 0x1F,
            (self.words[4] >> 6) & 0x1F,
            (self.words[4] >> 11) & 0x1F,
            self.words[5] & 0x1F,
        )
    }

    /// Decay level, 5 bits, and key rate scaling, 4 bits.
    #[must_use]
    pub const fn decay_level_and_scaling(&self) -> (u16, u16) {
        ((self.words[5] >> 5) & 0x1F, (self.words[5] >> 10) & 0xF)
    }

    /// Total level, 8 bits of attenuation.
    #[must_use]
    pub const fn total_level(&self) -> u16 {
        self.words[6] & 0xFF
    }

    /// Octave, a signed 4-bit value, and frequency number, 10 bits.
    /// Official \[1].
    #[must_use]
    pub const fn pitch(&self) -> (i8, u16) {
        let octave = ((self.words[8] >> 11) & 0xF).to_be_bytes()[1];
        // Sign-extend the 4-bit field.
        let signed = i8::from_be_bytes([if octave & 8 == 0 {
            octave
        } else {
            octave | 0xF0
        }]);
        (signed, self.words[8] & 0x3FF)
    }

    /// Direct send level (3 bits) and pan (5 bits), effect send level and pan.
    #[must_use]
    pub const fn sends(&self) -> (u16, u16, u16, u16) {
        (
            (self.words[11] >> 13) & 7,
            (self.words[11] >> 8) & 0x1F,
            (self.words[11] >> 5) & 7,
            self.words[11] & 0x1F,
        )
    }
}

/// Registers, DSP memories and the playback state of the slots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScspState {
    pub slots: [SlotRegisters; SLOTS],
    /// Common registers, word `i` at offset `400h + 2 * i`.
    /// The write-only MIDI output word holds its divider and bits left.
    pub common: [u16; COMMON_WORDS],
    pub coef: [u16; 64],
    pub madrs: [u16; 32],
    pub mpro: [[u16; 4]; DSP_STEPS],
    pub temp: [i32; 128],
    pub mems: [i32; 32],
    pub mixs: [i32; 16],
    pub efreg: [i16; 16],
    /// External left and right words latched for the last sample period.
    pub exts: [i16; 2],
    /// Timer counters A, B and C.
    pub timers: [u8; 3],
    /// A written count that waits for the next clock of its timer: bit 8 set
    /// and the count in bits 7..0, or 0.
    pub reload: [u16; 3],
    pub playback: [SlotState; SLOTS],
    /// Shift register of the noise source, 17 bits.
    pub noise: u32,
    /// Sample periods since power on; its low bits time the envelopes and the
    /// timers.
    pub time: u32,
    /// KYONEX was written since the last sample period.
    pub key_execute: bool,
    /// Oscillators keep running across key events.
    pub lfo: [Lfo; SLOTS],
    /// Two banks of SOUS words. The low bit of time selects the next bank.
    pub stack: [u16; 64],
    /// Delay requests and arithmetic latches between MPRO passes.
    pub dsp: Dsp,
}

// The v2 file ends at KYONEX, v3 at the oscillators and v4 at the sound
// stack. Keep the saved work memories even when migrating an idle DSP.
macro_rules! scsp_versions {
    ($($id:literal => $name:ident: $ty:ty,)+) => {
        #[derive(Clone, Copy)]
        struct ScspV2 {
            $($name: $ty,)+
        }

        pod_struct!(ScspV2 {
            $($id => $name: $ty,)+
        });

        #[derive(Clone, Copy)]
        struct ScspV3 {
            $($name: $ty,)+
            lfo: [Lfo; SLOTS],
        }

        pod_struct!(ScspV3 {
            $($id => $name: $ty,)+
            17 => lfo: [Lfo; SLOTS]; since(3),
        });

        #[derive(Clone, Copy)]
        struct ScspV4 {
            $($name: $ty,)+
            lfo: [Lfo; SLOTS],
            stack: [u16; 64],
        }

        pod_struct!(ScspV4 {
            $($id => $name: $ty,)+
            17 => lfo: [Lfo; SLOTS]; since(3),
            18 => stack: [u16; 64]; since(4),
        });

        pod_struct!(ScspState {
            $($id => $name: $ty,)+
            17 => lfo: [Lfo; SLOTS]; since(3),
            18 => stack: [u16; 64]; since(4),
            19 => dsp: Dsp; since(5),
        });

        fn migrate_v2(prior: file::Prior<'_>, out: &mut ScspV3) -> Result<(), file::Error> {
            let mut old = ScspV2 { $($name: out.$name,)+ };
            prior.decode(&file::Schema { tag: Scsp::CHUNK, version: 2, previous: None }, &mut old)?;
            // The old chip stored control words but never ran an oscillator.
            *out = ScspV3 { $($name: old.$name,)+ lfo: [Lfo::POWER_ON; SLOTS] };
            Ok(())
        }

        fn migrate_v3(prior: file::Prior<'_>, out: &mut ScspV4) -> Result<(), file::Error> {
            let mut old = ScspV3 { $($name: out.$name,)+ lfo: out.lfo };
            prior.decode(&file::Schema {
                tag: Scsp::CHUNK, version: 3, previous: Some(migrate_v2),
            }, &mut old)?;
            // No SOUS history was recorded. The last four slot outputs
            // are already available for the writes due next period.
            *out = ScspV4 { $($name: old.$name,)+ lfo: old.lfo, stack: [0; 64] };
            Ok(())
        }

        fn migrate_v4(prior: file::Prior<'_>, out: &mut ScspState) -> Result<(), file::Error> {
            let mut old = ScspV4 { $($name: out.$name,)+ lfo: out.lfo, stack: out.stack };
            prior.decode(&file::Schema {
                tag: Scsp::CHUNK, version: 4, previous: Some(migrate_v3),
            }, &mut old)?;
            // Earlier versions stored the program but never ran a DSP step.
            *out = ScspState {
                $($name: old.$name,)+ lfo: old.lfo, stack: old.stack, dsp: Dsp::POWER_ON,
            };
            Ok(())
        }
    };
}

scsp_versions! {
    1 => slots: [SlotRegisters; SLOTS],
    2 => common: [u16; COMMON_WORDS],
    3 => coef: [u16; 64],
    4 => madrs: [u16; 32],
    5 => mpro: [[u16; 4]; DSP_STEPS],
    6 => temp: [i32; 128],
    7 => mems: [i32; 32],
    8 => mixs: [i32; 16],
    9 => efreg: [i16; 16],
    10 => exts: [i16; 2],
    11 => timers: [u8; 3],
    12 => reload: [u16; 3],
    13 => playback: [SlotState; SLOTS],
    14 => noise: u32,
    15 => time: u32,
    16 => key_execute: bool,
}

impl ScspState {
    /// All registers and DSP memories zero. \[1] gives no reset values for
    /// most of them; the sound driver initialises the chip.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            slots: [SlotRegisters {
                words: [0; SLOT_WORDS],
            }; SLOTS],
            common: [0; COMMON_WORDS],
            coef: [0; 64],
            madrs: [0; 32],
            mpro: [[0; 4]; DSP_STEPS],
            temp: [0; 128],
            mems: [0; 32],
            mixs: [0; 16],
            efreg: [0; 16],
            exts: [0; 2],
            timers: [0; 3],
            reload: [0; 3],
            playback: [SlotState::SILENT; SLOTS],
            noise: 1,
            time: 0,
            key_execute: false,
            lfo: [Lfo::POWER_ON; SLOTS],
            stack: [0; 64],
            dsp: Dsp::POWER_ON,
        }
    }

    /// The common register at `offset` (`400h` to `42Eh`).
    #[must_use]
    pub const fn common_at(&self, offset: u32) -> u16 {
        self.common[((offset - reg::COMMON) as usize / 2) % COMMON_WORDS]
    }

    /// Master volume, 4 bits.
    #[must_use]
    pub const fn master_volume(&self) -> u16 {
        self.common[0] & 0xF
    }

    /// The interrupt level (0..=7) of sound processor source `bit` (0..=10),
    /// built from one bit of each SCILV register. Sources 7 and above share
    /// the bits of source 7. Official \[1].
    #[must_use]
    pub const fn sound_interrupt_level(&self, bit: u32) -> u16 {
        let shift = if bit > 7 { 7 } else { bit };
        let level0 = (self.common_at(reg::SCILV0) >> shift) & 1;
        let level1 = (self.common_at(reg::SCILV1) >> shift) & 1;
        let level2 = (self.common_at(reg::SCILV2) >> shift) & 1;
        level0 | (level1 << 1) | (level2 << 2)
    }
}

/// Where a register offset lands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    /// Slot number and word index.
    Slot(usize, usize),
    /// Index into the common registers.
    Common(usize),
    /// Index into the sound stack.
    Stack(usize),
    Coef(usize),
    Madrs(usize),
    /// Step and word within the step.
    Mpro(usize, usize),
    /// Entry and half (0 = low part, 1 = high part).
    Temp(usize, usize),
    Mems(usize, usize),
    Mixs(usize, usize),
    Efreg(usize),
    Exts(usize),
    /// No register (U-4801 for the bus value).
    None,
}

/// Slot word 0: apply the key requests of all slots.
const KYONEX: u16 = 0x1000;

/// Decode a register offset (0 to `EE3h`).
#[must_use]
pub const fn target(offset: u32) -> Target {
    let word = (offset / 2) as usize;
    match offset {
        0x000..=0x3FF => {
            let index = word % (SLOT_STRIDE as usize / 2);
            if index < SLOT_WORDS {
                Target::Slot(word / (SLOT_STRIDE as usize / 2), index)
            } else {
                Target::None
            }
        }
        0x400..=0x42F => Target::Common(word - 0x200),
        0x600..=0x67F => Target::Stack(word - 0x300),
        0x700..=0x77F => Target::Coef(word - 0x380),
        0x780..=0x7BF => Target::Madrs(word - 0x3C0),
        0x800..=0xBFF => Target::Mpro((word - 0x400) / 4, (word - 0x400) % 4),
        0xC00..=0xDFF => Target::Temp((word - 0x600) / 2, (word - 0x600) % 2),
        0xE00..=0xE7F => Target::Mems((word - 0x700) / 2, (word - 0x700) % 2),
        0xE80..=0xEBF => Target::Mixs((word - 0x740) / 2, (word - 0x740) % 2),
        0xEC0..=0xEDF => Target::Efreg(word - 0x760),
        0xEE0..=0xEE3 => Target::Exts(word - 0x770),
        _ => Target::None,
    }
}

/// Version 7 shares the v8 layout; v8 tightens validation of slot strobes,
/// COEF low bits, interrupt registers, timer reload flags, loop direction and
/// the nonzero noise shift register. Normalize inherited unmasked COEF low
/// bits that v5–v7 files could retain after migrating from v2–v4.
fn migrate_v7(prior: file::Prior<'_>, out: &mut ScspState) -> Result<(), file::Error> {
    prior.decode(
        &file::Schema {
            tag: Scsp::CHUNK,
            version: 7,
            previous: Some(midi::migrate_v6),
        },
        out,
    )?;
    for word in &mut out.coef {
        *word &= 0xFFF8;
    }
    Ok(())
}

/// Board identity of the fitted SCSP. Nothing varies between consoles that
/// this model knows of.
#[derive(Clone, Copy, Debug)]
pub struct Config;

/// The instance path in the machine (ADR-0056 §3).
pub const PATH: [u8; 4] = [6, 0, 0, 0];
const SOUND_RAM_ID: MemId = MemId { path: PATH, key: 1 };

/// The SCSP.
pub struct Scsp {
    config: Config,
    state: Box<ScspState>,
    sound_ram: MemBlock,
}

impl Scsp {
    /// File layout and migration for the Saturn composition.
    pub const SCHEMA: file::Schema<ScspState> = file::Schema {
        tag: Self::CHUNK,
        version: Self::VERSION,
        previous: Some(migrate_v7),
    };

    /// A chip with cleared sound RAM. The power-on contents are undefined on
    /// hardware; integration replaces the zero fill with the project's
    /// seeded fill.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            config,
            state: Box::new(ScspState::power_on()),
            sound_ram: MemBlock::new(SOUND_RAM_ID, MemClass::Volatile, SOUND_RAM_BYTES),
        }
    }

    /// Warm / SMPC chip reset (`SYSRES`, `CKCHG352`, `CKCHG320`): resets all
    /// registers, slot playback states, LFOs, sound stack, DSP memories and
    /// pipeline latches, timers, DMA, MIDI, interrupts and `EXTS`, while
    /// retaining the 512 KiB sound RAM unchanged (rule 19, U-4871).
    pub fn reset(&mut self) {
        *self.state = ScspState::power_on();
    }

    /// Hardware cold / power-on reset: resets all chip state like
    /// [`Scsp::reset`] and clears the 512 KiB sound RAM, stamping every page
    /// (rule 19, U-4871). Board power-on replaces the zero fill with the
    /// ADR-0003 §9 seeded fill.
    pub fn cold_reset(&mut self) {
        self.reset();
        let cleared = self.sound_ram.fill(0, SOUND_RAM_BYTES, 0);
        debug_assert!(cleared, "full sound RAM clear is in range");
    }

    #[must_use]
    pub fn state(&self) -> &ScspState {
        &self.state
    }

    #[must_use]
    pub fn sound_ram(&self) -> &[u8] {
        self.sound_ram.bytes()
    }

    /// Store `bytes` at byte address `address`, wrapped into sound RAM. The bus
    /// writes one, two or four bytes at an aligned address, which never cross
    /// the end; a longer range that would is refused and returns `false`.
    #[must_use = "a refused write is a core bug"]
    pub fn write_sound_ram(&mut self, address: u32, bytes: &[u8]) -> bool {
        self.sound_ram
            .write((address as usize) & (SOUND_RAM_BYTES - 1), bytes)
    }

    /// Run one period without external audio. Silence replaces both
    /// words, even if the previous period carried CD audio.
    pub fn run_sample(&mut self) -> DacSample {
        self.run_sample_with_input([0; 2])
    }

    /// Run [`CLOCKS_PER_SAMPLE`] clocks with one 44.1 kHz stereo pair
    /// from the CD block, in left, right order. The DSP consumes this
    /// pair alongside the preceding period's slot sends. The mixer uses
    /// the same pair and this period's effect returns.
    pub fn run_sample_with_input(&mut self, external: [i16; 2]) -> DacSample {
        self.state.exts = external;
        self.state.run_midi();
        self.state.run_timers();
        self.state.run_dsp(&mut self.sound_ram);
        self.run_slots();
        self.state.collect_sends();
        self.state.time = self.state.time.wrapping_add(1);
        self.state.mix()
    }

    /// Word write, see [`Scsp::write_lanes`].
    pub fn write(&mut self, offset: u32, value: u16) {
        self.write_lanes(offset, value, 0xFFFF);
    }

    /// Write the bits `lanes` of a register: `FFFFh` for a word, `FF00h` for
    /// the byte at the even address and `00FFh` for the one at the odd
    /// address. A write to DEXE completes the block before returning.
    pub fn write_lanes(&mut self, offset: u32, value: u16, lanes: u16) {
        self.write_register(offset, value, lanes);
        if offset & !1 == reg::DGATE && value & lanes & dma::EXECUTE != 0 {
            self.run_dma();
        }
    }

    fn write_register(&mut self, offset: u32, value: u16, lanes: u16) {
        let s = &mut *self.state;
        let merge = |old: u16| old & !lanes | value & lanes;
        match target(offset) {
            Target::Slot(slot, word) => {
                let new = merge(s.slots[slot].words[word]);
                s.slots[slot].words[word] = if word == 0 { new & !KYONEX } else { new };
                s.key_execute |= word == 0 && value & lanes & KYONEX != 0;
            }
            Target::Common(_) => s.write_common(offset & !1, value, lanes),
            Target::Stack(index) => s.stack[index] = merge(s.stack[index]),
            Target::Coef(index) => s.coef[index] = merge(s.coef[index]) & 0xFFF8,
            Target::Madrs(index) => s.madrs[index] = merge(s.madrs[index]),
            Target::Mpro(step, word) => s.mpro[step][word] = merge(s.mpro[step][word]),
            Target::Temp(i, half) => dsp::write_part(&mut s.temp[i], half, 8, value, lanes),
            Target::Mems(i, half) => dsp::write_part(&mut s.mems[i], half, 8, value, lanes),
            Target::Mixs(i, half) => dsp::write_part(&mut s.mixs[i], half, 4, value, lanes),
            Target::Efreg(index) => {
                let word = merge(u16::from_be_bytes(s.efreg[index].to_be_bytes()));
                s.efreg[index] = i16::from_be_bytes(word.to_be_bytes());
            }
            Target::Exts(_) | Target::None => {}
        }
    }

    /// Word read. Offsets with no register return `None` (U-4801).
    #[must_use]
    pub fn read(&self, offset: u32) -> Option<u16> {
        let s = &*self.state;
        match target(offset) {
            Target::Slot(slot, word) => Some(s.slots[slot].words[word]),
            Target::Common(_) => Some(s.read_common(offset & !1)),
            Target::Stack(index) => Some(s.stack[index]),
            Target::Coef(index) => Some(s.coef[index] & 0xFFF8),
            Target::Madrs(index) => Some(s.madrs[index]),
            Target::Mpro(step, word) => Some(s.mpro[step][word]),
            Target::Temp(i, half) => Some(dsp::read_part(s.temp[i], half, 8)),
            Target::Mems(i, half) => Some(dsp::read_part(s.mems[i], half, 8)),
            Target::Mixs(i, half) => Some(dsp::read_part(s.mixs[i], half, 4)),
            Target::Efreg(index) => Some(u16::from_be_bytes(s.efreg[index].to_be_bytes())),
            Target::Exts(index) => Some(u16::from_be_bytes(s.exts[index].to_be_bytes())),
            Target::None => None,
        }
    }
}

impl Stateful for Scsp {
    type Scalars = ScspState;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"SASP";
    const VERSION: u16 = 8;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = *self.state;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        *self.state = *source;
    }

    fn validate(scalars: &Self::Scalars, _: &Self::Config) -> Result<(), StateError> {
        let ok = scalars.slots.iter().all(|slot| slot.words[0] & KYONEX == 0)
            && scalars.playback.iter().all(SlotState::valid)
            && scalars.valid_timers_and_interrupts()
            && scalars.valid_dma()
            && scalars.valid_midi()
            && scalars.valid_dsp()
            && scalars.lfo.iter().copied().all(Lfo::valid)
            && scalars.noise != 0
            && scalars.noise >> 17 == 0;
        if ok {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    ordered_blocks!(sound_ram => SOUND_RAM_ID);
}

#[cfg(test)]
mod dma_tests;
#[cfg(test)]
mod dsp_tests;
#[cfg(test)]
mod fm_tests;
#[cfg(test)]
mod midi_tests;
#[cfg(test)]
mod mix_tests;
#[cfg(test)]
mod playback_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod tests;
