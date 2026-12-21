// SPDX-License-Identifier: MPL-2.0
//! Catapult XBAND for SNES — `FredIIH` / FRED5S ASIC and Rockwell RC2324DPL / RC2424DPL data pump.
//!
//! # Used in
//!
//! NTSC-U Super NES and NTSC-J Super Famicom. The USA Cyclone Rev 9
//! (123-0002-16) board survey identifies `FredIIH` and RC2324DPL. The USA
//! 123-0002-17 survey identifies RC2424DPL. The Japanese Tornado
//! (123-0003-04) survey identifies FRED5S and RC2424DPL
//! (single-source, nocash \[1]). Board and firmware are separate profile facts.
//!
//! | Firmware (normalized program ROM) | Bytes | SHA-1 | SHA-256 |
//! |---|---:|---|---|
//! | USA v1.0.1 | 1,048,576 | `3f56b109a05097f09fd8859205ea635453d1cb45` | `6bf730cc8c70d086fd09e34209e079ff817f04b90e4da6742b77d751aa1ff3d9` |
//! | Japan | 2,097,152 | `0ea7c97f82debaef88f27c446a45de784efb145f` | `cb804a832aa25aac23ceaee24b1c21c26948de2ae0c3407809c83aa8fb921017` |
//!
//! Both size and digest pairs are verified inventory metadata \[2]. MAME
//! independently lists both sizes and SHA-1 digests \[11]. Resolve these images
//! before constructing the stack. The Japan dump is twice the size of the USA
//! dump. Resolve its own map instead of truncating it to the USA aperture.
//!
//! # Overview
//!
//! The SNES sees one cartridge assembly with the XBAND between the console and
//! the attached game. The ASIC selects the game bus, its own program ROM or
//! SRAM, and its own I/O or the separate data pump. Its outputs include the
//! device selects and translated local addresses used to fetch replacement
//! bytes. It exchanges serial data with the pump using the pump's bit clock
//! (official design \[3]). The USA board survey reports a nominal 24 MHz
//! oscillator on the modem board (single-source, nocash \[1]). The Rockwell
//! clock is independent of the S-CPU bus clock, and 2400 bit/s is the line
//! rate (official \[3]\[4]). The SNES bus observes individual byte cycles.
//! The ASIC's internal timing and the peripheral clock relationship beyond
//! the published design are unknown (U-3060 and U-3064).
//!
//! # Register / port map
//!
//! SNES addresses below are S-CPU addresses. The first table identifies USA
//! apertures used by the firmware (single-source, nocash \[1]). Aperture
//! limits, mirrors and the initial map of each profile are tracked in U-3060.
//!
//! ```text
//! Address                    Read / write use
//! $D0:0000–$DF:FFFF          USA XBAND program execution window (1 MiB)
//! $E0:0000–$E0:FFFF          XBAND SRAM window (64 KiB, two 32 KiB chips)
//! $FB:C000–$FB:C17F          ASIC internal register area (mostly even)
//! $FB:C180–$FB:C1BE, step 2  Rockwell byte register indices $00–$1F
//! $FB:FE00 / $FB:FE02        Fixed transition / mapping control candidates
//! $FB:FC02, $FF:C000         Other reported XBAND firmware accesses
//! $00:4F02, :F000, :FFE0     Other reported access / read strobes
//! $00:4016 D0                Shared controller STB (write)
//! $00:4017 D1:D0             Controller Port 2 data pair (read / clock)
//! $00:4201 D7                Controller Port 2 IOBIT (write)
//! ```
//!
//! The following correspondence uses the same register index in the shared
//! design. The SNES internal-function assignments are mainly a cross-family
//! reading of the published map (single-source, nocash and the MD spec's
//! prior evidence \[1]\[5]). They do not establish which assignments each
//! SNES revision decodes. Rockwell byte indices and meanings come from the
//! pump data sheet (official \[4]) and their SNES aperture from \[1].
//!
//! ```text
//! MD (68000 low byte)     SNES (S-CPU byte)    Field / role
//! $3BFE01                 $FB:FE00             D3 force transition, D2 exception decode,
//!                                              D0 request game-hidden state
//! $3BFE03                 $FB:FE02             D6 MD exceptions, D5 SNES exceptions,
//!                                              D4 fixed internal, D3 internal register enable,
//!                                              D2 high ROM, D1 bounded ROM, D0 dual RAM
//! $3BC001+8s (+0/2/4)     $FB:C000+8s (+0/2/4) Comparator address bytes, slots 0–10
//! $3BC071/73/75           $FB:C070/72/74       Transition address comparator
//! $3BC0D9/DB              $FB:C0D8/DA          Patch enables, high-byte D6 transition,
//!                                              D7 zero-page overlay in published map
//! $3BC0D1/D3              $FB:C0D0/D2          Replacement-table base
//! $3BC0C1/C3, C9/CB       $FB:C0C0/C2, C8/CA   Bounded SRAM base and limit
//! $3BC0E1/E9              $FB:C0E0/E8          Bounded ROM limit and base
//! $3BC119, $3BC121/29      $FB:C118, C120/28     Serial bridge setup / TX write / RX read
//! $3BC131, $3BC141         $FB:C130, C140       Bridge FIFO and receive/transmit status
//! $3BC169/6B              $FB:C168/6A          LED data and direction
//! $3BC181+2i              $FB:C180+2i          Separate data pump register i
//! $3BC189                 $FB:C188             $04 D6 software reset request (write)
//! $3BC197                 $FB:C196             $0B D7 call-progress filter energy (read)
//! $3BC19F                 $FB:C19E             $0F D7 received line signal/carrier (read)
//! $3BC1BD                 $FB:C1BC             $1E D3 TX buffer empty (read)
//! $3BC1BF                 $FB:C1BE             $1F D0 configuration request/acknowledgment
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Shared device boundary.** Catapult describes one ASIC architecture
//!    for both consoles (official design \[3]). The slot and window controls,
//!    comparator/transition state, overlay selection, byte-wide peripheral
//!    registers and separate pump register interface are the useful shared
//!    abstractions (single-source register correspondence \[1]\[5]). The
//!    parts survey reports different markings for SNES boards. A common
//!    architecture does not establish identical dies, comparator counts,
//!    reset values or timing across revisions. For #945, extract only the
//!    behavior the MD model actually exposes: selector/direct-map state,
//!    XBAND SRAM ownership and the disconnected status bit values/masks
//!    once a board selects the corresponding pump register. Keep MD bus
//!    qualification, save forwarding and image identity in the MD adapter.
//!    The comparator, exception, serial bridge and DMA range machinery in the
//!    MD header describe future behavior and are outside extraction parity
//!    (`TopEmu` contract \[5]). Keep the MD three states (initial, explicit
//!    game-selected and XBAND-selected), D2-controlled 512 KiB ROM/64 KiB
//!    SRAM exchange, reset-only game header at `$000100–$0001FF`, low-lane
//!    selector write at `$3BFE03`, and the selected game's access including
//!    /TIME. Preserve when the two offline status bits drive the MD bus.
//!    The SNES adapter supplies its own address decode, byte strobes, console
//!    cycle timing, vector qualification and child cartridge mapper.
//! 2. **Mapping and exception mode.** D5 (`$20`) is assigned to SNES exception
//!    decoding. D6 (`$40`) is the Genesis assignment and D2 (`$04`) selects
//!    high ROM in the published register map (single-source \[1]\[5]).
//!    D5's assignment is stronger evidence than any guess about which
//!    S-CPU vector read triggers it. In particular there is no evidence for
//!    transplanting the 68000 low exception page, word-addressed comparison,
//!    or the MD model's special handling of an all-zero selector write to
//!    SNES. U-3061 covers vector type, native versus emulation vectors,
//!    access qualifier and transition edge. The S-CPU's normal reset fetch
//!    remains at `$00:FFFC–$00:FFFD` (console contract \[6]). Catapult's
//!    design starts in XBAND mode with the game hidden, and the board survey
//!    reports switch bypass and a possible dependency on the attached
//!    game's CIC (official design \[3], single-source retail report \[1]).
//!    Who drives the SNES reset vector and whether the possible low control
//!    pair `$61:7000/7001` or `$FB:FF80/FF82` mirrors work are U-3060.
//!    A 16-bit S-CPU store is two byte cycles. The register spacing and
//!    observed accesses support the even-byte map, while accesses such as
//!    `$FB:C153` keep an ASIC-wide odd-byte rule open (single-source \[1]).
//! 3. **Game bus and patches.** Apply console decode first, then let XBAND
//!    arbitrate each eligible access. When the game is selected and no
//!    overlay wins, forward the original address, direction, data and
//!    timing to the fitted board. Preserve its ROM mirrors, SRAM and any
//!    coprocessor accesses. A comparator match substitutes bytes from the
//!    XBAND patch table in SRAM for a read from game ROM. The design then
//!    exposes XBAND vectors and a bounded code window on exception entry,
//!    allowing an SRAM routine to handle the hook before a transition access
//!    restores the game map. Patches can intercept local and remote input
//!    paths through such hooks (official design \[3], single-source SNES
//!    reports \[1]\[7]\[15]). This is a guest-bus overlay over immutable game
//!    media. The patent's comparator diagram includes design options and
//!    68000 examples. The SNES comparison width, vector routing, simultaneous
//!    match priority and DMA qualification need separate evidence (U-3061,
//!    U-3062). Service data belongs to the running guest or to user-supplied
//!    inputs (D10 and project clean-room policy \[12]).
//! 4. **Super Mario Kart pass-through.** Super Mario Kart needs the game's
//!    own NEC DSP-1 family hardware and its own 2 KiB battery SRAM. USA
//!    SHVC-1K1B-01 has DSP-1. The MAME catalogue identifies both DSP-1 and
//!    DSP-1B Japanese boards (consensus for the original DSP-1 board
//!    \[1]\[9]\[11]). On the USA DSP-1 `HiROM` example, banks `$00–$1F` and
//!    `$80–$9F` expose data at `$6000–$6FFF` and status at `$7000–$7FFF`
//!    (consensus, nocash and Mesen2's standalone map \[1]\[8]). When the
//!    game owns a cycle, route both reads and writes to that child device
//!    once, with its normal handshakes and separate time/state. The child
//!    should produce the same result as its directly inserted board under
//!    the same stimulus. Use the actual board's maps and verified NEC
//!    program and data ROM roles (D6 \[12]). The Japanese DSP-1 and DSP-1B
//!    boards can share the main ROM digest, so determine the revision from
//!    the resolved board and DSP firmware evidence \[17]. Missing firmware
//!    yields a typed diagnostic. Retail overlay and signal interactions
//!    during a DSP access remain U-3063.
//! 5. **Disconnected modem.** The two settled levels from MD HACK-0022
//!    translate by Rockwell register index: drive D3 high at `$FB:C1BC`
//!    (value/mask `$08/$08`, TX empty) and D7 low at `$FB:C196`
//!    (value/mask `$00/$80`, no call-progress energy) when the selected
//!    SNES pump drives those bits. The meanings are official \[4]. The
//!    SNES addresses and BIOS polling before dialing are single-source,
//!    nocash \[1]. These are the disconnected, settled values, with
//!    unspecified bits left to the applicable bus or modeled device.
//!    Keep `$FB:C1BE` D0 configuration completion and `$FB:C1B2` pump
//!    X-RAM high byte distinct. The development wiki calls for a full
//!    `$08` at `$FB:C1BC`, `$46` at `$FB:C1B2`, and `$80` at
//!    `$FB:C196` for its dial-up case (single-source, wiki \[13]).
//!    The latter is the tone-present case. The X-RAM observation and
//!    configuration waits require separate validation beyond the two MD
//!    bits. Trace the BIOS beginning at the software reset request
//!    (`$FB:C188.6` when used). Use the translation as the candidate SNES
//!    offline profile.
//!    U-3064 tracks whether the two masks alone boot either unmodified
//!    firmware, the required reset responses, and the bus drive/timing.
//! 6. **Keyboard wiring and serial read.** Use Controller Port 2 (official
//!    installation manual \[14], console naming \[6]). A normal pad can
//!    occupy Port 1. The manual excludes the Super Multitap/Super Link even
//!    in Port 1. During the keyboard scan, the USA BIOS lowers Port 2
//!    IOBIT via `$4201.7`, then reads the two data lines in `$4017.1:0`
//!    with spaced reads. Invert both sampled bits. The first pair supplies
//!    bits 1:0 of the result, followed by successive higher pairs. Four
//!    pairs give the ID `$78`, two give a four-bit count of queued scancode
//!    bytes, and four per byte retrieve that many bytes. Zero count carries
//!    no payload. The read cycles supply the serial clocks. The observed
//!    BIOS sequence also raises IOBIT after the first pair of an ID probe,
//!    uses IOBIT level in Caps LED control, and restores it high after the
//!    read. An ID-only probe leaves the queue available to a later scan
//!    (single-source, nocash \[1]). Whether a preceding `$4016.0` STB or
//!    normal sixteen-clock poll is required, the exact edge and delay
//!    tolerances, and FIFO behavior when interrupted are U-3065.
//! 7. **Scancodes.** The documented byte stream is PS/2 set-2-like: a make
//!    sends a code, a break prefixes it with `$F0`, and extended keys
//!    prepend `$E0` before the make or break sequence. Example input for
//!    fixtures: A make `$1C`, A break `$F0,$1C`, Up make `$E0,$75`.
//!    The prefix bytes consume places in the reported count. The accessory
//!    also has controller and UI keys (official function descriptions
//!    \[14], single-source wire codes \[1]). The physical matrix, unknown
//!    keys, alternate codes and behavior with the Japanese BIOS are U-3066.
//! 8. **Game identification and lookup.** Guest firmware selects the game
//!    header through the slot before choosing a patch. Published SNES
//!    fingerprints pair the stored little-endian 16-bit header checksum
//!    with a CRC-16/CCITT of the 44 header bytes at CPU offsets
//!    `$FFB0–$FFDB` in the mapped header bank. For ordinary headerless
//!    image layouts these are file offsets `$7FB0–$7FDB` (`LoROM`) or
//!    `$FFB0–$FFDB` (`HiROM`), with the stored checksum at `$7FDE–$7FDF`
//!    or `$FFDE–$FFDF`. The two fields distinguish revisions even when
//!    names or stored checksums repeat. There is no full-ROM recomputation
//!    in the reported fingerprint. The reported USA patch lookup at
//!    `$D6:55FB` tries a match on both fields in the saved database, then
//!    checks `$E0:0200` for a matching fallback. A miss does not select a
//!    patch (single-source, nocash/skaman \[7]). Treat the guest's ID
//!    independently of a host normalized ROM digest and from MD's product
//!    code/header sum. The exact CRC variant parameters, header-selection
//!    probes and JP lookup sequence are U-3067 (\[1]\[7]).
//! 9. **Reported title support.** USA reports include Doom, Killer Instinct,
//!    Kirby's Avalanche, Madden NFL '95 and '96, Mortal Kombat II and 3,
//!    NBA Jam Tournament Edition, Super Mario Kart, Super Street Fighter II
//!    and Weaponlord. Ken Griffey Jr. Presents Major League Baseball and
//!    NHL '95 and '96 appear in historical lists, with uneven surviving
//!    evidence. Doom's appearance in lists and ID evidence leaves public
//!    patch availability open. Super Mario World was associated with
//!    chat and The Legend of Zelda: A Link to the Past with a built-in
//!    maze, which are distinct from multiplayer patch support
//!    (single-source reports and reconstructed IDs \[1]\[7]\[15]).
//!    Japan reports name Othello World, Panel de Pon, Puyo Puyo 2 Remix,
//!    Super Famista 5 and Super Fire Pro Wrestling X Premium. The surviving
//!    ID research also recognizes Japanese releases of Super Mario Kart,
//!    Super Street Fighter II and the original Super Puyo Puyo, and names
//!    Super Fire Pro Wrestling X without establishing the Premium edition
//!    from the same ID. The revival service separately reports a Japanese
//!    Super Street Fighter II patch as playable. These are historical or
//!    revival-service observations with distinct provenance (single-source
//!    per claim \[7]\[15]\[16]). There is no PAL roster established here.
//!    U-3068 tracks coverage by revision, region, service date and patch
//!    availability. No title list here should become a host allowlist.
//! 10. **Persistent storage.** The SNES retail board survey shows two
//!     32 KiB SRAM devices and a battery, and surviving SRAM contents include
//!     account, mail, newsletter and patch/database state (single-source
//!     \[1]\[7]). The patent specifies battery-backed SRAM and allows flash
//!     as a design option (official \[3]). Flash programming and which
//!     SRAM devices are battery-retained on each retail board are U-3069.
//!     The `TopEmu` contract is one XBAND save namespace keyed by resolved
//!     XBAND firmware digest and board/save profile and a separate child
//!     save under the game's ordinary resolved battery-save key (D8 \[12]).
//!     Swapping games leaves the same XBAND store available. Removing XBAND
//!     leaves the fitted game's ordinary save available to the direct game.
//!     No child save exists for a game lacking retained storage. Persist
//!     only the store whose write completed. File savestates bind both
//!     media/board identities, required DSP firmware, and the offline policy
//!     and restore transient banking, patch and input state at guest time
//!     (`TopEmu` contract \[5]\[12]).
//! 11. **Reference coverage.** Static review of pinned Mesen2, ares and
//!     bsnes v115 found ordinary cartridge, DSP and controller facilities
//!     but no SNES XBAND stack or keyboard device in their loaders and
//!     controller selection. MAME mame0289 catalogs the USA BIOS as
//!     `HiROM` with 64 KiB NVRAM, catalogs the Japan BIOS as `HiROM`, and
//!     supplies standalone DSP cartridge support. Neither catalogue entry
//!     models the stacked hardware. Thus there
//!     is no emulator consensus about the XBAND decode or keyboard protocol
//!     among these four revisions (static evidence \[8]–\[11]). For future
//!     comparison runs record the NTSC firmware region, game board and DSP
//!     digests, initial contents of both SRAMs, and Controller Port 1/2
//!     devices. Use zeroed volatile power-on RAM where configurable and
//!     disable cheats, run-ahead and overclocking. No runtime emulator
//!     settings or captures were used in this research.
//!
//! **Provenance.** Stage 1 author: `gpt-6.2-sol`. The local corpus,
//! project metadata and local reference directory were checked for Catapult
//! material. No Catapult or Nintendo vendor source, keyboard firmware,
//! service patch, SRAM dump or ROM image was opened in this session. The MD
//! spec and nocash's Genesis-derived cross-reference are secondary evidence
//! for prior vendor-source findings. The Stage 1 author is excluded from
//! implementing #945, #947 and #949.
//!
//! # Known unknowns
//!
//! - [U-3060] — SNES/Japan cartridge decode, reset vectors, mirrors and switch.
//! - [U-3061] — Mapping D5 and SNES exception-vector qualification.
//! - [U-3062] — Patch comparator priority, byte matching and range translation.
//! - [U-3063] — DSP-1 pass-through signal and overlay interactions.
//! - [U-3064] — Disconnected modem reset, configuration and bus drive.
//! - [U-3065] — Keyboard handshake edges, pacing and FIFO consumption.
//! - [U-3066] — Physical key matrix, alternate codes and Japan behavior.
//! - [U-3067] — Header probe precedence, exact CRC parameters and JP lookup.
//! - [U-3068] — Regional and revision support and surviving service patches.
//! - [U-3069] — SRAM retention and evidence for flash variants.
//!
//! # References
//!
//! \[1] Martin Korth (nocash), [Fullsnes cartridge survey and memory map](https://problemkaputt.de/fullsnes.htm#snescartxbandmisc),
//! [cross-family ASIC decode](https://problemkaputt.de/fullsnes.htm#snescartxbandiomap),
//! [mapping/patch registers](https://problemkaputt.de/fullsnes.htm#snescartxbandiomemorypatchmapping),
//! [Rockwell ports](https://problemkaputt.de/fullsnes.htm#snescartxbandiorockwellmodemports)
//! and [dialing notes](https://problemkaputt.de/fullsnes.htm#snescartxbandrockwellnotes),
//! [keyboard](https://problemkaputt.de/fullsnes.htm#snescontrollersxbandkeyboard)
//! and [DSP board mapping](https://problemkaputt.de/fullsnes.htm#snescartdspnst010st011necupd77c25registersflagsoverview).
//!
//! \[2] Tower of Power, [SNES firmware inventory][inventory],
//! `corpus/firmware/snes-inventory.toml:207–225`.
//!
//! \[3] Catapult, [patent US5624316A](https://patents.google.com/patent/US5624316A/en),
//! Figs. 2–5, 12–15, 17–21 and “Logic Implementation” (official design,
//! Genesis examples where families differ).
//!
//! \[4] Rockwell, [compatible single-device data pump interface](https://fresh-eggs.github.io/assets/RC2324DPL.pdf#page=26),
//! Tables 2-3, 3-1 and 3-2 (official for the register meanings).
//!
//! \[5] Tower of Power, [MD XBAND][md], `crates/top-cart/src/xband.rs:47–196,290–308,675–800`,
//! `crates/top-cart/src/mapper.rs:916–928` and [HACK-0022][hack].
//!
//! \[6] Tower of Power, [SNES system][sys], `crates/top-core/src/snes/sys.rs:524–531`
//! and [SNES CPU][cpu], `crates/top-w65c816/src/lib.rs:132–149,606–620`.
//!
//! \[7] Martin Korth and skaman, [NESdev, “X-Band Game Titles – Need Help on Checksums”](https://forums.nesdev.org/viewtopic.php?t=11458),
//! July 2014, header checksum experiment and USA patch-lookup analysis.
//!
//! \[8] `SourMesen`, [Mesen2 at `20ba206cef5ba207c21203176d02cb9f43dda9fb`](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb),
//! `Core/SNES/BaseCartridge.cpp:40–100,500–589`,
//! `Core/SNES/SnesControlManager.cpp:39–84`,
//! `Core/SNES/Coprocessors/DSP/NecDsp.cpp:39–55,95–116`.
//!
//! \[9] ares team, [ares at `99a40a48677075c4b6b120ef69c656fe48fbed98`](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//! `ares/sfc/cartridge/cartridge.cpp:17–44`, `ares/sfc/controller/port.cpp:7–43`,
//! `mia/medium/super-famicom.cpp:36–55,556–591`,
//! `mia/Database/Super Famicom.bml:14312–14376`.
//!
//! \[10] byuu / Near, [bsnes v115 at `8e80d2f8a43e34a82931e25143b279e5fbcfaedc`](https://github.com/bsnes-emu/bsnes/tree/8e80d2f8a43e34a82931e25143b279e5fbcfaedc),
//! `bsnes/sfc/cartridge/cartridge.cpp:51–90`, `bsnes/sfc/cartridge/load.cpp:16–59,500–520`,
//! `bsnes/sfc/controller/controller.cpp:19–48`.
//!
//! \[11] `MAMEdev`, [MAME mame0289 at `f34f02505e32c1993c6a782b6814232cbfc74e36`](https://github.com/mamedev/mame/tree/f34f02505e32c1993c6a782b6814232cbfc74e36),
//! `hash/snes.xml:28035–28125,67841–67867`,
//! `src/devices/bus/snes/snes_slot.cpp:303–346,1040–1069`,
//! `src/devices/bus/snes_ctrl/ctrl.cpp` and controller device directory.
//!
//! \[12] Tower of Power, [M-SNES epic #651](https://github.com/Tower-of-Power/topemu/issues/651),
//! decisions D2, D6, D8 and D10, and [clean-room policy][clean-room].
//!
//! \[13] Super Famicom Development Wiki, [XBAND Registers](https://wiki.superfamicom.org/xband-registers).
//!
//! \[14] Catapult/Nintendo, [XBAND Keyboard for Super NES instruction booklet](https://ia903404.us.archive.org/22/items/x-band-keyboard/X-Band%20Keyboard_text.pdf#page=2),
//! installation and basic operation (official).
//!
//! \[15] Evan G., [SNES Central, “X-Band”](https://snescentral.com/article.php?id=0067),
//! U.S. service and game list. [XBAND service history](https://en.wikipedia.org/wiki/XBAND#Supported_games),
//! reported Japanese support.
//!
//! \[16] Retrocomputing.Network, [XBAND server](https://xband.retrocomputing.network/),
//! gameplay support list (modern service).
//!
//! \[17] Tower of Power, [SNES NEC DSP and SETA specification][dsp],
//! `crates/top-core/src/snes/chips/nec_dsp.rs:106–129,358–366`.
//!
//! [U-3060]: ../../../../docs/unknowns/U-3060-snes-xband-decode-reset.md
//! [U-3061]: ../../../../docs/unknowns/U-3061-snes-xband-exceptions.md
//! [U-3062]: ../../../../docs/unknowns/U-3062-snes-xband-patch-decode.md
//! [U-3063]: ../../../../docs/unknowns/U-3063-snes-xband-dsp-pass-through.md
//! [U-3064]: ../../../../docs/unknowns/U-3064-snes-xband-modem-idle.md
//! [U-3065]: ../../../../docs/unknowns/U-3065-snes-xband-keyboard-timing.md
//! [U-3066]: ../../../../docs/unknowns/U-3066-snes-xband-keyboard-variants.md
//! [U-3067]: ../../../../docs/unknowns/U-3067-snes-xband-game-id.md
//! [U-3068]: ../../../../docs/unknowns/U-3068-snes-xband-service-roster.md
//! [U-3069]: ../../../../docs/unknowns/U-3069-snes-xband-storage.md
//! [inventory]: ../../../../corpus/firmware/snes-inventory.toml
//! [md]: ../../../top-cart/src/xband.rs
//! [hack]: ../../../../docs/hacks/HACK-0022-xband-offline-modem.md
//! [sys]: sys.rs
//! [cpu]: ../../../top-w65c816/src/lib.rs
//! [dsp]: chips/nec_dsp.rs
//! [clean-room]: ../../../../docs/process/CLEAN-ROOM.md
//!
//! ## Fixtures for implementation
//!
//! - **ASIC extraction parity (#945).** Replay a project-authored MD bus
//!   trace from reset through the low-lane selector, D2 exchange, game
//!   selection and return to the OS. Compare old/new ordered values,
//!   driven masks, memory effects and state round trips. Check the reset
//!   header, opposite lane, both offline reads, writes to each save and
//!   the game's /TIME access. Expect exact parity.
//! - **Pass-through and interception (#947).** Boot two synthetic SNES
//!   images with distinct reset vectors, header and payload signatures.
//!   Check XBAND entry and game selection. Program an evidenced comparator
//!   and patch window with project-authored bytes. Verify unmatched reads
//!   reach the game, matching reads return XBAND SRAM, vector/handler
//!   activity follows the qualified exception path and the transition
//!   restores game reads. Confirm the game image digest is unchanged and
//!   each completed cycle drives a single selected response.
//! - **Coprocessor pass-through (#947).** Use a synthetic `HiROM` child using
//!   the Super Mario Kart DSP board decode. Drive DSP data/status at the
//!   expected bank mirrors with an independently authored diagnostic
//!   program and verified external DSP firmware. Compare ordered status
//!   and results against the same board inserted directly. Confirm console
//!   MMIO and child SRAM retain their own responses. Missing or incorrect
//!   DSP firmware should fail during resolution.
//! - **Offline modem boot (#947).** Exercise the two registers with
//!   opposite initial bus residue, writes and neighboring addresses.
//!   Expect only the intended status bits to change in the selected pump
//!   aperture. With user-provided hash-matched firmware, cold-boot USA
//!   and Japan separately and require progress to the offline UI and a
//!   dial attempt to end in the guest's no-line UI without external input
//!   from the modem. Capture preceding pump register accesses and fail
//!   if enabling only the two masks stalls the guest. The full boot
//!   expectations are verification targets for U-3064.
//! - **Keyboard read (#947).** Exercise ID-only, empty and multi-byte scans
//!   with a synthetic Port 2 reader. Expect ID `$78`, retained bytes after
//!   ID-only, then counted A make/break and extended Up in order, and zero
//!   count after drain. Observe Port 1 still reading its pad. Restore state
//!   in the middle of a packet and require the same remaining data pairs.
//! - **Independent SRAM (#947/#949).** Give XBAND and two interchangeable
//!   child boards distinct synthetic battery signatures. Reopen, swap child
//!   boards, and reopen each child directly. Expect each signature to
//!   persist under its own key and changing one store to leave the others
//!   intact. Reject a File savestate restore with the wrong firmware,
//!   game, board, DSP firmware or offline policy before mutating state.

use alloc::{boxed::Box, vec};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_cart::{
    snes::{
        VerifiedXbandFirmware, XBAND_SRAM_BYTES, XbandFirmwareError, XbandFirmwareInput,
        XbandFirmwareProfile, XbandFirmwareSpec, verify_stock_xband_firmware_with_hasher,
        verify_xband_firmware_with_hasher,
    },
    xband_asic::{
        DirectTarget, DirectWindow, MAP_HIGH_ROM, PUMP_REGISTER_COUNT, SlotSelect, Sram,
        State as AsicState,
    },
};
use top_state::{MemId, pod_struct};

use super::cart::mirror;

/// Pre-allocated durable 64 KiB XBAND SRAM block ID (`MemId` key `27`).
pub const XBAND_SRAM_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 27,
};

/// `$FB:FE00` D3: force immediate transition between XBAND and game slots.
pub const TRANSITION_FORCE: u8 = 0x08;
/// `$FB:FE00` D2: exception decode latch.
pub const TRANSITION_EXCEPTION_DECODE: u8 = 0x04;
/// `$FB:FE00` D0: request game-hidden state (`1` = XBAND owns bus, `0` = game).
pub const TRANSITION_HIDE_GAME: u8 = 0x01;

/// `$FB:FE02` D0: dual RAM mode.
pub const MAP_DUAL_RAM: u8 = 0x01;
/// `$FB:FE02` D1: bounded ROM window enable.
pub const MAP_BOUNDED_ROM: u8 = 0x02;
/// `$FB:FE02` D3: ASIC internal register and Rockwell pump decode enable.
pub const MAP_INTERNAL_REGS: u8 = 0x08;
/// `$FB:FE02` D4: fixed internal control window (`$FB:FE00/$FE02`) enable.
pub const MAP_FIXED_INTERNAL: u8 = 0x10;
/// `$FB:FE02` D5: SNES exception vector qualification enable (note 2).
pub const MAP_SNES_EXCEPTIONS: u8 = 0x20;
/// `$FB:FE02` D6: Mega Drive exception decode bit (preserved in register).
pub const MAP_MD_EXCEPTIONS: u8 = 0x40;

/// `$FB:C0DA` D6 (bit 14 of `patch_enable`): transition address comparator enable.
pub const PATCH_ENABLE_TRANSITION: u16 = 0x4000;
/// `$FB:C0DA` D7 (bit 15 of `patch_enable`): zero-page overlay flag.
pub const PATCH_ENABLE_ZERO_PAGE: u16 = 0x8000;

/// Number of general patch comparator slots (`$FB:C000 + 8*s`, slots `0..=10`).
pub const PATCH_SLOT_COUNT: usize = 11;

/// Serial identification byte returned by the SNES XBAND keyboard (note 6).
pub const KEYBOARD_ID: u8 = 0x78;
/// Maximum scancode bytes buffered in the Port 2 keyboard FIFO.
pub const KEYBOARD_QUEUE_CAP: usize = 32;
/// Maximum scancode bytes reported in one 4-bit-counted serial packet (`0..=15`).
pub const KEYBOARD_MAX_PACKET: usize = 15;

const DEFAULT_MAP_CTRL: u8 = MAP_FIXED_INTERNAL | MAP_INTERNAL_REGS;
const DEFAULT_TRANSITION_CTRL: u8 = TRANSITION_HIDE_GAME;

const KB_PHASE_IDLE: u8 = 0;
const KB_PHASE_ID: u8 = 1;
const KB_PHASE_COUNT: u8 = 2;
const KB_PHASE_PAYLOAD: u8 = 3;

/// Resolved immutable identity of an attached SNES XBAND cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct XbandBootIdentity {
    pub role_id: &'static str,
    pub profile: XbandFirmwareProfile,
    pub stock: bool,
    pub rom_sha256: [u8; 32],
    pub rom_len: usize,
    pub offline_modem: bool,
}

/// Deterministic Controller Port 2 XBAND serial keyboard state (notes 6–7).
///
/// Protocol summary:
/// - Lowering `$4201.7` (Port 2 IOBIT) starts a transaction.
/// - Each `$4017` read returns two inverted bits on `D1:D0` (`(!pair) & 0x03`)
///   and clocks the next pair, LSB-pair first (`bits 1:0`, `3:2`, `5:4`, `7:6`).
/// - Four pairs yield ID `$78`. Raising IOBIT during the ID phase marks an
///   ID-only probe that finishes `$78` and leaves queued scancodes intact.
/// - Otherwise two pairs yield the 4-bit count (`0..=15`) of staged scancode
///   bytes, followed by four pairs per byte (zero count carries no payload).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent port-2 keyboard latches.
pub struct XbandKeyboard {
    pub attached: bool,
    iobit_high: bool,
    id_only: bool,
    caps_led: bool,
    phase: u8,
    pair_idx: u8,
    byte_idx: u8,
    staged_len: u8,
    staged: [u8; KEYBOARD_MAX_PACKET],
    queue_head: u8,
    queue_len: u8,
    queue: [u8; KEYBOARD_QUEUE_CAP],
}

pod_struct!(XbandKeyboard {
    1 => attached: bool,
    2 => iobit_high: bool,
    3 => id_only: bool,
    4 => caps_led: bool,
    5 => phase: u8,
    6 => pair_idx: u8,
    7 => byte_idx: u8,
    8 => staged_len: u8,
    9 => staged: [u8; KEYBOARD_MAX_PACKET],
    10 => queue_head: u8,
    11 => queue_len: u8,
    12 => queue: [u8; KEYBOARD_QUEUE_CAP],
});

impl Default for XbandKeyboard {
    fn default() -> Self {
        Self {
            attached: false,
            iobit_high: true,
            id_only: false,
            caps_led: false,
            phase: KB_PHASE_IDLE,
            pair_idx: 0,
            byte_idx: 0,
            staged_len: 0,
            staged: [0; KEYBOARD_MAX_PACKET],
            queue_head: 0,
            queue_len: 0,
            queue: [0; KEYBOARD_QUEUE_CAP],
        }
    }
}

impl XbandKeyboard {
    /// Validate POD invariants before accepting a restored savestate.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.phase <= KB_PHASE_PAYLOAD
            && self.pair_idx < 4
            && usize::from(self.staged_len) <= KEYBOARD_MAX_PACKET
            && self.byte_idx <= self.staged_len
            && usize::from(self.queue_head) < KEYBOARD_QUEUE_CAP
            && usize::from(self.queue_len) <= KEYBOARD_QUEUE_CAP
            && (self.phase != KB_PHASE_COUNT || self.pair_idx < 2)
            && (self.phase != KB_PHASE_PAYLOAD || self.byte_idx < self.staged_len)
    }

    /// Reset transient serial transfer state across a console warm reset while
    /// keeping attachment and live +5V IOBIT state.
    pub fn warm_reset(&mut self) {
        self.id_only = false;
        self.phase = KB_PHASE_IDLE;
        self.pair_idx = 0;
        self.byte_idx = 0;
        self.staged_len = 0;
        self.staged = [0; KEYBOARD_MAX_PACKET];
    }

    /// Number of scancode bytes currently waiting in the FIFO queue.
    #[must_use]
    pub fn queued(&self) -> usize {
        usize::from(self.queue_len)
    }

    /// Queue one raw PS/2 set-2-like scancode byte. Returns `false` if full.
    #[must_use]
    pub fn push_scancode(&mut self, byte: u8) -> bool {
        if usize::from(self.queue_len) >= KEYBOARD_QUEUE_CAP {
            return false;
        }
        let tail =
            (usize::from(self.queue_head) + usize::from(self.queue_len)) % KEYBOARD_QUEUE_CAP;
        if let Some(slot) = self.queue.get_mut(tail) {
            *slot = byte;
        }
        self.queue_len += 1;
        true
    }

    /// Atomically queue a complete scancode sequence (returns `false` without
    /// mutating the FIFO if insufficient space remains).
    #[must_use]
    pub fn push_sequence(&mut self, bytes: &[u8]) -> bool {
        if usize::from(self.queue_len) + bytes.len() > KEYBOARD_QUEUE_CAP {
            return false;
        }
        for &byte in bytes {
            let _ = self.push_scancode(byte);
        }
        true
    }

    /// Queue a make transition (`[code]` or `[0xE0, code]` for extended keys).
    #[must_use]
    pub fn push_make(&mut self, code: u8, extended: bool) -> bool {
        if extended {
            self.push_sequence(&[0xe0, code])
        } else {
            self.push_sequence(&[code])
        }
    }

    /// Queue a break transition (`[0xF0, code]` or `[0xE0, 0xF0, code]`).
    #[must_use]
    pub fn push_break(&mut self, code: u8, extended: bool) -> bool {
        if extended {
            self.push_sequence(&[0xe0, 0xf0, code])
        } else {
            self.push_sequence(&[0xf0, code])
        }
    }

    /// Observe a write to `$4201.7` (Port 2 IOBIT).
    pub(in crate::snes) fn write_iobit(&mut self, high: bool) {
        let prev = self.iobit_high;
        self.iobit_high = high;
        if !self.attached {
            return;
        }
        if prev && !high {
            self.phase = KB_PHASE_ID;
            self.pair_idx = 0;
            self.byte_idx = 0;
            self.staged_len = 0;
            self.id_only = false;
        } else if !prev && high {
            match self.phase {
                KB_PHASE_ID if self.pair_idx > 0 => {
                    self.id_only = true;
                }
                KB_PHASE_ID | KB_PHASE_COUNT | KB_PHASE_PAYLOAD => {
                    self.phase = KB_PHASE_IDLE;
                    self.pair_idx = 0;
                    self.byte_idx = 0;
                    self.staged_len = 0;
                    self.id_only = false;
                }
                _ => {}
            }
        }
    }

    /// Side-effect-free `$4017.1:0` sample for the current serial clock phase.
    #[must_use]
    pub(in crate::snes) fn peek_bits(&self) -> u8 {
        if !self.attached {
            return 0;
        }
        let shift = self.pair_idx.saturating_mul(2);
        let logical_pair = match self.phase {
            KB_PHASE_ID => (KEYBOARD_ID >> shift) & 0x03,
            KB_PHASE_COUNT => (self.staged_len >> shift) & 0x03,
            KB_PHASE_PAYLOAD => {
                let byte = self
                    .staged
                    .get(usize::from(self.byte_idx))
                    .copied()
                    .unwrap_or(0);
                (byte >> shift) & 0x03
            }
            _ => return 0,
        };
        (!logical_pair) & 0x03
    }

    /// Advance the serial shift state after a guest `$4017` read clock.
    pub(in crate::snes) fn clock_bits(&mut self) {
        if !self.attached {
            return;
        }
        match self.phase {
            KB_PHASE_ID => {
                if self.pair_idx < 3 {
                    self.pair_idx += 1;
                } else if self.id_only || self.iobit_high {
                    self.phase = KB_PHASE_IDLE;
                    self.pair_idx = 0;
                    self.id_only = false;
                } else {
                    self.stage_packet();
                    self.phase = KB_PHASE_COUNT;
                    self.pair_idx = 0;
                }
            }
            KB_PHASE_COUNT => {
                if self.pair_idx == 0 {
                    self.pair_idx = 1;
                } else if self.staged_len == 0 {
                    self.phase = KB_PHASE_IDLE;
                    self.pair_idx = 0;
                } else {
                    self.consume_staged();
                    self.phase = KB_PHASE_PAYLOAD;
                    self.byte_idx = 0;
                    self.pair_idx = 0;
                }
            }
            KB_PHASE_PAYLOAD => {
                if self.pair_idx < 3 {
                    self.pair_idx += 1;
                } else if self.byte_idx + 1 < self.staged_len {
                    self.byte_idx += 1;
                    self.pair_idx = 0;
                } else {
                    self.phase = KB_PHASE_IDLE;
                    self.pair_idx = 0;
                    self.byte_idx = 0;
                    self.staged_len = 0;
                }
            }
            _ => {}
        }
    }

    fn stage_packet(&mut self) {
        let count = usize::from(self.queue_len).min(KEYBOARD_MAX_PACKET);
        self.staged = [0; KEYBOARD_MAX_PACKET];
        let head = usize::from(self.queue_head);
        for idx in 0..count {
            let src = (head + idx) % KEYBOARD_QUEUE_CAP;
            if let (Some(dst), Some(&byte)) = (self.staged.get_mut(idx), self.queue.get(src)) {
                *dst = byte;
            }
        }
        self.staged_len = u8::try_from(count).unwrap_or(15);
    }

    fn consume_staged(&mut self) {
        let count = usize::from(self.staged_len).min(usize::from(self.queue_len));
        let new_head = (usize::from(self.queue_head) + count) % KEYBOARD_QUEUE_CAP;
        self.queue_head = u8::try_from(new_head).unwrap_or(0);
        self.queue_len = self
            .queue_len
            .saturating_sub(u8::try_from(count).unwrap_or(0));
    }
}

/// Complete POD scalar state for an attached SNES XBAND cartridge (including
/// shared `top_cart::xband_asic::State`, patch/transition comparators,
/// exception overlay latch, offline modem diagnostic flag, and Port 2 keyboard).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct XbandScalars {
    pub asic: AsicState,
    pub transition_ctrl: u8,
    pub map_ctrl: u8,
    pub in_exception: bool,
    pub patch_addr: [u32; PATCH_SLOT_COUNT],
    pub transition_addr: u32,
    pub patch_enable: u16,
    pub replace_base: u16,
    pub sram_base: u16,
    pub sram_limit: u16,
    pub rom_limit: u8,
    pub rom_base: u8,
    pub led_data: u8,
    pub led_dir: u8,
    pub pump_soft_reset: bool,
    pub offline_modem_fired: bool,
    pub keyboard: XbandKeyboard,
}

pod_struct!(XbandScalars {
    1 => asic: AsicState,
    2 => transition_ctrl: u8,
    3 => map_ctrl: u8,
    4 => in_exception: bool,
    5 => patch_addr: [u32; PATCH_SLOT_COUNT],
    6 => transition_addr: u32,
    7 => patch_enable: u16,
    8 => replace_base: u16,
    9 => sram_base: u16,
    10 => sram_limit: u16,
    11 => rom_limit: u8,
    12 => rom_base: u8,
    13 => led_data: u8,
    14 => led_dir: u8,
    15 => pump_soft_reset: bool,
    16 => offline_modem_fired: bool,
    17 => keyboard: XbandKeyboard,
});

impl Default for XbandScalars {
    fn default() -> Self {
        Self::cold()
    }
}

impl XbandScalars {
    /// Power-on SNES XBAND state: XBAND owns the bus (`SlotSelect::Initial`),
    /// D2 clear (`$D0/$C0..=$DF` ROM, `$E0` SRAM), fixed and internal windows
    /// enabled, comparators disabled.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            asic: AsicState::reset(),
            transition_ctrl: DEFAULT_TRANSITION_CTRL,
            map_ctrl: DEFAULT_MAP_CTRL,
            in_exception: false,
            patch_addr: [0; PATCH_SLOT_COUNT],
            transition_addr: 0,
            patch_enable: 0,
            replace_base: 0,
            sram_base: 0,
            sram_limit: 0,
            rom_limit: 0,
            rom_base: 0,
            led_data: 0,
            led_dir: 0,
            pump_soft_reset: false,
            offline_modem_fired: false,
            keyboard: XbandKeyboard {
                attached: false,
                iobit_high: true,
                id_only: false,
                caps_led: false,
                phase: KB_PHASE_IDLE,
                pair_idx: 0,
                byte_idx: 0,
                staged_len: 0,
                staged: [0; KEYBOARD_MAX_PACKET],
                queue_head: 0,
                queue_len: 0,
                queue: [0; KEYBOARD_QUEUE_CAP],
            },
        }
    }

    /// Warm console reset returns the ASIC to its initial XBAND map while
    /// preserving keyboard attachment and queued host input.
    pub fn warm_reset(&mut self) {
        self.asic = AsicState::reset();
        self.transition_ctrl = DEFAULT_TRANSITION_CTRL;
        self.map_ctrl = DEFAULT_MAP_CTRL;
        self.in_exception = false;
        self.patch_enable = 0;
        self.pump_soft_reset = false;
        self.keyboard.warm_reset();
    }

    /// Validate savestate invariants before accepting a restored scalar image.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.asic.valid()
            && self.asic.high_rom() == (self.map_ctrl & MAP_HIGH_ROM != 0)
            && self.patch_addr.iter().all(|&addr| addr <= 0xff_ffff)
            && self.transition_addr <= 0xff_ffff
            && self.keyboard.valid()
    }
}

/// Outcome of letting XBAND arbitrate an S-CPU cartridge-bus read cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::snes) enum XbandBusRead {
    /// XBAND drove the bus (ROM, SRAM, ASIC register, offline modem, or open bus).
    Driven(u8),
    /// XBAND relinquished the cycle to the fitted game cartridge.
    PassThrough,
}

/// Snapshot of XBAND mapping state for side-effect-free debugger address maps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::snes) struct XbandAddressMap {
    pub(in crate::snes) asic: AsicState,
    pub(in crate::snes) map_ctrl: u8,
    pub(in crate::snes) in_exception: bool,
    pub(in crate::snes) profile: XbandFirmwareProfile,
    pub(in crate::snes) patch_enable: u16,
    pub(in crate::snes) patch_addr: [u32; PATCH_SLOT_COUNT],
    pub(in crate::snes) sram_base: u16,
    pub(in crate::snes) sram_limit: u16,
}

impl XbandAddressMap {
    /// Whether XBAND claims this non-console 24-bit address instead of passing
    /// it through to the fitted game cartridge.
    #[must_use]
    pub(in crate::snes) fn claims(self, address: u32) -> bool {
        let addr = address & 0xff_ffff;
        if self.asic.xband_owns_bus() {
            return true;
        }
        let [lo, hi, bank, _] = addr.to_le_bytes();
        let offset = u16::from_le_bytes([lo, hi]);
        if self.in_exception {
            if bank == 0xfb && matches!(offset, 0xc000..=0xc1be | 0xfe00 | 0xfe02) {
                return true;
            }
            if bank == 0x00 && offset >= 0xffe0 {
                return true;
            }
            if bank == 0xe0 || in_bounded_sram(bank, offset, self.sram_base, self.sram_limit) {
                return true;
            }
            return false;
        }
        if (self.map_ctrl & MAP_FIXED_INTERNAL != 0)
            && bank == 0xfb
            && matches!(offset, 0xfe00 | 0xfe02)
        {
            return true;
        }
        if (self.map_ctrl & MAP_SNES_EXCEPTIONS != 0) && bank == 0x00 && offset >= 0xffe0 {
            return true;
        }
        for slot in 0..PATCH_SLOT_COUNT {
            if (self.patch_enable & (1u16 << slot)) != 0
                && self.patch_addr.get(slot).copied() == Some(addr)
            {
                return true;
            }
        }
        false
    }
}

/// Live SNES XBAND pass-through cartridge owning immutable XBAND program ROM
/// and 64 KiB durable XBAND SRAM (`MemId` key `27`).
pub(in crate::snes) struct XbandCartridge {
    pub(in crate::snes) rom: Box<[u8]>,
    pub(in crate::snes) sram: Sram,
    pub(in crate::snes) identity: XbandBootIdentity,
    pub(in crate::snes) offline_modem: bool,
}

impl XbandCartridge {
    pub(in crate::snes) fn from_verified(
        verified: VerifiedXbandFirmware,
        offline_modem: bool,
    ) -> Self {
        let identity = XbandBootIdentity {
            role_id: verified.role_id,
            profile: verified.profile,
            stock: verified.stock,
            rom_sha256: verified.sha256,
            rom_len: verified.bytes.len(),
            offline_modem,
        };
        Self {
            rom: verified.bytes,
            sram: Sram::new(XBAND_SRAM_MEM_ID),
            identity,
            offline_modem,
        }
    }

    #[must_use]
    pub(in crate::snes) fn address_map(&self, scalars: &XbandScalars) -> XbandAddressMap {
        XbandAddressMap {
            asic: scalars.asic,
            map_ctrl: scalars.map_ctrl,
            in_exception: scalars.in_exception,
            profile: self.identity.profile,
            patch_enable: scalars.patch_enable,
            patch_addr: scalars.patch_addr,
            sram_base: scalars.sram_base,
            sram_limit: scalars.sram_limit,
        }
    }

    /// Side-effect-free read of a non-console cartridge address.
    #[must_use]
    pub(in crate::snes) fn peek(
        &self,
        scalars: &XbandScalars,
        address: u32,
        mdr: u8,
    ) -> XbandBusRead {
        let mut copy = *scalars;
        self.read_inner(&mut copy, address, mdr, false)
    }

    /// Guest read of a non-console cartridge address, applying exception entry,
    /// transition comparator edges, and HACK-0022 diagnostics once per cycle.
    #[must_use]
    pub(in crate::snes) fn read(
        &self,
        scalars: &mut XbandScalars,
        address: u32,
        mdr: u8,
    ) -> XbandBusRead {
        self.read_inner(scalars, address, mdr, true)
    }

    fn read_inner(
        &self,
        scalars: &mut XbandScalars,
        address: u32,
        mdr: u8,
        mutate: bool,
    ) -> XbandBusRead {
        let addr = address & 0xff_ffff;
        let [lo, hi, bank, _] = addr.to_le_bytes();
        let offset = u16::from_le_bytes([lo, hi]);
        let transition_hit = (scalars.patch_enable & PATCH_ENABLE_TRANSITION != 0)
            && addr == scalars.transition_addr;

        if scalars.asic.xband_owns_bus() {
            let value = self.read_xband_bus(scalars, bank, offset, mdr, mutate);
            if mutate && transition_hit && (scalars.transition_ctrl & TRANSITION_HIDE_GAME == 0) {
                scalars.asic.set_slot(SlotSelect::Game);
                scalars.in_exception = false;
            }
            return XbandBusRead::Driven(value);
        }

        if scalars.in_exception {
            let result = self.read_exception_bus(scalars, bank, offset, mdr, mutate);
            if mutate && transition_hit {
                scalars.in_exception = false;
                if scalars.transition_ctrl & TRANSITION_HIDE_GAME != 0 {
                    scalars.asic.set_slot(SlotSelect::Xband);
                }
            }
            return result;
        }

        // Game owns the bus: check patch comparators, SNES exception vectors,
        // fixed internal control window, and transition comparator.
        for slot in 0..PATCH_SLOT_COUNT {
            if (scalars.patch_enable & (1u16 << slot)) != 0
                && scalars.patch_addr.get(slot).copied() == Some(addr)
            {
                let rep = (usize::from(scalars.replace_base).wrapping_mul(32) + slot)
                    & (XBAND_SRAM_BYTES - 1);
                return XbandBusRead::Driven(self.sram.read(rep).unwrap_or(mdr));
            }
        }
        if (scalars.map_ctrl & MAP_SNES_EXCEPTIONS != 0) && bank == 0x00 && offset >= 0xffe0 {
            if mutate {
                scalars.in_exception = true;
            }
            let vec_off = 0xffe0 | usize::from(offset & 0x001f);
            return XbandBusRead::Driven(self.sram.read(vec_off).unwrap_or(mdr));
        }
        if (scalars.map_ctrl & MAP_FIXED_INTERNAL != 0) && bank == 0xfb {
            match offset {
                0xfe00 => return XbandBusRead::Driven(scalars.transition_ctrl),
                0xfe02 => return XbandBusRead::Driven(scalars.map_ctrl),
                _ => {}
            }
        }
        if mutate && transition_hit && (scalars.transition_ctrl & TRANSITION_HIDE_GAME != 0) {
            scalars.asic.set_slot(SlotSelect::Xband);
        }
        XbandBusRead::PassThrough
    }

    fn read_xband_bus(
        &self,
        scalars: &mut XbandScalars,
        bank: u8,
        offset: u16,
        mdr: u8,
        mutate: bool,
    ) -> u8 {
        if bank == 0xfb {
            match offset {
                0xfe00 => return scalars.transition_ctrl,
                0xfe02 => return scalars.map_ctrl,
                0xc000..=0xc17f if scalars.map_ctrl & MAP_INTERNAL_REGS != 0 => {
                    return read_asic_register(scalars, offset, mdr);
                }
                0xc180..=0xc1be if scalars.map_ctrl & MAP_INTERNAL_REGS != 0 => {
                    return self.read_pump_register(scalars, offset, mdr, mutate);
                }
                _ => {}
            }
        }
        if let Some(byte) = self.read_direct_windows(scalars.asic, bank, offset) {
            return byte;
        }
        // Standard HiROM boot/execution aperture for XBAND ROM while hidden game is off.
        let full = bank & 0x40 != 0;
        if (full || offset >= 0x8000) && !self.rom.is_empty() {
            let raw = usize::from(bank & 0x3f) * 0x1_0000 + usize::from(offset);
            if let Some(&byte) = self.rom.get(mirror(raw, self.rom.len())) {
                return byte;
            }
        }
        mdr
    }

    fn read_exception_bus(
        &self,
        scalars: &mut XbandScalars,
        bank: u8,
        offset: u16,
        mdr: u8,
        mutate: bool,
    ) -> XbandBusRead {
        if bank == 0xfb {
            match offset {
                0xfe00 if scalars.map_ctrl & MAP_FIXED_INTERNAL != 0 => {
                    return XbandBusRead::Driven(scalars.transition_ctrl);
                }
                0xfe02 if scalars.map_ctrl & MAP_FIXED_INTERNAL != 0 => {
                    return XbandBusRead::Driven(scalars.map_ctrl);
                }
                0xc000..=0xc17f if scalars.map_ctrl & MAP_INTERNAL_REGS != 0 => {
                    return XbandBusRead::Driven(read_asic_register(scalars, offset, mdr));
                }
                0xc180..=0xc1be if scalars.map_ctrl & MAP_INTERNAL_REGS != 0 => {
                    return XbandBusRead::Driven(
                        self.read_pump_register(scalars, offset, mdr, mutate),
                    );
                }
                _ => {}
            }
        }
        if bank == 0x00 && offset >= 0xffe0 {
            let vec_off = 0xffe0 | usize::from(offset & 0x001f);
            return XbandBusRead::Driven(self.sram.read(vec_off).unwrap_or(mdr));
        }
        if bank == 0xe0 || in_bounded_sram(bank, offset, scalars.sram_base, scalars.sram_limit) {
            return XbandBusRead::Driven(self.sram.read(usize::from(offset)).unwrap_or(mdr));
        }
        XbandBusRead::PassThrough
    }

    fn read_direct_windows(&self, asic: AsicState, bank: u8, offset: u16) -> Option<u8> {
        let low_start = self.identity.profile.direct_low_start_bank();
        if (low_start..=0xdf).contains(&bank) {
            let linear = usize::from(bank - low_start) * 0x1_0000 + usize::from(offset);
            return match asic.direct_target(DirectWindow::Low) {
                DirectTarget::Rom => {
                    if self.rom.is_empty() {
                        None
                    } else {
                        self.rom.get(mirror(linear, self.rom.len())).copied()
                    }
                }
                DirectTarget::Sram => self.sram.read(linear & (XBAND_SRAM_BYTES - 1)),
            };
        }
        if bank == 0xe0 {
            let linear = usize::from(offset);
            return match asic.direct_target(DirectWindow::High) {
                DirectTarget::Sram => self.sram.read(linear),
                DirectTarget::Rom => {
                    if self.rom.is_empty() {
                        None
                    } else {
                        self.rom.get(mirror(linear, self.rom.len())).copied()
                    }
                }
            };
        }
        None
    }

    fn read_pump_register(
        &self,
        scalars: &mut XbandScalars,
        offset: u16,
        mdr: u8,
        mutate: bool,
    ) -> u8 {
        if offset & 1 != 0 {
            return mdr;
        }
        let Ok(index) = u8::try_from((offset - 0xc180) >> 1) else {
            return mdr;
        };
        if index >= PUMP_REGISTER_COUNT {
            return mdr;
        }
        // In exception mode, allow offline pump checks only when XBAND owns bus
        // per `xband_asic::State::offline_pump_status`.
        if let Some(driven) = scalars.asic.offline_pump_status(self.offline_modem, index) {
            if mutate {
                scalars.offline_modem_fired = true;
            }
            return driven.merge(mdr);
        }
        mdr
    }

    /// Guest write to a non-console cartridge address. Returns `true` if XBAND
    /// consumed the write, or `false` to pass it through to the fitted game.
    pub(in crate::snes) fn write(
        &mut self,
        scalars: &mut XbandScalars,
        address: u32,
        data: u8,
    ) -> bool {
        let addr = address & 0xff_ffff;
        let [lo, hi, bank, _] = addr.to_le_bytes();
        let offset = u16::from_le_bytes([lo, hi]);
        let controls_visible = scalars.asic.xband_owns_bus()
            || scalars.in_exception
            || (scalars.map_ctrl & MAP_FIXED_INTERNAL != 0);

        if bank == 0xfb && controls_visible {
            match offset {
                0xfe00 => {
                    scalars.transition_ctrl = data
                        & (TRANSITION_FORCE | TRANSITION_EXCEPTION_DECODE | TRANSITION_HIDE_GAME);
                    if data & TRANSITION_FORCE != 0 {
                        scalars.in_exception = false;
                        if data & TRANSITION_HIDE_GAME != 0 {
                            scalars.asic.set_slot(SlotSelect::Xband);
                        } else {
                            scalars.asic.set_slot(SlotSelect::Game);
                        }
                    }
                    return true;
                }
                0xfe02 => {
                    scalars.map_ctrl = data;
                    scalars.asic.write_map_control(data);
                    return true;
                }
                _ => {}
            }
        }

        if scalars.asic.xband_owns_bus() {
            if bank == 0xfb && (scalars.map_ctrl & MAP_INTERNAL_REGS != 0) {
                match offset {
                    0xc000..=0xc17f => {
                        write_asic_register(scalars, offset, data);
                        return true;
                    }
                    0xc180..=0xc1be => {
                        if offset == 0xc188 {
                            scalars.pump_soft_reset = data & 0x40 != 0;
                        }
                        return true;
                    }
                    _ => {}
                }
            }
            self.write_direct_sram(scalars.asic, bank, offset, data);
            return true;
        }

        if scalars.in_exception {
            if bank == 0xfb && (scalars.map_ctrl & MAP_INTERNAL_REGS != 0) {
                match offset {
                    0xc000..=0xc17f => {
                        write_asic_register(scalars, offset, data);
                        return true;
                    }
                    0xc180..=0xc1be => {
                        if offset == 0xc188 {
                            scalars.pump_soft_reset = data & 0x40 != 0;
                        }
                        return true;
                    }
                    _ => {}
                }
            }
            if bank == 0xe0 || in_bounded_sram(bank, offset, scalars.sram_base, scalars.sram_limit)
            {
                let _ = self.sram.write(usize::from(offset), data);
                return true;
            }
            return false;
        }

        false
    }

    fn write_direct_sram(&mut self, asic: AsicState, bank: u8, offset: u16, data: u8) {
        let low_start = self.identity.profile.direct_low_start_bank();
        if (low_start..=0xdf).contains(&bank) {
            if asic.direct_target(DirectWindow::Low) == DirectTarget::Sram {
                let linear = usize::from(bank - low_start) * 0x1_0000 + usize::from(offset);
                let _ = self.sram.write(linear & (XBAND_SRAM_BYTES - 1), data);
            }
        } else if bank == 0xe0 && asic.direct_target(DirectWindow::High) == DirectTarget::Sram {
            let _ = self.sram.write(usize::from(offset), data);
        }
    }
}

fn in_bounded_sram(bank: u8, offset: u16, sram_base: u16, sram_limit: u16) -> bool {
    if bank != 0x00 || sram_base >= sram_limit {
        return false;
    }
    let start = usize::from(sram_base) * 64;
    let end = (usize::from(sram_limit) * 64).min(XBAND_SRAM_BYTES);
    let addr = usize::from(offset);
    (start..end).contains(&addr)
}

fn read_asic_register(scalars: &XbandScalars, offset: u16, mdr: u8) -> u8 {
    if (0xc000..0xc058).contains(&offset) {
        let rel = offset - 0xc000;
        let slot = usize::from(rel >> 3);
        let Some(&addr) = scalars.patch_addr.get(slot) else {
            return mdr;
        };
        let [b0, b1, b2, _] = addr.to_le_bytes();
        return match rel & 7 {
            0 => b0,
            2 => b1,
            4 => b2,
            _ => mdr,
        };
    }
    let [t0, t1, t2, _] = scalars.transition_addr.to_le_bytes();
    let [sb0, sb1] = scalars.sram_base.to_le_bytes();
    let [sl0, sl1] = scalars.sram_limit.to_le_bytes();
    let [rb0, rb1] = scalars.replace_base.to_le_bytes();
    let [pe0, pe1] = scalars.patch_enable.to_le_bytes();
    match offset {
        0xc070 => t0,
        0xc072 => t1,
        0xc074 => t2,
        0xc0c0 => sb0,
        0xc0c2 => sb1,
        0xc0c8 => sl0,
        0xc0ca => sl1,
        0xc0d0 => rb0,
        0xc0d2 => rb1,
        0xc0d8 => pe0,
        0xc0da => pe1,
        0xc0e0 => scalars.rom_limit,
        0xc0e8 => scalars.rom_base,
        0xc168 => scalars.led_data,
        0xc16a => scalars.led_dir,
        _ => mdr,
    }
}

fn write_asic_register(scalars: &mut XbandScalars, offset: u16, data: u8) {
    if (0xc000..0xc058).contains(&offset) {
        let rel = offset - 0xc000;
        let slot = usize::from(rel >> 3);
        if let Some(addr) = scalars.patch_addr.get_mut(slot) {
            let mut bytes = addr.to_le_bytes();
            match rel & 7 {
                0 => bytes[0] = data,
                2 => bytes[1] = data,
                4 => bytes[2] = data,
                _ => return,
            }
            bytes[3] = 0;
            *addr = u32::from_le_bytes(bytes);
        }
        return;
    }
    match offset {
        0xc070 | 0xc072 | 0xc074 => {
            let mut bytes = scalars.transition_addr.to_le_bytes();
            match offset {
                0xc070 => bytes[0] = data,
                0xc072 => bytes[1] = data,
                _ => bytes[2] = data,
            }
            bytes[3] = 0;
            scalars.transition_addr = u32::from_le_bytes(bytes);
        }
        0xc0c0 => scalars.sram_base = set_lo16(scalars.sram_base, data),
        0xc0c2 => scalars.sram_base = set_hi16(scalars.sram_base, data),
        0xc0c8 => scalars.sram_limit = set_lo16(scalars.sram_limit, data),
        0xc0ca => scalars.sram_limit = set_hi16(scalars.sram_limit, data),
        0xc0d0 => scalars.replace_base = set_lo16(scalars.replace_base, data),
        0xc0d2 => scalars.replace_base = set_hi16(scalars.replace_base, data),
        0xc0d8 => scalars.patch_enable = set_lo16(scalars.patch_enable, data),
        0xc0da => scalars.patch_enable = set_hi16(scalars.patch_enable, data & 0xc7),
        0xc0e0 => scalars.rom_limit = data,
        0xc0e8 => scalars.rom_base = data,
        0xc168 => scalars.led_data = data,
        0xc16a => scalars.led_dir = data,
        _ => {}
    }
}

const fn set_lo16(word: u16, lo: u8) -> u16 {
    u16::from_le_bytes([lo, word.to_le_bytes()[1]])
}

const fn set_hi16(word: u16, hi: u8) -> u16 {
    u16::from_le_bytes([word.to_le_bytes()[0], hi])
}

/// Admit a verified stock SNES XBAND image (`snes-xband-us-v101` or
/// `snes-xband-jp`) using SHA-1 and SHA-256.
///
/// # Errors
/// Returns [`XbandFirmwareError`] if missing, mismatched, or unrecognized.
#[allow(clippy::result_large_err)]
pub fn admit_stock_firmware(
    input: XbandFirmwareInput<'_>,
) -> Result<VerifiedXbandFirmware, XbandFirmwareError> {
    verify_stock_xband_firmware_with_hasher(input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Admit an SNES XBAND firmware image against an explicit specification
/// (used by synthetic fixtures and explicit non-stock images).
///
/// # Errors
/// Returns [`XbandFirmwareError`] on missing, wrong-role, wrong-length, or
/// digest-mismatched inputs.
#[allow(clippy::result_large_err)]
pub fn admit_firmware(
    expected: &XbandFirmwareSpec,
    stock: bool,
    input: XbandFirmwareInput<'_>,
) -> Result<VerifiedXbandFirmware, XbandFirmwareError> {
    verify_xband_firmware_with_hasher(expected, stock, input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Compute an [`XbandFirmwareSpec`] for an arbitrary synthetic or custom SNES
/// XBAND ROM image without embedding any copyrighted firmware bytes.
#[must_use]
pub fn digest_firmware(
    role_id: &'static str,
    profile: XbandFirmwareProfile,
    bytes: &[u8],
) -> XbandFirmwareSpec {
    XbandFirmwareSpec {
        role_id,
        bytes: bytes.len(),
        sha1: Sha1::digest(bytes).into(),
        sha256: Sha256::digest(bytes).into(),
        profile,
    }
}

/// Build a synthetic project-authored SNES XBAND ROM for unit/integration
/// fixtures with `code` placed at `$00:8000` (and `HiROM` bank tags at offset
/// `$0000` of every 64 KiB bank) and `reset_vector` at `$00:FFFC..=$00:FFFD`.
#[must_use]
pub fn synthetic_xband_rom(
    profile: XbandFirmwareProfile,
    code: &[u8],
    reset_vector: u16,
    tag_seed: u8,
) -> Box<[u8]> {
    let total = profile.rom_bytes();
    let mut rom = vec![0u8; total];
    let banks = total / 0x1_0000;
    for bank in 0..banks {
        let base = bank * 0x1_0000;
        let bank_byte = u8::try_from(bank).unwrap_or(0);
        if let Some(slot) = rom.get_mut(base) {
            *slot = tag_seed.wrapping_add(bank_byte);
        }
    }
    let copy_len = code.len().min(0x7fc0);
    if let (Some(dst), Some(src)) = (rom.get_mut(0x8000..0x8000 + copy_len), code.get(..copy_len)) {
        for (out, &byte) in dst.iter_mut().zip(src.iter()) {
            *out = byte;
        }
    }
    let [lo, hi] = reset_vector.to_le_bytes();
    if let Some(slot) = rom.get_mut(0xfffc) {
        *slot = lo;
    }
    if let Some(slot) = rom.get_mut(0xfffd) {
        *slot = hi;
    }
    rom.into_boxed_slice()
}
