-- Run by MAME's -autoboot_script option in a private working directory.
local machine = manager.machine
local cpu = assert(machine.devices[":maincpu"])
local debugger = assert(machine.debugger)
local program = assert(cpu.spaces.program)
local state = cpu.state
assert(cpu.shortname == "tmp95c061" and program.data_width == 8)

-- These save items are from the pinned binary's public Lua item enumeration.
-- The generic debugger's CURFLAGS setter does not update the bank selector.
local function save_item(name)
    local index = assert(cpu.items["0/m_" .. name], name)
    return emu.item(index)
end
local alternate_flags = save_item("f2")
local active_bank = save_item("regbank")
local prefetch_clear = save_item("prefetch_clear")

local registers = {"PC", "CURFLAGS", alternate_flags, active_bank}
for bank = 0, 3 do
    for _, name in ipairs({"XWA", "XBC", "XDE", "XHL"}) do
        registers[#registers + 1] = name .. bank
    end
end
for _, name in ipairs({"XIX", "XIY", "XIZ", "XNSP", "XSSP"}) do
    registers[#registers + 1] = name
end
for channel = 0, 3 do
    for _, name in ipairs({"DMAS", "DMAD", "DMAC", "DMAM"}) do
        registers[#registers + 1] = name .. channel
    end
end

local input = assert(io.open("cases.txt", "r"))
local output = assert(io.open("capture.txt", "w"))
local case, capture, done

local function emit(kind, values)
    output:write(kind)
    for _, value in ipairs(values) do output:write(string.format(" %x", value)) end
    output:write("\n")
end

local function snapshot(kind)
    local values = {}
    for index, register in ipairs(registers) do
        if type(register) == "string" then
            values[index] = state[register].value
        else
            values[index] = register:read(0)
        end
    end
    emit(kind, values)
end

local function tap(kind, address, value, mask)
    if capture then emit(kind, {address, value, mask}) end
end

local taps = {
    program:install_read_tap(0, 0xffffff, "tlcs900h read", function(address, value, mask)
        tap("read", address, value, mask)
    end),
    program:install_write_tap(0, 0xffffff, "tlcs900h write", function(address, value, mask)
        tap("write", address, value, mask)
    end),
}

local function finish()
    done = true
    capture = false
    for _, handle in ipairs(taps) do handle:remove() end
    input:close()
    output:close()
    machine:exit()
end

local function write_bytes(address, hex)
    local offset = 0
    for byte in hex:gmatch("%x%x") do
        program:write_u8(address + offset, tonumber(byte, 16))
        offset = offset + 1
    end
end

local function step()
    if done or debugger.execution_state ~= "stop" then return end
    assert(debugger.visible_cpu.tag == cpu.tag, "unexpected debugger CPU")
    capture = false
    if case then
        snapshot("after")
        local bytes = {}
        for offset = 0, case.data_size - 1 do
            bytes[#bytes + 1] = program:read_u8(case.data_address + offset)
        end
        emit("data", bytes)
    end

    local line = input:read("*l")
    if not line then
        emit("done", {})
        finish()
        return
    end
    local fields = {}
    for field in line:gmatch("%x+") do fields[#fields + 1] = field end
    assert(#fields == #registers + 3, "invalid case row")
    case = {data_address = tonumber(fields[2], 16), data_size = #fields[3] // 2}
    for index, register in ipairs(registers) do
        local value = tonumber(fields[index + 3], 16)
        if type(register) == "string" then
            state[register].value = value
        else
            register:write(0, value)
        end
    end
    write_bytes(state.PC.value, fields[1])
    write_bytes(case.data_address, fields[3])
    prefetch_clear:write(0, 1)
    snapshot("before")
    capture = true
    cpu.debug:step(1)
end

emu.register_periodic(function()
    local ok, err = pcall(step)
    if not ok then
        output:write("error ", tostring(err), "\n")
        finish()
    end
end)
