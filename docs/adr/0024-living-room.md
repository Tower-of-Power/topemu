<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0024 — Living room: a second presentation root for the TV

- Status: **proposed** (UX-D0; becomes accepted when the orchestrator approves it after one cross-family review, under the owner's delegation, together with the mockup frames)
- Date: 2026-12-20
- Decider: orchestrator under the owner's delegation
- Scope: [#1049](https://github.com/Tower-of-Power/topemu/issues/1049) (UX-D0) in epic [#1031](https://github.com/Tower-of-Power/topemu/issues/1031); interface plan r3 §6, §6.1, §6.2 and §7 (Track D); implements legacy epic [#152](https://github.com/Tower-of-Power/topemu/issues/152) (E7.4, "Shared in-game UI / big picture")
- Blocks: [#1050](https://github.com/Tower-of-Power/topemu/issues/1050) and [#1051](https://github.com/Tower-of-Power/topemu/issues/1051) (the D1 pad action path and the D2 Home and game page)
- Related ADRs: [ADR-0006](0006-frontend-core-contract-and-video-backends.md) (§3.4: one painter draws the big picture, row "M7, E7.4"), [ADR-0014](0014-frontend-toolkit.md) (egui on SDL3, `top-ui` owns every screen, `top-platform-sdl` owns gamepads and the accessibility adapter)
- Mockups: `crates/top-ui/tests/living_room_mockups.rs`; `TOP_UI_DUMP=<dir>` writes `lr-mockup-{home,game,quick-menu,settings,controllers,search}.png`, plus `lr-mockup-home-720p.png` and `lr-mockup-home-2160p.png` from the scaling check
- Evidence: every `file:line` below was read on `main` at `88bcca2f`. Nothing was built or run to write this ADR.

---

## 0. Decision in brief

1. **One app, two presentation roots.** `Presentation::{Desktop, LivingRoom}` selects which root draws the window. Both roots read the same library model and catalogue, name games by the same `GameId`, emit the same `ShellCommand`s and use the same async services (media, saves, soundtrack, achievements). Living room always runs with `Audience::Player`.
2. **Focus is per presentation.** The living room keeps its own focus model with a stable `(screen, shelf, item)` identity, deterministic scroll-into-view, and defined restoration after a row disappears, a filter changes or a dialog closes. `ListFocus` stays the desktop's list focus.
3. **10-foot tokens.** At the 1920 × 1080 reference layout: body text ≥ 24 pt, focus targets ≥ 64 pt on both axes, a 5 % safe area on every edge, and one unmistakable focus ring (scale plus glow; the motion part obeys the reduced-motion preference). A user UI scale and safe area adjust it. Verified at 720p, 1080p and 4K.
4. **A device-aware pad action path in the host (contract for D1).** Guide, and the Select+Start chord on pads without one, are recognised before guest routing. The host decides which pad owns UI focus, the chord timing, stick hysteresis and repeat, and returns every input to neutral on transitions. The button map is fixed in §5.
5. **One host-owned quick menu and background session (shared with A4).** The host owns the pause, acknowledges it, restores a pause that was already on, saves at the next completed field, and orders Esc and Guide. The running session stays visible to the shared model while its video is hidden.
6. **No mouse is ever needed.** First run, missing BIOS, media choice, launch errors and folder choice all have pad paths. The living room never opens a native OS file picker.
7. **Translated from day one.** Every living-room string goes through `top-i18n`'s `t!`.
8. **Accessibility.** AccessKit semantics are tested on every living-room screen, and a test asserts that UI focus and AccessKit focus agree. Native delivery is AT-SPI on Linux only today; other platforms are separate cuts.
9. **Entry and exit.** View → Living room, Guide held in the desktop library, `--living-room`, the setting "Start in living room", and Switch to desktop / Quit TopEmu in the Home menu. Navigation sounds are optional and off by default.
10. **Track D implements legacy epic #152 (E7.4).** This ADR is that epic's design record; #152 closes when Track D's journey test lands.

---

## 1. Context

The interface plan's Track D asks for a full-screen, gamepad-first presentation for a TV read from about three metres away. ADR-0006 already reserved it: one painter in `top-ui` draws "the overlay, the devtools and the big picture on every backend" (ADR-0014 §Context, quoting ADR-0006 §3.4 and E7.4). The plan's review found that today's base is thinner than it looks:

- **`UiEvent::PadKey` is a keyboard adapter.** The variant carries a key, a press flag and modifiers, and no device (`crates/top-ui/src/bridge.rs:37-42`). The bridge turns it into an egui key event with `repeat: false` hard-coded (`crates/top-ui/src/bridge.rs:96-106`). The only pad signal the UI keeps is "last input was a controller" (`crates/top-ui/src/bridge.rs:240-244`, set at `crates/top-ui/src/bridge.rs:404-405`).
- **SDL sends `PadKey` only while UI navigation owns the pad.** `set_pad_navigation` releases held pad buttons when it turns on (`crates/top-platform-sdl/src/events.rs:140-148`); the desktop loop turns it on whenever `pad_drives_ui()` holds (`apps/top-app/src/desktop.rs:253`). With it off, buttons go to the guest (`crates/top-platform-sdl/src/events.rs:475-490`).
- **The button map is a keyboard map.** `pad_navigation` maps the D-pad to arrows, South to Enter, East to Escape, North to Ctrl/Cmd+I, and the shoulders to Shift+Tab and Tab (`crates/top-platform-sdl/src/events.rs:684-707`). Every other button, Guide included, maps to nothing (`crates/top-platform-sdl/src/events.rs:705`). During play the guest gets the buttons and Guide is bound to nothing.
- **`ListFocus` is one linear list or grid.** It "remembers a row by its stable data key across filtering, scrolling and modal dialogs" (`crates/top-ui/src/list_focus.rs:73-84`), falls back to the first row when the remembered one is filtered out (`crates/top-ui/src/list_focus.rs:106-112`, `:126-130`), and leaves a grid only to the left or the right (`crates/top-ui/src/list_focus.rs:62-66`). It has no notion of a second shelf, a vertical move between shelves, or a nested screen.
- **`background_game` is only a visibility flag.** The layout drops the running game from `ShellModel` while it is set (`apps/top-app/src/desktop/layout.rs:206-211`; field at `crates/top-ui/src/shell.rs:602`), and `ShellCommand::ReturnToGame` only clears it (`apps/top-app/src/desktop.rs:1128`). Nothing owns the pause, nothing orders Esc against Guide.
- **Scale already composes.** The bridge turns drawable pixels into points with display scale × zoom (`crates/top-ui/src/bridge.rs:370-376`), so a TV scale is another factor in the same product, not a second coordinate system.
- **Native accessibility is Linux only.** The AT-SPI adapter is compiled only under `#[cfg(target_os = "linux")]` (`crates/top-platform-sdl/src/accessibility.rs:23-25`, re-exported at `:95-96`); every other platform gets `NoAccessibility`, which reports inactive and drops every update (`crates/top-platform-sdl/src/accessibility.rs:12-21`). `top-platform-sdl` picks between them with the `DesktopAccessibility` alias (`crates/top-platform-sdl/src/lib.rs:17-23`).

`Audience` (cut A1) and `top-i18n` with its `t!` macro (cut B0) do not exist on `main` yet; this ADR names them as the plan does and depends on those cuts landing first.

So the TV screens cannot be drawn honestly until the host can tell pads apart, see Guide during play, own the pause, and the UI can hold two-dimensional focus. This ADR fixes those contracts before D1, A4 and D2 build them.

---

## 2. One app, two presentation roots

```text
             ┌────────────── shared (one instance) ──────────────┐
             │ catalogue / library rows   GameId                 │
             │ ShellCommand eligibility   running session        │
             │ media, saves, soundtrack, achievements services   │
             └───────────────┬──────────────────────┬────────────┘
                             │                      │
                 Presentation::Desktop   Presentation::LivingRoom
                 Shell + ListFocus       LivingRoom + TvFocus
                 Audience from settings  Audience::Player, always
```

### 2.1 What is shared

- **Catalogue and selection identity.** Both roots read the same library model. A game is named by `GameId` (`crates/top-ui/src/game_list.rs:41`) in both, so "the selected game" survives a switch between presentations, and so does a launch in flight.
- **Commands.** Both roots emit `ShellCommand` (`crates/top-ui/src/shell.rs:159`). Whether a command is available (a game running, a slot ready, an integrity gate) is computed once, by the code that computes it today. The living room adds no command the desktop cannot express; where a TV screen needs a new verb (for example "load the newest state after launch" for Continue) it is added to `ShellCommand` and is then available to both roots.
- **Async services.** Media and artwork lookups, the save-thumbnail pipeline, the soundtrack player (host-owned "active album" from plan §5) and achievements are host services with one instance each. A root only asks for what it shows; both roots go through the same request budget (the existing limit of four texture uploads per pass).
- **The running session.** There is one session. Which root is in front never starts, stops or pauses it by itself; only the quick-menu flow of §6 does.

### 2.2 What is per root

- **Drawing and layout.** The living-room root is a new module in `top-ui`, with its own screens (Home, game page, quick menu, settings, controllers, search). It never calls into the desktop `Shell` for layout, and the desktop never draws a TV screen.
- **Focus state** (§3).
- **Audience.** The desktop follows the audience setting (A1). The living room always runs as `Audience::Player`: no debugger entries, no developer cards, no developer-only settings. A guest diagnostic in the living room is the quiet note of plan D1, never a modal.

### 2.3 Boundary rule

`Presentation` is host state in `top-app`; `top-ui` exposes one entry point per root, and both take the same model snapshot. A living-room screen that needs data the shared model lacks adds it to the shared model (plan §6.1 data contract: "date added" and "favourite" fields and a bounded multi-game thumbnail query land in D2), never to a living-room-only cache. This is the mitigation for the plan's risk "living room becomes a second app".

---

## 3. Focus model

### 3.1 Why `ListFocus` is not enough

`ListFocus<K>` remembers one key in one list (`crates/top-ui/src/list_focus.rs:74-84`). Home is a column of horizontal shelves, each shelf a list; the game page is a row of actions above a carousel; settings is a category column beside a row list; the search screen is a keyboard grid beside a result list. Moving down from the third tile of "Continue playing" must land on a defined tile of the next shelf, and pressing B on a game page must return to the exact tile that opened it, even if the library changed meanwhile. `ListFocus` cannot express either, and stretching it would change the desktop's behaviour, which its tests pin.

### 3.2 `TvFocus`

The living room keeps a focus stack, one entry per open screen:

```text
TvFocus { stack: Vec<FocusEntry> }
FocusEntry { screen: Screen, shelf: ShelfKey, item: ItemKey, column_hint: u16 }
```

- `Screen` names the screen (Home, Game(GameId), QuickMenu, Settings(page), Controllers, Search).
- `ShelfKey` is a stable data key, never an index: `Continue`, `System(system id)`, `RecentlyAdded`, `Favourites`, `Actions`, `States`, a settings page id, `Keyboard`, `Results`.
- `ItemKey` is a stable data key too: a `GameId`, a save-slot number, a settings key, a key cap, a player seat.
- `column_hint` is the on-screen column the focus had, used only when moving between shelves.

Rules, all deterministic and independent of wall-clock time:

1. **Identity, not position.** Focus is the `(screen, shelf, item)` triple. Re-sorting, virtualisation or art arriving late never moves it.
2. **Vertical moves between shelves** land on the item of the target shelf whose column is nearest `column_hint`, ties to the left. Horizontal moves stay in the shelf and stop at its ends (no wrap), except the on-screen keyboard, which wraps in its row.
3. **Scroll into view.** When the focused item is outside the viewport, the shelf scrolls the minimum distance that brings the item, plus one neighbour where one exists, fully inside the safe area. Vertically the focused shelf is kept at a fixed anchor line below the hero (Home) or the header (other screens), so the screen moves under a still focus line instead of the focus wandering.
4. **Row removal.** When the focused item disappears (filter change, a game removed, a slot deleted) focus moves to the item that now occupies its index in the same shelf, else the previous one, else the first item of the nearest non-empty shelf below, else above. A shelf that empties is removed, and the same rule applies one level up.
5. **Filter change** on Search re-runs rule 4 against the new result list; when the previous item survives the filter it stays focused.
6. **Dialog and screen close** pops the stack and re-validates the entry under it with rule 4, so B always returns to the tile that opened the screen if it still exists.
7. **One focus.** Exactly one target is focused while the living room is in front. The focused target is the egui focus, so AccessKit focus follows it (§9).

---

## 4. 10-foot tokens and scaling

The reference layout is 1920 × 1080 points. Tokens are defined in points at that layout:

| token | value | note |
|---|---|---|
| body text | ≥ 24 pt | captions, hints and row values included; titles 40 pt, the hero title 64 pt |
| focus target | ≥ 64 pt on both axes | buttons 72 pt tall, tiles larger |
| safe area | 5 % of each edge (96 pt left and right, 54 pt top and bottom) | everything readable or operable stays inside; backdrops may bleed |
| focus ring | 4 pt ring in `DARK.focus` with a soft glow, the focused target grown by 3 % of its size on each side, at most 12 pt | the glow and the colour stay with reduced motion; the scale step and any animation go |
| hint bar | 64 pt tall, at the bottom of the safe area | always present, shows the current screen's buttons |

- The desktop's ring is a 2 pt stroke (`crates/top-ui/src/design.rs:80`, drawn by `focus_ring_at` at `:356-363`). At three metres that is invisible, hence the larger ring and the glow.
- **Scale.** The living-room scale is a factor in the bridge's existing pixels-per-point product (`crates/top-ui/src/bridge.rs:376`): `ppp = display scale × zoom × tv scale`, with the TV factor defaulting to `drawable height / 1080`. So 720p draws the reference layout at 2/3, 4K at 2×. A user "UI scale" setting multiplies it (75–150 %), and a user "safe area" setting (0–10 %) replaces the 5 % default for sets that overscan more or not at all.
- **Verification.** The mockup test renders the same scene at 1280 × 720, 1920 × 1080 and 3840 × 2160 and checks that the layout in points is the same and stays inside the safe area. D2 turns the same checks on the real screens.
- **Reduced motion.** C0 introduces the shared motion preference. The living room reads it: with reduced motion, no scale step, no glide between shelves, instant scroll; the ring and the glow stay.

---

## 5. Input map and the pad action path (contract for D1)

### 5.1 Ownership and ordering

1. **Guide first.** The host recognises Guide (SDL's `Guide` button) and, on pads with no Guide, the Select+Start chord, **before** routing buttons to the guest or to the UI. Guide is never delivered to the guest.
2. **The chord.** Select+Start counts as the chord when both are down within 150 ms of each other and held for 400 ms. While a chord is possible the first button is held back from the guest; if the chord does not complete, the held press is delivered with its original order and a guest-visible delay of at most 150 ms. When the chord completes, neither button reaches the guest, and both releases are swallowed.
3. **UI pad ownership.** While the living room is in front (or a quick menu is open) one pad owns UI focus: the pad whose button opened it, else the last pad to press a button. Other pads may move focus too, but the hint glyphs follow the owner. Players 2–4 never lose their guest bindings because of this.
4. **Neutral on transitions.** On every overlay transition (quick menu opens or closes, a screen pushes or pops), on window focus loss, on pad disconnect and on remapping, the host releases every held button and centres every axis for both the guest and the UI, and suppresses each button's next release. Nothing auto-repeats across a transition. This generalises what `set_pad_navigation` does today on its rising edge (`crates/top-platform-sdl/src/events.rs:143-146`).
5. **Device identity.** UI pad events carry the device (SDL joystick id) and its pad type, unlike `UiEvent::PadKey` (`crates/top-ui/src/bridge.rs:37-42`). The existing `PadKey` keyboard adapter stays for its current desktop callers.

### 5.2 Sticks and repeat

- **Left stick navigates** with hysteresis: a direction engages above 0.5 of full deflection and releases below 0.35, on the dominant axis only.
- **Repeat.** A held direction (D-pad or stick) repeats after 400 ms, then every 80 ms, accelerating to every 40 ms after two seconds. The repeat clock is the host's frame clock, so tests drive it with synthetic frames. Repeated events are marked `repeat: true`, unlike today's hard-coded `false` (`crates/top-ui/src/bridge.rs:104`).
- **Right stick scrolls** the focused shelf or list continuously, proportional to deflection past a 0.2 dead zone, without moving focus until released.

### 5.3 Button map

| input | action |
|---|---|
| D-pad, left stick | move focus |
| right stick | scroll |
| A (South) | select |
| B (East) | back |
| X (West) | details |
| Y (North) | search |
| LB / RB | previous / next tab, or previous / next system shelf on Home |
| LT / RT | page up / page down; on Search, jump to the previous / next letter |
| Start (Menu) | the Home menu (Switch to desktop, Settings, Quit TopEmu) |
| Guide, or Select+Start | quick menu in game; from the desktop library, Guide held 1 s enters the living room |

Keyboard arrows, Enter and Esc also work, as plan §6.2 requires.

### 5.4 Glyphs and the cursor

- The hint bar and every on-screen button name use glyphs for the owning pad's type, from SDL's gamepad type: Xbox-style letters (A B X Y), PlayStation-style shapes, or Switch-style letters in Switch positions. Glyphs are drawn by TopEmu from generic shapes and letters; no vendor artwork ships.
- When the type is unknown, for AccessKit names, and in translated strings, buttons are named by position: "South button", "East button", "Left shoulder". A screen reader says "Press South button to select", never a glyph.
- The mouse cursor hides on the first pad or keyboard event while the living room is in front and returns when the mouse moves.

---

## 6. Quick menu and background session (shared with A4)

A4 builds this flow pad-first for both presentations; the living room is its first full user.

1. **Opening.** Guide, Select+Start, or Esc (after Esc's earlier jobs: close a popup, then leave capture mode — the A4 order) opens the quick menu over the running game.
2. **Pause ownership.** Opening the menu asks the session to pause and records whether it was already paused. The menu draws only after the session acknowledges the pause (the acknowledgement is the session's paused state, not a timer). Resuming restores the earlier state: a game the player had paused stays paused.
3. **Items.** Resume, Save state, Load state, Rewind, Reset, Controllers, Display, Settings, Quit game. Save state is queued to the next completed field (plan D2): while paused it completes on resume, and the menu shows "Saving when the game resumes" until then.
4. **Esc and Guide.** With the menu open, Guide or B closes it and resumes. Esc closes it too. Opening a submenu (Controllers, Display, Settings) pushes a `TvFocus` entry; B pops it.
5. **Background session.** "Quit game" asks for confirmation and ends the session. Going home from the menu without quitting hides the video and keeps the session in the shared model with its paused state, unlike today's `background_game` flag, which drops the game from `ShellModel` (`apps/top-app/src/desktop/layout.rs:206-211`). Home then shows a "Return to game" tile first, and launching another game asks before ending this one.

---

## 7. No-mouse guarantee and pad-operable recovery

Every flow reachable in the living room has a pad path, and a test proves it (plan §7: the scripted journey fails if any step needs a pointer or a keyboard key):

- **First run.** Language, then folders, then pads, each as a living-room screen.
- **Missing BIOS.** A screen that names the missing file by its expected hash and lets the player pick a folder with the pad browser.
- **Media choice.** Disc, region or profile choice as a focused list.
- **Launch errors.** A full-screen message with Retry, Choose another file, and Back.
- **Folder browser.** A pad-friendly folder browser (drives and places, then folders, with "Use this folder"). The living room never opens a native OS file picker; the desktop keeps its pickers.

---

## 8. Translation

Every living-room string — screen names, hints, button names, messages, AccessKit labels — goes through `top-i18n`'s `t!` from the first commit (B0). There are no hard-coded strings in the living-room module; B0's gate covers it from the moment it exists. Game titles, system names inside No-Intro-style labels and file paths are not translated (plan §3).

---

## 9. Accessibility

- **Semantics.** Every focus target is an AccessKit node with a role and a translated name. Shelves are lists, tiles are buttons with the game title as their name and system and year as their description.
- **Focus agreement.** A test on every living-room screen asserts that the AccessKit tree's focus is the node of the target `TvFocus` names, and that its bounds are the target's rectangle. The mockup test already asserts this for each frame.
- **Native delivery scope.** The SDL host delivers AccessKit trees natively only on Linux, through AT-SPI (`crates/top-platform-sdl/src/accessibility.rs:23-96`, selected by `crates/top-platform-sdl/src/lib.rs:17-23`). Windows and macOS get `NoAccessibility` today (`crates/top-platform-sdl/src/accessibility.rs:12-21`). The living room's promise of native screen-reader support is therefore Linux only; Windows (UIA) and macOS (NSAccessibility) adapters are separate future cuts, owned by `top-platform-sdl` per ADR-0014, and the trees are tested everywhere regardless.

---

## 10. Entry, exit and sounds

- **Entry.** View → Living room in the desktop menu; Guide held for one second in the desktop library; the `--living-room` command-line flag, for HTPC setups and launcher shortcuts; the setting "Start in living room".
- **Exit.** Switch to desktop and Quit TopEmu in the Home menu (Start). Switching keeps the selection (`GameId`) and the running session.
- **Fullscreen.** Entering the living room goes fullscreen and remembers the desktop's window state, which Switch to desktop restores.
- **Sounds.** Optional navigation sounds (move, select, back, error), off by default, played at the app's volume through the existing audio output. They are original, generated tones; no third-party sound ships.

---

## 11. Legacy epic #152 (E7.4)

#152 ("Shared in-game UI / big picture", recreated from legacy #64) asked for an egui overlay usable with a gamepad only, and ADR-0006 §3.4 assigned it to the shared painter. Track D (D0–D4) implements it: the shared quick menu (A4, D3) is the in-game UI and the living room is the big picture. #152 is closed by the pull request that lands Track D's pad-only journey test, not before.

---

## 12. Mockups

`crates/top-ui/tests/living_room_mockups.rs` paints six frames at 1920 × 1080 with made-up games: Home, game page, quick menu, settings, controllers and search. They are pictures for the owner's review, not the feature: nothing in them is wired to the shell, and their helpers stay in the test file until D2 decides the real API. The test asserts, for each frame, that every run of text is at least 24 pt, every target is at least 64 pt on both axes, everything readable sits inside the 5 % safe area, exactly one target has focus, and the AccessKit focus is that target's node with its bounds. It also checks that Home keeps its layout in points at 720p and 4K. PNGs are written only when `TOP_UI_DUMP` names a directory, never into the repository.

---

## 13. Consequences

- D1 implements §5 in `top-platform-sdl` and `top-app`, tested from raw SDL buttons and axes.
- A4 implements §6 for both presentations; D3 reuses it.
- C0 provides the TV scale factor, the motion preference and the shared artwork and save-thumbnail interfaces before D2.
- D2 adds the living-room root, `TvFocus` and the Home and game page, and the shared-model fields of plan §6.1.
- No savestate, core or determinism change: everything here is host and UI.

## 14. Unknowns and open points

None blocking. The chord and repeat timings in §5 are starting values; D1 may tune them with the owner on real pads and records the final numbers here as an amendment.
