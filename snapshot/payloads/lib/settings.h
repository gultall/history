#ifndef GULTALL_SETTINGS_H
#define GULTALL_SETTINGS_H
#include <stddef.h>
#include <stdint.h>

/* Borrowed policy for one call. HOME is absolute counted bytes. Keys are
 * NUL-terminated UTF-8 strings admitting top-level personal settings. */
typedef struct {
    const unsigned char *home;
    size_t home_bytes;
    const char *const *keys;
    size_t key_count;
} gultall_settings_personal;

/* name is a relative NUL-terminated VFS path including .jsonc. A null policy
 * selects system and machine only. On success, consume is called once with
 * immutable JSON bytes valid through its return, and its result is returned.
 * Missing files are skipped; missing every layer, invalid JSONC, and other
 * VFS or allocation failures return a negative errno without calling consume.
 * All caller-owned inputs must remain readable for the duration. */
int64_t gultall_settings_load(const char *name, const gultall_settings_personal *policy,
    int64_t (*consume)(void *, const unsigned char *, size_t), void *context);

/* Set one admitted key in a personal settings file (a basename), or remove
 * its override by supplying a null value with zero length. Non-null value is
 * one counted JSONC value. Returns zero or a negative errno. Other keys and
 * comments around the edited key are preserved. Settings-library writers
 * retry a conflicting replacement against the latest snapshot and can return
 * EAGAIN. Coordinate direct in-place file writes externally.
 * All caller-owned inputs must remain readable for the duration. */
int64_t gultall_settings_save_override(const char *name, const gultall_settings_personal *policy,
    const char *key, const unsigned char *value, size_t value_bytes);
#endif
