---
system: mcd
component: "CDC host transfer / DMA"
question: "What are the byte pacing, DSR/EDT visibility, DAC prefetch, odd-length and ownership-stall rules per transfer destination?"
impact: high
impact_note: "every CD-ROM read uses this path"
---
# U-0211 — CDC host-byte handshake, transfer prefetch and DMA arbitration per destination

- System: `mcd`
- Component: CDC host interface / gate-array CDC transfer path
- Impact: **high** — every CD-ROM read lands through this path, and FMV and streaming loaders depend on its timing
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).
- Filed by: R-MCD-CD review (opus-5.5), 2026-11-30, from spec item N2 of [`crates/top-core/src/mcd/cdd.rs`](../../crates/top-core/src/mcd/cdd.rs)

## Question

For each destination (main read, sub read, PCM, PRG, Word RAM 2M/1M):

1. When are the first and last byte strobes?
2. When do UBR, DSR and EDT become visible?
3. How far does the CDC's DAC prefetch run ahead of the host?
4. What happens with an odd source address or an odd length?
5. Which residual low address bits are kept?
6. How long do refresh, ownership changes and BUSREQ stall a transfer, and where does it resume?

## Why it matters

The spec gives the routing and the word staging (official), and K's sentinel tests give odd-length results. Per-byte pacing and stall behaviour come only from emulator constants and four logic captures. Loaders that race DMA completion against IRQ5, or that change Word RAM ownership mid-transfer, depend on the real values.

## What the references say

- **Sanyo LC8950/LC8951 design manual §§11.4–11.5, 12.3** (`official`) — DBC counts bytes passed to the host. DAC increments as bytes load into a two-byte transfer FIFO, so its count can differ from the host reads.
- **Sega Mega-CD Hardware Manual pp.26–27; Software Development Manual `$FF8004–$FF800A`** (`official`) — give the destinations, the DMA address units and limits, and the DSR/EDT meaning. Writing the destination resets the DMA address. In 2M mode, Word RAM owned by Main blocks DMA.
- **MiSTer MegaCD logic captures @a3a3da8, `docs/mcd logs/dma_*.jpg`** (`hw-measured`) — CDC_HRD strobes are about 4 sub clocks apart for Word RAM, 4 and 7 for PRG, and 20 for PCM. Re-measured by this review on the Word RAM and PCM captures.
- **Genesis Plus GX @2499cd3, cdc.c:66–69, 885–930** (`single-source`) — 16 SCD clocks per byte. The host word is prefetched and the DAC word fetch is masked to an even address.
- **BlastEm @1935a96, lc8951.c:90–111** (`single-source`) — 24 clocks per byte with a settable multiple.
- **ares @1875ec6, cdc-transfer.cpp:31–62** (`single-source`) — completes on consumption, which differs from G's DSR+EDT prefetch.
- **krikzz mcd-verificator @20c883b, test_cdc.c:326–387** (`single-source`) — gives main-side loop totals of 158, 194 and 717 for 2048 bytes to Word RAM, PRG and PCM.

## How it could be settled

Use a logic analyser on CDC DRQ/HRD/DTEN, S68K_CLK, the RAM strobes and the gate DMA address, during scripted transfers of each destination. Cover odd and even DAC and DBC, a second transfer without reloading DAC or the gate address, a BUSREQ or Word RAM swap mid-transfer, and 1-byte and 4096-byte transfers. A self-measuring ROM can supply the stopwatch totals and sentinel patterns.

## Current implementation choice

The single-speed transfer profile stages bytes separately from destination writes. Its byte interval is 16 CD oscillator edges for RAM and the host latch and 80 for the PCM port, taken from the recurring intervals in the bus captures in the drive spec. The fixture checks the staged destination on the next Sub-clock edge and gives a simultaneous Sub access precedence. This timing is a test profile. Strict execution reports this file at DTTRG before the first strobe. The PCM destination uses the banked wave-port fixture pending 5e.

The current profile clears the staged gate beat, host latch flags and transfer progress on internal RESET. Clearing DOUTEN cancels staged transfers and clears DSR. The PRG destination can write below the Sub CPU write-protect boundary. RAM word DMA preserves DAC bit 0 in the playable profile, based on the guest boot trace (**single-source guest evidence**). Physical odd-source behaviour remains open. The Main mode/status read exposes zero in the unused low byte. The Sub port supplies AR there.

For a competing stamp fetch or store, the fixture holds the staged CDC word through an occupied graphics beat and through a simultaneous graphics select or effect. It retries on the next Sub-clock edge and decodes the current Word RAM view at grant. Strict execution reports this file for an unresolved collision. A capture showing the two request pins and the RAM write strobe during ownership and mode changes would establish the real priority.
