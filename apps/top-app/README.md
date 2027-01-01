# TopEmu desktop app

`cargo run -p top-app -- [ROM]` opens the desktop shell. Choose a cartridge
from the library, use **Game → Open game…**, or drop a cartridge onto the
window. Add library folders with the library's first-run button or
**Settings → Game list**; they are saved as `content_paths` in `config.toml`.
A cartridge whose header does not describe its board can be given one in
that game's settings, under **Cartridge** (stored as `game_boards`).
Normally, the app keeps its settings, save RAM and ten state slots per
cartridge under `Documents/TopEmu`. If only `Documents/Tower of Power` exists,
the app continues to use it. The platform configuration fallback uses
`$XDG_CONFIG_HOME/TopEmu` (or `~/.config/TopEmu`) on Linux, `%APPDATA%\TopEmu`
on Windows and `~/Library/Application Support/TopEmu` on macOS. It also
recognizes the legacy `tower-of-power` directory in those locations. For labelled
breakpoints, put a matching `.sym` text map or linked `.elf` beside the ROM.

On Linux the app looks up a system CJK face through `fc-match`. The desktop
defaults to the measured Mega Drive Mode 5 DAC profile (`measured/1`).
Settings → Video → DAC profile also offers all-black output (`placeholder/1`).

## macOS app bundle

Build and package on the Mac from the repository root. The script creates an
ad hoc signed bundle and requires a new output path.
For owner builds, follow the version bump in the
merge policy.

```sh
cargo build --locked --release -p top-app --bin topemu
tools/macos/bundle.sh "${CARGO_TARGET_DIR:-target}/release/topemu" "$HOME/Applications/TopEmu.app" 0.0.22-dev
```

Quit the app first: the script replaces an existing bundle. The third
argument is the version shown in Finder and the About box. The bundle
identifier is `org.topemu.tower-of-power`.

The bundled plist declares Apple's Games category (`public.app-category.games`)
and enables Game Mode, including the legacy key for older macOS releases.
Launch the bundle from Finder or with `open "$HOME/Applications/TopEmu.app"`.
Enter macOS fullscreen and look for the Game Mode banner or Game icon in the menu
bar. In Activity Monitor, check that the process's Kind is Apple and that App Nap
is off during play. In Instruments' System Trace, check the `top-core` thread's
User Interactive QoS and look at which cores run it.
[Game Mode on macOS](https://support.apple.com/en-ie/105118) ·
[Launch Services categories](https://developer.apple.com/library/archive/documentation/General/Reference/InfoPlistKeyReference/Articles/LaunchServicesKeys.html)

If another app causes a slowdown, take a [Performance
recording](../../docs/tools/performance-recordings.md) while reproducing it.
Compare emulation time with the field budget, drawable/present time with core
idle time, and audio fill with underruns. Repeat at a fixed 60 Hz and at the
display's adaptive refresh setting if both are available.

## Diagnosing slow game loading

Set `TOP_LOAD_TRACE=1` before launching the desktop executable. Each stderr
line has a load ID, step name, `duration_ms` (wall time in that step), and
`elapsed_ms` (time since Open). The trace starts at **Open game**, including
the file dialog, or at the direct library/drop/command-line request. It follows
preparation, firmware/sidecars, save flushing, audio setup, runtime startup,
slots, shader/context setup when needed, surface/drawable resize, texture
upload, and the first successfully presented game frame. UI-only presents
and failed presents do not finish it. If a shader is still building, the first
plain frame is marked `first_game_presented_while_shader_builds`; tracing
continues through shader adoption and the selected presenter's first frame
(or the final SDL fallback if the shader fails). Repeated idle redraw steps
are logged only once per load; loading-UI and game-frame draws are separate.
Event-pump and layout calls are summarized at completion with their total
`duration_ms`, worst `max_ms`, and `calls`, so a later slow pump is retained.

Without the variable nothing is printed, but every launch still times its
steps until the game has started. A launch that takes more than one second,
from the request to the started game, adds a `Launch slow` line and one
`Launch step` line for each step over 100 ms to the launch log
(`launches.log`, while **Save diagnostic logs** is on) and to the session's
log. The total includes the time a question to the player stays open, such as
the MD+ pack prompt. A step can contain others: `prepare_total` contains the
file read. These host timings never enter the deterministic core or saved
state.

With a build containing the trace installed on macOS, quit the running app,
then run this in Terminal (the executable name comes from the app's plist):

```sh
top_app_bundle="$HOME/Applications/TopEmu.app"
TOP_LOAD_TRACE=1 "$top_app_bundle/Contents/MacOS/$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$top_app_bundle/Contents/Info.plist")"
```

The desktop retains its SDL output device across loads, binding a separate
stream for each session so a failed replacement can preserve the old stream.
`audio_device_open` appears for the initial open or a retry after failure;
`audio_stream_setup_on_retained_device` measures each session's stream setup.
The SDL renderer and OpenGL pipelines persist when the presenter/preset stays
the same. Preset changes and device recovery still rebuild them. SDL source
textures are reused until their size/format changes or the surface is retired.

## Input settings

Open **Global settings → a system → Controls**: each port is a player card. **Assign by press** gives the player the controller you press a button on, **Swap** exchanges two players' controllers, **Set up all buttons** asks for each button in turn, and **Test mode** lights the row of each key or button you press. Pick a **Peripheral** in a card to edit the host controls for a device; its **How to use** card lists the keys and buttons it answers to. In **Game settings → Input**, choose a compatible device to override individual global bindings. A port assignment takes effect during play. The homebrew adapter group includes the Saturn keyboard and both direct PS/2 wirings. Enable **Keyboard Input → Capture keyboard** while playing to type, and use **Ctrl+Alt+Esc** to release capture.

## Mouse light guns

In **Settings → Input → Port 2**, choose a gamepad (the default),
**Menacer**, **Justifier (1 gun)** or **Justifier (2 guns)**. A game's Input page can override the global choice during play.

Aim with the mouse over the presented picture. Scaling and borders are included
in the transform; moving outside the active picture is offscreen. Justifier reload uses R
(trigger + offscreen). Reload is registered on the Hotkeys page (R by default;
a free key starting with L for old configs where R belongs to Rewind). Conflicting assignments move the
key between actions. The current shortcut is shown in Input. Menacer uses left click for trigger/A, right click for A, middle click
for B, Enter for Start and C for C. Trigger and A share the Menacer's input bit
([I/O spec](../../crates/top-io/src/gun.rs)). Justifier uses left click for
trigger and Enter or right click for Start. These are the default bindings. Enter (Start) and C (Menacer C) yield to any hotkey
assigned to that key. The
device profile can assign keyboard or gamepad buttons to gun controls. With two Justifiers, the mouse
drives gun 1 and gun 2 stays offscreen until a second pointer is supported.

The XG-1 of the Atari 2600, 7800 and XEGS goes in either controller port. The
left click pulls its trigger, and so does the Trigger row of that port.

The system cursor is hidden over the game image. The crosshair defaults to on
and can be disabled on the Input page; it never enters the emulated picture,
savestate thumbnails or saved screenshots. Settings/dialogs release the gun's
buttons and make its aim offscreen.

The libretro core exposes Menacer and one/two-gun Justifier subclasses on port 2
using `RETRO_DEVICE_LIGHTGUN`. The plain light-gun device selects Menacer. It
samples absolute screen coordinates, offscreen/reload, trigger, Start and
auxiliary buttons after `input_poll`; index 1 supplies the second Justifier.

## Headless

`topemu --headless --script s.json` uses SDL dummy drivers, a null audio
consumer and the software reference presenter. Script paths are relative to
the JSON file. `play` accepts pad bitmask changes with zero-based fields and
ports. `continue` advances the given number of fields. `hit` fails if the
named breakpoint does not fire within its field limit. `screenshot` writes
an 800×600 PPM of the window, including UI. `{"op":"capture","path":"fight.png"}`
writes a native PNG from the latest core picture, without UI, shaders or
aspect correction. For MD it samples the active clock grid at the session’s
native beam dimensions (for example 320×224); SMS/GG use the native picture.
Capture before a video frame is available fails. The app emits one JSON transcript on stdout. `synthetic_dac` is an
explicit option for test scripts.

[The M-F1 script](tests/s.json) exercises the whole sequence and
`tools/frontend-mf1.sh` assembles the cartridge from repository source,
runs the executable and verifies the transcript, thumbnail and screenshot.

## Neo Geo CD

Add a folder with CUE, CHD or cooked ISO images to the library, then choose
**SNK - Neo Geo CD** in the sidebar and press Enter to play. You can also use
**Open**. Keep the files referenced by a CUE alongside its sheet. If the
disc has both boot signatures or no recognized signature, choose the system
in the launch dialog. An audio-only disc also needs a system choice.

In **Settings → Neo Geo CD**, choose the console model, original or Universe
BIOS, and region. Top loader selects the early CDM3 board. Universe BIOS CD
3.3 supports all three choices, and 3.2 requires CDZ. Install the matching
system ROM and `000-lo.lo` in **Settings → BIOS**. The app checks both files
against its firmware catalogue. Model, BIOS and region take effect on the next
launch. Select **Game → Start console without a game → Neo Geo CD** to start the
player without media. Game Settings can override the global profile for a disc.

**First start with Universe BIOS on CDZ.** A fresh card defaults to **TOPLOAD**
in the BIOS, even when the app is set to CDZ. If the player shows zero tracks
with a disc inserted, use player 1 to set the model once per card.

1. Wait for the CD player, then press **Select** (default keyboard **R**).
2. Press **Down** to highlight **SYSTEM**, then **Right** to select **CDZ**.
3. Press Neo Geo **C** (keyboard **D**) to save. Leave the disc inserted while
   the player restarts. Press **Start** (keyboard **Enter**) to launch the game.

Both players have independent Neo Geo CD bindings under **Input**. The
memory card is shared by games on the same board and region. Keep its `.srm`,
`.srm.lock` and `.srm.generation` files together in the Saves folder. Opening
an old state with different card contents makes those contents private to the
session. Reopen the console to return to the shared card.

## Mega LD

Add a folder containing `.mmi` files to the library, then choose
**Sega - Mega LD (LaserActive)** in the sidebar and press Enter to play.
**Game → Open game…** also accepts an MMI file. **Settings → BIOS**
lists the verified Sega PAC images for USA and Japan. The app prefers
US 1.04 or JP 1.02 and also accepts US 1.02 or JP 1.05. The disc's
MediaInfo region hint selects the BIOS region when present.

Choose **Game → Start console without a game → Mega LD (USA)** or
**Mega LD (Japan)** to use the empty player. To change sides in a loaded set,
open **Game → Disc**, choose **Open tray**, select a side under
**Flip side**, then choose **Close tray**. To load another set, open its
MMI file. Launch validates the disc using staging files in `mega-ld`, in the
cache folder of this computer. **View → Performance** shows the field
and compositor timings alongside the cumulative decode misses and
prefetch hits for the session.

## Refreshing the game library

The library opens with the last saved list and scans folders that have yet to
complete their first scan. A missing or unreadable cache is rebuilt at startup.
Use **Refresh** to find new or changed files in all configured folders. Adding
a folder scans that folder, and removing one drops its games unless another
configured folder contains them.

The status bar shows the current file and its position across the folders in
the scan. Games appear as they are identified, and the cache saves progress
during the scan. After an app upgrade, the first Refresh checks unchanged files
against the new build's classifier.

## Mega CD disc boot and tray

Open a CUE, cooked ISO or M3U playlist to start the regional BIOS with a disc
inserted. CHD uses the same importer when available. A raw BIN needs its
same-stem CUE. Numbered `(Disc N)` siblings form an ordered set; M3U entries
use playlist order. Select the regional BIOS in Settings → BIOS first.

Game → Disc → Open tray / Close tray / Disc N controls the prepared set. Selecting
a member or No disc requires an open tray. The set stays fixed for that
session, and a state can restore any selected member of that same ordered set.
MSU-MD keeps a one-member set and has no tray menu.

Headless scripts use zero-based indices; `index` equal to the member count
selects No disc. Events are admitted at the current cut:

```json
{"commands":[
  {"op":"open_disc","disc":"Game.m3u","bios":"bios.bin"},
  {"op":"play","fields":1},
  {"op":"tray","open":true},
  {"op":"insert","index":1},
  {"op":"tray","open":false},
  {"op":"play","fields":1},
  {"op":"quit"}
]}
```

`overlays` lists overlay packs of the `sectors` or `files` form, folders or
zips, in the order they are laid over the selected disc. The game is then the
result, with its own identity. If one pack is refused, nothing starts:

```json
{"op":"open_disc","disc":"Game.cue","bios":"bios.bin","overlays":["first","second.zip"]}
```

`topemu --headless-disc DISC BIOS [FIELDS] [--overlay PACK]...` does the same
without a script. For a disc of any system, `topemu --headless DISC --overlay
PACK [--overlay PACK]... [--fields N]` reads the system from the result and
looks for its BIOS in the BIOS folder. In a script, `open` with `overlays` does
the same and follows the script's `config`.

`topemu pack check PACK --base DISC` prints the identity of the result, which
is what a `sectors` pack on top of it lists in `[[game]]`; a `files` pack lists
the base disc. For a `files` pack it also prints where each file went.

## Companion discs

For MSU-MD, put the loose cartridge and its same-stem CUE in one folder.
The cartridge row shows **CD?** when the library finds a candidate. Select
the regional Mega CD BIOS in **Settings → BIOS**. Launching the cartridge
imports the soundtrack in the background. A failed automatic import starts
the cartridge alone and shows the reason.

Right-click the cartridge row or open **Game → Companion disc** to choose
a different CUE or turn pairing off. The selected CUE stays assigned to the cartridge
until you select **Detect automatically** or **Off**. A failed explicit attachment keeps the
current game running. Cartridge save RAM and settings follow the ROM across
soundtracks. Each soundtrack and BIOS combination has its own state slots.
**Help → About** shows the mounted identities and available profile.

### Mega Drive debugger sidecars

For `game.bin`, the desktop looks for `game.sym`, `game.map`, `game.lst`,
and `game.elf` alongside it, in that order. Archives use the archive filename
as the stem. The `.sym` and `.map` files use the `m68k HEX label` or
`z80 HEX label` format. The `.elf` file is a linked executable.
Each import is independent. A bad sidecar leaves a diagnostic in the debugger
and the game starts with all successful imports.

For a flat ROM assembled with vasm, generate the listing in the same build:

```sh
vasmm68k_mot -m68000 -Fbin -Lfmt=old -L game.lst -o game.bin game.s
```

Use the ROM's final addresses in the assembly. The Source pane and
`file:line` breakpoints use the listing's emitted-byte records, including
those from included assembly files. Keep source files at the recorded paths
relative to the listing or alongside it. Local labels can be entered as
`Parent.loop` or `Parent.loop$`, depending on their spelling in the assembly.

At a shared address the debugger displays the first imported label. Aliases
remain available by name. A duplicate CPU-qualified name in a text map rejects
that entire map. A conflicting ELF or listing address for a map name leaves
the map binding in place and produces a warning. Breakpoint lookup requires
a unique address for the name.

Closing the event viewer or enabling integrity mode detaches capture. The
session keeps its bounded 8 MiB journal arena for reuse when capture resumes.
Closing the game releases it.

### 32X cartridges

Open a `.32x` cartridge or an image with a normalized `SEGA 32X` header.
In **Settings → BIOS**, select the 68000, Master SH-2 and Slave SH-2 images
or point the BIOS folder at them. Launch verifies all three SHA-1 identities.

**View → 32X video view** selects **Composite**, **Mega Drive only**,
**32X only**, or **Side by side**. The checkerboard marks blank and
through pixels on the isolated 32X layer. Select **Side by side + composite** for a third pane. View changes appear on the next rendered field. F6 cycles the four views and can be rebound in Hotkeys.

Scripted `open` uses the same BIOS settings. To supply paths relative to
the script, use the optional `adapter` object. Its optional `sram` path
imports the existing battery image and receives confirmed writes.

```json
{"op":"open","rom":"cart.32x","adapter":{"m68k":"m.bin","master":"master.bin","slave":"slave.bin","sram":"cart.srm"}}
```

Use `{"op":"video_view","view":"md"}` before the next `play` or `frame_step`.
The other values are `composite`, `32x`, `side_by_side` and
`side_by_side_composite`. Ordinary `save`, `load` and `capture` operations
use the active session.

For a reproducible host-load comparison without corpus files or a GUI window:

```sh
TOP_LOAD_TRACE=1 cargo test --release -p top-app --bin topemu synthetic_folder_load_timing -- --ignored --nocapture
```

This diagnostic generates MD/SMS/32X fixtures, tiny synthetic 32X firmware, and
an ordinary mixed directory with an unrelated data CUE, a sparse 80 MiB BIN,
sparse 90/330 MiB ZIP-named dummy files and a nested directory. It compares
clean and mixed folders, reports installation/first-frame/software-present
wall times, and removes its fixtures. Audio is disabled and presentation is
software-only; this does not measure physical CoreAudio or macOS GPU startup.
Automatic companion matching checks only the ROM's direct `.cue` then `.CUE`
paths; differently named packs require manual selection.
