---
system: ngcd
component: "CD-DA mute and transitions"
question: "How does each board route drive MUTE, what are the meanings of potential host control registers, and when do switching, pause/resume and access to a pre-emphasized disc affect audible output?"
impact: medium
filed_from: "YM2610 spec (the OPNB spec (`crates/top-opnb/src/lib.rs`), crates/top-opnb/src/lib.rs) on 2026-12-11"
---
# U-0751 — CD-DA mute, transition and de-emphasis

- **Question** — How does each board route drive MUTE, what are the meanings of potential host control registers, and when do switching, pause/resume and access to a pre-emphasized disc affect audible output?
- **Why it matters** — Start/stop discontinuities and reading music while uploads occur can alter both output and the BIOS meter's observations.
- **What the references say** — The [drive description](https://wiki.neogeodev.org/index.php/CD_drive) and [register map](https://wiki.neogeodev.org/index.php/Memory_mapped_registers) describe a MUTE line and status and speculate on $FF0017/$FF01FC/$FF01FE. The [front-loader schematic](https://wiki.neogeodev.org/images/e/ef/Cd-ana-2_audio_schem.png) has passive per-source summing. Geolith hard-gates audio on command/track state and resumes on a sector boundary. neocd_libretro obtains audio on the field boundary. MAME explicitly reports a loading/mute limitation and FBNeo checks decoder data mode before mixing. None of these establishes mute polarity, de-emphasis or a calibrated ramp on hardware. Single-source per observation. `ref: Geolith@b165a0d:src/geo_cd.c:492-567,983-1012,1759-1791,1827-1865`, `ref: neocd_libretro@b1e04c7:src/audio.cpp:59-85`, `ref: MAME@7713cf7:src/mame/snk/neogeocd.cpp:8-17`, `ref: FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:5283-5286`.
- **How it could be settled** — Use two patterned synthetic audio tracks and a data track, and a disc with and without pre-emphasis metadata. Record the CD DAC input, drive MUTE, $FF0167, meter registers, post-mixer left/right and a simultaneous YM marker through play, pause/resume, seeking and data transfer.
- **Current implementation choice** — Single emulated CD-DA cursor and gate at resolved drive state changes. Continue YM sources. Use zero outside valid audio and model no extra fader or de-emphasis pending evidence. Provisionally, latch the recognition mute when a valid `$30` selects audio on an audio-only disc with DECEN and WRRQ set. Keep the CD-DA meter and mix silent across decoder teardown and outstanding Play retries until Stop, Seek or Move to track. FBNeo's decoder-mode mix gate supports the choice (single-source (FBNeo)). The physical mute and gating, the phase of the first decoder completion, and whether a decoder-directed `$30` on an audio track of a mixed-mode disc should mute are open. See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) §1.4 (`crates/top-core/src/ngcd/drive.rs`).

## Protected sync during the audio-only probe

the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) §2.3 (`crates/top-core/src/ngcd/drive.rs`)
records the distinction between absent and misplaced sync. Sanyo's LC8950
& LC8951 Design Manual §12.7.1, p. 65 (**official** for that family)
describes repeated NOSYNC at decoder interrupts when detection is enabled
but there is no CD-ROM/CD-I data. The LC89515K and LC89513K sheets support
applying that rule to their protected-sync modes. A lack of input sync
alone is insufficient reason to suppress DECI.

**Remaining question.** When DECEN and WRRQ rise before Play, where does
the first internal boundary fall relative to the PCM stream on each board?
Which block first has valid HEAD, PT and status, and can a misplaced pattern
in the music retime it? The model uses each completed 588-pair frame of the
muted read, with no search inside the frame. It keeps the existing data
publication timing. Capture LRCK, serial data, SRAM writes and INT alongside
the BIOS reads of HEAD, STAT0 and STAT3 on a patterned audio disc. Compare
SYDEN alone with SYDEN + SYIEN, then shift a sync pattern through the input.

All three firmware traces end the probe with a Play retry after clearing
DECEN. Until a board capture identifies the mute control, treat another
Play within a muted read as a retry. Whether a new Play without an
intervening Stop, Seek or Move should be audible is **unknown**.
