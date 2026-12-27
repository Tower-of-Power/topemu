# TopEmu Native Port Bridge v1 (TPB1)

A port runs as a stopped, headless child of [`topemu --mcp`](mcp.md).
The port owns its simulation, input, picture and PCM. TopEmu owns the MCP
tools, comparison, resampling, file export and checkpoint slots. Neither a
TopEmu library nor a second transport is required.

## Open a session

This MCP script opens two sessions, holds right and A for two frames, then
compares their final pictures and all six frames of audio.

```json
{"steps":[
  {"tool":"session.load_rom","arguments":{"path":"/games/reference","name":"ref"}},
  {"tool":"session.open","arguments":{"system":"native","path":"/ports/demo","name":"pc",
    "args":["--topemu-bridge"],"cwd":"/ports","env":{"DEMO_HEADLESS":"1"},"timeout_ms":30000}},
  {"tool":"compare.step","arguments":{"a":"ref","b":"pc","frames":6,"clear_audio":true,
    "input_a":{"buttons":["right","a"],"hold_frames":2},
    "input_b":{"buttons":["right","a"],"hold_frames":2}}},
  {"tool":"compare.frames","arguments":{"a":"ref","b":"pc","path":"side.png"}},
  {"tool":"compare.audio","arguments":{"a":"ref","b":"pc","mix_path":"split.wav"}},
  {"tool":"session.close","arguments":{"session":"pc"}}
]}
```

**Only use trusted clients, scripts and programs.** A native open executes the
specified file with the server's privileges. Resolve `path` relative to the
server before applying the optional child `cwd`. TopEmu passes arguments
directly. Omission selects `["--topemu-bridge"]`, while `[]` passes no
arguments. String entries in `env` override the inherited environment. Keep
secrets out of arguments, stderr and recorded scripts.

`session.open` keeps existing sessions by default and selects the new one on
success. Use `keep_open: false` to replace the active session. Only explicit
`system: "native"` through this tool launches a port. A ROM load never
executes the file. The per-request deadline covers writing and reading,
including `hello`. It defaults to 30000 ms and accepts 1 through 600000.
A timeout, broken pipe or malformed reply disconnects and reaps the port.
Errors include up to the last 8192 bytes of stderr, drained concurrently.
Closing, replacing or dropping a live session requests shutdown, allows up
to 250 ms, kills the child if still running and waits for it. Run the bridge
in that process. Do not daemonize or pass its pipes to other processes.

## Wire format

Use binary stdin and stdout, including on Windows. One request, one reply,
in order. Flush after each frame. Send diagnostics only to stderr. No
line endings, padding, unsolicited messages or initial greeting.

| Offset | Size | Meaning |
| --- | --- | --- |
| 0 | 4 | ASCII `TPB1` (hex `54 50 42 31`) |
| 4 | 4 | `json_len`, unsigned little-endian, 1 through 4,194,304 |
| 8 | 4 | `bin_len`, unsigned little-endian, 0 through 67,108,864 |
| 12 | `json_len` | One UTF-8 JSON object, no BOM or trailing NUL |
| 12 + `json_len` | `bin_len` | Raw bytes, empty unless specified |

Check both sizes before allocating. Read and write exactly the indicated
byte counts even when a pipe transfers less. Stop on bad magic, invalid
JSON, out-of-range lengths or truncation. Exit on EOF. For example, the
entire successful acknowledgement is 23 bytes.

```text
54 50 42 31 0b 00 00 00 00 00 00 00 7b 22 6f 6b 22 3a 74 72 75 65 7d
```

JSON keys are case-sensitive. Numbers below are non-negative integers
through `u64::MAX` unless bounded further. Ignore unknown response fields
and capability names. Reject an unknown command, unavailable feature or
invalid argument without changing state. Return a header such as
`{"ok":false,"error":"unknown player"}` and no payload. This is a recoverable
refusal. A successful response always has boolean `"ok":true`. The examples
below pair a request with its response. The lines show headers only.

## Tier 1. Five required commands

### hello

```json
{"cmd":"hello","protocol":1}
{"ok":true,"protocol":1,"name":"Demo","width":320,"height":224,"fps_num":60000,"fps_den":1001,"pixel_format":"rgb24","audio_rate_hz":48000,"audio_channels":2,"buttons":["up","down","left","right","a","b","c","d","start","select","coin"],"capabilities":["state","inspect","memory"]}
```

Start cold at frame zero with released buttons. Reject any other protocol
version. Use a nonempty name and list only the Tier 2 features implemented.
Send `[]` for none. Button and capability lists each hold at most 64
nonempty strings of at most 128 UTF-8 bytes each, unique ignoring ASCII
case. The nominal rate is the positive ratio `fps_num / fps_den`, from
1 through 1000 Hz. Audio is stereo at an integer 8000 through 384000 Hz.
These rates and the pixel format stay fixed. Width and height may change
on every step or restore. Each dimension is 1 through 4096, with at most
8,847,360 pixels per picture. To specify a fixed display aspect ratio, include
both `"aspect_num":27` and `"aspect_den":20` for a 27:20 display, for example.
Both must be positive integers. Omit both for square pixels, where the
display ratio follows the current width and height.

### set_input

```json
{"cmd":"set_input","player":0,"buttons":["right","a"]}
{"ok":true}
```

Replace the complete held set for this zero-based player (unsigned 32-bit).
An empty array releases all buttons. Advance no time. MCP accepts the names
case-insensitively and sends their declared spelling. Numeric `buttons` masks
index the hello list starting at bit zero. `md_buttons` and `neogeo_buttons`
use their own layouts and translate by name. `input.console` pulses a
declared button on player zero for the first of one or more requested
frames, preserving held buttons. `coin1` falls back to `coin`.

### step

```json
{"cmd":"step","frames":2}
{"ok":true,"frame_count":2,"width":320,"height":224,"video_bytes":215040,"audio_bytes":6404}
```

Advance exactly N complete frames, starting from the previous boundary.
Only this command advances time. Do not wait for vsync, a display, a sound
device or real time. TopEmu splits longer runs into requests of 1 through
16 frames. The cumulative `frame_count` must increase by N without wrapping.
In the example the payload is 221444 bytes.

1. Return only the final picture, tightly packed left to right, top row
   first. `rgb24` is R,G,B. `rgba32` is R,G,B,A with straight alpha, which
   TopEmu discards. `video_bytes` must equal width × height × 3 or × 4.
2. Append **all** audio produced across N frames, in order. Each stereo
   sample is signed 16-bit left then right, both little-endian. Carry the
   fractional sample clock across calls. Silence can be zero-valued samples.
   If no samples were produced, use `audio_bytes:0`. That count must be
   divisible by four. Both byte counts must sum to `bin_len`.

### reset and shutdown

```json
{"cmd":"reset"}
{"ok":true,"frame_count":0}
{"cmd":"shutdown"}
{"ok":true}
```

Reset to the exact cold state and initial geometry. Clear held inputs,
picture and pending audio. The host reapplies held pads after reset.
No picture is available until the first step. On shutdown flush the reply
and exit immediately.

## Tier 2. Optional capabilities

### state

```json
{"cmd":"save_state"}
{"ok":true}
{"cmd":"load_state"}
{"ok":true,"frame_count":2,"width":320,"height":224,"video_bytes":215040}
```

The save reply carries opaque binary bytes. The load request carries those
same bytes. Include everything needed to reproduce subsequent steps, including
the frame count, RNG and sample clock. Validate the entire state before
applying it. Return the restored picture using the step layout, without PCM.
If the saved picture is unchanged and need not be retransmitted, send
`video_bytes:0` and no payload. TopEmu uses the picture cached at the
checkpoint. For a state loaded from a file, send a picture if immediate
inspection is needed. The host never substitutes a picture from the future.

`state.save` keeps a named slot and optionally writes the raw bytes to a
file. `state.list` enumerates slots. `state.load` clears the capture buffer
and restores slot inputs and the duration remainder. Files use the returned
frame count, a fresh remainder and released host pads. `compare.find_frame`
needs this capability on the searched side when `restore_best` is true
(the default). Pass false to search without restoring.

### inspect

```json
{"cmd":"inspect","query":{"player":0}}
{"ok":true,"data":{"x":14,"y":32,"hp":70,"rng":123,"sound_queue":[]}}
```

A query is absent, text or an object. Read without stepping. The port
defines the query language and may return any JSON value in `data`.
`native.inspect` returns that value together with `session` and `frame`.

### memory

```json
{"cmd":"list_regions"}
{"ok":true,"regions":[{"id":0,"name":"game_state","size":4096,"writable":true}]}
{"cmd":"read_mem","region":0,"offset":16,"len":2}
{"ok":true}
{"cmd":"write_mem","region":0,"offset":16}
{"ok":true}
```

Use stable ids and names, unique by id and by ASCII case-insensitive name.
The `mem-session-` prefix is reserved for host handles. Expose only intended
regions. Offsets and sizes are in bytes. Check permissions and bounds using
`offset <= size && len <= size - offset`. Read without side effects. The read
reply above carries exactly two bytes, for example hex `ab cd`. A write
request carries the bytes to store, for example hex `12 34`. The reply is
empty apart from the header. MCP reads back writes to report `verified`.

`mem.spaces` returns `memories`. Pass `region` as id, name or handle to
`mem.read` or `mem.write`. Omit it only for a single region. For example,
`{"session":"pc","region":0,"offset":16,"len":2}` reads the example range.
Use `"bytes":"1234"` in place of `len` to write. The ordinary `memory.*`
names and arguments work too.

## Implementing in 150 lines (Rust & C)

Budget roughly 150 lines for Tier 1 glue when the port already has a JSON
parser, a single-frame tick and access to packed pixels and PCM. No SDK
is needed. These framing loops leave JSON dispatch and the game hooks to
the port. Parse JSON structurally, independent of key order and whitespace.
In either example the dispatch routine follows this order.

1. Decode `cmd`. Require a successful hello before accepting gameplay commands.
2. Handle the two input/reset operations without ticking. For step, clear a
   temporary PCM vector, tick N times, append samples after each tick, then
   prepend the final picture. Compute the byte counts from those buffers.
3. Return a JSON header, payload and exit flag. For shutdown set the flag.
   Flush even an empty payload. Reject unsupported commands as above.

### Rust

```rust
use std::io::{self, Read, Write};

fn bridge(mut dispatch: impl FnMut(&str, &[u8]) -> io::Result<(String, Vec<u8>, bool)>)
    -> io::Result<()>
{
    let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
    loop {
        let mut p = [0; 12];
        if input.read(&mut p[..1])? == 0 { return Ok(()); }
        input.read_exact(&mut p[1..])?;
        let j = u32::from_le_bytes(p[4..8].try_into().unwrap()) as usize;
        let b = u32::from_le_bytes(p[8..].try_into().unwrap()) as usize;
        if &p[..4] != b"TPB1" || !(1..=4<<20).contains(&j) || b > 64<<20 {
            return Err(io::Error::other("bad frame"));
        }
        let (mut header, mut body) = (vec![0; j], vec![0; b]);
        input.read_exact(&mut header)?;
        input.read_exact(&mut body)?;
        let json = std::str::from_utf8(&header).map_err(io::Error::other)?;
        let (reply, data, quit) = dispatch(json, &body)?;
        if !(1..=4<<20).contains(&reply.len()) || data.len() > 64<<20 {
            return Err(io::Error::other("bad reply length"));
        }
        output.write_all(b"TPB1")?;
        output.write_all(&(reply.len() as u32).to_le_bytes())?;
        output.write_all(&(data.len() as u32).to_le_bytes())?;
        output.write_all(reply.as_bytes())?;
        output.write_all(&data)?;
        output.flush()?;
        if quit { return Ok(()); }
    }
}
```

### C

Use `_setmode(_fileno(stdin), _O_BINARY)` and the same for stdout on Windows.
This loop uses static buffers. The dispatcher returns borrowed output buffers
valid until the next call. Use explicit byte lengths for JSON and binary data.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static uint32_t get32(const uint8_t *p) {
    return p[0] | (uint32_t)p[1]<<8 | (uint32_t)p[2]<<16 | (uint32_t)p[3]<<24;
}
static void put32(uint8_t *p, uint32_t v) {
    for (int i = 0; i < 4; ++i) p[i] = (uint8_t)(v >> (8*i));
}
struct reply { const void *json, *data; size_t j, b; int quit; };
extern struct reply dispatch(const uint8_t *, size_t, const uint8_t *, size_t);

int bridge(void) {
    static uint8_t header[4u<<20], body[64u<<20];
    uint8_t p[12];
    for (;;) {
        size_t n = fread(p, 1, 12, stdin);
        if (!n && feof(stdin)) return 0;
        if (n != 12 || memcmp(p, "TPB1", 4)) return 1;
        uint32_t j = get32(p+4), b = get32(p+8);
        if (!j || j > sizeof header || b > sizeof body) return 1;
        if (fread(header, 1, j, stdin) != j || fread(body, 1, b, stdin) != b) return 1;
        struct reply r = dispatch(header, j, body, b);
        if (!r.j || r.j > sizeof header || r.b > sizeof body) return 1;
        put32(p+4, (uint32_t)r.j);
        put32(p+8, (uint32_t)r.b);
        if (fwrite(p, 1, 12, stdout) != 12 || fwrite(r.json, 1, r.j, stdout) != r.j ||
            (r.b && fwrite(r.data, 1, r.b, stdout) != r.b) || fflush(stdout)) return 1;
        if (r.quit) return 0;
    }
}
```
