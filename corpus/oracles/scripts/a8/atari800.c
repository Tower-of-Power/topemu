/* Headless capture frontend for the pinned Atari800 library. */
#include "config.h"
#include "atari.h"
#include "antic.h"
#include "cpu.h"
#undef ULONG
#include "libatari800/libatari800.h"
#include "monitor.h"
#include "screen.h"
#include "sysrom.h"

#include <stdio.h>
#include <stdlib.h>

static FILE *sio;
static unsigned frame;

void __real_SIO_SwitchCommandFrame(int asserted);
void __real_SIO_PutByte(int byte);
int __real_SIO_GetByte(void);

static void sio_event(const char *event, int value)
{
    fprintf(sio, "%u,%d,%d,%04x,%s,%02x\n", frame, ANTIC_ypos, ANTIC_XPOS,
            (unsigned)CPU_regPC, event, (unsigned)value);
}

void __wrap_SIO_SwitchCommandFrame(int asserted)
{
    sio_event("command", asserted);
    __real_SIO_SwitchCommandFrame(asserted);
}

void __wrap_SIO_PutByte(int byte)
{
    sio_event("host", byte);
    __real_SIO_PutByte(byte);
}

int __wrap_SIO_GetByte(void)
{
    int byte = __real_SIO_GetByte();
    sio_event("drive", byte);
    return byte;
}

static FILE *output(const char *name)
{
    FILE *file = fopen(name, "wb");
    if (!file) {
        perror(name);
        exit(EXIT_FAILURE);
    }
    return file;
}

static void write_bytes(FILE *file, const void *data, size_t count)
{
    if (fwrite(data, 1, count, file) != count) {
        perror("capture write");
        exit(EXIT_FAILURE);
    }
}

static void finish(FILE *file)
{
    if (fclose(file) != 0) {
        perror("capture close");
        exit(EXIT_FAILURE);
    }
}

int main(int argc, char **argv)
{
    input_template_t input;
    libatari800_clear_input_array(&input);
    sio = output("sio.csv");
    fputs("completed_frames,ypos,antic_cycles,pc,event,value\n", sio);
    if (!libatari800_init(argc - 1, argv + 1) || libatari800_get_sio_patch_enabled()) {
        fputs("Could not initialize Atari800 with SIO patch disabled\n", stderr);
        return EXIT_FAILURE;
    }
    if ((Atari800_tv_mode == Atari800_TV_NTSC && Atari800_os_version != SYSROM_BB01R2)
        || (Atari800_tv_mode == Atari800_TV_PAL && Atari800_os_version != SYSROM_A_PAL)) {
        fputs("Unexpected Atari800 firmware selection\n", stderr);
        return EXIT_FAILURE;
    }
    if (libatari800_get_sound_frequency() != 48000
        || libatari800_get_sound_sample_size() != 2
        || libatari800_get_num_sound_channels() != 1) {
        fputs("Expected 48 kHz mono 16-bit PCM\n", stderr);
        return EXIT_FAILURE;
    }

    FILE *beam = output("beam.csv");
    FILE *audio = output("audio-1ch.s16le");
    FILE *boot = output("boot.trace");
    const unsigned char *ram = libatari800_get_main_memory_ptr();
    fputs("frame,ypos,antic_cycles,pc,dstats,sector_first,sector_last,ready\n", beam);

    MONITOR_trace_file = boot;
    for (frame = 0; frame < 150; ++frame) {
        /* The firmware leaves the display list unset early in cold boot. */
        if (!libatari800_next_frame(&input) && libatari800_error_code != LIBATARI800_DLIST_ERROR) {
            fprintf(stderr, "Atari800 frame %u failed\n", frame + 1);
            return EXIT_FAILURE;
        }
        MONITOR_trace_file = NULL;
        fprintf(beam, "%u,%d,%d,%04x,%02x,%02x,%02x,%02x\n", frame + 1,
                ANTIC_ypos, ANTIC_XPOS, (unsigned)CPU_regPC,
                ram[0x680], ram[0x681], ram[0x682], ram[0x683]);

        /* libatari800's 16-bit output is native endian. Serialize explicitly. */
        const unsigned short *samples = (const void *)libatari800_get_sound_buffer();
        int bytes = libatari800_get_sound_buffer_len();
        for (int offset = 0; offset < bytes / 2; ++offset) {
            unsigned sample = samples[offset];
            unsigned char pcm[] = {sample & 0xff, sample >> 8};
            write_bytes(audio, pcm, sizeof pcm);
        }
    }

    if (ram[0x680] != 1 || ram[0x681] != 0x1b || ram[0x682] != 0x8e || ram[0x683] != 0x5a) {
        fprintf(stderr, "Disk probe did not complete successfully (%02x,%02x,%02x,%02x)\n",
                ram[0x680], ram[0x681], ram[0x682], ram[0x683]);
        return EXIT_FAILURE;
    }
    for (unsigned index = 0; index < 128; ++index) {
        if (ram[0x1000 + index] != ((0x1b + index * 13) & 0xff)) {
            fputs("Incorrect sector 2 payload\n", stderr);
            return EXIT_FAILURE;
        }
    }

    FILE *pixels = output("frame.u8");
    const unsigned char *screen = libatari800_get_screen_ptr();
    for (int y = 0; y < Screen_HEIGHT; ++y)
        write_bytes(pixels, screen + y * Screen_WIDTH + 24, 336);

    finish(pixels);
    finish(boot);
    finish(audio);
    finish(beam);
    finish(sio);
    libatari800_exit();
    return EXIT_SUCCESS;
}
