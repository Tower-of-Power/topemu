# ADR-0006 — Frontend core contract and video backends

- Status: **ACCEPTED** (revision 2), accepted on 2026-11-30 by the
  orchestrator under the owner's delegation. Owner questions Q15–Q19
  answered in `docs/unknowns/OWNER-QUESTIONS.md`; Q17: the extension
  header is MIT. Amended by
  [ADR-0007](0007-amendments-from-first-implementation.md) (proposed).
  Amended by [ADR-0013](0013-debugger-stop-and-replay.md) (accepted r2) — §1.2: stop payload.
  Amended by [ADR-0014](0014-frontend-toolkit.md) (accepted) — §4.1: the crate list and the banned set; reading notes for §§2.5, 3.1, 3.2, R4, P7: the desktop shell is `top-app`.
  Amended by [ADR-0065](0065-controls-pointers-and-vibration.md) (accepted) — §1.7: a vibration level names a device path.
  Amended by [ADR-0078](0078-auxiliary-screen-parts.md) (accepted) — §1.2: optional `CoreSession::aux` host boundary for docked auxiliary-screen parts.
  Amended by [ADR-0089](0089-machine-status-orientation-and-icons.md) (accepted) — §1.2 adds the optional `CoreSession::machine_status` query for screen orientation and panel lights.
- Date: 2026-11-29
- prior discussion (E3.0). Author: fable-5.2. Independent review:
  `docs/research/reviews/adr-0006-review-astra.md` (gpt-6.2-astra, verdict
  "accept with changes"). Revision 2 applies that review. Section 8 lists
  where I kept my own position, section 9 the revision history.
- Replaces: ADR-0001 decision item 3 (presentation). Extends item 1
  (libretro). Item 4 (input: SDL3 on desktop, native providers on mobile) is
  unchanged in substance. ADR-0001's status line says "items 3 and 4 are
  amended", but its amendment text changes presentation and the libretro
  position only. The one new consequence for SDL is in 2.5: it is now also a
  video dependency on desktop, and its main-thread rule binds that use.
  ADR-0001's status line should be corrected when this ADR is accepted; this
  revision edits no other file.
- Inputs: `docs/VISION.md`, ADR-0001 and its owner amendment,
  `docs/research/reviews/stack-review-fable.md`,
  `docs/research/reviews/stack-review-astra.md`, `ROADMAP.md`.

**Evidence tags.** `[V]` checked for revision 1 against a primary source
(header, manifest, registry, policy page). `[V2]` checked or re-checked for
revision 2 against the pinned sources in section 7. `[S]` taken from a
search-result summary only. `[R]` recalled, not checked. Anything tagged
`[R]` or `[S]` must be confirmed by the epic that depends on it.

---

## 0. Decision in brief

1. **The base contract is our own, and it is shaped like libretro.** One
   object-safe Rust trait, `CoreSession`, crossed a handful of times per
   frame. Wherever libretro already has a concept (pixel formats, port /
   device / id input model, AV info, core options v2, disk control, memory
   descriptors, savestate contexts, AV-enable flags), the trait uses
   libretro's semantics and units, so both adapters are table-driven.
2. **Two adapters, one in each direction, each with a declared capability
   profile.** `top-libretro` exports our systems through the libretro ABI for
   RetroArch (profile in 1.5). `top-libretro-host` loads third-party libretro
   cores and presents them to our runtime as a `CoreSession` (profile in
   2.9). The promise is "a core inside the profile runs, and one outside it is
   refused with the unmet requirement named", not "any core runs". Our own
   frontend runs our own systems through the native trait, never through the
   ABI.
3. **Every feature the owner listed fits what stable RetroArch offers
   today.** The latest release, v1.22.2, has four savestate contexts and the
   AV-enable flags `[V2]`; our core meets it with self-contained state
   buffers. Managed same-instance savestates and the execution-phase query
   exist only in the development header, as experimental calls `[V2]`. They
   are optional accelerations, tested on a pinned development build, and
   nothing depends on them. Four things need an extension: the debugger and
   probe surface, timestamped sub-frame host events, the layer-stack side
   channel, and structured integrity and hack reports.
4. **The extension is discovered through
   `RETRO_ENVIRONMENT_SET_PROC_ADDRESS_CALLBACK`**, which the header defines
   for exactly this purpose `[V]`. One symbol, `top_ext_query`, returns
   versioned tables with a defined lifetime; authority is checked on every
   mutating call, not when a table is handed out (1.4). RetroArch has no
   consumer for it: neither its stable nor its development dispatcher handles
   that command `[V2]`.
5. **A hosted core's hardware context is a constraint on backend
   selection.** Among the backends that can serve the request, the user's
   preference wins, then the system default. No cross-API texture sharing.
   libretro has no Metal context type `[V]`. On Apple platforms native and
   software cores present on Metal; a hosted hardware core runs only on Vulkan
   over MoltenVK or on the system GL / GLES, and only when the device
   satisfies what it asked for (2.4, 3.5).
6. **One presenter trait, six backends:** D3D11, D3D12, Vulkan, Metal,
   OpenGL/GLES, and SDL (`SDL_Renderer`, whose `software` driver is the
   floor). Each backend is qualified for three things separately: presenting
   a frame, drawing the UI, and running shader presets (3.2).
7. **One egui painter, not six,** for a mesh-only application UI. Every
   backend implements a five-call 2D primitive (textures plus a clipped,
   textured, premultiplied triangle mesh). egui paint callbacks are excluded
   (3.4).
8. **One core thread; presentation affinity is per backend.** A single thread
   makes every call into a core. Where the presenter lives depends on the
   backend: the core thread for a hosted hardware core, the shell's main
   thread for SDL, either for the rest (2.5).
9. **Two store release profiles, and no third-party core in either by
   default.** iOS App Store: cores are signed frameworks inside the reviewed
   bundle, and never use a JIT. Google Play: native code comes only from
   Google Play. The two rules are different and are stated separately (2.2).
10. **wgpu, `egui-wgpu` and `egui_glow` leave the dependency tree.** The
    three-way version lock from my review is replaced by one lock per backend
    against slow-moving binding crates, checked in CI.
11. **Output, state recovery and external effects are three separate
    things.** Effects that leave the machine are staged per frame and
    committed at a confirmed-frame boundary (1.7).

---

## 1. The core contract

### 1.1 Options

| option | verdict |
|---|---|
| A. libretro ABI as the internal contract (our frontend is "just a libretro frontend", our systems are "just cores") | **Reject.** |
| B. Native contract with no relation to libretro, plus a best-effort adapter | **Reject.** Two vocabularies drift, and the adapter becomes a second product. |
| C. Native contract that keeps libretro's semantics and units at the boundary, with a table-driven adapter in each direction | **Accept.** |

Why not A. The per-frame cost of the ABI is not the problem: `retro_run`, one
video callback, one audio batch and a few dozen input reads are negligible.
The problems are structural:

- A libretro core is one instance per loaded library image, and its callbacks
  carry no instance pointer `[V2]`. Two machines in one process therefore
  need two images of the library, which is how second-instance run-ahead
  works `[R]`. That is unavailable to a statically linked core, it shares
  nothing between the instances, and it is not something the MCP server
  (several sessions), parallel tests, netplay spectators and the lockstep
  harness should be built on.
- `retro_run` returns only at a frame boundary. The debugger must stop
  mid-instruction (ADR-0004).
- Input is polled. Our core has one door for outside input: a timestamped
  host-event queue (my review, section 3).
- State is copied into a buffer the frontend owns. That is fine for files and
  for run-ahead, but it is the wrong primitive for the rewind and rollback
  drivers that live in `top-session`.

Why C satisfies the owner's requirement. "As libretro-compatible as possible"
is a property of what a user can do, not of our internal call graph. With C,
our systems run in RetroArch with the standard feature set, libretro cores
inside the hosted profile run in our frontend, and a future system can arrive
either as a hosted core or as a native `top-*` system. The rule that keeps C
honest:

> A concept that exists in libretro is never redefined in `CoreSession`. It
> may be extended, and the extension must be droppable without changing
> emulation results.

The adapters are not lossless in both directions, and revision 1 was wrong to
say so. The exported core loses exact input timestamps (1.3), and a hosted
core has no probe, no layers and no determinism claim (2.6). Each loss is
listed in the adapter's profile.

### 1.2 The native contract (signatures only)

```rust
// crate top-host-api — no dependency on runtime, graphics or libretro
pub trait CoreSession {
    fn info(&self) -> &CoreInfo;                 // name, version, build id, systems, content types
    fn caps(&self) -> &SessionCaps;              // the capability profile in force (1.5, 2.9)
    fn av_info(&self) -> AvInfo;                 // geometry, aspect, exact-rational fps, sample rate
    fn options(&mut self) -> &mut dyn OptionSet; // the settings schema; equals core options v2
    fn ports(&mut self) -> &mut dyn PortSet;     // controller info, device per port
    fn media(&mut self) -> Option<&mut dyn MediaControl>;  // equals disk control ext
    fn memory(&self) -> &dyn MemoryMap;          // descriptors with lifetime and read-only flags
    fn push_event(&mut self, ev: HostEvent);     // pads, reset, disc, toggles (timestamp optional)
    fn run_frame(&mut self, ctl: RunControl, out: &mut FrameOutputs<'_>) -> RunOutcome;
    fn save_state(&mut self, ctx: StateContext, sink: &mut dyn StateSink) -> Result<StateToken, StateError>;
    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError>;
    fn release_state(&mut self, token: StateToken);
    fn reset(&mut self, kind: ResetKind);
    fn integrity(&self) -> IntegrityReport;      // options in force, hacks, enhancement classes
    // optional facets: None for a hosted third-party core
    fn probe(&mut self) -> Option<&mut dyn Probe>;
    fn layers(&mut self) -> Option<&mut dyn LayerTap>;
}

pub struct RunControl {
    pub video: bool,               // RETRO_AV_ENABLE_VIDEO
    pub audio: bool,               // RETRO_AV_ENABLE_AUDIO
    pub audio_never_needed: bool,  // RETRO_AV_ENABLE_HARD_DISABLE_AUDIO
    pub phase: ExecutionPhase,
}
pub enum ExecutionPhase { Retained, Replay, Speculative }
pub enum StateContext { File, SameInstance, SameBinary, Netplay, SameInstanceManaged }
pub enum RunOutcome { FrameDone, Stopped(StopReason) }   // Stopped: native cores only

pub struct FrameOutputs<'a> {
    pub video: VideoOut<'a>,
    pub audio: &'a mut dyn AudioSink,
    pub effects: &'a mut dyn EffectSink,   // staged, never performed by the core (1.7)
}
pub enum VideoOut<'a> { None, Duplicate, Software(FrameRef<'a>), Hardware(HwFrame) }
```

- The three booleans are bits 0, 1 and 3 of `retro_av_enable_flags` `[V2]`.
  They are **output requests**. They never change machine state: audio
  synthesis state, raster state, timers and DMA advance identically whether
  or not delivery is requested, which is also the header's rule `[V2]`.
  `audio_never_needed` is the secondary-instance flag: it promises the state
  will never be saved, and only then may a core stop synthesising. Our native
  systems ignore it in v1.
- Bit 2, `FAST_SAVESTATES`, is not in `RunControl`. The header deprecates it
  in favour of the savestate context `[V2]`, so the adapters translate it to
  and from `StateContext` (section 8, D1).
- `StateContext` is `retro_savestate_context` value for value `[V]`.
  `ExecutionPhase` says what happens to the **state** a run produces, not to
  its output. Neither says a frame is final; 1.7 defines that.
- `VideoOut` gives every frame form an explicit representation: nothing
  requested, a duplicate, a software frame borrowed until the next call into
  the session (width, height, pitch that may be padded, pixel format), or a
  hardware frame with a bounded lease (2.4).

Implementors:

- `NativeSession<S: System>` in `top-session`. Generic over the statically
  composed system from `top-core`. The trait is the only dynamic dispatch, and
  it happens O(1) times per frame. Bus cycles, chips and the scheduler stay
  monomorphised, and `FrameOutputs` hands the frame and the audio out by
  reference, with no copy. This is what "no per-frame overhead from the ABI"
  means here.
- `LibretroSession` in `top-libretro-host` (section 2).

`top-libretro` implements the `retro_*` entry points by driving a
`NativeSession`. It is the same type the runtime uses, so there is one code
path to test.

### 1.3 Feature by feature

"Stable" means it works in RetroArch v1.22.2 with no extension. "Dev" means it
needs calls that exist only in the development header.

| our feature | stable | extension | how |
|---|---|---|---|
| Savestates for run-ahead, rewind and netplay | **yes** | none | Self-contained buffers in the four ordinary contexts `[V2]`: `RUNAHEAD_SAME_INSTANCE` may hold pointers, `RUNAHEAD_SAME_BINARY` is pointer-free bytes, `ROLLBACK_NETPLAY` is the compact portable encoding with big-endian integers as the header requires `[V]`, `NORMAL` is the versioned file format. When the host declines the context query the core writes `NORMAL`. `retro_serialize_size` is one bound computed after load from the actual media, mapper RAM and machine configuration. It covers every context and never grows between load and unload, as the header requires `[V2]`. |
| Fast dirty-page snapshots | **dev only** | none | The core registers `SET_SAVESTATE_LIFETIME` (id 105, experimental) `[V2]`. Only after the frontend **accepts** it, and only in `SAME_INSTANCE_MANAGED` context, `retro_serialize` writes a small token naming an internal dirty-page snapshot; the `release` callback frees it. The header caps the frontend at 16 live managed states `[V2]`. Refused or absent: the row above. |
| Run-ahead, preemptive frames, rewind in RetroArch | **yes** | none | Hidden frames skip delivery through the AV-enable flags `[V2]`. What happens to external effects is in 1.7. The execution-phase query (id 106) is dev only `[V2]` and refines it. |
| Chip-variant, model, region, board selection | **yes** | none | Core options v2 with categories, rendered from the one settings schema. A change is a host event; some apply at next reset. |
| Multi-disc | **yes** | none | `SET_DISK_CONTROL_EXT_INTERFACE` `[V]`, plus m3u. |
| Cart + disc (32X CD with cart, Mega CD with RAM or lock-on cart) | **yes**, twice | none | `SET_SUBSYSTEM_INFO` with `retro_load_game_special` `[R]`. Also a **manifest content type** (a small text file naming cart, discs, patches and overlays), because subsystem loading is awkward in RetroArch's menu. The manifest also carries "a hack is a library entry pointing at original + patch". |
| Light guns | **yes** | none | `RETRO_DEVICE_LIGHTGUN` with `SCREEN_X/Y`, `IS_OFFSCREEN`, `TRIGGER`, `RELOAD`, `AUX_A..C`, `START` `[V]`; `RETRO_DEVICE_POINTER` for touch; Menacer and Justifier as subclasses (the header uses a Justifier subclass as its own example `[V]`). HV-latch timing is computed inside the core from the screen position. |
| Multitaps | **yes** | none | `SET_CONTROLLER_INFO` per port, Team Player and EA 4-Way Play as port devices, up to eight pads. |
| Keyboard, mouse | **yes** | none | `RETRO_DEVICE_KEYBOARD` with the keyboard callback, `RETRO_DEVICE_MOUSE`. |
| RetroAchievements memory, RAM cheats | **yes** | none | `SET_MEMORY_MAPS` with one descriptor per region and `RETRO_MEMDESC_BIGENDIAN` `[V]`, plus `retro_get_memory_data`. Layout obligations in 1.5. |
| Save RAM | **yes** | none | Exposed through `retro_get_memory_data`. The host owns the file; the core never writes one (1.7). |
| State-altering enhancements (overclock, cheats, patches) | **yes** | report only | Core options in an "Enhancements" category. Each carries an integrity class in the schema and is recorded in states. |
| Hack visibility | **partly** | `top_hacks` | Stable: `SET_MESSAGE_EXT` at load and on every toggle, the log interface, the savestate header, and one enable toggle per registered hack in a "Hacks" category so the user can see and switch each one. The structured list (id, reason, issue link) needs the extension. |
| Integrity mode | **partly** | `top_integrity` | See 1.6. |
| Presentation-only enhancements (tile packs, HD ASIC, FMV overlay) | **limited** | `top_layers` | Stable: only what the core can composite on the CPU and hand to `video_refresh` at a larger size. The GPU compositor and FMV overlay live in our runtime and read the layer-stack side channel. The development header has a frontend video-decode interface (id 99) `[V2]` that could carry FMV overlays in RetroArch later. Not planned for v1. |
| Probe, debugger, MCP | **memory only** | `top_probe` | Stable gives memory read/write through the maps. Registers, breakpoints, watchpoints, traces, the bus-cycle stream, code/data logging, device viewers and stepping below a frame need the extension. The MCP server is `top-mcp` (headless) and our runtime. It is not reachable inside RetroArch. |
| Timestamped sub-frame host events (TAS, exact latch timing) | **approximated** | `top_events` | Stable: inputs are stamped at frame start, or at the game's first port read when the "late poll" option is on. Exact timestamps need the extension. A frame-start approximation cannot reproduce every timestamped native input, so hash comparisons between the native and the exported path use scripts whose inputs change only at frame start (1.5). |
| Stop mid-frame, two machines in one process | no | native only | Not expressible in the ABI. Our runtime, CLI and MCP use the native trait. |
| Rollback netplay | RetroArch's own | native only | RetroArch's state-based netplay works because we serialise deterministically and set no platform-dependent quirk. Our GGRS rollback is a feature of our frontend. Peers handshake first: core version and build id, content and disc identities, patches, firmware, and every behaviour-affecting option. A mismatch refuses the session. A state transfer cannot repair a different immutable disc, or a frontend that reapplies divergent options afterwards. |

### 1.4 The extension interface

Discovery, verified against the header text `[V]` `[V2]`:
`SET_PROC_ADDRESS_CALLBACK` (id 33) "allows cores to define their own
extensions to the libretro API", must be called from `retro_set_environment`,
asks that extensions be "prefixed with the name of the frontend or core that
defines them", requires the frontend to keep its own copy of the interface,
and warns that the interface "may be called at any time, even before this
environment call returns".

```c
/* include/top_libretro_ext.h */
#define TOP_EXT_ABI_MAJOR 1
struct top_ext_header { uint32_t size; uint16_t major; uint16_t minor; };  /* first member of every table */

/* The host resolves "top_ext_query" through the copied
 * retro_get_proc_address_interface and casts the result to this type. */
typedef const struct top_ext_header *(RETRO_CALLCONV *top_ext_query_t)(const char *table, uint32_t major);
/* tables: "top_integrity", "top_hacks", "top_probe", "top_events", "top_layers" */
```

Discovery and versioning:

- **One lookup symbol, no new environment ids, no extra exported symbols.**
  The core never probes for a particular frontend. A frontend that does not
  know `top_ext_query` never asks for it, so RetroArch is unaffected whether it
  accepts or rejects the registration.
- `top_ext_query` returns **null** for an unknown table name, and for a
  `major` the core does not implement. Within one major a table is
  append-only: `minor` counts additions and `size` bounds what may be read. A
  consumer checks `major` and `size` before touching a member. A removal or a
  change of meaning is a new major. A core may serve two majors side by side.

Lifetime:

- Tables are static data in the library image. A table pointer, and every
  function pointer inside it, is valid from the moment `retro_set_environment`
  registers the interface until the library is unloaded. The host drops them
  all before it unloads the library.
- Querying and operating are separate. A query may arrive at any time, even
  during registration, so it touches no session state. A table function
  called with no loaded session returns `TOP_EXT_ERR_NO_SESSION`.
- A buffer a table function returns (a string, a list) stays valid until the
  next call into the same table or until `retro_unload_game`, whichever comes
  first. Each function documents which one applies. The host copies what it
  keeps.
- Extension calls happen on the core thread, between `retro_run` calls, unless
  a table says otherwise.

Authority:

- **Integrity is checked on every mutating call, at the time of the call.**
  Holding a table grants nothing. A `top_probe` poke, a breakpoint that
  pauses, a `top_events` injection, and an MCP memory write all pass the same
  gate in `top-session` (1.6). A table obtained before integrity mode was
  switched on is refused after it.
- A host declaration of policy through `top_integrity` is an input to that
  gate, not a bypass of it. Under RetroArch nobody declares one, so the
  mutating and pausing functions answer "refused" there.
- The extension is never needed for correct emulation. Removing every
  extension call must leave frame, audio and state hashes unchanged, except
  for calls that are host events by definition (`top_events`).

Scope:

- Each table is a generated `extern "C"` projection of the same Rust facet the
  native trait exposes (`Probe`, `LayerTap`, …). It is not a second
  implementation.
- Tables ship when their consumer exists. v1: `top_integrity`, `top_hacks`,
  and a minimal `top_probe` (registers, memory by address space, frame-exact
  breakpoints).
- **The released core does not promise sub-frame debugging in v1.** The ABI
  has no way to return from `retro_run` in the middle of a frame and resume
  later, so that needs an explicit stop / inspect / resume protocol: the run
  ends early with a duplicate frame, `top_probe` reports the stop reason and
  the emulated time, and the next `retro_run` resumes. That protocol is a
  later minor of `top_probe`, with its own tests. The native MCP server and
  our debugger do not need it. They call the resumable session directly.

Who uses it, honestly: not our own frontend, which goes native, and not
RetroArch. It exists so the released `.so` / `.dll` / `.dylib` is not a
second-class build for other hosts (TAS frontends, achievement-authoring
tools, our own agents driving a release binary), and so CI can load our core
through our own host and compare hashes with the native path.

### 1.5 Capability profile and conformance of the exported core

**Two pinned RetroArch builds.** Revision 1 treated the development header as
RetroArch's behaviour. The review compared the two, and I re-checked its
findings `[V2]`: the latest release on GitHub is v1.22.2 (published
2025-11-20); its vendored header ends at environment id 81; the development
header (libretro-common `ae22debd`, byte-identical to the one vendored in
RetroArch `7d727536`) continues to 107.

| capability | stable v1.22.2 | development (`7d727536`) | what our core does |
|---|---|---|---|
| AV enable (47), savestate context (72) | dispatched; four contexts | dispatched; five contexts | Baseline. If the context query is declined, write `NORMAL`. |
| Managed lifetime (105), execution phase (106) | not in the header, not dispatched | experimental; lifetime registration is compiled only into run-ahead builds | Optional. Emit tokens only after an accepted registration and only in managed context. Test acceptance and refusal. |
| Ids 82–87 and 93–107 (netplay client index, executable-memory allocation, float audio, memory status, VFS authorized locations, video decode, shared-context interface 104, calendar time, …) | not in the header | present, mostly experimental | Our core calls none of them in v1. |
| Vulkan render v5, negotiation v2 | yes | yes | Not used by our core. Relevant to hosting (2.4). |
| D3D11 and D3D12 render interfaces | v1 only; the negotiation-support query answers Vulkan or version zero | v2 exists and is reached through a **version 1 negotiation interface** | Not used by our core. Relevant to hosting (2.4). |
| Core procedure lookup (33) | defined in the header; no case in the dispatcher | the same | A refused registration is the expected result. The core continues identically. |
| Core options v2 (67) | yes | yes | After the options-version query, a `false` from the v2 setter means "no categories". The options are registered anyway `[V2]`, so the core must not register them a second time through v1. |

These are source checks. Build flags and the active video driver still decide
what answers at run time, so the conformance job records what each pinned
binary actually returned.

**The conformance job** (prototype P9, then E3.5) runs both pinned builds:

- Stable must pass everything below with self-contained state buffers.
- Development must additionally pass the managed-state cases: restores out of
  order, exactly one release per successful save, the 16-live-state limit,
  and release before hardware-context destroy, `retro_unload_game` and
  `retro_deinit` `[V2]`.
- A **decline-everything host** (our own test host that answers `false` to
  every optional environment call) must still boot, run, save and load.
- The **loop-back test** loads our core through `top-libretro-host`, performs
  the positive `top_ext_query` discovery that RetroArch never will, and
  compares frame, audio and state hashes with the native path, using the
  same frame-start input scripts on both sides.

What both builds are tested for:

- Core options v2 generated from the settings schema; no option exists only in
  one frontend.
- Savestates in every context, a size that never grows, round-trip fuzz.
  Rewind, run-ahead (single and second instance), preemptive frames.
  Second-instance run-ahead loads our library twice, so nothing mutable may
  live outside the library image.
- The effect cases of 1.7.
- Netplay smoke test between two instances; no serialisation quirk flags.
- Disk control (eject, swap, labels, initial index), m3u, subsystem load,
  manifest load, `SET_SUPPORT_NO_GAME` for BIOS boot.
- Controller info for every peripheral in M9, input descriptors, bitmasks.
- `SET_GEOMETRY` and `SET_SYSTEM_AV_INFO` on H32/H40, interlace and region
  changes.
- **Memory maps matching what RetroAchievements already expects** `[V]`
  (rcheevos `rc_consoleinfo.c`): Mega Drive: 68000 RAM `$FF0000` as RA
  `$000000–$00FFFF`, then cartridge RAM. Sega CD: 68000 RAM, then 512 KiB
  PRG-RAM, then a Word RAM region at RA `$090000–$0AFFFF`. 32X: 68000 RAM,
  then 256 KiB of 32X RAM at SH-2 `$06000000`, then cartridge RAM. The check
  writes asymmetric byte patterns and reads them back through rcheevos'
  address mapping, across bank switches. Open items are listed in section 7.
- Getting into RetroArch's own store builds is libretro's decision. Their
  documentation says they ship only in-house cores or cores whose upstream
  approves `[V]`. MPL-2.0 permits it.

### 1.6 Integrity across three hosts

**One gate, checked at the point of mutation.** `top-session` has a single
integrity gate. Every mutating entry calls it at the time of the call: a
user state load, rewind, a cheat, a memory poke (debugger, MCP, extension
table), a change to a state-altering option, slow motion and frame advance, a
debugger pause. A handle, table or memory view obtained earlier carries no
authority.

- **Recovery is not a user state load.** State loads issued by the run-ahead
  and rollback drivers go through an internal path that no user command, MCP
  tool or extension table can reach. The gate allows them. Whether
  RetroAchievements' rules allow each driver in hardcore is part of the
  approval work (E10.1).
- **Mode transitions.** Entering integrity mode needs a clean machine. If the
  session has had a state load, a cheat, a poke or a state-altering option
  since power-on, entering forces a reset and reload. Loaded cheats are
  unloaded, queued commands are rejected, and a paused debugger must detach
  first. Leaving is immediate and recorded: the session is not hardcore from
  that frame on. Each of these transitions has a test.
- **Memory views** are bound to the session that produced them. They become
  invalid at unload, and when the map is replaced. They carry the
  descriptor's read-only flag, and in integrity mode every view is read-only
  to everything except the core.
- **Eligibility is an allowlist.** Hardcore submissions are enabled only for
  an identified core build, on a supported system, with permitted settings.
  Absence from rcheevos' denylist establishes nothing: its system check
  returns "allowed" for an empty library name `[V2]`.
- **Content identity.** Achievements belong to the identity RetroAchievements
  computes for the content. A patched image is a different identity. The
  manifest's "original + patch" entry presents the patched identity, or
  achievements are off for that entry.

Per host:

- **Our frontend, our core.** The gate above, with one switch (ADR-0005) that
  disables state loading, rewind, cheats, debugger, MCP writes and
  state-altering enhancements in one place.
- **RetroArch, our core.** RetroArch enforces hardcore for its own features. I
  found no environment call that tells a core hardcore is active, and neither
  did the reviewer; `SET_SUPPORT_ACHIEVEMENTS` only declares support `[V]`.
  RetroAchievements handles unfair core options with a per-core table of
  disallowed option values in rcheevos `[V]` (entries exist for Genesis Plus
  GX and PicoDrive). So every option in our schema carries an integrity
  class, and we upstream the disallowed values as part of the approval
  process (E10.1). The debugger, MCP and scripting answer "refused" in
  RetroArch (1.4).
- **Our frontend, hosted core.** The same gate for everything our frontend
  does to the core. We cannot vouch for what a third-party core does inside
  itself, so hardcore submissions for hosted cores are off in v1, except for
  a (core build, system) pair on our own allowlist, which starts empty (Q19).
  rcheevos' `rc_libretro` tables for disallowed settings and disallowed
  core/system pairs `[V]` are applied in addition, never instead.

### 1.7 Output, state recovery and external effects

Revision 1 said that reporting the phase "suppresses external effects". The
review showed why that is not enough. A retained frame can be replayed later
with corrected input, and a speculative frame can be the picture the user
actually sees. If effects are simply suppressed during replay, the rumble,
save or message from the first, wrong pass is the one that stands. So the
contract separates three things:

| what | controlled by | meaning |
|---|---|---|
| **Output** (video and audio delivery) | the AV flags in `RunControl` | which passes the driver wants delivered. Never changes machine state. |
| **State** | `ExecutionPhase` and the state calls | kept, replaced by a replay, or discarded. |
| **External effects** | the session's confirmed-frame boundary | things that leave the machine and that loading a state cannot take back. |

**The core performs no external effect.** It stages them in
`FrameOutputs.effects`, stamped with emulated time. Running the same state
with the same inputs stages the same effects, so a replay with corrected
input yields the corrected set. `top-session` keeps the staged effects in a
journal keyed by frame number. The journal is not machine state.

**The confirmed frame** is the newest frame that no driver can run again.
With no predictive driver it is each frame as it ends. Under rollback it is
the last frame for which every peer's input is known. Under run-ahead it is
the retained frame, and speculative frames never confirm. Under preemptive
frames it is the retained frame once its replay window has passed. A rewind
asked for by the user is not speculation: effects already committed stay
committed.

| class | examples | rule |
|---|---|---|
| **Level** | rumble motor strength, drive and power LEDs | The host holds the current level. It follows the newest frame that is not discarded, and is re-asserted after every rollback burst. The latest value wins. |
| **Durable** | save RAM, EEPROM, backup RAM | The bytes are machine state and roll back with it. The **host** owns the file and writes only bytes from confirmed frames. |
| **Edge** | OSD messages, achievement unlocks and leaderboard submissions, movie-file appends, MCP notifications | Committed when their frame is confirmed. Dropped when the frame is rolled back or was speculative. |

*Note of 2026-12-24.* [ADR-0065](0065-controls-pointers-and-vibration.md) §8
amends the level of a vibration motor: it names a device by its path (a port and
nested sockets), not only a port. The rules of this section do not change. The
code follows in step 5 of that ADR.

Which pass delivers the audio the user hears is the driver's policy (E8.1,
E8.2). The contract only guarantees that delivery flags never change state.

**In RetroArch**, the core has less to go on:

- On **stable** it cannot learn that a frame is speculative or that one is
  confirmed. The AV bits describe output, not fate.
- Durable effects are host-owned: save RAM is exposed and RetroArch writes
  the file. Achievements are host-owned too: RetroArch's rcheevos reads
  memory.
- Level effects are forwarded on every run. The next run corrects them
  (section 8, D2). On the development build the core skips them when the
  phase is `SPECULATIVE`.
- Edge effects that depend on input inside the prediction window are
  **declined** in the RetroArch build. The messages it emits (load, option
  change, disc change, hack toggle) all originate between runs, from the
  host. v1 has no other edge effect, and this rule keeps it that way.

Tests, for native rollback and, where observable, for RetroArch's preemptive
frames:

1. A corrected input **removes** an effect: no committed message, rumble
   level back to zero, save file untouched.
2. A corrected input **introduces** one: it appears exactly once.
3. The confirmed stream (video hashes, audio, journal, save RAM) equals the
   stream from uninterrupted play with the true inputs.

---

## 2. Hosting third-party libretro cores

### 2.1 Loader

- `top-libretro-abi`: our own `#[repr(C)]` declarations of the libretro API,
  written from the published API. No third-party binding crate. The header is
  moving quickly: the development header defines 21 commands that the stable
  one does not `[V2]`.
- **A classification table for the whole command space**, checked in CI. Its
  key is the full command value including the `EXPERIMENTAL` (`0x10000`) and
  `PRIVATE` (`0x20000`) bits, because base numbers are reused: 44 is
  `SET_SERIALIZATION_QUIRKS` without the experimental bit and
  `SET_HW_SHARED_CONTEXT` with it `[V2]`. Each row records: supported,
  declined or planned; the lifecycle phases in which the call is accepted
  (2.8); and its **return semantics**, which differ per command. A new value
  in the header shows up as "unclassified" and fails the check.
- **An ABI fixture.** A tiny C program compiled against each pinned header
  (stable and development) prints sizes, alignments, field offsets, command
  values and calling conventions. CI compares them with the Rust
  declarations (P8).
- `top-libretro-host`: resolves the `retro_*` symbols, checks
  `retro_api_version() == 1`, runs the lifecycle, dispatches environment
  calls, and exposes a `LibretroSession: CoreSession`. With default features
  it has **no graphics dependency**, so `top-cli` and the oracle bridge can
  host cores headlessly.
- A `CoreProvider` trait hides where the code comes from: `DlProvider` (a
  path), `BundledProvider` (a library inside the signed application package),
  `LinkedProvider` (a function table registered at build time, for cores we
  build with prefixed symbols).
- v1 hosts **one foreign core session per process**. The ABI has no instance
  cookie `[V2]`. Loading a second image of the same library is possible on
  some platforms, but it is a later option, not a v1 promise.
- Core metadata comes from `.info` files when present next to the core,
  otherwise from `retro_get_system_info`.

### 2.2 Per-platform constraints and store profiles

Desktop and direct-download builds:

| platform | where a core may come from | basis |
|---|---|---|
| Windows, Linux | any directory the user chooses, including an existing RetroArch cores directory | no store rule |
| macOS, direct download | user directory. Loading a library we did not sign under the hardened runtime needs the library-validation entitlement `[R]`. | to confirm in P8 |
| Android, sideloaded build (Q16) | bundled cores, plus user-imported cores copied into app-private storage | whether current Android still permits loading a library from app data was not verified; P8 tests it |

**Release profile A — iOS App Store** (also tvOS and the Mac App Store):

- A core is a **signed framework inside the reviewed bundle**. Guideline
  2.5.2: apps "may not… download, install, or execute code which introduces
  or changes features or functionality of the app" `[V]`. Guideline 4.7 lets
  emulators download *games*, not code `[V]`. libretro's iOS documentation:
  cores "are signed executables and can only be updated by updating and
  resigning the entire application" `[V]`.
- RetroArch v1.22.2 does exactly this. Its `pkg/apple/make-frameworks.sh`
  turns each core dylib into a framework and signs it `[V2]`.
- The rule is *bundled and signed*, not *statically linked*. A framework
  loaded with `dlopen` satisfies it and avoids the symbol clash of linking
  several cores statically (every core exports the same `retro_*` names).
  Static linking with prefixed symbols remains available for cores we build
  ourselves.
- **No JIT.** `GET_JIT_CAPABLE` (id 74, in the stable header `[V2]`) answers
  false. A core that needs a recompiler runs its interpreter or is refused.
  The executable-memory calls (83, 84) exist only in the development header
  `[V2]`, so the no-JIT path does not depend on a core calling them.
- This supports the packaging choice. It does not establish approval of a
  submission. P8 verifies a distribution-signed archive with one real core on
  a device.

**Release profile B — Google Play:**

- The rule names the **source** of native code: "an app may not download
  executable code (such as dex, JAR, .so files) from a source other than
  Google Play" `[V]`. It is not an install-time rule.
- Cores ship in the base package. A Play-delivered feature module can arrive
  after installation, which makes it a **candidate** route for optional
  cores, pending a packaged delivery test and review. It is not a decision.
- No import of external native cores in this profile. The policy's
  interpreter exception does not cover a native core `.so`.
- Every native library in the package, cores included, is checked for 16 KiB
  ELF and package alignment, and the build is launched on a 16 KiB system
  `[V2: the requirement page]`.
- libretro's own docs say their Play listing "has not been updated for years
  due to Play Store policy changes" `[V]`.

Licence consequence, which matters more than the mechanism. This project is
MPL-2.0 because GPL conflicts with App Store terms. Many libretro cores are
GPL or non-commercial. A user pointing our desktop build at a core they
obtained is their act. Bundling a core in a store build is our distribution.
So: **both store profiles ship zero third-party cores until the owner
approves each one**, on licence and on the author's consent. There is no
core downloader on any platform.

### 2.3 Environment-callback coverage plan

Unrecognised commands return `false`, which the header guarantees `[V2]`,
and log once.

Cores in the field are built against headers at or before the stable one, so
they never call ids 82–87 or 93–107. Nothing in the baseline tiers may depend
on a core calling those. Sandboxed content access works through the VFS
interface and host-side staging without id 93, the interpreter path is
selected by id 74, and baseline GL hosting works with the shared-context flag
(44, experimental) without the newer interface (104). Each newer call is
offered on its own and probed on its own.

| tier | unlocks | calls (by name, ids in the header) |
|---|---|---|
| **H0** headless software cores (M1, for the oracle bridge) | boot, run, hash, save and load | `GET_CAN_DUPE`, `SET_PIXEL_FORMAT`, `GET_SYSTEM_DIRECTORY`, `GET_SAVE_DIRECTORY`, `GET_CORE_ASSETS_DIRECTORY`, `GET_LIBRETRO_PATH`, `GET_LOG_INTERFACE`, variables and core options in all versions (v0, v1, v2, intl, display, update-display callback, `SET_VARIABLE`), `SET_INPUT_DESCRIPTORS`, `SET_CONTROLLER_INFO`, `GET_INPUT_BITMASKS`, `GET_INPUT_MAX_USERS`, `SET_SUPPORT_NO_GAME`, `SET_GEOMETRY`, `SET_SYSTEM_AV_INFO`, `SET_ROTATION`, `SET_MEMORY_MAPS`, `SET_SERIALIZATION_QUIRKS`, `GET_SAVESTATE_CONTEXT`, `GET_AUDIO_VIDEO_ENABLE`, `GET_FASTFORWARDING`, `GET_THROTTLE_STATE`, `GET_TARGET_REFRESH_RATE`, `GET_TARGET_SAMPLE_RATE`, `SET_MESSAGE`, `SET_MESSAGE_EXT`, `SET_PERFORMANCE_LEVEL`, `GET_LANGUAGE`, `SET_CONTENT_INFO_OVERRIDE`, `GET_GAME_INFO_EXT`, `SHUTDOWN` |
| **H1** playable in the runtime (M3) | real use of software cores | `SET_KEYBOARD_CALLBACK`, disk control (both interfaces), `SET_SUBSYSTEM_INFO`, `GET_RUMBLE_INTERFACE`, `GET_INPUT_DEVICE_CAPABILITIES`, `GET_VFS_INTERFACE`, `GET_LED_INTERFACE`, audio buffer status and minimum latency, `SET_FASTFORWARDING_OVERRIDE`, `SET_FRAME_TIME_CALLBACK`, `GET_PERF_INTERFACE`, `GET_USERNAME` (a generic name), `GET_JIT_CAPABLE`, `SET_SUPPORT_ACHIEVEMENTS` |
| **H1d** development-header calls, each optional | newer cores, when they appear | `GET_VFS_AUTHORIZED_LOCATIONS` (Android storage access, iOS sandbox), `EXEC_MEM_ALLOC/FREE`, `GET_MEMORY_STATUS`, `SET_SAVESTATE_LIFETIME`, `GET_EXECUTION_PHASE`, `SET_SERIALIZATION_QUIRKS_2` |
| **H2** hardware-rendered cores | GL, Vulkan, D3D cores | `SET_HW_RENDER`, `GET_PREFERRED_HW_RENDER`, `GET_HW_RENDER_INTERFACE`, context negotiation (set and support query), `SET_HW_SHARED_CONTEXT`; from the development header, `GET_HW_SHARED_CONTEXT_INTERFACE` |
| **H3** on demand | specific cores | `SET_AUDIO_CALLBACK`, `GET_CURRENT_SOFTWARE_FRAMEBUFFER`, sensors, MIDI, microphone, device power, `SET_NETPACKET_INTERFACE`, netplay client index, float and multi-stream audio, HDR and display metadata, video decode, calendar time |
| declined in v1 | — | camera, location, video views, VR, the upscaler interface |

### 2.4 Hardware render context per backend

Rule: **the context type a core requests is a constraint on which backends
can run that session** (3.5). `GET_PREFERRED_HW_RENDER` reports our current
backend so cores that support several pick ours. If the core insists on
another API, the session restarts on a backend that can serve it. No
GL-on-D3D or Vulkan-on-Metal texture bridges in v1.

| core requests | backend | what the host provides |
|---|---|---|
| `OPENGL`, `OPENGL_CORE` | GL, desktop context of the requested version and profile | framebuffer through `get_current_framebuffer`, `get_proc_address`, `context_reset` / `context_destroy`, depth and stencil as asked, `bottom_left_origin`, and the shared-context flag for the core's own threads. After every `retro_run` the presenter rebinds all of its state and assumes nothing. |
| `OPENGLES2/3/_VERSION` | GL with a GLES context (EGL on Linux and Android, EAGL on iOS) | the same. A GLES 2 request is served by a GLES 3.0 context, which accepts GLES 2 programs `[R]`; our blitter is written for GLES 3.0. A device with only GLES 2 is below the floor and the request is refused. On Windows and macOS only through ANGLE, which is not in v1. |
| `VULKAN` | Vulkan | negotiation interface v1 and v2 (the core may create the instance and device), then render interface v5: instance, physical device, device, queue and index, `set_image`, sync index, queue lock, signal semaphore `[V: versions and entry points]`. The core's image view becomes the source texture. |
| `D3D11` | D3D11 | interface v1: device and immediate context, frame taken from the shader resource view left bound at pixel-shader slot 0. Interface v2, only for a core that asks through the version 1 negotiation interface: context lock, `set_texture`, sync index `[V2]`. |
| `D3D12` | D3D12 | interface v1: device, queue, `set_texture`, `required_state`. Interface v2, negotiated the same way: sync index and fenced handoff `[V]`. |
| Metal | **none** | libretro defines no Metal context type; the header does not contain the word `[V]`. |
| `D3D9`, `D3D10`, RSX, deko3d | declined | — |

Both Direct3D v1 paths are kept and exercised. They are the only ones stable
RetroArch has `[V2]`, so they are what existing cores were written against.

**Frame ownership.** Every hardware frame the host acquires is a lease: it
has a point of acquisition, obligations while held, and a release point. A
duplicate frame (`video_refresh` with null) acquires nothing and keeps the
previous lease's copy on screen.

| API | acquired | obligations | released |
|---|---|---|---|
| GL / GLES | in the video callback, as the FBO the core drew into | requested profile and version; depth and stencil as asked; origin flag; context current on the core thread. The presenter blits to its own texture inside the callback. | when the callback returns. `context_reset` and `context_destroy` bracket every context change. |
| D3D11 v1 | in the video callback: the slot-0 view is captured (with a reference) before the core can change its state | core rendering and our consumption stay on one thread | after the presenter has copied or drawn it, before the next `retro_run` |
| D3D11 v2 | at `set_texture`, with the lock held | lock discipline as the header describes; one texture per sync index | when `wait_sync_index` next returns for that index |
| D3D12 | at `set_texture` | the resource arrives in `required_state`; the core's queue work for it is complete; v2: wait on the negotiated fence | v1: before the next `retro_run`. v2: when the sync index comes round. |
| Vulkan | at `set_image` | image layout as declared; queue family ownership; wait on the core's semaphores and signal ours; queue lock around our submissions | when the sync index is reused |

Screenshots of a hardware frame are a GPU read-back performed while the lease
is valid (3.1).

**Apple platforms.** Native and software cores present on Metal. A hosted
hardware core has two routes, both tier-2 and best effort:

- A Vulkan core runs on our Vulkan backend over MoltenVK, which describes
  itself as a layered implementation of a Vulkan 1.4 **subset** `[V2]`. The
  core runs only if the device features and extensions it requires are
  present. Otherwise the request is unsatisfied.
- A GL core runs on the system's deprecated OpenGL 4.1 core profile on macOS
  `[R]`. A GLES core runs on GLES 3 on iOS `[R]`. These are different
  contracts: an iOS GLES context cannot satisfy a request for desktop GL, and
  the reverse.
- KosmicKrisp is Vulkan 1.4 conformant on Apple Silicon with macOS 26, and is
  not a shipping target on iOS `[S]`.

Cores that request Direct3D contexts exist (PPSSPP for D3D11; SwanStation and
the PS2 core reference both) `[V: by code search of their sources, not by
running them]`. They are few. D3D hosting is the least exercised path and is
scheduled last.

### 2.5 Threading model

Revision 1 put the core, the presenter and present on one "session thread"
for every backend. SDL disproves that as a universal rule: every drawing,
texture and present function of `SDL_Renderer` is documented "should only be
called on the main thread" `[V2]`, and the Qt shell owns the main thread. The
rule is now two rules.

**Rule 1 — one core thread.** A single thread makes every call into a core,
native or hosted: lifecycle, `run_frame`, state, options, extension tables.

**Rule 2 — presentation affinity is a property of the backend and the
session**, reported in `BackendCaps`:

| affinity | when | arrangement |
|---|---|---|
| **Core thread** | a hosted hardware core on `gl` (the context must be current on the thread inside `retro_run` `[R]`) or on `d3d11` interface v1 (the header says it "works only while the frontend draws on the thread that runs the core" `[V]`) | the presenter lives on the core thread and consumes the frame inside the video callback |
| **Main thread** | `sdl`, always | the core thread posts an **owned** frame to the shell's main loop. Upload, drawing, UI and present happen there. |
| **Free** | `d3d11`, `d3d12`, `vk`, `metal` and `gl` with native or software cores; hosted cores on D3D11 v2, D3D12 v2 or the Vulkan sync-index scheme, which were designed for another thread `[V]` | default: the presenter on the core thread, which has the fewest hand-offs. A separate present thread is allowed, because the frame crosses as an owned packet either way. A `gl` presenter stays on the thread that made its context current. |

The hand-off for main-thread and separate-thread presentation:

- A bounded mailbox of two slots, newest wins. A dropped frame is counted and
  reported; it never blocks the core.
- A software frame is copied out of the core's buffer before it is posted, so
  the presenter owns what it receives.
- **Surface retirement is acknowledged.** The shell asks the presenter to
  retire the surface, the presenter answers after its last present, and only
  then is the window destroyed.
- UI layout produces plain data (meshes and texture updates), so it crosses
  the same mailbox. The painter and the shader chain run on the presenter's
  thread, whichever that is.

The other threads are unchanged:

- **Audio thread.** The device callback pulls from a lock-free ring. Dynamic
  rate control lives there.
- **Shell thread.** Owns windows and widgets, and forwards surface events
  (resize, scale change, occlusion) to the presenter, which applies them at a
  frame boundary. Sends commands and timestamped input through queues. Never
  calls a core.
- **Workers.** Disc read-ahead, rewind compression, preset parsing. Shader
  chain creation follows each runtime's rule: off-thread where librashader
  allows it, on the context's thread for OpenGL, and on the presenter's
  thread for Metal, whose runtime is not thread safe `[V2]`.

Revision 1 called same-thread presentation "the lowest-latency arrangement".
That is a hypothesis. P7 measures both arrangements under resize, suspend and
resume, a vsync stall and an audio underrun before any default is described
that way.

### 2.6 States, run-ahead, rewind and the rest, for hosted cores

**Serialisation quirks**, each handled on its own `[V2: flag definitions]`:

| quirk | what the host does |
|---|---|
| `INCOMPLETE` | Save and load to file are offered. Run-ahead and anything frame-exact are disabled. Rewind is offered and labelled inexact. |
| `MUST_INITIALIZE` | A zero size or a failed call at start-up is not final. The host retries after frames have run, and enables state features when it succeeds. |
| `CORE_VARIABLE_SIZE` | The host answers `FRONT_VARIABLE_SIZE` and asks for the size before every save. Without this quirk the size may never grow between load and unload `[V2]`, and a larger answer is treated as a core fault. |
| `SINGLE_SESSION` | States are not written to files that outlive the session. Rewind and run-ahead inside the session work as normal when the state is otherwise complete. |
| `ENDIAN_DEPENDENT`, `PLATFORM_DEPENDENT` | State files are tagged with the platform and refused elsewhere. |

A permanent `retro_serialize_size() == 0`, after the retry, means no state
features.

- **Run-ahead.** Ask for `RUNAHEAD_SAME_INSTANCE`, and also set the
  deprecated fast-savestates bit for cores that predate the context query.
  Use managed states only if the core registered a lifetime and we accepted
  it. Measure save, load and frame cost when the session starts, and offer
  run-ahead only if (1 + N) frames plus one save and one load fit the frame
  budget. Hidden frames run with delivery disabled.
- **Rewind.** A generic ring over self-contained serialise buffers: keyframe,
  delta against the previous buffer, compression on a worker. It lives in
  `top-session`. **A managed token never enters the ring.** It is meaningless
  after its release. Native cores feed the ring dirty pages instead.
- **Effects.** A hosted core performs its own effects through the interfaces
  we hand it (rumble, LED, messages). The host applies the rules of 1.7 on
  its side of those interfaces: levels follow the newest frame that is not
  discarded, and messages raised during a speculative run are dropped.
- **Netplay rollback.** Not offered for hosted cores in v1. We cannot assert
  another core's determinism.
- **RetroAchievements.** Through rcheevos' `rc_libretro` helpers: memory
  regions from the core's memory map, disallowed settings, disallowed
  core/system pairs `[V]`. Hardcore is governed by 1.6.
- **MCP and devtools.** A reduced surface: load, step frames, read and write
  memory, screenshot, input, save and load state. Every other tool answers
  "not supported by this core". It never fails silently.
- **Save RAM.** Read and written through `retro_get_memory_data`, in the same
  `.srm` convention `[R]`, so saves move between frontends. The host writes
  only bytes from confirmed frames (1.7).

### 2.7 Deliberately not supported

- Downloading or updating cores from inside the app, on any platform.
- More than one hosted core session per process; second-instance run-ahead for
  hosted cores.
- Cross-API bridges (a GL core on the D3D or Metal presenter).
- D3D9 and D3D10 contexts, legacy compatibility-profile GL on macOS, devices
  with only GLES 2.
- RetroArch's own ecosystem beyond the core ABI: its configuration and
  override files, its input overlay format, its netplay protocol, its
  playlists. Slang shader presets are supported through librashader, on the
  backends qualified for them (3.2).
- Crash isolation. A hosted core runs in our process and can take it down. An
  out-of-process host is a later desktop option and is impossible on iOS.
- Any determinism, accuracy or integrity claim about a hosted core beyond what
  the core itself declares.

### 2.8 Lifecycle, callbacks and frame forms

**Lifecycle.** The host drives one fixed sequence `[R: the order; P8 pins it
against observed behaviour]`: `retro_set_environment`, the other `retro_set_*`
callbacks, `retro_init`, then one of `retro_load_game`,
`retro_load_game_special` (subsystem) or a no-content start, which is allowed
only if the core declared `SET_SUPPORT_NO_GAME`. Then
`retro_get_system_av_info`, port devices, `retro_run` repeatedly,
`retro_unload_game`, `retro_deinit`, and the library unload.

**Environment calls by phase.** The dispatcher is a state machine over those
phases. The classification table (2.1) says in which phases each command is
accepted. Directories, logging, options and the extension registration answer
from `retro_set_environment` onward. A call outside its phases returns
`false` and is logged with the phase.

**Pointer validity.** Host callbacks stay valid from the `retro_set_*` call
until `retro_deinit` returns. Whatever a core passes through an environment
call (option arrays, descriptors, strings, interfaces) is copied before the
call returns, unless the header says the core keeps it alive.

**Frame forms.** The video callback's three forms map to `VideoOut`:

| callback argument | meaning | host action |
|---|---|---|
| null | duplicate of the previous frame; legal only after `GET_CAN_DUPE` answered true `[V2]` | present the previous frame again |
| `RETRO_HW_FRAME_BUFFER_VALID` | hardware frame | take a lease (2.4) |
| any other pointer | software frame, valid **only during the callback**; the pitch may be larger than width × bytes per pixel `[V2]` | copy or convert into an owned buffer from a small pool before returning. The pointer is never stored. |

A run with no video callback is treated as a duplicate and logged. With more
than one, the last wins and the count is logged.

**Boundaries.**

- **Input.** The first `input_poll` of a run latches one snapshot from the
  host-event queue. Every `input_state` read until the next run sees that
  snapshot, however often the core polls. This keeps a hosted session
  replayable.
- **Between runs only:** port device changes, option changes, disc eject,
  insert and index change, reset, and every state call.
- **Geometry.** `SET_GEOMETRY` applies to the next frame delivered.
  `SET_SYSTEM_AV_INFO` reconfigures audio and pacing between frames.

**Teardown** runs in reverse. Managed states are released first, as the
header requires `[V2]`. Then hardware leases, then `context_destroy`, then the
mailbox is drained and the surface retired, then `retro_unload_game` and
`retro_deinit`. The library is unloaded last, after every copied function
pointer and extension table has been dropped.

### 2.9 Supported profile for hosted cores

One session per process everywhere. "Refused" means the host names the unmet
requirement.

| | Windows | Linux | macOS direct | iOS, tvOS (profile A) | Android Play (profile B) | Android sideload |
|---|---|---|---|---|---|---|
| where cores come from | user directory | user directory | user directory `[R]` | bundled, signed | bundled; Play-delivered module is a candidate | bundled and imported, pending P8 |
| software cores (H0, H1) | yes | yes | yes | yes, interpreter only | yes | yes |
| cores that need a JIT | yes | yes | needs an entitlement `[R]` | refused, or interpreter | not verified | not verified |
| GL cores | desktop GL | desktop GL, GLES 3 | GL up to 4.1 core, tier 2 | GLES up to 3.0 only, tier 2 | GLES 3 | GLES 3 |
| Vulkan cores | yes | yes | MoltenVK subset, tier 2 | MoltenVK subset, tier 2 | device Vulkan 1.1 or later | the same |
| D3D11, D3D12 cores | yes | no | no | no | no | no |
| shader presets on the core's backend | yes | yes on desktop GL and Vulkan | Vulkan only | Vulkan only | Vulkan only until GLES is qualified | the same |
| state features | per quirk matrix (2.6) | ← | ← | ← | ← | ← |

---

## 3. Presenter architecture

### 3.1 One trait and a 2D primitive

```rust
// crate top-gfx
pub trait GfxBackend {
    fn caps(&self) -> BackendCaps;   // affinity; present, ui and shader qualification;
                                     // vsync modes, vrr, tearing, low-latency swap, gpu sync, timing, hdr
    fn configure_surface(&mut self, cfg: &SurfaceConfig) -> Result<(), GfxError>;
    fn retire_surface(&mut self) -> SurfaceRetired;                          // acknowledged (2.5)

    fn tex_create(&mut self, desc: &TexDesc) -> Result<TexId, GfxError>;
    fn tex_update(&mut self, id: TexId, region: Rect, pixels: PixelSpan<'_>) -> Result<(), GfxError>;
    fn tex_free(&mut self, id: TexId);
    fn hw_acquire(&mut self, frame: HwFrame) -> Result<HwLease, GfxError>;   // a hosted core's GPU frame
    fn hw_release(&mut self, lease: HwLease);

    fn begin_frame(&mut self) -> Result<FrameCtx, SurfaceEvent>;             // Lost, Outdated, Occluded
    fn draw_source(&mut self, f: &mut FrameCtx, src: SourceRef, dst: Viewport,
                   chain: Option<&mut dyn ShaderChain>, params: &FrameParams);
    fn draw_mesh(&mut self, f: &mut FrameCtx, tex: TexId, verts: &[Vertex2D],
                 indices: &[u32], clip: Rect, blend: Blend);
    fn end_frame(&mut self, f: FrameCtx, req: PresentRequest) -> Result<PresentFeedback, SurfaceEvent>;

    fn read_back(&mut self, target: ReadTarget, out: &mut [u8]) -> Result<ImageInfo, GfxError>;

    fn shader_runtime(&mut self) -> Option<&mut dyn ShaderRuntime>;          // None on SDL
    fn hw_context(&mut self) -> Option<&mut dyn HwContextProvider>;          // None on Metal and SDL
}

pub enum FramePacket { Software(OwnedFrame), Duplicate, Hardware(HwLease) }  // what crosses to the presenter
```

A backend is created from a native surface handle that the shell passes in
(HWND, NSView or CAMetalLayer, X11 window, `wl_surface`, `ANativeWindow`,
UIView). Shells own windows, as decided in ADR-0001. A backend is created on
the thread its affinity names and never moves afterwards.

This is deliberately **not** a general rendering abstraction. A backend knows
how to show one image through an optional shader chain and how to draw
clipped textured triangles. Everything else is written once, above the trait:
viewport, aspect, integer scaling and rotation; the pacing controller; the
egui painter; the OSD, touch overlay, light-gun cursor and FMV overlay quad;
screenshot encoding; and the CPU scalers used by the SDL backend.

**Screenshots.** The MCP screenshot is the core's frame before any shader.
For a software frame that needs no GPU. For a hardware frame it is a
`read_back` performed while the lease is valid. A backend that cannot do it
answers "unsupported". It never returns a blank image.

Our own built-in shaders (blit, mesh, and whatever the HD compositor of
ADR-0005 needs) are authored once and cross-compiled at build time into each
backend's shading language. They do not go through librashader, so a backend
can present and draw the UI with no preset support at all. If ADR-0005 needs
more than `draw_mesh`, the addition is one call that draws with a named
built-in pipeline. It is not a door to arbitrary backend code.

### 3.2 Backends

| backend | binding crate | systems | hosts core contexts | notes |
|---|---|---|---|---|
| `d3d11` | `windows` | Windows x64 and ARM64 | D3D11 v1, v2 | Windows default |
| `d3d12` | `windows` | Windows 10 1809 or later | D3D12 v1, v2 | opt-in, and used for D3D12 cores |
| `vk` | `ash` | Linux, Android, Windows; macOS and iOS through MoltenVK for hosted cores only | Vulkan v5 | Linux default |
| `metal` | `objc2-metal` | macOS, iOS, tvOS | none | Apple default |
| `gl` | `glow` | Linux (GL 3.3 core, GLES 3.0), Android (GLES 3.0), Windows (GL 3.3), macOS (4.1 core, deprecated), iOS (GLES 3, hosted cores only) | GL and GLES, all types | context creation (WGL, GLX or EGL, CGL, EAGL) is our own small module per platform |
| `sdl` | SDL3 `SDL_Renderer` | desktop | none | the floor. SDL picks its own driver, down to `software` `[V]`. Attaches to the shell's window through SDL's native-handle window properties `[V]`. |

Each backend is qualified for three capabilities **separately**. A backend
that lacks the third still shows the game and the menu.

| backend | present | UI | shader presets | affinity |
|---|---|---|---|---|
| `d3d11` | yes | yes | librashader Direct3D 11, full `[V2]` | free; core thread for a hosted v1 core |
| `d3d12` | yes | yes | librashader Direct3D 12, full `[V2]`. Needs `dxcompiler.dll`; the static compiler option is x86-64 only `[V]`. | free |
| `vk` | yes | yes | librashader Vulkan, full `[V2]` | free |
| `metal` | yes | yes | librashader Metal, full; the runtime is not thread safe `[V2]`, so chains are created and drawn on the presenter's thread | free |
| `gl`, desktop GL | yes | yes | librashader OpenGL 3.3+ and 4.6, full `[V2]` | the context's thread |
| `gl`, GLES 3.0 | yes, through our own blit | yes | **unqualified.** librashader's runtime list has no OpenGL ES entry `[V2]`. Presets are qualified one tested case at a time (P7, E3.7). | the context's thread |
| `sdl` | yes: software blit and CPU scalers | yes, with a colour conversion (3.4) | none | main thread `[V2]` |

The "SDL / software fallback" the owner asked for is therefore one backend:
`SDL_Renderer` gives textured geometry with per-vertex colour
(`SDL_RenderGeometry`), a premultiplied blend mode and a clip rectangle
`[V]`, which is the 2D primitive. The whole UI works on the software floor,
slowly at high resolutions. It is not used on mobile: SDL is not embedded in
the Android and iOS shells (ADR-0001 item 4), Metal is always present on
supported iOS devices `[R]`, and GLES 3.0 is the Android floor.

### 3.3 librashader per backend

- `top-shader` wraps librashader 0.12.1 (MPL-2.0 or GPL-3.0, so compatible
  with our licence; verified `[V]`). Preset parsing, reflection and the
  parameter list are backend-independent. Each backend's `ShaderRuntime`
  creates a `ShaderChain` from a parsed preset.
- librashader chains "terminate at a caller-provided output surface and
  viewport" `[V]`, which is the shape of `draw_source`.
- **A preset that fails never takes the picture with it.** When a chain
  cannot be created or fails at draw time, the backend falls back to the
  direct blit, the game and menu stay on screen, and the failure is reported
  with the preset's name.
- Our built-in filter set (scanlines, the classic scalers) is written as slang
  presets and runs through the same path, so there is one implementation for
  the backends qualified for presets. On GLES they are available only once
  qualified. The SDL backend gets CPU versions of the simplest ones.
- Chain creation is scheduled by each runtime's rule `[V2]`: any thread for
  Vulkan and Direct3D with external synchronisation of the device queue; a
  thread whose current context is the drawing context for OpenGL; the
  presenter's thread for Metal.
- Linked as a Rust crate, statically. Static linking of the C library is
  "possible, but not officially supported" `[V]`; that applies to the C API,
  not to the crate.
- **Version lock.** The old lock was wgpu ↔ librashader ↔ egui renderer, moving
  every three months. The new one is one binding crate per backend:

  | binding | librashader pins `[V]` | newest on crates.io `[V]` |
  |---|---|---|
  | `windows` | 0.62 | 0.62.2 (2025-10-06) |
  | `ash` | 0.38 | 0.38.0 (2024-04-01) |
  | `objc2-metal` | 0.3 | 0.3.2 (2025-10-04) |
  | `glow` | 0.17 | 0.18.0 (2026-07-09) |

  Policy: each `top-gfx-*` crate uses exactly the version librashader pins. CI
  fails on a second version of any of these four in the lock file. A
  librashader upgrade is one pull request that moves librashader and the four
  bindings together, gated by the preset-corpus job. What crosses the
  boundary is always a raw handle (COM pointer, Vulkan handle, GL name,
  Objective-C id). So if one backend must ever diverge, the escape is
  librashader's C API, which takes raw handles and versions its ABI separately
  (ABI 2, API 5) `[V]`. egui is outside the lock (3.4), and wgpu is gone.
- A CI job compiles the whole preset corpus on every qualified backend and
  publishes the failures. The UI greys out presets that fail on the active
  backend.

### 3.4 egui overlay and devtools

Decision: **one painter in `top-ui`, written against `draw_mesh` and the
texture calls, for a mesh-only application UI.**

| alternative | why not |
|---|---|
| A painter per backend, ours | five times the code for something that is one draw call |
| Third-party painters | they exist for D3D11 and for ash (`egui-directx11` 0.12.1, `egui-ash-renderer` 0.11.0) `[S]`; I found none for Metal or D3D12. Each pins egui and a binding crate, which rebuilds the lock we just removed. |
| The official `egui-wgpu` or `egui_glow` | wgpu is withdrawn; `egui_glow` covers one backend of six |
| Rasterise egui on the CPU and upload one texture | too slow for devtools at high resolution; kept as an emergency fallback |

The painter's contract, against egui 0.37.0:

- **Primitives.** egui emits clipped primitives that are either a mesh or a
  paint callback `[V2]`. The painter draws meshes. **Paint callbacks are
  excluded:** a CI rule bans `PaintCallback` from `top-ui` and the devtools,
  and the painter logs and skips one if it ever appears. Devtools viewers
  (VRAM, planes, framebuffers) are ordinary textures, not callbacks.
- **Textures.** Texture updates are applied before drawing, whole or partial,
  and frees are applied after drawing `[R]`. egui-managed ids map to `TexId`.
  User ids are reserved for our own textures (the game frame, the viewers).
  Filter and wrap options belong to each texture, and a change takes effect
  before the frame's first draw.
- **Coordinates.** Vertex positions are logical points `[V2]`. The painter
  multiplies by the scale factor, converts each clip rectangle to physical
  pixels, clamps it to the target, and skips empty ones.
- **Colour.** Vertices carry 8-bit sRGBA with premultiplied alpha `[V2]`. The
  blend is one, one-minus-source-alpha. Additive colours (zero alpha, non-zero
  colour) must survive, so no backend un-premultiplies.
- **Vertices.** `Vertex2D` has egui's layout: position, UV, colour, 20 bytes
  `[V2]`. The five GPU backends take it as is. **SDL does not:** its geometry
  calls take floating-point vertex colours, and the raw variant takes strided
  arrays and 1, 2 or 4-byte indices `[V2]`. The SDL adapter converts colours
  into a scratch array per mesh and passes positions, UVs and 32-bit indices
  by stride.
- **Tests on the forced `software` driver:** glyph coverage, partial atlas
  updates, fractional scale factors, alpha and additive blending.

Only the `egui` core crate remains a dependency (0.37.0 `[V]`). The gamepad
navigation model of ADR-0001 is unchanged. Colour-space handling of the mesh
pipeline differs per API, and the conformance suite (3.7) is what catches it.

When our core runs in RetroArch there is no egui UI. RetroArch is the UI.

### 3.5 Backend selection and fallback

Selection has three steps, in this order:

1. **Compatibility.** The set of backends that can run this session on this
   device. For a native or software core it is every backend that
   initialises. For a hosted hardware core it is only the backends that can
   provide the requested context type, version and profile.
2. **Preference inside that set.** The user's explicit choice, then the
   per-system order below.
3. **Recovery.** A backend that fails to initialise, or loses its device
   repeatedly, falls through to the next compatible one. For a hosted
   hardware core with none left, the host answers `false` to the hardware
   request so the core can offer another API or its software renderer. If
   nothing remains, the session stops and reports the requested profile next
   to the available ones.

A user choice outside the compatible set is not silently overridden: the
session says which backend the core requires and which one it is using.
**Every fallback is shown on screen and logged**, with a structured reason
(requested, available, failed step, error). The shell and MCP read the same
record, so they give the same explanation. A fallback never changes emulated
state. Machine hashes are independent of the backend.

| system | native and software cores | hosted hardware cores |
|---|---|---|
| Windows | `d3d11` → `d3d12` → `vk` → `gl` → `sdl` | the backend of the requested API |
| Linux | `vk` → `gl` (GL 3.3) → `gl` (GLES 3.0) → `sdl` | `vk` or `gl`, as requested |
| macOS | `metal` → `sdl` | `vk` over MoltenVK, or `gl` (desktop GL up to 4.1 core). Tier 2. |
| iOS, tvOS | `metal`. No fallback. | `vk` over MoltenVK, or `gl` with GLES 3. A desktop-GL request is unsatisfied. Tier 2. |
| Android | `vk` when the device reports Vulkan 1.1 or later and passes the self-test, otherwise `gl` (GLES 3.0) | `vk` or `gl` (GLES), as requested |

On Android, `vk` stays the default wherever it works, because it is the only
backend there qualified for shader presets. One working GLES preset in P7
qualifies that preset on that device. It does not change this order.

Since there are no target devices, every backend runs a **start-up
self-test** the first time and after a driver change: render a known pattern,
read it back, compare. The result is cached. A small data file of known-bad
driver and GPU combinations is fed by user device reports.

### 3.6 Frame pacing, VRR, GPU sync, latency

One pacing controller above the backends chooses a mode from `BackendCaps`
and the display information the shell reports. The core supplies its frame
rate as an exact rational.

1. **Content-rate presentation.** On a VRR display, or with tearing allowed:
   present each frame at the emulated cadence from a monotonic clock with a
   short spin tail. Audio follows the same clock.
2. **Vsync with dynamic audio rate control.** When the display rate is within
   about one percent of the content rate, or an integer multiple of it:
   present on vsync and let audio rate control absorb the difference.
3. **Unsynchronised timer**, optionally with frame blending, for everything
   else.

Below the dynamic rate-control threshold, device audio follows emulated
speed through pitch-changing resampling. A timer slip preserves the
queued audio when it moves the pacing anchor. See the [frontend design,
§4.3](../design/frontend.md#43-pacing-and-how-it-degrades) for the playback rules.

Latency controls (E8.1), all expressed through the trait:

- **Frame delay.** Sleep until `vblank − p99(emulate + present) − margin`,
  then latch input, emulate and present. Needs vblank timing from
  `PresentFeedback`.
- **Run-ahead and preemptive frames.** Session-layer features; backends are
  not involved.
- **Hard GPU sync.** After present, wait for the GPU to finish.
- **Low-latency swap.** Smallest queue the API allows.

With main-thread or separate-thread presentation, the mailbox hand-off is
part of the measured path. Frame delay is computed from the presenter's
feedback, wherever the presenter runs.

Per-backend mechanisms, all `[R]` and to be confirmed by each backend's epic:

| | vsync | VRR / tearing | low-latency swap | hard GPU sync | present timing |
|---|---|---|---|---|---|
| `d3d11` | DXGI flip model | allow-tearing flag | waitable swap chain, max frame latency 1 | event query | DXGI frame statistics |
| `d3d12` | same | same | same | fence | same |
| `vk` | FIFO | FIFO on a VRR display; immediate or mailbox | minimum image count | fence | present-timing extension where available, else none |
| `metal` | display sync | adaptive sync full screen on macOS; ProMotion ranges on iOS | drawable count 2 | wait until scheduled or completed | drawable presented time |
| `gl` | swap interval | driver-dependent | none | fence sync | none |
| `sdl` | renderer vsync | none | none | none | none |

`PresentFeedback` returns what the API can give: presented time, a vblank
estimate, GPU time, dropped-frame count. The latency-measurement tooling and
the frame-delay tuner read only that struct. On mobile the shells also ask
the system for a display mode matching the content rate.

Not decided here: HDR output. librashader can report the colour space a preset
expects `[V]`, and `BackendCaps` reserves the field. It needs its own note
once the SDR path is stable.

### 3.7 Conformance suite

Every backend passes the same scenes, compared by read-back against the
software reference within a tolerance: frame upload in libretro's three pixel
formats `[R]` at odd sizes and with padded pitch; viewport, aspect and
rotation; an egui test page; resize, minimise, surface loss, surface
retirement and device loss. Backends qualified for presets also pass a
reference preset set, and a deliberately broken preset that must leave the
picture on screen.

- **Read-back goldens are kept apart from machine hashes.** A golden compares
  pixels a driver produced, within a tolerance. A machine hash is exact and
  never depends on a backend.
- **Hardware handoff fixtures.** A backend-only golden cannot exercise a
  hosted core's frame handoff. Small fixture cores that we write, one per
  API, cover interface v1 and v2 where both exist, texture reuse across sync
  indices, duplicate frames, and recovery after device loss (P8, E7.5).
- It runs in CI on software rasterisers where they exist (WARP for Direct3D,
  lavapipe for Vulkan, llvmpipe for GL and GLES `[R]`) and on a macOS runner
  for Metal. librashader's own CLI can compare two runtimes rendering the
  same frame `[V]`, which is a useful cross-check.

---

## 4. Effect on the crate layout, the ADR list and the roadmap

### 4.1 Crates (changes against my review, section 5)

```
top-host-api       NEW  CoreSession and its facets; AV, input, state and effect types. libretro-shaped.
top-session             + NativeSession<S>: CoreSession; effect journal and confirmed-frame boundary;
                          integrity gate; generic rewind ring over serialise buffers
top-libretro-abi   NEW  #[repr(C)] declarations of the libretro API and the top_ext tables;
                        the command classification table. No logic.
top-libretro            cdylib (and staticlib): retro_* over NativeSession; top_ext_query
top-libretro-host  NEW  loader, phase-aware environment dispatcher, LibretroSession. Headless by default.
top-gfx            NEW  GfxBackend trait, FramePacket and mailbox, viewport maths, pacing controller,
                        CPU scalers, conformance harness
top-gfx-d3d11  top-gfx-d3d12  top-gfx-vk  top-gfx-metal  top-gfx-gl  top-gfx-sdl      NEW
top-shader         NEW  librashader wrapper, one feature per runtime
top-ui                  + the egui painter over top-gfx
top-runtime             loses presenter and shaders; gains core selection (native or hosted)
```

Additional CI rules:

- Only `top-gfx-*` and `top-shader` may depend on a graphics binding crate,
  and the lock file holds one version of each.
- Backends do not depend on each other. `top-ui` depends on `top-gfx` only,
  and does not name `PaintCallback`.
- `wgpu`, `egui-wgpu` and `egui_glow` are banned from the tree.
- **Only `top-libretro-host` may load a libretro core.** This is ownership of
  core loading, not a ban on dynamic loading in general: a graphics backend
  or a transitive crate may load a platform graphics library.
- Nothing at or below `top-session` depends on `top-libretro-abi`.
- `top-libretro-host` with default features builds without any `top-gfx-*`.
- The existing rule stands: `top-libretro`, `top-cli` and `top-mcp` do not
  depend on `top-runtime`.

### 4.2 ADR list

No renumbering is needed.

| ADR | change |
|---|---|
| 0001 | Item 3 is replaced by section 3 here. Item 1 gains: the libretro core is also built as a static library. Its status line should name item 3 only (see the header of this document). |
| 0002, 0004 | unchanged |
| 0003 State model | must define the mapping of its encodings to the five savestate contexts, the single size bound that never grows between load and unload, the token form used for managed states, and that the effect journal is outside machine state |
| 0005 Presentation, enhancement, integrity | keeps the core-side sink contracts, the enhancement classes and the integrity policy. Gains: the integrity gate and its transitions (1.6), the effect classes (1.7), and what the HD compositor needs from the backend primitive (3.1). The presenter itself is no longer its subject. |
| **0006** | this document |
| 0007 Shell ABI and input providers | the "frontend contract" ADR my review listed next: C ABI, commands and events, settings schema, input provider trait, and the surface-event and retirement protocol of 2.5 |
| 0008 Evidence | spec confidence levels tied to test tags and CI gates |

### 4.3 Roadmap

| where | change |
|---|---|
| **M1, new E1.9 Headless libretro host (tier H0)** | E1.4 already plans to drive Genesis Plus GX and PicoDrive "via libretro". That harness *is* the first half of hosting. Build it as `top-libretro-host` instead of a throwaway, a year before the frontend needs it, tested against real cores from day one. Includes the classification table and the ABI fixture. |
| M3, E3.0 | this ADR, plus prototypes P7, P8 and P9 |
| M3, E3.1 | shrinks to run loop, core thread, frame mailbox, audio and rate control, input, configuration |
| **M3, new E3.6 Presenter backends, wave 1** | `sdl`, `gl`, `d3d11`, `metal`, and the conformance suite. Covers the three desktop systems with a default and a fallback each. |
| **M3, new E3.7 Shaders** | `top-shader`, the preset-corpus job per qualified backend, built-in presets, per-case GLES qualification. E16.6 remains the catalogue and UI. |
| **M3, new E3.8 Hosted cores in the runtime (tier H1)** | software cores, playable |
| M3, E3.5 | adds the RetroArch conformance job on two pinned builds, the decline-everything host and the loop-back test (1.5) |
| M3 exit | adds: our core passes the conformance job on stable RetroArch; one third-party software core is playable in our frontend |
| **M7, new E7.5 Presenter backends, wave 2** | `vk` and `d3d12`, and hosted hardware-rendered cores (tier H2) with presenter-integrated handoff fixtures. `vk` lands with the Android shell (E7.2). |
| **M7, new E7.6 Core packaging and licence gate for store builds** | the two release profiles of 2.2; the per-core approval list |
| M7, E7.1 | adds the `top_ext` tables, the upstream submission of disallowed settings, the memory-map check against existing achievement sets |
| M7, E7.4 | big picture uses the shared painter |
| M8, E8.1 | per-backend latency mechanisms (3.6), measured for both presentation arrangements. "Second instance" run-ahead is dropped from our frontend; it keeps working in RetroArch. |
| M10, E10.1 | the eligibility allowlist, mode-transition tests, hosted cores through `rc_libretro` |
| M8, E8.2 | the effect journal and the three effect tests of 1.7 under rollback; the netplay handshake of 1.3 |
| M12, E12.1 | reduced MCP surface for hosted cores |
| Prototypes | P5 (hello-frame spine) loses wgpu and merges into P7. P6 (big picture) starts after P7's first backend, because it needs the painter. |
| Backlog | library integration for additional systems (system detection, per-core firmware manager); out-of-process core host on desktop; a second hosted session through a second library image |

---

## 5. Risks and the prototypes that retire them

| # | risk | mitigation |
|---|---|---|
| R1 | Six backends is six times the surface for present, pacing, device loss and shaders. | A narrow trait, everything else written once, the conformance suite, two waves. `vk` and `d3d12` are the expensive ones and come last. **P7.** |
| R2 | librashader has no OpenGL ES runtime entry. Android and Raspberry Pi shaders may need Vulkan. | Presenting and the UI do not depend on it (3.2). **P7** qualifies tested cases only. Until then shaders require `vk` on Android. |
| R3 | The trait leaks: it fits the first backend and bends for the third. | **P7** uses three deliberately unlike backends, with two different thread affinities, before the trait is frozen. |
| R4 | Hosted hardware cores: GL state left behind, context creation on five window systems, a Qt-owned window on Wayland, rarely used D3D paths, lease bugs. | **P8** and the handoff fixtures. Tier H2 is scheduled after software hosting has shipped. |
| R5 | Store rules and licences reduce "hosts any core" on phones to "hosts the cores we bundle". | Stated as two profiles (2.2, 2.9). Owner questions Q15 to Q19. **P8** settles the packaging facts. |
| R6 | libretro is a moving target; the development header defines 21 commands the latest release lacks. | Own ABI crate, the classified-command CI table, the ABI fixture, P9 on two pinned builds. |
| R7 | Managed savestates and the execution phase are experimental and absent from stable RetroArch `[V2]`. They may change before release. | The baseline never uses them. The development job tests acceptance and refusal. |
| R8 | Existing achievement sets depend on memory layout and byte order we have not verified. | Unknowns entries (section 7); check in **P9** with a stub that exposes asymmetric patterns. |
| R9 | A slow shader chain or a blocking present on the core thread stalls emulation. | The owned frame packet lets the presenter move to another thread without a trait change (2.5). P7 measures both. |
| R10 | Apple has deprecated OpenGL and GLES; hosted GL cores on Apple platforms may stop working. Hosted Vulkan there depends on a translation layer that implements a subset. | Tier-2 status, stated. Our own systems never depend on it. |
| R11 | A hosted core crashes or corrupts our process. | Stated as unsupported isolation (2.7). Out-of-process host in the backlog. |
| R12 | D3D12 shaders need `dxcompiler.dll`, with no static option on ARM64 `[V]`. | Ship the library with Windows builds; `d3d11` is the default anyway. |
| R13 | Our host and our core are written by the same team and could share a misreading of the API. | P8 tests the host against other people's cores. P9 tests the core in another frontend. The loop-back test is a regression check, not the proof. |
| R14 | On stable RetroArch our core cannot tell a speculative run from a kept one, so level effects follow whatever ran last. | Durable and achievement effects are host-owned there; input-dependent edge effects are declined (1.7). Recorded as a known limit of the stable profile. |
| R15 | The SDL floor needs a thread hop to the shell's main loop, which adds a copy and up to a frame of latency on the slowest path. | Accepted: it is the fallback, not the default. Measured in P7. |

### Prototypes

- **P9 — our core in RetroArch, two pinned builds.** A stub `top-libretro`
  with mocked chips: a deterministic test pattern, a tone, fake RAM, a rumble
  level and a staged message driven by input. It exercises core options v2
  from the schema, including the "no categories" answer; controller info
  including light gun, multitap and keyboard; disk control; subsystem and
  manifest loading; memory maps with asymmetric patterns checked through the
  addresses rcheevos computes; every savestate context with a size that
  never grows; the AV-enable flags; the effect cases of 1.7; a two-instance
  netplay smoke test; and the extension registration being refused. **Stable
  (v1.22.2)** must pass with self-contained state buffers. **Development
  (pinned commit)** adds the managed-lifetime cases and the execution phase.
  The decline-everything host and the loop-back discovery test run beside
  them. Desktop first, then Android and a sideloaded iOS build. No chip code
  needed, so it can start now.
- **P8 — foreign-core host.**
  1. The ABI fixture against both pinned headers.
  2. Tier H0 loading one software core that the oracle bridge needs: every
     frame form of 2.8 (padded pitch, duplicate, geometry change, repeated
     polls), the lifecycle order, save and load, the quirk matrix, run-ahead
     with hidden frames, the rewind ring.
  3. Handoff fixtures, using fixture cores we write: GL and D3D11 (v1 and v2)
     against P7's presenters; D3D12 (v1 and v2) and Vulkan against a headless
     read-back harness on software rasterisers (section 8, D3). Each covers
     reuse, duplicate frames and recovery.
  4. Packaging, one experiment per profile: a distribution-signed iOS archive
     with one embedded framework core on a device; a Play bundle with a core
     in the base package and one in a Play-delivered module, with the 16 KiB
     alignment check and a launch on a 16 KiB system; a user-imported core on
     a sideloaded Android build.
  5. On an iOS device: one hardware request the device can satisfy and one it
     cannot, with the report of 3.5.

  The headless half (1 and 2) is needed by E1.4 anyway and can start now.
- **P7 — backend spine.** `top-gfx` and the conformance harness on three
  backends chosen to be unlike each other: `d3d11` on Windows, `gl` on Linux
  (desktop GL, and GLES on an Android device), and `sdl` with the software
  driver, presenting on the Qt main thread through the mailbox.
  - Every participant: frame upload, the direct blit, the egui painter page,
    resize, surface retirement and device loss, inside a Qt-owned window
    including Wayland.
  - Backends with a shader runtime (`d3d11`, desktop `gl`): one simple preset
    and one multi-pass preset with history, plus a deliberately rejected
    preset that must leave the game and menu on screen.
  - GLES: the same three, on a real device, recording the context version,
    the driver and the read-back result. The outcome qualifies those cases
    only.
  - `sdl`: the software blit, the CPU filters and the painter tests of 3.4.
    No preset.
  - Latency of same-thread and mailbox presentation under resize, suspend and
    resume, a vsync stall and an audio underrun.

  Exit: the third backend needed no trait change; golden images agree within
  tolerance; the GLES result and the latency numbers are written down. Runs
  in parallel with M2 because it shares no code with the core.

Order: P9 and the headless half of P8 first. P7 alongside M2. The rest of P8
after P7's `gl` and `d3d11` backends exist.

---

## 6. Questions for the owner

| # | question | recommendation |
|---|---|---|
| Q15 | Which third-party cores, if any, ship inside the App Store and Play builds? | None at first. Approve per core, on licence and author consent. |
| Q16 | Is a sideloaded Android build that lets users import cores acceptable next to the Play build? | Yes, as a separate artefact from the same source. |
| Q17 | Licence of the extension header `top_libretro_ext.h`. | A permissive licence for that one header, as libretro does with its own, so other frontends can adopt it. The implementation stays MPL-2.0. |
| Q18 | macOS: direct download (user cores possible), Mac App Store (bundled only), or both? | Direct download first. |
| Q19 | New in revision 2. Hardcore achievement submissions for hosted third-party cores: off, or on for an allowlist of identified core builds? | Off in v1. The allowlist starts empty and grows per (core build, system) after the RetroAchievements approval work (E10.1). Not yet in the owner-questions file; this revision edits no other file. |

---

## 7. What was verified, what was not

**Verified for revision 2 `[V2]`, against these pinned sources:**

- **libretro development header:** libretro-common `ae22debd` (master,
  2026-11-21), `libretro.h`, `libretro_d3d11.h`, `libretro_d3d12.h`. Byte-
  identical to the header vendored in RetroArch master `7d727536`.
  - Environment ids run to 107, with 82–87 and 93–107 beyond the stable
    header. 105 and 106 are experimental.
  - Base number 44 is used by two commands, told apart by the experimental
    bit.
  - `retro_av_enable_flags` has four bits; bit 2 is marked deprecated in
    favour of the savestate context.
  - The five savestate contexts; the three execution phases and their
    definitions; `retro_savestate_lifetime` (release once per successful
    save, at most 16 live states, release before context destroy, unload and
    deinit).
  - The serialisation quirk definitions; `retro_serialize_size` may not grow
    between load and unload.
  - `SET_PROC_ADDRESS_CALLBACK`: registration point, copy requirement,
    "may be called at any time", and the function-pointer type.
  - `SET_CORE_OPTIONS_V2` returns whether categories are supported and
    registers the options regardless.
  - Callbacks take no instance pointer; unrecognised commands return false;
    `RETRO_HW_FRAME_BUFFER_VALID`; a null video frame after `GET_CAN_DUPE`;
    packed pitch is recommended, not required.
  - Direct3D 11 interface v2 and its version 1 negotiation interface.
- **RetroArch stable:** the latest GitHub release is v1.22.2, published
  2025-11-20. Its vendored `libretro.h` ends at id 81. Its Direct3D headers
  define render interface v1 only; its Vulkan header defines render v5 and
  negotiation v2. Its `runloop.c` dispatches 47 and 72, has no case for 33,
  105 or 106, and its negotiation-support query answers Vulkan or zero. Its
  `pkg/apple/make-frameworks.sh` builds and signs one framework per core.
- **RetroArch development** (`7d727536`, 2026-11-29), `runloop.c`: dispatches
  105 (run-ahead builds only) and 106, answers negotiation version 1 for
  D3D11 and D3D12, and has no case for 33.
- **SDL3** (`main`): `SDL_RenderPresent`, `SDL_RenderGeometry` and
  `SDL_RenderGeometryRaw` are documented "should only be called on the main
  thread"; 92 functions in `SDL_render.h` carry that note. `SDL_Vertex.color` is a
  floating-point colour. The raw geometry call takes strided arrays and 1, 2
  or 4-byte indices.
- **librashader** README (master `9d0116f8`, 2026-11-19): full support for
  OpenGL 3.3+, OpenGL 4.6, Vulkan, Direct3D 11, Direct3D 12, Metal and wgpu;
  secondary support for Direct3D 9; no OpenGL ES entry. Thread-safety notes
  for OpenGL and Metal.
- **egui 0.37.0** `epaint`: `Primitive` is `Mesh` or `Callback`; the vertex
  is position, UV and premultiplied sRGBA colour.
- **MoltenVK** README: "a layered implementation of Vulkan 1.4", "a Vulkan
  1.4 subset".
- **rcheevos** `rc_libretro.c` (`develop`): the system check and the
  disallowed-settings lookup both pass an empty library name.
- **Android** page-size guide: the 16 KB alignment requirement for native
  libraries exists. No deadline is relied on here.

RetroArch's `runloop.c` is frontend source. It was read as evidence of which
commands are handled, cited by commit, and nothing was copied from it
(`docs/process/CLEAN-ROOM.md`).

**Verified for revision 1 `[V]`, not re-checked:**

- `libretro_vulkan.h` from `libretro-common` master: interface versions and
  entry points. The hardware context enum (no Metal), the memory descriptor
  flags, the light-gun ids.
- librashader workspace manifest (0.12.1, 2026-10-11): licence, C API and ABI
  versioning, the D3D12 compiler requirement, pinned binding versions.
- crates.io: librashader, egui 0.37.0, wgpu 30.0.2, ash, windows, glow,
  objc2-metal, glutin 0.32.3, sdl3 0.23.0, libloading 0.9.1.
- SDL3 headers on `main`: the `software` renderer, the premultiplied blend
  mode, window creation from existing native handles.
- Apple App Review Guidelines 2.5.2 and 4.7, fetched from Apple's page.
- Google Play "Device and Network Abuse" policy, fetched from Google's page.
- libretro's iOS and Android installation documents.
- rcheevos `rc_consoleinfo.c` (`develop`): the memory regions for Mega Drive,
  Sega CD and 32X.
- By GitHub code search (file paths only, sources not read): PPSSPP,
  SwanStation and the PS2 core reference Direct3D context types.

**From search summaries only `[S]`:** KosmicKrisp status; third-party egui
painter crates and the absence of one for Metal.

**Not verified:**

- What the pinned RetroArch binaries answer at run time. Everything above is
  a source check.
- The libretro lifecycle order as observed, and behaviour on repeated polls
  and on zero or several video callbacks in one run.
- Whether Play feature modules are an accepted route for cores.
- Whether current Android permits loading a library from app-private storage.
- The macOS hardened-runtime entitlement for third-party libraries.
- librashader on OpenGL ES; its minimum Direct3D feature level.
- That a GLES 3.0 context serves every GLES 2 core.
- Which MoltenVK features and extensions real Vulkan cores require; the
  present state of OpenGL and GLES on the newest Apple systems.
- Every per-backend pacing mechanism in 3.6, and every per-platform threading
  constraint beyond SDL's.
- egui's order of texture updates and frees, and its blending colour space.
- Whether RetroAchievements permits run-ahead or rollback in hardcore.
- Behaviour of any hosted core. Nothing was built or run for this document.

**To file in `docs/unknowns/`** (not filed by this revision):

- The byte order inside 16-bit words that existing Mega Drive achievement
  sets were authored against.
- Why the Sega CD Word RAM region is 128 KiB in rcheevos when Word RAM is
  256 KiB, and how the mapping behaves across Word RAM mode switches.
- Which RetroAchievements console id a 32X CD title uses.

**Inspected:** the five input documents named in the brief, prior discussion,
`docs/process/CLEAN-ROOM.md` and `AGENT-ROUTING.md`, the Astra review, and
the sources below. No emulator source was read. Nothing was cloned. Fetched
files went to the session scratchpad and were deleted.

### Sources

- libretro API, development:
  <https://github.com/libretro/libretro-common/tree/ae22debd425c33fe355ac2e51d9a140d7e8b3fa6/include>
  (`libretro.h`, `libretro_vulkan.h`, `libretro_d3d11.h`, `libretro_d3d12.h`)
- RetroArch stable: <https://github.com/libretro/RetroArch/releases/tag/v1.22.2>,
  <https://github.com/libretro/RetroArch/blob/v1.22.2/libretro-common/include/libretro.h>,
  <https://github.com/libretro/RetroArch/blob/v1.22.2/runloop.c>,
  <https://github.com/libretro/RetroArch/blob/v1.22.2/pkg/apple/make-frameworks.sh>
- RetroArch development:
  <https://github.com/libretro/RetroArch/blob/7d727536bea2d60012f9bd3d2d847418d0e10596/runloop.c>
- librashader: <https://github.com/SnowflakePowered/librashader>,
  <https://crates.io/crates/librashader>, <https://crates.io/crates/librashader-capi>
- Crates: <https://crates.io/crates/egui>, <https://crates.io/crates/wgpu>,
  <https://crates.io/crates/ash>, <https://crates.io/crates/windows>,
  <https://crates.io/crates/glow>, <https://crates.io/crates/objc2-metal>,
  <https://crates.io/crates/glutin>, <https://crates.io/crates/sdl3>,
  <https://crates.io/crates/libloading>
- SDL3: <https://github.com/libsdl-org/SDL/blob/main/include/SDL3/SDL_render.h>,
  <https://wiki.libsdl.org/SDL3/SDL_RenderPresent>,
  <https://wiki.libsdl.org/SDL3/SDL_RenderGeometry>,
  <https://wiki.libsdl.org/SDL3/SDL_RenderGeometryRaw>,
  <https://wiki.libsdl.org/SDL3/SDL_CreateWindowWithProperties>
- egui: <https://github.com/emilk/egui/blob/0.37.0/crates/epaint/src/mesh.rs>,
  <https://github.com/emilk/egui/blob/0.37.0/crates/epaint/src/lib.rs>
- Apple: <https://developer.apple.com/app-store/review/guidelines/>
- Google Play: <https://support.google.com/googleplay/android-developer/answer/9888379>,
  <https://developer.android.com/guide/practices/page-sizes>
- libretro docs: <https://docs.libretro.com/guides/install-ios/>,
  <https://github.com/libretro/docs/blob/master/docs/guides/install-android.md>
- rcheevos: <https://github.com/RetroAchievements/rcheevos/blob/develop/src/libretro/rc_libretro.c>,
  <https://github.com/RetroAchievements/rcheevos/blob/develop/src/runtime/rc_consoleinfo.c>,
  <https://docs.retroachievements.org/libretro-core-support/>
- MoltenVK: <https://github.com/KhronosGroup/MoltenVK>
- KosmicKrisp: <https://www.phoronix.com/news/KosmicKrisp-Vulkan-1.4-2026>,
  <https://docs.mesa3d.org/drivers/kosmickrisp.html>
- egui painters: <https://docs.rs/egui-directx11>,
  <https://github.com/adrien-ben/egui-ash-renderer>

---

## 8. Disagreements with review

All seven required changes are applied, and all five factual corrections are
accepted. Every contested fact I re-checked came out the reviewer's way. The
optional improvements are applied too (ABI fixture, structured fallback
reasons, goldens apart from machine hashes, the loader rule, the ADR-0001
wording). I kept my own position on three narrow points.

**D1 — The fast-savestates bit is not a field of `RunControl`.** The review
says 1.2 "reduces the four AV-enable bits to two booleans". That was an error
and `RunControl` now carries three. I left the fourth out on purpose. The
header marks `RETRO_AV_ENABLE_FAST_SAVESTATES` "deprecated: use
`RETRO_ENVIRONMENT_GET_SAVESTATE_CONTEXT` instead, except for compatibility
purposes" `[V2]`. Its meaning (same binary, never on disk) is what
`StateContext` already says. Carrying it twice in the native contract would
let the two disagree. The adapters keep the compatibility: the export adapter
reads the bit when the context query is declined, and the host adapter sets
it for cores that predate the query (2.6).

**D2 — Level effects are not declined on stable RetroArch.** The review asks
the core to "decline effects requiring information the host cannot supply".
I apply that to edge effects (1.7). I do not apply it to rumble and LEDs. The
rumble interface sets a motor **strength** per port `[V2]`. It is a level,
not an event, and the next run overwrites it, so a wrong value from a
speculative run lasts one frame at most and nothing irreversible is kept.
Declining rumble whenever the phase is unknown would remove a standard
feature for every user of the stable release, which has no phase query at all
`[V2]`. The limit is recorded as R14, and the development build uses the
phase to skip speculative runs.

**D3 — P8's D3D12 and Vulkan handoff fixtures are headless.** The review asks
for D3D11 and D3D12 hosted-core fixtures in P8. D3D11 is there, against the
real presenter. The `d3d12` and `vk` presenters are wave 2 (E7.5), and I am
not pulling them forward into a prototype. P8 therefore exercises the D3D12
and Vulkan handoffs (v1 and v2, reuse, duplicate frames, recovery) against a
read-back harness on software rasterisers, with no swap chain. That tests the
lease contract before the trait is frozen, which is the review's point. The
presenter-integrated fixtures are an exit criterion of E7.5.

One characterisation I would put differently, with no effect on the outcome:
the review says revision 1 "attributes universal presentation-thread affinity
to libretro". Revision 1 attributed it to libretro for hosted hardware cores
only. Extending it to every backend was my own design choice. It was wrong
either way, and SDL is the counterexample.

---

## 9. Revision history

- 2026-11-29, revision 1 (fable-5.2): initial proposal, commit `e4a8d96`.
- 2026-11-29, revision 2 (fable-5.2): applied the Astra review (seven required changes, five factual corrections, three optional improvements); re-verified the contested facts against pinned sources (`[V2]`, section 7); added 1.7, 2.8, 2.9, Q19 and section 8 (three disagreements). Status remains PROPOSED.
