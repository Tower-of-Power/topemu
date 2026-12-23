---
system: md
component: "YM2612 / PSG registers"
question: "What are the hardware timings and edge behaviours of YM2612/PSG register writes: SSG-EG quirks, timer and busy-flag timing, DAC distortion behaviou..."
impact: medium
impact_note: "MDFourier only proves linear response"
---
# U-0009 — Register-level FM/PSG timing truth beyond linear response

- System: `md`
- Component: YM2612 / PSG registers
- Impact: **medium** — MDFourier only proves linear response
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the hardware timings and edge behaviours of YM2612/PSG register writes: SSG-EG quirks, timer and busy-flag timing, DAC distortion behaviour, and channel interactions under bus contention?

## Why it matters

Homebrew sound drivers push FM with rapid register writes, CSM and SSG-EG tricks. MDFourier validates frequency response only; envelope/step behaviour has no golden anywhere, so driver bugs cannot be distinguished from emulator bugs.

## What the references say

- **docs/research/test-rom-census.md, §2.7 and §6 gap 6** — no SSG-EG, timer, busy-flag or DAC torture ROM with hardware goldens exists (`unknown`); the MD MIDI-interface homebrew is a probing tool with no goldens.
- **docs/research/docs-census.md, §5.8-§5.12** — official YM2612 register documentation is Japanese with poor OCR; SN76489 notes in the desk describe the BBC Micro part, not the Sega VDP-integrated variant (flagged in the census submission).
- **docs/research/emulator-census.md, §2.3 (Nuked-PSG)** — die-derived PSG model (`hw-measured`) covers LFSR/attenuation quirks; system-level contention behaviour is not covered.

## How it could be settled

Once the hardware lab exists: register-write sweep ROMs (E1.7 style, results and captured audio both kept) recorded from real YM2612 and YM3438 boards. Until then, differential testing against Nuked-OPN2/Nuked-PSG as external oracles (never linked into top-core) bounds the digital side; the analog side stays open.

## Current implementation choice

`crates/top-opn2` and `crates/top-psg` implement the register rules numbered in their module headers, each with its confidence level. The headers cite hardware measurements where they exist, such as PCM sampling once per FM frame, which varies between MD1 and MD2. The cases they list as open, such as the exact PCM sampling aperture, stay unresolved. No hack is registered.
