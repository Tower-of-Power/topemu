<!-- SPDX-License-Identifier: 0BSD -->
# TopSound replay for POKEY and the TIA

`replay.s` plays a per-frame register stream on the POKEY of an Atari 7800
cartridge and on the console's TIA. It is a routine for your own program,
not a cartridge: link it, call `ts_init` once with the stream address in A
(low) and X (high), then call `ts_frame` once per video frame, always at the
same place of the frame. Assemble it with cc65:

```sh
bash firmware/a7800-sound/build-runtime.sh /path/to/output
```

The script writes `a7800-replay.bin` (131 bytes) and checks it against
`runtime.sha256`. TopEmu embeds the same bytes in
`crates/top-music/src/rom/a7800_replay.rs`. Regenerate that file after you
change `replay.s`. The `replay_matches_source` test compares them when cc65
is installed. The code has no `JMP` or `JSR`, so the bytes run at any
address: `ts_init` is at offset 0 and `ts_frame` at offset `$1D`.

## Editor export

Run `top-music export song.topsong --package DIR` with an `a7800` project
or a two-channel `a2600` song. Assemble the exported `replay.s` and
`song.s` and link both with the host program. Pass the address of `ts_song`
to `ts_init`. The linker resolves loop addresses. TIA-only packages set
`TS_POKEY = 0` to skip cartridge writes. Use the exported labels for the
entry points because offsets depend on the settings.

## Settings

Define these before the file is assembled (`ca65 -D NAME=value`).

| Symbol | Default | Meaning |
|---|---|---|
| `TS_POKEY` | `$0450` | 0 for TIA alone, otherwise the address of POKEY AUDF1, `$0450`, `$0440`, `$0800` or `$4000` on 7800 cartridges, `$E800` on the 5200, `$D200` on the XEGS |
| `TS_TIA` | 1 | 0 removes the TIA section, for a machine without a TIA |
| `TS_ZP` | `$E0` | first of five zero-page bytes the routine owns |

With default settings, `ts_init` zeroes AUDF1 to AUDC4 and AUDCTL, zeroes the six TIA audio
registers and writes SKCTL = 3 so the POKEY leaves its initialization state.
A program that uses the POKEY's keyboard, pot or serial functions must set
SKCTL itself afterwards.

## Stream

One record starts every frame.

| First byte | Meaning |
|---|---|
| `$00`–`$69` | high nibble t (0–6), low nibble p (0–9): p POKEY writes, then t TIA writes, each an `(index, value)` pair. A POKEY index is the offset from AUDF1: AUDF1, AUDC1, AUDF2, AUDC2, AUDF3, AUDC3, AUDF4, AUDC4, AUDCTL. A TIA index is the offset from AUDC0: AUDC0, AUDC1, AUDF0, AUDF1, AUDV0, AUDV1 |
| `$80 + k` | `k` idle frames, 1 to 125 |
| `$FE l h` | jump: continue at `$hl` in the same frame. Never twice in a row |
| `$FF` | stop: idle frames forever, registers as the last frame left them |

The jump holds an absolute address, so the binary stream is packed for the
address the program gives it. The source form of the stream writes the jump
as a label plus an offset and leaves the address to the linker.

## Cost

CPU cycles of one `ts_frame` call, with the caller's `JSR` and the `RTS`:

| Call | Cycles |
|---|---:|
| frame inside an idle run | 22 |
| first frame of an idle run | 57 |
| stop record | 33 |
| p POKEY and t TIA writes | 67 + 29p + 28t, one less when p = 0, one less when t = 0 |
| all fifteen registers | 496 |
| a jump record first | 41 more |

Add one cycle for each `(zp),Y` read that crosses a page inside a record
and four when the pointer's low byte carries at the end of one. POKEY write
k (from 0) ends 55 + 29k cycles after the first cycle of the `JSR`, and TIA
write j ends 69 + 29p + 28j cycles after it (68 + 28j when p = 0).

On the 7800 a cycle that addresses the TIA lasts 12 master clocks instead of
8, so each TIA write has two such slow cycles, and MARIA DMA can stretch the
call. POKEY counts one input clock per CPU cycle of either length, so the
slow cycles and the rest of the program's TIA and RIOT traffic lower its
pitch slightly.

The routine needs five zero-page bytes, no interrupts and no stack beyond
the caller's return address.
