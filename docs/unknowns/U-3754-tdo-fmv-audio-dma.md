---
system: tdo
component: "FMV cartridge, Woody audio DMA"
question: "How do Woody's audio skip bits, 16-byte audio FIFO bursts, reset strobes, PCM word packing and GPIO0 interrupt clear behave on real hardware?"
impact: medium
impact_note: "MPEG-1 audio DMA pacing, alignment, underflow recovery and reset"
filed_from: "[Woody audio DMA](../../crates/top-tdo/src/fmv/audio.rs) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3754 — Woody audio DMA timing, FIFO bursts and interrupt clear

## Question

When does Woody sample and clear the audio skip bits (`FMVCNTL` bits 24 and 23), and can skipped
halfwords temporarily occupy its 16-byte coded audio write FIFO? Do `EXTREQW` and `EXTREQR` strictly
fire only on empty input / full output 4×4-byte bursts, or can partial transfers occur? How does
`SBOF` (bit 20) gate audio output transfers, do `RESETAUDIO` (bit 2) and `RESETFMV` (bit 1) read
back 0 as self-clearing strobes (and what is their exact FIFO flush scope), what internal PCM
buffering sits between the audio decoder and Woody's 16-byte read FIFO, in what exact byte and
channel order does `EXTERNALtoRAM` pack stereo 16-bit PCM words, and does Woody's `GPIO0` (bit 17
with `GPIODIR0` bit 14) clear the audio interrupt latch on a rising edge, falling edge or level?

## Why it matters

Audio playback depends on glitch-free handoff across split DMA buffers, clean recovery from output
underflow or end-of-stream resets, and prompt acknowledgement of shared peripheral interrupts
(`INT1` bit 2) without dropping coded bytes or shifting stereo channels.

## What the references say

- Portfolio OS (`trapexit/portfolio_os` at `bee7b0c8e4287083c73cb5497b658880c9e7af8e`,
  `src/drivers/fmv/Woody.h:122-146,183-184`, `Woody.c:12-19,99-117,198-214,283`,
  `FMVAudioDriver.c:167-177,287-288,636-659,677-680,793-910,933-1094,1182-1184`,
  `AV110.c:121-127,220-261,374-379,419-433`, `official (vendor source)`):
  - Woody has a 16-byte audio write FIFO (`RAMtoEXTERNAL`) and a 16-byte audio read FIFO
    (`EXTERNALtoRAM`). The driver's functional overview (`FMVAudioDriver.c:167-171`) states that
    write DMAs execute as 4 × 4-byte bus bursts when the input FIFO is empty, and read DMAs execute
    as 4 × 4-byte bursts when the output FIFO is full.
  - Portfolio rounds halfword-aligned coded audio writes outwards to 4-byte boundaries by setting
    `FMVCNTL` bits 24 (`skip first`) and 23 (`skip last`) without explicitly clearing them between
    writes, programs MADAM with `aligned_len - 4`, and enables bit 5 (`ADMA_IN`) last. Zero-length
    writes start no DMA.
  - Portfolio configures the audio decoder for 16-bit MSB-first stereo PCM (1,152 sample pairs ×
    4 bytes = 4,608 bytes per Layer II access unit), leaves bit 4 (`ADMA_OUT`) enabled between
    consecutive reads so Woody buffers decoded PCM, and temporarily clears bit 4 to pause an active
    read while waiting for writes.
  - Portfolio clears `SBOF` (bit 20) at initialization because audio reads hang if `SBOF` stays set
    without written audio data, leaves `RESETFMV` (bit 1) unused due to a silicon clock-sync lockup
    bug, writes `1` to `FMVCNTL_S` bit 2 (`RESETAUDIO`) without clearing it during hard audio reset
    (just as `Woody.c:283` sets `RESETVIDEO` without clearing it), and clears Woody's latched audio
    interrupt on `INT_PD` by enabling `GPIODIR0` (bit 14) and pulsing `GPIO0` (bit 17) high then
    low.
  - `INT_OUT_UFLOW` in `FMVAudioDriver.c:1066` is the audio decoder's PCM output underflow
    interrupt, distinct from Woody's read FIFO withholding `EXTREQR` when empty.
- CLIO and MADAM specifications (`crates/top-clio/src/lib.rs:257-270`,
  `crates/top-madam/src/lib.rs:211-223`, `official`): `RAMtoEXTERNAL` (`0x0330_04E0`) signals
  `INT1` bit 6 (`DEXTW`), `EXTERNALtoRAM` (`0x0330_0560`) signals `INT1` bit 7 (`DEXTR`), and
  Woody's `UNCINT-` drives level-sensitive `INT1` bit 2 (`PDINT`).
- U-3743 tracks general `FMVCNTL` defaults and DMA request thresholds; U-3744 tracks the discrete
  TMS320AV110 and L64111 register maps (`AUDREG`); U-3752 tracks the parallel video skip-bit
  contract.

## How it could be settled

On a console with an FMV cartridge, capture `EXTREQW`/`EXTACKW`, `EXTREQR`/`EXTACKR`, `UNCINT-`
and `FMVCNTL` readback across halfword-aligned writes, stalled read/write FIFOs, `ADMA_OUT` pauses,
`SBOF` toggle, `RESETAUDIO` writes and `GPIO0` edge transitions. Inspect raw `EXTERNALtoRAM` RAM
buffers for a known stereo test tone to confirm L/R halfword order.

## Current implementation choice

The standalone audio DMA path (`crates/top-tdo/src/fmv/audio.rs`) leaves `FMVCNTL` skip bits
unchanged (matching U-3752; machine integration or callers must supply the effective skip bits once
`ADMA_IN` is enabled), samples bits 24 and 23 once per `RAMtoEXTERNAL` transfer, reserves
write-FIFO space for all retained halfwords of each word before accepting it, and steps single
words rather than enforcing 4-word bursts. It hands off one halfword at a time to
`top-mpeg1-audio::Audio` (stalling if fewer than 2 bytes are free in its 4,096-byte coded buffer),
queues decoded frames into a 2,304-sample-pair (`2 * MAX_SAMPLES`) PCM ring (stalling decode when
fewer than `MAX_SAMPLES` pairs are free), and packs each stereo pair into a big-endian 32-bit word
`[left_hi, left_lo, right_hi, right_lo]` through Woody's 16-byte read FIFO. Clearing `ADMA_OUT`
pauses `Woody::pop_audio_word` without raising underflow; as a deliberate standalone model mapping,
calling `pop_pcm_word` on an empty read FIFO while an output transfer is active latches
`AudioStatus::OUTPUT_UNDERFLOW` (callers avoiding spurious underflow check `read_fifo_bytes() > 0`
first). `Woody` models `FMVCNTL_S` bits 2 (`RESETAUDIO`) and 1 (`RESETFMV`) as self-clearing
write-1 strobes that read back 0 (also masked in `Woody::new`), clear any unconsumed `GPIO0` pulse
and block audio DMA until `sync_audio_reset` consumes the strobe and resets `AudioPath` (leaving
`VideoInput` and `top-cl450::Host` reset handling separate). `AudioPath::abort_input` and
`abort_output` support mid-stream transfer cancellation without resetting the decoder. `SBOF`
gating and `AUDREG` remain unmodelled, and no machine connects the bridge yet.
