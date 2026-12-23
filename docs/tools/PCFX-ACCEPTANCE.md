<!-- SPDX-License-Identifier: MPL-2.0 -->
# PC-FX boot acceptance

The ignored `top-content` integration test runs the native `System<Pcfx>`
from the reset vector or the selected HuEXE entry. It prints a field count, cut, V810 PC and state, CPU
exception counts, per-device bus beats, KING DMA and ADPCM activity, CD-DA
output and mixed 48 kHz peak/RMS. The RGB24 SHA-1 identifies the captured
picture. A PNG is available for inspection when a menu or gameplay digest
has yet to be pinned.

`PCFX_BIOS_DIR` looks for the admitted BIOS under its SHA-1
`1a77fd83e337f906aecab27a1604db064cf10074`, with or without a `.bin`
extension. `PCFX_BIOS` can name that image directly. The loader checks the
digest in either case. A missing BIOS or disc prints a skip reason. The
known v1.01 digest is catalogued with qualification pending. For a card
launch, the same variables select the PC-FXGA debugger/IPL BIOS with SHA-1
`a9372202a5db302064c994fcda9b24d29bb1b41c`.

```sh
PCFX_PROBE=menu PCFX_BIOS_DIR=/path/to/bios PCFX_PNG_DIR=/path/to/output cargo test --release -p top-content --test pcfx_acceptance -- --ignored --nocapture
PCFX_PROBE=audio cargo test --release -p top-content --test pcfx_acceptance -- --ignored --nocapture
PCFX_PROBE=synthetic PCFX_BIOS_DIR=/path/to/bios cargo test --release -p top-content --test pcfx_acceptance -- --ignored --nocapture
PCFX_PROBE=disc PCFX_BIOS_DIR=/path/to/bios PCFX_DISC=/path/to/disc.chd PCFX_FRAMES=600 PCFX_PAD=120=0080,132=0 cargo test --release -p top-content --test pcfx_acceptance -- --ignored --nocapture
PCFX_PROBE=fxga-disc PCFX_BIOS_DIR=/path/to/bios PCFX_DISC=/path/to/fxga.chd PCFX_PAD=120=0080,132=0 cargo test --release -p top-content --test pcfx_acceptance -- --ignored --nocapture
PCFX_PROBE=huexe PCFX_BIOS_DIR=/path/to/bios PCFX_HUEXE=/path/to/data.ex:/path/to/game.ex cargo test --release -p top-content --test pcfx_acceptance -- --ignored --nocapture
```

- **Menu** boots without a disc. Inspect the final picture and report for
  menu arrival. `PCFX_FXBMP=1` fits the stock backup card.
- **Audio** creates an audio CD and sends PLAY AUDIO through the KING
  ports. Both stereo mixer channels must emit nonzero samples. A retail
  audio CD can also be used in disc mode with the appropriate pad script
  to exercise the BIOS player.
- **Synthetic** creates a three-sector data disc in memory. The retail BIOS
  compares the whole first sector with its own copy (U-1721), so the test
  copies those 2,048 bytes from the supplied image at run time. Nothing from
  the BIOS is stored in the repository. The BIOS must then read the boot
  record, load the V810 payload into DRAM and transfer control. The payload
  writes a mailbox to prove execution.
- **Disc** streams the supplied CHD or CUE through the normal importer. The
  report identifies the disc by normalized digest. Use the picture and PCM
  statistics to check gameplay or an FMV sequence. The boot-sector digest
  automatically selects the card for a catalogued PC-FXGA disc.
- **FXGA disc** requires a catalogued PC-FXGA disc. Supply a RUN script for
  the BIOS prompt and inspect the per-device HuC6273 counts, picture and PCM.
- **HuEXE** imports one or more files in path-list order (colon-separated on
  Unix, executable last). The probe asserts that the V810 executes the
  resolved entry at startup. Inspect the subsequent picture and PCM for
  software compatibility.

The default limit is 300 fields. `PCFX_PAD` sets the held port 1 mask in
hexadecimal at zero-based field numbers. For example, `120=0080,132=0`
holds RUN for 12 fields. See board note 15 for the full button layout.
`PCFX_PNG_DIR` writes `pcfx-final.png`. The watchdog can stop after 90
fields with the same small set of instruction PCs, the same picture and
no observed DMA, CD-DA or ADPCM progress. It waits until the final scripted
pad change and reports the PC set with the device activity. Set
`PCFX_STALL_FIELDS=0` to always use the full budget. A stationary screen
with a healthy polling loop can trigger this heuristic.

The probe normally observes the board, which visits every CPU clock.
`PCFX_RUN=play` uses the path that games run on instead. It skips clocks on
which no chip can act, reports the host time per field and leaves the device
counts empty. `PCFX_RUN=compare` runs both paths side by side and requires the
same state file, picture and sound after every field.

## Desk audit

Traced the board header and ADR-0037 against the device implementations.
The media run followed on 2026-12-22 with BIOS v1.00 and the PC-FXGA BIOS.
Menu arrival, the synthetic load, audio CD playback, FMV with sound,
retail 2D gameplay and card software all passed by inspection of the report
and the final picture. BIOS v1.01 was not available and stays pending. The
report's field count and hash record where execution stopped. Menu and
arbitrary disc modes have no pinned success digest.

| Path | Desk result |
| --- | --- |
| Reset, mirrors and waits | V810 starts at `FFFFFFF0` through the 1 MiB mirrored ROM. CPU fetches and split accesses use the board wait table. Reset clears DRAM, the page tracker, gates and device state while retaining backup data and K-port latches per board note 21. |
| IRQ, timer and pads | Board masks and levels feed V810 IRQ. Timer reload and request and both pads' END and data read acknowledgment are routed. |
| Backup and FX-BMP | Internal and fitted card cells use their documented lanes, mirrors, write gates and FAT12 fills. An unfitted card responds as open memory. |
| KING and CD | INQUIRY, TEST UNIT READY, TOC, READ and the standard and NEC audio commands reach the SCSI target. Fixed a selection mismatch so SEL works with the ID bus undriven, as the KING header specifies. The board settles phase and REQ/ACK and pumps pseudo-DMA on the reset-relative grid. |
| KRAM and DRAM | Real SCSI DMA writes KRAM. Its result reaches DRAM through V810 reads of the KING data port or A aperture and stores into DRAM. The spec defines no direct SCSI-to-DRAM DMA. The synthetic disc checks the full path chosen by the BIOS. |
| ADPCM and Rainbow | KING supplies ADPCM words and flags to the SoundBox. Rainbow fetches from KRAM at line latch and delivers its decoded line to the encoder. Check ADPCM word counts, decoder state and picture with FMV media. |
| HuC6261 and VDCs | Both VDCs receive their own ports, VRAM and raster service. The encoder latches KING and Rainbow inputs and emits mixed lines with the specified periods. |

The probe lists the actual unmapped addresses with read and write counts.
Unmapped I/O includes `800–BFF`, `D00–DFF`, addresses above `FFF`
(including the FXGA window on the console, FX-SCSI control and expansion-ROM windows) and
the corresponding memory alias. These reads return zero. Unmapped memory
includes the DRAM hole, gaps outside the mapped windows, absent FX-BMP,
byte accesses in the A and B apertures, and writes to the A aperture. B
aperture reads of halfwords or words are defined to return zero and use a
separate decode. Reserved registers inside claimed devices retain the
header-defined readback and write rules.

Use the first trace to check U-1721 (boot record selection), U-1712 (wait
states), U-1732/U-1733 (SCSI handshake and DMA terminal edges), U-1726/U-1727
(KRAM arbitration), U-1731 (Rainbow requests), U-1735 (CD-DA/subcode) and
U-1722/U-1743 (VDC and encoder phase). Unsupported expansion ranges remain
open as specified. The media run settled the sync width, the horizontal
phase and the pseudo-DMA send described in the device headers.
