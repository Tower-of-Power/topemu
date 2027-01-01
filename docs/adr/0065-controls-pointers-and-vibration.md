<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0065 — Controls beyond the pad, one pointer contract, and vibration

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation. See the 2026-12-26 note on start keys in §11.
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: #3334, #3321, epic #3062; the gaps channelf 4, coleco 7, dc G12,
  gamecom 1, cdi 7, odyssey K3 and K6, psx KG6 and vb K6 in
  `docs/research/<system>/plan.md`; [ADR-0003](0003-state-model.md) §10 (host
  events), [ADR-0024](0024-living-room.md) (neutral input),
  [ADR-0041](0041-pluggable-connections-mega-drive.md) (nested units),
  [ADR-0042](0042-movie-container.md) §2.6 (movie log),
  [ADR-0047](0047-magnavox-odyssey-family.md) (Odyssey),
  [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md) §9
- Amends: [ADR-0040](0040-multi-machine-bench.md) §2.6 (routes carry more than
  pads); [ADR-0006](0006-frontend-core-contract-and-video-backends.md) §1.7 (a vibration level
  names a device, not only a port)

Code references are repository-relative and were read at `d916a73a5`. Nothing
here was compiled or run: every signature, size and cost is **UNVERIFIED** until
its step lands. `api/` abbreviates `crates/top-host-api/src/`, `rt/`
abbreviates `crates/top-runtime/src/` and `session/` abbreviates
`crates/top-session/src/`.

## Context

A pad is 16 bits in `HostEventKind::Pad`. Every other control got its own
event, its own mapping code in the runtime, and often its own settings keys.

### What exists: events

`HostEventKind` is at `api/lib.rs:328` and its wire tags are in `api/wire.rs`.
Tags 1 to 41 are taken, so 42 is the next free one.

**Position and motion:**

| Tag | Event and fields | Used by | What the runtime maps to it |
| --- | --- | --- | --- |
| 5 | `Gun { port, secondary, input: GunInput { x: u16, y: u16, offscreen, buttons: u8 } }` | Light guns of the Mega Drive family, Master System, NES, SNES, Atari 7800, 3DO; the paddles of the Master System and NES on the desktop; the contact pointer of the Game.com | The host pointer, through `gun_aim` (`crates/top-gfx/src/viewport.rs:81`) |
| 6 | `Mouse { port, dx: i32, dy: i32, buttons: u8 }`, +x right, +y **up** | Mega Drive, NES, SNES, PC Engine, PC-FX, Jaguar (mouse and rotary), 3DO, Atari 7800, Neo Geo | Captured mouse; two keys for the Jaguar rotary |
| 11 | `Trackball { port, input: { delta: [i16; 2], buttons } }`, +y **down** | Master System, Atari 2600, 7800 and 5200, Neo Geo, ColecoVision | Mouse, or two keys per axis |
| 10 | `Paddle { port, position: u8, fire }` | Master System, NES, Neo Geo dial | The libretro export only; the desktop sends `Gun` |
| 14 | `AtariPaddles { port, resistance: [u16; 2], fire: [bool; 2] }` | Atari 2600, 7800 | Mouse and keys, added to a position the runtime stores |
| 15 | `AtariDriving { port, steps: i16, fire }` | Atari 2600, 7800, ColecoVision | Mouse and keys, as steps |
| 22 | `AtariMindLink { port, word: u16 }` | Atari 2600 | Mouse and keys, stored position |
| 33 | `Atari5200({ port, axes: [u8; 2], keys, lower_fire, upper_fire })` | Atari 5200 | Stick, mouse, right stick or pad, with a dead zone and a calibration |
| 34 | `Atari8Bit(...)`: the inner `Paddles` and `LightGun` | Atari XEGS | Keys, mouse, pointer |
| 26 | `GbTilt { seat, x: i16, y: i16 }` | Game Boy | No desktop sender; `rt/gb_tilt.rs` is used only by tests |
| 27 | `GbaSensors { seat, solar: u8, gyro_z, tilt_x, tilt_y: u16 }` | Game Boy Advance | Pointer, stick or motion sensor (`rt/gba_sensors.rs`) |

**Named controls that are not on a pad:**

| Tag | Event | Used by |
| --- | --- | --- |
| 13 | `AtariSwitches { reset, select, color, difficulty_a: [bool; 2] }` | Atari 2600, 7800 console |
| 35 | `AtariPause { pressed }` | Atari 7800 console |
| 17 | `AtariJoypadExtra { port, directions, fire, extra: [bool; 2] }` | Atari 2600 |
| 39 | `Activator { port, sensors }` | Mega Drive |
| 4 | `TapPad { ea, port, socket: u8, buttons }` | Pads behind a multitap: the only control event with a nested address |

**Not in the scope of this ADR:** key matrices and keyboards (2, 3, 7, 8, 12,
16, 18, 19, 21, 38, and the keys inside 33 and 34) belong to #3341; see §9. The
rest is not a control: media, clocks, camera, reset, options, cheats and device
changes (9, 20, 23 to 25, 28 to 32, 36, 37, 40, 41).

### What exists: the path of a sample

- **Latch.** `Input::latch` (`rt/input.rs:1365`) samples the host once per
  field and stamps each event with the current cut. It has one branch per
  family (`rt/input/atari.rs`, `a7800.rs`, `a5200.rs`, `jaguar.rs`,
  `odyssey2.rs`) and a shared path with cases for others. It knows two ports.
  The Atari branches also spread mouse steps over the field as timed events.
- **Host sources.** `Control` is a key or one of 12 buttons (`rt/input.rs:37`,
  `:68`). Sticks arrive as `Sticks`. **The host's triggers are dropped**:
  `pad_axis` returns on `TriggerLeft` and `TriggerRight`
  (`crates/top-platform-sdl/src/controls.rs:582`).
- **Pointer.** One host pointer. `gun_aim` maps it through scaling, aspect and
  letterbox to integer guest coordinates. 3DO has a second path that skips the
  latch (`apps/top-app/src/desktop/gun.rs`).
- **Bench.** `rt/bench/input.rs` polls the host once and feeds the seats.
  Motion adds up until a seat's turn. Pointer, keyboard and sensors belong to
  player 0. `PadMap` rebinds buttons only, and the router
  (`crates/top-workbench/src/router.rs`) makes only `Pad` events.
- **Movies.** ADR-0042 records every accepted `HostEvent` with its wire bytes.
  Several families still write a private movie format with their own event bytes
  (for example `session/a7800/movie.rs` and `session/gamecom/movie.rs`).
- **Settings.** `input.<device>.<port>.<action number>` holds a host control as
  JSON, in the options for every game and in the options of one game
  (`rt/input/profiles.rs:396`). The device must be one of the 35 values of
  `Profile`. The Atari 5200 has three more keys per port of its own
  (`apps/top-app/src/launch/a5200.rs`).
- **Output.** `Level::Rumble { port, motor, strength: u16 }`
  (`crates/top-bus/src/av.rs:1165`). The desktop reads port 0 only
  (`apps/top-app/src/desktop/game_runtime.rs:783`) and drives one controller.

*Failing scenario.* The Odyssey has three knobs and a button for each of two
players, two knobs on the console, and a rifle that measures light. With today's
rule it needs a new event, a new latch branch, a new `Profile`, new settings
keys and a new page section. So does each of the next six systems. The
PlayStation cannot be done even then: the host has no L2 and R2, and a pad
behind a multitap cannot vibrate because its level has no address.

## Decision

**A device declares its controls as data. The runtime maps host controls to
that declaration once, for every family. One new event carries the result as
integers in the guest's own range.** Positions on a picture keep the event they
have.

### 1. Addresses

```rust
// top-bus, re-exported by top-host-api
/// A device: a port of the machine, then the sockets of the units between.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DevicePath {
    pub port: u32,
    /// Socket numbers from 1; 0 ends the path.
    pub sockets: [u8; 3],
}
impl DevicePath {
    /// The controls on the machine's own case.
    pub const CONSOLE: Self = Self { port: u32::MAX, sockets: [0; 3] };
    pub const fn port(port: u32) -> Self;
}
```

- A1. The family numbers its sockets as the hardware prints them. A nonzero
  socket after a zero is not a path: the event is refused.
- A2. `DevicePath` names where a controller sits. `SlotPath`
  (`crates/top-cart/src/slot.rs:16`) is a depth in a chain of cartridges; a
  controller tree branches, so a depth is not enough. Neither replaces the
  other.

### 2. What a family declares

```rust
// top-host-api, module `controls`
pub struct DeviceControls {
    /// Stable name in settings: "odyssey-control".
    pub key: &'static str,
    pub controls: &'static [ControlSpec],
    /// The motors in the device itself, not in a unit plugged into it.
    pub motors: &'static [RumbleMotor],
}

pub struct ControlSpec {
    /// Stable name in settings, unique in the device. Never all digits.
    pub key: &'static str,
    /// English name; the page looks for a translation first.
    pub label: &'static str,
    pub kind: ControlKind,
    /// What the default mapping should resemble. Never shown.
    pub hint: Hint,
}

pub enum ControlKind {
    /// On or off. `bit` indexes `DeviceInput::actions`. A latching switch
    /// keeps its position; the others are on while they are held.
    Action { bit: u8, latching: bool },
    /// A position. `low` is the value at the left, up or released end and
    /// `high` at the other end; `low` may be the larger number.
    Absolute { slot: u8, low: i32, high: i32, rest: Rest },
    /// Motion since the last sample, positive right, down or clockwise.
    /// `per_turn` is the counts of one turn or, for a mouse, of one inch.
    Relative { slot: u8, per_turn: u16 },
    /// The position of a pointer; it travels in `Gun` (§4). `index` is 0 or 1
    /// until the tag of P6 exists: `Gun::secondary` is one bit.
    Pointer { index: u8, role: PointerRole, surface: Surface },
}

pub enum Rest {
    /// A spring returns it to this value.
    Springs(i32),
    /// It stays where the player leaves it: a knob, a throttle.
    Stays,
}

pub enum Hint {
    Pad(u8),                          // a libretro joypad id, 0 to 15
    Starts(u8),                       // the same, on the case: needed to start a game
    SecondPad(Direction),
    Stick { index: u8, axis: Axis },  // the two axes of one index are a pair
    Trigger(Side),
    Knob, Spin, Light, None,
}

pub trait PortSet {
    // existing methods unchanged, and:
    /// The controls of the device now at `path`. `None` means that this
    /// device takes the older events only.
    fn controls(&self, _path: DevicePath) -> Option<&'static DeviceControls> { None }
    /// The levels the machine holds now for that device.
    fn device_state(&self, _path: DevicePath) -> Option<DeviceInput> { None }
    /// The devices a nested socket accepts.
    fn socket_devices(&self, _path: DevicePath) -> &[PortDevice] { &[] }
}
```

- D1. A declaration is constant data. For one device id, a `key`, a `bit` and a
  `slot` never change meaning. A new control takes a new one. A movie and a
  settings file rely on this.
- D2. **Action bits 0 to 15 are the joypad ids that `Pad` uses** (B, Y, Select,
  Start, Up, Down, Left, Right, A, X, L, R, L2, R2, L3, R3). A control that has
  no such place takes a bit from 16. A device with a second direction pad puts it
  at bits 16 to 19: up, down, left, right. `PadMap` and the button display then
  work unchanged on the low half. `hint` is independent of `bit`: a control at
  bit 16 may still ask for a pad button as its default.
- D3. A device with two or more sticks declares the two axes of each with the
  same `Stick` index. The dead zone needs the pair.
- D4. The family says nothing about host devices. `Hint` is the only help it
  gives, and it changes defaults only.

### 3. The event

```rust
/// Wire tag 42: path, then sample.
HostEventKind::Device { path: DevicePath, input: DeviceInput }

pub struct DeviceInput {
    pub actions: u32,
    /// By `slot`. An absolute slot is a value between `low` and `high`; a
    /// relative slot is the motion since the last sample; others are 0.
    pub axes: [i32; 8],
}
```

Wire fields in order: `port: u32`, `sockets: [u8; 3]`, `actions: u32`,
`axes: [i32; 8]`: 43 bytes after the tag. A host event tag is assigned by the
architecture guardian, like a `DomainId`, because several families add events in
parallel. 42 and 43 (§7) are assigned to this ADR.

- E1. **One sample is the whole device.** Levels are set, so the same sample
  twice changes nothing. Relative slots are added once for each accepted event.
- E2. The session checks the sample before it touches anything. A path without
  a declaration is `Unsupported`. An undeclared bit, a nonzero undeclared slot
  or a value outside its range is `Refused`. The machine never holds a position
  that the hardware cannot have. A declaration is checked too: a pointer `index`
  above 1 is an error in it, since a port has at most two pointers in `Gun`.
- E3. **A device born after this ADR takes only `Device`** (and `Gun` for a
  pointer, and the events of #3341 for its keys). It refuses `Pad`, so there is
  one door for each control.
- E4. `Pad` stays the event of a device with nothing but pad buttons in the
  families that use it today.
- E5. A family turns relative counts into its encoder's pulses inside the
  machine. The sample does not say when in the field each count happened.
  ColecoVision does this today (`session/coleco/input.rs`).

*Why one sample and not one event per axis:* a stick moved diagonally would be
two events, and an event queue that fills between them (`Full`) leaves half a
move. The NES queue holds 32 events (`crates/top-core/src/nes/state.rs:707`).

### 4. Pointers

**4.1 The event is `Gun`, tag 5, and it stays.** It already is the shared
shape: absolute guest coordinates, off-surface, buttons, and two pointers per
port through `secondary`. The Game.com uses it for a contact pointer. A new tag
would carry the same fields. The type gets a neutral name:

```rust
pub struct PointerInput { pub x: u16, pub y: u16, pub offscreen: bool, pub buttons: u8 }
pub type GunInput = PointerInput;   // the old name keeps compiling

pub enum PointerRole {
    /// A gun. Bit 0 is the trigger; the aim moves without it.
    Aim,
    /// A stylus or finger. Bit 0 is contact; lifted is `offscreen`.
    Contact,
    /// A tablet or screen device that reports a position with or without a
    /// press. Bit 0 is the first button.
    Position,
}
pub enum Surface {
    /// The active picture, in the units of the session's `GunGeometry`.
    Picture,
    /// The device's own surface, laid over the picture, in its counts.
    Own { width: u16, height: u16 },
}
```

- P1. `gun_aim` and `picture_fraction` stay the only places that know scaling,
  aspect, letterbox and active area. A rotated picture is handled there when
  the first system needs it (today neither does it). `Own` is `picture_fraction`
  scaled to the counts.
- P2. The runtime sends the pointer only to a control declared as `Pointer`.
  This replaces the yes or no of `RuntimeSession::contact_pointer`
  (`rt/session.rs:516`) and the list of device names in `gun.rs`.
- P3. **Which port owns the host pointer:** the first declared pointer, in port
  and index order, or the one the player chose. A second pointer can be moved
  by a stick: the runtime then keeps a cursor in surface units. Where one host
  pointer feeds two guns today, it still does.
- P4. Other buttons of a gun or tablet are `Action`s in `Device`. The buttons in
  the pointer sample are those that must be exact with the position.
- P5. Existing guest offsets stay where they are. The SNES adds one line in the
  runtime; moving that into the session would shift every recorded movie.
- P6. `Gun` has no nested path. No system on the list needs a pointer behind a
  multitap. The first that does takes a new tag with a `DevicePath`.

Note of 2026-12-24, from step 6:

- The first port whose device declares a pointer with index 0 says how the host
  pointer is sampled. The desktop reads its role and surface from
  `Status::ports.pointer`. A device in a later port with the same role and
  surface gets the same samples, so one mouse still feeds two guns (P3).
- `RuntimeSession::contact_pointer` is gone. The Game.com was its only user; it
  now declares its keys and its stylus on port 0. Its `Pad` event stays for
  older callers, and a movie gets the same record from either event.
- The families that do not declare their guns keep the older path and its device
  names in `gun.rs`. Each moves when it declares its devices.
- A rotated picture is mapped since 2026-12-31 (P1). `gun_aim`,
  `picture_pixel` and `picture_fraction` take the `Rotation` the picture is
  drawn with and share one function. The result is in the units of the picture
  before the turn.
- Not here yet: the player's own choice of port, a second pointer moved by a
  stick, and a row for the pointer on the Controls page. No declared device has
  a use for them now.

**4.2 A light probe is an axis, not a pointer.** The Odyssey rifle has no
connection to the raster: it measures light. Its device declares an `Absolute`
axis with `Hint::Light`, from 0 (dark) to 65535 (the brightest source). The
runtime fills it with one shared function: the mean luminance of the last
complete guest field in a small square around the pointer, computed in integers
from the guest's own pixels and not from the window. Off the picture the value
is 0. A binding "Aim at a lamp" gives 65535, because any bright source fires the
real rifle (U-4248).

Notes of 2026-12-24, from step 7:

- The desktop publishes its pointer for a probe as it does for a gun, over the
  whole picture (`top_gfx::LIGHT_SURFACE`). Just before the latch the runtime
  measures the last complete field there (`top_gfx::light_at`), in integers. A
  field that is not there yet is dark.
- **The level is input like any other.** It is in the `Device` sample, so a
  movie holds it and a playback uses that one. A playback never measures.
- `trigger` and `light` go in one sample. By default the main mouse button is
  the pad-B action of a device with a probe, and that action has no pad button or
  key: the first player's pad has the same button. The player can bind one.
- A key or button bound to `light` is the binding "Aim at a lamp".
- An overlay is not measured: it is not in the guest's pixels.
- On a bench a probe measures the last picture of its own seat (step 8).

**4.3 Relative pointers** (a mouse, a trackball) are `Relative` slots. The
desktop captures the host mouse while a relative control is bound to it, as
today.

### 5. What the runtime owns

One function maps any declared device. It has no family branch.

```rust
pub enum AxisSource {
    None,
    Stick { slot: u8, stick: Side, axis: Axis },
    Trigger { slot: u8, side: Side },
    Mouse(Axis),
    Pointer(Axis),
    /// Two controls: towards `low` and towards `high`.
    Controls { low: Control, high: Control },
}
pub struct AxisBinding {
    pub source: AxisSource,
    pub invert: bool,
    pub dead_zone: u8,      // percent of travel
    pub sensitivity: u16,   // percent; 100 is the declared scale
    pub turn: bool,         // a stick turns the control instead of placing it
}
```

| Declared control | Stick, trigger, touch position | Mouse motion | Two keys or buttons |
| --- | --- | --- | --- |
| Absolute, springs | Position | Adds to a position that returns to rest | The end while held, then rest |
| Absolute, stays | Position, or speed with `turn` | Adds to the stored position | Moves the stored position while held |
| Relative | Speed | Counts, by `per_turn` | A fixed speed while held |
| Action | On past half travel, off below 40 percent | - | On while held |

- M1. **Dead zone and calibration** work on the pair of a stick, radially, as
  `StickCalibration` does (`rt/input/a5200.rs`). That type moves out of the 5200
  file and serves all.
- M2. **Quantisation is the last host step.** The value is a host fraction from
  -1 to 1. Zero gives `rest` exactly, the ends give `low` and `high` exactly,
  and each side is linear, rounded to the nearest integer. An axis that stays
  has no `rest`; its range is one straight line.
- M3. The stored position of a `Stays` control lives in the runtime, with
  fractions. After power-on, a load, a rewind, a movie taken over by the player
  or a device change, it is read again from `device_state`. Without this a
  loaded game would jump to where the host's knob was.
- M4. Speeds are per guest field, not per second of host time. Fast forward and
  slow motion do not change how a knob feels to the game.
- M5. When the game loses the input (pause, focus, the interface in front),
  actions are released and springs rest, as ADR-0024 says. A `Stays` control
  keeps its position, and a latching switch too.
- M6. `Button` gains L2, R2, L3 and R3, and the host reports its triggers as
  axes. A trigger also works as a button past half travel.

Note of 2026-12-24, from step 3:

- A setting holds one source, a list of sources, or `null` for none. With one
  source alone, a control would lose either its key or its controller button.
- `AxisSource::Pointer` comes with the pointer step (6). A `Gun` sample is in the
  units of the machine, not a host fraction, so it needs the size of the surface.
- A family that declares all its devices takes all its input through this latch.
  Note of 2026-12-25: a family can also declare some of them, as below.
- A pointer still arrives as `Gun` in every field.

Note of 2026-12-25, on ports of both kinds (`rt/input/mixed.rs`). Some families
have many devices, and only a few of them gain from a declaration. Such a family
says so with `FamilyRuntime::keeps_older_controls`, and its devices move one at a
time:

- A port whose plugged device declares controls goes through the declared latch.
  Every other port goes through the family's older layout. Both read one poll of
  the host.
- "The device declares controls" is what the session answers from
  `PortSet::controls` for that port at the cut of the field. When the device is
  swapped during play, the port moves to the other latch at the same cut as the
  `PortDevice` event.
- The events of one field come out in port order, those of the console first,
  whichever latch made them. So a recording does not depend on which ports are
  declared. The keys of ADR-0067 follow them all, as before.
- One device has the mouse: the one in the first port that takes it. The light
  under the pointer is measured once for the field, for both latches.
- When the session refuses an event, the later ones wait too, and both latches
  send what is missing in the next field.
- While no plugged device declares controls, the older layout reads the whole
  machine, and its events are those of before, byte for byte.

A device that moves to a declaration keeps the choices that the player made for
its older layout. Its **defaults** come from the rows of the older binding table
while no row of §11 is stored for the control: a source of "defaults from an
older binding table", which any family can name for a device. Nothing is written
until the player changes a declared row. From then on that row wins, and the
older rows no longer reach the control. This is a transition. It ends for a
family when its other devices are declared too, and its older table is read once
like that of the Atari 5200. It comes with the first device that needs it.

Note of 2027-01-01, on controls with a travel time. `Absolute` gains
`travel: Option<u16>`, the most guest counts that the control moves in one field.
It describes the mechanics of a control that a hand cannot throw from end to end.
The first is the wheel of the System 32 driving panel: Rad Mobile drops a reading
more than 64 counts from the last one it took, so a key that jumped to the stop
never turned it. The latch applies the limit after quantisation (M2), to every
source and to the way back to rest. It steps from the value that the machine
accepted last and, where M3 reads the machine again, from `device_state`. So the
position is no new state: a movie holds the values that reached the machine, and a
saved state has nothing to add. When a route goes away, the neutral sample leaves
such a control where it is, and the next samples bring it back. `None` is a control
as before.

### 6. Determinism, movies and rewind

- R1. **Only integers in guest units cross the door.** Dead zone, sensitivity,
  calibration, window size and host floats are used before the event exists, and
  are neither recorded nor part of an identity. This is what the Game.com
  contact pointer already proves:
  `a_movie_of_the_stylus_plays_in_a_window_of_another_size`
  (`apps/top-app/src/desktop/gun/stylus_tests.rs:253`) records a tap and a drag at
  one window scale, gets the same event bytes at another, and plays to the same
  state.
- R2. **Input acts at a cut.** The latch makes at most one `Device` event per
  device and field, stamped with the cut. There is no queue of timed input in
  this contract. If the runtime gains one, it is one queue for all families, in
  its own state chunk, with an epoch step. The families that accept a time after
  the cut today (Atari 2600, 7800, ColecoVision) keep doing so for the events
  they have. `Device` with a later time is `Refused` until that queue exists.
- R3. The latch sends a sample when its levels differ from the last accepted
  ones, or when a relative slot is not zero. After a load it always sends one.
  An accepted sample is always recorded (ADR-0042 L2). After `Full` or `Refused`
  the latch has not moved its copy of the last accepted sample, so the next
  field sends the sample again.
- R4. The machine holds the levels as state, in the family's own chunk. So
  `device_state` answers after any load, and a state file needs nothing from
  the host.
- R5. Playback refuses live samples, as today. Rewind and run-ahead repeat
  accepted events; the mapping does not run again.
- R6. A `Device` record in a movie is 56 bytes. A stick in constant motion is
  about 12 MB per hour at 60 fields per second; a device at rest costs nothing.

### 7. Changing a nested unit, and the bench

```rust
/// Wire tag 43, allocated by the step that first needs it.
HostEventKind::Attach { path: DevicePath, device: u32 }
```

`PortDevice` (tag 40) has only a port. A pak pulled out of a controller during
play needs the path. How the machine holds nested parts is the connection model
(psx KG1, dc G4, n64 G6), not this ADR.

ADR-0040 §2.6 changes as follows. A route carries the **host player**, not a
finished event. Each seat maps that player's host controls through its own
declaration, so one knob can drive two different machines. `PadMap` still acts
on pad ids, now action bits 0 to 15. Motion adds up per seat until its turn, and
a held seat accepts nothing, as today.

Note of 2026-12-25, on step 8. `Route` and its bytes in files and movies did not
change: a route already names a host player and a port of a seat, and a seat of
any family gets that same form. The runtime maps the buttons, sticks and
triggers of the player through the bindings or the declaration of the seat.
`PadMap` moves buttons only, never a stick. The travel recorded for a stick
stays with its controller, in whatever slot a route puts it.
Sticks and their travel exist for the first four controllers only, as before.
`InputRouter::events_for` makes finished pad events for a headless host whose
seats all take pads; the desktop does not use it.

Note of 2026-12-25, on step 9. `PortSet::socket_device` answers what a socket
holds now, by its id in `socket_devices`, and `Status::ports` has the units in
the sockets of the eight ports. A unit behind another unit is not in it. The
PlayStation takes its memory cards out with `Attach`. The Nintendo 64 takes any
pak out, plugs a Rumble Pak in, and plugs or unplugs a controller. A unit with
data goes in with `Insert` only: there that is the Controller Pak, and later the
Transfer Pak with its cartridge. Each is one more id for the same socket, so
neither `socket_device` nor the status changes for it.

### 8. Output to the host

```rust
Level::Rumble { at: DevicePath, motor: RumbleMotor, strength: u16 }   // was `port: u32`
```

- V1. The address is the unit that has the motor: the pad itself, or a pack in
  its socket.
- V2. The runtime knows which host controller plays each path. It takes the
  strongest level of each motor over a path and everything plugged into it, and
  drives **every** port, not only port 0. A nested unit uses the controller of
  the pad that holds it.
- V3. The family converts its hardware to `strength`. A motor that is only on
  or off gives 0 or 65535; one pulsed by software gives its duty over the field,
  as the Game Boy Advance does. A device with one motor uses `Strong`, and with
  two, the large one is `Strong`.
- V4. ADR-0006 §1.7 holds: the newest value of a field that is not discarded
  wins, and it is asserted again after a load. Pause, lost focus and the
  interface silence it. Output is never recorded and never read by a machine.
- V5. `Level::Led` stays. It serves the light of the PlayStation's analogue
  mode.

Note of 2026-12-25, on step 5. The runtime publishes the strength by host
controller in `Status::rumble`, and the desktop only applies it. The controller
of a device is the first one that its bindings name; a pack has the one of the
pad that holds it. A player without a controller feels nothing, except the first
player of a system with an older layout: that one keeps controller 0 while
nobody else plays with it. On a bench the router says which host player
holds each controller slot of a seat, and a seat that waits drives none. Only the game on screen 1 vibrates, as before. The
strength setting of §11 with its test came later (note in §11).

### 9. Where this ends and #3341 begins

| This ADR | #3341 |
| --- | --- |
| Controls with a fixed function: stick, trigger, knob, spinner, disc, handle, fire and side buttons, console switches | Keys whose meaning comes from a legend, an overlay or a character: keypads, keyboards, mahjong panels |
| Each control has its own row on the page | One panel on the screen, one layout for all keys |
| `Device`, `Gun` | Its own event and its own part of the declaration, at the same `DevicePath` |

A controller with both, such as the ColecoVision's, takes two events per cut.
Start, Pause and Reset of the Atari 5200 are read through its keypad and go with
it. The disc and side buttons of the Intellivision are here; its twelve keys are
there. The choice of host focus (guest keyboard or shortcuts) is #3341. Until it
lands, `AtariKeypad` and the others stay as they are.

### 10. What happens to each old event

All tags keep decoding, and **every session keeps accepting the events that it
accepts today, with the same result**. So today's movies play: the bytes are the
same, the session's answer is the same, and no machine state changes. A movie
with `Device` in it is refused by an older build, which names the unknown tag
(`WireError::UnknownTag`).

| Event | Decision |
| --- | --- |
| `Gun` (5) | **Is** the pointer contract. New devices use it. |
| `Pad` (1), `TapPad` (4) | Stay for the families that have them. New families use `Device`, with a path. |
| `Mouse` (6), `Trackball` (11) | Frozen: no new device uses them. Existing senders stay. |
| `Paddle` (10) | Frozen. The libretro export keeps it. |
| `AtariPaddles` (14), `AtariDriving` (15), `Atari5200` (33) | Frozen. The sender may move to `Device` in a later step of its family (§13). |
| `AtariMindLink` (22), `AtariJoypadExtra` (17), `Activator` (39) | Frozen, and stay. Nothing is gained. |
| `AtariSwitches` (13), `AtariPause` (35) | Frozen, and stay. New consoles declare their switches at `CONSOLE`. |
| `Atari8Bit` (34) | Frozen. Its keys are #3341; its paddles and gun stay. |
| `GbTilt` (26) | Stays. When the desktop gets a sender, it uses the shared mapping (§5) and this event. |
| `GbaSensors` (27) | Stays. One sample also carries the light sensor and the gyroscope. |

A frozen event is not removed. A family whose movies are in a private format
must be on the ADR-0042 container before its sender moves, because that format
cannot hold the new event.

### 11. Settings and the mapping page

No new kind of key. The existing pattern takes the declared names:

```text
input.<device key>.<port>[-<socket>...].<control key>     a Control or an AxisBinding, as JSON
input.<device key>.<port>[-<socket>...].vibration         0 to 100, percent
input.<device key>.console.<control key>
```

The first is global when it is in the options for every game and specific when
it is in the options of one game, exactly as today. A control key is never a
number, so it cannot meet an old action number. The reader skips a device or an
action that it does not know (`apps/top-app/src/desktop/input_profiles.rs:71-95`),
so an older build ignores these keys. That reader accepts ports 0 and 1 only and
must be widened. A device with a declaration needs no `Profile` value. The older
keys of the Atari 5200 became rows of this pattern in step 10 (§13).

What the player sees, for every game and for one game:

| Control | Row |
| --- | --- |
| Action | The row that exists today: name, key, controller button |
| Stick axis pair | One row, "Left stick". Press to capture: move a stick, or press four directions in turn |
| Trigger | Name, source, and a bar that shows the value now |
| Knob | Name, source, a dial with the position now, **Follow the stick** or **Turn while held**, sensitivity, Center |
| Spinner, mouse | Name, source, sensitivity, direction |
| Pointer | "Mouse or touch", and which port has it when two could |
| Latching switch, console knob | On the page, and in a **Console** panel in the quick menu, so that they change during play |
| Vibration | One strength for each device that has a motor, with a test |

Dead zone, invert and calibration are behind an **Adjust** button of the row,
which opens the calibration dialog of the Atari 5200, made general
(`crates/top-ui/src/calibration.rs`). Every change acts at once; none restarts
the game. The labels are `control-<device key>-<control key>` in the family's
`.ftl` file, with the declared English as the fallback.

Note of 2026-12-24, on the page of step 4a:

- An axis has one row for each way that it moves, "Stick: left" and "Stick:
  right", in place of one row for a pair. The page then keeps its capture, test
  mode, guided setup and reset. A stick answers either row and drives both ways;
  the way it is pushed sets the direction. A key or a button answers one row.
  One half of `Controls { low, high }` can be `null`.
- A trigger drives one way, so two triggers can share an axis.
- A row that shares a key with another row says so. The key stays on both.
- The mouse is a source by default only. It cannot be captured.
- `Hint::SecondPad` has default keys for the first player: T, G, F and H for up,
  down, left and right. No pad layout and no default shortcut uses them. The
  other players have the right stick only.
- The bar, the dial, the sensitivity and **Follow the stick** come with
  **Adjust** in step 4b.

Note of 2026-12-24, on step 4b:

- **Adjust** is on the first row of an axis and is for the whole control. A
  knob has the same bar as a trigger, not a dial. A dead zone is round, so it
  goes to both axes of a stick. The other changes go to one control.
- The recorded travel of a stick belongs to the player's controller and is for
  every game: `stick.<controller>.<left|right>.calibration`.
- The **Console** panel is a window over the running game, opened from the
  quick menu or the Game menu, where it is called "Console controls". It has
  the latching switches of every device, and the knobs of the console itself. A
  knob on a device in a port is in the player's hand and is not in it.
- The panel sends `Command::SetControl` to the runtime, which puts the position
  in the next sample. A movie holds the device event, as for a stick.
- Test mode also lights the rows of the sticks and triggers that are held.
- The status reports the device and the levels of eight ports, not two. A unit
  in a socket is in it since step 9.
- The Controllers screen of the living room has no **Adjust**. The settings
  window has it.

Note of 2026-12-25, on buttons of the case (#4456). Some consoles choose and
start a game with momentary buttons on the case, as the Channel F does. Their
rows have `Hint::Starts(id)`: the defaults of `Hint::Pad(id)`, and the fact that
a player needs the button before a game runs. The desktop reads nothing else.
When a row of the case has it, the Console controls window also has the
momentary buttons of the case, each with what presses it on the host, if any,
and `Command::SetControl` with a value other than 0 presses one for four fields.
The event is that of any other press, so a movie holds it. A chip in the status
bar names the start buttons from the start of a game until the player has
pressed one and then moves a controller. It says what the console has, not that
it waits for one, and nothing is drawn over the game. It is not in fullscreen or
in the living room, which have no status bar: there the window is in the quick
menu.

Note of 2026-12-26, on start keys (#4524). The fact belongs to each
`KeySpec` of [ADR-0067](0067-keypads-and-keyboards.md) §1. Only some keys
of a keyboard or keypad choose a game. A group would repeat their codes
and could miss a binding the player changed. `Hint::StartKey` keeps the
key's host usages with no default pad button. `Hint::Starts(id)` also gives
it the same pad button as `Hint::Pad(id)`. A start key must work in play
mode and a click must release it, so validation rejects typing-only keys
and modifiers. The rule for switches stays as above.

The status bar groups consecutive digits of the actual bindings. Selecting
the chip opens the existing panel, which sends the same `Keys` events as
the host keyboard. The hint retires after an accepted start key followed
by controller input. A family can name another way to start in the chip,
as for the Intellivision disc. It keeps its usual controls and events.

Note of 2026-12-25, on the strength of vibration. The Controls page has a slider
and a **Test** button in the section of a device with a motor, and in that of a
device whose socket takes a unit with one. The key names the unit and its place:
`input.n64-rumble-pak.0-1.vibration`. The runtime scales the level of each motor
before it takes the strongest one. A family lists such a socket in
`FamilyRuntime::ports`, although it has nothing to map. A system with an older
layout has no device key, so the vibration of a Game Boy or Game Boy Advance
cartridge has no strength setting until its pad is declared. The living room has
none either.

Note of 2026-12-25, on a family with ports of both kinds (§5). Its page is the
one from before. Only a port whose device has declared controls changes: it shows
the rows of the declaration, with **Adjust**, in the same section and under the
same device setting. A capture, a reset and "use the setting for every game" go
to the rows of their own port. When a player gets another controller, or two
players swap, both kinds of row of that port follow. The peripheral picker stays
that of the older page, so a declared device has its rows there while it is in
the port. The pages of the other systems do not change.

### 12. The systems, written out

Notation: `act` an action, `abs` an absolute axis, `rel` a relative one. `pad
B` means bit 0 and `Hint::Pad(0)`. All ranges come from the crates or plans
named; a range marked * is not measured.

**Odyssey** (`crates/top-machine-odyssey/src/machine.rs`)

| Device | Controls |
| --- | --- |
| `odyssey-control`, ports 0 and 1 | `reset` act pad B; `horizontal` abs 0..65535 stays, `Stick{0, X}`; `vertical` the same, `Stick{0, Y}`; `english` the same, `Stick{1, Y}` |
| `odyssey-console`, `CONSOLE` | `speed`, `center` abs 0..65535 stays, `Knob` |
| `odyssey-rifle`, port 2 | `trigger` act pad B; `pump` act pad A; `light` abs 0..65535 springs to 0, `Light` |

The session calls `odyssey_set_knob`, `odyssey_set_reset`, `odyssey_set_speed`
and `odyssey_set_center` with the values as they come. It passes
the three values of the rifle to `odyssey_set_rifle`, and the machine takes a
shot when `trigger` goes from off to on. *Still lacks:* the meaning of the light
level (U-4248).

**ColecoVision** (`session/coleco/input.rs`)

| Device | Controls |
| --- | --- |
| Hand Controller | stick act pad directions; `left`, `right` act pad B, A |
| Super Action Controller | the same with four buttons (B, A, Y, X); `roller` rel slot 0, `Spin` |
| Expansion Module #2 | `wheel` rel slot 0, `Spin`; `pedal` act pad B |
| Roller Controller, port 0 | the controls of the Hand Controller; `ball-x`, `ball-y` rel slots 0 and 1, `Spin` (note below) |

*The question of #3334:* **yes, the relative path is already enough for the
machine.** The session takes wheel steps and ball counts, limits them to 24 per
field and spreads them over it. What is missing is only on the host side: no
desktop code binds a mouse axis, a stick or two keys to the spinner. The
declaration gives that. *Still lacks:* the keypad panel (#3341), without which
no game starts, and the direction of the encoder (U-4009).

*Note of 2026-12-24:* the Roller Controller is declared at port 0 as the ball
plus the hand controller held in its first cradle, with the control keys and bits
of `coleco-hand`. Port 1 stays a plain `coleco-hand`. This is a simplification of
a pass-through unit and is revisited when a pass-through path exists. The device
key differs between a hand controller at port 0 and a Roller Controller there, so
a binding of one does not carry over to the other by itself.

**Channel F** (`crates/top-channelf/src/ports.rs`)

| Device | Controls |
| --- | --- |
| `channelf-hand`, ports 0 and 1 | four directions act pad; `twist-left`, `twist-right` act bits 16 and 17, defaults L and R; `pull`, `push` act bits 18 and 19, defaults A and B |
| `channelf-console`, `CONSOLE` | `time`, `mode`, `hold`, `start` act; `reset` act |

All are switches, as the plan decides (D13). The second layout of the plan
(twist and pull on the right stick) is a set of bindings, not another device.
*Still lacks:* the machine crate.

**PlayStation** (`crates/top-psx/src/pad.rs`)

| Device | Controls |
| --- | --- |
| `psx-digital` | 14 act: pad ids, with L2 and R2 at 12 and 13 |
| `psx-analog` | the same, L3 and R3 at 14 and 15, `analog` act bit 16; `left-x`, `left-y`, `right-x`, `right-y` abs 0..255 springs to 128, two `Stick` pairs; motors `Strong` and `Weak` |
| `psx-mouse` | two act; `x`, `y` rel |
| `psx-twist` | buttons act; `twist` abs 0..255 springs to 128; analogue buttons abs 0..255 springs to 0, `Trigger` |
| Guns | `Pointer { Aim, Picture }`; other buttons act |

*Amended 2026-12-24:* a port is a connector on the console, and there are four.
Ports 0 and 1 are the controller connectors, and ports 2 and 3 the card slots
of the same sides. `{ port: 2, sockets: [0, 0, 0] }` is the card in the
console's own slot 1. The card sockets of a multitap on side 1 are
`{ port: 2, sockets: [n, 0, 0] }`, n from 1 to 4. A card is never nested behind
a pad on this console. The two card ports declare no controls, so the mapping
page shows nothing for them. A card goes in with `Insert` (tag 46, ADR-0070
§2.4): it has data, and a replay must see the same bytes, which the event names
by their digest. It comes out with `Attach` (tag 43) and device 0. `Attach` has
only a path and a device number, so it plugs a part without data, and device 0
takes any part out. Until both are on main, the family places cards only before
the first cut and offers no change during play.

A pad behind a multitap is `{ port: 0, sockets: [n, 0, 0] }`. The small motor
gives 0 or 65535; the large one its byte times 257. The light of the analogue
mode is `Level::Led`. *Still lacks:* the analogue pad's protocol (P3), the
nested parts (KG1), and the guns' beam position (KG5).

**Dreamcast** (`crates/top-maple/src/device.rs`)

| Device | Controls |
| --- | --- |
| `dc-controller`, ports 0 to 3 | A, B, X, Y, Start and directions act pad; `stick-x`, `stick-y` abs 0..255 springs to 128, `Stick{0}`; `trigger-left`, `trigger-right` abs 0..255 springs to 0, `Trigger` |
| Special controllers | also C, Z, D, the second direction pad, and axes 3 and 4 |
| `dc-vibration`, sockets 1 and 2 | no controls; motor `Strong` |
| `dc-mouse` | three act; `x`, `y`, `wheel` rel |

*Still lacks:* nested units while running (G4, `Attach`), and the vibration
function (MPL-08). The pack also sets a frequency; a host motor has only a
strength, so that is lost.

**Virtual Boy** (`crates/top-vb/src/pad.rs`)

`vb-pad`, port 0: left directions, A, B, L, R, Start and Select act pad; right
directions act bits 16 to 19, `SecondPad`, default the right stick. An option of
bindings puts them on the face buttons (D12). The low battery bit is not a
control. *Still lacks:* the session, which waits for the two views of ADR-0063.

**Nintendo 64** (`crates/top-joybus/src/controller.rs`)

| Device | Controls |
| --- | --- |
| `n64-controller`, ports 0 to 3 | A, B, Start, L, R and directions act pad, Z act bit 12 (L2); the C buttons act bits 16 to 19, `SecondPad`; `stick-x` abs -85..85 * springs to 0; `stick-y` abs 85..-85 *, because up is positive |
| `n64-rumble-pak`, socket 1 | no controls; motor `Strong`, duty over the field |
| `n64-mouse` | two act; `x`, `y` rel |

`Absolute` holds the range that a real stick reaches, about two thirds of the
byte, so a host stick at its end does not give a value that no game expects. No
unknown is filed for that range here: the N64 family files one when it writes
its declaration, and this ADR is not a source for the number.
*Still lacks:* a measured range, and `Insert` for a pak with data during play
(G6).

**Others that need no more than this:** the Intellivision disc (two axes; the
session makes 16 directions of them), CD-i (`Relative` mouse, `Position` tablet,
`Position` screen device), the Master System tablet (`Position` with
`Surface::Own`, #257), Saturn wheel, twin stick and gun, and the Pippin trackball
(`Relative`).

### 13. Order of work

Each step is one pull request. Steps 1 to 9 change nothing in what an existing
family records, plays or shows, except where the row says so.

| # | Content | Proof |
| --- | --- | --- |
| 1 | `DevicePath`, `controls` module, `Device` with tag 42, the three `PortSet` methods with defaults | A golden row for 42; all older golden rows unchanged; a check function for E2 with its own tests. Every existing session answers `Unsupported` |
| 2 | Host sources: L2, R2, L3, R3 and trigger axes | A stored configuration reads back the same; the latched events of every layout are equal before and after |
| 3 | The shared mapping (§5): quantiser, dead zone, stored positions, the generic latch for devices with a declaration, more than two ports | Unit tests of M2 at the ends and at rest; a test device with every kind; the existing latch tests unchanged |
| 4 | Mapping page and settings (§11) for declared devices; the Console panel | Interface tests with the test device; pages of the existing systems pixel-equal |
| 5 | `Level::Rumble` with a path; the desktop drives every port | Game Boy and Game Boy Advance levels equal for port 0. **Visible change:** the controller of a linked second player now vibrates |
| 6 | Pointer: `PointerInput`, `ControlKind::Pointer` replaces `contact_pointer` and the device names for the families that move | The stylus tests and the gun tests unchanged |
| 7 | The light probe (§4.2) | The same field and point give the same level in two window sizes |
| 8 | Bench: routes by host player (§7) | A bench movie of today plays; with two pad families linked to one host player, the event bytes of each seat are the same before and after; one knob drives two seats |
| 9 | `Attach` with tag 43. The PlayStation needs it first, to take a memory card out; then the families with nested parts | Golden row, with device 0 on a card slot as one of its cases; a pak removed and inserted in a recorded movie |
| 10+ | One family at a time, only where it gains: Atari 5200 (its three settings keys and its calibration), Atari paddles, 3DO onto the latch | The family is on the ADR-0042 container first. Its old movies play to the same state, and an old and a new recording of the same moves reach the same state |

Note of 2026-12-24: step 4 is two pull requests.

- **4a:** the mapping page of declared controls, for all games and for one, with
  capture and reset. It brings `FamilyRuntime::ports` (ADR-0064 §2.5), so that the
  page opens without a game. A family adds its own `family/<slug>.rs` afterwards.
- **4b:** the **Adjust** dialog with the stored calibration, and the **Console**
  panel.

With a `Stick` hint, a direction pad and keys drive the control by default. That
came with step 3.

- **Step 1 unblocks the Odyssey session** (its plan's T10, gap K3), and at the
  same time the sessions of the Virtual Boy, Channel F, Dreamcast, Nintendo 64
  and the PlayStation's digital and analogue pads. A session needs only the
  declaration and the event; tests can feed it.
- **Step 3 makes the Odyssey playable** from the desktop with default bindings,
  and step 7 its rifle.
- **For the PlayStation:** step 1 for the session, steps 2 and 3 for the
  desktop, and step 5 for vibration.
- Steps 2, 5 and 6 need only step 1. Step 4 needs 3. Step 7 needs
  only 3 (note of 2026-12-24: a probe is an axis, so it does not wait for the
  pointer of step 6).
- **Steps that ask the guardian for a turn:** 2, 3 and 4, which touch
  `rt/input.rs`, `rt/config.rs` and the mapping page, as every desktop entry
  does; 5, which changes `Level::Rumble` in `top-bus` under the Game Boy
  families; and 8, the bench. Step 1 needs none.

Note of 2026-12-25, on what is next. Steps 1 to 9 are done, in the
order 1 to 4, 7, 6, 5, 8 and 9, and so is the Atari 5200 of step 10 (next note).
Nothing here depends on their order except where the list above says so.

- **The strength of vibration (§11) is done too**, with its test.
- **The rest of step 10 needs the container of ADR-0042.** These families record
  in it now: Mega Drive, Odyssey, Atari 2600, 5200 and 7800, Lynx and the PC
  Engine with HuCards. What each family of step 10 still waits for:

  | Family | What it waits for |
  | --- | --- |
  | Atari 5200 | Nothing: done |
  | Atari 2600, for the paddles | Nothing: done |
  | 3DO | Its profile tag on main, then its row of step 12 of ADR-0042 |

- **The Atari paddles are two pull requests.** The first is the latch for ports of
  both kinds and its page (notes in §5 and §11), with test devices and no family
  on it. Its proof: the latched events of every older layout are equal before and
  after; the other pages stay the same; one bench controller drives a declared
  port and an older one; a movie with both kinds of port in one field replays to
  the same state. The second declares the paddles of the Atari 2600. The paddles
  of the Atari 7800, the Master System and the NES can use the same latch later.
- **Left from step 9:** the recorded movie where a pak goes out and in is one of a
  test machine. A Nintendo 64 movie waits until that family is on the container.

Note of 2026-12-25, on the Atari 5200 (step 10). Each unit of a jack is a
declaration: the stick of the CX52 and the Wico, the directions of the
Masterplay, and the ball. The keypad moved to `Keys` with it (ADR-0067, step 13).

- **Movies.** `Atari5200` and `Trackball` are accepted as before, so container
  movies made with them play. A test records the same moves with both kinds of
  event, for the CX52, the Wico, the Masterplay and the Trak-Ball, and compares
  the state. The motion of a `Device` sample is that of one field: the session
  queues its end together with its start, where the older host sent a second
  report.
- **Settings.** `a5200.port<n>.input`, `.deadzone` and `.calibration` and the two
  `a52_bindings` tables are read once, when the file is opened, and become rows
  of §11 (`rt/config/a5200.rs`). An older build that opens the file afterwards
  shows its own defaults for these controls.
- **Shared types.** `AxisBinding` has one new field, `digital`: a stick that only
  has the ends. `counts` now also works on a control with a spring, where a mouse
  leaves the position instead of letting it return. A changed sensitivity keeps
  the ratio between the sources of a control, because the ball takes a different
  one from the mouse, a key and a stick.
- **Page.** A key with a default pad button, here Start and Pause, has a row
  behind the controls.

Note of 2026-12-25, on the paddles of the Atari 2600 (step 10). They are the
first user of a port on the declared latch beside one on the older layout (§5).
The pair on one plug is one device: two knobs with `Rest::Stays` and two buttons.

- **Movies.** `AtariPaddles` is accepted as before. A test records the same moves
  with both kinds of event, with paddles in both jacks and with a joystick beside
  them in either jack, and compares the state.
- **Where a knob starts.** The machine starts a jack without a sample, at the
  lowest resistance. The session names the middle until the first sample, which
  is where the older host started. The desktop sends that sample in the first
  field, so a state has the place of the knobs.
- **Settings.** The defaults follow the `a26_bindings` rows (§11, "defaults from an
  older binding table"). A held direction and the mouse turn a knob as fast as
  before, to one percent. New: each source has a sensitivity, and a stick places a knob.
- **Shared types.** `FamilyRuntime::control_defaults` gets the rows of the older
  table, empty for a family without one.
- **Player one on the second paddle** (2027-01-01, #5363). The catalogue says so
  for some games. The session then answers `PortSet::binding_hints` with a table
  that has the same controls and other hints, and the default sources of the two
  paddles change places. It changes no event, state or movie.

## Consequences

- A new system writes a table of its controls and one function from
  `DeviceInput` to its machine. It gets the page, the settings, the dead zone,
  the bench and movies with that.
- A device with a declaration needs no `Profile` value, no `Layout` row and no
  latch branch of its own. That removes those places from a family's desktop
  registration (ADR-0064 counts eight places for controls in `rt/config.rs`
  today).
- **Cost: two generations of events live side by side.** The old latch branches
  stay until their family gains from moving, and some never move.
- **Cost: a wide event.** `DeviceInput` is 36 bytes for a device that may use
  one byte. It is sent only on change (R3).
- **Cost: fixed limits.** 32 actions, 8 axes and 3 sockets. A device beyond them
  needs a new tag.
- Speed: a comparison and at most one event per device and field. Nothing is
  added per instruction or per line.

| Item | Effect |
| --- | --- |
| Wire tags | 42 in step 1, 43 in step 9; 1 to 41 unchanged |
| Savestates of existing families | None. No chunk, layout or epoch changes in steps 1 to 9, nor for the Atari 5200 and the paddles of the Atari 2600 |
| Savestates of new families | The family stores its control levels in its own chunk (R4) |
| Movie identity | None. Older builds refuse a movie with `Device` by its tag |
| Settings | New keys in the existing pattern. Only the Atari 5200's old keys move, in step 10 |

## Alternatives considered

| Rejected | Reason |
| --- | --- |
| One event per family, as now | The scenario above: five places to change for each new control |
| Widen `Pad` to 32 bits and add axes to it | A tag's fields never change (`api/wire.rs`), and `Pad` has no nested path |
| One event per control | Half a move when the queue is full; four to six events per field for a common pad |
| A list of (control, value) pairs of any length | Allocation for each sample, and two encodings of one state |
| Analogue values as host fractions (16 bits, -1 to 1), scaled by the family | The rounding moves into each family. A guest value may then have no host value that makes it, and a tool that edits a movie shows numbers the game never sees |
| Record the raw host sample and map on playback | A movie would depend on dead zone, calibration, window and the mapping code of that version |
| A new pointer event | The same fields as `Gun`; two events for one thing, and the families in use would still need the old one |
| The rifle as a pointer, with the light computed inside the machine | The machine has beams and levels, not a picture with an aim, and the plan rejects it (D10). The recorded light is exact in either case |
| Convert old events to `Device` when a movie is read | The converter would have to know each family's old rules for ever. The session that has those rules already accepts the event |
| Send a time for each step inside the field | Needs the shared queue of timed input. It is decided that no family gets its own |
| Defaults written by each family as host bindings | Families would know host devices. `Hint` gives the same result with no host names |

No other emulator was read for this text. The design comes from this repository's
own code and plans.

## Acceptance tests

1. Golden bytes for tag 42, and later 43. The rows for 1 to 41 do not change.
2. A sample with an undeclared bit, an undeclared slot, a value one past a range
   or a gap in its path is refused, and the state hash does not move.
3. The quantiser gives `rest` at 0, `low` and `high` at the ends, and never goes
   back as the input grows, for the ranges 0..255 with rest 128, 0..65535
   without rest, and 85..-85.
4. A recording made with one dead zone, sensitivity and window size plays to the
   same state with others. This is the test of the Game.com pointer, for a stick
   and for a knob.
5. A knob is moved, a state is saved, the knob is moved again and the state is
   loaded: the machine keeps the loaded position until the player moves the
   control, and then continues from there.
6. A movie of each existing family that was recorded before step 1 plays to the
   same hash after each step.
7. With two players, each controller vibrates for its own port. A pack in a
   socket drives the controller that holds it.
8. An Odyssey knob event at a cut acts on the first line that starts at or after
   it (ADR-0047).
9. A settings file with an axis binding opens in a build from before step 4 with
   its other bindings intact.

## Unverified points and decided questions

Not checked: that every session's event match has a last arm that answers
`Unsupported` (step 1 will show it); the sizes in §6; touch screens and pens,
which the Game.com change did not try either.

The guardian decided Q1 to Q7 on acceptance, each as written here.

| # | Question | Decision |
| --- | --- | --- |
| Q1 | Is `Gun` the pointer event for ever, or does a new tag with a path replace it? | Keep `Gun`. Add a tag when a pointer behind a multitap is real (P6) |
| Q2 | `Device` only on change (R3), or every field as `Pad` is sent? | On change. The state is the same, since levels are state |
| Q3 | Does a new device refuse `Pad` (E3), or accept it as its low 16 bits? | Refuse. One door per control. The libretro export builds `Device` from the hints |
| Q4 | Is the light of the rifle taken from the last complete field, which is one field old? | Yes. The rifle's own window is about 16 ms. Look again if a card moves the target faster |
| Q5 | Does a host stick place a knob, or turn it? | Place by default for the Odyssey, as its plan says (D9), with **Turn while held** one click away |
| Q6 | Real sticks do not reach a full circle or square. Is that shape part of the declaration? | Not now. Add it when a measurement of a real stick exists; the N64 range above has none |
| Q7 | Do the old families move to `Device` at all? | Only with a gain for the player. The Atari 5200 first; the rest on request |
