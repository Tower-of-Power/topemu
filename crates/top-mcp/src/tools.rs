// SPDX-License-Identifier: MPL-2.0
//! The tool registry: names, arguments and help, in the order clients see.

use crate::{
    Result, Server,
    args::{Args, Kind, Param},
    audio, breakpoints, compare, coverage, input, inspect, io_tools, lspc, movie, native,
    neo_debug, neogeo, ngcd, provenance, run, script,
    server::Output,
    symbols, trace, ym2610,
};

pub(crate) struct Tool {
    pub name: &'static str,
    pub help: &'static str,
    pub params: &'static [Param],
    pub run: fn(&mut Server, &Args) -> Result<Output>,
    pub changes: Changes,
}

/// What a call changes of a machine from outside. While a movie plays, such a
/// call is refused before it runs anything.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Changes {
    /// It reads, runs fields, or goes to another place of the same movie.
    Nothing,
    /// The called session.
    Session,
    /// The called session, when this flag is set.
    With(&'static str),
    /// The session that the second argument names, when the first is given.
    Named(&'static [(&'static str, &'static str)]),
}

impl Tool {
    const fn changes(self, changes: Changes) -> Self {
        Self { changes, ..self }
    }
}

const fn tool(
    name: &'static str,
    help: &'static str,
    params: &'static [Param],
    run: fn(&mut Server, &Args) -> Result<Output>,
) -> Tool {
    Tool {
        name,
        help,
        params,
        run,
        changes: Changes::Nothing,
    }
}

const MD_ANNOTATIONS: Param = Param::new(
    "md_annotations",
    Kind::Boolean,
    "Add MD-family register and vector names. Defaults off.",
);
const NEO_ANNOTATIONS: Param = Param::new(
    "neo_annotations",
    Kind::Boolean,
    "Add Neo Geo names to CPU rows or the v1 asm listing. Defaults off.",
);
const A5: Param = Param::new(
    "a5",
    Kind::Integer,
    "Explicit Neo Geo 68000 A5 base for displacement annotations.",
)
.or(&["A5"]);
const A6: Param = Param::new(
    "a6",
    Kind::Integer,
    "Explicit Neo Geo 68000 A6 base for displacement annotations.",
)
.or(&["A6"]);
const CPU: Param = Param::new(
    "cpu",
    Kind::Text,
    "Processor id from cpu.list. Defaults to the first listed processor.",
)
.or(&["device", "cpuType"]);
const LOG_ACTION: Param = Param::new(
    "action",
    Kind::Text,
    "view (default), enable, clear, or disable and discard the selected collector.",
);
const LOG_FROM: Param = Param::new(
    "from",
    Kind::Integer,
    "Offset within filtered rows, default 0.",
);
const LOG_LIMIT: Param = Param::new(
    "limit",
    Kind::Integer,
    "Rows per page, 1 to 64 (default 16).",
);
const VERSION: Param = Param::new(
    "version",
    Kind::Integer,
    "1 (default) or 2 for frozen physical evidence.",
);
const FILTER: Param = Param::new(
    "filter",
    Kind::Any,
    "V2 filter object: producer, store, generation, start, end, evidence.",
);
const LIMIT: Param = Param::new(
    "limit",
    Kind::Integer,
    "V2 rows per page, 1 to 1024 (default 256).",
);
const CURSOR: Param = Param::new(
    "cursor",
    Kind::Any,
    "Resume using the previous v2 result's _meta cursor.",
);
const MEMORY: Param = Param::new(
    "memory",
    Kind::Text,
    "Memory name or handle from memory.list. Addresses then count from its start. Defaults to the processor's bus.",
)
.or(&["memoryType"]);
const ADDRESS: Param = Param::new(
    "address",
    Kind::Address,
    "A number, 0x or $ hexadecimal text, or a symbol where the game has them.",
);
const PATH: Param = Param::new("path", Kind::Text, "File to write the result to.");
const HANDLE: Param = Param::new(
    "handle",
    Kind::Text,
    "Handle from the matching create call.",
)
.or(&["breakpoint", "watchpoint", "watch"])
.required();
const CONDITION: Param = Param::new(
    "condition",
    Kind::Text,
    "Debugger expression that must be true, on processors whose cpu.list entry has `conditions` or that accept it for a program counter.",
);

const POINT: &[Param] = &[
    CPU,
    MEMORY,
    ADDRESS.required(),
    Param::new(
        "address_end",
        Kind::Address,
        "Last address of the range, inclusive.",
    ),
    Param::new(
        "length",
        Kind::Integer,
        "Length of the range, instead of address_end.",
    ),
    Param::new("access", Kind::Text, "read, write, access or exec."),
    Param::new("on_read", Kind::Boolean, "Watch reads."),
    Param::new("on_write", Kind::Boolean, "Watch writes."),
    Param::new("value", Kind::Integer, "Only a transfer of this value."),
    CONDITION,
    Param::new("name", Kind::Text, "A note returned with each hit."),
    Param::new("break", Kind::Boolean, "Stop the run on a hit."),
    Param::new(
        "log",
        Kind::Boolean,
        "Keep each hit for watch.list, newest 2048.",
    ),
    Param::new(
        "break_after_hits",
        Kind::Integer,
        "Hits to pass before the first stop.",
    ),
];

const REGION: Param = Param::new(
    "region",
    Kind::Any,
    "Native or libretro region id, name or handle from mem.spaces.",
);

const RANGE: &[Param] = &[
    CPU,
    MEMORY,
    REGION,
    ADDRESS.or(&["offset"]),
    Param::new(
        "length",
        Kind::Integer,
        "Bytes to read. Defaults to 16. At most 65536 without `path`.",
    )
    .or(&["len"]),
    Param::new(
        "path",
        Kind::Text,
        "File to write the raw bytes to, instead of returning them.",
    ),
];

const WRITE: &[Param] = &[
    CPU,
    MEMORY,
    REGION,
    ADDRESS.or(&["offset"]).required(),
    Param::new(
        "bytes",
        Kind::Bytes,
        "Array of byte values, or hexadecimal text.",
    )
    .or(&["data", "hex"])
    .required(),
];

const STEP: &[Param] = &[
    CPU,
    Param::new(
        "mode",
        Kind::Text,
        "instruction, over, out, run_to, line or source. MAME accepts field only.",
    ),
    Param::new("address", Kind::Address, "Where run_to stops."),
    Param::new("count", Kind::Integer, "Steps to take. Defaults to 1.").or(&["steps"]),
    Param::new(
        "max_frames",
        Kind::Integer,
        "Frames before a step gives up. Defaults to 60.",
    ),
];

const CDL_START: &[Param] = &[
    CPU,
    Param::new("clear", Kind::Boolean, "Drop what is already logged."),
];

const BIOS: Param = Param::new(
    "bios",
    Kind::Text,
    "A firmware image. Its folder is searched for what the game needs.",
);
const XEGS: Param = Param::new(
    "a8",
    Kind::Any,
    "Atari XEGS accepts loose or ZIP cartridges, without SIO disks. Options include cart_type, video, port1, port2, boot, boot_keys, seed, bios, bios_dir, basic, game, testboot, frames, input_script, state_in, state_out, ram_cheats and rom_cheats.",
);
const BASE_DIR: Param = Param::new(
    "base_dir",
    Kind::Text,
    "Folder that keeps this session's saves.",
);
const SESSION_NAME: Param = Param::new(
    "name",
    Kind::Text,
    "Optional alias for this session (e.g. `neogeo`, `32x`). Implies `keep_open: true` so multiple games stay open side by side.",
);
const OPTIONS: Param = Param::new(
    "options",
    Kind::Any,
    "Core options applied on load. Set odyssey2.model to odyssey2 (NTSC), g7000 (PAL), c52 or brazil. Example {\"neogeo_board\": \"aes\"}. execution_profile.<system> takes exact, play or fast. A value that the game does not offer is refused, and the refusal lists the ones it offers.",
);

const MOVIE: Param = Param::new("path", Kind::Text, "The .topmovie file.")
    .or(&["movie"])
    .required();

const ROM_PARAMS: &[Param] = &[
    Param::new(
        "path",
        Kind::Text,
        "The game file. Set to - for an Atari XEGS launch without a cartridge.",
    )
    .or(&["rom"])
    .required(),
    Param::new(
        "system",
        Kind::Text,
        "System to run it as, when the file does not say. For example md, 32x, mcd, 32xcd, gba, snes, nes, pce, gb, sms, gg.",
    ),
    BIOS,
    XEGS,
    BASE_DIR,
    SESSION_NAME,
    Param::new(
        "keep_open",
        Kind::Boolean,
        "Keep existing sessions open alongside this one. Defaults to true when `name` is set, false otherwise.",
    ),
    OPTIONS,
];

const OPEN_PARAMS: &[Param] = &[
    Param::new(
        "path",
        Kind::Text,
        "Trusted executable for native or mame, otherwise a game file.",
    )
    .or(&["rom"])
    .required(),
    Param::new(
        "system",
        Kind::Text,
        "A console key, native for TPB1, mame for a stock reference or libretro for a trusted core.",
    ),
    Param::new(
        "core",
        Kind::Text,
        "Required with system libretro. A library path or ID from libretro.cores.",
    ),
    BIOS,
    XEGS,
    BASE_DIR,
    SESSION_NAME,
    Param::new(
        "keep_open",
        Kind::Boolean,
        "Keep other sessions open. Defaults to true.",
    ),
    OPTIONS,
    Param::new(
        "args",
        Kind::Strings,
        "Native argument vector replacing the default [\"--topemu-bridge\"].",
    ),
    Param::new("driver", Kind::Text, "MAME driver short name."),
    Param::new("rompath", Kind::Text, "One absolute MAME ROM directory."),
    Param::new(
        "speakers",
        Kind::Any,
        "MAME left and right [{tag, channel}, {tag, channel}]. Repeat for mono.",
    ),
    Param::new(
        "bindings",
        Kind::Any,
        "MAME digital fields [{port, button, tag, mask, token, key?}]. Zero-based pad bits; optional `key` names a keyboard/button binding for input.key.",
    ),
    Param::new(
        "media",
        Kind::StringMap,
        "Optional MAME media slots mapping a validated slot name (e.g. cart, flop1, cass, quik) to a file path or softlist item.",
    ),
    Param::new(
        "slots",
        Kind::StringMap,
        "Optional MAME device selections by slot name, e.g. joy1 mapped to joy. Omit for driver defaults.",
    ),
    Param::new(
        "rotate",
        Kind::Integer,
        "Optional MAME frame clockwise rotation in degrees (0, 90, 180, or 270; default 0). Mutually exclusive with upright.",
    ),
    Param::new(
        "upright",
        Kind::Boolean,
        "Optional MAME upright orientation transform using screen:orientation() (default false). Mutually exclusive with rotate.",
    ),
    Param::new("cwd", Kind::Text, "Native working directory."),
    Param::new(
        "env",
        Kind::StringMap,
        "Native environment overrides. Inherits the server environment.",
    ),
    Param::new(
        "timeout_ms",
        Kind::Integer,
        "Native or MAME per-request timeout in milliseconds (1..600000, default 30000).",
    ),
];

pub(crate) const TOOLS: &[Tool] = &[
    tool(
        "session.open",
        "Open a game alongside existing sessions. Native ports, MAME and in-process libretro cores run with the server's privileges.",
        OPEN_PARAMS,
        io_tools::open_session,
    ),
    tool(
        "libretro.cores",
        "List local libretro core IDs, paths and metadata without loading any library.",
        &[],
        io_tools::libretro_cores,
    ),
    tool(
        "session.close",
        "Close the selected session or all sessions.",
        &[Param::new(
            "all",
            Kind::Boolean,
            "Close every open session.",
        )],
        io_tools::shutdown,
    ),
    tool(
        "native.inspect",
        "Read semantic state at the current native frame.",
        &[Param::new(
            "query",
            Kind::Any,
            "Optional port-specific string or object.",
        )],
        native::inspect,
    ),
    tool(
        "session.load_rom",
        "Open a cartridge or disc image, stopped before its first frame unless initial fields are requested. Give `name` or `keep_open: true` to hold multiple sessions side by side; otherwise replaces the active session. Saves are discarded unless base_dir is given.",
        ROM_PARAMS,
        io_tools::load_rom,
    ),
    tool(
        "session.list",
        "List all open sessions, their aliases, systems, frames and nominal rates.",
        &[],
        io_tools::list_sessions,
    ),
    tool(
        "session.select",
        "Make another open session the default target when `session` is omitted.",
        &[Param::new(
            "target",
            Kind::Text,
            "Session handle or alias from session.load_rom / session.list.",
        )
        .required()],
        io_tools::select_session,
    ),
    tool(
        "session.options",
        "List core options exposed by the open session (keys, defaults, allowed values).",
        &[],
        io_tools::list_options,
    ),
    tool(
        "session.load_module",
        "Accepted for Exodus scripts and does nothing. TopEmu has no system modules.",
        &[Param::new("path", Kind::Text, "Ignored.")],
        io_tools::load_module,
    ),
    tool(
        "session.info",
        "The open session, its processors and where it stopped.",
        &[],
        io_tools::info,
    ),
    tool(
        "session.reset",
        "Reset the console. Breakpoints and logs stay.",
        &[Param::new(
            "kind",
            Kind::Text,
            "power or soft. Defaults to power.",
        )],
        io_tools::reset,
    )
    .changes(Changes::Session),
    tool(
        "session.shutdown",
        "Close the targeted session, or all open sessions with `all: true`.",
        &[Param::new(
            "all",
            Kind::Boolean,
            "Close every open session. Defaults to false.",
        )],
        io_tools::shutdown,
    ),
    tool(
        "session.set_option",
        "Change a core option of the running session, by its settings key.",
        &[
            Param::new("key", Kind::Text, "Option key.").required(),
            Param::new("value", Kind::Text, "Option value.").required(),
        ],
        io_tools::set_option,
    )
    .changes(Changes::Session),
    tool(
        "run.step_frames",
        "Run frames, then stop. A breakpoint ends the run early and is returned as breakpoint_hit.",
        &[
            Param::new("frames", Kind::Integer, "Frames to run. Defaults to 1."),
            Param::new("reset", Kind::Boolean, "Power cycle first."),
        ],
        run::step_frames,
    )
    .changes(Changes::With("reset")),
    tool(
        "run.step_until",
        "Step frames until the picture changes (`change`), stops changing (`stable`), or is no longer a single solid color (`non_solid`).",
        &[
            Param::new(
                "mode",
                Kind::Text,
                "change, stable or non_solid. Defaults to change.",
            ),
            Param::new(
                "max_frames",
                Kind::Integer,
                "Maximum frames to step before giving up. Defaults to 300.",
            ),
            Param::new(
                "stable_frames",
                Kind::Integer,
                "Consecutive identical checks needed for `stable`. Defaults to 4.",
            ),
            Param::new(
                "check_every",
                Kind::Integer,
                "Frames between picture checks. Defaults to 1.",
            ),
        ],
        run::step_until,
    ),
    tool(
        "run.step",
        "Step one processor. Breakpoints still apply.",
        STEP,
        run::step,
    ),
    tool("run.step_device", "Same as run.step.", STEP, run::step),
    tool(
        "run.status",
        "Frame and clock at the current stop.",
        &[],
        run::status,
    ),
    tool(
        "run.start",
        "Not offered. Time passes only inside run calls.",
        &[],
        run::free_run,
    ),
    tool(
        "run.stop",
        "The machine already rests between calls. Returns its status.",
        &[],
        run::halt,
    ),
    tool(
        "cpu.list",
        "Processors the debugger can see.",
        &[],
        inspect::list_cpus,
    ),
    tool(
        "cpu.registers",
        "Registers of one processor. `changed` compares with the previous call.",
        &[
            CPU,
            Param::new(
                "register",
                Kind::Text,
                "MAME only. Exact integer state name on device cpu.",
            ),
        ],
        inspect::registers,
    ),
    tool(
        "cpu.write_registers",
        "Set registers of one processor, all or none.",
        &[
            CPU,
            Param::new("values", Kind::Any, "Object of register name to value.").required(),
        ],
        inspect::write_registers,
    )
    .changes(Changes::Session),
    tool(
        "cpu.read_memory",
        "Read through a processor's bus, without side effects.",
        RANGE,
        inspect::read_tool,
    ),
    tool(
        "cpu.write_memory",
        "Write memory and read it back. `verified` says whether it took.",
        WRITE,
        inspect::write_tool,
    )
    .changes(Changes::Session),
    tool(
        "symbols.scope",
        "Discover the current MD-family CPU window for symbols.load or symbols.export.",
        &[CPU.required(), ADDRESS.required(), MD_ANNOTATIONS],
        symbols::discover,
    ),
    tool(
        "symbols.load",
        "Replace verified mappings' user labels and source rows atomically. Text formats fill the mapping in `scope`. Format elf reads a linked SH-2 program and fills every current mapping of its storage, or only `scope`.",
        &[
            Param::new("input", Kind::Text, "Symbol file contents, in base64 for convsym_deb2 and elf."),
            Param::new("path", Kind::Text, "Local file for elf, instead of input."),
            Param::new("format", Kind::Text, "map, nm, ld, as_lst, convsym_log, convsym_deb2, mlb, json (topemu.symbols/1) or elf (big-endian SH ELF32).").required(),
            Param::new("cpu", Kind::Text, "Processor id from cpu.list. Omit for a physical MD MLB store."),
            symbols::SCOPE,
            ngcd::SEGMENT, ngcd::GENERATION,
            symbols::SPACE,
            Param::new("origin", Kind::Text, "Provenance label. Defaults to the file name of path, or inline. Not for json."),
        ],
        symbols::load,
    ),
    tool(
        "symbols.export",
        "Export one verified mapping's loaded labels in a stable order, for symbols.load.",
        &[
            Param::new("format", Kind::Text, "json (topemu.symbols/1) or mlb. Defaults to json."),
            Param::new("cpu", Kind::Text, "Processor id from cpu.list. Omit for a physical MD MLB store."),
            symbols::SCOPE.required(),
            ngcd::SEGMENT, ngcd::GENERATION,
            symbols::SPACE,
            Param::new("path", Kind::Text, "File for the json document. Not for mlb."),
        ],
        symbols::export,
    ),
    tool(
        "cpu.disassemble",
        "Disassemble from an address, or from the program counter.",
        &[
            ngcd::SEGMENT,
            ngcd::GENERATION,
            NEO_ANNOTATIONS, A5, A6, MD_ANNOTATIONS,
            CPU,
            ADDRESS,
            symbols::SCOPE,
            Param::new("count", Kind::Integer, "Instructions. Defaults to 16."),
        ],
        inspect::disassemble,
    ),
    tool(
        "md.detect_compression",
        "Find structural Kosinski and Nemesis candidates in consumed Mega Drive 68000 code. Call during disasm.start edges=true capture. Optional provenance.control adds Work RAM DMA writer hints.",
        &[],
        crate::md::detect_compression,
    ),
    tool(
        "md.dma_provenance",
        "Read ordered Mega Drive VDP DMA bytes, commit-time asset roles, sampled sources and Work RAM staging writers. Enable capture with provenance.control.",
        &[
            Param::new("target", Kind::Text, "Optional vram, cram or vsram."),
            Param::new("start", Kind::Integer, "First physical destination byte (inclusive)."),
            Param::new("end", Kind::Integer, "Exclusive physical destination end. Supply with start."),
            Param::new("cursor", Kind::Text, "Continuation returned by the previous page."),
            Param::new("limit", Kind::Integer, "Bytes per page, 1 to 128 (default 64)."),
        ],
        crate::md::dma_provenance,
    ),
    tool(
        "md.mars_provenance",
        "Read retained 32X cartridge writers or FIFO drains. Enable capture with provenance.control.",
        &[
            Param::new("stream", Kind::Text, "writers (default) or drains."),
            Param::new("cursor", Kind::Text, "Continuation from a page of the same stream."),
            Param::new("limit", Kind::Integer, "Rows per page, 1 to 128 (default 64)."),
        ],
        crate::md::mars_provenance,
    ),
    tool(
        "md.svp_state",
        "Read SSP1601 registers, port latches and store sizes on an SVP cartridge.",
        &[],
        crate::md::svp_state,
    ),
    tool(
        "memory.svp_read",
        "Read physical bytes on an SVP cartridge without accessing a port.",
        &[
            Param::new("store", Kind::Text, "iram, irom, cart, ram0, ram1, data or dram.").required(),
            Param::new("offset", Kind::Integer, "Byte offset from store start, default 0."),
            Param::new("length", Kind::Integer, "Bytes, 1 to 65536 (default 16)."),
        ],
        crate::md::svp_read,
    ),
    tool(
        "disasm.ssp1601",
        "List backed SSP1601 program words on an SVP cartridge.",
        &[
            Param::new("address", Kind::Integer, "16-bit word address, default current PC."),
            Param::new("count", Kind::Integer, "Instructions, 1 to 4096 (default 16)."),
        ],
        crate::md::ssp1601,
    ),
    tool(
        "md.dump_z80_driver",
        "List Z80 code from physical Mega Drive Sound RAM at the stopped cut.",
        &[
            Param::new("offset", Kind::Integer, "Physical byte offset, default 0."),
            Param::new("length", Kind::Integer, "Bytes, default through the end of 8 KiB."),
            Param::new(
                "entry_points",
                Kind::Any,
                "Array of physical offsets to start linear listings. Defaults to [offset].",
            ),
            Param::new("path", Kind::Text, "Local file for the selected raw bytes."),
        ],
        crate::md::dump_z80_driver,
    ),
    tool(
        "mem.spaces",
        "List memory spaces, including native and libretro regions.",
        &[],
        inspect::list_memories,
    ),
    tool(
        "mem.read",
        "Read bytes from a memory, native region or read-only libretro region.",
        RANGE,
        inspect::read_tool,
    ),
    tool(
        "mem.write",
        "Write and verify bytes in a memory or native region.",
        WRITE,
        inspect::write_tool,
    )
    .changes(Changes::Session),
    tool(
        "memory.list",
        "Memories of this system, with handles, sizes and which accept writes.",
        &[],
        inspect::list_memories,
    ),
    tool(
        "memory.read",
        "Read a memory from its own start.",
        RANGE,
        inspect::read_tool,
    ),
    tool(
        "memory.write",
        "Write memory and read it back. `verified` says whether it took.",
        WRITE,
        inspect::write_tool,
    )
    .changes(Changes::Session),
    tool(
        "memory.track_writers",
        "Record the last writer of every byte, from now on.",
        &[Param::new("enabled", Kind::Boolean, "Defaults to true.")],
        inspect::track_writers,
    ),
    tool(
        "memory.last_writer",
        "What last wrote a byte. Needs memory.track_writers before the run.",
        &[CPU, MEMORY, ADDRESS.required()],
        inspect::last_writer,
    ),
    tool(
        "provenance.control",
        "Inspect, enable, disable, or clear bounded ordered transfer and writer provenance capture.",
        &[
            Param::new(
                "action",
                Kind::Text,
                "status (default), enable, disable, or clear.",
            ),
            Param::new(
                "capacity",
                Kind::Integer,
                "Ring capacity, 1 to 256 (default 256). Valid only with action enable.",
            ),
        ],
        provenance::control,
    ),
    tool(
        "provenance.query",
        "Query retained ordered transfer and writer provenance records at a stopped cut with lossless decimal offsets and overflow reporting.",
        &[
            Param::new(
                "filter",
                Kind::Any,
                "Optional filter object: producer, kind, destination_store, destination_start, destination_end, destination_segment, destination_ordinal, source_store, source_start, source_end, source_segment, source_ordinal, min_seq, max_seq.",
            ),
            Param::new(
                "from",
                Kind::Integer,
                "Zero-based offset within matched records (default 0).",
            ),
            Param::new(
                "limit",
                Kind::Integer,
                "Records per page, 1 to 256 (default 64).",
            ),
            Param::new(
                "order",
                Kind::Text,
                "oldest_first (default) or newest_first.",
            ),
        ],
        provenance::query,
    ),
    tool(
        "provenance.chain",
        "Trace backward multi-hop transfer provenance for a destination physical range and optional ADR-0086 generation.",
        &[
            Param::new("store", Kind::Integer, "Destination physical store id.").required(),
            Param::new(
                "start",
                Kind::Text,
                "Inclusive destination byte offset as a canonical unsigned decimal string.",
            )
            .required(),
            Param::new(
                "end",
                Kind::Text,
                "Exclusive destination byte offset as a canonical unsigned decimal string.",
            )
            .required(),
            Param::new(
                "segment",
                Kind::Text,
                "Optional continuity segment as a canonical unsigned decimal string (requires ordinal).",
            ),
            Param::new(
                "ordinal",
                Kind::Text,
                "Optional generation ordinal as a canonical unsigned decimal string (requires segment).",
            ),
            Param::new(
                "max_depth",
                Kind::Integer,
                "Maximum backward hops to follow, 1 to 64 (default 16).",
            ),
        ],
        provenance::chain,
    ),
    tool(
        "breakpoint.create",
        "Stop when a processor reaches an address.",
        POINT,
        breakpoints::create_break,
    ),
    tool(
        "breakpoint.list",
        "Breakpoints, with hit counts and whether the session still holds them.",
        &[CPU],
        breakpoints::list_breaks,
    ),
    tool(
        "breakpoint.delete",
        "Remove a breakpoint.",
        &[HANDLE],
        breakpoints::delete_break,
    ),
    tool(
        "watchpoint.create",
        "Watch memory accesses. Stops on a hit unless break is false. Watches writes unless told otherwise.",
        POINT,
        breakpoints::create_watchpoint,
    ),
    tool(
        "watchpoint.list",
        "Watchpoints, with hit counts.",
        &[CPU],
        breakpoints::list_watchpoints,
    ),
    tool(
        "watchpoint.delete",
        "Remove a watchpoint.",
        &[HANDLE],
        breakpoints::delete_watch,
    ),
    tool(
        "watch.create",
        "Like watchpoint.create, but logs hits without stopping unless break is true.",
        POINT,
        breakpoints::create_watch,
    ),
    tool(
        "watch.list",
        "Watchpoints and the logged hits.",
        &[CPU],
        breakpoints::list_watches,
    ),
    tool(
        "watch.clear",
        "Drop the logged hits.",
        &[],
        breakpoints::clear_events,
    ),
    tool(
        "watch.delete",
        "Remove a watchpoint.",
        &[HANDLE],
        breakpoints::delete_watch,
    ),
    tool(
        "trace.enable",
        "Record executed instructions in a ring that keeps the newest.",
        &[
            CPU,
            Param::new(
                "length",
                Kind::Integer,
                "Instructions kept. Defaults to 4096, at most 65536.",
            ),
            Param::new(
                "registers",
                Kind::Boolean,
                "Keep registers with each instruction.",
            ),
            Param::new(
                "include_text",
                Kind::Boolean,
                "Accepted for ares scripts. The text is always included.",
            ),
        ],
        trace::enable,
    ),
    tool(
        "trace.disable",
        "Stop recording and drop the trace.",
        &[],
        trace::disable,
    ),
    tool(
        "trace.clear",
        "Drop the trace and keep recording.",
        &[],
        trace::clear,
    ),
    tool(
        "trace.get",
        "Recorded instructions with sampled mapping context when available, oldest first. The same entries come as `entries` and `lines`.",
        &[
            ngcd::SEGMENT,
            ngcd::GENERATION,
            CPU, MD_ANNOTATIONS, symbols::SCOPE,
            Param::new(
                "limit",
                Kind::Integer,
                "Entries to return. Defaults to 100, at most 5000.",
            ),
            Param::new(
                "from",
                Kind::Integer,
                "First entry to return. Defaults to the newest `limit`.",
            ),
        ],
        trace::get,
    ),
    tool(
        "trace.diff",
        "Find the first difference between two stopped instruction traces, starting at exact sequence numbers. Compares captured mappings by value. Never runs either session.",
        &[
            Param::new("a", Kind::Text, "First session handle or alias.").required(),
            Param::new("b", Kind::Text, "Second session handle or alias.").required(),
            Param::new("cpu_a", Kind::Text, "Processor id in a.").required(),
            Param::new("cpu_b", Kind::Text, "Processor id in b.").required(),
            Param::new("seq_a", Kind::Integer, "First trace.get seq in a.").required(),
            Param::new("seq_b", Kind::Integer, "First trace.get seq in b.").required(),
            Param::new("epoch_a", Kind::Integer, "Expected trace.get epoch in a."),
            Param::new("epoch_b", Kind::Integer, "Expected trace.get epoch in b."),
            Param::new("before", Kind::Integer, "Preceding instructions, 0 to 16. Default 3."),
            Param::new("after", Kind::Integer, "Following instructions, 0 to 16. Default 3."),
            Param::new("registers", Kind::Strings, "Captured register names, or [`*`] for common registers. Default none."),
            Param::new("ticks", Kind::Boolean, "Compare elapsed ticks from each anchor in compatible domains."),
            Param::new("mapping_a", Kind::StringMap, "Resolved fetch identity by decimal seq in a."),
            Param::new("mapping_b", Kind::StringMap, "Resolved fetch identity by decimal seq in b."),
        ],
        trace::diff,
    ),
    tool(
        "trace.start",
        "Open a time window that trace.stop measures.",
        &[CPU],
        trace::start_window,
    ),
    tool(
        "trace.stop",
        "Close the time window and return its frames and master clocks.",
        &[Param::new("handle", Kind::Text, "Handle from trace.start.")],
        trace::stop_window,
    ),
    tool(
        "trace.list",
        "The open time window and the instruction trace settings.",
        &[],
        trace::list_windows,
    ),
    tool(
        "cdl.start",
        "Log which bytes run and which are read or written.",
        CDL_START,
        coverage::start,
    ),
    tool(
        "cdl.stop",
        "Stop logging and keep the result for export.",
        &[CPU],
        coverage::stop,
    ),
    tool("cdl.clear", "Drop the log.", &[], coverage::clear),
    tool(
        "cdl.status",
        "Logged code and data bytes, by memory.",
        &[CPU],
        coverage::status,
    ),
    tool(
        "cdl.get",
        "Log flags for a few bytes, or a page of physical ranges in v2.",
        &[VERSION, FILTER, LIMIT, CURSOR, CPU,
            MEMORY,
            Param::new(
                "offset",
                Kind::Integer,
                "First byte in the memory. Defaults to 0.",
            ),
            Param::new(
                "length",
                Kind::Integer,
                "Bytes. Defaults to 16, at most 16384.",
            ),
        ],
        coverage::get,
    ),
    tool(
        "cdl.export",
        "Summarize the log of one memory, and write every flag to `path`.",
        &[
            MEMORY, PATH, VERSION, FILTER, LIMIT, CURSOR, CPU,
            Param::new(
                "format",
                Kind::Text,
                "V2 only. json (default), mesen (CDLv2) or bizhawk (GEN) to write a CDL file to `path` and return its loss report.",
            ),
        ],
        coverage::export,
    ),
    tool(
        "disasm.configure",
        "Limit disasm.export to an address range.",
        &[
            CPU,
            Param::new("start", Kind::Integer, "First address. Defaults to 0."),
            Param::new("end", Kind::Integer, "Address after the last one."),
        ],
        coverage::configure,
    ),
    tool(
        "disasm.start",
        "Start logging disassembly evidence. Stand-alone Mega Drive can also record observed transfers.",
        &[
            CPU,
            Param::new("clear", Kind::Boolean, "Drop what is already logged."),
            Param::new("edges", Kind::Boolean, "Capture observed Mega Drive family or Neo Geo control flow for version 2. Defaults to false."),
        ],
        coverage::start,
    ),
    tool("disasm.stop", "Same as cdl.stop.", &[CPU], coverage::stop),
    tool(
        "disasm.analyze",
        "Run deterministic bounded control-flow analysis on frozen v2 evidence or v1 logged memory. Preserves observed facts and tags static discoveries as static_reachable.",
        &[
            VERSION,
            CPU,
            FILTER,
            MEMORY,
            Param::new(
                "start",
                Kind::Integer,
                "V1 only. First byte offset to analyze. Defaults to configured start or 0.",
            ),
            Param::new(
                "end",
                Kind::Integer,
                "V1 only. Exclusive end offset to analyze.",
            ),
            Param::new(
                "entry_points",
                Kind::Any,
                "Optional explicit user entry points. V1: array of addresses. V2: array of objects {producer, store, generation, offset, logical?, mapping_revision?}.",
            ),
            Param::new(
                "windows",
                Kind::Any,
                "V2 only. Optional array of linear mapping windows {producer, store, generation, logical_start, logical_end, physical_start, mapping_revision?}.",
            ),
            Param::new(
                "max_instructions",
                Kind::Integer,
                "Maximum instructions decoded by the worklist (1 to 65536, default 4096).",
            ),
            Param::new(
                "max_regions",
                Kind::Integer,
                "Maximum regions admitted by analysis (1 to 65536, default 8192).",
            ),
            Param::new(
                "max_xrefs",
                Kind::Integer,
                "Maximum xrefs admitted by analysis (1 to 131072, default 16384).",
            ),
            Param::new(
                "max_worklist",
                Kind::Integer,
                "Maximum pending worklist entries (1 to 65536, default 8192).",
            ),
        ],
        coverage::analyze,
    ),
    tool(
        "disasm.status",
        "Same as cdl.status.",
        &[CPU],
        coverage::status,
    ),
    tool(
        "disasm.export",
        "Export logged code and data. json gives regions, text a region table. For asm, check dialect: source assembles, listing is for reading. Neo Geo listings use physical byte offsets and omit unresolved PC-relative targets.",
        &[
            NEO_ANNOTATIONS, A5, A6, MD_ANNOTATIONS,
            VERSION, FILTER, LIMIT, CURSOR, CPU,
            symbols::SCOPE, ADDRESS,
            Param::new("count", Kind::Integer, "Rows for an MD CPU assembly listing."),
            MEMORY,
            Param::new(
                "format",
                Kind::Text,
                "json, text or asm in v1; json, layout (placement manifest), vasm, asl, asm68k or gnu_as (byte-exact source) or sega2asm (Mega Drive YAML project) in v2. Defaults to json.",
            ),
            Param::new("dialect", Kind::Text, "Required for vasm (vasmm68k_mot or vasmz80_std), asl (asl_68000 or asl_z80), asm68k (asm68k_68000) and gnu_as (m68k_elf_as or sh_elf_as)."),
            Param::new("path", Kind::Text, "File for the full export."),
            Param::new(
                "max_regions",
                Kind::Integer,
                "Regions returned inline. Defaults to 1000.",
            ),
            Param::new(
                "include_unknown",
                Kind::Boolean,
                "Include gaps between logged bytes.",
            ),
        ],
        coverage::disassembly,
    ),
    tool(
        "input.set",
        "Hold these controls and release the others. Accepts joystick directions and fire, CX52 and ColecoVision digits * #, XEGS start/select/option, Intellivision disc compass points, top/bottom-left/bottom-right and digits/clear/enter, and Odyssey² digits on port 0. On the Atari 2600 the controller in the jack decides: a keypad takes 0 through 9, * and #, and with a driving controller `b` is fire and `left` or `right` turns the wheel one step at once and then one in every four frames while it is held.",
        &[
            Param::new("port", Kind::Integer, "Port, from 0."),
            Param::new(
                "buttons",
                Kind::Any,
                "Native names from session.info, or RetroPad names (b, y, select, start, up, down, left, right, a, x, l, r, l2, r2, l3, r3) as an array, an object of name to true or false, or a mask.",
            ),
            Param::new(
                "md_buttons",
                Kind::Any,
                "The same with Mega Drive names: a, b, c, x, y, z, start, mode and directions.",
            ),
            Param::new(
                "neogeo_buttons",
                Kind::Any,
                "The same with Neo Geo names: a, b, c, d, start, select and directions.",
            ),
            Param::new(
                "knobs",
                Kind::Any,
                "Places of the two Atari 2600 paddles on the port, 0 through 65535 each, as [first, second]. They stay there until the next `knobs`. Some games give player one the second paddle.",
            ),
            Param::new(
                "axes",
                Kind::Any,
                "Places of analog controls as an object of name to number, in the range of the device, for example {\"steering\":64}. The next input.set releases them. A wrong name or number lists the axes of the port. An Atari 2600 or 7800 light gun and any port of a libretro session take the pixel to aim at as {\"x\":80,\"y\":96}, and `b` is the trigger.",
            ),
        ],
        input::set_input,
    )
    .changes(Changes::Session),
    tool(
        "input.tap",
        "Press and hold buttons for `hold_frames`, release them, and optionally wait `wait_frames`.",
        &[
            Param::new("port", Kind::Integer, "Port, from 0."),
            Param::new(
                "buttons",
                Kind::Any,
                "Native or RetroPad button names, map or mask.",
            ),
            Param::new(
                "md_buttons",
                Kind::Any,
                "Mega Drive button names, map or mask.",
            ),
            Param::new(
                "neogeo_buttons",
                Kind::Any,
                "Neo Geo button names (a, b, c, d, start, select, directions), map or mask.",
            ),
            Param::new(
                "hold_frames",
                Kind::Integer,
                "Frames to hold the buttons down. Defaults to 4.",
            ),
            Param::new(
                "wait_frames",
                Kind::Integer,
                "Frames to run after releasing. Defaults to 0.",
            ),
        ],
        input::tap_input,
    )
    .changes(Changes::Session),
    tool(
        "input.key",
        "Press, release, or tap one Odyssey² keyboard key, Atari 2600 keypad key, CX52/ColecoVision/Intellivision keypad key, arcade Mahjong key, or MAME keyboard/digital binding without changing the other held controls.",
        &[
            Param::new(
                "key",
                Kind::Text,
                "Key label (e.g. 1 or ENTER), or on MAME a bound `key`, MAME `token`, or RetroPad name.",
            )
            .required(),
            Param::new(
                "pressed",
                Kind::Boolean,
                "True to press (default), false to release.",
            )
            .or(&["down"]),
            Param::new(
                "port",
                Kind::Integer,
                "Port, from 0. Use 0 for console keyboards; omit on MAME to match an unambiguous binding across ports.",
            ),
            Param::new(
                "hold_frames",
                Kind::Integer,
                "Optional frames (1 to 600) to hold the key before releasing it while keeping other held controls.",
            ),
            Param::new(
                "wait_frames",
                Kind::Integer,
                "Optional frames (0 to 10000) to run after releasing a `hold_frames` key tap.",
            ),
        ],
        input::key_input,
    )
    .changes(Changes::Session),
    tool(
        "input.console",
        "Trigger a cabinet or console switch action (Arcade coin1..coin4, service, test, tilt, start1, start2, or Neo Geo MVS `coin1`, `coin2`, `coin3`, `coin4`, `service`, `test`, `next_game`, `prev_game`, console buttons like `select`/`reset`/`pause`, or Atari 2600 and 7800 switches like `right_difficulty_a`).",
        &[
            Param::new(
                "action",
                Kind::Text,
                "Cabinet or console switch action name.",
            )
            .required(),
            Param::new(
                "step_frames",
                Kind::Integer,
                "Step 1 to 600 frames, default 1. Arcade switches and Atari buttons stay down for the stepped frames. Arcade and Neo Geo cabinet switches also accept 0 to step later.",
            ),
        ],
        input::console_input,
    )
    .changes(Changes::Session),
    tool(
        "input.get",
        "Buttons and axes held by input.set.",
        &[],
        input::get_input,
    ),
    tool(
        "media.tray",
        "Open or close the disc tray.",
        &[Param::new("open", Kind::Boolean, "Defaults to true.")],
        io_tools::tray,
    )
    .changes(Changes::Session),
    tool(
        "media.insert",
        "Choose a disc of the set.",
        &[Param::new("index", Kind::Integer, "Disc, from 0.").required()],
        io_tools::insert,
    )
    .changes(Changes::Session),
    tool(
        "media.tape",
        "Control a cassette. Atari 2600 Supercharger keys take effect when the game next runs. MAME returns the immediate parked result in status.tape with position and length in seconds.",
        &[
            Param::new(
                "action",
                Kind::Text,
                "play, stop, rewind, cue (Supercharger only) or status (MAME only). rewind and cue leave the tape stopped.",
            )
            .required(),
            Param::new("tag", Kind::Text, "Exact MAME cassette device tag. Required for multiple decks."),
            Param::new(
                "load",
                Kind::Integer,
                "For cue: position of the load on the tape, from 0.",
            ),
        ],
        io_tools::tape,
    )
    .changes(Changes::Session),
    tool(
        "video.screenshot",
        "The last completed frame as PNG, optionally cropped, nearest-neighbor scaled, or overlaid with a pixel coordinate grid.",
        &[
            PATH,
            Param::new(
                "inline",
                Kind::Boolean,
                "Return the image too. Defaults to true without `path`.",
            ),
            Param::new(
                "crop",
                Kind::Any,
                "Optional rectangle {\"x\", \"y\", \"width\", \"height\"} in native pixels.",
            ),
            Param::new(
                "scale",
                Kind::Integer,
                "Integer nearest-neighbor zoom factor (1 to 4). Defaults to 1.",
            ),
            Param::new(
                "grid",
                Kind::Integer,
                "Overlay a coordinate grid with rulers every N native pixels (8 to 64).",
            ),
        ],
        io_tools::screenshot,
    ),
    tool(
        "video.analyze",
        "Summarize the last completed frame: dimensions, active non-black bounds/borders, unique colors, dominant palette entries and luma stats.",
        &[Param::new(
            "crop",
            Kind::Any,
            "Optional rectangle {\"x\", \"y\", \"width\", \"height\"} in native pixels.",
        )],
        io_tools::analyze_frame,
    ),
    tool(
        "video.export_frame",
        "The last completed frame as binary PPM (P6).",
        &[PATH],
        io_tools::export_frame,
    ),
    tool(
        "debug.events",
        "Neo Geo raster events or bus telemetry. Each stream has independent capture controls.",
        &[
            LOG_ACTION,
            Param::new("stream", Kind::Text, "events (default) or bus."),
            Param::new("category", Kind::Text, "Events: lspc, palette, irq, mailbox, ym, cd, dma, reset. Bus: wait, irq, mailbox, watchdog, dma."),
            Param::new("field", Kind::Integer, "Raster events in this field."),
            Param::new("line", Kind::Integer, "Raster events on this physical line."),
            LOG_FROM,
            LOG_LIMIT,
        ],
        neo_debug::events,
    ),
    tool(
        "debug.faults",
        "Neo Geo guest fault detectors, evidence and observed findings.",
        &[
            LOG_ACTION,
            Param::new("kind", Kind::Text, "Detector id, e.g. neo-vram-spacing."),
            LOG_FROM,
            LOG_LIMIT,
        ],
        neo_debug::faults,
    ),
    tool(
        "debug.profile",
        "Neo Geo two-CPU profile with sampled mappings when available, cost, loss and stack discontinuities per CPU.",
        &[
            LOG_ACTION,
            Param::new("cpu", Kind::Text, "m68k or z80, defaults to both. Capture always covers both."),
            Param::new("table", Kind::Text, "pcs (default), functions or calls."),
            LOG_FROM,
            LOG_LIMIT,
        ],
        neo_debug::profile,
    ),
    tool(
        "debug.call_history",
        "Read one Neo Geo CPU's observed transfer journal. Never starts observation.",
        &[CPU, LOG_FROM, LOG_LIMIT],
        neo_debug::call_history,
    ),
    tool(
        "mcd.cdc_provenance",
        "Trace Mega CD or 32X CD disc bytes through the CDC ring into PRG RAM, Word RAM, PCM RAM or a CPU host port. Start with action=start.",
        &[
            Param::new("action", Kind::Text, "view (default), start (replaces the history) or stop (freezes it)."),
            Param::new("stream", Kind::Text, "transfers (default) or sectors."),
            Param::new("kind", Kind::Text, "Transfer strobe: main_host, sub_host, pcm_dma, prg_dma or word_dma."),
            Param::new("store", Kind::Integer, "Physical destination store ID: 10 PRG RAM, 12 PCM RAM, 14 Word RAM."),
            Param::new("start", Kind::Integer, "First physical destination byte. Supply with store and end."),
            Param::new("end", Kind::Integer, "Exclusive physical destination end."),
            Param::new("lba_start", Kind::Signed, "First source LBA (inclusive). Negative in the pregap, where frame 149 is -1."),
            Param::new("lba_end", Kind::Signed, "Exclusive source LBA end, also signed."),
            Param::new("file", Kind::Text, "Source file or directory on the disc, as DATA/MAP.BIN or DATA. The version suffix is optional."),
            ngcd::SEGMENT, ngcd::GENERATION,
            Param::new("cursor", Kind::Text, "Continuation from a page of the same stream and filters. Not valid with start."),
            Param::new("limit", Kind::Integer, "Rows per page, 1 to 128 (default 64)."),
        ],
        crate::md_cdc::provenance,
    ),
    tool(
        "md.transfer_chains",
        "Trace MD, Mega CD, 32X or 32X CD bytes back through every transfer that moved them: disc or cartridge, RAM copies, VDP DMA, the DREQ FIFO and SH-2 DMA. Start with action=start.",
        &[
            Param::new("action", Kind::Text, "view (default), start (replaces the history) or stop (freezes it)."),
            Param::new("store", Kind::Text, "Destination memory: work_ram, sound_ram, prg_ram, word_ram, pcm_ram, vram, cram, vsram, sdram, frame0, frame1, palette or dreq_fifo. All by default."),
            Param::new("start", Kind::Integer, "First physical byte of store. Supply with store and end."),
            Param::new("end", Kind::Integer, "Exclusive physical end."),
            Param::new("min_hops", Kind::Integer, "Fewest transfers in a chain. Default 1, or 0 with a range, which also lists bytes no transfer brought."),
            Param::new("max_hops", Kind::Integer, "Most transfers in a chain, up to 64 (default)."),
            Param::new("depth", Kind::Integer, "Transfers to follow back, 1 to 64 (default 16)."),
            Param::new("cursor", Kind::Text, "Continuation from a page of the same filters and history. Only for view."),
            Param::new("limit", Kind::Integer, "Chains per page, 1 to 256 (default 64)."),
        ],
        crate::md_chains::chains,
    ),
    tool(
        "md.segments",
        "Export a byte-free segment map of one MD, Mega CD, 32X or 32X CD processor for Ghidra (JSON) or IDA (IDC), with banks and shared windows as overlays and the names, code and data known so far.",
        &[
            Param::new("cpu", Kind::Text, "Processor ID from cpu.list.").required(),
            Param::new("format", Kind::Text, "json (default), the recipe of tools/re/ghidra_md.py, or idc, a script for IDA."),
            Param::new("path", Kind::Text, "Write the file locally instead of returning it inline. Required above 256 KiB."),
        ],
        crate::evidence::md_segments::export,
    ),
    tool(
        "mcd.overlays",
        "Page retained MD, Mega CD, 32X or 32X CD RAM installations oldest first. Start with cdl.start.",
        &[
            Param::new("store", Kind::Integer, "Optional physical executable RAM store ID."),
            ngcd::SEGMENT, ngcd::GENERATION,
            Param::new("from", Kind::Integer, "Offset in the selected history, default 0."),
            Param::new("limit", Kind::Integer, "Installations per page, default 16, maximum 64."),
        ],
        crate::evidence::md_overlays::page,
    ),
    tool(
        "ngcd.overlays",
        "Page retained NGCD RAM installations oldest first. Start capture with cdl.start or provenance.control.",
        &[
            Param::new("store", Kind::Integer, "Optional physical RAM store ID."),
            Param::new("from", Kind::Integer, "Offset in the selected history, default 0."),
            Param::new("limit", Kind::Integer, "Installations per page, default 16, maximum 64."),
        ],
        ngcd::overlays,
    ),
    tool(
        "ngcd.state",
        "Inspect Neo Geo CD upload, drive, decoder and DMA latches and page recorded DMA starts without enabling capture.",
        &[
            Param::new("from", Kind::Integer, "Offset from the newest retained DMA start, default 0."),
            Param::new("limit", Kind::Integer, "DMA starts per page, default 16, maximum 64."),
        ],
        ngcd::state,
    ),
    tool(
        "video.lspc",
        "Read Neo Geo LSPC auto-animation counters and mode latches without side effects.",
        &[],
        inspect::lspc,
    ),
    tool(
        "neogeo.ghidra",
        "Export a byte-free Ghidra memory map for one AES, MVS or Neo Geo CD CPU, including banks or retained generations.",
        &[
            Param::new("cpu", Kind::Text, "Select m68k or z80.").required(),
            Param::new("path", Kind::Text, "Write the JSON recipe locally instead of returning it inline."),
        ],
        crate::neo_ghidra::export,
    ),
    tool(
        "neogeo.banks",
        "Inspect the active Neo Geo AES/MVS slot, banks, fixed Z80 ROM source, latches and protection without side effects.",
        &[],
        neogeo::banks,
    ),
    tool(
        "neogeo.system",
        "Inspect Neo Geo AES/MVS banks, DIPs, RTC, IRQ, watchdog, backup RAM and memory card at one cut.",
        &[],
        neogeo::system,
    ),
    tool(
        "neogeo.driver_fingerprint",
        "Hash a normalized AES/MVS M1 ROM range and compare distinct 16-byte windows with local references.",
        &[
            Param::new("offset", Kind::Integer, "M1 byte offset, default 0."),
            Param::new("length", Kind::Integer, "Bytes to hash, up to 1 MiB. Defaults to the available bytes up to $6000 from offset."),
            Param::new("reference_sessions", Kind::Strings, "Open cartridge session aliases or handles to inspect with the same range options."),
            Param::new("manifests", Kind::Strings, "Local fingerprint JSON files. At most 16 references total."),
            Param::new("path", Kind::Text, "Write the selected fingerprint as a local digest-only JSON manifest."),
        ],
        neogeo::driver_fingerprint,
    ),
    tool(
        "lspc.inspect",
        "Inspect Neo Geo cartridge or CD video latches, stores and sprite evaluation at the current cut.",
        &[Param::new(
            "line",
            Kind::Integer,
            "Output line for kept and dropped strip indices, from 0 (default) to 223 NTSC or 255 PAL.",
        )],
        lspc::inspect,
    ),
    tool(
        "lspc.hit_test",
        "Inspect a native Neo Geo pixel or trace the last published winner to its writers.",
        &[
            Param::new("x", Kind::Integer, "Native column, 0 to 319.").required(),
            Param::new("y", Kind::Integer, "Native row, 0 to 223 NTSC or 255 PAL.").required(),
            Param::new("mode", Kind::Text, "snapshot (default) or historical (alias history). Enable memory.track_writers before running."),
        ],
        lspc::hit_test,
    ),
    tool(
        "lspc.sprites",
        "Read resolved Neo Geo sprite strips and all 32 SCB1 tile rows per strip.",
        &[
            Param::new("start", Kind::Integer, "First strip, 1 (default) through 381."),
            Param::new("count", Kind::Integer, "Number of strips, default 1, maximum 8."),
        ],
        lspc::sprites,
    ),
    tool(
        "lspc.fix",
        "Read a rectangle of the Neo Geo FIX map in row order with its source and resolved banks.",
        &[
            Param::new("column", Kind::Integer, "First column, 0 (default) through 39.").or(&["x"]),
            Param::new("row", Kind::Integer, "First row, 0 (default) through 31.").or(&["y"]),
            Param::new("width", Kind::Integer, "Columns, default 8 or the remaining width."),
            Param::new("height", Kind::Integer, "Rows, default 4 or the remaining height."),
        ],
        lspc::fix,
    ),
    tool(
        "lspc.writes",
        "Read committed Neo Geo video writes. Enable memory.track_writers before running.",
        &[
            Param::new("region", Kind::Text, "vram or palette. Defaults to both."),
            Param::new("bank", Kind::Integer, "Palette bank 0 or 1. Implies palette."),
            Param::new("start", Kind::Integer, "First word index, default 0."),
            Param::new("count", Kind::Integer, "Words from start, default through the end."),
            Param::new("offset", Kind::Integer, "Matches to skip, default 0."),
            Param::new("limit", Kind::Integer, "Number of matches, default 128, maximum 256."),
        ],
        lspc::writes,
    ),
    tool(
        "lspc.palette",
        "Read Neo Geo palette words, pens and RGB colours with dark and shadow applied.",
        &[
            Param::new("bank", Kind::Integer, "Bank 0 or 1. Defaults to the active bank."),
            Param::new("start", Kind::Integer, "First colour index, 0 (default) through 4095."),
            Param::new("count", Kind::Integer, "Colours, default 16 or the remaining words, maximum 256."),
        ],
        lspc::palette,
    ),
    tool(
        "ym2610.inspect",
        "Read the stopped Neo Geo sound chip, mailbox, 68000 hold and host injection history.",
        &[],
        ym2610::inspect,
    ),
    tool(
        "ym2610.send_command",
        "Post one command to the Neo Geo Z80 mailbox. Step explicitly to run its handler.",
        &[Param::new("command", Kind::Integer, "Command byte, 0 through 255.").required()],
        ym2610::send_command,
    )
    .changes(Changes::Session),
    tool(
        "ym2610.hold_68000",
        "Park or release the Neo Geo 68000 on subsequent execution.",
        &[Param::new("held", Kind::Boolean, "True to park, false to resume.").required()],
        ym2610::hold_68000,
    )
    .changes(Changes::Session),
    tool(
        "ym2610.reset_sound",
        "Reset the Z80, YM2610 and mailbox without resetting the 68000 or changing its hold.",
        &[],
        ym2610::reset_sound,
    )
    .changes(Changes::Session),
    tool(
        "ym2610.provenance",
        "Trace Neo Geo command posts, Z80 NMI acceptance, mailbox traffic, YM2610 writes, ADPCM requests and the sample bytes the chip read, with sampled producer PCs.",
        &[
            Param::new("action", Kind::Text, "start (replace), status, stop (retain), events, writes, adpcm or clear.").required(),
            Param::new("after", Kind::Integer, "Only sequences greater than this cursor."),
            Param::new("offset", Kind::Integer, "Skip this many matching rows, default 0."),
            Param::new("limit", Kind::Integer, "Default 128, range 1 through 512."),
            Param::new("command", Kind::Integer, "Posted command byte, 0 through 255."),
            Param::new("epoch", Kind::Integer, "Sequence of one observed command post."),
            Param::new("bank", Kind::Integer, "Only register writes to 0 (A) or 1 (B)."),
            Param::new("reg", Kind::Integer, "Only writes to this register, 0 through 255."),
        ],
        ym2610::provenance,
    ),
    tool(
        "ym2610.vgm",
        "Control Neo Geo YM2610 register capture, read retained writes or export a local VGM file.",
        &[
            Param::new("action", Kind::Text, "start (replace), status, stop (retain), writes, export or clear.").required(),
            Param::new("offset", Kind::Integer, "For writes only. First write index, default 0."),
            Param::new("limit", Kind::Integer, "For writes only. Default 128, range 1 through 1024."),
            Param::new("path", Kind::Text, "For export only, and required there. Output .vgm or .vgz (gzip) file."),
        ],
        ym2610::vgm,
    ),
    tool(
        "audio.status",
        "Audio capture buffer status and summary metrics (raw and DC-blocked AC RMS dB, peak, channel mode, spectral bands).",
        &[],
        audio::status,
    ),
    tool(
        "audio.capture",
        "Enable or disable automatic PCM capture for this session, optionally clearing the buffer.",
        &[
            Param::new("enabled", Kind::Boolean, "Defaults to true."),
            Param::new(
                "clear",
                Kind::Boolean,
                "Clear retained samples. Defaults to false.",
            ),
        ],
        audio::capture,
    ),
    tool(
        "audio.clear",
        "Clear the session's captured PCM buffer.",
        &[],
        audio::clear,
    ),
    tool(
        "audio.analyze",
        "Detailed deterministic audio analysis (raw and DC-blocked AC RMS, peak, silence ratio, channel mode, DC offset, stereo correlation, clipping, 6-band spectrum, dominant frequency and loudness envelopes).",
        &[
            Param::new(
                "start_ms",
                Kind::Integer,
                "Start offset in milliseconds. Defaults to 0.",
            ),
            Param::new(
                "end_ms",
                Kind::Integer,
                "End offset in milliseconds. Defaults to buffer end.",
            ),
        ],
        audio::analyze,
    ),
    tool(
        "audio.export_wav",
        "Export captured stereo 48 kHz PCM to a 16-bit WAV file.",
        &[
            PATH.required(),
            Param::new(
                "start_ms",
                Kind::Integer,
                "Start offset in milliseconds. Defaults to 0.",
            ),
            Param::new(
                "end_ms",
                Kind::Integer,
                "End offset in milliseconds. Defaults to buffer end.",
            ),
            Param::new(
                "ac_coupled",
                Kind::Boolean,
                "Remove the DC offset with a 5 Hz high-pass, for listening. The returned stats describe the written samples. Defaults to false: the captured PCM as it is.",
            ),
        ],
        audio::export_wav,
    ),
    tool(
        "compare.step",
        "Advance two open sessions together by exact frames (defaults to 1) or matched virtual milliseconds (accounting for differing refresh rates), with optional transactional per-session inputs.",
        &[
            Param::new("a", Kind::Text, "First session handle or alias.").required(),
            Param::new("b", Kind::Text, "Second session handle or alias.").required(),
            Param::new(
                "frames",
                Kind::Integer,
                "Frames to advance both sessions. Defaults to 1 when `duration_ms` is omitted.",
            ),
            Param::new(
                "duration_ms",
                Kind::Integer,
                "Virtual milliseconds to advance both sessions according to each system's native FPS.",
            ),
            Param::new(
                "input_a",
                Kind::Any,
                "Optional input for session A: {\"port\", \"buttons\"|\"md_buttons\"|\"neogeo_buttons\", \"hold_frames\"}.",
            ),
            Param::new(
                "input_b",
                Kind::Any,
                "Optional input for session B: {\"port\", \"buttons\"|\"md_buttons\"|\"neogeo_buttons\", \"hold_frames\"}.",
            ),
            Param::new(
                "clear_audio",
                Kind::Boolean,
                "Clear both audio buffers right before stepping. Defaults to false.",
            ),
        ],
        compare::step,
    )
    .changes(Changes::Named(&[("input_a", "a"), ("input_b", "b")])),
    tool(
        "compare.pixel",
        "Compare one native RGB pixel at the same coordinates on both pictures.",
        &[
            Param::new("a", Kind::Text, "First session.").required(),
            Param::new("b", Kind::Text, "Second session.").required(),
            Param::new("x", Kind::Integer, "Column from zero.").required(),
            Param::new("y", Kind::Integer, "Row from zero.").required(),
        ],
        compare::pixel,
    ),
    tool(
        "compare.palette",
        "Compare exact RGB color sets and dominant colors of both pictures.",
        &[
            Param::new("a", Kind::Text, "First session.").required(),
            Param::new("b", Kind::Text, "Second session.").required(),
            Param::new("crop_a", Kind::Any, "Optional rectangle in A."),
            Param::new("crop_b", Kind::Any, "Optional rectangle in B."),
        ],
        compare::palette,
    ),
    tool(
        "compare.frames",
        "Compare the current frames of two sessions: computes RGB MAE/RMS/PSNR, channel bias, active borders, spatial hotspots, and renders a side-by-side composite + diff heatmap PNG.",
        &[
            Param::new("a", Kind::Text, "First session handle or alias.").required(),
            Param::new("b", Kind::Text, "Second session handle or alias.").required(),
            PATH,
            Param::new(
                "diff_path",
                Kind::Text,
                "Optional path to also write the standalone diff heatmap PNG.",
            ),
            Param::new(
                "inline",
                Kind::Boolean,
                "Return the composite PNG inline. Defaults to true without `path`.",
            ),
            Param::new(
                "crop_a",
                Kind::Any,
                "Optional crop rectangle for session A.",
            ),
            Param::new(
                "crop_b",
                Kind::Any,
                "Optional crop rectangle for session B.",
            ),
            Param::new(
                "trim_borders",
                Kind::Boolean,
                "Auto-trim uniform horizontal black sidebars (e.g. Neo Geo 8 px pillarbox) while preserving full height. Defaults to false.",
            ),
            Param::new(
                "auto_align",
                Kind::Boolean,
                "Search small pixel offsets (up to +-16x, +-8y) to detect shifted viewports. Defaults to false.",
            ),
            Param::new(
                "offset_x",
                Kind::Any,
                "Manual horizontal offset (-64..64) applied to B.",
            ),
            Param::new(
                "offset_y",
                Kind::Any,
                "Manual vertical offset (-64..64) applied to B.",
            ),
            Param::new(
                "threshold",
                Kind::Integer,
                "Per-channel diff threshold (0..255). Defaults to 8.",
            ),
            Param::new(
                "diff_gain",
                Kind::Integer,
                "Heatmap amplification factor (1..16). Defaults to 4.",
            ),
            Param::new(
                "include_diff",
                Kind::Boolean,
                "Include the diff heatmap panel in the composite. Defaults to true.",
            ),
            Param::new(
                "scale",
                Kind::Integer,
                "Integer zoom factor for output images (1..3). Defaults to 1.",
            ),
        ],
        compare::frames,
    ),
    tool(
        "compare.audio",
        "Compare the captured audio buffers of two sessions (raw and DC-blocked AC loudness, silence ratio, stereo/mono mode, 6-band spectral deltas, raw and DC-blocked envelope correlation & lag) and optionally export individual or L/R split-stereo WAVs.",
        &[
            Param::new("a", Kind::Text, "First session handle or alias.").required(),
            Param::new("b", Kind::Text, "Second session handle or alias.").required(),
            Param::new(
                "start_ms",
                Kind::Integer,
                "Start offset in milliseconds. Defaults to 0.",
            ),
            Param::new(
                "end_ms",
                Kind::Integer,
                "End offset in milliseconds. Defaults to buffer end.",
            ),
            Param::new(
                "path_a",
                Kind::Text,
                "Optional WAV output path for session A.",
            ),
            Param::new(
                "path_b",
                Kind::Text,
                "Optional WAV output path for session B.",
            ),
            Param::new(
                "mix_path",
                Kind::Text,
                "Optional split-stereo WAV path (Left = session A, Right = session B) for headphone listening.",
            ),
        ],
        compare::compare_audio,
    ),
    tool(
        "compare.filmstrip",
        "Capture a synchronized multi-frame contact sheet from two sessions (row 0 = A, row 1 = B, optional row 2 = diff heatmap) with per-step similarity metrics and timestamps. Stops early on a breakpoint.",
        &[
            Param::new("a", Kind::Text, "First session handle or alias.").required(),
            Param::new("b", Kind::Text, "Second session handle or alias.").required(),
            Param::new(
                "count",
                Kind::Integer,
                "Number of frames to capture (2 to 12). Defaults to 4.",
            ),
            Param::new(
                "every_frames",
                Kind::Integer,
                "Frames between captures. Defaults to 15.",
            ),
            Param::new(
                "every_ms",
                Kind::Integer,
                "Virtual milliseconds between captures (alternative to every_frames).",
            ),
            Param::new(
                "crop_a",
                Kind::Any,
                "Optional crop rectangle for session A.",
            ),
            Param::new(
                "crop_b",
                Kind::Any,
                "Optional crop rectangle for session B.",
            ),
            Param::new(
                "trim_borders",
                Kind::Boolean,
                "Trim uniform horizontal black borders before aligning. Defaults to false.",
            ),
            Param::new(
                "include_diff",
                Kind::Boolean,
                "Include a third row of diff heatmaps. Defaults to true.",
            ),
            Param::new(
                "threshold",
                Kind::Integer,
                "Per-channel diff threshold (0..255). Defaults to 8.",
            ),
            Param::new(
                "diff_gain",
                Kind::Integer,
                "Heatmap amplification factor (1..16). Defaults to 4.",
            ),
            PATH,
            Param::new(
                "inline",
                Kind::Boolean,
                "Return the filmstrip PNG inline. Defaults to true without `path`.",
            ),
        ],
        compare::filmstrip,
    ),
    tool(
        "compare.find_frame",
        "Search forward on one session (`a` or `b`) to find the frame that best visually matches the other session's current frame, optionally excluding HUD/credit rectangles, and optionally restore the best match.",
        &[
            Param::new("a", Kind::Text, "First session handle or alias.").required(),
            Param::new("b", Kind::Text, "Second session handle or alias.").required(),
            Param::new(
                "search",
                Kind::Text,
                "Which session to step: `a` or `b`. Defaults to `a`.",
            ),
            Param::new(
                "max_frames",
                Kind::Integer,
                "Maximum frames to scan forward (1 to 600). Defaults to 120.",
            ),
            Param::new(
                "stride",
                Kind::Integer,
                "Frames between candidate checks (1 to 16). Defaults to 1.",
            ),
            Param::new(
                "crop_a",
                Kind::Any,
                "Optional crop rectangle for session A.",
            ),
            Param::new(
                "crop_b",
                Kind::Any,
                "Optional crop rectangle for session B.",
            ),
            Param::new(
                "exclude_regions",
                Kind::Any,
                "Array of {\"x\", \"y\", \"width\", \"height\"} rectangles ignored during scoring (e.g. HUD/credits).",
            ),
            Param::new(
                "threshold",
                Kind::Integer,
                "Per-channel diff threshold (0..255). Defaults to 8.",
            ),
            Param::new(
                "top_k",
                Kind::Integer,
                "Number of best matches to return (1 to 10). Defaults to 5.",
            ),
            Param::new(
                "restore_best",
                Kind::Boolean,
                "Restore the searched session to the best matching frame via savestate. Defaults to true.",
            ),
        ],
        compare::find_frame,
    ),
    tool(
        "state.save",
        "Save the machine, held pads, fractional step remainder and current picture at a frame boundary.",
        &[
            Param::new(
                "slot",
                Kind::Text,
                "Name in this session. Defaults to `default`.",
            ),
            PATH,
        ],
        io_tools::save_state,
    ),
    tool(
        "state.list",
        "List saved in-memory state slots for the session.",
        &[],
        io_tools::list_states,
    ),
    tool(
        "state.load",
        "Load a state saved in this session or in a file. Restores frame, pad state and fractional remainder, and clears stale captured audio.",
        &[
            Param::new("slot", Kind::Text, "Name given to state.save."),
            Param::new("path", Kind::Text, "File written by state.save."),
            Param::new(
                "frame",
                Kind::Integer,
                "Frame number to count on from, for a file.",
            ),
        ],
        io_tools::load_state,
    ),
    tool(
        "movie.inspect",
        "Describe a .topmovie recording without running it: system, digests and names of the media and firmware, start, length in fields, anchors, options, debugger taint, and which files movie.open needs.",
        &[MOVIE],
        movie::inspect,
    ),
    tool(
        "movie.open",
        "Open a .topmovie recording as a session, stopped at its start. The recorded input then drives every run, and all tools that read work at any stop.",
        &[
            MOVIE,
            Param::new(
                "media",
                Kind::Strings,
                "The game files, in the order of `replay.mediaFiles` in movie.inspect, which gives their digests. A card file that holds several of the listed strips is given once.",
            ),
            Param::new(
                "bios",
                Kind::Text,
                "A firmware folder, or an image in it. Images are found by digest.",
            ),
            Param::new(
                "base_dir",
                Kind::Text,
                "The base_dir of the session that installed the game, for a CPS-3 disc set. Its saves are only read, and no movie writes there.",
            ),
            SESSION_NAME,
            Param::new(
                "keep_open",
                Kind::Boolean,
                "Keep existing sessions open alongside this one. Defaults to true when `name` is set, false otherwise.",
            ),
        ],
        movie::open,
    ),
    tool(
        "movie.play",
        "Play the movie to a field, or to its end. A breakpoint or the first difference from the recording stops it, and another call goes on.",
        &[
            Param::new(
                "to",
                Kind::Integer,
                "Stop after this field of the movie. Defaults to its end.",
            ),
            Param::new(
                "fields",
                Kind::Integer,
                "Play this many fields, instead of `to`.",
            ),
        ],
        movie::play,
    ),
    tool(
        "movie.status",
        "Where the movie stands, the last anchor that matched and the first that differs, with the hashes expected and found.",
        &[],
        movie::status,
    ),
    tool(
        "movie.stop",
        "Leave the movie at this point, or end the recording and save it. The session goes on live and accepts input and writes.",
        &[Param::new(
            "path",
            Kind::Text,
            "The .topmovie file to write. Required while the session records, and only then.",
        )],
        movie::stop,
    ),
    tool(
        "movie.record",
        "Record the input of this session from now on as a movie. movie.stop saves it. A recording from here contains a saved state of the game, and one from power-on does not. The recording is lost if the session closes before movie.stop.",
        &[Param::new(
            "from",
            Kind::Text,
            "here (the default), between two fields, or power_on, for a session that has not run or been changed since it was opened.",
        )],
        movie::record,
    ),
    tool(
        "script.run",
        "Run steps of {tool, arguments, expect, expect_error, name} and stop at the first failure. `expect` lists only the values to check. \"${0.handle}\" is that value of step 0's result.",
        &[
            Param::new("steps", Kind::Any, "Array of steps."),
            Param::new("path", Kind::Text, "Script file: an object with `steps`."),
            Param::new(
                "include_results",
                Kind::Boolean,
                "Return each step's result. Defaults to true.",
            ),
        ],
        script::run_tool,
    ),
    tool(
        "script.record_start",
        "Record the following calls as a script.",
        &[],
        script::record_start,
    ),
    tool(
        "script.record_stop",
        "Stop recording and return the script, or write it to `path`.",
        &[PATH],
        script::record_stop,
    ),
];
