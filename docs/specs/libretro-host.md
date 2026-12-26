<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Hosted libretro software cores

- Scope **Tier H0** headless software cores and **Tier H1** playable software cores
- Status **Implemented** in the host and runtime. Desktop and CLI entry points are part of [E3.8-8](https://github.com/Tower-of-Power/topemu/issues/1461).

## Behaviour

### ADR-0006 §2 conformance

The host loads trusted native libraries in process, checks the libretro API
version and resolves the required entry points. One live session owns a
loaded image at a time. Core calls run synchronously on the owning thread.
Callbacks use the active session for that thread and return a default if
called outside its scope or re-entered. `probe_info` loads the library and
reads its API version and metadata without running the session lifecycle.
See [ADR-0006 §2](../adr/0006-frontend-core-contract-and-video-backends.md#2-hosting-third-party-libretro-cores)
and implementation evidence [1], [2].

| Phase | Host calls and boundaries |
|---|---|
| Register | Install `retro_set_environment`, video, audio and input callbacks. The core can declare no-content support here. |
| Init | Call `retro_init` with callbacks installed. |
| Load | Call `retro_load_game` with path-backed or in-memory content, or with a null game pointer after `SET_SUPPORT_NO_GAME`. Extended metadata from `GET_GAME_INFO_EXT` is scoped to this call. Content storage stays owned through unload. |
| AvInfo | Read `retro_get_system_av_info` and validate geometry and timing. |
| Ready | Set initial controller devices, then handle device changes, menu display refresh, keyboard events, disk controls, cheats and reset between frames. |
| Run | Invoke registered frame-time and audio-buffer callbacks before `retro_run`. The first input poll latches the frame's input snapshot. |
| State | Call `retro_serialize_size`, `retro_serialize` or `retro_unserialize` with the selected savestate context. |
| Unload | Call `retro_unload_game` once after a successful load. |
| Deinit | Call `retro_deinit` if initialization completed, then release the library. |

Software frames are copied during the callback with their declared pitch. A
null frame duplicates the previous picture after `GET_CAN_DUPE` negotiation.
PCM batches return the number of frames accepted. Runtime notifications are
frame effects and load-time notifications are available through `messages()`.
Speculative runs suppress message effects and restore the previous rumble and
LED levels. See [1], [3], [4].

### Environment callbacks

The table groups supported commands by their earliest tier in ADR-0006
§2.3. Names omit the `RETRO_ENVIRONMENT_` prefix. **Live** includes all
nine phases above within a synchronous core call. A call outside its mask
returns false and records its command and phase, as does an unclassified
command. The option display callback runs in Ready and can read variables
and re-register option schemas through the menu-specific exception.
The ABI table also records the exact numeric IDs and return semantics.
See [1], [3].

| Tier | Commands | Accepted phases |
|---|---|---|
| H0 | `GET_CAN_DUPE`, `GET_SYSTEM_DIRECTORY`, `GET_SAVE_DIRECTORY`, `GET_CORE_ASSETS_DIRECTORY` (alias `GET_CONTENT_DIRECTORY`), `GET_LIBRETRO_PATH`, `GET_LANGUAGE`, `GET_INPUT_BITMASKS`, `GET_INPUT_MAX_USERS` | Live |
| H0 | `GET_LOG_INTERFACE` | Init, with a configured log callback |
| H0 | `SET_SUPPORT_NO_GAME`, `SET_CONTENT_INFO_OVERRIDE`, `SET_PROC_ADDRESS_CALLBACK`, `GET_CORE_OPTIONS_VERSION` | Register |
| H0 | `GET_GAME_INFO_EXT` | Load |
| H0 | `SET_PIXEL_FORMAT` | Load, AvInfo |
| H0 | `SET_ROTATION` | Load, AvInfo, Run |
| H0 | `SET_GEOMETRY`, `SET_SYSTEM_AV_INFO`, `SHUTDOWN`, `GET_VARIABLE_UPDATE` | Run |
| H0 | `SET_INPUT_DESCRIPTORS`, `SET_CONTROLLER_INFO` | Register, Init, Load, Unload |
| H0 | `SET_MEMORY_MAPS` | Load, Unload |
| H0 | `SET_VARIABLES`, `SET_CORE_OPTIONS`, `SET_CORE_OPTIONS_INTL`, `SET_CORE_OPTIONS_V2`, `SET_CORE_OPTIONS_V2_INTL`, `SET_CORE_OPTIONS_UPDATE_DISPLAY_CALLBACK` | Register, Init, Load |
| H0 | `GET_VARIABLE` | Register, Init, Load, Run |
| H0 | `SET_CORE_OPTIONS_DISPLAY`, `SET_VARIABLE` | Live |
| H0 | `SET_SERIALIZATION_QUIRKS`, `SET_PERFORMANCE_LEVEL` | Init, Load |
| H0 | `GET_SAVESTATE_CONTEXT`, `GET_AUDIO_VIDEO_ENABLE`, `GET_THROTTLE_STATE` | Run, State |
| H0 | `GET_FASTFORWARDING`, `GET_TARGET_REFRESH_RATE`, `GET_TARGET_SAMPLE_RATE`, `GET_MESSAGE_INTERFACE_VERSION`, `SET_MESSAGE`, `SET_MESSAGE_EXT` | Live |
| H1 | `SET_SUBSYSTEM_INFO` | Register, Init |
| H1 | `GET_VFS_INTERFACE` (up to v3), `SET_SUPPORT_ACHIEVEMENTS` | Register, Init, Load |
| H1 | `SET_KEYBOARD_CALLBACK`, `SET_FRAME_TIME_CALLBACK`, `SET_AUDIO_BUFFER_STATUS_CALLBACK`, `GET_PERF_INTERFACE`, `GET_RUMBLE_INTERFACE`, `GET_LED_INTERFACE`, `GET_INPUT_DEVICE_CAPABILITIES` | Init, Load |
| H1 | `GET_DISK_CONTROL_INTERFACE_VERSION`, `SET_DISK_CONTROL_INTERFACE`, `SET_DISK_CONTROL_EXT_INTERFACE` | Init, Load |
| H1 | `SET_MINIMUM_AUDIO_LATENCY`, `SET_FASTFORWARDING_OVERRIDE` | Init, Load, Run |
| H1 | `GET_USERNAME`, `GET_JIT_CAPABLE` | Live |

Disk control v1 exposes image labels and paths where provided. Eject,
select and insert run between frames. VFS v3 supplies file and directory
operations, including a seek that returns the resulting byte offset. The
core receives a configured or generic username and a synchronous frame
interval. The first input poll makes analog, mouse, lightgun and pointer
samples available to the core. See [3], [4], [5].

### Serialization quirks

| Core declaration | File save/load | Same-instance features |
|---|---|---|
| No quirks | Available when the core reports a usable size | Rewind and run-ahead are eligible |
| `CORE_VARIABLE_SIZE` | Available. The host acknowledges `FRONT_VARIABLE_SIZE` and asks for the current size before every save. | Rewind and run-ahead can use buffers of different lengths |
| `SINGLE_SESSION` | Both operations return `StateError::Unsupported` | Rewind and run-ahead remain eligible |
| `INCOMPLETE` | Available | Rewind is inexact and run-ahead is disabled |
| `MUST_INITIALIZE` | A zero size leaves saves unavailable until a later query succeeds | Retry after frames have run |
| `ENDIAN_DEPENDENT`, `PLATFORM_DEPENDENT` | The host exposes these flags. ADR-0006 §2.6 requires platform tagging and mismatch refusal in a portable state file format. | No additional same-instance restriction |

Restrictions combine when flags are reported together. Size zero is
unsupported, and growth beyond the first usable size without
`CORE_VARIABLE_SIZE` returns `StateError::Invalid`. The capability checks
describe eligibility at the host boundary. A core can still refuse a
particular serialization or restore. See [6].

### Discovery and durable data

`CoreCatalog` scans configured directories for libraries with the platform
suffix (`.dll`, `.dylib` or `.so`). It deduplicates canonical paths and
orders entries by display name and path. `CoreInfoFile` reads metadata from
`<stem>.info` next to the library, then from `info/` in that directory, then
from `info/` in its parent. The metadata supplies names, extensions, firmware
requirements and flags such as no-content support. An entry without an
`.info` file uses its stem as the display name and declares no extensions.
Extension matches are case-insensitive. Discovery does not execute the
library. `CoreProvider` lists descriptors and resolves stem IDs to paths.
`DlProvider` scans configured directories and supports rescanning.
`BundledProvider` reads a single bundle directory. See [2], [7].

Hosted SRAM uses raw `.srm` bytes via `RETRO_MEMORY_SAVE_RAM`. The runtime
copies the available prefix into the core at startup and samples changes
from retained frames for persistence. It holds a write request until the
writer acknowledges completion. SRAM is separate from serialized frame
states and can be used by cores with no state support. See [8] and
[ADR-0006 §2.6](../adr/0006-frontend-core-contract-and-video-backends.md#26-states-run-ahead-rewind-and-the-rest-for-hosted-cores).

### RetroAchievements

Under ADR-0006 Q19, the hosted Hardcore allowlist starts empty. A supported
hosted session is Softcore-only by default. An explicit core name, version
and console match must still pass integrity checks and the `rc_libretro`
core and option restrictions. Achievement reads use a live zero-copy
`hosted_memory_view()` snapshot captured on the core thread via
`capture_from_slices()`, copying only `rc_libretro`-mapped blocks (preserving
null-filler gaps and falling back to raw `SYSTEM_RAM` / `SAVE_RAM` buffers).
See [9].

### Desktop and headless launch

Startup creates an empty `Libretro` directory under the active data root.
For a default installation this is `Documents/TopEmu/Libretro`. An installation
using the older Documents root scans `Documents/Tower of Power/Libretro`.
The scanner then checks the sibling `Cores` directory if present, followed
by `[libretro].cores_dirs` in order. Canonically identical directories count
once. **Settings → Libretro cores** shows the default folder and lets you
add directories, rescan or choose a library and content.

Supply a trusted library yourself. An existing file wins over an ID. Otherwise
pass the library stem with or without its final `_libretro`. The first
matching directory wins, with an exact stem preferred within that directory.
Discovery reads filenames and optional `.info` files without loading code.

| Entry point | Invocation |
|---|---|
| Desktop override | `topemu --core ID-OR-PATH [ROM]` |
| Headless runner | `topemu --headless-libretro ID-OR-PATH [ROM] [--fields N]` |
| Headless script | `open_libretro` operation with a library path |
| [MCP](../tools/mcp.md#hosted-libretro-cores) | `libretro.cores`, then `session.open` with `system` set to `libretro`, a `core` and a `rom` |

Omit the ROM only for a core that supports contentless loading. Headless
launch runs without opening an SDL window or audio device. See [10].

## Claims, citations and confidence

The lifecycle and callback rules above are TopEmu's software contract.
Source citations identify implemented behaviour. ADR-0006 and E3.8-8
identify requirements for the broader frontend integration.

1. Phase definitions and command masks in `crates/top-libretro-abi/src/environment.rs:11-23`,
   `crates/top-libretro-abi/src/environment.rs:73-88` and `crates/top-libretro-abi/src/environment.rs:109-211`.
   Thread-local dispatch, boot (sparse controller-info extent via `rposition`)
   and teardown in `crates/top-libretro-host/src/ffi.rs:415-438`,
   `crates/top-libretro-host/src/ffi.rs:539-576`, `crates/top-libretro-host/src/ffi.rs:1363-1472`
   and `crates/top-libretro-host/src/ffi.rs:1989-2004`.
2. Library symbols, image lease and metadata in `crates/top-libretro-host/src/ffi.rs:1134-1199`
   and `crates/top-libretro-host/src/ffi.rs:1245-1351`.
3. Environment payload handling and menu calls in `crates/top-libretro-host/src/ffi.rs:578-989`
   and `crates/top-libretro-host/src/ffi.rs:1499-1542`. Schema decoding in
   `crates/top-libretro-host/src/ffi/registration.rs:77-168`.
4. Frames, input latching (`JOYPAD` queries accepted under `ANALOG`) and
   non-speculative message/effect staging in `crates/top-libretro-host/src/ffi.rs:992-1038`,
   `crates/top-libretro-host/src/ffi.rs:1106-1135`, `crates/top-libretro-host/src/ffi.rs:2161-2238`,
   `crates/top-libretro-host/src/ffi/input.rs:6-12`, `crates/top-libretro-host/src/ffi/input.rs:76-135`
   and `crates/top-libretro-host/src/ffi/frontend.rs:28-110`. Runtime rotation mapping in
   `crates/top-runtime/src/libretro.rs:359-365`.
5. Media control in `crates/top-libretro-host/src/ffi.rs:1615-1642` and
   `crates/top-libretro-host/src/ffi.rs:2006-2073`. VFS table, seek and symlink
   resolution in `dirent_is_dir` in `crates/top-libretro-host/src/ffi/vfs.rs:20-40`,
   `crates/top-libretro-host/src/ffi/vfs.rs:143-163` and `crates/top-libretro-host/src/ffi/vfs.rs:345-351`.
   Rumble, LEDs and perf in `crates/top-libretro-host/src/ffi/frontend.rs:131-251`.
6. Quirk decoding in `crates/top-libretro-host/src/ffi/quirks.rs:4-41`. Negotiation
   and state policy in `crates/top-libretro-host/src/ffi.rs:657-666`,
   `crates/top-libretro-host/src/ffi.rs:1474-1497`, `crates/top-libretro-host/src/ffi.rs:1943-1987`
   and `crates/top-libretro-host/src/ffi.rs:2240-2270`. Rewind retry in
   `crates/top-runtime/src/libretro.rs:450-465`.
7. Catalog, info parser and providers in `crates/top-libretro-host/src/catalog.rs:47-235`,
   `crates/top-libretro-host/src/info.rs:65-165` and `crates/top-libretro-host/src/provider.rs:25-116`.
8. Save RAM access in `crates/top-libretro-host/src/ffi.rs:1826-1857`. Import,
   sampling and write acknowledgment in `crates/top-runtime/src/libretro.rs:172-175`,
   `crates/top-runtime/src/libretro.rs:257-269`, `crates/top-runtime/src/libretro.rs:309-338`
   and `crates/top-runtime/src/libretro.rs:409-423`.
9. Q19 adapter, live `hosted_memory_view()` / `capture_from_slices()` wiring and
   policy in `crates/top-libretro-host/src/ffi.rs:1705-1770`,
   `crates/top-runtime/src/libretro.rs:289-291`,
   `crates/top-achievements/src/hosted.rs:160-335`,
   `crates/top-achievements/src/hosted.rs:607-640` and
   `crates/top-achievements/src/policy.rs:113-118`.
10. [E3.8-8 launch contract](https://github.com/Tower-of-Power/topemu/issues/1461)
    and desktop labels in `locales/en-US/shell.ftl:962-964` and
    `locales/en-US/settings.ftl:735-778`.

## Divergences and deferred work

Tier H2 GPU contexts are deferred to E7.5. `SET_HW_RENDER` returns false.
If the core then refuses to load, the host surfaces
`LoadError::HardwareRenderUnsupported(api)` with the requested API, such as
OpenGL Core 3.3. A core that falls back to software can finish loading.
See `crates/top-libretro-host/src/ffi.rs:539-550`,
`crates/top-libretro-host/src/ffi.rs:1433-1444` and
`crates/top-libretro-host/src/ffi/frontend.rs:109-126`.
Subsystem metadata registration is supported at H1. The current loader
entry point is `retro_load_game`. ADR-0006 §2.8 also describes a future
`retro_load_game_special` path. See [1], [3].

## Test expectations

- The pinned stable and development headers form the C ABI oracle for
  environment command IDs, layouts and signatures.
- The H0 synthetic core exercises lifecycle order, software pitch,
  duplication, dynamic AV, PCM back pressure and serialized continuation.
- The H1 synthetic core exercises option schema versions and menu callbacks,
  state restrictions, frontend effects, input, disk and VFS interfaces,
  SRAM and cheats, metadata probing and a typed H2 refusal. The metadata
  tests also exercise discovery and provider resolution without C fixtures.
- `tools/libretro-fixtures.py` builds both C fixtures from the verified
  stable header and runs their ignored integration tests. The fixtures
  contain project-authored data and require no games, BIOS or firmware.
