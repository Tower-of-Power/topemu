-- SPDX-License-Identifier: MPL-2.0
-- Odyssey2 picture oracle. Written for TopEmu; it uses only MAME's public Lua
-- interface. Run by tools/odyssey2_oracle.py, which describes the output.
local machine = manager.machine
local out = assert(os.getenv("ORACLE_OUT"), "ORACLE_OUT is required")
local wait = tonumber(os.getenv("ORACLE_FRAMES") or "8")
local frames = 0

emu.register_frame_done(function()
    frames = frames + 1
    if frames ~= wait then
        return
    end
    local pixels, width, height = machine.screens[":screen"]:pixels()
    local ram = machine.devices[":maincpu"].spaces["data"]
    local pens = {}
    local palette = machine.palettes[":palette"]
    for pen = 0, 15 do
        pens[#pens + 1] = string.format("%06x", palette:pen_color(pen) & 0xffffff)
    end
    local meta = assert(io.open(out .. "/meta.txt", "w"))
    meta:write(string.format("version %s\nwidth %d\nheight %d\n", emu.app_version(), width, height))
    meta:write(string.format("status %d\ncollision %d\ndone %d\n",
        ram:read_u8(0x20), ram:read_u8(0x21), ram:read_u8(0x22)))
    meta:write("pens " .. table.concat(pens, " ") .. "\n")
    meta:close()
    local file = assert(io.open(out .. "/pixels.bin", "wb"))
    file:write(pixels)
    file:close()
    machine:exit()
end)
