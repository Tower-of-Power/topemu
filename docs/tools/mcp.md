# MCP server (`topemu --mcp`)

`topemu --mcp` lets an agent run and debug a game over the
[Model Context Protocol](https://modelcontextprotocol.io/). It opens no window
and plays no sound. It speaks JSON-RPC 2.0 on the standard streams, one message
per line. Only protocol messages go to standard output.

The server drives the same session and debugger as the desktop app. Emulated
time passes only inside `run.*`, `movie.play`, `input.tap`, `input.console`, and
`compare.step` / `compare.filmstrip` / `compare.find_frame` calls, so every
other tool sees a stopped machine.

The [agent skills](../../skills/README.md) teach a coding agent to use this
server. They link to [Support by system](#support-by-system), so keep that
heading and its table current.

## Running

```sh
topemu --mcp [--config PATH] [--bios-dir DIR]
topemu --mcp-script FILE [--config PATH] [--bios-dir DIR]
```

- `--config` reads a desktop settings file. Without it, built-in systems use their defaults. Hosted core discovery reads the desktop’s `[libretro]` settings.
- `--bios-dir` is the firmware folder. Without it, the server uses the folder
  the desktop app uses. The `bios` argument of `session.load_rom` wins over both.

A client that takes a command, for example:

```json
{
  "mcpServers": {
    "topemu": {
      "command": "topemu",
      "args": ["--mcp", "--bios-dir", "/path/to/firmware"]
    }
  }
}
```

Only connect trusted clients and run trusted scripts. The server opens and
writes local files with the permissions of the user who starts it. Native
ports and MAME references launch local executables with those permissions.

## A first session

1. `session.load_rom` with `path`. The game rests before its first frame.
   Add `system` when the file does not say what it is.
2. `breakpoint.create` or `watchpoint.create`.
3. `run.step_frames`. If a point fires, the run ends early and the result has
   `breakpoint_hit`.
4. `cpu.registers`, `memory.read`, `cpu.disassemble`, `video.screenshot`.

By default `session.load_rom` replaces the active session. Pass `name` (or
`keep_open: true`) to keep multiple games open side by side in the same server
for cross-port comparisons, and address any session by handle or alias via the
`session` argument (or switch the default with `session.select`). Saves are
discarded unless `base_dir` is given.

### Execution profile

A system that has more than one execution profile takes
`execution_profile.<system>` in `options`, for example
`"options":{"execution_profile.sega.32x":"fast"}`. A launch that names no
profile uses the settings file, or `exact` without one.

| Value | Name in the interface | Systems |
| --- | --- | --- |
| `exact` | Accurate | All |
| `play` | Balanced | `sega.dc`, and the boards of `arcade` that have it |
| `fast` | Fastest | `sega.32x`, `sega.32xcd`, `atari.jaguar`, `atari.jaguarcd`, `3do.tdo` |

The names of the interface are not values. The server refuses a value that the
game does not offer, and the key of another system. It also refuses the old keys
`jag_execution_profile`, `tdo_execution` and `32xcd_profile`. The message gives
the key and the values that the game takes. A profile in the call wins over the
one that the settings file has for the game.

A settings file is not refused. A stored value that the game does not offer
opens it in `exact`.

The replies of `session.load_rom`, `session.open` and `session.info` have
`execution_profile`, the profile that runs. Hosted cores, native ports and MAME
have no profiles, so their replies do not have the field.

## Hosted libretro cores

Run only trusted libraries. They execute inside the server with its permissions.
`libretro.cores` lists IDs, paths, names and advertised extensions without
executing code. It scans the [desktop core folders](../specs/libretro-host.md#desktop-and-headless-launch)
on each call. Use `TOP_DATA_DIR` to select an isolated data root for automation.

For a comparison, send these tools and arguments to the same server.

```text
libretro.cores   {}
session.open     {"name":"ours","system":"md","path":"/games/demo.md"}
session.open     {"name":"ref","system":"libretro","core":"genesis_plus_gx","rom":"/games/demo.md"}
compare.step     {"a":"ours","b":"ref","frames":60,"input_a":{"buttons":["start"]},"input_b":{"buttons":["start"]}}
compare.frames   {"a":"ours","b":"ref","diff_path":"diff.png"}
compare.audio    {"a":"ours","b":"ref"}
video.screenshot {"session":"ref","path":"reference.png"}
mem.spaces       {"session":"ref"}
mem.read         {"session":"ref","region":"system_ram","offset":0,"len":16}
session.close    {"session":"ref"}
```

`core` accepts a file path or a library stem with or without `_libretro`.
`rom` is an alias for `path`. Use `options` for launch overrides and
`base_dir` for persistent saves. Each library image can host one session
at a time. Closing it releases the image and leaves other sessions running.

Hosted cores step by frame. Use RetroPad names with `input.set` or
`compare.step`. The screenshot and comparison hashes cover native RGB pixels.
`mem.spaces` lists read-only `system_ram`, `save_ram` and `map_0`, `map_1`, …
for the buffers and descriptors the core exposes. Offsets count from the
start of each readable slice. CPU debugging requires a processor probe.

## Native PC ports

Use `session.open` with `{"system":"native","path":"/ports/demo","name":"pc"}`
to start a trusted [Native Port Bridge v1](native-port-bridge.md) executable.
The default argument is `--topemu-bridge`. Optional `args` replaces that
argument list, `cwd` sets the working directory, `env` supplies string
overrides and `timeout_ms` sets the per-request deadline (default 30000).
The same tool can open emulated games. It keeps existing sessions by
default. `session.close` is an alias for `session.shutdown`.

Read `session.info` for the port's buttons, capabilities, current geometry
and exact frame rate. Step at least once for a picture. Compare with
`compare.step` using `frames` or `duration_ms`, then use `compare.frames` or
`compare.audio`. `compare.pixel` takes `a`, `b`, `x` and `y` in unscaled
picture coordinates and reports RGB and the signed B minus A difference.
`compare.palette` reports dominant colors and counts of shared and exclusive
RGB values, optionally within `crop_a` and `crop_b`.

A port may offer `state` for checkpoints and best-frame restoration,
`inspect` for port-defined data via `native.inspect` with an optional string
or object `query`, and `memory` for named regions. Use `mem.spaces` to list
them and `mem.read` or `mem.write` with `region`, `offset` and `len` or
`bytes`. Without state support set `restore_best: false` when searching a
native session. CPU steps, breakpoints and instruction traces need an
emulated processor.

## MAME references

Use `session.open` on a little-endian POSIX host with a trusted, user-supplied
MAME 0.289 executable and one local ROM directory. The server supplies a fixed
Lua bootstrap and gives each child a private working and writable directory.
The child has the user's file access. Only enable this for trusted clients
and scripts. Embedders opt in with `Server::with_native_ports()`.
The child needs no display and opens no window.

These are illustrative arguments. Replace the driver, device tags, channels
and input fields with those of the selected machine. No stock driver has
completed [ADR-0079 qualification](../adr/0079-mame-workbench-seat.md).

```json
{
  "system": "mame",
  "name": "ref",
  "path": "/opt/mame/mame",
  "rompath": "/games/arcade",
  "driver": "example",
  "speakers": [{"tag": ":mono", "channel": 0}, {"tag": ":mono", "channel": 0}],
  "bindings": [{"port": 0, "button": 2, "tag": ":SYSTEM", "mask": 1, "token": "COIN1"}],
  "timeout_ms": 30000
}
```

| Argument | Meaning |
| --- | --- |
| `system` | Required. Use exactly `"mame"` with `session.open`. |
| `path` | Required absolute path to the executable. The shared alias `rom` also denotes the executable here. |
| `rompath` | Required absolute path to a single directory. Its resolved path must contain neither `;` nor `$`. |
| `driver` | Required short name, 1–255 ASCII letters, digits or underscores. |
| `speakers` | Required array of exactly two objects in left, right order. Each has a speaker `tag` and an integer `channel` from 0 to 255. Repeat a channel for mono. |
| `bindings` | Optional array of up to 32 digital fields (`controller`, `misc` or `keyboard`). Defaults to no input. Each object has integer `port` (0 or 1), integer `button` (0–15), input port `tag`, single-bit unsigned 32-bit integer `mask`, exact MAME `token`, and an optional unique-per-port `key` label for `input.key`. Both (port, button) and (tag, mask) must be unique. |
| `media` | Optional object mapping up to 16 validated MAME media slot names (e.g. `cart`, `flop1`, `cass`, `quik`) to local file paths or softlist item names. Rejects non-media flags, leading `-`, control characters and `..` path traversal. |
| `slots` | Optional object mapping up to 16 controller or peripheral slots to device options. Omit it or use `{}` to keep the driver's defaults. |
| `rotate` | Optional clockwise frame rotation in degrees: `0`, `90`, `180` or `270` (default `0`, raw driver orientation). Mutually exclusive with `upright`. |
| `upright` | Optional boolean (default `false`). When `true`, transforms frames to upright using MAME's `screen:orientation()`. Mutually exclusive with `rotate`. |
| `timeout_ms` | Optional deadline per exchange, 1–600000 milliseconds. Defaults to 30000. |
| `name`, `keep_open` | Optional unique session alias and boolean. Existing sessions stay open by default. |

For example, add `"slots": {"joy1": "joy"}` to a `c64` request to select a
joystick on port 1 (`-joy1 joy`). Use `media` for images and `bindings` for
input fields. Device selections follow media arguments in slot-name order.
MAME determines which devices the driver supports.

To keep global options out of `slots`, the server accepts only the following roots.

- `joy`, `joyport`, `ctrl`, `port`, `slot`, `sl` or `iec` followed by a number
  from 1 to 99 without a leading zero.
- `exp`, `expansion`, `user`, `userport`, `rs232`, `centronics` or `gameio`.

A root may be followed by colon-separated sub-slot names. Each sub-slot
name and device option must contain one or more lowercase ASCII letters,
digits or underscores. The full slot name and the device option are each
limited to 255 bytes. An invalid entry or a name shared with `media` rejects
the entire request before the child starts.

Tags begin with `:`. Tags and tokens use 1–255 printable ASCII characters
without spaces. The nested object shapes accept only the keys shown.
Process overrides (`args`, `cwd`, `env`), `core`, `bios`, `base_dir`, `options`
and `a8` are refused. The driver must have one raster, LCD or SVG screen at a
fixed rate up to 1000 Hz.

With a console or TPB1 session named `ours` open, try these calls in order.

```text
compare.step       {"a":"ours","b":"ref","duration_ms":1000,"input_b":{"buttons":["select"],"hold_frames":1}}
compare.frames     {"a":"ours","b":"ref"}
compare.audio      {"a":"ours","b":"ref"}
compare.pixel      {"a":"ours","b":"ref","x":0,"y":0}
compare.palette    {"a":"ours","b":"ref"}
compare.filmstrip  {"a":"ours","b":"ref","count":3,"every_ms":100}
compare.find_frame {"a":"ours","b":"ref","search":"b","max_frames":30,"restore_best":false}
cpu.registers      {"session":"ref","cpu":":maincpu","register":"PC"}
mem.read           {"session":"ref","cpu":":maincpu","memory":"program","address":"0x1000","length":16}
session.close      {"session":"ref"}
```

- `session.info` gives the build, screen, screen/applied orientation, media
  and device slots (when configured), bindings and guest preroll origin.
  Frame zero is the first parked callback. Run at least one field for a
  picture. Use `run.step_frames`, `run.step_until` or `run.step` /
  `run.step_device` with `"mode":"field"` and optional `count`. The latter
  two accept no processor or frame limit. `run.status` includes the guest
  stamp and local field count. `video.*` uses the raw raster by default (or
  the rotated/upright raster when `rotate` or `upright: true` is configured)
  and `audio.*` captures the 48 kHz stereo samples actually delivered. A field
  can have zero or several sound blocks.
- `input.set`, `input.get`, `input.tap` and comparison inputs use pad bits
  0–15 in order `b y select start up down left right a x l r l2 r2 l3 r3`.
  Unmapped presses are refused. `input.key` presses, releases (`pressed: false`)
  or taps (`hold_frames`, optional `wait_frames`) one bound MAME key by its
  binding `key`, `token` or RetroPad name without changing other held controls.
  `input.console {"action":"coin1"}` pulses one unambiguous mapped token for
  one field and restores held levels. An arcade switch stays down for all of
  `step_frames`. Give a coin about six, because a program that debounces the
  input ignores a one-field press. `session.reset {"kind":"soft"}` applies on
  the next field. Reopen for power-on.
- For `zx81`, open with `"media":{"cass":"/absolute/path/to/program.p"}`.
  The tape starts stopped. After entering `LOAD ""`, send
  `media.tape {"action":"play"}` and advance fields. Actions `status`, `play`,
  `stop` and `rewind` return the immediate result in `status.tape` without
  advancing the guest. Rewind stops and seeks to zero. Omit `tag` for one
  device or specify an exact tag such as `":cassette"` for multiple devices.
  Missing, empty or ambiguous decks and unsupported actions are errors.
  `run.status` includes `tape` for a sole mounted deck opened via cassette
  media. Fields are `tag`, `position` and `length` in seconds, `playing`,
  `stopped` and `motor_state`. Play can be selected with the motor disabled.
  See MAME 0.289 `src/frontend/mame/luaengine.cpp:783-787,1498,1972-1988,2060`
  and `src/devices/imagedev/cassette.cpp:204-228` (single-source, high confidence).
- Inspection is read-only at a parked cut. Give a device tag in `cpu`
  (alias `device`) and an exact integer `register` name. For `mem.read`,
  `memory.read` or `cpu.read_memory`, supply `cpu`, an address space name in
  `memory` and a 32-bit `address`. The range (1–4096 bytes, default 16) must
  lie in an unambiguous named 8-bit RAM share or the ZX81 range below.
  Named shares include pure mirrored RAM whose mirror bits do not overlap
  any non-RAM handler. Reads observe
  backing bytes directly. There is no processor probe, command console,
  expression evaluation or write access.
- On MAME 0.289 `zx81` with 16K RAM, use
  `memory.read {"cpu":":maincpu","memory":"program","address":16384,"length":10}`.
  For a 793-byte D_FILE at `$667D`, set `address` to `26237` and `length` to
  `793`. Only `$4000..$7FFF` is installed. The driver allocates anonymous RAM
  through `$FFFF` and unmaps the tail. The seat checks the unambiguous map,
  the 16K count of `:ram` item `0/m_pointer` and the 48K byte allocation
  `:maincpu` item `0/4000-ffff`. It reads only the latter with
  `emu.item(...):read_block(address - 16384, length)`. Missing or mismatched
  backing, failed reads and short results are refused. No bus or direct
  address-space reads, arbitrary item selection or save operation is involved.
  `state.save` remains unsupported for this driver.
  Sources (single-source, high confidence) are MAME 0.289
  `src/mame/sinclair/zx.cpp:60-64,355-365`, `zx_m.cpp:16-24`,
  `src/devices/machine/ram.cpp:173-181`, `src/emu/emumem_aspace.cpp:704-710`,
  `emumem.cpp:327-331,377-380`, `save.cpp:208` and
  `src/frontend/mame/luaengine.cpp:1154-1170,1196-1227,1612-1631`.
- `state.save` and `state.load` offer experimental, same-instance memory
  slots only. A driver may refuse them. Use `restore_best: false` to search
  without checkpoints. If a driver refuses a checkpoint partway through
  a search, the error reports the current frame. The server leaves the
  driver there because a failed restore can retire the child.
- All observations and comparisons with MAME are non-canonical
  (`canonical: false`). They cannot support Hardcore, Ranked or Verify.
  A crash, timeout or malformed response retires the child at its last
  valid cut. Check `run.status.stopped_at`, close it and open a fresh session.
  The server never retries a failed field.

## Tools

| Group | Tools |
| --- | --- |
| Session | `session.open`, `session.close`, `session.load_rom`, `session.list`, `session.select`, `session.info`, `session.options`, `session.reset`, `session.set_option`, `session.shutdown`, `session.load_module` (does nothing) |
| Time | `run.step_frames`, `run.step_until`, `run.step`, `run.step_device`, `run.status`, `run.stop` (returns the status), `run.start` (refused) |
| Symbols | `symbols.scope`, `symbols.load`, `symbols.export` |
| Processors | `cpu.list`, `cpu.registers`, `cpu.write_registers`, `cpu.read_memory`, `cpu.write_memory`, `cpu.disassemble` |
| Memory | `mem.spaces`, `mem.read`, `mem.write`, `memory.list`, `memory.read`, `memory.write`, `memory.track_writers`, `memory.last_writer` |
| Transfer provenance | `provenance.control`, `provenance.query`, `provenance.chain` |
| Mega Drive family | `mcd.overlays`, `mcd.cdc_provenance`, `md.detect_compression`, `md.dump_z80_driver`, `md.dma_provenance`, `md.mars_provenance`, `md.segments`, `md.transfer_chains`, `md.svp_state`, `memory.svp_read`, `disasm.ssp1601` |
| Neo Geo debugger logs | `debug.events`, `debug.faults`, `debug.profile`, `debug.call_history` |
| Neo Geo AES/MVS and CD | `neogeo.ghidra` |
| Neo Geo AES/MVS | `neogeo.banks`, `neogeo.system`, `neogeo.driver_fingerprint` |
| Hosted libretro | `libretro.cores` |
| Native ports | `native.inspect` |
| Breakpoints | `breakpoint.create`, `breakpoint.list`, `breakpoint.delete` |
| Watchpoints | `watchpoint.create`, `watchpoint.list`, `watchpoint.delete`, and `watch.create`, `watch.list`, `watch.clear`, `watch.delete` |
| Instruction trace | `trace.enable`, `trace.get` (ordered `pc`, `masterClock`/`cycle`, and structured `registers` when enabled), `trace.diff`, `trace.clear`, `trace.disable` |
| Time window | `trace.start`, `trace.stop`, `trace.list` |
| Code and data log | `cdl.start`, `cdl.stop`, `cdl.clear`, `cdl.status`, `cdl.get`, `cdl.export` |
| Disassembly | `disasm.configure`, `disasm.start`, `disasm.stop`, `disasm.analyze`, `disasm.status`, `disasm.export` |
| Input and media | `input.set`, `input.tap`, `input.key`, `input.console`, `input.get`, `media.tray`, `media.insert`, `media.tape` |
| Picture | `video.screenshot` (PNG, with optional `crop`, `scale`, `grid`), `video.analyze`, `video.export_frame` (PPM), `video.lspc` (passive Neo Geo LSPC counters) |
| Neo Geo CD | `ngcd.state` (controller and DMA starts), `ngcd.overlays` (retained RAM generations) |
| Neo Geo video | `lspc.inspect`, `lspc.hit_test`, `lspc.sprites`, `lspc.fix`, `lspc.palette`, `lspc.writes` |
| Neo Geo sound | `ym2610.inspect`, `ym2610.send_command`, `ym2610.hold_68000`, `ym2610.reset_sound`, `ym2610.provenance`, `ym2610.vgm` |
| Audio | `audio.status`, `audio.capture`, `audio.clear`, `audio.analyze`, `audio.export_wav` |
| Side-by-side compare | `compare.step`, `compare.frames`, `compare.audio`, `compare.filmstrip`, `compare.find_frame`, `compare.pixel`, `compare.palette` |
| States | `state.save`, `state.list`, `state.load` |
| Movies | [`movie.inspect`, `movie.open`, `movie.play`, `movie.status`, `movie.stop`, `movie.record`](#movies) |
| Scripts | `script.run`, `script.record_start`, `script.record_stop` |

`tools/list` gives the arguments of each. An argument a tool does not declare is
an error, never ignored.

`audio.export_wav` writes the captured PCM as it is, with the DC offset of the
machine's mix. Pass `"ac_coupled":true` to remove the offset with a 5 Hz
high-pass, as the desktop playback does. Keep the default for comparisons.

### Find the first instruction difference

Use `trace.enable` on each session and run each to the desired stop. Pick
an entry from each `trace.get` response. Pass its exact `seq` and CPU id
along with the session handle or alias. The optional `epoch_a` and `epoch_b`
pin each start to the corresponding `trace.get` epoch, useful if a clear,
load or reconfiguration could have intervened.

```text
trace.get  {"session":"left","cpu":"m68k","from":0,"limit":8}
trace.get  {"session":"right","cpu":"m68k","from":0,"limit":8}
trace.diff {"a":"left","b":"right","cpu_a":"m68k","cpu_b":"m68k","seq_a":12,"seq_b":405,"before":2,"after":3,"registers":["d0","sr"]}
```

`trace.diff` reads two distinct stopped sessions without stepping either one
or changing the active session. Sequence numbers cover all processors in
one ring. Each anchor must belong to the selected CPU. Offset zero pairs
the anchors, then each side advances by one retained instruction of its
selected CPU. Every loop iteration and frame-counter change counts. There
is no automatic alignment or noise filtering.

The default comparison uses PC, captured bank when present, sampled mapping
context when present and all captured instruction bytes (`opcode`).

A producer with event-time mapping evidence can add `context_id` and a resolved
`context` to each `trace.get` row. The same fields appear in comparison windows.
The ID is local to one capture epoch. Each trace and each CPU profile admits
up to 1,024 distinct contexts in first-seen order and keeps their IDs even
after ring eviction. Compare the resolved fields across captures. Equal
descriptors do not prove that two sessions loaded identical media.

The context names the producer, optional debugger CPU source (`cpu_source`),
store, logical space, bytes per address unit
(`unit`), half-open logical window (`logical_start`, `logical_end`), first
physical byte (`physical_start`), occurrence (`segment`, `ordinal`), slot
and bank selector. Window bounds, offsets, occurrence numbers, slot and bank
are decimal strings when present. An admitted mapping supplies a numeric
`bank` when the selector fits in 16 bits. A full table keeps known mappings
usable. An unrepresentable row has `context_lost:true` and `bank:null`.
`trace.get` reports the capture's nonzero `contexts_dropped` as a decimal
string. Profiles retain measured totals and count omitted PC, function
and path costs. A comparison
with lost or one-sided context reports a missing field. Legacy rows omit
context fields. Caller-supplied mapping strings are checked independently.

Optional fields work as follows.

- Set `registers` to an array of up to 32 case-insensitive `trace.get` field
  names, or `["*"]` for all names common to both snapshots. Enable register
  capture before running. Omitting the array ignores registers.
- Supply resolved fetch identities in sparse `mapping_a` and `mapping_b`
  objects keyed by decimal sequence number, for example
  `"mapping_a":{"12":"rom:0x2000"}`. When either side supplies an identity
  at a pair, both are required. These are caller-provided strings of 1–256
  bytes. The tool never resolves old instructions through live memory.
- Set `ticks:true` to compare elapsed edges since each anchor. This requires
  the same system, matching known frame-rate ratios and matching entry clock
  domains that stay consistent with the anchors. Absolute ticks may differ.

`equal_prefix` counts consecutive matching pairs. `first` gives the next
offset and both entries, with `different_fields` and `missing_fields` at
the top level. `before` and `after` each default to 3 pairs and accept 0–16.
`tail` counts excess entries by side. Each side reports its epoch, global
ring bounds, retained and dropped counts, and selected suffix length when
available.

| Status | Meaning |
| --- | --- |
| `mismatch` | At least one compared field differs at `first`. |
| `missing_fields` | Evidence runs out at `first`, for example a requested register is absent or ticks are incompatible. The comparison stops there. |
| `unequal_tail` | All paired instructions match. The exhausted side of `first` is null. |
| `equal_retained` | Both selected suffixes match. `first` is null. This says nothing about history before the anchors, including evicted entries. |
| `inconclusive_gap` | `equal_prefix` is null. Check each side's `gap` for a disabled log, stale epoch, unavailable start, wrong CPU or discontinuity. A lost start never slides forward to the oldest survivor. |

### Neo Geo cartridge inspection

Call `neogeo.banks` or `neogeo.system` with `{}` or a session selector such as
`{"session":"cabinet"}`. Each call reads one stopped AES or MVS session through
its debugger gate. It leaves the clock, link, calendar and protection devices
untouched. Neo Geo CD has no cartridge board and refuses both calls.

For recordings with multiple sessions, use a named alias and open the same
alias before replay. The recorder removes generated handles such as
`session-1` from the `session` argument, so replay would use the active session.

`neogeo.banks` reports the board, `masterClock`, `clock_domain`, `tick_hz` and
the mapping at that cut.

- `active_slot` starts at zero. Check `cartridge_present` before using any bank
  values. An empty slot still has a slot number and counts toward `slot_count`.
- `p_bank` is the plain bank latch. `p_bank_base` is the effective P byte
  offset at the start of the 68000 window ($200000), including SMA or PVC
  bank selection. `z80_banks` holds selectors in port order $08 through $0B.
  The corresponding `z80_windows` start at $F000, $E000, $C000 and $8000.
- `q1_vectors_latch` and `q5_source_latch` are bits 1 and 5 of `latch_bits`.
  Q1 selects cartridge vectors when set and a cartridge is present.
  `z80_fixed_source` gives the effective route for $0000–$7FFF. AES always
  selects `M1`. MVS selects board `SM1` with Q5 clear, except that a slot
  switch forces `M1` until the next Q5 write. An empty M1 route supplies no
  storage. The four banked windows always select M1. These values describe
  the next access at this cut, not the source of a past fetch.
  `fix_source` reports `board` or `cartridge` separately,
  alongside the cartridge's `fix_bank` mode and the selected `palette_bank`.
  `link_status` is null without a link device.
- `protection` contains `chip`, an optional `summary` and typed `fields`.
  For example, SMA exposes numeric `rng`, `bank_index` and `bank_base` plus
  boolean `plain_latch_active`. PVC includes the four `bank_regs` bytes in
  address order and the colour registers. Serial devices expose `command`
  and `counter`. A plain cartridge has an empty fields object.

`neogeo.system` includes the same fields plus shadow, IRQ level and flops,
the `watchdog_due` clock edge, Debug DIP pointer and values, and memory card
status. On MVS it also reports active-low boot and live DIP bytes with switch
states, RTC date, time and serial state, and backup RAM status. The `dips`,
`rtc` and `backup_ram` sections are null on AES.

### Neo Geo Ghidra recipes

`neogeo.ghidra` returns a `topemu.neogeo.ghidra/1` JSON memory map for one
CPU or writes it to `path`. It reads a stopped session without starting
capture. Recipes contain no memory bytes and are limited to 512 blocks
and 256 KiB. Use a separate Ghidra program for each language.

```text
neogeo.ghidra {"cpu":"m68k","path":"main.json"}
neogeo.ghidra {"cpu":"z80","path":"sound.json"}
```

- The active AES/MVS slot gets fixed P and M1 blocks, separate overlays for
  each standard P bank and each of the four M1 windows' selectors, plus
  BIOS, SM1 and RAM where fitted. Protected or linked P maps use only the
  decoder's current slices. Check `neogeo.banks` for the live routing.
- CD adds each retained `ngcd.overlays` installation to the base BIOS and
  RAM layout. Names include store, segment and generation. Upload-only
  data uses physical offsets in the main program. A `request_label` records
  the BIOS request only. Check `history` for loss or a different capture
  cut. It is null without a capture.
- Run [ghidra_neogeo.py](../../tools/re/ghidra_neogeo.py) with the recipe
  in an empty PyGhidra program of the indicated language. It creates
  uninitialized blocks in one transaction. Supply your own bytes using
  each block's physical `offset` and `length` at its logical `base`.
  To import [v2 evidence](disassembly-v2.md) for a single alias, filter
  the export to that store, generation and physical range, then run e.g.
  `-postScript ghidra_neogeo.py sound.json M1_8000_B06 evidence.json`.
  Use the same capture for both files. Only fake hosts have been tested.

### Mega Drive family segment maps

`md.segments` describes the address space of one Mega Drive, Mega CD, 32X or
32X CD processor for a disassembler. It reads a stopped session and changes
nothing. The answer has no memory bytes.

```text
md.segments {"cpu":"m68k","path":"main.json"}
md.segments {"cpu":"sh2-master","format":"idc","path":"master.idc"}
```

Take `cpu` from `cpu.list`. `format` is `json` (the default) for Ghidra or
`idc` for IDA. Use one program or database for each processor. An answer
above 256 KiB needs a `path`, and a file can hold up to 8 MiB.

**Blocks.** Default blocks are the mapping at the cut. Overlays are the views
that software can select, even when one of them is live now:

| View | Name |
| --- | --- |
| Cartridge bank `$02` in the window at `$080000` | `ROM_080000_B02` |
| 32 KiB bank of the Z80 window | `ROM_8000_B1F` |
| 32X cartridge bank at `$900000` | `ROM_900000_B03` |
| PRG RAM bank for the main CPU | `PRG_RAM_020000_B01` |
| Word RAM: 2M, 1M, cell and dot images | `WORD_RAM_200000_2M`, `_1M0`, `_CELL1`, `_DOT0` |
| Sound RAM while the 68000 holds the Z80 bus | `SOUND_RAM_A00000_BUS` |
| 32X frame buffer page | `FRAME_840000_P1`, `FRAME_04000000_P0` |

- `store` and `offset` name the same storage as [v2
  evidence](#physical-evidence-version-2). `access` is the permission of the
  storage in `rwx` form.
- `"linear": false` marks the views whose bytes are not consecutive in the
  store: Word RAM in 1M mode and byte-wide save RAM. A file offset cannot fill
  such a block. Read its bytes through the CPU while the view is live.
- Addresses that hold no storage split a block. On Mega CD the horizontal
  interrupt vector at `$000072` is a register, so the BIOS has two blocks.
- A map has at most 512 blocks. `omitted_views` counts the rest.

**Marks.** `marks` holds names, first bytes of executed instructions, and data
that never ran. Each mark has the index of its block and a CPU address. Names
come from `symbols.load`. Code and data come from `cdl.start` or
`disasm.start`, and `evidence` is null without a capture. Only this
processor's own accesses count.

- A mark goes to the default block that had the byte at that address, or else
  to the matching overlay. Code that ran through a mirror goes to the main
  address of the byte.
- `superseded_bytes` counts RAM bytes that were replaced before the cut. Use
  [`mcd.overlays`](#md-family-executable-ram-history) for those. `unplaced_bytes`,
  `unplaced_names`, `omitted_marks` and `omitted_names` count what has no block
  or passes a limit (65536 marks of each kind, 16384 names of up to 256 bytes).

**Ghidra.** Run [ghidra_md.py](../../tools/re/ghidra_md.py) with the recipe in
an empty PyGhidra program of the `language` it names. It creates uninitialized
blocks with their permissions. Load your bytes, then run it again with
`main.json --marks` to add labels, instructions and bookmarks. To import v2
evidence into one linear block, run `ghidra_md.py main.json BLOCK FILE...` as
for Neo Geo.

**IDA.** Open a database for the processor named in the first line of the
script. Run the script, load your bytes, then run it again. The first run
creates the segments and the second one marks the loaded bytes. An overlay
gets a free linear range, and its selector keeps the CPU address on screen.

The script treats every imported name as text. A name can only appear inside a
quoted string of printable ASCII, and never in a format string. A name that IDA
would not accept, or that repeats, becomes a comment. Each address is checked
against its segment when the script is written and again when it runs. The
script checks all segments first and changes nothing if one collides with a
segment you already have. It keeps your names, comments and items.

Left out: device ports, the SVP, SH-2 on-chip RAM and SDRAM mirrors, the
overwrite image of the frame buffer, the sub CPU's backup RAM, save RAM banks,
and mappers whose banks need more than one register. Those mappers show only
the live mapping. Only fake hosts have been tested for Ghidra, and the script
has not been run in a real IDA.

### Neo Geo sound-driver fingerprints

`neogeo.driver_fingerprint` reads the active AES/MVS slot's normalized
`M1 ROM` at a stopped cut, independently of SM1 routing and Z80 banks.
With `{}` it hashes the first `min(size, $6000)` bytes. Set `offset` and
`length` in bytes to select another range. Omitting `length` takes up to
`$6000` bytes from that offset in each session. Explicit lengths must fit
in full and be between 1 byte and 1 MiB. Empty slots, missing or empty M1
storage, other systems (including CD) and closed debugger gates are errors.

Use `path` to save a local JSON manifest, then compare against that file,
open sessions or both. The tool writes and syncs a temporary file in the
destination directory before atomically replacing an existing manifest.
For example, with three named sessions open,

```text
neogeo.driver_fingerprint {"session":"baseline","path":"baseline.json"}
neogeo.driver_fingerprint {"session":"candidate","offset":0,"length":"$4000","reference_sessions":["alternate"],"manifests":["baseline.json"]}
```

The result gives the range (`offset`, `length`), its full `sha256`,
`algorithm_revision`, `window_bytes`, `distinct_windows`, `active_slot` and
`masterClock`. Each entry in `comparisons` reports its own range and digests
in summary form, plus `shared_windows`, `overlap_score` and `classification`.
Session references use the same range options as the target. File references
use their saved ranges. Up to 16 references are accepted, in session order
then file order. Without references, `comparisons` is empty.

Revision 1 slides a 16-byte window one byte at a time, skips all-zero and
all-`FF` windows and counts each remaining SHA-256 once. Padding still counts
in the whole-range SHA-256. The score is the intersection size divided by the
smaller distinct count, rounded down to four decimal places, or zero when
either set is empty.

- `exact_match` requires at least one retained window, equal lengths, equal
  whole-range SHA-256 and equal window sets. Offsets can differ.
- `similar` requires at least 16 shared windows and a score of at least 0.5
  after the exact comparison fails. A truncated range can score 1.0.
- `unknown` covers everything else, including padding alone and ranges
  shorter than one window.

A manifest stores the six range and fingerprint fields above plus
`window_sha256`, the distinct window digests in ascending order concatenated
as 64 hex digits each. It contains no ROM bytes. Use trusted local files.
The tool checks format and revision but cannot verify their contents against
absent media. Keep signatures local. Matches provide research leads only
and never change emulation.

### Neo Geo CD RAM generations

Enable CDL before running the code of interest. Enable trace or profiling
before running if those views are needed too. Each can also capture overlay
history independently, as can transfer provenance. The read-only
`ngcd.overlays` query never arms capture or reads live RAM.

```text
cdl.start {"session":"cd"}
trace.enable {"session":"cd"}
debug.profile {"session":"cd","action":"enable"}
run.step {"session":"cd","cpu":"m68k","mode":"instruction","count":80}
ngcd.overlays {"session":"cd","store":2,"from":0,"limit":16}
```

Rows are oldest first. Use `next` as the next `from` at the same stopped
cut, with the same optional store filter. The limit is 1–64. Store 2 is
program DRAM, 4 palette, 5 sprite, 6 PCM, 7 fix and 8 Z80 RAM. A row
describes a half-open physical byte range `[start,end)`. A CPU write, a
contiguous destination of one DMA start or a first observed program sample
can establish an image. A sample alone proves neither execution nor a load.
The origin gives the producer, edge, event ordinal, writer kind, initiating
PC when known and first source span when available.

`label` preserves the filename requested at an observed 68000 call to
`BIOSF_LOADFILE` ($C00552) or `BIOSF_LOADFILEX` ($C00564). It describes
the request, without certifying the bytes or their source on disc. Capture
must see the call and the exact system ROM entry. At entry, A0 must point
into program RAM above the low vector area to one ASCII 8.3 name (letters,
digits and underscores), NUL, bank byte, even-aligned four-byte offset
and a zero list terminator. The original spelling survives later edits
to the list. This layout comes from replacement firmware
([U-6490](../unknowns/U-6490-ngcd-bios-load-lists.md)).

Only DMA and committed CPU upload-aperture writes initiated in system
ROM during that call receive the label. A 68000 exception or any 68000
`Accept` event (including an interrupt or reset) clears the active request
for subsequent writes. Earlier qualifying writes keep their captured
filenames in their overlay receipts. Return, leaving ROM or a capture
discontinuity also ends attribution. A nested load replaces the old
request permanently. Unreadable or multi-file lists, direct transfers
and samples without a writer give `null`.

A replacement gets a fresh generation even when its SHA-256 matches.
`active_ranges` shows which pieces survive at the reported cut. Status is
`active`, `partial`, `superseded` or `unknown` after loss of continuity.
History holds up to 96 images and 128 frozen 256-byte page references.
`evicted` counts removed images and `dropped` counts upstream evidence loss.
If `lost_continuity` is true, use the historical bytes only. Restart capture
to track new bindings. A load, debugger edit or capture restart can revoke
old selections. Stopping the last analysis tool leaves a stopped snapshot.

For example, substitute a row's decimal strings for segment and generation
and its address for 1024. Trace and profile contexts expose the same pair
as `context.segment` and `context.ordinal`. Instructions in one DMA range
share its original mapping window, even after a partial overwrite. A function
can span several CPU writes. Its profile keeps the entry context while each
instruction retains its own generation. CDL v2 uses the store and generation
within the frozen snapshot. System ROM is store 3, generation 0.

```text
trace.get {"session":"cd","cpu":"m68k","segment":"1","generation":"4"}
cpu.disassemble {"session":"cd","cpu":"m68k","address":1024,"segment":"1","generation":"4"}
cdl.get {"session":"cd","version":2,"filter":{"store":2,"generation":"4"}}
cdl.export {"session":"cd","version":2,"filter":{"store":2,"generation":"4"}}
disasm.export {"session":"cd","version":2,"filter":{"store":2,"generation":"4"}}
```

Historical disassembly requires an explicit address and an executable store
(`m68k` for program DRAM or `z80` for sound RAM). It stops at the first
incomplete instruction. Bytes outside the selected installation are unknown,
even when a separate write covered the next address. With `neo_annotations`,
the listing uses the retained bytes, built-in names and any supplied bases.
It shows only [symbols bound to that installation](#neo-geo-symbol-windows).
Flat sidecars have no generation identity. Omit both selectors for live
disassembly. Sparse RAM images support observed JSON export.
Version 2 analysis preserves observed RAM regions and transfers, including
superseded generations. Static decoding, explicit entry points and whole-image
formats still require a complete image.

### Neo Geo CD controller

```text
ngcd.state {"session":"cd","limit":8}
ngcd.state {"session":"cd","from":8,"limit":8}
```

`ngcd.state` reads one stopped Neo Geo CD session. AES and MVS refuse it.
The query leaves the decoder index, data, IRQs and emulated time untouched.
All edges and durations use the board's clock ticks.

- `upload_area` is the low three bits of `$FF0105` (0 sprite, 1 PCM, 4 Z80,
  5 fix). `sprite_bank` and `pcm_bank` are the effective selectors at
  `$FF01A1` and `$FF01A3`. In `bus_requests`, true means requested and false
  means released. Writes to `$FF0121/23/27/29` set the sprite, PCM, Z80 and
  fix bits. Writes to `$FF0141/43/47/49` clear them. `$FF0131/33` also
  release sprite and PCM.
- `vector_source` is `system_rom` or `program_ram`. `irq` includes the CD mask,
  board status and pending sources. `drive` reports the applied tray state,
  inserted disc index, track, LBA and audio playback. `no_disc` means a
  closed, empty tray. Queued tray changes take effect only when run.
- `decoder` includes the register selector, interface and control registers,
  latched header, PT and WA ring positions, and decode request (`deci`).
  `decoder.transfer` reports DAC, raw DBC (byte count minus one when armed),
  `armed` and the transfer-end latch. `dma.status` is the raw busy register.
  `dma.held` and `release_edge` come directly from the pending bus release at
  `cut`, even with capture off.

`history.records` pages the host's opt-in Neo bus DMA log, newest first.
The query never starts capture. When disabled, `available` is false and
`gaps` and `dropped_dma` are null. An enabled log can be empty. It reports
its `epoch`, continuity gaps, evicted DMA count and `retained` count. Each
record gives the outcome (`applied`, `unarmed`, `unsupported` or `zero_count`),
source, target, programmed count, iterations, stored words and bus timing.
Null LBAs indicate missing attribution. Null `parked_ticks` means the wait
has not been paired. Use `next` as the next zero-based `from` offset until
null, keeping the same cut and epoch. The default `limit` is 16 (1–64).

### Neo Geo debugger logs

These tools require an admitted AES, MVS or Neo Geo CD debugger. A read
never enables capture or advances time. Only the run in this example
executes guest code.

```text
debug.events       {"action":"enable"}
debug.events       {"stream":"bus","action":"enable"}
debug.faults       {"action":"enable"}
debug.profile      {"action":"enable"}
run.step_frames    {"frames":1}
debug.events       {"category":"lspc","line":24}
debug.events       {"stream":"bus","category":"mailbox","limit":8}
debug.faults       {"kind":"neo-vram-spacing"}
debug.profile      {"cpu":"m68k","table":"functions"}
debug.call_history {"cpu":"z80"}
debug.events       {"stream":"bus","action":"clear"}
debug.events       {"stream":"bus","action":"disable"}
```

The two event streams, fault detectors and profiler are independent.
`action` defaults to `view`. Use `enable` to collect on subsequent runs,
`clear` to start a fresh epoch while enabled, or `disable` to discard the
log. A control acts on the whole selected collector even with filters.
Disabled views have `enabled:false`, null `epoch` and `gaps`, and no pages.
Clearing a disabled log fails. Gaps count breaks in observation. All edges
and durations use board ticks in `clock_domain`.

Each page has `records`, a filtered count `matched`, a zero-based `from`
(default 0) and `next` (null at the end). Pass `next` as `from` with the
same filters, session, cut and epoch. The default `limit` is 16, range
1–64 per ring or CPU. Logs are oldest first. Profile tables use their
own order below.

- `debug.events` defaults to `stream:"events"`. Filter by `field`, physical
  `line` or `category` (`lspc`, `palette`, `irq`, `mailbox`, `ym`, `cd`, `dma`,
  `reset`). Each event includes its sequence, tick, kind, payload, field,
  field-relative row, physical line and dot at the bus effect. `retained`
  and `dropped` cover the entire ring before filtering.
- `stream:"bus"` returns a snapshot, cumulative totals and five independent
  pages. Waits and fault findings identify the CPU by `cpu` and numeric
  `source` when known. IRQs report the `sources` bitmask and decoded
  `source_names`. Use `category` to select `wait`, `irq`, `mailbox`, `watchdog` or
  `dma`. Each has its own sequence and eviction count (`dropped`). Mailbox
  overwrites are separate from evictions. Read `delay_ticks` measures time
  since the observed write, with null for missing context. DMA starts use
  the same fields as `ngcd.state` in chronological order. `source_lba` and
  `source_last_lba` identify the first and last sectors when known.
- `debug.faults` lists all seven `detectors` with their IDs, titles and
  evidence even when disabled. Filter findings by `kind` using a detector
  ID. Each firing detector has one row with first and last ticks, count,
  first measurement, bound, worst measurement and available CPU, PC, line
  and spacing rule. VRAM spacing uses CPU cycles.
- `debug.profile` captures both CPUs. Select `cpu` (`m68k` or `z80`) to
  page one. Each reports total executions and ticks, resets and `loss`,
  including omitted costs, dropped events, unmatched boundaries and stack
  discontinuities. The CPUs overlap in time. `through` is the last observed
  cut or null. Table `pcs` (default) orders by decreasing ticks and
  `functions` by decreasing self ticks. Approximate costs are subsets
  attributed without an observed entry. Table `calls` lists paths in
  first-seen order with absolute parent indices across pages.
- `debug.call_history` is read-only. It reads the selected CPU's existing
  journal (default `m68k`, up to 64 transfers). `anchored:false` means no
  observed run anchors this cut. An anchored empty journal means no retained
  transfers. The journal restarts after unobserved execution or a timeline
  change. `approximate` flags stack changes outside transfers. The probe
  gives no eviction count, so `dropped` is null. A transfer reports its
  destination PC, stack level, raw bank sample and any observed frame.

On AES/MVS, the cartridge board reports mailbox (`command_posted`,
`command_read`, `reply_posted`, `reply_read`, `nmi_gate`), `watchdog` kick,
`reset` (host and watchdog), `irq` / `irq_accepted` (VBlank, raster timer and
cold-boot IRQ3), `lspc_write`, `palette_write` and `ym_write` notifications
(RE-NG-09). Cartridge boards have no program DMA hold, sound-bus request latch
or CD decoder, so those streams remain empty.

AES/MVS trace and profile rows use the mapping sampled when the CPU fetched
the opcode. The same logical PC can have separate costs for different slots,
banks, ROM overlays and RAM stores. A trace stopped before the CPU consumes
all operands can show `<incomplete>` until execution resumes. Event, mailbox,
watchdog, last-writer and call history rows can include `producer_pc` and
`producer_context` for the initiating instruction. Call history adds the
destination `context` when the CPU consumes the target opcode. Missing
evidence leaves the corresponding fields absent.

Profile addresses remain `logical_only` without sampled mapping evidence,
including on Neo Geo CD. When a selected CPU has sampled or lost contexts,
`address_qualification` is `per_row`. All three profile tables use
the same `context_id` and `context` fields as `trace.get`. Each ID belongs
to one CPU and profile epoch, including across pages. Rows without evidence
omit these fields. Each CPU reports nonzero `contexts_dropped` as a decimal
string alongside `loss`.

### Neo Geo video writers

Enable tracking before running an AES, MVS or Neo Geo CD guest. Read each
page at the same stopped cut and keep the filters unchanged.

```text
memory.track_writers {"enabled":true}
run.step_frames {}
lspc.writes {"region":"vram","start":32768,"count":512,"limit":32}
lspc.writes {"region":"palette","bank":1,"start":17,"count":1}
memory.last_writer {"memory":"Palette RAM","address":"0x2022"}
memory.last_writer {"memory":"LSPC VRAM","address":"0x10000"}
```

`lspc.writes` returns the oldest matching writes first. `start` and `count`
select **words**. VRAM runs from 0 through 0x87ff and each palette bank
from 0 through 4095. Omit the range for all words. Omit `region` for both
stores or supply `bank` (0 or 1) to select one palette. `offset` skips matches
(default 0) and `limit` selects 1–256 rows (default 128). Use `next_offset`
until it is null. `matched` counts all retained matches.

Each row names the writer (`m68k` or `cd_dma`), `bus_time` in the page's
`clock_domain`, word `index`, palette `bank` if applicable, lane-aligned
`value` and `lanes` (2 high, 1 low, 3 both). VRAM uses the address before
the modulo advance. CD DMA rows share the start edge and give the zero-based
word `dma_beat`. Both tools include `producer_pc` and `producer_context`
when observed. For DMA these describe the instruction that started the copy.
Attaching mid-instruction can leave the PC or its fetch mapping unknown.

`memory.last_writer` takes a **byte offset** and reports the byte written.
Use the row's `byte_offset` for the first affected byte. The high byte is
at twice the word index plus 8192 for palette bank 1. Add one for the low
byte. The two bytes can have different writers on AES and MVS.

The video log keeps the newest 8,192 word writes before the exclusive
`cut`. `dropped` counts evictions and any earlier laps overwritten within
one atomic CD DMA transfer. A missing writer means no retained write covers
that byte. Disabling tracking, loading a state or rewinding clears history.

### Neo Geo video snapshots and history

On AES, MVS and Neo Geo CD these calls read the stopped LSPC or its retained
history. They do not advance the machine, switch banks or read MMIO. Pass the
same `session` and avoid stepping between pages to inspect one cut. Other
systems refuse these tools.

```text
lspc.inspect {"line":0}
lspc.hit_test {"x":12,"y":0,"mode":"snapshot"}
lspc.sprites {"start":2,"count":1}
lspc.fix {"column":5,"row":3,"width":2,"height":1}
lspc.palette {"bank":1,"start":16,"count":16}
```

- `lspc.inspect` returns the `video.lspc` fields under `counters`, sync and
  layer flags, palette bank, shadow, FIX source and banking, sprite store
  (`c` or `cd`) and tile counts. `line_counts` counts all eligible strips on
  each output line. For `line` (default 0, NTSC 0–223, PAL 0–255), `logical_y`
  includes the NTSC offset of 16. `kept` lists the first 96 eligible strip
  indices and `dropped` lists the rest, before pixel clipping or transparency.
- `lspc.sprites` returns `strips` from `start` (1–381, default 1), with
  `count` from 1 to 8 (default 1). Each includes raw `scb2`, `scb3`, `scb4`,
  resolved 9-bit X/Y, height in tiles, width in pixels and shrink codes.
  A sticky strip's `chain_from` names its head even outside the page. It is
  null for heads and leading sticky strips. All 32 `rows` have raw `scb1`
  pairs [tile, attributes], palette, flips, animation flags, the 20-bit
  `programmed` tile and `fetched` tile after substitution, before any store
  masking. `animation` and `substitution_disabled` apply to the whole page.
- `lspc.fix` reads the 40 × 32 map from `column` and `row` (aliases `x` and
  `y`, default 0). The default `width` and `height` are 8 and 4. Each entry
  in row-major `cells` gives its coordinates, raw word, tile, palette and
  resolved bank. `fix_source` is cartridge `s`, board `sfix` or `cd` RAM.
  `fix_banking` is `none`, `per_line` or `per_tile`.
- `lspc.palette` reads `bank` 0 or 1 (default active), from colour index
  `start` (0–4095, default 0) for `count` words (1–256, default 16).
  Each of the `entries` gives the index, palette, pen, raw word, dark bit,
  `rgb5` channels and 8-bit `rgb` triplet. The viewer applies the dark
  factor of 3/4 and the page's `shadow` factor of 1/2 independently.

Omitted sizes shrink to fit the remaining space. Explicit sizes must be
positive and fit within the requested map or bank and the page limits.

#### Resolving a native pixel

`lspc.hit_test` requires `x` (0–319) and `y` (0–223 NTSC, 0–255 PAL).
The default `mode` is `snapshot`. The result identifies the cut with
`masterClock` and `clock_domain`. It reconstructs the composition from current
storage and latches. An already prepared line or the last screenshot may
differ after a mid-frame write. With `video_enabled` false the reconstruction
still describes the layers, even though the chip is holding the old picture.

`candidates` lists the backdrop, admitted sprites covering X in increasing
strip order, then FIX. Disabled layers are omitted. The 96-strip limit
applies before horizontal clipping and transparency. `winner_index` selects
the last opaque candidate (zero-based) and `winner` names its layer.
Each candidate includes `transparent` and a `color` with palette bank,
within-bank index, palette number, pen, raw word and dark bit. A transparent
pen's word is for inspection only. The backdrop uses index 4095.

- A sprite gives its own SCB2–4 in `controls` and the head's in `chain_from`
  for sticky strips. The resolved origin, width, height and shrink codes
  reflect inheritance. `l0` gives the table, lookup row, byte offset, value
  and mirror state. `slot` selects the `scb1` pair. `programmed` and `fetched`
  are the 20-bit tile numbers before and after auto-animation. Pixel `row`
  and `column` include flips.
- FIX gives the map `cell`, its resolved bank, the `markers` consulted in
  order and the pixel within the tile. All VRAM addresses are word indices.
- `physical` uses byte offsets from the start of the selected normalized
  `store` after board masking. For `c` or CD `sprite_ram`, it reports the
  128-byte tile base, four plane offsets in pen-bit order and the bit
  within each byte. For `s`, `sfix` or CD `fix_ram`, it gives the 32-byte
  tile base, byte and nibble (0 low, 1 high). An absent store or a hole
  beyond the last populated C tile yields null and a transparent pen.

#### Tracing the last displayed pixel

Enable writer tracking before the line is prepared. On CD, enable transfer
provenance before the uploads as well. Omit the second call on AES and MVS.

```text
memory.track_writers {"enabled":true}
provenance.control {"action":"enable"}
run.step_frames {"frames":1}
lspc.hit_test {"x":12,"y":0,"mode":"historical"}
```

`history` is an alias for `historical`. The result describes the last
publication at that coordinate, including a picture held while video was
disabled. `masterClock` is the query cut. `publication` is the edge that
sampled FIX, shadow and palette RAM. `preparation` and `prepared_y` identify
the sprite buffer consumed there when known. A gate can hold the buffer
longer than two lines. A write on either sampling edge takes effect after
that sample. The call never starts capture or substitutes current memory.

- `winner` and `pixel` describe the published layer, colour and physical
  graphics addresses. `cartridge_slot` identifies the selected cartridge
  for C and S reads. The full candidate list belongs to snapshot mode.
- `vram` lists the winning sprite's SCB1 pair, shrink and control words
  back through its sticky chain and the head's X word, or the FIX map word
  and consulted bank markers. `palette` uses the displayed bank and index.
  Each word lists the contributing `lspc.writes` rows, newest first.
  `contributing_lanes` and `missing_lanes` use bit 1 for high and bit 0
  for low. `producer_pc` and `producer_context` identify the initiating
  instruction when captured. Palette DMA also gives `dma_beat`.
- On CD, `cd.graphics` follows the four sampled sprite planes in pen-bit
  order or the single packed FIX byte. `cd.palette` follows both colour
  bytes. Each carries its physical store, offset, installation `generation`
  and retained `transfer` with segment, sequence and source when available.
  `opcode` identifies the consumed instruction's mapping, including its
  Program RAM generation. A later reload never supplies an earlier sample.
- `status` distinguishes `capture_off`, `no_retained_publication`,
  `missing_preparation` and `published`. A published colour can have
  incomplete writer history. Check `covered_from`, `dropped` and each
  word's status. An uncovered lane may predate capture, be unwritten or
  have fallen out of the ring. CD reports `overlay_capture` and
  `provenance_capture` separately, plus eviction, drop and continuity
  counters. Null generations, transfers and opcodes mean missing proof.
  Generation IDs can survive eviction of the corresponding image bytes.

Starting or clearing CD code/data logging preserves retained transfer,
video and sound records. While analysis or sound capture remains active,
clearing or reconfiguring transfer provenance starts a new transfer segment
and keeps retained overlay bytes and bindings. Use each image's own
`segment` and `generation` for lookups, even when the current segment has
advanced. Stopping the last analysis tool freezes its selection while
other recorders continue. Disabling writer tracking, loading or rewinding
clears the display receipts.

### Neo Geo sound player

On AES, MVS and Neo Geo CD, `ym2610.inspect` reads one stopped snapshot.
It preserves the mailbox, NMI gate, CPUs and hold. It reports the board,
`tick`, clock rates, `selected_bank` and `selected_reg`, busy and IRQ state,
both timers, LFO, four FM channels with operators, SSG and six ADPCM-A
voices. Cartridges also expose the ADPCM-B voice. CD has no ADPCM-B
engine and returns `"has_adpcm_b": false` and `"adpcm_b": null`.

`player` shows the live `command`, `reply`, `nmi_enabled`, `z80_released`,
`sound_bus_held` and `hold_68000`. Its `recent_commands` lists up to 32
accepted debugger injections, oldest first, with `source` set to `host`,
the injection `tick`, `command` and `reply_before`. Guest 68000 writes
change the live mailbox without adding history entries. A matching byte
alone cannot identify the writer.

Once the guest has started its Z80 driver, park the 68000 and give the
driver time to respond by stepping explicitly.

```text
ym2610.hold_68000 {"held":true}
ym2610.send_command {"command":"0x2a"}
ym2610.inspect {}
run.step_frames {"frames":1}
ym2610.inspect {}
ym2610.hold_68000 {"held":false}
```

The controls return `{"ok":true}` on acceptance. None advances time.
`send_command` takes one byte (0–255) and does not wait for a reply.
`hold_68000` parks or releases the main CPU on subsequent execution.
`ym2610.reset_sound {}` resets the Z80 and YM2610, clears both mailbox
bytes and the NMI gate, and leaves the Z80 released. It preserves the
68000, its hold and the injection log. Other systems and sessions under
an integrity claim refuse the tools.

### YM2610 command provenance

On AES, MVS and Neo Geo CD, start capture before the 68000 posts a
command. All actions require debugger access and leave time unchanged.

```text
ym2610.provenance {"action":"start"}
run.step_frames {"frames":1}
ym2610.provenance {"action":"status"}
ym2610.provenance {"action":"events","command":90,"limit":32}
ym2610.provenance {"action":"stop"}
ym2610.provenance {"action":"writes","bank":1,"reg":1}
ym2610.provenance {"action":"adpcm","command":90,"limit":8}
ym2610.provenance {"action":"clear"}
```

`start` replaces the log, `stop` freezes it and `clear` discards it.
A state load or integrity claim discards it too. Capture is independent
of VGM export. Each event has a capture-local `sequence` and an absolute
board `tick` in `tick_hz`. The `epoch` is the sequence of a 68000
`command_post` at `$320000`. Filter by that number to distinguish repeated
posts of the same `command` byte.

* `nmi_enabled` describes the gate at the post. `nmi_raised` and
  `nmi_accepted` match by hardware edge ID within a sound reset interval.
  The acceptance row gives both the input `sample_tick` and commit `tick`.
  Opening the gate can raise a pending cartridge command. An overwrite
  can leave the original edge in flight while port `$00` reads a newer byte.
* A matching `command_read` makes the pending epoch active. `ym_select`
  and `ym_write` identify address and data strobes at `$04/$05` (bank 0)
  and `$06/$07` (bank 1). The active epoch gives temporal context only.
  The driver may also be doing periodic work. A reply via `$0C` keeps
  its own epoch when the 68000 polls `$320000`. `reply_sequence` identifies
  the observed reply post.
* `producer_pc` is logical. `physical_pc` is the byte offset in
  `producer_context.store` sampled at opcode fetch. The context includes
  cartridge slot and bank or CD overlay `segment` and `ordinal`.
  Missing fetch evidence, including exhaustion of the CD evidence prefix,
  leaves the context absent and increments `unqualified`.

`adpcm` returns one row per triggering `ym_write`, preserving its sequence,
epoch and producer. Each row names the `engine` and groups all affected
`voices` on one page. A (bank 1) has channels 0–5 and actions `key_on` and
`dump`. Cartridge B (bank 0) has channel 0 and actions `key_on`, `stop`,
`reset` and `delta_n` (either byte). Voices include pan [left, right], level,
A master level, B repeat and Delta-N, and exact `nibble_hz` as numerator
over denominator. Unknown or inapplicable values are null.

At key-on, `requested` gives programmed `start_addr` and inclusive `end_addr`
plus ordered inclusive byte `spans` on that bus. A wraps within its start
bank on cartridge and is bounded by 1 MiB on CD. An immediate A end or
out-of-RAM start yields no spans. B wraps at 24 bits. CD `pcm_start`
identifies the first byte's overlay at the strobe when known (join store 6,
segment and generation to `ngcd.overlays`). A request is not playback. Later
writes can cut it short or change it.

`observed` on a key-on reports the bytes the chip read for that voice, up to
its next key-on, dump, stop or reset. `bytes` counts every fetch, so a loop
counts again. `spans` holds at most four distinct inclusive runs in the order
of first fetch, and `omitted` counts fetches outside them. On CD, `pcm`
identifies the overlay behind a run, or null when the capture did not see it
installed. `unbacked` counts fetches past the end of the sample region, which
return zero. Other actions have a null `observed`. The status adds
`sample_reads`, `unattributed_reads` (no retained key-on, as after a mid-run
start) and `lost_reads` (over the bound of a run).

`events`, `writes` and `adpcm` accept `command`, `epoch`, `after` (exclusive sequence),
`offset` (default 0) and `limit` (1–512, default 128). `writes` selects
resolved data writes. A `bank` or `reg` filter also restricts results to
these writes. Use `next_offset` on a frozen log or pass `last_sequence`
as `after` while recording. Check `oldest` for a skipped prefix.

The newest 8,192 rows survive. `evicted` counts displaced rows and
`post_evicted` flags a reference to a displaced post. The pass journal
holds 16,384 sound facts. Excess facts increment `lost` and break the
chain. Either loss sets `truncated`. `pending` shows an unconsumed post,
`overwritten` counts replacements and `active` identifies the latest
observed consumption. `gaps` counts mid-run starts (`pre_capture`), resets,
host injections and journal gaps. Unpaired reads and writes have a null
epoch and increment `unmatched_reads` or `unmatched_writes`. `unmatched_nmis`
counts acceptances without an observed source. `disabled_posts` counts
posts with the gate closed. The Z80 can still poll the latch.

### YM2610 register capture

On AES, MVS and Neo Geo CD, `ym2610.vgm` shares the debugger's capture
log. Start a fresh log, run the guest explicitly, then inspect the result.

```text
ym2610.vgm {"action":"start"}
run.step_frames {"frames":3}
ym2610.vgm {"action":"status"}
ym2610.vgm {"action":"stop"}
ym2610.vgm {"action":"writes","offset":0,"limit":128}
ym2610.vgm {"action":"export","path":"/tmp/sound.vgm"}
ym2610.vgm {"action":"clear"}
```

Every action except `export` returns the current `board` and absolute `tick`, `tick_hz`,
`chip_hz`, `has_adpcm_b`, `available`, `recording`, `duration_ticks`,
`write_count`, `capacity` and `dropped`. The first 1,048,576 resolved
writes are kept. Later writes increment `dropped`. None of the actions
advances time or returns PCM data.

`start` replaces any prior log and remembers the already selected register.
`stop` freezes the duration and retains the log. `clear` stops and discards
it. Loading a state also discards it. With no log, `available` is false
and `writes` returns an empty list. Integrity claims block all actions.

Only `writes` accepts a zero-based `offset` (default 0) and `limit` (1–1024,
default 128). It adds `offset`, `writes` and `next_offset` to the response.
Pass `next_offset` as the next offset until it is null. Each row has a
`tick` relative to capture start, `bank` (0 or 1), `reg` and `value`.
Only data writes matching the selected bank appear. Read during capture
or after stopping for a fixed set of pages.

`export` writes the retained log and the board's ADPCM sample data to a
local VGM 1.71 file. `path` is required and must end in `.vgm`, or `.vgz` for
gzip. Its folder must exist. An existing file is replaced only after the new
one is complete. The log stays as it was, and a running capture keeps
recording. The response has `path`, `bytes`, `samples` (at `sample_rate`,
44,100 Hz), `write_count`, `capacity`, `dropped`, `duration_ticks`, `tick_hz`,
`chip_hz`, `board`, `tick`, `recording` and the sizes of both sample blocks
(`adpcm_a_bytes`, `adpcm_b_bytes`). `truncated` is true
when the log filled and later writes are missing from the file. The file
holds only writes made during the capture, so start before the sound driver
sets up its voices. The host supplies the encoder: `topemu --mcp` has one, and
a host without one refuses `export` as unavailable.

### Controllers, keyboards and console switches

`input.set` replaces everything held on a port. Use `{"buttons":[]}` to
release it. `input.tap` uses the same names. `input.key` changes one keypad
or keyboard contact and preserves the rest. Pass `{"key":"1"}` to hold 1
and `{"key":"1","pressed":false}` to release it. Port numbers start at 0.

| System | Controls in addition to up, down, left and right | `input.console` |
| --- | --- | --- |
| Arcade driving cabinet | `left` and `right` turn the wheel, `r` and `l` press the accelerator and the brake fully, `b` for lights, `a` for the wiper, `start`. No up and down. | `coin1`–`coin4`, `start1`, `service`, `test` |
| Arcade Mahjong panel | `start`, `key-a` to `key-n` for the tiles, `chi`, `pon`, `kan`, `reach`, `ron`. No directions. `input.key` takes the letter of a tile alone. | `coin1`, `start1`, `service`, `test` |
| `a26` | `b` for fire. With paddles, `b` and `a` are their buttons, and `knobs` places them (see below). With a keypad, digits, `*`, `#`. With a driving controller, `b` for fire, and `left` and `right` turn it. | `reset`, `select`, and for the switches that stay in place `left_difficulty_a`, `left_difficulty_b`, `right_difficulty_a`, `right_difficulty_b` |
| `a52` | `fire` (lower), `upper-fire`, digits, `*`, `#`, `start`, `pause`, `reset` | `start`, `pause`, `reset` on the first CX52 |
| `a78` | `b` and `a` for the two fire buttons. With a light gun, `b` is the trigger. | `pause`, `reset`, `select`, and the four difficulty switches of `a26` |
| `a8` | `fire`, `start`, `select`, `option`, `reset` | `start`, `select`, `option`, `reset` |
| `coleco` | `fire` (left), `right-fire`, digits, `*`, `#` | None |
| Dreamcast (auto-detected disc) | `start`, RetroPad `b`, `a`, `y`, `x` for Dreamcast A, B, X, Y respectively. `l` and `r` pull the triggers fully. The stick stays centred. | None |
| `intv` | One of the 16 compass points (`n`, `nne`, `ne`, …), `top`, `bottom-left`, `bottom-right`, digits, `clear`, `enter` | None |
| `odyssey2` | `fire` and keyboard digits on port 0. Use `input.key` for letters and other key labels. | None |
| PlayStation (auto-detected disc) | `start`, `select`, RetroPad `b`, `a`, `y`, `x` for Cross, Circle, Square, Triangle respectively, `l`, `r`, `l2`, `r2` | None |

A 2600 jack with paddles takes `knobs`, as in
`{"buttons":["b"],"knobs":[20000,32768]}`: the places of its two paddles,
0 through 65535. They stay there until the next `knobs`, and start in the
middle. To hold `left` or `right` keeps the first paddle at that end, and
`up` or `down` the second. Some games give player one the second paddle.

A 2600 driving controller turns one step at once when `left` or `right` goes
down, and then one step every four fields while it is held, as with a key on
the desktop. It has no end, so it takes no place in `axes`. Four steps are one
period of its two pins.
A 2600 keypad takes only its twelve keys, by name. They are not in `mask`.

A wheel has a travel time. It starts to turn after the first field and needs
eight more fields from the centre to a stop, and the same time back, as with a
key on the desktop. A game can ignore a wheel that jumps.

`axes` puts an analog control at an exact place, in the range that its device
declares: `{"axes":{"steering":64,"accelerator":255}}`. It can go with
`buttons` or alone. The places stay during `input.tap`, a reset and a slot of
`state.save`, and the next `input.set` releases them. A button that moves the
same axis wins while it is held. A control with a travel time, as the wheel,
goes to its place at that speed. The handlebar of Paperboy has `x` and `y`, 16
through 240 with 128 at rest, and up and down move its `y`. An error names the
axes of the port and their ranges.

An Atari 2600 jack with the XG-1 light gun takes `axes` too:
`{"buttons":["b"],"axes":{"x":80,"y":96}}` aims at that pixel of the picture,
counted from the top left corner of a screenshot without scaling, and pulls
the trigger. `x` is 0 through 159, `y` is 0 through the height of the picture
less 1, and both are needed. An `input.set` without `axes` points the gun away from the
screen. Put the gun in a jack with the option `a2600_port_1` or `a2600_port_2`
set to `lightgun`; a game that the catalogue lists with the gun has it already.

The light gun of an Atari 7800 works the same way, with the options
`a7800_port_1` and `a7800_port_2`. While the gun is in a jack, a screenshot has
the 160 columns of the gun and no borders, so `x` is 0 through 159 here too.

In a `libretro` session `axes` with `x` and `y` aims the light gun of any port at
a pixel of the core's picture, and `b` is its trigger from then on: a later call
without `axes` points it away from the screen. The other buttons stay on the pad.

A Saturn, Nintendo 64 or CD-i port takes the RetroPad names of the buttons
that its device declares. The Nintendo 64 stick stays centred, and a CD-i
pointer does not move.

Atari console presses last for `step_frames` (1 through 600, default 1).
The release is submitted at the stopping cut, even on a breakpoint.
The 2600 samples queued switch changes on the next tick. To observe
SWCHB during a press, read $0282 in the guest or watch that address.
Unsupported actions return an error. On the Intellivision, holding
`["up","right"]` also presses the disc to the northeast.

An Atari 2600 Supercharger tape starts stopped, as on the console. Without
the `a2600_fast_load` option the BIOS loader waits, near `$FA9F`, until
`media.tape` with `{"action":"play"}` starts the deck. The other actions are
`stop`, `rewind` and `cue` with `load`, the position of a load on the tape
from 0. `rewind` and `cue` leave the deck stopped. A key takes effect when the
game next runs. `run.status` and the other status results show the deck under
`tape`: `playing`, `position` and `length` in samples at `sample_rate`,
`loads`, `selected`, `loader_entries` (it goes up when the guest enters the
loader at `$F800`) and `requested_id`, the ID of the load it wants. Games
without a deck have no `tape` field and refuse `media.tape`.

For a PAL Videopac G7000, pass `"system":"odyssey2"` and
`"options":{"odyssey2.model":"g7000"}` to `session.load_rom`. The default
model is `odyssey2` (NTSC). `pal` and `ntsc` are aliases for those two
models. `session.options` reports the loaded model. At SELECT GAME,
`input.tap` with `{"buttons":["1"],"hold_frames":4}` chooses game 1.

For `"system":"a8"`, supply a loose cartridge or ZIP in `path`. The archive
reader selects the first cartridge-sized member with a recognized extension,
such as `.car`, `.rom` or `.bin`. Use `a8.cart_type` for ambiguous raw images.
The [XEGS session](../adr/0039-atari-8-bit-family.md) has no SIO disk drive
or ATR mount. Disk images cannot be attached.

A Dreamcast runs SH-4 blocks as host code when the launch asks for it with
`"options":{"execution_profile.sega.dc":"play","dc.host_code":"on"}`. It is off
by default and has no row in the settings. `run.status` then has `host_code`:
`state` is `active`, `refused` (the host could not make it) or `failed` (it was
lost in the middle of the session), the last two with a `reason`. In both cases
the interpreter runs every block. The counts start with the block engine:
`native_instructions` are the part of `block_instructions` that ran as host
code, and `exact_instructions` and `idle_instructions` are in neither. Without
the option, or in Accurate, there is no `host_code`.

For machines sharing the legacy Md time tag, `run.status.clock_domain`
identifies the board clock as `Atari2600`, `Atari5200`, `Atari8Bit`,
`Coleco` or `Intv`. The tick count in `masterClock` uses the board's own grid.

### Addresses and memories

An address is a JSON number, `0x` or `$` hexadecimal text, or a symbol where the
game has them. Decimal digits sent as text are refused as ambiguous.

The read and write tools accept `offset` as an alias for `address`. Reads
also accept `len` for `length`. On emulated systems, without `memory`, an
address is on the processor's bus. With `memory`, it counts
from the start of that memory. `memory.list` gives the names. The Game Boy
Advance list also has `BIOS`, `Palette RAM`, `VRAM`, `OAM`, `Cartridge ROM` and
`Cartridge save`, which are windows onto the ARM7TDMI bus.

On Neo Geo AES and MVS, `memory.list` includes six read-only views. `M1 ROM`
shows the full cartridge Z80 program before bank selection. `Board SM1 ROM`
shows the board program independently of the selected sound source.
`ADPCM-A ROM (V_A)` and `ADPCM-B ROM (V_B)` show the sample buses. When the
cartridge shares the buses, both names read the same V_A bytes and report the
same size. `Cart RAM` and `PVC RAM` expose the cartridge's battery and protection
RAM. Cartridge views follow the active MVS slot. Absent stores have size zero.
Use byte offsets from zero through `size - 1` for nonempty views.

### Mega Drive SVP

On Mega Drive and Mega CD with an SVP cartridge, `cpu.list` includes
`ssp1601`. Its PC is a 16-bit **word** address. For example,
`breakpoint.create {"cpu":"ssp1601","address":"$0400"}` stops before
the first fetch clock at $0400. Continue skips that occurrence once.
`run.step {"cpu":"ssp1601"}` completes one instruction, including any
extension word and bus waits, while the other processors keep running.
If the DSP accepts an interrupt first, the step stops on entry to the
handler. The returned PC names the next instruction. Only instruction stepping
and unconditional single-PC execution breakpoints are supported for the
DSP. Use the calls below for physical memory and the full latch state.

These read-only calls return the accepted `cut` and require an attached SVP
and debugger access. They never step the DSP or acknowledge a port.

- `md.svp_state {}` returns raw registers, stack, pipeline phase, mailbox,
  PMC and per-direction descriptors (PM0–4 then EXT5). PC and cursors count
  words. `pc` is the raw fetch cursor. `instruction_pc` is the start of the
  current instruction, or null if the pipeline no longer identifies it.
  `store_bytes` gives
  physical sizes with `null` for absent IROM.
- `memory.svp_read {"store":"cart","offset":"$800","length":4}` reads
  big-endian bytes from `iram`, `irom`, `cart` (external ROM window), `data`
  (RAM0 then RAM1), either 512-byte bank (`ram0`, `ram1`) or shared `dram`.
  Byte offset defaults to 0 and length
  to 16 (1–65536). The whole range must exist.
- `disasm.ssp1601 {"address":"$0400","count":16}` lists from a 16-bit
  **word** address (default PC), wrapping at $FFFF. Count defaults to 16
  (1–4096). IRAM ends at $03FF, cart starts at byte $800, and IROM starts
  at $FC00. Missing bytes stop the listing with `truncated` or refuse it
  if no complete row exists. Boot substitutions never stand in for IROM.
  Each row gives `pc`, `hex`, `instruction`, an optional static `target` and
  `words` with the store and byte offset of each word. The default is the
  instruction start when known, otherwise the raw cursor.

On Mega Drive and Mode 1 Mega CD with an SVP cartridge, select
`{"cpu":"ssp1601"}` in `trace.enable`, `trace.get` and `cdl.start`. Trace
timestamps mark the first fetch clock. The PC counts words and the opcode
string contains big-endian bytes. A cut can leave zero or two bytes until
the remaining word arrives. The trace context identifies the opcode store.
Use `md.svp_state` for registers. The trace has no SSP1601 register snapshot.

Use `cdl.get`, `cdl.export` or `disasm.export` with
`{"version":2,"cpu":"ssp1601"}` to inspect physical coverage. The snapshot
lists the cartridge, IRAM, supplied IROM, RAM0, RAM1 and shared DRAM.
Logical addresses for producer 7 count two-byte words. The first opcode
byte is code and the other instruction bytes are operands. Fetches use
the actual backing at each word, including instructions spanning stores.
Synthetic bootstrap constants have no physical ROM backing. Executing
changed IRAM seals a new generation. An unavailable image is reported as
loss. For shared DRAM, omit `cpu` from both `cdl.start` and the export
to capture and see both processors. The snapshot's producer IDs distinguish
main 68000 and DSP accesses.
Mode 1 adds these stores to the Mega CD CPU log. The legacy CDL maps
cover the 68000 and Z80 processors. Use v2 for DSP attribution.

### Mega Drive sound driver

`md.dump_z80_driver` reads the physical 8 KiB Sound RAM on Mega Drive, Mega CD,
32X and 32X CD sessions that offer a debugger. The machine stays stopped.
The tool works while either processor owns the bus and while the Z80 is in
reset. It reads no ports and leaves BUSREQ and reset untouched. Integrity
mode, Power Base Converter and systems without this capability refuse the call.

For example, `{"offset":"0x100","length":64,"entry_points":["$100","$120"]}`
selects bytes $0100 through $013F. The default starts at zero and extends
to the end of RAM. A range must be nonempty and fit below $2000. The Z80
mirror at $2000 is not a second copy. An explicit local `path` writes the
selected raw bytes to that file, replacing its contents.

The reply gives the accepted `cut` (domain and edge), `valid_range` (start
and end_exclusive), and `sha256` of the selected bytes. Each of the sorted
`entry_points` starts a linear listing ending at the next entry or the end
of the range. Supply distinct physical offsets inside the selection or omit
the array to start at `offset`. The `rows` give pc, hex and instruction.
The `gaps` give offset, length, hex and reason for bytes before the first
entry or an incomplete instruction at a boundary. This listing makes no
claim about which bytes executed.

### MD-family windows and names

Call `symbols.scope` with `cpu` and `address` to discover the current window.
The result includes the canonical CPU, bytes per address unit in `unit`,
and a `scope` object. Copy that object unchanged into subsequent requests.
For example, use the returned object in place of `<scope>` below.

```text
symbols.scope   {"cpu":"m68k","address":"$80000"}
symbols.load    {"cpu":"m68k","scope":<scope>,"format":"map","input":"80000 Entry"}
cpu.disassemble {"cpu":"m68k","scope":<scope>,"address":"sym:Entry","count":8,"md_annotations":true}
symbols.export  {"cpu":"m68k","scope":<scope>}
```

The debugger rechecks every field against the stopped board. Rediscover
the window after a mapping change. An aligned window covers at most 4096
bytes and ends before a mapping discontinuity. A 1M packed Word RAM window
can hold just one word. Two dot pixels backed by one byte get distinct
logical windows. Physical offsets always count bytes, including for the
word-addressed `ssp1601`. See [CPU IDs and stores](../debug-symbols.md#scoped-md-family-imports).

A live numeric disassembly automatically shows matching imported labels.
An explicit scope guards the start address and enables `sym:name` lookup.
Use `md_annotations: true` on `symbols.scope`, `cpu.disassemble`, `trace.get`
or a CPU assembly listing to request `annotations`. Each annotation gives
`site`, numeric `address`, `name` and `origin` (`user` or `builtin`). An imported
name also carries `symbol_provenance`, and its byte `size` when an ELF gave
one. `symbols.scope` then also returns the `source` (`file` and `line`) of the
address. For example, query `$C00004` on
`m68k` for `VDP_CONTROL_STATUS` or `$20004012` on `sh2-master` for
`MARS_DREQ_FIFO`. A register scope permits a user override without a device
read. SH-2 listings can also identify the contents of backed literal pools.

`trace.get` resolves imported instruction names from the CPU and captured
opcode storage, including a prefetched word consumed after a bank switch.
It leaves uncertain or ambiguous bindings unnamed. An optional `scope`
limits instruction labels to that window. Operand annotations use decoded
addresses or retained SH-2 accesses. A later live bank never supplies
the backing of a historical operand.

For a live assembly listing, use `disasm.export` with `format: "asm"` and
either `scope` or `md_annotations: true`. The usual `cpu`, `address` and
`count` select the listing (default 16 rows, maximum 4096). The result is
readable text with names and `file:line` in comments. With neither option, the ordinary
coverage export remains available. Version 2 `layout`, `vasm`, `asl`,
`asm68k` and `gnu_as` exports accept `cpu` and `scope` together for a frozen
physical image. They attach exact user labels only where the observed producer,
logical address and physical byte agree. Reloading names invalidates scoped
pagination cursors.
The usual dialect and image availability limits apply. Without `scope`, a
[Mega Drive family unit](#mega-drive-family-source-units) shows the names of
every window of its store.

#### SH-2 ELF programs

On a 32X or 32X CD, `symbols.load` with `format: "elf"` reads the linked
program of an SH-2: a big-endian SH ELF32 executable. Give a local `path`, or
the file as base64 in `input`.

```text
symbols.load    {"cpu":"sh2-master","format":"elf","path":"/work/game.elf"}
symbols.scope   {"cpu":"sh2-master","address":"$06000000","md_annotations":true}
cpu.disassemble {"cpu":"sh2-master","scope":<scope>,"address":"sym:_start","count":8}
```

Names come from `.symtab`, or from `.dynsym` in a stripped file. DWARF adds
subprograms and labels at unnamed addresses. Uncompressed `.debug_line`
versions 2 to 5 add source lines.

Without `scope`, the import fills every window that shows the linked storage
now, at the cached and the cache-through address (`$06000000` and
`$26000000`, `$02000000` and `$22000000`). With `scope`, it fills only that
window. Load the file once per SH-2, because each has its own names.

The result counts the `loaded` symbols, the `windows` they fill and the
`source_rows` over those windows. `skipped` counts symbols without current
storage or with an unusable name. `warnings` reports damaged DWARF, which does
not stop the import of the names. An import with nothing to bind is an error.

Limits:

- Names bind to the mapping at the time of the call. Cartridge code needs the
  ROM visible to the SH-2, so load while RV is 0.
- The debugger does not check that the file matches the loaded program.
- A file can hold 16 MiB, and its addresses can touch 8 MiB of 4 KiB pages.
- All windows together keep at most 524,288 source rows. An import that would
  exceed this is refused and changes nothing.
- `symbols.export` keeps the start of each source row and no symbol sizes.

### Scoped symbol maps

`symbols.load` replaces the user labels and source rows of one stopped CPU
window. An [`elf`](#sh-2-elf-programs) import can fill several. Supply the
contents inline. Only `elf` also takes a `path`. The optional `origin` is a
provenance label, defaulting to `inline`, or to the file name with `path`.
Neither it nor a source path opens a file.
For example, a synthetic 256-byte mapping might accept this request.

```json
{
  "cpu": "m68k",
  "scope": {
    "producer": 12, "store": 6, "logical_start": 0,
    "physical_start": 0, "physical_end": 256,
    "segment": "1", "ordinal": "1"
  },
  "format": "nm",
  "origin": "demo.nm",
  "input": "0020 T Entry main.s:9\n0020 t .alias"
}
```

Use a CPU from `cpu.list` and the composition's exact
[ADR-0086](../adr/0086-debug-location-history.md) mapping. The producer
selects a CPU instance and its logical address unit. Physical offsets are
bytes in the store, with an exclusive end. The segment and installation
ordinal distinguish identical reloads. Use decimal strings for wide
integers. Both the dictionary and the current mapping must be available.
Debuggers without that evidence refuse the call. A bank register or PC
alone cannot verify a mapping.

| Format | Accepted input |
| --- | --- |
| `map` | Hex address and name per row, e.g. `0020 Entry`. A `#` starts a comment. The CPU comes from the request. |
| `nm` | GNU BSD-style defined symbols, e.g. `0020 t .local main.s:9`. Types `AaBbDdGgRrSsTtVW`. An optional whitespace-free `file:line` supplies an exact start only. |
| `ld` | Optional `Linker script and memory map` heading, then output sections such as `.text 0x20 0x10 load address 0x8000` followed by linked rows such as `0x24 Entry`. Use the section's virtual addresses. The load address never relocates a symbol. Omit script expressions, input objects and unrelated linker output. |
| `as_lst` | A whole Macro Assembler AS listing (`asl -L`), or just its `Symbol Table` section with the `N symbols` footer. See [Whole-program symbol lists](#whole-program-symbol-lists). |
| `convsym_log` | `ConvSym` text log (`-output log`), e.g. `200: Entry`. `;` and `#` start a comment. See [Whole-program symbol lists](#whole-program-symbol-lists). |
| `convsym_deb2` | `ConvSym` binary `DEB2` table (`-output deb2`), encoded in base64. See [Whole-program symbol lists](#whole-program-symbol-lists). |
| `mlb` | Mesen labels, e.g. `NesPrgRom:0020-002F:Entry:First line\nsecond line`. Needs `space`. See [Mesen label files](#mesen-label-files). |
| `json` | A [`topemu.symbols/1`](symbols-v1.schema.json) document, as written by `symbols.export`. Refuses `origin`, because each symbol carries its own. |
| `elf` | A linked big-endian SH ELF32 program, in base64 or from `path`. Its `scope` is optional. See [SH-2 ELF programs](#sh-2-elf-programs). |

Except in `mlb` and `json`, names use ASCII letters, digits, `_`, `$` and `.`
and cannot start with a digit. The first alias at an address is displayed. Multiple distinct
targets for one name are ambiguous. The session accepts up to 4 MiB of
input and 65,536 rows across its windows, with 256 rows per address.
A successful call returns `loaded` (row count), `cpu` and `scope`. Any bad
row, empty import or rejected mapping leaves the entire table intact.

Give `cpu.disassemble` the same `cpu` and `scope` and use
`"address": "sym:.alias"` to start at that label. Rows in the window show
the nearest imported label and exact source coordinates when available.
The scope is checked again. Scoped listings omit flat names and branch
target labels because those have no mapping evidence. Use a numeric
address or `sym:name`. Neo Geo also supports the window selectors below.
Breakpoint conditions and other address tools cannot enforce the guard
and refuse `sym:` references. Reset, state restore and accepted media or
option changes clear the imports. Imports never advance time or enter
saved state.

`symbols.export` returns the loaded labels of one window as text for
`symbols.load`. It takes the same `cpu` and `scope` and checks them the same
way. `format` is `json` (the default) or `mlb`. Either can export labels that
came from any import format.

#### Whole-program symbol lists

`as_lst`, `convsym_log` and `convsym_deb2` files cover the whole program. An
import keeps the labels inside the requested window and counts the other
entries in `skipped`. Load the same file once per window to name more of the
program.

```text
symbols.load {"cpu":"m68k","scope":<scope>,"format":"as_lst","origin":"demo.lst","input":"Symbol Table (* = unused):\n Entry : 200 C | *Buffer : FFFFFFFFFFFF8000 C |\n 2 symbols"}
```

- Addresses are the CPU's own. On a 24-bit or wider bus, a sign-extended
  address such as `FFFFFFFFFFFF8000` means `$FF8000`.
- From an AS listing, only code (`C`) labels are imported. Constants and
  nameless `+`/`-` labels are skipped. `Loop[Init]` becomes `Init.Loop`.
- For `convsym_deb2`, pass the output of `base64 symbols.deb2`. Line breaks are
  fine. Convert to a separate file, not one appended to a ROM (`-a`). `ConvSym`
  keeps one label per address in this format and cuts addresses to 24 bits.
- No format says which processor a label belongs to. If a listing
  includes a Z80 driver, its low addresses also match a low `m68k` window.
- The file can be 64 MiB with 262,144 entries. Only the kept names and the
  origin count towards the 4 MiB budget.
- A malformed row or table, a footer count that does not match, or no label in
  the window rejects the file. Use a `PAGE` width that keeps table entries whole.

#### Neo Geo symbol windows

On AES and MVS, a string `scope` can select one current CPU window.
The same hexadecimal syntax works in `map` rows and for the starting
`address` of `cpu.disassemble`. Use `neogeo.banks` to check selectors.
The [window table](../debug-symbols.md#banked-cartridge-and-cd-overlay-names)
lists the Z80 ports and ranges.

```text
symbols.load {"cpu":"m68k","scope":"0:200000","format":"map","input":"P:100000 First\n0:200002 Return"}
cpu.disassemble {"cpu":"m68k","scope":"0:200000","address":"sym:First","count":2}
symbols.export {"cpu":"m68k","scope":"P:100000"}
symbols.load {"cpu":"z80","scope":"6:8000","format":"map","input":"M1:18000 Driver"}
cpu.disassemble {"cpu":"z80","address":"6:8000","count":1}
```

These examples assume a standard 3 MiB P ROM in bank 0 and an M1 ROM
showing byte $18000 at $8000. Load the next bank's names once the guest
selects it. A selector never changes the hardware. A missing, ambiguous or
out-of-window address rejects the request. The original seven-field scope
object also works. JSON interchange keeps the verified mapping and logical
addresses. A second import into the same window replaces its labels.

Other physical selectors are `BIOS:OFFSET`, `SM1:OFFSET`, `WORK:OFFSET`,
`CART:OFFSET`, `PVC:OFFSET` and `Z80RAM:OFFSET`. Offsets start at zero
in each store. SM1 must be selected and optional RAM must be installed.
BIOS uses its canonical $C00000 window.

On CD, take both decimal strings from one `ngcd.overlays` record. Select
program DRAM with `PRG` (store 2) or sound RAM with `Z80RAM` (store 8).
A full scope object already contains the segment and ordinal for symbol
import or export. Use the paired selectors for historical disassembly.

```text
symbols.load {"cpu":"m68k","scope":"PRG:400","segment":"1","generation":"4","format":"map","input":"PRG:400 Intro"}
cpu.disassemble {"cpu":"m68k","address":"sym:Intro","segment":"1","generation":"4"}
symbols.export {"cpu":"m68k","scope":"PRG:400","segment":"1","generation":"4"}
```

Numeric live listings use matching imported labels automatically.
`trace.get` uses each instruction's sampled mapping, including its original
selector or generation. Missing contexts cannot supply a qualified name.
Load names before `cdl.stop` to freeze them for export. The v1 assembly
listing adds a section of named instruction starts with observed PCs,
physical stores and generations. V2 observed JSON, layout and source exports
use exact physical labels. Conflicting logical aliases are omitted from
physical projection. V2 retains up to 32,768 labels per snapshot, each up
to 256 bytes.

To transfer names to another session, pass the exported `document` as
`input` to `symbols.load` with `format:"json"` and the same CPU and scope.
Reproduce the mapping first, including the retained segment and generation
on CD. Banked windows require the decimal string `mapping.bank` even if
two selectors mirror identical bytes. Older banked documents without this
field are refused. Unbanked documents omit it.

#### JSON symbol documents

`json` returns the labels and source rows as `document`, or writes them to
`path` and omits `document`. It refuses `space`. A window without named labels
is an error. The format has no ranges or comments, so `omitted` counts the
rows of a Mesen import that lose one or have no name.

- `mapping` identifies the whole window, including its address space, unit
  size, segment and ordinal. A document for any other window or occurrence is
  refused. Rows are never rebased.
- `provenance` is `observed`, `inferred`, `user` or `unknown`. Text imports
  are `user`. It records a claim only and changes neither lookup nor display.
- Rows are written by ascending address and may be read in any order. At one
  address the first label and the first source row are the displayed ones, so
  their order is kept. Exact duplicate rows are refused.
- Offsets, addresses and occurrence numbers are canonical decimal strings.
  Unknown, repeated and missing fields are refused.
- Names can also contain `@`, as in Mesen labels.
- A document can be up to 16 MiB. Its names, distinct origins and source paths
  count towards the 4 MiB shared by all windows. The row and alias limits
  above apply, with up to 65,536 source rows.

#### Mesen label files

`symbols.load` and `symbols.export` read and write `.mlb` text with
`"format": "mlb"`. `space` gives the Mesen memory type of the store behind the
mapping, such as `NesPrgRom`. Its offsets are physical bytes in the store. For
a type ending in `Memory`, such as `NesMemory`, they are the CPU's logical
addresses. The short names of older files, such as `P`, also work. A system
that Mesen does not support can define its own names. The MD family uses
the profile below.

```text
symbols.load   {"cpu":"cpu","scope":{...},"format":"mlb","space":"NesPrgRom","input":"P:0020:Entry:Power-on"}
symbols.export {"cpu":"cpu","scope":{...},"format":"mlb","space":"NesPrgRom"}
```

A label file covers a whole cartridge, so valid rows of another type or outside
the mapping are left out and counted in `skipped`. A malformed row still
rejects the file with its line number. The import keeps ranges, comments and
rows with only a comment. Lines starting with `#` or `;` are not kept.

`symbols.export` refuses `path` and returns `text`, `rows` and `omitted`. It
covers the user labels of that one mapping, from any import format. The same
labels always give the same bytes: rows sorted by address, no duplicates, LF line ends. Mesen labels
use only ASCII letters, digits, `_` and `@`, so other names such as `.local`
count as `omitted`. Aliases stay separate rows, but Mesen keeps one label for
each address.

##### Mega Drive family physical labels

With a verified CPU mapping, `MdMemory` uses logical addresses. For example,
the main 68000 address `FF8000` maps to byte `8000` in `MdWorkRam`.
For a physical MD store give only the numeric `store` in `scope` and omit
`cpu`, `origin`, `segment` and `generation`. A store alone cannot bind CPU
addresses. These case-sensitive TopEmu memory types extend the MLB
grammar. Mesen itself has no Mega Drive profile. This example labels
standalone Mega CD Word RAM.

```text
symbols.load   {"format":"mlb","scope":{"store":14},"space":"McdWordRam","input":"McdWordRam:0010-001F:Tiles"}
symbols.export {"format":"mlb","scope":{"store":14},"space":"McdWordRam"}
```

Use the physical store IDs for the selected board. A dash means the
board has no such domain. Only installed stores accept labels.

| MD, SVP or cartridge 32X | Mega CD | 32X CD | MLB memory types in the same order |
| --- | --- | --- | --- |
| 2, 3, 4 | 2, 3, 4 | 2, 3, 4 | `MdPrgRom`, `MdWorkRam`, `MdSoundRam` |
| 5, 6, 7 | 5, 6, 7 | 5, 6, 7 | `MdVram`, `MdCram`, `MdVsram` |
| 8 | 8 | 8 | `MdSaveRam` |
| — | 9, 10, 11 | 9, 10, 11 | `McdBios`, `McdPrgRam`, `McdBackupRam` |
| — | 12, 13, 14 | 12, 13, 14 | `McdPcmRam`, `McdBackupCart`, `McdWordRam` |
| 9, 10, 11, 12 | — | 15, 16, 17, 18 | `MarsSdram`, `MarsFramebuffer0`, `MarsFramebuffer1`, `MarsPalette` |
| 13, 14, 15 | — | 19, 20, 21 | `MarsVectorRom`, `MarsMasterBootRom`, `MarsSlaveBootRom` |
| 16, 17 | — | 22, 23 | `MarsMasterDataArray`, `MarsSlaveDataArray` |
| 18, 19 | — | 24, 25 | `MarsDreqFifo`, `MarsComm` |
| 20, 21, 22, 23, 24 | 20, 21, 22, 23, 24 | — | `SvpIram`, `SvpIrom`, `SvpRam0`, `SvpRam1`, `SvpDram` |

Offsets start at physical byte zero, including each SSP1601 bank. Word RAM
uses the full physical array, independent of the current bank or owner.
Both CD boards use store 14 for Word RAM. On 32X CD the adapter stores
follow it, with label-only IDs 24 and 25 for the FIFO and COMM ports.
The name must match the installed board even where IDs overlap.
A disc boot without a cartridge cannot accept program labels. An absent IROM cannot accept IROM labels.
The session checks the installed storage, domain and inclusive end before
replacing any rows. Unknown names reject the file. Other known domains
count as skipped. Physical annotations round-trip separately from CPU
listings, which still require a verified mapping and image occurrence.

### Breakpoints and watchpoints

- `address_end` is inclusive. `length` can replace it.
- `value` limits a watchpoint to one transferred value. `condition` takes a
  debugger expression. Neither works on every system. A point that a system
  cannot install is refused, never armed as something weaker.
- A condition can fail because an operand is not available at that moment. The
  run then ends when that frame is complete. `breakpoint_hit` has
  `"hit": false` and an `error` that names the reason. The three `list` tools
  for points keep that text in `condition_error`, and `armed` is false if the
  debugger switched the point off. A point that stays on ends a run again each
  time its condition fails, so delete it to run on.
- On Neo Geo AES, MVS and CD, a [condition](../debug-expressions.md#neo-geo-pc-and-access-conditions)
  can test both CPUs and devices at a single instruction start or after a
  memory read or write. Only true matches count. The range and optional
  `value` filter still apply. The following examples stop at a cartridge PC,
  log palette writes on any board, and stop after a CD upload selector write.

  ```text
  breakpoint.create {"cpu":"m68k","address":"0x200100","condition":"m68k.d0 == 2 && p_bank == 1 && q1 && ym.reg == 8"}
  watch.create {"cpu":"m68k","address":"0x400000","length":8192,"access":"write","condition":"pal_bank && lspc.line < 100 && width == 2 && value == $20f0"}
  watchpoint.create {"cpu":"m68k","address":"0xff0105","access":"write","condition":"cd.upload_area == 5 && (value & 7) == 5"}
  ```

  `address`, `value`, `width` (bytes) and `lanes` require a data watch.
  Use `cd.*` only on CD and cartridge mapping names only on AES/MVS.
  Invalid names fail at installation. Device sampling needs no trace or
  bus logging. Z80 port I/O and DMA transfers do not trigger data watches.
- `break_after_hits` passes that many hits before the first stop.
- On Mega Drive, Mega CD, Neo Geo, Neo Geo CD and PC-FX, a breakpoint can
  land just after the instruction starts. A `memory.write` that changes
  its opcode in RAM takes effect on the first continue or fails without
  changing any bytes. If the CPU has already committed part of the
  instruction, stop earlier to patch it.
- `watchpoint.create` stops and logs. `watch.create` only logs. `watch.list`
  returns the newest 2048 logged hits, including hits during `input.tap`
  and `run.step_frames`.
- On Mega Drive, `watch.create {"address":37434,"length":12,"access":"read"}`
  logs 68000 data reads at $00923A through $009245, including the instruction
  PC, bus address and frame. Read watches cover the 24-bit bus and exclude
  instruction fetches. Write watches remain limited to RAM and supported ports.

### Transfer and writer provenance

On a session whose debugger exposes the family-neutral
[ADR-0084](../adr/0084-physical-debug-evidence.md) /
[ADR-0086](../adr/0086-debug-location-history.md) transfer provenance
capability, `provenance.control`, `provenance.query` and `provenance.chain`
record and inspect committed writes, DMA copies, DMA fills and device transfers
in retained semantic application order without advancing emulated time.
Capture is opt-in and allocates nothing while disabled. Provenance metadata
never enters saved states, rewind images, hashes or movie identity.

```text
provenance.control {"action":"enable","capacity":256}
run.step_frames    {"frames":1}
provenance.query   {"filter":{"destination_store":3,"destination_start":"64","destination_end":"68"},"limit":32}
provenance.chain   {"store":3,"start":"66","end":"68","segment":"1","ordinal":"3","max_depth":16}
provenance.control {"action":"clear"}
provenance.control {"action":"disable"}
```

- `provenance.control` defaults `action` to `status`. Use `enable` with an
  optional ring `capacity` from 1 to 256 (default 256) to start recording on
  subsequent runs, `clear` to drop retained rows and advance to a fresh
  continuity segment while staying enabled, or `disable` to discard the ring
  and restore zero-overhead execution. Clearing a disabled collector or passing
  `capacity` with any action other than `enable` is an error.
- `provenance.query` reads retained records at the stopped cut
  (`schema: "topemu.provenance/1"`). It never enables capture. Pass optional
  `order` (`oldest_first`, default, or `newest_first`), zero-based `from`
  (default 0), `limit` (1–256, default 64) and an intersection `filter` object
  accepting `producer`, `kind` (`cpu_write`, `dma_copy`, `dma_fill`,
  `device_transfer`, `debug_mutation`, `unknown`), `destination_store`, paired
  `destination_start`/`destination_end`, paired
  `destination_segment`/`destination_ordinal`, `source_store`, paired
  `source_start`/`source_end`, paired `source_segment`/`source_ordinal`,
  `min_seq` and `max_seq`. Inline pages fit 256 KiB; when more rows remain,
  `page.next` gives the next zero-based offset to pass as `from`. Offsets past
  `page.matched` are rejected.
- `provenance.chain` traces a destination physical range (`store`, `start`,
  `end`, with optional paired `segment`/`ordinal` generation) backward across
  retained multi-hop transfers up to `max_depth` hops (1–64, default 16;
  `schema: "topemu.provenance-chain/1"`). For 1:1 linear copies where source
  and destination lengths match, each hop narrows the queried subrange
  proportionally (`exact_subrange: true`); non-1:1 transfers conservatively
  follow the full source span (`exact_subrange: false`). `stop_reason` is
  `no_source_range`, `origin_not_written`, `truncated_by_loss` or
  `depth_limit`.
- Wide counters, sequence numbers, continuity segments, generation ordinals,
  byte offsets, PCs and clock edges are encoded as canonical unsigned decimal
  strings per [ADR-0085 §4](../adr/0085-disassembly-interchange.md). Signs,
  leading zeroes, whitespace, hex and overflow are rejected.
- `counters` explicitly reports `capacity`, `retained`, `total_recorded`,
  `evicted`, `dropped`, `gaps` and `truncated`. `complete` on
  `provenance.chain` is true only when no eviction, drop or gap occurred and
  traversal did not stop at `depth_limit` or `truncated_by_loss`.

### Mega Drive VDP DMA provenance

On native Mega Drive, `md.dma_provenance` reads committed VDP DMA bytes
in application order. Enable capture before the transfer. Reading a page
does not change the cut, enable logging or consume the history.

```text
provenance.control {"action":"enable","capacity":256}
run.step_frames    {"frames":1}
md.dma_provenance  {"target":"vram","start":256,"end":512,"limit":32}
provenance.chain   {"store":5,"start":"257","end":"258"}
```

- Optional `target` is `vram`, `cram` or `vsram`. Paired integer `start` and
  `end` select physical destination bytes in [start, end). The exclusive
  upper bound is 65536 for VRAM or all targets, 128 for CRAM and 80 for
  VSRAM. Suppressed stores have no writer.
- `limit` is 1–128 bytes (default 64). Pass the opaque `page.next` string as
  `cursor` with the same filters until it is null. A missing, evicted or
  unmatched continuation row or a changed segment invalidates the cursor.
- Each `topemu.md.dma-provenance/1` row carries the same `segment`, `seq`,
  commit `at`, physical ranges and `context` as `provenance.query`. CPU data
  port writes and CPU Work RAM writes share the ring. For VRAM copies
  and Work RAM samples, `context.source_before_seq` gives the exclusive
  sequence limit at the read slot. The chain excludes later writes even
  if they committed before the DMA destination.
  Only DMA rows appear here. Counters include all writers in this ring.
  `context.pc` is the initiating instruction when observed. The destination
  store IDs are 5 (VRAM), 6 (CRAM) and 7 (VSRAM). Source IDs include
  2 (cartridge program), 3 (Work RAM), 5 (VRAM) and 8 (parallel SRAM).
- `dma` names the operation (`bus`, `fill`, `copy`), target, command time
  `started_at`, source and destination starts, increment, `length_beats`
  (bus words or internal beats), zero-based `beat`, sampled `source_address`,
  mapper `bank` when known, and `bus_time` of the bus sample or copy read.
  Group bytes by segment and command time. Narrow VRAM commits high then
  low in separate slots. Wide VRAM commits only low. A word commit has
  `lanes:3` and two rows sharing the event key. Byte commits have `lanes:1`.
  `lane` is `high`, `low` or `byte`. The CPU fill trigger remains a CPU
  write. Generated fills have no memory source.
- `asset` uses the registers at each physical commit, even if a later
  command moves a table. CRAM reports `palette` (colour entry 0–63) and
  VSRAM reports `vscroll` (word 0–39). In Mode 5 VRAM, each non-null
  `plane_a`, `plane_b`, `window`, `sprite` or `hscroll` is a zero-based
  table index (name words, eight-byte sprites or scroll words). All
  matching roles survive overlaps. The footprint includes window row
  padding and follows the plane and scroll address masks. It describes
  possible addressing, independent of visibility, sprite cache and fetches.
  `planes_known:false` means the model lacks dimensions for R16. Outside
  Mode 5, VRAM reports a null asset.
- VRAM also reports `h40`, `wide`, `tile_bytes` (64 in interlace mode 2,
  otherwise 32) and `tile_candidate`. The latter is the bank-relative
  pattern number, null when no pattern bank selects that address. It can
  coincide with any table. Wide mode indices use the logical word behind
  the physical byte. Neither the destination nor its source proves tile use.
- `staging` is null unless the bus sampled Work RAM. In that case
  `{"kind":"work_ram","writer_seq":"12"}` links the asset to the exact
  `source` byte and its CPU writer in the same segment. Use
  `provenance.query` for that sequence or `provenance.chain` on a
  destination whose latest writer is the DMA. The writer's logical alias
  can differ from the DMA alias. A null `writer_seq` means the write
  predates capture or has fallen out of the ring. Check the loss counters.
  All captured Work RAM writes consume capacity, including writes never
  read by DMA. No earlier ROM origin is inferred from a CPU store.
- `rollover_64k` marks the beat advancing across a 64 KiB boundary.
  Bus DMA carries across the first 64 KiB and wraps within its 128 KiB
  bank on `rollover_128k`. Copy wraps a 16-bit byte address. Flags apply
  to each fragment of that beat. Unproven backing, including the SVP DMA
  latch, has no source span. Attaching mid-transfer cannot recover the
  command or earlier FIFO receipts. Such commits increment `gaps`.

### Mega Drive compression candidates

On stand-alone Mega Drive, call `md.detect_compression` **before**
`disasm.stop`. It takes no arguments and freezes the active edge capture
without running the machine or changing either log. Enable provenance
before running if you want to trace Work RAM output into VDP DMA.

```text
disasm.start          {"edges":true}
provenance.control    {"action":"enable","capacity":256}
run.step_frames       {"frames":1}
md.detect_compression {}
disasm.stop           {}
```

The `topemu.md.compression/1` response includes the `cut`, number of distinct
decoded `instructions`, count of `dropped` byte-journal fragments, `edges`,
`dma_available`, `truncated` and `candidates`. The `edges` object reports
`evicted`, `lost` and `unavailable` as decimal strings. Any nonzero edge
counter means a call boundary may be missing even when `dropped` is zero
and `truncated` is false.

Only consumed 68000 cartridge instructions with
complete, matching frozen bytes qualify. Each run ends at a gap, mapping
change, observed call entry or instruction without ordinary or conditional
fallthrough. The detector checks the first 96 instructions per run and
returns at most 64 candidates. Either limit can set `truncated`. Missing
coverage, other encodings or separate helper routines can hide a decoder.

Each candidate gives the run's logical `entry_pc`, physical `store`,
`generation` and `offset`, `family`, `confidence`, `signals` with instruction
PCs, `output_pc`, `output_target` and `caveats`. PCs are integers. Wide
offsets, generations, counts of dropped fragments and sequence numbers are
decimal strings. The entry may be inside the routine. Check for an
`observed_call_target` signal when looking for a caller.

- `kosinski` requires a byte-swapped descriptor word, a low-bit shift and
  carry decision in a loop, and a loop copying bytes from output-relative
  history. Zero and one tests branching past the copy and back to the bit
  reader raise confidence from `low` to `medium`.
- `nemesis` requires an indexed table-building loop, a lookup with shifted
  input, a masked nibble packed repeatedly into a longword and a row store.
  A row XOR is reported when present. Confidence rises from `low` to `medium`
  only when the instructions resolve the destination to VDP data or Work RAM.
  DMA staging alone can change `output_target` from `indirect` to `work_ram`
  while confidence stays `low`.
- `output_target` is a hint (`vdp_data`, `work_ram` or `indirect`).
  `staging` is null unless a retained DMA sample links the exact Work RAM
  byte to a 68000 writer with the output PC. The first such sample supplies
  `segment`, `writer_seq`, `dma_seq`, `work_ram_offset` and VDP `target`.
  Inspect those sequences with `md.dma_provenance` and `provenance.query`.
  A writer PC cannot distinguish banks or separate calls.

These are structural hypotheses. The detector never decompresses data or
verifies the format of a stream.

### 32X cartridge transfer provenance

Enable capture before running the transfer. Read the ordered writers or
inspect FIFO drains independently, including words still in flight at a stop.

```text
provenance.control {"action":"enable","capacity":256}
run.step_frames    {"frames":1}
md.mars_provenance {"stream":"writers","limit":32}
md.mars_provenance {"stream":"drains"}
provenance.chain   {"store":9,"start":"256","end":"258"}
```

- `md.mars_provenance` is read-only. The response schema is
  `topemu.md.mars-provenance/1`. Each stream keeps up to the configured
  capacity. Use `limit` from 1 to 128 (default 64) and pass `page.next` as
  `cursor` on the same stream. A new segment or eviction invalidates old rows.
- `writers` (default) shares the sequence, cut and counters of
  `provenance.query`. Producers 1 and 2 are the main 68000 and Z80, 3 and 4
  the master and slave SH-2 CPUs, 5 and 6 their DMACs, and 7 the 32X VDP.
  Store IDs are 9 for shared SH-2 SDRAM, 10 and 11 for framebuffer pages
  0 and 1, 12 for palette, 18 for the eight physical FIFO words and 19 for
  COMM. Use the shared query to filter by producer, store or range.
- `data` holds the accepted bytes in big-endian order. For DMA, read
  `context.channel` and `dmac` for the latched `chcr`, `request` (`auto`,
  `dreq`, `sci_rx` or `sci_tx`), beat `width` in bytes, four-long `block`
  flag and `source_mode` and `destination_mode`. A long can span two video
  strobes. Buffered writes appear at the drain edge on the latched page.
  Masked bytes and refused writes contribute no writer.
- `sampled_at` and `context.source_before_seq` tie each copy to the source
  before later writes, including FIFO slot reuse. On the peer profile the
  other SH-2 can apply a write ahead of its tick. The chain follows the
  writer actually sampled per byte. If that writer is still ahead of the
  destination in tick order, the copy keeps the physical source and reports
  a gap with an exclusive sequence limit of zero.
- VDP autofill records use `dma_fill`. Their `data` is the repeated word.
  A replacement commits only the finished prefix. A wrap in the low byte
  of the word address splits the fill into two physical ranges.
- A queued write inherited at segment start records the affected bytes at
  drain time under the VDP with kind `unknown` and contributes one gap.
  The original SH-2 identity is unavailable. Fully masked drains are ignored.
- Clearing live history retains peer effects already applied at or beyond
  the cut for later publication. Restoring state discards that suffix.
- The adapter models CPU pushes under 68S. RV selects cartridge mapping and
  the programmed metadata does not establish a ROM transfer. The DMAC bus
  cannot access the private CPU cache arrays. A write with an unobserved
  or unbacked source has no source span and contributes a gap.
- `drains` has its own sequence and `drains_evicted` count. Each successful
  read reports `at`, `producer`, optional `channel`, FIFO byte `offset` and
  `word`. Reads leave the physical writer chain intact. Capture excludes
  provisional work and resets on timeline changes and debugger edits.

### Mega Drive family transfer chains

`md.transfer_chains` follows bytes back through every transfer that moved
them, on the Mega Drive, Mega CD, 32X and 32X CD: from VRAM to the staging
buffer to the cartridge, or from a framebuffer through SDRAM, the DREQ FIFO
and Word RAM to the disc sector. Start the capture before the bytes move.

```text
md.transfer_chains {"action":"start"}
run.step_frames    {"frames":60}
md.transfer_chains {"action":"stop","store":"vram","min_hops":2}
md.transfer_chains {"store":"vram","start":8192,"end":8224}
```

- `action` is `view` (default), `start`, which replaces the history, or
  `stop`, which freezes it. A frozen history keeps its `cut` and chains
  while the machine runs on. It ends with the next start, a restored state,
  a rewind or a power cycle. A debugger edit, a soft reset, a tray change or a
  disc change restarts a running capture. A reset scheduled for later does so
  when it fires, and a request for the tray state or disc already in place does
  not. There is no `clear`: `start` drops the old history.
- `store` selects a destination: `work_ram`, `sound_ram`, `prg_ram`,
  `word_ram`, `pcm_ram`, `vram`, `cram`, `vsram`, `sdram`, `frame0`,
  `frame1`, `palette` or `dreq_fifo`. `start` and `end` are physical byte
  offsets in it and clip the chains. `min_hops` and `max_hops` filter by the
  number of known hops, including those that `depth` leaves out. A query
  without a range lists only bytes that a transfer brought, a query with one
  also lists the others, with no hops.
- The response schema is `topemu.md.transfer-chains/1`. `records` is ordered
  by store and offset. Pass `page.next` as `cursor` with the same filters. A
  cursor that does not start a record under the filters given is refused.
  Running, starting or restarting the capture invalidates the cursor.
- A record covers `bytes` successive bytes with one history. `hops` runs from
  the newest transfer to the oldest, and `transfer` strictly decreases. Each
  hop is clipped to the record. `offset` and `length` place it in the whole
  transfer. The kinds are `cdc_dma`, `vdp_dma`, `vdp_copy`, `cpu_copy` and
  `sh2_dma`.
- A hop links to what its source held when the transfer read it. Reusing a
  staging buffer afterwards does not change the chain. A partial overwrite
  before the read splits it.
- `layout` tells how the bytes lie in memory. `linear` is ascending.
  `interleaved` is one bank of split Word RAM, with two bytes of every four.
  `swapped` is VRAM, where a word at an even address stores its high byte on
  the odd one. `ring` is the FIFO. The last two have no `end`.
- `end.kind` says where the chain stops:
  - `disc`: `disc`, `lba`, `user_data`, and raw sector `offset` and `end`, as
    in a `source` of `mcd.cdc_provenance`.
  - `origin`: read-only memory, in `span`.
  - `cpu_write`: `cpu`, `pc` and time of a value that was not a followed copy.
  - `generated`: a VDP fill, a 32X autofill or the stamp engine, in `by`.
  - `unresolved`: the bytes were there before the capture, their source is
    not observed, or a RAM cheat or a PCM reset changed them.
  - `loss`: observations were lost since, counted in `counters`.
  - `evicted`: the next transfer left the history of 65,536 transfers.
  - `depth`: `depth` (default 16, up to 64) stopped the walk.
- `cpu_copy` is a 68000 `MOVE` from memory to memory or to a port. Copies
  through a register, `MOVEM`, CDC host-port reads and every copy by the Z80
  or an SH-2 end at `cpu_write`.
- These sources have no known writer: cartridge ROM and COMM read by an SH-2
  DMAC, the framebuffer read by the main 68000, and VDP DMA from the Mega CD
  BIOS or PRG RAM window.
- The first word of a VDP DMA from Word RAM is the one the gate array had
  latched before. The latch outlives a DMA, so that word resolves to the last
  word of the DMA before it. It is unresolved when the capture saw none.
- An SH-2 on the peer profile can write SDRAM slightly ahead of the cut.

### Code and data log

Run `cdl.start`, then `run.step_frames`, then `cdl.stop`. The result stays
available for export after the stop. Only bytes touched while logging ran are
classified: a byte that did not run is unknown, not data.

Version 1 of `disasm.export` has three formats:

- `json`: regions with processor, kind, start and `end` (exclusive), and the
  symbols that start a code region. The schema is `topemu.disassembly/1`.
- `text`: the same regions as a table.
- `asm`: assembler source where the system's debugger can write it
  (`"dialect": "source"`). Elsewhere it is a readable listing that does not
  assemble (`"dialect": "listing"`).

Neo Geo AES, MVS and Neo Geo CD return their native `listing` both while logging
and after `cdl.stop`. Ranges and instruction positions are physical byte offsets
within the named storage block. The log does not retain the CPU address of each
execution. PC-relative instructions therefore show their bytes and mnemonic
with an unresolved operand. An absolute address encoded in the instruction
remains visible.

#### MD-family executable RAM history

Start `cdl.start` on Mega Drive, Mega CD, 32X or Exact 32X CD. After
running, `mcd.overlays {"store":3,"from":0,"limit":16}` lists Work RAM
installations oldest first. Omit `store` for all stores. Follow `next`
until null (maximum 64 rows per page). Each row gives the physical
half-open interval, frozen hex bytes, SHA-256, producer, clock domain,
event, surviving ranges, and decimal-string `segment` and `generation`. Pass both back to
select one installation. A committed beat counts even on an identical
reload. An initial fetch without a writer is marked `sample`. Adjacent
writes do not prove a single load. The history holds up to 96 installations
across all stores. Check `evicted`, `dropped` and `lost_continuity` before
relying on current bindings.

| Board | Executable stores in addition to Work RAM (3) and Sound RAM (4) |
|---|---|
| Mega Drive | None |
| Mega CD | Sub PRG RAM (10), physical Word RAM (14) |
| 32X | SDRAM (9), master and slave SH-2 data arrays (16, 17) |
| 32X CD | Sub PRG RAM (10), physical Word RAM (14), SDRAM (15), SH-2 arrays (22, 23) |

Use `{"version":2,"filter":{"store":3,"generation":"1048577"}}` with
`cdl.get`, `cdl.export`, `disasm.analyze` and `disasm.export` (JSON, layout
or assembler source), substituting the returned ordinal. Analysis decodes only observed linear
mappings within each frozen installation. Split, cell and dot Word RAM
views retain physical bytes without a linear decode. History and exports
stay pinned at `cdl.stop`. For `cpu.disassemble`, supply the observed CPU
and logical address plus the segment and generation.
Decoding stops at a hole or installation boundary. Enable `trace.enable`
alongside CDL and use that same pair in `trace.get` to
filter by the opcode's original fetch, including across a later overwrite.

#### Mega CD disc-to-memory provenance

On Mega CD and 32X CD, `mcd.cdc_provenance {"action":"start"}` begins to
follow each disc byte through the 16 KiB CDC ring to the strobe that takes
it out. `action: "stop"` freezes the history, which then stays readable
until the next start or until the session moves to another timeline, as with
a state load or a rewind. A new start, and any such move while it runs,
begins another `segment` with empty lists. A reset or a disc change belongs
to the same timeline and the history continues through it. Only the retained
pass of a frame is recorded. The recorder is separate from `cdl.start`, does
not change the machine or its savestates, and integrity mode refuses it.
A refused request leaves the capture as it was. `cursor` and `generation`
select rows of an existing history, so `start` does not take them.

`stream: "transfers"` (the default) lists what left the ring, oldest first:

| Field | Meaning |
|---|---|
| `kind` | `sub_host`, `main_host`, `pcm_dma`, `prg_dma` or `word_dma` |
| `first`, `last`, `bytes` | When the first and last byte were delivered (the DMA commit or the CPU's host port read), and the byte count |
| `request` | The guest's transfer request: `id`, start, ring address and programmed length |
| `ring` | Ring address and bytes. A sector's span can wrap, a transfer's never does |
| `source` | `disc` (its position in the mounted set, from 0) and `lba`, with a half-open raw offset (`offset`, `end`) in the 2352-byte sector, `user_data`, and the `sector` sequence number |
| `destination` | `store` and half-open physical span. `null` for a host read, whose CPU chooses where the word goes |
| `files` | ISO 9660 files the bytes belong to, see below |
| `generations` | Overlay installations the bytes became, when CDL runs |

A raw offset counts from the sync pattern. `user_data` is the one where the
2,048 bytes of user data start: 16 in Mode 1 and 24 in Mode 2 form 1. It comes
from the sector on the disc and is null in any other format, form 2 included.
`source` is null when the recorder did not see the bytes arrive, as after a
start in the middle of a sector or after a loss. `ring` is null too for the
few bytes that the gate had already buffered when recording began. One
request gives several rows when it crosses a sector, wraps around the ring or changes bank.
PRG RAM is store 10, PCM RAM 12 and Word RAM 14. In 1M mode Word RAM offsets
stay in 2M order: `interleaved` is true and only every other word of the
span belongs to the row. A `start`/`end` filter takes this into account.

`stream: "sectors"` lists what the decoder stored: `disc`, `lba`, `user_data`,
first and last write, raw `offset`, `ring` span, `files` and, once the block ended,
`block` with `format`, `error_free`, `uncorrectable`, `corrected`, the header
and subheader, and the raw `status` and `control` registers.

Filters combine: `kind`, `store` with `start`/`end`, `lba_start`/`lba_end`,
`file`, and `segment` with `generation` as returned by `mcd.overlays`. Every
end is exclusive. LBAs are signed: the pregap is negative, and frame 149 is
`-1`.
The sector stream takes only the LBA range and `file`. `limit` is 1 to 128
(default 64). Pass `page.next` back as `cursor` until it is null. A cursor
from another segment is refused.

`files` names the source by file, on both streams. `count` is the number of
files, `spans` lists the first 16 and `truncated` says that there are more.
Each span has the `path`, the first byte (`offset`, from the start of the row,
and `file_offset`), the `bytes`, the `size` of the file and the `extent` on
the disc. Most rows have one span at most. Several mean that directory
records share those sectors. `count` is 0 when no indexed file covers the
bytes: the pregap, the boot sectors, the volume's own structures, headers and
error correction, or what follows the last byte of a file. A game that loads
by sector number can also keep data that no directory record lists.

The index is read from the image of the disc that each row names, so it does
not involve the drive and a later disc change does not alter it. It covers
track 1, whose descriptors and directories have to be in Mode 1. `discs` gives
the state for each disc in the history: `files` counts the files indexed, and
`omitted` those left out because they are interleaved, associated or
incomplete, because they lie outside track 1 or the declared volume or start
before LBA 0, because they overlap a directory or another structure of the
volume, or because their volume number names another disc of a volume set.
While `omitted` is not 0, a `count` of 0 can also mean one of those. With any
`status` other than `indexed`, `files` is null in the rows of that disc:

| `status` | Meaning |
|---|---|
| `no_data_track` | Track 1 is audio |
| `no_volume` | No ISO 9660 volume |
| `malformed` | The volume breaks the format, for example with a directory that contains itself or volume numbers that contradict each other |
| `too_large` | More than 512 sectors of descriptors and directories |
| `unreadable` | The host could not read the image. The next view tries again |

`files` is null too when `source` or `user_data` is. `file` selects a file or everything below
a directory: `DATA/MAP.BIN`, `DATA/MAP.BIN;1` or `DATA`. Use the letter case of
the disc. Rows without a known file never match it.

Storage is bounded. `counters` reports the rows kept, the oldest rows
evicted, and the events `dropped` with the `gaps` they caused. After a gap
the ring contents count as unknown until the decoder writes them again.

To join executable RAM, start `cdl.start` before the transfer. `overlays`
then names the overlay segment and each PRG or Word RAM row lists its
generations as runs of consecutive ordinals. `active_bytes` counts the
bytes that nothing has replaced since. It is 0 after a loss in the `cdl.start`
journal, because later writes are then unknown. CPUs left out by `cpu` still
use that journal for their RAM writes. Each DMA word is one installation,
and the overlay history keeps 96 in total, so a longer transfer lists only
its retained tail. Fetches from RAM that no observed write filled use the
same history. `cdl.start {"cpu":"m68k"}` leaves out those of the Sub 68000
and still records the DMA. A stop also freezes this join, so it no longer
follows the overlay history.

#### Exact 32X CD physical coverage

With the Exact profile, `cdl.start {}` collects all five CPUs. Use the
`cpu` option to select one. The two device producers remain active either
way. Use `version: 2` for `cdl.get`, `cdl.export` and `disasm.analyze`.
The capture ends at the debugger's exclusive cut, including when a Sub
68000 breakpoint falls between MD ticks. `cdl.stop` pins the view for
later export.

The producer IDs below are local to the combined board. Main 68000, Z80,
Sub 68000, CDC DMA and stamp ASIC keep their Mega CD IDs 1 through 5.
Master and slave SH-2 use 6 and 7 respectively.

| Store IDs | Physical bytes |
|---|---|
| 2, 8 | Mode 1 cartridge program and parallel SRAM when installed |
| 3, 4 | Work RAM and Sound RAM |
| 9, 10, 11, 12 | CD BIOS, PRG RAM, internal BRAM and PCM RAM |
| 14 | Word RAM in 2M order |
| 15 | Shared 32X SDRAM |
| 16, 17, 18 | Framebuffer pages 0 and 1, then palette |
| 19, 20, 21 | 68000 vector ROM, master and slave SH-2 boot ROMs |
| 22, 23 | Master and slave SH-2 data arrays |

For example, to inspect master SH-2 accesses to shared SDRAM, use
`cdl.get {"version":2,"filter":{"producer":6,"store":15}}`.

#### Mega CD and Exact 32X CD Word RAM

Use physical byte offsets from 0 through 262143 for both CDL v2 store 14
and the memory named `Word RAM (physical)`. The store uses 2M order throughout
the capture. These calls inspect a byte after running one field.

```text
cdl.start {}
run.step_frames {"frames":1}
cdl.get {"version":2,"filter":{"store":14,"start":"512","end":"513"}}
memory.last_writer {"memory":"Word RAM (physical)","address":"0x200"}
```

The producer IDs are 1 for Main 68000, 2 for Z80, 3 for Sub 68000, 4 for
CDC DMA and 5 for the stamp ASIC. CPU filters leave the device planes
enabled. Fetches become code only on consumption. The frozen export retains
superseded installations within the bounded RAM history.

Main addresses below are relative to the expansion base, zero for disc
boot and `$400000` for cartridge boot. The gate repeats the Main aperture
every `$40000`. In 2M the owner sees linear memory at Main `$200000` or
Sub `$080000`. In 1M Main gets bank RET and Sub the opposite bank. Bank
0 holds the even 2M words and bank 1 the odd words.

| 1M view | CPU window | Backing |
|---|---|---|
| Main packed | `$200000–$21FFFF` | Linear bytes within the Main bank |
| Main cell | `$220000–$23FFFF` | Cell order within the same bank. Cell offset 4 reaches packed offset `$100` |
| Sub packed | `$0C0000–$0DFFFF` | Linear bytes within the Sub bank |
| Sub dot | `$080000–$0BFFFF` | Even and odd addresses select the high and low nibbles of one packed byte |

`disasm.analyze` can decode the linear 2M view. For 1M packed, cell and
dot accesses, CDL v2 keeps the physical bytes without a linear logical
alias. The snapshot reports unmapped bytes. Analysis retains the raw code
and reports an `unsupported` region for each selected 1M opcode, even when
the capture also contains a 2M window over those bytes.

`memory.last_writer` reports the latest accepted write to the byte.
Its `nibbles` array gives the high and low writers separately. Each records
the source, instruction PC when known, logical address, physical offset,
mode, view, bank, priority bits, accepted bit mask, resulting packed byte
and clock domain and edge. Device addresses are physical. A null entry
means no retained writer for that pixel. Priority-rejected writes leave
the previous writer intact. The history covers contiguous observed
execution and resets on a timeline change or unobserved run. Query it
before resuming ordinary play after `cdl.stop`.

#### Neo Geo annotations

On AES, MVS and CD, `cpu.disassemble` and v1 `disasm.export` with
`format: "asm"` accept `neo_annotations: true`. For example:

```json
{"cpu":"m68k","address":"$122","count":8,"neo_annotations":true,"a5":"$108000"}
```

CPU rows gain an `annotations` array. Each entry identifies a `site`
(`instruction`, `memory` or `port`) and a numeric `address`. For Z80 ports
this is the immediate low byte only. An exact user symbol takes precedence
over a built-in BIOS, header or hardware name. A named entry has `name`
and `origin` (`user` or `builtin`). A scoped request checks user symbols
only inside its verified mapping and preserves the imported label's
`symbol_provenance` separately from the operand resolution. Memory symbols
never name I/O ports.

The optional unsigned 32-bit bases `a5` and `a6` (also `A5` and `A6`) apply
only to the 68000. Supplying a base enables annotations for that call and
resolves signed 16-bit displacements from that register, wrapping on the
24-bit bus. Such entries include
`base` and `resolution: "inferred"` even when no name is known. No live
register is consulted. Omit all three options for the original output.

The assembly listing appends comments to instructions, preserving physical
positions and unresolved PC-relative operands. After stop it uses the bytes,
board and flat sidecar names captured at stop. Bases can change between
exports. These display annotations never create observed accesses, graph
edges or labels in the v2 interchange.

#### Physical evidence (version 2)

Omit `version` or use `1` for the formats above. On a probe that supplies
[ADR-0085](../adr/0085-disassembly-interchange.md) freeze inputs, set
`version` to `2` on `cdl.get` or `cdl.export` for a
[CDL page](cdl-v2.schema.json), or on `disasm.export` for a
[graph page](disassembly-v2.schema.json). Unsupported probes return an
error. V2 defaults to JSON. The optional `mesen`, `bizhawk`, `layout`, `vasm`,
`asl`, `asm68k`, `gnu_as` and `sega2asm` exports are described below. V1 memory, offset,
length, gap and region options do not apply. The v1 configured range has no effect on v2.

A first request while logging freezes a view without stopping capture.
`cdl.stop` pins the final view before dropping the log. A failed freeze
leaves logging on. A read at the same cut with unchanged inputs keeps its
snapshot ID. A rejected request leaves the previous view and its cursors
intact. On a physical-only probe, `cdl.status` and `cdl.stop` report counts
per selected occurrence even without a v1 summary. V1 exports still require
v1 support. Later RAM edits, remaps and label changes leave a stopped
snapshot unchanged. Starting another capture, clearing, changing history,
replacing the session or revoking debugger access invalidates the view.

For example, to read at most 32 observed ranges overlapping bytes
[4095, 4097) of store 6 on producer 9, pass these arguments.

```json
{"version":2,"limit":32,"filter":{"producer":9,"store":6,"start":"4095","end":"4097"}}
```

All filters are optional and intersect. Use dictionary IDs from the
snapshot, or pass `cpu` outside the filter to select a CPU by debugger ID
or unique producer name. A generation and a paired byte window each
require a store. Write `generation`, `start` and `end` as canonical unsigned
decimal strings. The `evidence` filter accepts the schema's evidence names.
This initial graph has analysis revision zero, observed byte regions,
frozen byte values in hexadecimal in `text`, and no inferred edges.
Overlapping producers and roles remain separate. Check both loss lists
even on an empty page.

The MCP result includes `_meta["topemu/totals"]` for the full selection.
Each physical byte of an occurrence counts once, with code taking priority
over data. For JSON, `page.total` counts rows. While `page.next` is present, repeat
the selection with `cursor` set to `_meta["topemu/cursor"]` from the last
result. It carries the snapshot ID, schema, effective filter, next offset
and graph revision when applicable. Pagination uses only frozen data.
`limit` defaults to 256 rows and accepts 1 through 1024. Inline pages fit
256 KiB. On either export, `path` writes all selected rows from offset zero
(up to 64 MiB) independently of the inline page. The freeze accepts up to
1024 pinned images totaling 64 MiB and 32,768 physical labels of at most
256 UTF-8 bytes each, in addition to the ADR-0084 event bounds.

To read `topemu.cdl/2` and `topemu.disassembly/2` files in Ghidra or IDA, see
[Importing v2 evidence](disassembly-v2.md).

##### YM2610 sample reads

On Neo Geo AES, MVS and CD, `cdl.start` also records the sample bytes the
YM2610 fetched. `cdl.get` and `cdl.export` with `version: 2` return them as
`read` ranges after the CPU rows, one row for each contiguous run. A sample
that stops early covers only its played prefix, unlike the `requested` spans
of `ym2610.provenance`, and a loop covers its bytes once.

| Board | Producer | Store |
|---|---|---|
| AES, MVS | 2 (ADPCM-A) | V-ROM A of the active slot |
| AES, MVS | 3 (ADPCM-B) | V-ROM B, or V-ROM A when the cartridge shares it |
| CD | 4 (ADPCM-A) | 6 (PCM RAM), with the generation from `ngcd.overlays` |

Use `cdl.get {"version":2,"filter":{"producer":2}}` for one engine. A byte
window clips the ranges. These rows have no `logical` address. CD bytes whose
installation the capture did not see, and V-ROM too large to pin within
64 MiB, count as an `unavailable` loss. The capture keeps 2,048 separate runs.
Reads beyond that bound count as an `overflow` loss in bytes. A read past the
end of the region returns zero from no store. It has no range and is not a
loss. `observed.unbacked` in `ym2610.provenance` counts it. The disassembly
graph leaves sample reads out.

##### Observed transfers on the Mega Drive family and Neo Geo

Call `disasm.start {"edges":true}`, run or step the machine, then call
`disasm.stop` and `disasm.export {"version":2}`. The optional `cpu` selects
one processor. Capture defaults to off. To change it while logging, pass
`clear:true` to start a fresh log. Other systems reject `edges:true`.

Revision zero includes observed xrefs and decimal traversal counts. The
68000 and Z80 supply the committed action and the destination must consume
an opcode before the edge appears. A breakpoint before that opcode leaves
the transfer pending. A stop that retains the target tick already includes
the transfer. Jumps appear as `branch`, calls and handler entries as `call`,
and returns as `return`. Use `filter: {"evidence":"observed"}` after
`disasm.analyze {"version":2}` to exclude static discoveries.

The recorder keeps 256 distinct transitions in insertion order. Repeated
visits increment the resident count. Eviction or capture overflow adds an
`overflow` loss, and missing provenance adds an `unmapped` loss. Check
`snapshot.losses` before treating counts as complete. Edge capture shares
the physical evidence budget with the CDL. If either endpoint’s image is
unavailable, the export omits the link and records an `unavailable` loss.

Mega CD, cartridge 32X and Exact 32X CD share the physical CDL journal.
With edges enabled, the journal holds 20,480 byte records across all producers.
Each consumed byte of a transfer must still match its pinned image, including
Z80 prefixes and 68000 extension words. A transfer can still use a verified
whole-store snapshot after the sparse history fills. This does not restore
a missing overlay generation. Split Word RAM retains physical
offsets without inventing a linear alias.

- Main and Sub 68000 record `JMP` and `JSR`, including indirect forms. The
  Z80 records `JP (HL)`, `JP (IX)` and `JP (IY)`. Both CPU families also
  report committed calls, returns (`RTS`, `RTE`, `RET`), interrupts and
  exception entries where applicable.
- Each SH-2 records indirect jumps (`JMP`, `BRAF`), calls (`JSR`, `BSRF`) and
  returns (`RTS`, `RTE`) from the branch instruction to the destination
  consumed after the slot. A fault or interrupt before that consumption
  cancels the link. Boot ROM and cache data array locations stay private
  to each SH-2.

To conserve the 256-edge FIFO, the recorder leaves direct and relative
branch discovery (`BRA`, `BSR`, `Bcc`, `BT`/`BF`, `JP nn`, `JR`) to static
analysis. `disasm.analyze` resolves those targets on the 68000 and Z80, and
with `version: 2` on the SH-2.
A committed 68000 `BSR` still appears as a stack call.

On stand-alone Mega Drive, cartridge offsets follow the actual fetch through SSF2 and
Z80 bank windows. For aggregate transfer links, a write to a 256-byte page
already executed in Work RAM or Sound RAM invalidates that store’s earlier
image. The sparse installation history remains available separately.

On Neo Geo AES, MVS and CD, each endpoint uses its own opcode fetch.
The 68000 records `JMP` and `JSR` (including indexed addressing), returns
and vector entries. The Z80 records `JP (HL)`, `JP (IX)`, `JP (IY)`, taken
calls, restarts, returns and interrupt entries. The logical mapping revisions
on an aggregate come from its most recent traversal.

- AES and MVS use the physical CDL stores, including P ROM bank and protection
  mappings, vector overlays, BIOS, RAM, M1 and SM1 windows. Remapping a window
  leaves the earlier physical offsets intact.
- CD links carry separate Program RAM and Z80 RAM installation generations.
  Match each endpoint’s store and generation against `ngcd.overlays`. Even
  identical bytes installed again can produce a new link. BIOS uses generation 0.
- The physical log retains a bounded prefix. After it fills, start a new
  capture with `clear:true` to observe later execution.

##### Bounded worklist analysis (`disasm.analyze`)

`disasm.analyze` runs a deterministic, bounded static worklist pass (currently
68000 and Z80, plus SH-2 with `version: 2` only) seeded from observed
executed instructions and optional explicit `entry_points`, without
advancing machine time. Observed claims and observed
control-flow edges are never overwritten or downgraded; explicit caller seeds
carry `evidence: "user"`, and statically discovered instructions, data targets
and ordinary xrefs carry `evidence: "static_reachable"`. Only observed
transitions can carry `hits`.

On 68000, a mask or unsigned compare and bounds check can establish a
finite index range. Analysis follows scaled executable stubs, signed word
or long offsets loaded before an indexed jump, and long pointers loaded
before an indirect jump or call. A bare indexed jump proves no pointer
layout. Each recovered table entry is a `table` region. An exact callee
sequence of `ADDQ.L #even,(SP)` followed by `RTS` identifies inline `data`
and moves the call's fallthrough past it. These regions and their references
carry `table_candidate`. Explicit and observed code claims survive conflicts.

An immediate or LEA-derived long pointer stored in an object slot and
reloaded for `JMP` or `JSR` yields a `pointer` xref from the installation
and a `callback` xref from dispatch, both `callback_candidate`. Tracking
stays within a contiguous path and mapping window. Unknown clobbers
invalidate the match. The probe analyzer can also use retained transitions
to corroborate separate paths or individual unbounded entries with observed
reads. MCP's frozen cut supplies no transition log.

On Z80, a contiguous mask or `CP n` followed by `JR NC`, `JP NC` or
`RET NC` bounds a scaled index. A jump to a verified two-, three- or
four-byte `JR`, `JP` or `CALL` slot selects executable code. Two adjacent
byte loads through HL, IX or IY can instead form a little-endian pointer
for an indirect jump or a `PUSH` and `RET`. Only pointer words are marked
as `table` regions. Candidate read and transfer xrefs originate at the
load and dispatch instructions. A short CALL or RST helper that pops and
indexes the saved PC consumes an inline table, so analysis omits the
usual call fallthrough. The helper check examines at most 16 instructions,
including an optional initial JP trampoline.

On SH-2, the instruction after a delayed branch belongs to that branch. It
is linked from the branch, and only a call or a conditional branch goes on
past it. An illegal slot ends the path. `MOV.L`, `MOV.W` and `MOVA` literals
resolve `JMP`, `JSR`, `BRAF` and `BSRF` within one contiguous path, until
another instruction writes the register. An indexed `MOV.B`, `MOV.W` or
`MOV.L` from a constant table address feeds the same four instructions as a
jump table. A mask, or `CMP/HI`, `HS`, `GT` or `GE` with its conditional
branch, bounds the table. A signed bound does not cover an index that was
extended or shifted left. Without either, a word or long table that ends
exactly at its first destination is accepted, with an ambiguous extent.
`table_candidate` marks these links, and an observed link to the same
destination stays `observed`. `TRAPA` is not followed.

Without a static bound, the probe requires a matching observed transfer
for each slot and a full observed read for each pointer. Such a prefix
still reports an ambiguous extent. A frozen MCP snapshot carries observed
transfers on the Mega Drive family and Neo Geo. Elsewhere there is no
transfer log, and observed destinations alone cannot extend a table.

The v2 analysis summary counts emitted `stats.table_entries`, distinct
sites with candidate control transfers in `stats.table_dispatches`,
`stats.inline_data_regions` and `stats.callback_dispatches`. Unresolved
indexes and slots report `ambiguous` losses. Table expansion inspects at
most 256 entries per dispatch and at most `max_xrefs` entries per analysis.
Exhaustion reports an xref budget loss, including when every entry up to
the cap was corroborated but the table extent is unknown.

Both versions enforce explicit caps and report truncation via `truncated`,
`budget_exceeded` (`instructions`, `regions`, `xrefs`, `worklist`), `stats`,
and ADR-0085 `losses`:

- `max_instructions`: 1–65,536 (default 4,096)
- `max_regions`: 1–65,536 (default 8,192)
- `max_xrefs`: 1–131,072 (default 16,384)
- `max_worklist`: 1–65,536 (default 8,192)

With `version: 2`, `disasm.analyze` operates exclusively on the frozen ADR-0085
snapshot (refusing `memory`, `start` and `end`). Optional `filter` and `cpu`
scope which observed roots seed traversal while keeping all observed snapshot
facts intact. Optional `windows` (`producer`, `store`, `generation`,
`logical_start`, `logical_end`, `physical_start`, optional `mapping_revision`)
declare explicit linear mapping windows; flat unbanked mappings agreed upon by
observed instructions are synthesized automatically when omitted. A window
without `mapping_revision` does not replace a synthesized one, so an entry point
in both needs `logical` and `mapping_revision`, or the loss is `ambiguous`. On
MD-family boards a window can also map one retained installation of
`mcd.overlays`, and must stay inside its bytes. The same limit applies to an
entry point there.
A static branch that leaves its installation is not
followed into another one, and reports an `unmapped` loss. Optional
`entry_points` take `{producer, store, generation, offset, logical?, mapping_revision?}`.
Each successful run advances `analysis_revision` monotonically (starting at 1),
invalidates earlier `disasm.export` cursors while leaving `cdl.get` and
`cdl.export` unchanged, and updates the graph served and paged by
`disasm.export {"version": 2}`.

With `version: 1` (the default), `disasm.analyze` keeps the v1 status fields
(`running`, `code_bytes`, `data_bytes`, `recorded_items`, `memories`) alongside
the bounded analysis result (`analyzed`, `cpu`, `isa`, `stats`, `totals`,
`truncated`, `budget_exceeded`, `regions`, `xrefs`, `losses`). It accepts
optional `cpu`, `memory`, `start`, `end`, and an array of address
`entry_points`, and refuses v2-only `filter` and `windows`. Unsupported ISAs
return `analyzed: false` with an `unsupported` loss. V1 `disasm.export` remains
unchanged.

##### 32X vector roots

On a 32X cartridge and on 32X CD, `disasm.analyze {"version":2}` adds a `mars`
object to the summary. `cpus` lists the producer and live `vbr` of the master
and slave SH-2 at the frozen cut. `roots` lists the entries found in their
vector slots, each with a `name`, the logical address of its `slot` and a
physical `site`. The worklist tags them `static_reachable`.

- The power-on and manual reset entries come from addresses 0 and 8. The
  illegal instruction, illegal slot, address error, NMI, user break, PWM,
  command, H, V and VRES handlers come from `VBR + 4 * vector`.
- A slot can be stale or hold code. An entry that is odd, unmapped, inside a
  slot already read, also through a mirror of it, or not a defined opcode is
  skipped. `TRAPA` and on-chip peripheral vectors depend on run-time values
  and are not read.
- Boot ROM, SDRAM and the selected cartridge banks are mapped for both CPUs,
  cached and cache-through, at the snapshot's `mapping_revision`. A caller
  window that overlaps one replaces it. Omitting `mapping_revision` means the
  snapshot's, and a window with another revision replaces nothing. Bytes
  come from the store, not from the CPU's cache. SDRAM mirrors,
  frame buffers and the cache data array need an explicit window or an observed fetch.
- An SH-2 entry point without `logical` uses the first caller window that
  holds its offset, or else the lowest cached address.
- The physical seed filter also applies to `roots`.

##### Neo Geo board analysis

On AES, MVS and Neo Geo CD, `disasm.analyze {"version":2}` adds a
`neogeo` object to the summary. Start with `disasm.start {"edges":true}`,
run the workload, then call `disasm.stop` and analyze the frozen cut.
Enable `memory.track_writers` before running to include physical video
writes. Edge recording is optional. Repeating analysis reads the same
snapshot, including its selected banks, even after the machine advances.

- `board` is `aes`, `mvs` or `cd`. Each `roots` entry identifies a
  `site` by producer, logical PC, physical store, generation and offset.
  Cartridge candidates include mapped 68000 vector targets in P or BIOS
  (including BIOS mirrors and excluding the stack word), the four absolute
  jump slots under a `NEO-GEO` signature, the security pointer, and Z80
  reset, RST and NMI addresses.
  The eye-catcher fields select a mode and bank. They supply no code PC.
  Missing, odd or truncated 68000 targets are skipped. The worklist tags
  board discoveries `static_reachable`. On CD only consumed opcodes seed
  Program RAM and Z80 RAM. A decode stops at the installation boundary,
  including when another generation supplies the adjacent byte.
  An explicit entry point with a logical address and mapping revision
  can establish a flat mapping in a complete image. Existing windows
  bound that mapping. Sparse CD installations never expand this way.
- `mmio` groups accesses by producer and register. `direction` is
  `read`, `write` or `read/write`. `site_count` counts distinct site,
  canonical address and evidence combinations, independent of loop hits.
  Each entry in `sites` has its own direction. An `observed` entry comes
  from a successful bus cycle. A `static_candidate` comes from a complete
  decoded operand, even when execution of the opcode is known. Unavailable
  PCs are null and missing mappings omit physical fields. A word read of
  P1 includes `REG_DIPSW` only on MVS. The 68000 `REG_SOUND` row at
  `$320000` groups command writes and reply reads. Z80 port `$00` reads
  appear under `SOUND_COMMAND` and port `$0C` writes under `SOUND_REPLY`.
  Z80 reads of ports 08–0B select M1
  banks only on cartridges. Writing 08 enables NMI.
- `asset_links` includes command writes to `REG_SOUND`, video and YM2610
  register references, M1 bank reads and retained CD installations with
  their writer, destination generation and available source span. A CD
  `request_label` identifies a witnessed BIOS request for that installation.
  It does not verify the file contents or label a later replacement. Immediate
  command candidates carry the literal byte. A register access alone
  cannot establish a particular tile or sample. Physical video rows carry
  the word index, lanes, palette bank or sprite/FIX map classification
  and optional DMA beat. `video` reports the writer history's own start,
  matched count and losses, or null when unavailable. The matched count
  and inline limit apply after physical filtering across all retained
  writes. The dropped count covers the entire writer history.

The physical seed filter also scopes the supplement. CD installation
records use the destination for store and generation filtering. Root rows,
MMIO site rows and asset links each have a 256-row inline limit. Check
`neogeo.truncated` and `neogeo.omitted` separately from graph budgets
and snapshot losses. If frozen labels exceed 32,768 bindings, `cdl.stop`
reports `omitted_labels` and the snapshot records an `overflow` loss in
units of `label`. The session's imported symbols remain intact.

##### Mesen-style `CDLv2` file

`topemu.cdl/2` is the lossless export. For tools that read Mesen's code and
data logs, `cdl.export` can also project the same frozen view:

```json
{"version":2,"format":"mesen","filter":{"store":2},"path":"/tmp/game.cdl"}
```

`path` receives `CDLv2`, a little-endian CRC-32 and one flag byte per stored
byte: 1 for executed, 2 for read as data, 3 for both. Without `path` the call
only returns the report. `limit` and `cursor` do not apply.

Selected stores follow each other in ID order, and the images of one store
share its bytes. `layout` in the report gives each store's offset after the
nine-byte header. The CRC covers the highest selected generation of each
store. A reader that checks it against a ROM accepts the file only if the
selection holds exactly the bytes that reader checksums, so normally filter
by the ROM's store. Other filters limit the flags, not the file length.

The result has the schema `topemu.cdl-mesen/1`. Capture losses, such as
overflowed and unmapped fragments, stay in `snapshot.losses`. `losses` counts
what this file format cannot say. A missing entry means none.

| `detail` | `unit` | Count |
| --- | --- | --- |
| `generation` | `image` | Images beyond the first merged into a store |
| `logical` | `claim` | Claims whose bus address and mapping revision are dropped |
| `modified_code` | `byte` | Bytes written after they ran |
| `observations` | `observation` | Retained byte observations, reduced to presence |
| `operand` | `byte` | Operand bytes no longer distinct from opcodes |
| `producer` | `claim` | Claims whose producer is dropped |
| `shared_producers` | `byte` | Bytes that more than one producer touched |
| `store` | `store` | Stores in the file, which does not name them |
| `store_image` | `store` | Selected stores left out because no image is pinned |
| `unmarked` | `byte` | Touched bytes with flag 0, because they were only written |
| `write` | `byte` | Written bytes. The format has no write flag |

A claim is one producer's use of one byte through one mapping. `never_set`
lists the format's flags that the log cannot supply: jump targets, subroutine
entries and the system-specific bits, such as the SNES register widths.

These exports hold bytes and code from the game. Do not commit or publish them.

##### BizHawk GEN file

Use `cdl.export` during logging or after `cdl.stop` on standalone Mega Drive
(including SVP cartridges), cartridge 32X, or a Mode 1 cartridge on Mega CD
or Exact 32X CD. Omit `path` for the report alone. As with Mesen, the file is a single selection without pagination.

```json
{"version":2,"format":"bizhawk","path":"/tmp/game.cdl"}
```

`topemu.cdl-bizhawk/1` describes a `BIZHAWK-CDL-2` file with subtype `GEN`.
Filters limit marks while keeping the full block layout. Each `layout.offset`
is the absolute file offset of the first flag byte. Blocks are `MD CART`
(store 2), `68K RAM` (3), `Z80 RAM` (4) and optional `SRAM` (8). SRAM covers
the decoded 8 KiB pages. Multiply a chip offset by `stride` (2 on a single
lane) for the corresponding flag index. Ambiguous save wiring, missing
required domains and files over 64 MiB are refused before writing.

| Hex bit | Meaning |
| --- | --- |
| 01 | 68000 instruction byte, including operands |
| 04 | 68000 data read |
| 08 | Z80 first instruction byte |
| 10 | Z80 subsequent instruction byte |
| 20 | Z80 data read |
| 40 | VDP bus DMA source byte |

The writer ORs flags for the same byte. Writes and modified code have no
wire bits. `losses` counts them, unmarked claims, collapsed 68000 operands,
lost mapping and observation detail, merged generations, unsupported stores
and unsupported producers such as the SH-2s. Selecting an unsupported store
explicitly fails. A 32X projection covers the shared GEN domains only.

Standalone MD freezes per-CPU coverage planes without image generations.
Its GEN snapshot is separate from the optional `disasm.start` edge snapshot, so
exporting coverage leaves graph cursors intact. Generation filters require
pinned images and are unavailable on standalone GEN exports.
To include DMA, enable `provenance.control` before `cdl.start`.
Only retained bus source lanes sampled since start or clear count. Internal
VDP copy and fill have no GEN source. `snapshot.losses` reports unavailable
DMA capture, ring loss, unmapped sources and cartridge overflow. Ring loss
counts cover the current provenance segment, which can predate logging.
During logging, debugger edits and observation gaps reset cartridge history
while retaining RAM coverage. `snapshot.losses` counts these resets as
`cartridge_discontinuity` events until the next clear or fresh capture.
After a reset, cartridge flags cover only the period since the last reset.
Expansion captures report unavailable VDP bus DMA in `losses`. SH-2 DMAC
and DREQ records have no GEN flag. Mega CD and Exact 32X CD export only
the shared Mega Drive domains. The sub 68000, SH-2s, CD devices and
expansion stores have no GEN roles. A disc-only capture lacks the required
cartridge block.

##### Immutable source layout (`topemu.layout/1`)

For deterministic, byte-exact reassembly profiles (`vasm`, `asl`, `asm68k`,
`gnu_as`), `disasm.export` also accepts `format: "layout"` with `version: 2`:

```json
{"version":2,"format":"layout","filter":{"store":6},"limit":64,"path":"/tmp/layout.json"}
```

This partitions the entire selected frozen store image `[0, byte_len)` into
contiguous, non-overlapping, gapless spans (`code`, `typed_data`, `data`,
`raw_fallback`, and `padding`). Untouched bytes become `raw_fallback` with
provenance `unknown`; executed bytes become `code` (`observed`); read/written
data bytes become `data` (`observed`). Frozen physical labels attach at their
exact byte offset with provenance `unknown` because `EvidenceCut` does not
distinguish symbol origins. Each span and the whole image carry lowercase
SHA-256 and IEEE CRC-32 digests, and wide integers serialize as canonical
unsigned decimal strings.

Only the `store`, `generation` and `producer` filters (or the top-level `cpu`
argument in place of `producer`) apply because a layout covers a full image or a
single RAM installation of Neo Geo CD or the Mega Drive family, as described
below. Inline responses paginate with `limit`
(1–1024, default 256) and `cursor` within the 256 KiB budget; `path` writes the
full canonical `topemu.layout/1` manifest (up to 64 MiB). When multiple frozen
images exist, specify `filter.store` (and `filter.generation` if needed).

##### Mega Drive family source units

`layout`, `vasm`, `asl`, `asm68k` and `gnu_as` share these units on Mega Drive, SVP
cartridges, Mega CD, 32X and Exact 32X CD. Select a store from the snapshot:

| Store | Unit | Source dialects |
|---|---|---|
| 2 | Cartridge program, linear or banked | 68000, and SH-2 on 32X |
| 3 | Work RAM | 68000 |
| 4 | Sound RAM with the Z80 driver | Z80 |
| 9, 10 | Mega CD BIOS and Sub PRG RAM (with or without a 32X) | 68000 |
| 14 | Mega CD physical Word RAM | 68000 |
| 9 (32X), 15 (32X CD) | 32X SDRAM | SH-2 |
| 14, 15 (32X), 20, 21 (32X CD) | Master and Slave SH-2 boot ROM | SH-2 |

Store numbers depend on the machine, so check the names in the snapshot.

With only `store`, the unit is the whole image at the cut. Add a `generation`
from `mcd.overlays` to export the bytes of that installation alone,
superseded bytes included. An installation holds one bus beat, so it is often
a single instruction or operand. Its unit starts at offset zero.

- Offsets are physical. ROM banks and RAM mirrors appear once, and each
  observed mapping gets a label such as `MAIN_PC_080000` at its first
  instruction. A unit has at most 64 of these labels. An installation also
  has a label such as `WORK_RAM_G1048577_000200`.
- `code` spans hold whole observed instructions at consecutive PCs. Bytes
  executed at two different addresses, by two CPUs, or through a split, cell
  or dot view of Word RAM become `raw_fallback`, as does code without a complete
  observed instruction. A whole RAM image takes its code only from
  installations whose bytes are still live. Check `evicted`, `dropped` and
  `lost_continuity` in `mcd.overlays`. The code of an evicted installation is
  not proven, and after a loss no installation is provably live. The whole RAM
  image then has no code, so capture a shorter run or select a `generation`.
- Reads and writes of an executed byte, such as an upload or a checksum loop,
  do not turn it into data.
- Vector names appear in the cartridge, BIOS and Sub PRG units, except where
  the program placed code over unused vectors. Hardware port names appear in
  comments at the instruction that uses the address.
- Imported names keep their origin and provenance. A name is omitted if its
  CPU only ran the byte at another address. An installation shows only names
  that agree with its own execution. One byte shows up to 32 imported names.
  A comment in the first span counts names left out by a limit. Loading or
  clearing names invalidates pagination cursors.
- Dense names split a span before it exceeds 256 labels.
- The Master and Slave SH-2 are two producers. Their labels look like
  `MASTER_PC_000008` and `SLAVE_PC_26000200`, with the address that the CPU
  used. To keep the code of one CPU, put `producer` inside `filter`, as in
  `"filter":{"store":14,"producer":3}`, or pass `cpu` as a top-level argument
  beside it, as in `"cpu":"sh2-master","filter":{"store":14}`. A `cpu` key
  inside `filter` is rejected. A byte that both ran is still `raw_fallback`.
- The cached and cache-through views of SDRAM (`$06000000` and `$26000000`)
  and of the cartridge (`$02000000` and `$22000000`) are two addresses of the
  same bytes. Code run through one view has that address. Code run through
  both is `raw_fallback`.
- Code of the SVP's SSP1601 keeps its span kind and producer where it ran at
  one address. No dialect decodes it.
- A dialect writes the code of every other processor as literal data with an
  `unmatched_producer` loss.

##### Mega Drive starter project for `sega2asm`

On a stand-alone Mega Drive, call `disasm.start {"edges":true}`. To include
VDP asset annotations, also call `provenance.control {"action":"enable"}`
before running the cartridge. Run or step, then call `disasm.stop` to freeze
the cartridge and any retained DMA history together. Optionally run
`disasm.analyze {"version":2}` for static code and jump-table candidates.
The following `disasm.export` request writes the project to disk.

```json
{"version":2,"format":"sega2asm","path":"/tmp/project.yaml"}
```

The `topemu.sega2asm/1` response reports the snapshot, analysis revision,
producer, store, generation, YAML byte count and `dma_available`. Omit `path`
to receive the complete `yaml` string inline (256 KiB response limit).
A file can hold up to 64 MiB. The project always covers the entire physical
cartridge for the main 68000. Only matching CPU, producer, store and generation
selectors apply. Omit `limit`, `cursor` and `dialect`.

Place the matching normalized big-endian image beside the YAML as
`cartridge.bin` or change `options.target_path`. Check the region (mixed or
unknown territory defaults to NTSC), then run `sega2asm --dry-run project.yaml`.
The exporter writes no ROM or extracted files.

- The first 512 bytes form the header. Vector comments show bus addresses.
  Segment bounds are half-open file offsets. Code hint offsets are relative
  to their segment. Frozen names appear in escaped comments, with safe,
  address-prefixed labels at known code starts. Native flat names require an
  unambiguous observed mapping at a main CPU fragment start.
- Aligned 68000 code takes precedence over binary data. Comments identify
  overlaps, inferred code, function candidates and analysis losses. Data,
  jump tables, unaligned code and gaps stay binary for manual refinement.
- Only committed DMA bytes sourced directly from the cartridge receive
  palette, plane, window, sprite, scroll or tile annotations. These roles
  can overlap. DMA comments pair each physical source byte with its destination.
  A tile candidate alone does not establish a graphics format.
  Comments report missing history, ring losses and omitted transfers,
  including Work RAM staging with no proven cartridge origin.

##### Byte-exact vasm source (`topemu.vasm/1`)

Use `disasm.export` with `version: 2`, `format: "vasm"` and one explicit
`dialect`. The selection rules, store identity, digests and placement totals
are the same as for `layout`. To get the matching manifest, export `layout`
from the same frozen cut with the same filter and omit `dialect`.

```json
{"version":2,"format":"vasm","dialect":"vasmm68k_mot","filter":{"store":1},"path":"/tmp/main.s"}
{"version":2,"format":"vasm","dialect":"vasmz80_std","filter":{"store":2},"limit":64,"path":"/tmp/sound.s"}
```

On Neo Geo AES/MVS, select one normalized P or M1 store from the snapshot
(slot 0 uses 256 and 257). P is already in big-endian CPU order after the
loader's word swap. Fixed and banked windows share one physical output.
Labels mark captured selectors and logical window starts without duplicating
mirrors or adding gaps. Built-in register and port names appear in comments.

On Neo Geo CD, select **both** the store and the decimal generation from
`ngcd.overlays` in the same cut. Store 2 uses `vasmm68k_mot` for Program RAM
and store 8 uses `vasmz80_std` for Z80 RAM. This example selects generation 4.

```json
{"version":2,"format":"vasm","dialect":"vasmm68k_mot","filter":{"store":2,"generation":"4"}}
```

The matching layout and source cover exactly that installation, including
superseded bytes. Offsets start at zero within the unit. The generation
label and manifest `logical_start` preserve the RAM address. The SHA-256
matches the overlay record. Modified, overlapping or incomplete instructions
stay literal, even if a neighboring generation would complete the opcode.

Assemble a complete source file with vasm (tested with 2.0f). Compare the
binary length, SHA-256 and CRC-32 with the manifest for that store.

```sh
vasmm68k_mot -m68000 -Fbin -o /tmp/main.bin /tmp/main.s
vasmz80_std -Fbin -o /tmp/sound.bin /tmp/sound.s
```

Both dialects start at physical byte zero. Listing comments use physical
offsets as PCs with the decoder's address wrap. Labels have a unique
address and alias prefix followed by up to 48 sanitized name characters.
Only complete fixed opcodes are emitted as mnemonics (68000 `reset`, `nop`,
`rte`, `rts`, `trapv`, `rtr`, and Z80 `nop`, `halt`, `ret`, `di`, `ei`).

- `vasmm68k_mot` uses `org 0` and `dc.b`. The renderer also supports `dc.w`
  and `dc.l` for intact, even-addressed big-endian typed data.
- `vasmz80_std` uses `.org 0` and defines `db` as a macro over the standard
  syntax module's `.byte`. This preserves every prefix and operand byte.

Branches, immediates, displacements, aliases and other unverified encodings
use literal bytes with the decoded text in a comment. Odd 68000 placements,
interior annotations, incomplete instructions and shared or mismatched
producers also force literal output. Each page reports these fallbacks and
unclassified bytes in `losses` with a `reason`, manifest `span` index and
physical `[start,end)` range. These notes describe lost instruction syntax.
All original bytes, including padding, remain in the output.

Concatenate `source` strings verbatim in cursor order. Only the first page
includes the origin and any macro definitions. `limit` counts rows (one
instruction or up to 16 literal bytes), with the same 1–1024 range, default
256 and 256 KiB response budget as layout. For vasm, `page.offset`,
`page.next` and `page.total` count **physical bytes**. Keep the dialect and
filter unchanged when resuming. `path` writes the complete assembly source
from byte zero even on a later page, up to 64 MiB. No assembler runs on
the server. Keep source and binaries private like the original image.

##### Byte-exact Macro Assembler AS source (`topemu.asl/1`)

`format: "asl"` writes the same units for
[Macro Assembler AS](http://john.ccac.rwth-aachen.de:8000/as/). Choose
`asl_68000` or `asl_z80` as the `dialect`. Selection, digests, losses, paging,
`path` and the size limits are the same as for vasm, plus the 64 KiB limit of
`asl_z80` below.

```json
{"version":2,"format":"asl","dialect":"asl_68000","filter":{"store":2},"path":"/tmp/main.s"}
{"version":2,"format":"asl","dialect":"asl_z80","filter":{"store":4},"path":"/tmp/sound.s"}
{"version":2,"format":"asl","dialect":"asl_68000","filter":{"store":3,"generation":"1048577"}}
```

Assemble a complete source file, then compare the binary with the manifest
of the same unit (tested with AS 1.42 Beta, build 318):

```sh
asl -q -o /tmp/main.p /tmp/main.s && p2bin -q /tmp/main.p /tmp/main.bin
asl -q -o /tmp/sound.p /tmp/sound.s && p2bin -q /tmp/sound.p /tmp/sound.bin
```

- `asl_68000` starts with `cpu 68000`, `supmode on`, `padding off` and
  `org 0`. Literal code uses `dc.w` at even offsets and `dc.b` elsewhere.
- `asl_z80` starts with `cpu z80` and `org 0`. Literal bytes use `db` and
  numbers have the form `01Fh`. A unit can hold at most 64 KiB, the address
  space of the target. Larger stores are refused.

Unlike the vasm dialects, these write mnemonics wherever AS assembles them to
the captured bytes. The checks that vasm code goes through come first: an
interior label or comment, the alignment and the producer can still make an
instruction literal, each with its own loss. Encodings that AS would change
also stay literal, with the text in a comment and an `unverified_encoding`
loss:

- PC-relative operands, `JR` and `DJNZ`, because AS picks the branch size and
  the source starts at offset zero, not at the PC.
- 68000 zero displacements, set bits that the CPU ignores in an index
  extension or a byte immediate, and `MOVEM` without registers.
- Z80 `SLL`, redundant prefixes, `ED` aliases and the undocumented halves of
  `IX` and `IY`.

##### Byte-exact ASM68K source (`topemu.asm68k/1`)

`format: "asm68k"` writes the 68000 units for ASM68K, the assembler of the
Psy-Q kits, and for the compatible
[`clownassembler`](https://github.com/Clownacy/clownassembler). The only
`dialect` is `asm68k_68000`. Selection, digests, losses, paging, `path` and the
size limits are the same as for vasm.

```json
{"version":2,"format":"asm68k","dialect":"asm68k_68000","filter":{"store":2},"path":"/tmp/main.s"}
{"version":2,"format":"asm68k","dialect":"asm68k_68000","filter":{"store":3,"generation":"1048577"}}
```

Assemble a complete source file, then compare the binary with the manifest of
the same unit. The second command is the ASM68K form:

```sh
clownassembler -w -i /tmp/main.s -o /tmp/main.bin
asm68k /p main.s,main.bin
```

The profile was tested with `clownassembler` 2.0 (commit `9db921d38f89`), one
opcode word at a time. The original `ASM68K.EXE` has not been run. Its options
and syntax come from the manual, so the digest check matters most there.

The source starts with `opt ae-,op-,os-,ow-,oz-,oaq-,osq-,omq-` and `org 0`.
`ae-` stops the assembler from inserting a byte before word data at an odd
offset. The others turn off every optimization that could shorten an
instruction. `clownassembler` has no optimization for six of them (all but `ae`
and `oz`) and warns that it does not recognise the option. The output is not
affected, and `-w` hides the warnings.

Literal code uses `dc.w` for complete, aligned words. A fragment with an odd
length or at an odd offset uses `dc.b`. Intact typed data uses `dc.w` and `dc.l`. Mnemonics follow the same checks as in the AS profile,
with displacements written as `4(A0)` and `-2(A0,D1.W)`. An encoding that would
change stays literal, with the listing text in a comment and an
`unverified_encoding` loss:

- PC-relative operands and branches of any size, since the source starts at
  offset zero, not at the PC.
- Zero displacements such as `0(A0)`. The form with an index is kept.
- Set bits that the CPU ignores in an index extension or in the high byte of a
  byte immediate, and `MOVEM` without registers.
- `ADD`, `SUB`, `AND`, `OR` and `CMP` with an immediate source and a data
  register destination, which assemble to `ADDI`, `SUBI`, `ANDI`, `ORI` and
  `CMPI`.
- Static bit numbers above 31 for a data register or above 7 for memory.

Code that a Z80, SH-2 or SSP1601 ran is never decoded as 68000 code. It stays
literal with an `unmatched_producer` loss.

##### Byte-exact GNU `as` source (`topemu.gnu_as/1`)

`format: "gnu_as"` writes the same units for
[GNU Binutils](https://sourceware.org/binutils/docs/as/). Selection, digests,
losses, paging, `path` and the size limits are the same as for vasm. Choose the
`dialect` by processor:

- `m68k_elf_as` is the 68000, for `m68k-elf-as` or another ELF target such as
  `m68k-linux-gnu-as`.
- `sh_elf_as` is the big-endian SH-2 of the 32X, for `sh-elf-as`.

```json
{"version":2,"format":"gnu_as","dialect":"m68k_elf_as","filter":{"store":2},"path":"/tmp/main.s"}
{"version":2,"format":"gnu_as","dialect":"m68k_elf_as","filter":{"store":3,"generation":"1048577"}}
{"version":2,"format":"gnu_as","dialect":"sh_elf_as","filter":{"store":14},"path":"/tmp/master.s"}
{"version":2,"format":"gnu_as","dialect":"sh_elf_as","filter":{"store":2,"producer":4}}
```

Assemble a complete source file, then compare the binary with the manifest
of the same unit (68000 tested with Binutils 2.44 and 2.47, SH-2 with 2.44):

```sh
m68k-elf-as -m68000 -o /tmp/main.o /tmp/main.s
m68k-elf-objcopy -O binary /tmp/main.o /tmp/main.bin
sh-elf-as -big -isa=sh2 -o /tmp/master.o /tmp/master.s
sh-elf-objcopy -O binary /tmp/master.o /tmp/master.bin
```

- The source starts with `.arch 68000` or `.big`, then `.text` and `.org 0`. No
  statement refers to a symbol, so no linker is needed.
- 68000 instructions are lower case, as in `move.w 0x00A11100:l,%d0`.
  Registers have the `%` prefix, numbers start with `0x`, and an absolute
  address ends in `:w` or `:l`. Comments start with `|`.
- SH-2 instructions look like `mov.w r0,@(2,r1)`, with decimal immediates and
  displacements in bytes. Comments start with `!`.
- Words use `.word` and longs `.long`, or `.uaword` and `.ualong` in
  `sh_elf_as`. `sh-elf-as` rejects a misaligned `.long`, and pads the end of a
  unit that contains `.word` or `.long`.
- Literal code uses words when the fragment has an even length and offset, and
  `.byte` otherwise. Typed data uses words and longs where every value is
  complete and at an even offset, and `.byte` elsewhere.

The checks that vasm code goes through come first. An encoding that is not
proven to survive the assembler then stays literal, with the text in a comment
and an `unverified_encoding` loss.

GNU `as` would relax, rewrite or reject these 68000 encodings:

- Branches and other PC-relative operands, zero displacements such as
  `(0,A0)`, set bits that the CPU ignores in an index extension or a byte
  immediate, and `MOVEM` without registers.
- `ADD`, `SUB`, `CMP`, `AND` and `OR` of an immediate to a data register, which
  become `ADDI`, `SUBI`, `CMPI`, `ANDI` and `ORI`.
- `MOVE.L` of an immediate from -128 to 127 to a data register, which becomes
  `MOVEQ`.

These SH-2 encodings stay literal:

- `MOV.W` and `MOV.L` from `@(disp,PC)`, `MOVA`, `BT`, `BF`, `BT/S`, `BF/S`,
  `BRA` and `BSR`. They hold a distance from the PC, and the source starts at
  offset zero, not at the PC.
- Opcodes that the SH-2 does not define, including those of later SH
  processors. Their comment shows `.word` and the value.

Every other SH-2 opcode is spelled out, `BRAF` and `BSRF` included.

`m68k_elf_as` writes SH-2 code as literal data and `sh_elf_as` does the same
with 68000 code. Both do so with the Z80 and the SSP1601. Each of these spans
has an `unmatched_producer` loss.

### Movies

A `.topmovie` file is a recorded play session: the start, every input and
hashes of the machine along the way ([ADR-0042](../adr/0042-movie-container.md)).
It holds no game. These tools record one, and open one as a session, so a bug
that somebody recorded can be debugged at the field where it shows.

1. `movie.inspect` with `path` runs nothing. It reports the system, the digests
   and names of media and firmware, the start, the length in fields, the
   anchors and the edits of a debugger (`taint`). `replay.mediaFiles` lists the
   files to pass, and `replay.supported` says whether this server knows the
   system. `movie.open` then compares the files and the version of the machine.
2. `movie.open` with `path` and `media`, the game files in the order of
   `replay.mediaFiles`. The same file in two consoles is given once. A Neo Geo
   takes one file for each slot with a cartridge: a `.neo` file, a prepared
   image or the zip of a set. The list names it by its first region, such as
   `slot1.p`. An Arcade game takes its set alone, as a file or a folder. The
   disc of the set is looked for beside it. Firmware is found by digest in the
   `bios` folder, whatever its name. The result is a session that rests at the
   start of the movie.
3. `movie.play` with `to` for a field of the movie, `fields` for a number of
   fields, or neither for the end. A breakpoint or watchpoint stops it as usual.
   Call `movie.play` again to go on. `run.step_frames` and `run.step` play the
   movie too.
4. `movie.stop` leaves the movie where it stands. A run past the end does the
   same. The session is then live and takes input. Buttons that the recording
   held stay held until `input.set` replaces them.

```json
{
  "steps": [
    {"tool": "movie.open", "arguments": {"path": "bug.topmovie", "media": ["game.md"]}},
    {"tool": "movie.play", "arguments": {"to": 1830}},
    {"tool": "watchpoint.create", "arguments": {"address": "0xff0a20"}},
    {"tool": "movie.play", "arguments": {"fields": 60}}
  ]
}
```

To record a movie, open the game with `session.load_rom` first:

1. `movie.record` starts the recording. `from` is `here`, the default, or
   `power_on` for a session that has not run or been changed since it was
   opened. A recording from here contains a saved state of the game. One from
   power-on does not. A machine that cannot record, or not from here, says why:
   on some Arcade boards a state would hold data of the game.
2. Use the input and run tools as usual. What they send goes into the movie.
3. `movie.stop` with `path` ends the recording and writes the file. Without a
   `path` that can be written it changes nothing. A session that closes before
   that loses the recording.

```json
{
  "steps": [
    {"tool": "session.load_rom", "arguments": {"path": "game.zip", "system": "arcade"}},
    {"tool": "movie.record", "arguments": {"from": "power_on"}},
    {"tool": "input.console", "arguments": {"action": "coin1"}},
    {"tool": "run.step_frames", "arguments": {"frames": 600}},
    {"tool": "movie.stop", "arguments": {"path": "bug.topmovie"}}
  ]
}
```

The save files of the game at the start of the recording are in the movie. A
replay uses this copy and never writes to the save files of the player. One
thing is not in the movie: the game that a CPS-3 installed from its disc. Give
`movie.open` the `base_dir` of the session that installed it, and it is read
from there.

A file that is not the recorded one is refused with the digest expected and the
digest found. The same goes for a machine that this version builds differently.

An anchor is a hash of the whole machine, stored at the start, every 600 fields
and at the end. The playback compares the one at a field when the next field is
asked for. `movie.status`, and `movie` in `run.status`, report:

- `mode`: `playing`, `ended`, `recording` or `live`.
- `field` and `endField`. `field` counts complete fields. A breakpoint stops
  inside the next one. Both are the same while recording.
- `recordedProfile`: the execution profile that recorded the movie. It does not
  bind the replay, but it helps to explain a difference.
- `lastMatch`: the field of the last anchor that matched.
- `divergence`: the first anchor that differs, with the hashes `expected` and
  `found`. The machine left the recording between `lastMatch` and this field.
- `outcome`: `reproduced`, `diverged` or `unchecked`. Null while nothing is
  decided.
- `refused`: an input that the machine did not take.

The first difference, a refused input and the end stop the run. They come as a
`breakpoint_hit` without a `handle`, with a `reason`. After a difference
`movie.play` goes on, but compares nothing more.

While a movie plays, everything that reads the machine works. Input, resets,
core options, disc and tape changes, and writes are refused, because they would
change what the recording shows. So are `run.step_frames` with `reset`, and
`compare.step` with an input for the session that plays. The refusal comes
before the tool runs any field, and it names `movie.stop`, which leaves the
movie. A script stops at the refused step. The steps before it have run.

A state keeps its place in the movie, so one saved before the bug saves playing
up to it again. Save and load between fields: after a breakpoint, `movie.play`
with `fields` 1 finishes the field. Load it before the movie ends or is left.
After that the state still loads, but the session stays live.

The families that open are the rows of `FAMILIES` in
`crates/top-runtime/src/launch/replay.rs`. A family with a `from_movie` joins
with one row there. No tool names a family.

## Scripts

A script is a JSON file with `steps`. Each step calls a tool:

```json
{
  "steps": [
    {"tool": "session.load_rom", "arguments": {"path": "/path/to/game.gba"}},
    {"tool": "breakpoint.create", "arguments": {"address": "0x080000c0"}},
    {
      "name": "the entry point runs",
      "tool": "run.step_frames",
      "arguments": {"frames": 600},
      "expect": {"breakpoint_hit": {"handle": "${1.handle}"}}
    }
  ]
}
```

- `expect` names only the values to check.
- `expect_error` passes when the call fails with an error that contains the text.
- `"${1.handle}"` is `handle` in the result of step 1. Steps count from 0.

The run ends at the first failed step. `topemu --mcp-script` prints the report
and exits with an error if a step failed. `script.run` does the same for a
connected client. `script.record_start` and `script.record_stop` turn a live
session into a script. They record handles as they were, so replace a handle
that a later step uses with a reference.

## Support by system

Every built-in system loads, runs, takes input, gives pictures and saves states.
On 32X cartridge, 32X CD, 3DO, Jaguar and Jaguar CD, MCP debugger operations
require a game started with Accurate. The available tools depend on the system.

| System | Debugger tools |
| --- | --- |
| Native port | Optional semantic inspection, memory and states as declared in `session.info`. |
| [MAME reference](#mame-references) | Field steps, read-only integer registers and mapped RAM. Experimental in-memory checkpoints. |
| Mega Drive, PC Engine, PC-FX, Game Boy, Game Boy Advance, Neo Geo, Neo Geo CD, Neo Geo Pocket, Atari 2600, Atari 5200, Atari Lynx | Breakpoints, watchpoints, steps, trace, code and data log |
| Atari 7800 | Breakpoints, watchpoints and steps. No generic trace or code and data log. |
| Master System, Game Gear, Jaguar | Breakpoints, watchpoints and steps. No trace or code and data log. |
| Mega CD | The main 68000, Z80 and sub 68000 support breakpoints, watchpoints, instruction and field steps, trace and RAM writes. Physical CDL v2 covers all three CPUs, Word RAM and its device writers. Observed transfers cover all three CPUs. Mode 1 cartridges support BizHawk GEN export for the shared Mega Drive domains. Mode 1 SVP cartridges also support SSP1601 stops, steps, trace and physical CDL v2. Mega LD has no debugger. |
| 32X cartridge | Registers, current instruction, storage reads, disassembly, breakpoints, read and write watchpoints and instruction steps on the Main 68000, Z80 and both SH-2s. Bounded instruction trace on any set of the four. Memory writes to SDRAM and the frame buffer page being drawn. Physical code and data log, observed transfers on all four CPUs, DREQ FIFO and SH-2 DMAC provenance. |
| 32X CD | Breakpoints, read and write watchpoints and steps on the main 68000, Z80, sub 68000 and both SH-2s. Bounded instruction trace on any set of the five. A cache miss can stop on a neighbouring address as the processor fills a 16-byte line. Integrity mode and CartFX-HUR disable the probe. Only physical Sub 68000 PRG RAM accepts writes. Exact supports physical CDL v2 and observed transfers on all five CPUs, plus Word RAM device writers. |
| SNES | S-CPU and SPC700: breakpoints, watchpoints, steps, trace, code and data log, except `line`, `beam` and `source` steps. Cartridge processors: execution breakpoints on all but the SGB's, steps on the DSP-n, Cx4 and ST018, `run_to` also on the Super FX, and trace on the SA-1. |
| NES, Famicom Disk System | Breakpoints, watchpoints, steps, trace, code and data log. A memory write needs the processor between instructions, so step one instruction first. |
| 3DO | The ARM60 and the DSPP: breakpoints, watchpoints, steps, disassembly, trace, code and data log, last writer, memory writes, memory search and freezes. No conditions. DSPP breakpoints and watchpoints take word addresses, and its memory views take byte offsets. |
| Atari System 2 | The T-11 (`t-11`) and the 6502 (`6502`): breakpoints, watchpoints on a bus or on a memory, steps (instruction, over, out, run to, line, field), disassembly, register and memory writes. No conditions, trace or code and data log. A register write on the 6502 needs it between instructions, so step one instruction first. |

On 32X cartridge, omitting `cpu` selects `sh2-master`. Use `sh2-slave`,
`m68k` (alias `main`) or `z80` for the other processors. The spellings
`sh2_master` and `sh2_slave` also work. For example,
`memory.read {"cpu":"m68k","address":"0xff0000","length":16}` reads the
first 16 bytes of work RAM without advancing the machine.
Use `breakpoint.create {"cpu":"main","address":"0xff0000"}` to stop there
and `run.step {"cpu":"m68k"}` to step one instruction. A Z80 step waits
while reset is asserted or the main CPU holds the sound bus. Set
`max_frames` to bound the wait.

On both 32X systems, Main 68000 and Z80 data watches stop after a bus
cycle. A 68000 word can match either byte address, and a long uses two
word cycles. A Z80 transfer uses one byte. For example,
`watchpoint.create {"cpu":"z80","access":"write","address":"0x1000"}`
watches the Z80's own writes to that address.

On both 32X systems, `trace.enable` without `cpu` records every processor in
one list, in the order their instructions started. That is four on a
cartridge and five on 32X CD. Name a `cpu` to record only that one. Trace
rows on these systems do not include registers.

On both 32X systems, an SH-2 cache hit reports the processor's data read
at its original address, with the size and value it read. A watch can match
any byte in the access range. The value filter compares the whole transfer.
DMA does not trigger these watchpoints.

On Mega CD and Exact 32X CD, a stopped session accepts
`memory.write {"memory":"Sub 68000 PRG RAM","address":108136,"bytes":[43,192]}`.
This writes the big-endian word `0x2bc0` at physical offset `0x1a668` and
returns `verified: true` when readback matches. The 512 KiB range is independent
of the main CPU bank and gate-array write protection. Each request can write
up to 4096 bytes. Mega CD also accepts writes to `Word RAM (physical)`.

On 32X CD, including cartridge boot with a paired disc (Mode 1), read
`SH-2 SDRAM` and `68000 work RAM` from offset zero. For example,
`memory.read {"memory":"SH-2 SDRAM","address":0,"length":65536}`
returns the first 64 KiB of physical SDRAM, independent of the two caches.
`Sub 68000 PRG RAM`, `Word RAM (physical)`, `32X framebuffer 0`,
`32X framebuffer 1` and `32X palette` also use physical offsets.
`Cartridge ROM` appears when a program is mounted. For a watchpoint,
choose the issuing CPU and its bus address instead.

A 32X cartridge offers `SH-2 SDRAM`, `68000 work RAM`, `32X framebuffer 0`,
`32X framebuffer 1`, `32X palette` and, when the cartridge has it, `SRAM`.
`memory.read {"memory":"32X palette","address":0,"length":512}` returns the
256 colours, two bytes each with the high byte first. These reads have no side
effect. `cpu.read_memory` on an SH-2 does not read the palette at `0x20004200`,
although the program can.

Within a row, each processor decides which watch shapes, conditions and step
modes it accepts. For example, `line` and `source` steps and `over`, `out` and
`run_to` exist only on some of them. A refusal says so. A watchpoint on a named
memory may be refused where the same range on the processor's bus is accepted.

`cpu.list` and `memory.list` show what an open game offers.

## Use with existing skills

Tool names, common aliases and result fields follow the documentation of the
agent skills for the Exodus, ares and Mesen MCP servers. No code was taken from
those projects. Results come as JSON text in `content[0].text`. A failed call has
`isError` and an `error` text.

Known differences:

- `run.start` is refused, because the server never runs between calls. Use
  `run.step_frames`.
- `trace.stop` returns frames and master clocks. `cycles` is null.
- `jump_tables` is always empty and `predicted_code` always 0. The log records
  what ran and does not infer the rest. `cdl.export` leaves `jumpTarget` and
  `subEntryPoint` null for the same reason.
- `cdl.export` writes one hexadecimal string of flags per block, not one object
  per byte.
- `disasm.configure` takes only `start` and `end`. It has no `idc` format.
  [`md.segments`](#mega-drive-family-segment-maps) writes IDC for that family.
- `device.*`, `console.state` and `logpoint.*` do not exist. Use `watch.create`
  for logging without a stop.
- There is no `address_mask` or `negate` on a breakpoint.
- [Controller and keyboard input](#controllers-keyboards-and-console-switches) includes cabinet switches such as `coin1`–`coin4`, `service` and `test` on supported boards. There is no light gun or mouse input.
- A screenshot is the native picture, without the aspect correction and shaders
  of the desktop app. Optional `crop`, `scale` and `grid` transforms are
  applied on the native picture.
- Captured audio is resampled deterministically to 48 kHz stereo for `audio.*`
  and `compare.audio` while reporting each system's native sample rate.
  `audio.analyze` and `compare.audio` report both raw PCM metrics and
  DC-blocked (`ac_*`) loudness, silence, channel-mode and envelope metrics
  computed by subtracting each channel's mean over the selected capture window,
  so consoles with non-zero DAC DC bias can be compared cleanly against
  centered PCM. Centering asymmetric waveforms can yield `ac_peak_l`/`ac_peak_r`
  above `32768` and `ac_peak_db` above `0.0`, while `clipping_samples` and
  `bands_db` remain raw.
