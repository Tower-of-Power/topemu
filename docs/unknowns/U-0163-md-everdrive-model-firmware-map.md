---
system: md
component: "Mega EverDrive / PRO"
question: "Which firmware builds match the published map, the $A130F1 alias, and bank 30/31 save placement?"
impact: medium
impact_note: mapper tests pass on one firmware only
---
# U-0163 — EverDrive model and firmware map

- System: `md`
- Component: Mega EverDrive / PRO flash cart
- Impact: **medium** — a homebrew mapper test will pass on one firmware and fail on another
- Source keys: Krikzz extended_ssf-v2.txt, 2014-09-22, and the original Mega EverDrive v1 text (`official` for those documents); mega-ed-pub@7064f45 `map_ssf.sv`, `base_io.sv`, `everdrive.h` (`official` for that reference HDL).

## Question

Which X5, X7, original Mega EverDrive and PRO/CORE firmware builds implement the published extended-SSF map, the `$A130F1` odd-byte bank alias, bank 30/31 save placement, D11 `#CART`, and any selector beyond 16 MiB? How much PSRAM is populated in each revision, and where does it mirror or leave the bus undriven?

## Why it matters

The reference HDL updates window 0 from an odd-byte write at `$A130F1` without the D15 gate and without writing CTRL. The markdown document says word-only writes. X-series backup is the upper 256 KiB of bank 31. The PRO HDL maps all of bank 31. The original MED v1 text copies the first 32 KiB of bank 28. Shipping OS builds can drop the math registers and can differ from the public FPGA.

## What the references say

- **extended_ssf-v2.txt** — eight windows, banks 0–31, CTRL0 bits, banks 30–31 reserved, bank 31 upper 256 KiB is battery SRAM (`official` for that text).
- **map_ssf.sv** — D15 gates CTRL0, low strobe triggers the write, address bit 0 is not part of the bank index, reset is identity banks 0–7 with CTRL clear (`official` for the reference).
- **No measurement** compares those documents to a named X5, X7 or PRO OS revision (`unknown`).

## How it could be settled

Run one RAM-resident register test on each named PCB and OS revision. Record window 0 after a word write with D15 clear, after an odd-byte write at `$A130F1`, and after selecting banks 30 and 31. Read the version string first.

## Current implementation choice

The emulator currently makes these choices pending revision-specific evidence:

- Empty EDIO and X-series USB receive FIFOs drive `$FF` on D7–D0.
- Console reset empties both FIFOs and clears EDIO busy, indirect address,
  mailbox and menu strobe. Game mode returns to active. The X-series SDHC
  flag and SPI control/pending transfer clear, and the receive latch returns
  to `$FFFF`.
- X-series bank registers accept aligned word writes only. Byte writes on
  either lane leave bank and control unchanged.
- PRO's timer uses integer MD reference `ticks_per_ms` and wraps at 16 bits.
  A noninteger ratio can drift relative to the reference's independent 50 MHz
  timer.
- A profile can specify the writable memory capacity independently of the
  image. The emulator initializes the part beyond the loaded bytes to zero
  and applies the profile's existing address mask, mapper gates and backup
  windows. With no capacity evidence the image-backed extent remains in
  use: reads past the loaded image leave the bus undriven and writes there
  are dropped, even with the write enable set. Homebrew that uses banks
  beyond its image as RAM therefore needs a profile with a capacity.
  Neither selector width nor image length identifies the installed
  capacity. This also applies to the MegaSD case in [U-0167](U-0167-md-flash-cart-command-matrix.md).
- Snapshot size still scales with populated memory because media patches
  use the fixed positional encoding. A smaller encoding is a state-format
  follow-up independent of the capacity evidence.

Related flash model choice (X1 in the cartridge spec): descriptor-backed CFI
NOR supports immediate chip erase via `$10` at the unlock address after the
erase unlock sequence. The generic command is implemented before the concrete
`FL` part data is known.
