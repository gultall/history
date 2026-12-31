#include "common.h"
#include "civil.h"
#include "../lib/timezone.h"
#include "../lib/environment.h"
#include "../lib/jsonc.h"

static const char *const MONTH_NAMES[12] = {
    "January", "February", "March", "April", "May", "June",
    "July", "August", "September", "October", "November", "December"
};

static const char *const MONTH_ABBR[12] = {
    "Jan", "Feb", "Mar", "Apr", "May", "Jun",
    "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"
};

static const char SYSTEM_EVENTS_PATH[] = "/usr/share/cal/events.jsonc";
static const char MACHINE_EVENTS_PATH[] = "/data/etc/cal-events.jsonc";
static const uint64_t MAX_EVENTS_FILE_BYTES = 2 * 1024 * 1024;

typedef struct {
    unsigned year;
    unsigned month;
    unsigned day;
    bool valid;
} today_date;

typedef struct {
    unsigned month;
    unsigned day;
    unsigned year; /* 0 means undated / recurring */
    uint64_t text_offset;
    uint64_t text_len;
} cal_event;

typedef struct {
    user_buffer items; /* array of cal_event */
    user_buffer text_pool;
} event_list;

typedef enum {
    FILTER_DAY,   /* match (month, day) */
    FILTER_MONTH, /* match (month) */
    FILTER_YEAR   /* match (year) */
} event_filter_mode;

typedef struct {
    event_filter_mode mode;
    unsigned year;
    unsigned month;
    unsigned day;
} event_filter;

/* Gregorian weekday: 0 = Sunday .. 6 = Saturday, valid for years 1..9999. */
static unsigned weekday_sun0(unsigned y, unsigned m, unsigned d) {
    static const unsigned t[12] = {0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4};
    if (m < 3) y -= 1;
    return (y + y / 4 - y / 100 + y / 400 + t[m - 1] + d) % 7;
}

static unsigned first_col(unsigned y, unsigned m, bool monday) {
    unsigned wd = weekday_sun0(y, m, 1);
    return monday ? (wd + 6) % 7 : wd;
}

static unsigned char ascii_lower(unsigned char c) {
    return (c >= 'A' && c <= 'Z') ? (unsigned char)(c + ('a' - 'A')) : c;
}

static bool equal_ci(const char *a, const char *b) {
    while (*a && *b) {
        if (ascii_lower((unsigned char)*a) != ascii_lower((unsigned char)*b)) return false;
        ++a;
        ++b;
    }
    return *a == 0 && *b == 0;
}

static bool parse_month(const char *s, unsigned *out) {
    uint64_t v = 0;
    if (decimal(s, &v)) {
        if (v >= 1 && v <= 12) {
            *out = (unsigned)v;
            return true;
        }
        return false;
    }
    for (unsigned i = 0; i < 12; ++i) {
        if (equal_ci(s, MONTH_NAMES[i]) || equal_ci(s, MONTH_ABBR[i])) {
            *out = i + 1;
            return true;
        }
    }
    return false;
}

static bool parse_year(const char *s, unsigned *out) {
    uint64_t v = 0;
    if (!decimal(s, &v) || v < 1 || v > 9999) return false;
    *out = (unsigned)v;
    return true;
}

static bool put_spaces(unsigned count) {
    static const char spaces[] = "                                ";
    while (count > 0) {
        unsigned n = count > (unsigned)(sizeof spaces - 1) ? (unsigned)(sizeof spaces - 1) : count;
        if (!put(spaces, n)) return false;
        count -= n;
    }
    return true;
}

static unsigned format_uint(char *buf, unsigned v) {
    char tmp[16];
    unsigned n = 0;
    do {
        tmp[n++] = (char)('0' + (v % 10));
        v /= 10;
    } while (v);
    for (unsigned i = 0; i < n; ++i) buf[i] = tmp[n - 1 - i];
    return n;
}

static void put_centered(const char *s, uint64_t len, unsigned width, bool pad_right) {
    unsigned left = len < width ? (unsigned)((width - len) / 2) : 0;
    unsigned right = (len + left < width) ? (unsigned)(width - len - left) : 0;
    put_spaces(left);
    put(s, len);
    if (pad_right) put_spaces(right);
}

static void print_day_cell(unsigned day, bool highlight) {
    char cell[2];
    cell[0] = day >= 10 ? (char)('0' + day / 10) : ' ';
    cell[1] = (char)('0' + day % 10);
    if (highlight) text("\x1b[7m");
    put(cell, 2);
    if (highlight) text("\x1b[0m");
}

static void print_month_row(unsigned y, unsigned m, unsigned row, bool monday,
                            today_date today, bool ansi, bool pad_to_width) {
    unsigned start = first_col(y, m, monday);
    unsigned ndays = civil_days(y, m);
    unsigned last_printed_col = 0;
    bool any = false;

    for (unsigned col = 0; col < 7; ++col) {
        unsigned idx = row * 7 + col;
        if (idx >= start && idx < start + ndays) {
            unsigned d = idx - start + 1;
            if (!any) {
                put_spaces(col * 3);
                any = true;
            } else {
                text(" ");
            }
            bool is_today = ansi && today.valid &&
                today.year == y && today.month == m && today.day == d;
            print_day_cell(d, is_today);
            last_printed_col = col;
        }
    }

    if (pad_to_width) {
        unsigned used = any ? (last_printed_col * 3 + 2) : 0;
        if (used < 20) put_spaces(20 - used);
    }
}

static void print_month(unsigned y, unsigned m, bool monday, today_date today, bool ansi) {
    char header[32];
    const char *mname = MONTH_NAMES[m - 1];
    uint64_t mlen = user_strlen(mname);
    memcpy(header, mname, mlen);
    header[mlen] = ' ';
    unsigned ylen = format_uint(header + mlen + 1, y);
    uint64_t hlen = mlen + 1 + ylen;

    put_centered(header, hlen, 20, false);
    text("\n");
    text(monday ? "Mo Tu We Th Fr Sa Su\n" : "Su Mo Tu We Th Fr Sa\n");

    unsigned start = first_col(y, m, monday);
    unsigned ndays = civil_days(y, m);
    unsigned rows = (start + ndays + 6) / 7;
    for (unsigned row = 0; row < rows; ++row) {
        print_month_row(y, m, row, monday, today, ansi, false);
        text("\n");
    }
}

static void print_year(unsigned y, bool monday, today_date today, bool ansi) {
    char ybuf[16];
    unsigned ylen = format_uint(ybuf, y);
    put_centered(ybuf, ylen, 64, false);
    text("\n\n");

    const char *wd_hdr = monday ? "Mo Tu We Th Fr Sa Su" : "Su Mo Tu We Th Fr Sa";
    for (unsigned q = 0; q < 4; ++q) {
        unsigned m0 = q * 3 + 1;
        for (unsigned i = 0; i < 3; ++i) {
            const char *mname = MONTH_NAMES[m0 + i - 1];
            put_centered(mname, user_strlen(mname), 20, i < 2);
            if (i < 2) text("  ");
        }
        text("\n");

        for (unsigned i = 0; i < 3; ++i) {
            text(wd_hdr);
            if (i < 2) text("  ");
        }
        text("\n");

        for (unsigned row = 0; row < 6; ++row) {
            for (unsigned i = 0; i < 3; ++i) {
                print_month_row(y, m0 + i, row, monday, today, ansi, i < 2);
                if (i < 2) text("  ");
            }
            text("\n");
        }
        if (q < 3) text("\n");
    }
}

static bool event_matches(const event_filter *f, unsigned month, unsigned day, unsigned year) {
    if (f->mode == FILTER_DAY) return month == f->month && day == f->day;
    if (f->mode == FILTER_MONTH) return month == f->month;
    return year != 0 && year == f->year;
}

static bool event_before(const cal_event *a, const cal_event *b) {
    if (a->month != b->month) return a->month < b->month;
    if (a->day != b->day) return a->day < b->day;
    /* Dated events precede undated events (year == 0). */
    if ((a->year == 0) != (b->year == 0)) return a->year != 0;
    return a->year < b->year;
}

static int64_t read_entire_file(const char *path, uint64_t path_len, user_buffer *out) {
    int64_t h = open_counted_path(path, path_len, 0, GULTALL_FS_READ | GULTALL_FS_METADATA);
    if (h < 0) return h;
    gultall_fs_metadata info;
    int64_t result = metadata((uint64_t)h, &info);
    if (result >= 0 && info.kind != GULTALL_FS_FILE_KIND) result = -22;
    if (result >= 0 && info.bytes > MAX_EVENTS_FILE_BYTES) result = -27;
    while (result == 0) {
        static unsigned char chunk[4096];
        int64_t n = io(29, (uint64_t)h, chunk, sizeof chunk, out->length);
        if (n < 0) {
            result = n;
            break;
        }
        if (n == 0) break;
        if (out->length + (uint64_t)n > MAX_EVENTS_FILE_BYTES) {
            result = -27;
            break;
        }
        if (!user_append(out, chunk, (uint64_t)n)) {
            result = -12;
            break;
        }
    }
    gultall_handle_close((uint64_t)h);
    return result;
}

static bool parse_event_object(json_parser *p, const event_filter *filter, event_list *list) {
    if (!json_take(p, '{')) return false;
    bool has_month = false, has_day = false, has_text = false;
    unsigned month = 0, day = 0, year = 0;
    const char *desc = NULL;

    while (p->token != '}') {
        if (p->token != J_STRING) return false;
        char *key = p->text;
        json_next(p);
        if (!json_take(p, ':')) return false;

        if (user_equal(key, "month")) {
            if (p->token != J_NUMBER || p->number < 1 || p->number > 12) return false;
            month = (unsigned)p->number;
            has_month = true;
            json_next(p);
        } else if (user_equal(key, "day")) {
            if (p->token != J_NUMBER || p->number < 1 || p->number > 31) return false;
            day = (unsigned)p->number;
            has_day = true;
            json_next(p);
        } else if (user_equal(key, "year")) {
            if (p->token != J_NUMBER || p->number > 9999) return false;
            year = (unsigned)p->number;
            json_next(p);
        } else if (user_equal(key, "text")) {
            if (p->token != J_STRING) return false;
            desc = p->text;
            has_text = true;
            json_next(p);
        } else {
            return false;
        }
        if (!json_separator(p, '}')) return false;
    }
    if (!json_take(p, '}')) return false;
    if (!has_month || !has_day || !has_text || !desc || !desc[0]) return false;
    if (day > civil_days(year ? year : 2000, month)) return false;

    if (event_matches(filter, month, day, year)) {
        uint64_t off = list->text_pool.length;
        uint64_t len = user_strlen(desc);
        if (!user_append(&list->text_pool, desc, len)) return false;
        cal_event ev = {month, day, year, off, len};
        if (!user_append(&list->items, &ev, sizeof ev)) return false;
    }
    return true;
}

static int64_t load_events_file(const char *path, uint64_t path_len,
                                const event_filter *filter, event_list *list) {
    user_buffer src = {0};
    int64_t result = read_entire_file(path, path_len, &src);
    if (result < 0) {
        user_free(&src);
        return result;
    }

    uint64_t saved_items = list->items.length;
    uint64_t saved_pool = list->text_pool.length;
    json_parser p = {src.data, src.data + src.length, 0, NULL, 0};
    json_next(&p);

    bool ok = false;
    bool has_version = false;
    bool has_events = false;

    if (json_take(&p, '{')) {
        ok = true;
        while (ok && p.token != '}') {
            if (p.token != J_STRING) { ok = false; break; }
            char *key = p.text;
            json_next(&p);
            if (!json_take(&p, ':')) { ok = false; break; }

            if (user_equal(key, "version")) {
                if (p.token != J_NUMBER || p.number != 1) { ok = false; break; }
                has_version = true;
                json_next(&p);
            } else if (user_equal(key, "events")) {
                if (!json_take(&p, '[')) { ok = false; break; }
                has_events = true;
                while (ok && p.token != ']') {
                    if (!parse_event_object(&p, filter, list)) { ok = false; break; }
                    if (!json_separator(&p, ']')) { ok = false; break; }
                }
                if (ok && !json_take(&p, ']')) ok = false;
            } else {
                ok = false;
                break;
            }
            if (ok && !json_separator(&p, '}')) ok = false;
        }
        if (ok && (!json_take(&p, '}') || p.token != J_END || !has_version || !has_events))
            ok = false;
    }

    user_free(&src);
    if (!ok) {
        list->items.length = saved_items;
        list->text_pool.length = saved_pool;
        return -22;
    }
    return 0;
}

static void sort_events(event_list *list) {
    uint64_t count = list->items.length / sizeof(cal_event);
    cal_event *arr = (cal_event *)list->items.data;
    for (uint64_t i = 1; i < count; ++i) {
        cal_event cur = arr[i];
        uint64_t j = i;
        while (j > 0 && event_before(&cur, &arr[j - 1])) {
            arr[j] = arr[j - 1];
            --j;
        }
        arr[j] = cur;
    }
}

static void print_padded_year(unsigned y) {
    if (y == 0) {
        text("    ");
        return;
    }
    char buf[16];
    unsigned len = format_uint(buf, y);
    if (len < 4) put_spaces(4 - len);
    put(buf, len);
}

static int run_events(const gultall_startup *startup, const event_filter *filter) {
    event_list list = {0};
    int status = 0;

    int64_t r = load_events_file(SYSTEM_EVENTS_PATH, sizeof SYSTEM_EVENTS_PATH - 1, filter, &list);
    if (r < 0 && r != -2) status = error("cal", SYSTEM_EVENTS_PATH, r);

    r = load_events_file(MACHINE_EVENTS_PATH, sizeof MACHINE_EVENTS_PATH - 1, filter, &list);
    if (r < 0 && r != -2) status = error("cal", MACHINE_EVENTS_PATH, r);

    const unsigned char *const *env = (const void *)gultall_environment_strings(startup);
    for (uint64_t i = 0; i < gultall_environment_count(startup); ++i) {
        if (gultall_env_matches(env[i], "HOME", 4) && env[i][5] == '/') {
            const char *home = (const char *)env[i] + 5;
            uint64_t hlen = user_strlen(home);
            while (hlen > 1 && home[hlen - 1] == '/') --hlen;
            static const char suffix[] = "/etc/cal-events.jsonc";
            user_buffer upath = {0};
            if (user_append(&upath, home, hlen) &&
                user_append(&upath, suffix, sizeof suffix - 1) &&
                user_append(&upath, "", 1)) {
                r = load_events_file((const char *)upath.data, upath.length - 1, filter, &list);
                if (r < 0 && r != -2) status = error("cal", (const char *)upath.data, r);
            } else {
                status = error("cal", "~/etc/cal-events.jsonc", -12);
            }
            user_free(&upath);
            break;
        }
    }

    sort_events(&list);
    uint64_t count = list.items.length / sizeof(cal_event);
    const cal_event *arr = (const cal_event *)list.items.data;

    text("\n");
    if (filter->mode == FILTER_DAY) {
        text("On this day (");
        text(MONTH_NAMES[filter->month - 1]);
        text(" ");
        number(filter->day);
        text("):\n");
    } else if (filter->mode == FILTER_MONTH) {
        text("Events in ");
        text(MONTH_NAMES[filter->month - 1]);
        text(":\n");
    } else {
        text("Events in ");
        number(filter->year);
        text(":\n");
    }

    if (count == 0) {
        text("  (no recorded events)\n");
    } else {
        for (uint64_t i = 0; i < count; ++i) {
            const cal_event *ev = &arr[i];
            text("  ");
            if (filter->mode == FILTER_DAY) {
                print_padded_year(ev->year);
                text("  ");
            } else if (filter->mode == FILTER_MONTH) {
                text(MONTH_ABBR[ev->month - 1]);
                text(" ");
                if (ev->day < 10) text(" ");
                number(ev->day);
                if (ev->year) {
                    text(", ");
                    print_padded_year(ev->year);
                } else {
                    text("      ");
                }
                text("  ");
            } else {
                text(MONTH_ABBR[ev->month - 1]);
                text(" ");
                if (ev->day < 10) text(" ");
                number(ev->day);
                text("  ");
            }
            put(list.text_pool.data + ev->text_offset, ev->text_len);
            text("\n");
        }
    }

    user_free(&list.items);
    user_free(&list.text_pool);
    return status;
}

int payload_main(const gultall_startup *startup) {
    bool show_events = command_get(&native_command_result, "events")->count > 0;
    bool monday = command_get(&native_command_result, "monday")->count > 0;
    bool full_year = command_get(&native_command_result, "year")->count > 0;

    const char *const *argv = (const void *)startup->argv;
    uint64_t nargs = startup->argc > 0 ? startup->argc - 1 : 0;

    today_date today = {0, 0, 0, false};
    int64_t now_secs = gultall_wall_time();
    if (now_secs >= 0) {
        uint32_t calendar[3];
        if (gultall_timezone_date(now_secs, calendar) == 0) {
            today = (today_date){calendar[0], calendar[1], calendar[2], true};
        }
    }

    unsigned target_year = 0;
    unsigned target_month = 0;
    bool display_year = false;
    event_filter filter = {FILTER_DAY, 0, 0, 0};

    if (nargs == 0) {
        if (!today.valid) return error("cal", "current date unavailable", now_secs < 0 ? now_secs : -34);
        target_year = today.year;
        target_month = today.month;
        display_year = full_year;
        filter = (event_filter){FILTER_DAY, today.year, today.month, today.day};
    } else if (nargs == 1) {
        if (!parse_year(argv[1], &target_year)) {
            return usage("cal [-e] [-m] [-y] [YEAR | MONTH YEAR]");
        }
        display_year = true;
        filter = (event_filter){FILTER_YEAR, target_year, 0, 0};
    } else if (nargs == 2) {
        if (full_year || !parse_month(argv[1], &target_month) || !parse_year(argv[2], &target_year)) {
            return usage("cal [-e] [-m] [-y] [YEAR | MONTH YEAR]");
        }
        display_year = false;
        filter = (event_filter){FILTER_MONTH, target_year, target_month, 0};
    } else {
        return usage("cal [-e] [-m] [-y] [YEAR | MONTH YEAR]");
    }

    int64_t features = gultall_console_control(3);
    bool ansi = features >= 0 && (((uint64_t)features & GULTALL_CONSOLE_FEATURE_ANSI) != 0);

    if (display_year) {
        print_year(target_year, monday, today, ansi);
    } else {
        print_month(target_year, target_month, monday, today, ansi);
    }

    int status = 0;
    if (show_events) status = run_events(startup, &filter);
    return finish(status);
}
