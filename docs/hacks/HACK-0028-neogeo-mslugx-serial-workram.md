<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0028 — Metal Slug X serial protection work-RAM shortcut

- Status: active
- Affects: Metal Slug X (`mslugx`, recipe `neogeo.mslugx.r1`)
- Component: `top-neogeo` (`protection::MslugxSerial`, S-NG-PROT R5)
- Symptom without the hack: Command `$0FFF` on the Metal Slug X serial protection port (`$2FFFE0..=$2FFFEF`) returns `0`, failing the cartridge's protection checks.
- What the hack does: When `command == $0FFF` is read at `$2FFFE0..=$2FFFEF`, returns bit `(s - 1) mod 8` (MSB first) of the byte at P offset `$0DEDD2 + (((s - 1) >> 3) & $0FFF)`, where `s` is the 16-bit big-endian word in 68000 work RAM at `$10F00A`, without advancing the serial counter.
- Hypothesis about the real hardware behaviour: A cartridge chip on the PROGEOP board (Altera EPM7128SQC100-15) has no bus connection to 68000 work RAM; the real hardware computes the bit index internally from its own state or prior bus traffic.
- Evidence that would settle it: A logic-analyser trace of the Metal Slug X PROGEOP board or a dump of the EPM7128 logic, or a hardware test ROM exercising `$2FFFE0..=$2FFFEF` on a real cartridge (U-2436).
- References: MAME `src/devices/bus/neogeo/prot_mslugx.cpp:8-87`, Geolith `src/geo_m68k.c:555-617`, FBNeo `src/burn/drv/neogeo/d_neogeo.cpp:7404-7516`; S-NG-PROT quirk 47 (`crates/top-cart/src/neogeo/protection.rs`), [U-2436](../unknowns/U-2436-neogeo-mslugx-serial-mechanism.md).
- Disable via `MslugxWorkRamHack::Disabled` on the cartridge configuration; bound to machine and savestate identity.
- Issue: #2263
