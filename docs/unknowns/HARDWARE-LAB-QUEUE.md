# Hardware lab queue

Measurements that need a real console (or a logic analyser / pin fixture on real hardware),
grouped by system. Each item links its unknowns file, which holds the full question, citations
and test design. Preferred instrument is the ROADMAP E1.7 self-measuring ROM (results in save
RAM; Mega CD backup RAM on `mcd`/`32xcd`) so homebrew owners can return `hw-measured` data
without a lab visit. Corpus media is referenced by hash only; no ROM/BIOS/disc image is stored here.

Excluded on purpose (settle by document/dump, no console measurement scheduled):
- [U-0038 BCR/WCR/MCR values written by the 32X boot ROM](U-0038-sh2-bootrom-bsc-programming.md) — all 32X wait costs inherit from it.
- [U-0047 Whether SH7095 and SH7604 differ in any programmer-visible way](U-0047-sh2-7095-vs-7604-stepping.md) — one architecture is assumed throughout.
- [U-0060 Undiagnosed divergence: Golden Axe III [MD-007]](U-0060-unclassified-md-007.md) — single title, no subsystem hypothesis yet.
- [U-0061 Undiagnosed divergence: Lotus Turbo Challenge [MD-072]](U-0061-unclassified-md-072.md) — single title, no subsystem hypothesis yet.
- [U-0063 Undiagnosed divergence: Judge Dredd [MD-098]](U-0063-unclassified-md-098.md) — single title, no subsystem hypothesis yet.
- [U-0064 Undiagnosed divergence: Dragon Ball: Final Bout (unlicensed) [MD-099]](U-0064-unclassified-md-099.md) — single title, no subsystem hypothesis yet.
- [U-0065 Undiagnosed divergence: Mortal Kombat Arcade Edition [MD-100]](U-0065-unclassified-md-100.md) — console-verified divergence, subsystem unknown.
- [U-0066 Undiagnosed divergence: Road Rash 3 [MD-115]](U-0066-unclassified-md-115.md) — single title, no subsystem hypothesis yet.
- [U-0067 Undiagnosed divergence: Decap Attack [MD-116]](U-0067-unclassified-md-116.md) — single title, no subsystem hypothesis yet.
- [U-0068 Undiagnosed divergence: Radical Rex (Mega CD, ares build) [CD-003]](U-0068-unclassified-cd-003.md) — single title, no subsystem hypothesis yet.
- [U-0069 Undiagnosed divergence: Chuck Rock (Mega CD) [CD-009]](U-0069-unclassified-cd-009.md) — single title, no subsystem hypothesis yet.
- [U-0070 Undiagnosed divergence: Mortal Kombat (Sega CD) [CD-010]](U-0070-unclassified-cd-010.md) — single title, no subsystem hypothesis yet.
- [U-0071 Undiagnosed divergence: Popful Mail (US, Mega CD) [CD-014]](U-0071-unclassified-cd-014.md) — single title, no subsystem hypothesis yet.
- [U-0072 Undiagnosed divergence: After Armageddon Gaiden [CD-015]](U-0072-unclassified-cd-015.md) — single title, no subsystem hypothesis yet.
- [U-0073 Undiagnosed divergence: Sonic CD 0.02 prototype [CD-036]](U-0073-unclassified-cd-036.md) — single title, no subsystem hypothesis yet.
- [U-0076 Undiagnosed divergence: Ecco the Dolphin CinePak demo (32X) [32X-037]](U-0076-unclassified-x32-037.md) — single title, no subsystem hypothesis yet.
- [U-0077 Undiagnosed divergence: Kolibri (32X) [32X-042]](U-0077-unclassified-x32-042.md) — single title, no subsystem hypothesis yet.
- [U-0078 Undiagnosed divergence: FIFA Soccer 96 (32X) [32X-043]](U-0078-unclassified-x32-043.md) — single title, no subsystem hypothesis yet.
- [U-0079 Undiagnosed divergence: Virtua Fighter (32X) [32X-045]](U-0079-unclassified-x32-045.md) — single title, no subsystem hypothesis yet.
- [U-0080 Undiagnosed divergence: T-MEK (32X) [32X-057]](U-0080-unclassified-x32-057.md) — single title, no subsystem hypothesis yet.
- [U-0081 Undiagnosed divergence: Fahrenheit (32X CD) [32XCD-009]](U-0081-unclassified-x32cd-009.md) — single title, no subsystem hypothesis yet.
- [U-0106 Video DAC output levels and shadow/highlight gain](U-0106-md-vdp-shadow-highlight-gain.md) — `TmEE`'s 17-tap mV table and Plutiedev's ramp are archived in `crates/top-vdp/src/lib.rs` (2026-12-04, `hw-measured`, coarse independent cross-check at 0.1 V; Q46 / M-F1 unblocked). Fine-resolution scope cross-check across R/G/B on an identified MD1 and integrated ASIC (recording board VA, die rev, probe node and load, loaded and unloaded) batches with [U-0334](U-0334-x32-mux-colour-levels.md) and [U-0004](U-0004-md-integrated-asic-revision-differences.md). Save RAM cannot see the DAC.
- [U-0122 Tick grid versus ÷7 and ÷15 half-periods](U-0122-all-tick-half-period-div7-div15.md) — close it from each CPU spec's sample offsets. A logic analyser only if a spec needs a point the tick cannot represent.

## Mega Drive (`md`)

- [U-0001 — VDP status transitions with display disabled](U-0001-md-vdp-display-disabled-status.md) (MD VDP status; impact high — boot-critical poll loops on MD and 32X)
- [U-0002 — Complete VDP access-slot schedule for every mode and edge case](U-0002-md-vdp-slot-schedule-all-modes.md) (MD VDP slots; impact high — every mid-line raster effect depends on it)
- [U-0503 — PBC bus waits, slot phase and regional timing](U-0503-pbc-bus-timing.md) (MD VDP in Mode 4 behind the Power Base Converter; impact medium — seven logic-analyser and video sweeps on an MD1 and an MD2 with the original converter, one of them PAL)
- [U-0003 — VDP debug register $C0001C behaviour on every VDP revision](U-0003-md-vdp-debug-register-per-revision.md) (MD VDP debug register; impact medium — Overdrive 2-class effects fail per-revision)
- [U-0962 — VDP behavior at KDebug register numbers](U-0962-md-vdp-kdebug-registers.md) (MD VDP control port; compare effects of writes to $1D–$1F across revisions)
- [U-0004 — Behavioural differences between integrated MD ASICs](U-0004-md-integrated-asic-revision-differences.md) (MD ASIC revisions; impact high — homebrew must run on every board revision)
- [U-0005 — Exact bus-arbiter waits: Z80 bank access, refresh stealing, VDP DMA interplay](U-0005-md-bus-arbiter-waits-refresh-dma.md) (MD bus arbiter; impact high — all 68K/Z80/VDP timing derives from it)
- [U-0006 — Z80 banked 68K access while VDP DMA holds the bus](U-0006-md-z80-banked-access-during-vdp-dma.md) (Z80 / VDP DMA; impact medium — sound drivers racing DMA are a homebrew staple)
- [U-0007 — Analog audio path per board: filters, mix ratios, output stages](U-0007-md-analog-audio-per-board.md) (Board audio path; impact high — VISION requires selectable per-board audio)
- [U-0008 — YM2612 vs YM3438 digital-domain differences as prose](U-0008-md-ym2612-vs-ym3438-digital-differences.md) (YM2612 / YM3438; impact medium — chip-variant selection must be more than a filter)
- [U-0009 — Register-level FM/PSG timing truth beyond linear response](U-0009-md-fm-psg-register-timing-truth.md) (YM2612 / PSG registers; impact medium — MDFourier only proves linear response)
- [U-0010 — Power-on contents of RAM, VSRAM, HSCROLL and sprite table](U-0010-md-power-on-undefined-state.md) (Power-on state; impact high — uninitialised reads are a top homebrew bug class)
- [U-0011 — TMSS behaviour per revision, including the 315-5402 question](U-0011-md-tmss-per-revision-lockout.md) (TMSS; impact medium — boot path differs per board)
- [U-0012 — Revision fingerprint behaviours: TAS, VSRAM size, Z80 open bus, VRAM mapping](U-0012-md-board-revision-fingerprint-behaviours.md) (Board revision behaviours; impact medium — one ROM should fingerprint the revision)
- [U-0013 — Peripheral protocol timing tolerances (pads, multitaps, mouse)](U-0013-md-peripheral-protocol-timing.md) (Controller peripherals; impact high — homebrew input code breaks emulators here)
- [U-0014 — Menacer / Justifier H/V latch timing and position readback](U-0014-md-light-gun-latch-timing.md) (Light guns; impact medium — latch timing unmeasured; capture Justifier vectors V3, V7 and V11 on an original gun)
- [U-0015 — Whether MD timing behaviour scales identically at PAL and NTSC rates](U-0015-md-pal-ntsc-timing-equivalence.md) (Region timing; impact medium — PAL-only timing sensitivity is proven)
- [U-0016 — SVP halt register $A15006 semantics](U-0016-md-svp-halt-register-a15006.md) (SVP (SSP1601); impact medium — SVP is in M2 scope (official library))
- [U-0190 — SSP1601 ISA edge cases](U-0190-md-svp-isa-edge-cases.md) (SVP (SSP1601 core); impact medium — single-instruction probe runner on an SVP cartridge, needs SVP hardware)
- [U-0191 — SSP1601 flag and condition truth tables](U-0191-md-svp-flag-condition-truth-tables.md) (SVP (SSP1601 core); impact medium — shares the U-0190 probe runner; read back AH and AL)
- [U-0192 — SVP external-port pin matrix and PM cursor rules](U-0192-md-svp-ext-port-matrix-pm-cursor.md) (SVP gate array; impact medium — ST5/ST6 × EXT0–3 × direction matrix, PMC sequences)
- [U-0193 — SVP host decode, byte lanes, cell windows and mailbox](U-0193-md-svp-host-decode-mailbox.md) (SVP gate array, 68000 side; impact medium — logic analyser on /AS, /LWR, /UWR, /DTACK, A1–A23, D0–D15)
- [U-0194 — SVP clock ratio, phase and shared-memory arbitration](U-0194-md-svp-clock-shared-access.md) (SVP clocking; impact low/medium — VCLK, SVP clock node, ROM/DRAM strobes, PAL and NTSC)
- [U-0195 — SVP VDP-DMA source pipeline](U-0195-md-svp-dma-source-pipeline.md) (SVP DMA source; impact medium — unique-word sources, VRAM sentinels, beat capture)
- [U-0196 — SVP reset state, interrupts and $A15008](U-0196-md-svp-reset-interrupts.md) (SVP reset/interrupts; impact low/medium — distinct IRAM handlers, INT/SS pin capture, cold vs warm reset)
- [U-0197 — Retail SVP accesses after the internal-ROM bootstrap](U-0197-md-svp-retail-irom-coverage.md) (SVP program memory; impact low/medium — post-bootstrap state probe, header matrix, warm reset, bootstrap duration, retail fetch gaps; needs SVP hardware)
- [U-0017 — Real logic of unlicensed cartridge protection and mapper devices](U-0017-md-unlicensed-protection-hardware-truth.md) (Cartridge protection devices; impact medium — emulator responses are modelled stand-ins)
- [U-0018 — Generic rules for large-ROM banking and save-device fallback detection](U-0018-md-large-rom-banking-save-fallback.md) (Cartridge mappers / save; impact medium — no artificial ROM size limit is a VISION requirement)
- [U-0062 — Undiagnosed divergence: Shadow of the Beast [MD-097]](U-0062-unclassified-md-097.md) (Unclassified (known-bugs MD-097); impact medium — console-verified divergence, subsystem unknown)
- [U-0085 — Autovectored /VPA IACK length](U-0085-md-68k-vpa-iack-eclock-bounds.md) (MC68000 E-clock / IACK; impact high — also run on the Mega CD sub-CPU)
- [U-0086 — RESET instruction peripheral effect on MD1](U-0086-md-68k-reset-instruction-peripherals.md) (MC68000 RESET; impact medium — MD1 VA0/VA3/VA6 and one MD2)
- [U-0087 — /AS during an address error](U-0087-md-68k-as-during-address-error.md) (MC68000 pins; impact low — logic analyser on NMOS and CMOS, not a cartridge ROM)
- [U-0088 — Address-error fault frame contents](U-0088-md-68k-address-error-fault-state.md) (MC68000 address error; impact medium — save-RAM dump from the handler; corpus diff first)
- [U-0089 — Status-refill queue word](U-0089-md-68k-status-refill-queue-word.md) (MC68000 prefetch; impact medium — self-modifying ROM after the Moira/MAME diff)
- [U-0090 — MOVEM.L extra read](U-0090-md-68k-movem-l-extra-read.md) (MC68000 MOVEM; impact medium — also the Mega CD sub-CPU)
- [U-0091 — Group-1 sample edges](U-0091-md-68k-group1-sample-edges.md) (MC68000 interrupts; impact medium — H-int during multiply/shift. The /BERR half is not a stock Mega Drive)
- [U-0092 — Address-error clock boundary](U-0092-md-68k-address-error-clock-boundary.md) (MC68000 address error; impact medium — 54 versus the manual's 50)
- [U-0093 — Predecrement commit on a fault](U-0093-md-68k-predecrement-commit-on-fault.md) (MC68000 predecrement; impact medium — same handler ROM as U-0088, mode 100 only)
- [U-0094 — Z80 die inside later ASICs and unlisted MD2 alternates](U-0094-md-z80-silicon-variant-per-board.md) (Z80 silicon; impact medium — package photo of FJ3002 / FQ8007 and of the printed `Z08400044PSC` digit; open the MD2 service manual before treating TMPZ84C00 or μPD9033 as fitted; flag probes only on a board whose part is not a Z08400 or Z84C00)
- [U-0095 — Z80 open-bus byte](U-0095-md-z80-open-bus-exact-byte.md) (Z80 open bus; impact medium — test E-7, per board)
- [U-0096 — VDP register masking the Z80 interrupt](U-0096-md-z80-int-masked-by-crates/top-vdp/src/lib.rs) (Z80 interrupt; impact low — E-3 with register 1 toggled)
- [U-0097 — BUSREQ misuse on hardware](U-0097-md-busreq-misuse-on-hardware.md) (Z80 bus request; impact low — abuse ROM; do not emulate corruption from the bulletin text)
- [U-0098 — Z80 power-on registers beyond AF/SP](U-0098-md-z80-power-on-registers.md) (Z80 power-on; impact low — socketed-CPU fixture, not a cartridge ROM)
- [U-0099 — Z80 VINT pulse length](U-0099-md-z80-vint-pulse-duration.md) (Z80 interrupt; impact medium — E-3, ideally with a logic-analyser capture of the pin)
- [U-0100 — NTSC V30 picture](U-0100-md-vdp-ntsc-v30-picture.md) (MD VDP; impact medium — HV-counter period in save RAM, picture and sync by capture)
- [U-0101 — CRAM/VSRAM DMA-fill source](U-0101-md-vdp-cram-vsram-fill-source.md) (MD VDP DMA; impact medium — Nemesis FIFO ROM)
- [U-0102 — FIFO pop delay and DMA preload](U-0102-md-vdp-fifo-and-dma-startup-delay.md) (MD VDP FIFO; impact high — same FIFO ROM)
- [U-0103 — Level-4 acknowledge versus a pending vertical interrupt](U-0103-md-vdp-level4-ack-clears-vint.md) (MD VDP interrupts; impact medium)
- [U-0104 — Register $17 bit 7 flag](U-0104-md-vdp-dma-source-high-flag.md) (MD VDP DMA; impact medium — heartbeat in save RAM; the sequence can crash the console)
- [U-0105 — Illegal plane-size alias](U-0105-md-vdp-illegal-plane-size.md) (MD VDP planes; impact low)
- [U-0107 — Register $00 bit 0 in Mode 5](U-0107-md-vdp-reg00-bit0-mode5.md) (MD VDP registers; impact low)
- [U-0108 — Register $0C interlace code 10](U-0108-md-vdp-interlace-code-10.md) (MD VDP interlace; impact low — same step-count ROM as U-0115)
- [U-0109 — Sprite cache, odd byte write, 64 KiB](U-0109-md-vdp-sprite-cache-odd-byte-64k.md) (MD VDP sprite cache; impact low — die netlist and three cores disagree; collision-bit test for word, fill and copy)
- [U-0110 — H32 sprite mask](U-0110-md-vdp-h32-sprite-mask.md) (MD VDP sprites; impact medium — Nemesis sprite ROM in H32)
- [U-0111 — Read-code DMA and copy to CRAM/VSRAM](U-0111-md-vdp-dma-read-and-nontarget-copy.md) (MD VDP DMA; impact low — heartbeat; outcome is unstable in the notes)
- [U-0112 — Control-write window during VRAM prefetch](U-0112-md-vdp-prefetch-control-and-window.md) (MD VDP command port; impact medium — Nemesis FIFO ROM)
- [U-0113 — Column −1 VSRAM, early boards and H32](U-0113-md-vdp-column-minus-one-vsram.md) (MD VDP VSRAM; impact medium — per board, H40 and H32)
- [U-0114 — Sixth refresh on an inactive line](U-0114-md-vdp-inactive-line-sixth-refresh.md) (MD VDP refresh; impact medium — display-off and deep vertical blank, separately)
- [U-0300 — VRAM copy with CD4 clear](U-0300-md-vdp-copy-cd4-clear.md) (MD VDP DMA; impact medium — save-RAM sentinels around a `100001` copy, MD1 and a late ASIC)
- [U-0301 — H32 mid-burst external slot](U-0301-md-vdp-h32-burst-external-slot.md) (MD VDP slots; impact medium — H32 CRAM-dot capture, X = 265 or 267)
- [U-0302 — Phase-3 / line-buffer overlap](U-0302-md-vdp-phase3-linebuffer-overlap.md) (MD VDP sprites; impact low — die-model read first, then a capture with sprites at X = 300–319 on consecutive lines)
- [U-0292 — Mid-line display transition](U-0292-md-vdp-mid-line-display-transition.md) (MD VDP display; impact medium — display-enable and width sweeps with RGB and VRAM strobe capture, HACK-0004)
- [U-0303 — Console confirmation of the VDP-Q die-model results](U-0303-md-vdp-die-model-console-confirmation.md) (MD VDP; impact medium — one self-measuring pass per row: first-blank-line FIFO sweep, window cases, sprite flips, interlace-2 Y, NTSC V30 sync scope)
- [U-0304 — H32 picture position](U-0304-md-vdp-h32-picture-position.md) (MD VDP; impact medium — H32 capture against HSYNC with X = 0 / 255 markers, or a dot in the slot at `0x015`: 3 px (die) or 1 px (Exodus) before the picture)
- [U-0115 — PAL interlace field length](U-0115-md-vdp-pal-interlace-field-length.md) (MD VDP vertical timing; impact medium — PAL console, mode 1 and mode 2)
- [U-0116 — CD4 beyond destination select](U-0116-md-vdp-cd4-beyond-destination.md) (MD VDP command word; impact low — Nemesis FIFO ROM)
- [U-0117 — Pixel-cap SOVR](U-0117-md-vdp-pixel-cap-sovr.md) (MD VDP sprites; impact low — Nemesis sprite ROM)
- [U-0118 — Fast H32 line length](U-0118-md-vdp-fast-h32-line-length.md) (MD VDP horizontal timing; impact medium — $0C = $80, 2736 versus 2795)
- [U-0119 — Horizontal-interrupt reload boundary](U-0119-md-vdp-hint-reload-boundary.md) (MD VDP horizontal interrupt; impact medium — sweep $0A)
- [U-0125 — Z80 bank partial sequences](U-0125-md-z80-bank-partial-sequence.md) (Z80 bank register; impact medium — test E-1, 4 writes and 10 as well as 9)
- [U-0128 — Sprite index of 80 or more](U-0128-md-vdp-sprite-index-beyond-79.md) (MD VDP sprites; impact low — repeatability check across power cycles)
- [U-0129 — Phase-1 sprite scan start](U-0129-md-vdp-phase1-scan-start.md) (MD VDP sprites; impact medium — Nemesis sprite ROM rewrite in the scan hole)

- [U-0130 — PSG reset latch and reset domains](U-0130-md-psg-reset-latch-and-coupling.md) (impact medium — capture reset nets, first data byte and initial sound)
- [U-0131 — PSG-port reads and bus lockup](U-0131-md-psg-read-deadlock.md) (impact medium — capture completion and bus drive on each CPU)
- [U-0132 — PSG live period compare and rate-3 phase](U-0132-md-psg-counter-compare-semantics.md) (impact medium — sweep mid-cycle periods, noise reset phase and rate-3 selection)
- [U-0133 — PSG debug clock selection and volume override](U-0133-md-psg-test-register-clock-bit.md) (impact medium — measure clock-switch transients and selected DAC amplitude)
- [U-0134 — Headphone, AV and speaker output calibration](U-0134-md-board-headphone-vs-av-gain.md) (impact medium — capture matched loaded AV, headphone and speaker outputs)
- [U-0135 — Integrated PSG write timing and lane decode](U-0135-md-psg-write-stall-integrated.md) (impact medium — probe byte lanes, DTACK, arbiter waits and write-to-audio delay)
- [U-0136 — Integrated PSG attenuation DAC transfer](U-0136-md-psg-dac-transfer.md) (impact medium — sweep DAC codes, loading and multi-channel summation)
- [U-0290 — Discrete SN76489 vs SN76489A noise output stage and divider](U-0290-psg-sn76489-vs-sn76489a-noise-output-stage.md) (discrete parts on a bench clock, not a console; impact low — align noise output after `$E4` writes on an SN76489N and SN76489AN, time tones on any SN76489N)
- [U-0140 — Undriven lane residue and decay](U-0140-md-lane-residue-decay.md) (MD open bus; impact medium — save-RAM words from a swept idle, expansion, denied Z80, I/O tail and VDP status, on a recorded VA5, VA6 and one TMSS board)
- [U-0141 — Per-ASIC decode and /DTACK edge](U-0141-md-asic-decode-dtack-edges.md) (MD arbiter; impact medium — logic analyser on /AS, /UDS, /LDS and /DTACK across the I/O page, the TMSS page and one cart read; external watchdog required)
- [U-0142 — Nomad, CDX and Teradrive bus edges](U-0142-md-nomad-cdx-teradrive-bus-edges.md) (compact and hybrid boards; impact medium — same cartridge on Nomad, CDX and a tower; Teradrive switch under a logic analyser)
- [U-0150 — YM `/IC` width and first valid frame](U-0150-md-ym2612-external-reset-timing.md) (YM2612 reset; impact medium — one discrete YM2612 board and one FC1004 board, pulse width swept against status and pins)
- [U-0151 — PCM aperture inside the channel-6 cell](U-0151-md-ym2612-pcm-aperture.md) (YM2612 PCM; impact medium — `$2A` and `$2B` swept separately against a pin capture)
- [U-0152 — Load-edge CSM, Part II latch, TL injection](U-0152-md-ym2612-csm-and-part2-latch.md) (YM2612 CSM; impact medium — slow Timer A, manual-key overlap at `0x3FF`, TL with the manual key already high)
- [U-0153 — Stock-board IRQ pin continuity](U-0153-md-ym2612-irq-pin-wiring.md) (YM2612 IRQ pin; impact low — continuity on one discrete board and one FC1004 board; the pin equation is not in question)
- [U-0160 — Retail 315-5779 latch](U-0160-md-retail-315-5779-latch.md) (Cartridge mapper; impact high — odd, even and word writes, then both reset classes)
- [U-0161 — SRAM/FRAM aperture and lanes](U-0161-md-sram-fram-aperture-lanes.md) (Save RAM; impact medium — complementary lane writes and a power cycle)
- [U-0162 — EEPROM part and reset](U-0162-md-eeprom-part-and-reset.md) (Serial EEPROM; impact medium — package marking, SDA/SCL trace, reset during a page)
- [U-0163 — EverDrive model map](U-0163-md-everdrive-model-firmware-map.md) (Flash cart; impact medium — one RAM-resident test per named PCB and OS)
- [U-0164 — Lock-on residue and J-Cart lanes](U-0164-md-lockon-residue-jcart-lanes.md) (Lock-on / J-Cart; impact medium — empty slot, even-byte TH, cheat-cart maps)
- [U-0165 — Realtec and unlicensed PCBs](U-0165-md-unlicensed-realtec-pcb.md) (Unlicensed mappers; impact medium — tag `$7E000` against the last 8 KiB)
- [U-0166 — SMD lane order](U-0166-md-smd-lane-order-copier-variants.md) (Copier format; impact medium — patterned round-trip, no image stored)
- [U-0167 — Flash-cart command matrix](U-0167-md-flash-cart-command-matrix.md) (Flash carts; impact medium — guest-visible timestamps per board)
- [U-0531 — MegaSD identification, reset and errors](U-0531-mdplus-identification-reset-errors.md) (MegaSD MD+; impact medium — RAM-resident port, reset and failed-command probe on firmware 1.03 and 1.04)
- [U-0532 — MegaSD audio timing and mixing](U-0532-mdplus-audio-timing-mix.md) (MegaSD MD+; impact high — command busy time in guest counters plus recorded onset, loop, fade and level tests)
- [U-0168 — Pier Solar SPI and protection](U-0168-md-pier-solar-spi-protection.md) (Pier Solar; impact medium — pin trace from power-up, no ROM stored)
- [U-0169 — Paprium retail commands](U-0169-md-paprium-retail-commands.md) (Paprium; impact medium — retail trace kept separate from the public replacement)
- [U-0170 — I/O revision and bus matrix](U-0170-md-io-revision-bus-matrix.md) (I/O chip registers; impact medium — register-lane ROM per board, cold boot vs reset, with and without Mega CD/32X)
- [U-0171 — UART framing, buffering and receiver timing](U-0171-md-io-uart-framing-receiver-timing.md) (I/O chip UART; impact medium — TL→TR loop plus an external logic analyser or microcontroller UART)
- [U-0172 — Keyboard latency, queue and variants](U-0172-md-io-keyboard-timing-variants.md) (Keyboards; impact low — real adapter on a logic analyser)
- [U-0173 — External pending with IE2 clear](U-0173-md-vdp-ext-pending-without-ie2.md) (MD VDP interrupts; impact medium — self-measuring ROM, TH driven as output, no gun needed)
- [U-0260 — Microwire 93Cxx on MD](U-0260-md-microwire-93cxx-on-md.md) (Cartridge serial EEPROM; impact low — save-chip package marking and pin trace on candidate boards)
- [U-0261 — Non-power-of-two image tail](U-0261-md-nonpow2-image-tail.md) (ROM loader; impact low — patterned 3 MiB flash image, banked reads above twice the size)
- [U-0240 — Z80 normal reset during an in-flight write](U-0240-z80-reset-during-write.md) (Z80 reset; impact medium — a `testroms/` cartridge can sweep a long `$A11200` pulse against a Z80 RAM write and store the sentinel in TOPR SRAM; a 1–2 T pulse and the M1T2 window need a pin fixture on Z80 `/RESET`, not `$A11200`)
- [U-0340 — Standalone TMSS boot ROM byte identity across ASICs and regions](U-0340-md-tmss-boot-rom-revisions-per-asic.md) (TMSS boot ROM; impact medium — RAM-resident hasher switches `$A14101` bit 0 to 0, hashes `$000000–$0007FF` and checks mirroring across `$000800–$003FFF` per named ASIC/region, stores hashes only in save RAM; MAME 16 KiB dump relation can be checked offline by owner)
- [U-0341 — TMSS `$A14101` and `$A14000` retention across `/VRES` and 68000 `RESET` per ASIC](U-0341-md-tmss-soft-reset-retention-per-asic.md) (TMSS / reset domains; impact medium — self-measuring ROM checks boot skip and VDP unlock survival after front-panel/B27 `/VRES` and after a RAM-resident 68000 `RESET` instruction on each TMSS ASIC; batches with U-0011 and U-0086)
- [U-0600 — XBAND reset and TMSS](U-0600-md-xband-reset-tmss.md) — Capture the header, vector and high-ROM entry reads, with the enabled chip for each, on a TMSS unit in each switch position, with and without a top cartridge.
- [U-0601 — XBAND offline register reads](U-0601-md-xband-asic-modem.md) — On the same board, identify the modem part. Capture both lanes, drive mask and timing at $3BC1BC and $3BC196 with the phone unplugged and on a line simulator. Trace the game, ROM, SRAM and modem enables after writes of $00, $04 and $10 to $3BFE03.
- [U-0602 — VDP fill disable and retarget](U-0602-md-vdp-fill-disable-and-retarget.md) — Clear M1 during an active VRAM fill, select CRAM, and capture the CPU data-port acknowledge and DMA status on an NTSC console.

## SG-1000 / SC-3000 (`sg1000`, `sc3000`)

- [U-0521 — SC-3000 floating and overlapping I/O reads](U-0521-sc-bus-contention.md) (I/O read bus; impact low — software probe for the refresh residue at $E0 and for VDP data against the PPI port C latch at $9E, removes HACK-0017)
- [U-0525 — TI VDP slots, overspeed accesses and lost frame flag on Sega boards](U-0525-sg-vdp-access-phase.md) (discrete TMS9918A / TMS9929A; impact medium — paired-access and F-polling ROM with an on-screen result, then a logic-analyser trace of the VRAM strobes against sync and /INT)
- [U-0528 — Interrupt acknowledge byte and unused SG pad bits](U-0528-sg-sc-bus-levels.md) (undriven bus levels; impact low — IM 2 table probe on both machines and odd pad reads on a bare SG)

## Mega CD (`mcd`)

- [U-0019 — CDD protocol: full command set, status codes, status-report timing](U-0019-mcd-cdd-protocol-status-timing.md) (CDD (MiCom) protocol; impact high — every Mega CD disc interaction uses it)
- [U-0020 — CD seek and access latency per drive mechanism](U-0020-mcd-seek-latency-per-mechanism.md) (CD seek / access latency; impact high — titles freeze or skip scenes on wrong values)
- [U-0021 — Mega CD gate-array internals: Word RAM arbitration, ASIC cycle cost, timers](U-0021-mcd-gate-array-wordram-asic-timing.md) (Gate array / Word RAM / ASIC; impact high — Mode 1 and ASIC homebrew hit exactly this)
- [U-0022 — RF5C164 internals versus the RF5C68A datasheet](U-0022-mcd-rf5c164-vs-rf5c68a-internals.md) (RF5C164 PCM; impact medium — PCM glitches trace to loop and width edges)
- [U-0023 — Sub-CPU cycle stealing and main/sub interrupt latency on Mega CD](U-0023-mcd-subcpu-contention-interrupt-latency.md) (Sub-CPU contention / IRQ latency; impact high — streaming and FMV budgets depend on it)
- [U-0024 — Gate-array refresh interval and the Japanese BIOS timing race](U-0024-mcd-refresh-interval-japan-bios-race.md) (Gate-array refresh / BIOS timing; impact medium — boot reliability per BIOS revision)
- [U-0025 — Which oscillator clocks CD-DA samples and the disc sector rate](U-0025-mcd-cdda-clock-domain.md) (CD-DA / sector clocks; impact medium — scheduler needs a third clock domain decision)
- [U-0121 — Mega CD oscillator frequency and the sub-CPU divider](U-0121-mcd-oscillator-and-subcpu-divider.md) (Mega CD clock; impact high — frequency counter on the crystal, plus a sub-CPU versus HV ratio in backup RAM)
- [U-0210 — CDC decoder pipeline, reset state and selector width per silicon/board](U-0210-mcd-cdc-pipeline-reset-revision.md) (LC8951-class CDC; impact medium — E1.7 probe logs HEAD/STAT/PT/DECI per block across decoder-mode transitions and resets)
- [U-0211 — CDC host-byte handshake, transfer prefetch and DMA arbitration per destination](U-0211-mcd-cdc-byte-handshake-dma-arbitration.md) (CDC transfer path; impact high — logic analyser on DRQ/HRD/RAM strobes per destination, plus stopwatch probe)
- [U-0212 — CD-DA fader, de-emphasis and analog path per board](U-0212-mcd-cdda-control-path-per-board.md) (CD-DA control path; impact medium — line-out capture of fader/DEF sweeps, EFDT polling, per board)
- [U-0213 — Subcode buffer publication, SAOR and IRQ6 phase](U-0213-mcd-subcode-publication-timing.md) (subcode buffer; impact low — walking-bit subcode disc, snapshots at IRQ6 and stopwatch offsets)
- [U-0220 — Reset fanout and RES0 ready time](U-0220-mcd-reset-fanout-and-res0-ready.md) (impact high — sentinel sweep across cold, MD reset, SRES, the forced init and RES0; time the ready bit; capture `/DTACK` if reset hits a stalled Sub write)
- [U-0221 — Stopwatch lanes and timer odd byte](U-0221-mcd-stopwatch-and-timer-byte-phase.md) (impact medium — byte and word clears, then even versus odd timer reloads against IRQ3; compare the divider with 384 Sub clocks)
- [U-0222 — H-INT byte writes and the `$70` high word](U-0222-mcd-hint-vector-bytes-and-high-word.md) (impact medium — byte writes fit a test ROM; the high word needs a socketed boot ROM or a chip-select capture)
- [U-0223 — Backup high byte and cartridge decode](U-0223-mcd-backup-ram-high-lane-and-cart.md) (impact medium — even-address read of internal backup on MCD1 and MCD2; ID mirror, absent cart, and power-on write-enable)
- [U-0224 — Communication collision window](U-0224-mcd-comm-collision-window.md) (impact medium — simultaneous flag and mailbox reader/writer; separate a mixed word from the two cycles of a longword; Mega CD case of U-0120)
- [U-0230 — PCM bus timing, retention and reset](U-0230-mcd-pcm-bus-retention-reset.md) (RF5C164 PCM; impact medium — capture DTACK, both bus bytes and the eight pointers around bulletin #2 spacing, CTRL bit 7 off, and reset)
- [U-0231 — PCM mix shift, limiter rails and the sign figure](U-0231-mcd-pcm-mix-limiter-sign.md) (RF5C164 PCM; impact medium — capture the DAC serial stream for `$01`/`$81` at ENV=31, PAN=`$01`, and for sums past both rails)
- [U-0232 — PCM versus CD-DA gain per board](U-0232-mcd-pcm-board-gain.md) (PCM / CD-DA analogue path; impact medium — record isolated and summed sweeps at each jack with board, fader and load written down)
- [U-0233 — Graphics register latches and degenerate jobs](U-0233-mcd-graphics-register-latches.md) (Gate-array stamp graphics; impact medium — timestamp V, GRON, IRQ1 and TVBA reads for H/V including 0 and a second start)
- [U-0234 — Stamp sampling and the unnamed delta methods](U-0234-mcd-stamp-sampling-edges.md) (Gate-array stamp graphics; impact medium — CRC an asymmetric stamp through all eight flip/rotation codes, entries 1–3 and priority 3)
## 32X (`32x`, incl. SH-2 on-chip questions)

- [U-0026 — SH-2 load-use stall: which operands trigger it](U-0026-sh2-load-use-stall-operands.md) (SH-2 pipeline; impact high — every tight SH-2 loop is timed by this rule)
- [U-0027 — Whether RTE's delay slot stalls ID like other delayed branches](U-0027-sh2-rte-delay-slot-id-stall.md) (SH-2 pipeline; impact low — single instruction in interrupt exits)
- [U-0028 — Interrupt acceptance inside a delay slot](U-0028-sh2-interrupt-acceptance-in-delay-slot.md) (SH-2 interrupts; taken slot settled by H §4.6.1, no lab item. Residual is U-0183)
- [U-0029 — IRL odd-level auto-vector pairing in the printed tables](U-0029-sh2-irl-odd-level-vector-pairing.md) (SH-2 interrupts (IRL); impact low — 32X uses only even levels 14/12/10/8/6)
- [U-0030 — Meaning of IRL pin encoding 1111](U-0030-sh2-irl-1111-encoding.md) (SH-2 interrupts (IRL); impact low — idle-state decode only)
- [U-0031 — Whether the 32X wires SH-2 external-vector mode](U-0031-sh2-32x-external-vector-mode.md) (SH-2 interrupts (IRL); impact low — no known 32X software uses it)
- [U-0032 — Mechanism of external/on-chip vector mix-up and double acknowledge](U-0032-sh2-vector-mixup-double-acknowledge.md) (32X interrupt encoder; impact high — every 32X interrupt handler is written around it)
- [U-0033 — Data returned by reads of associative-purge space](U-0033-sh2-associative-purge-read-data.md) (SH-2 cache; impact medium — strict-mode lint must know the value class)
- [U-0034 — Whether associative purge clears the line's LRU bits](U-0034-sh2-associative-purge-lru-effect.md) (SH-2 cache; impact low — affects only eviction order after purge)
- [U-0035 — SH-2 address partitions A31-A29 = 100/101 and undocumented mirrors](U-0035-sh2-address-partitions-100-101-mirrors.md) (SH-2 cache / address map; impact medium — address decode must not alias by accident)
- [U-0036 — Direct data-array access while cache is disabled (CE=0)](U-0036-sh2-data-array-access-ce0.md) (SH-2 cache; settled by H §8.4.8, no lab item for the basic RAM behaviour)
- [U-0037 — First bus address of an SH-2 cache miss vs the 32X SDRAM burst](U-0037-sh2-sdram-miss-first-address.md) (SH-2 cache / 32X SDRAM; impact high — bus observers and timing both see the order)
- [U-0039 — Whether BSC reset defaults add waits before boot-ROM programming](U-0039-sh2-bsc-reset-defaults-waits.md) (SH-2 BSC; impact medium — boot-window timing only)
- [U-0040 — SH-2 FRT on 32X: FTI net, mandated init register, and whether FRC ticks](U-0040-sh2-frt-on-32x-init-and-clock.md) (SH-2 FRT on 32X; impact high — ROADMAP E1.7 timing uses the SH-2 timer)
- [U-0041 — Whether SH-2 WDT overflow reaches the 32X reset tree](U-0041-sh2-wdt-overflow-reset-wiring.md) (SH-2 WDT on 32X; impact low — software is forbidden to rely on it)
- [U-0042 — UBC availability and use on the 32X](U-0042-sh2-ubc-on-32x.md) (SH-2 UBC on 32X; impact low — present on die, unused by known software)
- [U-0043 — SH-2 bus sharing mode and master/slave handover cost on 32X](U-0043-sh2-bus-sharing-handover-cost.md) (SH-2 bus sharing; impact high — the core contention model for all 32X rendering)
- [U-0044 — Manual-reset vs power-on-reset behaviour on a 32X board with NMI tied high](U-0044-sh2-manual-reset-on-32x-board.md) (SH-2 reset on 32X; impact low — no known program depends on it)
- [U-0045 — MACH/MACL read spacing and MAC operand bus read order](U-0045-sh2-mac-spacing-and-read-order.md) (SH-2 MAC / multiplier; impact medium — DSP-style inner loops in 32X renderers)
- [U-0046 — DIVU 6-cycle intermediate bit pattern and latency vectors](U-0046-sh2-divu-intermediate-and-timing-vectors.md) (SH-2 DIVU; impact medium — OVFIE handlers can read the partials)
- [U-0048 — IRL noise-filter timing](U-0048-sh2-irl-noise-filter-timing.md) (SH-2 interrupts (IRL); impact low — sub-instruction interrupt edges only)
- [U-0049 — Exact 32X bus contention: dual-SH-2, 68K, ROM RV=1, SDRAM budgets](U-0049-x32-bus-contention-exact-cycles.md) (32X bus contention; impact high — no emulator is a trustworthy 32X timing oracle today. Start with the uncontended FRT baseline for cartridge word reads and cold line fills)
- [U-0050 — Framebuffer access while FEN/PEN is busy: stall, reject, or accept](U-0050-x32-framebuffer-access-fen-pen.md) (32X framebuffer / FEN-PEN; impact high — renderer correctness during line fill)
- [U-0051 — MD-to-32X pixel-switch delay, H32 centring, and layer mixing](U-0051-x32-pixel-switch-delay-h32-mixing.md) (32X/MD video mixing; impact high — visible seam on every 32X title)
- [U-0052 — 32X mask-ROM cartridge-header acceptance (module name at $3C0)](U-0052-x32-cartridge-header-mars-check.md) (32X boot header; impact high — it is a boot gate for homebrew)
- [U-0053 — 68K-to-Z80 bus request behaviour with the 32X attached](U-0053-x32-z80-busreq-through-32x.md) (Z80 bus with 32X attached; impact medium — 32X titles still use Z80 sound drivers)
- [U-0054 — 32X PWM exact timing: FIFO, timer interval, over-cycle widths](U-0054-x32-pwm-exact-timing.md) (32X PWM audio; impact high — PWM streaming is the 32X homebrew audio path)
- [U-0055 — 32X VDP internals: framebuffer timing, line fill, DMA contention, autofill](U-0055-x32-vdp-internals-framebuffer-timing.md) (32X VDP / framebuffer; impact high — frame pacing for every 32X renderer). For FS, request a sentinel page on either side of VBLK and while bitmap blank, and correlate the FS readback and first visible sentinel with the write strobe. Repeat with a pending draw write. For scanout, sweep line starts across $FFFF with identifiable words on both ends of the page.
- [U-0056 — 32X DREQ FIFO/DMAC failure conditions](U-0056-x32-dreq-fifo-dmac-failure-conditions.md) (SH-2 DMA / DREQ FIFO; impact high — CD-to-SH-2 streaming stands on this path)
- [U-0057 — SH-2 SCI master/slave cross-connection on 32X (conflicting sources)](U-0057-x32-sci-master-slave-link.md) (SH-2 SCI on 32X; impact medium — Mars Check SCI startup variant needs it)
- [U-0180 — SH-2 fetch-ahead distance](U-0180-sh2-fetch-ahead-distance.md) (SH-2 fetch queue; impact medium — redirect part: self-measuring fetch-overrun ROM. Purge the cache, run each branch class at 16k+12 and 16k+10, and read the address array for line 16k+16, which decides RTE and confirms C4 (crates/top-sh7604/src/lib.rs, Test plan). Stalled-slot part: peer overwrites a future opcode at swept offsets while the other CPU is inside a stretched slot; record the first stale opcode)
- [U-0181 — Bus order of discarded SH-2 fetches](U-0181-sh2-discarded-fetch-bus-order.md) (SH-2 fetch / external bus; impact medium — same ROM: tag readback shows the discarded fetch filled its line, FRT timing against a hitting control shows the CPU waited for the fill before the target. A logic-analyser capture is still needed for exception redirects and exact pin order)
- [U-0182 — MAC.W saturation and MACH bit 0](U-0182-sh2-macw-saturation-mach-lsb.md) (SH-2 MAC; impact medium — self-measuring ROM: even MACH, MACL at H'7FFFFFFF, S set, MAC.W of +1, read both halves. Repeat from H'80000000)
- [U-0183 — Untaken BT/S and BF/S slot checks](U-0183-sh2-untaken-bts-bfs-slot-checks.md) (SH-2 delay slots; impact medium — branch and undefined opcode in the successor, HINT swept across both values of T, log vector and saved PC)
- [U-0184 — DIVU rounding and remainder sign](U-0184-sh2-divu-rounding-and-remainder-sign.md) (SH-2 DIVU; impact medium — self-measuring ROM reads DVDNTH and DVDNTL after 39 cycles for every sign combination. INT_MIN/−1 is the overflow path, not this measurement)
- [U-0185 — FRT register access cost and timer-drive phase](U-0185-sh2-frt-access-phase.md) (SH-2 FRT; impact low — self-measuring ROM: FRC read deltas in a cached loop and the time of 1,000 FRC reads and TIER writes, swept against a 1-clock pad. A CKIO/WAIT capture gives the phase directly)
- [U-0186 — Overrun fetches of an illegal-instruction exception](U-0186-sh2-illegal-instruction-overrun.md) (SH-2 fetch; impact low — same fetch-overrun ROM: undefined opcode at 16k+12, purge, take the exception, read the address array for line 16k+16; repeat for slot-illegal under BRA and BT/S)
- [U-0200 — What SH-2 $4006 bits 15/14 report](U-0200-x32-sh2-dreq-status-bits.md) (32X SH-2 DREQ control; impact medium — drive the DREQ FIFO and the frame-buffer write queue separately and see which moves the bits)
- [U-0201 — 32X decode, register masks and RV-hole reads](U-0201-x32-system-decode-masks-holes.md) (32X decode; impact medium — walking-bit readback ROM, shares the RV-hole probe with U-0049)
  - Capture MD /DTACK and byte strobes on pre-ADEN COMM writes, for each word, byte lane and word access. Compare distinct nonzero sentinel values across ADEN with RES held low, against a control run. Walk the other register offsets before ADEN. Sample REN at the earliest MD reads after cold power-on, button reset and software RES, aligned to reset pins. Record board and interface ASIC revision. Checks the emulator consensus that replaced HACK-0018 and HACK-0019 (#255).
- [U-0202 — 32X interrupt latch/expiry and H Count counter](U-0202-x32-irq-latch-hint-counter.md) (32X interrupts; impact high — per-CPU FRT-timestamped handler log, IRL pins if a fixture exists)
- [U-0203 — DREQ length decrement edge and 68S abort](U-0203-x32-dreq-count-edge-abort.md) (32X DREQ; impact medium — batch with U-0056 on one DREQ probe ROM)
- [U-0204 — PWM mono mechanism/status, bit 4, byte latch](U-0204-x32-pwm-mono-status-byte-latch.md) (32X PWM; impact medium — batch with U-0054; pin capture for routing)
- [U-0205 — 32X reset-domain retention](U-0205-x32-reset-domain-retention.md) (32X reset; impact medium — sentinel dump after each reset event, record 5818 vs 5818A)
- [U-0206 — Z80 writes into 32X windows and post-PSG phantom access](U-0206-x32-z80-writes-adapter-windows.md) (Z80 with 32X; impact medium — Z80 probe with 68000 heartbeat; repeat on several consoles)
- [U-0262 — Cartridge save from the 32X side](U-0262-md-32x-side-save-access.md) (Cartridge save via 32X; impact medium — SH-2 save-window probe in each RV state, 68000 observer log)
- [U-0270 — 32X VDP register latch point after HBlank](U-0270-x32-vdp-register-latch-point.md) (32X VDP register latch; impact medium — sweep a mode/PRI/SFT write across 608 and 668 master clocks after HBlank start and record which line first shows it, per region and per register)
- [U-0320 — SH-2 ROM beat spanning VRES assertion](U-0320-x32-vres-straddling-rom-cycle.md) (32X cartridge / VRES; impact medium — reset-pulse sweep against /CS and the SH read strobe from an SDRAM-resident probe; batch with U-0205)
- [U-0322 — 68000 RESET instruction at the adapter](U-0322-x32-m68k-reset-instruction-pin.md) (32X cartridge adapter; impact medium — execute RESET from work RAM with both SH-2s logging COMM, interrupt and retention sentinels; capture reset pins and cartridge strobes on early and corrected boards, with a button reset as control)
- [U-0323 — Refresh waits on the 32X high cartridge windows](U-0323-x32-high-window-refresh.md) (32X cartridge adapter; impact medium — sweep high-window reads from work RAM against refresh, with native reads and both CM settings, capturing /CS and DTACK; batch with U-0005)
- [U-0324 — SH pair-bus occupancy](U-0324-x32-cartridge-grant-occupancy.md) — First check SH7604 §7 bus release during WAIT against the U-0043 MD5/PSHR mapping. E1.7: hold RV=1 on the 68000, have the slave read uncached cart and count uncached SDRAM iterations on the master against FRT. Compare with a no-read control, swap roles, then repeat under MD cart contention with RV=0.
- [U-0330 — SH7604 WDT pulse overlap, self-reset clock and RES during a pulse](U-0330-sh2-wdt-overflow-pulse-overlap.md) (SH-2 WDT; impact low — logic analyser on WDTOVF against CKIO: re-arm inside a pulse, assert RES inside a pulse; E1.7 ROM alone can time WTCSR/WTCNT reads after an overflow against the FRT)
- [U-0760 — SH interval and watchdog overflow acknowledgement](U-0760-sh2-timer-overflow-acknowledgement.md) (32X, both SHs). Compare keyed zero writes with and without a prior status read, including stopped and running interval timers.
- [U-0331 — SH7604 external SCI sleep wake](U-0331-sh2-external-sci-sleep-wake.md) (SH-2 SCI; measure CKIO, SCK and first exception bus select)
- [U-0332 — Cartridge handover edge](U-0332-x32-cartridge-handover-edge.md) (32X cartridge arbitration; capture both CPU clocks, WAIT/CS1/RD, MD /AS and /DTACK, and cartridge /CE, /OE and address markers. Sweep request phase and use isolated reads to calibrate strobes. Check whether the cartridge beat starts at a coincident release edge or a clock later, then swap roles and repeat with a Z80 bank read. Batch with U-0049 and U-0324)
- [U-0333 — MD transparency at the mux](U-0333-x32-md-transparency-signal.md) (MD + 32X video mux; impact high — sweep register 7 across all four palettes with matched black and nonblack tile/backdrop colours over contrasting 32X video. Capture YS, OYS, RGB and HSYNC, including display disable and S/H. Batch with U-0051. Use the same edge markers for MD H40→H32→H40 transitions, PAL height mismatch and interlace. Compare against fixed-mode controls on the same board pair)
- [U-0334 — Relative MD/32X colour levels](U-0334-x32-mux-colour-levels.md) (analogue video switch; impact medium — measure stable MD and 32X RGB bars at IC12 inputs and output at a recorded termination. Sweep 32 direct and indexed levels per channel plus eight MD levels per gain. Batch with U-0106 and record both board revisions)
- [U-0335 — Screen shift in direct and RLE modes](U-0335-x32-direct-rle-screen-shift.md) (32X VDP bitmap decoder; impact medium — capture matched SFT-off/on frames with marked edge pixels, one- and four-pixel first runs, and identical rows at ordinary and FF-ending word offsets. Use packed mode to calibrate a one-dot shift)
- [U-0336 — Cache-through write tag match and LRU](U-0336-sh2-cache-through-write-lru.md) (SH-2 cache; impact low — E1.7 cache ROM: fill two lines of one set, store or TAS through the cache-through alias of the older one, read LRU through the address array; control: TAS on the cacheable address, which reference 325 predicts moves the line to most recent. Batch with U-0034)
- [U-0074 — Undiagnosed divergence: Yet Another Tilemap and Super Scaler Demo [32X-002]](U-0074-unclassified-x32-002.md) (Unclassified (known-bugs 32X-002); impact medium — console-verified divergence, subsystem unknown)
- [U-0075 — Undiagnosed divergence: Golden Axe 32X Edition v0.9 [32X-003]](U-0075-unclassified-x32-003.md) (Unclassified (known-bugs 32X-003); impact medium — console-verified divergence, subsystem unknown)
## 32X CD (`32xcd`)

- [U-0058 — 32X + Mega CD interaction, regional boot, and CD streaming behaviour](U-0058-x32cd-combined-interaction-regional-boot.md) (32X CD combined system; impact high — 32X CD is the project's defining configuration)

## Mega LD (`mld`)

- [U-0860 — Sub bus decode](U-0860-mld-decode.md) (Mega LD; impact high — trace both strobes and DTACK across aliases)
- [U-0861 — Player link and polling](U-0861-mld-link.md) (Mega LD; impact high — correlate player packets with status reads and IRQs)
- [U-0862 — Disc recognition](U-0862-mld-recognition.md) (Mega LD; impact high — compare status and sector requests across disc types)
- [U-0863 — Gate reset and revisions](U-0863-mld-reset.md) (Mega LD; impact high — probe the handshake and held image after each reset)
- [U-0864 — Seek dwell and search](U-0864-mld-seek.md) (Mega LD; impact high — time busy, first sector, visible field and sound)
- [U-0865 — Video and digital addresses](U-0865-mld-address.md) (Mega LD; impact high — compare chapter, Q and picture markers at boundaries)
- [U-0866 — Stop precedence](U-0866-mld-stops.md) (Mega LD; impact high — compare coincident VBI and programmed stops)
- [U-0867 — Genlock and parity](U-0867-mld-genlock.md) (Mega LD; impact high — measure sync drift and field choice during lock changes)
- [U-0868 — Video key and faders](U-0868-mld-key.md) (Mega LD; impact medium — sweep faders over equal-colour patches and black transitions)
- [U-0869 — Disc audio transfer](U-0869-mld-audio.md) (Mega LD; impact medium — measure isolated tones, mute ramps and summed levels)

[U-0870](U-0870-mld-media.md) requires independent decodes of the same capture, so no console measurement is queued.

## Neo Geo CD (`ngcd`)

Only the items below are triaged here so far. The other Neo Geo CD unknowns
(U-0700..U-0759) are not yet queued.

- [U-0709 — DMA bus ownership, cycle cost and completion edge](U-0709-ngcd-dma-bus-timing.md) (LC8953 / LC98000 DMA; impact medium — replaces HACK-0023 and decides the qualified CD speeds. Synthetic CD-R program with one-word and sector-length transfers, narrow destinations, a coincident VBlank and a decoder transfer end, on one board of each controller family. Logic analyser on BR, BG, BGACK, AS, UDS, LDS, DTACK and IPL. An LSPC line-counter delta is a coarse self-measuring check of the sector-length hold. Batch with [U-0708](U-0708-ngcd-dma-program-semantics.md) operand cases, [U-0722](U-0722-decoder-irq-lifetime.md) decoder IRQ phasing and [U-0737](U-0737-ngcd-graphics-bus-ownership.md) DMA uploads, and record [U-0700](U-0700-ngcd-board-and-late-top-firmware.md) board markings)
- [U-0723 — disc recognition queries](U-0723-disc-recognition-queries.md) (CDZ drive serial link; impact high — replaces the recognition path of HACK-0026. Logic analyser on the drive serial bus of a CDZ, comparing an original pressing, a CD-R of the same layout and an authored homebrew CD-R)
- [U-0727 — CDZ checksum and auxiliary sector](U-0727-cdz-checksum-and-auxiliary-sector.md) (CDZ decoder reads; impact medium — replaces the boot-record overlay of HACK-0026. Same discs and session as U-0723, plus the decoder register bus. It also supplies the original-pressing sector captures that [U-0726](U-0726-media-protection-evidence.md) compares with raw and cooked images)
- [U-0728 — in-game checks and pressings](U-0728-in-game-checks-and-pressings.md) (data-track position index; impact medium — replaces the position-index path of HACK-0026. Full track-1 subcode Q capture of each listed pressing, then the drive position reports during play on a stock console)
- [U-0730 — CPU VRAM access slots](U-0730-lspc-vram-access-slots.md) (NEO-GRC / NEO-GRZ VRAM ports; impact medium — replaces HACK-0024. Synthetic CD-R program that sweeps address-to-read, data-to-data, data-to-address, data-to-read and data-to-modulo intervals in both VRAM zones, during active display and blanking, and reads back marker words. Logic analyser on the 68000 bus, the LSPC strobes, the master clock and sync. Outcome counts in backup RAM are the self-measuring fallback. Use a cartridge LSPC2-A2 board as a control, and settle the CD part of [U-2438](U-2438-neogeo-vram-access-interval-measurement.md) from the same capture)
- [U-0734 — CD palette byte lanes and output arbitration](U-0734-lspc-palette-bus.md) (LSPC palette bus; impact medium — confirms the replicated byte write that replaced HACK-0025. Self-measuring CD-R program: write one byte at each of four consecutive palette addresses over a known fill and print the words, on a GRC top-loader, a GRZ top-loader and a CDZ. Then capture RGB and sync while moving palette strobes across active display)

## Game Gear (`gg`)

- [U-0444 — EXT timing and NMI](U-0444-gg-link-port-serial-timing-and-nmi.md) (EXT UART and /NMI; impact medium — capture the wire, strobes and /NMI at all four baud settings, and run the framing-error sweep around $04 reads)

## Neo Geo Pocket (`ngp`)

- [U-1346 — PSG port latch](U-1346-t6w28-port-latch.md), [U-1347 — oscillator timing and reset](U-1347-t6w28-oscillator-timing.md) and [U-1348 — sound bus gates](U-1348-ngp-sound-bus-gates.md). Use one synthetic cartridge to drive both CPU ports and capture gate transitions and native waveforms on NGP and NGPC.
- [U-1349 — PSG attenuation](U-1349-t6w28-attenuation-transfer.md), [U-1350 — direct DAC transfer](U-1350-ngp-direct-dacs.md) and [U-1351 — board mix](U-1351-ngp-analog-mix.md). Sweep isolated source levels and measure connector routing, side assignment and gain under known loads.
- [U-1356 — stock BIOS boot audio](U-1356-ngp-stock-bios-boot-audio.md). Record the headphone output of both models from a virgin and a configured profile and align it to the power-on and key-press times.
- [U-1320 — Dreamcast link cable](U-1320-ngp-inputs.md). Open one NEOP-22020 and record both pinouts and whether the mid-cable drivers invert. Log link sense, TX, RX, RTS and CTS with the cable absent, the Dreamcast off and the Dreamcast waiting, on a Color unit and a monochrome unit, and measure the TX bit width against the gear byte during one transfer.

## 3DO (`tdo`)

**Blocked** (M-3DO D13). The maintainer's console is unavailable. Use named
NTSC and PAL boards, with discrete and Anvil specimens where applicable.
Keep media identity to hashes and byte lengths.

- [U-1000 — Reset ROM overlay decode](U-1000-reset-overlay.md). Capture reset-vector fetch, overlay drop and first write.
- [U-1001 — Transient memory sizing decode](U-1001-memory-sizing.md). Trace bank-size probing and mirrors with known patterns.
- [U-1002 — MMIO subword access and SlowBus lanes](U-1002-bus-widths.md). Sweep byte and word strobes and observe selected lanes.
- [U-1003 — Unclaimed addresses and physical aliases](U-1003-unclaimed-bus.md). Probe decode boundaries, bus hold, waits and aborts.
- [U-1004 — Kanji bank population and ROM switching](U-1004-rom2-bank.md). Identify ROM2 by hash and trace ADBIO and ROM select.
- [U-1005 — Board oscillator and divider inventory](U-1005-clock-sources.md). Record oscillator markings and measure domain rates on each revision.
- [U-1006 — Raster and VINT parity timing](U-1006-raster-cadence.md). Capture both field parities, line totals and FIQ compare edges.
- [U-1007 — DSPP, DAC and CD-DA clock phase](U-1007-dspp-clock-phase.md). Correlate DSPP execution markers and serial audio clocks.
- [U-1008 — Cold and retained state](U-1008-power-on-state.md). Read first register and memory values on cold and warm reset.
- [U-1009 — Watchdog and in-flight reset domains](U-1009-reset-domains.md). Scope reset, watchdog and DMA ownership across reset classes.
- [U-1010 — Retail FIQ assertion and acknowledgment](U-1010-firq-edge.md). Correlate enabled pending, CPU clock and FIQ acknowledgment.
- [U-1011 — XBUS, media and DMA interrupt ordering](U-1011-xbus-interrupt-order.md). Trace normal disc-read DMA and media-change interrupt ordering.
- [U-1012 — Timer visit, cascade and slack-write semantics](U-1012-timer-slots.md). Sweep count, cascade and slack writes around visits.
- [U-1013 — Anvil and discrete board identification](U-1013-board-revisions.md). Record PCB, revision registers, strap values and firmware hashes.

[U-1014](U-1014-firmware-module-inventory.md) starts with authorized local
metadata and period documents. A normal boot trace can confirm the handoff.

- [U-1015 — ARM60 C flag after MULS and MLAS](U-1015-arm60-mul-c-flag.md) (ARM60 2-bit Booth multiplier; impact low — self-measuring CD-R probe logging `CPSR` via `MRS` across `MULS`/`MLAS` operands with `C` pre-set to 0 and 1 on FZ-1 and GoldStar)
- [U-1016 — Unaligned word accesses: MADAM BWACC abort versus ARM60 rotation](U-1016-arm60-unaligned-word-bwacc-abort.md) (ARM60 / MADAM; impact high — Data Abort handler CD-R probing `LDR`/`STR`/`LDM`/`STM`/`SWP` at `A[1:0] = 01, 10, 11` across DRAM, VRAM, ROM, and MMIO on FZ-1 and FZ-10, logging `AbortBits` and loaded register values)
- [U-1017 — ARM60 silicon behaviour on unallocated encodings and unpredictable corners](U-1017-arm60-unallocated-and-unpredictable-ops.md) (ARM60 ISA corners; impact low — single-instruction probe CD-R with an Undefined handler testing multiply holes, `BX`, `System` mode, empty `LDM`/`STM`, `MLA Rd==Rm`, User `SPSR`/`TEQP`, and `MSR` `s`/`x` masks; batches with U-1015)
- [U-1018 — Undefined instruction and absent-coprocessor trap cycle count](U-1018-arm60-undef-copro-cycle-count.md) (ARM60 trap timing; impact low — compare tight Undefined/coprocessor trap loop against `SWI` loop via CLIO timer on FZ-1 and FZ-10; optional logic-analyser capture on `nMREQ`/`SEQ`/`nCPI` on FZ-1)
- [U-1019 — LATEABT strapping on non-Panasonic boards and MADAM BITE abort](U-1019-arm60-lateabt-and-abort-wiring.md) (ARM60 / MADAM abort; impact medium — pin-16 continuity check on GoldStar/Sanyo/Blaster plus abort-handler CD-R checking post-indexed `LDR`/`STR` `Rn` unwind and `STRB` to MADAM/CLIO `AbortBits`; batches with U-1016)
- [U-1020 — MADAM/ANVIL MCLK stretching, merged I-S, and nFIQ synchroniser edges](U-1020-arm60-madam-mclk-stretch-and-is-merge.md) (ARM60 / MADAM bus timing; impact high — CLIO-timed instruction-class benchmark CD-R (`ADD`, shift-by-reg, `LDR`, `STR`, `LDM`/`STM`, `MUL` across `Rs` ranges, `SWP`, timer `FIQ`) plus logic-analyser capture of `MCLK`, `nMREQ`, `SEQ`, and `FIRQ#` on FZ-1 and FZ-10)
- [U-1021 — ARM60 R14_svc and SPSR_svc state across CLIO soft and DIPIR reset](U-1021-arm60-soft-reset-saved-pc-cpsr.md) (ARM60 soft reset; impact medium — trigger controlled CLIO soft reset from known RAM PC/CPSR and capture `R14_svc` and `SPSR_svc` on FZ-1 and FZ-10)

[U-1022](U-1022-arm60-mode26-and-st018-pin-strapping.md) is settled offline for 3DO via BIOS/corpus audit and under SNES epic #353 for ST018.

The MADAM and VDLP probes are blocked pending console access (M-3DO D13).

- **Blocked** — [U-1025](U-1025-madam-decode.md) Probe aligned word read/write and reset state on Green, Preen and Anvil, then exercise supervisor/user writes on either side of a fence boundary. Record MMIO 0x040/044 and the abort latches.
- **Blocked** — [U-1026](U-1026-madam-ram-waits.md) Measure MCLK, MREQ, SEQ, RAS, CAS and write enable for paired code fetches, byte and word reads/writes, SWP and alternating DRAM/VRAM sets. Sweep aligned and boundary addresses.
- **Blocked** — [U-1027](U-1027-madam-refresh.md) Compare DRAM and both VRAM RAS strobes with H sync on idle and bus-loaded NTSC/PAL units. Sweep 512 and 1024 row wrap points as applicable.
- **Blocked** — [U-1028](U-1028-madam-ccb-list.md) Use paired synthetic CCBs that differ only in SKIP, optional state, address wrap or LAST. Observe the first drawable CEL and DMA stack readback. Run malformed cases with a reset fixture.
- **Blocked** — [U-1029](U-1029-madam-cel-row-formats.md) Draw distinct row masks for each depth. End streams at a final opcode or partial sample exactly at the DMA row bound, and vary SKIPX with an unpacked paired-row source.
- **Blocked** — [U-1030](U-1030-madam-plut.md) Seed 32 distinct PLUT values, load each depth with PLUTA patterns, read the whole PIP and draw a following CEL. Probe linear RGB332 under both REP8 settings and the reserved BPP codes.
- **Blocked** — [U-1031](U-1031-madam-pixc.md) Sweep component/AMV extremes, USEAV divider code 3, 2S=01 under USEAV, XOR with negate/extend, black replacement and XY parity. Observe raw VRAM halfwords on both read/write base selections.
- **Blocked** — [U-1032](U-1032-madam-cel-coverage.md) Draw adjacent quads with four-bit subpixel slope differences and a cumulative destination blend. Sweep negative and zero-area regions, ACW/ACCW and TWD, paired versus uncoupled engines, and 10/11-bit CWIN limits.
- **Blocked** — [U-1033](U-1033-madam-cel-latency.md) Trace MCLK/RAS/CAS and the status port with CCBs varying alignment, palette depth, packet lengths, target readback, pause and interrupt phase.
- **Blocked** — [U-1034](U-1034-madam-vram-visibility.md) Write a tagged word with CEL, CPU and SPORT just before, during and after a VRAM serial transfer, and observe serial, CPU and DMA readers. Re-run each ordering on Green and Anvil.
- **Blocked** — [U-1035](U-1035-madam-matrix-precision.md) Load distinct bank patterns, run signed fractional operands, overflowing sums, extreme depths and zero Z, and observe all 40 words and status before/after swap.
- **Blocked** — [U-1036](U-1036-madam-matrix-timing.md) For commands 0..5, 8, 9 and C, record trigger-to-busy, early/real busy, publish edge and bank aliasing. Seed distinct input vectors for the two CCB conversion paths and divide.
- **Blocked** — [U-1037](U-1037-madam-dma-channels.md) Trace one-beat, reload, negative count and FIFO-empty cases by channel and direction. Compare address readback, last RAM beat, CLIO pending and memory writeback across wrap.
- **Blocked** — [U-1038](U-1038-madam-dma-arbitration.md) Pair PBUS with refresh, XBUS, DSPP and CEL requests. Capture address strobes, PBDCLK/in/out, MCLK and FIQ at RAM completion and wire completion.
- **Blocked** — [U-1039](U-1039-madam-sport.md) Capture a source, alter it, and copy with one-bit and full masks. Repeat across sets and at HBlank/VBlank phase boundaries around CLUT and pixel transfers. Check fault/status and next serial data.
- **Blocked** — [U-1040](U-1040-madam-vdl-sequencing.md) Use numbered color bars for relative and absolute links, counts 0/1/max, 34+ optional words, independent previous pointer, and writes across forced-load phase. Observe the serial bus and RGB output.
- **Blocked** — [U-1041](U-1041-madam-interpolation.md) Capture encoder input for impulses and odd-valued ramps across two known CLUT banks. Sweep all H/V positions, both parities, edges, path selectors and blue-bit choices.
- **Blocked** — [U-1042](U-1042-madam-video-overlays.md) Capture RGB and the encoder key signal on repeated cold/warm starts. Vary RANDOMEN, replicate and bypass selection, and supply identified digital or external video test patterns where supported.
- **Blocked** — [U-1043](U-1043-madam-video-raster.md) Capture pixel clock, display enable, H/V sync and CLIO counters on NTSC and PAL boards across both parities and supported progressive modes. Compare forced fetch and first/last visible dot.
- **Blocked** — [U-1044](U-1044-madam-video-tap.md) Compare encoder data and keying on a known Anvil board against a discrete FZ-1 using a palette ramp, bypass and blanking. Trace the integrated encoder route if the bus is inaccessible externally.

- [U-1045 — CLIO timer FLABLODE, cascade carry and SLACK width/default](U-1045-tdo-clio-timer-flablode-cascade-slack.md) (CLIO timers; impact medium — read `0x0220` before Portfolio init, mask-probe `0xFFFF_FFFF`, sweep `FLABLODE` and cascade across disabled slots on Green and Anvil)
- [U-1046 — CLIO VINT0/VINT1 field gating and H/V sync windows](U-1046-tdo-clio-vint-field-and-hv-windows.md) (CLIO video sync; impact high — log `(VCNT, HCNT, F0)` in `VINT0`/`VINT1` FIQ handlers on NTSC and PAL hardware, sweep `VINT` around `HCNT = 4..6`, verify whether `VCNT` 0..3 appear)
- [U-1047 — CLIO nFIQ MCLK-high gating and set/clear write races](U-1047-tdo-clio-fiq-mclk-gating-and-races.md) (CLIO interrupts; impact medium — timer-synced ARM60 sweep of `ClrInt0Bits`/`ClrInt0EnBits` against underflow edges and FIQ unmask; logic analyser on `MCLK`/`nFIQ`)
- [U-1048 — CLIO SEED/RAND and DSPP NOISE LFSR polynomials](U-1048-tdo-clio-seed-rand-and-dspp-noise-lfsr.md) (CLIO/DSPP PRNG; impact low — load known seeds to `0x0038`, sample consecutive `0x003C` and `0x17F0` reads at fixed `X25M` spacing to recover polynomials)
- [U-1049 — CLIO XBUS TYPE0..4 timing, CREADY timeout and XFRCNT tails](U-1049-tdo-clio-xbus-timing-cready-timeout-xfrcnt.md) (CLIO XBUS; impact medium — time absent-unit `RD_POL` abort against CLIO timers; inspect DRAM tail bytes on `XFRCNT % 4 != 0`)
- [U-1050 — CLIO watchdog RC timing, SOFTRES retention, ADBIO and Anvil extensions](U-1050-tdo-clio-watchdog-softres-adbio-anvil.md) (CLIO reset/GPIO; impact medium — dump CLIO registers across `PON`, `SOFTRES`, `SOFTRES|CLRDIP`, and forced `ROD` on FZ-1 Green and FZ-10 Anvil; time `WDOG` pin charge)
- [U-1051 — CLIO internal DMA requester priority and 14-tick inter-burst gap](U-1051-tdo-clio-dma-arbiter-priority-and-gap.md) (CLIO DMA; impact medium — run competing EI/EO audio and XBUS DMAs simultaneously and log MADAM `CurAddr` progression and `BADBITS`)
- [U-1052 — DSPP pipeline COMPUTE_WAIT stalls and MOVE/write-back hazards](U-1052-tdo-dspp-pipeline-compute-wait-and-hazards.md) (DSPP timing; impact high — DSPP `0x0EF` (`DSPPCNT`) delta benchmark on Green and Anvil covering transfer, ALU, multiply, MAC, indirect, 2/3-reg, `MOVE`-adjacent, and `BFM` sequences)
- [U-1053 — DSPP OP_MASK bit order, BSEL=1000 rotate, 0x8000*0x8000, and ALU C/V flags](U-1053-tdo-dspp-opmask-rotate-multiply-and-flags.md) (DSPP ISA; impact medium — DSPP micro-probe logging EO quick-out latches for single-bit `OP_MASK`, `BSEL=1000` rotate under `C=0/1`, `0x8000*0x8000`, and `NEG`/`ADDC`/`SUBB`/`A±1` flags)
- [U-1054 — DSPP AudioOutStatus (0x0EB) bit layout, 64-bit DAC buffer, and overrun DSPPError](U-1054-tdo-dspp-audio-status-dac-buffer-and-overrun.md) (DSPP DAC/overrun; impact medium — `AUDLOCK=0` write-count sweep of `0x3FE`/`0x3FF` sampling `0x0EB`, plus forced overrun and operand-fault readback of `0x17FC`)
- [U-1055 — DSPP FIFO DMA watermarks, 1-tick EI refill, CPU EI queue, and 0x3FD flush](U-1055-tdo-dspp-fifo-watermarks-refill-and-flush.md) (DSPP FIFOs; impact medium — step-pop EI FIFO logging `0x0D0`/`0x0380`, test consecutive-tick `0x0F0` reads, and test `0x3FD` flush with 1/2/3/5 samples)
- [U-1056 — DSPP host mirrors, DSPPDMA (0x17E0), DSPPGW-step, and semaphore latency](U-1056-tdo-dspp-host-mirrors-dsppdma-step-semaphore.md) (DSPP host; impact low — sentinel writes to `0x1C00`/`0x2800`, CRC-15 DMA test, `DSPPGW-step` PC trace, and ARM-to-DSPP semaphore tick latency)
- [U-1057 — 3DO board analog audio filter response, AK4316 DAC, and mute calibration](U-1057-tdo-board-analog-audio-filter-and-dac-calibration.md) (Board audio; impact low — sweep impulse/sine/noise through DSPP and capture loaded RCA, controller-port headphone, and `ADBIO` mute transients across FZ-1, FZ-10, GoldStar, and Sanyo)

- **Blocked** — [U-1060, drive timing and DMA](U-1060-3do-drive-speed-and-dma.md). Capture sector readiness, host bus transfer cadence, interrupts and progress during stock boot and steady reads.
- **Blocked** — [U-1061, XBUS enumeration](U-1061-3do-drive-variants-and-enumeration.md). Record the selection and ID exchange for each fitted mechanism and board revision.
- **Blocked** — [U-1062, command framing](U-1062-3do-mei-command-variants.md) and [U-1065, sector/TOC variants](U-1065-3do-alternate-sector-and-toc.md). Capture normal and alternate address and reply shapes, plus cancellation and seek transitions.
- **Blocked** — [U-1063, audio controls and Q](U-1063-3do-cdda-controls-and-q.md). Compare drive commands, delivered Q and playback on known indexed audio/mixed-mode media.
- **Blocked** — [U-1064, media change](U-1064-3do-tray-and-media-change.md). Trace tray and lid events with an empty drive, insertion and replacement during a transfer.
- **Blocked** — [U-1066, CD-R readability](U-1066-3do-cdr-readability.md). Compare focus, TOC availability and ordinary reads with pressed and recordable control media.
- **Blocked** — [U-1067, stock boot](U-1067-3do-stock-boot-observations.md). Record normal transfer and handoff milestones with known-good authenticated media for each firmware profile.

U-1068 and U-1069 start with period documentation and filesystem metadata.

All items below are **blocked** until real 3DO hardware (FZ-1 Green, FZ-10 Anvil, retail peripherals, and FMV cartridge) is available in the lab (M-3DO decision D13).

- [U-1070 — PBUS DMA serial timing and outgoing buffer latency](U-1070-tdo-pbus-dma-timing-and-outgoing.md) (**blocked**; Control Port PBUS; impact high — logic analyser on `PBCLK`, `PBDO`, `PBDI`, and VSync on FZ-1 and FZ-10 while sweeping `PBUS_LEN` 4..196 bytes, polling `PLAYXEN`/`VCNT` at `INT1_PLYINT`, and aborting mid-transfer)
- [U-1071 — PBUS hot-plug, pull-up noise, and mixed-chain limits](U-1071-tdo-pbus-hotplug-and-mixed-chains.md) (**blocked**; Control Port topology; impact medium — PBUS sniffer with mixed pad/mouse/flightstick/light-gun/splitter chains, `PBVCC` current draw, hot-plug transient bytes, and 1-gun vs 2-gun enumeration in *Crime Patrol* / *Mad Dog II*)
- [U-1072 — 3DO Light Gun oscillator, reset edge, luminance threshold, and PAL constants](U-1072-tdo-lightgun-timer-and-optics.md) (**blocked**; Light Gun `0x4D`, companion to [U-0014](U-0014-md-light-gun-latch-timing.md); impact medium — NTSC and PAL console calibration disc with original GameGun aimed at a CRT or synced LED fixture, logging 5-byte PBUS packets across white/blue/black frames and with/without a splitter)
- [U-1073 — Analog Flightstick calibration/output, Mouse overflow/sign, and 6-button/arcade IDs](U-1073-tdo-flightstick-mouse-arcade-edges.md) (**blocked**; PBUS peripherals; impact low — capture raw PBUS packets from CH Products Flightstick Pro, Panasonic 3DO Mouse `FZ-JM1`, Capcom 6-button pad, and Hori Fighting Stick 3DO)
- [U-1074 — NVRAM Slow Bus byte-lane accesses, aborts, and factory format bytes](U-1074-tdo-nvram-lanes-aborts-and-format.md) (**blocked**; NVRAM SRAM; impact medium — privileged ARM60 probe running `LDR`/`STR` and `LDRB`/`STRB` across all four byte lanes of `0x0314_0000` while logging `MADAM.Abortbits` and wait cycles; dump virgin SRAM right after retail BIOS format)
- [U-1075 — Kanji ROM Anvil decode, `ADBIO` readback, and Sanyo TRY dump](U-1075-tdo-kanji-rom-anvil-and-adbio.md) (**blocked**; Kanji ROM; impact medium — probe `0x0300_0000`, `0x0380_0000`, `0x0600_0000`, `ADBIO`, and `MADAM.AnvilFeature` bit 5 on `FZ-1J`, `FZ-10JA`, US `FZ-1`, and Sanyo `IMP-21J`; hash authentic Sanyo TRY Kanji ROM)
- [U-1076 — Control Port `HC4066` audio passthrough truth table and attenuation](U-1076-tdo-pbus-audio-passthrough.md) (**blocked**; Control Port audio; impact low — send outgoing codes `00`..`11` to `FZ-JP1X` and GoldStar pads with distinct L/R tones and measure headphone jack routing across 1..8 chained pads)
- [U-1077 — FMV cartridge absent-slot timeout, variant IDs, and DMA thresholds](U-1077-tdo-fmv-cartridge-survey.md) (**blocked**; post-demo #903; impact low — capture `CREADY-` / `ABT_CLIOT` timing on an empty slot, then record `FMVID`, `LFSRREG` ROM reads, and CL450/AV110 DMA bursts on `FZ-FV1`, `FZ-FV10`, and GoldStar DVM)

## Atari Jaguar (`jaguar`)

- **Blocked** — [U-2800, Board open bus and absent DRAM](U-2800-jag-open-bus-and-absent-dram.md). Read empty board apertures after driving known bus values.
- **Blocked** — [U-2801, Physical console ROM mirrors](U-2801-jag-console-rom-mirrors.md). Compare ROM select and address strobes across K and M boards.
- **Blocked** — [U-2802, First coprocessor bus cycle after reset](U-2802-jag-reset-lock-and-first-bus-cycle.md). Trace first coprocessor bus activity during ordinary retail startup.
- **Blocked** — [U-2803, Retail startup timing and handoff state](U-2803-jag-retail-boot-handoff.md). Capture ordinary startup and first game fetch with the same retail cartridge.
- **Blocked** — [U-2805, IPL1 and interrupt acknowledge timing](U-2805-jag-ipl1-iack-pending-sources.md). Capture IPL1, IACK and INT1/INT2 with two pending sources.
- **Blocked** — [U-2806, GPU reset lock](U-2806-jag-gpu-bootstrap-completion.md). Passively observe the first host access to the GPU during an ordinary stock startup.
- **Blocked** — [U-2807, Cartridge rejection observation](U-2807-jag-cart-rejection-observation.md). Compare retained retail startup traces with the visible rejection screen.
- **Blocked** — [U-2808, Cartridge ROM decode](U-2808-jag-cart-rom-decode.md). Capture upper ROM1 reads on physical cartridge boards.
- **Blocked** — [U-2819, Internal ASIC register effect cost](U-2819-jag-asic-effect-cost.md). Measure register strobes and CPU waits on Tom and Jerry.
- **Blocked** — [U-2810, Grant, release and interrupt ties](U-2810-jag-grant-release-and-interrupt-ties.md). Sweep requester and CPU interrupt timing around a grant boundary.
- **Blocked** — [U-2811, Refresh threshold and OP STOP](U-2811-jag-refresh-threshold-and-op-stop.md). Trace RAS and CAS at the refresh threshold and at OP STOP.
- **Blocked** — [U-2812, DRAM bank and row retention](U-2812-jag-dram-bank-row-retention.md). Trace per-bank RAS and CAS during row changes and intervening traffic.
- **Blocked** — [U-2813, Split transfer and external handshake](U-2813-jag-split-transfer-handshake.md). Capture AS, DTACK, BGACK and memory strobes across split accesses.
- **Blocked** — [U-2814, Host-port access sizes and ordering](U-2814-jag-host-port-access-sizes.md). Compare host-port readback and coprocessor RAM for distinct access widths.
- **Blocked** — [U-2815, Unpopulated DRAM reads and acknowledgements](U-2815-jag-unpopulated-dram-reads.md). Probe the unpopulated DRAM aperture from each bus master.
- **Blocked** — [U-2816, External master daisy-chain timing](U-2816-jag-external-master-daisy-chain.md). Trace the external request and grant pins with a synthetic requester.
- **Blocked** — [U-2817, OP preemption and short Jerry grants](U-2817-jag-op-preemption-and-jerry-grant-errata.md). Check OP preemption and closely spaced Jerry grants on named revisions.
- **Blocked** — [U-2818, NTSC and PAL bus timing calibration](U-2818-jag-timing-fit-across-boards.md). Repeat the same access probes on PAL and another NTSC revision.

## Atari Jaguar Tom

- **Blocked** — [U-2835](U-2835-jag-op-bus-and-pass-deadline.md). Trigger OP passes while forcing page transitions and RELEASE changes. Correlate DRAM strobes, line-buffer writes, GPU IRQ3 and delayed OBF with the next HDB edge.
- **Blocked** — [U-2836](U-2836-jag-op-malformed-lists.md). On a resettable fixture, issue null and cyclic links, misaligned headers, reserved object types and invalid depths. Record last fetched addresses and line-buffer or IRQ effects.
- **Blocked** — [U-2837](U-2837-jag-op-scaling-edges.md). Draw striped objects across the buffer boundaries at fractional and zero scale. Sweep FIRSTPIX, reflect and 24-bit depth, then read the mutated phrases.
- **Blocked** — U-2838. Seed A/B with distinct patterns, write through the current alias and 32-bit aperture immediately around both HDB events, and correlate reads and scanout with BGEN.
- **Blocked** — U-2839. Sweep VDE, VI and HDB2 across field and blanking edges on NTSC and PAL boards. Capture HC/VC, CPU IRQ, sync and RGB.
- **Blocked** — U-2840. Capture digital RGB ahead of the encoder for every CRY chroma at multiple intensities, including 0, 1, 254 and 255. Sweep bit 0 and green levels in VARMOD.
- **Blocked** — U-2841. Sample PIT register readback just before and after reload, and time CPU/GPU IRQs after byte and word writes to both registers.

- **Blocked** — [U-2820, Pipeline and interrupt entry](U-2820-jag-jrisc-pipeline-and-irq-timing.md). Run synthetic dependent and independent ALU, LOAD, STORE, MOVEI and DIV chains on both cores. Sweep the IRQ edge, local fetch alignment, and stack location. Log timer deltas and observe bus request, grant and write strobes.
- **Blocked** — [U-2821, Scoreboard collision windows](U-2821-jag-jrisc-scoreboard-races.md). Sweep producer-to-consumer distance and base, index, data and bank aliases for DIV and all load sizes, with fetches from local RAM and controlled main RAM. Record target register values and store data on both cores.
- **Blocked** — [U-2822, Prefetch, branch redirect and single-step](U-2822-jag-jrisc-prefetch-redirect-and-step.md). Sweep local/external source and destination, halfword position, wait states, taken condition, and delay-slot opcodes. Compare first issued opcode and fetched halfwords against bus timing. Repeat with external MOVEI as the first stepped instruction.
- **Blocked** — [U-2823, FLAGS retirement and IRQ bank timing](U-2823-jag-jrisc-flags-retirement-and-irq-bank.md). Store FLAGS through direct and indexed addressing, then test immediate and padded branches, ADDC, MOVEI, and MMIO readback. Repeat for host writes and an IRQ or IRQ return, observing which physical bank receives writes.
- **Blocked** — [U-2824, Local width and external alignment](U-2824-jag-jrisc-memory-width-and-alignment.md). Fill SRAM and external RAM with distinct lane patterns. Sweep each opcode over address low bits 0–7, the ends of SRAM, MMIO vs SRAM, and differing external device widths. Read back complete rows and capture bus lanes.
- **Blocked** — [U-2825, GPU HIDATA clobber and phrase timing](U-2825-jag-jrisc-hidata-overwrite-and-phrase-phase.md). Seed HIDATA and external data lanes with distinct patterns. Sweep read widths and alignments, ISR entry between LOADP and HIDATA read, and changing HIDATA between consecutive STOREPs under varied bus contention.
- **Blocked** — [U-2826, Divider mode, remainder and restart](U-2826-jag-jrisc-division-busy-and-raw-remainder.md). Sweep DIVCTRL bits alone, zero, exact multiples, divisors with bit 31 set and fixed-point overflow. Vary second DIV issue separation 0–20 ticks and depend on source, dividend or neither, with and without a dependent filler.
- **Blocked** — [U-2827, Matrix and MAC timing and state](U-2827-jag-jrisc-matrix-and-mac-state.md). Time N=3–15 in both stride modes with and without host I/O, then try N=0–2 and a coefficient list crossing R31. Compare consecutive products, MTXA, RESMAC and DSP D_MACHI.
- **Blocked** — [U-2828, ALU edge results and flags](U-2828-jag-jrisc-alu-edge-results.md). Seed every ZNC combination, execute one instruction, then read FLAGS and branch on each flag. Sweep quick shift count 32, carry and borrow edges, signed clamp boundaries, packed CRY, exceptional mantissas and both mismatched SAT32S high-byte/sign cases.
- **Blocked** — [U-2829, External arbitration and Jerry host access](U-2829-jag-jrisc-dsp-grant-and-host-timing.md). Probe a DSP external load then store, sweeping consumption of the load, grant spacing, arbitration with OP/blitter and DMAEN. Capture bus request/grant and data. Sweep host reads of Jerry space at all IOSPEED settings.
- **Blocked** — [U-2830, Reset, MMIO and stopped-core state](U-2830-jag-jrisc-mmio-reset-and-stop-state.md). After cold and warm reset sample every control port, both register banks and SRAM before initialization. With each GO/step state inject each IRQ source, write PC and CTRL from each master, and sweep END bits with ordered and reversed halfword accesses.
- **Blocked** — [U-2831, Reserved decode and illegal sequences](U-2831-jag-jrisc-reserved-decode-and-illegal-sequences.md). Use SRAM-only kernels with a watchdog and no active peripherals. Sweep all unused fields, PACK A=2–31, DSP opcode 62, and each sequence, with known PC and data sentinels. Repeat with IRQ injection where the errata mention it.
- **Blocked** — [U-2832, Guest-fault evidence](U-2832-jag-guest-fault-evidence.md). Capture host GPU SRAM mailbox reads and writes with GO set, including aligned and reverse-order transfers.
- **Blocked** — [U-2842, Active register writes and undocumented reads](U-2842-jag-blitter-active-register-writes.md). Trace byte, word and long writes to each register group in an active blit. Record the next address, inner count, status and post-blit readback.
- **Blocked** — [U-2843, Address masks, depth offsets and step edges](U-2843-jag-blitter-address-step-edges.md). Sweep A2 wrap, Z offsets 0–7, UPDA1F/UPDA1 combinations and A1 DDA Y sign. Capture the transferred addresses and pointer readback.
- **Blocked** — [U-2844, Collision stop timing and bus ownership](U-2844-jag-blitter-collision-stop-phase.md). Trigger each comparator on the first, middle and last pixel with and without Z writes. Record bus grant, status, pointers, count and the transfer after each strobe.
- **Blocked** — [U-2845, Packed alignment and comparator modes](U-2845-jag-blitter-packed-colour-alignment.md). Sweep every source/destination offset at 1/2/4bpp, then expand walking bits into each phrase format using distinct source, pattern and destination bytes.
- **Blocked** — [U-2846, Carry gates, arithmetic conflicts and pixel depth inhibit](U-2846-jag-blitter-adder-and-z-conflicts.md). Sweep carry boundaries and signed extremes with TOPBEN and TOPNEN independent, then vary Z controls and BKGWREN while recording lane data and write strobes.
- **Blocked** — [U-2847, DMA cadence and Object Processor preemption](U-2847-jag-blitter-dma-cadence.md). Capture request, grant and write signals for each transfer port, alignment and page condition, including disabled DSTEN and BUSHI during an OP header.
- **Blocked** — [U-2848, A1 clip timing and destination masks](U-2848-jag-blitter-clip-timing.md). Sweep both sides of each clip boundary with DSTA2, unaligned clip widths, CLIP_A1 clear, DDA jumps and DSTWRZ. Record colour and Z separately.
- **Blocked** — [U-2849, Counter sign transitions and hung transfers](U-2849-jag-blitter-counter-hang.md). Capture counts zero, 1, $7FFF, $8000 and $FFFF with even and odd starts in sub-byte phrase mode. Trace continued writes, active count writes and reset.

## Atari Jaguar Jerry

- **Blocked** — [U-2850, Jerry pending latches for disabled sources](U-2850-jag-pending-latch-enables.md). A console ROM that runs a timer with its enable clear, reads `$F10020`, then repeats with Tom's enable in both states.
- **Blocked** — [U-2851, Serial port reset values and word-strobe phase](U-2851-jag-ssi-reset-strobe-phase.md). A console ROM that reads `SSTAT` around the serial interrupt with `RISING` and `FALLING`.
- **Blocked** — [U-2852, Which speaker `$F1A148` drives](U-2852-jag-dac-channel-wiring.md). A console ROM that writes a tone to `$F1A148` only, recorded from the line outputs.
- **Blocked** — [U-2854, PWM DACs and the joystick audio-enable bit](U-2854-jag-pwm-dac-audio-enable.md). A console ROM that plays a tone with bit 8 in both states, and one that drives only the PWM DACs.
- **Blocked** — [U-2855, Wave ROM: undefined tables and revisions](U-2855-jag-wave-rom-origin.md). Dump the window from consoles of several revisions and compare hashes.
- **Blocked** — [U-2856, Timer zero values, restart and readback phase](U-2856-jag-timer-edge-cases.md). A console ROM that samples the readback registers against the GPU after each kind of write.
- **Blocked** — [U-2857, UART transmit interrupt and start-bit phase](U-2857-jag-uart-interrupt-start-bit.md). A two-console or loopback ROM.
- **Blocked** — [U-2858, Jerry UART launch and baud-change phase](U-2858-jag-uart-launch-phase.md). Time the transmit pin and ASI interrupt around ASIDATA and ASICLK writes.
- **Blocked** — [U-2859, Jerry DSP host byte writes](U-2859-jag-dsp-host-byte-lanes.md). Compare isolated 68000 byte writes to DSP RAM and control for both BIG_IO settings.

## Atari Jaguar CD (M-JAG)

- **Blocked** — [U-2860, Butch bus decode and FIFO phase](U-2860-butch-decode-and-fifo.md). On Butch 1 and Butch 2, capture bus and serial strobes while reading both FIFO ports at byte, word and longword widths, across seek, empty and full.
- **Blocked** — [U-2861, DSA wire replies and timing](U-2861-butch-dsa-wire-replies.md). Capture DATA, STROBE and ACK with guest bus cycles on stock units. Compare short/long seeks, both speeds, pause/resume, status, short/long TOCs and a multi-session disc.
- **Blocked** — [U-2862, Subcode and Butch interrupts](U-2862-butch-subcode-and-irq.md). Capture both SUBDATA registers, SBCNTRL, SB_TIME and Jerry external IRQ around known audio and CD+G subcode, time matches and a recoverable read error.
- **Blocked** — [U-2863, Lid, media change and reset](U-2863-butch-reset-and-media-change.md). Trace the lid switch, reset pins, FIFO, DSA traffic and TOC validity during empty boot, close-empty, insert, open during playback, and a stock BIOS 4.x disc swap.
- **Blocked** — [U-2864, Stock CD firmware pairings](U-2864-jaguar-cd-firmware-pairings.md). Record console and CD ROM hashes, board revisions, first fetches, TOC availability and the guest handoff for known-good licensed media on the corresponding boards.
- **Blocked** — [U-2865, CD EEPROM signaling and defaults](U-2865-butch-cd-eeprom.md). Scope register writes against CS, SK, DI and DO. Collect read-only hashes from untouched units by revision and record ready/busy timing on a sacrificial replacement chip.
- **Blocked** — [U-2866, Physical Memory Track decode and handoff](U-2866-jaguar-memory-track-board.md). Trace address and byte strobes on original Atmel and AMD cartridges through cold boot, ID entry/exit, the RAM routine handoff, save, soft reset and reload.
- **Blocked** — [U-2867, External serial clock behavior](U-2867-butch-external-serial-clock.md). Probe the serial bit/word clocks, data and DSP IRQ while toggling CD_jeri and SMODE during 1× audio, 2× data, pause and seek.
- **Blocked** — [U-2868, Frog Feast and Robinson's Requiem session-2 addresses](U-2868-jaguar-cd-session-two-start.md). Capture full TOC and sub-Q across the session boundary from both original pressings.
- **Blocked** — [U-2869, Missing pregap and lead-in bytes during boot](U-2869-jaguar-cd-missing-pregap-boot.md). Capture complete media from the identified pressings and unmodified BIOS boot traces on a retail Jaguar CD.

## Atari POKEY

- [U-1935, Cold state](U-1935-pokey-cold-latches.md). Capture initial registers before the first write across identified chips.
- [U-1936, Prescaler phase](U-1936-pokey-prescaler-init-phase.md). Sweep INIT width and compare prescaler and IRQ phases.
- [U-1937, Timer writes](U-1937-pokey-timer-write-overlap.md). Sweep AUDF, AUDCTL and STIMER around a pending borrow.
- [U-1938, Polynomial phase](U-1938-pokey-polynomial-phase.md). Switch width or pulse INIT while tracing RANDOM and audio.
- [U-1939, Audio edges](U-1939-pokey-audio-edge-order.md). Capture half-clock pulses across audio control writes.
- [U-1940, IRQ aperture](U-1940-pokey-irqen-aperture.md). Sweep IRQEN relative to a timer pulse and sample the IRQ pin.
- [U-1941, Key sampling](U-1941-pokey-key-sample-edges.md). Drive KR1/KR2 either side of a scan boundary.
- [U-1942, Pot transitions](U-1942-pokey-pot-transition.md). Drive threshold crossings around counter steps and mode switches.
- [U-1943, Serial timing](U-1943-pokey-serial-pin-timing.md). Capture serial and audio edges across framing and mode changes.
- [U-1944, DAC load](U-1944-pokey-dac-load.md). Measure the raw pin transfer across DAC codes and loads.

## All compositions

- [U-0059 — Same-edge grant winners, tie priority, and reset clock phase per board](U-0059-all-same-edge-grants-reset-phase.md) (Bus arbitration (all systems); impact high — determinism claims rest on unmeasured ties; E-clock phase shares the U-0085 ROM)
- [U-0120 — Effect edge per bus and target](U-0120-all-bus-effect-edge.md) (Bus cycle effect edge; impact high — one writer/observer pair per bus)
- [U-0123 — Reset between grant and effect](U-0123-all-reset-between-grant-and-effect.md) (Bus cycle / reset; impact medium — per bus)
- [U-0124 — Same-instant dual-port write winner](U-0124-all-same-instant-write-winner.md) (Dual-port write order; impact medium — per shared memory)
- [U-0599 — SH pair TAS bus lock](U-0599-32x-sh-pair-tas-bus-lock.md) (SH↔SH TAS atomicity; impact medium — run `testroms/x32/peer` cases 4–6 on a real 32X)
- [U-2872 — Lines read for non-standard row codes](U-2872-jag-ports-unused-row-codes.md) (blocked: needs a real Atari Jaguar)
- [U-2873 — Mouse and rotary timing and rest position](U-2873-jag-ports-quadrature-timing.md) (blocked: needs a real Atari Jaguar)
- [U-2875 — Real EEPROM program and erase times](U-2875-jag-cart-eeprom-timing.md) (blocked: needs a real Atari Jaguar)
- [U-2876 — Reads while a controller is inserted or removed](U-2876-jag-ports-hot-plug.md) (blocked: needs a real Atari Jaguar)
- [U-2877 — DO after the sixteenth data bit](U-2877-jag-cart-eeprom-read-overrun.md) (blocked: needs a real Atari Jaguar)
- [U-2878 — Machine state at executable entry](U-2878-jag-cart-sideload-state.md) (blocked: needs a real Atari Jaguar)

Suggested order once hardware exists: E1.7 template first, then the `32x` contention /
framebuffer pair, the `mcd` seek + Word RAM pair, and the `md` VDP-slot + arbiter pair;
low-impact and pin-fixture items batch onto shared probe ROMs where the `U-` file says so.

## Game Boy Advance (`gba`)

- [U-2610 — Video memory](U-2610-gba-vram-hole.md). Sweep reads and writes across 06017FFE–0601C000 in each mode with known residue and timed visible-line and forced-blank probes.
- [U-2611 — Open bus](U-2611-gba-open-bus-lanes.md). Use distinct halfwords for instruction beats and previous LDR results, then sample aligned and unaligned reads across unused and mixed MMIO words.
- [U-2612 — BIOS protection](U-2612-gba-bios-latch.md). Compare protected reads after verified BIOS paths with distinct final instruction and data reads; use a boot fixture if available.
- [U-2613 — Internal WRAM control](U-2613-gba-wram-control.md). Use cartridge-resident code to sweep bits 0/5 and fields D–F with separately identified AGB, AGS and OXY boards. Recover lock probes by power cycle.
- [U-2614 — Undocumented MMIO](U-2614-gba-unknown-mmio.md). Probe bytes and wide reads around the port on cold and warm starts, then compare visible hardware behavior before and after writes.
- [U-2615 — Prefetch capacity](U-2615-gba-prefetch-full.md). Time bursts after enough internal work to fill the queue, then cross a boundary or change instruction width with buffered words present.
- [U-2616 — Prefetch turnaround](U-2616-gba-prefetch-turnaround.md). Perform ROM data reads and WAITCNT writes at every halfword phase in all three windows and compare subsequent timed code fetches.
- [U-2617 — Game Pak strobes](U-2617-gba-cart-strobes.md). Use a programmable cartridge to log address, data and strobes during a width and DMA-channel sweep.
- [U-2618 — DMA residue](U-2618-gba-dma-residue.md). Probe an invalid first read after cold reset, then vary DMA channel, CPU idle, CPU data/execute traffic and a preemption using distinct words.
- [U-2619 — DMA control races](U-2619-gba-dma-control-races.md). Sweep byte versus halfword enable, cancellation clocks and writes by the active DMA to its own control. Record committed units and IRQ.
- [U-2620 — DMA3 capture and DRQ](U-2620-gba-dma3-special.md). Vary enable relative to line 162 and repeat across frames. Use a controllable cartridge pin to timestamp DRQ and observe beats.
- [U-2621 — Timer enable edge](U-2621-gba-timer-enable-edge.md). Stop at FFFF, re-arm on every phase and capture adjacent reads and IF while a predecessor overflows before, on and after enable.
- [U-2622 — IRQ request race](U-2622-gba-irq-race.md). Acknowledge IF on each cycle around an artificial timer event, sampling readback and exception entry with independently varied IE, IME and CPSR.I.
- [U-2623 — Keypad compare](U-2623-gba-keypad-reassertion.md). Use a programmable button fixture to press extra keys, clear IF on a held match and rewrite KEYCNT with unchanged and partial masks.
- [U-2624 — STOP wake](U-2624-gba-stop-wake.md). Capture clocks and first post-STOP instruction timing using independently timed keypad, Game Pak and serial edges, sweeping IE/IME.
