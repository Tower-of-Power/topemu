<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Mega CD BIOS catalog and the no-disc launch (M1d)

- System / area: `mcd` / firmware identification, session, desktop, headless and libretro launch
- Status: draft (milestone M1d of the Mega CD plan)

M1d makes the disc-boot machine from [`crates/top-core/src/mcd/mod.rs`](../../../crates/top-core/src/mcd/mod.rs) reachable:
every Mega CD BIOS revision identified by hash, and a "Mega CD, no disc"
launch on desktop and headless. Libretro gets its contract here too, but
building it is optional in M1d (§3.4). The machine, BRAM and PCM belong to
M1a, M1b and M1c. This file specifies only how a session obtains its inputs
and what it reports.

## Evidence key

| Key | Source |
|---|---|
| **N** | No-Intro *Sega - Mega Drive - Genesis* set in the owner's corpus, `[BIOS]` entries. This task hashed every Mega CD class entry one file at a time and deleted each (SHA-1 below). Names and region labels are No-Intro's. |
| **O** | This task's byte observations on the same files, hashes and 16-byte model strings only: every image stores `$FFFF` at `$70` (`crates/top-core/src/mcd/mod.rs` §2), and the model string at `$120` is listed in §1.2. |
| **G** | ref: Genesis Plus GX@`2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0`, `core/loadrom.c`, `libretro/libretro.c`. |
| **Code** | This repository at `main` `5b908838`: `crates/top-content/src/firmware.rs`, `crates/top-core/src/mcd/bios.rs`, `apps/top-app/src/{bios.rs,headless.rs,launch.rs}`, `crates/top-libretro/src/ffi.rs`. |

## 1. Catalog

### 1.1 Entries

All entries are 131,072 bytes. The catalog stays digest metadata only
(`firmware.rs` rule). Each row's evidence is N (`single-source`,
catalog identification). The MAME default hashes the catalog holds today
are N's *Sega CD (USA) (Rev B)*, *Mega-CD (Europe)* and
*Mega-CD (Japan) (Rev E)*. Today's labels for them ("Model 1 v1.10",
"v1.00", "v1.00P") become the No-Intro names.

| No-Intro name | Slot | Model class | Selection | SHA-1 |
|---|---|---|---|---|
| Sega CD (USA) (Rev B) | USA | Model 1 | auto #1 | `f4f315adcef9b8feb0364c21ab7f0eaf5457f3ed` |
| Sega CD (USA) | USA | Model 1 | auto #2 | `c5c24e6439a148b7f4c7ea269d09b7a23fe25075` |
| Sega CD 2 (USA) (Rev A) | USA | Model 2 | auto #3 | `5adb6c3af218c60868e6b723ec47e36bbdf5e6f0` |
| Sega CD 2 (USA) | USA | Model 2 | auto #4 | `5a8c4b91d3034c1448aac4b5dc9a6484fce51636` |
| Sega CD 2A (USA) | USA | Model 2 | auto #5 | `328a3228c29fba244b9db2055adc1ec4f7a87e6b` |
| LaserActive (USA) (v1.02) | USA | LaserActive | refused | `8af162223bb12fc19b414f126022910372790103` |
| LaserActive (USA) (v1.04) | USA | LaserActive | refused | `aa811861f8874775075bd3f53008c8aaf59b07db` |
| Sega CDX (USA) | USA | CDX / Multi-Mega | explicit choice only | `2b125c0545afa089b617f2558e686ea723bdc06e` |
| X'Eye (USA) | USA | WonderMega M2 / X'Eye | explicit choice only | `651f14d5a5e0ecb974a60c0f43b1d2006323fb09` |
| Mega-CD (Europe) | Europe | Model 1 | auto #1 | `f891e0ea651e2232af0c5c4cb46a0cae2ee8f356` |
| Mega-CD 2 (Europe) (v2.11) | Europe | Model 2 | auto #2 | `9de4eda59f544db2d5fd7e6514601f7b648d8eb4` |
| Mega-CD 2 (Europe) (Rev A) | Europe | Model 2 | auto #3 | `f5f60f03501908962446ee02fc27d98694dd157d` |
| Mega-CD 2 (Europe) | Europe | Model 2 | auto #4 | `7063192ae9f6b696c5b81bc8f0a9fe6f0c400e58` |
| Multi-Mega (Europe) | Europe | CDX / Multi-Mega | explicit choice only | `75548ac9aaa6e81224499f9a1403b2b42433f5b7` |
| Mega-CD (Japan) (Rev E) | Japan | Model 1 | auto #1 | `4846f448160059a7da0215a5df12ca160f26dd69` |
| Mega-CD (Japan) (Rev D) | Japan | Model 1 | auto #2 | `9e1495e62b000e1e1c868c0f3b6982e1abbb8a94` |
| Mega-CD (Japan) (Rev C) | Japan | Model 1 | auto #3 | `0d5485e67c3f033c41d677cc9936afd6ad618d5f` |
| Mega-CD (Japan) (Rev B) | Japan | Model 1 | auto #4 | `6a40a5cec00c3b49a4fd013505c5580baa733a29` |
| Mega-CD (Japan) (Rev A) | Japan | Model 1 | auto #5 | `062e6a912e3683f7f127cbfd6314b44f93c42db7` |
| Mega-CD (Japan) (Rev H) | Japan | Model 1 | auto #6 | `230ebfc49dc9e15422089474bcc9fa040f2c57eb` |
| Mega-CD (Asia) (Ja) (Rev H) | Japan | Model 1 | auto #7 | `e4193c6ae44c3cea002707d2a88f1fbcced664de` |
| Mega-CD (Japan) (v1.11B) | Japan | Model 1 | auto #8 | `204758d5a64c24e96e1a9fe6bd82e1878fef7ade` |
| Mega-CD 2 (Japan) | Japan | Model 2 | auto #9 | `d203cfe22c03ae479dd8ca33840cf8d9776eb3ff` |
| LaserActive (Japan) (v1.02) | Japan | LaserActive | refused | `26237b333db4a4c6770297fa5e655ea95840d5d9` |
| LaserActive (Japan) (v1.05) | Japan | LaserActive | refused | `b3b1d880e288b6dc79eec0ff1b0480c229ec141d` |
| Mega-CD (Japan) (Beta) | Japan | Model 1 | explicit choice only | `f30d109d1c2f7c9feaf38600c65834261db73d1f` |
| WonderMega (Japan) (En) | Japan | WonderMega | explicit choice only | `3fc9358072f74bd24e3e297ea11b2bf15a7af891` |
| WonderMega M2 (Japan) (En) | Japan | WonderMega M2 / X'Eye | explicit choice only | `b3f32e409bd5508c89ed8be33d41a58d791d0e5d` |

The slot follows No-Intro's region label, not the header's region byte.
*LaserActive (USA) (v1.02)* carries a Japanese header region byte (O). The
*Asia* revision is a Japan-slot image.

### 1.2 Model class

| Class | How identified | M1 behaviour |
|---|---|---|
| Model 1, Model 2 | No-Intro name. *Sega CD 2A* is Model 2 (its model string reads as a CD2 boot ROM, O). | Boots on the Model 1 board profile. A Model 2 BIOS shows "Model 2 BIOS on Model 1 hardware" in the session status. |
| CDX / Multi-Mega | Model string `CDX BOOT ROM` (O). G uses the same string to select its CDX profile (`loadrom.c:433–437`). | Boots on the Model 1 profile only when the user picks it explicitly. Same status note. G's CDX difference (five-bit CDC selector, CD spec) is M5. |
| WonderMega | Model string `WONDER-MEGA BOOT` (O; G `loadrom.c:423–427`). | Explicit choice only, Model 1 profile, status note. Its CXD2554M fader (G `scd.c:1491–1502`) is M5. |
| WonderMega M2 / X'Eye | Model string `WONDERMEGA2 BOOT` on both (O; G groups them, `loadrom.c:428–432`). | Explicit choice only, Model 1 profile, status note. SM5841A fader is M5. |
| LaserActive | Model string `MEGA-LD BOOT ROM` (O). | **Refused.** The PAC module needs the LaserDisc player and its own Sub-side registers (B maps a LaserActive window at `$FD0000`, `segacd.c:1637`). We do not emulate them. |
| Beta | No-Intro name. | Explicit choice only. |
| Unknown hash, right size | — | Stays a `Candidate` and boots only by explicit choice (unchanged `detected()` rule: the three CD slots share one size). |

### 1.3 Automatic selection

The needed region is the machine region: the user's choice, or the region the
disc or cartridge declares
([`crates/top-content/src/region.rs`](../../../crates/top-content/src/region.rs)).
A game's own choice comes first: Automatic, or one image by its SHA-1, kept
under the slot's key. Then the choice for all games. When neither names an
image, resolve from the BIOS folder:

1. Collect verified images whose catalog slot is the needed region and
   whose selection is "auto".
2. Pick the lowest "auto #" rank among them. Rank 1 is today's default
   in every region, so existing users keep the same image and identity.
3. If none qualifies, report the existing "Choose … in Settings → BIOS"
   message. Never auto-pick an "explicit choice only" image, an unknown
   hash or a refused one.

An explicit choice always wins (`Folder::resolve` rule). A game's own choice
that is not found is refused by its SHA-1, never replaced by another image.
The settings list the "auto" images in rank order, then the "explicit choice
only" ones, then the unknown hashes, labelled as unverified. An explicit
LaserActive choice is refused at preflight with its own message (§3.1).

### 1.4 Identity

`CdBiosIdentity` today hashes region, model, catalog status and SHA-256
(`bios.rs::identity_bytes`). With a larger catalog the status of an image
already in use can change from `Candidate` to `Verified`, which changes
the machine identity and makes existing MSU-MD savestates refuse to load.

Adopted for M1d (owner decision, 2026-12-10):

- The identity binds the **SHA-256** (the image), the **region slot** and
  the **board profile actually emulated** (Model 1 in M1).
- Catalog status and the BIOS's own model class are shown in the session
  status but kept out of the identity, because the SHA-256 already
  determines both.
- Making this change still bumps the Mode 1 identity once. Pre-release,
  refusing the older states with the existing "different machine"
  message is acceptable. The PR must say so.

## 2. Core inputs for a no-disc machine

The session needs a constructor for the Mode 2 machine with these inputs.
M1a decides the names. This spec fixes their meaning.

| Input | Meaning |
|---|---|
| Board | MD board profile from the machine region, with **no cartridge**. An empty tray declares nothing, so Automatic is USA. The CD slot is `cd_region_from_board(board)`. The domestic-PAL strap has no CD slot and is refused (existing rule). |
| BIOS | A validated `CdBios` for that slot (`firmware::cd_bios`). Region mismatch is refused (existing `BiosRegionMismatch`). |
| Media | `NoDisc`, with a closed tray (`crates/top-mcd/src/cdd.rs` §7). It is an explicit media identity constant, not an empty `CdToc` with no fingerprint. Today `new_cd` refuses a timeline without a fingerprint (`MissingDiscFingerprint`). The no-disc constructor never reaches that check. |
| BRAM | The persisted 8 KiB image or none ([`crates/top-mcd/src/bram.rs` §3](../../../crates/top-mcd/src/bram.rs)). |
| Profile | `mcd-cd-boot-nonstrict-v3` (default) or strict. |
| Clock phases, Word RAM profile | As Mode 1 (`Mode1Config`). |

## 3. Launch contract

### 3.1 Common preflight

Same transactional rule as the MSU-MD launch (`crates/top-core/src/mcd/mod.rs`
"Desktop pairing and common preflight"): every check runs before the new
session is published, and a failed launch leaves the running session
untouched.

Checks, in order, with draft messages:

1. Machine region has a CD slot. Otherwise: "The selected machine region has no Mega CD BIOS slot."
2. A BIOS resolves (§1.3). Otherwise the existing "Choose Mega CD BIOS ·
   <region> in Settings → BIOS."
3. The BIOS is not refused. LaserActive: "The LaserActive BIOS needs its LaserDisc player, which isn't emulated. Choose another BIOS in Settings → BIOS."
4. The BRAM file, if present, has the right length (`crates/top-mcd/src/bram.rs` §3).
   Otherwise: "<path> is <n> bytes; Mega CD backup RAM must be 8,192
   bytes."
5. The core accepts the inputs (§2).

### 3.2 Desktop

- **Entry points.** A "Mega CD (no disc)" item in the system menu, and a
  library row of the same name. Both use the machine region setting. The
  library row is shown once a CD BIOS for that region resolves, and it is
  not counted as a game.
- **Status.** The session status shows the system, "No disc", the BIOS
  name (catalog name, or "Unrecognized BIOS" plus the first 8 hex digits
  of its SHA-1), the profile when strict, and the model note from §1.2.
- **Saves.** BRAM persists through the save offer path to the file named
  in §4. "Import backup RAM…" and "Export backup RAM…" sit with the
  existing save actions.
- **Savestates.** Slots use the stem in §4. A slot made with one BIOS
  refuses to load under another through the existing identity check.
- **Hand-off to M2.** The no-disc session is the one where M2 opens the
  tray and inserts a disc. M1d does not add disc insertion.

### 3.3 Headless

Add an action next to `open_cd` (`headless.rs` `Action`):

```json
{"op": "open_mega_cd", "region": "japan", "bios": "optional/path.bin", "bram": "optional/path.brm", "strict": false}
```

- `region` is optional: `usa`, `europe` or `japan`. An explicit region selects
  the machine straps and matching BIOS slot, exactly like the desktop regional
  entries. Omission uses the machine region of the settings file. An empty tray
  declares nothing, so under Automatic that is USA, also when `bios` is given.
  Without a settings file it is USA too.
  The BIOS does not override the selected region; a verified mismatch is refused.
  The trace CLI accepts `--headless-mega-cd BIOS [FIELDS] [--region usa|europe|japan]`.
- No `rom` and no `cue`. M2 adds an optional `cue` or `chd`.
- `bios` absent: resolve as on desktop from the config's BIOS folder and
  choices (§1.3). `bios` present: that file only, and an unknown hash
  boots as `Candidate`.
- `bram` absent: the default save path (§4) under the configured saves
  folder, with the headless save policy the cartridge actions already
  use. `bram` present: that file is read at launch and written back
  through the same offer path.
- Both `open_mega_cd` and `open_disc` accept an optional numeric
  `backup_cart_kib` of 8, 16, 32, 64, 128, 256 or 512. Omission leaves
  the slot empty. A fitted cartridge shares one raw file per capacity
  across regions and discs in the saves folder, `mega-cd-cart-<KiB>k.ram`.
  It starts blank when absent. Wrong lengths are refused. The BIOS
  memory manager formats the cartridge and internal BRAM separately.
- On success print one line, like `open_cd` does:
  `topemu: mega-cd no-disc bios=<sha256> (<region>, <model class>, <Verified|Candidate>) profile=<id>`.
- The existing `run_cd` debug entry keeps its ROM requirement. Add an
  equivalent `run_mega_cd(bios, fields)` for the M1e trace runs.

### 3.4 Libretro (contract now, build optional in M1d)

The libretro core has no Mega CD today (`valid_extensions` has no disc
type, `retro_load_game_special` returns false). F2 owns disc content. The
no-disc part is small, so M1d may include it if it stays under the M1d
review budget. Otherwise F2 implements it as written here.

- **Firmware names** in the frontend system directory:
  `bios_CD_U.bin`, `bios_CD_E.bin`, `bios_CD_J.bin`. These are G's names
  (`libretro/libretro.c:3416–3418`), so existing RetroArch setups work.
  An unknown hash logs a warning and boots as `Candidate`. A missing
  file names the expected path, like the 32X firmware message.
- **No content.** Set `RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME`. Loading
  with no content boots the Mega CD BIOS for the region core option.
  Loading a cartridge is unchanged.
- **BRAM.** The core owns the file in `RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY`,
  named `scd_U.brm`, `scd_E.brm` or `scd_J.brm` (G's default "per bios"
  names, `libretro/libretro.c:1401–1406`). The format is the raw 8 KiB
  image of `crates/top-mcd/src/bram.rs` §3, the same bytes G writes. A user can reuse
  G's files. Do not expose it as `RETRO_MEMORY_SAVE_RAM`. G does not
  either, because it is not per-content.

## 4. Files and names

| What | Desktop / headless default | Libretro |
|---|---|---|
| Internal BRAM, region R | `<Saves>/mega-cd-<r>.brm`, `r` ∈ `usa`, `europe`, `japan` | `<save dir>/scd_U.brm`, `scd_E.brm`, `scd_J.brm` |
| No-disc savestate slot N | `<States>/mega-cd-<r>-nodisc.slot<N>.state` | frontend-managed |
| BIOS choice | existing config keys `mega_cd_usa`, `mega_cd_europe`, `mega_cd_japan` | system directory names above |

Mode 1 (MSU-MD) sessions use the same BRAM file for their region
(`crates/top-mcd/src/bram.rs` §2). Their cartridge `.srm` naming is unchanged.

## 5. Tests

| # | Test |
|---|---|
| L1 | Catalog: every §1.1 SHA-1 identifies its slot, class and selection. A verified image chosen for the wrong slot is refused (existing `validate_slot`). |
| L2 | Selection: a folder with several USA images picks rank 1. Without rank 1 it picks the next rank. A folder with only CDX/X'Eye/Beta/unknown images selects none and reports the BIOS message. Synthetic files with forged catalog entries, built in the test, never corpus bytes. |
| L3 | LaserActive explicit choice refused at preflight. The running session survives. |
| L4 | No-disc launch with an authored 128 KiB stand-in (unknown hash, `Candidate`). Session status, BRAM file created only after the first confirmed write, wrong-length BRAM refused before publish. |
| L5 | Headless `open_mega_cd` with and without `bios`/`bram`. The printed line matches. `run_mega_cd` runs N fields. |
| L6 | Identity (§1.4, if adopted): the same image under `Candidate` and `Verified` gives the same identity. |
| L7 | Libretro (if built in M1d): missing firmware message, no-content boot, BRAM file name and length. |
| L8 | Stock headless script and trace CLI launch each region with authored firmware; scripts cover explicit BIOS and configured regional slot. Desktop regional entries and session board straps agree. |

## Revision history

- 2026-12-10 — first draft (Claude Opus 5.5, research only).

## M1d implementation status

The catalog, ranked resolution, identity decision, explicit no-disc session,
transactional desktop launch (including regional choices and the library
firmware row), status, state filenames and headless `open_mega_cd` /
`--headless-mega-cd BIOS [FIELDS]` are implemented. Catalog class and status
are session metadata; the emulated CD hardware is Model 1. This changes
pre-M1d MSU-MD state identities once; they receive the existing different-machine
refusal. No released scalar layout is removed or changed.

BRAM integration uses M1b (reference 643): `CdRegion::bram_filename()` and
`CD_BRAM_LEN`, `spawn_with_bram` and `load_initial_cd_bram`. Both boot modes
share `<Saves>/mega-cd-<region>.brm`. An absent file stays absent until a
confirmed write; a wrong length is refused before publication. Desktop and
headless import/export use the existing whole-store commands and write-back
path. Headless replacement holds and flushes the previous owner before reading
the shared regional file. No host formatting is performed.

The library consumes the BIOS settings snapshot, with no BIOS-folder scan or
BIOS read during a library refresh or launch publication. Any resolved region
makes the firmware row available. No-disc sessions offer global settings and
BRAM actions; cartridge pairing, per-game settings and Find hacks are hidden.
Catalog model/status metadata are also excluded from MSU-MD slot-directory
names. The reviewed short chip is `No disc · <BIOS name>`; detail carries the
regional and hardware/profile information.

Libretro no-content support and L7 remain deferred to F2 under §3.4.
All implemented launch tests use authored stand-ins or forged test catalogs.
