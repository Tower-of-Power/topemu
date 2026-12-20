// SPDX-License-Identifier: MPL-2.0
//! Catapult XBAND for SNES — FredIIH / FRED5S ASIC and Rockwell RC2324DPL / RC2424DPL data pump.
//!
//! # Used in
//!
//! NTSC-U Super NES and NTSC-J Super Famicom. The USA Cyclone Rev 9
//! (123-0002-16) board survey identifies FredIIH and RC2324DPL. The USA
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
//!    (TopEmu contract \[5]). Keep the MD three states (initial, explicit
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
//!    \[1]\[9]\[11]). On the USA DSP-1 HiROM example, banks `$00–$1F` and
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
//!    image layouts these are file offsets `$7FB0–$7FDB` (LoROM) or
//!    `$FFB0–$FFDB` (HiROM), with the stored checksum at `$7FDE–$7FDF`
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
//!     The TopEmu contract is one XBAND save namespace keyed by resolved
//!     XBAND firmware digest and board/save profile and a separate child
//!     save under the game's ordinary resolved battery-save key (D8 \[12]).
//!     Swapping games leaves the same XBAND store available. Removing XBAND
//!     leaves the fitted game's ordinary save available to the direct game.
//!     No child save exists for a game lacking retained storage. Persist
//!     only the store whose write completed. File savestates bind both
//!     media/board identities, required DSP firmware, and the offline policy
//!     and restore transient banking, patch and input state at guest time
//!     (TopEmu contract \[5]\[12]).
//! 11. **Reference coverage.** Static review of pinned Mesen2, ares and
//!     bsnes v115 found ordinary cartridge, DSP and controller facilities
//!     but no SNES XBAND stack or keyboard device in their loaders and
//!     controller selection. MAME mame0289 catalogs the USA BIOS as
//!     HiROM with 64 KiB NVRAM, catalogs the Japan BIOS as HiROM, and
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
//! \[8] SourMesen, [Mesen2 at `20ba206cef5ba207c21203176d02cb9f43dda9fb`](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb),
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
//! \[11] MAMEdev, [MAME mame0289 at `f34f02505e32c1993c6a782b6814232cbfc74e36`](https://github.com/mamedev/mame/tree/f34f02505e32c1993c6a782b6814232cbfc74e36),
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
//! - **Coprocessor pass-through (#947).** Use a synthetic HiROM child using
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
