<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0022 — RetroAchievements integration (`E10.1`)

- Status: **accepted** (binding architecture record for epic #159 / E10.1; approval with RetroAchievements RAdmin remains pending until E10.1 completes and the 6-month public availability window is met). See the 2026-12-27 scope note in §4.
- Date: 2026-12-18
- Decider: project owner (fast-mode E10.1 authorization)
- Scope: [#1230](https://github.com/Tower-of-Power/topemu/issues/1230) in epic [#159](https://github.com/Tower-of-Power/topemu/issues/159) (E10.1 RetroAchievements)
- Related ADRs: [ADR-0005](0005-presentation-enhancement-integrity.md) (§9–§10, §15), [ADR-0006](0006-frontend-core-contract-and-video-backends.md) (§1.5–§1.7, Q19), [ADR-0014](0014-frontend-toolkit.md), [ADR-0015](0015-sms-gg-family.md), [ADR-0016](0016-neo-geo-cd-family.md), [ADR-0017](0017-mega-ld-composition.md), [ADR-0019](0019-neo-geo-pocket-family.md), [ADR-0020](0020-atari-2600-family.md), [ADR-0021](0021-neo-geo-cartridge-family.md)
- Approval submission package: [docs/retroachievements-approval.md](../retroachievements-approval.md)
- Settled/filed unknowns: [U-0082](../unknowns/U-0082-ra-md-achievement-byte-order.md), [U-0083](../unknowns/U-0083-ra-mcd-word-ram-region-size.md), [U-0084](../unknowns/U-0084-ra-32xcd-console-id.md), [U-3200](../unknowns/U-3200-ra-hardcore-turbo-and-remap-policy.md), [U-3201](../unknowns/U-3201-ra-hardcore-run-ahead-policy.md) (block `U-3200..U-3219` reserved in [INDEX.md](../unknowns/INDEX.md))
- External pinned sources:
  - `RetroAchievements/rcheevos` tag `v12.5.0`, commit `1433173220a7eaede6a9ed7a18e94117be1821e0` (MIT license)
  - `RetroAchievements/docs` `main`, commit `378013658b66fa80239776edee0b09e72f7e2f2d` (2026-12-14)
  - `libretro/Genesis-Plus-GX` `master`, commit `51348f65738b0c75f4b8b4488fbc67645e3769af` (evidence only — clean room)
  - `irixxxx/picodrive` `master`, commit `6750f1462ce967458d2769d9c656d8bf3ea5b951` (evidence only — clean room)

---

## 0. Decision in brief

1. **Vendor official MIT `rcheevos` `v12.5.0`** (`1433173220a7eaede6a9ed7a18e94117be1821e0`) inside a dedicated crate, `crates/top-rcheevos`, compiled with a minimal C build script. It is the **only** new crate allowed to use `unsafe`, with `#![deny(unsafe_code)]` at the crate root and `#[allow(unsafe_code)]` restricted strictly to `src/ffi.rs`.
2. **Preserve pure-Rust and `#![no_std]` crate boundaries** enforced by [arch_lint.py](../../tools/arch_lint.py) and the 10-target / `wasm32` checks. Neither `top-core`, `top-host-api`, `top-session`, `top-runtime`, `top-ui`, `top-libretro`, nor `top-libretro-host` may depend on `top-rcheevos` or `top-achievements`.
3. **Add `crates/top-achievements`** as a safe-Rust host service wrapping `top-rcheevos`, performing HTTPS calls through a blocking `ureq` worker thread (already present in `Cargo.lock` and `NOTICE` at `ureq 3.6.0`), hashing media via `rc_hash_generate_from_buffer` and a `top-content`-backed `rc_hash_cdreader` for CUE/BIN and CHD, caching badges, queueing events, and enforcing the eligibility allowlist.
4. **Enforce uniform Hardcore Gate P** per ADR-0005 §10 across all frontends, ticking `rcheevos` **only on confirmed frame cuts** (never speculative or rolled-back frames), refusing `RunField` manipulation, rate-limiting pause via `rc_client_can_pause`, keeping run-ahead / preemptive frames off under Hardcore (`U-3201`), and requiring cold-boot/reset on `RC_CLIENT_EVENT_RESET`.
5. **Token-only credential hygiene.** Store only username and API token in `[retroachievements]` inside `config.toml`. Passwords are exchanged immediately for a token via login API, never persisted to disk, and never logged. Tokens are redacted from diagnostic logs.
6. **Canonical, non-spoofed `User-Agent`**: `TopEmu/<version> (<os>) <rc_client_clause>`, where `<rc_client_clause>` comes from `rc_client_get_user_agent_clause`.
7. **Match published RA memory maps and byte orders** (`U-0082`, `U-0083`, `U-0084`): 16-bit word-swapped (`offset ^ 1`) 68000 RAM, CD PRG RAM, and CD Word RAM (128 KiB active Main-CPU window); unswapped linear Cartridge SRAM; `32X CD` mapped to `RC_CONSOLE_SEGA_CD = 9`.
8. **Hosted cores remain ineligible by default** (ADR-0006 Q19 empty allowlist), with `rc_libretro` denylist checks layered **in addition**, never instead.
9. **Patched / virtual content hashes its resolved bytes** (ADR-0005 §10.5) and never inherits the unpatched base game's achievement set.
10. **Zero new crates.io dependencies** beyond what is already present in `Cargo.lock` and `NOTICE`.

---

## 1. Context

TopEmu aims to support RetroAchievements (both Casual and Hardcore modes) across its native desktop frontend (`top-app`) while keeping its exported libretro core (`top-libretro`) compliant for RetroArch and RALibretro, without breaking:

- `#![no_std]` + `#![forbid(unsafe_code)]` on `top-core`, `top-host-api`, and `top-session`;
- pure-Rust, `wasm32`-clean builds for `top-runtime`, `top-ui`, `top-libretro`, and `top-libretro-host`;
- deterministic execution inside `top-core` (no wall-clock time, randomness, networking, or thread timing);
- ADR-0005 §10's single integrity gate (`Hardcore`, `Ranked`, `Verify`);
- ADR-0006 Q19's policy that third-party hosted libretro cores start with an empty Hardcore allowlist.

Upstream `RetroAchievements/rcheevos` is the official MIT-licensed C client library (`rc_client`, `rc_hash`, `rc_libretro`, `rc_consoleinfo`). Integrating the official pinned release avoids reimplementing achievement logic, rich presence, leaderboard parsing, or disc hashing while isolating C FFI to a single leaf crate.

---

## 2. Crate and architecture boundaries

Every crate below obeys `tools/arch_lint.py` and the workspace dependency DAG:

| Crate | Language / `no_std` / `unsafe` | Responsibility in E10.1 | May depend on `top-rcheevos` / `top-achievements`? |
|---|---|---|---|
| `top-core` | Pure Rust, `#![no_std]`, `#![forbid(unsafe_code)]` | Unchanged; deterministic guest execution in native big-endian/guest byte order. Zero RA knowledge. | **No** |
| `top-host-api` | Pure Rust, `#![no_std]`, `#![forbid(unsafe_code)]` | Defines `AchievementConsole` (`#[repr(u32)]` / explicit `u32` RA console IDs matching `rc_consoles.h`) and the side-effect-free `AchievementMemory` trait. | **No** |
| `top-session` | Pure Rust, `#![no_std]`, `#![forbid(unsafe_code)]` | Implements `AchievementMemory` per supported system (applying RA byte-order adapters such as `offset ^ 1` per `U-0082`, without mutating guest `MemBlock` storage) and enforces uniform ADR-0005 §10 Hardcore Gate P. | **No** |
| `top-runtime` | Pure Rust (no C dep), existing audited macOS FFI allowlist only | Defines pure-Rust `AchievementHook` trait, invokes hooks **only on confirmed frame cuts**, gates pause requests via `can_pause` (backed by `rc_client_can_pause`), refuses `RunField` manipulation under Hardcore, and owns `[retroachievements]` config schema (`username` + `token` only; no plaintext password field). | **No** |
| `top-rcheevos` (new) | Rust wrapper + vendored MIT `rcheevos` `v12.5.0` C sources; `#![deny(unsafe_code)]` at crate root, `#[allow(unsafe_code)]` strictly in `src/ffi.rs` | Compiles pinned `rcheevos` `v12.5.0` (`1433173220a7eaede6a9ed7a18e94117be1821e0`) and exposes safe Rust bindings for `rc_client`, `rc_hash`, `rc_consoles`, and `rc_libretro`. Hosts `rc_libretro_memory_init` conformance tests in `crates/top-rcheevos/tests/`. | N/A (is `top-rcheevos`) |
| `top-achievements` (new) | Safe Rust (`#![forbid(unsafe_code)]`) | Host service wrapping `top-rcheevos`: blocking `ureq` HTTPS worker thread (reusing existing `ureq 3.6.0` in `Cargo.lock` / `NOTICE`), media hashing (`rc_hash_generate_from_buffer` + `top-content`-backed `rc_hash_cdreader` for CUE/BIN and CHD), eligibility allowlist (native builds + empty Q19 hosted-core allowlist + `rc_libretro` denylist checks), badge disk cache, offline unlock queue, and frontend event queue. | Yes (`top-rcheevos`) |
| `top-ui` | Pure Rust, no `top-rcheevos` / `top-achievements` dep | Pure-Rust view models and egui UI (login dialog, achievements drawer/list, Measured/Trigger progress, leaderboard panel, Hardcore/Casual indicator, unlock toasts, settings tab). | **No** |
| `top-app` | Desktop shell | Integration bridge wiring `top-achievements` to `top-runtime`'s `AchievementHook`, handling `RC_CLIENT_EVENT_RESET` (cold boot / reset), converting badge bytes to presenter textures, and rendering `top-ui` HUD and drawers. | Yes (`top-achievements`) |
| `top-libretro` | Pure Rust (no C dep) | Declares `RETRO_ENVIRONMENT_SET_SUPPORT_ACHIEVEMENTS`, publishes complete `SET_MEMORY_MAPS` matching RA layouts (note `U-0082` follow-up below), audits Core Options v2 with `EnhancementClass`, refuses mutating extension calls when integrity applies. | **No** |
| `top-libretro-host` | Pure Rust (no C dep) | Enforces ADR-0006 Q19 empty Hardcore allowlist for hosted third-party cores; forwards memory maps and handles `SET_SUPPORT_ACHIEVEMENTS`. | **No** |

All new source files carry `// SPDX-License-Identifier: MPL-2.0`. The vendored `rcheevos` C files retain their upstream MIT license header and are recorded in `NOTICE`. Zero new crates.io dependencies may be introduced beyond what is already locked in `Cargo.lock` and listed in `NOTICE`.

---

## 3. Protocol, identity, and credential hygiene

### 3.1 `User-Agent` header

Per `RetroAchievements/docs` (`hardcore-compliance-requirements.md` §C, commit `378013658b66fa80239776edee0b09e72f7e2f2d`), TopEmu sends a single stable, unique `User-Agent` on every Connect API request in a session:

```text
TopEmu/<version> (<os>) <rc_client_clause>
```

- `<version>`: numeric semver from workspace metadata (no `/` in the emulator name).
- `<os>`: operating system name and version (parentheses reserved strictly for OS metadata — no commit hashes or extra tags).
- `<rc_client_clause>`: produced by `rc_client_get_user_agent_clause` (`include/rc_client.h:142`, `src/rc_client.c:7129–7152`), which yields `rcheevos/12.5.0` (or the external clause plus `rc_client/12.5.0` when an external client is attached).
- No spoofing: TopEmu never identifies as RetroArch, RALibretro, or any other client.

Confidence: `official` (`RetroAchievements/docs@37801365:docs/general/hardcore-compliance-requirements.md:43–68`; `rcheevos@14331732:src/rc_client.c:7129–7152`).

### 3.2 Authentication and credential hygiene

- `[retroachievements]` in `config.toml` persists **only** `username` and `token` (plus non-secret preferences such as `enabled`, `hardcore_enabled`, popup options).
- Plaintext passwords are accepted transiently in the login UI, exchanged immediately via `rc_client_begin_login_with_password`, zeroized/dropped in memory after the request completes, **never persisted to disk**, and **never logged**.
- API tokens are redacted from all tracing/diagnostic logs, error reports, crash dumps, and MCP outputs.
- Logout clears both `username` and `token` from config and cancels queued authenticated work.

### 3.3 Networking and determinism

- `top-achievements` performs HTTPS Connect API and badge downloads on a dedicated background worker thread using `ureq 3.6.0` (blocking HTTP client already in `Cargo.lock` and `NOTICE`).
- Results cross back to the runtime via bounded, non-blocking event queues polled at frame cuts.
- A slow or unreachable server never stalls frame pacing, never mutates guest state, and never reaches `top-core`.
- Unlocks earned while offline are queued with their original event metadata and retried when connectivity returns (`hardcore-compliance-requirements.md` §A).

---

## 4. Console IDs, hashing, and memory maps (`rcheevos` `v12.5.0`)

All IDs, hashing rules, and memory regions below are verified directly against `RetroAchievements/rcheevos` `v12.5.0` (`1433173220a7eaede6a9ed7a18e94117be1821e0`).

**Scope note, 2026-12-27.** A session may expose a read-only memory map before
the frontend can identify its games. `AchievementMemory::achievement_map_id`
defaults to the ID of `achievement_console()`. For PlayStation (U4 of #2805)
the map ID is 12 and `achievement_console()` stays `None` until game identification
and desktop capture support land. For Mattel Intellivision (I5 of #2861) the
map ID is 45 (`RC_CONSOLE_INTELLIVISION`, `rc_consoles.h:60`,
`consoleinfo.c:542–581`: 128-byte zero compatibility padding at
`$000000..=$00007F` followed by the 64K-word bus as 4-byte little-endian words
at `0x80 + addr * 4`) and `achievement_console()` likewise stays `None` until
cartridge hashing and desktop capture support land. The map alone grants no
integrity claim. See `crates/top-session/src/psx/cheats.rs` and
`crates/top-session/src/intv/cheats.rs` for the backing stores and published
addresses (`rc_consoles.h:27,60`, `consoleinfo.c:542–581,805–812`).

| TopEmu system | RA Console ID (`rc_consoles.h`) | `rc_console_name` | Hashing method (`hash.c` / `hash_disc.c`) | RA memory map (`consoleinfo.c`) | Byte order for `AchievementMemory` | Notes / status |
|---|---:|---|---|---|---|---|
| Mega Drive / Genesis | `1` (`RC_CONSOLE_MEGA_DRIVE`, `:16`) | `"Sega Genesis"` | Whole-file MD5 (`hash.c:845–850`; supports `.m3u` playlist) | `$000000..$00FFFF`: 64 KiB System RAM (real `$FF0000`); `$010000..$01FFFF`: 64 KiB Cart RAM (`SAVE_RAM`, real `$000000`) (`:620–624`) | **System RAM: `offset ^ 1` (16-bit word-swapped)**; **Cart RAM: linear / unswapped** | Settled in [`U-0082`](../unknowns/U-0082-ra-md-achievement-byte-order.md). Total `0x020000` (`test_consoleinfo.c:166`). |
| Sega CD / Mega-CD | `9` (`RC_CONSOLE_SEGA_CD`, `:24`) | `"Sega CD"` | First 512 bytes of track 1 sector 0, MD5 (`hash.c:971–976`, `hash_disc.c:1191–1216`; requires `"SEGADISCSYSTEM  "` magic; supports `.m3u`) | `$000000..$00FFFF`: 64 KiB 68000 RAM (real `$00FF0000`); `$010000..$08FFFF`: 512 KiB CD PRG RAM (real `$80020000`); `$090000..$0AFFFF`: 128 KiB CD Word RAM (real `$00200000`) (`:856–861`) | **`offset ^ 1` (16-bit word-swapped)** across all three regions; Word RAM serves active Main-CPU 128 KiB window | Settled in [`U-0082`](../unknowns/U-0082-ra-md-achievement-byte-order.md) and [`U-0083`](../unknowns/U-0083-ra-mcd-word-ram-region-size.md). Total `0x0B0000` (`test_consoleinfo.c:188`). |
| Sega 32X | `10` (`RC_CONSOLE_SEGA_32X`, `:25`) | `"Sega 32X"` | Whole-file MD5 (`hash.c:831–835`) | `$000000..$00FFFF`: 64 KiB MD System RAM (real `$00FF0000`); `$010000..$04FFFF`: 256 KiB 32X SDRAM (real `$06000000`); `$050000..$05FFFF`: 64 KiB Cart RAM (`SAVE_RAM`, real `$00000000`) (`:628–633`) | **MD RAM: `offset ^ 1`**; **Cart RAM: linear / unswapped**; **32X SDRAM: verify against published sets** (see `U-0082` caveat: PicoDrive did not expose `$06000000` per PR `#243`) | Total `0x060000` (`test_consoleinfo.c:187`). |
| 32X CD | `9` (`RC_CONSOLE_SEGA_CD`, `:24`) | `"Sega CD"` | Same as Sega CD: MD5 of first 512 bytes of track 1 sector 0 (`hash_disc.c:1191–1216`) | Same as Sega CD (`consoleinfo.c:856–861`); 32X SDRAM is **not** mapped in console 9 | Same as Sega CD (`offset ^ 1`, active 128 KiB Word RAM window) | Settled in [`U-0084`](../unknowns/U-0084-ra-32xcd-console-id.md). No dedicated console ID in `rcheevos` `v12.5.0`. |
| Master System | `11` (`RC_CONSOLE_MASTER_SYSTEM`, `:26`) | `"Master System"` | Whole-file MD5 (`hash.c:826`) | `$000000..$001FFF`: 8 KiB System RAM (real `$00C000`); `$002000..$009FFF`: 32 KiB Cart RAM (`SAVE_RAM`, virtual real `$010000`) (`:606–616`) | Linear byte order (8-bit Z80) | Total `0x00A000` (`test_consoleinfo.c:165`). |
| Power Base Converter on MD | `11` (`RC_CONSOLE_MASTER_SYSTEM`, `:26`) | `"Master System"` | Whole-file MD5 (SMS cart image) | Same as Master System (`:606–616`) | Linear byte order (8-bit Z80) | PBC runs SMS software on MD hardware (`ADR-0015`); identified as console `11`, never console `1`. |
| Game Gear | `15` (`RC_CONSOLE_GAME_GEAR`, `:30`) | `"Game Gear"` | Whole-file MD5 (`hash.c:822`) | `$000000..$001FFF`: 8 KiB System RAM (real `$00C000`); `$002000..$009FFF`: 32 KiB Cart RAM (`SAVE_RAM`, virtual real `$010000`) (`:530–540`) | Linear byte order (8-bit Z80) | Total `0x00A000` (`test_consoleinfo.c:161`). |
| SG-1000 / SC-3000 | `33` (`RC_CONSOLE_SG1000`, `:48`) | `"SG-1000"` | Whole-file MD5 (`hash.c:832`) | `$000000..$0003FF`: 1 KiB System RAM (`$C000`); `$000400..$001FFF`: 7 KiB Ext RAM (`$C400`); `$002000..$003FFF`: 8 KiB Ext RAM (`$2000`); `$004000..$005FFF`: 8 KiB Ext RAM (`$8000`) (`:873–884`) | Linear byte order (8-bit Z80) | Total `0x006000` (`test_consoleinfo.c:189`). |
| Atari 2600 | `25` (`RC_CONSOLE_ATARI_2600`, `:40`) | `"Atari 2600"` | Whole-file MD5 (`hash.c:814`) | `$000000..$00007F`: 128 B RIOT RAM (real `$000080`) (`:336–339`) | Linear byte order (8-bit 6507) | Total `0x000080`. |
| Odyssey² / Videopac | `23` (`RC_CONSOLE_MAGNAVOX_ODYSSEY2`, `:38`) | `"Magnavox Odyssey 2"` | Whole-file MD5 (`hash.c:825`) | `$000000..$00003F`: internal RAM; `$000040..$00013F`: external RAM (`:595–600`) | Linear byte order (8-bit 8048) | The console has 128 bytes of external RAM, so `$0000C0..$00013F` is unmapped ([`U-4205`](../unknowns/U-4205-odyssey2-achievement-external-ram.md)). |
| Neo Geo CD | `56` (`RC_CONSOLE_NEO_GEO_CD`, `:71`) | `"Neo Geo CD"` | Custom `IPL.TXT` + concatenated PRG files MD5 (`hash.c:914–915`, `hash_disc.c:657`) | `$000000..$00F2FF`: System RAM (`$100000`); `$00F300..$00FFFF`: Reserved RAM (`$10F300`) (`:702–707`) | **Verify byte order in E10.1-2 / conformance** (not covered by `U-0082`; note `neocd_bios` `uni-bios*` disallowed in `rc_libretro.c:119–122`) | Total `0x010000` (`test_consoleinfo.c:171`). |
| Neo Geo Pocket / Pocket Color | `14` (`RC_CONSOLE_NEOGEO_POCKET`, `:29`) | `"Neo Geo Pocket"` | Whole-file MD5 (`hash.c:828`) | `$000000..$003FFF`: 16 KiB System RAM (real `$004000`) (`:673–678`) | Linear byte order (little-endian TLCS-900/H) | Total `0x004000` (`test_consoleinfo.c:170`). |
| Mega LD / LaserActive | **Excluded** | — | — | — | — | No RA console ID exists in `rc_consoles.h` (`v12.5.0`). Achievements are disabled for `MegaLd` (`ADR-0017`). |
| Neo Geo AES / MVS (cartridge) | **Deferred to `#960`** | — | — | — | — | Tracked separately in M-NG issue [#960](https://github.com/Tower-of-Power/topemu/issues/960) (`F-NG-RA`). Note `RC_CONSOLE_ARCADE = 27` (`rc_consoles.h:42`) exists upstream; `.neo` hashing landed in `rcheevos#517`, and UniBIOS is disallowed for Neo Geo in `rc_libretro.c:76–77`. |

### 4.1 Important `top-libretro` follow-up (from `U-0082`)

`crates/top-libretro/src/ffi/memory.rs:177–184` currently exports MD Work RAM in raw guest big-endian order with `RETRO_MEMDESC_BIGENDIAN`. Because `rcheevos` `v12.5.0` `rc_libretro.c:514–637` ignores `desc->flags` and `desc->addrspace` completely, raw big-endian Work RAM will silently mismatch published MD / MCD / 32X achievement sets under RetroArch and RALibretro. A follow-up implementation task in E10.1 must decide and test the swizzled mirror projection for `top-libretro` and ensure `SaveRam` (`start: 0`, `addrspace: "SRAM"`) never collides with any future descriptor matching real address `0x000000` inside `rc_libretro_memory_get_descriptor`.

### 4.2 Patched content identity

Per ADR-0005 §10.5 and `RetroAchievements/docs` (`libretro-core-support.md` §Immutable Game Data):

- A virtual or soft-patched library entry (base image + IPS/BPS/UPS/xdelta/overlay chain) hashes the **resolved output bytes** through `rc_hash_generate_from_buffer` (or the resolved disc reader for disc overlays).
- A patched entry **never** inherits its unpatched base game's achievement set or hash. If the resolved hash matches a linked RA patch/translation/hack set, that set loads; otherwise no achievements load for that entry.

---

## 5. Hardcore Gate P rules

In accordance with ADR-0005 §10 and `RetroAchievements/docs` (`hardcore-compliance-requirements.md` §B, commit `37801365`), `top-session` owns one integrity gate checked **at dispatch time** for every mutating call:

| Requirement | Rule in TopEmu |
|---|---|
| Evaluation timing | `AchievementHook` evaluates `rcheevos` **only on confirmed frame cuts** (ADR-0005 §2, §9, ADR-0006 §1.7). Speculative or rolled-back frames never trigger unlocks, leaderboard submissions, or hit-count updates. |
| Cold boot / reset transition | Switching from Casual to Hardcore mid-session triggers `RC_CLIENT_EVENT_RESET` (`rc_client.h:823`, `rc_client.c:6976`). TopEmu performs a full **cold boot / reset** before entering the new Hardcore epoch. Warm reset does not clear taint. Switching Hardcore → Casual is allowed mid-session and recorded immediately. |
| Refused operations | User save-state load, rewind, reverse-step, cheats (built-in, Game Genie, Action Replay, external cheat files), memory edits/pokes, debugger attach/pause, scripting/MCP control, `RunField` mutation, slow motion, frame advance, non-1/1 CPU overclock, hacks switched away from registry default, user-typed RNG seeds, and **informed presentation** (tile packs, HD ASIC, FMV overlay, replacement audio). |
| Non-silent refusal | Every refused operation returns an explicit refusal error and surfaces a clear UI message; it **never** silently drops Hardcore mode or silently succeeds. |
| Save states | **Creating** save states is allowed in Hardcore (for Casual practice or ticket debugging), carrying zero authority. **Loading** any save state in Hardcore is always refused. Hit counts should be persisted in save states for Casual mode (`hardcore-compliance-requirements.md` §A). |
| Pause rate-limiting | Pause requests query `rc_client_can_pause` (`rc_client.h:893`, `rc_client.c:6670–6715`) so pause cannot be abused as frame advance. When denied, the UI shows the remaining required frames. |
| Fast-forward | Allowed in Hardcore per official RA Global Leaderboard Rules §Allowed #1 (`global-leaderboard-and-achievement-hunting-rules.md:174,181–185`). |
| Turbo / rapid fire & remap | Turbo (single button auto-repeat) is explicitly allowed (§Allowed #6, `:179, 227–231`); complex multi-action scripting is forbidden (§Not Allowed #7, `:127–135`). Frontend remap gap tracked in [`U-3200`](../unknowns/U-3200-ra-hardcore-turbo-and-remap-policy.md). |
| Run-ahead / preemptive frames | **Kept OFF under Hardcore** until RA policy is confirmed in writing (ADR-0005 §10.3; [`U-3201`](../unknowns/U-3201-ra-hardcore-run-ahead-policy.md)). |
| Rich Presence & Leaderboards | Cannot be disabled while Hardcore is active (`hardcore-compliance-requirements.md` §B). Leaderboard popup display may be toggled. |
| Final presentation | Shaders, scalers, DAC profiles, deinterlace, crop, aspect, and volume DSP are admitted in Hardcore (ADR-0005 §8.1, §10.3). |
| Quick resume / ADR-0003 loads | Any session resumed from a snapshot, or any `Migrated`/`Tainted` load report, drops to Casual or refuses Hardcore entry. |
| Hardcore UX | Hardcore vs Casual mode is visibly indicated at game launch and in the HUD during play. Unverified public releases hide or disable Hardcore submission until RAdmin approves `TopEmu` (`hardcore-compliance-requirements.md` §Submitting). |
| Hosted libretro cores (Q19) | ADR-0006 Q19: the Hardcore allowlist for third-party hosted cores **starts empty**. `rc_libretro_is_system_allowed`, `rc_libretro_get_disallowed_settings`, and `rc_libretro_get_disallowed_settings_for_system` (`rc_libretro.c:318–370`) are applied **in addition**, never instead — because `rc_libretro_is_system_allowed` returns `1` (allowed) for an empty/unknown library name (`rc_libretro.c:354–355,369`). |

---

## 6. Conformance tests and approval package

### 6.1 Conformance tests

- `crates/top-rcheevos/tests/`:
  - `rc_libretro_memory_init` conformance tests across all supported console IDs, verifying offsets, sizes, `offset ^ 1` byte-order alignment on MD/MCD/32X/32X CD, linear Cartridge SRAM, 128 KiB active Word RAM across 2M/1M switches, and `SaveRam` `start: 0` non-collision.
  - `rc_hash` fixtures (synthetic buffers/discs — no copyrighted ROMs or disc images) for whole-file MD5, Sega CD / 32X CD 512-byte track-1 header hashing, and Neo Geo CD `IPL.TXT` hashing.
  - `rc_client_get_user_agent_clause` formatting test verifying `TopEmu/<version> (<os>) <rc_client_clause>`.
- `top-session` / `top-runtime`: Hardcore Gate P matrix (ADR-0005 §12 Gate P) covering every refused operation, `RC_CLIENT_EVENT_RESET` cold boot, `rc_client_can_pause` rate-limiting, confirmed-cut-only evaluation, and Q19 empty hosted-core allowlist.

### 6.2 Approval package deliverables

The approval submission document ([`docs/retroachievements-approval.md`](../retroachievements-approval.md)) assembles every requirement from `RetroAchievements/docs` (`hardcore-compliance-requirements.md` §§A–H, commit `37801365`):

1. Exact `User-Agent` string, minimum Hardcore-compliant version, and disclosure of zero prior spoofed `User-Agent` history.
2. Evidence of ≥ 6 months of public availability from first public release (excluding private/closed betas).
3. Links to website, source repository, and public download URL.
4. Full list of supported consoles (`1, 9, 10, 11, 14, 15, 25, 33, 56`; `32X CD` as `9`; Mega LD excluded; Neo Geo AES/MVS per `#960`) and core build identifiers.
5. Confirmation of Gate P compliance (every §B rule, zero §G auto-fail criteria, non-silent refusals, offline unlock queue, hit-count persistence in Casual save states, save-file format compatibility).
6. Privacy policy link (data retention, server locations, GDPR disclosure — noting TopEmu collects no telemetry and communicates directly with RetroAchievements only when configured), FOSS license inventory (`NOTICE`), and monetization disclosure (if any).
7. Written confirmation from RAdmin resolving [`U-3200`](../unknowns/U-3200-ra-hardcore-turbo-and-remap-policy.md) (remap) and [`U-3201`](../unknowns/U-3201-ra-hardcore-run-ahead-policy.md) (run-ahead / preemptive frames).
8. Core Options v2 disallowed-settings submission list for `top-libretro` upstreaming into `rcheevos`' `rc_libretro.c` (ADR-0006 §1.6).
9. Submission channel: on-site direct message to `RAdmin` (not GitHub issues or Discord).

---

## 7. Alternatives rejected

- **Clean-room Rust rewrite of `rcheevos`.** High maintenance cost and divergence risk against RA's rapidly evolving condition grammar, hashing edge cases, and Connect API contract. Vendoring official MIT `rcheevos` `v12.5.0` inside `top-rcheevos` keeps all other crates pure Rust while guaranteeing exact compatibility.
- **Exposing `top-rcheevos` directly inside `top-runtime`, `top-ui`, `top-libretro`, or `top-libretro-host`.** Breaks `arch_lint.py`, `wasm32` targets, and the pure-Rust boundary.
- **Using raw big-endian 68000 RAM for RA on MD/MCD/32X.** Silently breaks published RA sets that were authored against 16-bit word-swapped (`offset ^ 1`) RAM (`U-0082`, `rcheevos#302`).
- **Relying on `rcheevos`' `rc_libretro` denylist alone for hosted cores.** `rc_libretro_is_system_allowed` returns `1` (allowed) for unknown or empty library names (`rc_libretro.c:354–355,369`). ADR-0006 Q19 requires an allowlist that starts empty.
- **Allowing run-ahead / preemptive frames in Hardcore before written RA confirmation.** Risk of rejection or auto-fail during RAdmin review (`U-3201`).
- **Persisting plaintext RA passwords in `config.toml`.** Unnecessary credential exposure; `rc_client` supports token-only re-login.

---

## 8. Consequences

- Two new workspace crates are introduced in E10.1: `crates/top-rcheevos` (only new crate with `unsafe`, isolated to `src/ffi.rs`) and `crates/top-achievements` (safe Rust service reusing `ureq 3.6.0`).
- `top-session` carries a lightweight, side-effect-free `AchievementMemory` adapter per system with zero impact on `top-core`, `MemBlock` layout, state hashes, or savestates.
- `top-libretro` requires a follow-up update to expose RA-swizzled 68000 RAM (instead of relying on `RETRO_MEMDESC_BIGENDIAN`, which `rc_libretro.c` ignores).
- Public TopEmu releases must keep Hardcore submissions gated off (Casual mode works without approval) until RAdmin approves `TopEmu` after the 6-month public release requirement.
- Any upstream change in `rcheevos` (such as `rcheevos#302` swizzling resolution or expanding Sega CD Word RAM beyond 128 KiB) is tracked via a pinned version bump of `top-rcheevos`.

---

## 9. References

1. `RetroAchievements/rcheevos` `v12.5.0` (`1433173220a7eaede6a9ed7a18e94117be1821e0`):
   - `include/rc_consoles.h:14–102` (console identifiers)
   - `src/rcheevos/consoleinfo.c:336–339,530–540,606–616,620–624,628–633,673–678,702–707,856–861,873–884` (memory regions)
   - `test/rcheevos/test_consoleinfo.c:161–189` (region total sizes)
   - `src/rc_libretro.c:1–202,318–370,514–637` (disallowed settings/systems, memory map descriptor matching)
   - `src/rcheevos/memref.c:462–571,612–677` (size masks, transforms, `rc_peek_value`)
   - `src/rhash/hash.c:814–975`, `src/rhash/hash_disc.c:657,1191–1216` (hashing methods)
   - `include/rc_client.h:142,823,893`, `src/rc_client.c:6670–6715,6976,7129–7152` (User-Agent, reset event, pause decay)
2. `RetroAchievements/rcheevos` issues/PRs: `#207`, `#243` (32X RAM), `#302` (memory swizzling), `#418` (`022ac70cff6cf60c8957de63d6297998904a6f05`, Sega CD Word RAM), `#517` (`.neo` hashing), `#592` (`rc_read_memory` big-endian host fix).
3. `RetroAchievements/docs` (`378013658b66fa80239776edee0b09e72f7e2f2d`):
   - `docs/general/hardcore-compliance-requirements.md` (§§A–H, Submitting)
   - `docs/guidelines/users/global-leaderboard-and-achievement-hunting-rules.md` (§Not Allowed, §Allowed #1 & #6)
   - `docs/developer-docs/libretro-core-support.md` (Memory, Immutable Game Data, Core Settings, Reset)
   - `docs/developer-docs/game-identification.md`
4. `libretro/Genesis-Plus-GX` (`51348f65738b0c75f4b8b4488fbc67645e3769af`): `core/macros.h:6–23`, `core/cart_hw/sram.c:260–278`, `core/cd_hw/scd.c:52,163,196–380,741–810`, `libretro/libretro.c:2733–2752`.
5. `irixxxx/picodrive` (`6750f1462ce967458d2769d9c656d8bf3ea5b951`): `platform/libretro/libretro.c:1449–1467`, `pico/cd/memory.c:406–422`.
6. TopEmu internal references: [ADR-0005](0005-presentation-enhancement-integrity.md), [ADR-0006](0006-frontend-core-contract-and-video-backends.md), [arch_lint.py](../../tools/arch_lint.py), [crates/top-libretro/src/ffi/memory.rs](../../crates/top-libretro/src/ffi/memory.rs), `NOTICE`, `Cargo.lock`.
