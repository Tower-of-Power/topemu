#!/usr/bin/env lua5.4
-- SPDX-License-Identifier: MPL-2.0
-- A minimal synthetic machine. The host launches this script in the private
-- plugin directory and the real boot.lua owns both ends of each callback.
local reset, presave, postload, periodic, audio, frame_done
emu = {
    app_name = function() return "mame" end,
    app_version = function() return "0.289" end,
    app_build = function() return "fixture" end,
    add_machine_reset_notifier = function(fn)
        reset = fn
        return {is_active = true}
    end,
    add_machine_pre_save_notifier = function(fn)
        presave = fn
        return {is_active = true}
    end,
    add_machine_post_load_notifier = function(fn)
        postload = fn
        return {is_active = true}
    end,
    register_periodic = function(fn) periodic = fn end,
    register_frame_done = function(fn) frame_done = fn end,
    register_sound_update = function(fn) audio = fn end,
    pause = function() manager.machine.paused = true end,
    unpause = function() manager.machine.paused = false end,
    print_error = function(reason) error(reason) end
}

local function port(mask, token, class)
    local field = {
        mask = mask, type = token, player = 0, enabled = true,
        type_class = class or "controller", level = 0,
        set_value = function(self, level) self.level = level end
    }
    return {field = function(_, requested) if requested == mask then return field end end}
end

local function cpu()
    local share = {
        tag = ":cpu:work", bytewidth = 1, size = 4,
        read_u8 = function(_, offset) return 240 + offset end
    }
    local wrap_share = {
        tag = ":cpu:wrap", bytewidth = 1, size = 4,
        read_u8 = function(_, offset) return (offset + 1) * 10 end
    }
    local device = {
        state = {WIDE = {value = -1}, FLOAT = {is_float = true, value = 1.0}},
        memshare = function(_, tag)
            if tag == "work" then return share end
            if tag == "wrap" then return wrap_share end
        end
    }
    local function space(mirror)
        return {
            shift = 0, data_width = 8, address_mask = 65535,
            map = {
                global_mask = 0,
                device = device,
                entries = {
                    {address_start = 100, address_end = 103, address_mirror = 0,
                     address_mask = 0, share = "work", read = {handlertype = "ram"}},
                    {address_start = 0, address_end = 3, address_mirror = mirror,
                     address_mask = 0, read = {handlertype = "delegate"}}
                }
            }
        }
    end
    local mirrored = {
        shift = 0, data_width = 8, address_mask = 65535,
        map = {
            global_mask = 0,
            device = device,
            entries = {
                -- Pure RAM mirrored with gap (0x8000..0x8003 and 0x8008..0x800b).
                {address_start = 0x8000, address_end = 0x8003, address_mirror = 0x0008,
                 address_mask = 0, share = "work", read = {handlertype = "ram"}},
                -- Contiguous mirrored RAM (0x4000..0x4003 and 0x4004..0x4007).
                {address_start = 0x4000, address_end = 0x4003, address_mirror = 0x0004,
                 address_mask = 0, share = "wrap", read = {handlertype = "ram"}},
                -- Unrelated mirrored MMIO (0xd000..0xd7ff).
                {address_start = 0xd000, address_end = 0xd007, address_mirror = 0x07f8,
                 address_mask = 0, read = {handlertype = "delegate"}},
                -- Degenerate mirror overlapping its own range bits.
                {address_start = 0x2000, address_end = 0x2003, address_mirror = 0x0002,
                 address_mask = 0, share = "work", read = {handlertype = "ram"}},
                -- Non-zero address_mask entry (must be refused).
                {address_start = 0x3000, address_end = 0x3003, address_mirror = 0,
                 address_mask = 0x0001, share = "work", read = {handlertype = "ram"}}
            }
        }
    }
    device.spaces = {program = space(0), ambiguous = space(100), mirrored = mirrored}
    return device
end

local function devices()
    local function share(tag, size, width)
        return {
            tag = tag, size = size, bytewidth = width or 1,
            read_u8 = function(_, offset)
                assert(offset >= 0 and offset < size)
                return (offset * 3 + 7) % 256
            end
        }
    end
    local external = {
        display = share(":display", 2048), clash = share(":clash", 4),
        wide = share(":wide", 4, 2), short = share(":short", 2),
        buffer = share(":buffer", 2048)
    }
    local internal = {scratch = share(":maincpu:scratch", 4), clash = share(":maincpu:clash", 4)}
    local imported = {buffer = share(":slot:buffer", 2048)}
    local function lookup(shares)
        return function(_, tag)
            if tag == ":buffer" then return external.buffer end
            if tag == "^display" then return external.display end
            return shares[tag]
        end
    end
    local device = {
        memshare = lookup(internal),
        owner = {memshare = lookup(external)},
        state = {BUS_READS = {value = 0}}
    }
    local function entry(base, size, tag, kind)
        return {
            address_start = base, address_end = base + size - 1, address_mirror = 0,
            address_mask = 0, share = tag, read = {handlertype = kind or "ram"}
        }
    end
    local function bus_read()
        local count = device.state.BUS_READS
        count.value = count.value + 1
        error("unexpected address space read")
    end
    device.spaces = {program = {
        shift = 0, data_width = 8, address_mask = 65535,
        read_u8 = bus_read, read_direct_u8 = bus_read,
        map = {global_mask = 0, device = device, entries = {
            entry(0x40, 4, "scratch"),
            entry(0x1000, 2048, "display"),
            entry(0x2000, 2048, "display", "delegate"),
            entry(0x3000, 2048, "display", "port"),
            entry(0x4000, 2048, "display"),
            entry(0x4002, 1, nil, "delegate"),
            entry(0x5000, 4, "clash"),
            entry(0x6000, 4, "wide"),
            entry(0x7000, 4, "short"),
            entry(0x8000, 4, "missing"),
            entry(0x9000, 2048, "buffer"),
            entry(0xa000, 2048, ":buffer"),
            entry(0xb000, 2048, "^display"),
            entry(0xc000, 4, "")
        }}
    }}
    return {
        [":cpu"] = cpu(), [":maincpu"] = device, [":"] = device.owner,
        [":slot"] = {memshare = lookup(imported)}
    }
end

local period = 20000000000000000
local function new_machine(recreated)
    local mode = arg[1]
    local coin = port(1, "COIN1")
    local button = port(128, "P2_BUTTON1")
    local key1 = port(4, "KEYBOARD", "keyboard")
    local key2 = port(8, "KEYBOARD", "keyboard")
    local machine = {
        system = {name = mode, supports_save = true},
        samplerate = 48000, vector_devices = {}, paused = false,
        sounds = {[":mono"] = {device = {tag = ":mono"}, speaker = true, inputs = 1}},
        devices = devices(),
        ioport = {
            ports = {[":SYSTEM"] = coin, [":P2"] = button, [":KBD1"] = key1, [":KBD2"] = key2},
            input_type_to_token = function(_, token) return token end
        }
    }
    machine.cassettes = {}
    if mode == "zx81" or mode == "decks" then
        local cass = {
            exists = true, position = 0, length = 30, motor_state = true,
            is_playing = false, is_stopped = true,
            play = function(self) self.is_playing, self.is_stopped = true, false end,
            stop = function(self) self.is_playing, self.is_stopped = false, true end,
            seek = function(self, t, origin)
                assert(self.is_stopped and origin == "set")
                self.position = t
            end
        }
        machine.cassettes[":cassette"] = cass
        if mode == "decks" then
            machine.cassettes[":empty"] = {exists = false}
            cass.seek = nil
        end
    end
    if mode == "zx81" then
        machine.system.supports_save = false
        local cpu = machine.devices[":maincpu"]
        local map = cpu.spaces.program.map
        map.spacenum = 0
        map.entries = {
            {address_start = 0, address_end = 0x1fff, address_mirror = 0x2000,
             address_mask = 0, read = {handlertype = "rom"}},
            {address_start = 0x4000, address_end = 0xffff, address_mirror = 0,
             address_mask = 0, read = {handlertype = "ram"}}
        }
        cpu.items = {["0/4000-ffff"] = 0}
        machine.devices[":ram"] = {items = {["0/m_pointer"] = 1}, memshare = function() end}
        emu.item = function(index)
            if index == 1 then return {size = 1, count = 0x4000} end
            assert(index == 0)
            return {size = 1, count = 0xc000, read_block = function(_, offset, size)
                if offset == 100 then return "" end
                if offset == 101 then error("failed backing read") end
                local bytes = {}
                for i = 1, size do bytes[i] = string.char((offset + i - 1) % 256) end
                return table.concat(bytes)
            end}
        end
    end
    local screen_type = mode == "svg" and "svg" or mode == "vector" and "vector" or "raster"
    local width = mode == "svg" and 4 or mode == "rot90" and 3 or 2
    local height = (mode == "svg" or mode == "rot90") and 2 or 1
    local displayed, drawing = string.rep("\0", 8), string.rep("\0", 8)
    local transform = ({
        rot90 = {5, 6, 90, false},
        rot270 = {6, 5, 270, false},
        flip = {1, 1, 0, true}
    })[mode] or {0, 0, 0, false}
    local screen = {
        tag = ":screen", screen_type = screen_type, width = width, height = height,
        container = {orientation = transform[1]},
        refresh_attoseconds = period, frame_number = function() return machine.index end,
        orientation = function() return transform[3], transform[4], false end,
        pixels = function() return drawing, width, height end
    }
    local native, nearest = false, false
    for i, flag in ipairs(arg) do
        if flag == "-snapview" then native = arg[i + 1] == "native" end
        if flag == "-nosnapbilinear" then nearest = true end
    end
    machine.video = {
        snap_native = native, snapshot_target = {orientation = 0},
        snapshot_size = function(self)
            assert(nearest and self.snapshot_target.orientation == transform[2])
            return width, height
        end,
        snapshot_pixels = function()
            if mode == "post" then
                assert(width > 0 and height > 0)
                if machine.index == 203 then return string.rep("\0", width * height * 4) end
                if machine.index == 204 then return string.pack("<I4I4I4I4I4I4", 1, 2, 3, 4, 5, 6) end
            end
            if mode == "static" then return displayed end
            if mode == "short" and machine.index > 0 then return "" end
            local marker = machine.soft and 1 or 0
            machine.soft = false
            if mode == "rot90" then
                local out = {}
                for i = 1, 6 do out[i] = string.pack("<BBBB", i, i + 10, i + 20, 0) end
                return table.concat(out)
            end
            if mode == "svg" then
                local out = {}
                for i = 1, 8 do out[i] = string.pack("<BBBB", i, i + 30, i + 60, 0) end
                return table.concat(out)
            end
            local kbits = key1:field(4).level | (key2:field(8).level << 1)
            return string.pack("<BBBBI4", coin:field(1).level, button:field(128).level,
                               marker, kbits, machine.index)
        end
    }
    function machine:publish()
        if mode ~= "static" or self.index < 2 then return end
        -- The menu appears once without input. Only cursor transitions
        -- redraw and swap buffers after that.
        local menu = string.pack("<I4I4", 1, coin:field(1).level)
        if menu ~= displayed then drawing, displayed = displayed, menu end
    end
    machine.screens = {screen, at = function(self, index) return self[index] end}
    function machine:set_index(index)
        local cass = self.cassettes[":cassette"]
        if cass and cass.is_playing then cass.position = cass.position + 0.02 end
        self.index = index
        self.time = {seconds = index // 50, attoseconds = index % 50 * period}
        if recreated then screen.frame_number = index end
        if mode == "post" then
            -- A short interval and a long one with unchanged nominal timing.
            -- Then a blank callback, a stale texture and two new rasters.
            local ms = index * 20
            if index == 199 then ms = ms - 15 end
            if index >= 203 then ms = ms - 10 end
            if index >= 204 then ms = ms - 10 end
            self.time = {seconds = ms // 1000, attoseconds = ms % 1000 * (period // 20)}
            screen.frame_number = 42 + index
            if index == 199 then screen.frame_number = 240 end
            if index == 200 then screen.frame_number = 243 end
            if index >= 202 then screen.frame_number = index - 202 end
            screen.refresh_attoseconds = index >= 202 and index <= 204 and period // 2 or period
            width, height = 2, 1
            if index == 201 then width, height = 0, 0 end
            if index == 203 then width, height = 320, 200 end
            if index == 204 then width, height = 3, 2 end
            screen.width, screen.height = width, height
            if index == 202 then screen.width, screen.height = 320, 200 end
        elseif index == 2 then
            if mode == "backwards" then self.time.attoseconds = period // 2 end
            if mode == "stalled" then self.time.attoseconds = period end
            if mode == "badclock" then screen.refresh_attoseconds = 0 end
            if mode == "badrate" then self.samplerate = 44100 end
        end
    end
    function machine:soft_reset() self.soft = true end
    function machine:hard_reset() self.hard = true end
    function machine:exit() self.ended = true end
    local attempts = 0
    function machine:save(slot)
        assert(self.system.supports_save)
        self.paused = false
        self.pending_save = slot
    end
    function machine:load(slot)
        self.paused = false
        self.pending_load = slot
    end
    function machine:handle_saveload()
        if self.pending_save then
            local slot = self.pending_save
            self.pending_save = nil
            attempts = attempts + 1
            presave()
            local path = "sta/" .. self.system.name .. "/" .. slot .. ".sta"
            if attempts == 1 then
                -- Simulate empty file refusal
                local f = assert(io.open(path, "wb"))
                f:close()
            elseif attempts == 2 then
                -- Simulate missing file refusal
            elseif attempts == 3 then
                -- Simulate missing file refusal on third try too
            else
                local f = assert(io.open(path, "wb"))
                assert(f:write(string.pack("<I4", self.index)))
                assert(f:close())
            end
            return true
        elseif self.pending_load then
            local slot = self.pending_load
            self.pending_load = nil
            local path = "sta/" .. self.system.name .. "/" .. slot .. ".sta"
            local f = io.open(path, "rb")
            local bytes = f and f:read("a")
            if f then f:close() end
            if bytes and #bytes == 4 then
                self:set_index(string.unpack("<I4", bytes))
                postload()
                return true
            end
        end
        return false
    end
    machine:set_index(0)
    return machine
end

manager = {machine = new_machine(false)}
print("Machine starting")
dofile("boot.lua")
reset()
local channel = {}
for i = 1, 960 do channel[i] = i == 1 and -0.5 or 0 end
while true do
    local machine = manager.machine
    machine:publish()
    frame_done()
    if machine.ended then break end
    while machine:handle_saveload() do
        while machine.paused and not machine.ended do
            periodic()
            if machine.pending_save or machine.pending_load then break end
        end
        if machine.ended then break end
    end
    if machine.ended then break end
    if machine.hard then
        print("Old machine stopping")
        manager.machine = new_machine(true)
        reset()
    else
        if machine.soft then reset() end
        machine:set_index(machine.index + 1)
        assert(machine.sounds[":mono"].hook)
        local hooks = 1
        if arg[1] == "post" then
            if machine.index == 199 or machine.index == 203 then hooks = 0 end
            if machine.index == 200 then hooks = 2 end
        end
        for _ = 1, hooks do audio({[":mono"] = {channel}}) end
    end
end
