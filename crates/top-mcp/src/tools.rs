// SPDX-License-Identifier: MPL-2.0
//! The tool registry: names, arguments and help, in the order clients see.

use crate::{
    Result, Server,
    args::{Args, Kind, Param},
    breakpoints, coverage, inspect, io_tools, run, script,
    server::Output,
    trace,
};

pub(crate) struct Tool {
    pub name: &'static str,
    pub help: &'static str,
    pub params: &'static [Param],
    pub run: fn(&mut Server, &Args) -> Result<Output>,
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
    }
}

const CPU: Param = Param::new(
    "cpu",
    Kind::Text,
    "Processor id from cpu.list. Defaults to the main processor.",
)
.or(&["device", "cpuType"]);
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

const RANGE: &[Param] = &[
    CPU,
    MEMORY,
    ADDRESS,
    Param::new(
        "length",
        Kind::Integer,
        "Bytes to read. Defaults to 16. At most 65536 without `path`.",
    ),
    Param::new(
        "path",
        Kind::Text,
        "File to write the raw bytes to, instead of returning them.",
    ),
];

const WRITE: &[Param] = &[
    CPU,
    MEMORY,
    ADDRESS.required(),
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
        "instruction, over, out, run_to, line or source. Defaults to instruction.",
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

pub(crate) const TOOLS: &[Tool] = &[
    tool(
        "session.load_rom",
        "Open a cartridge or disc image, stopped before its first frame unless initial fields are requested. Replaces the open session. Saves are discarded unless base_dir is given.",
        &[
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
            Param::new(
                "bios",
                Kind::Text,
                "A firmware image. Its folder is searched for what the game needs.",
            ),
            Param::new(
                "a8",
                Kind::Any,
                "Atari XEGS options with system a8: cart_type, video, port1, port2, boot, boot_keys, seed, bios, bios_dir, basic, game, testboot, frames, input_script, state_in, state_out, ram_cheats and rom_cheats.",
            ),
            Param::new(
                "base_dir",
                Kind::Text,
                "Folder that keeps this session's saves.",
            ),
        ],
        io_tools::load_rom,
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
    ),
    tool(
        "session.shutdown",
        "Close the session.",
        &[],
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
    ),
    tool(
        "run.step_frames",
        "Run frames, then stop. A breakpoint ends the run early and is returned as breakpoint_hit.",
        &[
            Param::new("frames", Kind::Integer, "Frames to run. Defaults to 1."),
            Param::new("reset", Kind::Boolean, "Power cycle first."),
        ],
        run::step_frames,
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
        &[CPU],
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
    ),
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
    ),
    tool(
        "cpu.disassemble",
        "Disassemble from an address, or from the program counter.",
        &[
            CPU,
            ADDRESS,
            Param::new("count", Kind::Integer, "Instructions. Defaults to 16."),
        ],
        inspect::disassemble,
    ),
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
    ),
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
        "Recorded instructions, oldest first. The same entries come as `entries` and `lines`.",
        &[
            CPU,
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
        "Log flags for a few bytes.",
        &[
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
        &[MEMORY, PATH],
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
        "Same as cdl.start.",
        CDL_START,
        coverage::start,
    ),
    tool("disasm.stop", "Same as cdl.stop.", &[CPU], coverage::stop),
    tool(
        "disasm.analyze",
        "Nothing to wait for. Returns cdl.status.",
        &[CPU],
        coverage::status,
    ),
    tool(
        "disasm.status",
        "Same as cdl.status.",
        &[CPU],
        coverage::status,
    ),
    tool(
        "disasm.export",
        "Export the logged code and data. json gives regions, text a region table, asm assembler source or a readable listing.",
        &[
            CPU,
            MEMORY,
            Param::new("format", Kind::Text, "json, text or asm. Defaults to json."),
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
        "Hold these pad buttons, and release the others, until the next call.",
        &[
            Param::new("port", Kind::Integer, "Port, from 0."),
            Param::new(
                "buttons",
                Kind::Any,
                "RetroPad names (b, y, select, start, up, down, left, right, a, x, l, r, l2, r2, l3, r3) as an array, an object of name to true or false, or a mask.",
            ),
            Param::new(
                "md_buttons",
                Kind::Any,
                "The same with Mega Drive names: a, b, c, x, y, z, start, mode and directions.",
            ),
        ],
        io_tools::set_input,
    ),
    tool(
        "input.get",
        "Buttons held by input.set.",
        &[],
        io_tools::get_input,
    ),
    tool(
        "media.tray",
        "Open or close the disc tray.",
        &[Param::new("open", Kind::Boolean, "Defaults to true.")],
        io_tools::tray,
    ),
    tool(
        "media.insert",
        "Choose a disc of the set.",
        &[Param::new("index", Kind::Integer, "Disc, from 0.").required()],
        io_tools::insert,
    ),
    tool(
        "video.screenshot",
        "The last completed frame as PNG, at native size.",
        &[
            PATH,
            Param::new(
                "inline",
                Kind::Boolean,
                "Return the image too. Defaults to true without `path`.",
            ),
        ],
        io_tools::screenshot,
    ),
    tool(
        "video.export_frame",
        "The last completed frame as binary PPM (P6).",
        &[PATH],
        io_tools::export_frame,
    ),
    tool(
        "state.save",
        "Save the machine at a frame boundary.",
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
        "state.load",
        "Load a state saved in this session or in a file.",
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
