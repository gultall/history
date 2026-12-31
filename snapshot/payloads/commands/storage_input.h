#ifndef GULTALL_STORAGE_INPUT_H
#define GULTALL_STORAGE_INPUT_H

#include "storage_ui.h"
#include "../seat_keyboard.h"

typedef struct {
    uint64_t handle, sequence, time, capacity;
    keyboard_keys keys;
    seat_paste paste;
    user_buffer report;
} storage_input;

static inline void storage_input_close(storage_input *input) {
    user_free(&input->report);
    user_free(&inventory);
    user_free(&suppressed);
}

static inline int64_t storage_input_open(storage_input *input, const gultall_startup *startup) {
    input->handle = gultall_console_input(startup);
    if (!input->handle) return -13;
    gultall_seat_info info = {.size=64, .version=1};
    int64_t result = gultall_seat_get_info(input->handle, &info);
    if (result < 0) return result;
    if (info.flags != 2 || info.record_bytes != sizeof(gultall_input_event) || !info.capacity ||
        info.capacity > UINT64_MAX / sizeof(gultall_input_event)) return -5;
    if (!user_grow(&input->report, info.capacity * sizeof(gultall_input_event))) return -12;
    input->capacity = info.capacity;
    result = gultall_console_isolate_input(input->handle);
    if (result < 0) return result;
    return seat_synchronize(input->handle, &input->keys, &input->sequence, &input->time);
}

enum {
    KEY_CANCEL = 256, KEY_LEFT, KEY_RIGHT, KEY_UP, KEY_DOWN, KEY_BACKSPACE,
    KEY_PAGE_UP, KEY_PAGE_DOWN
};

static inline int64_t storage_key_case(storage_input *input, bool lowercase) {
    for (;;) {
        gultall_input_event *events = (void*)input->report.data;
        uint64_t count = 0;
        for (;;) {
            if (count == input->capacity) return -75;
            int64_t result = io(29, input->handle, &events[count], sizeof *events, 0);
            if (result == -11) continue;
            if (result != sizeof *events) return result < 0 ? result : -5;
            const gultall_input_event *event = &events[count];
            if (event->type == GULTALL_EV_PASTE) {
                if (count || !seat_paste_record(&input->paste, event, &input->sequence, &input->time))
                    return -75;
                continue;
            }
            if (input->paste.active) return -75;
            ++count;
            if (!event->type && !event->code) break;
        }
        if (!valid_report(events, count, &input->keys, input->sequence, input->time)) return -75;
        input->sequence = events[0].sequence;
        input->time = events[0].time_ns;
        unsigned action = 0;
        for (uint64_t index = 0; index + 1 < count; ++index) {
            gultall_input_event *event = &events[index];
            gultall_seat_entry *source = find_source(event->source);
            bool pressed = false;
            if (event->type == 1 && !(source->flags & GULTALL_SEAT_SOURCE_POINTER)) {
                uint64_t slot = (uint64_t)(source - (gultall_seat_entry*)inventory.data);
                unsigned byte = event->code / 8;
                unsigned bit = 1u << (event->code % 8);
                pressed = event->value == 1 && !(source->keys[byte] & bit) &&
                    !(suppressed.data[slot * sizeof *source + byte] & bit);
            }
            unsigned ch = seat_key(&input->keys, event);
            if (!pressed || action) continue;
            if (event->code == 1 || ((event->modifiers & 12) && event->code == 46)) {
                action = KEY_CANCEL;
            } else if (!(event->modifiers & 252)) {
                if (event->code == 105) action = KEY_LEFT;
                else if (event->code == 106) action = KEY_RIGHT;
                else if (event->code == 103) action = KEY_UP;
                else if (event->code == 108) action = KEY_DOWN;
                else if (event->code == 104) action = KEY_PAGE_UP;
                else if (event->code == 109) action = KEY_PAGE_DOWN;
                else if (event->code == 14) action = KEY_BACKSPACE;
                else if (event->code == 28 || event->code == 96) action = '\n';
                else if (lowercase && ch >= 'A' && ch <= 'Z') action = ch + 'a' - 'A';
                else if (ch >= ' ' && ch < 127) action = ch;
            }
        }
        if (action) return action;
    }
}

static inline int64_t storage_key(storage_input *input) {
    return storage_key_case(input, true);
}

static inline int64_t storage_confirm(storage_input *input) {
    bool yes = false;
    text("Proceed? [No]  Yes   (Left/Right, Enter, Y/N, Esc)\n");
    if (!flush()) return -5;
    for (;;) {
        int64_t key = storage_key(input);
        if (key < 0) return key;
        if (key == 'y') return 1;
        if (key == 'n' || key == KEY_CANCEL) return 0;
        if (key == '\n') return yes;
        if (key == KEY_LEFT || key == KEY_RIGHT) {
            yes = key == KEY_RIGHT;
            text(yes ? "No  [Yes]\n" : "[No]  Yes\n");
            if (!flush()) return -5;
        }
    }
}

#endif
