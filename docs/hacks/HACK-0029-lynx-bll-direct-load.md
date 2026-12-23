<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0029 — Atari Lynx BLL .o direct load

- Status: active
- Affects: Atari Lynx BLL `.o` (`BS93`) direct RAM homebrew executables (no stock encrypted cartridge bootstrap; identified by `[$80, $08]` + `"BS93"` header and full image / payload SHA-1 & SHA-256).
- Component: `top-core` (`lynx`, `HackId::LynxBllDirectLoad`)
- Symptom without the hack: BLL `.o` executables carry no RSA-encrypted cartridge bootstrap and cannot boot through the stock 512-byte Atari Lynx boot ROM (`lynx-boot`), which expects an encrypted first-stage frame on `RCART0`.
- What the hack does: Validates the 10-byte big-endian `BS93` header strictly before any mutation (`len > 10`, `bytes[0..2] == [$80, $08]`, `bytes[6..10] == "BS93"`, `total_len > 10`, `bytes.len() >= total_len`, `load_addr + (total_len - 10) <= $FC00`), zeroes 64 KiB DRAM, loads the payload directly into DRAM at `load_addr`, and synthesizes post-boot CPU and Mikey state (`PC = load_addr`, `A/X/Y = 0`, `S = $FF`, `P = $34` with `I = 1, D = 0`, `TIM0BKUP = $9E`, `TIM0CTLA = $18`, `TIM2BKUP = $68`, `TIM2CTLA = $1F`, `DISPCTL = $09`, `PBKUP = $29`, zeroed palette `$FDA0..=$FDBF`, `MAPCTL = $0C`).
- Hypothesis about the real hardware behaviour: On real Atari Lynx hardware, BLL `.o` binaries are transferred over ComLynx into DRAM by a resident BLL loader cartridge that already completed the stock 512-byte boot ROM sequence; exact handoff CPU/Mikey register values and remaining RAM contents depend on the loader revision ([U-2258](../unknowns/U-2258-lynx-bll-direct-load-handoff-and-epyx-headerless.md)).
- Evidence that would settle it: Capturing the exact CPU and Mikey register state handed off by 42Bastian's real BLL cartridge loader on hardware (`U-2258`), or replacing direct RAM loading with a boot-ROM-authenticated ComLynx BLL loader stub.
- References: [ADR-0027](../adr/0027-atari-lynx-family.md) (§9.2, §11.3), [U-2258](../unknowns/U-2258-lynx-bll-direct-load-handoff-and-epyx-headerless.md), `crates/top-cart/src/lynx/mod.rs`, `crates/top-core/src/lynx/cart.rs`.
- Disable / integrity policy: Enabled by default (`default = true`) for BLL `.o` media; disable via `LynxConfig { bll_direct_load: false, .. }` so strict mode refuses BLL cleanly without mutating live state. Bound into machine launch and `File` savestate identity, visible via `System::<Lynx>::lynx_active_hack()`, and unconditionally refused under all integrity claims (`Hardcore`, `Ranked`, `Verify`).
- Removal criteria: Replace if a verified stock-boot-ROM ComLynx BLL stub flow supersedes direct RAM loading or hardware captures settle the exact BLL handoff contract.
- Provisional part in code: `BLL_HANDOFF_MIKEY`, `BLL_HANDOFF_MAPCTL` and `bll_cpu` in `crates/top-core/src/lynx/board.rs`, with the zero fill of DRAM. Nothing else in the direct load is an assumption.
- Issue: #2264 (open: needs the hardware capture below)

## Test design

Goal: the CPU, Mikey, `MAPCTL` and DRAM state at the instant a real BLL loader
jumps to the program it received. That state replaces the table
`BLL_HANDOFF_MIKEY`, `BLL_HANDOFF_MAPCTL` and `bll_cpu` in
`crates/top-core/src/lynx/board.rs`, which today follows one emulator.

Equipment: one identified Lynx I and one Lynx II, a BLL loader cartridge (note
its revision and the SHA-1 of its image), a ComLynx serial adapter and a host
that uploads and logs.

Probe program (original, built as a `BS93` `.o`; only its hash is stored):

1. First instructions, before anything else changes a register: store `A`, `X`
   and `Y`; `PHP`, `PLA` and store `P`; `TSX` and store `S`.
2. Copy every Mikey and Suzy register that reads back into a buffer: the eight
   timers (backup, control A, count, control B), the audio channels, the
   palette `$FDA0..=$FDBF` and the serial control register.
3. State that does not read back is taken from behaviour:
   - `MAPCTL`: for each of the four overlays (Suzy, Mikey, ROM, vectors) write
     a pattern and read it back. RAM keeps the pattern and hardware does not.
     Hash `$FE00..=$FFF7` to tell the boot ROM from RAM.
   - `DISPCTL` and the display address: fill the frame buffer the loader left
     selected with a known picture and photograph the screen (colour depth,
     flip, which buffer is shown).
   - `PBKUP`: software cannot observe it. Record it as "not observable" unless
     a scope on the LCD lines is available.
4. DRAM: a checksum per 256-byte page of `$0000..=$FBFF` outside the program,
   and a full dump of the zero page and the stack page (what the loader left).
5. Only then set up the UART and send the whole record to the host.

Runs: ten uploads after a cold power-on, ten after a program returned to the
loader, on both models and on every loader revision at hand. A field that
differs between runs is not part of the contract; record it as free.

Emulator half, no hardware needed: when the same loader image is supplied by
hash, boot it through the stock boot ROM in the Exact profile, upload the probe
through the modelled ComLynx and compare with the capture.

What each outcome means:

- stable capture, equal to the emulator run of the loader: the direct load
  becomes a cited model of that loader's handoff, and HACK-0029 is removed (the
  option stays as a loader alternative, like an HLE boot);
- stable capture that differs from the table: replace the table, cite the
  capture, same removal;
- the state depends on the loader revision: the table becomes one row per
  revision and the launch names the revision.

No such run has been made.
