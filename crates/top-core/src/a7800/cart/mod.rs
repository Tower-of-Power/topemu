// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 cartridge boards (S-A78-CART)
//!
//! **Used in** NTSC and PAL Atari 7800 7800-mode cartridge slots, including
//! retail, development, pass-through and modern boards. The 2600-compatible
//! operating mode uses the Atari 2600 cartridge contract. \[1\]\[2\]
//!
//! ## Overview
//!
//! A board configuration describes ROM organization, decoded ranges, write
//! hotspots, reset-latch values, RAM size/address wiring and persistence,
//! sound chips and their independent interrupt connections, and the ordered
//! pass-through devices. Both controller selections and the resolved NTSC/PAL
//! timing profile belong to the resolved configuration. The A78 envelope
//! expresses a subset of those facts. The loader specification in
//! `top-cart/src/a7800` defines how to resolve headers, raw media and catalogue
//! evidence. Configuration is immutable during play. The addressed devices,
//! RAM and bank latches hold mutable state. Every cartridge read carries its
//! master (SALLY or MARIA DMA) through each device in the stack. The console
//! supplies bus timing and ownership. On the connector, the cart sees 6502
//! addresses and data, R/W, HALT and buffered Φ2. Sound chips receive clocks
//! from the board that hosts them and their output reaches the console on
//! the single external audio conductor. \[1\]\[2\]\[6\]\[7\]\[8\]
//!
//! ## Register / bus map
//!
//! ```text
//! Address        Read on configured board             Write on configured board
//! $0440-$044f    POKEY 2 or sole $0440 POKEY           POKEY register
//! $0450-$045f    POKEY 1 (cart or enabled XM)          POKEY register
//! $0460-$0461    Enabled XM YM2151                    YM2151 address/data ports
//! $0470-$047f    XM control decode (see XM spec)      XM control / RAM page latches
//! $0800-$0fff    POKEY @ $0800, low nibble selects    Same (A7800 window)
//! $1000-$17ff    HSC work RAM or XM HSC RAM            HSC RAM
//! $3000-$3fff    HSC ROM or 52 KiB BankSet ROM         As decoded by selected board
//! $4000-$7fff    Low window: ROM/RAM/POKEY/unclaimed   RAM or POKEY where decoded
//! $8000-$bfff    Linear ROM or banked ROM             SuperGame broad hotspot,
//!                                                     Absolute $8000,
//!                                                     Souper $8000-$8007
//! $c000-$ffff    Usually fixed ROM                    Activision $ff80-$ff8f,
//!                                                     or EXRAM/M2 DMA RAM alias
//! ```
//!
//! The low sound/expansion ranges decode only on boards that claim them.
//! POKEY at `$4000` on stock boards mirrors its 16 registers across
//! `$4000–$7fff`. A `$0440` and `$0450` pair has two independent 16-register
//! apertures. The pin numbers relevant to the cart are 1 R/W, 2 HALT,
//! 18 `EAudio`, 31 active-low IRQ and 32 Φ2. The connector has one IRQ input
//! into the console, separate from MARIA NMI. The connector and stock
//! sound decode come from period and traced schematics. A7800 is the
//! single source for the wider $0800 aperture. \[1\]\[2\]\[3\]\[6\]\[7\]\[8\]
//!
//! ## Behavior and quirks
//!
//! 1. **Linear ROM.** Ordinary 8–48 KiB images end at `$ffff`. For example,
//!    8 KiB starts at `$e000`, 16 at `$c000`, 32 at `$8000`, 48 at `$4000`.
//!    Lower addresses are unclaimed unless a device is fitted. The standalone
//!    A7800 handlers often return `$ff` there. Represent an unclaimed read
//!    separately so the console's open-bus contract can supply the value.
//!    ROM writes have no effect unless the board decodes the write for
//!    another purpose (for example a hotspot or write-only audio).
//!    Alignment is consensus. A7800 supplies the standalone fill value.
//!    The bus interface is a TopEmu choice. \[3\]\[4\]\[9\]
//! 2. **SuperGame.** Number main ROM banks in payload order in 16 KiB
//!    units. `$8000–$bfff` reads the selected bank. A SALLY write anywhere
//!    in that window selects it from the low bank-number bits. The last
//!    main bank is fixed at `$c000–$ffff`. 64/128/256/512 KiB main arrays
//!    have 4/8/16/32 banks, respectively. A7800 masks writes by the bank count
//!    and defaults the low window of its plain SuperGame profile to EXFIX
//!    (penultimate main bank, bank 6 for 128 KiB). Use that default for
//!    legacy plain SuperGame with no better board evidence. Keep an
//!    explicit unclaimed window available (including v4 option 0), since
//!    some boards omit the low ROM decode. EXROM maps a separate leading
//!    16 KiB payload bank at `$4000–$7fff`. An EXROM write of bank 0 selects
//!    the first *main* bank, payload bank 1. For the 144 KiB A7800 profile
//!    the latch starts on payload bank 0 before the first hotspot write,
//!    and the last of the nine payload banks is fixed at `$c000`. Ordinary
//!    RAM, EXRAM/A8, EXRAM/M2, EXRAM/X2 or a POKEY at `$4000` are alternative
//!    low-window configurations. The two Donkey Kong XM demo profiles
//!    claim both EXROM and POKEY at `$4000` in their measured headers.
//!    Model that overlap with EXROM driving reads and POKEY receiving writes
//!    (catalogue profile, physical decode unverified). \[15\]
//!    A7800's `VersaBoard` and MegaCart+ use
//!    data bit 5 for EXRAM/X2 (two 16 KiB pages at `$4000–$7fff`)
//!    and data bits 0–3 or 0–4 for the 256 or 512 KiB ROM selection,
//!    respectively. Both page and ROM selection reset to zero.
//!    Ordinary SuperGame is consensus. A7800 supplies the reset, EXFIX
//!    default and large-board latch behavior as a single source. `ProSystem`
//!    uses a more restrictive bank-write range of values. \[3\]\[4\]\[5\]\[9\]
//! 3. **RAM decode and durability.** Store physical length and decode as
//!    separate properties. An ordinary 16 KiB device fills `$4000–$7fff`.
//!    The 8 KiB EXRAM/A8 option mirrors adjacent 256-byte pages by ignoring
//!    address bit 8. In Rescue on Fractalus the dump and board evidence
//!    support 2 KiB rather than 8/16 KiB, with each 256-byte block appearing
//!    twice at `$4000–$4fff`. For that profile the rest of the low window
//!    is unclaimed pending decode evidence. Period reports put 8 KiB
//!    SuperGame RAM at `$6000–$7fff`. The traced C300565 confirms this
//!    for its 6264 population (e.g. Jinks and Tower Toppler). A13 drives
//!    the active-high chip select at U2 pin 26. On the 62256 population
//!    (e.g. Winter Games), A13 is an address line and the low window
//!    exposes 16 KiB of the 32 KiB chip. A7800 installs a full 16 KiB
//!    window for its generic raw SuperGame-RAM profile. Use the traced
//!    partial decode for the known board and keep capacity, decode and
//!    mirroring explicit for other boards. EXRAM/M2 is the 32 KiB master-selected RAM form in note 5,
//!    distinct from EXRAM/X2. An 8 or 16 KiB battery-backed board uses the
//!    same address decoder as its volatile counterpart and the selected
//!    battery-backed range persists across power cycles. The A78 v3/v4
//!    encoding alone cannot distinguish battery from volatile, and
//!    external HSC or `SaveKey` support does not make the cartridge RAM
//!    durable. Traced boards and period reports cover population and
//!    decode. The RAM names come from the format definition. TopEmu
//!    specifies how to configure persistence when the header is silent. \[3\]\[4\]\[6\]\[10\]\[14\]
//! 4. **Absolute and Activision.** Absolute uses a 64 KiB image whose last
//!    32 KiB is fixed at `$8000–$ffff`. Payload bank 0 or 1 appears at
//!    `$4000–$7fff`. Only a write to `$8000` changes the bank. Bit 0
//!    selects bank 0 and wins when both bits are set. Bit 1 alone
//!    selects bank 1. With both bits clear the bank is unchanged. `ProSystem`
//!    accepts just the literal values 1 and 2. Activision uses a 128 KiB
//!    image. Its banked window is `$a000–$dfff`. A write to `$ff80–$ff8f`
//!    selects address bits 0–2 as the bank. Data is immaterial. The fixed
//!    8 KiB windows at `$4000`, `$6000`, `$8000`, `$e000` begin at
//!    image offsets `$1a000`, `$18000`, `$1e000`, `$1c000`, respectively.
//!    `ProSystem` treats writes above `$ff8f` as hotspots too. The reset
//!    selection is bank 0 for both boards. The maps and original hotspots
//!    have consensus evidence. A7800 supplies the full hotspot decoding
//!    and reset as a single source. \[3\]\[4\]\[9\]
//! 5. **BankSet, EXRAM/M2 and bus ownership.** Split a BankSet image into
//!    two equal, separately mapped halves, SALLY first, MARIA second. The
//!    linear variants are 2×32, 2×48 and 2×52 KiB, with their ROM ending
//!    at `$ffff` in both views. The 52 KiB map starts at `$3000` and
//!    conflicts with separate HSC ROM. In a SuperGame BankSet, one SALLY
//!    hotspot write selects the same bank **number** in both halves. Each
//!    master sees its own switched and fixed banks. The inventor's guide
//!    lists 2×128 KiB. A7800 also models 2×256 KiB with a four-bit latch. EXRAM/M2 gives each master a different
//!    16 KiB RAM page at `$4000–$7fff`. SALLY writes there change its
//!    page. SALLY writes `$c000–$ffff` update the other page at the matching
//!    offset. SALLY reads of the upper range still see ROM. A MARIA read
//!    updates no mapper latch. BankSet ROM overlaid by POKEY at `$4000`
//!    still drives reads if ROM occupies the window and POKEY is write-only
//!    there. The documented physical HALT select changes to MARIA after
//!    the second falling Φ2 edge with HALT low and reverts when HALT goes
//!    high. A7800 instead switches its view on entry to the MARIA DMA
//!    callback. For emulation hand the cart the actual bus master for
//!    each read. The console timing spec decides when MARIA owns the bus.
//!    A SALLY read during the halt handoff still uses SALLY's view. The
//!    designer's document covers wiring and timing. A7800 supplies the
//!    modeled DMA view and larger configuration as a single source. \[7\]
//! 6. **Souper.** The 512 KiB profile switches one of 32 16 KiB banks at
//!    `$8000–$bfff` and fixes bank 31 at `$c000–$ffff`. The 32 KiB
//!    EXRAM has eight 4 KiB pages. SALLY sees pages 0–3 at `$4000–$7fff`
//!    unless mode bit 2 redirects the last two windows (at `$6000` and
//!    `$7000`) through page selectors. Write `$8000` for ROM bank (low
//!    five bits), `$8001/$8002` for character selectors A/B, `$8003`
//!    for mode, `$8004/$8005` for EXRAM pages (low three bits), and
//!    `$8007` for the separate audio device's command port. For the cold-start
//!    profile use bank 0 and zeroed mode and page selectors. These are
//!    modeled values awaiting hardware confirmation. In ordinary mode
//!    MARIA uses SALLY's map. With mode bit 0 set, MARIA reads `$c000–$ffff`
//!    through the `$4000–$7fff` EXRAM map. If bit 1 is also set, MARIA
//!    reads `$8000–$9fff` from the first 8 KiB of fixed bank 31, and
//!    reads `$a000–$bfff` from the character mapping. In that mapping
//!    address bit 7 chooses A/B. Selector bits 7–1 drive ROM bits 18–12,
//!    selector bit 0 drives ROM bit 7, and the address supplies bits 11–8
//!    and 6–0. Below `$8000` MARIA uses the ordinary map in every mode.
//!    This is the `ProSystem` model for a board absent from A7800 v5.2.
//!    `BupChip` audio and physical reset details remain independently
//!    scoped. `ProSystem` is the single source for the model. The related
//!    js7800 implementation corroborates the map, and the developer
//!    identifies the separate `BupChip`. \[9\]\[11\]
//! 7. **IRQ and mono output.** Each chip keeps its own internal interrupt
//!    status whether or not its output is connected. Combine asserted,
//!    connected cart/expansion sources at SALLY's active-low IRQ.
//!    The traced C026461 Rev A Ballblazer and C301105-001 Commando boards
//!    mark both the POKEY IRQ pin and connector pin 31 as disconnected.
//!    Use IRQ disconnected for the stock profiles, consistent with
//!    A7800's device setups. The console's RIOT IRQ is unwired. A v3/v4
//!    IRQ declaration selects output routing, including which of two
//!    POKEYs drives pin 31. With no declaration or specific wiring
//!    evidence, do not assert SALLY IRQ from a sound device. Both POKEYs
//!    on a dual board mix to the stock console's one external audio input.
//!    A7800 likewise mixes the XM POKEY and both YM2151 outputs to mono.
//!    A stereo presentation or downstream board with separate outputs
//!    requires a separate profile. Retain the gains, device clock and
//!    PAL rules in the sound/expansion specs. The traced stock carts take
//!    POKEY clock from connector Φ2. A7800 uses the NTSC CPU rate for its
//!    cartridge POKEYs, and twice that rate for the XM YM2151. The stock
//!    signal path is evidenced by the traced and period schematics. XM
//!    mixing has single-source (A7800) evidence. \[1\]\[2\]\[3\]\[6\]\[8\]\[12\]
//! 8. **Pass-through.** Standalone HSC owns `$1000–$17ff` (2 KiB
//!    battery RAM) and `$3000–$3fff` (4 KiB ROM). The top-slot cartridge
//!    sees its unclaimed game accesses and the original bus master.
//!    XM interposes its own registers and overlays ahead of the top
//!    slot. Its RAM windows select independently for SALLY and MARIA.
//!    The model in A7800 implements optional HSC ROM, POKEY at `$0450`,
//!    YM2151 at `$0460/$0461` and 128 KiB RAM. Its HSC RAM stays accessible
//!    even when its HSC ROM is disabled. See the XM/HSC specification for
//!    control bits, overlay priority, exact forwarding and persistence.
//!    The HSC map has period documentation. The chosen XM behavior
//!    comes from A7800 as a single source. \[8\]\[12\]
//! 9. **Development and monitor media.** Atari's C300358 RAM Card is
//!    distinct from a retail ROM or POKEY cart. The kit uses a parallel
//!    connection to its Atari ST host. The traced card shows a 16 KiB
//!    EPROM, separately banked SRAM, HALT/Φ2 logic and a 6520 PIA
//!    whose interrupts reach cart IRQ. The downloaded ROM alone does
//!    not model the card. The catalogue separately identifies Atari's
//!    flat diagnostic release and its prototype, the HSC prototype ROM,
//!    and the Harry Dodgson monitor program. The latter is a third-party
//!    development tool: records distinguish an early 7800-only monitor
//!    from a two-mode board with 8 KiB battery RAM. The sampled 8 KiB
//!    file alone does not establish which complete PCB image it came from.
//!    Evidence comes from traced documentation and sampled media. The
//!    catalogue qualifies the board assignments for unresolved dumps. \[4\]\[10\]\[13\]
//!
//! ## Known unknowns
//!
//! - U-1828 — complete chip-select/mirroring of small retail and prototype RAM.
//! - U-1829 — physical power-on state and decode limits of the write hotspots.
//! - U-1830 — HALT/Φ2 edge and turnaround seen on physical BankSet revisions.
//! - U-1831 — alternate dual-POKEY and XM IRQ/audio wiring.
//! - U-1832 — per-board battery RAM wiring and persistence metadata.
//! - U-1833 — Souper hardware power-on, unused decode and independent audio.
//! - U-1834 — exact Dev Card and Monitor Card board/revision coverage.
//! - U-1835 — residual catalogue coverage and weak raw detection collisions.
//!
//! ## References
//!
//! 1. Atari, [Schematic Diagram 7800, C025231-001 Rev A](https://wiki.retrotechcollection.com/index.php?title=File:Atari_7800_Schematic_Diagram_C025231-001.pdf),
//!    sheet 1, U2 CPU, U9 RIOT and cartridge connector. Period document.
//! 2. Jindroush, [7800 Cartridge Info](https://www.atarimax.com/jindroush.atari.org/7800cart.html),
//!    connector pinout and physical board inventory.
//! 3. [A7800 v5.2](https://github.com/7800-devtools/a7800/tree/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/devices/bus/a7800),
//!    `4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2`,
//!    `src/devices/bus/a7800/rom.cpp:206–541`, `rom.h:200–365`,
//!    `a78_slot.cpp:68–78,388–529`, and `src/mame/drivers/a7800.cpp:1139–1183,1223–1237`.
//! 4. Eckhard Stolberg, [ATARI 7800 BANKSWITCHING GUIDE](https://7800.8bitdev.org/index.php/ATARI_7800_BANKSWITCHING_GUIDE),
//!    board maps and game list. Period-era hardware notes.
//! 5. A7800 at the revision in \[3\], `src/devices/bus/a7800/cpuwiz.cpp:68–118`.
//! 6. [A78 Header v4.2](https://github.com/7800-devtools/a78_asm_header/blob/abc32926402ee8d82f67aa4a67fe9e37a94e18b1/a78header.asm#L56-L190),
//!    `abc32926402ee8d82f67aa4a67fe9e37a94e18b1:a78header.asm:56–190`.
//! 7. Fred Quimby and Mike Saarna, [Bankset Bankswitching](https://7800.8bitdev.org/index.php/Bankset_Bankswitching),
//!    and A7800 at \[3\], `src/devices/bus/a7800/bankset.cpp:39–85,180–219,312–328,403–471,548–602`,
//!    `src/mame/drivers/a7800.cpp:481–486,1148–1177`.
//! 8. A7800 at \[3\], `src/devices/bus/a7800/hiscore.cpp:30–72` and
//!    `xm.cpp:83–212`. Atari/GCC HSC behavior is also described in the
//!    [High Score Cartridge manual](https://www.atari7800.org/manuals/High_Score.htm).
//! 9. [ProSystem libretro](https://github.com/libretro/prosystem-libretro/tree/8a88014287c7a01cd568067e5a557d0a2b2a051f/core),
//!    `8a88014287c7a01cd568067e5a557d0a2b2a051f:core/Cartridge.c:145–176,342–463,475–499`,
//!    `Cartridge.h:42–51`, `Memory.c:51–78`, `Memory.h:30`, `Maria.c:51–68`.
//! 10. [MAME a7800 software list](https://github.com/mamedev/mame/blob/492ba87b59b1c76884736f05c209c36cf4d59270/hash/a7800.xml),
//!     `492ba87b59b1c76884736f05c209c36cf4d59270:hash/a7800.xml:185–215,236–273,1432–1462,2221–2236,2685–2701,2751–2766,2879–2894`.
//!     The current MAME driver is related to A7800 and does not provide
//!     independent emulator consensus.
//! 11. [js7800](https://github.com/raz0red/js7800/blob/2c1b91468a63dc56b6a2350c5dd3e585ed10dffe/src/js/prosystem/Cartridge.js),
//!     `2c1b91468a63dc56b6a2350c5dd3e585ed10dffe:src/js/prosystem/Cartridge.js:52–66,719–727,773–805`.
//!     [PenguiNet Rikki & Vikki announcement and FAQ](https://forums.atariage.com/topic/285896-rikki-vikki/).
//! 12. Traced schematics by Dan Boris, redrawn by Guru, 2025,
//!     [C026461](https://atarihq.com/danb/7800cart/C026461.pdf) and
//!     [C301105-001](https://atarihq.com/danb/7800cart/C301105.pdf), sheet 1
//!     of each, POKEY and edge connector no-connect symbols at IRQ.
//! 13. Mitchell Orman, [Atari 7800 Development RAM Card](https://www.atari7800.org/manuals/Devcard.htm)
//!     and Dan Boris, [C300358 schematic](https://www.atari7800.org/manuals/C300358.pdf),
//!     sheets 1–2. AtariAge, [Harry Dodgson Monitor Cartridge](https://atariage.com/software_page.php?SoftwareLabelID=1018&SystemID=7800).
//! 14. Dan Boris and Guru, [C300565-XXX traced schematic](https://atarihq.com/danb/7800cart/C300565.pdf),
//!     sheet 1, U2 population table and A13 to pin 26. Hitachi
//!     [HM6264 data book entry](https://bitsavers.trailing-edge.com/components/hitachi/_dataBooks/1987_M11_Hitachi_IC_Memories_Data_Book.pdf#page=178),
//!     pin assignment and operating mode table.
//! 15. Local measurements recorded in `top-cart/src/a7800/facts-v1.tsv`,
//!     rows for payloads `65b723b470d287af51e9888813149c43fb11ac26` and
//!     `7825c1946e3c7492fa9bbfae33029cd68c0d1135`.
//!
//! These notes were authored on the research side of the clean-room process.
//! The pinned references are evidence for the prose specification.

use alloc::vec;

use sha2::{Digest, Sha256};
use top_cart::a7800::{
    BoardConfig, Irq, Mapper, Ram, RamDecode as ResolvedDecode, Window,
    mapper::{self, BankSet, BusMaster, Latches, LowRom, RamDecode, Rom, Scheme},
};
use top_state::{MemBlock, MemClass, MemId, file::PowerOn};

use super::PowerOnError;

pub(super) const CART_PATH: [u8; 4] = [5, 0, 0, 0];

/// Passive cartridge inspection for debugger clients. ROM offsets are
/// relative to the stripped payload. BIOS and expansions can overlay these
/// cartridge addresses on the console bus.
pub trait CartridgeInspect {
    fn configuration(&self) -> BoardConfig;
    fn selected_bank(&self) -> Option<u8>;
    fn rom_offset(&self, master: BusMaster, address: u16) -> Option<usize>;
    fn ram_bytes(&self) -> Option<&[u8]>;
    fn rom_bytes(&self) -> &[u8];
}

/// Per-title store key, derived before power-on so the host can read the
/// battery image. It binds the stripped payload and the resolved battery
/// geometry. Returns `None` if there is no supported battery RAM.
#[must_use]
pub fn cartridge_battery_key(config: BoardConfig, payload: &[u8]) -> Option<[u8; 32]> {
    let Window::Ram(ram @ Ram { battery: true, .. }) = config.window else {
        return None;
    };
    scheme(config)?;
    config.validate(payload.len()).ok()?;

    let mut hash = Sha256::new();
    hash.update(b"A780 cartridge battery v1");
    hash.update(Sha256::digest(payload));
    hash.update((payload.len() as u64).to_le_bytes());
    hash.update(ram.capacity.to_le_bytes());
    hash.update([ram.decode as u8]);
    Some(hash.finalize().into())
}

/// The tier-1 Atari 2600 cartridge schemes use the same physical bus protocol
/// on either console. Coprocessor and tape launches have separate requirements.
pub(super) fn compatibility_cart(
    scheme: top_cart::A2600Scheme,
    payload: &[u8],
    power: PowerOn,
) -> Result<top_a2600::cart::Mapper, PowerOnError> {
    use top_cart::A2600Scheme::{
        Cv, E0, E7, F4, F4Sc, F6, F6Sc, F8, F8Sc, Fa, Fe, Rom2K, Rom4K, Rom4KSc, S0840, ThreeF, Ua,
        UaSw,
    };
    if !matches!(
        scheme,
        Rom2K
            | Rom4K
            | Rom4KSc
            | F8
            | F8Sc
            | F6
            | F6Sc
            | F4
            | F4Sc
            | Fe
            | E0
            | E7
            | ThreeF
            | Fa
            | Ua
            | UaSw
            | Cv
            | S0840
    ) {
        return Err(PowerOnError::CompatibilityCart(
            top_cart::A2600MapperError::UnsupportedScheme(scheme),
        ));
    }
    top_a2600::cart::Mapper::new(scheme, payload.into(), CART_PATH, power, false)
        .map_err(PowerOnError::CompatibilityCart)
}

pub(super) struct Slot {
    config: BoardConfig,
    rom: Rom,
    ram: Option<(RamDecode, MemBlock)>,
}

impl Slot {
    pub(super) fn new(
        config: BoardConfig,
        payload: &[u8],
        power: PowerOn,
        saved: Option<&[u8]>,
    ) -> Result<Self, PowerOnError> {
        let scheme = scheme(config).ok_or(PowerOnError::UnsupportedScheme(config))?;
        let ram = match config.window {
            Window::Ram(ram) => Some((decode(ram), ram.battery)),
            _ => None,
        };
        // Validate physical geometry and overlapping address selects even
        // when the configuration was constructed outside the media resolver.
        if !(payload.is_empty() && scheme == Scheme::Flat && config.window == Window::Unclaimed) {
            config
                .validate(payload.len())
                .map_err(PowerOnError::CartConfiguration)?;
        }
        let rom = Rom::new(scheme, payload).ok_or(PowerOnError::UnsupportedScheme(config))?;
        let expected = ram
            .filter(|&(_, battery)| battery)
            .map(|(decode, _)| decode.visible_len());
        if let Some(bytes) = saved {
            if Some(bytes.len()) != expected {
                return Err(PowerOnError::BatterySize {
                    expected,
                    actual: bytes.len(),
                });
            }
        }
        let ram = ram.map(|(decode, battery)| {
            let len = decode.visible_len();
            let class = if battery {
                MemClass::Durable
            } else {
                MemClass::Volatile
            };
            let mut block = MemBlock::new(
                MemId {
                    path: CART_PATH,
                    key: 1,
                },
                class,
                len,
            );
            if battery {
                let erased;
                let image = if let Some(bytes) = saved {
                    bytes
                } else {
                    erased = vec![0xff; len];
                    &erased
                };
                assert!(block.write(0, image));
            } else {
                let image: alloc::vec::Vec<_> = (0..len)
                    .map(|offset| power.byte(CART_PATH, 1, 1, offset as u64))
                    .collect();
                assert!(block.write(0, &image));
            }
            (decode, block)
        });
        Ok(Self { config, rom, ram })
    }

    pub(super) fn read(&self, master: BusMaster, address: u16) -> Option<u8> {
        self.ram
            .as_ref()
            .and_then(|(decode, block)| {
                block.get(self.rom.ram_read_offset(*decode, master, address)?)
            })
            .or_else(|| self.rom.read(master, address))
    }

    pub(super) fn sally_rom_windows(&self) -> Option<mapper::SallyRomWindows> {
        self.ram
            .is_none()
            .then(|| self.rom.sally_rom_windows())
            .flatten()
    }

    #[inline]
    pub(super) fn read_sally_window(
        &self,
        windows: &mapper::SallyRomWindows,
        address: u16,
    ) -> Option<u8> {
        self.rom.read_sally_window(windows, address)
    }

    pub(super) fn mapped_rom_offset(&self, master: BusMaster, address: u16) -> Option<usize> {
        if self.ram.as_ref().is_some_and(|(decode, block)| {
            self.rom
                .ram_read_offset(*decode, master, address)
                .is_some_and(|offset| block.get(offset).is_some())
        }) {
            None
        } else {
            self.rom.rom_offset(master, address)
        }
    }

    pub(super) fn ram_read_offset(&self, master: BusMaster, address: u16) -> Option<usize> {
        let (decode, block) = self.ram.as_ref()?;
        let offset = self.rom.ram_read_offset(*decode, master, address)?;
        block.get(offset).map(|_| offset)
    }

    pub(super) fn ram_write_offset(&self, address: u16) -> Option<usize> {
        let (decode, _) = self.ram.as_ref()?;
        self.rom.ram_write_offset(*decode, address)
    }

    pub(super) fn debug_ram_offset(
        &self,
        master: BusMaster,
        address: u16,
        read: bool,
    ) -> Option<(usize, bool)> {
        let offset = if read {
            self.ram_read_offset(master, address)?
        } else {
            self.ram_write_offset(address)?
        };
        let block = self.memory()?;
        block.get(offset)?;
        Some((offset, block.class() == MemClass::Volatile))
    }

    pub(super) fn write(&mut self, address: u16, data: u8) {
        if let Some((decode, block)) = &mut self.ram {
            if let Some(offset) = self.rom.ram_write_offset(*decode, address) {
                assert!(block.set(offset, data));
            }
        }
        self.rom.write(address, data);
    }

    pub(super) fn memory(&self) -> Option<&MemBlock> {
        self.ram.as_ref().map(|(_, block)| block)
    }

    pub(super) fn memory_mut(&mut self) -> Option<&mut MemBlock> {
        self.ram.as_mut().map(|(_, block)| block)
    }

    pub(super) fn battery(&self) -> Option<&[u8]> {
        self.memory()
            .filter(|block| block.class() == MemClass::Durable)
            .map(MemBlock::bytes)
    }

    pub(super) const fn latches(&self) -> Latches {
        self.rom.latches()
    }

    pub(super) fn restore_latches(&mut self, latches: Latches) {
        assert!(self.rom.restore_latches(latches));
    }

    pub(super) fn irq_low(&self, asserted: Irq) -> bool {
        let route = self.config.irq;
        (route.pokey_1 && asserted.pokey_1)
            || (route.pokey_2 && asserted.pokey_2)
            || (route.ym2151 && asserted.ym2151)
    }
}

impl CartridgeInspect for Slot {
    fn configuration(&self) -> BoardConfig {
        self.config
    }

    fn selected_bank(&self) -> Option<u8> {
        self.rom.selected_bank()
    }

    fn rom_offset(&self, master: BusMaster, address: u16) -> Option<usize> {
        self.rom.rom_offset(master, address)
    }

    fn rom_bytes(&self) -> &[u8] {
        self.rom.bytes()
    }

    fn ram_bytes(&self) -> Option<&[u8]> {
        self.memory().map(MemBlock::bytes)
    }
}

impl CartridgeInspect for super::board::Bus {
    fn configuration(&self) -> BoardConfig {
        self.cart.configuration()
    }

    fn selected_bank(&self) -> Option<u8> {
        use top_a2600::cart::{Bank, Cartridge};
        if let Some(cart) = &self.compat_cart {
            if let Bank::Rom(bank) = cart.banks().into_iter().flatten().next()?.bank {
                return Some(bank);
            }
            return None;
        }
        self.cart.selected_bank()
    }

    fn rom_offset(&self, master: BusMaster, address: u16) -> Option<usize> {
        if let Some(cart) = &self.compat_cart {
            let backing = cart.backing(address & 0x1fff, false)?;
            return (backing.space == top_a2600::BACKING_ROM).then_some(backing.offset as usize);
        }
        self.cart.rom_offset(master, address)
    }

    fn ram_bytes(&self) -> Option<&[u8]> {
        self.cart_memory().map(MemBlock::bytes)
    }

    fn rom_bytes(&self) -> &[u8] {
        self.compat_cart
            .as_ref()
            .map_or_else(|| self.cart.rom_bytes(), top_a2600::cart::Mapper::rom)
    }
}

impl super::board::Bus {
    pub(super) fn cart_memory(&self) -> Option<&MemBlock> {
        self.compat_cart
            .as_ref()
            .and_then(|cart| cart.ram.as_ref())
            .or_else(|| self.cart.memory())
    }

    pub(super) fn cart_memory_mut(&mut self) -> Option<&mut MemBlock> {
        self.compat_cart
            .as_mut()
            .and_then(|cart| cart.ram.as_mut())
            .or_else(|| self.cart.memory_mut())
    }
}

pub(super) const fn scheme(config: BoardConfig) -> Option<Scheme> {
    if config.ym2151 && !matches!(config.expansion, top_cart::a7800::Expansion::Xm) {
        return None;
    }
    Some(match config.mapper {
        Mapper::Linear if config.bankset => Scheme::BankSet(BankSet::Linear),
        Mapper::Linear => Scheme::Flat,
        Mapper::SuperGame => {
            let low = match config.window {
                Window::ExRom => LowRom::Extra,
                Window::ExFix => LowRom::Penultimate,
                Window::Ram(Ram {
                    decode: ResolvedDecode::LatchSelected,
                    ..
                }) => LowRom::LatchSelectedRam,
                _ => LowRom::Unclaimed,
            };
            if config.bankset {
                Scheme::BankSet(BankSet::SuperGame(low))
            } else {
                Scheme::SuperGame(low)
            }
        }
        Mapper::Absolute => Scheme::Absolute,
        Mapper::Activision => Scheme::Activision,
        Mapper::Souper => Scheme::Souper,
    })
}

const fn decode(ram: Ram) -> RamDecode {
    match ram.decode {
        ResolvedDecode::Full => RamDecode::Full,
        ResolvedDecode::HighHalf => RamDecode::HighHalf,
        ResolvedDecode::MirrorA8 => RamDecode::MirrorA8,
        ResolvedDecode::MirrorA8Low4K => RamDecode::MirrorA8Low4K,
        ResolvedDecode::MasterSelected => RamDecode::MasterSelected,
        ResolvedDecode::LatchSelected => RamDecode::LatchSelected,
        ResolvedDecode::SouperPaged => RamDecode::SouperPaged,
    }
}

#[cfg(test)]
mod tests;
