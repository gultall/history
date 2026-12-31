#ifndef GULTALL_DISK_EDITOR_H
#define GULTALL_DISK_EDITOR_H

#include "storage_input.h"

static bool digit(char ch) { return ch >= '0' && ch <= '9'; }

static int64_t size_blocks(const char *size, uint64_t logical_size, uint64_t *blocks,
                           bool *capacity_units) {
    while (*size == ' ') ++size;
    if (!digit(*size)) return -22;
    uint64_t whole = 0;
    while (digit(*size)) {
        unsigned next = *size++ - '0';
        if (whole > (UINT64_MAX - next) / 10) return -75;
        whole = whole * 10 + next;
    }
    const char *fraction = size;
    if (*size == '.') {
        ++size;
        if (!digit(*size)) return -22;
        while (digit(*size)) ++size;
    }
    const char *end_fraction = size;
    while (*size == ' ') ++size;
    const char *unit = size;
    while (*size && *size != ' ') ++size;
    uint64_t letters = size - unit;
    while (*size == ' ') ++size;
    if (*size) return -22;
    if (!letters || (letters == 3 && unit[0] == 'l' && unit[1] == 'b' && unit[2] == 'a')) {
        if (end_fraction != fraction || !whole) return -22;
        *blocks = whole;
        if (capacity_units) *capacity_units = false;
        return 0;
    }
    if (letters != 2 || unit[1] != 'b' || (unit[0] != 'm' && unit[0] != 'g')) return -22;
    uint64_t scale = unit[0] == 'm' ? 1000000 : 1000000000;
    if (whole > UINT64_MAX / scale) return -75;
    uint64_t bytes = whole * scale;
    uint64_t extra = 0;
    bool round_up = false;
    if (end_fraction != fraction) {
        for (++fraction; fraction != end_fraction; ++fraction) {
            scale /= 10;
            extra += (*fraction - '0') * scale;
            if (!scale && *fraction != '0') round_up = true;
        }
    }
    extra += round_up;
    if (extra > UINT64_MAX - bytes) return -75;
    bytes += extra;
    if (!bytes) return -22;
    *blocks = bytes / logical_size + (bytes % logical_size != 0);
    if (capacity_units) *capacity_units = true;
    return 0;
}

typedef struct {
    uint64_t first, last;
    uint32_t slot;
    char state; /* Free, existing, new, deleted, or before/after a change. */
} editor_row;

typedef struct {
    gultall_gpt_entry entries[GULTALL_GPT_ENTRIES];
    bool initialize_empty;
} editor_stage;

typedef struct {
    editor_stage stage;
    gultall_gpt_entry original[GULTALL_GPT_ENTRIES];
    editor_row rows[2 * GULTALL_GPT_ENTRIES + 1];
    gultall_gpt_bounds bounds;
    gultall_disk_info disk;
    user_buffer undo;
    uint64_t count, selected, top, horizontal;
    uint64_t columns, height, visible, painted_rows;
    bool initialize, review;
    const char *status;
} disk_editor;

static bool bytes_equal(const void *left, const void *right, uint64_t length) {
    const uint8_t *a = left, *b = right;
    for (uint64_t i = 0; i < length; ++i)
        if (a[i] != b[i]) return false;
    return true;
}

static bool has_entry(const gultall_gpt_entry *entry) {
    static const uint8_t zero[16];
    return !bytes_equal(entry->type, zero, sizeof zero);
}

static bool stage_changed(const disk_editor *edit) {
    return edit->stage.initialize_empty ||
        !bytes_equal(edit->original, edit->stage.entries, sizeof edit->original);
}

static void push_row(disk_editor *edit, uint64_t first, uint64_t last, uint32_t slot, char state) {
    edit->rows[edit->count++] = (editor_row){first, last, slot, state};
}

static void rebuild(disk_editor *edit, uint64_t target) {
    edit->count = 0;
    if (edit->review) {
        for (uint32_t i = 0; i < GULTALL_GPT_ENTRIES; ++i) {
            const gultall_gpt_entry *old = &edit->original[i], *now = &edit->stage.entries[i];
            bool existed = has_entry(old), occupied = has_entry(now);
            bool changed = !bytes_equal(old, now, sizeof *old);
            if (existed && changed)
                push_row(edit, old->first, old->last, i, occupied ? 'b' : 'd');
            if (occupied)
                push_row(edit, now->first, now->last, i, !existed ? 'n' : changed ? 'a' : 'e');
        }
    } else {
        for (uint32_t i = 0; i < GULTALL_GPT_ENTRIES; ++i) {
            const gultall_gpt_entry *entry = &edit->stage.entries[i];
            if (!has_entry(entry)) continue;
            uint64_t at = edit->count++;
            while (at && edit->rows[at - 1].first > entry->first) {
                edit->rows[at] = edit->rows[at - 1];
                --at;
            }
            char state = !has_entry(&edit->original[i]) ? 'n' :
                bytes_equal(entry, &edit->original[i], sizeof *entry) ? 'e' : 'a';
            edit->rows[at] = (editor_row){entry->first, entry->last, i, state};
        }
        uint64_t first = edit->bounds.first;
        uint64_t gaps = 0;
        for (uint64_t i = 0; i < edit->count; ++i) {
            gaps += first < edit->rows[i].first;
            first = edit->rows[i].last + 1;
        }
        bool tail = first <= edit->bounds.last;
        uint64_t end = edit->count + gaps + tail;
        if (tail) edit->rows[end - 1] = (editor_row){first, edit->bounds.last, 0, 'f'};
        uint64_t at = end - tail;
        while (edit->count) {
            editor_row row = edit->rows[--edit->count];
            first = edit->count ? edit->rows[edit->count - 1].last + 1 : edit->bounds.first;
            edit->rows[--at] = row;
            if (first < row.first)
                edit->rows[--at] = (editor_row){first, row.first - 1, 0, 'f'};
        }
        edit->count = end;
    }
    edit->selected = 0;
    if (!edit->review) {
        while (edit->selected + 1 < edit->count && edit->rows[edit->selected].last < target)
            ++edit->selected;
    }
    if (edit->review) edit->top = 0;
}

static int64_t load_editor(disk_editor *edit, uint64_t handle) {
    int64_t result = storage_call(handle, GULTALL_DISK_GPT_BOUNDS, edit->disk.revision, 0,
                                  &edit->bounds, sizeof edit->bounds);
    if (result != 1) return result < 0 ? result : -5;
    if (edit->bounds.entries != GULTALL_GPT_ENTRIES || !edit->bounds.alignment ||
        edit->bounds.first > edit->bounds.last || edit->bounds.last >= edit->disk.blocks)
        return -5;
    edit->initialize = !(edit->disk.flags & GULTALL_DISK_GPT);
    if (!edit->initialize) {
        result = storage_call(handle, GULTALL_DISK_GPT_TABLE, edit->disk.revision, 0,
                              edit->original, sizeof edit->original);
        if (result != 1) return result < 0 ? result : -5;
        memcpy(edit->stage.entries, edit->original, sizeof edit->original);
    }
    rebuild(edit, 0);
    if (edit->count > 1 && edit->rows[0].state == 'f' &&
        edit->rows[0].last < edit->bounds.alignment)
        edit->selected = 1;
    return 0;
}

typedef struct {
    char bytes[256];
    uint64_t used;
} screen_line;

static void line_byte(screen_line *line, char byte) {
    if (line->used < sizeof line->bytes) line->bytes[line->used++] = byte;
}

static void line_text(screen_line *line, const char *value) {
    while (*value) line_byte(line, *value++);
}

static void line_label(screen_line *line, const uint8_t *bytes, uint64_t len) {
    while (len && (!bytes[len - 1] || bytes[len - 1] == ' ')) --len;
    for (uint64_t i = 0; i < len; ++i)
        line_byte(line, bytes[i] >= 32 && bytes[i] < 127 ? (char)bytes[i] : '?');
}

static uint64_t digits(uint64_t value) {
    uint64_t count = 1;
    while (value >= 10) { value /= 10; ++count; }
    return count;
}

static void line_number(screen_line *line, uint64_t value, uint64_t width) {
    uint64_t count = digits(value);
    while (width > count) { line_byte(line, ' '); --width; }
    char decimal[20];
    for (uint64_t i = count; i; --i) {
        decimal[i - 1] = '0' + value % 10;
        value /= 10;
    }
    for (uint64_t i = 0; i < count; ++i) line_byte(line, decimal[i]);
}

static void line_heading(screen_line *line, const char *value, uint64_t width) {
    uint64_t len = user_strlen(value);
    while (width > len) { line_byte(line, ' '); --width; }
    line_text(line, value);
}

static void line_capacity(screen_line *line, uint64_t blocks, uint64_t logical_size, bool nearest) {
    if (blocks > UINT64_MAX / logical_size) {
        line_number(line, blocks, 0);
        line_text(line, " LBA");
        return;
    }
    uint64_t bytes = blocks * logical_size;
    if (bytes < 1000) {
        line_number(line, bytes, 0);
        line_text(line, " B");
        return;
    }
    bool gigabytes = bytes >= 1000000000;
    uint64_t scale = gigabytes ? 1000000000 : 1000000;
    uint64_t step = scale / 1000;
    uint64_t fraction = (bytes % scale + (nearest ? step / 2 : 0)) / step;
    line_number(line, bytes / scale + fraction / 1000, 0);
    line_byte(line, '.');
    fraction %= 1000;
    if (fraction < 100) line_byte(line, '0');
    if (fraction < 10) line_byte(line, '0');
    line_number(line, fraction, 0);
    line_text(line, gigabytes ? " GB" : " MB");
}

static void position(uint64_t row) {
    text("\x1b[");
    number(row);
    text(";1H");
}

static void paint_line(const disk_editor *edit, uint64_t row, const screen_line *line,
                       bool selected, uint64_t offset) {
    position(row);
    text("\x1b[0m\x1b[2K");
    if (selected) text("\x1b[1;37;44m");
    if (offset < line->used) {
        uint64_t len = line->used - offset;
        if (len >= edit->columns) len = edit->columns - 1;
        put(line->bytes + offset, len);
    }
    if (selected) text("\x1b[0m");
}

static const char linux_guid[] = "0fc63daf-8483-4772-8e79-3d69d8477de4";
static const char esp_guid[] = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
static const char swap_guid[] = "0657fd6d-a4ab-43c4-84e5-0933c84b4f4f";
static const char basic_guid[] = "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7";
static const uint8_t guid_order[16] = {3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15};

static int hex_digit(char ch) {
    if (digit(ch)) return ch - '0';
    if (ch >= 'a' && ch <= 'f') return ch - 'a' + 10;
    return -1;
}

static bool parse_guid(const char *text, uint8_t guid[16]) {
    if (user_strlen(text) != 36) return false;
    unsigned at = 0, nonzero = 0;
    for (unsigned i = 0; i < 16; ++i) {
        if ((i == 4 || i == 6 || i == 8 || i == 10) && text[at++] != '-') return false;
        int hi = hex_digit(text[at++]);
        int lo = hex_digit(text[at++]);
        if (hi < 0 || lo < 0) return false;
        uint8_t byte = (uint8_t)(hi * 16 + lo);
        guid[guid_order[i]] = byte;
        nonzero |= byte;
    }
    return nonzero != 0;
}

static void line_guid(screen_line *line, const uint8_t guid[16]) {
    static const char hex[] = "0123456789abcdef";
    for (unsigned i = 0; i < 16; ++i) {
        if (i == 4 || i == 6 || i == 8 || i == 10) line_byte(line, '-');
        uint8_t byte = guid[guid_order[i]];
        line_byte(line, hex[byte >> 4]);
        line_byte(line, hex[byte & 15]);
    }
}

static const gultall_gpt_entry *row_entry(const disk_editor *edit, editor_row row) {
    return row.state == 'b' || row.state == 'd' ?
        &edit->original[row.slot] : &edit->stage.entries[row.slot];
}

static bool aligned_start(const disk_editor *edit, editor_row row, uint64_t *first) {
    uint64_t alignment = edit->bounds.alignment;
    uint64_t padding = (alignment - row.first % alignment) % alignment;
    if (row.state != 'f' || padding > row.last - row.first) return false;
    *first = row.first + padding;
    return true;
}

static void table_line(const disk_editor *edit, screen_line *line, editor_row row, bool selected) {
    line_text(line, selected ? "> " : "  ");
    if (row.state == 'f') {
        line_text(line, "Free     ");
    } else {
        line_byte(line, 'p');
        line_number(line, row.slot + 1, 0);
        for (uint64_t i = digits(row.slot + 1); i < 4; ++i) line_byte(line, ' ');
        const char *state = row.state == 'n' ? "new " : row.state == 'd' ? "del " :
            row.state == 'b' ? "was " : row.state == 'a' ? "edit" : "    ";
        line_text(line, state);
    }
    uint64_t width = digits(edit->bounds.last);
    if (width < 5) width = 5;
    line_byte(line, ' ');
    line_number(line, row.first, width);
    line_byte(line, ' ');
    line_number(line, row.last, width);
    line_byte(line, ' ');
    line_number(line, row.last - row.first + 1, width);
}

static bool paint_value(const disk_editor *edit, const char *value) {
    screen_line line = {0};
    line_text(&line, "> ");
    line_text(&line, value);
    uint64_t offset = line.used >= edit->columns ? line.used - edit->columns + 1 : 0;
    paint_line(edit, edit->height, &line, false, offset);
    return flush();
}

static bool paint(disk_editor *edit, const char *prompt, const char *value) {
    int64_t columns = gultall_console_control(1), height = gultall_console_control(2);
    if (columns < 32 || height < 9) {
        text("\x1b[2J\x1b[H\x1b[?25h");
        const char *small = prompt ? "Enlarge terminal or Esc to cancel" : "Enlarge terminal or Q to quit";
        if (columns > 1) {
            uint64_t length = (uint64_t)columns - 1;
            uint64_t message = user_strlen(small);
            put(small, length < message ? length : message);
        }
        edit->visible = 0;
        edit->height = 0;
        return flush();
    }
    bool resized = edit->columns != (uint64_t)columns || edit->height != (uint64_t)height;
    edit->columns = columns;
    edit->height = height;
    edit->visible = edit->height - 7;
    uint64_t max_top = edit->count > edit->visible ? edit->count - edit->visible : 0;
    if (edit->top > max_top) edit->top = max_top;
    if (edit->selected < edit->top) edit->top = edit->selected;
    if (edit->selected >= edit->top + edit->visible)
        edit->top = edit->selected - edit->visible + 1;
    if (resized) {
        text("\x1b[2J");
        edit->painted_rows = 0;
    }
    text("\x1b[?25l");

    screen_line line = {0};
    line_text(&line, "/dev/");
    line_label(&line, edit->disk.name, sizeof edit->disk.name);
    line_text(&line, "  ");
    line_capacity(&line, edit->disk.blocks, edit->disk.logical_size, true);
    line_text(&line, "  ");
    line_number(&line, edit->disk.blocks, 0);
    line_text(&line, " x ");
    line_number(&line, edit->disk.logical_size, 0);
    line_text(&line, " B");
    paint_line(edit, 1, &line, false, 0);
    line.used = 0;
    line_label(&line, edit->disk.model, sizeof edit->disk.model);
    if (edit->disk.serial[0]) {
        line_text(&line, " / ");
        line_label(&line, edit->disk.serial, sizeof edit->disk.serial);
    }
    paint_line(edit, 2, &line, false, 0);
    line.used = 0;
    line_text(&line, edit->review ? "Review      " : "Partition   ");
    uint64_t width = digits(edit->bounds.last);
    if (width < 5) width = 5;
    line_heading(&line, "Start", width);
    line_byte(&line, ' ');
    line_heading(&line, "End", width);
    line_byte(&line, ' ');
    line_heading(&line, "Blocks", width);
    paint_line(edit, 3, &line, false, edit->horizontal);
    uint64_t visible_rows = edit->count - edit->top;
    if (visible_rows > edit->visible) visible_rows = edit->visible;
    uint64_t redraw_rows = visible_rows > edit->painted_rows ? visible_rows : edit->painted_rows;
    for (uint64_t i = 0; i < redraw_rows; ++i) {
        line.used = 0;
        uint64_t index = edit->top + i;
        bool selected = index < edit->count && index == edit->selected;
        if (index < edit->count) table_line(edit, &line, edit->rows[index], selected);
        paint_line(edit, 4 + i, &line, selected, edit->horizontal);
    }
    edit->painted_rows = visible_rows;

    line.used = 0;
    if (edit->count) {
        editor_row row = edit->rows[edit->selected];
        if (row.state != 'f') {
            const gultall_gpt_entry *entry = row_entry(edit, row);
            uint64_t blocks = row.last - row.first + 1;
            line_capacity(&line, blocks, edit->disk.logical_size, true);
            line_text(&line, "  Type ");
            line_guid(&line, entry->type);
            line_text(&line, "  Name ");
            for (unsigned i = 0; i < 36 && entry->name[i]; ++i) {
                uint16_t ch = entry->name[i];
                line_byte(&line, ch >= 32 && ch < 127 ? (char)ch : '?');
            }
            line_text(&line, "  PARTUUID ");
            static const uint8_t zero_guid[16];
            if (bytes_equal(entry->id, zero_guid, sizeof zero_guid)) line_text(&line, "(new on write)");
            else line_guid(&line, entry->id);
            if (blocks <= UINT64_MAX / edit->disk.logical_size) {
                line_text(&line, "  ");
                line_number(&line, blocks * edit->disk.logical_size, 0);
                line_text(&line, " bytes");
            }
        } else {
            uint64_t first;
            if (aligned_start(edit, row, &first)) {
                uint64_t blocks = row.last - first + 1;
                line_text(&line, "Max ");
                line_capacity(&line, blocks, edit->disk.logical_size, false);
                line_text(&line, "  Start ");
                line_number(&line, first, 0);
                line_text(&line, "  ");
                line_number(&line, blocks, 0);
                line_text(&line, " LBA max");
            } else {
                line_text(&line, "No aligned start in this gap");
            }
        }
    }
    paint_line(edit, edit->height - 3, &line, false, edit->horizontal);
    line.used = 0;
    if (edit->review) {
        line_text(&line, "Arrows inspect  N/Esc returns to edit");
    } else {
        line_text(&line, edit->rows[edit->selected].state == 'f' ? "N New  F Fill  B Start blank" :
            "D Del  R Resize  T Type  M Name  I ID");
    }
    paint_line(edit, edit->height - 2, &line, false, 0);
    line.used = 0;
    if (prompt) line_text(&line, prompt);
    else if (edit->review) line_text(&line, "Write GPT? [No]  Y writes");
    else if (edit->rows[edit->selected].state == 'f')
        line_text(&line, "Arrows  U Undo  W Review  Q Quit");
    else line_text(&line, "B Blank  U Undo  W Review  Q Quit");
    paint_line(edit, edit->height - 1, &line, false, 0);
    if (prompt) return paint_value(edit, value);
    line.used = 0;
    if (edit->status) line_text(&line, edit->status);
    paint_line(edit, edit->height, &line, false, 0);
    return flush();
}

static int64_t read_field(disk_editor *edit, storage_input *input, const char *prompt,
                          char *line, uint64_t capacity, bool preserve_case) {
    uint64_t length = 0;
    bool overflow = false;
    line[0] = 0;
    if (!paint(edit, prompt, line)) return -5;
    for (;;) {
        int64_t key = storage_key_case(input, !preserve_case);
        if (key < 0) return key;
        if (key == KEY_CANCEL) return 0;
        if (key == '\n' && edit->visible && !overflow) return 1;
        bool was_overflow = overflow;
        if (key == KEY_BACKSPACE && length) {
            line[--length] = 0;
            overflow = false;
        } else if (key >= ' ' && key < 127) {
            if (length + 1 >= capacity) overflow = true;
            else {
                line[length++] = (char)key;
                line[length] = 0;
            }
        }
        int64_t columns = gultall_console_control(1), height = gultall_console_control(2);
        bool same = overflow == was_overflow && edit->visible && columns == (int64_t)edit->columns &&
                    height == (int64_t)edit->height;
        const char *instruction = overflow ? "Input too long. Backspace / Esc" : prompt;
        if (!(same ? paint_value(edit, line) : paint(edit, instruction, line))) return -5;
    }
}

static bool checkpoint_edit(disk_editor *edit) {
    if (user_append(&edit->undo, &edit->stage, sizeof edit->stage)) return true;
    edit->status = "Out of memory; edit was not staged";
    return false;
}

static void undo_edit(disk_editor *edit, uint64_t target) {
    if (!edit->undo.length) return;
    edit->undo.length -= sizeof edit->stage;
    memcpy(&edit->stage, edit->undo.data + edit->undo.length, sizeof edit->stage);
    rebuild(edit, target);
    edit->status = "Last change undone";
}

static int64_t new_partition(disk_editor *edit, storage_input *input, editor_row row, bool fill) {
    uint64_t first;
    if (!aligned_start(edit, row, &first)) {
        edit->status = "Select a free region with an aligned start";
        return 0;
    }
    unsigned slot = 0;
    while (slot < GULTALL_GPT_ENTRIES && has_entry(&edit->stage.entries[slot])) ++slot;
    if (slot == GULTALL_GPT_ENTRIES) {
        edit->status = "GPT entry table is full";
        return 0;
    }
    uint64_t available = row.last - first + 1;
    uint64_t blocks = available;
    bool padded = false;
    if (!fill) {
        char size[64];
        int64_t result = read_field(edit, input, "New size (LBA, MB, GB)  Enter / Esc",
                                    size, sizeof size, false);
        if (result <= 0) return result;
        bool capacity_units;
        result = size_blocks(size, edit->disk.logical_size, &blocks, &capacity_units);
        if (result) {
            edit->status = result == -75 ? "Size overflow" : "Invalid size";
            return 0;
        }
        if (blocks > available) {
            edit->status = "Size exceeds the selected aligned region";
            return 0;
        }
        if (capacity_units) {
            uint64_t alignment = edit->bounds.alignment;
            uint64_t padding = (alignment - blocks % alignment) % alignment;
            if (padding <= available - blocks) {
                blocks += padding;
                padded = padding != 0;
            }
        }
    }
    if (checkpoint_edit(edit)) {
        gultall_gpt_entry *entry = &edit->stage.entries[slot];
        memset(entry, 0, sizeof *entry);
        parse_guid(linux_guid, entry->type);
        entry->first = first;
        entry->last = first + blocks - 1;
        rebuild(edit, first);
        edit->status = padded ? "New partition staged, size aligned" : "New partition staged";
    }
    return 0;
}

static int64_t change_partition(disk_editor *edit, storage_input *input, editor_row row, int64_t key) {
    if (row.state == 'f') {
        edit->status = "Select an existing or staged partition";
        return 0;
    }
    gultall_gpt_entry *entry = &edit->stage.entries[row.slot];
    gultall_gpt_entry next = *entry;
    if (key == 'd') {
        memset(&next, 0, sizeof next);
    } else if (key == 'r') {
        char size[64];
        int64_t result = read_field(edit, input, "Resize delta (+/- LBA, MB, GB)  Enter / Esc",
                                    size, sizeof size, false);
        if (result <= 0) return result;
        char sign = size[0];
        uint64_t blocks;
        result = sign == '+' || sign == '-' ?
            size_blocks(size + 1, edit->disk.logical_size, &blocks, 0) : -22;
        if (result) {
            edit->status = result == -75 ? "Size overflow" : "Enter a signed size, e.g. -1 MB";
            return 0;
        }
        if (sign == '-') {
            if (blocks > row.last - row.first) {
                edit->status = "Shrink must leave at least one logical block";
                return 0;
            }
            next.last -= blocks;
        } else {
            uint64_t limit = edit->bounds.last;
            if (edit->selected + 1 < edit->count &&
                edit->rows[edit->selected + 1].state == 'f')
                limit = edit->rows[edit->selected + 1].last;
            else if (edit->selected + 1 < edit->count)
                limit = row.last;
            if (blocks > limit - row.last) {
                edit->status = "Insufficient adjacent free space";
                return 0;
            }
            next.last += blocks;
        }
    } else {
        char field[37]; /* GPT name and canonical GUID both allow 36 characters. */
        const char *instruction = key == 't' ? "Type: linux / esp / swap / basic / GUID" :
            key == 'i' ? "PARTUUID: new or GUID (may break boot)" : "GPT name (up to 36 ASCII characters)";
        int64_t result = read_field(edit, input, instruction, field, sizeof field, key == 'm');
        if (result <= 0) return result;
        if (key == 'm') {
            uint64_t length = user_strlen(field);
            memset(next.name, 0, sizeof next.name);
            for (uint64_t i = 0; i < length; ++i) next.name[i] = (uint8_t)field[i];
        } else {
            const char *value = field;
            uint8_t *guid = key == 't' ? next.type : next.id;
            if (key == 't') {
                if (user_equal(field, "linux")) value = linux_guid;
                if (user_equal(field, "esp")) value = esp_guid;
                if (user_equal(field, "swap")) value = swap_guid;
                if (user_equal(field, "basic")) value = basic_guid;
            }
            if (key == 'i' && user_equal(field, "new")) memset(guid, 0, 16);
            else if (!parse_guid(value, guid)) { edit->status = "Invalid GUID"; return 0; }
            if (key == 'i' && !user_equal(field, "new")) {
                if (bytes_equal(guid, edit->disk.guid, 16)) {
                    edit->status = "PARTUUID must differ from the disk GUID";
                    return 0;
                }
                for (unsigned i = 0; i < GULTALL_GPT_ENTRIES; ++i) {
                    if (i != row.slot && has_entry(&edit->stage.entries[i]) &&
                        bytes_equal(guid, edit->stage.entries[i].id, 16)) {
                        edit->status = "PARTUUID is already in use";
                        return 0;
                    }
                    const gultall_gpt_entry *old = &edit->original[i];
                    if (has_entry(old) && bytes_equal(guid, old->id, 16) &&
                        (i != row.slot || old->first != entry->first)) {
                        edit->status = "PARTUUID belonged to another original range";
                        return 0;
                    }
                }
            }
        }
    }
    if (!bytes_equal(entry, &next, sizeof next) && checkpoint_edit(edit)) {
        *entry = next;
        rebuild(edit, row.first);
        edit->status = key == 'd' ? "Delete staged; old data may become inaccessible" :
            key == 'r' ? "Resize staged; filesystem bytes are untouched" : "Metadata change staged";
    }
    return 0;
}

static void navigate(disk_editor *edit, int64_t key) {
    uint64_t amount = key == KEY_PAGE_UP || key == KEY_PAGE_DOWN ? edit->visible : 1;
    if ((key == KEY_UP || key == KEY_PAGE_UP) && edit->selected)
        edit->selected -= amount < edit->selected ? amount : edit->selected;
    if ((key == KEY_DOWN || key == KEY_PAGE_DOWN) && edit->selected + 1 < edit->count) {
        uint64_t remaining = edit->count - 1 - edit->selected;
        edit->selected += amount < remaining ? amount : remaining;
    }
    if (key == KEY_LEFT && edit->horizontal)
        edit->horizontal = edit->horizontal > 8 ? edit->horizontal - 8 : 0;
    if (key == KEY_RIGHT && edit->horizontal < 144) edit->horizontal += 8;
}

static void restore_editor(void) {
    static const char reset[] = "\x18\x1b[0m\x1b[?25h\x1b[2J\x1b[H";
    (void)gultall_console_write(PTR(reset), sizeof reset - 1);
}

static int edit(uint64_t handle, const char *path, const gultall_startup *startup) {
    gultall_disk_info disk;
    int64_t result = storage_info(handle, &disk);
    if (result != 1 || disk.index) return error("disk edit", path, result < 0 ? result : -22);
    if (disk.flags & GULTALL_DISK_BUSY) return error("disk edit", "disk has mounted volumes", -16);
    if (disk.flags & GULTALL_DISK_MAP_UNAVAILABLE)
        return error("disk edit", "partition map unavailable, run disk rescan", -5);
    int64_t features = gultall_console_control(3);
    if (features < 0 || !(features & GULTALL_CONSOLE_FEATURE_ANSI))
        return error("disk edit", "an interactive ANSI console is required", -95);
    user_buffer memory = {0};
    if (!user_grow(&memory, sizeof(disk_editor))) return error("disk edit", path, -12);
    disk_editor *edit = (void*)memory.data;
    memset(edit, 0, sizeof *edit);
    edit->disk = disk;
    result = load_editor(edit, handle);
    storage_input input = {0};
    if (result >= 0) result = storage_input_open(&input, startup);
    bool painted = false, committed = false;
    if (edit->initialize) edit->status = "No verified GPT; writing initializes one";
    while (result >= 0) {
        painted = true;
        if (!paint(edit, 0, 0)) { result = -5; break; }
        int64_t key = storage_key(&input);
        if (key < 0) { result = key; break; }
        if (key == 'q' || (key == KEY_CANCEL && !edit->review)) break;
        if (!edit->visible) continue;
        navigate(edit, key);
        if (edit->review) {
            if (key == 'y') {
                if (gultall_console_control(1) != (int64_t)edit->columns ||
                    gultall_console_control(2) != (int64_t)edit->height) {
                    edit->status = "Terminal resized; review again before writing";
                    continue;
                }
                result = storage_call(handle, GULTALL_DISK_GPT_WRITE, disk.revision, edit->initialize,
                                      edit->stage.entries, sizeof edit->stage.entries);
                committed = !result;
                break;
            }
            if (key == KEY_CANCEL || key == 'n' || key == '\n') {
                edit->review = false;
                edit->horizontal = 0;
                rebuild(edit, 0);
                edit->status = "Write declined; edits are still staged";
            }
            continue;
        }
        editor_row row = edit->rows[edit->selected];
        if (key == 'n' || key == 'f') result = new_partition(edit, &input, row, key == 'f');
        if (key == 'd' || key == 'r' || key == 't' || key == 'm' || key == 'i')
            result = change_partition(edit, &input, row, key);
        if (key == 'u') undo_edit(edit, row.first);
        if (key == 'b' && checkpoint_edit(edit)) {
            memset(edit->stage.entries, 0, sizeof edit->stage.entries);
            edit->stage.initialize_empty = edit->initialize;
            rebuild(edit, 0);
            edit->status = "Empty GPT staged; old data may become inaccessible";
        }
        if (key == 'w') {
            if (stage_changed(edit)) {
                edit->review = true;
                edit->horizontal = 0;
                rebuild(edit, 0);
                edit->status = "Deletes and shrinks can make data inaccessible";
            } else {
                edit->status = "No changes to review";
            }
        }
    }
    if (painted) restore_editor();
    storage_input_close(&input);
    user_free(&edit->undo);
    user_free(&memory);
    if (result == -117) text("GPT verified. Partition nodes are unavailable. Run disk rescan.\n");
    if (result == -116) text("The disk layout changed. Rescan and reopen the editor.\n");
    if (result == -16) text("Disk has mounted volumes.\n");
    if (result < 0) return error("disk edit", path, result);
    text(committed ? "GPT written and partition devices refreshed.\n" : "No changes written.\n");
    return finish(0);
}

#endif
