<!-- SPDX-License-Identifier: MPL-2.0 -->
# RetroAchievements Emulator Approval Compliance Package

This document is TopEmu's formal RetroAchievements Emulator Support and Hardcore Approval submission package (epic [#159](https://github.com/Tower-of-Power/topemu/issues/159), task [#1239](https://github.com/Tower-of-Power/topemu/issues/1239)). It accompanies [ADR-0022](adr/0022-retroachievements.md) and maps every RetroAchievements Hardcore requirement, [ADR-0005](adr/0005-presentation-enhancement-integrity.md) §10.3 rule, and [ADR-0006](adr/0006-frontend-core-contract-and-video-backends.md) Q19 policy to exact merged source locations and tests in this repository.

> **Pre-approval release gate:** `EligibilityPolicy::allow_hardcore_in_unapproved_release` defaults to `false` (`crates/top-achievements/src/policy.rs:109,113-118,200-206,277-283`). Hardcore mode remains gated off in unapproved public builds until RetroAchievements RAdmin grants written approval and the 6-month public availability window is met (ADR-0022 §6.2).

---

## 1. Emulator Identity, Vendored `rcheevos`, and `User-Agent`

| Field | Value | Source |
|---|---|---|
| Emulator name | `TopEmu` | `crates/top-achievements/src/lib.rs:97`, `crates/top-libretro/src/ffi.rs:1203` |
| Repository URL | `https://github.com/Tower-of-Power/topemu` | `README.md:29,75` (releases/issues URLs) |
| License | `MPL-2.0` | `Cargo.toml:87`, `LICENSE` |
| Workspace version (at authoring commit) | `0.0.32-dev` | `Cargo.toml:85`, `apps/top-app/Cargo.toml:4` |
| Vendored `rcheevos` version | `v12.5.0` (MIT) | `crates/top-rcheevos/src/lib.rs:6-9`, `crates/top-rcheevos/vendor/rcheevos/src/rc_version.h:10-12`, `NOTICE:774,7057-7060` |
| Vendored `rcheevos` commit | `1433173220a7eaede6a9ed7a18e94117be1821e0` | `crates/top-rcheevos/src/lib.rs:7`, `NOTICE:7058,7060` |
| Vendored path | `crates/top-rcheevos/vendor/rcheevos/` | `crates/top-rcheevos/src/lib.rs:8`, `NOTICE:7060` |
| Native build ID format | `topemu-<TOP_APP_VERSION>` | `apps/top-app/src/desktop/achievements.rs:690` |
| Exported libretro `library_name` | `"TopEmu"` | `crates/top-libretro/src/ffi.rs:1203` |
| External client / RAIntegration DLL bridges | Disabled / excluded from build | `crates/top-rcheevos/src/lib.rs:40-43` |
| Encrypted 3DS hashing | Disabled (`RC_HASH_NO_ENCRYPTED`) | `crates/top-rcheevos/src/lib.rs:36-39` |

### Exact `User-Agent` format (zero spoofing)

`crates/top-achievements/src/lib.rs:97-118` defines:

```text
TopEmu/<version> (<os>) <rc_client_clause>
```

- Product constant: `pub const USER_AGENT_PRODUCT: &str = "TopEmu";` (`crates/top-achievements/src/lib.rs:97`).
- `<version>`: `config.app_version` (falls back to `"0.0.0"` if empty; `crates/top-achievements/src/lib.rs:103-107`).
- `<os>`: `default_os_label()` maps `linux` → `"Linux"`, `windows` → `"Windows"`, `macos` → `"macOS"`, `android` → `"Android"`, `ios` → `"iOS"`, `freebsd` → `"FreeBSD"` (`crates/top-achievements/src/lib.rs:122-132`).
- `<rc_client_clause>`: produced directly by `rc_client_get_user_agent_clause` via `RcClient::user_agent_clause()` (`crates/top-rcheevos/src/client.rs:617`, `crates/top-rcheevos/src/ffi.rs:516,1611-1623`, called in `crates/top-achievements/src/service.rs:518-523`).
- Applied uniformly to every Connect API and badge HTTP request (`crates/top-achievements/src/transport.rs:164,170`; `crates/top-achievements/src/service.rs:491-499,1021`).
- Verified by `canonical_user_agent_format` (`crates/top-achievements/tests/offline.rs:204`) and `user_agent_clause_and_mode_flags` (`crates/top-rcheevos/tests/integration.rs:206`).
- **Spoofing disclosure:** TopEmu has zero prior or current spoofed `User-Agent` history and never identifies as RetroArch, RALibretro, or any other client.

---

## 2. Supported Consoles, Memory Maps, Byte Order, and Hashing

All console IDs match `crates/top-rcheevos/vendor/rcheevos/include/rc_consoles.h` (`v12.5.0`) and `AchievementConsole` (`crates/top-host-api/src/achievements.rs:13-32`). `top-session` implements side-effect-free `AchievementMemory` views without modifying guest `MemBlock` storage (`crates/top-session/src/achievements.rs:1-439`).

| TopEmu system | Session type | RA Console ID | RA memory map regions & byte order | Hashing method | Notes / status |
|---|---|---:|---|---|---|
| Mega Drive / Genesis | `NativeSession<Md>` (non-PBC) | `1` (`RC_CONSOLE_MEGA_DRIVE`, `:16`) | `$000000..=$00FFFF`: 64 KiB 68K Work RAM (**`offset ^ 1` word-swapped**); `$010000..=$01FFFF`: 64 KiB Cart Save RAM (**linear**) (`U-0082`; `crates/top-session/src/achievements.rs:170-178,273-296`) | Resolved ROM buffer via `hash_cartridge` (`crates/top-achievements/src/media.rs:128-144`) | Total `0x020000` (`apps/top-app/src/desktop/achievements.rs:94`). `top-libretro` Work RAM mirror is now 16-bit word-swapped (`crates/top-libretro/src/ffi/memory.rs:277-283,346-350,481-485,577-581`). |
| Sega CD / Mega-CD | `NativeSession<MdCd>` | `9` (`RC_CONSOLE_SEGA_CD`, `:24`) | `$000000..=$00FFFF`: 64 KiB 68K Work RAM (**`offset ^ 1`**); `$010000..=$08FFFF`: 512 KiB CD PRG RAM (**`offset ^ 1`**); `$090000..=$0AFFFF`: 128 KiB live Main-CPU Word RAM window (**`offset ^ 1`**, `U-0083`) (`crates/top-session/src/achievements.rs:180-200,298-315`) | CUE/BIN/ISO/CHD via `DiscCdReader` (`rc_hash_cdreader` over `top_content::ResidentDisc`, track 1 `INDEX 01` shifted to sector `0`; `crates/top-achievements/src/media.rs:161-335`) | Total `0x0B0000`. In 2M mode reads physical `0..0x20000` regardless of ownership; in 1M mode reads active `RET` bank (`crates/top-session/src/achievements.rs:47-51`). |
| Sega 32X | `NativeSession<S32xProfile<false, true, PEER>>` | `10` (`RC_CONSOLE_SEGA_32X`, `:25`) | `$000000..=$00FFFF`: 64 KiB 68K Work RAM (**`offset ^ 1`**); `$010000..=$04FFFF`: 256 KiB SH-2 SDRAM (**`offset ^ 1`***); `$050000..=$05FFFF`: 64 KiB Cart RAM (**linear**) (`crates/top-session/src/achievements.rs:202-213,317-330`) | Resolved ROM buffer via `hash_cartridge` (`media.rs:128-144`) | Total `0x060000`. `*` SH-2 SDRAM byte order pending live-set check (`U-0082`, §6). `top-libretro` currently exports SH-2 SDRAM as read-only big-endian (`memory.rs:380-395`). |
| 32X CD | `NativeSession<S32xCd>` | `9` (`RC_CONSOLE_SEGA_CD`, `:24`) | Identical 3 regions and `offset ^ 1` order as Sega CD (`U-0084`; 32X SDRAM is not mapped in console `9`) (`crates/top-session/src/achievements.rs:332-349`) | Same as Sega CD via `DiscCdReader` (`media.rs:161-335`) | Total `0x0B0000`. No dedicated 32X CD ID exists in `rcheevos` `v12.5.0`. |
| Master System | `SmsSession` (SMS) | `11` (`RC_CONSOLE_MASTER_SYSTEM`, `:26`) | `$000000..=$001FFF`: 8 KiB System RAM (**linear**); `$002000..=$009FFF`: 32 KiB Cart/Ext RAM (**linear**) (`crates/top-session/src/achievements.rs:215-223,351-375`) | Resolved ROM buffer via `hash_cartridge` (`media.rs:128-144`) | Total `0x00A000`. `top-libretro` publishes Cart SRAM at virtual real address `$010000` (`memory.rs:36,408-412`). |
| Power Base Converter on MD | `NativeSession<Md>` (`is_pbc()`) | `11` (`RC_CONSOLE_MASTER_SYSTEM`, `:26`) | Same `$000000..=$009FFF` **linear** layout as SMS (Z80 WRAM + PBC cart RAM) (`crates/top-session/src/achievements.rs:275-287`) | Resolved ROM buffer via `hash_cartridge` (`media.rs:128-144`) | Identified as console `11`, never console `1`. |
| Game Gear | `SmsSession` (GG) / `GgPairSession` (seat A) | `15` (`RC_CONSOLE_GAME_GEAR`, `:30`) | Same `$000000..=$009FFF` **linear** layout as SMS (`crates/top-session/src/achievements.rs:215-223,356-357,377-387`) | Resolved ROM buffer via `hash_cartridge` (`media.rs:128-144`) | Total `0x00A000`. |
| SG-1000 / SC-3000 | `SmsSession` (`is_discrete_ti()`) | `33` (`RC_CONSOLE_SG1000`, `:48`) | `$000000..=$0003FF`: 1 KiB System RAM (`$C000`); `$000400..=$001FFF`: Exp B / upper WRAM (`$C400`); `$002000..=$003FFF`: Exp A (`$2000`); `$004000..=$005FFF`: Cart RAM (`$8000`) (**linear**, stops at unmapped holes) (`crates/top-session/src/achievements.rs:225-242,354-370`) | Resolved ROM buffer via `hash_cartridge` (`media.rs:128-144`) | Total `0x006000`. `DahjeeB` owns `$000000..=$001FFF`. |
| Atari 2600 | `A2600Session` | `25` (`RC_CONSOLE_ATARI_2600`, `:40`) | `$000000..=$00007F`: 128 B RIOT RAM (guest `$0080..=$00FF`, **linear**) (`crates/top-session/src/achievements.rs:244-250,389-399`) | Resolved ROM buffer via `hash_cartridge` (`media.rs:128-144`) | Total `0x000080`. |
| Neo Geo CD / CDZ | `NgcdSession` | `56` (`RC_CONSOLE_NEO_GEO_CD`, `:71`) | `$000000..=$00F2FF`: 68K Work RAM (`$100000`); `$00F300..=$00FFFF`: Reserved RAM (`$10F300`) (**linear guest order**, no `offset ^ 1` swap) (`crates/top-session/src/achievements.rs:34-35,56-59,252-256,401-412`) | `IPL.TXT` + PRG disc hash via `DiscCdReader` (`media.rs:161-335`) | Total `0x010000`. `top-libretro` exports Work RAM read-only big-endian (`memory.rs:351-360`). Live-set check pending (§6). |
| Neo Geo Pocket / Pocket Color | `NgpSession` | `14` (`RC_CONSOLE_NEOGEO_POCKET`, `:29`) | `$0000..=$2FFF`: 12 KiB Work RAM (`$4000..=$6FFF`); `$3000..=$3FFF`: 4 KiB shared sound Z80 RAM (`$7000..=$7FFF`) (**linear**, little-endian TLCS-900/H) (`crates/top-session/src/ngp/achievements.rs:13-35`, `crates/top-session/src/achievements.rs:414-429`) | Resolved ROM buffer via `hash_cartridge` (`media.rs:128-144`) | Total `0x004000`. Partial reads clamped to `$4000` (`achievements.rs:419-428`). |
| Neo Geo AES / MVS (cartridge) | `NeoGeoSession` (`F-NG-RA`, PR #1249 / `#960`) | `27` (`RC_CONSOLE_ARCADE`, `:42`) | `$0000..=$FFFF`: 64 KiB 68K Work RAM (guest `$100000..=$10FFFF`, **linear guest order**, no `offset ^ 1` swap) (`crates/top-session/src/neogeo/achievements.rs:15-39,96-102`) | Separate paths: archive stem (`rc_hash_arcade`) vs `.neo` post-4096-byte payload (`rc_hash_neogeo_cart`); `TOPNGPI\0` unidentifiable (`crates/top-content/src/neogeo/achievements.rs:14-35`) | **Not yet in `AchievementConsole`** (`crates/top-host-api/src/achievements.rs:13-32`). `rcheevos` `v12.5.0` defines no `consoleinfo.c` region table for console `27`; arcade byte order unconfirmed (§6). `top-libretro` exports read-only big-endian mirror (`crates/top-libretro/src/ffi/neogeo.rs:45-55,76-79`). |
| **Mega LD / LaserActive** | `MldSession` | **Excluded** (`None`) | Unmapped; always returns `0` (`crates/top-session/src/achievements.rs:431-439`) | Disabled (`AchievementsError::UnsupportedConsole`) | No RA console ID exists in `rc_consoles.h` (`v12.5.0`). Excluded from RA submissions. |

### `top-libretro` achievement declaration and conformance tests

- `top-libretro` declares `RETRO_ENVIRONMENT_SET_SUPPORT_ACHIEVEMENTS` during content load (`crates/top-libretro/src/ffi.rs:376-380,987-997`).
- Memory-map conformance tests in `crates/top-rcheevos/tests/libretro_conformance.rs` and `crates/top-rcheevos/tests/neogeo.rs`:
  - `mega_drive_word_swapped_wram_and_linear_sram` (`:64`)
  - `sega_cd_and_32x_cd_swapped_regions_and_128k_word_ram_modes` (`:132`)
  - `sega_32x_full_and_top_libretro_maps` (`:260`)
  - `sms_pbc_and_game_gear_linear_maps_and_sram_real_address` (`:321`)
  - `sg1000_linear_ram_mirror_and_ext_ram` (`:374`)
  - `ngcd_work_ram_and_card_non_collision` (`:414`)
  - `neogeo_work_ram_card_and_backup_descriptors` (`:451`)
  - `rcheevos_denylist_treats_empty_core_name_as_allowed` (`:496`)
  - `arcade_console_metadata_and_unibios_denylist` (`neogeo.rs:101`)
  - `arcade_archive_hashes_stem_without_reading_contents` (`neogeo.rs:125`)
  - `neo_container_hashes_post_header_payload_and_ignores_filename_and_metadata` (`neogeo.rs:160`)
  - `neo_validation_and_header_only_divergence_are_pinned` (`neogeo.rs:194`)

---

## 3. Hardcore Enforcement Matrix (RA Compliance & ADR-0005 §10.3)

`top-session` owns the single dispatch-time `IntegrityGate` (`crates/top-session/src/lib.rs:493-575`). `top-runtime` combines `self.session.debugger_status().0` with `hook.is_hardcore()` in `Driver::integrity_active()` (`crates/top-runtime/src/driver.rs:605-612`). Refused commands return explicit errors without silently dropping Hardcore mode.

| Requirement | Mechanism & exact verified `file:line` | Verification tests |
|---|---|---|
| **Save state load blocked (exact files included)** | `Command::Load` checks `integrity_active()` and returns `Err(CommandError::Load(GuardError::Load(StateError::Refused)))` (`crates/top-runtime/src/driver.rs:761-764`). Session-layer load gates check `integrity_gate` / `integrity_claim`: `crates/top-session/src/state.rs:284,443,693,949,1025,1194,1347`, `crates/top-session/src/ngcd/state.rs:82,183`, `crates/top-session/src/neogeo/state.rs:92,196`. Softcore progress deserialization is also suppressed in Hardcore (`driver.rs:645-648`, `crates/top-achievements/src/service.rs:978-983`). | `hardcore_enforces_pause_rate_limit_run_field_load_and_rewind_while_allowing_save` (`crates/top-runtime/src/driver/achievement_tests.rs:301`); `gate_p_conformance_*` (below) |
| **Save state creation allowed without carrying authority** | `Command::Save` has no integrity refusal (`crates/top-runtime/src/driver.rs:754-760`); slot encoders (`state.rs:183,354,615,1270`, `ngcd/state.rs:72,94`, `neogeo/state.rs:82,111`) carry no authority bit. Softcore progress sidecar returns `None` while Hardcore is active (`driver.rs:633-636`, `service.rs:963-968`). | `hardcore_enforces_pause_rate_limit_run_field_load_and_rewind_while_allowing_save` (`achievement_tests.rs:301`); `softcore_progress_sidecar_hooks_do_not_alter_savestate_bytes` (`achievement_tests.rs:424`) |
| **Rewind & reverse-step blocked** | `Command::RewindHold` and `Command::Rewind` are refused when `integrity_active()` (`crates/top-runtime/src/driver.rs:748,781-784`). `configure_rewind` disables the rewind ring when `native.integrity_mode()` is true (`driver.rs:1526-1553`; `debug.rs:1862`). Session rewind refuses active claims (`crates/top-session/src/rewind.rs:575-578,690-693,884`). | `hardcore_enforces_pause_rate_limit_run_field_load_and_rewind_while_allowing_save` (`achievement_tests.rs:301`); `rewind_history_clears_on_load_reset_and_integrity_changes` (`driver.rs:2447`); `rewind_restores_exact_state_and_refuses_under_integrity_claim` (`crates/top-session/src/neogeo/tests.rs:275`) |
| **Cheats blocked** | `Command::SetCheats` routes to `session.set_cheats` (`crates/top-runtime/src/driver.rs:592-594,726`). Under integrity mode / claims: `NativeSession::set_cheats` returns `Support { rom: false, ram: false }` (`crates/top-session/src/lib.rs:299-305`); `A2600Session::set_cheats` disables RAM (`crates/top-session/src/a2600/mod.rs:742-746`); `NgpSession::install_cheats` returns `ram: self.claim.is_none()` (`crates/top-session/src/ngp.rs:804-809`); `NeoGeoSession::set_cheats` calls `admit_debug()?` (`crates/top-session/src/neogeo.rs:1249-1254`). Active cheats are cleared on entry (`lib.rs:326-332`, `debug.rs:1833-1837,1853`), and launch blockers refuse enabled cheats (`apps/top-app/src/desktop/achievements.rs:626-628`). | `rom_only_cheat_marks_session_integrity_even_after_removal` (`crates/top-session/tests/support/md.rs:86`); `hardcore_eligibility_blockers_report_exact_reasons` (`apps/top-app/src/desktop/achievements.rs:1997`) |
| **Debugger, memory write, palette edit, dirty mirror import, `Command::UndoLoad`, `Command::Step`, and GDB blocked** | `admit_debug()` checks `integrity_gate.check()` and returns `DebugError::Refused` (`crates/top-session/src/debug.rs:2029-2030`). Guards cover memory edits (`debug/mutation.rs:452-459`), palette edits (`debug.rs:1766-1767`, `debug/sms.rs:472-473`), event capture (`driver.rs:676-678`), dirty mirror imports (`crates/top-session/src/memory.rs:30-38,154-161,181-188`), `Command::UndoLoad` (`driver.rs:771-774`), and `Command::Step` (`driver.rs:844-847`). **GDB note:** `Command::StartGdb` (`driver.rs:853-881`) binds the socket when `gdb_target().is_some()`, entering integrity mode detaches all GDB rules (`driver.rs:661-663`), and every GDB memory write routes through `gdb_write_inner` / `gdb_write_bytes_inner` → `admit_debug()` (`debug/mutation.rs:482-539`), returning `DebugError::Refused` (mapped to GDB `"E30"`, `crates/top-runtime/src/gdb/server.rs:889,898`). | `integrity_gate_refuses_every_path_untouched` (`crates/top-session/tests/support/md_mutation_tests.rs:275`); `integrity_mode_refuses_import_without_mutating_the_machine_or_offers` (`crates/top-session/tests/support/cd_bram.rs:195`); `memory_writes_hex_binary_atomic_refusal_and_integrity` (`crates/top-runtime/src/gdb/tests.rs:588`); `live_gdb_read_only_and_integrity_mode_refuse_writes` (`gdb/tests.rs:1373`); `live_gdb_integrity_mode_detaches_handler_rules` (`gdb/tests.rs:1480`) |
| **Slow-motion and frame-advance (`Command::RunField`) blocked** | `Command::RunField` checks `integrity_active()` and returns `Err(CommandError::Debug(DebugError::Refused))` (`crates/top-runtime/src/driver.rs:789-792`). **Slow-motion note:** `top-runtime`'s `Command` enum exposes no slow-motion command or speed factor below 1× (`crates/top-runtime/src/lib.rs:84-129`, `driver.rs:1045-1064`); only `Command::FastForward(bool)` exists, which is allowed in Hardcore per RA Global Leaderboard Rules §Allowed #1 (ADR-0022 §5). | `hardcore_enforces_pause_rate_limit_run_field_load_and_rewind_while_allowing_save` (`achievement_tests.rs:301`); `rewind_history_clears_on_load_reset_and_integrity_changes` (`driver.rs:2447`, verifies `FastForward(true)` succeeds) |
| **Pause rate-limited via `rc_client_can_pause`** | `Driver::pause_command(true)` calls `hook.can_pause()` while `integrity_active()`, returning `Err(CommandError::PauseRateLimited { frames_remaining })` without pausing or dropping integrity (`crates/top-runtime/src/driver.rs:1073-1080`). `hook.can_pause()` queries `AchievementsService::can_pause()` → `RcClient::can_pause()` → `rc_client_can_pause` (`apps/top-app/src/desktop/achievements.rs:449-465`, `crates/top-achievements/src/service.rs:885-887`, `crates/top-rcheevos/src/client.rs:856`, `crates/top-rcheevos/src/ffi.rs:626,1879-1881`). | `can_pause_softcore_and_hardcore_throttling` (`crates/top-rcheevos/tests/integration.rs:228`); `hook_only_hardcore_propagates_to_status_integrity` (`achievement_tests.rs:395`); `pause_rate_limited_routes_notice_without_dropping_hardcore` (`apps/top-app/src/desktop/achievements.rs:2053`) |
| **Run-ahead / preemptive frames disabled in Hardcore (`U-3201`)** | `enter_integrity_claim` refuses active run-ahead (`crates/top-session/src/debug.rs:1828-1832`) and `detach_for_integrity` clears `staging.run_ahead` (`debug.rs:1863`). Desktop launch blockers refuse `run_ahead > 0` (`apps/top-app/src/desktop/achievements.rs:629-633`). | `armed_debugger_and_integrity_mode_suspend_prediction` (`crates/top-session/tests/support/run_ahead_tests.rs:288`); `hardcore_eligibility_blockers_report_exact_reasons` (`apps/top-app/src/desktop/achievements.rs:1997`) |
| **Non-default hacks and `MachineAltering` / `InformedPresentation` options blocked** | `EligibilityPolicy::evaluate` returns `SoftcoreOnly` whenever `request.integrity.enhancements` contains `EnhancementClass::MachineAltering` or `EnhancementClass::InformedPresentation` (`crates/top-achievements/src/policy.rs:162-180`). `OptionDef::allowed_in_integrity_mode` admits only `Configuration` and `FinalPresentation` (`crates/top-host-api/src/lib.rs:481-486`). `enter_integrity_claim` checks `SvpClockMultiplier` and `settings.enhanced_mix()` (`debug.rs:1814-1827`). Desktop launch blockers refuse active informed presentation (`apps/top-app/src/desktop/achievements.rs:640-645`). | `eligibility_policy_enforces_integrity_and_q19_hosted_allowlist` (`crates/top-achievements/tests/offline.rs:469`); `all_exported_options_carry_expected_enhancement_class` (`crates/top-libretro/src/ffi/options.rs:936`); `integrity_claim_gates_refuse_speed_protection_universe_diagnostic_and_missing_evidence` (`crates/top-session/src/ngcd/tests.rs:406`); `it_reports_informed_presentation_and_refuses_integrity_claims` (`crates/top-session/src/a2600/tests.rs:3296`) |
| **Cold-boot / `RC_CLIENT_EVENT_RESET` dialog enforcement (`ResetRequired`) and `IneligibleFallback`** | `ClientEvent::Reset` (`RC_CLIENT_EVENT_RESET` = `14`, `crates/top-rcheevos/src/ffi.rs:1379`) maps to `AchievementEvent::ResetRequired` (`crates/top-achievements/src/service.rs:1313`), which clears active overlays (`service.rs:374-378`) and prompts a clean cold boot/reset in `top-app` (`apps/top-app/src/desktop/achievements.rs:1410-1415`). `IneligibleFallback` drops `hardcore_active` to `false` and surfaces a warning toast and log message (`service.rs:895-905,1055-1071`, `apps/top-app/src/desktop/achievements.rs:1459-1475`). `IntegrityGate::check_entry` requires untainted cold boot (`cut_edge == 0`, `!cold_boot_invalidated`, `outside_writes == 0`; `crates/top-session/src/lib.rs:533-543`). | `achievement_trigger_reset_event_pause_gate_and_softcore_progress` (`crates/top-achievements/tests/offline.rs:365`); `unload_and_disabled_launch_clear_hardcore_active` (`apps/top-app/src/desktop/achievements.rs:2146`) |
| **Confirmed-cut-only frame evaluation** | `Driver` invokes `hook.on_confirmed_frame(memory)` only when `finished` is true at a completed frame cut (`crates/top-runtime/src/driver.rs:1496-1503`), never on speculative run-ahead ticks or mid-field debugger stops. `AchievementsService::do_frame` evaluates against a reusable captured snapshot without blocking on HTTP (`crates/top-achievements/src/service.rs:819-830`). | `confirmed_frame_ticks_once_with_run_ahead_and_skips_mid_field_stop` (`achievement_tests.rs:215`); `idle_reset_and_media_changed_callbacks_fire_deterministically` (`achievement_tests.rs:250`) |
| **Patched-content hashing identity (never inherits base set)** | `hash_cartridge` hashes only resolved output bytes and refuses empty patched bytes (`crates/top-achievements/src/media.rs:128-144`). `validate_content_for_achievements` and `EligibilityPolicy::evaluate` refuse virtual/patched entries without resolved bytes (`media.rs:107-119`, `policy.rs:156-160`). `top-app` passes `ContentIdentity::from_resolved_bytes` with `is_patched` (`apps/top-app/src/desktop/achievements.rs:290-303`). | `cartridge_and_synthetic_disc_hashing_and_unsupported_console` (`offline.rs:275`); `a_patched_launch_reports_altered_integrity_and_a_patch_that_changes_nothing_does_not` (`crates/top-session/src/a2600/tests.rs:1383`) |
| **Token-only auth & credential redaction** | `RetroAchievementsConfig` stores only `username` and `token` with no password field, redacting `token` as `"[REDACTED]"` in `Debug` (`crates/top-runtime/src/config.rs:28-100`). Passwords are held transiently in `ZeroizingString` and wiped immediately after request construction (`crates/top-achievements/src/secret.rs:14-58`, `service.rs:630-642`), and `HttpRequest::drop` zeroes POST bodies (`transport.rs:56-63`). `AchievementEvent::LoggedIn` redacts `token` in `Debug` (`events.rs:198-214`), and `redact_ra_credentials` scrubs passwords, tokens, and auth headers from diagnostic logs (`apps/top-app/src/diagnostic_log.rs:125-170`). | `retroachievements_config_round_trips_comments_and_unknown_keys_without_password` (`achievement_tests.rs:461`); `password_login_token_login_and_logout_redact_secrets` (`offline.rs:216`) |
| **OBS `Game only` suppression (UI polish only)** | `DesktopAchievements::draw_overlays` returns early when `game_only` is true (`apps/top-app/src/desktop/achievements.rs:1655-1664`), invoked from `apps/top-app/src/desktop/layout.rs:534`. This hides HUD overlays and toasts for clean capture without disabling achievement evaluation, unlocking, or Hardcore integrity checks. | `game_only_obs_mode_suppresses_ra_overlays` (`apps/top-app/src/desktop/achievements.rs:2198`) |

### Per-system Gate P conformance tests (`top-session`)

- `gate_p_conformance_md` (`crates/top-session/tests/support/state_tests.rs:2207`)
- `gate_p_conformance_mdcd` (`crates/top-session/tests/support/cd_bram.rs:249`)
- `gate_p_conformance_s32x` (`crates/top-session/tests/mars_video.rs:211`)
- `gate_p_conformance_x32cd` (`crates/top-session/src/x32cd.rs:1844`)
- `gate_p_conformance_sms` (`crates/top-session/src/sms.rs:2347`)
- `gate_p_conformance_gg_pair` (`crates/top-session/tests/gg_pair_session.rs:782`)
- `gate_p_conformance_a2600` (`crates/top-session/src/a2600/tests.rs:1500`)
- `gate_p_conformance_ngp` (`crates/top-session/src/ngp/tests.rs:1423`)
- `gate_p_conformance_mld` (`crates/top-session/src/mld/session/integrity.rs:567`)

---

## 4. Upstream `rcheevos` `src/rc_libretro.c` Disallowed-Options Patch Draft

Exported `library_name`: **`"TopEmu"`** (`crates/top-libretro/src/ffi.rs:1203`).

Per `crates/top-rcheevos/vendor/rcheevos/src/rc_libretro.c:20-23,220-310`:
- A value starting with `,` is a CSV list.
- A value starting with `!` matches everything **except** the given value (or CSV after `!,`).
- Matching is case-insensitive and supports `*` and `?` wildcards.
- Every `value` pointer **must be non-NULL** because `rc_libretro_match_value` dereferences `*match` directly (`rc_libretro.c:265,281`).

### Proposed patch for `RetroAchievements/rcheevos` (`src/rc_libretro.c`)

Place `_rc_disallowed_topemu_settings[]` in alphabetical order between `_rc_disallowed_swanstation_settings` and `_rc_disallowed_vice_settings` (`rc_libretro.c:158-167`), and insert `{ "TopEmu", _rc_disallowed_topemu_settings, 0 }` between `"SwanStation"` and `"VICE x64"` (`rc_libretro.c:198-199`):

```c
static const rc_disallowed_setting_t _rc_disallowed_topemu_settings[] = {
  /* MachineAltering — clock / ROM wait-state / audio synthesis overrides */
  { "HACK-0021", "!1" },                    /* SVP clock multiplier (default: "1") */
  { "HACK-0027", "on" },                    /* 32X fast cartridge ROM access (default: "off") */
  { "md_m68k_clock", "!100" },              /* Mega Drive 68000 clock % (default: "100") */
  { "sms_enhanced_psg", "!off" },           /* Global Enhanced PSG override (default: "game") */
  { "sms_enhanced_psg_game", "!off" },      /* Per-game Enhanced PSG override (default: "saved") */

  /* InformedPresentation — run-ahead & per-channel audio mix / mute overrides */
  { "run_ahead", "!0" },                    /* MD/32X/SMS run-ahead (currently "0" only) */
  { "md_mix_profile", "!model1_va3" },      /* Non-reference mix profile (default: "model1_va3") */
  { "md_board_filter", "off" },             /* Reference board filter is enabled */
  { "md_fm_volume", "!100" },               /* Custom FM volume % (default: "100") */
  { "md_psg_volume", "!100" },              /* Custom PSG volume % (default: "100") */
  { "md_fm_*", "off" },                     /* FM channel mutes md_fm_1..md_fm_6 (default: "on") */
  { "md_dac", "off" },                      /* DAC channel mute (default: "on") */
  { "md_psg_*", "off" },                    /* PSG mutes md_psg_tone_0..2, md_psg_noise (default: "on") */

  /* Neo Geo CD — non-stock BIOS, accelerated CD speed, bypassed copy protection */
  { "top_ngcd_bios", "!original" },         /* Disallow unibios-*, early-top-stock, smkdan, prototype */
  { "ngcd_cd_speed", "!native" },           /* Disallow 1.25x, 1.5x, 2x, 4x, 8x, max */
  { "ngcd_copy_protection", "!on" },        /* Require copy protection "on" (default: "off") */

  /* Neo Geo AES/MVS — non-stock BIOS and run-ahead */
  { "neogeo_bios", ",universe,debug" },     /* Disallow Universe and AES debug BIOS (default: "auto") */
  { "neogeo_run_ahead", "!0" },             /* Disallow 1/2-frame run-ahead (default: "0") */
  { NULL, NULL }
};
```

And in `rc_disallowed_core_settings[]`:

```c
  { "SwanStation", _rc_disallowed_swanstation_settings, 0 },
  { "TopEmu", _rc_disallowed_topemu_settings, 0 },
  { "VICE x64", _rc_disallowed_vice_settings, 0 },
```

### Complete Core Options v2 verification table (exported by `top-libretro`)

Verified against `all_exported_options_carry_expected_enhancement_class` (`crates/top-libretro/src/ffi/options.rs:936-1054`):

| Option key | Class in schema | Values (default bolded) | Disallowed pattern | Source definition |
|---|---|---|---|---|
| `HACK-0021` (`SVP_CLOCK_KEY`) | `MachineAltering` | **`1`**, `1.5`, `2`, `3`, `4` | `"!1"` | `crates/top-host-api/src/lib.rs:27`, `crates/top-session/src/settings.rs:183-199` |
| `HACK-0027` (`X32_FAST_CARTRIDGE_ROM_KEY`) | `MachineAltering` | **`off`**, `on` | `"on"` | `crates/top-host-api/src/lib.rs:25`, `crates/top-session/src/settings.rs:123-127,584-600` |
| `md_m68k_clock` (`MD_M68K_CLOCK_KEY`) | `MachineAltering` | **`100`**, `150`, `200` | `"!100"` | `crates/top-host-api/src/lib.rs`, `crates/top-session/src/settings.rs` (`md_m68k_clock_option`) |
| `sms_enhanced_psg` (`ENHANCED_PSG_KEY`) | `MachineAltering` | **`game`**, `on`, `off` | `"!off"` (strict; `"game"` may resolve to on) | `crates/top-host-api/src/lib.rs:27,41-45`, `crates/top-libretro/src/ffi/options.rs:199-235` |
| `sms_enhanced_psg_game` | `MachineAltering` | **`saved`**, `off`, `on` | `"!off"` (strict; `"saved"` may resolve to on) | `crates/top-libretro/src/ffi/options.rs:197,205-235` |
| `run_ahead` | `InformedPresentation` | **`0`** (future-proofed) | `"!0"` | `crates/top-session/src/settings.rs:236-238,806-815` |
| `md_mix_profile` | `InformedPresentation` | **`model1_va3`**, other profiles, `custom` | `"!model1_va3"` | `crates/top-session/src/settings/audio.rs:12,41-49,74-77,155-161` |
| `md_board_filter` | `InformedPresentation` | **`on`**, `off` | `"off"` | `crates/top-session/src/settings/audio.rs:13,47,118-128` |
| `md_custom_board` | `InformedPresentation` | **`model1_va3`**, other profiles | Covered by `md_mix_profile=custom` | `crates/top-session/src/settings/audio.rs:14,43,81-83,95-112` |
| `md_fm_volume`, `md_psg_volume` | `InformedPresentation` | `0`..`200` (**`100`**) | `"!100"` | `crates/top-session/src/settings/audio.rs:15-16,50-70,74-77` |
| `md_fm_1`..`md_fm_6`, `md_dac`, `md_psg_tone_0`..`md_psg_tone_2`, `md_psg_noise` | `InformedPresentation` | `off`, **`on`** | `"off"` (via `md_fm_*`, `md_dac`, `md_psg_*`) | `crates/top-session/src/settings/audio.rs:17-29,71-77` |
| `top_ngcd_bios` | `None` (conservative) | **`original`**, `unibios-3.3`, `unibios-3.2`, `early-top-stock`, `smkdan`, `prototype` | `"!original"` | `crates/top-libretro/src/ffi/ngcd.rs:27,111-127,165-167` |
| `ngcd_cd_speed` | `Configuration` at `native`; `MachineAltering` when enhanced | **`native`**, `1.25x`, `1.5x`, `2x`, `4x`, `8x`, `max` | `"!native"` | `crates/top-session/src/ngcd.rs:77,171-175,183-226`, `crates/top-core/src/ngcd/options.rs:336-346` |
| `ngcd_copy_protection` | `Configuration` at `on`; `MachineAltering` when `off` (bypass) | **`off`**, `on` | `"!on"` | `crates/top-session/src/ngcd.rs:78,141-143,171-175,229-251`, `crates/top-core/src/ngcd/options.rs:722-737` |
| `neogeo_bios` | `None` (conservative) | **`auto`**, `stock`, `universe`, `debug` | `",universe,debug"` | `crates/top-session/src/neogeo.rs:102,308-321`, `crates/top-libretro/src/ffi/neogeo.rs:306-308` |
| `neogeo_run_ahead` | `Configuration` in schema (`neogeo.rs:434`); refused under integrity claim (`ffi/neogeo.rs:37`) | **`0`**, `1`, `2` | `"!0"` | `crates/top-session/src/neogeo.rs:96,427-435`, `crates/top-libretro/src/ffi/neogeo.rs:37` |

**Note on other options:**
- Registered MD/32X hacks (`HACK-0001`..`HACK-0013`, `HACK-0022`) are exported with `enhancement: None` (`crates/top-libretro/src/ffi/options.rs:960-962`) and should remain tracked if upstream RAdmin requests explicit pinning away from registry defaults.
- **Native-only keys not yet exported by `top-libretro`** (kept blocked by native `top-session` integrity claims; add to `rc_libretro.c` if per-system libretro cores later export them):
  - Atari 2600 (`crates/top-session/src/a2600/mod.rs:78,96-106,1387-1467`): `a2600_standard` (`"!auto"`, `MachineAltering`), `a2600_power_on` (`"!documented"`, `MachineAltering`), `a2600_fast_load` (`"on"`, `MachineAltering`), `a2600_elf_fast` (`"on"`, `MachineAltering`), `a2600_run_ahead` (`"!0"`).
  - Neo Geo Pocket (`crates/top-session/src/ngp.rs:121,129,1567-1606`): `ngp.hle_bios` (`"on"`, `MachineAltering`), `ngp.run_ahead` (`"!0"`).
  - Neo Geo CD (`crates/top-session/src/ngcd.rs:306,939`): `ngcd_run_ahead` (`"!0"`).
- **Note on `neogeo_run_ahead` classification:** `crates/top-session/src/neogeo.rs:434` currently tags `neogeo_run_ahead` as `EnhancementClass::Configuration` even though `crates/top-libretro/src/ffi/neogeo.rs:37` documents it as refused under integrity claims; our `rc_libretro.c` draft conservatively disallows `"!0"`.

---

## 5. Hosted-Core Policy Statement (ADR-0006 Q19)

Per [ADR-0006](adr/0006-frontend-core-contract-and-video-backends.md) §1.6 and Q19:

1. **Empty allowlist by default:** `HostedCoreEligibility::DEFAULT_ALLOWLIST` is `&[]` in `crates/top-libretro-host/src/eligibility.rs:63`. `is_hardcore_eligible` requires an exact `(core_name, core_version, console_id)` match and rejects empty names, empty versions, and console ID `0` (`eligibility.rs:108-122`).
2. **Layered with `rc_libretro` denylist checks, never replaced:** `EligibilityPolicy::evaluate_hosted` (`crates/top-achievements/src/policy.rs:211-286`) first requires an explicit `approved_hosted_cores` entry, and **only then** calls `libretro::is_system_allowed` (`policy.rs:234-250`) and `libretro::is_setting_allowed` over both `hosted.settings` and `integrity.options` (`policy.rs:252-275`).
3. **Why denylist-only is insufficient:** `rc_libretro_is_system_allowed` returns `1` (allowed) for a null, empty, or unknown `library_name` (`crates/top-rcheevos/vendor/rcheevos/src/rc_libretro.c:354-355,369`), pinned by `rcheevos_denylist_treats_empty_core_name_as_allowed` (`crates/top-rcheevos/tests/libretro_conformance.rs:496`).

---

## 6. Policy Unknowns Summary

| ID | Status | Summary & approval action |
|---|---|---|
| [`U-3200`](unknowns/U-3200-ra-hardcore-turbo-and-remap-policy.md) | Partially settled | Single-button turbo/rapid-fire is explicitly allowed in RA Global Rules §Allowed #6. 1-to-1 controller remapping is unstated in `RetroAchievements/docs@37801365`. Obtain written confirmation from RAdmin that 1-to-1 remapping (no multi-action macros) is permitted in Hardcore. |
| [`U-3201`](unknowns/U-3201-ra-hardcore-run-ahead-policy.md) | Open | Run-ahead and preemptive frames are unaddressed in RA docs. TopEmu **forcibly disables** both under Hardcore until RAdmin confirms in writing whether confirmed-cut-only evaluation permits them. |
| [`U-0082`](unknowns/U-0082-ra-md-achievement-byte-order.md) (remaining live checks) | Settled for 68K RAM / PRG / Word RAM / SRAM; live checks open | (1) Verify at least one published live Mega Drive achievement set against `offset ^ 1` Work RAM. (2) Verify 32X SH-2 SDRAM (`$06000000` → RA `$010000..=$04FFFF`) byte order against a published live 32X set reading SDRAM. |
| [`U-0083`](unknowns/U-0083-ra-mcd-word-ram-region-size.md) | Settled for `v12.5.0` | Sega CD Word RAM is capped at 128 KiB (`$090000..=$0AFFFF`) in `rcheevos` `v12.5.0`. Track upstream bumps if expanded to 256 KiB. |
| [`U-0084`](unknowns/U-0084-ra-32xcd-console-id.md) | Settled for `v12.5.0` | 32X CD maps to `RC_CONSOLE_SEGA_CD` (`9`) with Sega CD disc hashing and memory map. |
| Neo Geo CD & AES/MVS live-set byte order | Pending live verification | `NgcdSession` (`crates/top-session/src/achievements.rs:56-59,77-79`) and `NeoGeoSession` (`crates/top-session/src/neogeo/achievements.rs:58-66`) expose linear ascending guest bytes. Confirm against published live sets before enabling submissions for consoles `56` and `27`. |

---

## 7. Owner Pre-Submission Manual Test & Admin Submission Checklist

These steps require a live RetroAchievements account, real media supplied locally by the owner (never committed), and RAdmin communication:

- [ ] **6-month public availability window:** Verify ≥ 6 months have elapsed since TopEmu's first public release (excluding private/closed betas), with public website, GitHub repository (`https://github.com/Tower-of-Power/topemu`), and public release download URLs live.
- [ ] **Live RA account login & credential hygiene:** Sign in with username + password in `top-app`. Confirm `[retroachievements]` in `config.toml` stores only `username` and `token` (no plaintext password), diagnostic logs contain no password/token/auth header, and token-only auto-login succeeds after restart.
- [ ] **Softcore vs Hardcore unlock test:** Test unlocking achievements against live RetroAchievements sets on supported consoles: Mega Drive (`1`), Sega CD (`9`), 32X (`10`, including SDRAM check per `U-0082`), 32X CD (`9`), Master System (`11`), Game Gear (`15`), SG-1000 (`33`), Atari 2600 (`25`), Neo Geo CD (`56`), and Neo Geo Pocket (`14`). Confirm leaderboard submissions and rich presence function when Hardcore is active.
- [ ] **Runtime Hardcore compliance spot-check:**
  - Enabling Hardcore mid-session triggers the `ResetRequired` cold-boot dialog and resets cleanly.
  - Attempting save-state load, rewind, cheats, debugger writes, palette edits, GDB writes, or `RunField` returns an explicit refusal without dropping Hardcore.
  - Creating a save state succeeds without carrying Hardcore authority.
  - Rapid pause/resume hits `CommandError::PauseRateLimited` and shows remaining frames.
  - Toggling `View → Hide interface (for capture)` hides overlays/toasts cleanly while leaving achievement evaluation active.
- [ ] **`Warning: Unknown Emulator` & `User-Agent` check:** Before whitelisting, confirm server/UI shows `Warning: Unknown Emulator` as expected for an unapproved client and verify the exact wire header matches `TopEmu/<version> (<os>) rcheevos/12.5` (upstream `rc_version.h` omits `.0` when `RCHEEVOS_VERSION_PATCH == 0`).
- [ ] **Patched-content check:** Load a soft-patched ROM (e.g., translation/hack) and confirm it hashes the resolved output bytes and never inherits the unpatched base game's set.
- [ ] **Privacy, licensing & monetization package:** Confirm privacy policy link (direct RA communication only, no telemetry), `NOTICE` FOSS inventory (including vendored MIT `rcheevos 12.5.0`), and monetization disclosure (none / free MPL-2.0 software).
- [ ] **Upstream `rcheevos` PR:** Open a PR against `RetroAchievements/rcheevos` proposing the §4 `src/rc_libretro.c` `_rc_disallowed_topemu_settings[]` patch for `library_name = "TopEmu"`.
- [ ] **Submit to `RAdmin`:** Send the approval package via **on-site direct message to `RAdmin`** on `retroachievements.org` (not GitHub issues or Discord), explicitly requesting written rulings on `U-3200` (1-to-1 remapping) and `U-3201` (run-ahead / preemptive frames).
- [ ] **Flip release gate only after approval:** Only after written RAdmin approval, enable `allow_hardcore_in_unapproved_release` for approved release build IDs (`crates/top-achievements/src/policy.rs:109`).

---

## 8. References

- [ADR-0022 — RetroAchievements integration](adr/0022-retroachievements.md)
- [ADR-0005 — Presentation, enhancement and integrity](adr/0005-presentation-enhancement-integrity.md) (§§8–10, §12 Gate P)
- [ADR-0006 — Frontend core contract and video backends](adr/0006-frontend-core-contract-and-video-backends.md) (§§1.5–1.7, Q19)
- Unknowns: [U-0082](unknowns/U-0082-ra-md-achievement-byte-order.md), [U-0083](unknowns/U-0083-ra-mcd-word-ram-region-size.md), [U-0084](unknowns/U-0084-ra-32xcd-console-id.md), [U-3200](unknowns/U-3200-ra-hardcore-turbo-and-remap-policy.md), [U-3201](unknowns/U-3201-ra-hardcore-run-ahead-policy.md)
- External pinned sources (ADR-0022):
  - `RetroAchievements/rcheevos` `v12.5.0` (`1433173220a7eaede6a9ed7a18e94117be1821e0`, MIT) — vendored in `crates/top-rcheevos/vendor/rcheevos/`
  - `RetroAchievements/docs` (`378013658b66fa80239776edee0b09e72f7e2f2d`) — `docs/general/hardcore-compliance-requirements.md`, `docs/guidelines/users/global-leaderboard-and-achievement-hunting-rules.md`, `docs/developer-docs/libretro-core-support.md`
