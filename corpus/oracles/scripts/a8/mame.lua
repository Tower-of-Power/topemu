local machine = manager.machine
local cpu = assert(machine.devices[":maincpu"])
local bus = cpu.spaces.program
local screen = assert(machine.screens[":screen"])
local debugger = assert(machine.debugger)
local trace = assert(io.open("beam.csv", "wb"))
local sio = assert(io.open("sio-io.csv", "wb"))
local frame = 0

local function sio_event(kind, register, value)
    sio:write(("%d,%02x,%04x,%s,%04x,%02x\n"):format(
        frame, bus:read_u8(0xd40b), cpu.state.PC.value, kind, register, value))
end

sio:write("completed_frames,vcount,pc,access,address,value\n")
local function tap(kind, address)
    local callback = function(offset, data)
        sio_event(kind, offset, data)
    end
    if kind == "read" then
        return bus:install_read_tap(address, address, "sio read", callback)
    end
    return bus:install_write_tap(address, address, "sio write", callback)
end

-- Keep the subscriptions alive until exit.
_G.a8_sio = {tap("write", 0xd303), tap("write", 0xd20d), tap("read", 0xd20d)}
debugger:command('trace boot.trace,:maincpu,noloop,{tracelog "%04X,%02X\\n",pc,pb@d40b}')
debugger.execution_state = "run"
trace:write("frame,vcount,pc,dstats,sector_first,sector_last,ready\n")

_G.a8_frames = emu.add_machine_frame_notifier(function()
    frame = frame + 1
    trace:write(("%d,%02x,%04x,%02x,%02x,%02x,%02x\n"):format(
        frame, bus:read_u8(0xd40b), cpu.state.PC.value,
        bus:read_u8(0x680), bus:read_u8(0x681), bus:read_u8(0x682), bus:read_u8(0x683)))
    if frame == 1 then
        debugger:command("trace off")
    elseif frame == 100 then
        if bus:read_u8(0x680) ~= 1 or bus:read_u8(0x681) ~= 0x1b
                or bus:read_u8(0x682) ~= 0x8e or bus:read_u8(0x683) ~= 0x5a then
            error("Disk probe did not complete successfully")
        end
        for index = 0, 127 do
            assert(bus:read_u8(0x1000 + index) == ((0x1b + index * 13) & 255),
                "Incorrect sector 2 payload")
        end
        local pixels, width, height = screen:pixels()
        local output = assert(io.open("frame.rgb", "wb"))
        output:write(("%dx%d\n"):format(width, height))
        for offset = 1, #pixels, 4 do
            -- MAME returns native-endian packed color integers.
            local pixel = string.unpack("I4", pixels, offset)
            output:write(string.char((pixel >> 16) & 255, (pixel >> 8) & 255, pixel & 255))
        end
        output:close()
        trace:close()
        sio:close()
        machine:exit()
    end
end)
