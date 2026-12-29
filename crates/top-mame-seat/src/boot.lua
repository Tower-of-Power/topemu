-- SPDX-License-Identifier: MPL-2.0
-- MS01, private MAME 0.289 plugin bootstrap. See wire.rs and ADR-0079.
-- Only FIELD and HARD return control to the running scheduler.
local pack, unpack = string.pack, string.unpack
local requests = assert(io.open("/dev/fd/3", "rb"))
local replies = assert(io.open("/dev/fd/4", "wb"))
local OPEN, FIELD, HARD, SAVE, LOAD, REGISTER, RAM, TAPE = 1, 2, 3, 4, 5, 6, 7, 8
local generation, sequence, edge = nil, 0, 0
local header, pending, ended
local bindings, speakers, screen = {}, {}, nil
local blocks, samples, first = {}, 0, 0
local reset_seen, presave_seen, postload_seen = false, false, false
local need_reset, levels, save_before, load_target
local reset = emu.add_machine_reset_notifier(function()
    reset_seen = true
end)
local presave = emu.add_machine_pre_save_notifier(function()
    if pending == SAVE then
        presave_seen = true
        emu.pause()
    end
end)
local postload = emu.add_machine_post_load_notifier(function()
    if pending == LOAD then
        postload_seen = true
        emu.pause()
    end
end)

local function receive()
    local prefix = requests:read(4)
    if not prefix then return end
    local len = unpack("<I4", prefix)
    assert(len >= 29 and len <= 32 * 1024 * 1024 + 69)
    local data = assert(requests:read(len))
    assert(#data == len)
    local magic, op, id, seq, cut, pos = unpack("<c4BI8I8I8", data)
    assert(magic == "MS01" and seq == sequence + 1 and cut == edge)
    assert((generation == nil and op == OPEN) or (id == generation and op ~= OPEN))
    generation, sequence, header = id, seq, data:sub(1, pos - 1)
    return op, data:sub(pos)
end

local function reply(data)
    local status = data and 0 or 1
    data = data or ""
    assert(replies:write(pack("<I4", #header + 1 + #data), header, pack("B", status), data))
    assert(replies:flush())
end

local function configure(body)
    local pos = 1
    for i = 1, 2 do
        local tag, index
        tag, index, pos = unpack("<s1B", body, pos)
        speakers[i] = {tag = tag, channel = index + 1}
    end
    local count
    count, pos = unpack("B", body, pos)
    for i = 1, count do
        local port, bit, tag, mask, token
        port, bit, tag, mask, token, pos = unpack("<BBs1I4s1", body, pos)
        bindings[i] = {port = port + 1, bit = bit, tag = tag, mask = mask, token = token}
    end
    assert(pos == #body + 1)
end

local function apply(pads)
    local ioport = manager.machine.ioport
    for _, b in ipairs(bindings) do
        local field = assert(ioport.ports[b.tag]:field(b.mask))
        assert(field.mask == b.mask and field.enabled and not field.is_analog and not field.toggle)
        assert(field.type_class == "controller" or field.type_class == "misc"
            or field.type_class == "keyboard")
        assert(ioport:input_type_to_token(field.type, field.player) == b.token)
        field:set_value((pads[b.port] >> b.bit) & 1)
    end
end

-- At frame_done a changed screen has already exchanged its drawing bitmap
-- for the previous one. Unchanged fields can leave screen:pixels() there
-- indefinitely. The native snapshot renders the published texture in memory.
-- MAME f34f025 (single-source), src/emu/screen.cpp:1493-1538,1778-1809,
-- video.cpp:125-161,214-258,1026-1086, src/frontend/mame/luaengine.cpp:2178-2207.
local function snapshot_size()
    local video = manager.machine.video
    assert(video.snap_native)
    -- Cancel the container transform on the hidden target only. Quarter
    -- turns are each other's inverse, the other six transforms invert
    -- themselves. The host still applies the requested orientation once.
    -- src/emu/emucore.h:171-178, render.cpp:1615-1631,2502.
    local flags = screen.container.orientation
    video.snapshot_target.orientation = flags == 5 and 6 or flags == 6 and 5 or flags
    local w, h = video:snapshot_size()
    assert(w >= 0 and h >= 0 and w <= 4096 and h <= 4096 and w * h <= 4194304)
    return w, h
end

local function raster(w, h)
    local pixels = manager.machine.video:snapshot_pixels()
    assert(#pixels == 4 * w * h)
    return pixels
end

local function bind()
    local machine = manager.machine
    assert(#machine.screens == 1 and #machine.vector_devices == 0)
    screen = assert(machine.screens:at(1))
    -- The pinned 0.289 binding exposes this property. See ADR-0079 §4.
    assert(screen.screen_type == "raster" or screen.screen_type == "lcd"
        or screen.screen_type == "svg")
    for _, tap in ipairs(speakers) do
        local sound = assert(machine.sounds[tap.tag])
        assert(sound.device.tag == tap.tag and sound.speaker and tap.channel <= sound.inputs)
        sound.hook = true
    end
    apply(levels)
end

local function stamp()
    local frame = screen.frame_number
    if type(frame) == "function" then frame = screen:frame_number() end
    local now = manager.machine.time
    return pack("<I8I8I8", frame, now.seconds, now.attoseconds)
end

local function grid(w, h)
    return pack("<I8I4I4I4", screen.refresh_attoseconds, w, h,
                manager.machine.samplerate)
end

local function orientation()
    if type(screen.orientation) == "function" then
        local angle, flipx, flipy = screen:orientation()
        local rot = angle == 90 and 1 or angle == 180 and 2 or angle == 270 and 3 or 0
        assert(angle == rot * 90)
        return rot | (flipx and 4 or 0) | (flipy and 8 or 0)
    end
    return 0
end

local function hello()
    levels, edge, first = {0, 0}, 0, 0
    bind()
    local w, h = snapshot_size()
    assert(w == screen.width and h == screen.height and w > 0 and h > 0)
    raster(w, h) -- validate the preroll bitmap without publishing it
    reply(pack("<s1s1s1s1s1", emu.app_name(), emu.app_version(), emu.app_build(),
               manager.machine.system.name, screen.tag) .. stamp() .. grid(w, h)
          .. pack("B", orientation()))
end

local function audio(data)
    if pending ~= FIELD then return end
    local function channel(tap)
        return assert(data[tap.tag][tap.channel])
    end
    local left, right = channel(speakers[1]), channel(speakers[2])
    local n = #left
    assert(n == #right)
    if n == 0 then return end
    assert(samples + n <= 8192 and #blocks < 64)
    local now = manager.machine.time
    local raw = {pack("<I8I8I8I4", now.seconds, now.attoseconds, first, n)}
    for i = 1, n do raw[i + 1] = pack("<ff", left[i], right[i]) end
    blocks[#blocks + 1] = table.concat(raw)
    samples, first = samples + n, first + n
end

local function finish_field()
    assert(reset_seen == need_reset)
    if need_reset then bind() end
    -- Visible area and published texture can change on different callbacks.
    -- Keep the credit and its sound pending while there is no native target.
    local w, h = snapshot_size()
    if w == 0 or h == 0 then return false end
    local pixels = raster(w, h)
    edge = edge + 1
    reply(pack("<I8", edge) .. stamp() .. grid(w, h) .. pixels
          .. pack("<I4", #blocks) .. table.concat(blocks))
    return true
end

local function fill_below(x)
    x = x | (x >> 1)
    x = x | (x >> 2)
    x = x | (x >> 4)
    x = x | (x >> 8)
    x = x | (x >> 16)
    return x
end

local function entry_overlap(s, e, m, base, last)
    if s < 0 or e < s or m < 0 then return nil, false end
    if m == 0 then
        if s > last or e < base then return false, false end
        return true, s <= base and e >= last
    end
    local used = s | e | fill_below(s ~ e)
    if last < s or base > (used | m) then return false, false end
    if (used & m) ~= 0 then return nil, false end
    local any, all = false, true
    local keep = ~m
    for a = base, last do
        local u = a & keep
        if u >= s and u <= e then
            any = true
        else
            all = false
        end
    end
    return any, all
end

-- A flattened map can contain entries from the CPU, its owner and imported
-- subdevices. Lua omits the per-entry base. Resolve against every possible
-- base and require a unique full tag with the exact backing geometry.
-- MAME f34f025 (single-source), src/emu/addrmap.cpp:767-795,886-955,
-- emumem_aspace.cpp:636-661,722-741, src/frontend/mame/luaengine.cpp:249-277,1494,
-- luaengine_mem.cpp:134-175,700-725,797-802.
local function ram_share(entry)
    local size = entry.address_end - entry.address_start + 1
    local share
    for _, device in pairs(manager.machine.devices) do
        local candidate = device:memshare(entry.share)
        if candidate and candidate.bytewidth == 1 and candidate.size == size then
            if not candidate.tag or (share and share.tag ~= candidate.tag) then return end
            share = candidate
        end
    end
    return share
end

-- MAME 0.289 (single-source, high confidence): src/mame/sinclair/zx.cpp:60-64,
-- 355-365 and zx_m.cpp:16-24. ZX81 allocates anonymous program RAM, then
-- unmaps its tail. :ram supplies the size, NOT the CPU bytes. Check its
-- allocation count (src/devices/machine/ram.cpp:173-181) before using the
-- CPU's registered backing. No save/load or bus access is involved.
-- src/emu/emumem_aspace.cpp:704-710, emumem.cpp:327-331,377-380, save.cpp:208;
-- src/frontend/mame/luaengine.cpp:1154-1170,1196-1227,1612-1631.
local function zx81_ram(dev, tag, name, map, entry, base, size)
    if manager.machine.system.name ~= "zx81" or tag ~= ":maincpu"
        or name ~= "program" or map.spacenum ~= 0
        or entry.address_start ~= 0x4000 or entry.address_end ~= 0xffff
        or entry.address_mirror ~= 0 or (entry.region and entry.region ~= "")
        or base < 0x4000 or base + size > 0x8000 then return end
    local ram = manager.machine.devices[":ram"]
    local index = ram and ram.items["0/m_pointer"]
    local backing = dev.items["0/4000-ffff"]
    if not index or not backing then return end
    local config, bytes = emu.item(index), emu.item(backing)
    if config.size ~= 1 or config.count ~= 0x4000
        or bytes.size ~= 1 or bytes.count ~= 0xc000 then return end
    local data = bytes:read_block(base - 0x4000, size)
    if type(data) == "string" and #data == size then return data end
end

local function inspect(op, body)
    local tag, name, pos = unpack("<s1s1", body)
    local dev = manager.machine.devices[tag]
    if not dev then return end
    if op == REGISTER then
        local reg = dev.state and dev.state[name]
        if not reg or reg.is_float then return end
        local value = reg.value
        if math.type(value) == "integer" then return pack("<i8", value) end
        return
    end
    local base, size = unpack("<I4I2", body, pos)
    local last = base + size - 1
    local space = dev.spaces[name]
    if not space or space.shift ~= 0 or space.data_width ~= 8 or last > space.address_mask
        or size < 1 or size > 4096 then return end
    -- Resolve an unambiguous backing share. Never call a bus handler or
    -- interpret a failed direct pointer read as a byte of zero.
    local map = space.map
    if not map or (map.global_mask ~= 0 and map.global_mask ~= space.address_mask) then return end
    local found
    for _, entry in pairs(map.entries) do
        local any, all = entry_overlap(entry.address_start, entry.address_end,
                                       entry.address_mirror, base, last)
        if any == nil then return end
        if any then
            if found or not all or entry.address_mask ~= 0
                or not entry.read or entry.read.handlertype ~= "ram" then return end
            found = entry
        end
    end
    if not found then return end
    if not found.share or found.share == "" then
        return zx81_ram(dev, tag, name, map, found, base, size)
    end
    local share = ram_share(found)
    if not share then return end
    local keep = ~found.address_mirror
    local start_addr = found.address_start
    local result = {}
    for i = 1, size do
        local offset = ((base + i - 1) & keep) - start_addr
        if offset < 0 or offset >= share.size then return end
        result[i] = string.char(share:read_u8(offset))
    end
    return table.concat(result)
end

local function state_path()
    return "sta/" .. manager.machine.system.name .. "/ms01.sta"
end

-- MAME 0.289 src/frontend/mame/luaengine.cpp:783-787,1498,1972-1988,2060;
-- src/devices/imagedev/cassette.cpp:204-228 (single-source, high confidence).
-- seek silently skips empty decks. Require mounted media and verify the result.
local function tape(body)
    local action, requested = unpack("<Bs1", body)
    local cass, tag
    for key, device in pairs(manager.machine.cassettes) do
        if requested == "" or key == requested then
            if cass then return pack("B", 2) end
            cass, tag = device, key
        end
    end
    if not cass then return pack("B", 1) end
    if not cass.exists then return pack("B", 3) end
    if action == 1 then
        cass:play()
        if not cass.is_playing then return end
    elseif action == 2 or action == 3 then
        if action == 3 and not cass.seek then return end
        cass:stop()
        if not cass.is_stopped then return end
        if action == 3 then
            cass:seek(0, "set")
            if cass.position ~= 0 then return end
        end
    elseif action ~= 0 then
        return
    end
    return pack("<Bs1ddBBB", 0, tag, cass.position, cass.length,
        cass.is_playing and 1 or 0, cass.is_stopped and 1 or 0, cass.motor_state and 1 or 0)
end

local function control(op, body)
    if op == OPEN then
        configure(body)
        hello()
    elseif op == TAPE then
        local ok, data = pcall(tape, body)
        reply(ok and data)
    elseif op == REGISTER or op == RAM then
        local ok, data = pcall(inspect, op, body)
        reply(ok and data)
    else
        error("unknown operation")
    end
end

local function park_loop(paused)
    local machine = manager.machine
    while true do
        local op, body = receive()
        if not op then
            ended = true
            machine:exit()
            return
        elseif op == FIELD then
            local soft, a, b = unpack("<BI2I2", body)
            levels, need_reset, reset_seen = {a, b}, soft == 1, false
            apply(levels)
            pending, blocks, samples = FIELD, {}, 0
            if need_reset then machine:soft_reset() end
            if paused then emu.unpause() end
            return
        elseif op == HARD then
            pending, screen, reset_seen = HARD, nil, false
            machine:hard_reset()
            if paused then emu.unpause() end
            return
        elseif op == SAVE then
            if machine.system.supports_save == false then
                reply(nil)
            else
                save_before = stamp()
                os.remove(state_path())
                pending, presave_seen = SAVE, false
                machine:save("ms01")
                return
            end
        elseif op == LOAD then
            local saved_edge, frame, sec, attos, index, pos = unpack("<I8I8I8I8I8", body)
            local bytes = body:sub(pos)
            assert(#bytes > 0 and #bytes <= 32 * 1024 * 1024)
            local path = state_path()
            local file = assert(io.open(path, "wb"))
            assert(file:write(bytes))
            assert(file:close())
            load_target = {
                edge = saved_edge,
                index = index,
                stamp = pack("<I8I8I8", frame, sec, attos),
            }
            pending, postload_seen = LOAD, false
            machine:load("ms01")
            return
        else
            control(op, body)
        end
    end
end

local function on_periodic()
    if ended or not manager.machine.paused then return end
    assert(reset.is_active and presave.is_active and postload.is_active)
    if pending == SAVE and presave_seen then
        pending, presave_seen = nil, false
        local path = state_path()
        local file = io.open(path, "rb")
        local bytes = file and file:read("a")
        if file then file:close() end
        os.remove(path)
        assert(stamp() == save_before)
        if type(bytes) == "string" and #bytes > 0 and #bytes <= 32 * 1024 * 1024 then
            reply(save_before .. bytes)
        else
            reply(nil)
        end
        save_before = nil
        park_loop(true)
    elseif pending == LOAD and postload_seen then
        pending, postload_seen = nil, false
        os.remove(state_path())
        assert(stamp() == load_target.stamp)
        edge, first = load_target.edge, load_target.index
        load_target = nil
        for _, tap in ipairs(speakers) do
            local sound = assert(manager.machine.sounds[tap.tag])
            sound.hook = true
        end
        reply(stamp() .. grid(snapshot_size()))
        park_loop(true)
    end
end

local function park()
    if ended or manager.machine.paused then return end
    assert(reset.is_active and presave.is_active and postload.is_active)
    if pending == FIELD then
        if not finish_field() then return end
    elseif pending == HARD then
        assert(reset_seen)
        hello()
    elseif pending == SAVE then
        os.remove(state_path())
        error("save failed")
    elseif pending == LOAD then
        os.remove(state_path())
        error("load failed")
    end
    pending, blocks, samples = nil, {}, 0
    park_loop(false)
end

-- A callback exception must not leave the guest free-running.
local function guarded(callback)
    return function(...)
        if ended then return end
        local ok, reason = pcall(callback, ...)
        if not ok then
            ended = true
            manager.machine:exit()
            emu.print_error(tostring(reason))
        end
    end
end

emu.register_sound_update(guarded(audio))
emu.register_periodic(guarded(on_periodic))
emu.register_frame_done(guarded(park))
