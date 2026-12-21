-- SPDX-License-Identifier: MPL-2.0
-- Stage 1 recorder. See docs/tools/PCE-MESEN-ORACLE.md.
local output = assert(io.open(assert(os.getenv("PCE_TRACE")), "wb"))
local cpu, bus = emu.cpuType.pce, emu.memType.pceMemory
local exec, read, write = emu.callbackType.exec, emu.callbackType.read, emu.callbackType.write
local entry = emu.read(0xfffe, bus) | (emu.read(0xffff, bus) << 8)
local started, reset_requested, done = false, false, false
local last_irq, instructions = 0, 0

local function clock(state)
    return state["memoryManager.cycleCount"], state["cpu.cycleCount"]
end

local function instruction(addr, value)
    if done then return end
    local state = emu.getState()
    if not started then
        if addr == entry and state["cpu.cycleCount"] == 0 then
            started = true
            output:write("# pce-oracle-v1\n",
                "# I master cpu pc op a x y sp p mpr0..7 speed pending mask\n",
                "# R/W master cpu logical-address data\n",
                "# S master cpu pending; D master cpu handler-pc pending\n",
                "# END five mailbox bytes\n")
        elseif not reset_requested then
            reset_requested = true
            emu.reset()
        end
        if not started then return end
    end

    instructions = instructions + 1
    if instructions > 4096 then
        done = true
        output:close()
        emu.stop(1)
        return
    end

    local master, cycles = clock(state)
    local mpr = {}
    for page = 0, 7 do
        mpr[#mpr + 1] = ("%02X"):format(state[("memoryManager.mpr[%d]"):format(page)])
    end
    output:write(("I %d %d %04X %02X %02X %02X %02X %02X %02X %s %s %02X %02X\n")
        :format(master, cycles, addr, value, state["cpu.a"], state["cpu.x"],
            state["cpu.y"], state["cpu.sp"], state["cpu.ps"], table.concat(mpr),
            state["memoryManager.fastCpuSpeed"] and "H" or "L",
            state["memoryManager.activeIrqs"], state["memoryManager.disabledIrqs"]))
end

local function record(kind, state, addr, value)
    local master, cycles = clock(state)
    output:write(("%s %d %d %04X %02X\n"):format(kind, master, cycles, addr, value))
end

local function bus_read(addr, value)
    if not started or done then return end
    local state = emu.getState()
    if addr >= 0x2000 or state["memoryManager.mpr[0]"] == 0xff then
        record("R", state, addr, value)
    end
end

local function bus_write(addr, value)
    if not started or done then return end
    local state = emu.getState()
    if addr >= 0x2000 or state["memoryManager.mpr[0]"] == 0xff then
        record("W", state, addr, value)
    end
end

local function transfer_sample()
    if not started or done then return end
    local state = emu.getState()
    local pending = state["memoryManager.activeIrqs"]
    if pending ~= last_irq then
        local master, cycles = clock(state)
        output:write(("S %d %d %02X\n"):format(master, cycles, pending))
        last_irq = pending
    end
end

local function interrupt()
    if not started or done then return end
    local state = emu.getState()
    local master, cycles = clock(state)
    output:write(("D %d %d %04X %02X\n")
        :format(master, cycles, state["cpu.pc"], state["memoryManager.activeIrqs"]))
end

local function mailbox(addr, value)
    if not started or done or value ~= 0x54 then return end
    -- The write callback is before the write commits. The other four
    -- bytes have already been written by the fixture.
    local bytes = { ("%02X"):format(value) }
    for i = 1, 4 do
        bytes[#bytes + 1] = ("%02X"):format(emu.read(0x0200 + i, emu.memType.pceWorkRam))
    end
    assert(bytes[2] == "4F" and bytes[3] == "50" and bytes[4] == "01",
        "invalid fixture mailbox")
    done = true
    output:write("END ", table.concat(bytes, " "), "\n")
    output:close()
    emu.stop(0)
end

emu.addMemoryCallback(instruction, exec, 0, 0xffff, cpu, bus)
emu.addMemoryCallback(bus_read, read, 0, 0x21ff, cpu, bus)
emu.addMemoryCallback(bus_write, write, 0, 0x22ff, cpu, bus)
emu.addMemoryCallback(transfer_sample, write, 0x2300, 0x2300, cpu, bus)
emu.addMemoryCallback(mailbox, write, 0x2200, 0x2200, cpu, bus)
emu.addEventCallback(interrupt, emu.eventType.irq)
