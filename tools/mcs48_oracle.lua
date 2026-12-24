-- SPDX-License-Identifier: MPL-2.0
-- MCS-48 instruction trace from MAME. Written for TopEmu; it uses only
-- MAME's public Lua and debugger-command interface. Run by
-- tools/mcs48_oracle.py, which describes the output.
local machine = manager.machine
local debugger = assert(machine.debugger)
local out = assert(os.getenv("ORACLE_OUT"), "ORACLE_OUT is required")

-- "noloop" turns the debugger's loop suppression off, so that every
-- instruction is logged. The line holds the state before the instruction.
-- The prefix matters: a bare "a" is the accumulator to the debugger.
local ram = {}
for address = 0, 0x3f do
    ram[#ram + 1] = string.format("db@0x%x", address)
end
debugger:command("trace " .. out .. "/cpu.trace,:maincpu,noloop," ..
    '{tracelog "T %x %x %x %x %x %x ' .. string.rep("%02x", 16) .. '",' ..
    "pc,a,sp,p1,p2,totalcycles," .. table.concat(ram, ",", 1, 16) ..
    ';tracelog "' .. string.rep("%02x", 24) .. '",' .. table.concat(ram, ",", 17, 40) ..
    ';tracelog "' .. string.rep("%02x", 24) .. '\\n",' .. table.concat(ram, ",", 41, 64) .. "}")
debugger.execution_state = "run"

emu.register_frame_done(function()
    debugger:command("trace off,:maincpu")
    machine:exit()
end)
