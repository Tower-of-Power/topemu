local machine = manager.machine
local cpu = assert(machine.devices[":maincpu"])
local bus = cpu.spaces.program
local screen = assert(machine.screens[":screen"])
local analog = machine.ioport.ports[":analog_0"]:field(0xff)
local keypad = machine.ioport.ports[":keypad.0"]:field(0x04)
local debugger = machine.debugger
local io_trace = assert(io.open("inputs.csv", "wb"))

io_trace:write("frame,pc,ready,pot0,allpot,kbcode,skstat\n")
debugger:command('trace boot.trace,:maincpu,noloop,{tracelog "%04X,%02X\\n",pc,pb@d40b}')
debugger.execution_state = "run"

local frame = 0
local subscription = emu.add_machine_frame_notifier(function()
    frame = frame + 1
    io_trace:write(("%d,%04x,%02x,%02x,%02x,%02x,%02x\n"):format(
        frame, cpu.state.PC.value, bus:read_u8(0x80), bus:read_u8(0xe800),
        bus:read_u8(0xe808), bus:read_u8(0xe809), bus:read_u8(0xe80f)))
    if frame == 1 then
        debugger:command("trace off")
        analog:set_value(32)
        keypad:set_value(0)
    elseif frame == 4 then
        analog:set_value(176)
        keypad:set_value(1)
    elseif frame == 8 then
        analog:set_value(32)
        keypad:set_value(0)
    elseif frame == 12 then
        local pixels, width, height = screen:pixels()
        assert(width == 335 and height == 239, "Unexpected visible raster")
        local codes = {[0xff975b0b] = 0x26, [0xffffa7cb] = 0x4c}
        local frame_codes = {}
        local foreground = 0
        -- The last seven visible rows are display blanking in this driver.
        for offset = 1, 335 * 232 * 4, 4 do
            local pixel = string.unpack("I4", pixels, offset)
            local code = assert(codes[pixel], ("Unexpected RGB %08x"):format(pixel))
            if code == 0x4c then foreground = foreground + 1 end
            frame_codes[#frame_codes + 1] = string.char(code)
        end
        assert(foreground > 0 and foreground < #frame_codes, "Missing test pattern")
        local file = assert(io.open("gtia-codes.u8", "wb"))
        file:write(table.concat(frame_codes))
        file:close()
        io_trace:close()
        machine:exit()
    end
end)
_G.a52_capture = subscription
