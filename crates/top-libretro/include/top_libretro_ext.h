/* SPDX-License-Identifier: MIT */
/*
 * top_libretro_ext.h: the Tower of Power libretro extension tables.
 *
 * Copyright (c) 2026 the Tower of Power authors
 *
 * Permission is hereby granted, free of charge, to any person obtaining a
 * copy of this software and associated documentation files (the
 * "Software"), to deal in the Software without restriction, including
 * without limitation the rights to use, copy, modify, merge, publish,
 * distribute, sublicense, and/or sell copies of the Software, and to permit
 * persons to whom the Software is furnished to do so, subject to the
 * following conditions:
 *
 * The above copyright notice and this permission notice shall be included
 * in all copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
 * OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
 * MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
 * NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
 * DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
 * OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
 * USE OR OTHER DEALINGS IN THE SOFTWARE.
 */

/*
 * This header alone is MIT-licensed, as libretro.h is, so that any frontend
 * can adopt it (ADR-0006 Q17). The core that implements it is MPL-2.0.
 *
 * Discovery (ADR-0006 §1.4). The core registers a
 * retro_get_proc_address_interface through
 * RETRO_ENVIRONMENT_SET_PROC_ADDRESS_CALLBACK from retro_set_environment.
 * The host resolves the one symbol "top_ext_query" through it and casts the
 * result to top_ext_query_t. No other symbol is exported and no environment
 * id is added. A host that does not know the symbol never asks for it, and
 * a core whose registration is refused runs the same.
 *
 * Versioning. top_ext_query returns NULL for an unknown table name and for a
 * major the core does not implement. Within one major a table only grows:
 * minor counts additions and size bounds what may be read. Check major and
 * size before reading a member.
 *
 * Lifetime. Tables are static data in the library image. A table pointer
 * and every function pointer in it are valid from the registration until
 * the library is unloaded. A query may arrive at any time, even during the
 * registration, and touches no session state.
 *
 * Calls. Table functions are called on the thread that calls retro_run,
 * between retro_run calls. Each returns TOP_EXT_OK or an error below, and
 * writes its outputs only on TOP_EXT_OK. With no loaded content they return
 * TOP_EXT_ERR_NO_SESSION; called from inside another libretro entry point
 * they return TOP_EXT_ERR_BUSY.
 *
 * Text. A function that returns text lends a NUL-terminated UTF-8 buffer
 * and its length without the NUL. The buffer stays valid until the next
 * call into the same table or until retro_unload_game, whichever comes
 * first. The host copies what it keeps. Text is lines ending in "\n", with
 * fields separated by "\t".
 *
 * Authority. Every function in major 1 reads; none of them mutates. A
 * mutating function, when one is added, is checked against the integrity
 * gate at the time of the call: holding a table grants nothing.
 */
#ifndef TOP_LIBRETRO_EXT_H__
#define TOP_LIBRETRO_EXT_H__

#include <stddef.h>
#include <stdint.h>

/* libretro.h's definition, so that either header may be included first. */
#ifndef RETRO_CALLCONV
#  if defined(__GNUC__) && defined(__i386__) && !defined(__x86_64__)
#    define RETRO_CALLCONV __attribute__((cdecl))
#  elif defined(_MSC_VER) && defined(_M_X86) && !defined(_M_X64)
#    define RETRO_CALLCONV __cdecl
#  else
#    define RETRO_CALLCONV /* all other platforms only have one calling convention each */
#  endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

#define TOP_EXT_ABI_MAJOR 1

#define TOP_EXT_OK 0
#define TOP_EXT_ERR_NO_SESSION 1
#define TOP_EXT_ERR_BUSY 2
#define TOP_EXT_ERR_ARGUMENT 3

/* The first member of every table. */
struct top_ext_header
{
   uint32_t size;  /* bytes of the table the core provides */
   uint16_t major;
   uint16_t minor;
};

typedef const struct top_ext_header *(RETRO_CALLCONV *top_ext_query_t)(
      const char *table, uint32_t major);

/* Lends text; see "Text" above. Both pointers must be non-NULL. */
typedef int32_t (RETRO_CALLCONV *top_ext_text_t)(const char **text, size_t *length);
/* Writes one count. The pointer must be non-NULL. */
typedef int32_t (RETRO_CALLCONV *top_ext_count_t)(uint64_t *value);

/* "top_integrity", major 1, minor 1. */
struct top_integrity_v1
{
   struct top_ext_header header;
   /* 1 while integrity mode is on, else 0. Major 1 has no setter: a host
    * declaration of policy is a later minor, and it is an input to the
    * core's gate, never a bypass of it. */
   top_ext_count_t mode;
   /* The integrity report of the loaded content: one line per setting,
    * "option\t<key>\t<value>", in schema order, then one line per enabled
    * hack, "hack\t<id>". Minor 1 appends a line for each active
    * enhancement class, e.g. "enhancement\tInformedPresentation". */
   top_ext_text_t report;
   /* Audio frames the host's batch callback did not take, since load. */
   top_ext_count_t audio_dropped;
   /* Pages a host wrote through a memory pointer that changed the machine,
    * and save-RAM replacements after the first run, since load. */
   top_ext_count_t outside_writes;
};

/* "top_hacks", major 1, minor 0. */
struct top_hacks_v1
{
   struct top_ext_header header;
   /* Every registered hack, enabled or not, one line each:
    * "<id>\t<on|off>\t<label>". On means the loaded content runs with it. */
   top_ext_text_t list;
};

/* "top_save_profile", major 1, minor 0. */
struct top_save_profile_v1
{
   struct top_ext_header header;
   /* Profile save basename, including extension. Empty for other content. */
   top_ext_text_t filename;
};

#ifdef __cplusplus
}
#endif

#endif
