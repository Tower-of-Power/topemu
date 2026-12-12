/* SPDX-License-Identifier: MPL-2.0 */
/* Synthetic moving checkerboard and stereo tone. No external content. */
#include <assert.h>
#include <string.h>
#include "libretro.h"

enum lifecycle {
    CLOSED, ENV, VIDEO, SAMPLE, BATCH, POLL, INPUT, INIT, CONTENT, AV, PORT0, RUN, UNLOADED
};

static enum lifecycle stage;
static retro_environment_t env;
static retro_video_refresh_t video;
static retro_audio_sample_t sample;
static retro_audio_sample_batch_t batch;
static retro_input_poll_t poll;
static retro_input_state_t input;
static bool can_dupe, no_game, bitmasks;
static bool narrow, sample_only, change_rate;
static enum retro_pixel_format format;
static uint64_t field;
static enum retro_savestate_context last_load;

unsigned retro_api_version(void) { return RETRO_API_VERSION; }

void retro_get_system_info(struct retro_system_info *info)
{
    *info = (struct retro_system_info) {
        .library_name = "F5 test pattern",
        .library_version = "1",
        .valid_extensions = "pattern",
    };
}

void retro_set_environment(retro_environment_t cb)
{
    assert(stage == CLOSED && cb);
    stage = ENV;
    env = cb;
    bool yes = true;
    no_game = env(RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME, &yes);
    can_dupe = false;
    env(RETRO_ENVIRONMENT_GET_CAN_DUPE, &can_dupe);
    bitmasks = env(RETRO_ENVIRONMENT_GET_INPUT_BITMASKS, NULL);
    assert(!env(RETRO_ENVIRONMENT_SET_GEOMETRY, NULL));
}

void retro_set_video_refresh(retro_video_refresh_t cb)
{
    assert(stage == ENV && cb);
    stage = VIDEO;
    video = cb;
}

void retro_set_audio_sample(retro_audio_sample_t cb)
{
    assert(stage == VIDEO);
    stage = SAMPLE;
    sample = cb;
}

void retro_set_audio_sample_batch(retro_audio_sample_batch_t cb)
{
    assert(stage == SAMPLE && (cb || sample));
    stage = BATCH;
    batch = cb;
}

void retro_set_input_poll(retro_input_poll_t cb)
{
    assert(stage == BATCH && cb);
    stage = POLL;
    poll = cb;
}

void retro_set_input_state(retro_input_state_t cb)
{
    assert(stage == POLL && cb);
    stage = INPUT;
    input = cb;
}

void retro_init(void)
{
    assert(stage == INPUT);
    stage = INIT;
    field = 0;
    narrow = false;
    last_load = RETRO_SAVESTATE_CONTEXT_NORMAL;
}

bool retro_load_game(const struct retro_game_info *game)
{
    assert(stage == INIT);
    sample_only = false;
    change_rate = false;
    if (game) {
        assert(game->size == 1 && game->data);
        const uint8_t mode = *(const uint8_t *)game->data;
        if (mode < 1 || mode > 3)
            return false;
        change_rate = mode == 3;
        sample_only = mode == 2 || change_rate;
        assert(!sample_only || sample);
    } else {
        assert(no_game);
    }
    stage = CONTENT;
    format = RETRO_PIXEL_FORMAT_XRGB8888;
    if (!env(RETRO_ENVIRONMENT_SET_PIXEL_FORMAT, &format))
        format = RETRO_PIXEL_FORMAT_0RGB1555;
    return true;
}

void retro_get_system_av_info(struct retro_system_av_info *info)
{
    assert(stage == CONTENT);
    stage = AV;
    *info = (struct retro_system_av_info) {
        .geometry = {16, 8, 16, 8, 0.0f},
        .timing = {60.0, change_rate ? 48000.5 : 48000.0},
    };
}

void retro_set_controller_port_device(unsigned port, unsigned device)
{
    assert(port < 2);
    assert(device == RETRO_DEVICE_JOYPAD || device == RETRO_DEVICE_NONE);
    if (stage == AV && port == 0)
        stage = PORT0;
    else if (stage == PORT0 && port == 1)
        stage = RUN;
    else
        assert(stage == RUN);
}

static uint16_t rgb1555(uint32_t rgb)
{
    return (uint16_t)(((rgb >> 9) & 0x7c00) | ((rgb >> 6) & 0x03e0) | ((rgb >> 3) & 0x1f));
}

static void picture(bool pressed)
{
    if (field == 1 && can_dupe) {
        video(NULL, 16, 8, 0);
        return;
    }
    const unsigned width = narrow ? 12 : 16;
    const unsigned height = narrow ? 6 : 8;
    const size_t bpp = format == RETRO_PIXEL_FORMAT_XRGB8888 ? 4 : 2;
    const size_t pitch = width * bpp + 8;
    uint8_t pixels[8 * (16 * 4 + 8)];
    memset(pixels, 0x5a, sizeof(pixels));
    for (unsigned y = 0; y < height; y++) {
        for (unsigned x = 0; x < width; x++) {
            uint32_t color = ((x + field % 16 + pressed) / 8 + y / 4) % 2
                ? 0x0028476e : 0x00e2a44b;
            uint8_t *pixel = pixels + y * pitch + x * bpp;
            if (bpp == 4) {
                memcpy(pixel, &color, bpp);
            } else {
                uint16_t packed = rgb1555(color);
                memcpy(pixel, &packed, bpp);
            }
        }
    }
    video(pixels, width, height, pitch);
    memset(pixels, 0xff, sizeof(pixels));
}

static void sound(bool pressed)
{
    int16_t pcm[800 * 2];
    for (unsigned i = 0; i < 800; i++) {
        const int16_t level = ((field % 3) * 800 + i) % 120 < 60 ? 4096 : -4096;
        pcm[i * 2] = level;
        pcm[i * 2 + 1] = pressed ? -level : level;
    }
    if (!batch || sample_only) {
        for (unsigned i = 0; i < 800; i++) {
            if (change_rate && field == 0 && i == 400) {
                struct retro_system_av_info info = {
                    .geometry = {16, 8, 16, 8, 0.0f},
                    .timing = {60.0, 48000.25},
                };
                assert(env(RETRO_ENVIRONMENT_SET_SYSTEM_AV_INFO, &info));
            }
            sample(pcm[i * 2], pcm[i * 2 + 1]);
        }
    } else {
        size_t sent = 0;
        for (unsigned attempt = 0; attempt < 8 && sent < 800; attempt++) {
            size_t accepted = batch(pcm + 2 * sent, 800 - sent);
            assert(accepted <= 800 - sent);
            if (!accepted)
                break;
            sent += accepted;
        }
    }
}

void retro_run(void)
{
    assert(stage == RUN);
    poll();
    const int16_t button = input(0, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_A);
    poll();
    assert(button == input(0, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_A));
    if (bitmasks) {
        uint16_t mask = (uint16_t)input(0, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_MASK);
        assert(button == ((mask >> RETRO_DEVICE_ID_JOYPAD_A) & 1));
    }

    if (field == 2) {
        struct retro_game_geometry geometry = {12, 6, 0, 0, 2.5f};
        narrow = env(RETRO_ENVIRONMENT_SET_GEOMETRY, &geometry);
    }
    int flags = RETRO_AV_ENABLE_VIDEO | RETRO_AV_ENABLE_AUDIO;
    env(RETRO_ENVIRONMENT_GET_AUDIO_VIDEO_ENABLE, &flags);
    if (flags & RETRO_AV_ENABLE_VIDEO)
        picture(button != 0);
    if (flags & RETRO_AV_ENABLE_AUDIO)
        sound(button != 0);
    field++;
}

size_t retro_serialize_size(void)
{
    assert(stage == RUN);
    return 32;
}

static enum retro_savestate_context context(void)
{
    enum retro_savestate_context state = RETRO_SAVESTATE_CONTEXT_NORMAL;
    env(RETRO_ENVIRONMENT_GET_SAVESTATE_CONTEXT, &state);
    int flags = 0;
    if (env(RETRO_ENVIRONMENT_GET_AUDIO_VIDEO_ENABLE, &flags))
        assert(!!(flags & RETRO_AV_ENABLE_FAST_SAVESTATES) == (state != RETRO_SAVESTATE_CONTEXT_NORMAL));
    return state;
}

bool retro_serialize(void *data, size_t size)
{
    assert(stage == RUN);
    if (size < retro_serialize_size())
        return false;
    /* Only the used prefix is written, so a host that scrubs or shortens
     * the caller's buffer is visible in the bytes after it. */
    uint8_t *bytes = data;
    for (unsigned i = 0; i < 8; i++)
        bytes[7 - i] = (uint8_t)(field >> (8 * i));
    bytes[8] = (uint8_t)context();
    bytes[9] = (uint8_t)last_load;
    bytes[10] = bitmasks;
    bytes[11] = (uint8_t)size;
    return true;
}

bool retro_unserialize(const void *data, size_t size)
{
    assert(stage == RUN);
    if (size < retro_serialize_size())
        return false;
    const uint8_t *bytes = data;
    uint64_t next = 0;
    for (unsigned i = 0; i < 8; i++)
        next = (next << 8) | bytes[i];
    field = next;
    /* A corrupt saved context is checked after the field has been loaded. */
    if (bytes[8] > RETRO_SAVESTATE_CONTEXT_ROLLBACK_NETPLAY)
        return false;
    last_load = context();
    return true;
}

void retro_reset(void)
{
    assert(stage == RUN);
    field = 0;
}

void retro_unload_game(void)
{
    assert(stage == RUN || stage == CONTENT || stage == AV);
    stage = UNLOADED;
}

void retro_deinit(void)
{
    assert(stage == UNLOADED || stage == INIT);
    stage = CLOSED;
}

/* Keep teardown observable even if the host omits a teardown call. */
__attribute__((destructor)) static void check_teardown(void)
{
    assert(stage == CLOSED);
}

void retro_cheat_reset(void) {}
void retro_cheat_set(unsigned index, bool enabled, const char *code)
{
    (void)index; (void)enabled; (void)code;
}
bool retro_load_game_special(unsigned type, const struct retro_game_info *info, size_t size)
{
    (void)type; (void)info; (void)size;
    return false;
}
unsigned retro_get_region(void) { return RETRO_REGION_NTSC; }
void *retro_get_memory_data(unsigned id) { (void)id; return NULL; }
size_t retro_get_memory_size(unsigned id) { (void)id; return 0; }
