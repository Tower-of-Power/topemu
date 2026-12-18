-- SPDX-License-Identifier: MPL-2.0
-- Neo Geo oracle capture for I-NG-ORACLE0 (#831). Written for TopEmu; it uses
-- only MAME's public Lua and debugger-command interface and no emulator source.
--
-- Run by `tools/neogeo_oracle.py` through MAME's -autoboot_script option with
-- -debug -debugger none, in a private working directory. Environment:
--
--   ORACLE_OUT     output directory (private; holds region dumps and traces)
--   ORACLE_MODE    "reset" (default): dump the regions, then trace both CPUs;
--                  "regions": dump the regions and stop;
--                  "boot": no dumps; run until the 68000 reaches one of the
--                  ORACLE_BREAKPOINTS or ORACLE_SECONDS of emulated time pass;
--                  with ORACLE_CART_STEPS also trace the cartridge's first
--                  instructions and read its mailbox after ORACLE_SETTLE seconds;
--                  "probe": find the BIOS-side block of the header check (see
--                  below), needs ORACLE_HOLE and ORACLE_HOLE_LEN
--   ORACLE_BREAKPOINTS  space-separated hexadecimal 68000 addresses (boot mode)
--   ORACLE_SECONDS      emulated seconds to wait in boot mode (default 60)
--   ORACLE_STEPS   68000 instructions to trace from reset (default 20000)
--   ORACLE_Z80     Z80 instructions to trace after that boundary (default 5000)
--
-- Outputs, all under ORACLE_OUT:
--
--   regions.start/<name>.bin   each cartridge region at machine start, before the
--                              first instruction (emulated time 0), bytes in the
--                              region's own address order (read_u8 order)
--   regions.end/<name>.bin     the same regions after the traces (immutability)
--   bus/<name>.bin             CPU-bus views taken at the same point as the start
--                              dumps: what a bus readback can see
--   m68k.trace, z80.trace      one "T ..." line per instruction, holding the state
--                              BEFORE the instruction executes, so line n + 1 is
--                              the state after instruction n retired; the
--                              debugger's disassembly lines are interleaved
--   meta.txt                   "key value" lines: region geometry, boundaries
--
-- The script never writes outside ORACLE_OUT.
local machine = manager.machine
local debugger = assert(machine.debugger)
local out_dir = assert(os.getenv("ORACLE_OUT"), "ORACLE_OUT is required")
local steps68 = tonumber(os.getenv("ORACLE_STEPS") or "20000")
local steps80 = tonumber(os.getenv("ORACLE_Z80") or "5000")
local mode = os.getenv("ORACLE_MODE") or "reset"
-- Every cartridge, a software-list one or an arcade set, is a slot device
-- under ":cslot1" in this build.
local prefix = ":cslot1"

local meta = assert(io.open(out_dir .. "/meta.txt", "w"))
local function note(key, value)
    meta:write(key, " ", tostring(value), "\n")
    meta:flush()
end

-- The six cartridge regions as MAME names them: P, S, M1, V-A, V-B and C. They
-- hang under the slot and hold what the loader built after its load flags and
-- any driver-side transform. The machine's own ":maincpu", ":fixed", ":audiocpu"
-- and ":sprites" belong to the system and hold nothing of the cartridge.
local REGIONS = {
    prefix .. ":maincpu", prefix .. ":fixed", prefix .. ":audiocpu",
    prefix .. ":ymsnd:adpcma", prefix .. ":ymsnd:adpcmb", prefix .. ":sprites",
}

local function file_name(tag)
    return (tag:gsub("^:", ""):gsub(":", "_"))
end

local function dump_region(dir, tag, record)
    local region = machine.memory.regions[tag]
    if not region then
        if record then note("region-missing", tag) end
        return
    end
    local f = assert(io.open(dir .. "/" .. file_name(tag) .. ".bin", "wb"))
    local chunk = {}
    for offset = 0, region.size - 1 do
        chunk[#chunk + 1] = string.char(region:read_u8(offset))
        if #chunk == 4096 then
            f:write(table.concat(chunk))
            chunk = {}
        end
    end
    f:write(table.concat(chunk))
    f:close()
    if record then
        note("region", string.format("%s size=%d width=%d endian=%s", tag,
            region.size, region.bitwidth, region.endianness))
    end
end

local function dump_regions(dir, record)
    for _, tag in ipairs(REGIONS) do dump_region(dir, tag, record) end
end

local function dump_bus(name, space, first, last)
    local f = assert(io.open(out_dir .. "/bus/" .. name .. ".bin", "wb"))
    local chunk = {}
    for address = first, last do
        chunk[#chunk + 1] = string.char(space:read_u8(address))
        if #chunk == 4096 then
            f:write(table.concat(chunk))
            chunk = {}
        end
    end
    f:write(table.concat(chunk))
    f:close()
    note("bus", string.format("%s first=%x last=%x", name, first, last))
end

local m68k = assert(machine.devices[":maincpu"])
local z80 = assert(machine.devices[":audiocpu"])
note("mode", mode)
note("time-at-start", tostring(machine.time))
note("m68k-pc-at-start", string.format("%x", m68k.state["PC"].value))
note("execution-state-at-start", debugger.execution_state)

local M68K_ACTION = '{tracelog "T %06x %04x %08x %08x %08x %08x %08x %08x %08x %08x '
    .. '%08x %08x %08x %08x %08x %08x %08x %08x %08x\\n",curpc,sr,'
    .. 'd0,d1,d2,d3,d4,d5,d6,d7,a0,a1,a2,a3,a4,a5,a6,sp,usp}'

if mode == "probe" then
    -- Find the BIOS-side block of the header check (U-2449) without carrying
    -- a copy of it. The BIOS compares words at the cartridge's $182 pointer
    -- with a block in its own ROM. This run executes with that area left
    -- zero: the first read of the pointer target arms a tap on the BIOS ROM
    -- window, and the first BIOS-window data read by the same instruction is
    -- the block's first word. The block is read from the bus, written to
    -- ORACLE_OUT/block.bin (private) and its location is noted. Nothing of it
    -- is printed.
    local hole = assert(tonumber(os.getenv("ORACLE_HOLE"), 16), "ORACLE_HOLE is required")
    local length = assert(tonumber(os.getenv("ORACLE_HOLE_LEN")), "ORACLE_HOLE_LEN is required")
    local limit = tonumber(os.getenv("ORACLE_SECONDS") or "30")
    local bios_first, bios_last = 0xc00000, 0xc1ffff
    local space = m68k.spaces["program"]
    local armed_pc, found, finished = nil, nil, false
    local bios_tap
    local function on_bios(offset, data, mask)
        if found or offset < bios_first or offset > bios_last then return data end
        local pc = m68k.state["CURPC"].value
        -- Instruction fetches belong to the next instruction or the same code
        -- stream; the block read is a data read by the comparing instruction
        -- outside the words it is fetching.
        if pc == armed_pc and (offset < pc - 16 or offset > pc + 16) then
            found = offset & ~1
        end
        return data
    end
    space:install_read_tap(hole, hole + 1, "hole", function(offset, data, mask)
        if not armed_pc then
            armed_pc = m68k.state["CURPC"].value
            bios_tap = space:install_read_tap(bios_first, bios_last, "bios", on_bios)
        end
        return data
    end)
    debugger.execution_state = "run"
    emu.register_periodic(function()
        if finished then return end
        if found then
            finished = true
            bios_tap:remove()
            local f = assert(io.open(out_dir .. "/block.bin", "wb"))
            for i = 0, length - 1 do f:write(string.char(space:read_u8(found + i))) end
            f:close()
            note("probe-result", "found")
            note("probe-address", string.format("%06x", found))
            note("probe-pc", string.format("%x", armed_pc))
            note("probe-time", tostring(machine.time))
            meta:close()
            machine:exit()
        elseif machine.time.seconds >= limit then
            finished = true
            note("probe-result", armed_pc and "block-not-seen" or "hole-not-read")
            meta:close()
            machine:exit()
        end
    end)
    return
end

if mode == "boot" then
    -- Does the BIOS hand control to the cartridge? Stop the first time the
    -- 68000 is about to execute one of the given addresses. With
    -- ORACLE_CART_STEPS the cartridge's own first instructions are then traced
    -- (the state before each instruction, as in the traces below), and after
    -- ORACLE_SETTLE emulated seconds the result mailbox at $100000 is read.
    local wanted = {}
    for address in (os.getenv("ORACLE_BREAKPOINTS") or ""):gmatch("%S+") do
        debugger:command("bpset " .. address)
        wanted[tonumber(address, 16)] = true
    end
    local limit = tonumber(os.getenv("ORACLE_SECONDS") or "60")
    local cart_steps = tonumber(os.getenv("ORACLE_CART_STEPS") or "0")
    local settle = tonumber(os.getenv("ORACLE_SETTLE") or "5")
    local space = m68k.spaces["program"]
    local state = "wait"
    local started = machine.time
    local issued, until_time
    debugger.execution_state = "run"
    local function read_mailbox()
        local base = 0x100000
        note("mailbox-words", string.format("%04x %04x %04x %04x %04x %04x %04x %04x %04x %04x",
            space:read_u16(base), space:read_u16(base + 2), space:read_u16(base + 4),
            space:read_u16(base + 6), space:read_u16(base + 8), space:read_u16(base + 10),
            space:read_u16(base + 12), space:read_u16(base + 14), space:read_u16(base + 16),
            space:read_u16(base + 18)))
        note("mailbox-time", tostring(machine.time))
    end
    emu.register_periodic(function()
        if state == "done" then return end
        if state == "wait" then
            -- The debugger starts stopped; a stop after time has moved is a hit,
            -- and the stop must be at one of the requested addresses. Whole
            -- seconds would miss an entry in the first second (the AES board).
            local hit = debugger.execution_state == "stop" and machine.time ~= started
                and wanted[m68k.state["CURPC"].value] == true
            if hit or machine.time.seconds >= limit then
                note("boot-result", hit and "reached" or "not-reached")
                note("boot-pc", string.format("%x", m68k.state["CURPC"].value))
                note("boot-time", tostring(machine.time))
                if hit and cart_steps > 0 then
                    state = "arm"
                else
                    state = "done"
                    meta:close()
                    machine:exit()
                end
            end
        elseif state == "arm" then
            -- Stopped at the entry. Clear the breakpoints, start the trace now
            -- and issue the step on the next poll (a step issued in the same
            -- callback that saw the previous stop is dropped).
            debugger:command("bpclear")
            debugger:command("focus :maincpu")
            debugger:command("trace " .. out_dir .. "/cart.trace,:maincpu,noloop," .. M68K_ACTION)
            state = "step"
        elseif state == "step" then
            state = "tracing"
            issued = machine.time
            debugger:command("step #" .. cart_steps)
            note("cart-steps", cart_steps)
        elseif state == "tracing" then
            if debugger.execution_state == "stop" and machine.time ~= issued then
                debugger:command("trace off")
                note("cart-stop-pc", string.format("%x", m68k.state["CURPC"].value))
                note("cart-stop-time", tostring(machine.time))
                until_time = machine.time.seconds + settle
                debugger.execution_state = "run"
                state = "settle"
            end
        elseif state == "settle" then
            if machine.time.seconds >= until_time then
                read_mailbox()
                state = "done"
                meta:close()
                machine:exit()
            end
        end
    end)
    return
end

-- The runner creates regions.start, regions.end and bus before MAME starts.

dump_regions(out_dir .. "/regions.start", true)

-- Bus views. The 68000 window is read only over the span P fills: bytes of the
-- window beyond the loaded P are not stable from run to run in this build.
local p_region = machine.memory.regions[REGIONS[1]]
local window = math.min(p_region and p_region.size or 0, 0x100000)
if window > 0 then
    dump_bus("m68k-fixed-window", m68k.spaces["program"], 0x000000, window - 1)
end
dump_bus("z80-program", z80.spaces["program"], 0x0000, 0xffff)
local ymsnd = machine.devices[":ymsnd"]
if ymsnd then
    dump_bus("ym-adpcm-a", ymsnd.spaces["adpcm_a"], 0x0000, 0xffff)
    dump_bus("ym-adpcm-b", ymsnd.spaces["adpcm_b"], 0x0000, 0xffff)
end

local phase = "m68k"
local issued = machine.time
local finished = false

local function finish()
    dump_regions(out_dir .. "/regions.end", false)
    note("time-at-end", tostring(machine.time))
    meta:close()
    machine:exit()
end

if mode == "regions" then
    finish()
    return
end

-- The line is tagged "T" so it can be told from the debugger's own disassembly
-- lines in the same file. curpc is the address of the instruction about to
-- execute; pc would include the prefetch (the 68000 PC register reads two or
-- more bytes ahead), so the traces and the boot probe use curpc.
local Z80_ACTION = '{tracelog "T %04x %04x %04x %04x %04x %04x %04x %04x %04x %04x %04x %04x %02x %02x\\n",'
    .. 'curpc,sp,af,bc,de,hl,ix,iy,af2,bc2,de2,hl2,i,iff1}'

-- Phase 1: trace the 68000 from reset. The debugger is stopped at emulated time
-- 0, so the first traced instruction is the first one the CPU executes. Debugger
-- numbers are hexadecimal unless prefixed with '#'. "noloop" turns the debugger's
-- loop suppression off so every retired instruction is logged.
debugger:command("focus :maincpu")
debugger:command("trace " .. out_dir .. "/m68k.trace,:maincpu,noloop," .. M68K_ACTION)
debugger:command("step #" .. steps68)
note("m68k-steps", steps68)

emu.register_periodic(function()
    -- A step has finished when the debugger is stopped again and emulated time
    -- has moved since the command; the state alone can still read "stop" just
    -- after the command was issued.
    if finished or debugger.execution_state ~= "stop" or machine.time == issued then return end
    if phase == "m68k" then
        debugger:command("trace off")
        note("m68k-stop-time", tostring(machine.time))
        note("m68k-stop-pc", string.format("%x", m68k.state["CURPC"].value))
        -- Phase 2: trace the Z80 from that boundary. A trace started on the Z80
        -- before the run does not log while the 68000 is the stepped CPU. The
        -- step is issued on the next poll: a step issued in the same callback
        -- that saw the previous one finish is dropped.
        phase = "z80-arm"
        debugger:command("focus :audiocpu")
        debugger:command("trace " .. out_dir .. "/z80.trace,:audiocpu,noloop," .. Z80_ACTION)
        issued = nil
    elseif phase == "z80-arm" then
        phase = "z80"
        issued = machine.time
        debugger:command("step #" .. steps80)
        note("z80-steps", steps80)
    elseif phase == "z80" then
        debugger:command("trace off")
        note("z80-stop-time", tostring(machine.time))
        note("z80-stop-pc", string.format("%x", z80.state["CURPC"].value))
        finished = true
        finish()
    end
end)
