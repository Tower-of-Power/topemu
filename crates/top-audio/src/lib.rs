// SPDX-License-Identifier: MPL-2.0
//! Integer board audio projection onto the ADR-0005 sample grid.
//!
//! # PSG mixing
//!
//! The Mega Drive mixer uses the US Model 1 VA3 headphone recording as
//! its midband target for discrete YM2612 and Sega PSG. The PSG feeds a
//! mono stem, with its DAC profile independent of the selected board mix
//! \[1]\[2]. FM, mono PSG, stereo Mega CD audio and stereo 32X PWM remain
//! individually routed. An absent expansion supplies zero. Board
//! profiles may describe source gains, pre-mix and output filters,
//! mix stages and output gains, with bypass for comparison (model
//! interface, U-0007). The PSG low-pass and fractional sample timing
//! follow the canonical audio projection \[2].
//!
//! ## Baseline relative level
//!
//! The ratios are left-channel FM fundamental divided by left-channel
//! PSG fundamental using the same recording gain. The FM patch is panned
//! left, a different piano patch plays on the right, and the isolated
//! PSG tone is mono at attenuation 0. Pairing close frequencies reduces
//! output-filter sensitivity. Recording rows are hw-measured for the
//! named specimens \[3]. Projection ratios use the original PCM units.
//!
//! | Recording or projection | 506 Hz / 502 Hz | 1012 Hz / 1008 Hz | 1517 Hz / 1512 Hz |
//! |---|---:|---:|---:|
//! | A-MD1UTVA3-M192, US Model 1 VA3 headphones | 1.168 | 1.181 | 1.231 |
//! | A-MD1JJVA6_M192, JP Model 1 VA6 headphones | 1.238 | 1.252 | 1.296 |
//! | A-MD2UCVA18_M192, US Model 2 VA1.8 AV | 1.288 | 1.349 | 1.393 |
//! | Development FM ×32, former PSG 32767/4000 | 0.0972 | 0.0985 | 0.0980 |
//! | Same FM, PSG 32767/48000 | 1.166 | 1.182 | 1.176 |
//!
//! See [`MdAudioMix::VA3`] for the measurement and fit. The board mix
//! profiles \[2] also supply the host schema's gain table.
//!
//! ## Board levels, filters and outputs
//!
//! - GPGX uses its own PSG units and 1.5× preamp for VA4 MD1
//!   (`core/sound/psg.c:47–50`). ares uses gain 0.625 on the four-channel
//!   average after selecting a 20 Hz high-pass and 2840 Hz low-pass
//!   (`ares/md/vdp/psg.cpp:4–8,17–32`). These are single-source model
//!   tunings in different gain domains \[5]\[6]. A `SpritesMind` estimate gives
//!   0.0431/1.0/0.0468 without a reproducible revision, load or reference-node
//!   derivation (single-source \[7]). Remaining calibration is U-0007.
//! - Sega's PAL-G audio check specifies a stereo headphone output and
//!   slider (official \[8]). `MDFourier` compares VA3 stereo headphones
//!   with mono AV (§5.2), Nomad headphones with AV (§5.7), and CDX
//!   headphones with line (§5.10), hw-measured for the tested units
//!   and settings \[3]. The responses require connector-specific transfer
//!   functions beyond a gain difference. Compare matched board, connector,
//!   settings and capture procedure, and sweep gain and clipping under
//!   known loads (U-0134).
//! - The 32X service manual distinguishes PWM from the adapter output
//!   path in its block diagram and audio circuitry (official \[9]).
//!   The user manual treats the external mixing cable as an output/setup
//!   choice (official \[10]). `MDFourier` §5.14 finds different CD-DA
//!   responses on VA3 and Model 2 VA1.8 (hw-measured for those two
//!   configurations \[3]). Identify the measured connector and setup.
//!   To compare expansion gains and responses, isolate CD-DA, PCM and PWM
//!   per connector with MD audio silenced (U-0007).
//!
//! ## Board mix preset gains
//!
//! Host-schema gain table \[2\]. FM includes the DAC and stays at 100%;
//! PSG percentages are rounded to the nearest whole percent from the VA3
//! fundamental ratio divided by the recorded board's ratio. Each row is
//! one stereo output and specimen; the ratio is left-channel FM
//! fundamental divided by PSG fundamental near 1 kHz. Recordings are
//! `hw-measured`; confidence in using one specimen to represent its
//! revision is `single-source` for every row. Taiwan-built US VA6 units
//! gave 1.184 and 1.273; a second Model 2 VA1.8 gave 1.256; Model 3
//! VA1/VA2 recordings and the VA3 mono AV tap combine both panned patches
//! and cannot supply a directly comparable single-patch measurement.
//! All presets apply relative levels only (chip ladder transfer,
//! board filters and absolute DAC-to-jack calibration are separate
//! fields); Custom begins with the selected preset's gains; source
//! enables and gain choices are presentation settings.
//!
//! ```text
//! Key           Profile                       PSG%  FM/PSG  Output      MDFourier recording
//! model1_va3    Model 1 VA3 (US headphones)    100  1.181   headphones  A-MD1UTVA3-M192.flac
//! model1_va1    Model 1 VA1 (Japan)             99  1.195   headphones  A-MD1JJVA1_M192.flac
//! model1_va2    Model 1 VA2 (US)                91  1.300   not stated  MJ-MD1UTVA2-LA.flac
//! model1_va6_jp Model 1 VA6 (Japan)             94  1.252   headphones  A-MD1JJVA6_M192.flac
//! model1_va6_us Model 1 VA6 (US, Japan-built)   99  1.188   headphones  A-MD1UJVA6-M192.flac
//! model1_va65   Model 1 VA6.5 (US)              95  1.244   not stated  MJ-MD1UJVA65-LA.flac
//! model1_va7    Model 1 VA7 (US)                93  1.274   not stated  MJ-MD1UJVA7-LA.flac
//! model2_va0    Model 2 VA0                     79  1.488   not stated  MJ-MD2UJVA0-LA.flac
//! model2_va1    Model 2 VA1                     80  1.474   not stated  MJ-MD2UTVA1-LA.flac
//! model2_va18   Model 2 VA1.8                   88  1.349   AV          A-MD2UCVA18_M192.flac
//! model2_va23   Model 2 VA2.3                   70  1.681   not stated  MJ-MD2UHVA23-LA.flac
//! model2_va3    Model 2 VA3                     79  1.494   not stated  MJ-MD2UCVA3-LA.flac
//! model2_va4    Model 2 VA4                     92  1.289   not stated  MJ-MD2UCVA4-LA.flac
//! nomad         Nomad (headphones)              82  1.446   headphones  A-NMUT_M192.flac
//! xeye          JVC X'Eye (DIN)                 79  1.495   DIN         SCD/JVC_XEye-DIN.flac
//! cdx           Sega CDX (DIN)                  59  2.003   DIN         SCD/Sega-CDX-DIN.flac
//! ```
//!
//! Recordings: [2020 archive](https://junkerhq.net/MDFourier/files/MDFourier-Genesis-SegaCD-Recordings-14062020.zip)
//! and [hardware/recording notes](https://junkerhq.net/MDFourier/mdfourier.html)
//! \[3\]. Note: `crates/top-session` still parses this preset table from
//! the retained `docs/specs/md/audio-mix-profiles.md` via `include_str!`;
//! keep the two in sync.
//!
//! Output is the connector each recording was taken from, where this
//! header states it: headphones for the Model 1 VA1, VA3 and VA6 captures
//! and AV for Model 2 VA1.8 (baseline table and board notes), and the
//! connector already given in the profile name for the Nomad and the two
//! DIN rows. For the eight `MJ-*` recordings it is not stated here and
//! their file names carry no connector word, so the column does not guess.
//! Headphone, AV and line outputs differ by more than a gain (U-0134), so
//! each of those eight percentages describes an unidentified stereo output
//! of its specimen until it is identified against the `MDFourier` board and
//! connector table \[3\] (U-0007).
//!
//! ## Canonical MD output level
//!
//! **Adopted for new machines.** At unity source gain, one signed nine-bit
//! channel step on a driven side contributes **316/15 PCM counts** in the
//! passband on either side of the crossover. FM and DAC share the ladder
//! discontinuity at the sign transition. Full scale is 32768 counts per
//! side. This is the discrete YM2612 reference level for the MD portion
//! of the mix; the preset rows above set the relative PSG level.
//!
//! ```text
//! Decision                        Adopted value                                  Confidence
//! DAC vs a driven FM channel      Equal output for equal signed input code,      consensus
//!                                 including crossover and pan
//! MD output reference             2528/15 PCM counts per averaged YM2612 pin     single-source (BlastEm) slope,
//!                                 unit (79/15 x the previous MD scale)            Tower integer projection
//! PSG relative to FM              Preserve VA3 fit, apply preset % once          hw-measured specimen ratios,
//!                                                                                 single-source model fit
//! ```
//!
//! A DAC sample occupies one FM channel's output range (`consensus`):
//! with DAC bit 0 clear each byte increment is two signed nine-bit codes
//! (64 units in 14-bit working representation, one channel code = 32
//! working units); DAC `$FF` is +254 and a saturated FM channel +255,
//! through the same per-side transfer. For a panned-on discrete YM2612
//! cell, summing its four pin slots gives 3×(code+4) at nonnegative codes
//! and 3×(code−3) at negative codes; dividing the six-cell sum by 24
//! gives a mean pin slope of 1/8 per channel code away from crossover. A
//! zero-code chip still drives a positive pedestal.
//!
//! ### Reference outputs
//!
//! Each number is **one stereo side**, all six voices enabled and panned
//! on, five at code zero, PSG silent, unity host controls. The DAC column
//! uses an enable **followed by** a data write; the FM column uses the
//! positive channel ceiling a saturated additive patch can hold. Levels
//! include idle pedestals — subtract the idle column to compare
//! excursions. Percentages use 32768 as full scale. Each exact software
//! transfer is `single-source`.
//!
//! ```text
//! Path / observation point            All zero  DAC FF              Full-scale FM (1 ch)   Six FM at limits, per side
//! BlastEm 1.0.0 VA3, pre host LP      438       5789 (17.67%)       5810 (17.73%)          -32736..+32670 (additive clamp)
//! GPGX discrete default, pre-blip     768       8896 (27.15%)       8959 (27.34%)          -49728..+49914 pre-limit
//! ares chip return                    768       8896 (27.15%)       8928 (27.25%)          -49728..+49728 pre-saturation
//! ares settled stream                 ~543      ~6290 (19.20%)      ~6313 (19.27%)         chip saturation precedes filters
//! Tower complete-frame, reference 649 96        1112 (3.39%)        1116 (3.41%)           -6216..+6216
//! Tower adopted MD projection         505       5856 (17.87%)       5877 (17.94%)          -32737..+32737
//! ```
//!
//! - **`BlastEm` 1.0.0** \[11\] clears the low five working bits of each
//!   carrier; multi-carrier sums limit to −8176…+8160 (intermediate limits
//!   on three/four-carrier routes), a single carrier reaches −8192, DAC
//!   gives −8192…+8128. The discrete model adds sign-dependent ±112
//!   working-unit offset, scales each enabled side by 79/120 truncated,
//!   sums six voices; a masked side retains a sign pedestal and 1/60
//!   leakage; the clean variant uses zero offset and 2/3 gain. `BlastEm`'s
//!   PSG adds unipolar channels, max swing 2340 counts each (32767/14
//!   truncated); source/master gains default 0 dB; default 3390 Hz
//!   first-order low-pass passes DC with small direction-dependent
//!   integer settling error; linear interpolation and normalized float
//!   mix precede host clipping/signed-16 recording. Six coincident −8192
//!   single-carrier extrema would sum to −32796 before narrowing; Tower's
//!   final saturation follows ADR-0005.
//! - **Genesis Plus GX** \[12\], libretro default discrete core, quantizes
//!   carriers to multiples of 32 and clamps the channel to −8192…+8191
//!   (positive overload can exceed +8160 by 31). Panned-on channels add
//!   +128/−96 by sign, masked channels contribute ±128; DAC shares this
//!   path; FM preamp 100%; a PSG edge spans 2800×150% = 4200 counts at max
//!   volume. Mixed deltas enter the blip resampler, output clamps to
//!   signed 16 and removes DC (decay ~1/512 per output sample), so a held
//!   FF settles to zero while a passband FM peak depends on waveform; the
//!   libretro low-pass defaults off. Its optional Nuked discrete core sums
//!   the 24 pin slots ×11: idle 792, FF 9174 (28.00%), positive FM 9207
//!   (28.10%), six-channel extrema ±51282 before blip.
//! - **ares** \[13\] quantizes carriers, clamps the channel to signed
//!   14 bits, then clears the low five bits including positive overload;
//!   DAC is 64 working units per byte step; per-side sign offsets match
//!   GPGX's default discrete path. It saturates the six-voice sum to
//!   signed 16 *before* stream filtering and divides by 32768; mono PSG
//!   spans 5120 counts per channel (0.625/4 full scale) before filtering.
//!   Both streams request 20 Hz high-pass and 2840 Hz low-pass; at the
//!   pinned revision the first-order high-pass has finite DC gain
//!   (1+b)/(1−b), b ≈ −0.171573 at the YM rate, a ≈0.707107 multiplier
//!   explaining 8896 → 6290; the low-pass has unity DC gain. Desktop sums
//!   streams, then master volume, clipping and balance.
//!
//! #### Controlled check of the Aero Fighters 2 finding
//!
//! In `BlastEm`'s official 1.0.0 Linux binary (NTSC md1va3, default 48 kHz
//! stereo recorder), an authored test panned CH6 to both sides, wrote FF
//! while disabled, enabled DAC, then held bytes 80, FF, 81, 7F, 00, 80 in
//! turn (~0.43 s per level): initial/final settled values 435, plateaus
//! **435, 5786, 480, 250, −5101, 435** per side, and the disabled write
//! never reached the channel output. (Reference 649's constant stimulus
//! stops after enable, explaining its 435; a VGM records writes even when
//! gated.) A separate one-channel FM check (algorithm 7, four in-phase
//! carriers, MUL 1, TL 0, AR 31, no decay, block 2, FNUM 128, stereo pan)
//! gave seconds 1–2 min/max −5091/+5807 vs −5091/+5810 before the integer
//! low-pass. Both are software observations on the release binary.
//! The enabled-FF excursion above midpoint is 5351 counts in `BlastEm` and
//! 1016 in reference 649 Tower (ratio **5.267**, matching slopes
//! 32×79/120 = 21.0667 vs 32×3/24 = 4 PCM counts per nine-bit step; at
//! midpoint Tower averages six positive pedestals to 96, FF adds
//! 254×4 = 1016 for 1112). ares predicts ~22.63 after stream gain (5.66×
//! Tower). For the demo's DAC music (mean per channel over frames
//! [48000,96000) subtracted), AC standard deviations are 48.70 in the old
//! Tower capture, **47.23** after complete-frame reconstruction, 244.78
//! in `BlastEm` and 265.35 in ares (ratios 5.18 and 5.62 to the
//! reconstruction; a residual is allowed for different resamplers/passband
//! responses). Reference 649 also matched the first 218,061 DAC bytes
//! between Tower and `BlastEm`. The gap is Tower's former absolute MD
//! projection (an explicit ×32 pin-average software choice, single 100%
//! gain after averaging at VA3, DC-passing FM path, FM/PSG ratio fixing
//! only relative midband balance): adopt the `BlastEm` slope above,
//! retaining the die-derived transfer including the disabled-DAC latch
//! and sign pedestals. Tower's DAC register is in `top-opn2` registers,
//! its pin transfer in `top-opn2` synthesis.
//!
//! ### Board audio paths
//!
//! Factory FM family per board is in the `top-opn2` crate header. Analogue
//! paths (provenance: factory preset binds chip to board; schematic gives
//! topology/nominal values; an `MDFourier` recording gives an empirical
//! response for one unit/jack; keep levels visible and expose chip-only
//! output until characterized) \[3\]\[10\]:
//!
//! - Model 1 VA0/VA2/VA5: early/later analogue families; await
//!   component-level fits and controlled stock sweeps (published level
//!   and preamp clipping vary with signal/volume for VA2).
//! - VA1 (Japan): stock headphone sweep A-MD1JJVA1; compare to US VA3
//!   headphone via `MDFourier` §5.1. VA3: separate stereo headphone and
//!   mono AV fits (A-MD1UTVA3, A-MD1UTVA3-AV; AV ~3 dB higher near 30 Hz,
//!   <1 dB difference above 17 kHz after alignment).
//! - VA4 (PAL-G) and VA6.5: PAL-G service drawing/parts list (5.6 nF C45/
//!   C48 on VA4; VA6.5 has its own schematic/parts coverage). VA6 (JP/US
//!   headphone captures): close to VA3, ~0.4 dB relative FM/PSG difference
//!   in the cited comparison. VA7: its own mix path.
//! - PAL-G VA4/VA6.5 main boards: MOL/MOR each see a 2.2 kΩ shunt at the
//!   pin before AC coupling; FM/PSG/expansion feed the CXA1034 equalizer;
//!   headphone volume/coupling separate; two 10 kΩ taps feed an LM358
//!   inverting mono summer (33 kΩ feedback, ideal tap gain −3.3; actual
//!   pin-to-jack gain includes mix impedances and later stages); 10 µF
//!   coupling into CXA1145 audio and 10 µF from its output to the DIN pin.
//!   Headphone load is part of the coupling response; other amp/load
//!   combinations still require evidence.
//! - Model 2 VA0/VA1 (FC1004): drawings show two LM324s, separate MOL/MOR
//!   and PSG inputs, FM prefilter, mono/stereo AV (C20/C22 = 5.6 nF,
//!   C21/C23 = 1.0 nF in the initial stereo LM324 network; derive transfers
//!   from the complete regional sheet). VA1.8 (FC1004/FF1004): stock AV
//!   sweep A-MD2UCVA18 rises midrange vs VA3 headphone, ~−6 dB above
//!   10 kHz, PSG dips after ~14 kHz (relative to the aligned reference).
//!   VA2/VA2.3 (discrete YM2612): preserve the discrete pin transfer; no
//!   calibrated output transfer found. VA3 (FC1004/FF1004, IC9 BA8186):
//!   separate FM input filters, PSG and CD/ROM inputs into the IC9 mix
//!   filter; sheet 3-2 shows 0.1 µF series at FMIN inputs, 1.2 nF LPF pin
//!   to reference, 5.6 nF LFB→LPOUT per side, 1.8 nF around each mix LP;
//!   stereo 10 µF series + 100 pF shunts; mono coupling CE11 220 µF with
//!   MB3514 or 10 µF with CXA1145/KA2195 (US VA3 nominal values; internal
//!   impedances/gains/clipping require BA8186 evidence or per-input
//!   measurement). VA4 (FJ3002): distinct AV profile, no calibrated
//!   transfer. Genesis 3 VA1/VA2 (FJ3002/FQ8007): factory mono AV, stereo
//!   mod is a different path. Nomad (FF1004): headphone/AV spectra closely
//!   agree above 100 Hz, AV ~3 dB higher below 40 Hz, steeper FM rolloff
//!   than MD2 VA1.8 in AV comparison; internal speaker open.
//! - Empirical profiles: stimulate FM L/R, PSG and external inputs
//!   separately; derive per-input/output responses from known stimulus +
//!   recording, keeping absolute gain in the calibration; fit LF coupling
//!   and upper-band response, validate on held-out tones with jack/load
//!   recorded. A recording-derived profile must divide out its known pin
//!   model's linear response before composing with the pin stream; apply
//!   verified clipping/leakage with relative input level and volume in
//!   the profile. Phase, clipping, absolute PSG/CD/32X mix gains and
//!   exact cutoff/pole sets remain partially unknown (U-0007).
//!
//! ### Implementation and acceptance
//!
//! 1. In `top-audio`, apply 2528/15 to the reconstructed mean pin level
//!    (with complete-frame areas the divisor also includes 24 and the
//!    captured slot count; MD PSG 2,588,593/720,000 counts per filtered
//!    milli-level). Carry each rational product in signed 64-bit, truncate
//!    each source toward zero once at its base conversion, then apply its
//!    existing integer percentage; retain the full slot count under source
//!    mutes; sum stereo expansion inputs in their own units and saturate
//!    once per side. Standalone PSG boards use [`PsgMixer`] with their
//!    own digital full scale. Both families use unity desktop gain at
//!    100% before the host soft knee.
//! 2. Bind the canonical projection to emulation/output compatibility
//!    (ADR-0005 §4). Preserve old File continuation with its old gain for
//!    both raw-slot and reference-649 complete-frame formats; a new File
//!    retains the selected projection on subsequent saves; distinguish
//!    the two levels in movie/netplay compatibility. Preset percentages
//!    and host controls keep existing semantics. The MACH v6
//!    implementation retains the selected projection as state, separately
//!    from host source controls.
//! 3. Cold VA3, all stems enabled, PSG silent, both sides on, other five
//!    FM channels at code zero: expect stationary canonical L = R after
//!    settling. DAC bytes `$00,$7F,$80,$81,$FF` give **−5034, 316, 505,
//!    547, 5856**. Test both enable/write orders for `$FF` (including
//!    write-while-disabled then enable). At the chip/mixer boundary
//!    compare FM and substituted DAC at matching codes including a
//!    panned-away side; FM code +255/−256 through one channel (5877/
//!    −5034); key on four in-phase additive carriers to reach both clamps
//!    through normal registers; six aligned channels at the extrema
//!    (±32737 before expansion).
//! 4. One filtered PSG source at 1000 milli-levels, FM muted at stem
//!    controls: expect 3595 counts at 100%, 1797 at 50%. Repeat the
//!    `MDFourier` 500 Hz/1 kHz pair analysis within 1% of the model's
//!    original ratios 1.166/1.182; exercise a non-100% preset and Custom
//!    separately; drive MD + expansion above/below each rail and verify
//!    cancellation before the final clamp; remeasure the
//!    six-voice-plus-PSG headroom fixture (peak, RMS, clipped count at
//!    canonical and desktop taps — the reference-649 peak of 8346 projects
//!    to ~43955 before saturation, so clipping is expected on that loud
//!    stimulus).
//! 5. NTSC and PAL: compare complete 48 kHz stereo bytes in Play and
//!    Global Exact, including arbitrary split points, a partial native
//!    frame through save/load, old-format continuation, independent
//!    mutes and reset. DAC plateaus must have zero settled AC. Use the
//!    demo's seconds 1–2 as a gain cross-check (~249 counts AC std on the
//!    reference-649 signal at the new level). Synthetic inputs supply the
//!    exact tests.
//!
//! ## Known unknowns
//!
//! - [U-0007] — Board and per-source routing, gain, DC coupling, load and broadband transfer.
//! - [U-0134] — Absolute gain and clipping at the headphone and AV outputs under known loads.
//!
//! ## References
//!
//! 1. Tower of Power, [Sega PSG device][device], including the MD board population survey.
//! 2. Tower of Power, [ADR-0005 §4][canonical] and [MD board mix profiles][profiles].
//! 3. `MDFourier` project, [measurement report §5](https://junkerhq.net/MDFourier/files/mdfourier.pdf),
//!    [board and connector identification, Table 5.1](https://junkerhq.net/MDFourier/mdfourier.html),
//!    [2020-06-14 MD/Sega CD recording set](https://junkerhq.net/MDFourier/)
//!    and [recording archive](https://junkerhq.net/MDFourier/files/MDFourier-Genesis-SegaCD-Recordings-14062020.zip).
//! 4. Artemio Urbina, [240p Test Suite generator, 2020-06-14 tree at 5f55ddaa9daa](https://github.com/ArtemioUrbina/240pTestSuite/blob/5f55ddaa9daafef48aded7b09dd98102657bc44b/240psuite/Genesis/240p/mdfourier.c).
//! 5. Eke-Eke, [Genesis Plus GX at 2499cd3e3d](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d).
//! 6. ares authors, [ares at 1875ec6ec4](https://github.com/ares-emulator/ares/tree/1875ec6ec4).
//! 7. `SpritesMind` contributors, [schematic gain estimate](https://gendev.spritesmind.net/forum/viewtopic.php?p=10975).
//! 8. Sega, [PAL-G maintenance manual, audio check](https://gamesx.com/files/Mega_Drive_Maintenance_Manual_-_PAL-G%2C_August%2C_1992%2C_Rev._A.pdf).
//! 9. Sega, [32X service manual No. 012](https://segaretro.org/images/b/bd/Genesis32XUSManual.pdf).
//! 10. Sega, [32X user manual, audio connections](https://manualzz.com/doc/6987801/sega-genesis-32x-system-video-game-user-manual).
//! 11. Michael Pavone, [BlastEm 1.0.0 ym2612.c at 2b2a182f4522](https://www.retrodev.com/repos/blastem/file/2b2a182f4522/ym2612.c),
//!     [ym_common.c](https://www.retrodev.com/repos/blastem/file/2b2a182f4522/ym_common.c),
//!     [psg.c](https://www.retrodev.com/repos/blastem/file/2b2a182f4522/psg.c) and
//!     [renderer](https://www.retrodev.com/repos/blastem/file/2b2a182f4522/render_audio.c);
//!     Sega board-path schematic facts are ref. \[10\] of the `top-opn2`
//!     header.
//! 12. Eke-Eke, [Genesis Plus GX at 2499cd3e3d](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0),
//!     `core/sound/ym2612.c`, `sound.c`, `psg.c`, `blip_buf.c` and libretro options.
//! 13. ares authors, [ares at b80f67d38312648d197762121c3a27b02c0887db](https://github.com/ares-emulator/ares/blob/b80f67d38312648d197762121c3a27b02c0887db/ares/component/audio/ym2612/ym2612.cpp#L125-L150),
//!     `md/opn2/opn2.cpp`, `md/vdp/psg.cpp`, `nall/dsp/iir/one-pole.hpp` and desktop output.
//!     The inspected chip/stream/filter files are identical at archived reference
//!     `f14ca4059b78`.
//! 14. Tower of Power, `top-opn2` crate header (pin transfer, DAC register) and
//!     reference 649 MD mixer (complete-frame reconstruction levels).
//!
//! [device]: archived source
//! [canonical]: archived source
//! [profiles]: archived source
//! [U-0007]: archived source
//! [U-0134]: archived source
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod a2600;
pub mod a5200;
mod cd_resampler;
pub use cd_resampler::CdResampler;
pub mod cdi;
pub use cdi::CdiOutput;
mod fm;
pub mod md;
pub mod neogeo;
mod ngcd;
pub mod ngp;
pub mod pce;
pub mod sms;
pub use neogeo::NeoGeoMixer;
pub use ngcd::NgcdMixer;
mod pcm;
mod snes;
pub use fm::FmReconstruction;
pub use md::filter::{MdBoardFilter, MdOutputFilter};
pub use pcm::{PcmInput, StereoBox};
pub use snes::{SnesMixer, SnesSample};
mod psg;
pub mod pwm;
mod rf5c;
pub mod rf5c164;
pub mod rf5c68;
pub use psg::{PsgAyMix, PsgFilter, PsgMixer, StemHistory};
pub use pwm::PwmReconstruction;

/// Host-selected source gains and enables. These are separate from clock history.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MdAudioMix {
    pub fm_percent: u8,
    pub psg_percent: u8,
    /// Low six bits select the FM channels. Bit 6 selects DAC output.
    pub fm_enabled: u8,
    /// Tone 0–2 followed by noise.
    pub psg_enabled: u8,
}

impl MdAudioMix {
    /// Reference input gains fitted to the US Model 1 VA3 headphone
    /// capture \[3]. The original fit averaged FM slot pins at 32 PCM
    /// units per pin unit and scaled filtered PSG by 32767/48000 PCM
    /// units per milli-level. One PSG channel at attenuation 0 spanned
    /// 682 PCM units. The canonical output scales both by 79/15 before
    /// quantization \[2].
    ///
    /// To reproduce the recording ratios, decode the June 2020 files \[3]
    /// at 48 kHz stereo. Mark the first rising sync edge. FM starts 40
    /// NTSC fields later and lasts 96 notes of 20 fields each. The PSG
    /// run follows directly, so its first block starts 40 + 96 × 20 =
    /// 1960 fields after that edge, also in 20-field blocks (output
    /// filter spec, `docs/specs/md/output-filter.md:72`). Zero-based FM
    /// block n therefore starts at field 40 + 20n and PSG block n at
    /// field 1960 + 20n. Pair FM blocks 43, 55 and 62 with PSG blocks
    /// 0, 1 and 2, which start at fields 900, 1140 and 1280 and at
    /// fields 1960, 1980 and 2000. Use fields 5 inclusive through 11
    /// exclusive of each block, counted from the block's start. Remove the
    /// mean, apply a Hann window, zero-pad to 131072 points and find the
    /// largest FFT magnitude bin within 3% of the fundamental without
    /// peak interpolation. Scale by 2 / window sum. At the middle pair
    /// the VA3 left channel gives FM and PSG amplitudes 0.06607 and
    /// 0.05594 relative to digital full scale (hw-measured \[3]).
    ///
    /// For the projection comparison, drive OPN2 with the generator's
    /// patches, note order, pan and 16-field key holds \[4]. Sum the
    /// discrete pins in each 24-slot frame and apply the board FM gain.
    /// The left fundamentals are 506.8, 513.5 and 511.2 PCM units. The
    /// former PSG gain gives a 50% square between 0 and 8191.75, whose
    /// fundamental is 2 × 8191.75 / π, about 5215, in the low-pass
    /// passband. The first two VA3 ratios require dividing the former
    /// PSG gain by 12.015 and 11.995. The held-out third pair lands about
    /// 0.4 dB below VA3. The relative fit is single-source. U-0007 covers
    /// absolute voltage, loading, broadband response and other boards.
    pub const VA3: Self = Self {
        fm_percent: 100,
        psg_percent: 100,
        fm_enabled: 0x7f,
        psg_enabled: 0xf,
    };
}

use top_state::{pod_enum, pod_struct};

pub const RATE: u32 = 48_000;

/// Canonical MD output contract, retained across File loads and rewind.
/// Unlike source percentages, this is emulation state and replay compatibility.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum MdProjection {
    /// Pre-MACH-v5 raw-slot averaging at the original reference scale.
    RawSlots = 0,
    /// MACH v5 complete-frame reconstruction at the original scale.
    CompleteFrames = 1,
    /// Adopted digital slope; FM and PSG increase together by 79/15.
    Reference = 2,
}

pod_enum!(MdProjection: u8 { RawSlots = 0, CompleteFrames = 1, Reference = 2 });

/// The vendor menu's 80% default as linear amplitude relative to a
/// full-scale signed-16-bit expansion input (`crates/top-cart/src/megasd.rs`,
/// behaviour note 8). This is not a measured MegaSD-to-console analog gain.
pub const MEGASD_GAIN_PERCENT: i32 = 80;
#[must_use]
pub fn megasd_expansion(frame: [i32; 2]) -> [i32; 2] {
    frame.map(|v| v * MEGASD_GAIN_PERCENT / 100)
}

/// Clock and box-filter history for a discrete YM2612 plus Sega PSG.
/// The relative PSG gain fits the VA3 headphone midband measurement
/// in the PSG board spec. Each PCM frame averages reconstructed OPN2 frames
/// (raw slots for legacy Files), mixes filtered PSG and saturates once.
#[derive(Clone, Copy)]
pub struct MdMixer {
    at: u64,
    index: u64,
    sum: [i32; 2],
    count: u16,
}

pod_struct!(MdMixer { 1 => at: u64, 2 => index: u64, 3 => sum: [i32; 2], 4 => count: u16 });

#[must_use]
pub fn grid_tick(index: u64, hz: u64) -> u64 {
    let edge = u128::from(index) * u128::from(hz) / u128::from(RATE);
    u64::try_from(edge).unwrap_or(u64::MAX)
}

impl MdMixer {
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            at: 0,
            index: 0,
            sum: [0; 2],
            count: 0,
        }
    }

    #[must_use]
    pub const fn at(&self) -> u64 {
        self.at
    }

    #[must_use]
    pub const fn index(&self) -> u64 {
        self.index
    }

    #[must_use]
    pub fn next_tick(&self, hz: u64) -> u64 {
        grid_tick(self.index, hz)
    }

    pub fn advance_to(&mut self, at: u64, clocks: impl FnOnce(u64, &mut Self)) {
        debug_assert!(at >= self.at);
        clocks(at - self.at, self);
        self.at = at;
    }

    pub fn fm_slot(&mut self, pins: [i16; 2]) {
        for (sum, pin) in self.sum.iter_mut().zip(pins) {
            *sum += i32::from(pin);
        }
        self.count += 1;
    }

    pub fn sample(&mut self, psg_milli: i32) -> (u64, [i16; 2]) {
        self.sample_with_expansion(psg_milli, [0; 2])
    }

    pub fn sample_with_expansion(
        &mut self,
        psg_milli: i32,
        expansion: [i32; 2],
    ) -> (u64, [i16; 2]) {
        self.sample_mix(psg_milli, expansion, MdAudioMix::VA3, self.sum)
    }

    #[must_use]
    pub const fn fm_sum(&self) -> [i32; 2] {
        self.sum
    }

    /// Legacy raw-slot conversion. New boards use `sample_projected_mix`
    /// with their saved contract, or `sample_frame_mix` for the reference level.
    pub fn sample_mix(
        &mut self,
        psg_milli: i32,
        expansion: [i32; 2],
        mix: MdAudioMix,
        fm_sum: [i32; 2],
    ) -> (u64, [i16; 2]) {
        self.sample_projected_mix(psg_milli, expansion, mix, fm_sum, MdProjection::RawSlots)
    }

    /// Complete-frame FM areas use 24 times the pin-average units.
    pub fn sample_frame_mix(
        &mut self,
        psg_milli: i32,
        expansion: [i32; 2],
        mix: MdAudioMix,
        fm_sum: [i32; 2],
    ) -> (u64, [i16; 2]) {
        self.sample_projected_mix(psg_milli, expansion, mix, fm_sum, MdProjection::Reference)
    }

    /// Convert FM and PSG into pre-expansion, pre-clamp stereo units and advance
    /// the frame index, so expansion stems can be added when their producers catch up.
    pub fn sample_projected_base(
        &mut self,
        psg_milli: i32,
        mix: MdAudioMix,
        fm_sum: [i32; 2],
        projection: MdProjection,
    ) -> (u64, [i64; 2]) {
        let (fm, psg) = self.sources(psg_milli, fm_sum, projection);
        (self.finish_sample(), Self::gains(fm, psg, mix))
    }

    /// [`Self::sample_projected_base`] with the board output filter between
    /// each source's base conversion and its percentage (`md::filter`). The
    /// bypass gives the same values and keeps no history.
    pub fn sample_filtered_base(
        &mut self,
        psg_milli: i32,
        mix: MdAudioMix,
        fm_sum: [i32; 2],
        projection: MdProjection,
        filter: &mut MdOutputFilter,
    ) -> (u64, [i64; 2]) {
        let (fm, psg) = self.sources(psg_milli, fm_sum, projection);
        let (fm, psg) = filter.apply(fm, psg);
        (self.finish_sample(), Self::gains(fm, psg, mix))
    }

    /// The base conversion of each source: FM per side and mono PSG, each
    /// truncated toward zero once.
    fn sources(
        &self,
        psg_milli: i32,
        fm_sum: [i32; 2],
        projection: MdProjection,
    ) -> ([i64; 2], i64) {
        let count = i64::from(self.count.max(1));
        let (fm_numerator, fm_divisor, psg_numerator, psg_divisor) = match projection {
            MdProjection::RawSlots => (32, 1, 32_767, 48_000),
            MdProjection::CompleteFrames => (32, 24, 32_767, 48_000),
            MdProjection::Reference => (2528, 15 * 24, 2_588_593, 720_000),
        };
        let psg = i64::from(psg_milli) * psg_numerator / psg_divisor;
        let fm = fm_sum.map(|sum| i64::from(sum) * fm_numerator / (count * fm_divisor));
        (fm, psg)
    }

    /// Each source's percentage, truncated once. Expansion sources retain
    /// their own units; cancellation precedes the clamp.
    fn gains(fm: [i64; 2], psg: i64, mix: MdAudioMix) -> [i64; 2] {
        let psg = psg * i64::from(mix.psg_percent) / 100;
        fm.map(|side| side * i64::from(mix.fm_percent) / 100 + psg)
    }

    fn finish_sample(&mut self) -> u64 {
        let index = self.index;
        self.sum = [0; 2];
        self.count = 0;
        self.index += 1;
        index
    }

    /// Add expansion stereo units to a pre-expansion base sample and clamp once.
    #[must_use]
    pub fn mix_expansion(base: [i64; 2], expansion: [i32; 2]) -> [i16; 2] {
        core::array::from_fn(|i| {
            let mixed = base[i] + i64::from(expansion[i]);
            i16::try_from(mixed).unwrap_or(if mixed < 0 { i16::MIN } else { i16::MAX })
        })
    }

    /// Mix the projected YM2612/PSG base with the three 32X CD expansion stems.
    /// Each stem uses signed i16 output units, with headroom before the final clamp.
    #[must_use]
    pub fn mix_cd_pwm(base: [i64; 2], pcm: [i32; 2], cdda: [i32; 2], pwm: [i32; 2]) -> [i16; 2] {
        core::array::from_fn(|i| {
            let mixed = base[i] + i64::from(pcm[i]) + i64::from(cdda[i]) + i64::from(pwm[i]);
            i16::try_from(mixed).unwrap_or(if mixed < 0 { i16::MIN } else { i16::MAX })
        })
    }

    /// Convert using the saved canonical contract (see "Canonical MD
    /// output level" in this crate's header).
    /// Frame contracts expect integrated complete-frame sums, retaining ×24.
    pub fn sample_projected_mix(
        &mut self,
        psg_milli: i32,
        expansion: [i32; 2],
        mix: MdAudioMix,
        fm_sum: [i32; 2],
        projection: MdProjection,
    ) -> (u64, [i16; 2]) {
        let (index, base) = self.sample_projected_base(psg_milli, mix, fm_sum, projection);
        (index, Self::mix_expansion(base, expansion))
    }

    #[must_use]
    pub fn valid(&self, hz: u64) -> bool {
        self.count <= 28
            && self.next_tick(hz) >= self.at
            && self
                .sum
                .iter()
                .all(|s| s.abs_diff(0) <= u32::from(self.count) * 768)
    }
}

#[cfg(test)]
mod mix_tests {
    use super::*;

    #[test]
    fn va3_reference_keeps_the_fm_and_psg_projection() {
        // A complete 24-slot frame at mean pins +15 and -15 contributes
        // ±2528 counts. The VA3 PSG ratio applies before quantization.
        for (level, expected) in [
            (0, [2528, -2528]),
            (1000, [6123, 1067]),
            (4000, [16909, 11853]),
        ] {
            let mut mixer = MdMixer::power_on();
            mixer.fm_slot([360, -360]);
            let (_, frame) = mixer.sample_frame_mix(level, [0; 2], MdAudioMix::VA3, mixer.fm_sum());
            assert_eq!(frame, expected);
        }
    }

    #[test]
    fn cd_pwm_mixes_all_five_stems_before_clipping() {
        let mut mixer = MdMixer::power_on();
        mixer.fm_slot([765, -768]);
        let (_, base) = mixer.sample_projected_base(
            1000,
            MdAudioMix::VA3,
            mixer.fm_sum(),
            MdProjection::RawSlots,
        );
        assert_eq!(
            MdMixer::mix_cd_pwm(base, [9001, -9502], [125, -125], [-5000, 4000]),
            [29288, -29521]
        );
        assert_eq!(
            MdMixer::mix_cd_pwm(base, [9001, -9502], [125, -125], [5000, -4000]),
            [i16::MAX, i16::MIN]
        );
        assert_eq!(
            MdMixer::mix_cd_pwm(
                base,
                [i32::MAX, i32::MIN],
                [16000, -16000],
                [i32::MIN, i32::MAX],
            ),
            [i16::MAX, i16::MIN]
        );
        assert_eq!(
            MdMixer::mix_cd_pwm(
                base,
                [i32::MAX, i32::MIN],
                [500, -500],
                [i32::MIN, i32::MAX],
            ),
            [25661, -24395]
        );
    }
    #[test]
    fn source_gains_precede_single_stereo_saturation() {
        let render = |fm_percent, psg_percent, expansion| {
            let mix = MdAudioMix {
                fm_percent,
                psg_percent,
                ..MdAudioMix::VA3
            };
            let mut mixer = MdMixer::power_on();
            mixer.fm_slot([765, -768]);
            mixer.sample_mix(1000, expansion, mix, mixer.fm_sum()).1
        };
        assert_eq!(render(100, 100, [0; 2]), [25162, -23894]);
        assert_eq!(render(0, 100, [0; 2]), [682; 2]);
        assert_eq!(render(100, 0, [0; 2]), [24480, -24576]);
        assert_eq!(render(0, 0, [0; 2]), [0; 2]);
        assert_eq!(render(200, 200, [0; 2]), [i16::MAX, i16::MIN]);
        assert_eq!(render(200, 200, [i32::MAX, i32::MIN]), [i16::MAX, i16::MIN]);
        assert_eq!(render(200, 200, [-30000, 30000]), [20324, -17788]);
    }

    #[test]
    fn muted_stems_keep_slot_count_and_filter_the_enabled_sum() {
        let mut history = StemHistory::EMPTY;
        let mut filter = PsgFilter::SILENT;
        let mut at = 0;
        filter.advance(0, 46080, |step| {
            at += step;
            history.psg_sample(at, [10, 20, 30, 40]);
            100
        });
        for i in 0..4 {
            assert_eq!(
                history.psg_level(at, 15 ^ (1 << i), &filter),
                100 - 10 * (i + 1)
            );
        }
        assert_eq!(history.psg_level(at, 0, &filter), 0);
        for i in 0..7 {
            let mut mixer = MdMixer::power_on();
            for ch in 0u8..7 {
                let pins = [i16::from(ch) + 1; 2];
                history.fm_slot(usize::from(ch), pins);
                mixer.fm_slot(pins);
            }
            let kept = history.finish_fm(127 ^ (1 << i), mixer.fm_sum());
            assert_eq!(
                mixer.sample_mix(0, [0; 2], MdAudioMix::VA3, kept).1,
                [i16::try_from((28 - i - 1) * 32 / 7).unwrap(); 2]
            );
        }
    }
}

#[cfg(test)]
mod megasd_mix_tests {
    use super::{MdAudioMix, MdMixer, megasd_expansion};
    #[test]
    fn megasd_gain_enters_the_existing_single_saturation_sum() {
        let mut mixer = MdMixer::power_on();
        mixer.fm_slot([768, -768]);
        let (_, output) = mixer.sample_with_expansion(0, megasd_expansion([20000, -20000]));
        assert_eq!(output, [i16::MAX, i16::MIN]);
        let mut mixer = MdMixer::power_on();
        mixer.fm_slot([10, -10]);
        let (_, output) = mixer.sample_mix(
            0,
            megasd_expansion([1000, -1000]),
            MdAudioMix::VA3,
            mixer.fm_sum(),
        );
        assert_eq!(output, [1120, -1120]);
    }
}
