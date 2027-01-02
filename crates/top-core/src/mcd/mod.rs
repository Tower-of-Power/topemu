// SPDX-License-Identifier: MPL-2.0
//! Mega CD serial composition. The MD island posts expansion cycles by
//! value; only the CD island resolves those cycles against the gate array.
//! This module owns Mode 1 (cartridge boot) and Mode 2 (disc boot)
//! composition: expansion base selection, the Main/Sub memory maps as
//! composed, cartridge preservation, disc-set identity, and the strict-stop
//! inventory that the non-strict profiles adopt or keep.
//!
//! # Used in
//!
//! `MdCd` sessions only: a Mega Drive with a Mega CD attachment, with or
//! without a cartridge, and the CD side of 32X CD compositions. Device
//! contracts live in their own modules: gate array and registers
//! `top_mcd::gate`, Word RAM `top_mcd::word`, backup RAM
//! `top_mcd::bram`, BIOS image/identity `crate::mcd::bios`, CDC
//! `top_mcd::cdc`, CDD/CD-DA/subcode `top_mcd::cdd`, PCM
//! `crate::mcd::pcm`, stamp engine `top_mcd::graphics`, Sub CPU
//! `crate::mcd::sub`. Host disc supply and the tray/session contract are in
//! `crates/top-content/src/disc/stream.rs` and `crates/top-content/src/firmware.rs`.
//!
//! # Physical units
//!
//! The Mega CD is one box on the Mega Drive expansion port. "Kernel" says
//! whether the module needs `System`, `Composition`, `Execution` or another
//! item of this crate's kernel. Units marked `top_mcd` are in
//! `crates/top-mcd`; the rest is the assembly.
//!
//! | Unit | Module | Kernel |
//! |---|---|---|
//! | Expansion-port connector, console side: B = `$000000` or `$400000`, `/CART`, posted crossings | `md::CdPort` in `adapter.rs` (compiled inside `md`), `Boot`, `Window`, `Crossing`, `CdLink` here | yes |
//! | Sub 68000, its bus, reset and IPL lines | `sub`; fast runner in `play` | yes |
//! | Gate array: registers, interrupts, timer, PRG-RAM banking and protection | `top_mcd::gate`; diagnostics and PAC tap in `gate` | device no |
//! | Word RAM mapping, ownership and refresh profile | `top_mcd::word` | no |
//! | Stamp engine of the gate array | `top_mcd::graphics`; clock, arbitration and observation in `graphics` | device no |
//! | RF5C164 PCM | `top_audio::rf5c164`, re-exported by `pcm` | no |
//! | LC8951 CDC and its 16 KiB buffer | `top_mcd::cdc`; buffer storage and DMA delivery in `sub` and `play` | no |
//! | CDD drive, fader, subcode, tray | `top_mcd::cdd` | no |
//! | Internal backup RAM (8 KiB) | `top_mcd::bram`; host import/export in `bram` | store no |
//! | Boot ROM image, region and model identity | `top_mcd::bios`; board straps and boot configurations in `bios` | image no |
//! | Cartridge in the console slot, Mode 1 and MSU-MD | `top_cart` board; collision check in `top_mcd::cartridge` | no |
//! | Backup RAM cartridge | `top_cart` mappers; the 32X CD one in `x32cd::ram_cart` | not a unit of this module |
//! | `LaserActive` Sega PAC board and field codes | `play::pac`; field codes and player in `top_laseractive`, bridge in `top_mld` | PAC yes, codes no |
//! | Disc media contract | `CdMedia`, `CdTrack`, `CdSector`, `CdToc`, `Frame`, `FrameSource`, `MediaFault`, `SectorKind` in `top_disc`, re-exported here | no; shared with other CD families |
//!
//! Mega CD plus Mega Drive is the hand-written composition [`MdCd`]. The
//! Mega LD reuses it through `CdBoard::SegaPac` and the `PAC` const parameter;
//! `x32cd` composes `MegaCdUnit` with the 32X.
//!
//! # Overview
//!
//! With no cartridge, `/CART` is high and the CD unit decodes its expansion
//! space at base B = `$000000` (Mode 2, disc boot). With a cartridge
//! present, B = `$400000` (Mode 1): the boot-ROM aperture sits at
//! `$400000-$41FFFF`, PRG window at `$420000`, Word RAM at `$600000`, gate
//! I/O stays `$A12000`, and Main reset vectors still come from the
//! cartridge/normal MD boot path. Reference choice follows the clean-room
//! policy: Genesis Plus GX is the Mega CD behaviour contract; ares,
//! `BlastEm` and MAME are the comparison set (G+B agreeing against A is
//! `consensus`). The labelled non-strict profiles
//! (`msu-md-physical-nonstrict-*`, `mcd-cd-boot-nonstrict-*` in
//! `crate::mcd::bios`) adopt the rows marked adopted below; strict mode
//! keeps every stop named in the inventory.
//!
//! # Register / port map
//!
//! ```text
//! Main (base B=$000000 Mode 2, B=$400000 Mode 1)
//!   B+$000000-$01FFFF  Boot ROM aperture, read-only, vector override $70
//!   B+$020000-$03FFFF  128 KiB PRG-RAM bank under grant
//!   B+$200000-$3FFFFF  Word RAM aperture (mirrored every $40000)
//!   $A12000-$A120FF    Gate registers (gate.rs register map)
//!   $400000-$7FFFFF    Cartridge slot in Mode 2 (empty: floats, writes dropped)
//! Mode 1 probes
//!   $400100            BIOS header `SEGA` signature (actual mapped bytes)
//!   $A10001 bit 5      0 = Mega CD attached (active low), 1 = absent
//! Sub (low-20-bit image, details in gate.rs)
//!   PRG-RAM, Word RAM views, PCM $F0000-$F7FFF, BRAM $E0000-$EFFFF,
//!   register window $F8000-$FFFFF
//! ```
//!
//! # Behaviour and quirks
//!
//! The numbered sections below are the boot-select, cartridge/TMSS,
//! Sub-address-space, attachment, playable-profile and disc-set
//! contracts as implemented. H-INT vector words are in
//! `crates/top-core/src/mcd/bios.rs`; RES0, Sub-control and timer rules
//! are in `crates/top-mcd/src/gate.rs`; CDD replies are in
//! `crates/top-mcd/src/cdd.rs`.
//!
//! ## 1. Boot select and the Main memory map
//!
//! With no cartridge in the MD slot, `/CART` is high and the CD unit decodes
//! its expansion space at base **B = `$000000`** (Mode 2). With a cartridge
//! present, B = `$400000` (Mode 1). (GA §1, H pp. 5–8, 55–58 `official`.)
//! G selects the base the same way: B = 0 for a CD image, `$40` banks for a
//! cartridge with the CD attached (G `loadrom.c:719–733,764–781`;
//! `scd.c:1589–1592`).
//!
//! M1 uses GA §1's Main-window table with B = 0. No new rule is needed:
//!
//! ```text
//! | Main range | M1 contract | Evidence |
//! | `$000000–$01FFFF` | Boot ROM, read-only. Writes have no effect. Mirrors every `$40000` through `$1FFFFF` (with the PRG window below). | GA §1 (`official` + `consensus` for mirrors) |
//! | `$000070–$000073` | Level-4 (H-INT) autovector: high word and gate-array latch. §2. | GA §3 |
//! | `$020000–$03FFFF` | 128 KiB PRG-RAM bank under grant, mirrored with the ROM pair. | GA §§1, 3 |
//! | `$200000–$3FFFFF` | Word RAM, decoded by mode, mirrored every `$40000`. | GA §§1, 4 |
//! | `$400000–$7FFFFF` | Cartridge slot (`/CE0`), empty or backup RAM. §3. | TM, GA §8 |
//! | `$A12000–$A120FF` | Gate-array registers, unchanged from Mode 1. | GA §2 |
//! ```
//!
//! The Mode 1 composition already resolves every one of these targets
//! through the C island. M1 changes only the base and the boot-ROM
//! aperture's mirror rule. Every crossing in the composition plan's table
//! keeps its resolution point (68000, Z80 bridge and VDP source DMA, with
//! the original master).
//!
//!
//! ## 3. Cartridge slot, TMSS and `/DISK` in Mode 2
//!
//! - **TMSS.** The overlay is enabled only while `/CART` is low. In Mode 2
//!   it is forced off and the boot ROM's own `"SEGA"` write unlocks the VDP
//!   on TMSS boards (TM §1.1, FC die model `single-source`). G applies TMSS
//!   only when the system is a plain MD (`genesis.c:307–313`). A Mode 2
//!   machine therefore needs no TMSS ROM. If a TMSS ROM is supplied, it stays
//!   unmapped.
//! - **Empty slot.** `$400000–$7FFFFF` reads float under the board's
//!   open-bus profile, and writes are discarded. This is the existing MD
//!   baseline for an empty external window (bus.md "Empty
//!   cartridge/expansion", `consensus` B/G).
//! - **Backup slot.** An optional non-bootable cartridge leaves the BIOS
//!   selected at zero. Its board ID determines a separate durable store
//!   and binds state identity. Decode and confidence follow GA §8.
//! - **Cartridge reset.** G resets cartridge hardware only when booting
//!   from the cartridge (`genesis.c:284–288`). With an empty slot there is
//!   nothing to reset.
//! - **`/DISK`.** The version register reports the disk unit present (bit 5
//!   = 0), as already implemented for Mode 1 in H1 (bus.md line 161, Sega
//!   p. 72 `official`).
//!
//!
//! ## 5. Sub address space the BIOS needs
//!
//! In M1 the Sub map must answer every canonical window in GA §1's Sub
//! table. Two windows exist only as stops today. Neither may be replaced by
//! an ignore-write or zero-read shim (`crates/top-core/src/mcd/mod.rs`, "Stops that also
//! occur NON-STRICT").
//!
//!
//! ### 5.3 Everything else
//!
//! Gate registers, PRG-RAM, Word RAM, CDC, CDD, subcode and graphics keep
//! their current implementation and specs.
//!
//!
//! ## Attachment and firmware
//!
//! ```text
//! | Contract | Evidence / confidence |
//! | Cartridge boot (Mode 1) puts the Main CD boot-ROM aperture at `$400000–$41FFFF`, PRG window at `$420000`, Word RAM at `$600000`; gate I/O stays `$A12000`. Main reset vectors still come from the cartridge/normal MD boot path. | Gate array §§1–3 (`crates/top-mcd/src/gate.rs`), Sega Hardware Manual pp.5–8, 55–58: `official`; cartridge startup explained in Mode 1 guide <https://plutiedev.com/subcpu-in-mode1>: `single-source`. |
//! | Software can inspect the BIOS header at `$400100` for the four-byte `SEGA` signature. Return the user's actual mapped bytes; never inject a signature. | Mode 1 guide, “Check if a Mega CD is present”: `single-source`, programmer documentation. |
//! | Version-register `$A10001` bit 5 is active low for Mega CD attachment (0 attached, 1 absent). Preserve region/version and other bits. | Same guide, presence checks: `single-source`. This is expansion presence, **not disc-in-tray status**; a mounted disc's tray/transport status belongs to CDD. |
//! | At expansion B+`$70` the documented Main level-4 vector uses the high half at `$70` and low latch at `$72`, writable through `$A12006` as a word. The latch cold-resets to all ones. | Gate array §3 (`crates/top-mcd/src/gate.rs`), Sega H p.58: `official`. Distinguishing forced FFFF versus ROM high word remains U-0222: `unknown`. |
//! | Sub resets through vectors in PRG-RAM, so cartridge software may upload and run its own Sub program. BIOS availability does not force BIOS routines to execute. | Gate array §3, H pp.7–8,56: `official` for reset/map; Mode 1 guide, introduction/startup: `single-source` for BIOS-free software takeover. |
//! ```
//!
//! Require a user-supplied, unmodified **128 KiB regional CD BIOS** for this milestone.
//! Select the existing `CdJapan`, `CdUsa` or `CdEurope` slot using the resolved machine
//! region (including explicit machine-region override), through
//! `crates/top-content/src/firmware.rs`. Reuse the BIOS settings/catalog introduced
//! by reference 379 (`apps/top-app/src/bios.rs`, `crates/top-ui/src/settings/bios.rs`). Headless
//! and desktop use the same resolver. A dummy disc data track is not the sole region
//! authority. Respect explicit BIOS-path overrides while retaining size/known-slot
//! validation: a catalog-known wrong-region image is an actionable mismatch; do not
//! silently pick it. Unknown-hash, size-valid images remain candidates with actual
//! hash and an explicit board/region profile, not verified model/region certifications.
//! Report selected slot, catalog status and hash. TMSS selection remains independent.
//! Never bundle, download, patch region checks or manufacture firmware.
//!
//! “BIOS present” means these bytes and identity are available at the real aperture.
//! “BIOS executed” requires trace evidence of fetches/calls. H1 must satisfy signature
//! reads even when a chosen driver runs entirely from uploaded PRG-RAM. If it executes
//! BIOS code, every peripheral/BRAM/PCM behavior reached becomes required H2 work.
//! An authored stand-in tests mapping automatically; real compatibility rows use only
//! owner-supplied hash-identified firmware, without copying it into fixtures or docs.
//!
//!
//! ## Decode, vector and cartridge preservation (H1)
//!
//! The production constructor must accept the same cartridge board/profile, mapper
//! configuration, patch chain, SRAM/EEPROM/save image, MD options and applicable MD
//! firmware as ordinary MD. `power_on_cd_transport` calls `MdMachine::build` with
//! an empty TMSS ROM (`Box::default()`), an empty SVP IROM (`&\[]`) and
//! `MdOptions::default()` (no explicit cartridge board). That constructor takes no
//! save image and no patch list (`crates/top-core/src/mcd/mod.rs`, around
//! 1232–1258). Those fixture inputs are what H1 replaces; they are not an
//! attachment preset that already threads saves or firmware through.
//! Thread these inputs through cold/warm reset, persistence, native state and session
//! construction. Cartridge save keys/options stay stable when attachment changes;
//! state/replay identity additionally binds the disc/BIOS/profile.
//!
//! Route the BIOS aperture as immutable ROM with the vector-low override only where
//! documented. Audit Main 68000, banked Z80 and VDP source DMA with original initiator,
//! width and lanes. Resolve expansion chip selects against the actual cartridge
//! mapper/board profile, including large-ROM mappers; do not impose a new 4 MiB ROM
//! cap or let a broad cartridge decode hide all of CD. An unsupported overlap is an
//! explicit configuration error, not silent truncation or changed cartridge saves.
//! Mode 2 CD-first boot and 32X+CD remain follow-ups.
//!
//! For the labelled non-strict H1 profile, an even word read at `$400070` returns
//! the mapped BIOS word at offset `$70`; `$400072` returns the vector-low latch.
//! For example, authored firmware high word `$1234` and latch `$ABCD` yield
//! longword `$1234ABCD`. This is the documented-composition **model choice**, not a
//! measurement proving which chip drives the high word on all boards. Keep U-0222
//! open and preserve strict diagnostics for its unresolved high-word/byte-write
//! mechanism. Do not silently force `$FFFF` or patch the immutable BIOS buffer.
//! Word writes to `$A12006` are established; byte writes remain unsupported until
//! the missing lane evidence is reviewed. Preserve vector retention across the
//! documented forced initialization sequence per gate-array §3 (word/retention
//! test expectations are `single-source`, not newly measured hardware).
//!
//! H1 acceptance: authored non-FFFF vector-high/signature, both presence probes,
//! ordinary cartridge reset entry, all applicable initiators/lanes, upload/reset/Sub
//! handshake, mapper and save round-trip, repeated reset, NTSC/PAL and state cuts;
//! reject wrong BIOS/profile before mutation. Bit 5 comes from deterministic machine
//! composition and never from a host timer or temporary import status.
//!
//!
//! ## Playable profile: NON-STRICT physical Mega CD
//!
//! Profile identity `msu-md-physical-nonstrict-v3` selects the current **11-sector
//! seek**, **one gain-code step per sample fader** and **atomic subcode publication
//! baseline**. These are labelled hypotheses with unmeasured mechanism/phase details,
//! not strict accuracy or flashcart no-seek semantics. Seek gaps mute CD-DA while MD
//! sound effects continue. The drive is shared; no parallel virtual head or mailbox
//! HLE shortcuts. The fader evidence is drive CD-DA/subcode (`crates/top-mcd/src/cdd.rs`)
//! (LC7883 attenuation table/Sega H pp.31–32 `official` for legal codes/ramp scale;
//! sample-edge ordering `single-source`). Fixed seek is the current software profile
//! at `cdd.rs:262`, with hardware timing U-0020
//! `unknown`; packet phase U-0019,
//! analog/control details U-0212
//! and publication U-0213
//! remain `unknown`. Existing baseline behavior is not promoted to measurement.
//!
//! Mode 1 / MSU-MD and disc boot publish every post-fader stereo pair,
//! including repeats, on the 44.1 kHz drive clock. The canonical mixer
//! reconstructs CD-DA with `top_audio::CdResampler` (ADR-0005 §4, model
//! choice). Its roughly 0.6 ms delay affects only sound. The CDD, stem
//! events and drive deadlines remain on their original clocks. The FIR
//! history and a pending publication travel in MACH v10. The analogue
//! response is unknown (U-3610).
//!
//! H1/H2 must register any new compatibility hypothesis under
//! HACKS (`HACKS.md`), with visibility, owner/debt, disabling and state
//! identity. This docs PR introduces no implementation or unregistered bypass.
//! Strict mode remains diagnostic; non-strict does not disable every unknown.
//!
//!
//! Strict-only stop inventory (trigger -> `Unknown` evidence; file lines
//! rot, so only the named functions in `top_mcd::gate` are normative):
//!
//! - HOCK transition -> `Cdd` (U-0019); TC9 commit for seek/play -> `Seek`
//!   (U-0020); any fader access -> `Fader` (U-0212); sector delivery and
//!   STA/sync-slot reads -> `Subcode` (U-0213).
//! - COMIN read, DECEN enable -> `CdcDecode` (U-0210); DTTRG enabled,
//!   destination change in flight, DMA Word-RAM-vs-stamp -> `CdcDma` (U-0211).
//! - Wave/PCM accesses -> `PcmWave` (U-0230); reset during grant -> U-0123,
//!   INT2 coincident with IACK -> U-0124, other control transitions ->
//!   U-0023 (adopted effective-state rule in `top_mcd::gate`).
//! - Reserved Sub reads, RES0 write, graphics-active reset, unsupported
//!   mode handoff -> U-0225/U-0220/U-0233/U-0021; Word RAM refresh and
//!   ownership edges -> `Refresh`/`WordRam` (U-0024/U-0021); timer edge vs
//!   IACK -> U-0221; mailbox collision -> `MailboxRace` (U-0224); graphics
//!   latch/sample edges -> U-0233/U-0234.
//!
//! Stops that also occur non-strict (no ignore-write/zero-read shims):
//! unimplemented BRAM/PCM windows (`BusEffect`, U-0120 — implement the
//! reviewed slices in `top_mcd::bram`/`crate::mcd::pcm`); fader gain
//! above `$400` or any DEF bits on boards that model a filter (U-0212);
//! `$400070` vector reads use the ROM-high model in the non-strict profile
//! with byte-write evidence still U-0222; ungranted Main PRG access stays
//! `PrgContention` (U-0023); CDD busy writes and unsupported
//! commands/reports stay `Cdd` (U-0019); CDC AR0/AR14 writes, WA while
//! DECEN+WRRQ, and non-Mode-1 P/Q requests stay `CdcDecode` (U-0210);
//! wrong Word RAM owner, reserved 2M packed window and PM=3 dot writes
//! stay `WordRam`/`Reserved` (U-0021/U-0225); graphics byte writes, busy
//! writes, zero-size and 1M starts stay `GraphicsLatches`/`WordRam`
//! (U-0233/U-0021), except a Main-owned 2M start waits for handoff
//! non-strict (see `top_mcd::graphics`).
//!
//! IRQ6 policy: every delivered sector publishes subcode (ring advances
//! 98 bytes, sync slot untouched, 96 symbols atomic, level-6 pending set)
//! in the non-strict baseline — publication count is not handler-entry
//! count, and an enabled pending IRQ can coalesce. Strict sector delivery
//! stops before publication and STA/sync reads stop separately (U-0213).
//! Trace publication, mask, IPL, IACK and clear independently.
//!
//! ## H2 driver trace is the feature EXIT GATE
//!
//! Start with authored cartridge/Sub transport and protocol exercises, then the
//! owner's exact hash-identified MSU-MD hacks and embedded driver revisions. A
//! software command list is a workload, never a core interception API. Cover startup,
//! play, track end, loop/offset, pause/resume, volume/fade, seek and reset while MD
//! audio continues. Mandatory trace fields: Main/Sub accesses and original masters,
//! BIOS reads versus fetches/calls, PCM registers/wave/voices, BRAM, `$400070`,
//! HOCK/TC9, fader gain/de-emphasis/EFDT, CDC audio/raw sync/IRQ5, subcode and IRQ6
//! each sector, handshake and interrupt mask/ack effects.
//!
//! **Any hit on missing hardware, strict or non-strict, pulls the corresponding
//! reviewed hardware slice into the milestone before that driver can be certified.**
//! This includes PCM/BRAM/BIOS execution, de-emphasis/gain/vector behavior and IRQ6
//! requirements. Do not defer a required slice to H3a/H3b, suppress a stop, fabricate
//! registers or assume a silently accepted fixture write has implemented the chip.
//! An unresolved hardware question leaves that compatibility row unverified.
//!
//! Acceptance records exact cartridge/patch/driver/canonical-disc/BIOS hashes,
//! machine/model/region/clocks and non-strict profile, required operations, first
//! divergence/stop and reviewed fixes. Keep only permitted metadata/spec findings
//! in the repo, not memory/bus payload dumps or copyrighted media. Use independent
//! sample/status expectations, seek gaps, mixed-mode boundaries, mid-fade/packet/DMA
//! state cuts and native mixed-audio/state equivalence. Publish host seconds per
//! emulated second for CD-DA+MD audio, plus separate peak media memory/import time,
//! with build/workload provenance. Existing 0.27 s/s is historical, not a fresh result.
//! H2 is feature acceptance; it introduces no CI or repository merge gate. No title
//! is currently certified by this docs PR, and no broad retail Mega CD claim follows.
//!
//!
//! ### 3.3 Disc set, identity and state
//!
//! - **Machine identity** binds the **disc set**: an ordered list of
//!   canonical fingerprints. It is one disc for a single CHD or CUE, *n*
//!   discs for a multi-disc title from an `.m3u` list or the No-Intro/Redump
//!   "(Disc N)" naming. A no-disc session has an empty set.
//!   `toc.media_digest` in today's identity is replaced by the disc-set
//!   digest. That is an identity version bump.
//! - **State** holds the inserted index (or none), tray state, head
//!   position and all drive/CDC/subcode state, as today. Loading a state
//!   requires the identity's disc set, so a state saved with disc 2 inserted
//!   loads in any session with the same set. A missing or different disc
//!   set refuses the load with the existing identity message, naming the
//!   disc titles.
//! - **Movies, netplay, rewind and run-ahead** record tray and disc-select
//!   host events with their cut, like pad input. Replaying reproduces the
//!   swap.
//! - **Prepared sets (owner clarification, 2026-12-10):** opening a disc image
//!   starts disc boot with that image inserted. An M3U's order is authoritative;
//!   a `(Disc N)` family sorts by numeric N, and opening a numbered member
//!   selects that member. Raw BIN paths need their same-stem CUE. Every entry
//!   uses the common `stream_disc` importer, including future CHD support.
//!   A session's set remains fixed: adding unrelated media to a running no-disc
//!   session would change identity and is future work. That session still has
//!   tray open/close; its disabled Disc action explains how to open a disc set.
//! - **Movies** use the common container (ADR-0042). Tray and select inputs are
//!   host events of its log. The manifest names every disc of the set by digest
//!   and binds the starting inserted index and tray state. Netplay, rewind and
//!   run-ahead remain separate frontend work; `MdCd` currently advertises
//!   rewind/run-ahead unavailable.
//! - **Mode 1 / MSU-MD** keeps the same model with a disc set of one CUE.
//!   An MSU pack may also be a CHD made from it: same fingerprint rule, same
//!   streaming path. Mode 1 needs no tray UI. A cartridge that opens the
//!   tray through the drive gets the same behaviour.
//! - **Hybrid with a cartridge** (Mode 1 + CD game disc) is M5.
//!
//!
//! Profile identity (summary; strings live in `crate::mcd::bios`): the
//! disc-boot profile contains the Mode 1 physical profile (11-sector seek
//! baseline superseded by the adopted seek curve in
//! `top_mcd::cdd`, one-step fader, atomic subcode baseline) plus every
//! adopted disc-boot row. Adopting a row bumps both profile versions and
//! refuses older states with the identity message (pre-release). Strict
//! mode remains the diagnostic profile and changes no non-strict result.
//!
//! ## 10. Test plan
//!
//! Automated gates use authored firmware only. No BIOS, disc or BRAM image
//! from the corpus enters the repository or CI (corpus policy, composition
//! plan "Real BIOS and the synthetic disc").
//!
//! ```text
//! | # | Test | Discriminator |
//! | T1 | **Mode 2 stand-in firmware.** Our own 128 KiB image with a `"SEGA"` header powers on at `$000000` on a TMSS board with no cartridge. It writes `"SEGA"` to `$A14000`, requests the Sub bus, uploads Sub code to PRG bank 0, releases, exchanges one command/status pair and waits on IFL2. | TMSS overlay mapped, B = `$400000`, or a missing `/CART` check must fail. |
//! | T2 | Main map sweep from the stand-in: ROM mirror at `$040000` and `$1C0000`, PRG mirror at `$060000`, Word RAM mirror at `$240000` and `$3C0000`, float at `$400000`, ROM write ignored. | A Mode 1 decode at the wrong base must fail. |
//! | T3 | Vector words: read `$000070` and `$000072` before and after `$A12006` writes. Strict mode with a stand-in whose `$70` word is `$FFFF` must not stop. With `$1234` it must stop with U-0222. | §2 rule |
//! | T4 | BRAM: Sub fills all four aliases with distinct low bytes, checks the alias rule, even-byte write ignored, word write keeps its low byte, high-lane read `$FF`. Power off, reload the persisted image into a fresh machine, read back. Wrong-length image is refused. | A high-lane write that changes the store, or a padded image, must fail. |
//! | T5 | Front-panel reset during a Sub mailbox loop: Main restarts at `$000000`, the Sub keeps its PC and RAM, the latch survives. | Resetting the CD side must fail. |
//! | T6 | PCM per `crates/top-core/src/mcd/pcm.rs`'s test plan, plus CDC destination 4 into the live chip. | `crates/top-core/src/mcd/pcm.rs` |
//! | T7 | No-disc drive: power-on reports, commands 3/4/C/D with no media, HOCK/IRQ4 cadence with Sub halted and running. | CD |
//! | T8 | Exact-cut gate from the composition plan on T1–T7: Play vs Global Exact at every exclusive cut, cold and after mid-run save/load. | composition "Landing sequence" |
//! ```
//!
//! **Real-BIOS trace (manual, not CI).** Run each catalogued regional BIOS
//! for 1,800 fields from power-on with no disc, non-strict. Record the first
//! stop or none. Then run each catalogued regional BIOS strict to its first
//! stop. Keep, per BIOS hash, the field reached, the stops hit and the §6
//! rows adopted. Keep only hashes and observations. No memory or bus
//! payload dumps.
//!
//! **Owner acceptance (hand test).** The owner launches "Mega CD — no disc"
//! on a desktop build with a USA, Europe or Japan BIOS. Acceptance is all of:
//! the BIOS logo animation plays with sound, the control panel appears and
//! accepts the pad, the memory manager opens on the internal BRAM, and a
//! front-panel reset returns to the logo. Report BIOS hash, region, profile,
//! and host seconds per emulated second for that run. No compatibility
//! sweep.
//!
//!
//! ## 11. Divergences
//!
//! ```text
//! | Topic | GPGX (contract) | Others |
//! | Front-panel reset fanout | MD side only | B same; A resets the CD side (U-0550) |
//! | H-INT high word | ROM image overwritten with `$FFFF` at power-on | J/A force `$FFFF`; equal for the §2 images |
//! | BRAM high lane | `$FF` | J zero (U-0223) |
//! | SBOUT write | ignored | B latch + STBSY; A FIFO |
//! | Unassigned CDD command | status unchanged | B same; A command error (U-0552) |
//! | Command 0xA | pause, no move | A no move; B moves |
//! | Blank BRAM | frontend pre-formats | this spec: never pre-format |
//! ```
//!
//!
//! ## 6. Tests
//!
//! ```text
//! | # | Test |
//! | S1 | Authored CUE/BIN: one Mode 1 track and two audio tracks, one with a stored INDEX 00 and one with a virtual PREGAP, plus a POSTGAP. Build its CHD with a pinned `chdman` in a private temp directory. **Equal canonical fingerprints.** Recorded per tool version: the CHD hash. |
//! | S2 | CHD parser negatives, built in the test: out-of-order track, bad unit size, parent CHD, unsupported Mode 2 track, CRC mismatch in one hunk. Each refuses at import with a contextual error, except the CRC case, which raises a media stop at the first read of that hunk (§2.4). |
//! | S3 | Streaming vs resident: the same authored disc imported resident and streamed. Bit-identical state, video and audio digests at every exclusive cut, with prefetch on and off. |
//! | S4 | Fault injection: a frame source that fails at frame *k*. The run stops before the edge needing *k*. The cut replays identically after the source recovers. A changed source is refused by identity. |
//! | S5 | Memory: streaming a 700 MiB authored image (generated on the fly, never stored) keeps resident memory under the cache bound plus a fixed overhead. |
//! | S6 | Tray: a guest D then C with no disc. A host open, select disc 2, close. The state saved with disc 2 inserted loads in a session with the same set and is refused with a different set. A movie with a swap replays. |
//! | S7 | Drive: cmd 0xA reply, DEF store, seek latency vectors (0, 1, 270,000 frames), pregap countdown in fmt 1 across a VAUDIO stored gap and a virtual gap. |
//! | S8 | CD-DA FIR: a one-sector pulse spans 640 output ticks on NTSC and PAL. Save/load mid-interval continues byte for byte. The 16 kHz image at 19.9 kHz is at least 70 dB down. |
//! | S9 | Exact-cut gate on S3, S6, S7 (Play vs Global Exact at every exclusive cut). |
//! ```
//!
//! No corpus image enters the repository or CI. S1/S5 media are generated.
//!
//!
//! # Known unknowns
//!
//! Numbers U-0538 to U-0549 are left for parallel 32X branches.
//!
//! - U-0550 — what the MD front-panel reset does to the Mega CD side (adopted: MD side only, consensus G/B).
//! - U-0551 — contents of a never-written or battery-dead internal BRAM (`top_mcd::bram`).
//! - U-0552 — drive response to CDD commands 5, B, E, F (`top_mcd::cdd`).
//! - U-0570 — tray travel and TOC read time (`top_mcd::cdd`); U-0019/U-0020 packet and seek timing.
//! - U-0023 contention/interrupt latency, U-0124 same-instant write winner, U-0021/U-0024 Word RAM timing/refresh, U-0210-U-0213 drive unknowns, U-0220-U-0225 gate unknowns, U-0230 PCM bus, U-0233/U-0234 graphics — each owned by its module header.
//!
//! # References
//!
//! 1. **H** — Sega Mega-CD Hardware Manual v1.0 pp. 5-8, 55-58 (Main windows, base selection); `official`. Full manual citation in `top_mcd::gate` References.
//! 2. **G** — Genesis Plus GX at `2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0`, `core/cd_hw/{scd.c,cdd.c,cdc.c,cd_cart.c}`, `core/{genesis.c,loadrom.c,mem68k.c}`, `libretro/libretro.c`. The Mega CD contract (`consensus` where G+B agree against A).
//! 3. **B** — `BlastEm` at `1935a96634f89ff43ee43bcdbeb1d7257c70afdb` (libretro mirror), `{segacd.c,cdd_mcu.c,lc8951.c,genesis.c}`.
//! 4. **A** — ares at `1875ec6ec4` (archived fork `f14ca405` for disc-boot rows), `ares/md/mcd/{mcd.cpp,cdd.cpp,cdc.cpp}`.
//! 5. **TM** — TMSS boot-ROM and bus contracts (`crates/top-core/src/md/board.rs`): `/CART` overlay enable, empty-slot float baseline, `/DISK` version bit.
//! 6. Mode 1 guide (Sik, plutiedev.com/subcpu-in-mode1); `single-source` programmer documentation for the `SEGA` signature probe, `$A10001` bit 5, and BIOS-free software takeover.
//! 7. Device contracts by module: `top_mcd::gate` (addresses, lanes, registers, Word RAM/PRG-RAM, interrupts, BRAM decode), `top_mcd::cdd`/`top_mcd::cdc` (drive), `crate::mcd::pcm` (RF5C164), `top_mcd::graphics` (stamp), `top_mcd::bram`, `crate::mcd::bios`, `top_mcd::word`.
//! 8. Host disc/tray/streaming contract: `crates/top-content/src/disc/stream.rs`, `crates/top-content/src/disc/mod.rs`, `crates/top-content/src/disc/pairing.rs`.
mod bios;
mod bram;
mod debugger;
use crate::exec::static_table;
pub use bios::{
    CD_BIOS_LEN, CD_BOOT_NONSTRICT_PROFILE, CdBios, CdBiosError, CdBiosIdentity, CdBiosStatus,
    CdBoard, CdCartridgeConflict, CdLoadError, CdModel, CdRegion, MSU_MD_NONSTRICT_PROFILE,
    Mode1Config, Mode2Config, cd_region_from_board, check_cartridge_conflict,
};
pub use bram::{CD_BRAM_LEN, CdBramError};
pub(crate) use debugger::write_prg;
#[cfg(test)]
use top_disc::cdrom as ecc;
#[cfg(test)]
mod cdd_tests;
pub use top_disc::{CdMedia, CdSector, CdToc, CdTrack, Frame, FrameSource, MediaFault, SectorKind};
mod file;
pub use debugger::word_view_byte;
pub use file::CdFileTools;
mod gate;
mod graphics;
mod observation;

mod pcm;
pub use pcm::CONTRACT_VERSION as PCM_CONTRACT_VERSION;
pub(crate) mod play;
mod sub;
pub use top_laseractive::{PictureVbi, VbiEntry, VbiField, VbiTable};
use top_mcd::cdc;
use top_mcd::cdd;
use top_mcd::word;
pub use word::WordRamProfile;

use alloc::{boxed::Box, sync::Arc, vec::Vec};
use core::{cmp::Ordering, num::NonZeroU64};
use sha2::{Digest, Sha256};
use top_bus::{CycleReq, Timing, Transaction};
use top_m68000::M68000;
use top_state::{MachineIdentity, MemBlock, Pod, Put, StateError, Stateful, Synced, pod_struct};
use top_time::DriveClock;
use top_time::{ClockDef, DomainId, DomainTimebase, Epoch, M68000_TICKS, Ratio, Time, Timebase};

use crate::mld::{self, Bridge, sub_address};
use crate::{
    Board, Composition, Exec, Execution, MdLoadError, MdMachine, MdOptions, MdScalars,
    ResourceTable, SubmitError, System, TableKind,
    cartridge::{CartError, Format, Image},
    md,
};
#[cfg(test)]
use core::num::NonZeroU32;
pub use gate::Unknown;
use gate::{Gate, Port};
use sub::{CLOCK, CONFIG, Island, Lines, cd};

impl From<Unknown> for crate::RunFault {
    fn from(unknown: Unknown) -> Self {
        Self::UnknownHardware(unknown.evidence())
    }
}

pub(crate) const SUB_PERIOD: u32 = 4;

const CDC_DMA: u8 = 4;

const BEHAVIOUR_EPOCH: u32 = 30;
// DomainTimebase exposes the CD epoch only; MD is its fixed reference domain.
const MD_EPOCH: Epoch = Epoch::new(0, 0, 1, 1, 0).unwrap();

pub(crate) const SUB_MASTER: u8 = sub::SUB;
pub(crate) use sub::SUB_ACTIVITY;

pub(crate) const MD: ClockDef = ClockDef {
    domain: DomainId::Md,
    period: NonZeroU64::MIN,
    phase: 0,
    cost: Ratio::IDENTITY,
};
/// Expansion decode selected by the physical cartridge slot (`crates/top-core/src/mcd/mod.rs` §1).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Boot {
    Cartridge,
    Disc,
}
impl Boot {
    pub(crate) const fn base(self) -> u32 {
        match self {
            Self::Cartridge => 0x40_0000,
            Self::Disc => 0,
        }
    }
    fn put_identity(self, w: &mut impl Put) {
        w.put(match self {
            Self::Cartridge => b"MCD-MODE1",
            Self::Disc => b"MCD-MODE2",
        });
        // Preserve the established Mode 1 fingerprint and bind Mode 2's base.
        if self == Self::Disc {
            self.base().put(w);
        }
    }
    const fn profile(self) -> &'static str {
        match self {
            Self::Cartridge => MSU_MD_NONSTRICT_PROFILE,
            Self::Disc => CD_BOOT_NONSTRICT_PROFILE,
        }
    }
    pub(crate) const fn is_bios_aperture(self, a: u32) -> bool {
        self.base() <= a && a < self.base() + 0x20_0000 && a & 0x20000 == 0
    }
    pub(crate) const fn word_ram(self, a: u32) -> bool {
        self.base() + 0x20_0000 <= a && a < self.base() + 0x40_0000
    }
    pub(crate) const fn selects(self, a: u32) -> bool {
        matches!(a, 0xa1_2000..=0xa1_20ff)
            || self.word_ram(a)
            || (self.base() <= a
                && a < self.base() + 0x20_0000
                && (a & 0x20000 != 0 || matches!(a & 0x3ffff, 0x70..=0x73)))
    }
}
#[derive(Default)]
pub(crate) struct Window {
    pub post: Option<(CycleReq, u32)>,
    pub grant: Option<(CycleReq, Timing)>,
    pub effects: [Option<(CycleReq, u16)>; 3],
    #[cfg(debug_assertions)]
    pub inline_reads: [Option<CycleReq>; 3],
}

#[derive(Clone, Copy)]
struct Crossing {
    cycle: Transaction,
    address: u32,
    select: u64,
    dtack: u64,
    word: word::Mode,
}
pod_struct!(Crossing {1 => cycle:Transaction, 2 => address:u32, 3 => select:u64, 4 => dtack:u64, 5 => word:word::Mode});

impl Crossing {
    fn idle() -> Self {
        Self {
            cycle: Transaction::default(),
            address: 0,
            select: 0,
            dtack: 0,
            word: word::Mode::POWER,
        }
    }

    fn for_address(
        time: &DomainTimebase,
        master: u8,
        at: u64,
        address: u32,
        profile: WordRamProfile,
        boot: Boot,
    ) -> (u64, u64) {
        if boot.word_ram(address) {
            Self::word_ram_edges(time, master, at, profile)
        } else {
            Self::release_edges(time, master, Time::md(at))
        }
    }

    fn word_ram_edges(
        time: &DomainTimebase,
        master: u8,
        at: u64,
        profile: WordRamProfile,
    ) -> (u64, u64) {
        let (select, _) = Self::release_edges(time, master, Time::md(at));
        Self::release_edges(time, master, cd(profile.select(select)))
    }

    /// The gate-array arbiter starts on or after release. The master that
    /// already owns its initiating bus samples DTACK strictly after the drive.
    fn release_edges(time: &DomainTimebase, master: u8, released: Time) -> (u64, u64) {
        let arbiter = ClockDef {
            period: NonZeroU64::MIN,
            ..CLOCK
        };
        let requester = ClockDef {
            period: NonZeroU64::new(match master {
                0 => 21,
                1 => 45,
                _ => 1,
            })
            .unwrap(),
            ..MD
        };
        let select = time.align_up(&arbiter, released);
        (select, time.align_after(&requester, cd(select)))
    }
}

/// The ends of the VDP DMA beats that read Word RAM, while Main has it and no
/// stamp job does.
#[derive(Clone, Copy)]
pub(crate) struct WordRamBeats {
    time: DomainTimebase,
    word: WordRamProfile,
}

impl WordRamBeats {
    /// No beat is longer, in MD ticks. The refresh takes at most 12 CD edges
    /// and the arbiter 4 (`play_word_ram_ready`).
    pub(crate) const LONGEST: u64 = 64;

    /// The edge that ends a beat granted at `at`, as [`CdPlayView::grant`]
    /// prices it from the same base.
    pub(crate) fn end(&self, at: u64, base: u64) -> u64 {
        let master = crate::MasterSlot::MdVdpDma as u8;
        let end = Crossing::word_ram_edges(&self.time, master, at, self.word)
            .1
            .max(base);
        debug_assert!(end <= at.saturating_add(Self::LONGEST));
        end
    }
}

/// Drive-side continuation. The byte and sample streams share one head.
#[derive(Clone, Copy)]
struct Stream {
    pos: u32,
    index: u16,
    next: Option<u64>,
    audio: bool,
    gain: u16,
    held: [i16; 2],
    fade: Option<u64>,
}
pod_struct!(Stream {1=>pos:u32,2=>index:u16,3=>next:Option<u64>,4=>audio:bool,5=>gain:u16,6=>held:[i16;2],7=>fade:Option<u64>});
impl Stream {
    const fn power() -> Self {
        Self {
            pos: 0,
            index: 0,
            next: None,
            audio: false,
            gain: 1024,
            held: [0; 2],
            fade: None,
        }
    }
}

/// Mega Drive with a Mega CD attached, in cartridge-boot or disc-boot mode.
pub type MdCd = md::TowerOf<md::ConsoleSlot, MegaCdUnit>;

pub(crate) enum DiscSet {
    Cd(Vec<CdToc>),
    Ld {
        sides: Vec<crate::LdSide>,
        authored: bool,
    },
}

#[derive(Clone)]
pub struct CdConfig {
    boot: Boot,
    board: CdBoard,
    drive: DriveClock,
    toc: Arc<CdToc>, // Empty timeline used when no disc is inserted.
    discs: Vec<Arc<CdToc>>,
    sides: Vec<crate::LdSide>,
    disc_set_digest: [u8; 32],
    bios: CdBios,
    md: <MdMachine as Stateful>::Config,
    epoch: Epoch,
    strict: bool,
    word: WordRamProfile,
}

/// Immutable program and tray members of a CD assembly in connector order.
/// The current selection and the writable memories are separate machine state.
#[derive(Clone, Copy)]
pub struct CdMounts<'a> {
    pub board: CdBoard,
    /// The boot ROM of the CD unit, always [`CD_BIOS_LEN`] bytes.
    pub bios: CdBiosIdentity,
    pub cartridge: Option<crate::MdMedium>,
    pub discs: &'a [Arc<CdToc>],
    /// The `LaserDisc` sides of a Sega PAC. Their digital streams are `discs`.
    pub sides: &'a [crate::LdSide],
}

impl CdConfig {
    pub(crate) fn debug_bios(&self) -> &[u8] {
        self.bios.bytes()
    }

    pub(crate) fn mounts(&self, md: &MdMachine) -> CdMounts<'_> {
        let cartridge = if self.boot == Boot::Disc {
            // The MD backing image of an empty or backup slot is zero bytes.
            None
        } else if let Some(pro) = md.pro() {
            // The MD aperture sees only the first bank of the PRO program.
            pro.debug_program().map(|bytes| crate::MdMedium {
                role: crate::MdMediumRole::Cartridge,
                sha256: Sha256::digest(bytes).into(),
                len: bytes.len() as u64,
            })
        } else {
            md.mounted_media()
                .into_iter()
                .find(|medium| medium.role == crate::MdMediumRole::Cartridge)
        };
        CdMounts {
            board: self.board,
            bios: self.bios.identity(),
            cartridge,
            discs: &self.discs,
            sides: &self.sides,
        }
    }

    pub(crate) const fn disc_set_digest(&self) -> [u8; 32] {
        self.disc_set_digest
    }

    pub(crate) fn disc_count(&self) -> u32 {
        u32::try_from(self.discs.len()).expect("validated disc set")
    }

    pub(crate) const fn boot(&self) -> Boot {
        self.boot
    }

    pub(crate) const fn clock_epochs(&self) -> [Epoch; 2] {
        [self.epoch, self.drive.0]
    }

    pub(crate) const fn md_config(&self) -> &<MdMachine as Stateful>::Config {
        &self.md
    }

    pub(crate) fn timebase(&self) -> DomainTimebase {
        DomainTimebase::with_drive(self.epoch, self.drive)
    }

    fn epoch_at(&self, at: Time) -> Option<Epoch> {
        let epoch = match at.domain {
            DomainId::Md => MD_EPOCH,
            DomainId::Cd => self.epoch,
            DomainId::Drive => self.drive.0,
            _ => return None,
        };
        (at.edge >= epoch.edge_origin()).then_some(epoch)
    }

    pub(crate) fn reference_bounds(&self, from: Time, target: Time) -> Option<(u64, u64)> {
        let t = self.timebase();
        (t.is_live(from) && t.is_live(target) && t.cmp(from, target) != Ordering::Greater)
            .then(|| (t.align_up(&MD, from), t.align_up(&MD, target)))
    }

    /// Order of two instants on the MD, CD and drive timeline.
    pub(crate) fn joint_order(&self, a: Time, b: Time) -> Option<Ordering> {
        let t = self.timebase();
        (t.is_live(a) && t.is_live(b)).then(|| t.cmp(a, b))
    }

    const fn profile(&self) -> &'static str {
        match self.board {
            CdBoard::MegaCd => self.boot.profile(),
            CdBoard::SegaPac => mld::PROFILE,
        }
    }

    fn side(&self, inserted: Option<u32>) -> Option<&crate::LdSide> {
        self.sides.get(inserted? as usize)
    }

    fn media(&self, inserted: Option<u32>) -> &CdToc {
        inserted
            .and_then(|i| self.discs.get(i as usize))
            .unwrap_or(&self.toc)
    }
}

pub(crate) fn validate_disc_set(discs: &[CdToc], inserted: Option<u32>) -> Result<(), CdLoadError> {
    if discs.len() > 99
        || inserted.is_some_and(|i| i as usize >= discs.len())
        || discs.iter().any(|d| d.fingerprint().is_none())
    {
        return Err(CdLoadError::InvalidProfile);
    }
    Ok(())
}

fn reset_tray_audio(
    cd: &mut Island,
    config: &CdConfig,
    md: &mut MdMachine,
    at: Time,
    pending_mute: &mut Option<Time>,
) {
    cd.stream.next = None;
    if cd.stream.held != [0; 2] {
        // A tray event changes the held sample at the current cut.
        let epoch = config.epoch_at(at).expect("live CD composition cut");
        md.change_cdda(at.edge, epoch, [0; 2]);
        cd.stream.held = [0; 2];
        *pending_mute = Some(at);
    }
}

/// The devices of the Mega CD, without the console and the connector.
pub(crate) struct CdIsland {
    c: Island,
    next_sub: u64,
    // Host-only: never serialized or hashed; every cut/load refetches on demand.
    frame_cache: Option<(u32, Frame)>,
    // Host event has no execution observer; deliver its stem at the next run.
    pending_cdda_mute: Option<Time>,
}

/// The console side of the expansion connector.
pub(crate) struct CdLink {
    dma_latch: u16,
    crossings: [Crossing; 3],
}

#[cfg(test)]
impl CdLink {
    pub(crate) fn main_effect(&self) -> Option<u64> {
        self.crossings[0].cycle.pending_effect()
    }

    pub(crate) fn clear_main_grant(&mut self) {
        self.crossings[0] = Crossing::idle();
    }
}

/// What a Mega CD puts on the expansion edge: its own devices and its side of
/// the connector.
pub struct MegaCdUnit {
    pub(crate) island: CdIsland,
    pub(crate) link: CdLink,
    // Reusable observer scratch, outside scalar and block traversal.
    observations: Option<crate::run::ObservationBank>,
}

impl MegaCdUnit {
    pub(crate) fn begin_interval<X: Exec>(
        &mut self,
        config: &CdConfig,
        exec: &mut Execution<'_, X>,
    ) {
        self.island.frame_cache = None;
        if let Some(at) = self.island.pending_cdda_mute.take() {
            self.port(config).publish_cdda_at(exec, at);
        }
    }

    pub(crate) fn capture(&self, md: &MdMachine, config: &CdConfig) -> CdScalars {
        CdScalars::capture(
            md,
            &self.island.c,
            config,
            self.island.next_sub,
            self.link.dma_latch,
            &self.link.crossings,
        )
    }

    pub(crate) fn port<'a>(&'a mut self, config: &'a CdConfig) -> CdPlayView<'a> {
        CdPlayView {
            c: &mut self.island.c,
            next_sub: &mut self.island.next_sub,
            frame_cache: &mut self.island.frame_cache,
            config,
            dma_latch: &mut self.link.dma_latch,
            crossings: &mut self.link.crossings,
            poll: None,
        }
    }

    pub(crate) fn restore(&mut self, md: &mut MdMachine, config: &CdConfig, s: &CdScalars) {
        self.island.pending_cdda_mute = None;
        self.port(config).restore(md, s);
    }
}

/// Debugger views. Play and Exact runs never call them.
impl Island {
    /// The Word RAM view of the Sub CPU for the debugger pane.
    ///
    /// Use the latched `lines.word_mode` only while a granted Sub access to
    /// Word RAM is in flight, and the gate's mode otherwise. Both halves are
    /// needed, so do not reduce this to one of them: a mode change does not
    /// reach the access already granted, and the latch is stale once that
    /// access ends, for example while the Sub is held or stopped.
    fn sub_word_view(&self) -> word::Mode {
        let cycle = &self.cycle;
        let in_flight = cycle.phase() == top_bus::RecordPhase::Granted
            && matches!(sub_address::<false>(cycle.req().addr), 0x80000..=0xdffff);
        if in_flight {
            self.lines.word_mode
        } else {
            self.gate.word
        }
    }

    pub(crate) fn debug_sub_byte(&self, address: u32) -> Option<u8> {
        if address > 0xff_ffff {
            return None;
        }
        let address = sub_address::<false>(address);
        match address {
            0..=0x7ffff => self.ram.bytes().get(address as usize).copied(),
            0x80000..=0xdffff => self.sub_word_view().peek(Port::Sub, address, &self.word),
            0xe0000..=0xeffff if address & 1 != 0 => self
                .bram
                .bytes()
                .get((address as usize & 0x3fff) / 2)
                .copied(),
            _ => None,
        }
    }

    pub(crate) fn debug_main_byte(&self, config: &CdConfig, address: u32) -> Option<u8> {
        if config.boot.word_ram(address) {
            self.gate.word.peek(Port::Main, address, &self.word)
        } else if config.boot.is_bios_aperture(address) {
            let word = if address & 0x3fffc == 0x70 && address & 2 != 0 {
                self.gate.h_vector()
            } else {
                config.bios.word(address)
            };
            Some(word.to_be_bytes()[(address & 1) as usize])
        } else if address < config.boot.base() + 0x20_0000
            && address >= config.boot.base()
            && address & 0x20000 != 0
        {
            self.gate.debug_main_prg(address, &self.ram)
        } else {
            None
        }
    }

    /// The RAM byte behind a Sub address. The packed-pixel view of Word RAM
    /// and backup RAM have none here.
    fn debug_sub_ram(&self, address: u32) -> Option<(top_state::MemId, usize)> {
        if address > 0xff_ffff {
            return None;
        }
        let address = sub_address::<false>(address);
        match address {
            0..=0x7ffff => Some((self.ram.id(), address as usize)),
            0x80000..=0xdffff => self
                .sub_word_view()
                .physical_byte(Port::Sub, address)
                .map(|offset| (self.word.id(), offset)),
            _ => None,
        }
    }

    /// The RAM byte behind an expansion address of the main bus.
    fn debug_main_ram(&self, config: &CdConfig, address: u32) -> Option<(top_state::MemId, usize)> {
        let base = config.boot.base();
        if config.boot.word_ram(address) {
            self.gate
                .word
                .physical_byte(Port::Main, address)
                .map(|offset| (self.word.id(), offset))
        } else if (base..base + 0x20_0000).contains(&address) && address & 0x20000 != 0 {
            self.gate
                .debug_main_prg_offset(address)
                .map(|offset| (self.ram.id(), offset))
        } else {
            None
        }
    }
}

impl CdIsland {
    pub(crate) fn debug_sub_registers(&self) -> top_m68000::Registers {
        self.c.cpu.registers()
    }

    pub(crate) fn debug_sub_pc(&self, owed: bool) -> Option<u32> {
        self.c.cpu.debug_location(owed).map(|pc| pc & 0xff_ffff)
    }

    pub(crate) const fn debug_raw_sub_pc(&self) -> u32 {
        self.c.cpu.debug_pc() & 0xff_ffff
    }

    pub(crate) fn debug_pcm_ram(&self) -> &[u8] {
        self.c.wave.bytes()
    }

    pub(crate) fn debug_word_ram(&self) -> &[u8] {
        self.c.word.bytes()
    }

    pub(crate) fn cd_prg_ram(&self) -> &[u8] {
        self.c.ram.bytes()
    }

    pub(crate) fn cd_main_word_ram_byte(&self, offset: u32) -> Option<u8> {
        self.c.gate.word.peek_main_window(offset, &self.c.word)
    }

    pub(crate) fn debug_sub_ram(&self, address: u32) -> Option<(top_state::MemId, usize)> {
        self.c.debug_sub_ram(address)
    }

    pub(crate) fn debug_main_ram(
        &self,
        config: &CdConfig,
        address: u32,
    ) -> Option<(top_state::MemId, usize)> {
        self.c.debug_main_ram(config, address)
    }

    pub(crate) fn debug_sub_byte(&self, address: u32) -> Option<u8> {
        self.c.debug_sub_byte(address)
    }

    pub(crate) fn debug_main_byte(&self, config: &CdConfig, address: u32) -> Option<u8> {
        self.c.debug_main_byte(config, address)
    }

    pub(crate) fn tray_open(&self) -> bool {
        self.c.cdd.state == 5
    }

    pub(crate) fn disc_index(&self) -> Option<u32> {
        self.c.inserted
    }

    pub(crate) fn set_tray(&mut self, config: &CdConfig, md: &mut MdMachine, at: Time, open: bool) {
        if self.tray_open() != open {
            self.c.cdd.tray(config.media(self.c.inserted), open);
            reset_tray_audio(&mut self.c, config, md, at, &mut self.pending_cdda_mute);
            self.frame_cache = None;
        }
    }

    pub(crate) fn select_disc(
        &mut self,
        config: &CdConfig,
        index: Option<u32>,
    ) -> Result<(), SubmitError> {
        if !self.tray_open() || index.is_some_and(|i| i >= config.disc_count()) {
            return Err(SubmitError::Invalid);
        }
        self.c.inserted = index;
        self.frame_cache = None;
        Ok(())
    }

    pub(crate) fn measure_sectors(&mut self, enabled: bool) {
        self.c.diagnostics.enable(enabled);
    }

    pub(crate) fn drain_sector_reads(&mut self, mut visit: impl FnMut(i32)) -> u64 {
        self.c.diagnostics.drain(&mut |event| {
            if let crate::DiagnosticEvent::SectorRead { lba, .. } = event {
                visit(lba);
            }
        })
    }

    pub(crate) fn blocks(&self, f: impl FnMut(&MemBlock)) {
        self.c.blocks(f);
    }
    pub(crate) fn blocks_mut(&mut self, f: impl FnMut(&mut MemBlock)) {
        self.c.blocks_mut(f);
    }

    #[cfg(test)]
    pub(crate) fn seed_test_audio_seek(&mut self, pos: u32, edge: u64) {
        self.c.cdd.acquiring(pos, edge);
    }

    #[cfg(test)]
    pub(crate) fn swap_test_disc(&mut self, config: &CdConfig, index: u32) {
        self.c.cdd.tray(config.media(self.c.inserted), true);
        self.c.inserted = Some(index);
        self.c.cdd.tray(config.media(self.c.inserted), false);
        self.frame_cache = None;
    }

    #[cfg(test)]
    pub(crate) fn assert_sub_held(&self) {
        assert!(!self.c.gate.released && self.c.gate.granted);
        assert!(self.c.lines.awaiting_release && self.c.cpu_image().in_reset());
        assert_eq!(self.c.cycle, Transaction::default());
        assert_eq!(self.c.lines.arbitration, None);
    }

    #[cfg(test)]
    pub(crate) fn assert_cold(&self, link: &CdLink) {
        assert!(!self.c.gate.released && self.c.gate.requested && self.c.gate.granted);
        assert!(self.c.lines.awaiting_release && self.c.cpu_image().in_reset());
        let mut gate = self.c.gate;
        let req = CycleReq {
            size: top_bus::Size::Word,
            kind: top_bus::CycleKind::Read,
            ..CycleReq::default()
        };
        for (reg, value) in [
            (0, 2),
            (2, 1),
            (6, u16::MAX),
            (0xe, 0),
            (0x10, 0),
            (0x20, 0),
        ] {
            assert_eq!(gate.register(Port::Main, reg, &req, 0), Ok(value));
        }
        assert_eq!(self.next_sub, 0);
        assert!(
            link.crossings
                .iter()
                .all(|cross| cross.cycle.phase() == top_bus::RecordPhase::Idle)
        );
    }
}

impl Island {
    fn blocks(&self, mut f: impl FnMut(&MemBlock)) {
        f(&self.ram);
        f(&self.word);
        f(&self.buffer);
        f(&self.wave);
        f(&self.bram);
    }
    fn blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        f(&mut self.ram);
        f(&mut self.word);
        f(&mut self.buffer);
        f(&mut self.wave);
        f(&mut self.bram);
    }
}

impl CdScalars {
    pub(crate) fn pending_crossing(&self, slot: usize) -> bool {
        self.board.crossings[slot].cycle.phase() == top_bus::RecordPhase::Granted
    }

    pub(crate) fn valid_combined_sub_cut(&self) -> bool {
        use top_bus::RecordPhase::{Effected, Granted, Idle, Posted};
        let cycle = &self.board.cycle;
        let next = self.board.next_sub;
        if cycle.phase() == Idle {
            return true;
        }
        let req = cycle.req();
        if req.request.domain != DomainId::Cd
            || req.request.edge >= next
            || req.request.edge % 4 != 0
            || cycle.target() != 0
        {
            return false;
        }
        let timing = cycle.timing();
        let granted = timing.grant < next && timing.grant % 4 == 0;
        match cycle.phase() {
            Granted => granted && timing.effect.is_none_or(|edge| edge >= next),
            Effected => granted && timing.effect.is_some_and(|edge| edge < next),
            Idle | Posted => true,
        }
    }

    /// Write the values that nothing will read again in their one spelling,
    /// so that the line slices and the serial path save equal states.
    ///
    /// The Sub's Word RAM view and its select are read only while a granted
    /// Word RAM access is in flight. After that the serial path refreshes
    /// them at each Sub cycle and the slices only at the next such access.
    fn settle(&mut self, config: &CdConfig) {
        self.md.settle_cd_boot_rom(config.boot);
        let cycle = &self.board.cycle;
        let req = cycle.req();
        let address = match config.board {
            CdBoard::MegaCd => sub_address::<false>(req.addr),
            CdBoard::SegaPac => sub_address::<true>(req.addr),
        };
        let in_flight = cycle.phase() == top_bus::RecordPhase::Granted
            && matches!(address, 0x80000..=0xdffff)
            && !matches!(req.kind, top_bus::CycleKind::Pin | top_bus::CycleKind::Iack);
        if !in_flight {
            self.board.lines.word_mode = self.board.gate.word;
            self.board.lines.arbitration = None;
        }
    }

    fn capture(
        md: &MdMachine,
        c: &Island,
        config: &CdConfig,
        next_sub: u64,
        dma_latch: u16,
        crossings: &[Crossing; 3],
    ) -> Self {
        CdScalars {
            md: md.seed(),
            cpu: c.cpu_image(),
            pac: c.pac,
            board: BoardScalars {
                inserted: c.inserted,
                stream: c.stream,
                cdc: c.cdc,
                pcm: c.pcm,
                bram_generation: c.bram_generation,
                pcm_input: md.pcm_input(),
                cdda_input: md.cdda_input(),
                cdd: c.cdd,
                drive_epoch: config.drive.0,
                lines: c.lines,
                gate: c.gate,
                cycle: c.cycle,
                next_sub,
                dma_latch,
                crossings: *crossings,
                epoch: config.epoch,
            },
        }
    }
}

impl CdPlayView<'_> {
    fn restore(&mut self, md: &mut MdMachine, s: &CdScalars) {
        self.c.diagnostics.restored();
        *self.frame_cache = None;
        self.c.pac_cache = None;
        md.load_scalars(&s.md);
        self.c.cpu.load_scalars(&s.cpu);
        self.c.lines = s.board.lines;
        self.c.pac = s.pac;
        self.c.cdd = s.board.cdd;
        self.c.inserted = s.board.inserted;
        self.c.cdc = s.board.cdc;
        self.c.pcm = s.board.pcm;
        self.c.bram_generation = s.board.bram_generation;
        md.restore_pcm(s.board.pcm_input, self.config.epoch);
        self.c.stream = s.board.stream;
        md.restore_cdda(s.board.cdda_input, self.config.drive.0);
        self.c.gate = s.board.gate;
        self.c.cycle = s.board.cycle;
        *self.next_sub = s.board.next_sub;
        *self.dma_latch = s.board.dma_latch;
        *self.crossings = s.board.crossings;
    }
}

/// A Mega Drive with a Mega CD.
pub type CdMachine = md::Tower<md::ConsoleSlot, MegaCdUnit, CdConfig>;

/// Borrowed CD island and link records. MD is lent separately, so a caller
/// can run one host window with both this view and another expansion.
pub(crate) struct CdPlayView<'a> {
    c: &'a mut Island,
    dma_latch: &'a mut u16,
    crossings: &'a mut [Crossing; 3],
    next_sub: &'a mut u64,
    frame_cache: &'a mut Option<(u32, Frame)>,
    config: &'a CdConfig,
    poll: Option<play::CommPoll>,
}

impl CdMachine {
    fn describe_cd<W: Put>(w: &mut W, pac: bool) {
        MdMachine::describe_console(w, pac);
        top_state::describe_instance::<M68000, _>(*b"CSUB", w);
        w.put(b"MCD ");
        w.put(&Self::CHUNK);
        Self::VERSION.put(w);
        BoardScalars::describe(w);
    }

    pub(crate) fn split_port(&mut self) -> (&mut MdMachine, CdPlayView<'_>) {
        (&mut self.md, self.expansion.port(&self.config))
    }
}

#[derive(Clone, Copy)]
pub struct CdScalars {
    pub(crate) md: MdScalars,
    cpu: top_m68000::Scalars,
    board: BoardScalars,
    pac: Option<Bridge>,
}
#[derive(Clone, Copy)]
struct BoardScalars {
    bram_generation: u64,
    inserted: Option<u32>,
    stream: Stream,
    cdc: cdc::Cdc,
    pcm: pcm::Pcm,
    pcm_input: top_audio::PcmInput,
    cdda_input: top_audio::PcmInput,
    cdd: cdd::Cdd,
    drive_epoch: Epoch,
    lines: Lines,
    gate: Gate,
    cycle: Transaction,
    next_sub: u64,
    dma_latch: u16,
    crossings: [Crossing; 3],
    epoch: Epoch,
}
pod_struct!(CdScalars {1 => md:MdScalars, 2 => cpu:top_m68000::Scalars, 3 => board:BoardScalars, 4 => pac:Option<Bridge>});
pod_struct!(BoardScalars {1 => lines:Lines, 2 => gate:Gate, 3 => cycle:Transaction, 4 => next_sub:u64, 5 => crossings:[Crossing;3], 6 => epoch:Epoch, 7 => dma_latch:u16, 8 => cdd:cdd::Cdd, 9 => drive_epoch:Epoch,10=>cdc:cdc::Cdc,11=>pcm:pcm::Pcm,12=>stream:Stream,13=>pcm_input:top_audio::PcmInput,14=>bram_generation:u64,15=>cdda_input:top_audio::PcmInput,16=>inserted:Option<u32>});

pub(crate) fn describe(seed: u64) -> u64 {
    top_state::xxh64(seed, b"MdCd-line-slice-v1")
}
const ROWS: usize = crate::Resource::CdSubBus as usize + 1;
const EXACT: ResourceTable = ResourceTable::exact::<6, ROWS>(describe);
pub(crate) const FAST: ResourceTable = ResourceTable {
    touchers: &{
        use crate::Resource;
        let mut rows = [0; ROWS];
        rows[Resource::Main as usize] = 7;
        rows[Resource::Sound as usize] = 3;
        rows[Resource::Bridge as usize] = 3;
        rows[Resource::Board as usize] = 3;
        rows[Resource::Vdp as usize] = 3;
        rows[Resource::CdPrgRam as usize] = 31;
        rows[Resource::Comm as usize] = 31;
        rows[Resource::AdapterControl as usize] = 31;
        rows[Resource::CdWordRam as usize] = 31 | (1 << graphics::MASTER);
        rows[Resource::CdSubBus as usize] = 0x18 | (1 << graphics::MASTER);
        rows
    },
    influencers: [63; 8],
    global: false,
    serial_stream: false,
    audit: false,
    describe,
};
const _: () = assert!(FAST.closed(6) && EXACT.closed(6));
const AUDIT: ResourceTable = ResourceTable {
    global: true,
    audit: true,
    ..FAST
};

impl md::ExpansionSide for MegaCdUnit {
    const SLICES_TIME: bool = true;
}

impl md::Shape for (md::ConsoleSlot, MegaCdUnit) {
    type Machine = CdMachine;
    const SECOND_DOMAIN: Option<DomainId> = Some(DomainId::Cd);

    fn console(machine: &CdMachine) -> &MdMachine {
        &machine.md
    }
    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast => static_table!(FAST),
            TableKind::Exact => static_table!(EXACT),
            TableKind::Audit => static_table!(AUDIT),
        }
    }
    fn reference_bounds(m: &CdMachine, from: Time, target: Time) -> Option<(u64, u64)> {
        m.config.reference_bounds(from, target)
    }
    fn joint_order(m: &CdMachine, a: Time, b: Time) -> Option<Ordering> {
        m.config.joint_order(a, b)
    }
    fn scalar_seed(m: &CdMachine) -> CdScalars {
        let mut scalars = m.expansion.capture(&m.md, &m.config);
        scalars.settle(&m.config);
        scalars
    }
    fn enter<X: Exec>(
        m: &mut CdMachine,
        exec: &mut Execution<'_, X>,
        from: u64,
        target: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        m.expansion.island.frame_cache = None;
        m.advance(exec, from, target)
    }
}

fn observe<const PAC: bool, X: Exec>(
    exec: &mut Execution<'_, X>,
    req: &CycleReq,
    at: Time,
    sampled: u32,
    order: u8,
    word_view: Option<(word::Mode, Port, u16)>,
) {
    let mut events = exec.cd_events();
    if events.observed() {
        let sub_addr = if req.master == sub::SUB {
            sub_address::<PAC>(req.addr)
        } else {
            req.addr & 0xf_ffff
        };
        let storage = if (matches!(req.master, sub::SUB | graphics::MASTER)
            && matches!(sub_addr, 0x80000..=0xdffff))
            || (req.master != sub::SUB
                && req.addr < 0x80_0000
                && matches!(req.addr & 0x3f_ffff, 0x20_0000..=0x3f_ffff))
        {
            crate::Storage::CdWordRam
        } else if sub_addr < 0x80000 && (req.master == sub::SUB || req.addr < 0xa0_0000) {
            crate::Storage::CdPrgRam
        } else {
            crate::Storage::CdRegisters
        };
        let effect = top_bus::Apply {
            source: top_bus::SourceId::Master(req.master),
            class: if req.kind.is_write() {
                top_bus::Class::Change
            } else {
                top_bus::Class::Sample
            },
            at,
            order,
            addr: req.addr,
            written: req.data,
            sampled,
            status: top_bus::CycleStatus::Ok,
        };
        if events.combined() && storage == crate::Storage::CdWordRam {
            if req.master == graphics::MASTER {
                debug_assert!(req.addr >= 0x80000);
                let offset = req.addr as usize - 0x80000;
                if req.kind.is_write() {
                    let [_, _, hi, lo] = req.data.to_be_bytes();
                    events.word_write(&effect, [(offset, hi), (offset + 1, lo)]);
                } else {
                    events.apply(
                        storage,
                        &top_bus::Apply {
                            addr: u32::try_from(offset).unwrap(),
                            ..effect
                        },
                    );
                }
                return;
            }
            if req.kind.is_write()
                && let Some((mode, port, old)) = word_view
            {
                events.word_write(
                    &effect,
                    mode.written_bytes(port, req, old).into_iter().flatten(),
                );
                return;
            }
        }
        events.apply(storage, &effect);
    }
}

impl CdPlayView<'_> {
    /// Latch select, DTACK and the Word RAM view together. Both MD paths
    /// start from their own base timing and price the same target release.
    fn grant<const INLINE: bool>(
        &mut self,
        time: &DomainTimebase,
        req: CycleReq,
        address: u32,
        (mut timing, charged): (Timing, u32),
        before: Option<u64>,
    ) -> Option<Timing> {
        let at = timing.grant;
        let (mut select, mut dtack) = Crossing::for_address(
            time,
            req.master,
            at,
            address,
            self.config.word,
            self.config.boot,
        );
        // Inline admission already excluded an occupied stamp engine.
        if !INLINE
            && self.config.boot.word_ram(address)
            && !self.c.gate.word.main_blocked()
            && let Some(end) = self.c.gate.graphics.occupied_until()
            && select < end
        {
            (select, dtack) =
                Crossing::release_edges(time, req.master, cd(self.config.word.select(end)));
        }
        // A known target release can be priced at grant without a second post.
        if let Some(effect) = timing.effect
            && dtack > effect
        {
            let stretch = dtack - effect;
            timing.effect = Some(dtack);
            timing.end = timing.end.map(|end| end.saturating_add(stretch));
            if let top_bus::SampleAt::At(edge) = timing.sample {
                timing.sample = top_bus::SampleAt::At(edge.saturating_add(stretch));
            }
        }
        if before.is_some_and(|bound| timing.effect.is_none_or(|effect| effect >= bound)) {
            return None;
        }
        let mut cycle = Transaction::posted(req);
        assert!(cycle.grant(0, timing, charged));
        self.crossings[usize::from(req.master)] = Crossing {
            cycle,
            address,
            select,
            dtack,
            word: self.c.gate.word,
        };
        Some(timing)
    }

    fn grant_post(
        &mut self,
        md: &MdMachine,
        time: &DomainTimebase,
        at: u64,
        window: &mut Window,
        (req, address): (CycleReq, u32),
    ) {
        let timing = self
            .grant::<false>(time, req, address, md.cd_timing(&req, at), None)
            .expect("an outer grant has no inline bound");
        window.grant = Some((req, timing));
    }

    #[allow(clippy::too_many_lines)] // Main expansion bus targets and their effect order.
    fn main_effect<const PAC: bool>(
        &mut self,
        crossing: Crossing,
        edge: u64,
        iack: bool,
    ) -> Result<u16, Unknown> {
        let req = CycleReq {
            addr: crossing.address,
            ..*crossing.cycle.req()
        };
        match req.addr {
            0xa1_2000..=0xa1_20ff => {
                let offset = req.addr & 0x3e;
                if matches!(offset, 4 | 8) {
                    return self
                        .c
                        .cdc
                        .register(Port::Main, offset, &req, edge, self.config.strict);
                }
                if self.config.strict
                    && self.c.gate.graphics.active()
                    && req.kind.is_write()
                    && (offset == 0 && req.strobes().1 && req.data & 1 == 0
                        || offset == 2
                            && req.strobes().1
                            && req.data & 2 != 0
                            && !self.c.gate.word.main_blocked())
                {
                    return Err(if offset == 0 {
                        Unknown::GraphicsLatches
                    } else {
                        Unknown::WordRam
                    });
                }
                if self.config.strict
                    && req.kind.is_write()
                    && offset == 0
                    && let Some(reason) = self.c.gate.control_edge(
                        &req,
                        self.c.cycle.pending_effect().is_some(),
                        iack,
                    )
                {
                    return Err(reason);
                }
                let mut req = req;
                if req.kind.is_write() {
                    // The gate sequence sees the original write, including the
                    // final zero that the PAC can suppress on SRES and SBRQ.
                    self.c.gate.main_write(&req, edge);
                    if PAC {
                        req = self.pac_gate_write(req, offset, crossing.cycle.timing().effect);
                    }
                }
                let value = self.c.gate.register(Port::Main, offset, &req, edge)?;
                if req.kind.is_write() && self.c.diagnostics.enabled() {
                    match offset {
                        0 => gate::note_control(&self.c.gate, &mut self.c.diagnostics),
                        2 => gate::note_word_ram(&self.c.gate, &mut self.c.diagnostics),
                        _ => {}
                    }
                }
                Ok(value)
            }
            address if self.config.boot.word_ram(address) => {
                let dma = req.master == crate::MasterSlot::MdVdpDma as u8;
                if self.config.strict
                    && crossing.select
                        != Crossing::release_edges(
                            &DomainTimebase::with_drive(self.config.epoch, self.config.drive),
                            req.master,
                            Time::md(crossing.cycle.timing().grant),
                        )
                        .0
                {
                    return Err(Unknown::Refresh);
                }
                // A view change between grant and effect races the access,
                // including a denied write that RET=1 would have admitted.
                if self.config.strict && (dma || !self.c.gate.word.same_view(crossing.word)) {
                    return Err(Unknown::WordRam);
                }
                if crossing.word.main_blocked() {
                    if self.config.strict && !req.kind.is_write() {
                        return Err(Unknown::WordRam);
                    }
                    return Ok(0);
                }
                let value = crossing.word.access(Port::Main, &req, &mut self.c.word)?;
                Ok(if dma {
                    core::mem::replace(self.dma_latch, value)
                } else {
                    value
                })
            }
            address if address & 0x20000 == 0 => {
                if req.kind.is_write() {
                    Ok(0)
                } else if address & 2 == 0 {
                    if self.config.strict
                        && (self.config.boot == Boot::Cartridge
                            || self.config.bios.word(0x70) != 0xffff)
                    {
                        return Err(Unknown::VectorLane);
                    }
                    // `crates/top-core/src/mcd/mod.rs` §2: strict disc boot is settled when both
                    // vector-high models return the bound ROM word $FFFF.
                    Ok(self.config.bios.word(0x70))
                } else {
                    self.c.gate.register(Port::Main, 6, &req, edge)
                }
            }
            _ => self.c.gate.prg(Port::Main, &req, &mut self.c.ram),
        }
    }

    fn pac_gate_write(&mut self, req: CycleReq, offset: u32, at: Option<u64>) -> CycleReq {
        let pac = self.c.pac.as_mut().expect("Sega PAC extension");
        if offset == 2 && req.strobes().1 && req.data & 2 == 0 {
            pac.word_switch = true;
        }
        if offset != 0 || !pac.word_switch || !self.c.gate.pac_reset_selected(&req) {
            return req;
        }
        // Both runners synchronize CDD to the Main effect before entering here.
        let t = DomainTimebase::with_drive(self.config.epoch, self.config.drive);
        let at = Time::md(at.expect("resolved Main gate effect"));
        let first = self.config.drive.align_up(t, at);
        self.c.cdd = cdd::Cdd::power_pac(first);
        self.c.gate.drive_irq &= !0x10;
        let before = pac.video();
        let levels = pac.levels();
        pac.gate_reset();
        self.c
            .pac_cache
            .get_or_insert_with(Box::default)
            .record_audio(at, levels, pac.levels());
        pac.transport.restart_service(first);
        if before != pac.video() {
            self.c
                .pac_cache
                .get_or_insert_with(Box::default)
                .record_video(at, before, pac.video());
        }
        self.c.stream.next = None;
        *self.frame_cache = None;
        // Keep SBRQ asserted and SRES clear, including if this was a word
        // write with an independent upper-lane interrupt request.
        CycleReq {
            data: req.data | 2,
            ..req
        }
    }

    /// Re-evaluate the stamp and any held Word RAM cycle after the whole
    /// group. On a coincident Sub turn the serial driver drives IPL itself.
    pub(crate) fn finish_crossings<const PAC: bool>(
        &mut self,
        t: &DomainTimebase,
        release: Time,
        blocked_before: bool,
        drive_ipl: bool,
    ) -> Result<(), (Time, crate::RunFault)> {
        if !blocked_before && self.c.gate.word.main_blocked() {
            self.c
                .gate
                .graphics
                .release(t.align_up(&graphics::OSCILLATOR, release));
        }
        self.wake_word::<PAC>(t, release)?;
        if drive_ipl {
            self.c.drive_ipl(t, release);
        }
        Ok(())
    }

    fn wake_word<const PAC: bool>(
        &mut self,
        t: &DomainTimebase,
        release: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        let cycle = &mut self.c.cycle;
        if cycle.phase() != top_bus::RecordPhase::Granted || cycle.timing().end.is_some() {
            return Ok(());
        }
        if self.config.strict && (!self.c.gate.released || self.c.gate.requested) {
            return Err((release, Unknown::WordRam.into()));
        }
        if self
            .c
            .gate
            .word
            .sub_wait(sub_address::<PAC>(cycle.req().addr))
        {
            return Ok(());
        }
        if self.config.strict {
            return Err((release, Unknown::WordRam.into()));
        }
        // The arbiter first sees the release on its own grid. The holder
        // samples the drive strictly later, retaining its original /AS.
        let oscillator = ClockDef {
            period: NonZeroU64::MIN,
            ..CLOCK
        };
        let arb = self.config.word.select(
            t.align_up(&oscillator, release)
                .max(self.c.gate.graphics.occupied_until().unwrap_or(0)),
        );
        let base_end = cycle
            .timing()
            .grant
            .saturating_add(4 * u64::from(cycle.charged()));
        let end = t.align_after(&CLOCK, cd(arb)).max(base_end);
        self.c.lines.arbitration = Some(arb);
        self.c.lines.word_mode = self.c.gate.word;
        assert!(cycle.resolve_open(end, end, top_bus::SampleAt::None));
        Ok(())
    }
}

impl md::CdPort<'_, '_, false> {
    /// Resolve a post only after the MD runtime has returned its host borrow.
    pub(crate) fn grant_serial<X: Exec>(
        &mut self,
        md: &MdMachine,
        exec: &mut Execution<'_, X>,
        at: u64,
        post: (CycleReq, u32),
    ) {
        #[cfg(not(feature = "serial-measurement"))]
        let _ = exec;
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            exec.exec
                .cd_measurement(Time::md(at), crate::measurement::CdWork::MainPost);
        }
        let time = self.cd.config.timebase();
        self.cd.grant_post(md, &time, at, self.window, post);
    }
}

impl CdMachine {
    fn main_window<const PAC: bool, X: Exec>(
        md: &mut MdMachine,
        exec: &mut Execution<'_, X>,
        mut at: u64,
        mut limit: u64,
        mut port: md::CdPort<'_, '_, false>,
    ) -> u64 {
        loop {
            exec.fault_window(at, limit, |exec, from| {
                at = md.run_cd::<_, false, PAC>(
                    exec,
                    from,
                    md::CdPort::<false> {
                        window: port.window,
                        cd: port.cd,
                    },
                );
            });
            let Some(request) = port.window.post.take() else {
                return at;
            };
            port.grant_serial(md, exec, at, request);
            limit = at + 1;
        }
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    fn settle<const PAC: bool, X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        t: &DomainTimebase,
        at: Time,
        md_at: u64,
        sub_due: bool,
        main_due: bool,
        window: &mut Window,
    ) -> Result<(), (Time, crate::RunFault)> {
        let (md, mut cd) = self.split_port();
        cd.settle::<PAC, _>(md, exec, t, at, md_at, sub_due, main_due, window)
    }
    fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        md_at: u64,
        target: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        match self.config.board {
            CdBoard::MegaCd => self.advance_board::<false, _>(exec, md_at, target),
            CdBoard::SegaPac => self.advance_board::<true, _>(exec, md_at, target),
        }
    }

    fn advance_board<const PAC: bool, X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        md_at: u64,
        target: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        if !self.config.strict
            && !exec.exact()
            && !X::OBSERVED
            && !X::STEPPED
            && !X::COUNTED
            && !exec.audit()
        {
            #[cfg(feature = "serial-measurement")]
            let measure = X::MEASURE;
            #[cfg(not(feature = "serial-measurement"))]
            let measure = false;
            if !measure {
                return self.advance_play::<PAC, _>(exec, md_at, target);
            }
        }
        self.publish_pending_cdda(exec);
        let (md, mut port) = self.split_port();
        if PAC {
            md.set_defer_cd_mix(true);
        }
        let result =
            port.advance_serial::<PAC, _>(md, exec, md_at, target, Self::main_window::<PAC, _>);
        if PAC {
            md.set_defer_cd_mix(false);
        }
        result
    }
    fn publish_pending_cdda<X: Exec>(&mut self, exec: &mut Execution<X>) {
        if let Some(at) = self.expansion.island.pending_cdda_mute.take() {
            self.split_port().1.publish_cdda_at(exec, at);
        }
    }
}

impl CdPlayView<'_> {
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)] // Resolve both ports in rank order at one instant.
    fn settle<const PAC: bool, X: Exec>(
        &mut self,
        md: &mut MdMachine,
        exec: &mut Execution<'_, X>,
        t: &DomainTimebase,
        at: Time,
        md_at: u64,
        sub_due: bool,
        main_due: bool,
        window: &mut Window,
    ) -> Result<(), (Time, crate::RunFault)> {
        let cdda_before = self.c.stream.held;
        let owned = self.c.gate.word.main_blocked();
        let sub_effect = sub_due && self.c.cycle.pending_effect() == Some(at.edge);
        let sub_req = *self.c.cycle.req();
        let sub_rank = crate::Md::master_rank(md, sub::SUB);
        let mut sub_change =
            sub_effect && (sub_req.kind.is_write() || sub_req.kind == top_bus::CycleKind::Iack);
        if sub_effect && !sub_change {
            self.c
                .effect::<PAC, _>(exec, at.edge, self.config.strict, sub_rank, self.config)
                .map_err(|why| (at, why.into()))?;
        }
        if self.config.strict
            && sub_effect
            && self.c.gate.deadline() == Some(at.edge)
            && (sub_req.kind == top_bus::CycleKind::Iack
                || matches!(sub_address::<PAC>(sub_req.addr), 0xf8030..=0xf8033))
        {
            return Err((at, Unknown::TimerPhase.into()));
        }
        let md_time = Time::md(md_at);
        for write in [false, true] {
            if write && sub_change && md.reverse_rank() {
                self.c
                    .effect::<PAC, _>(exec, at.edge, self.config.strict, sub_rank, self.config)
                    .map_err(|why| (at, why.into()))?;
                sub_change = false;
            }
            if !main_due {
                continue;
            }
            for i in 0..3 {
                let cross = self.crossings[i];
                let req = cross.cycle.req();
                if cross.cycle.pending_effect() != Some(md_at) || req.kind.is_write() != write {
                    continue;
                }
                let offset = cross.address & 0x3e;
                if self.config.strict
                    && sub_effect
                    && (0xa1_2000..=0xa1_20ff).contains(&cross.address)
                    && (0x0e..=0x2e).contains(&offset)
                    && (0xf8000..=0xf81ff).contains(&(sub_address::<PAC>(sub_req.addr)))
                    && sub_req.addr & 0x1fe == offset
                    && sub_req.kind.is_write() != write
                {
                    return Err((md_time, Unknown::MailboxRace.into()));
                }
                let oscillator = ClockDef {
                    period: NonZeroU64::MIN,
                    ..CLOCK
                };
                let edge = t.align_after(&oscillator, md_time).saturating_sub(1);

                let cdc = exec.cd_events().cdc_view(&self.c.cdc);
                let value = self
                    .main_effect::<PAC>(
                        cross,
                        edge,
                        sub_effect
                            && sub_req.kind == top_bus::CycleKind::Iack
                            && (sub_req.addr >> 1) & 7 == 2,
                    )
                    .map_err(|why| (md_time, why.into()))?;
                if let Some(before) =
                    cdc.filter(|_| (0xa1_2000..=0xa1_20ff).contains(&cross.address))
                {
                    exec.cd_events().cdc_port(
                        &before,
                        &self.c.cdc,
                        (Port::Main, offset),
                        cross.cycle.req(),
                        md_time,
                    );
                }
                exec.cd_events().crossing(self, &cross, md_at, value);
                observe::<PAC, _>(
                    exec,
                    &CycleReq {
                        addr: cross.address,
                        ..*req
                    },
                    md_time,
                    u32::from(value),
                    crate::Md::master_rank(md, req.master),
                    self.config.boot.word_ram(cross.address).then_some((
                        cross.word,
                        Port::Main,
                        value,
                    )),
                );
                window.effects[i] = Some((*req, value));
                self.crossings[i] = Crossing::idle();
                #[cfg(feature = "serial-measurement")]
                if X::MEASURE {
                    exec.exec
                        .cd_measurement(md_time, crate::measurement::CdWork::Resolver);
                }
            }
        }
        if sub_change {
            self.c
                .effect::<PAC, _>(exec, at.edge, self.config.strict, sub_rank, self.config)
                .map_err(|why| (at, why.into()))?;
        }
        if self.c.stream.held != cdda_before {
            md.change_cdda(at.edge, self.config.epoch, self.c.stream.held);
            self.publish_cdda(exec, self.config.drive.align_up(*t, at));
        }
        let release = if main_due { md_time } else { at };

        self.finish_crossings::<PAC>(t, release, owned, main_due && !sub_due)
    }

    fn step_sub<const PAC: bool, X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        t: &DomainTimebase,
        at: Time,
        port_state: (bool, bool),
    ) -> Result<(), (Time, crate::RunFault)> {
        self.c.gate.tick(at.edge);
        self.c.drive_ipl(t, at);
        // A receiver samples changes strictly after their drive.
        let current = (self.c.gate.released, self.c.gate.requested);
        (self.c.gate.released, self.c.gate.requested) = port_state;
        let stamp_end = self.c.gate.graphics.occupied_until();
        self.c.step::<PAC, _>(t, at.edge, exec, self.config.word);
        if self.config.strict
            && stamp_end.is_some()
            && self.c.cycle.phase() == top_bus::RecordPhase::Granted
            && self.c.cycle.timing().grant == at.edge
            && self
                .c
                .lines
                .arbitration
                .is_some_and(|select| Some(select) >= stamp_end)
        {
            return Err((at, Unknown::WordRam.into()));
        }
        (self.c.gate.released, self.c.gate.requested) = current;
        if self.config.strict
            && self.c.cycle.phase() == top_bus::RecordPhase::Granted
            && self.c.cycle.timing().end.is_none()
            && !self.c.cycle.req().kind.is_write()
        {
            return Err((at, Unknown::WordRam.into()));
        }
        *self.next_sub = self.next_sub.saturating_add(4);
        Ok(())
    }

    fn main_limit<const PAC: bool>(
        &self,
        t: DomainTimebase,
        md_at: u64,
        target: u64,
        window: &Window,
    ) -> u64 {
        let mut limit = t.align_up(&MD, cd(*self.next_sub)).min(target);
        // Publish each native DAC change before the MD window crosses it,
        // so the output box includes its exact fractional hold duration.
        // drive_before is exclusive: a grid tick on the drive edge closes
        // the preceding hold interval. Split at the first MD tick strictly
        // after the drive edge, even between consecutive Sub entries.
        if let Some(edge) = self.drive_deadline::<PAC>() {
            let ceiling = self.config.drive.md_ceiling(edge);
            let equal = self.config.drive.compare(edge, t, Time::md(ceiling)) == Ordering::Equal;
            limit = limit.min(ceiling.saturating_add(u64::from(equal)).max(md_at + 1));
        }
        if let Some(edge) = self.stamp_deadline() {
            limit = limit.min(t.align_up(&MD, cd(edge)));
        }
        for crossing in self.crossings.iter() {
            if let Some(effect) = crossing.cycle.pending_effect() {
                limit = limit.min(effect);
            }
        }
        if window.effects.iter().any(Option::is_some) {
            limit = md_at + 1;
        }
        limit
    }

    /// The resolver owns CD time. Only the supplied window may run MD.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn advance_serial<const PAC: bool, X: Exec>(
        &mut self,
        md: &mut MdMachine,
        exec: &mut Execution<'_, X>,
        mut md_at: u64,
        target: Time,
        mut run: impl FnMut(
            &mut MdMachine,
            &mut Execution<'_, X>,
            u64,
            u64,
            md::CdPort<'_, '_, false>,
        ) -> u64,
    ) -> Result<(), (Time, crate::RunFault)> {
        let t = self.config.timebase();
        let cd_limit = t.align_up(&CLOCK, target);
        let mut window = Window::default();
        loop {
            let stamp = self
                .stamp_deadline()
                .filter(|&edge| t.cmp(cd(edge), target).is_lt());
            let stamp_md = stamp.map_or(u64::MAX, |edge| t.align_up(&MD, cd(edge)));
            if *self.next_sub >= cd_limit && md_at >= exec.target && stamp.is_none() {
                break;
            }
            if !exec.exact() && self.c.gate.drive_irq == 0 && self.c.can_skip() {
                let skip_pcm = !X::OBSERVED && self.c.pcm.quiescent() && md.pcm_input().quiescent();
                let deadline = self
                    .c
                    .gate
                    .deadline()
                    .into_iter()
                    .chain(self.c.cdc.next)
                    .chain(self.c.cdc.grant)
                    .chain((!skip_pcm).then_some(self.c.pcm.next))
                    .min()
                    .unwrap_or(u64::MAX);
                let limit = self
                    .crossings
                    .iter()
                    .filter_map(|c| c.cycle.pending_effect())
                    .min()
                    .unwrap_or(u64::MAX)
                    .min(t.align_up(&MD, cd(deadline)))
                    // Leave the last MD tick before a drive deadline to the
                    // resolver; a Sub sampling edge can lie inside that tick.
                    .min(self.drive_deadline::<PAC>().map_or(u64::MAX, |edge| {
                        self.config.drive.md_ceiling(edge).saturating_sub(1)
                    }))
                    .min(stamp_md)
                    .min(exec.target);
                if md_at < limit {
                    md_at = run(
                        md,
                        exec,
                        md_at,
                        limit,
                        md::CdPort {
                            window: &mut window,
                            cd: self,
                        },
                    );
                    if exec.device_stop.is_some() {
                        break;
                    }
                    let to = t
                        .align_up(&CLOCK, Time::md(md_at))
                        .min(cd_limit)
                        .min(deadline)
                        .min(stamp.map_or(u64::MAX, |edge| t.align_up(&CLOCK, cd(edge))));
                    self.skip_sub_to(md, &t, to, skip_pcm);
                    continue;
                }
            }
            let at = cd(stamp.map_or(*self.next_sub, |edge| edge.min(*self.next_sub)));
            #[cfg(feature = "serial-measurement")]
            if X::MEASURE {
                exec.exec
                    .cd_measurement(at, crate::measurement::CdWork::Compare);
            }
            let ordering = t.cmp(at, Time::md(md_at));
            let cd_due = ordering != Ordering::Greater;
            let sub_due = *self.next_sub < cd_limit && *self.next_sub == at.edge && cd_due;
            let stamp_due = stamp == Some(at.edge) && cd_due;
            let main_due = md_at < exec.target && ordering != Ordering::Less;
            let instant = if main_due { Time::md(md_at) } else { at };
            self.drive_before::<PAC, _>(md, exec, t, instant)?;
            let sub_access = self.c.cycle.pending_effect() == Some(at.edge);
            let port_state = self.settle_pcm::<PAC, _>(
                md,
                exec,
                &t,
                at,
                (md_at, sub_due, main_due),
                &mut window,
            )?;
            if sub_due {
                self.dma_tick::<PAC, _>(md, exec, at.edge, sub_access, stamp_due)
                    .map_err(|why| (at, why.into()))?;
            }
            if stamp_due && self.c.gate.graphics.occupied_until() == Some(at.edge) {
                self.stamp_effect(md, exec, at.edge)
                    .map_err(|why| (at, why.into()))?;
                self.c.drive_ipl(&t, at);
            }
            // A fresh start ties with a fresh Sub select after all effects.
            if (!sub_due && stamp_due) || (sub_due && md.reverse_rank()) {
                self.stamp_start::<PAC, _>(exec, &t, at.edge)
                    .map_err(|why| (at, why.into()))?;
            }
            if sub_due {
                self.step_sub::<PAC, _>(exec, &t, at, port_state)?;
            }
            if sub_due && !md.reverse_rank() {
                self.stamp_start::<PAC, _>(exec, &t, at.edge)
                    .map_err(|why| (at, why.into()))?;
            }
            if main_due {
                let limit = self.main_limit::<PAC>(t, md_at, exec.target, &window);
                md_at = run(
                    md,
                    exec,
                    md_at,
                    limit,
                    md::CdPort {
                        window: &mut window,
                        cd: self,
                    },
                );
                if exec.device_stop.is_some() {
                    break;
                }
            }
        }
        if exec.device_stop.is_none() {
            self.drive_before::<PAC, _>(md, exec, t, target)?;
        }
        Ok(())
    }
    fn skip_sub_to(&mut self, md: &mut MdMachine, t: &DomainTimebase, to: u64, skip_pcm: bool) {
        if to > *self.next_sub {
            self.c.skip(t, to - 4);
            *self.next_sub = to;
            if skip_pcm && self.c.pcm.next < to {
                // Off frames only advance the frame/cursor clocks. The
                // MD window already integrated zero, so reconstruct
                // the last publication without visiting each frame.
                self.c.pcm.next = to.next_multiple_of(pcm::FRAME_EDGES);
                md.skip_silent_pcm(self.c.pcm.next - pcm::FRAME_EDGES, self.config.epoch);
            }
        }
    }

    fn settle_pcm<const PAC: bool, X: Exec>(
        &mut self,
        md: &mut MdMachine,
        exec: &mut Execution<X>,
        t: &DomainTimebase,
        at: Time,
        due: (u64, bool, bool),
        window: &mut Window,
    ) -> Result<(bool, bool), (Time, crate::RunFault)> {
        let (md_at, sub_due, main_due) = due;
        if sub_due && self.c.pcm.next == at.edge {
            self.pcm_frame(md, exec, at);
        }
        let port_state = (self.c.gate.released, self.c.gate.requested);
        let pcm_before = self.c.pcm.held;
        self.settle::<PAC, _>(md, exec, t, at, md_at, sub_due, main_due, window)?;
        // RES0 can silence the held DAC between frame edges.
        if sub_due && self.c.pcm.held != pcm_before {
            self.publish_pcm(md, exec, at);
        }
        Ok(port_state)
    }

    fn publish_pcm<X: Exec>(&mut self, md: &mut MdMachine, exec: &mut Execution<X>, at: Time) {
        md.change_pcm(at.edge, self.config.epoch, self.c.pcm.held);
        if let Some(observer) = exec.exec.observer() {
            top_bus::Observer::audio_stem(
                observer,
                top_bus::AudioStem::McdPcm,
                at,
                self.c.pcm.held,
            );
        }
    }
    fn pcm_frame<X: Exec>(&mut self, md: &mut MdMachine, exec: &mut Execution<X>, at: Time) {
        let fetches = self.c.pcm.frame(&self.c.wave);
        self.publish_pcm(md, exec, at);
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            exec.exec
                .cd_measurement(at, crate::measurement::CdWork::PcmFrame);
            for _ in 0..fetches {
                exec.exec
                    .cd_measurement(at, crate::measurement::CdWork::PcmFetch);
            }
        }
        #[cfg(not(feature = "serial-measurement"))]
        let _ = fetches;
    }

    fn dma_tick<const PAC: bool, X: Exec>(
        &mut self,
        md: &mut MdMachine,
        exec: &mut Execution<X>,
        edge: u64,
        sub_access: bool,
        stamp_due: bool,
    ) -> Result<(), Unknown> {
        use cdc::Beat;
        if self.c.cdc.grant == Some(edge) {
            let dest = self.c.cdc.destination();
            let addr = sub_address::<PAC>(self.c.cycle.req().addr);
            let stamp_busy =
                dest == 7 && (stamp_due || self.c.gate.graphics.occupied_until().is_some());
            if stamp_busy && self.config.strict {
                return Err(Unknown::CdcDma);
            }
            let denied = match dest {
                5 => self.c.gate.granted || sub_access && addr < 0x80000,
                7 => {
                    stamp_busy
                        || self.c.gate.word.dma_address(0).is_none()
                        || self.config.word.select(edge) != edge
                        || sub_access && (0x80000..0xe0000).contains(&addr)
                }
                4 => {
                    sub_access
                        && (0xf0000..0xf8000).contains(&addr)
                        && (addr >> 1) & 0x1fff >= 0x1000
                }
                _ => unreachable!(),
            };
            if denied {
                #[cfg(feature = "serial-measurement")]
                if X::MEASURE {
                    exec.exec
                        .cd_measurement(cd(edge), crate::measurement::CdWork::CdcWait);
                }

                self.c.cdc.grant = edge.checked_add(4);
            } else {
                #[cfg(feature = "serial-measurement")]
                if X::MEASURE {
                    exec.exec
                        .cd_measurement(cd(edge), crate::measurement::CdWork::CdcEffect);
                }
                let (storage, address, data) = match self.c.cdc.commit() {
                    Beat::Prg(a, w) => {
                        assert!(self.c.ram.set16(a, w));
                        (crate::Storage::CdPrgRam, a, w)
                    }
                    Beat::Word(a, w) => {
                        let p = self.c.gate.word.dma_address(a).unwrap();
                        assert!(self.c.word.set16(p, w));
                        (crate::Storage::CdWordRam, p, w)
                    }
                    Beat::Pcm(a, b) => {
                        let p = usize::from(self.c.pcm.bank) * 4096 + a;
                        assert!(self.c.wave.set(p, b));
                        #[cfg(feature = "serial-measurement")]
                        if X::MEASURE {
                            exec.exec
                                .cd_measurement(cd(edge), crate::measurement::CdWork::PcmDma);
                        }
                        (crate::Storage::CdWaveRam, p, u16::from(b))
                    }
                };
                let mut events = exec.cd_events();
                events.device_beat(CDC_DMA);
                if events.observed() {
                    let effect = top_bus::Apply {
                        source: top_bus::SourceId::Master(CDC_DMA),
                        class: top_bus::Class::Change,
                        at: cd(edge),
                        order: crate::Md::master_rank(md, CDC_DMA),
                        addr: u32::try_from(address).unwrap(),
                        written: u32::from(data),
                        sampled: 0,
                        status: top_bus::CycleStatus::Ok,
                    };
                    events.cdc_apply(self.c.gate.word, storage, &effect);
                }
            }
        }
        if self.c.cdc.next == Some(edge) {
            if self.c.cdc.grant.is_some() {
                self.c.cdc.next = edge.checked_add(4);
                return Ok(());
            }
            let irq = self.c.cdc.irq();

            #[cfg(feature = "serial-measurement")]
            if X::MEASURE {
                exec.exec
                    .cd_measurement(cd(edge), crate::measurement::CdWork::CdcStrobe);
            }
            let before = exec.cd_events().cdc_view(&self.c.cdc);
            self.c.cdc.strobe(edge, &self.c.buffer);
            if let Some(before) = before {
                exec.cd_events().cdc_strobe(&before, &self.c.cdc, edge);
            }
            if !irq && self.c.cdc.irq() {
                self.c.gate.drive_irq |= 32;
            }
        }
        Ok(())
    }
    fn drive_deadline<const PAC: bool>(&self) -> Option<u64> {
        let deadline = if PAC {
            self.c.pac.as_ref().and_then(Bridge::deadline)
        } else {
            self.c.cdd.deadline()
        };
        deadline
            .into_iter()
            .chain(self.c.stream.next)
            .chain(self.c.stream.fade)
            .chain(self.c.cdc.valid_until)
            .min()
    }
    fn acquire_frame(&mut self, pos: u32) -> Result<(), MediaFault> {
        if self
            .frame_cache
            .as_ref()
            .is_none_or(|(frame, _)| *frame != pos)
        {
            let mut frame = Frame::default();
            self.config.media(self.c.inserted).read(pos, &mut frame)?;
            *self.frame_cache = Some((pos, frame));
        }
        Ok(())
    }
    fn stream_tick(&mut self, md: &mut MdMachine, edge: u64) -> Result<(), Unknown> {
        let stream = &mut self.c.stream;
        let raw = &self
            .frame_cache
            .as_ref()
            .expect("frame acquired before drive edge")
            .1
            .raw;
        let i = usize::from(stream.index);
        let (count, spacing) = if stream.audio {
            let code = stream.gain;
            let gain = i32::from(if code < 4 { code } else { code & !3 });
            let sample = core::array::from_fn(|ch| {
                let j = 4 * i + 2 * ch;
                let v = i32::from(i16::from_le_bytes([raw[j], raw[j + 1]]));
                i16::try_from(v * gain / 1024).expect("gain is at most unity")
            });
            stream.held = sample;
            md.change_cdda(edge, self.config.drive.0, sample);
            (588, DriveClock::SAMPLE_EDGES)
        } else {
            self.c.cdc.check_mode(i, raw[15])?;
            let was = self.c.cdc.irq();
            self.c.cdc.incoming(i, raw, &mut self.c.buffer, edge);
            if matches!(i, 0 | 2351) && self.c.diagnostics.enabled() {
                self.c
                    .cdc
                    .diagnostic_sector(&mut self.c.diagnostics, i, stream.pos, raw);
            }
            if !was && self.c.cdc.irq() {
                self.c.gate.drive_irq |= 32;
            }
            (2352, DriveClock::SAMPLE_EDGES / 4)
        };
        stream.index += 1;
        stream.next = if stream.index < count {
            edge.checked_add(spacing)
        } else {
            None
        };
        Ok(())
    }
    fn publish_cdda<X: Exec>(&self, exec: &mut Execution<X>, edge: u64) {
        self.publish_cdda_at(exec, Time::drive(edge));
    }
    fn publish_cdda_at<X: Exec>(&self, exec: &mut Execution<X>, at: Time) {
        if let Some(observer) = exec.exec.observer() {
            top_bus::Observer::audio_stem(
                observer,
                top_bus::AudioStem::McdCdda,
                at,
                self.c.stream.held,
            );
        }
    }

    #[allow(clippy::too_many_lines)] // Preserve the ordinary drive loop and dispatch PAC separately.
    fn drive_before<const PAC: bool, X: Exec>(
        &mut self,
        md: &mut MdMachine,
        exec: &mut Execution<X>,
        t: DomainTimebase,
        cut: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        #[cfg(not(feature = "serial-measurement"))]
        let _ = &exec;
        if PAC {
            self.drive_pac_before(md, &t, cut)?;
            self.join_raster(md, &t, cut);
            md.flush_cd_audio(());
            return Ok(());
        }
        while let Some(edge) = self.drive_deadline::<false>() {
            if self.config.drive.compare(edge, t, cut) != Ordering::Less {
                break;
            }
            let delivery = (self.c.cdd.deadline() == Some(edge))
                .then(|| self.c.cdd.delivery(self.config.media(self.c.inserted)))
                .flatten();
            let needed = if self.c.stream.next == Some(edge) {
                Some(self.c.stream.pos)
            } else {
                delivery
            };
            if let Some(pos) = needed {
                self.acquire_frame(pos)
                    .map_err(|fault| (Time::drive(edge), crate::RunFault::Media(fault)))?;
            }
            if self.c.cdc.valid_until == Some(edge) {
                self.c.cdc.expire();
            }
            if self.c.stream.next == Some(edge) {
                #[cfg(feature = "serial-measurement")]
                if X::MEASURE && self.c.stream.audio {
                    exec.exec.cd_measurement(
                        Time::md(self.config.drive.md_ceiling(edge)),
                        crate::measurement::CdWork::AudioPair,
                    );
                }
                let before = exec.cd_events().cdc_view(&self.c.cdc);
                let byte = (self.c.stream.pos, self.c.stream.index);
                self.stream_tick(md, edge)
                    .map_err(|why| (Time::drive(edge), why.into()))?;
                if let Some((before, (_, frame))) = before.zip(self.frame_cache.as_ref()) {
                    exec.cd_events()
                        .cdc_input(&before, &self.c.cdc, edge, byte, &frame.raw);
                }
                if self.c.stream.audio {
                    self.publish_cdda(exec, edge);
                }
            }
            if self.c.stream.fade == Some(edge) {
                let current = self.c.stream.gain;
                let target = self.c.cdd.gain_target;
                self.c.stream.gain = match current.cmp(&target) {
                    Ordering::Less => current + 1,
                    Ordering::Greater => current - 1,
                    Ordering::Equal => current,
                };
                self.c.stream.fade = if self.c.stream.gain == target {
                    None
                } else {
                    edge.checked_add(DriveClock::SAMPLE_EDGES)
                };
            }
            if self.c.cdd.deadline() != Some(edge) {
                continue;
            }

            #[cfg(feature = "serial-measurement")]
            if X::MEASURE {
                exec.exec.cd_measurement(
                    Time::md(self.config.drive.md_ceiling(edge)),
                    crate::measurement::CdWork::DriveEvent,
                );
            }
            if let Some(pos) = delivery {
                // A stream ending on this edge may have used the prior frame.
                // A late failure is safe: the interval runner restores its
                // provisional state and replays exclusively up to this edge
                // (retain_fault_prefix), undoing stream/fader effects above.
                self.acquire_frame(pos)
                    .map_err(|fault| (Time::drive(edge), crate::RunFault::Media(fault)))?;
                let sector = &self.frame_cache.as_ref().expect("acquired delivery").1;
                if self.config.strict {
                    return Err((Time::drive(edge), Unknown::Subcode.into()));
                }

                #[cfg(feature = "serial-measurement")]
                if X::MEASURE {
                    exec.exec.cd_measurement(
                        Time::md(self.config.drive.md_ceiling(edge)),
                        crate::measurement::CdWork::Sector,
                    );
                }
                self.c.gate.publish_subcode(&sector.subcode);
                self.c.stream.pos = pos;
                self.c.stream.next = Some(edge);
                self.c.stream.index = 0;
            }
            let irq = self
                .c
                .cdd
                .tick_diagnostic(self.config.media(self.c.inserted), &mut self.c.diagnostics)
                .map_err(|why| (Time::drive(edge), why.into()))?;
            if delivery.is_some() {
                self.c.stream.audio = self.c.cdd.audio;
            }
            if !self.c.cdd.audio && self.c.stream.held != [0; 2] {
                self.c.stream.held = [0; 2];
                md.change_cdda(edge, self.config.drive.0, [0; 2]);
                self.publish_cdda(exec, edge);
            }
            if self.c.stream.audio && !self.c.cdd.audio || matches!(self.c.cdd.state, 5 | 9 | 11) {
                self.c.stream.next = None;
            }
            self.c.gate.drive_irq |= u8::from(irq) << 4;
        }
        Ok(())
    }
}

impl crate::DiagnosticMachine for CdMachine {
    fn set_diagnostics(&mut self, enabled: bool) {
        self.md.set_diagnostics(enabled);
        self.expansion.island.c.diagnostics.enable(enabled);
        if enabled {
            gate::note_word_ram(
                &self.expansion.island.c.gate,
                &mut self.expansion.island.c.diagnostics,
            );
            self.expansion
                .island
                .c
                .cdd
                .note_fader(&mut self.expansion.island.c.diagnostics);
        }
    }

    fn suspend_diagnostics(&mut self, suspended: bool) {
        self.md.suspend_diagnostics(suspended);
        self.expansion.island.c.diagnostics.suspend(suspended);
    }

    fn drain_diagnostics(&mut self, sink: &mut dyn FnMut(crate::DiagnosticEvent)) -> u64 {
        if self.expansion.island.c.diagnostics.enabled() {
            self.expansion.island.c.cdd.note_drive(
                self.config.media(self.expansion.island.c.inserted),
                &mut self.expansion.island.c.diagnostics,
            );
            self.expansion
                .island
                .c
                .cdd
                .note_fader(&mut self.expansion.island.c.diagnostics);
            gate::note_word_ram(
                &self.expansion.island.c.gate,
                &mut self.expansion.island.c.diagnostics,
            );
            gate::note_control(
                &self.expansion.island.c.gate,
                &mut self.expansion.island.c.diagnostics,
            );
        }
        self.expansion
            .island
            .c
            .diagnostics
            .drain(sink)
            .saturating_add(self.md.drain_diagnostics(sink))
    }

    fn diagnostic_drive(&self) -> Option<crate::DriveStatus> {
        Some(
            self.expansion
                .island
                .c
                .cdd
                .diagnostic_status(self.config.media(self.expansion.island.c.inserted)),
        )
    }
}

impl Stateful for CdMachine {
    type Scalars = CdScalars;
    type Config = CdConfig;
    const CHUNK: [u8; 4] = *b"MCD ";
    const VERSION: u16 = 18;
    fn config(&self) -> &CdConfig {
        &self.config
    }
    fn save_scalars(&self, out: &mut CdScalars) {
        *out = MdCd::scalar_seed(self);
    }
    fn load_scalars(&mut self, s: &CdScalars) {
        self.expansion.island.pending_cdda_mute = None;
        let (md, mut port) = self.split_port();
        port.restore(md, s);
    }
    #[allow(clippy::too_many_lines)] // Validate every device and in-flight transaction before restore.
    fn validate(s: &CdScalars, config: &CdConfig) -> Result<(), StateError> {
        let time = config.timebase();
        // IPL may be driven on either CPU grid. Idle receipts also carry
        // the default MD tag. Drive edges are valid for cuts, outside pin state.
        let valid_pin_time =
            |at: Time| matches!(at.domain, DomainId::Md | DomainId::Cd) && time.is_live(at);
        if s.pac.is_some() != (config.board == CdBoard::SegaPac)
            || s.pac.is_some_and(|pac| {
                !pac.valid(&config.sides, s.board.inserted)
                    || pac
                        .sound
                        .inputs
                        .iter()
                        .zip(pac.levels())
                        .any(|(input, held)| {
                            input.held() != held
                                || !input.valid_clocks(config.drive.0, Some(config.epoch))
                                || !s.md.pcm_input_valid(input, config.drive.0, &config.md)
                        })
                    || pac.transport.delivery_side.is_some() != s.board.stream.next.is_some()
                    || s.board.stream.audio
                    || pac.transport.delivery_side.is_some_and(|side| {
                        !config
                            .media(Some(side))
                            .tracks()
                            .iter()
                            .rev()
                            .find(|track| track.start <= s.board.stream.pos)
                            .is_some_and(|track| track.data)
                    })
            })
            || s.board
                .inserted
                .is_some_and(|i| i as usize >= config.discs.len())
            || config.media(s.board.inserted).tracks().is_empty()
                && (!s.board.cdd.valid_without_disc()
                    || s.board.stream.next.is_some()
                    || s.board.stream.held != [0; 2])
            || !s
                .board
                .cdda_input
                .valid_clocks(config.drive.0, Some(config.epoch))
            || !s.board.pcm_input.valid_clocks(config.epoch, None)
            || s.board.cdda_input.held() != s.board.stream.held
            || !s
                .md
                .pcm_input_valid(&s.board.cdda_input, config.drive.0, &config.md)
            || s.board.pcm_input.held() != s.board.pcm.held
            || !s
                .md
                .pcm_input_valid(&s.board.pcm_input, config.epoch, &config.md)
            || !s.board.cdc.valid(s.board.next_sub)
            || !s.board.pcm.valid(s.board.next_sub)
            || s.board
                .stream
                .fade
                .is_some_and(|e| e % DriveClock::SAMPLE_EDGES != 0)
            || s.board.stream.gain > 1024
            || s.board.stream.next.is_some()
                && (!config
                    .media(s.board.inserted)
                    .contains_frame(s.board.stream.pos)
                    || s.board.stream.index >= if s.board.stream.audio { 588 } else { 2352 })
            || !s.board.cdd.valid()
            || s.board.drive_epoch != config.drive.0
            || !s.board.gate.valid(s.board.next_sub)
            || config.epoch != s.board.epoch
            || s.board.next_sub % 4 != 0
            || s.cpu.in_reset() != s.board.lines.awaiting_release
            || !s.board.cycle.is_valid()
            || !valid_pin_time(s.board.lines.ipl_time())
            || !valid_pin_time(s.board.cycle.req().request)
        {
            return Err(StateError::InvalidScalar);
        }
        let cycle = &s.board.cycle;
        if cycle.phase() == top_bus::RecordPhase::Granted {
            let timing = cycle.timing();
            let addr = cycle.req().addr;
            let wait = match config.board {
                CdBoard::MegaCd => s.board.lines.word_mode.sub_wait(sub_address::<false>(addr)),
                CdBoard::SegaPac => s.board.lines.word_mode.sub_wait(sub_address::<true>(addr)),
            };
            if timing.end.is_none() && (!wait || s.board.lines.arbitration.is_some()) {
                return Err(StateError::InvalidScalar);
            }
            if let Some(select) = s.board.lines.arbitration
                && (select < timing.grant
                    || timing.effect.is_none_or(|edge| edge <= select)
                    || config.word.select(select) != select)
            {
                return Err(StateError::InvalidScalar);
            }
        }
        MdMachine::validate(&s.md, &config.md)?;
        M68000::validate(&s.cpu, &CONFIG)?;
        M68000::validate_transaction(&s.cpu, CONFIG, &s.board.cycle, s.board.lines.decided)?;
        for (i, cross) in s.board.crossings.iter().enumerate() {
            let edges = if cross.cycle.phase() == top_bus::RecordPhase::Idle {
                (0, 0)
            } else {
                Crossing::for_address(
                    &time,
                    cross.cycle.req().master,
                    cross.cycle.timing().grant,
                    cross.address,
                    config.word,
                    config.boot,
                )
            };
            let stamp_stretch = config.boot.word_ram(cross.address)
                && !cross.word.main_blocked()
                && cross.select > edges.0
                && config.word.select(cross.select) == cross.select
                && Crossing::release_edges(&time, cross.cycle.req().master, cd(cross.select))
                    == (cross.select, cross.dtack);
            if ((cross.select, cross.dtack) != edges && !stamp_stretch)
                || cross
                    .cycle
                    .pending_effect()
                    .is_some_and(|e| e < cross.dtack)
            {
                return Err(StateError::InvalidScalar);
            }

            if !cross.cycle.is_valid()
                || !s.md.matches_cd(i, cross.address, &cross.cycle, config.boot)
            {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }
    fn validate_cut(s: &CdScalars, config: &CdConfig, cut: Time) -> Result<(), StateError> {
        if config.board == CdBoard::SegaPac {
            <Self as top_state::file::FileMachine>::validate_image(s, config, cut)
        } else if config.timebase().is_live(cut) {
            Self::validate(s, config)
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.md.blocks(&mut f);
        self.expansion.island.c.blocks(f);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.md.blocks_mut(&mut f);
        self.expansion.island.c.blocks_mut(f);
    }
    fn describe_instances<W: Put>(w: &mut W) {
        Self::describe_cd(w, false);
    }
    fn describe_positional<W: Put>(&self, w: &mut W) {
        let pac = self.config.board == CdBoard::SegaPac;
        Self::describe_cd(w, pac);
        if pac {
            w.put(&Bridge::TAG);
            w.put(&Bridge::TAG);
            Bridge::VERSION.put(w);
            Bridge::describe(w);
        }
    }

    fn positional_scalar_len(&self) -> usize {
        top_m68000::Scalars::WIRE_LEN
            + BoardScalars::WIRE_LEN
            + if self.config.board == CdBoard::SegaPac {
                MdScalars::PAC_LEN + Bridge::WIRE_LEN
            } else {
                MdScalars::WIRE_LEN
            }
    }

    fn put_positional<W: Put>(&self, s: &CdScalars, w: &mut W) {
        if self.config.board == CdBoard::SegaPac {
            s.md.put_pac(w);
        } else {
            s.md.put(w);
        }
        s.cpu.put(w);
        s.board.put(w);
        if let Some(pac) = s.pac {
            pac.put(w);
        }
    }

    fn get_positional<R: top_state::Get>(
        &self,
        s: &mut CdScalars,
        r: &mut R,
    ) -> Result<(), StateError> {
        if self.config.board == CdBoard::SegaPac {
            s.md.get_pac(r)?;
        } else {
            s.md.get(r)?;
        }
        s.cpu.get(r)?;
        s.board.get(r)?;
        s.pac = if self.config.board == CdBoard::SegaPac {
            let mut pac = Bridge::default();
            pac.get(r)?;
            Some(pac)
        } else {
            None
        };
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &CdScalars, mut f: F) {
        MdMachine::scalar_instances(&s.md, &mut f);
        f(
            *b"CSUB",
            M68000::CHUNK,
            top_state::scalar_hash(*b"CSUB", M68000::CHUNK, &s.cpu),
        );
        f(
            *b"MCD ",
            Self::CHUNK,
            top_state::scalar_hash(*b"MCD ", Self::CHUNK, &s.board),
        );
        if let Some(pac) = s.pac {
            f(
                Bridge::TAG,
                Bridge::TAG,
                top_state::scalar_hash(Bridge::TAG, Bridge::TAG, &pac),
            );
        }
    }
}

impl System<MdCd> {
    #[must_use]
    pub const fn cd_positional_len(&self) -> usize {
        top_state::fixed_size_bound(self.state())
    }
    /// # Errors
    /// Refuses a short buffer or provisional state.
    pub fn encode_cd(
        &self,
        out: &mut [u8],
        scratch: &mut crate::Scratch<CdMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), top_state::Form::Positional, out, scratch)
    }
    /// # Errors
    /// Refuses a mismatched identity, invalid continuation or inconsistent domain cut.
    pub fn decode_cd(
        &mut self,
        input: &[u8],
        scratch: &mut crate::Scratch<CdMachine>,
    ) -> Result<(), StateError> {
        self.access(&crate::md::OWNER_KEY).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                top_state::Form::Positional,
                input,
                scratch,
                <CdMachine as top_state::file::FileMachine>::validate_image,
            )
        })
    }

    /// Deliver the MD raster and audio produced before a domain-qualified cut.
    pub fn run_cd_with_sinks<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut crate::Slot<CdMachine>,
        video: &mut impl crate::av::FrameSink,
        audio: &mut impl crate::av::AudioSink,
    ) -> crate::RunOutcome<<X::Obs as crate::Observer>::Reason>
    where
        X::Obs: crate::Rewind,
    {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.md.stage_output());
        let outcome = self.run_until(exec, target, recovery);
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.md.publish_output(&outcome, video, audio));
        outcome
    }

    /// Same as [`Self::run_cd_with_sinks`], retaining the staging allocation
    /// in the caller's buffer between runs.
    pub fn run_cd_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut crate::Slot<CdMachine>,
        output: &mut crate::MdOutput,
        video: &mut impl crate::av::FrameSink,
        audio: &mut impl crate::av::AudioSink,
    ) -> crate::RunOutcome<<X::Obs as crate::Observer>::Reason>
    where
        X::Obs: crate::Rewind,
    {
        let m = self.machine();
        if let (Some(pac), Some(tracks)) = (&m.expansion.island.c.pac, &mut output.ld) {
            tracks.record(
                self.next_md_tick().edge,
                pac.mix(pac.video(), &m.config.sides),
            );
            tracks.checkpoint();
        } else {
            output.ld = None;
        }
        self.access(&crate::md::OWNER_KEY).with_auxiliary(|m| {
            m.md.begin_output(core::mem::take(output), video.wants_palette());
        });
        let outcome = self.run_until(exec, target, recovery);
        if let Some(mut staging) = self
            .access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.md.publish_output(&outcome, video, audio))
        {
            staging.clear_staging();
            *output = staging;
        }
        outcome
    }

    /// Order instants on the PAC's clock grids. Returns no order for a
    /// timestamp outside the live Sega timeline.
    #[must_use]
    pub fn compare_cd_cuts(&self, a: Time, b: Time) -> Option<core::cmp::Ordering> {
        let config = &self.machine().config;
        let timebase = DomainTimebase::with_drive(config.epoch, config.drive);
        (timebase.is_live(a) && timebase.is_live(b)).then(|| timebase.cmp(a, b))
    }

    /// First MD reference tick at or after the exact machine cut. CD and drive
    /// deadlines can stop execution between two MD ticks.
    #[must_use]
    pub fn next_md_tick(&self) -> Time {
        let config = &self.machine().config;
        Time::md(DomainTimebase::with_drive(config.epoch, config.drive).align_up(&MD, self.cut()))
    }

    #[must_use]
    pub fn predict_field(&self) -> Option<crate::FieldInterval> {
        self.machine().md.predict_field_at(self.next_md_tick().edge)
    }

    #[must_use]
    pub fn field_info(&self, index: u64, interval: crate::FieldInterval) -> crate::av::FieldInfo {
        self.machine().md.field_info_at(index, interval)
    }

    #[must_use]
    pub fn audio_position(&self) -> u64 {
        self.machine().md.audio_position()
    }

    #[must_use]
    pub const fn levels(&self) -> Option<&[crate::av::Level]> {
        None
    }

    #[must_use]
    pub fn video_field_rows(&self, parity: crate::av::Parity) -> (u16, u16) {
        self.machine().md.video_field_rows_at(parity)
    }

    #[must_use]
    pub fn video_columns(&self) -> u8 {
        self.machine().md.video_columns_at()
    }

    #[must_use]
    pub fn video_active_area(&self) -> (core::ops::Range<u16>, u16) {
        self.machine().md.video_active_area_at()
    }

    #[must_use]
    pub fn take_video_hack_firings(&mut self) -> crate::VideoHackFirings {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.md.take_video_hack_firings_at())
    }

    /// Whether the main program looked for a 32X in the last run with video
    /// sinks: it read the identification at `$A130EC-$A130EF`, or it is stuck
    /// on the adapter control register at `$A15100` (single-source decode,
    /// `crates/top-md/src/decode.rs`). A Mega CD has no adapter, so this is
    /// evidence for the host about the program and not machine state.
    #[must_use]
    pub fn take_x32_sought(&mut self) -> bool {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.md.take_x32_sought())
    }

    #[must_use]
    pub fn video_hacks(&self) -> crate::VideoHacks {
        self.machine().md.video_hacks_at()
    }

    /// Passive DSP state for an SVP cartridge on the MD side.
    #[must_use]
    pub fn debug_svp(&self) -> Option<top_svp::Inspection<'_>> {
        self.machine().md.inspect_svp()
    }

    #[must_use]
    pub fn using_svp_cartridge_boot(&self) -> bool {
        self.machine().md.using_svp_cartridge_boot_at()
    }

    #[must_use]
    pub fn multitap_bus(&self) -> (bool, usize) {
        self.machine().md.multitap_bus_at(self.next_md_tick().edge)
    }

    #[must_use]
    pub fn accessory(&self, port: top_io::PortId) -> top_io::Accessory {
        self.machine()
            .md
            .accessory_at(port, self.next_md_tick().edge)
    }

    /// Free keyboard FIFO slots, including pending host events at the cut.
    #[must_use]
    pub fn keyboard_capacity(&self, port: top_io::PortId) -> usize {
        self.machine()
            .md
            .keyboard_capacity_at(port, self.next_md_tick().edge)
    }

    #[must_use]
    pub fn pad_buttons(&self, port: top_io::PortId) -> Option<u16> {
        self.machine()
            .md
            .pad_buttons_at(port, self.next_md_tick().edge)
    }

    /// Identity of the complete Mode 1 configuration used by saves and replay.
    #[must_use]
    pub const fn configuration_fingerprint(&self) -> [u8; 16] {
        self.state().configuration_fingerprint()
    }

    #[must_use]
    pub const fn cd_state_schema(&self) -> u64 {
        self.state().schema_digest()
    }

    /// Canonical disc fingerprint bound by the importer, when present.
    #[must_use]
    pub fn cd_fingerprint(&self) -> Option<[u8; 32]> {
        self.machine()
            .config
            .media(self.machine().expansion.island.c.inserted)
            .fingerprint()
    }

    /// Digest of the ordered disc set, independent of tray state and selected member.
    #[must_use]
    pub fn cd_media_digest(&self) -> [u8; 32] {
        self.machine().config.disc_set_digest
    }

    /// SHA-256 of the cartridge image in the File media manifest.
    /// Stable regardless of whether a Mega CD is attached. Disc boot hashes the
    /// empty cartridge image; the BIOS is bound separately in the machine identity.
    #[must_use]
    pub fn content_hash(&self) -> [u8; 32] {
        self.machine().md.content_hash()
    }

    /// The cartridge, then the TMSS boot ROM and the internal ROM of the SVP
    /// when the console runs one. In disc boot the cartridge is the empty
    /// backing image of the vacant slot.
    #[must_use]
    pub fn mounted_media(&self) -> Vec<crate::MdMedium> {
        self.machine().md.mounted_media()
    }

    #[must_use]
    pub fn md_board(&self) -> Board {
        self.machine().md.md_board()
    }

    /// # Panics
    /// Requires the native MD media slot installed by the Mega CD constructor.
    /// In disc boot this describes the inert, zero-byte native backing used
    /// for the vacant slot; it exposes no cartridge mapper or save hardware.
    #[must_use]
    pub fn cartridge_board(&self) -> crate::cartridge::Board {
        // Mega CD construction accepts only native MD media.
        self.machine()
            .md
            .cartridge_board()
            .expect("Mega CD mounts a native MD cartridge")
    }

    #[must_use]
    pub fn md_options(&self) -> MdOptions {
        self.machine().md.md_options()
    }

    #[must_use]
    pub fn cd_bios_identity(&self) -> CdBiosIdentity {
        self.machine().config.bios.identity()
    }

    /// Playable profile identifier when running the non-strict physical Mega CD
    /// profile; `None` when running strict diagnostics.
    #[must_use]
    pub const fn cd_profile(&self) -> Option<&'static str> {
        if self.machine().config.strict {
            None
        } else {
            Some(self.machine().config.profile())
        }
    }

    #[must_use]
    pub fn work_ram(&self) -> &[u8] {
        self.machine().md.work_ram()
    }

    #[must_use]
    pub fn sound_ram(&self) -> &[u8] {
        self.machine().md.sound_ram()
    }

    /// Edit physical Sub PRG RAM at the current cut, bypassing gate-array write protection.
    ///
    /// # Errors
    /// Refuses a provisional cut, invalid range or incompatible in-flight instruction.
    pub fn debug_write_prg_ram(
        &mut self,
        address: usize,
        bytes: &[u8],
    ) -> Result<bool, crate::DebugWriteMemoryError> {
        crate::mcd::write_prg(
            self,
            address,
            bytes,
            Self::debug_ram_byte,
            Self::debug_cpu_byte,
        )
    }

    /// Read-only view of the 512 KiB Sub-CPU PRG RAM in native big-endian byte order.
    #[must_use]
    pub fn cd_prg_ram(&self) -> &[u8] {
        self.machine().expansion.island.c.ram.bytes()
    }

    /// Side-effect-free read of the lower 128 KiB Main-CPU Word RAM window
    /// (`$200000..$21FFFF`) in native big-endian byte order.
    ///
    /// In 2M mode, returns physical bytes `0..0x20000` regardless of whether
    /// Main or Sub currently holds 2M ownership; in 1M mode, returns the active
    /// 128 KiB Main-CPU bank selected by `RET`.
    #[must_use]
    pub fn cd_main_word_ram_byte(&self, offset: u32) -> Option<u8> {
        self.machine()
            .expansion
            .island
            .c
            .gate
            .word
            .peek_main_window(offset, &self.machine().expansion.island.c.word)
    }

    #[must_use]
    pub fn main_registers(&self) -> top_m68000::Registers {
        self.machine().md.main_registers()
    }

    #[must_use]
    pub fn sound_registers(&self) -> top_z80::Registers {
        self.machine().md.sound_registers()
    }

    /// # Panics
    /// Requires the native MD media slot installed by the Mega CD constructor.
    /// In disc boot this describes the inert, zero-byte native backing used
    /// for the vacant slot; it exposes no cartridge mapper or save hardware.
    #[must_use]
    pub fn export_save(&self) -> &[u8] {
        // Mega CD construction accepts only native MD media.
        self.machine()
            .md
            .export_save()
            .expect("Mega CD mounts a native MD cartridge")
    }

    /// Import the cartridge PCB's persistent save image.
    ///
    /// # Errors
    /// Refuses an image whose length differs from the selected save device.
    pub fn import_save(&mut self, bytes: &[u8]) -> Result<(), crate::EditError<CartError>> {
        self.access(&crate::md::OWNER_KEY).edit(|m| {
            m.md.import_save(bytes)
                .map_err(crate::EditError::Rejected)?;
            Ok(((), true))
        })
    }

    /// Saved MD output contract; include in movie/netplay compatibility.
    #[must_use]
    pub const fn audio_projection(&self) -> top_audio::MdProjection {
        self.machine().md.audio_projection()
    }

    pub fn set_audio_mix(&mut self, mix: top_audio::MdAudioMix) {
        self.access(&crate::md::OWNER_KEY)
            .drive(|m| m.md.set_audio_mix(mix));
    }

    /// The board whose analogue output filter this machine models
    /// (`top_audio::md::filter`). It shapes the sound for the host: saved
    /// states carry it, and the state hash leaves it out, so movies and
    /// netplay do not have to agree on it. States saved before the filter
    /// existed load as the bypass.
    #[must_use]
    pub const fn board_filter(&self) -> top_audio::MdBoardFilter {
        self.machine().md.board_filter()
    }

    /// Select the board output filter between two runs. A new value drops
    /// the filter history, and the next kept sample starts from its own
    /// input. Power-on is the bypass; `MdBoardFilter::COMMON` is the usual
    /// console.
    pub fn set_board_filter(&mut self, board: top_audio::MdBoardFilter) {
        self.access(&crate::md::OWNER_KEY)
            .drive(|m| m.md.set_board_filter(board));
    }

    fn check_md_event_time(&self, at: Time) -> Result<u64, SubmitError> {
        if at.domain != DomainId::Md || at.edge == u64::MAX {
            return Err(SubmitError::Invalid);
        }
        let cfg = &self.machine().config;
        let t = DomainTimebase::with_drive(cfg.epoch, cfg.drive);
        if !t.is_live(at) {
            return Err(SubmitError::Invalid);
        }
        if t.cmp(at, self.cut()).is_lt() {
            return Err(SubmitError::Past);
        }
        Ok(at.edge)
    }

    /// Queue the two edges of a front-panel soft reset together.
    ///
    /// # Errors
    /// Refuses a past or invalid time or a queue without room for both edges.
    pub fn submit_soft_reset(&mut self, at: Time) -> Result<(), SubmitError> {
        // MC68000UM §5.5: hold for 132 CPU clocks to cover a RESET instruction.
        const PULSE: u64 = 132 * M68000_TICKS as u64;
        let edge = self.check_md_event_time(at)?;
        self.access(&crate::md::OWNER_KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| m.md.queue_soft_reset(edge, PULSE),
        )
    }

    /// Submit a front-panel reset pin change at `at` in MD reference ticks.
    ///
    /// # Errors
    /// Refuses a past or invalid time or a full host-event queue.
    pub fn submit_reset(&mut self, at: Time, asserted: bool) -> Result<(), SubmitError> {
        let edge = self.check_md_event_time(at)?;
        self.access(&crate::md::OWNER_KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| m.md.queue_button(edge, asserted),
        )
    }

    /// Queue a controller, UART or attachment event in MD reference ticks.
    ///
    /// # Errors
    /// Refuses a past edge, another clock domain, or a full queue.
    pub fn submit_input(
        &mut self,
        at: Time,
        port: top_io::PortId,
        event: top_io::Event,
    ) -> Result<(), SubmitError> {
        let edge = self.check_md_event_time(at)?;
        self.access(&crate::md::OWNER_KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| m.md.queue_input(edge, port, event),
        )
    }

    /// Normalize a cartridge, validate its board profile against Mode 1 Mega CD
    /// decode, bind the required 128 KiB regional CD BIOS, and power on.
    ///
    /// # Errors
    /// Rejects invalid container bytes, unresolved or conflicting cartridge
    /// boards, invalid MD firmware, wrong save length, mismatched CD BIOS
    /// region, or invalid CD clock/Word RAM profile.
    pub fn load_mode1(
        config: Mode1Config,
        cartridge: &[u8],
        format: Format,
        tmss_rom: Box<[u8]>,
        irom: &[u8],
        save: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        let image = Image::load(cartridge, format).map_err(MdLoadError::Image)?;
        Self::power_on_mode1(config, image, tmss_rom, irom, save, instance)
    }

    /// Power on a Mode 1 (cartridge-boot) Mega CD machine from a normalized
    /// cartridge image, full MD options/firmware/save, and validated regional
    /// 128 KiB CD BIOS.
    ///
    /// # Errors
    /// Rejects invalid board/cartridge/firmware/save inputs, cartridge-to-CD
    /// address overlaps, mismatched BIOS region, or invalid CD clock/Word RAM
    /// parameters.
    pub fn power_on_mode1(
        config: Mode1Config,
        cartridge: Image,
        tmss_rom: Box<[u8]>,
        irom: &[u8],
        save: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_attachment(
            config,
            cartridge,
            tmss_rom,
            irom,
            save,
            instance,
            (Boot::Cartridge, DiscSet::Cd(Vec::new()), None),
        )
    }

    /// Power on a disc-boot Mega CD with an empty cartridge slot (`crates/top-core/src/mcd/mod.rs` §1–4).
    /// No TMSS ROM is required. On TMSS boards, a supplied ROM stays unmapped;
    /// supplying one for a non-TMSS board is rejected by board validation.
    ///
    /// # Errors
    /// Rejects invalid board/firmware, mismatched BIOS region, invalid clocks or
    /// Word RAM profiles, and cartridge-only options.
    pub fn power_on_mode2(
        config: Mode2Config,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_mode2_with_discs(config, tmss_rom, instance, Vec::new(), None)
    }

    /// Power on with an ordered immutable disc set and an optional inserted member.
    /// The inserted member is state; only the ordered set binds identity.
    /// # Errors
    /// Refuses unverified discs, invalid indices or invalid machine configuration.
    pub fn power_on_mode2_with_discs(
        config: Mode2Config,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
        discs: Vec<CdToc>,
        inserted: Option<u32>,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_mode2_with_slot(config, tmss_rom, instance, discs, inserted, None)
    }

    /// Disc boot with an optional backup cartridge and its raw battery image.
    /// The capacity belongs to the board. The battery contents can change
    /// without changing machine identity.
    ///
    /// # Errors
    /// Refuses invalid media, conflicting boards and wrong-length saves.
    pub fn power_on_mode2_with_slot(
        config: Mode2Config,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
        discs: Vec<CdToc>,
        inserted: Option<u32>,
        cart: Option<(top_cart::CdBackupSize, Option<&[u8]>)>,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_disc_board(
            config,
            tmss_rom,
            instance,
            DiscSet::Cd(discs),
            inserted,
            cart,
        )
    }

    /// Power on a Sega PAC with a verified regional BIOS and an empty closed tray.
    ///
    /// # Errors
    /// Refuses unrecognized or mismatched PAC firmware, PAL timing or invalid
    /// disc-boot configuration.
    pub fn power_on_sega_pac(
        config: Mode2Config,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_sega_pac_with_sides(config, tmss_rom, instance, Vec::new(), None)
    }

    /// Power on a Sega PAC with an ordered `LaserDisc` manifest.
    ///
    /// # Errors
    /// Refuses an invalid manifest or index, a PAL board, or incompatible firmware.
    pub fn power_on_sega_pac_with_sides(
        config: Mode2Config,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
        sides: Vec<crate::LdSide>,
        inserted: Option<u32>,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_disc_board(
            config,
            tmss_rom,
            instance,
            DiscSet::Ld {
                sides,
                authored: false,
            },
            inserted,
            None,
        )
    }

    /// Construct the PAC with an authored bus program for synthetic tests.
    /// Retail construction always requires a recognized PAC firmware digest.
    ///
    /// # Errors
    /// Refuses a malformed synthetic PAC configuration.
    #[cfg(feature = "pac-test-fixtures")]
    #[doc(hidden)]
    pub fn power_on_authored_pac(
        config: Mode2Config,
        instance: NonZeroU64,
        sides: Vec<crate::LdSide>,
        inserted: Option<u32>,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_disc_board(
            config,
            Box::default(),
            instance,
            DiscSet::Ld {
                sides,
                authored: true,
            },
            inserted,
            None,
        )
    }

    #[cfg(feature = "pac-test-fixtures")]
    #[doc(hidden)]
    #[must_use]
    /// # Panics
    /// Requires a Sega PAC fixture.
    pub fn authored_pac_position(&self) -> (u8, i32) {
        let transport = &self
            .machine()
            .expansion
            .island
            .c
            .pac
            .as_ref()
            .unwrap()
            .transport;
        (transport.seek_left, transport.aba)
    }

    fn power_on_disc_board(
        mut config: Mode2Config,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
        discs: DiscSet,
        inserted: Option<u32>,
        cart: Option<(top_cart::CdBackupSize, Option<&[u8]>)>,
    ) -> Result<Self, CdLoadError> {
        match &discs {
            DiscSet::Cd(discs) => validate_disc_set(discs, inserted)?,
            DiscSet::Ld { sides, .. } => {
                if sides.len() > 99
                    || inserted.is_some_and(|i| i as usize >= sides.len())
                    || sides.iter().enumerate().any(|(index, side)| {
                        !side.valid()
                            || sides[..index]
                                .iter()
                                .any(|prior| prior.identity == side.identity)
                    })
                    || sides
                        .windows(2)
                        .any(|sides| sides[0].sequence >= sides[1].sequence)
                {
                    return Err(CdLoadError::InvalidProfile);
                }
            }
        }
        if config.options.cartridge_board.is_some() {
            return Err(CdLoadError::InvalidProfile);
        }
        if let Some((size, _)) = cart {
            config.options.cartridge_board = Some(top_cart::Board {
                mapper: top_cart::Mapper::CdBackup(size),
                ..top_cart::Board::linear(crate::cartridge_ticks_per_ms(config.board.pal))
            });
        }
        Self::power_on_attachment(
            Mode1Config {
                board: Board {
                    boot_tmss: false,
                    ..config.board
                },
                options: config.options,
                bios: config.bios,
                toc: CdToc::default(),
                phase: config.phase,
                drive_phase: config.drive_phase,
                strict: config.strict,
                word: config.word,
            },
            // Neither the empty slot nor the backup board has a program ROM.
            Image::from_raw(Box::default()),
            tmss_rom,
            &[],
            cart.and_then(|(_, image)| image),
            instance,
            (Boot::Disc, discs, inserted),
        )
    }

    /// The program and ordered discs bound at power-on.
    #[must_use]
    pub fn cd_mounts(&self) -> crate::CdMounts<'_> {
        let machine = self.machine();
        machine.config.mounts(&machine.md)
    }

    /// Physical board that owns the CD expansion.
    #[must_use]
    pub const fn cd_board(&self) -> CdBoard {
        self.machine().config.board
    }

    /// Whether every member has an imported canonical fingerprint.
    #[must_use]
    pub fn cd_disc_set_verified(&self) -> bool {
        self.machine()
            .config
            .discs
            .iter()
            .all(|disc| disc.fingerprint().is_some())
    }

    /// Number of members bound to this machine's identity.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // Admission bounds every set to 99 members.
    pub fn cd_disc_count(&self) -> u32 {
        self.machine().config.discs.len() as u32
    }

    /// Selected member, including while the tray is open.
    #[must_use]
    pub fn cd_disc_index(&self) -> Option<u32> {
        self.machine().expansion.island.c.inserted
    }

    #[must_use]
    pub fn cd_tray_open(&self) -> bool {
        let c = &self.machine().expansion.island.c;
        c.pac.as_ref().map_or(c.cdd.state == 5, Bridge::tray_open)
    }

    /// Immutable picture hints for the host at the current field cut.
    #[must_use]
    pub fn ld_prefetch_pictures(&self) -> [Option<crate::mld::PictureKey>; 3] {
        let machine = self.machine();
        machine
            .expansion
            .island
            .c
            .pac
            .as_ref()
            .map_or([None; 3], |pac| {
                pac.prefetch_pictures(&machine.config.sides, machine.expansion.island.c.inserted)
            })
    }

    /// Front-panel tray event at the current exclusive cut (`crates/top-mcd/src/cdd.rs` §3.2).
    /// # Errors
    /// Refuses timestamps other than the current cut.
    pub fn set_cd_tray(&mut self, at: Time, open: bool) -> Result<(), SubmitError> {
        if at != self.cut() {
            return Err(SubmitError::Invalid);
        }
        let epoch = self
            .machine()
            .config
            .epoch_at(at)
            .ok_or(SubmitError::Invalid)?;
        if open == self.cd_tray_open() {
            return if self.cd_board() == CdBoard::SegaPac {
                Err(SubmitError::Invalid)
            } else {
                Ok(())
            };
        }
        self.access(&crate::md::OWNER_KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| {
                if let Some(pac) = &mut m.expansion.island.c.pac {
                    pac.host_tray(open);
                    for input in &mut pac.sound.inputs {
                        if input.held() != [0; 2] {
                            input.change(at.edge, epoch, [0; 2]);
                        }
                    }
                } else {
                    m.expansion
                        .island
                        .c
                        .cdd
                        .tray(m.config.media(m.expansion.island.c.inserted), open);
                }
                reset_tray_audio(
                    &mut m.expansion.island.c,
                    &m.config,
                    &mut m.md,
                    at,
                    &mut m.expansion.island.pending_cdda_mute,
                );
                m.expansion.island.frame_cache = None;
                m.expansion.island.c.pac_cache = None;
                Ok(())
            },
        )
    }

    /// Select a member, or no disc, while open. Selection is ordinary state.
    /// # Errors
    /// Refuses a closed tray, another cut, or an index outside the bound set.
    pub fn select_cd_disc(&mut self, at: Time, index: Option<u32>) -> Result<(), SubmitError> {
        if at != self.cut()
            || !self.cd_tray_open()
            || index.is_some_and(|i| i >= self.cd_disc_count())
        {
            return Err(SubmitError::Invalid);
        }
        self.access(&crate::md::OWNER_KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| {
                let c = &mut m.expansion.island.c;
                c.inserted = index;
                if let Some(pac) = &mut c.pac {
                    pac.transport.media_events = pac.transport.media_events.wrapping_add(1);
                }
                c.pac_cache = None;
                m.expansion.island.frame_cache = None;
                Ok(())
            },
        )
    }

    /// Physical expansion base, bound into every state identity.
    #[must_use]
    pub const fn cd_expansion_base(&self) -> u32 {
        self.machine().config.boot.base()
    }

    fn power_on_attachment(
        config: Mode1Config,
        cartridge: Image,
        tmss_rom: Box<[u8]>,
        irom: &[u8],
        save: Option<&[u8]>,
        instance: NonZeroU64,
        media: (Boot, DiscSet, Option<u32>),
    ) -> Result<Self, CdLoadError> {
        let (m, identity) = Self::build_attachment(config, cartridge, tmss_rom, irom, save, media)?;
        Self::bind_attachment(m, identity, instance)
    }

    fn bind_attachment(
        m: CdMachine,
        identity: [u8; 16],
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        let [main, sound] = crate::cpu_identity::continuation_identity();
        Synced::new(
            m,
            instance,
            &MachineIdentity {
                fingerprint: identity,
                behaviour_epoch: BEHAVIOUR_EPOCH,
                tables: FAST.fingerprint(),
                continuations: &[main, sound, main],
                host_event_capacity: md::HOST_CAPACITY,
            },
        )
        .map(Self::new)
        .map_err(|err| CdLoadError::Md(MdLoadError::State(err)))
    }

    /// Build the host and CD owners before the composition binds a single history.
    #[allow(clippy::too_many_lines)] // One transactional admission binds firmware, clocks, media and board.
    pub(crate) fn build_attachment(
        config: Mode1Config,
        cartridge: Image,
        tmss_rom: Box<[u8]>,
        irom: &[u8],
        save: Option<&[u8]>,
        media: (Boot, DiscSet, Option<u32>),
    ) -> Result<(CdMachine, [u8; 16]), CdLoadError> {
        let Mode1Config {
            board,
            options,
            bios,
            toc,
            phase,
            drive_phase,
            strict,
            word,
        } = config;
        let (boot, set, mut inserted) = media;
        let (cd_board, discs, sides, disc_set_digest, authored) = match set {
            DiscSet::Cd(mut discs) => {
                if discs.is_empty() && (!toc.tracks().is_empty() || toc.fingerprint().is_some()) {
                    discs.push(toc);
                    inserted = Some(0);
                }
                let mut digest = Sha256::new();
                digest.update(b"top-disc-set-v1");
                digest.update(
                    u32::try_from(discs.len())
                        .expect("bounded disc set")
                        .to_be_bytes(),
                );
                for disc in &discs {
                    // Authored drive fixtures can predate canonical admission.
                    digest.update(disc.fingerprint().unwrap_or(disc.media_digest()));
                }
                (
                    CdBoard::MegaCd,
                    discs.into_iter().map(Arc::new).collect(),
                    Vec::new(),
                    digest.finalize().into(),
                    false,
                )
            }
            DiscSet::Ld { sides, authored } => {
                let digest = mld::manifest_digest(&sides);
                let discs = sides.iter().map(|side| Arc::clone(&side.digital)).collect();
                (CdBoard::SegaPac, discs, sides, digest, authored)
            }
        };
        let expected_region = cd_region_from_board(board);
        let bios_id = bios.identity();
        if expected_region != Some(bios_id.region) {
            return Err(CdLoadError::BiosRegionMismatch {
                board: expected_region,
                bios: bios_id.region,
            });
        }
        let pac_bios = crate::SegaPacBios::identify(bios_id.sha256);
        match cd_board {
            CdBoard::MegaCd if pac_bios.is_some() => {
                return Err(CdLoadError::IncompatibleBiosBoard);
            }
            CdBoard::SegaPac if board.pal => return Err(CdLoadError::InvalidProfile),
            CdBoard::SegaPac
                if !authored
                    && pac_bios.map(crate::SegaPacBios::region) != Some(bios_id.region) =>
            {
                return Err(CdLoadError::IncompatibleBiosBoard);
            }
            _ => {}
        }
        let drive =
            DriveClock::nominal(board.pal, drive_phase).ok_or(CdLoadError::InvalidProfile)?;
        if !word.valid() {
            return Err(CdLoadError::InvalidProfile);
        }
        let epoch =
            top_audio::rf5c164::epoch(board.pal, phase).ok_or(CdLoadError::InvalidProfile)?;
        // The 68000 multiplier belongs to the native cartridge machine.
        let options = MdOptions {
            main_clock: crate::MainClock::Stock,
            ..options
        };
        let (mut md, mut identity) =
            MdMachine::build_with_attachment(board, cartridge, tmss_rom, irom, options, true)?;
        let slot = md.cartridge_board().map_err(MdLoadError::Cartridge)?;
        if boot != Boot::Disc || !matches!(slot.mapper, top_cart::Mapper::CdBackup(_)) {
            check_cartridge_conflict(slot)?;
        }
        if let Some(bytes) = save {
            md.import_save(bytes).map_err(MdLoadError::Cartridge)?;
        }
        let mut low = top_state::Xxh64::new(0);
        low.put(&identity);
        boot.put_identity(&mut low);
        low.put(&bios_id.identity_bytes());
        epoch.put(&mut low);
        drive.0.put(&mut low);
        disc_set_digest.put(&mut low);
        strict.put(&mut low);
        if cd_board == CdBoard::SegaPac {
            low.put(b"Sega PAC");
            low.put(mld::PROFILE.as_bytes());
        } else if !strict {
            low.put(boot.profile().as_bytes());
        }
        BEHAVIOUR_EPOCH.put(&mut low);
        low.put(PCM_CONTRACT_VERSION.as_bytes());
        low.put(&word.bytes());
        low.put(bios_id.region.bram_filename().as_bytes());
        let low_hash = low.finish();
        let mut high = top_state::Xxh64::new(low_hash);
        high.put(&identity[8..]);
        high.put(&bios_id.sha256);
        identity[..8].copy_from_slice(&low_hash.to_le_bytes());
        identity[8..].copy_from_slice(&high.finish().to_le_bytes());
        md.restore_pcm(top_audio::PcmInput::SILENT, epoch);
        md.restore_cdda(top_audio::PcmInput::SILENT, drive.0);
        let config = CdConfig {
            boot,
            board: cd_board,
            drive,
            toc: Arc::new(CdToc::default()),
            discs,
            sides,
            disc_set_digest,
            bios,
            md: md.config().clone(),
            epoch,
            strict,
            word,
        };
        let mut c = Island::new(config.media(inserted), &config.timebase());
        c.inserted = inserted;
        if cd_board == CdBoard::SegaPac {
            c.pac = Some(Bridge::default());
            c.cdd = cdd::Cdd::power_pac(0);
        }
        let m = CdMachine {
            md,
            slot: md::ConsoleSlot,
            expansion: MegaCdUnit {
                observations: None,
                island: CdIsland {
                    c,
                    next_sub: 0,
                    frame_cache: None,
                    pending_cdda_mute: None,
                },
                link: CdLink {
                    dma_latch: word.dma_power_word,
                    crossings: [Crossing::idle(); 3],
                },
            },
            config,
        };
        Ok((m, identity))
    }

    #[cfg(test)]
    pub(crate) fn power_on_cd(
        board: Board,
        cartridge: Box<[u8]>,
        phase: u64,
        strict: bool,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_cd_profile(
            board,
            cartridge,
            phase,
            strict,
            instance,
            WordRamProfile::default(),
        )
    }

    #[cfg(test)]
    pub(crate) fn power_on_cd_profile(
        board: Board,
        cartridge: Box<[u8]>,
        phase: u64,
        strict: bool,
        instance: NonZeroU64,
        word: WordRamProfile,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_cd_transport(
            board,
            cartridge,
            phase,
            strict,
            instance,
            word,
            0,
            CdToc::default(),
        )
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn power_on_cd_transport(
        board: Board,
        cartridge: Box<[u8]>,
        phase: u64,
        strict: bool,
        instance: NonZeroU64,
        word: WordRamProfile,
        drive_phase: u64,
        toc: CdToc,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_mode1(
            Mode1Config {
                board,
                options: MdOptions::default(),
                bios: bios::test_bios(board),
                toc,
                phase,
                drive_phase,
                strict,
                word,
            },
            Image::from_raw(cartridge),
            Box::default(),
            &[],
            None,
            instance,
        )
    }
}

#[cfg(test)]
#[path = "../../tests/support/mcd.rs"]
mod tests;

#[cfg(test)]
#[test]
fn foreign_tags_are_rejected_in_cd_scalars_cuts_and_events() {
    use top_state::file::FileMachine;

    let mut system = System::power_on_cd(
        Board::EARLY_NTSC,
        tests::loop_rom().into_boxed_slice(),
        0,
        false,
        NonZeroU64::MIN,
    )
    .unwrap();
    for foreign in [Time::tdo(0), Time::jag(0)] {
        assert_eq!(system.submit_soft_reset(foreign), Err(SubmitError::Invalid));
    }

    let machine = &system.machine.sys;
    let config = &machine.config;
    let scalars = MdCd::scalar_seed(machine);
    CdMachine::validate(&scalars, config).unwrap();
    CdMachine::validate_image(&scalars, config, Time::md(0)).unwrap();

    for foreign in [Time::tdo(0), Time::jag(0)] {
        assert_eq!(
            CdMachine::validate_cut(&scalars, config, foreign),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(
            CdMachine::validate_image(&scalars, config, foreign),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(config.reference_bounds(Time::md(0), foreign), None);
        assert_eq!(config.reference_bounds(foreign, Time::md(0)), None);

        let mut bad_pin = scalars;
        bad_pin.board.lines.ipl.changed_at = foreign;
        assert_eq!(
            CdMachine::validate(&bad_pin, config),
            Err(StateError::InvalidScalar)
        );
    }

    // Abandoned receipts retain occupancy without a matching CPU request.
    for (request, expected) in [
        (cd(0), Ok(())),
        (Time::tdo(0), Err(StateError::InvalidScalar)),
        (Time::jag(0), Err(StateError::InvalidScalar)),
    ] {
        let mut image = scalars;
        image.board.cycle = Transaction::posted(CycleReq {
            request,
            ..*scalars.board.cycle.req()
        });
        assert!(image.board.cycle.grant(
            0,
            Timing {
                grant: 0,
                sample: top_bus::SampleAt::None,
                effect: Some(1),
                end: Some(4),
            },
            4,
        ));
        assert_eq!(image.board.cycle.abandon(), Some(4));
        assert!(image.board.cycle.is_valid());
        assert_eq!(CdMachine::validate(&image, config), expected);
    }
}

#[cfg(test)]
#[path = "../../tests/support/mcd_mode1.rs"]
mod mode1_tests;

#[cfg(test)]
#[path = "../../tests/support/mcd_mode2.rs"]
mod mode2_tests;

#[cfg(test)]
#[path = "../../tests/support/mcd_pcm.rs"]
mod pcm_tests;

#[cfg(test)]
#[path = "../../tests/support/mcd_bram.rs"]
mod bram_tests;

#[cfg(test)]
mod tray_tests;

#[cfg(test)]
mod mld_tests;
