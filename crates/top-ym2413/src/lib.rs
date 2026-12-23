// SPDX-License-Identifier: MPL-2.0
//! YM2413 (OPLL) digital pin model — original YM2413 as used by the Mark III FM Sound Unit and the Japanese Master System. One call to clock advances four master clocks and returns the MO/RO latches at entry.
//!
//! # Used in
//!
//! Mark III FM Sound Unit and Japanese Master System. The SMS part is the original YM2413; VRC7/DS1001, YM2413B, YM2420, YM2423 and YMF281 are named only where their behaviour diverges (see Other OPLL parts). The Game Gear is outside this chip. Host ports, the PSG mix, IC wiring and the source of the 3.579545 MHz clock are owned by `crates/top-core/src/sms/audio.rs` and `crates/top-core/src/sms/mod.rs`; this chip model does not assign those ports. Analogue reconstruction after the MO and RO pins is board-level: this model stops at the time-multiplexed codes, stored as signed 16-bit values because a legal code is +256.
//!
//! # Overview
//!
//! The master clock is nominally 3.579545 MHz. The application manual also designs the AM, vibrato and ADSR tables at 3.6 MHz and allows 2 to 4 MHz. One operator is time-shared across 18 steps; one step is 4 master clocks; one sample is 72 master clocks, so the per-channel rate is master/72 (49,715.90 Hz at 3.579545 MHz, 50 kHz at 3.6 MHz) (official). Number melody channels 1-9 as the manual does; notes numbering 0-8 mean the same channels shifted by one. Operator steps 0-17 are the manual's slots 1-18.
//!
//! ```text
//! Steps | Operators
//! 0, 1, 2 | modulators of channels 1, 2, 3
//! 3, 4, 5 | carriers of channels 1, 2, 3
//! 6, 7, 8 | modulators of channels 4, 5, 6
//! 9, 10, 11 | carriers of channels 4, 5, 6
//! 12, 13, 14 | modulators of channels 7, 8, 9
//! 15, 16, 17 | carriers of channels 7, 8, 9
//! ```
//!
//! Rhythm, when $0E bit 5 is set, occupies the last six steps: bass drum is both operators of channel 7 (steps 12 and 15), high-hat is step 13, tom is step 14, snare is step 16, top cymbal is step 17. Melody is then limited to channels 1-6. Each operator has an envelope cell; the cell of phase slot P is (P+17) mod 18, so keying channel 1 moves cells 17 (modulator, phase slot 0) and 2 (carrier, phase slot 3). Detail by submodule: the bus edge/commit schedule in `crates/top-ym2413/src/bus.rs`; envelope/KSL/rate rules in `crates/top-ym2413/src/envelope.rs`; instrument and log-sin/exponent ROM provenance in `crates/top-ym2413/src/rom.rs`. Citations below use the claim IDs (C/D) in the References evidence table at the end of this header.
//!
//! # Register / port map
//!
//! ```text
//! Address | Operator | Bits
//! `$00` | modulator | D7 AM, D6 VIB, D5 EG type, D4 KSR, D3–D0 MUL
//! `$01` | carrier | same fields
//! `$02` | modulator | D7–D6 KSL, D5–D0 TL
//! `$03` | both | D7–D6 carrier KSL, D4 carrier half-wave, D3 modulator half-wave, D2–D0 feedback. D5 is unused
//! `$04` | modulator | D7–D4 attack, D3–D0 decay
//! `$05` | carrier | D7–D4 attack, D3–D0 decay
//! `$06` | modulator | D7–D4 sustain level, D3–D0 release
//! `$07` | carrier | D7–D4 sustain level, D3–D0 release
//! Address | Bits
//! `$0E` | D5 rhythm mode, D4 bass drum, D3 snare, D2 tom, D1 top cymbal, D0 high-hat. D7 and D6 are ignored. The stored value is the low 6 bits
//! `$0F` | Test. Software writes 0. The stored value is the low 4 bits. See Test register below
//! `$10`–`$18` | F-number bits 7–0 for channels 1–9
//! `$20`–`$28` | D5 sustain, D4 key, D3–D1 block, D0 F-number bit 8. D7 and D6 are ignored
//! `$30`–`$38` | D7–D4 instrument, D3–D0 volume, for melody. Volume 0 is loudest
//! Address | High nibble | Low nibble
//! `$36` | stored, and not a melody instrument select while rhythm is on | bass-drum volume
//! `$37` | high-hat volume | snare volume
//! `$38` | tom volume | top-cymbal volume
//! ```
//!
//! One user instrument ($00-$07) is shared by every channel that selects instrument 0. EG type 0 is percussive, 1 is sustained. There is no carrier total level in the user instrument; total level is 0.75 dB per step, 0 through 47.25 dB. Sustain-level weights are 24, 12, 6 and 3 dB on D7-D4. Instruments 1-15 select the ROM; instrument 0 selects the user patch. Key is level sensitive: writing key=1 again while latched key is already 1 does not restart the note. Official names: 0 original, 1 violin, 2 guitar, 3 piano, 4 flute, 5 clarinet, 6 oboe, 7 trumpet, 8 organ, 9 horn, 10 synthesizer, 11 harpsichord, 12 vibraphone, 13 synthesizer bass, 14 acoustic bass, 15 electric guitar. Rhythm names are bass drum, snare, tom, top cymbal and high-hat.
//!
//! # Behaviour and quirks
//!
//! #### Which channel is captured at each step
//!
//! At the end of step S the chip captures the registers of one channel. Those
//! parameters belong to phase slot `(S + 1) mod 18`, which is the operator that
//! reads its phase on the next step. The channel numbers below are 1-based. \[C3]
//!
//! | Step | Channel captured | Operator that receives it |
//! |---|---|---|
//! | 0 | 2 | channel 2 modulator |
//! | 1 | 3 | channel 3 modulator |
//! | 2 | 1 | channel 1 carrier |
//! | 3 | 2 | channel 2 carrier |
//! | 4 | 3 | channel 3 carrier |
//! | 5 | 4 | channel 4 modulator |
//! | 6 | 5 | channel 5 modulator |
//! | 7 | 6 | channel 6 modulator |
//! | 8 | 4 | channel 4 carrier |
//! | 9 | 5 | channel 5 carrier |
//! | 10 | 6 | channel 6 carrier |
//! | 11 | 7 | channel 7 modulator (bass-drum modulator in rhythm) |
//! | 12 | 8 | channel 8 modulator (high-hat in rhythm) |
//! | 13 | 9 | channel 9 modulator (tom in rhythm) |
//! | 14 | 7 | channel 7 carrier (bass-drum carrier in rhythm) |
//! | 15 | 8 | channel 8 carrier (snare in rhythm) |
//! | 16 | 9 | channel 9 carrier (top cymbal in rhythm) |
//! | 17 | 1 | channel 1 modulator |
//!
//! On step S the patch capture, the key sample and the F-number capture all
//! read the channel registers *before* this step's channel commit. A commit
//! that lands on step S is invisible to those reads. The new bytes are first
//! read on step S+1. They first change a phase increment on step S+2, and that
//! increment is stored into phase slot `(S + 2) mod 18`. [C3, C6]
//!
//! Mode registers commit earlier in the step. At the start of the step that
//! consumes a data edge, before the capture, the shared bus byte is written
//! into the register selected by the mode-address latch. That latch still holds
//! the address stored by the previous address edge. The capture on this same
//! step therefore sees a rhythm bit or a test bit written at the start of the
//! step. The address edge later in the step replaces the mode-address latch,
//! and the replacement is what the next step's mode commit will use. A
//! same-step address edge does not redirect the mode commit that already ran.
//! [C3, C6]
//!
//! #### Latch ages for operator P
//!
//! The rows below are indexed by the operator whose phase slot is P. They are
//! the ages that change a result. Anything not in this table is free to be
//! computed in any order. \[C4a]
//!
//! | Quantity | When it is taken | When it is used |
//! |---|---|---|
//! | F-number, block, multiplier, vibrato enable, feedback, sustain level, AM enable, both half-wave bits, attack, decay, release, EG type, KSR, KSL, total level | End of step `P − 1`, from the channel in the table above | The phase increment of slot P, the envelope of cell `(P + 17) mod 18`, and the linear sample of slot P |
//! | Phase increment | During step P, from those parameters | Added at the start of step `P + 1` |
//! | Phase word used as the sine index | Read from slot P's accumulator during step P, before this step's add | Log-sin address during step P |
//! | Next phase base | Chosen during step P. It is the phase just read, or zero when a restart is due | Added to the increment at the start of step `P + 1` and stored into slot P |
//! | KSL plus TL term that attenuates P | Computed at step `P − 1`, after that step's envelope output | Envelope output during step P. The term computed during step P attenuates the next operator |
//! | Envelope output of P | During step P: raw level of cell `(P + 17) mod 18`, plus the previous KSL+TL term, plus the latched AM nibble when this operator's AM bit is set, clamped at 127 | Added to the log-sin code during step `P + 1` |
//! | Raw level of cell `(P + 17) mod 18` | Key, floor and rate sampled at step `P − 1`. Rate strobes formed during step P. Level and state written during step `P + 1` | The next envelope output that reads that cell |
//! | Log-sin code | During step P | Exponent address during step `P + 1` |
//! | Exponent word | During step `P + 1` | Linear sample during step `P + 2` |
//! | Linear sample | During step `P + 2`, including sign, half-wave and raw silence | Melody or rhythm driver during step `P + 3` |
//! | MO and RO codes | Formed during step `P + 3` | Returned by the clock call that *enters* at step `P + 4` |
//!
//! Worked check for channel 1's carrier, phase slot 3. Its phase is read during
//! step 3. The linear sample is ready at the end of step 5. The pin driver runs
//! during step 6. The clock call that enters at step 7 returns that pair.
//! High-hat is phase slot 13: linear sample at step 15, rhythm pin returned by
//! the call that enters at step 17. [C4a, C14]
//!
//! The first clock call after the cold image returns the reset pin latches,
//! which are 0 and 0. The +1 pedestal appears only after a pin driver has run,
//! and that pair is returned by the following call. [C14, C16b]
//!
//! #### Latch ages for operator P
//!
//! The rows below are indexed by the operator whose phase slot is P. They are
//! the ages that change a result. Anything not in this table is free to be
//! computed in any order. \[C4a]
//!
//! | Quantity | When it is taken | When it is used |
//! |---|---|---|
//! | F-number, block, multiplier, vibrato enable, feedback, sustain level, AM enable, both half-wave bits, attack, decay, release, EG type, KSR, KSL, total level | End of step `P − 1`, from the channel in the table above | The phase increment of slot P, the envelope of cell `(P + 17) mod 18`, and the linear sample of slot P |
//! | Phase increment | During step P, from those parameters | Added at the start of step `P + 1` |
//! | Phase word used as the sine index | Read from slot P's accumulator during step P, before this step's add | Log-sin address during step P |
//! | Next phase base | Chosen during step P. It is the phase just read, or zero when a restart is due | Added to the increment at the start of step `P + 1` and stored into slot P |
//! | KSL plus TL term that attenuates P | Computed at step `P − 1`, after that step's envelope output | Envelope output during step P. The term computed during step P attenuates the next operator |
//! | Envelope output of P | During step P: raw level of cell `(P + 17) mod 18`, plus the previous KSL+TL term, plus the latched AM nibble when this operator's AM bit is set, clamped at 127 | Added to the log-sin code during step `P + 1` |
//! | Raw level of cell `(P + 17) mod 18` | Key, floor and rate sampled at step `P − 1`. Rate strobes formed during step P. Level and state written during step `P + 1` | The next envelope output that reads that cell |
//! | Log-sin code | During step P | Exponent address during step `P + 1` |
//! | Exponent word | During step `P + 1` | Linear sample during step `P + 2` |
//! | Linear sample | During step `P + 2`, including sign, half-wave and raw silence | Melody or rhythm driver during step `P + 3` |
//! | MO and RO codes | Formed during step `P + 3` | Returned by the clock call that *enters* at step `P + 4` |
//!
//! Worked check for channel 1's carrier, phase slot 3. Its phase is read during
//! step 3. The linear sample is ready at the end of step 5. The pin driver runs
//! during step 6. The clock call that enters at step 7 returns that pair.
//! High-hat is phase slot 13: linear sample at step 15, rhythm pin returned by
//! the call that enters at step 17. [C4a, C14]
//!
//! The first clock call after the cold image returns the reset pin latches,
//! which are 0 and 0. The +1 pedestal appears only after a pin driver has run,
//! and that pair is returned by the following call. [C14, C16b]
//!
//! #### Rhythm-enable delay
//!
//! `$0E` bit 5 is stored into the newest bit of an 8-bit delay at the start of
//! the step that commits the mode write. Every step first shifts the delay
//! toward the older bits. The shift keeps a 1 that is already in the newest
//! bit: that 1 is copied into the next-older bit and the newest bit stays 1.
//! A logical shift that cleared the newest bit would drop rhythm a step after
//! the write. A mode write then forces the newest bit to the new value of
//! `$0E` bit 5, after the shift. Writing 0 clears only the newest bit. The
//! older bits drain on later shifts. \[C4b]
//!
//! Consumers do not all read the same bit. Ages are taken after the shift and
//! after this step's mode write. \[C4b]
//!
//! | Consumer | Bit it reads |
//! |---|---|
//! | MO and RO gates | the bit one step older than the newest |
//! | Phase class of steps 13 and 14, so high-hat and tom leave the modulator restart path | one step older |
//! | Feedback gate on steps 13 and 14. The older bit set suppresses melodic feedback; the older bit clear leaves it on | one step older |
//! | Modulator-word gate on steps 16 and 17. The older bit set suppresses the modulator sample; the older bit clear leaves it on | one step older |
//! | Rhythm phase formulas, top-cymbal bit capture, half-wave and feedback-store class of steps 15 and 16, whether a stored replay may leave zero, and the record-walker restart on step 11 | the newest bit |
//!
//! Steady state, delay full of ones, is the pin map below. While the byte is
//! neither 0 nor full, the ages above are still the behaviour to implement.
//! What a YM2413 pin does in those steps is
//! [U-0480]. The schedule is
//! the choice until a capture is keyed to a step. \[C4b]
//!
//! #### Rhythm-record walker
//!
//! Six rhythm records are walked in this order: bass-drum modulator, high-hat,
//! tom, bass-drum carrier, snare, top cymbal. At the start of every step the
//! position advances by one. Past top cymbal it parks. The advance happens
//! before the mode write is considered. On step 11, and only then, if the
//! newest bit is set, the position is forced to the bass-drum modulator
//! *before* the record for that step is read. No other step restarts the walk. \[C4b]
//!
//! The record read on step S is the record of phase slot `(S + 1) mod 18`.
//! Step 11 therefore supplies the bass-drum modulator (phase slot 12), step 12
//! the high-hat, step 13 the tom, step 14 the bass-drum carrier, step 15 the
//! snare and step 16 the top cymbal. Step 17 has parked and does not substitute
//! a rhythm record. The drum-key OR uses this same position. A parked position
//! ORs nothing. [C4b, C8, C13]
//!
//! The two edges leave an in-flight walk:
//!
//! - Enabling on step 12 sets the newest bit and does not restart the walker,
//!   because step 11 has passed. The position stays parked for the rest of the
//!   frame, so step 13 does not select the high-hat record and does not OR the
//!   high-hat key. Step 13 still substitutes the high-hat phase, because the
//!   phase formula reads the newest bit rather than the record position.
//! - Disabling clears the newest bit and does not park the position. A walk
//!   that has already started keeps selecting records and `ORing` drum keys until
//!   the position parks. Phase formulas stop on the clear step, because they
//!   read the newest bit.
//!
//! Silicon confirmation of a mid-note switch stays
//! [U-0483]. Implement
//! the walk above. \[C4b]
//!
//! ### Phase generator
//!
//! The manual's frequency, at multiplier 1, is
//!
//! ```text
//! f = fnum × 2^(block − 1) × MUL × fsam / 2^18
//! ```
//!
//! The accumulator is 19 bits. The sine index is the top 10 bits,
//! `(phase >> 9) & 0x3FF`, except where a rhythm formula replaces it. One
//! waveform cycle is `2^19` accumulator counts. An increment that exceeds
//! `2^19` wraps. \[C9]
//!
//! One integer equation. Let `w = fnum << 1`. If this operator's vibrato bit
//! is set, adjust `w` by the position in the next section, using an arithmetic
//! shift. Then
//!
//! ```text
//! scaled = (w << block) >> 1
//! increment = (scaled × twice_mul) >> 1
//! ```
//!
//! Both shifts truncate toward zero on these non-negative values. `twice_mul`
//! for MUL codes 0 through 15 is
//!
//! ```text
//! 1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30
//! ```
//!
//! which is twice the architectural factor, so the final `>> 1` leaves the
//! manual's factor. MUL code 1 with vibrato off yields `fnum << block`.
//! Multiplying by the architectural factor and then shifting right by 1 is a
//! different operation: at MUL 1 it yields half the increment. \[C9]
//!
//! | MUL | Factor | MUL | Factor |
//! |---|---|---|---|
//! | 0 | 1/2 | 8 | 8 |
//! | 1 | 1 | 9 | 9 |
//! | 2 | 2 | 10 | 10 |
//! | 3 | 3 | 11 | 10 |
//! | 4 | 4 | 12 | 12 |
//! | 5 | 5 | 13 | 12 |
//! | 6 | 6 | 14 | 15 |
//! | 7 | 7 | 15 | 15 |
//!
//! Vibrato is gated per operator by that operator's VIB bit. The adjustment is
//! applied to `w` before the block shift. [C9, C10a]
//!
//! | Position | Change to `w` |
//! |---|---|
//! | 0, 4 | none |
//! | 1, 3 | add `w >> 8` |
//! | 2 | add `w >> 7` |
//! | 5, 7 | subtract `w >> 8` |
//! | 6 | subtract `w >> 7` |
//!
//! Block 0 with F-number 128, MUL 1 and vibrato on distinguishes this from a
//! formula that adds `(fnum >> 7)` after the block shift. The increments at
//! positions 0, 1 and 2 are 128, 128 and 129. Position 1's `+1` on the doubled
//! F-number is truncated by the block-0 `>> 1`. A late-rounding formula would
//! produce 129 there. Block 6, same F-number and multiplier, produces 8224 at
//! position 1 and 8256 at position 2. These figures are the natural vibrato
//! counter. Test bit 3 forces a step every sample and is not this cadence. \[C10a]
//!
//! #### Phase restart
//!
//! A restart stores zero as the *base*. The sine index of the same step still
//! reads the phase that is already in the accumulator. The increment is added
//! to the zero base at the start of the next step, so the following sample is
//! the first one at the new phase. Test bit 2 forces the zero base on every
//! step. [C9, C16b]
//!
//! Who restarts from which damp-complete flag:
//!
//! - A carrier-style operator restarts from its own flag. The flag is inserted
//!   at the end of step `P − 1` and is the newest bit when phase slot P chooses
//!   its base.
//! - A melody modulator restarts from its carrier's flag. That flag is inserted
//!   at the carrier's key-sample step and is visible, 15 shifts later, when the
//!   modulator chooses its base. The modulator and the carrier are three slots
//!   apart, and 15 is the shift count that geometry produces.
//! - High-hat (step 13) and tom (step 14) are carrier-style for this choice
//!   while the one-step-old rhythm-enable bit is set, so they restart from
//!   their own flag. Bass-drum modulator stays a modulator and restarts from
//!   the bass-drum carrier.
//!
//! The damp-complete flag itself is inserted at the end of the key-sample step
//! when the operator is in release, the key bit just sampled is 1, and the
//! floor bit just sampled is 1. The floor test is `(level >> 2) == 0x1F`, that
//! is level ≥ 124. \[C11b]
//!
//! #### Vibrato counter
//!
//! Once per sample, on step 17, a sample counter increments. Every 1024 samples
//! a 3-bit position advances, modulo 8. The period is 8192 samples.
//! `fsam / 8192` is 6.069 Hz at 3.579545 MHz and 6.10 Hz at 3.6 MHz. The manual
//! prints 6.4 Hz. There is no deep-vibrato bit. \[C10a]
//!
//! ### Amplitude modulation
//!
//! AM is added to the envelope level when the operator's AM bit is set, then
//! the sum is clamped at 127. The measured steady-state waveform uses fourteen
//! levels, 0 through 13, in steps of 0.375 dB. The derived depth is 13 × 0.375 = 4.875 dB. Andete estimated −4.96 dB from the plot and attributed the slight overestimate in magnitude to sampling the sine wave off its peak, consistent with about 4.8 dB. The manual's
//! 3.7 Hz matches `fsam / 13440` at the 3.6 MHz design point. \[C10b]
//!
//! The steady-state dwell, measured on a YM2413, is 15 × 64 = 960 samples at
//! level 0, 8 × 64 = 512 samples at each level 1 through 12 in each direction,
//! and 3 × 64 = 192 samples at level 13. The sum is 13440 samples. Level 0 is
//! the loud end of the triangle. \[C10b]
//!
//! <https://github.com/andete/ym2413/blob/master/results/20151128/am.txt>
//!
//! The die schedule that produces this waveform is a 9-bit word, not a 4-bit
//! counter that visits 0–15. The word rotates on every operator step, including
//! steps with no AM add and including the second half of the frame. The bit
//! that enters at bit 8 is the previous bit 0, plus an increment of 0 or 1,
//! plus the serial carry from the previous step, reduced to one bit. The carry
//! out of that sum is kept for the next step. A shift that drops the old low
//! bit and inserts a constant is a different machine. \[C10c]
//!
//! On steps 9 through 17 the serial carry is cleared before the rotate, so
//! those steps do not continue a carry out of step 8. Step 17's own carry out
//! is what step 0 of the next frame adds. \[C10c]
//!
//! Once per sample, on step 17, the same sample counter that clocks vibrato
//! sets an AM-step flag when its low 6 bits roll over, which is every 64
//! samples. The flag is consumed on steps 0–8 of the next frame. While it is
//! set, counting up adds 1 only on step 0, and counting down adds 1 on each of
//! steps 0–8. The increment is decided from the direction *before* step 0 is
//! allowed to flip it. Counting down, a word whose low 7 bits are 0 switches
//! to up. Counting up, the upper endpoint is `(word & 0x69) == 0x69`, which
//! switches to down. Both tests run on step 0 before the rotate. The 4-bit
//! level published to the envelope is bits 6–3, `(word >> 3) & 0xF`, latched
//! on step 0 *before* this frame's rotate. The latch therefore changes on the
//! sample after the word crosses a nibble boundary, and the steady-state wave
//! never publishes 14 or 15. \[C10c]
//!
//! Test bit 1, if set, runs after that rotate: it clears bit 8 and keeps bits
//! 7–0, and it clears the direction to up. It does not replace the rotate.
//! Test bit 3 forces the AM-step increment on steps 0–8 of every frame. [C10c, C16b]
//!
//! Cold start is word 0, direction up, carry 0, sample counter 0. Number frames
//! from 0. The first frame whose steps 0–8 add is frame 64. The eighth such
//! frame is frame 512. That eighth add takes the word from 7 to 8, and the
//! latch reads 1 at the start of frame 513. The first dwell at level 0 is
//! therefore 513 samples, frames 0 through 512 inclusive. It is not 449. The
//! 960-sample dwell appears after the word has returned to 0. The 513-sample
//! figure is the schedule's cold phase. andete's 960 is the measured steady
//! state. Reset leaves the word at 0, the direction up and the carry 0. \[C10c]
//!
//! ### Operator
//!
//! The sine address is 10 bits. The ROM stores a 256-entry quarter-wave of
//! quantized `−log2(|sin|)`, 12-bit codes. Bit 8 of the 10-bit address mirrors
//! the quarter: when it is set, the low 8 bits are exclusive-ored with `0xFF`
//! before the ROM lookup. Bit 9 is the sign, saved with this sample. Index 0 is
//! the zero crossing, code `0x859`. Index 255 is the peak, code `0x000`. andete
//! measured the 1024-step wave and the 256-entry shape on 2015-04-09. The
//! bytes below are the schedule's table. The shape is measured. Each exact
//! entry is `single-source`. Use the table. \[C17a]
//!
//! Log-sin quarter, 256 codes, index on the left:
//!
//! ```text
//! 00: 859 6C3 607 58B 52E 4E4 4A6 471
//! 08: 443 41A 3F5 3D3 3B5 398 37E 365
//! 10: 34E 339 324 311 2FF 2ED 2DC 2CD
//! 18: 2BD 2AF 2A0 293 286 279 26D 261
//! 20: 256 24B 240 236 22C 222 218 20F
//! 28: 206 1FD 1F5 1EC 1E4 1DC 1D4 1CD
//! 30: 1C5 1BE 1B7 1B0 1A9 1A2 19B 195
//! 38: 18F 188 182 17C 177 171 16B 166
//! 40: 160 15B 155 150 14B 146 141 13C
//! 48: 137 133 12E 129 125 121 11C 118
//! 50: 114 10F 10B 107 103 0FF 0FB 0F8
//! 58: 0F4 0F0 0EC 0E9 0E5 0E2 0DE 0DB
//! 60: 0D7 0D4 0D1 0CD 0CA 0C7 0C4 0C1
//! 68: 0BE 0BB 0B8 0B5 0B2 0AF 0AC 0A9
//! 70: 0A7 0A4 0A1 09F 09C 099 097 094
//! 78: 092 08F 08D 08A 088 086 083 081
//! 80: 07F 07D 07A 078 076 074 072 070
//! 88: 06E 06C 06A 068 066 064 062 060
//! 90: 05E 05C 05B 059 057 055 053 052
//! 98: 050 04E 04D 04B 04A 048 046 045
//! A0: 043 042 040 03F 03E 03C 03B 039
//! A8: 038 037 035 034 033 031 030 02F
//! B0: 02E 02D 02B 02A 029 028 027 026
//! B8: 025 024 023 022 021 020 01F 01E
//! C0: 01D 01C 01B 01A 019 018 017 017
//! C8: 016 015 014 014 013 012 011 011
//! D0: 010 00F 00F 00E 00D 00D 00C 00C
//! D8: 00B 00A 00A 009 009 008 008 007
//! E0: 007 007 006 006 005 005 005 004
//! E8: 004 004 003 003 003 002 002 002
//! F0: 002 001 001 001 001 001 001 001
//! F8: 000 000 000 000 000 000 000 000
//! ```
//!
//! Add `(envelope_output << 4)` to the log-sin code and saturate at 4095. The
//! low 8 bits of that sum index the exponent mantissa. The high bits are the
//! right-shift count applied to the mantissa. The exponent ROM runs from
//! `0x7FA` down to `0x400`. \[C17a]
//!
//! ```text
//! 00: 7FA 7F5 7EF 7EA 7E4 7DF 7DA 7D4
//! 08: 7CF 7C9 7C4 7BF 7B9 7B4 7AE 7A9
//! 10: 7A4 79F 799 794 78F 78A 784 77F
//! 18: 77A 775 770 76A 765 760 75B 756
//! 20: 751 74C 747 742 73D 738 733 72E
//! 28: 729 724 71F 71A 715 710 70B 706
//! 30: 702 6FD 6F8 6F3 6EE 6E9 6E5 6E0
//! 38: 6DB 6D6 6D2 6CD 6C8 6C4 6BF 6BA
//! 40: 6B5 6B1 6AC 6A8 6A3 69E 69A 695
//! 48: 691 68C 688 683 67F 67A 676 671
//! 50: 66D 668 664 65F 65B 657 652 64E
//! 58: 649 645 641 63C 638 634 630 62B
//! 60: 627 623 61E 61A 616 612 60E 609
//! 68: 605 601 5FD 5F9 5F5 5F0 5EC 5E8
//! 70: 5E4 5E0 5DC 5D8 5D4 5D0 5CC 5C8
//! 78: 5C4 5C0 5BC 5B8 5B4 5B0 5AC 5A8
//! 80: 5A4 5A0 59C 599 595 591 58D 589
//! 88: 585 581 57E 57A 576 572 56F 56B
//! 90: 567 563 560 55C 558 554 551 54D
//! 98: 549 546 542 53E 53B 537 534 530
//! A0: 52C 529 525 522 51E 51B 517 514
//! A8: 510 50C 509 506 502 4FF 4FB 4F8
//! B0: 4F4 4F1 4ED 4EA 4E7 4E3 4E0 4DC
//! B8: 4D9 4D6 4D2 4CF 4CC 4C8 4C5 4C2
//! C0: 4BE 4BB 4B8 4B5 4B1 4AE 4AB 4A8
//! C8: 4A4 4A1 49E 49B 498 494 491 48E
//! D0: 48B 488 485 482 47E 47B 478 475
//! D8: 472 46F 46C 469 466 463 460 45D
//! E0: 45A 457 454 451 44E 44B 448 445
//! E8: 442 43F 43C 439 436 433 430 42D
//! F0: 42A 428 425 422 41F 41C 419 416
//! F8: 414 411 40E 40B 408 406 403 400
//! ```
//!
//! The linear sample is that mantissa shifted right by the shift count. The
//! shift is arithmetic. The negative half then bitwise-complements the shifted
//! mantissa, unless this sample is raw-silent. Plus zero and minus zero are
//! distinct. The DAC pedestal turns them into different pin values. andete
//! remeasured both. \[C17b]
//!
//! #### Carrier and feedback
//!
//! On a carrier step the 10-bit sine address is the sum, modulo 1024, of the
//! carrier's own phase index and twice the modulator's previous linear sample.
//! The modulator word is the low 9 bits of that linear sample, which keeps a
//! signed 9-bit value, then shifted left by 1. Values that fit in signed 9-bit
//! (−256 through +255) therefore double. −1 has low 9 bits `0x1FF`, doubles to
//! `0x3FE`, and as a 10-bit signed offset is −2. −253 doubles to −506. The
//! modulator sample consumed here is the linear result formed one step before
//! the carrier's phase is read, so it is one phase update behind the carrier. \[C18]
//!
//! On a modulator step, if the feedback code is not 0, the same 10-bit sum also
//! receives the arithmetic average of that modulator's two previous linear
//! samples, shifted right by `7 − FB`. The average is `(h1 + h2) >> 1`, toward
//! −∞ on a negative sum. The feedback shift is the same kind of shift. Feedback
//! code 0 adds nothing. The stored samples are the full linear output, taken
//! before the `>> 3` that forms a pin code. Official indexes for codes 0
//! through 7 are 0, π/16, π/8, π/4, π/2, π, 2π, 4π. \[C18]
//!
//! Worked negative feedback. Both histories are −16. The sum is −32 and the
//! average is −16. At feedback 7 the extra shift is 0, so the phase addend is
//! −16, which modulo 1024 is 1008 (`0x3F0`). A negative addend contributes its
//! low 10 bits. \[C18]
//!
//! The rhythm base and this addend are gated by different bits of the
//! rhythm-enable delay. High-hat and tom take melodic feedback only while
//! the one-step-older bit is clear. Snare and top cymbal take the doubled
//! modulator word only while that same older bit is clear. When the older
//! bit is set, those addends are 0. The phase formula still selects only
//! the base: a commit step can apply a nonzero addend to a rhythm base,
//! because the newest bit and the older bit disagree. The worked cases are
//! in [Rhythm phase and noise](#rhythm-phase-and-noise). Bass drum is
//! ordinary two-operator feedback. [C15, C18]
//!
//! #### Silence, half-wave and clamping
//!
//! Half-wave (modulator bit on a modulator sample, carrier bit on a carrier
//! sample) forces bits 2 and 3 of the exponent shift. The operation is a
//! bitwise OR with 12. That shift zeroes an 11-bit mantissa. Adding 12 is a
//! different operation and is not what the chip does. The bit applied here is
//! the operator's own half-wave bit, captured with its parameters at step
//! `P − 1` and held through the three-step delay until the linear sample. Both
//! bits are captured from the record selected at that step. High-hat and tom are
//! forced onto the carrier-style path for this test, so they read the
//! carrier-class bit of their rhythm record. In the provisional records that
//! bit is 0. The bass-drum modulator reads its modulator-class bit, which the
//! provisional record sets. \[C17b]
//!
//! Three results an implementer must be able to produce: \[C17b]
//!
//! | Case | Linear sample | Active YM2413 pin |
//! |---|---|---|
//! | Half-wave set, sign set, raw level below 127 | mantissa forced to 0, then complemented: −1 | −1 |
//! | Raw level exactly 127, either half | complement suppressed: +0 | +1, from the pedestal |
//! | Raw level below 127, but raw + KSL + TL + AM clamps at 127, sign set | log-sin `0x859` plus `127 << 4` saturates at 4095, mantissa `0x400` shifted by 15 is 0, then complemented: −1 | −1 |
//!
//! Raw silence is the raw level equal to 127. It is tested on the level that
//! belongs to this sample, one pipeline step before the linear result, and it
//! both forces the shift and suppresses the complement. The clamp at 127 inside
//! the envelope output does not set raw silence, so a clamped operator keeps
//! its sign. Test bit 0 forces the post-clamp envelope output to 0 and is full
//! amplitude, separate from raw silence. Total level 63 does not by itself
//! reach raw silence; andete measured residual FM from a modulator at TL 63 on
//! 2015-03-11. \[C17b]
//!
//! The value stored for a melody carrier, and for a rhythm voice on its first
//! copy, is this linear sample shifted right by 3, arithmetic, toward −∞. A
//! melody modulator is stored for feedback and is not the melody-pin sample.
//! The maximum exponent mantissa is `0x7FA`. With shift 0 that is 2042, and
//! `2042 >> 3` is 255. The pedestal then makes an active pin of +256. [C14, C17b]
//!
//! ### Rhythm phase and noise
//!
//! Enabling `$0E` bit 5 replaces channels 7–9 with bass drum, high-hat, snare,
//! tom and top cymbal, on the slots in [Clock and operators](#clock-and-operators).
//! The manual says percussion is emitted twice per frame because it would
//! otherwise sit lower than melody. The second copy is a stored sample of the
//! first, not a second evaluation. It stays identical if parameters change
//! between the two slots. A 5-deep delay sits next to the DAC on the FHB013
//! photograph andete annotated. After the external low-pass the replay is about
//! +6 dB. [C13, C14]
//!
//! Phase formulas, from andete's YM2413 captures. The absolute phase origin
//! after a melodic phase reset is one of sixteen equivalent formulas and is
//! [U-0486]. The formula
//! below is the one the die schedule uses, which is andete's solution 1
//! inverted. \[C15]
//!
//! On step 13 the four high-hat bits are replaced from the 10-bit phase index
//! read on step 13, including while rhythm is off. The high-hat formula on
//! that same step reads those new bits. The top-cymbal bits it reads are the
//! ones still held from the last step 17 that captured them. On step 17, and
//! only while the newest rhythm-enable bit is set, the two top-cymbal bits are
//! replaced from the index read on step 17, and the top-cymbal formula reads
//! those new bits together with the high-hat bits held from step 13. If the
//! newest bit is clear, step 17 leaves the top-cymbal bits unchanged. Snare on
//! step 16 reads high-hat bit 8 held from step 13. The noise bit in the
//! formulas is the LFSR's low bit *before* this step's shift. \[C15]
//!
//! ```text
//! rm = (hh2 XOR hh7) OR (hh3 XOR tc5) OR (tc3 XOR tc5)
//! ```
//!
//! | Voice | Phase base |
//! |---|---|
//! | High-hat | `(rm << 9)` combined with `0xD0` if `(rm XOR noise)` is 1, otherwise `0x34` |
//! | Snare | `(hh8 << 9)` combined with `((hh8 XOR noise) << 8)`. The four results are `0x000`, `0x100`, `0x200`, `0x300`: +0, +max, −0, −max. `0x200` is the negative near-zero crossing. `0x300` is the negative peak |
//! | Top cymbal | `(rm << 9) \| 0x100`. Full-scale codes `0x100` and `0x300` |
//! | Tom | the ordinary sine of the channel 9 modulator |
//! | Bass drum | ordinary two-operator FM from the rhythm record |
//!
//! These formulas select the phase base. They do not replace the sine
//! address. The address is `(base + addend) mod 1024`. The addend is the
//! carrier or feedback term from [Carrier and feedback](#carrier-and-feedback),
//! gated by the one-step-older rhythm bit. The newest bit is what selects
//! the base, including on the step that consumes a mode write. [C4b, C15]
//!
//! Commit at step 16, delay previously 0. The newest bit becomes 1 and the
//! older bit stays 0. High-hat bit 8 is 0 and the noise bit is 1, so the
//! snare base is `0x100`. A modulator word of 1 contributes addend 2. The
//! sine address is 258. The same base with the older bit already set has
//! addend 0, and the address is `0x100`. [C4b, C15]
//!
//! Commit at step 13, delay previously 0. With every high-hat and top-cymbal
//! bit 0 and noise 0, the high-hat base is `0x34`. Feedback 7 with both
//! histories −16 contributes addend −16, because the older bit is still
//! clear. The address is `(0x34 − 16) mod 1024` = 36. With the older bit
//! set, that addend is 0 and the address stays `0x34`. [C4b, C18]
//!
//! Silicon confirmation of the mid-note switch, and of which phase origin
//! follows a melodic reset, stays
//! [U-0483] and
//! [U-0486]. Implement
//! the base-then-addend sum above. [C4b, C15]
//!
//! An earlier top-cymbal pair used a −3 dB offset (`0x80` / `0x280`). Captures
//! reach −255, so the full-scale pair is the one to implement. The pinned
//! oracle already uses the full-scale pair. It is not an override against that
//! oracle. \[C15]
//!
//! #### Noise
//!
//! The noise source is a 23-bit LFSR. It shifts once per operator step, every
//! 4 φM. The new bit is the low bit of `state XOR (state >> 14)`, forced to 1
//! when the state is 0 and when test bit 1 is set. The new bit enters at bit 22
//! and the register shifts toward bit 0. The polynomial is `x^23 + x^9 + 1`.
//! andete's first published polynomial was `x^23 + x^9 + x^8 + x + 1`. He
//! withdrew it on 2020-01-02 after a simultaneous high-hat and snare capture.
//! Those two operators read the low bit on steps 13 and 16, and the register
//! shifts at the end of steps 13, 14 and 15, so the sequences differ by 3.
//! The pinned oracle already uses this polynomial. \[C15]
//!
//! ### Output multiplexing
//!
//! The DAC is 9 bits wide at the pin. A stored code in this spec is signed
//! 16-bit, because +256 is legal. Typical full-scale oscillation is `(2/5) VCC`
//! peak to peak. Noise is −65 dB. MO and RO are each 1.6 V peak-to-peak typical
//! into 2.2 kΩ. Both pins are source followers and need an external integrator.
//! The digital spec ends at the codes. \[C14]
//!
//! Name a row by the operator that produced it (phase slot P). The clock call
//! that returns that row is the one that *enters* at step `(P + 4) mod 18`.
//! andete's melody columns 3, 4, 5 / 9, 10, 11 / 15, 16, 17 are this
//! producing-slot coordinate. His rhythm row is the sum of melody-on-MO and
//! drums-on-RO. It is not an RO-only map. \[C14]
//!
//! In steady state, with the rhythm-enable delay saturated, the two drivers are: \[C14]
//!
//! | Producing slot | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 14 | 15 | 16 | 17 |
//! |---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
//! | Melody MO | idle | idle | idle | ch 1 | ch 2 | ch 3 | idle | idle | idle | ch 4 | ch 5 | ch 6 | idle | idle | idle | ch 7 | ch 8 | ch 9 |
//! | Melody RO | idle | idle | idle | idle | idle | idle | idle | idle | idle | idle | idle | idle | idle | idle | idle | idle | idle | idle |
//! | Rhythm MO | idle | idle | idle | ch 1 | ch 2 | ch 3 | idle | idle | idle | ch 4 | ch 5 | ch 6 | idle | idle | idle | idle | idle | idle |
//! | Rhythm RO | HH2 | tom2 | BD2 | idle | idle | idle | SD2 | TC2 | idle | idle | idle | idle | idle | HH | tom | BD | SD | TC |
//!
//! `HH2` and the other second copies are stored replays. Melody channels 1–6
//! stay on MO in both modes. \[C14]
//!
//! Both pins are driven from one shared pre-pedestal code `s`. It is chosen
//! at the linear step `P+2` and latched for the driver at step `P+3`. The
//! driver gates read the rhythm bit one step older than the newest, on that
//! driver step, after that step's shift and mode write. The choice of `s`
//! does not use the driver step's bit. \[C14]
//!
//! At linear step `P+2`:
//!
//! - Every melodic carrier slot selects the fresh linear sample shifted right
//!   by 3, arithmetic. Those slots are P = 3, 4, 5, 9, 10, 11, 15, 16 and 17.
//! - P = 13 and P = 14 select that same fresh shifted result when the newest
//!   rhythm bit is set on this linear step. High-hat is 13 and tom is 14.
//!   When that bit is clear, these two slots select 0.
//! - P = 0, 1, 2, 6 or 7 selects the stored replay when the newest rhythm bit
//!   is set, and selects 0 when it is clear. The word read is the one written
//!   when that voice's first linear sample was formed, not a sample computed
//!   on the read step: high-hat at step 15, read at P = 0; tom at step 16,
//!   read at P = 1; bass drum at step 17, read at P = 2; snare at step 0,
//!   read at P = 6; top cymbal at step 1, read at P = 7. Those five writes
//!   happen whether or not rhythm is enabled. A clear newest bit forces the
//!   read to 0 and does not erase the word.
//! - Every other slot selects 0. A normal modulator's linear sample stays in
//!   the feedback and carrier paths. A negative modulator sample does not
//!   become `s`. \[C14]
//!
//! Let `sign = s >> 8`, arithmetic. If `s` is greater than or equal to 0,
//! increment `s` and increment `sign`. An active driver emits `s`. An idle
//! driver emits `sign`, which is the sign of this same `s`, not a private
//! code of the idle pin. A non-negative idle therefore sits at +1. A negative
//! idle emits the sign byte and does not add 1. When both gates are idle, both
//! pins emit that one sign. \[C14]
//!
//! Worked melody rows. Producing slot 0 is a modulator. Even if its linear
//! sample is negative, `s` is 0, both gates are idle, and both pins emit +1.
//! Producing slot 3 is channel 1's carrier. A negative carrier makes `s`
//! negative: MO is active and emits that negative code, RO is idle and emits
//! −1. \[C14]
//!
//! After reset, and before any driver has run, both latches are 0. The circuit
//! that sources the idle sign on a YM2413, and the pin map while the
//! rhythm-enable byte is only partly filled, stay
//! [U-0480]. Implement the
//! shared code above until a capture says otherwise. \[C14]
//!
//! YM2413B and YMF281B emit 0 on an idle driver and do not add 1. DS1001 uses
//! the +1 path, forces rhythm on, holds the rhythm pin at 0, and mutes MO
//! during modulator slots. The SMS part is the pedestal path. Header mode 0 in
//! a golden is this YM2413 path. Other mode values are not SMS goldens. [C14, D2]
//!
//! The die schedule's own list of rhythm-pin steps agrees with the table above
//! once each returned pair is referred to the operator that produced it, four
//! steps earlier. The steady-state map is specified. [C14, D2]
//!
//! ### Test register
//!
//! `$0F` is a register software should leave at 0. The stored value is the low
//! 4 bits. The 1986 datasheet pin table says `CS` = 0, `WE` = 1, `A0` = 0 drives
//! test data on D0 and D1. Serial format, timing, and a YM2413 silicon result
//! for that shift are open.
//! [U-0481]. \[C16a]
//!
//! Grauw's YM2413 / MSX-Music notes group the four bits as an envelope
//! override, LFO suppression, a phase restart, and a changed envelope clock.
//! The bit-level outcomes below are the die schedule. They are single-source
//! as a YM2413 capture. Bit 0 is full amplitude in that schedule. It is not a
//! second mute circuit. \[C16b]
//!
//! <https://github.com/openMSX/openMSX/issues/581#issuecomment-568574905>
//!
//! | Bit | Outcome |
//! |---|---|
//! | 0 | Force the post-clamp envelope output to 0. The operator that consumes it has no attenuation |
//! | 1 | On every operator step, after the AM rotate: force the LFSR input to 1, clear the vibrato position, clear the vibrato sample counter, clear AM direction (set it to up), and clear bit 8 of the AM word while keeping bits 7–0 |
//! | 2 | On every step, choose a zero phase base before the increment is added. The accumulator becomes the increment alone on the following step. The sine index of the restart step still reads the old phase |
//! | 3 | Replace envelope-timer bit 16 with D2 of the shared bus byte. Force a vibrato step every sample. Force an AM serial update on steps 0–8 of every sample |
//!
//! Bit 1 does not clear the low 8 bits of the AM word, and it does not run
//! instead of the rotate. The rotate finishes, then the mask keeps bits 7–0
//! and clears bit 8. \[C16b]
//!
//! ### Reset
//!
//! `IC` low clears the registers. The minimum low width is 80 master clocks.
//! What a real pulse does to phase, envelope, the LFO and the LFSR, and what
//! MO and RO do while `IC` is low, was not measured.
//! [U-0487]. [C5, C16c]
//!
//! The cold digital image below is the die schedule's reset. It is not a
//! measurement of the pin. A provisional `IC` low pulse of at least 80 φM is
//! defined to produce this same image. A shorter pulse is unknown. \[C16c]
//!
//! | Item | Cold value |
//! |---|---|
//! | Operator step about to run | 0 |
//! | All 18 phase accumulators, phase base, phase increment | 0 |
//! | All 18 raw levels | 127 |
//! | All 18 states | release |
//! | Envelope output latch | 127 |
//! | Raw-silence flag | 0. Do not infer it from the raw levels. The operator on step 0 runs before the first envelope update and still sees 0. That update then sets the flag from a level of 127 |
//! | Sign history | 0 |
//! | Captured patch image: F-number, block, multiplier, attack, decay, release, sustain bin, feedback, half-wave delays, KSR and KSL indexes, total level, AM, vibrato, EG type | 0 |
//! | KSL+TL term | 0 |
//! | Key, floor and damp-complete histories | 0 |
//! | Encoded rate, zero-rate inhibit, rate strobes, maximum-rate flag, sustain latch | 0. The inhibit is not set merely because the programmer fields are 0; the first rate sample sets it |
//! | Envelope timer, its carry, shift index, shift lock, shift-stop, sub-counter and captured sub-counter | 0 |
//! | AM word, AM direction, AM carry, AM-step flag, AM nibble | 0, and direction is up |
//! | Vibrato sample counter and position | 0 |
//! | Noise LFSR | 0. The first shift inserts 1 at bit 22, because a zero state forces the new bit |
//! | Both feedback histories of all 9 channels, the feedback sum, the modulator word | 0 |
//! | Log-sin code, exponent mantissa, exponent shift, linear sample | 0 |
//! | Five rhythm replay words, and the six rhythm phase bits | 0 |
//! | Rhythm mode, rhythm-enable delay | 0 |
//! | Rhythm-record position | parked past top cymbal |
//! | Test | 0 |
//! | User patch, channel F-numbers, blocks, keys, sustain bits, volumes, instruments | 0 |
//! | Address latch, data latch, bus byte, both strobe histories, both edge flags, FM arm, pending flag, mode-address latch | 0 |
//! | MO and RO latches | 0 and 0, until a pin driver runs |
//! | Pending driver input | 0. This is the shared pre-pedestal code the driver on the next step consumes. It is not either pin latch |
//!
//! The first clock return reads those pin latches and so returns 0, 0. The
//! pending driver input is 0. It is not either latch. The first linear samples
//! also read the cold pipeline: log-sin 0, exponent 0, envelope output 127,
//! raw-silence 0, sign 0, phase 0, feedback 0, modulator word 0, replays 0.
//! Those inputs are part of the image. Leaving them unspecified, or setting
//! raw-silence because the levels are 127, changes the first frame. \[C16c]
//!
//! DS1001 additionally forces rhythm bit 5 and the newest rhythm-enable bit. It
//! is not the SMS part. \[C16c]
//!
//! ### SMS integration
//!
//! The chip pins are `A0`, `CS`, `WE`, `D0`–`D7`, `IC`, `MO`, `RO`, `XIN` and
//! `XOUT`. Host ports, how MO and RO mix with the SN76489, how `IC` is wired,
//! and where φM comes from, are
//! system §6.2 in `crates/top-core/src/sms/audio.rs`.
//! That section owns `$F0`, `$F1` and `$F2`. This file does not assign those
//! ports. \[C19]
//!
//! ### Other OPLL parts
//!
//! The SMS oracle selects the original YM2413. The rows below describe other
//! profiles in the same pinned model. Each comparison is `single-source`.
//!
//! | Model profile | Difference relevant to selecting the SMS profile | Evidence in the pinned model |
//! |---|---|---|
//! | VRC7 / DS1001 | Selects its own melodic programs, forces rhythm on, and holds RO at zero. Active non-negative MO codes have the +1 pedestal. | [Patch tables](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L114-L162), [reset and selection](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L293-L319), [rhythm write](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L273-L287), [drivers](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L828-L842) |
//! | YM2413B | Shares the YM2413 patch table. Idle pins output zero and active codes have no +1 pedestal. | [Selection](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L302-L319), [drivers](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L861-L884) |
//! | YM2420 | Shares the YM2413 patch table. The `$10` group writes block and the upper five F-number bits. The `$20` group writes the low four. | [Selection](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L302-L319), [register decode](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L348-L367) |
//! | YM2423 | Selects its own melodic programs and shares the six YM2413 rhythm records by value. | [Patch tables](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L139-L212), [selection](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L302-L319) |
//! | YMF281 / YMF281B | Both select the YMF281 table. The B profile also drives idle pins to zero and omits the +1 pedestal. | [Patch tables](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L139-L212), [selection](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L302-L319), [drivers](https://github.com/nukeykt/Nuked-OPLL/blob/1269cf5a783b65583b50fa2464d08be75830aaa0/opll.c#L861-L884) |
//!
//! ### What was inspected and not found
//!
//! These items were looked for and are absent, or were not re-opened. They are
//! not silent defaults.
//!
//! - The application manual does not contain a numeric dump of the 15 ROM instruments.
//! - No published SMS-board logic-analyser capture of YM2413 write timing was found. Alias latency and one-clock-early loss on the SMS board stay in U-0482.
//! - The siliconpr0n OPL2 archive page returned HTTP 403 in the review of this spec and was not re-read here. It is not cited as a measurement.
//! - Nuke.YKT's pastebin note `H5s4WQQ8` was not fetched. It is not cited as a measurement.
//! - The serial format on D0 and D1 was not captured on a YM2413.
//! - Figure III-3 is a scan. The slot map in this spec is the manual's operator order plus andete's pin capture, checked against the die schedule after the four-step pipeline delay.
//! - A 2023 fix in the die-derived tree, for a channel 8/9 modulator leak, repaired an emulator defect. It is not a hardware quirk and it is not behaviour to reproduce.
//! - Analog pin levels while `IC` is low are not in the manual prose. The manual says `IC` clears registers and that the pulse is at least 80 master clocks.
//!
//! ## Divergences
//!
//! **D1 — Manual milliseconds and the 6.4 Hz vibrato.** Maxim's transcription
//! flags Table III-7. The F-number section's heading says addresses `$A0`–`$B8`
//! where the body is `$10`–`$28`. andete treats 6.4 Hz as 6.1 Hz with a glyph
//! error (`3.6e6 / 72 / 8192` = 6.10 Hz). The rate rules and the 8192-sample
//! vibrato are the behaviour.
//!
//! **D2 — Output coordinates.** andete's rhythm row mixes MO melody with RO
//! drums. Referred to the producing operator, four steps before the clock call
//! returns the pair, the die schedule's drivers match that row in steady state:
//! MO carries channels 1–6, and RO's active set is producing slots 0, 1, 2, 6,
//! 7 and 13–17, including five stored replays. Silicon confirmation is still missing for
//! the pin map during a mode transition, and the circuit that sources the idle
//! sign. [U-0480]
//!
//! **D3 — Instrument ROM provenance.** The C header credits a VRC7 decap, which
//! cannot be the source of this YM2413 melodic table. The FPGA header credits
//! a YM2413 decap by Travis Goodspeed and does not say how the C bytes were
//! obtained. emu2413 at `cfcf0386c8bc1eba283cd032c5e27e75ee10d94d` matches
//! violin, guitar, oboe, horn and vibraphone, and differs on the other ten:
//!
//! | Instrument | emu2413 | This spec |
//! |---|---|---|
//! | Piano | `13 01 99 00 F2 C4 21 23` | `13 01 99 00 F2 C4 11 23` |
//! | Flute | `11 61 0E 07 8D 64 70 27` | `31 61 0E 07 A8 64 70 27` |
//! | Clarinet | `32 21 1E 06 E1 76 01 28` | `32 21 1E 06 E0 76 00 28` |
//! | Trumpet | `21 61 1D 07 82 81 11 07` | `21 61 1D 07 82 81 10 07` |
//! | Organ | `33 21 2D 13 B0 70 00 07` | `23 21 2D 14 A2 72 00 07` |
//! | Synthesizer | `41 61 0B 18 85 F0 81 07` | `41 61 0B 18 85 F7 71 07` |
//! | Harpsichord | `33 01 83 11 EA EF 10 04` | `13 01 83 11 FA E4 10 04` |
//! | Synthesizer bass | `61 50 0C 05 D2 F5 40 42` | `61 50 0C 05 C2 F5 20 42` |
//! | Acoustic bass | `01 01 55 03 E9 90 03 02` | `01 01 55 03 C9 95 03 02` |
//! | Electric guitar | `41 41 89 03 F1 E4 C0 13` | `61 41 89 03 F1 E4 40 13` |
//!
//! Implement the bytes in this spec.
//! [U-0484]
//!
//! **D4 — Envelope quantum.** The manual prints 0.325 dB inside a 48 dB range.
//! `48 / 0.325` is not an integer step count. `128 × 0.375` = 48, and the
//! official 0.75 dB total-level step occupies two envelope units. andete's
//! notes use 0.375 dB. Implement 0.375 dB.
//!
//! **D5 — KSL labels.** Register values 1, 2 and 3 at block 7, F-number top
//! nibble F, measure 28, 56 and 112 envelope units. Value 1 is 1.5 dB/oct.
//! Table III-4 prints the two middle patterns the other way. Implement the
//! measured slopes. The measurement print of 98 at KSL 3, block 6, nibble F
//! is not that block-7 row. The schedule uses 96, and that cell is unknown.
//! [U-0488]
//!
//! **D6 — Snare sustain.** The die schedule after `a99cdd8146` has carrier
//! sustain level 4. andete's rhythm.md and emu2413 `cfcf038` print level 6.
//! His ±1 was against that older 6. Implement 4.
//! [U-0489]
//!
//! **D7 — Modulator key-off.** A sustained modulator freezes. andete measured
//! that, and the die schedule agrees. A percussive modulator, in the same
//! notes, keeps decaying at its pre-key-off release rate. The die schedule
//! freezes that modulator as well. Implement the freeze, and keep the
//! percussive case open.
//! [U-0485]
//!
//! **D8 — Fast writes.** The manual says only "uncertain". The die schedule is
//! the edge and pending-flag behaviour in [Bus interface](#bus-interface).
//! SMS-board timing and alias latency stay open.
//! [U-0482]
//!
//! ## Golden traces, save and resume
//!
//! A research-side operator other than the FM implementer produces the goldens.
//! In a temporary directory outside this repository, check out
//! [Nuked-OPLL at the pinned revision](https://github.com/nukeykt/Nuked-OPLL/tree/1269cf5a783b65583b50fa2464d08be75830aaa0)
//! and verify the full commit against the header below. Build its unmodified
//! `opll.c` with a separate C driver written by the producer. For example, with
//! the checkout in `ref/` and the driver in the temporary working directory,
//! compile with `cc -std=c99 -O2 -Iref driver.c ref/opll.c -o capture`.
//!
//! The driver uses the public reset, write and clock interface. Start each
//! script with a fresh YM2413 (type 0) reset and store row 0. For each of the
//! `E / 4` steps, apply that step's events as specified below, using write
//! port 0 for address and 1 for data. Clock exactly once and serialize the
//! first and second returned integers as MO and RO. Derive row labels from
//! the stimulus clock and reset history. The driver needs no internal states.
//! A second cold run of the same script must produce the same file digest.
//!
//! Hand the implementer the synthetic stimuli, manifest, observed traces via
//! the private corpus, and any documented exceptions. Keep the reference
//! checkout, driver and executable out of the implementation workspace and
//! delete the temporary build after capture. The contract below specializes
//! `TPOT v1` (`docs/specs/ORACLE-TRACE-FORMAT.md`) for OPLL. The pinned oracle already
//! includes the full-scale cymbal and corrected LFSR. [C14, C15, D2]
//!
//! #### Where the bytes live
//!
//! Little-endian, packed, no padding. Magic `TPOT`, version 1, chip id 3.
//! Reference clock 3579545. `clocks_per_row` is 4. One row is one operator
//! step. Model name `nuked-opll`, 16 bytes NUL-padded. Model commit is exactly
//! 40 hex digits, `1269cf5a783b65583b50fa2464d08be75830aaa0`. Header mode 0 is
//! the YM2413 pedestal and the YM2413 instrument column. Any other mode is not
//! an SMS golden.
//!
//! One trace file, one timeline. Master clock 0 is the cold image at the start
//! of the file. A later reset does not move that origin.
//!
//! The trace path is exactly
//!
//! ```text
//! $TOP_CORPUS_DIR/oracles/opll/<script-id>.ym2413.tpot
//! ```
//!
//! `<script-id>` is 1 to 31 characters from `a-z`, `0-9` and `-`, and it does
//! not start with `-`. The same id is the stimulus stem, the header's script
//! field, and the manifest's file name. No other relative path is a golden.
//!
//! The repository holds three text artifacts and no trace bytes:
//!
//! | Path | What it is |
//! |---|---|
//! | `corpus/oracles/scripts/opll/<script-id>.txt` | the stimulus |
//! | `corpus/oracles/opll.sha256` | one SHA-256 line per trace |
//! | `corpus/oracles/opll.exceptions.md` | comparison exceptions, text only |
//!
//! Every `.tpot` lives in the private corpus, including a file produced from a
//! synthetic script. The manifest is the hash of those bytes. Hash the file
//! with SHA-256 and write the digest in lowercase hex. A `sha256sum` line is
//! that digest, then two spaces, then the file name.
//!
//! A data line of `corpus/oracles/opll.sha256` is exactly
//!
//! ```text
//! <64 lowercase hex digits>  <script-id>.ym2413.tpot
//! ```
//!
//! Two spaces, then the file name only, with no directory. A line whose first
//! character is `#` is a comment. Any other line is rejected. There is no
//! `opll.sha256` until the first trace exists. Do not commit a placeholder
//! digest.
//!
//! A file is a 128-byte header, then `n_pin` pin rows, then `n_event` events.
//! `n_snap` is 0. There are no snapshot rows. A debug dump is a separate file
//! and has no restore requirement.
//!
//! | Offset | Type | Field |
//! |---:|---|---|
//! | 0 | 4 bytes | magic `TPOT` |
//! | 4 | u16 | version 1 |
//! | 6 | u16 | chip 3 |
//! | 8 | u32 | mode 0 for SMS YM2413 |
//! | 12 | u32 | reference clock 3579545 |
//! | 16 | u16 | clocks per row: 4 |
//! | 18 | u16 | 0 |
//! | 20 | u32 | `n_pin` |
//! | 24 | u32 | `n_snap`, must be 0 |
//! | 28 | u32 | `n_event` |
//! | 32 | 32 bytes | script id, NUL-padded |
//! | 64 | 16 bytes | `nuked-opll`, NUL-padded |
//! | 80 | 40 bytes | commit, 40 hex digits |
//! | 120 | u16 | `snap_every`, must be 0 |
//! | 122 | u16 | flags = 0. Every operator step is stored |
//! | 124 | u32 | 0 |
//!
//! Reject a file whose header disagrees with that table, whose flags
//! are nonzero, or whose row `i` does not carry clock `4 × i`.
//!
//! #### Stimulus
//!
//! The stimulus file is UTF-8, LF, one directive per line. A blank line, and a
//! line whose first non-space character is `#`, is ignored. The required
//! header, in this order, is:
//!
//! ```text
//! id <script-id>
//! chip ym2413
//! snap 0
//! ```
//!
//! Then zero or more event lines, then one `end <E>` line. `E` is a multiple
//! of 4, from 0 through 4294967292. `n_pin = E / 4 + 1`.
//!
//! An event line is `at <t> reset`, `at <t> address <byte>`, `at <t> data
//! <byte>`, or `at <t> note <text>`. `t` is an integer master clock,
//! `0 ≤ t < E`, counted from the cold start of this file. It is not counted
//! from a reset. `<byte>` is decimal 0–255 or `0x` followed by two hex digits.
//! `<text>` stays in the stimulus file.
//!
//! Operator step `k` occupies master clocks `[4k, 4k+4)`. An event at time `t`
//! is presented before step `floor(t / 4)` and is sampled once, at the end of
//! that step. Times 0, 1, 2 and 3 belong to step 0. Time 4 belongs to step 1.
//! A write one master clock early relative to a boundary at time 4 is time 3
//! and still belongs to step 0. Residues inside one step are one sample.
//!
//! At most one reset, one address and one data event fall in a given step. Two
//! notes in one step are allowed. Before the step runs, apply reset, then
//! address, then data, then notes. A data event in the same step replaces the
//! shared bus byte. An address-only step leaves the bus byte equal to the
//! address byte.
//!
//! `at <t> reset` installs the cold digital image from [Reset](#reset) before
//! step `floor(t / 4)` returns its pins. That step therefore returns 0, 0.
//! Later rows keep clock `4 × i`. The origin stays 0. `at <t> note` does not
//! change the chip.
//!
//! Each stored event is 8 bytes, in the file's chronological order. `n_event` counts resets,
//! address strobes, data strobes and notes.
//!
//! | Offset | Type | Field |
//! |---:|---|---|
//! | 0 | u32 | `t`, master clocks from the cold start of the file |
//! | 4 | u8 | kind: 1 address, 2 data, 3 reset, 4 note |
//! | 5 | u8 | bus byte for kinds 1 and 2; otherwise 0 |
//! | 6 | u8 | 0 |
//! | 7 | u8 | 0 |
//!
//! Reject a stored stream whose timestamps decrease, whose same-`t` kinds are
//! not in the order 3, 1, 2, 4, or which puts two addresses, two data strobes
//! or two resets in one step.
//!
//! That rejection is the serialization rule. File order is chronological, and
//! the kind order 3, 1, 2, 4 is only the tie-break for events that share a
//! timestamp. It is not the order a step applies those events.
//!
//! Application inside one step stays reset, then address, then data, then
//! notes, whatever the timestamps inside the step were. `at 0 data …` followed
//! by `at 1 address …` is a legal step-0 pair: the timestamps do not decrease,
//! and both times belong to step 0. The address is applied before the data.
//! Writing the address line first while giving the data the smaller timestamp
//! is rejected, because the timestamps decrease.
//!
//! An `IC` pulse shorter than 80 φM, and a D0/D1 capture, need a pin-capable
//! source. This golden does not represent them.
//!
//! #### Pin rows
//!
//! Row 0 is the cold image before any step. Its clock is 0, its slot byte is
//! `0xFF`, its producing-slot byte is `0xFF`, and both codes are 0.
//!
//! Row `i` for `i ≥ 1` is the pair returned by the call that entered absolute
//! step `k = i − 1`. Its clock is `4 × i`, counted from the cold start of the
//! file. A reset does not restart this clock.
//!
//! Let `c` be the number of returned calls since the most recent reset
//! installation. The call that returns that installation's latches has
//! `c = 0`. A file with no reset event treats the cold image as the
//! installation, so row 1 has `c = 0` and later rows have `c = k`. The slot
//! byte is `c mod 18`. The producing-slot byte is `0xFF` when `c = 0`, and
//! `(c − 4) mod 18` when `c ≥ 1`. The first return after every reset therefore
//! carries producing slot `0xFF`, including a reset in the middle of the file.
//!
//! `at 4 reset` is applied before step `floor(4 / 4) = 1` returns. That return
//! is row 2, clock 8. The reset installs chip slot 0, so this row's slot byte
//! is 0 and its producing slot is `0xFF`. The codes are the reset latches,
//! 0 and 0. The next row, clock 12, has `c = 1`, slot byte 1 and producing
//! slot 15. Encoding the reset row as absolute step 1 with producing slot 15
//! is the wrong coordinate.
//!
//! With no earlier reset, the call that enters at step 7 returns channel 1's
//! carrier. There `c = 7` and the producing slot is 3.
//!
//! | Offset | Type | Field |
//! |---:|---|---|
//! | 0 | u32 | master clocks from the cold start |
//! | 4 | i16 | MO code, signed. +256 is legal. The field is the pin code after the pedestal |
//! | 6 | i16 | RO code, same encoding |
//! | 8 | u8 | calls since the most recent reset, `c mod 18`, or `0xFF` on row 0 |
//! | 9 | u8 | producing operator. `(c − 4) mod 18` when `c ≥ 1`. `0xFF` on row 0 and on the first return after every reset |
//! | 10 | u8 | 0 |
//! | 11 | u8 | 0 |
//!
//! Twelve bytes. Do not pack the codes as signed 9-bit. The two flag bytes are
//! 0. A rhythm age or a pipeline value is not a pin-row field.
//!
//! #### Comparison
//!
//! Resolve each manifest name in the private OPLL directory and verify SHA-256
//! over the complete unmodified file before applying any exception. A missing
//! manifest or private trace means the golden comparison has not run. A digest
//! mismatch or malformed trace fails validation.
//!
//! Match the header ID to the script and filename. Check the header, row count
//! against `end`, and exact byte length (`128 + 12 × n_pin + 8 × n_event`).
//! Match the event count and every event field against the parsed script.
//! Validate every row's clock, slot, producing slot and reserved bytes against
//! [Pin rows](#pin-rows), including row 0 and the first return after each reset.
//!
//! Replay the script from cold and compare both signed pin codes at each
//! absolute row clock. Tolerance is zero clocks and zero code units. The
//! four-step offset labels the producing operator within a returned row.
//! Compare that row directly, without shifting either stream, mixing pins or
//! resampling. Report a mismatch with the trace digest, script ID, absolute
//! clock, producing slot, pin, expected code and observed code. Any unexcused
//! mismatch fails the comparison.
//!
//! #### Exceptions
//!
//! Absence of `corpus/oracles/opll.exceptions.md` means every pin of every
//! manifest file is compared with the trace. The file is created with the
//! first exception. Records are separated by a blank line. Each record is:
//!
//! ```text
//! sha256: <64 lowercase hex digits of that trace>
//! script: <script-id>
//! clock: <master clock of the pin row>
//! pin: MO
//! action: skip
//! evidence: <source and reason for this pin at this clock>
//! unknown: <U-id or none>
//! ```
//!
//! `pin` is `MO`, `RO` or `both`. `action` is `skip` or `replace`. A `skip`
//! record has no `value` line. A `replace` record has `value: <integer>` in
//! the signed 16-bit range, and that integer is what the checker compares
//! instead of the file. `unknown` is a U-id or `none`. A record that omits a
//! required line, adds a line, or names a clock the file does not contain, is
//! rejected.
//!
//! The default is to compare both pins with the file. The percussive-modulator
//! freeze is that default: the trace already freezes, and a checker compares
//! those rows. Do not add a `replace` that inserts the continuing decay from
//! andete's capture.
//! [U-0485].
//!
//! Compare rhythm-enable transition rows with the pinned trace, including
//! both pins while the delay is partly filled. Agreement tests the provisional
//! schedule at `single-source` confidence. Silicon confirmation remains
//! [U-0480].
//!
//! Use `replace` only for an adopted, evidence-backed code on the same pin
//! at the same aligned boundary. Use `skip` only for an explicitly justified
//! exclusion of that pin at that clock. Missing silicon evidence alone grants
//! no exclusion. Match every record to the manifest digest **and** script ID.
//! Reject stale records and overlapping pin selections at the same row.
//! For `replace` with `both`, each pin must equal the one replacement value.
//! Always validate row metadata and compare the other pin when only one is
//! excepted. Preserve the original trace and its digest for either action.
//!
//! The schedule's write of raw level 127 at the floor is the trace. A constant
//! scope reading at inferred level 124 is not, by itself, a `replace` value.
//! [U-0490].
//!
//! #### Save and resume
//!
//! The image is the state at the entry of an operator step, before that step
//! returns pins and before it consumes the bus edges already armed for it.
//! Each core chooses its own bytes. A test that compares those bytes with
//! another core, or with a 336-byte layout, is not this contract. `n_snap` in
//! a golden is 0, so the trace is not a saved image.
//!
//! One envelope timer, one AM word, one vibrato counter and one noise register
//! serve every operator. Raw level and envelope state are per operator. Saving
//! eighteen timers, or saving one phase word for the whole chip, is a different
//! machine.
//!
//! Resume is bit-exact only when the image contains every item below.
//!
//! Position:
//!
//! - The operator step about to run, 0–17.
//!
//! Programmer-visible registers:
//!
//! - For each of the nine channels: the 9-bit F-number, the 3-bit block, the key bit, the sustain bit, the 4-bit volume and the 4-bit instrument.
//! - The user-patch image of `$00`–`$07`.
//! - The low 6 bits of `$0E` and the low 4 bits of `$0F`.
//!
//! Per operator, eighteen of each:
//!
//! - The 19-bit phase accumulator.
//! - The raw level, 0–127, and the state: attack, decay, sustain or release.
//!
//! The phase add this step is about to perform, chosen on the previous step:
//!
//! - The phase base.
//! - The phase increment.
//!
//! The single envelope pipeline, which is not eighteen copies:
//!
//! - The encoded rate and the separate zero-rate inhibit.
//! - `rate_hi`, the high strobe, the low strobe and the maximum-rate flag.
//! - The latched sustain bin.
//! - The KSL+TL term the operator on this step will add.
//! - The envelope-output latch the operator on this step will read.
//! - The raw-silence flag that operator will read. Level 127 does not imply the flag.
//! - The key sample, floor sample and damp-complete sample the level update on this step will consume, and the key, floor and damp-complete samples the following update will consume.
//! - The damp-complete shift history a phase restart still reads, including a flag inserted at a carrier's key sample and still visible 15 steps later when the modulator chooses its base.
//!
//! The envelope timer:
//!
//! - The 18-bit timer word and its separate carry bit.
//! - The running shift index, the shift-stop flag, the latched shift index and the latched low 2 bits.
//! - The live sub-counter, and the copy left by the previous step's refresh. The rotate's increment reads the live counter. The step-0 lock reads that copy before this step refreshes it. The level update reads the copy after this step has refreshed it from the live counter. Step 17 increments the live counter after that refresh.
//!
//! The parameter image captured at the end of the previous step and consumed before this step captures again:
//!
//! - F-number, block, multiplier, vibrato enable, AM enable, feedback, EG type, KSR, KSL, total level, attack, decay, release and sustain level.
//! - The KSR index, the KSL F-number nibble and the KSL block.
//! - The half-wave bit this step's patch capture is holding, and the half-wave bits already traveling with the log-sin code and with the exponent word. The bit is held across the three-step delay until the linear sample.
//!
//! The operator pipeline, one sample in each stage:
//!
//! - The log-sin code the next exponent address will use.
//! - The exponent mantissa and the exponent shift.
//! - The sign bit traveling with the log-sin code, and the sign bit traveling with the exponent word.
//! - The linear sample formed for this pipeline stage. Feedback and the modulator word are taken from it. The pin driver reads the pending driver input, not this sample.
//! - For each of the nine channels, the two feedback samples, and the feedback sum the next modulator step will add.
//! - The modulator word, low 9 bits significant, that the next carrier step will double.
//!
//! Rhythm and pins:
//!
//! - The five replay words, in the order high-hat, tom, bass drum, snare, top cymbal. They hold the first copy even when rhythm is off. A clear newest rhythm bit forces a read of 0 and does not erase the word.
//! - The six rhythm phase bits as they stand at entry: high-hat bits 2, 3, 7 and 8, and top-cymbal bits 3 and 5. Step 13 replaces the high-hat bits. Step 17 replaces the top-cymbal bits only while the newest rhythm-enable bit is set.
//! - The MO latch and the RO latch this step will return. At entry they are the pair being returned. They are not the code the driver on this step consumes.
//! - The pending driver input: the shared pre-pedestal code selected on the preceding step. The driver on this step turns that code into the next pair. It may be a stored replay, a fresh shifted sample, or 0. It is not the full linear sample. A preceding step that selected a negative replay leaves that negative code here while the current linear sample can be a different value. Cold value 0. Saving the slot number, the rhythm-delay age and the current sample or replay words does not replace this field.
//!
//! LFO and noise, one of each:
//!
//! - The 9-bit AM word, the direction, the serial carry, the AM-step flag and the latched AM nibble. Step 0 replaces the nibble from the word before it rotates the word.
//! - The vibrato sample counter and the 3-bit vibrato position.
//! - The 23-bit LFSR, before this step's shift.
//!
//! Rhythm delay and the record walker, before this step's shift and advance:
//!
//! - The 8-bit rhythm-enable delay. This step shifts it, then a mode commit may replace the newest bit.
//! - The record position. This step advances it, and only step 11 can then force it back to the bass-drum modulator.
//!
//! The bus, which is also the write wait. There is no countdown register. The pending flag, the low nibble of the latched FM address, and the step about to run are the wait:
//!
//! - The shared bus byte, the latched FM address and the data latch.
//! - The address-strobe history and the data-strobe history, two bits each.
//! - The address-edge flag and the data-edge flag this step will consume. The step clears them. The histories are what the end of the step shifts.
//! - The FM-arm flag, the channel-pending flag and the mode-address latch. The mode commit at the start of the step writes the bus byte into the register that latch already names.
//!
//! A field that is not in this list is not required to resume. Slot numbers, notes and any rhythm annotation are debug observations. They are not restored.
//!
//! The cold image is this list filled with the [Reset](#reset) table. The first
//! clock return is 0, 0 from the pin latches. The pending driver input in that
//! image is 0. The first linear samples also read log-sin 0, exponent 0,
//! envelope output 127, raw-silence 0, sign 0, phase 0, feedback 0, modulator
//! word 0 and replays 0. Setting raw-silence because the levels are 127 changes
//! that frame.
//!
//! The continuation test saves at a step that still owes all three of these: a
//! carrier whose linear sample has not yet reached a pin, a replay word a later
//! slot has not yet emitted, and a pending channel data byte whose matching
//! step is still ahead. Restore that image into a fresh instance. Run at least
//! 36 further operator steps, two samples. MO and RO on every one of those
//! steps match a continuous run that was not saved. The window includes the
//! step that emits the carrier, the step that emits the replay, and the first
//! pin row that depends on the committed byte. Matching only the next pin row
//! does not pass: that row is the latch already in the image.
//!
//! #### Tests
//!
//! Each case names the confidence a passing run inherits. A row the die
//! schedule and a YM2413 capture have not both seen is tagged `single-source`.
//!
//! | Case | Inherits |
//! |---|---|
//! | Cold image. First returned pair is 0, 0. Raw-silence is 0 on that first operator step. The following driver step is the first +1 pedestal | `single-source` (C16c) |
//! | Carrier routing. A modulator sample of −1 contributes phase offset −2, one update behind | `hw-measured` (C18) |
//! | Block 0, F-number 128, MUL 1, vibrato positions 0, 1, 2 → increments 128, 128, 129 | `single-source` (C10a). The 8192-sample period is `hw-measured` |
//! | Half-wave on a negative peak → pin −1. Raw level 127 → +0 before the pedestal and +1 on both pins after it | `hw-measured` for +0, −0 and the half-wave residual (C17b). The OR-with-12 mechanism is `single-source` |
//! | Cold key-on at the floor, attack rate 15, release rate below 15. The encoded field is attack, and the update writes level 0 | `single-source` (C11b) |
//! | The same key-on with a non-maximum attack rate. The update leaves the floor value and the next state is attack | `single-source` (C11b) |
//! | Key-on below the floor uses rate 12 until the floor | `single-source` for the path. The rate-12 duration is `hw-measured` (C11a) |
//! | Decay whose level bin already equals the latched sustain bin, and whose floor bit is clear, adds 0, enters sustain, and keeps the old level | `single-source` (C11b) |
//! | Decay already at 124, sustain level written to 15, key held. The increment is 0, the next state is sustain, and the provisional floor write sets the level to 127 | `single-source` choice (U-0490) |
//! | A live sustain-level write that puts the new bin below the current bin stays in decay and keeps falling | `single-source` (C11b) |
//! | Key-off during attack adds 0 and the next state is release | `single-source` (C11b) |
//! | A sustained modulator freezes on key-off | `hw-measured` (C11d) |
//! | A percussive modulator freezes on key-off. The checker compares the trace. Those rows have no exception record | `single-source` choice (U-0485) |
//! | A non-attack update at the floor writes raw level 127 | `single-source` choice (U-0490). Constant output at inferred level 124 stays the measured observation and is not a replacement pin code |
//! | A rhythm-enable transition row with no compared capture | Compare both pins exactly with the trace. The transition schedule is `single-source` (U-0480) |
//! | Steady-state MO and RO against the producing-slot table | `hw-measured` where andete's columns and the schedule agree (C14) |
//! | Producing slot 0 with a negative modulator sample. Both pins are +1 | `single-source` for the shared code (C14) |
//! | Producing slot 3 with a negative carrier. MO is that negative code and idle RO is −1 | `single-source` for the shared code (C14). The idle-sign circuit remains U-0480 |
//! | Snare phase `0x200` is −0 and `0x300` is −max | `hw-measured` for the four levels (C15) |
//! | AM from cold. The latch stays 0 for 513 samples, frames 0 through 512, and reads 1 at the start of frame 513 | `single-source` for the cold phase (C10c). Steady-state dwell 960 / 512 / 192 is `hw-measured` (C10b) |
//! | Sub-counter wrap. On the 3→0 wrap, step 17's level update uses phase 3. Step 0 locks from the pre-refresh copy (phase 3), rotates with increment 0, and its level update uses phase 0. At rate-hi 12 with the high strobe 0, that step-0 increment is 0 | `single-source` (C11c) |
//! | Two data strobes on consecutive steps. The second history is `11` and is not an edge | `single-source` (C6) |
//! | The first data strobe on the matching step is missed. A later data edge, once pending is set, commits on the matching step | `single-source` (C6) |
//! | Same-step address and data, mode latch holding `$0E`, byte `$3C`. Rhythm receives `$3C`. The address decode then clears the mode latch and skips the channel commit | `single-source` (C6) |
//! | Address `$19` | Record the commit step. Do not assert it equals `$10`. Open (U-0482) |
//! | One F-number byte on channel 1, with no `$20` write | `hw-measured` for the existence of the skew (C3b). The exact step is `single-source` |
//! | Writes at exactly 12 and 84 clocks, and one clock early | The waits are `official`. The early-write result is `single-source` (U-0482) |
//! | Save while a carrier pin, an unread replay and a pending channel write are all still ahead. Restore into a fresh instance. The next 36 steps match the continuous run, including the carrier pin, the replay pin and the first pin that depends on the commit | Behaviour-list test. Matching only the next pin row does not pass |
//!
//! `IC` pulse shape and D0/D1 are not oracle rows.
//!
//! # Known unknowns
//!
//! - [U-0480] — YM2413 pin map during a rhythm transition, and the idle sign
//! - [U-0481] — YM2413 test readout, and confirmation of the test masks
//! - [U-0482] — YM2413 write timing on an SMS board
//! - [U-0483] — YM2413 rhythm sustain and mid-note mode changes
//! - [U-0484] — Which instrument ROM is in the SMS YM2413?
//! - [U-0485] — YM2413 percussive-modulator key-off
//! - [U-0486] — YM2413 high-hat and top-cymbal phase origin
//! - [U-0487] — YM2413 IC pulse versus the cold digital image
//! - [U-0488] — YM2413 manual KSL labels
//! - [U-0489] — YM2413 snare sustain level
//! - [U-0490] — YM2413 envelope floor write
//!
//! # References
//!
//! 1. Yamaha YM2413 Application Manual (official): clock, register map, waits and electrical limits.
//! 2. Yamaha YM2413 datasheet 1986-04, pin functions p.3 (official for the bus-inhibited pin-table sentence).
//! 3. nukeykt, Nuked-OPLL at 1269cf5a783b65583b50fa2464d08be75830aaa0 (single-source die schedule for the constants so marked; out-of-tree oracle, not a structure to copy): <https://github.com/nukeykt/Nuked-OPLL/tree/1269cf5a783b65583b50fa2464d08be75830aaa0>
//! 4. andete, YM2413 measurements (hw-measured where cited per claim): <https://github.com/andete/ym2413>
//! 5. Grauw, Limitations with MSX-Music (single-byte F-number skew, hw-measured on MSX-Music hardware).
//!
//! Evidence index. Confidence rule: hw-measured is only a cited YM2413 capture, a cited capture on a named package, or a die read that states the value; a constant whose only citation is the pinned schedule is single-source; official is Yamaha text. Where the hardware value is not known, the prose says unknown, a U-file holds the question, and the choice is the die-derived schedule.
//!
//! One rule. `hw-measured` is only a cited YM2413 capture, a cited capture on
//! a named package, or a die read that states the value. A constant whose only
//! citation is the pinned schedule is `single-source`, including when that
//! schedule is the implementation choice. `official` is Yamaha text. A row
//! that mixes them names each part. Agreement between the schedule and a file
//! is not a die read. Where the hardware value is not known, the prose says
//! unknown, a U-file holds the question, and the choice is the die-derived
//! schedule in `CLEAN-ROOM.md` (`docs/process/CLEAN-ROOM.md`).
//!
//! | ID | Claim | Citation | Confidence |
//! |---|---|---|---|
//! | C1 | φM nominal 3.579545 MHz, range 2–4 MHz, tables designed at 3.6 MHz, sample rate φM/72, 18 steps per sample, one step is 4 φM. 84 φM is 23.467 µs at 3.579545 MHz | YM2413 Application Manual §§II-5, IV-1, Table II-2, <https://www.smspower.org/maxim/Documents/YM2413ApplicationManual>. Step length: andete, [rhythm measurements](https://github.com/andete/ym2413/blob/master/results/rhythm/rhythm.md) | `official` for the clock and the waits; `hw-measured` for 4 φM per step |
//! | C2 | Operator order and rhythm assignment. Melody limited to six channels in rhythm mode. Recommended F-numbers | Application manual Tables II-3 and III-9 and the rhythm paragraph. <https://www.smspower.org/Development/YM2413> | `official` |
//! | C3 | Channel captured at each step, as the table in this spec, and the previous-slot phase add | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:214-216,449-450,463-470` | `single-source`. No YM2413 capture of the capture table was cited |
//! | C3b | One F-number byte, with the other byte left alone, produces one sample of a mixed pair. No claim that a full-frame hold, or channels 4–9, removes it | <https://www.msx.org/forum/development/msx-development/limitations-msx-music?page=4#comment-371860>. Grauw, "Limitations with MSX-Music", 2020 | `hw-measured` on MSX-Music hardware for the single-byte skew |
//! | C4a | Latch ages indexed by operator P: KSL+TL used one step after it is computed, phase base chosen before the add, linear sample two steps after the phase read, pins returned four steps after the phase read | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:463-599,888-1003,1062-1096` | `single-source` |
//! | C4b | Rhythm-enable ages. Pin gates, the phase class of steps 13 and 14, the feedback gate on those steps, and the modulator-word gate on steps 16 and 17 read the bit one step older than the newest. A clear older bit leaves that addend on. Rhythm phase, top-cymbal capture, the half-wave class of steps 15 and 16, replay enable, and the walker restart on step 11 read the newest bit. The sine address is the rhythm base plus that addend, modulo 1024. Enabling on step 12 does not restart the walker. The walker binds bass-drum modulator through top cymbal to phase slots 12–17 | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:394-418,1068-1076` | `single-source`. Silicon pin map while the delay is partial: U-0480 |
//! | C5 | Address and data modes, 12 and 84 φM waits, "uncertain" if skipped, `IC` clears registers, NICW = 80 φM, AC times, levels, pull-ups | Application manual §§II-4, II-5, Table II-2, §§VI–VII | `official` |
//! | C6 | Shared bus byte, edge is history `01` sampled once per step, first data edge misses the matching step, a later data edge can commit on the matching step, an address edge cancels a pending channel commit, a same-step address and data can still commit the previously selected mode register, a non-FM address does not arm a write, pending survives a successful commit, low nibbles 9–15 alias | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:233-243,328-391`. andete, ksl.txt, on undocumented addresses aliasing the same registers | `single-source` for the edge schedule. Alias existence is `hw-measured`. SMS-board timing: U-0482 |
//! | C7 | Register map, one shared user instrument, field layout, instrument names, ignored bits | Application manual §III-1. Ignored bits: `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:241-287,349-373` | `official` for the map; `single-source` for which undocumented bits the schedule drops |
//! | C8 | The fifteen packed programs and three combined rhythm images in this spec, including snare sustain 4. Provenance does not treat the VRC7 header as the source of the melodic bytes | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:16-18,139-162`. Snare change `a99cdd8146`. FPGA header: Nuked-SMS-FPGA `ym2413.v` lines 14–22 | `single-source` for the bytes and for snare 4. Not a die read. SMS package: U-0484. Snare nibble: U-0489 |
//! | C9 | 19-bit phase, sine index `phase >> 9`, the integer increment with `twice_mul`, MUL 1 equals `fnum << block` | Application manual Table III-1 and §III-1-6. `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:218-220,529-559` | `official` for the factors; `single-source` for the accumulator width and the shift points |
//! | C10a | Vibrato period 8192 samples, eight positions, per-operator gate, block-0 F-number 128 increments 128 / 128 / 129 at positions 0 / 1 / 2 | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:529-555,1014-1026`. andete 2015-12-01, <https://www.smspower.org/Development/YM2413> | `hw-measured` for the period. The block-0 increments are `single-source` |
//! | C10b | Steady-state AM visits 0–13 only. Dwell is 960 samples at 0, 512 at each intermediate level per direction, and 192 at 13. Derived depth 13 × 0.375 = 4.875 dB | andete, <https://github.com/andete/ym2413/blob/master/results/20151128/am.txt> lines 98–167. Application manual 3.7 Hz | `hw-measured` for waveform and steady-state dwell |
//! | C10c | 9-bit AM word rotates every step. Upper endpoint is `(word & 0x69) == 0x69`. Nibble is bits 6–3 latched on step 0 before the rotate. Cold start: first add on frame 64, eighth add on frame 512, first latched level 1 on frame 513, first dwell 513 samples. Reset word 0, direction up, carry 0 | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:1014-1058,1065-1067` | `single-source`. The 513-sample cold dwell is that schedule, not a scope count. Steady-state dwell is C10b |
//! | C11a | KSR, rate clamp to `0x3C` with the offset's low 2 bits, a field of 0 sets a zero-rate inhibit and leaves the encoded number equal to the offset, 0.375 dB step, volume `<< 2` = 3.0 dB, official sustain-bit rate 5 | Application manual §III-3 and Table III-2. andete's 0.375 dB notes. ymfm issue 78 for the 7-bit comparison. Inhibit: `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:601-825` | `official` for KSR, rate 5 and the 48 dB range; `hw-measured` for 0.375 dB; the separate zero-rate inhibit is `single-source` |
//! | C11b | Two-step gap from key/floor/rate sample to the level write. Release with key and floor selects the attack field. Decay at the sustain bin adds 0 and enters sustain. If that same update also sees the floor, the level becomes 127 rather than staying at the old value. Key-off during attack adds 0 and enters release. Maximum attack with damp-complete forces 0. A live sustain-level write below the current bin does not enter sustain. The schedule writes 127 when a non-attack update sees the floor | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:601-825`. andete, <https://github.com/andete/ym2413/blob/master/results/20151224/sl-ksr.txt>, envelope.txt and <https://github.com/andete/ym2413/blob/master/results/20160716/small-signals.txt> | `single-source` for the pipeline and the write of 127 (U-0490). Constant output at inferred level 124 is `hw-measured`. Rate-12 damp duration is `hw-measured` (andete 2015-12-31) |
//! | C11c | Timer rotate keeps the old low bit as the new top bit plus carry. The increment reads the live sub-counter. On a 3→0 wrap, step 17's level update uses phase 3, step 0's lock reads the pre-refresh copy (phase 3) and the rotate increment is 0, and step 0's level update uses phase 0 because the copy is refreshed from the live counter before the update. At rate-hi 12 with the high strobe 0, that step-0 increment is 0 rather than 1. Test bit 3 replaces bit 16 with D2 after the rotate and before the bit-16 test. Step 0 clears shift-stop after OR-ing it with the new bit 16, even when the lock does not fire. Strobe tables, attack complement, non-attack step table | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:601-755` | `single-source` as a whole-timer YM2413 capture |
//! | C11d | Release-rate priority, including modulator freeze and percussive-carrier rate 7. Sustained-modulator freeze matches a YM2413 capture. Percussive-modulator freeze does not | andete, <https://github.com/andete/ym2413/blob/master/results/20151231/envelope.txt>. `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:788-816` | `hw-measured` for the sustained freeze. Percussive freeze is `single-source` against that capture (U-0485) |
//! | C12 | KSL slope mapping. Register value 1 is 1.5 dB/oct (shift right by 2), value 2 is 3 dB/oct (shift right by 1), value 3 is 6 dB/oct (no shift). Block 7, nibble F, values 1/2/3 are 28/56/112. The 16-entry base table is the die schedule. KSL 3, block 6, nibble F is 96 in that schedule; the measurement print says 98 | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:229-231,562-578`. andete, <https://github.com/andete/ym2413/blob/master/results/20151216/ksl.txt> lines 343–381 and 416–425. Manual Tables III-4 and III-5 | `hw-measured` for the filled block-7 rows, including 28/56/112 at nibble F. The base table and the shifts are `single-source`. The 98-versus-96 cell is unknown (U-0488); the choice is 96. The manual's printed middle patterns are the documentation conflict (U-0488) |
//! | C13 | Rhythm volume nibbles, rhythm record selected over the channel instrument, key-bit OR | Application manual rhythm paragraph. andete, [rhythm measurements](https://github.com/andete/ym2413/blob/master/results/rhythm/rhythm.md). `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:412-418,761-778` | `official` for the nibble assignment and the "keys must stay 0" instruction; `single-source` for the OR. andete's measurement is unfinished (U-0483) |
//! | C14 | 9-bit DAC width, signed-16 storage, +256 legal, separate MO and RO drivers, steady-state map after the four-step delay, stored replay, pedestal of +1 on a non-negative code, idle driver emits the sign | Application manual §III-4 and §VI. andete, [rhythm measurements](https://github.com/andete/ym2413/blob/master/results/rhythm/rhythm.md). `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:828-886,955-1002` | `official` for 9-bit width and "output twice"; `hw-measured` for andete's positions and the two zeros; `single-source` for the shared code and the pedestal arithmetic. Transitions and idle-sign provenance: U-0480 |
//! | C15 | High-hat, snare and top-cymbal formulas, full-scale top cymbal, snare codes `0x200` = −0 and `0x300` = −max, 23-bit LFSR `x^23+x^9+1` every operator step, high-hat bits captured even in melody, top-cymbal bits gated by rhythm, noise sampled before the shift | andete, [rhythm measurements](https://github.com/andete/ym2413/blob/master/results/rhythm/rhythm.md), [2020 LFSR correction](https://github.com/andete/ym2413/blob/master/results/lfsr/lfsr.txt). `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:484-527,1005-1011` | `hw-measured` on a YM2413 for the waveforms, the four snare levels and the polynomial. Which held bits the formula reads, and the phase origin: `single-source`, U-0486 |
//! | C16a | Datasheet pin table: the bus-inhibited combination drives D0 and D1. Serial format is not specified here | [Yamaha YM2413 datasheet, pin functions, p. 3](https://bitsavers.trailing-edge.com/components/yamaha/YM2413_198604.pdf#page=3) | `official` for the pin-table sentence. Format: unknown (U-0481) |
//! | C16b | Test-bit outcomes: bit 0 full amplitude, bit 1 clears AM bit 8 and keeps bits 7–0, bit 2 zero phase base, bit 3 injects D2 | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:478-479,594-596,634-637,1005-1058`. Grauw, <https://github.com/openMSX/openMSX/issues/581#issuecomment-568574905> | `single-source` for the masks. Grauw corroborates the four categories |
//! | C16c | Cold digital image in the reset table. A provisional IC pulse of at least 80 φM produces that image | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:293-326`. Application manual NICW = 80 | `official` for the width and "clears registers"; `single-source` for the full image (U-0487) |
//! | C17a | Log-sin and exponent tables, quarter-wave mirror, sign bit | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:43-112,888-946`. andete 2015-04-09, <https://www.smspower.org/Development/YM2413> | `hw-measured` for the quarter-wave shape and the sign. Exact entries are `single-source`; the cited wave fixes the shape, not every code |
//! | C17b | Half-wave is OR with 12. Raw level 127 yields +0. A clamped sum of 127 keeps the sign. Worked values −1, +0 and −1 | `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:912-953`. andete 2015-03-11 (TL 63) and <https://github.com/andete/ym2413/blob/master/results/20160716/small-signals.txt> | `hw-measured` for +0, −0, the half-wave residual and TL 63. The OR-with-12 mechanism is `single-source` |
//! | C18 | Feedback is the two-sample average shifted by `7 − FB`. Carriers add twice the signed modulator sample, modulo 1024, one phase update behind. Code 0 adds nothing | Application manual Table III-6. andete, <https://github.com/andete/ym2413/blob/master/results/20151203/mod-car.txt> and <https://github.com/andete/ym2413/blob/master/results/20151212/fb.txt>. `ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:912-953` | `official` for the index list; `hw-measured` for the shift, the doubling and the one-update delay |
//! | C19 | Host ports, mix, IC wiring and the clock source are system §6.2 in `crates/top-core/src/sms/audio.rs`. This file does not assign them | <https://www.smspower.org/Development/YM2413> names the unit's ports. prior discussion holds the decode | `consensus` that the ports exist; the decode is out of scope |
//!
//! [U-0480]: archived source
//! [U-0481]: archived source
//! [U-0482]: archived source
//! [U-0483]: archived source
//! [U-0484]: archived source
//! [U-0485]: archived source
//! [U-0486]: archived source
//! [U-0487]: archived source
//! [U-0488]: archived source
//! [U-0489]: archived source
//! [U-0490]: archived source
#![no_std]
#![forbid(unsafe_code)]
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

mod bus;
mod envelope;
mod rom;
mod vrc7;

use bus::Bus;
use envelope::Envelope;
use rom::{EXPONENT, INSTRUMENTS, LOG_SINE, VRC7_INSTRUMENTS};
use top_state::pod_struct;
pub use vrc7::Vrc7Opll;

/// Number of operator steps in a native YM2413 sample.
pub const STEPS: u8 = 18;

/// Four master clocks are consumed per operator step.
pub const CLOCKS_PER_STEP: u8 = 4;

const PHASE_MASK: u32 = (1 << 19) - 1;
const CHANNEL: [usize; STEPS as usize] = [0, 1, 2, 0, 1, 2, 3, 4, 5, 3, 4, 5, 6, 7, 8, 6, 7, 8];

const fn carrier(slot: u8) -> bool {
    (slot / 3) & 1 != 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Channel {
    low: u8,
    control: u8,
    instrument_volume: u8,
}

pod_struct!(Channel { 1 => low: u8, 2 => control: u8, 3 => instrument_volume: u8 });

impl Channel {
    /// `IC` clears the register file ([Reset](crate#reset), C5): key off,
    /// F-number 0, instrument 0 (the user patch), volume attenuation 0.
    const COLD: Self = Self {
        low: 0,
        control: 0,
        instrument_volume: 0,
    };
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Voice {
    Modulator,
    Carrier,
    PercussionModulator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Patch {
    fnum: u16,
    block: u8,
    flags: u8,
    wave_feedback: u8,
    total_level: u8,
    ksl: u8,
    attack_decay: u8,
    sustain_release: u8,
}

pod_struct!(Patch {
    1 => fnum: u16, 2 => block: u8, 3 => flags: u8, 4 => wave_feedback: u8,
    5 => total_level: u8, 6 => ksl: u8, 7 => attack_decay: u8, 8 => sustain_release: u8,
});

impl Patch {
    /// No operator has been captured yet; every field reads 0 (C16c).
    const COLD: Self = Self {
        fnum: 0,
        block: 0,
        flags: 0,
        wave_feedback: 0,
        total_level: 0,
        ksl: 0,
        attack_decay: 0,
        sustain_release: 0,
    };

    fn capture(channel: Channel, bytes: [u8; 8], voice: Voice) -> Self {
        let carrier = voice == Voice::Carrier;
        let half = usize::from(carrier);
        let instrument = channel.instrument_volume >> 4;
        let volume = channel.instrument_volume & 15;
        Self {
            fnum: u16::from(channel.low) | (u16::from(channel.control & 1) << 8),
            block: (channel.control >> 1) & 7,
            flags: bytes[half],
            wave_feedback: bytes[3],
            total_level: if carrier {
                volume << 2
            } else if voice == Voice::PercussionModulator {
                instrument << 2
            } else {
                bytes[2] & 63
            },
            ksl: bytes[2 + half] >> 6,
            attack_decay: bytes[4 + half],
            sustain_release: bytes[6 + half],
        }
    }

    fn increment(self, position: u8) -> u32 {
        const TWICE_MUL: [u32; 16] = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];
        let mut w = u32::from(self.fnum) << 1;
        if self.flags & 0x40 != 0 {
            w = match position {
                1 | 3 => w + (w >> 8),
                2 => w + (w >> 7),
                5 | 7 => w - (w >> 8),
                6 => w - (w >> 7),
                _ => w,
            };
        }
        let scaled = (w << self.block) >> 1;
        (scaled * TWICE_MUL[usize::from(self.flags & 15)]) >> 1
    }

    const fn sustained(self) -> bool {
        self.flags & 0x20 != 0
    }

    fn valid(self) -> bool {
        self.fnum <= 511 && self.block <= 7 && self.total_level <= 63 && self.ksl <= 3
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lfo {
    am_word: u16,
    am_down: bool,
    am_carry: u8,
    am_step: bool,
    am_level: u8,
    sample: u16,
    vibrato: u8,
    noise: u32,
}

pod_struct!(Lfo {
    1 => am_word: u16, 2 => am_down: bool, 3 => am_carry: u8, 4 => am_step: bool,
    5 => am_level: u8, 6 => sample: u16, 7 => vibrato: u8, 8 => noise: u32,
});

impl Lfo {
    /// The die schedule's reset (C10c, C16c). What a real `IC` pulse leaves
    /// here is U-0487.
    const COLD: Self = Self {
        am_word: 0,
        // Counting up.
        am_down: false,
        am_carry: 0,
        am_step: false,
        am_level: 0,
        sample: 0,
        vibrato: 0,
        // The first shift inserts a 1, so the register cannot stick at 0.
        noise: 0,
    };

    fn clock(&mut self, step: u8, test: u8) {
        let fast = test & 8 != 0;
        let reset = test & 2 != 0;
        let increment = (self.am_step || fast) && step <= 8 && (self.am_down || step == 0);
        if step == 0 {
            self.am_level = (self.am_word >> 3) as u8 & 15;
            if self.am_down {
                self.am_down = self.am_word & 0x7f != 0;
            } else {
                self.am_down = self.am_word & 0x69 == 0x69;
            }
        }
        if step >= 9 {
            self.am_carry = 0;
        }
        let sum = (self.am_word as u8 & 1) + u8::from(increment) + self.am_carry;
        self.am_word = (self.am_word >> 1) | (u16::from(sum & 1) << 8);
        self.am_carry = sum >> 1;
        if step == STEPS - 1 {
            self.sample = (self.sample + 1) & 1023;
            self.am_step = self.sample % 64 == 0;
            if fast || self.sample == 0 {
                self.vibrato = (self.vibrato + 1) & 7;
            }
        }
        let noise_in = if reset || self.noise == 0 {
            1
        } else {
            (self.noise ^ (self.noise >> 14)) & 1
        };
        self.noise = (self.noise >> 1) | (noise_in << 22);
        if reset {
            self.am_down = false;
            self.am_word &= 255;
            self.sample = 0;
            self.vibrato = 0;
        }
    }

    fn valid(self) -> bool {
        self.am_word <= 511
            && self.am_carry <= 1
            && self.am_level <= 15
            && self.sample <= 1023
            && self.vibrato <= 7
            && self.noise < 1 << 23
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LogSample {
    code: u16,
    negative: bool,
    wave_bits: u8,
}

pod_struct!(LogSample { 1 => code: u16, 2 => negative: bool, 3 => wave_bits: u8 });

impl Default for LogSample {
    fn default() -> Self {
        Self::EMPTY
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Exponent {
    mantissa: i16,
    shift: u8,
    negative: bool,
    wave_bits: u8,
    silent: bool,
}

pod_struct!(Exponent {
    1 => mantissa: i16, 2 => shift: u8, 3 => negative: bool, 4 => wave_bits: u8, 5 => silent: bool,
});

impl LogSample {
    /// The absent sample a savestate decodes into. The chip itself starts with
    /// no sample at all.
    const EMPTY: Self = Self {
        code: 0,
        negative: false,
        wave_bits: 0,
    };

    fn new(index: u16, wave_bits: u8) -> Self {
        let low = index as u8;
        let quarter = if index & 0x100 == 0 { low } else { !low };
        Self {
            code: LOG_SINE[usize::from(quarter)],
            negative: index & 0x200 != 0,
            wave_bits,
        }
    }

    fn exponent(self, env: &Envelope) -> Exponent {
        let log = (self.code + (u16::from(env.attenuation) << 4)).min(4095);
        Exponent {
            mantissa: EXPONENT[usize::from(log & 255)],
            shift: (log >> 8) as u8,
            negative: self.negative,
            wave_bits: self.wave_bits,
            silent: env.silent,
        }
    }
}

impl Exponent {
    /// Mantissa 0 until the first operator reaches this stage. Raw-silence is
    /// not inferred from the levels of 127 (C16c, U-0487).
    const COLD: Self = Self {
        mantissa: 0,
        shift: 0,
        negative: false,
        wave_bits: 0,
        silent: false,
    };

    const fn linear(self, carrier_style: bool) -> i16 {
        let half_wave = self.wave_bits & (if carrier_style { 0x10 } else { 0x08 }) != 0;
        let shift = if self.silent || (self.negative && half_wave) {
            self.shift | 0x0c
        } else {
            self.shift
        };
        let value = self.mantissa >> shift;
        if self.negative && !self.silent {
            !value
        } else {
            value
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rhythm {
    mode: u8,
    delay: u8,
    record: u8,
    hat_phase: u16,
    cymbal_phase: u16,
    replays: [i16; 5],
}

pod_struct!(Rhythm {
    1 => mode: u8, 2 => delay: u8, 3 => record: u8,
    4 => hat_phase: u16, 5 => cymbal_phase: u16, 6 => replays: [i16; 5],
});

impl Rhythm {
    /// Rhythm off (C16c).
    const COLD: Self = Self {
        mode: 0,
        delay: 0,
        // Parked past the last drum, the top cymbal.
        record: 6,
        hat_phase: 0,
        cymbal_phase: 0,
        replays: [0; 5],
    };

    fn age(&mut self, mode: Option<u8>, step: u8) {
        self.record = (self.record + 1).min(6);
        self.delay = (self.delay >> 1) | (self.delay & 0x80);
        if let Some(value) = mode {
            self.mode = value & 63;
            self.delay = (self.delay & 0x7f) | ((self.mode & 32) << 2);
        }
        if step == 11 && self.newest() {
            self.record = 0;
        }
    }

    const fn newest(self) -> bool {
        self.delay & 0x80 != 0
    }

    const fn older(self) -> bool {
        self.delay & 0x40 != 0
    }

    fn base(&mut self, phase: u16, step: u8, noise: u16) -> u16 {
        const HAT: u16 = (1 << 2) | (1 << 3) | (1 << 7) | (1 << 8);
        const CYMBAL: u16 = (1 << 3) | (1 << 5);
        if step == 13 {
            self.hat_phase = phase & HAT;
        }
        if !self.newest() {
            return phase;
        }
        if step == 17 {
            self.cymbal_phase = phase & CYMBAL;
        }
        let hh = self.hat_phase;
        let tc = self.cymbal_phase;
        let rm = ((hh >> 2 ^ hh >> 7) | (hh >> 3 ^ tc >> 5) | (tc >> 3 ^ tc >> 5)) & 1;
        match step {
            13 => (rm << 9) | if rm ^ noise == 1 { 0xd0 } else { 0x34 },
            16 => (hh & 0x100) << 1 | ((hh & 0x100) ^ (noise << 8)),
            17 => (rm << 9) | 0x100,
            _ => phase,
        }
    }

    fn code(&mut self, slot: u8, linear: i16) -> i16 {
        let shifted = linear >> 3;
        let first = match slot {
            13 => Some(0),
            14 => Some(1),
            15 => Some(2),
            16 => Some(3),
            17 => Some(4),
            _ => None,
        };
        if let Some(first) = first {
            self.replays[first] = shifted;
        }
        if carrier(slot) || (self.newest() && matches!(slot, 13 | 14)) {
            return shifted;
        }
        if self.newest() {
            match slot {
                0..=2 => return self.replays[usize::from(slot)],
                6..=7 => return self.replays[usize::from(slot - 3)],
                _ => (),
            }
        }
        0
    }

    fn pins(self, slot: u8, mut code: i16) -> [i16; 2] {
        let melody = carrier(slot) && (slot < 12 || !self.older());
        let rhythm = self.older() && matches!(slot, 0..=2 | 6..=7 | 13..=17);
        let mut idle = code >> 8;
        if code >= 0 {
            code += 1;
            idle += 1;
        }
        [
            if melody { code } else { idle },
            if rhythm { code } else { idle },
        ]
    }
}

/// Voice whose signal is currently present on the multiplexed output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputSource {
    /// Zero-based melody channel.
    Melody(u8),
    /// Bass drum, snare, tom, cymbal or high-hat in that order.
    Rhythm(u8),
}

/// The complete YM2413 image, including pending bus writes and all in-flight
/// pipeline values. Its [`top_state::Pod`] encoding supports mid-sample saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ym2413 {
    step: u8,
    channels: [Channel; 9],
    user_patch: [u8; 8],
    test: u8,
    phase: [u32; STEPS as usize],
    phase_base: u32,
    increment: u32,
    patch: Patch,
    envelope: Envelope,
    lfo: Lfo,
    bus: Bus,
    log: Option<LogSample>,
    exponent: Exponent,
    linear: i16,
    feedback: [[i16; 2]; 9],
    feedback_sum: i16,
    modulator: u16,
    rhythm: Rhythm,
    drive: i16,
    pins: [i16; 2],
}

pod_struct!(Ym2413 {
    1 => step: u8, 2 => channels: [Channel; 9], 3 => user_patch: [u8; 8], 4 => test: u8,
    5 => phase: [u32; STEPS as usize], 6 => phase_base: u32, 7 => increment: u32,
    8 => patch: Patch, 9 => envelope: Envelope, 10 => lfo: Lfo, 11 => bus: Bus,
    12 => log: Option<LogSample>, 13 => exponent: Exponent, 14 => linear: i16, 15 => feedback: [[i16; 2]; 9],
    16 => feedback_sum: i16, 17 => modulator: u16, 18 => rhythm: Rhythm,
    19 => drive: i16, 20 => pins: [i16; 2],
});

impl Default for Ym2413 {
    fn default() -> Self {
        Self::COLD
    }
}

impl Ym2413 {
    /// The cold digital image of [Reset](crate#reset) (C16c). It is the die
    /// schedule's reset. What a real `IC` pulse clears beyond the registers is
    /// U-0487.
    pub const COLD: Self = Self {
        step: 0,
        channels: [Channel::COLD; 9],
        user_patch: [0; 8],
        test: 0,
        phase: [0; STEPS as usize],
        phase_base: 0,
        increment: 0,
        patch: Patch::COLD,
        envelope: Envelope::COLD,
        lfo: Lfo::COLD,
        bus: Bus::COLD,
        // No operator has reached the logarithm stage yet.
        log: None,
        exponent: Exponent::COLD,
        linear: 0,
        feedback: [[0; 2]; 9],
        feedback_sum: 0,
        modulator: 0,
        rhythm: Rhythm::COLD,
        drive: 0,
        // Both latches hold 0 until a pin driver runs.
        pins: [0; 2],
    };

    /// Install the cold digital image.
    pub fn reset(&mut self) {
        *self = Self::COLD;
    }

    /// The operator step due on the next clock call.
    #[must_use]
    pub const fn step(&self) -> u8 {
        self.step
    }

    /// Present an address strobe in the current operator step.
    pub fn write_address(&mut self, addr: u8) {
        self.bus.write(false, addr);
    }

    /// Present a data strobe in the current operator step.
    pub fn write_data(&mut self, data: u8) {
        self.bus.write(true, data);
    }

    /// Source of the pins that the next call to `clock` returns.
    #[must_use]
    pub fn output_source(&self) -> Option<OutputSource> {
        // The returned pins were produced on the preceding step, three
        // slots after the driving operator entered the output pipeline.
        let slot = (self.step + STEPS - 4) % STEPS;
        let rhythm = self.rhythm.older();
        if carrier(slot) && (slot < 12 || !rhythm) {
            return u8::try_from(CHANNEL[usize::from(slot)])
                .ok()
                .map(OutputSource::Melody);
        }
        let drum = match slot {
            2 | 15 => 0,
            6 | 16 => 1,
            1 | 14 => 2,
            7 | 17 => 3,
            0 | 13 => 4,
            _ => return None,
        };
        rhythm.then_some(OutputSource::Rhythm(drum))
    }

    /// Advance one operator step and return the pin pair latched at entry.
    pub fn clock(&mut self) -> [i16; 2] {
        self.clock_core_with_patches::<false>(None)
    }

    /// Advance one operator step using an optional custom 18-patch ROM table
    /// (patches 1..=15 melodic followed by 3 rhythm patch records).
    pub fn clock_with_patches(&mut self, custom_rom: Option<&[[u8; 8]; 18]>) -> [i16; 2] {
        self.clock_core_with_patches::<false>(custom_rom)
    }

    pub(crate) fn clock_core_with_patches<const VRC7: bool>(
        &mut self,
        custom_rom: Option<&[[u8; 8]; 18]>,
    ) -> [i16; 2] {
        let pins = self.pins;
        let step = self.step;
        let next = (step + 1) % STEPS;
        let mode = self.bus.mode_write();
        let rhythm_write = if VRC7 {
            Some(0x20)
        } else {
            mode.filter(|&(addr, _)| addr == 14).map(|(_, value)| value)
        };
        self.rhythm.age(rhythm_write, step);
        if let Some((addr, value)) = mode {
            match addr {
                0..=7 => self.user_patch[usize::from(addr)] = value,
                15 => self.test = value & 15,
                _ => (),
            }
        }

        let previous = (step + STEPS - 1) % STEPS;
        let linear_slot = (step + STEPS - 2) % STEPS;
        let driver_slot = (step + STEPS - 3) % STEPS;
        self.pins = if VRC7 {
            let melody = carrier(driver_slot) && driver_slot < 12;
            let mo = if melody {
                if self.drive >= 0 {
                    self.drive + 1
                } else {
                    self.drive
                }
            } else {
                0
            };
            [mo, 0]
        } else {
            self.rhythm.pins(driver_slot, self.drive)
        };
        let linear_carrier =
            carrier(linear_slot) || (self.rhythm.newest() && matches!(linear_slot, 13 | 14));
        self.linear = self.exponent.linear(linear_carrier);
        self.drive = self.rhythm.code(linear_slot, self.linear);

        let accumulator = self.phase[usize::from(step)];
        self.phase[usize::from(previous)] = (self.phase_base + self.increment) & PHASE_MASK;
        let phase = (accumulator >> 9) as u16;
        let drum = self.rhythm.older() && matches!(step, 13 | 14);
        self.phase_base = if self.test & 4 != 0 || self.envelope.restart(carrier(step) || drum) {
            0
        } else {
            accumulator
        };
        self.increment = self.patch.increment(self.lfo.vibrato);

        let base = self.rhythm.base(phase, step, self.lfo.noise as u16 & 1);
        let fb = self.patch.wave_feedback & 7;
        let offset = if carrier(step) {
            if self.rhythm.older() && matches!(step, 16 | 17) {
                0
            } else {
                self.modulator << 1
            }
        } else if fb == 0 || drum {
            0
        } else {
            ((self.feedback_sum >> 1) >> (7 - fb)) as u16
        };
        // The cold latch has no producing operator until the first phase
        // read. U-0487: provisionally keep a zero exponent during pipeline fill.
        self.exponent = self
            .log
            .map_or_else(Exponent::default, |log| log.exponent(&self.envelope));
        self.log = Some(LogSample::new(
            base.wrapping_add(offset),
            self.patch.wave_feedback & 0x18,
        ));
        self.modulator = self.linear as u16 & 511;
        if !linear_carrier {
            let history = &mut self.feedback[CHANNEL[usize::from(linear_slot)]];
            *history = [self.linear, history[0]];
        }
        let history = self.feedback[CHANNEL[usize::from(next)]];
        self.feedback_sum = history[0] + history[1];

        self.lfo.clock(step, self.test);
        self.envelope.clock(
            step,
            self.patch,
            self.lfo.am_level,
            self.test,
            self.bus.byte,
        );
        self.capture::<VRC7>(step, next, custom_rom);
        self.commit::<VRC7>(step);
        self.bus.finish_step();
        self.step = next;
        pins
    }

    fn capture<const VRC7: bool>(
        &mut self,
        step: u8,
        next: u8,
        custom_rom: Option<&[[u8; 8]; 18]>,
    ) {
        const DRUM_KEYS: [u8; 6] = [16, 1, 4, 16, 8, 2];
        let rom = custom_rom.unwrap_or(if VRC7 {
            &VRC7_INSTRUMENTS
        } else {
            &INSTRUMENTS
        });
        let ch = self.channels[CHANNEL[usize::from(next)]];
        let record = usize::from(self.rhythm.record);
        let instrument = usize::from(ch.instrument_volume >> 4);
        let (bytes, drum_key) = if record < 6 {
            (
                rom[15 + record % 3],
                self.rhythm.mode & DRUM_KEYS[record] != 0,
            )
        } else if instrument == 0 {
            (self.user_patch, false)
        } else {
            (rom[instrument - 1], false)
        };
        let voice = if carrier(next) {
            Voice::Carrier
        } else if matches!(record, 1 | 2) {
            Voice::PercussionModulator
        } else {
            Voice::Modulator
        };
        self.patch = Patch::capture(ch, bytes, voice);
        self.envelope.capture(
            step,
            self.patch,
            ch.control & 16 != 0 || drum_key,
            ch.control & 32 != 0,
            voice,
        );
    }

    fn commit<const VRC7: bool>(&mut self, step: u8) {
        if let Some((group, value)) = self.bus.channel_write(step) {
            let channel = usize::from(step % 9);
            if !VRC7 || channel < 6 {
                let ch = &mut self.channels[channel];
                match group {
                    1 => ch.low = value,
                    2 => ch.control = value & 63,
                    3 => ch.instrument_volume = value,
                    _ => (),
                }
            }
        }
    }

    pub(crate) fn cold_vrc7() -> Self {
        let mut chip = Self::COLD;
        chip.rhythm.mode = 0x20;
        chip.rhythm.delay = 0x80;
        chip
    }

    pub(crate) fn apply_vrc7_sound_reset(&mut self) {
        let step = self.step;
        let vib_sample = self.lfo.sample;
        let vib_pos = self.lfo.vibrato;
        let noise = self.lfo.noise;
        let rhythm_delay = 0x80 | (self.rhythm.delay & 0x40);
        let rhythm_record = self.rhythm.record;
        *self = Self::cold_vrc7();
        self.step = step;
        self.lfo.sample = vib_sample;
        self.lfo.vibrato = vib_pos;
        self.lfo.noise = noise;
        self.rhythm.delay = rhythm_delay;
        self.rhythm.record = rhythm_record;
    }

    pub(crate) fn clear_vrc7_tremolo(&mut self) {
        self.lfo.am_word = 0;
        self.lfo.am_down = false;
        self.lfo.am_carry = 0;
        self.lfo.am_step = false;
        self.lfo.am_level = 0;
    }

    pub(crate) fn valid_vrc7(&self) -> bool {
        self.valid()
            && self.rhythm.mode == 0x20
            && self.rhythm.newest()
            && self.pins[1] == 0
            && self.channels[6..].iter().all(|ch| *ch == Channel::COLD)
    }

    /// Check bounds before installing a decoded image.
    #[must_use]
    pub fn valid(&self) -> bool {
        let linear_valid = |v: i16| (-2043..=2042).contains(&v);
        self.step < STEPS
            && self.channels.iter().all(|ch| ch.control <= 63)
            && self.test <= 15
            && self.phase.iter().all(|&p| p <= PHASE_MASK)
            && self.phase_base <= PHASE_MASK
            && self.increment < 1 << 21
            && self.patch.valid()
            && self.envelope.valid()
            && self.lfo.valid()
            && self.bus.valid()
            && self
                .log
                .is_none_or(|log| log.code <= 0x859 && log.wave_bits & !0x18 == 0)
            && (0..=0x7fa).contains(&self.exponent.mantissa)
            && self.exponent.shift <= 15
            && self.exponent.wave_bits & !0x18 == 0
            && linear_valid(self.linear)
            && self.feedback.iter().flatten().copied().all(linear_valid)
            && (-4086..=4084).contains(&self.feedback_sum)
            && self.modulator <= 511
            && self.rhythm.mode <= 63
            && self.rhythm.record <= 6
            && (-256..=255).contains(&self.drive)
            && self.rhythm.replays.iter().all(|v| (-256..=255).contains(v))
            && self.pins.iter().all(|v| (-256..=256).contains(v))
    }
}
