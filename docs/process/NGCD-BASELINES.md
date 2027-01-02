<!-- SPDX-License-Identifier: MPL-2.0 -->
# NGCD baselines (NGCD-BASE0)

Neo Geo CD works and has users. Cuts that touch `top-lspc`, `top-opnb`,
`top-m68000`, `top-z80`, `top-core::ngcd` or shared Neo code (the M-NG
sharing cuts in particular) claim "NGCD unchanged" by pointing here. This page
defines what unchanged means and how to check it.

A cut that claims "NGCD unchanged" must pass every check below with no pinned
value edited. A cut that moves a value on purpose says so in its pull request,
names the reason, and re-pins in the same change.

## Layers

| Layer | Where | Needs private media |
|-------|-------|---------------------|
| Synthetic behaviour digests (trace, File, pixels, PCM, RAM) | `crates/top-core/src/ngcd/baseline_tests.rs` | no |
| Identity witness (table fingerprint, behaviour epoch, schema digest, File hash) | `crates/top-core/tests/standalone_ids.rs`: `ngcd_tables_files_and_probes`, `ngcd_file_digest`, `ngcd_state_identity_per_profile` | no |
| Existing fixture suites (boot and upload, DMA, CD, audio, options) | `crates/top-core/src/ngcd/*_tests.rs` | no |
| Legacy File load and board layout lock | `legacy_empty_board_file_preserves_phase_and_queued_tray_input`, `ngcd_board_v4_layout_is_locked` in `crates/top-core/src/ngcd/state.rs` | no |
| Sound-rig parity (strobe timing and bit-exact PCM) | `crates/top-core/tests/ngcd_music_l2.rs` | no |
| Firmware and board matrix (17 configurations) | `crates/top-content/src/firmware/ngcd.rs` test `explicit_system_image_board_matrix_is_seventeen_configurations` | no |
| Private media matrix | `docs/process/ngcd-private-matrix.tsv` | yes |

## Synthetic baselines

Run:

```sh
tools/ngcd-baseline.sh public
```

It runs, in order, `cargo test -p top-core --lib ngcd::`,
`cargo test -p top-core --test standalone_ids`,
`cargo test -p top-core --test ngcd_music_l2` and
`cargo test -p top-content ngcd`. Set `CARGO=top-cargo` to share a target
directory. The focused form for a change that stays inside the NGCD module is
`cargo test -p top-core --lib ngcd::tests::baseline_tests`.

`baseline_tests.rs` runs three synthetic fixtures and checks that changing
the table or subscribing to bus events preserves the results. Every digest
is `xxh64`:

- `baseline_mode1_volume_boot_and_uploads`: the authored Mode 1 volume, the
  guest IPL, every RAM-bank upload, the sound-bus release and entry to the
  user program at `$0122` (16 fields, Fast table).
- `baseline_video_dma_sound_and_reset`: one sprite, the program DMA, the
  sound-bus handshake, a YM timer, a Z80 NMI and a host reset (4 fields,
  Exact table). It carries the LSPC picture.
- `baseline_opnb_sound_rig_parity_program`: FM, SSG and ADPCM-A programmed by
  a Z80 guest (32 output pairs, Exact table).
- `baseline_table_kinds_agree_on_state_and_output`: Fast, Exact and Audit
  must agree on the File, picture, PCM and RAM digests.
- `baseline_bus_telemetry_observes_and_perturbs_nothing`: the video fixture
  must produce the same five digests with bus telemetry enabled and disabled.

Each fixture records five values. The three `file` pins live together in
`baseline_file_digests`, apart from the behaviour digests:

| Field | Covers |
|-------|--------|
| `trace` | Every bus event, applied effect, reservation and instruction probe, in order |
| `file` | The portable File saved at the final cut |
| `video` | The retained 320x224 pixels |
| `pcm` | The 48 kHz stereo frames published during the run |
| `ram` | The five RAM banks |

The File pins in `baseline_file_digests` and `ngcd_file_digest` cover NGCD
behaviour epoch 14. Epoch 12 introduced replicated palette byte writes
(#269). Epoch 13 saves the timer-stop latch in the shared LSPC v2 chunk
(#975). The trace, video, PCM and RAM pins stayed the same across the
File refresh (#1263). CDZ alone advances to epoch 14 for the data Resume
phase (#5165). The start of every data stream then changed on all boards
(#5463): epoch 14, and 15 on the CDZ. The File fixtures use front and early
top boards, so their pins are at epoch 14. The four-profile identity witness
covers both epochs.

The `file` digest also moves with any savestate identity bump (chunk version,
schema digest, behaviour epoch). When it moves alone, check that `trace`,
`video`, `pcm` and `ram` stayed put, then re-pin `file`. The `trace` digest
formats every observed record with `Debug`, so adding a field or a variant to
`Event`, `Apply`, `Reservation` or `ProbeEvent` also moves it. Say so in the
pull request when that is the only cause.

The identity witness in `standalone_ids.rs` pins, for a small idle program on
EarlyTop/Japan: the NGCD table fingerprint, the Fast/Exact/Audit trace digest
and the File hash. It also pins `ngcd_state_identity()` (configuration
fingerprint, behaviour epoch, schema digest) for four board and region
profiles. Savestate identity is append-only: an intentional change follows the
rules in `AGENTS.md` (bump the chunk version or epoch, update `schemas/*.lock`)
and re-pins here.

## Private media matrix

Nothing from the private corpus is committed. The matrix lists media by SHA-1
and pins the outputs of `top-run --ngcd`.

Rerun it with a release `top-run` and directories that hold the files (the
script finds them by SHA-1, so file names do not matter):

```sh
cargo build -p top-run --release
TOP_RUN=target/release/top-run \
TOP_NGCD_BIOS_DIR=/path/to/bios \
TOP_NGCD_DISC_DIR=/path/to/discs \
  tools/ngcd-baseline.sh private
```

Use real files, not symlinks: the cue loader refuses a symlink that leaves the
cue directory. It prints `OK`, `DIFF` or `SKIP` per row and exits non-zero on a `DIFF`. A
`SKIP` means an input was absent or the row has no captured baseline.
Add `--print` to emit fresh rows for
`docs/process/ngcd-private-matrix.tsv`. Each row pins the SHA-1 of the whole
`top-run` stdout (every field's video and audio digest) and its last line.
The full run takes about six minutes.

### Firmware

Zoom ROM (every configuration): `5992277debadeb64d1c1c64b0a92d9293eaf7e4a`
(`000-lo.lo`, 128 KiB).

The 17 configurations are every system image the catalogue admits on every
board as an explicit board choice (the late-top rows run the early-top stock
ROM, which the catalogue allows only as an explicit override). Each
configuration reaches the empty CD player. The catalogue test above fails if
the set changes. The run length is 1,800 fields, past the latest player
entry observed (field 1,343, Universe BIOS CD 3.3).

| # | System image SHA-1 | Image | Board | Captured |
|---|--------------------|-------|-------|----------|
| 1 | `53bc1f283cdf00fa2efbb79f2e36d4c8038d743a` | FRONT-SP1 (`front-sp1.bin`) | front | yes |
| 2 | `a5f4a7a627b3083c979f6ebe1fabc5d2df6d083b` | FRONT-SP1 alias (`neocd_f.rom`) | front | yes |
| 3 | `235f4d1d74364415910f73c10ae5482d90b4274f` | TOP-SP1 (`top-sp1.bin`) | top | yes |
| 4 | `235f4d1d74364415910f73c10ae5482d90b4274f` | TOP-SP1 | late-top | yes |
| 5 | `cc92b54a18a8bff6e595aabe8e5c360ba9e62eb5` | TOP-SP1 alias (`neocd_t.rom`) | top | yes |
| 6 | `cc92b54a18a8bff6e595aabe8e5c360ba9e62eb5` | TOP-SP1 alias | late-top | yes |
| 7 | `7bb26d1e5d1e930515219cb18bcde5b7b23e2eda` | TOP-SPD (`neocd.bin`) | cdz | yes |
| 8 | `b0f1c4fa8d4492a04431805f6537138b842b549f` | TOP-SPD alias (`neocd_z.rom`) | cdz | yes |
| 9 | `5158b728e62b391fb69493743dcf7abbc62abc82` | Universe BIOS CD 3.2 | cdz | no |
| 10 | `5142f205912869b673a71480c5828b1eaed782a8` | Universe BIOS CD 3.3 | front | yes |
| 11 | `5142f205912869b673a71480c5828b1eaed782a8` | Universe BIOS CD 3.3 | top | yes |
| 12 | `5142f205912869b673a71480c5828b1eaed782a8` | Universe BIOS CD 3.3 | late-top | yes |
| 13 | `5142f205912869b673a71480c5828b1eaed782a8` | Universe BIOS CD 3.3 | cdz | yes |
| 14 | `4a94719ee5d0e3f2b981498f70efc1b8f1cef325` | SMKDan front 0.07b | front | yes |
| 15 | `19729b51bdab60c42aafef6e20ea9234c7eb8410` | SMKDan top 0.07b | top | yes |
| 16 | `6a947457031dd3a702a296862446d7485aa89dbb` | SMKDan CDZ 0.07b | cdz | yes |
| 17 | `58f966724778d56c9c099c452e33e2264b5e1c0e` | Top prototype v0.02 | top | no |

Rows 9 and 17 were not captured: their images are not in the inspected
inventory. They are listed in the TSV with output `-`, and the script skips
them. Capture them with `--print` when the images are reachable, and replace
the `-` fields in the same change. Rows 1, 3 and 4 were first captured on
2027-01-02. Each gives the same output as the alias of its image (rows 2, 5
and 6).

Last check: 2027-01-02, `9d8901632d` (epochs 14 and 15, #5463). All 15 rows
that had a pin and were run gave the same output. The FMV sample was not run:
its built disc was not available.

### Discs

| Disc | SHA-1 of the file given to `top-run` | Notes |
|------|--------------------------------------|-------|
| Puzzle Bobble ~ Bust-A-Move (Japan) (En,Ja), Redump CHD | `78df1c90a4f43b668a64286367214311515ec8ec` | Rows for front, top and CDZ, 3,000 fields |
| Neo Geo CD FMV sample (`dist/neo-geo-cd-fmv.cue`) | `43f1aaf03ba23d540bf3b888d01f928dc2cd81f6` | Companion `neo-geo-cd-fmv.bin`: `1b84262939066af9d5ba84df6c2b3122a11755c4`. Public repository `neo-geo-cd-fmv-public`. CDZ, 7,300 fields |

Observed when the baseline was captured (single-source, Tower of Power
headless trace with the stock TOP-SPD image `7bb26d1e…`, Native speed,
protection Off, CDZ):

- Puzzle Bobble reaches the user program at field 1,452 after 1,221 decoded
  sectors, with no rejected DMA. On the front and top boards, with no input,
  it is still in the CD player at field 3,000 (44 sectors decoded). That is
  the pinned behaviour, not a claim about hardware.
- The FMV sample reaches the user program at field 1,241 after 872 decoded
  sectors, with no rejected DMA, and runs to field 7,300 (past frame 1,800 of a
  15 fps stream at about 60 fields per second).

Not captured: the full owner FMV reel (`neogeocd-video-demo`). It needs private
MP4 inputs to build, and no built disc was available. Add it as a `disc` row
when it exists.

## Rules for later cuts

1. Run `tools/ngcd-baseline.sh public` when the cut touches the crates listed
   at the top.
2. Run the private matrix when the cut changes anything the guest can see
   (timing, bus, LSPC, OPNB, CD path). A sharing cut that only moves code runs
   the public layer and the matrix rows it can reach.
3. Do not re-pin to make a failure go away. A pinned value moves only for a
   change that means to move it.
4. Reference this page and issue #833 in the pull request ("NGCD unchanged:
   baselines identical").
