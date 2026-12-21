// SPDX-License-Identifier: MPL-2.0
//! # CD-DA, ADPCM, DMA, fader and board audio
//!
//! The numbered notes and citations continue the parent CD-ROM² specification.
//!
//! ### 6. CD-DA playback
//!
//! Read signed 16-bit stereo frames in L/R order from normalized CD-DA.
//! For the primary CUE representation each frame is four bytes, each
//! channel little-endian. The sample clock is nominally 44,100 Hz. In the
//! reference, add three master clocks per service and emit when the
//! accumulator exceeds 487, then subtract 487. A start resets this
//! accumulator, sets the current/start LBA and frame index zero, and sets
//! the default inclusive end to the final sector of the starting track.
//! It sets Playing or Paused immediately according to `$D8` byte 1. The
//! seek counts down in 487-clock steps. The step that finishes the seek
//! issues Good, with the first audio frame eligible on the following
//! step. A pregap without an enclosing track has no valid audio start
//! in the primary reader. Keep drive position through pause and stop;
//! non-playing sample clocks set the live samples to zero. \[3]\[4]\[8]
//!
//! | `$D9` byte 1 | Behaviour in primary profile |
//! |---|---|
//! | 0 | Stop immediately, keeping position. Good immediately. |
//! | 1 | Resume/play to the inclusive end and jump to the saved start LBA on crossing it. The loop stays Busy. |
//! | 2 | Resume/play to the inclusive end, stop, and enter Good Status (D5 source) on crossing it. Busy until then. |
//! | 3 | Resume/play to the inclusive end. Good immediately. Crossing the end stops without a new status or completion IRQ. |
//! | 4..255 | Leave audio unchanged and issue Good immediately. |
//!
//! Clamp an end beyond the disc to the last program sector. After the
//! 588th frame in an ordinary sector, reset the frame index and advance
//! the LBA. Test the new LBA against the inclusive endpoint. A stopped
//! cursor at or beyond lead-out is clamped back to the last program
//! sector. Mednafen uses exclusive endpoints, starts with lead-out as
//! the default end, acknowledges `$D9` immediately in all modes and
//! signals mode 2 end separately; it also mutes data tracks and applies
//! CD-DA de-emphasis when flagged by Q. For the primary waveform path,
//! the pinned reader has no track-control-based mute or de-emphasis.
//! Confidence: single-source (Mesen2) for divergent details. See U-1666.
//! \[3]\[4]\[6]\[7]\[8]
//!
//! ### 7. Fader
//!
//! In the digital contract every `$180F` write records the current
//! master tick as a fresh origin. With D3 clear all paths are full gain.
//! With D3 set, multiply the selected source by a linear gain from 1 to 0
//! with a floor at zero. Fast (D2=1) subtracts 1% each 25 ms (2.5 s total).
//! Slow (D2=0) subtracts 1% each 60 ms (6 s total). For exact primary
//! timing, each 1% interval is truncated to 536,931 or 1,288,636 master
//! clocks respectively and fractional gain is evaluated across the
//! interval. D1 selects ADPCM or CD-DA as in the map. The other source
//! and PSG keep full gain. Mednafen steps a 16-bit gain at 819/1965 master
//! clocks and retains progress on enabled-to-enabled writes. The IFU-30
//! schematic study instead finds a common analog bypass switch and an RC
//! attenuator, with approximate CD fade times of 2.5/8 s at -60 dB. The
//! digital behaviour follows Mesen2. Confidence: single-source (Mesen2)
//! for restart and linear curve, convergent emulator rates for the digital
//! model. See U-1667. \[4]\[5]\[15]
//!
//! ### 8. ADPCM latching, transfer slots, playback and decoder
//!
//! Address, read pointer and write pointer are independent 16-bit byte
//! registers with wrapping increment. Strobes are rising edges of
//! `$180D.D1` for the write pointer and D3 for the read pointer. On an
//! edge, use the common address latch with the corresponding bias bit
//! D0 or D2. Bias bit 1 copies the address directly and bit 0 subtracts
//! one modulo 64 KiB. Holding either strobe high preserves its pointer.
//! D4 is a transparent length latch. With it held high, the length follows
//! writes to both address bytes and end clears, including on the write
//! that opens the latch. Clearing D4 keeps the last captured length.
//! Confidence: consensus. \[2]\[5]
//!
//! CPU reads return the old read latch and schedule a future RAM fetch.
//! CPU writes deposit the byte into a write latch and schedule its
//! store. A second request of the same kind while pending replaces the
//! pending request, with no second queued byte. Use the current pointer
//! at completion and post-increment it modulo 65,536. Mesen2 models slots
//! in a 72-master-clock period, with boundaries at 0, 18, 36 and 54.
//! Phase zero is refresh, phases 18 and 36 are writes, phase 54 is read.
//! Schedule the strictly next matching boundary. D7/D2 of `$180C` remain
//! set until the corresponding access completes. Process playback before
//! pending read, pending write and DMA. Mednafen approximates CPU read
//! and write delays by 57 and 33 clocks. Confidence: single-source (Mesen2)
//! for slot timing and order. The physical cadence is U-1668. \[2]\[5]
//!
//! The primary model uses a 17-bit length counter. When D4 is clear,
//! a completed port write increments it modulo 131,072. Before increment,
//! set half if the old length was below `$8000`, and set end if the old
//! length was zero. A completed port read with D4 clear decrements a
//! positive count, then sets half according to new length < `$8000`.
//! A read starting at zero sets end and clears half. With D4 high the
//! port read skips those effects. A port write still evaluates its flags,
//! but the transparency rule prevents an accumulated increase. Playback
//! updates half on each nibble using length <= `$8000`, and sets end
//! when length equals zero. Half and end drive `$1803.D2/D3` on flag
//! changes. Neither flag is cleared by reading `$180C`. Reset clears
//! both; the open length latch also clears end. Mednafen uses a 16-bit
//! saturating counter, a strict half comparison and different byte-fetch
//! timing. Confidence: single-source (Mesen2) for the divergences. \[2]\[5]
//!
//! When D7 is held high, reset the common address, both pointers, length,
//! pending CPU read/write countdowns, nibble phase, half/end and decoder
//! state. Sample RAM and the data buffers retain their contents. The reset
//! bit is readable. On a sample tick with reset held, emit no sample and
//! reflect D5 in Playing. A write with D5 high while idle requests play;
//! the next eligible sample tick starts playback, resetting predictor
//! and step index, and emits the first nibble. A cleared D5 stops on the
//! next sample tick. D6 set stops on a tick which begins at length zero.
//! D6 clear permits wrapping after zero. The first nibble after ADPCM
//! reset is high. A normal stop/start preserves the high/low phase in
//! Mesen2. Read high then low, increment the pointer and decrement length
//! modulo 131,072 after the low nibble. The primary reads RAM on each
//! nibble, so a write between the two halves can affect the low nibble.
//! While D4 is high the port value reloads the length around the playback
//! tick. Mednafen latches a byte at the high nibble, adjusts the count
//! then, and starts each new play on the high nibble. See U-1668. \[2]\[5]
//!
//! The nominal decoder nibble rate is `32000 / (16 - ($180E & 15))` Hz.
//! The low nibble selects division by 16 through 1 (2 through 32 kHz).
//! One byte spans two nibble intervals. Rate writes change the period
//! immediately against the existing phase accumulator. Accumulate three
//! master clocks per active playback service, compare against the new
//! period, and subtract one period when a sample tick executes. A shorten
//! can thus make the next service eligible, with residual phase retained.
//! Preserve the fractional portion across CPU ticks. Before its first rate write the pinned primary has a 32 kHz
//! period with a zero rate readback. Mednafen uses 32,087.5 Hz as the
//! base, lets the interval already queued finish at the old period,
//! and uses the new divider for the following interval. Confidence:
//! single-source (Mesen2) for timing and initial period. See U-1668. \[2]\[5]
//!
//! **MSM5205 decode (four-bit external-clock mode).** Let `i` be the
//! adaptation index, initially zero. The published logarithmic increase is
//! a factor of 1.1 per index from a step of 16. Therefore step `s(i)` is
//! `floor(16 × (11/10)^i)` for 0..48, rounding once per table entry.
//! The resulting values, in index order, are:
//!
//! ```text
//!   16   17   19   21   23   25   28   31   34   37
//!   41   45   50   55   60   66   73   80   88   97
//!  107  118  130  143  157  173  190  209  230  253
//!  279  307  337  371  408  449  494  544  598  658
//!  724  796  876  963 1060 1166 1282 1411 1552
//! ```
//!
//! D2:D0 encode magnitude 0..7, and D3 negates the delta. Its magnitude
//! is floor(s/8) plus s for D2, floor(s/2) for D1, and floor(s/4) for D0.
//! Truncate each term independently. Update the unsigned 12-bit predictor
//! from midpoint `$800` by this signed delta modulo 4,096. Then adjust
//! the index by `[-1,-1,-1,-1,2,4,6,8]` for magnitudes 0 through 7
//! and clamp to 0..48. For example, nibble `7` at reset adds 30, sets
//! the predictor to 2078 and the index to 8. The 10-bit physical DAC
//! discards the low two bits (centered output in predictor units is
//! `(predictor & $FFC) - 2048`). The primary mixer retains all 12 bits
//! and scales centered output by 10. Keep the 12-bit decoder state either
//! way. The derived magnitude formula agrees with all 392 entries in the
//! primary reference. Confidence: published OKI-family step law,
//! consensus for MSM5205 wrap/adjust and single-source (Mednafen) for the
//! reference's explicit DAC truncation. \[2]\[9]\[11]
//!
//! ### 9. DMA from CD to ADPCM
//!
//! The low two bits of `$180B` enable DMA. D0 can be set only if the
//! target has queued bytes beyond the current data latch. D1 can arm
//! before data are ready. When armed, the DMA looks for REQ high, ACK and
//! C/D low, and I/O high. After 20 service ticks (60 master clocks) it
//! takes the bus byte when the RAM write latch is free. If occupied, wait
//! one service tick at a time until available. Transfer through the same
//! write buffer, write pointer, slot schedule and length logic as a CPU
//! write, and acknowledge with the 21-clock auto-ACK. Clear only D0 when
//! the residual target queue is empty, keeping D1 armed. D0's queue test
//! excludes the in-flight data latch. DMA has no dedicated completion IRQ;
//! the bus and sample length have the usual sources. Mednafen clears D0
//! when auto-ACK falls and C/D becomes high, and uses a 30-clock write
//! delay. Confidence: consensus for the transfer direction and bus
//! qualification, single-source (Mesen2) for the arbitration and D0
//! condition. See U-1669. \[2]\[3]\[5]
//!
//! Save enough state to resume between bus-latch sampling and RAM commit:
//! mask, flags, pins and both bus latches, command/data position, selected
//! phase event and each deadline, both ADPCM pointers, length, nibble,
//! decoder state, pending read/write buffers and their deadlines, DMA
//! delay, ACK expiry and subcode/CD-DA/fader position. RAM and BRAM lock
//! are separate from the media identity. All event times are emulated
//! clock positions. A drive waiting for its deterministic sector deadline
//! must behave the same with a resident or streamed image. This is the
//! TopEmu integration contract derived from the stateful operations above.
//!
//! ### 13. Board audio mix
//!
//! Preserve PSG L/R and CD-DA L/R and feed the same single ADPCM signal
//! to both channels. The host can apply the selected board's gains to
//! these three separately normalized sources and sum with headroom before
//! the final output clamp. Apply §7 attenuation to its source before
//! summing. The CD-DA sample-register latch is upstream of the mixer.
//! Cards change RAM and firmware, while the interface/add-on/console
//! provides the audio path. Confidence: consensus for stereo+mono digital
//! topology, board reconstruction for the analog paths. \[1]\[4]\[5]\[15]\[16]
//!
//! | Output model | Evidence and implementation choice |
//! |---|---|
//! | Original IFU-30 rear stereo | The traced IFU adder has magnitudes 8.2/22 for CD-DA and 8.2/27 for ADPCM at its first stage. The following stereo adder applies 62/22 to that stage and to the corresponding PSG input. The resulting midband voltage magnitudes at these named input nodes are about 2.818 PSG, 0.856 conditioned ADPCM and 1.050 CD-DA. The PSG branch has opposite polarity to the two cascaded CD-path stages. The radio-frequency feed sends a summed mono CD+ADPCM signal back to the console. |
//! | TurboGrafx-CD dock | Stereo output carries the same three source roles. Use the digital reference gains pending a dock-specific level trace. |
//! | Duo / `TurboDuo` / Duo-R / Duo-RX | Internal stereo routing through the integrated interface, ADPCM conditioning and volume IC, with mixed outputs and headphone circuitry on the original Duo. Use the digital reference gains pending calibration by board revision. |
//! | Super CD-ROM² add-on | Integrated stereo output and analog fader on the CD paths. Use the digital reference gains pending a unit-specific level trace. |
//!
//! IFU voltage-transfer coefficients describe voltages at analog input
//! nodes; they cannot be applied directly to equal digital full-scale
//! signals. The primary Mesen2 audio model has no board-specific
//! calibration. As a deterministic normalized fallback for the CD-capable
//! models above, Mednafen `pce` uses PSG 0.678, ADPCM 0.42735 and CD-DA
//! 0.50 at default settings in its own normalized signal convention.
//! Use the same fallback with independently normalized PCM sources until
//! there is a cross-board calibration. Each model retains its routing
//! and provider identity. Absolute output levels, filters and per-model
//! gain calibration remain U-1674. \[2]\[4]\[5]\[8]\[15]\[16]
