<!-- SPDX-License-Identifier: MPL-2.0 -->
# Atari CoJag hardware research

- 2026-12-29 · Coin-Op Jaguar (`COJAG A053538` / `EC20X32 A053448` / `A055451`) · Arcade driver proposal `cojag`
- [Implementation plan and reuse audit](plan.md) · [Arcade contract](../../adr/0075-arcade-family.md)
- Covers both host CPU board families (**Motorola MC68EC020** and **IDT 79R3041** MIPS-I) and both mass-storage configurations (**VIA VT83C461 IDE hard drive** and **16 MiB 64-bit ROM board**).

Atari Games' **CoJag** ("Coin-Op Jaguar") arcade platform reuses the retail Atari Jaguar's custom **TOM** (graphics/GPU/OP/blitter/DRAM controller) and **JERRY** (DSP/timers/I²S/GPIO) ASICs on an expanded 64-bit memory bus, while replacing the console's 16-bit MC68000 host processor, 2 MiB DRAM cap, single derived oscillator and cartridge/CD I/O with a 32-bit host processor (either a 25 MHz **MC68EC020** or a 20 MHz big-endian **IDT 79R3041**), 4–6 MiB populated shared DRAM in an 8 MiB window, dedicated private SRAM, a parallel `AT28C16` EEPROM, a `DS1232` watchdog, decoupled video and system oscillators, a 32-bit PIO **IDE hard drive** interface (or banked 64-bit ROM board), **Actel `A1010B`** lightgun H/V capture logic on Jerry `GPIO2`, JAMMA cabinet inputs on `GPIO3`/`GPIO5`, and an `AK4310VM` + `TEA6320T` + `TDA1554Q` audio chain.

## Evidence and limits

[Confidence policy](../../process/CLEAN-ROOM.md). **J** carries the `official` Jaguar silicon rules already audited in TopEmu's `top-tom`, `top-jerry`, `top-jrisc`, and `top-core/src/jag` headers; inheriting a retail Jaguar rule onto CoJag is a testable **inference** where CoJag's external glue logic differs. **M68** and **R3K** are `official` for Motorola MC68EC020 and IDT 79R3041 CPU architecture respectively. **M1–M7** are `single-source` for MAME at pinned commit `7713cf7196a5f412c206117ce2c0d01320e5379f` (including Guru's PCB surveys inside **M1**). **Choice** marks a proposed model, **unknown** a question in [§8](#8-known-unknowns). Source codes and decimal line numbers refer to [§9](#9-references). Addresses, offsets and masks are hexadecimal. No board, firmware, CHD image or reference emulator was run for this study.

## 1. Board revisions, CPUs and clocks (delta vs retail Jaguar)

**M1 38–272, 1654–1748; M2 30–32; J.** CoJag shipped in two main board generations sharing the same TOM (`6SC880HF106` / QFP208) and JERRY (`SC414201FT` / QFP160) silicon as retail Jaguar (silicon revision 2), plus a ROM-board variant of the R3041 configuration used by prototypes.

| Subsystem | Retail Atari Jaguar (NTSC) | CoJag 68EC020 (`A053538` + `A053448`) | CoJag R3041 (`A055451`, HDD / ROM board) | Basis |
|---|---|---|---|---|
| Host CPU | MC68000 @ 13.295 MHz (`26.590906 / 2`) | **MC68EC020FG25** @ 25.0 MHz (`50 / 2`), 24-bit addr, 32-bit data | **IDT 79R3041-20J** @ 20.0 MHz (`40 / 2`), **big-endian**, 32-bit MIPS-I | M1 41,196–220,1654–1712; M68; R3K |
| TOM / JERRY clock (`PCLK`) | 26.590906 MHz (1× XTAL) | **26.000 MHz** (`52 MHz / 2`) | **26.000 MHz** (`52 MHz / 2`) | M1 48,144,251,375,1658 |
| Video pixel clock (`VCLK`) | Same as `PCLK` (26.590906 MHz) | **14.318181 MHz** dedicated crystal (MAME runs screen at `÷ 2`) | **14.318180 MHz** dedicated crystal (MAME runs screen at `÷ 2`) | M1 50,141,248,1673; M2 30; M3 975 |
| Host bus width (`MEMCON1.CPU32`) | 16-bit (`CPU32 = 0`), paired 16-bit RISC latches | 32-bit (`CPU32 = 1`), direct 32-bit GPU/DSP access | 32-bit (`CPU32 = 1`), direct 32-bit GPU/DSP access | M1 24–29,1152–1182; J |
| Shared DRAM (TOM `DRAM0`/`DRAM1`) | 2 MiB (`000000–1FFFFF`) | **4 MiB** populated (8× `TMS45160DZ-70`, banks 0–1; banks 2–3 unpopulated) in 8 MiB decode | **6 MiB** populated (12× `HM514260CJ7`, 3 banks × 2 MiB) in 8 MiB decode | M1 51,158–161,231–236,1121,1155 |
| Private CPU SRAM | None | **128 KiB** (`4× 71256`) at `A00000–A1FFFF` | `4× IDT71256` (128 KiB) on PCB; MAME maps **512 KiB** `mainram` + **1 MiB** `mainram2` | M1 52,202–225,1140–1141,1157 |
| Boot / program ROM | 128 KiB console ROM (`E00000`) + 6 MiB cart (`800000`) | **2 MiB** (`4× 27C040`, 32-bit) at `800000–9FFFFF` | **2 MiB** (`4× 27C4001`, 32-bit) at `1FC00000–1FDFFFFF` (1 MiB on `freezeat*`) | M1 62–83,226–229,1145,1156,2047 |
| Mass storage | Cartridge ROM / optional Butch CD | **VIA VT83C461** IDE HDD (`JIDEB`, e.g. Quantum Fireball 1080AT) | **VIA VT83C461** IDE HDD (`JIDEA`/`JIDEB`), or **16 MiB 64-bit ROM board** | M1 45,172,191,1667,1683–1694 |
| Non-volatile memory | Cart serial `93C46` EEPROM (via Jerry `GPIO0`/`GPIO1`) | **`AT28C16`** 2 KiB parallel EEPROM at `A20000–A21FFF` (byte per word, D31..D24) | **`28C16A-15`** 2 KiB parallel EEPROM at `18000000–18001FFF` (byte per word, D7..D0) | M1 60,222,761–794,1144,1158 |
| Watchdog / reset | None | **`DS1232`** at `A30000` | **`DS1232S`** at `14000004` | M1 47,224,1142,1159 |
| Glue logic | None | `XC7354` (top), `XC7336` + `A1010B` + `PAL1–6` (main) | Altera `EPM7128ELC84-15` + `A1010B` + 5× GAL (`ATF16V8B`, `EP22LC`, `22CV10`) | M1 44–57,166–171,223 |
| TOM `INT1` → Host IRQ | 68000 **IPL2** (vector `$40`) | 68EC020 **IPL6** | R3041 **IRQ4** (`IP6` / `CAUSE` bit 14) | M1 1713; M3 237–250; M6 551 |
| Audio output chain | Jerry I²S → retail DAC | Jerry I²S → `AK4310VM` → `TEA6320T` → `ST91D314` → `TDA1554Q` | Jerry I²S → `AK4310VM` → `TEA6320T` → `TDA1554Q` | M1 58–59,162–165,244–265 |

### Clock decoupling and consequences

**M1 48–50,141–145,217,248–251,375–377,1654–1706; M2 30–32; M3 975.** Retail Jaguar derives its 68000, TOM `PCLK`, TOM `VCLK`, and JERRY clocks from a single crystal (26.590906 MHz NTSC). CoJag breaks that coupling into **three independent oscillator domains**:

1. **System/ASIC clock (`PCLK`):** 52.000 MHz oscillator divided by 2 → **26.000 MHz** driving TOM (GPU, OP bus engine, Blitter, PIT) and JERRY (DSP, JPIT1–4, I²S `SCLK` master divider).
2. **Video pixel clock (`VCLK`):** Dedicated **14.318181 MHz** (4× NTSC colorburst, `315 / 22 MHz`) oscillator near JERRY. MAME initializes the CoJag screen at `14.318181 MHz / 2` (`7.1590905 MHz`) with nominal `456 × 262` timing before TOM register reprogramming. Because `VCLK` is independent of `PCLK`, TOM's raster counters (`HC`, `VC`, `HDB1/2`, `HDE`, `VI`) and TOM's PIT (`PIT0`/`PIT1`) cannot share a single tick period.
3. **Host CPU clock:** **50.000 MHz / 2 = 25.000 MHz** on the `EC20X32` top board (`MC68EC020FG25`), or **40.000 MHz / 2 = 20.000 MHz** on `A055451` (`IDT 79R3041-20J`, rated 20 MHz). M1 1656 notes that the `40 MHz / 2` divider is inferred from the chip's 20 MHz speed grade rather than scope-measured (`U-6130`).

### Host CPU architectural specifics

- **MC68EC020 (`EC20X32 A053448`, M68):** Full 32-bit internal data path and dynamic bus sizing (`DSACK1`/`DSACK0`), 256-byte instruction cache (`CACR`), `VBR`, 24-bit external address bus (`A23..A0`, 16 MiB linear space). Connects to `COJAG A053538` via the 96-pin `JXBUS` header.
- **IDT 79R3041 (`A055451`, R3K, M1 41,1656, M6 203–257,351–387,795–830):** Embedded MIPS-I processor running **big-endian** (`ENDIANNESS_BIG`). Key differences from the Sony PlayStation's LSI CW33300 / R3000A:
  - **Endianness:** Big-endian instruction fetches, data accesses, and `LWL`/`LWR`/`SWL`/`SWR` byte ordering (PlayStation is little-endian).
  - **No TLB; IDT fixed `kuseg` offset:** `kseg0` (`80000000–9FFFFFFF`, cached) and `kseg1` (`A0000000–BFFFFFFF`, uncached) strip bits 31..29 as usual; `kuseg` (`00000000–7FFFFFFF`) adds a fixed `+0x40000000` physical offset (unlike PlayStation's 1:1 `kuseg`). Reset PC is `BFC00000` → physical `1FC00000` (boot EPROM).
  - **Caches:** 2 KiB direct-mapped I-cache and 512 B write-through D-cache with partial-word store support and 4-deep read/write buffers (PlayStation has 4 KiB I-cache, 1 KiB scratchpad, no D-cache, and custom `0xFFFE0130` cache control).
  - **R3041 COP0 registers:** `PRId = 0x0700` (reg 15); R3041-specific `BusCtrl` (reg 2), `Config` (reg 3), `Count` (reg 9), `PortSize` (reg 10), and `Compare` (reg 11) replace TLB/PlayStation breakpoint registers (`U-6133`). No COP1 FPU and no COP2 GTE.
  - **Interrupt lines:** All six hardware lines `IP2..IP7` exist; TOM `INT1` drives `IRQ4` (`IP6`, `CAUSE` bit 14) (`U-6134`).

## 2. Memory maps, reset, EEPROM and board control

**M1 1119–1226.** All CoJag masters see the shared TOM/JERRY window in the same relative layout (with R3041 placing the entire 16 MiB TOM/JERRY/DRAM/IDE block at physical base `04000000`).

### 2.1. MC68EC020 physical memory map (`A23..A0`)

| Address range | Access | Width | Target | Notes & evidence |
|---|---|---|---|---|
| `000000–7FFFFF` | R/W | 32/64 | Shared DRAM (`DRAM0`+`DRAM1`) | 4 MiB populated on `A053538`; MAME maps full 8 MiB (`U-6131`). Reset vector overlay (`U-6132`). |
| `800000–9FFFFF` | R | 32 | Program EPROM (2 MiB) | `4× 27C040` byte-interleaved (`3H, 3P, 3M, 3K` = bytes 0..3 big-endian). |
| `A00000–A1FFFF` | R/W | 32 | Private `mainram` (128 KiB) | `4× 71256` SRAM on `EC20X32` top board. |
| `A20000–A21FFF` | R/W | 8-in-32 | `AT28C16` EEPROM (2 KiB) | 1 byte per 32-bit word in **top byte `D31..D24`**; unused low 24 bits read `1` (`00FFFFFF`). |
| `A30000–A30003` | W | 32 | `DS1232` watchdog reset | Any write pets watchdog (`U-6135`). |
| `A40000–A40003` | W | 32 | EEPROM write enable | Strobes write-enable latch for `AT28C16` (`U-6135`). |
| `B70000–B70003` | R/W | 32 | `misc_control` | Board/RISC reset, audio mute/volume I²C, sound bank, XBUS select (§2.4). |
| `C00000–DFFFFF` | R | — | Unmapped / optional sound ROM bank | Commented out in MAME `m68020_map` (no released 68k ROM-board game). |
| `E00030–E0003F` | R/W | 32 | VIA `VT83C461` config | Config index/data ports (§4). |
| `E001F0–E001F7` | R/W | 8/16/32 | VIA `VT83C461` IDE CS0 | ATA task file; 32-bit PIO at `+0` (§4). |
| `E003F0–E003F7` | R/W | 8 | VIA `VT83C461` IDE CS1 | ATA alt-status / device control (§4). |
| `F00000–F003FF` | R/W | 16 | TOM internal registers | `MEMCON1/2`, `HC`, `VC`, `OLP`, `VMODE`, raster timing, `PIT0/1`, `INT1/2`. |
| `F00400–F007FF` | R/W | 16/32 | TOM CLUT A / B | 256×16-bit palette entries (mirrored pair). |
| `F02100–F021FF` | R/W | 32 | TOM GPU control | Direct 32-bit `G_FLAGS..G_REMAIN/G_DIVCTRL`. |
| `F02200–F022FF` | R/W | 32 | TOM Blitter | Direct 32-bit blitter registers. |
| `F03000–F03FFF` | R/W | 32 | TOM GPU local RAM (4 KiB) | Mirrored at `F0B000–F0BFFF` (TOM `+0x8000` 32-bit write aperture). |
| `F10000–F103FF` | R/W | 16 | JERRY internal registers | `JPIT1–4`, `CLK1–3`, `JINTCTRL`, `ASIDATA`/`ASICTRL`/`ASICLK`. |
| `F16000–F1600B` | R | 32 | JERRY `GPIO2` — Lightgun I/O | P2 HV latch (`+0`), P1 HV latch (`+4`), triggers/valid (`+8`) (§5). |
| `F17000–F17003` | R | 16/32 | JERRY `GPIO3` — `SYSTEM` | Coins 1–4, Vol−/+, Self-Test, `/VSYNCNEQ` (§5). |
| `F17800–F17803` | W | 32 | JERRY `GPIO4` — Output latch | Commented out on 68k in M1 1176; wired on R3041 (`U-6151`). |
| `F17C00–F17C03` | R | 32 | JERRY `GPIO5` — `P1_P2` | Active-low JAMMA P1 (high half) and P2 (low half) inputs (§5). |
| `F1A100–F1A13F` | R/W | 32 | JERRY DSP control | Direct 32-bit `D_FLAGS..D_MACHI`. |
| `F1A140–F1A17F` | R/W | 32 | JERRY I²S serial / DAC | `R_DAC` (`+48`), `L_DAC` (`+4C`), `SCLK`/`SSTAT` (`+50`), `SMODE` (`+54`). |
| `F1B000–F1CFFF` | R/W | 32 | JERRY DSP local RAM (8 KiB) | Direct 32-bit access. |

### 2.2. IDT 79R3041 physical memory map (accessed via `kseg0`/`kseg1`)

| Physical range | Access | Target | Notes & evidence |
|---|---|---|---|
| `04000000–047FFFFF` | R/W | Shared DRAM (`DRAM0`+`DRAM1`) | 6 MiB populated on `A055451`; MAME maps 8 MiB (`U-6131`). |
| `04800000–04BFFFFF` | R | Graphics ROM bank (`cojagr3k_rom` only) | 4 MiB window into 8 MiB upper half of 16 MiB ROM board; bank bit 0 via `GPIO4` (`04F17800`). |
| `04C00000–04DFFFFF` | R | Sound ROM bank (`cojagr3k_rom` only) | 2 MiB window into all 16 MiB of ROM board; 3-bit bank via `misc_control` bits 3:1. |
| `04E00030–04E003F7` | R/W | VIA `VT83C461` IDE (`+30`, `+1F0`, `+3F0`) | Same offsets as 68EC020; absent on ROM-board cabinets (`fishfren` service-mode write to `04D001F0`/`3F0` noted in M1 1152, `U-6141`). |
| `04F00000–04F1CFFF` | R/W | TOM, Blitter, GPU, JERRY, GPIO2–5, DSP | Identical internal offsets to 68EC020 at `+04000000`; `GPIO4` `latch_w` active at `04F17800`. |
| `06000000–06000003` | R/W | `misc_control` | Same bit layout as 68EC020 `B70000` (§2.4). |
| `10000000–1007FFFF` | R/W | Private `mainram` (512 KiB in MAME) | `A055451` survey lists `4× IDT71256` = 128 KiB (`U-6131`). |
| `12000000–120FFFFF` | R/W | Secondary `mainram2` (1 MiB in MAME) | Used by *Vicious Circle* and self-test (`U-6131`). |
| `14000004–14000007` | W | `DS1232S` watchdog reset | Any write pets watchdog (`U-6135`). |
| `16000000–16000003` | W | EEPROM write enable | Strobes write-enable latch for `28C16A` (`U-6135`). |
| `18000000–18001FFF` | R/W | `28C16A-15` EEPROM (2 KiB) | 1 byte per 32-bit word in **low byte `D7..D0`**; upper 24 bits read `1` (`FFFFFF00`). |
| `1FC00000–1FDFFFFF` | R | Program EPROM (2 MiB) | `4× 27C4001` (`HH, HL, LH, LL` = bytes 0..3 big-endian); reset entry at `BFC00000`. |

### 2.3. GPU and DSP address maps

**M1 1185–1226.** Both JRISC processors keep their canonical 24-bit Jaguar address space:

- **TOM GPU:** `000000–7FFFFF` shared DRAM; `E00030–E003F7` **VIA `VT83C461` IDE controller** (the GPU reads IDE sectors directly across TOM's 32-bit data bus via F245 buffers!); `F00000–F03FFF` TOM/CLUT/GPU control/Blitter/GPU local RAM; `F10000–F103FF` JERRY internal registers; on `cojagr3k_rom`, `800000–BFFFFF` graphics ROM bank and `C00000–DFFFFF` sound ROM bank.
- **JERRY DSP:** `000000–7FFFFF` shared DRAM; `F10000–F103FF` JERRY registers; `F1A100–F1A17F` DSP control and I²S serial; `F1B000–F1CFFF` 8 KiB DSP local RAM; `F1D000–F1DFFF` 4 KiB internal Jaguar wave ROM (`jagwave.rom`, identical silicon to retail Jaguar); on `cojagr3k_rom`, `800000–BFFFFF` graphics ROM bank and `C00000–DFFFFF` sound ROM bank.

### 2.4. Board control (`misc_control`), reset and EEPROM

**M1 446–482,580–626,761–794.** Reading `misc_control` (`B70000` on 68EC020, `06000000` on R3041) returns the latched register with bit 5 inverted (`data ^ 0x20`). Writing updates the latch and performs hardware side effects:

| Bit(s) | Signal | Effect (`single-source (MAME)`) |
|---|---|---|
| `D7` | Board / RISC reset (active-low) | Writing `0` halts GPU and DSP (`GO = 0`) and cancels spin states. |
| `D6` | Audio mute & reset (active-high) | Mutes/resets `TEA6320T` audio stage (§6, `U-6152`). |
| `D5` | Volume I²C data (SDA) | Inverted on write/readback; bit-bangs `TEA6320T` (`U-6152`). |
| `D4` | Volume I²C clock (SCL) | Clock line for `TEA6320T` (`U-6152`). |
| `D3..D1` | Audio ROM bank (0..7) | Selects 2 MiB bank in `04C00000–04DFFFFF` / `C00000–DFFFFF` on ROM boards. |
| `D0` | Shared memory select (`0 = XBUS`) | Selects XBUS/shared DRAM arbitration path (`U-6132`). |

**Reset vectors on 68EC020 (`U-6132`).** Because 68EC020 reads initial SSP/PC from `000000–000007` (which is DRAM after boot), MAME copies the first `0x400` bytes of the `800000` program ROM into `sharedram[0..0x100]` during `machine_reset()` (M1 453–461). On real hardware, the `XC7354` CPLD (or TOM `ROMHI` reset overlay) must redirect boot vector fetches without corrupting DRAM; the exact latch/clear condition is `U-6132`.

**`AT28C16` EEPROM (`U-6135`).** Both boards mount a 2 KiB parallel byte-wide EEPROM (`AT28C16` / `28C16A-15`) mapped over an 8 KiB 32-bit window (`2048 × 4` bytes), with erased default `0xFF`. Software writes an unlock strobe to `A40000` (68EC020) or `16000000` (R3041) before writing a byte; MAME currently comments out the enable check (M1 776–794). Write-cycle busy timing (`t_WC` up to 10 ms on `AT28C16`, data polling on D7 / toggle on D6) and gate enforcement remain `U-6135`.

## 3. TOM, JERRY, JRISC delta and interrupt routing

**M1 1658–1670,2356–2372; M3 233–264,570–615,632–745; M4 148–178,243–296; M7 205–219,586,622; J.**

1. **Direct 32-bit host interface:** Retail Jaguar connects the 16-bit MC68000 to TOM/JERRY, forcing paired 16-bit host latches for GPU/DSP control and SRAM. CoJag connects a 32-bit MC68EC020 or IDT 79R3041 (`MEMCON1.CPU32 = 1`), accessing GPU/DSP control registers, blitter, CLUT, and SRAM as native 32-bit words (`U-6138`).
2. **Host interrupt routing:** TOM `INT1` (`F000E0`, sources 0..4 = Video `VI`, GPU, OP Stop, PIT, Jerry `DINT`) drives:
   - Retail Jaguar: 68000 **IPL2** with non-autovectored vector `$40`.
   - CoJag 68EC020: **IPL6** (`M68K_IRQ_6`); MAME uses standard autovectoring (vector 30 / `$78`), unconfirmed against `XC7354` (`U-6134`).
   - CoJag R3041: **IRQ4** (`IP6`, `CAUSE` bit 14) (`U-6134`).
3. **IDE IRQ → Jerry `EINT0` → GPU IRQ1:** On CoJag, the `VT83C461` IDE controller interrupt line connects directly to **Jerry `EINT0`** (`JINTCTRL` bit 0) (M1 1668; M4 150–178). When `EINT0` is active and enabled in `JINTCTRL` bit 0, Jerry asserts `DINT`, which directly triggers **TOM GPU IRQ1** (waking/interrupting the GPU to service IDE PIO transfers!) and also propagates to **TOM `INT1` bit 4** if enabled. Retail Jaguar used `EINT0` for the Jaguar CD Butch controller instead; edge vs level semantics and acknowledge order on CoJag are tracked in `U-6139`.
4. **No per-title speedup hacks or branch hacks:** MAME's `jaguar.cpp` installs per-game host/GPU spin-detection hooks (`gpu_jump_w`/`gpu_jump_r`, `cojagr3k_main_speedup_r`, `area51_main_speedup_w`, `area51mx_main_speedup_w`, `main_gpu_wait_r`, `dsp_flags_w`) and sets `m_gpu->set_branch_hack(true)` / `m_dsp->set_branch_hack(true)` (M1 800–965,1659–1660,2356–2495). The `branch_hack` compensates for MAME's coarse instruction-slice termination across a `REGPAGE` bankswitch in a JRISC branch delay slot (M7 586,622). TopEmu's `top-jrisc` models delay slots and `old_bank` tick-by-tick and requires none of these hacks in Exact mode.
5. **Protection on *Maximum Force* and *Duo* (`U-6140`):** MAME patches the program ROM at load time for `maxforce`/`maxf_102`/`maxf_ng`/`a51mxr3k`/`a51mxr3ka` (writing MIPS `jr $ra`, `0x03E00008`, at ROM offset `0x220`) and `area51mx` (writing 68020 `rts; rts`, `0x4E754E75`, at ROM offset `0x418`) (M1 2402,2420,2437). Under TopEmu's clean-room and hack policies, silent ROM patching is prohibited; the underlying hardware check (candidate: ATA `IDENTIFY` serial/model verification, Actel/Altera CPLD readback, or EEPROM check) must be investigated and modelled (`U-6140`).

## 4. IDE hard drive interface (`VIA VT83C461`) and storage media

**M1 45,172,191,1122–1124,1162–1164,1190–1192,1667–1668,2000–2175; M5.**

### Hardware interface

CoJag HDD boards mount a **VIA `VT83C461`** IDE hard drive controller (QFP100) bridged to TOM's 32-bit data bus through `F245` transceivers, feeding a 40-pin IDE connector (`JIDEB` on `A053538`, `JIDEA` on `A055451`, plus a 44-pin laptop IDE header `JIDEB` on `A055451`) and a 4-pin PC drive power header (`HDPOWER`). *Area 51* originally shipped with a **Quantum Fireball 1080AT** IDE drive (geometry `C/H/S = 2112 / 16 / 63`, ~1.08 GB).

Both the host CPU and the TOM GPU can access all three `VT83C461` windows:

| Relative offset (from `E00000` / `04E00000`) | Window | Access | Function (`single-source (MAME)`) |
|---|---|---|---|
| `+0030..+003F` | Config | R/W 32 | Word 1 (`+34`): auxiliary config reg; Word 2 (`+38`): config register index (`0..15`); Word 3 (`+3C`): config register data (16-byte timing/wait-state bank, `U-6144`). |
| `+01F0..+01F7` | ATA CS0 | R/W 8/16/32 | Standard ATA task file: `+0` Data, `+1` Error/Features, `+2` Sector Count, `+3` Sector/LBA0, `+4` CylLo/LBA1, `+5` CylHi/LBA2, `+6` Drive/Head, `+7` Status/Command. |
| `+03F0..+03F7` | ATA CS1 | R/W 8 | `+6` (`+3F6`) Alternate Status (R) / Device Control (W: `SRST`, `nIEN`). |

**32-bit PIO, not Bus-Master DMA:** `vt83c461_device` subclasses MAME's `ide_controller_32_device` (M5 `vt83c461.h:16`, `idectrl.cpp:100–204`), not `bus_master_ide_controller_device`. A 32-bit read or write to CS0 offset `+0` (`Data`) executes **two consecutive 16-bit ATA PIO data transfers** (low halfword first, then high halfword in MAME's little-endian ATA packing; endian/lane wiring on big-endian 68020/R3041/GPU bus requires verification in `U-6144`). No bus-master DMA descriptors exist on CoJag; instead, TOM's GPU (or host CPU) services `EINT0` interrupts and streams 32-bit PIO words into shared DRAM.

### CHD media and ROM-board storage

**M1 407–428,1148–1153,1204–1226,1999–2354.** Two physical storage configurations exist across the CoJag catalogue:

1. **IDE Hard Disk (CHD v3–v5, 512-byte sectors):** Five distinct CHD disk images cover the released and prototype HDD library (`area51`, `area51t`, `maxforce`, `area51mx`, `vcircle`). Per [ADR-0075 §3](../../adr/0075-arcade-family.md#3-media-contract), base `.chd` files are opened strictly **read-only** and paired with a per-game writable `.dif` copy-on-write sector overlay under [ADR-0070](../../adr/0070-save-media.md). ATA `IDENTIFY DEVICE` parameters come from CHD `GDDD` (`CYLS/HEADS/SECS/BPS`) and optional `GDID` metadata (`U-6145`).
2. **16 MiB 64-bit ROM Board (`cojagr3k_rom`):** Used by *Fishin' Frenzy* (`fishfren`) and *Freeze* (`freezeat*`). Populates up to sixteen byte-wide ROMs organized as two 8-chip 64-bit banks (`bits 63-56` down to `07-00`, 8 MiB low + 8 MiB high; `fishfren` populates only 4 MiB in the high bank, mirrored across both 4 MiB slots):
   - **Graphics bank (`04800000–04BFFFFF` R3041 / `800000–BFFFFF` GPU & DSP):** 2× 4 MiB pages from ROM-board offset `0x800000..0xFFFFFF`, selected by `GPIO4` `latch_w` bit 0 (`04F17800`).
   - **Sound bank (`04C00000–04DFFFFF` R3041 / `C00000–DFFFFF` GPU & DSP):** 8× 2 MiB pages from ROM-board offset `0x000000..0xFFFFFF`, selected by `misc_control` bits 3:1 (`06000000`).

## 5. Lightgun I/O and JAMMA cabinet controls

**M1 170–194,629–750,1291–1500; M3 196–205,749–770.** Unlike retail Jaguar (which uses Jerry's `F14000` keypad matrix and TOM's `LPH`/`LPV` at `F00008`/`F0000A`), CoJag maps all cabinet and lightgun I/O through Jerry's four general-purpose decodes `GPIO2`–`GPIO5`:

### 5.1. Lightgun capture (`GPIO2`, `F16000–F1600B` / `04F16000–04F1600B`)

The **Actel `A1010B`** CPLD sits next to the 8-pin `JGUN1` / `JGUN2` headers and latches external horizontal and vertical beam counters when each gun's optical sensor detects the CRT scan beam. Reading the three 32-bit words at `GPIO2` returns (`single-source (MAME)`, M3 755–770, M1 1315–1339):

| Offset | Name | Bits | Meaning |
|---|---|---|---|
| `+00` | Player 2 gun HV | `31..16` Y, `8..0` `X ^ 0x1FF` | Latched P2 vertical line and 9-bit complemented horizontal counter. |
| `+04` | Player 1 gun HV | `31..16` Y, `8..0` `X ^ 0x1FF` | Latched P1 vertical line and 9-bit complemented horizontal counter. |
| `+08` | `IN3` status / triggers | `19` P1 trigger, `18` P2 trigger, `17` gun valid B, `16` gun valid A | All four active-low on lightgun cabinets (`area51*`, `maxforce*`, `area51mx*`). On joystick cabinets (`freezeat`, `fishfren`, `vcircle`), bits `19..16` report active-high coin returns. |

**Timing and offscreen reload (`U-6150`).** MAME synthesizes `(beamy << 16) | (beamx ^ 0x1FF)` directly from the screen's visible rectangle and leaves `IN3` bits 16–17 always low (`IPT_CUSTOM`), applying empirical crosshair scaling (`320 / (320 - 14)` horizontally, `239 / 240` vertically). Real CRT lightguns trigger optical detection only when the raster sweeps across the aimed pixel on a lit frame (or flash frame) and leave data-valid deasserted when pointed offscreen—which *Area 51* and *Maximum Force* use for offscreen reload. TopEmu must model beam-time latching against TOM's `HC`/`VC` raster and explicit offscreen suppression (`U-6150`).

### 5.2. System, output latch and JAMMA inputs (`GPIO3`–`GPIO5`)

| Decode | Offset | Dir | Signals (`single-source (MAME)`, M1 1134–1137,1174–1177,1291–1500) |
|---|---|---|---|
| `GPIO3` (`SYSTEM`) | `F17000` / `04F17000` | R | Active-low: `0..3` Coin 1–4 (`ACTC1–4`), `4` Volume Down, `5` Volume Up, `6` Self-Test (`SELFTEST`), `7` `/VSYNCNEQ`. Upper bits documented as `19..16` `COINR4-1`, `23..20` `/SER-4-1` (`U-6151`). |
| `GPIO4` (`latch_w`) | `F17800` / `04F17800` | W | Bit `0` selects graphics ROM bank 0/1 on `cojagr3k_rom`. Candidate coin-meter / gun-recoil / LED output latch on other boards (`U-6151`). |
| `GPIO5` (`P1_P2`) | `F17C00` / `04F17C00` | R | 32-bit active-low JAMMA switches: **P1** `31` Up, `30` Down, `29` Left, `28` Right, `27..25` B3..B1, `24` Start1, `18..16` B6..B4 (*Vicious Circle*); **P2** `15` Up, `14` Down, `13` Left, `12` Right, `11..9` B3..B1, `8` Start2, `2..0` B6..B4. `A053538` also has `JPLY3`/`JPLY4` headers. |

## 6. Video and audio routing

**M1 58–59,85–107,162–165,175–189,244–265,1670–1682; M3 54–100,269–395,700–745; M4 395–475; J.**

- **Video:** TOM's Object Processor, Blitter, dual 720-word line buffers, CLUT, and CRY16/RGB16/RGB24/VARMOD color pipeline are silicon-identical to retail Jaguar, but clocked by the dedicated **14.318181 MHz** crystal for 15 kHz standard-resolution arcade RGB monitors (JAMMA video edge, impedance jumpers `JIMPR/G/B` or `JWELLSR/G/B`, sync/orientation jumpers `JSYNC`/`JVUPDN`/`JVCR`). All currently documented CoJag cabinets are horizontal (`ROT0`).
- **Audio:** Jerry's DSP runs on the 26.000 MHz system clock and writes 16-bit signed PCM pairs to `R_DAC` (`F1A148`) and `L_DAC` (`F1A14C`) over Jerry's I²S serial transmitter (`SCLK`, `SMODE`). The digital stream feeds an **AKM `AK4310VM`** 16-bit ΔΣ stereo DAC, then a **Philips `TEA6320T`** I²C-controlled stereo fader/volume/tone preamplifier (controlled via `misc_control` bits `D6` mute/reset, `D5` inverted SDA, `D4` SCL in response to cabinet `VOLUMEUP`/`VOLUMEDOWN` inputs), then a **Philips `TDA1554Q`** power amplifier (`ST91D314` op-amp on `A053538`). Jumpers `JAMAUD` select JAMMA mono vs `JSPKR` stereo, and `JSP1`/`JSP2` configure subwoofer routing (`U-6152`).

## 7. Software catalogue summary

Facts extracted from M1 1999–2354, 2508–2531 (pinned MAME `7713cf7196a5f412c206117ce2c0d01320e5379f`). No ROM bytes or keys are included. All CoJag sets share Jerry's 4 KiB internal wave ROM (`jagwave.rom`, CRC32 `7a25ee5b`, SHA-1 `58117e11fd6478c521fbd3fdbe157f39567552f0`).

| Set (parent) | Year | CPU board | Storage & media identity | Controls | Notes |
|---|---|---|---|---|---|
| `area51` | 1996 | R3041 | HDD `area51.chd` (`3b303bc37e206a6d7339352c869f050d04186f11`) | 2× Lightgun | Atari Games license; GUTS 2.06CJ |
| `area51t` (`area51`) | 1995 | 68EC020 | HDD `area51t.chd` (`d2865cc7b1bb08a4393a72013a90e18d8a8f9860`) | 2× Lightgun | Time Warner license, Oct 1996; OS 2.03CJ |
| `area51ta` (`area51`) | 1995 | 68EC020 | HDD `area51t.chd` (`d2865cc7b1bb08a4393a72013a90e18d8a8f9860`) | 2× Lightgun | Time Warner license, Nov 1995; OS 2.03CJ |
| `area51a` (`area51`) | 1995 | 68EC020 | HDD `area51.chd` (`3b303bc37e206a6d7339352c869f050d04186f11`) | 2× Lightgun | Atari Games license, Oct 1995; OS 2.03CJ |
| `maxforce` | 1996 | R3041 | HDD `maxforce.chd` (`d54e7a8f3866bb2a1d28ae637e7c92ffa4dbe558`) | 2× Lightgun | v1.05; security check (`U-6140`) |
| `maxf_102` (`maxforce`) | 1996 | R3041 | HDD `maxforce.chd` (`d54e7a8f3866bb2a1d28ae637e7c92ffa4dbe558`) | 2× Lightgun | v1.02; security check (`U-6140`) |
| `maxf_ng` (`maxforce`) | 1996 | R3041 | HDD `maxforce.chd` + factory `28c16.17z` (`4f01f02ff95f31ced87a3cdd7f171afd92551266`) | 2× Lightgun | No Gore; security check (`U-6140`) |
| `area51mx` | 1998 | 68EC020 | HDD `area51mx.chd` (`5ff10f4e87094d4449eabf3de7549564ca568c7e`) | 2× Lightgun | Duo v2.0; GUTS 2.04CJ; security check (`U-6140`) |
| `a51mxr3k` (`area51mx`) | 1998 | R3041 | HDD `area51mx.chd` (`5ff10f4e87094d4449eabf3de7549564ca568c7e`) | 2× Lightgun | Duo R3000 (2/10/98); GUTS 2.07CJ; `U-6140` |
| `a51mxr3ka` (`area51mx`) | 1998 | R3041 | HDD `area51mx.chd` (`5ff10f4e87094d4449eabf3de7549564ca568c7e`) | 2× Lightgun | Duo R3000 (2/02/98); GUTS 2.07CJ; `U-6140` |
| `vcircle` | 1996 | R3041 | HDD `vcircle.chd` (`bfa79c4cacdc9c2cd6362f62a23056b3e35a2034`) | 2P 8-way + 6-btn | Prototype fighter; uses `mainram2` |
| `fishfren` | 1995 | R3041 | 12 MiB 64-bit ROM board (mirrored to 16 MiB) | 2P 8-way + 3-btn | Prototype; OS 2.02CJ |
| `freezeat` (+6 clones) | 1996 | R3041 | 16 MiB 64-bit ROM board (`freezeat`, `freezeatjp`, `freezeat2–6`) | 2P 8-way + 3-btn | Prototypes (1 MiB program ROM) |

### Behaviour and quirks

1. **Three independent crystals.** `PCLK` (26 MHz), `VCLK` (14.318181 MHz), and host CPU (25 MHz 68EC020 or 20 MHz R3041) are asynchronous on CoJag, unlike retail Jaguar's unified crystal (M1 48–50,141–145,217).
2. **GPU is an IDE bus master.** TOM's GPU directly accesses `VT83C461` at `E00030–E003F7` and wakes on Jerry `EINT0` → GPU IRQ1 to stream HDD data into shared DRAM (M1 1190–1192; M4 150–169).
3. **EEPROM byte lane flips between CPU boards.** `AT28C16` sits in bits `31..24` on 68EC020 (`A20000`) and bits `7..0` on R3041 (`18000000`), with unpopulated lanes pulled high (M1 761–794).
4. **R3041 is big-endian with IDT `kuseg` offset.** Code, data, unaligned load/store instructions, and the 2 KiB I-cache / 512 B D-cache differ fundamentally from PlayStation's little-endian CW33300 (M1 1656; M6 254–257,795–830; R3K).
5. **No Jaguar BIOS or cart header check.** CoJag boards execute Atari Games' `GUTS` / `OS 2.0xCJ` directly from 32-bit EPROMs without the retail Jaguar 128 KiB boot ROM or GPU `$03D0DEAD` cartridge checksum (M1 453–461,1145,1156).
6. **Hardware volume control is live.** Cabinet `VOLUMEUP`/`VOLUMEDOWN` buttons are read by software on `GPIO3`, which bit-bangs I²C commands to `TEA6320T` over `misc_control` bits 5:4 (M1 460–465,1309–1310).

## 8. Known unknowns

Shared TOM/JERRY/JRISC silicon unknowns stay in `U-2800..U-2879`; shared MC68EC020 unknowns stay in `U-4908..U-4975`. CoJag-specific unknowns are reserved in [U-6130..U-6159](../../unknowns/RANGES.md):

- [U-6130](../../unknowns/U-6130-cojag-clocks-dividers.md) — Exact oscillator dividers for R3041, TOM/JERRY `PCLK`, and TOM `VCLK`.
- [U-6131](../../unknowns/U-6131-cojag-dram-sram-decode.md) — Populated DRAM banks (4/6 MiB vs 8 MiB decode) and R3041 `mainram`/`mainram2` sizing.
- [U-6132](../../unknowns/U-6132-cojag-68020-reset-overlay.md) — `EC20X32` `XC7354` 68EC020 reset vector overlay and `misc_control.D0` (`XBUS`) switch.
- [U-6133](../../unknowns/U-6133-cojag-r3041-cop0-cache.md) — `IDT 79R3041` COP0 registers (`BusCtrl`, `PortSize`, `Config`, `Count`/`Compare`) and cache semantics.
- [U-6134](../../unknowns/U-6134-cojag-host-irq-iack.md) — 68EC020 IPL6 IACK (autovector vs CPLD vector) and R3041 interrupt-line wiring.
- [U-6135](../../unknowns/U-6135-cojag-eeprom-watchdog.md) — `AT28C16` write-enable gate, busy timing, and `DS1232` watchdog timeout.
- [U-6138](../../unknowns/U-6138-cojag-32bit-bus-arbitration.md) — 32-bit host bus (`MEMCON1.CPU32`) arbitration, wait states, and GPU/DSP local-space rules.
- [U-6139](../../unknowns/U-6139-cojag-jerry-eint0-gpu-irq.md) — IDE IRQ → Jerry `EINT0` → `DINT` → GPU IRQ1 / TOM `INT1` propagation and clear order.
- [U-6140](../../unknowns/U-6140-cojag-protection-mechanism.md) — Hardware security check bypassed by MAME in *Maximum Force* and *Area 51 / Maximum Force Duo*.
- [U-6141](../../unknowns/U-6141-cojag-romboard-banking.md) — 64-bit ROM-board banking edge, partial-population mirrors, and `fishfren` `04D001F0`/`3F0` writes.
- [U-6144](../../unknowns/U-6144-cojag-vt83c461-config-timing.md) — `VT83C461` config registers (`+30..+3F`), 32-bit PIO endianness, and ATA PIO timing.
- [U-6145](../../unknowns/U-6145-cojag-ide-drive-identify.md) — ATA `IDENTIFY DEVICE` parameters, command set, and GPU-vs-CPU PIO transfer rules.
- [U-6150](../../unknowns/U-6150-cojag-lightgun-counters.md) — Actel `A1010B` lightgun H/V counter clock, `^ 0x1FF` origin, optical latch window, and valid-bit clear.
- [U-6151](../../unknowns/U-6151-cojag-gpio-vsyncneq-outputs.md) — `GPIO3` upper bits, `/VSYNCNEQ` waveform, and `GPIO4` output latch wiring across cabinets.
- [U-6152](../../unknowns/U-6152-cojag-tea6320-audio-path.md) — `TEA6320T` I²C volume/fader bit-bang path, `AK4310VM` latency, and mono/stereo/subwoofer jumpers.

## 9. References

References record hardware facts and observations; no implementation code or lookup tables were copied.

- **J** — Atari Corp., *Jaguar Technical Reference Manual*, rev. 8 (28 Feb 2001) and *Jaguar Software Reference Manual*, v2.4, as cited in TopEmu's `top-tom`, `top-jerry`, `top-jrisc`, and `top-core/src/jag/bus.rs`. `official` for Jaguar silicon.
- **M68** — Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual* (M68020UM/AD Rev. 2). `official` for MC68EC020.
- **R3K** — Integrated Device Technology, *IDT79R3041 RISController Hardware / Software Reference Manual* and *R30xx Family Software Reference Manual* (1994). `official` for IDT 79R3041.
- **A** — Atari Games, *Area 51* / *Maximum Force* Operator's, Maintenance, and Service Manuals (TM-402 dedicated / TM-405 universal kit; Chapter 1–3 self-test/calibration and Chapter 5 CoJag & Gun Board schematics). Cited for manual scope only; scans were not directly inspected in this study.
- **M1–M7** — MAME contributors, pinned revision [`7713cf7196a5f412c206117ce2c0d01320e5379f`](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f), `single-source`:
  - **M1** `src/mame/atari/jaguar.cpp:1–272,375–482,580–626,761–965,1119–1226,1291–1500,1654–1748,1999–2531` (PCB surveys, memory maps, inputs, machine configs, ROM/CHD declarations, speedups & patches).
  - **M2** `src/mame/atari/jaguar.h:30–32,120–280` (clock constants and device state).
  - **M3** `src/mame/atari/jaguar_v.cpp:54–100,196–264,570–770,950–1010` (TOM registers, host IRQ routing, CoJag lightgun reads, pixel clock).
  - **M4** `src/mame/atari/jaguar_a.cpp:148–178,243–296,395–475` (Jerry `EINT0` → GPU IRQ1 routing, JPIT, I²S serial DAC).
  - **M5** `src/devices/machine/vt83c461.h:16–60`, `src/devices/machine/vt83c461.cpp:1–98`, `src/devices/machine/idectrl.cpp:100–204` (VIA VT83C461 config registers and 32-bit PIO ATA interface).
  - **M6** `src/devices/cpu/mips/mips1.h:203–273`, `src/devices/cpu/mips/mips1.cpp:61–75,203–257,351–387,795–830` (IDT R3041 COP0, cache sizes, big-endian, fixed `kuseg` offset).
  - **M7** `src/devices/cpu/jaguar/jaguar.cpp:205–219,578–623` (JRISC `branch_hack` context).
- **T** — TopEmu at [`2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d/crates), audited in [plan.md](plan.md#2-reuse-audit-and-extraction-order).
