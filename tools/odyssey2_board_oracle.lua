-- SPDX-License-Identifier: MPL-2.0
-- Odyssey2 board trace from MAME. Written for TopEmu; it uses only MAME's
-- public Lua and debugger-command interface. Run by
-- tools/odyssey2_board_oracle.py, which describes the output.
local machine = manager.machine
local debugger = assert(machine.debugger)
local out = assert(os.getenv("ORACLE_OUT"), "ORACLE_OUT is required")

-- Six keyboard rows, then two joysticks. They reach the console at the next
-- frame, which is why the program begins with a delay.
local index = 0
for held in assert(os.getenv("ORACLE_HELD")):gmatch("%d+") do
    local port = index < 6 and ":KEY." .. index or ":JOY." .. index - 6
    for bit = 0, 7 do
        if tonumber(held) >> bit & 1 == 1 then
            machine.ioport.ports[port]:field(1 << bit):set_value(1)
        end
    end
    index = index + 1
end

-- The state before each instruction; tools/mcs48_oracle.lua explains the
-- command.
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

local frames = 0
emu.register_frame_done(function()
    frames = frames + 1
    if frames == 8 then
        debugger:command("trace off,:maincpu")
        machine:exit()
    end
end)
