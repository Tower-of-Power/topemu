<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0014 — The desktop shell is egui on SDL3, drawn by our own painter

- Status: **accepted** (2026-12-03), decided by the orchestrator under the owner's delegation after cross-family review by gpt-6.2-astra. The review said accept after changes, and this text applies them. The production shell may start once this ADR is on `main` (§6). Amended in place on 2026-12-23 under Decision: the C++23 tripwire is retired.
- Date: 2026-12-03
- Author: fable-5.2 (design sub-agent). Deciders: owner, delegated to the orchestrator.
- Amends: ADR-0001 item 1 (the desktop clause), and [ADR-0006 r2](0006-frontend-core-contract-and-video-backends.md) §4.1 (the crate list and the banned-dependency set). It adds reading notes to ADR-0006 §§2.5, 3.1, 3.2, R4 and P7. The notes change wording and no rule.
- Inputs: the frontend plan r3 (prior discussion; the relative link resolves once that PR merges), with its review and re-check by gpt-6.2-astra; astra's review of this ADR; the stack reviews by Fable (§§1.1–1.3) and Astra; Vision; [ADR-0005 r2](0005-presentation-enhancement-integrity.md); ADR-0006 r2; [ADR-0013 r2](0013-debugger-stop-and-replay.md) §6.
- Evidence tags, as in ADR-0006: `[V]` checked in the cited document, `[R]` recalled and not checked, `[A]` checked by the reviewer on the profiling host and reported in the review. Nothing was built or run for this ADR. The plan's section 11 lists the three small host probes its revision 3 ran.

## Context

ADR-0001 item 1 put a Qt 6 Widgets shell on the desktop, talking to the Rust runtime through a hand-written C ABI, because cxx-qt has no Widgets bindings. Since then three things changed.

- **ADR-0006 gave egui most of the application.** One painter in `top-ui` draws the overlay, the devtools and the big picture on every backend (§3.4, E7.4). Debugger panels live there so that the C ABI does not grow by a function per debugger feature (Fable stack review §1.2 b). A Qt shell would add a second UI beside it, for the game list and the settings.
- **The product is a debugger first.** The Vision's reason to exist is the homebrew author. ADR-0013 §6 makes the GUI, the CLI and MCP three clients of one session. Most of what the desktop shows is panels.
- **Every gate must be headless.** The owner's constraint of 2026-12-02: work on the profiling host, and never launch a graphical application automatically.

The frontend plan proposed a Rust-native shell. Its reviewer agreed for the Linux desktop milestone and named what the choice puts at risk: accessible tables, focus, docking and native text entry, which Qt provides and which we would have to deliver through our own integration. This ADR decides the toolkit and assigns that work.

## Decision

### 1. Replacement for ADR-0001 item 1

ADR-0001's other items stand. Replace item 1 with:

> 1. **Rust core, a Rust desktop shell, native mobile shells.** On desktop the shell is `top-app`, a Rust binary. The whole application UI is egui, laid out in `top-ui` and drawn by the one painter of ADR-0006 §3.4 over `top-gfx`, in a window that SDL3 creates and owns. There is no Qt and no C ABI between the desktop shell and the runtime. Kotlin/Compose on Android and SwiftUI/Metal on iOS remain, and reach the runtime through the plain C ABI (`top-ffi`). libretro is a Rust `cdylib` and a static library. The C++23 tripwire stands as the owner's amendment of 2026-11-29 left it.

**Amended 2026-12-23** ([issue #185](https://github.com/Tower-of-Power/topemu/issues/185)), decided by the architecture guardian: the C++23 tripwire named in the last sentence of the quoted item is retired. The ARM64 Rust-versus-C++ comparison has no recorded result, and it no longer informs anything now that the Rust SH-2 core is the production one. Instruction budgets and the performance census track speed.

Item 4 already puts SDL3 on desktop for input. SDL3 now also owns the desktop window and the main loop.

**Failing scenario.** A homebrew author stops at a breakpoint and wants a new panel that shows which rule fired. With the Qt shell that is a C ABI function, a C++ model class, a widget and a test in a second test runner, in a build that needs CMake beside Cargo. The panel next to it is egui, because ADR-0006 put the devtools there, so the author sees two toolkits in one window and we maintain both.

### 2. Crates and boundaries

| crate | role | rule |
|---|---|---|
| `top-ui` | Every screen, and the painter. A function from a model snapshot and abstract UI events to commands, meshes, an accessibility tree and text-input requests. | Depends on the `egui` core crate and on `top-gfx`, and on no backend. Holds no session and names no window system. `default_fonts` is off (§3). `PaintCallback` stays banned (ADR-0006 §3.4). |
| `top-platform-sdl` | The SDL3 side: window, event pump, text input, clipboard, gamepads, audio stream, and the platform accessibility adapter. | With `top-gfx-sdl`, the only crates that link SDL. |
| `apps/top-app` | The binary `top`. SDL initialisation, the main loop, wiring. | Contains no logic a test would want to reach. |
| `top-ffi` | The C ABI for shells. | Mobile shells only. The desktop does not use it. |

`eframe`, `egui-winit` and `winit` join `wgpu`, `egui-wgpu` and `egui_glow` on the list ADR-0006 §4.1 bans from the tree. Each would bring a second window owner or a second renderer.

**The ban is checked on what Cargo resolves, and that check is part of this decision.** `arch_lint` builds its transitive graph from workspace edges `[V]` (`tools/arch_lint.py`, `check_crates`). A wrapper crate outside the workspace could bring in `winit` and never appear in that graph. So the plan's step F7 adds a check of package identities in the resolved graph: `cargo metadata` from the committed lock file, for each supported target and each feature set we ship, with normal and build dependencies. It is an `arch_lint` rule. It fails on any package of the banned list, wherever in the graph it sits. It also fails on `epaint_default_fonts`, the package behind egui's `default_fonts` feature `[A]`, so "the bundled fonts are off" (§3) is checked in the builds we ship and not only in a manifest. A fixture reaches a banned package through a wrapper that is not a workspace member, and must fail. The licence check of §3 reads the same graph. Plan section 2.6 specifies both.

**ADR-0006 §4.1 is amended.** This is a change of rule, not of wording. Its crate list gains `top-platform-sdl` and `apps/top-app`. Its banned set gains `eframe`, `egui-winit`, `winit` and `epaint_default_fonts`. SDL may be linked by `top-gfx-sdl` and `top-platform-sdl`, and by no other crate.

**Reading notes for ADR-0006.** Where §2.5, §3.1, R4 and P7 say "the Qt shell", "the Qt main thread" or "a Qt-owned window including Wayland", read "the desktop shell", "the shell's main thread" and "the SDL3-owned window, on X11 and on Wayland". These notes change wording and no rule. §2.5's main-thread rule for `SDL_Renderer` is now met by construction, because SDL owns the main loop. In §3.2 the `sdl` backend no longer attaches to a foreign window: it renders into the shell's own.

### 3. Licence

The project is MPL-2.0 because the GPL conflicts with App Store terms (ADR-0001, owner's amendment).

- **egui** is MIT or Apache-2.0 `[A]`. We do not pick one. `NOTICE` carries each shipped crate's copyright line and licence text, and the contents of its own `NOTICE` file where it has one. That meets either licence. MIT asks that the copyright and permission notice go with every copy. Apache-2.0 §4 asks that recipients get the licence, that modified files say they were changed, and that attribution notices are kept. We ship these crates unmodified. A patched copy would have to carry change notices.
- **SDL3** is zlib `[V]` (its `LICENSE.txt`). It has three conditions. The origin must not be misrepresented, and we must not claim to have written SDL. An altered source version must be plainly marked as altered. The notice must stay in any source distribution. An acknowledgement in the product's documentation is appreciated and not required. We give one in `NOTICE` anyway. We do not alter SDL.
- **Unicode-3.0 joins the code allowlist**, by the orchestrator's decision under the owner's delegation (2026-12-03). With the bundled fonts off, egui 0.37.0 still resolves `egui → epaint → unicode-properties 0.1.5`, whose licence is `(MIT OR Apache-2.0) AND Unicode-3.0`. `unicode-ident` is in the build graph with the same conjunction `[A]`. An allowlist without Unicode-3.0 rejects the toolkit this ADR chooses. The orchestrator's grounds: Unicode-3.0 is permissive and OSI-approved, it is compatible with MPL-2.0, and it does not restrict store distribution. What it asks `[V]` (Unicode License v3): its copyright and permission notice must appear with every copy of the data or software, or in the documentation that goes with it. `unicode-properties` compiles Unicode tables into the binary, so `NOTICE` carries that notice for every target that ships `top-ui`.
- All three may be linked statically. The licence check of the plan's F7 reads the resolved graph (§2), and it must pass on the pinned graph before either dependency is merged.
- **Qt was not excluded by its licence.** LGPL Qt on desktop coexists with an MPL-2.0 application, subject to the distribution and relinking obligations of the modules selected. ADR-0001 had already kept Qt off mobile, so Qt never reached the iOS App Store or Google Play. The plan's first revision counted the licence among its reasons, and the review corrected it. What this decision removes is one set of obligations from the desktop packages. That is a convenience, not a ground.
- **Store builds.** ADR-0006 §2.2's two release profiles are unchanged. A mobile store build contains our MPL-2.0 code, egui wherever a shell shows `top-ui` surfaces, and neither SDL nor Qt (ADR-0001 item 4). ADR-0006 counts the Mac App Store under profile A. A desktop build for it now carries only permissive dependencies, which avoids the question of relinking an LGPL library inside a signed, sandboxed bundle `[R]`. We do not rely on that: no Mac App Store build is planned.
- **Fonts are the part that needs care.** egui draws nothing until it has fonts. Its bundled set is behind `default_fonts`, and that bundle's manifest requires OFL-1.1 and the Ubuntu Font Licence 1.0 `[A]`. Decision: `default_fonts` stays off. `top-ui` embeds a proportional and a fixed-width font, each under OFL-1.1 or a more permissive licence, and none under the Ubuntu Font Licence. OFL-1.1 permits bundling with software that is sold `[R]`. For each embedded font we ship its copyright notice and the full text of its licence `[A]`, per build target that carries the font. Fonts are data beside the code and do not change the licence of our source files. They get their own allowlist in the licence check.

### 4. Accessibility and text input: the risk this decision takes

Qt would give four things without work from us: accessible widgets, keyboard focus that behaves like the platform, native text entry through the input method, and native menus and dialogs. With egui in an SDL3 window, egui supplies the pieces and **our integration** connects them to the platform. Nothing ready-made does it for an SDL3 window `[R]`. The decision turns on delivering this.

| interaction | `top-ui` owns | `top-platform-sdl` owns |
|---|---|---|
| Keyboard navigation and focus | Focus order, Tab and arrow traversal, focus return after a dialog and after a debugger stop, and our own focus model for virtualised lists, since egui cannot focus a row it did not lay out that frame. | Delivering key events. |
| Text input | Turning preedit, commit and cancel into egui's composition events, and reporting the caret rectangle of the focused field. | Starting and stopping SDL text input as a field gains and loses focus, forwarding SDL's text-editing and text-input events as preedit and commit `[R]`, and placing the candidate window from the caret rectangle. |
| Clipboard | Copy requests out, paste in as an event. | Reading and writing the system clipboard through SDL. |
| Accessibility | The semantic tree of roles, names, values and actions, from egui's AccessKit output `[R]`, and action requests accepted back as events. | Feeding tree updates to the platform's adapter (AT-SPI on Linux) and returning its action requests. Both directions. |
| File and folder pickers | Asking for one. | The operating system's own dialog, through SDL `[R]`, so this one interaction is native and already accessible. |

**How the risk is retired, in three stages.**

1. **Headless, with every UI step.** A scripted journey: filter a virtualised game list by typing, including one composed character; edit a setting; hit a breakpoint and return focus to the stopped debugger. At each named state the test asserts semantic roles and available actions, composition text, emitted commands and the image. An image test alone would pass a UI that no screen reader can use. The plan's steps F7b, F10a–c, F11 and F12a carry it.
2. **By a person, before the first milestone is called accessible.** The owner's hands-on pass on Linux: a screen reader reading the game list, the settings and the debugger, and an input method composing in the filter box with the candidate window in the right place. Stage 1 shows that we emit the right tree and handle the right events. It cannot show that the result is usable.
3. **Per platform, when multiplatform work resumes.** The same pass on Windows and on macOS, each with its own screen reader and input method. macOS also raises the global menu bar, which this design does not provide.

**Not verified today:** stages 2 and 3, in full. The reviewer checked headless rendering on the profiling host `[A]` and said plainly that interactive accessibility and input methods were outside what could be checked there.

What we give up without a plan to recover it: the native look, and Qt's docking. Panels have fixed splits first. Dockable and detachable panels are our own work later.

### 5. Fit with the shader pipeline and the presenter

ADR-0005 and ADR-0006 are implemented as written. The toolkit sits beside the pipeline and does not enter it.

- **Order of drawing.** `draw_source` shows the game through an optional shader chain. `draw_mesh` then composes the UI over the result (ADR-0006 §3.1). The game's shader pass comes first, and the UI is never an input to a preset.
- **One painter.** The mesh-only painter of ADR-0006 §3.4 is the only renderer of egui output, on all six backends. Devtools viewers are textures. The application UI adds screens and adds no painter.
- **librashader is untouched.** Each backend pairs with its own runtime under the per-backend version lock of ADR-0006 §3.3. egui was already outside that lock. Qt would have put a second graphics stack in the same window. This puts none.
- **A failed preset keeps the UI.** ADR-0006 §3.3 makes a failed chain fall back to the direct blit. The UI is drawn after it either way, so the game and the menu stay on screen. The UI also works on the `sdl` software floor (§3.2), slowly at high resolutions. Both cases are tests in the plan (F8a, F18).
- **Window and surface.** We own both. ADR-0006's risk R4 listed "a Qt-owned window on Wayland" and its prototype P5 forwarded input from Qt to egui. Both disappear. The rule "shells own windows; a backend is created from a native surface handle that the shell passes in" stands. The shell is now `top-app`, and the handle comes from the SDL window.
- **Threads.** ADR-0006 §2.5 is unchanged. `sdl` presents on the main thread. The other backends keep free affinity. The first milestone presents `gl` on the main thread as well, which lets the debugger redraw while the machine stands at a cut. UI layout produces plain data, so it crosses the mailbox when a hosted hardware core forces core-thread presentation.
- **ADR-0005.** The resolved surface, the DAC profile and the digests are computed in `top-session` and reach the presenter as a `FrameRef` (§§3.2–3.3). The toolkit sees pixels and never codes. **The v1 HD compositor asks nothing of the backend** (ADR-0005 §8.3 `[V]`). It composes on the CPU and submits an owned software frame. That frame is an ordinary source: it goes through the shader chain, the `sdl` floor and `video_refresh` like the native one. ADR-0006 §3.1 left room for one extra call with a named built-in pipeline, on a condition. ADR-0005 §8.3 settled the condition: an off-screen target and that pipeline belong to a possible later GPU compositor. A presenter written from this ADR implements neither. The layer tap is unaffected. The integrity gate stays at the session (§10.1). The UI disables what the gate refuses and decides nothing itself.
- **P7 stays open in full.** Real backends, real presets, GLES, and the latency of both presentation arrangements still have to be qualified on a display. Headless gates on llvmpipe do not close it.

### 6. Headless testability, and when the shell may be built

The UI is a pure function, so its tests are `cargo test`: scripted events in, and assertions on commands, meshes, the accessibility tree and text-input requests. Images are rendered by the reference rasteriser in `top-gfx`, the software reference of ADR-0006 §3.7. No code path in a test creates a window.

The device side was checked by the reviewer on the profiling host without opening a window or an audio device `[A]`: the installed SDL 3.4.18 lists the `dummy` and `offscreen` video drivers and the `dummy` audio driver, and a desktop GL core context was made current on no EGL surface, on llvmpipe and on the Radeon (Mesa 26.2.5, GL 4.6), with the display variables unset.

A Qt shell would have been tested through Qt's offscreen platform, a C++ test runner, a CMake build and the C ABI between the tests and the code under test.

Limits, stated: UI image goldens hold per target triple, because egui tessellates in floating point. And headless is not interactive (§4).

**Order of work.** The painter, the UI bridge, the backends, the runtime and the debugger panels are egui under ADR-0006 whatever the shell is, and were never blocked. The shell screens and the application binary (the plan's F10 and F12b) waited for this ADR to be accepted. They may start once it is on `main`.

### 7. Mobile, later

This ADR decides the desktop. ADR-0001's mobile shells are unchanged.

- Compose and SwiftUI keep their platform's text input, accessibility and lifecycle. Nothing here asks them to give those up.
- `top-ui` takes abstract events and draws through `top-gfx`, so the overlay, the debugger panels and the big picture are available to a mobile shell as a surface it hosts, on Metal, Vulkan or GLES. Whether a phone's game list and settings are native screens or `top-ui` screens is decided with the shell ABI that ADR-0006 §4.2 foresaw, when mobile work starts. The settings schema is shared either way.
- **One acceptance check goes with the mobile shell ABI milestone**, for any `top-ui` surface that a Compose or SwiftUI shell hosts. Compose text in a field with the platform's input method. Reach and activate a control with TalkBack, and with VoiceOver. Send the app to the background, bring it back, and find the focus where it was. A native shell's own facilities do not reach inside a surface we draw ourselves, so the bridge is ours there too. The desktop milestone does not wait for this.
- SDL stays off mobile (ADR-0001 item 4). `top-platform-sdl` has siblings there, not ports.
- Nothing in the store profiles of ADR-0006 §2.2 changes.

## Consequences and known risks

- One UI, one language, one build and one test runner, for people and for the agents that implement steps. The C ABI no longer grows with the desktop.
- `top-ffi` loses its first consumer. It will be exercised only when the mobile shells start, so its mistakes are found later. The libretro core is a C ABI over the same session and is exercised now. `top-ffi` gets a headless C harness when it is written.
- **We own accessibility and text input on every desktop platform.** This is the main cost. §4 retires it in stages, and "What would make us revisit this" says what happens if it cannot be retired.
- The desktop does not look native. DuckStation's model is kept for what is where. The look is ours.
- egui releases a breaking version roughly every six weeks (Fable stack review §1.3, `[V]` there). One crate is pinned, the painter is ours, and an upgrade is its own PR gated by the image and semantic tests.
- egui 0.37 requires Rust 1.95 `[A]`. The workspace declares 1.85 and pins 1.98.1. Only `top-ui` and the crates that depend on it raise their `rust-version`. The core layer and `top-libretro` keep 1.85.
- Two embedded fonts do not cover CJK file names. Until a platform font source exists they show as missing glyphs.
- The Rust bindings for SDL3 are young `[R]`. SDL is confined to two crates behind our traits.
- An immediate-mode UI redraws often. On a host with little headroom the main thread's repaint must not take time from the core thread. The plan measures it in two runs. F9d is the baseline, with no UI in it. F9e repeats it with panels on screen (trigger 5). Repainting only on change is the first remedy.

## What would make us revisit this

1. **The hands-on pass fails and the integration cannot be fixed.** A screen reader cannot work the game list, the settings or the debugger, or an input method cannot compose, and two rounds of integration work do not change that.
2. **A platform cannot be served.** When multiplatform work resumes, Windows or macOS accessibility or text input proves undeliverable through SDL3 and an adapter we can maintain.
3. **egui stops fitting.** It is abandoned, changes its licence, or stops producing plain meshes and texture updates that our painter can draw.
4. **SDL3 falls short as the window owner** on a platform we ship, in a way P7 finds and SDL cannot be made to fix: input-method support under Wayland, fractional scaling, multiple windows for detached panels.
5. **The UI costs the machine time** on a host near real time, and repainting on change does not cure it. The measurement is the plan's F9e. F9d measures the core, the mailbox, the resolver and an audio consumer, and has no layout or repaint in it, so it cannot fire this trigger. F9e runs the same core workload with the debugger panels on screen and repaint-on-change enabled, in ten alternating pairs with the baseline. The trigger fires when, on a workload whose baseline run holds real time, the panels-on run of the same pair misses a deadline or underruns, in at least seven of the ten pairs.
6. **The owner decides the desktop must look native.**

Triggers 2 and 4 may point at the window library and not at the toolkit. A change there stays inside `top-platform-sdl` and its siblings. For the others the way back is bounded: `top-session`, `top-runtime`, the backends and the egui panels do not depend on the shell, so a Qt shell could still be built over `top-ffi` as ADR-0001 first described, hosting the same panels. What would be rewritten is the game list, the settings and the main window.

## Alternatives considered

- **Qt 6 Widgets, as accepted in ADR-0001.** Mature tables, docking, focus, accessibility and text entry, and a native look. Rejected because it is a second UI beside the egui one ADR-0006 already requires, in a second language with a second build system and a hand-written ABI, and because its tests cannot run as plain functions.
- **Qt Quick through cxx-qt or the Qt Bridge for Rust.** cxx-qt is 0.x and describes its API as changing frequently. The bridge calls itself a beta and covers QML only (Fable stack review §1.3, `[V]` there). It is still a second UI.
- **Slint.** Capable, and it targets mobile. Its free licences are GPL-3 or a royalty-free licence with conditions `[R]`, which reopens the store question the project settled with MPL-2.0, and it brings its own renderer beside ours.
- **iced.** It renders through wgpu, which ADR-0006 removed from the tree.
- **egui through `eframe` or `egui-winit`.** These have the most used accessibility and input-method glue `[R]`. But winit would own the window and the event loop while SDL3 is still required for gamepads (ADR-0001 item 4) and for the `sdl` floor, whose renderer must be driven from SDL's main thread (ADR-0006 §2.5). That is two event loops. Their renderers are `egui_glow` and `egui-wgpu`, which ADR-0006 bans. We take the `egui` core crate and write the integration. This is the alternative to look at again if trigger 2 or 4 fires.
- **A native toolkit per desktop system.** Three shells instead of one.
- **Dear ImGui.** A C++ dependency with no accessibility support `[R]`, for a UI that ADR-0006 already writes in egui.

## Supersession

The first three rows were applied with the acceptance, in the same change. Earlier ADRs keep their historical text (ADR process).

| document | change |
|---|---|
| ADR-0001 | Status line gained: "Amended by ADR-0014 (accepted) — item 1: the desktop shell is egui on SDL3." The replacement text is §1 here. Item 1's original text stays as history. |
| [ADR-0006](0006-frontend-core-contract-and-video-backends.md) | Status line gained: "Amended by ADR-0014 (accepted) — §4.1: the crate list and the banned set; reading notes for §§2.5, 3.1, 3.2, R4, P7: the desktop shell is `top-app`." Both are §2 here. |
| ADR index | This ADR's row is "accepted", and ADR-0001's row names the amendment. |
| `ROADMAP.md` E3.2 and prior discussion | "Desktop shell (Qt 6)" becomes "Desktop shell (egui on SDL3)". Not ADR edits, and not made here. The orchestrator makes them after this ADR merges. |

The frontend plan lists further amendments (crate rules, a trait name, pacing below full speed). They are not part of this decision and go to a later ADR that records what the first implementation built.
