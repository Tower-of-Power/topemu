<!-- SPDX-License-Identifier: 0BSD -->
# TopSound 32X homebrew package

The base README describes the Mega Drive portion. Its ordinary MD integration
files handle YM2612 and PSG. The additional files carry the stereo PWM track
for an initialized 32X host. Stock-cartridge export depends on U-0052.

Use the project's MD region on the host. Initialize the adapter and release
the master SH-2 using the host's own validated startup. Reserve the PWM
device, the first two communication bytes, and enough aligned SDRAM for the
player, samples and stack. The exporter checks the adapter’s 256 KiB capacity.
The host must account for its own SDRAM use. Clear both communication bytes before starting
the master. Keep the slave away from the PWM ports and communication bytes.
The combined package uses the host's VBlank for the MD portion and the PWM
timer on the master side.

Copy the big-endian PWM player and data into executable SDRAM. Invoke
`topsound_pwm` on the master with the data address in R4 and a valid stack
in R15. R0–R7 are scratch. It publishes ready through the second
communication byte and waits for bit 0 of the first byte. On the 68000,
call `topsound_pwm_ready`, then `topsound_pwm_start` alongside the ordinary
TopSound start routine before the first music field. The SH-2 player owns
the FIFO ports until return. On a loop it runs until the host resets audio.

The data starts with a big-endian 16-bit cycle word and a 16-bit idle width.
Two big-endian longwords give the exclusive data end and loop offset,
relative to the blob. An all-ones loop offset indicates a one-shot. The
rest is one left and one right big-endian width for each PWM period. The
player waits for FIFO room; at the end of a one-shot it pushes the idle
width as a mono word to both FIFOs and returns.

Layout in SDRAM: the player comes first, then padding up to a 4-byte
boundary, then the payload at a 4-byte-aligned address — `player`,
4-byte pad, `payload`. The exporter reserves the player size rounded up
to a multiple of 4 bytes plus the payload size against the adapter's
256 KiB SDRAM; hosts must keep the payload 4-byte aligned in the same
layout.

The sources and their assembled binaries are covered by the included 0BSD
notice. The data and samples retain their owners' rights.
