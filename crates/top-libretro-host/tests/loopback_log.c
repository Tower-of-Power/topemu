/* SPDX-License-Identifier: MPL-2.0 */
/* A C variadic log callback for the headless loop-back. */
#include <limits.h>
#include <stdarg.h>
#include <stdio.h>
#include <stddef.h>

enum retro_log_level {
    RETRO_LOG_DEBUG = 0,
    RETRO_LOG_INFO,
    RETRO_LOG_WARN,
    RETRO_LOG_ERROR,
    RETRO_LOG_DUMMY = INT_MAX
};

static size_t messages;
static char last[256];

void loopback_log(enum retro_log_level level, const char *format, ...)
{
    if (level != RETRO_LOG_WARN)
        return;
    va_list args;
    va_start(args, format);
    vsnprintf(last, sizeof(last), format, args);
    va_end(args);
    ++messages;
}

size_t loopback_log_count(void)
{
    return messages;
}

const char *loopback_log_last(void)
{
    return last;
}
