# Mega Drive board mix profiles

This is the host schema's gain table. FM includes the DAC and stays at
100%. PSG percentages are rounded to the nearest whole percent from the
VA3 fundamental ratio divided by the recorded board's ratio. Each row
describes one stereo output and specimen. The ratio is left-channel FM
fundamental amplitude divided by the PSG fundamental amplitude near 1 kHz.
The hardware recordings are measured. Confidence in using one specimen to
represent its revision is `single-source` for every row. The [board mixer
specification](../../../crates/top-audio/src/lib.rs) gives the generator, signal windows and VA3 fit.

| Key | Profile | PSG % | FM/PSG | Output | Recording in MDFourier 2020 archive | Confidence |
|---|---|---:|---:|---|---|---|
| model1_va3 | Model 1 VA3 (US headphones) | 100 | 1.181 | Headphones | A-MD1UTVA3-M192.flac | single-source |
| model1_va1 | Model 1 VA1 (Japan) | 99 | 1.195 | Headphones | A-MD1JJVA1_M192.flac | single-source |
| model1_va2 | Model 1 VA2 (US) | 91 | 1.300 | Not stated | MJ-MD1UTVA2-LA.flac | single-source |
| model1_va6_jp | Model 1 VA6 (Japan) | 94 | 1.252 | Headphones | A-MD1JJVA6_M192.flac | single-source |
| model1_va6_us | Model 1 VA6 (US, Japan-built) | 99 | 1.188 | Headphones | A-MD1UJVA6-M192.flac | single-source |
| model1_va65 | Model 1 VA6.5 (US) | 95 | 1.244 | Not stated | MJ-MD1UJVA65-LA.flac | single-source |
| model1_va7 | Model 1 VA7 (US) | 93 | 1.274 | Not stated | MJ-MD1UJVA7-LA.flac | single-source |
| model2_va0 | Model 2 VA0 | 79 | 1.488 | Not stated | MJ-MD2UJVA0-LA.flac | single-source |
| model2_va1 | Model 2 VA1 | 80 | 1.474 | Not stated | MJ-MD2UTVA1-LA.flac | single-source |
| model2_va18 | Model 2 VA1.8 | 88 | 1.349 | AV | A-MD2UCVA18_M192.flac | single-source |
| model2_va23 | Model 2 VA2.3 | 70 | 1.681 | Not stated | MJ-MD2UHVA23-LA.flac | single-source |
| model2_va3 | Model 2 VA3 | 79 | 1.494 | Not stated | MJ-MD2UCVA3-LA.flac | single-source |
| model2_va4 | Model 2 VA4 | 92 | 1.289 | Not stated | MJ-MD2UCVA4-LA.flac | single-source |
| nomad | Nomad (headphones) | 82 | 1.446 | Headphones | A-NMUT_M192.flac | single-source |
| xeye | JVC X'Eye (DIN) | 79 | 1.495 | DIN | SCD/JVC_XEye-DIN.flac | single-source |
| cdx | Sega CDX (DIN) | 59 | 2.003 | DIN | SCD/Sega-CDX-DIN.flac | single-source |

[Published recordings, 14 June 2020](https://junkerhq.net/MDFourier/files/MDFourier-Genesis-SegaCD-Recordings-14062020.zip)
and [hardware and recording notes](https://junkerhq.net/MDFourier/mdfourier.html).
Taiwan-built US VA6 units gave 1.184 and 1.273. A second Model 2 VA1.8
recording gave 1.256. Model 3 VA1/VA2 recordings and the VA3 mono AV tap
combine both panned patches and cannot supply a directly comparable
single-patch stereo measurement.

**Output** is the connector the recording was taken from, where this
repository's spec states it. The [board mixer
specification](../../../crates/top-audio/src/lib.rs) names the headphone
output for the Model 1 VA1, VA3 and VA6 recordings and the AV output for
Model 2 VA1.8 (its baseline table and board notes); the Nomad, X'Eye and CDX
entries repeat the connector already given in their profile names. For the
eight `MJ-*` recordings (Model 1 VA2, VA6.5 and VA7; Model 2 VA0, VA1, VA2.3,
VA3 and VA4) the connector is **not stated** in this spec, and their file
names carry no connector word, so the column does not guess one. Headphone,
AV and line outputs of one board differ by more than a gain
([U-0134](../../unknowns/U-0134-md-board-headphone-vs-av-gain.md)), so each
of those eight percentages describes an unidentified stereo output of its
specimen. Identifying it against the board and connector table of the
hardware and recording notes linked above stays open under
[U-0007](../../unknowns/U-0007-md-analog-audio-per-board.md), which already
holds unit and connector variation.

The table gives the levels with **Board filter** off. With it on (the
default), each profile uses its [measured response and compensated PSG
percentage](../../../crates/top-audio/src/md/filter.rs). Custom starts with
the selected model and the current levels. Its filter model and volume
controls then work independently. Source enables, filtering and gains are
presentation settings under [ADR-0005](../../adr/0005-presentation-enhancement-integrity.md).

The machine restores the saved board and its history. Before the next
sample, the session applies the listener's current board just as it would
for a live edit. Integrity mode forces Model 1 VA3. When the effective
board matches the saved one, playback continues from the saved history.
A different board starts from its first input sample. Switching from a
preset to Custom with the same model and filter setting preserves history.

## Canonical MD output level

**Adopted for new machines.** At unity source gain, one signed nine-bit
channel step on a driven side contributes **316/15 PCM counts** in the
passband on either side of the crossover. FM and DAC share the ladder
discontinuity at the sign transition. Full scale is 32768 counts per side.
This is the discrete YM2612 reference level for the MD portion of the
mix. The preset rows above continue to set the relative PSG level.
[Reference derivation and captures](../../../crates/top-audio/src/lib.rs) (canonical MD output level).

| Decision | Adopted value | Confidence |
|---|---|---|
| DAC relative to a driven FM channel | Equal output for equal signed input code, including crossover and pan | `consensus`, [C7/C9 and reference comparison](../../../crates/top-audio/src/lib.rs) (canonical MD output level) |
| MD output reference | 2528/15 PCM counts per averaged YM2612 pin unit, or 79/15 times the previous MD scale | `single-source (BlastEm)` for the slope, Tower engineering choice for integer projection |
| PSG relative to FM | Preserve the VA3 fit and apply the selected preset percentage once | `hw-measured` for specimen ratios, `single-source` for the [model fit](../../../crates/top-audio/src/lib.rs) |

### Implementation and acceptance

1. In `top-audio`, apply 2528/15 to the reconstructed mean pin level.
   With the complete-frame areas from reference 649,
   the divisor also includes 24 and the captured slot count. For the MD
   PSG use 2,588,593/720,000 counts per filtered milli-level. Carry each
   rational product in signed 64-bit arithmetic, truncate each source
   toward zero once at its base conversion, then apply its existing integer
   percentage. Retain the full slot count under source mutes. Sum the
   stereo expansion inputs in their own units and saturate once per side.
   The standalone SMS/GG PSG mixer shares today's constants and needs its
   existing scale. Desktop master volume and the soft knee are downstream
   of canonical PCM. MD-family desktop makeup is unity; standalone Sega
   8-bit systems apply 79/15 to the complete board mix, matching the digital PSG slopes.
   At 100%, four full PSG channels yield 14378 counts before the soft knee at 26214.
   With the maximum additional YM2413 contribution (4080 milli-levels),
   the combined 8080 milli-level test reaches 29045 before limiting and
   28191 after it. These are synthetic bounds for the default mix.
2. Bind the new canonical projection to emulation/output compatibility
   (ADR-0005 §4). Preserve old File continuation with its old gain for
   **both** the raw-slot and the reference 649 complete-frame formats. Give a new
   File a way to retain the selected projection on subsequent saves, and
   distinguish the two levels in movie/netplay compatibility. Source
   percentage presets and host controls keep their existing semantics.
3. Exercise normal register writes on a cold VA3 with all stems enabled,
   PSG silent, both sides on and the other five FM channels at code zero.
   Expect stationary canonical L = R after settling. For DAC bytes
   `$00, $7F, $80, $81, $FF` the respective counts are
   **−5034, 316, 505, 547, 5856**. Test both enable/write orders for
   `$FF`, including a write while disabled followed by enable. At the
   chip/mixer boundary compare FM and substituted DAC at matching codes,
   including a panned-away side. Test FM code +255 and −256 through one
   channel (5877 and −5034). Key on four in-phase additive carriers on
   one channel to reach both clamps through normal registers. Check six
   aligned channels at the extrema (±32737 before expansion).
4. Hold one filtered PSG source at 1000 milli-levels and mute FM at the
   stem controls. Expect 3595 counts at 100% and 1797 at 50%. Repeat the
   published MDFourier 500 Hz and 1 kHz pair analysis, within 1% of the
   model's original ratios 1.166 and 1.182. Exercise a non-100% board
   preset and Custom separately. Drive MD plus expansion above and below
   each rail and verify cancellation before the final clamp. Remeasure the
   six-voice-plus-PSG headroom fixture, reporting peak, RMS and clipped
   count at the canonical and desktop taps. The previous reference 649 peak of 8346
   projects to about 43955 before saturation, so clipping is expected on
   this deliberately loud stimulus.
5. On NTSC and PAL compare complete 48 kHz stereo bytes in Play and Global
   Exact, including arbitrary split points, a partial native frame through
   save/load, old-format continuation, independent mutes and reset. The
   DAC plateaus must have zero settled AC. Use the demo's seconds 1–2 as
   a gain cross-check (about 249 counts AC standard deviation on the
   reference 649 signal at the new level). Synthetic inputs supply the exact tests.

The MACH v6 implementation retains the selected canonical projection as
state, separately from these host source controls. Exact acceptance,
legacy continuation, expansion overload and capture results are recorded
in MD reference-gain validation.
