# Atari 7800 cartridge co-processors

**Go for high-level BupChip playback** using owner-supplied CoreTone data.
ProSystem gives a concrete compatibility target for the three catalogued
Rikki & Vikki revisions. **No-go for cycle-accurate BupChip hardware
emulation** on the evidence surveyed. Defer the GameDrive ADPCM and COVOX
devices until a catalogue entry or an explicit homebrew compatibility target
needs them.

## BupChip and Souper

The [BupChip specification](../../crates/top-a7800/src/bupchip/mod.rs) supersedes this section
where they differ. It uses the hardware author's own files.

PenguiNet identifies a separate microcontroller running a modified BupBoop
1.2.2cz, with 256 KiB of music data alongside the 512 KiB game ROM. The retail
cartridge mixes to mono and the Windows release outputs stereo. The published
Souper register notes describe a write at `$8007` that forwards a byte to the
audio device. Souper's ROM banking, RAM paging and MARIA fetch remapping are
already modelled in TopEmu. Confidence is **official** for the publisher's
hardware description and **single-source** for the public register notes.
[PenguiNet release FAQ][rv], [public Souper register notes][souper],
[TopEmu cartridge specification](../../crates/top-a7800/src/cart/mod.rs).

**Single-source (ProSystem).** ProSystem decodes the command byte into reset,
pause, resume, stop, track selection and volume. Its CDF loader takes a
sample bank and instrument bank followed by up to 32 ordered song files,
and the bundled CoreTone source exposes the music, instrument and sample
formats and playback semantics. The core schedules four synth updates per
video frame and the frontend mixes a resampled stream. These are observable
reference choices. The default CoreTone rates are 48 kHz output and 240 Hz
sequencing, so PAL cadence and console mixing deserve explicit comparison.
[Souper write dispatch][ps-write], [CDF loading][ps-files],
[command decoding][ps-command], [CoreTone sources][ct],
[frame scheduling][ps-frame], [audio mixing][ps-mix].

js7800 accepts a 1 MiB Souper image and passes its trailing data to its
BupBoop module. Its shared ProSystem/CoreTone lineage makes it a packaging
comparison. The pinned A7800 and MAME cartridge-bus trees have no equivalent
BupChip model. For the first implementation, derive a clean-room behaviour
spec from the ProSystem path, verify a matched set of audio files for each
claimed revision, and compare command sequences and deterministic playback
against the reference. Exact hardware command latency, reset effects and
audio routing or gain still need cartridge measurements. The hardware
questions are tracked in [U-1833](../unknowns/U-1833-a7800-souper-hardware.md).
[js7800 loader][js], [A7800 cartridge devices][a7800], [MAME cartridge devices][mame].

## Related devices

| Device | Evidence and recommendation |
| --- | --- |
| 7800 GameDrive ADPCM | RetroHQ documents a standalone `$0420` command port, numbered stereo ADPCM sidecars and a public encoder. The examples describe enough to scope a separate high-level playback target. The evidence covers the GameDrive's streaming substitute for Rikki & Vikki and its homebrew port. Defer until there is a specific media target and a playback comparison. [RetroHQ developer notes][gd], [command example][gd-example], [encoder][gd-encoder]. |
| COVOX | A78 names `$0430` and RetroHQ advertises sampled audio. The public descriptions identify a DAC interface. Defer board-specific decode, scaling and mix until there is a target that needs it. [A78 header specification][a78], [RetroHQ GameDrive][gd-product]. |
| POKEY, YM2151, XM and BankSet | Existing audio, expansion or mapper paths cover these catalogue features. They require no new BupChip work. SUBPAR and SUBLET appear in the Souper register notes as mapper variants and have no explicit catalogue rows. [TopEmu cartridge specification](../../crates/top-a7800/src/cart/mod.rs), [public Souper register notes][souper]. |

## Affected payloads

The [catalogue](../../crates/top-cart/src/a7800/facts-v1.tsv) has three
`bupchip` rows, each for a 524,288-byte game-ROM payload. The catalogue assumes that R12 and R13 use the same
board as R14. The hashes identify ROMs
only. A working launch also needs the matching audio data.

| Rikki & Vikki revision | Payload SHA-1 |
| --- | --- |
| R12 | `4982183b2e374e4d104b187b788b9e4001ba5d85` |
| R13 | `87572d8de855c3674ddf7d183774366d81b9c003` |
| R14 | `b26d3125a109fed15e380dc32f2e55d84f350450` |

TopEmu's [resolver](../../crates/top-cart/src/a7800/resolver.rs#L530-L562)
reports these payloads as unsupported BupChip media, including with a Souper
header. The catalogue has no explicit GameDrive ADPCM or COVOX payloads.
The [header decoder](../../crates/top-cart/src/a7800/header.rs#L246-L248)
rejects both audio requests.

## Reference licences

ProSystem's BupChip glue and js7800's BupChip wrapper carry GPL-2.0-or-later
notices. The vendored BupBoop/CoreTone code carries Osman Celimli's Zlib
notice. The relevant A7800 and MAME cartridge driver files are BSD-3-Clause.
I found no explicit reuse licence in the cited public wiki and forum
material or the RetroHQ example and encoder repositories. These sources
serve as evidence under the clean-room policy. The software notices establish
no redistribution rights for game audio or the modified retail firmware.
[ProSystem notice][ps-license], [js7800 notice][js-license],
[BupBoop notice][ct-license], [A7800 driver][a7800-license],
[MAME driver][mame-license].

[rv]: https://forums.atariage.com/topic/285896-rikki-vikki/
[souper]: https://forums.atariage.com/topic/353011-homebrew-code-examples/#findComment-5292602
[ps-write]: https://github.com/libretro/prosystem-libretro/blob/8a88014287c7a01cd568067e5a557d0a2b2a051f/core/Cartridge.c#L432-L462
[ps-files]: https://github.com/libretro/prosystem-libretro/blob/8a88014287c7a01cd568067e5a557d0a2b2a051f/core/BupChip.c#L66-L102
[ps-command]: https://github.com/libretro/prosystem-libretro/blob/8a88014287c7a01cd568067e5a557d0a2b2a051f/core/BupChip.c#L116-L194
[ct]: https://github.com/libretro/prosystem-libretro/tree/8a88014287c7a01cd568067e5a557d0a2b2a051f/bupboop/coretone
[ps-frame]: https://github.com/libretro/prosystem-libretro/blob/8a88014287c7a01cd568067e5a557d0a2b2a051f/core/ProSystem.c#L65-L134
[ps-mix]: https://github.com/libretro/prosystem-libretro/blob/8a88014287c7a01cd568067e5a557d0a2b2a051f/core/libretro.c#L146-L241
[js]: https://github.com/raz0red/js7800/blob/2c1b91468a63dc56b6a2350c5dd3e585ed10dffe/src/js/prosystem/Cartridge.js#L617-L625
[a7800]: https://github.com/7800-devtools/a7800/tree/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/devices/bus/a7800
[mame]: https://github.com/mamedev/mame/tree/492ba87b59b1c76884736f05c209c36cf4d59270/src/devices/bus/a7800
[gd]: https://forums.atariage.com/topic/353011-homebrew-code-examples/
[gd-example]: https://github.com/RetroHQ/7800GD-Homebrew/blob/0ef62a554354c39d2a6647b7513b23c6729c4d6e/AudioStream.s
[gd-encoder]: https://github.com/RetroHQ/7800GD-AudioEncode/tree/e55371a49445e41f82f9dc21ad01ad7cf98c3f13
[a78]: https://7800.8bitdev.org/index.php/A78_Header_Specification
[gd-product]: https://www.retrohq.co.uk/products/atari-7800-gamedrive-flash-cartridge
[ps-license]: https://github.com/libretro/prosystem-libretro/blob/8a88014287c7a01cd568067e5a557d0a2b2a051f/core/BupChip.c#L7-L21
[js-license]: https://github.com/raz0red/js7800/blob/2c1b91468a63dc56b6a2350c5dd3e585ed10dffe/bupboop/BupChip.c#L7-L21
[ct-license]: https://github.com/libretro/prosystem-libretro/blob/8a88014287c7a01cd568067e5a557d0a2b2a051f/bupboop/License.txt
[a7800-license]: https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/devices/bus/a7800/rom.cpp#L1
[mame-license]: https://github.com/mamedev/mame/blob/492ba87b59b1c76884736f05c209c36cf4d59270/src/devices/bus/a7800/rom.cpp#L1
