/* SPDX-License-Identifier: MPL-2.0 */
/* Synthetic ABI fixture. The content byte selects one independent scenario. */
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "libretro.h"

enum scenario {
    FRONTEND, OPTIONS_V0, OPTIONS_V1, OPTIONS_V2, VARIABLE_SIZE,
    SINGLE_SESSION, INCOMPLETE, MUST_INITIALIZE, VFS, HARDWARE,
    SPARSE_PORTS, MEMORY_MAP, VFS_SYMLINK
};

enum lifecycle { CLOSED, REGISTERED, INITIALIZED, LOADED, AV_QUERIED, UNLOADED };

static enum scenario mode;
static enum lifecycle phase;
static unsigned ports;
static unsigned options_version;
static uint8_t frames;
static uint8_t sram[32];
static uint8_t sys_ram[16];
static retro_environment_t env;
static retro_video_refresh_t video;
static retro_input_poll_t poll;
static retro_input_state_t input;
static struct retro_rumble_interface rumble;
static struct retro_led_interface led;
static struct retro_perf_callback perf;
static struct retro_perf_counter counter;
static const struct retro_vfs_interface *vfs;
static unsigned disc;
static bool ejected, option_visible;
static uint8_t key_event;
static retro_usec_t frame_time;
static unsigned time_calls;

unsigned retro_api_version(void) { return RETRO_API_VERSION; }

void retro_get_system_info(struct retro_system_info *info)
{
    *info = (struct retro_system_info) {
        .library_name = "H1 fixture",
        .library_version = "1",
        .valid_extensions = "fixture|h1",
    };
}

void retro_set_environment(retro_environment_t cb)
{
    assert(phase == CLOSED && cb);
    phase = REGISTERED;
    env = cb;
    bool yes = true;
    env(RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME, &yes);
    options_version = 0;
    env(RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION, &options_version);
}

void retro_set_video_refresh(retro_video_refresh_t cb) { video = cb; }
void retro_set_audio_sample(retro_audio_sample_t cb) { (void)cb; }
void retro_set_audio_sample_batch(retro_audio_sample_batch_t cb) { (void)cb; }
void retro_set_input_poll(retro_input_poll_t cb) { poll = cb; }
void retro_set_input_state(retro_input_state_t cb) { input = cb; }

void retro_init(void)
{
    assert(phase == REGISTERED && video && poll && input);
    phase = INITIALIZED;
    memset(sram, 0, sizeof(sram));
    for (unsigned i = 0; i < sizeof(sys_ram); i++)
        sys_ram[i] = (uint8_t)(0x10u + i);
    frames = 0;
    ports = 0;
    disc = 0;
    ejected = false;
    option_visible = true;
    key_event = 0;
    frame_time = 0;
    time_calls = 0;
    counter = (struct retro_perf_counter) { .ident = "h1 fixture" };
    vfs = NULL;
}

static bool option_is(const char *value)
{
    struct retro_variable var = { .key = "h1_mode" };
    return env(RETRO_ENVIRONMENT_GET_VARIABLE, &var) && var.value
        && strcmp(var.value, value) == 0;
}

static bool update_display(void)
{
    const bool visible = option_is("on");
    struct retro_core_option_display display = { "h1_detail", visible };
    if (!env(RETRO_ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY, &display))
        return false;
    const bool changed = visible != option_visible;
    option_visible = visible;
    return changed;
}

static bool register_options(void)
{
    if (options_version != 2)
        return false;
    static struct retro_variable v0[] = {
        { "h1_mode", "Fixture mode; off|on" }, { 0 },
    };
    static struct retro_core_option_definition v1[] = {
        {
            .key = "h1_mode", .desc = "Fixture mode",
            .values = { { "off", "Disabled" }, { "on", "Enabled" } },
            .default_value = "on",
        },
        { 0 },
    };
    static struct retro_core_option_v2_category categories[] = {
        { "fixture", "Fixture", "Synthetic controls" }, { 0 },
    };
    static struct retro_core_option_v2_definition definitions[] = {
        {
            .key = "h1_mode", .desc = "Fixture mode", .category_key = "fixture",
            .values = { { "off", "Disabled" }, { "on", "Enabled" } },
            .default_value = "off",
        },
        {
            .key = "h1_detail", .desc = "Detail", .category_key = "fixture",
            .values = { { "low", "Low" }, { "high", "High" } },
            .default_value = "low",
        },
        { 0 },
    };
    struct retro_core_options_v2 v2 = { categories, definitions };
    struct retro_core_options_update_display_callback display = { update_display };

    switch (mode) {
    case OPTIONS_V0:
        return env(RETRO_ENVIRONMENT_SET_VARIABLES, v0) && option_is("off");
    case OPTIONS_V1:
        return env(RETRO_ENVIRONMENT_SET_CORE_OPTIONS, v1) && option_is("on");
    default:
        return env(RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2, &v2)
            && env(RETRO_ENVIRONMENT_SET_CORE_OPTIONS_UPDATE_DISPLAY_CALLBACK, &display)
            && option_is("off") && update_display();
    }
}

static void mutate_option(void)
{
    bool changed = false;
    struct retro_variable var = { "h1_mode", "on" };
    sram[0] = env(RETRO_ENVIRONMENT_SET_VARIABLE, &var);
    sram[1] = option_is("on");
    sram[2] = env(RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE, &changed) && changed;
    sram[3] = env(RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE, &changed) && !changed;
}

static bool set_eject(bool open) { ejected = open; return true; }
static bool get_eject(void) { return ejected; }
static unsigned get_index(void) { return disc; }
static unsigned get_count(void) { return 2; }

static bool set_index(unsigned index)
{
    if (!ejected || index >= get_count())
        return false;
    disc = index;
    return true;
}

static bool disc_text(unsigned index, char *out, size_t len, const char *const *values)
{
    if (index >= get_count() || strlen(values[index]) >= len)
        return false;
    memcpy(out, values[index], strlen(values[index]) + 1);
    return true;
}

static bool disc_path(unsigned index, char *out, size_t len)
{
    const char *const paths[] = { "side-a.fixture", "side-b.fixture" };
    return disc_text(index, out, len, paths);
}

static bool disc_label(unsigned index, char *out, size_t len)
{
    const char *const labels[] = { "Side A", "Side B" };
    return disc_text(index, out, len, labels);
}

static void on_key(bool down, unsigned key, uint32_t character, uint16_t modifiers)
{
    key_event = 0;
    if (key == RETROK_a && character == 'A' && modifiers == RETROKMOD_SHIFT)
        key_event = down ? 1 : 2;
}

static void on_frame_time(retro_usec_t usec)
{
    frame_time = usec;
    time_calls++;
}

static bool messages(bool loading)
{
    struct retro_message legacy = { loading ? "H1 load" : "H1 run", 120 };
    struct retro_message_ext extended = {
        .msg = loading ? "H1 extended load" : "H1 extended run",
        .duration = 725, .priority = 3, .level = RETRO_LOG_WARN,
        .target = RETRO_MESSAGE_TARGET_ALL, .type = RETRO_MESSAGE_TYPE_PROGRESS,
        .progress = 42,
    };
    unsigned version = 0;
    return env(RETRO_ENVIRONMENT_GET_MESSAGE_INTERFACE_VERSION, &version) && version == 1
        && env(RETRO_ENVIRONMENT_SET_MESSAGE, &legacy)
        && env(RETRO_ENVIRONMENT_SET_MESSAGE_EXT, &extended);
}

static bool register_frontend(void)
{
    static const struct retro_controller_description port0_devices[] = {
        { "RetroPad", RETRO_DEVICE_JOYPAD },
        { "Analog", RETRO_DEVICE_ANALOG },
    };
    static const struct retro_controller_description joypad[] = {
        { "RetroPad", RETRO_DEVICE_JOYPAD },
    };
    struct retro_controller_info controllers[] = {
        { port0_devices, 2 }, { joypad, 1 }, { joypad, 1 }, { 0 },
    };
    struct retro_disk_control_ext_callback disk = {
        .set_eject_state = set_eject, .get_eject_state = get_eject,
        .get_image_index = get_index, .set_image_index = set_index,
        .get_num_images = get_count, .get_image_path = disc_path, .get_image_label = disc_label,
    };
    struct retro_keyboard_callback keyboard = { on_key };
    struct retro_frame_time_callback timing = { on_frame_time, 17000 };
    unsigned rotation = 1;
    unsigned disk_version = 0;
    uint64_t capabilities = 0;
    const uint64_t devices = (UINT64_C(1) << RETRO_DEVICE_JOYPAD)
        | (UINT64_C(1) << RETRO_DEVICE_ANALOG)
        | (UINT64_C(1) << RETRO_DEVICE_MOUSE) | (UINT64_C(1) << RETRO_DEVICE_LIGHTGUN)
        | (UINT64_C(1) << RETRO_DEVICE_POINTER) | (UINT64_C(1) << RETRO_DEVICE_KEYBOARD);
    return env(RETRO_ENVIRONMENT_SET_CONTROLLER_INFO, controllers)
        && env(RETRO_ENVIRONMENT_GET_INPUT_DEVICE_CAPABILITIES, &capabilities)
        && (capabilities & devices) == devices
        && env(RETRO_ENVIRONMENT_SET_KEYBOARD_CALLBACK, &keyboard)
        && env(RETRO_ENVIRONMENT_SET_FRAME_TIME_CALLBACK, &timing)
        && env(RETRO_ENVIRONMENT_GET_PERF_INTERFACE, &perf)
        && env(RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE, &rumble) && rumble.set_rumble_state
        && env(RETRO_ENVIRONMENT_GET_LED_INTERFACE, &led) && led.set_led_state
        && env(RETRO_ENVIRONMENT_GET_DISK_CONTROL_INTERFACE_VERSION, &disk_version)
        && disk_version == 1 && env(RETRO_ENVIRONMENT_SET_DISK_CONTROL_EXT_INTERFACE, &disk)
        && env(RETRO_ENVIRONMENT_SET_ROTATION, &rotation) && messages(true);
}

static bool register_quirks(void)
{
    static const uint64_t requested[] = {
        RETRO_SERIALIZATION_QUIRK_CORE_VARIABLE_SIZE, RETRO_SERIALIZATION_QUIRK_SINGLE_SESSION,
        RETRO_SERIALIZATION_QUIRK_INCOMPLETE, RETRO_SERIALIZATION_QUIRK_MUST_INITIALIZE,
    };
    uint64_t flags = requested[mode - VARIABLE_SIZE];
    uint64_t expected = flags;
    if (mode == VARIABLE_SIZE)
        expected |= RETRO_SERIALIZATION_QUIRK_FRONT_VARIABLE_SIZE;
    return env(RETRO_ENVIRONMENT_SET_SERIALIZATION_QUIRKS, &flags) && flags == expected;
}

bool retro_load_game(const struct retro_game_info *game)
{
    assert(phase == INITIALIZED);
    mode = FRONTEND;
    if (game) {
        if (game->size != 1 || !game->data)
            return false;
        mode = *(const uint8_t *)game->data;
    }
    bool loaded;
    switch (mode) {
    case FRONTEND:
        loaded = register_frontend();
        break;
    case OPTIONS_V0: case OPTIONS_V1: case OPTIONS_V2:
        loaded = register_options();
        break;
    case VARIABLE_SIZE: case SINGLE_SESSION: case INCOMPLETE: case MUST_INITIALIZE:
        loaded = register_quirks();
        break;
    case VFS:
    case VFS_SYMLINK: {
        struct retro_vfs_interface_info info = { .required_interface_version = 3 };
        loaded = env(RETRO_ENVIRONMENT_GET_VFS_INTERFACE, &info)
            && info.required_interface_version == 3 && info.iface;
        vfs = info.iface;
        break;
    }
    case SPARSE_PORTS: {
        static const struct retro_controller_description joypad[] = {
            { "RetroPad", RETRO_DEVICE_JOYPAD },
        };
        struct retro_controller_info controllers[] = {
            { joypad, 1 }, { joypad, 0 }, { joypad, 1 }, { 0 },
        };
        loaded = env(RETRO_ENVIRONMENT_SET_CONTROLLER_INFO, controllers);
        break;
    }
    case MEMORY_MAP: {
        static const struct retro_memory_descriptor descriptors[] = {
            {
                .flags = RETRO_MEMDESC_SYSTEM_RAM,
                .ptr = sys_ram,
                .offset = 4,
                .start = 0x00ff0000u,
                .select = 0,
                .disconnect = 0,
                .len = 8,
                .addrspace = "wram",
            },
            {
                .flags = RETRO_MEMDESC_SAVE_RAM,
                .ptr = NULL,
                .offset = 0,
                .start = 0,
                .select = 0,
                .disconnect = 0,
                .len = 4,
                .addrspace = "null",
            },
        };
        struct retro_memory_map map = {
            .descriptors = descriptors,
            .num_descriptors = 2,
        };
        loaded = env(RETRO_ENVIRONMENT_SET_MEMORY_MAPS, &map);
        break;
    }
    case HARDWARE: {
        struct retro_hw_render_callback request = {
            .context_type = RETRO_HW_CONTEXT_OPENGL_CORE, .version_major = 3, .version_minor = 3,
        };
        loaded = env(RETRO_ENVIRONMENT_SET_HW_RENDER, &request);
        break;
    }
    default:
        return false;
    }
    if (loaded)
        phase = LOADED;
    return loaded;
}

void retro_get_system_av_info(struct retro_system_av_info *info)
{
    assert(phase == LOADED);
    phase = AV_QUERIED;
    *info = (struct retro_system_av_info) {
        .geometry = { 2, 2, 2, 2, 0.0f }, .timing = { 60.0, 48000.0 },
    };
}

void retro_set_controller_port_device(unsigned port, unsigned device)
{
    assert(phase == AV_QUERIED && port < (mode == FRONTEND || mode == SPARSE_PORTS ? 3u : 2u));
    assert(device == RETRO_DEVICE_JOYPAD || device == RETRO_DEVICE_ANALOG
        || device == RETRO_DEVICE_NONE);
    ports |= 1u << port;
}

static bool sample_perf(void)
{
    if (!perf.get_time_usec || !perf.get_cpu_features || !perf.get_perf_counter
        || !perf.perf_register || !perf.perf_start || !perf.perf_stop || !perf.perf_log)
        return false;
    const retro_time_t usec = perf.get_time_usec();
    const retro_perf_tick_t ticks = perf.get_perf_counter();
    const uint64_t features = perf.get_cpu_features();
    const retro_perf_tick_t previous_calls = counter.call_cnt;
    const retro_perf_tick_t previous_total = counter.total;
    if (!counter.registered)
        perf.perf_register(&counter);
    perf.perf_start(&counter);
    perf.perf_stop(&counter);
    perf.perf_log();
    const retro_perf_tick_t end = perf.get_perf_counter();
    return counter.registered && counter.call_cnt == previous_calls + 1 && features == 0
        && perf.get_time_usec() >= usec && counter.start >= ticks && end >= counter.start
        && counter.total >= previous_total && counter.total - previous_total <= end - counter.start;
}

static void run_frontend(void)
{
    unsigned rotation = frames == 0 ? 2 : 3;
    sram[0] = env(RETRO_ENVIRONMENT_SET_ROTATION, &rotation) && messages(false);
    sram[1] = frame_time == 17000 && time_calls == (unsigned)frames + 1;
    sram[2] = key_event;
    sram[3] = input(0, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_LEFT, RETRO_DEVICE_ID_ANALOG_X) == -1234
        && input(0, RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_LEFT, RETRO_DEVICE_ID_ANALOG_Y) == 4321;
    const int16_t dx = input(0, RETRO_DEVICE_MOUSE, 0, RETRO_DEVICE_ID_MOUSE_X);
    const int16_t dy = input(0, RETRO_DEVICE_MOUSE, 0, RETRO_DEVICE_ID_MOUSE_Y);
    sram[4] = frames == 0 ? dx == 12 && dy == -7
        && input(0, RETRO_DEVICE_MOUSE, 0, RETRO_DEVICE_ID_MOUSE_LEFT) == 1 : dx == 0 && dy == 0;
    sram[5] = input(0, RETRO_DEVICE_LIGHTGUN, 0, RETRO_DEVICE_ID_LIGHTGUN_SCREEN_X) == 32767
        && input(0, RETRO_DEVICE_LIGHTGUN, 0, RETRO_DEVICE_ID_LIGHTGUN_SCREEN_Y) == -32767
        && input(0, RETRO_DEVICE_LIGHTGUN, 0, RETRO_DEVICE_ID_LIGHTGUN_TRIGGER) == 1
        && input(0, RETRO_DEVICE_LIGHTGUN, 0, RETRO_DEVICE_ID_LIGHTGUN_IS_OFFSCREEN) == 0;
    sram[6] = input(0, RETRO_DEVICE_POINTER, 0, RETRO_DEVICE_ID_POINTER_X) == -111
        && input(0, RETRO_DEVICE_POINTER, 0, RETRO_DEVICE_ID_POINTER_Y) == 222
        && input(0, RETRO_DEVICE_POINTER, 0, RETRO_DEVICE_ID_POINTER_PRESSED) == 1
        && input(0, RETRO_DEVICE_POINTER, 0, RETRO_DEVICE_ID_POINTER_COUNT) == 1;
    sram[7] = sample_perf();
    sram[8] = rumble.set_rumble_state(0, RETRO_RUMBLE_STRONG, frames == 0 ? 500 : 0)
        && rumble.set_rumble_state(0, RETRO_RUMBLE_WEAK, frames == 0 ? 250 : 0);
    led.set_led_state(2, frames == 0 ? 7 : 0);
    sram[9] = (uint8_t)(sram[30] + 1);
    const char *user = NULL;
    sram[10] = env(RETRO_ENVIRONMENT_GET_USERNAME, &user) && user
        && strcmp(user, "Fixture Player") == 0;
    sram[11] = (uint8_t)input(0, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_A);
    const uint16_t mask = (uint16_t)input(0, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_MASK);
    sram[12] = (uint8_t)(mask & 0xffu);
    sram[13] = (uint8_t)((mask >> 8) & 0xffu);
}

/* Each byte reports one result, in the order checked by h1.rs. */
enum vfs_result {
    SAVE_DIR, MKDIR, MKDIR_CHILD, OPEN_FILE, GET_PATH, WRITE_FILE, FLUSH_FILE, STAT_FILE,
    SEEK_FILE, TELL_FILE, READ_FILE, TRUNCATE_FILE, SIZE_FILE, CLOSE_FILE, OPEN_DIR,
    FILE_ENTRY, DIR_ENTRY, CLOSE_DIR, RENAME_FILE, STAT_RENAMED, REMOVE_FILE, STAT_REMOVED,
};

static bool path_join(char *out, size_t len, const char *base, const char *name)
{
    const int count = snprintf(out, len, "%s/%s", base, name);
    return count >= 0 && (size_t)count < len;
}

static void run_vfs(void)
{
    if (!vfs->get_path || !vfs->open || !vfs->close || !vfs->size || !vfs->tell
        || !vfs->seek || !vfs->read || !vfs->write || !vfs->flush || !vfs->remove
        || !vfs->rename || !vfs->truncate || !vfs->stat || !vfs->mkdir || !vfs->opendir
        || !vfs->readdir || !vfs->dirent_get_name || !vfs->dirent_is_dir || !vfs->closedir)
        return;
    const char *save = NULL;
    char dir[4096], child[4096], path[4096], renamed[4096];
    sram[SAVE_DIR] = env(RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY, &save) && save
        && path_join(dir, sizeof(dir), save, "h1-vfs")
        && path_join(child, sizeof(child), dir, "child")
        && path_join(path, sizeof(path), dir, "data")
        && path_join(renamed, sizeof(renamed), dir, "renamed");
    if (!sram[SAVE_DIR])
        return;
    sram[MKDIR] = vfs->mkdir(dir) == 0;
    sram[MKDIR_CHILD] = vfs->mkdir(child) == 0;

    struct retro_vfs_file_handle *file = vfs->open(path, RETRO_VFS_FILE_ACCESS_READ_WRITE,
                                                  RETRO_VFS_FILE_ACCESS_HINT_NONE);
    sram[OPEN_FILE] = file != NULL;
    if (!file)
        return;
    const char *opened_path = vfs->get_path(file);
    sram[GET_PATH] = opened_path && strcmp(opened_path, path) == 0;
    sram[WRITE_FILE] = vfs->write(file, "abcd", 4) == 4;
    sram[FLUSH_FILE] = vfs->flush(file) == 0;
    int32_t size = 0;
    sram[STAT_FILE] = vfs->stat(path, &size) == RETRO_VFS_STAT_IS_VALID && size == 4;
    sram[SEEK_FILE] = vfs->seek(file, 2, RETRO_VFS_SEEK_POSITION_START) == 2;
    sram[TELL_FILE] = vfs->tell(file) == 2;
    char data[2];
    sram[READ_FILE] = vfs->read(file, data, sizeof(data)) == 2 && memcmp(data, "cd", 2) == 0;
    sram[TRUNCATE_FILE] = vfs->truncate(file, 3) == 0;
    sram[SIZE_FILE] = vfs->size(file) == 3;
    sram[CLOSE_FILE] = vfs->close(file) == 0;

    struct retro_vfs_dir_handle *listing = vfs->opendir(dir, false);
    sram[OPEN_DIR] = listing != NULL;
    if (listing) {
        while (vfs->readdir(listing)) {
            const char *name = vfs->dirent_get_name(listing);
            const bool is_dir = vfs->dirent_is_dir(listing);
            if (name && strcmp(name, "data") == 0)
                sram[FILE_ENTRY] = !is_dir;
            if (name && strcmp(name, "child") == 0)
                sram[DIR_ENTRY] = is_dir;
        }
        sram[CLOSE_DIR] = vfs->closedir(listing) == 0;
    }
    sram[RENAME_FILE] = vfs->rename(path, renamed) == 0;
    sram[STAT_RENAMED] = vfs->stat(path, NULL) == 0
        && vfs->stat(renamed, &size) == RETRO_VFS_STAT_IS_VALID && size == 3;
    sram[REMOVE_FILE] = vfs->remove(renamed) == 0;
    sram[STAT_REMOVED] = vfs->stat(renamed, NULL) == 0;
}

static void run_vfs_symlink(void)
{
    const char *save = NULL;
    if (!env(RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY, &save) || !save)
        return;
    struct retro_vfs_dir_handle *listing = vfs->opendir(save, false);
    if (!listing)
        return;
    while (vfs->readdir(listing)) {
        const char *name = vfs->dirent_get_name(listing);
        const bool is_dir = vfs->dirent_is_dir(listing);
        if (!name)
            continue;
        if (strcmp(name, "link_to_dir") == 0) {
            sram[0] = 1;
            sram[1] = is_dir;
        } else if (strcmp(name, "link_to_file") == 0) {
            sram[2] = 1;
            sram[3] = is_dir;
        } else if (strcmp(name, "dangling_link") == 0) {
            sram[4] = 1;
            sram[5] = is_dir;
        }
    }
    (void)vfs->closedir(listing);
}

void retro_run(void)
{
    assert(phase == AV_QUERIED && ports == (mode == FRONTEND || mode == SPARSE_PORTS ? 7u : 3u));
    poll();
    if (mode == FRONTEND)
        run_frontend();
    if (frames == 0) {
        if (mode == OPTIONS_V2)
            mutate_option();
        if (mode == VFS)
            run_vfs();
        if (mode == VFS_SYMLINK)
            run_vfs_symlink();
    }
    frames++;
    const uint16_t pixels[4] = { frames, 0, 0, 0 };
    video(pixels, 2, 2, 2 * sizeof(*pixels));
}

size_t retro_serialize_size(void)
{
    assert(phase == AV_QUERIED && ports == (mode == FRONTEND || mode == SPARSE_PORTS ? 7u : 3u));
    if (mode == MUST_INITIALIZE && frames == 0)
        return 0;
    return mode == VARIABLE_SIZE && (frames & 1) != 0 ? 8 : 4;
}

bool retro_serialize(void *data, size_t size)
{
    const size_t wanted = retro_serialize_size();
    if (wanted == 0 || size < wanted)
        return false;
    memset(data, 0, wanted);
    *(uint8_t *)data = frames;
    return true;
}

bool retro_unserialize(const void *data, size_t size)
{
    if (size != 4 && (mode != VARIABLE_SIZE || size != 8))
        return false;
    const uint8_t restored = *(const uint8_t *)data;
    if (mode == VARIABLE_SIZE && size != ((restored & 1) != 0 ? 8u : 4u))
        return false;
    frames = restored;
    return true;
}

void *retro_get_memory_data(unsigned id)
{
    if (id == RETRO_MEMORY_SAVE_RAM)
        return sram;
    if (id == RETRO_MEMORY_SYSTEM_RAM && mode == MEMORY_MAP)
        return sys_ram;
    return NULL;
}

size_t retro_get_memory_size(unsigned id)
{
    if (id == RETRO_MEMORY_SAVE_RAM)
        return sizeof(sram);
    if (id == RETRO_MEMORY_SYSTEM_RAM && mode == MEMORY_MAP)
        return sizeof(sys_ram);
    return 0;
}

void retro_cheat_reset(void) { sram[31] = 0; }

void retro_cheat_set(unsigned index, bool enabled, const char *code)
{
    if (index == 3 && strcmp(code, "FIXTURE") == 0)
        sram[31] = enabled ? 0x5a : 0;
}

void retro_reset(void) { frames = 0; }

void retro_unload_game(void)
{
    assert(phase == AV_QUERIED);
    phase = UNLOADED;
}

void retro_deinit(void)
{
    assert(phase == INITIALIZED || phase == UNLOADED);
    phase = CLOSED;
}
