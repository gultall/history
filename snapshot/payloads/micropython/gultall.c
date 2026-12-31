#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "py/mphal.h"
#include "py/runtime.h"
#include "py/stream.h"
#include "shared/readline/readline.h"

// Like py/modsys.c, use the port's stdin object without depending on its layout.
extern struct _mp_dummy_t mp_sys_stdin_obj;

// input() shares the sys.stdin stream, including the Terminal line editor.
// Consume only through the delimiter so later reads and seeks see the same cursor.
int mp_hal_readline(vstr_t *line, const char *p) {
    mp_hal_stdout_tx_str(p);
    for (;;) {
        int error;
        char *ch = vstr_add_len(line, 1);
        mp_uint_t n = mp_stream_rw(MP_OBJ_FROM_PTR(&mp_sys_stdin_obj), ch, 1, &error, MP_STREAM_RW_READ);
        if (error) {
            mp_raise_OSError(error);
        }
        if (!n || *ch == '\n') {
            vstr_cut_tail_bytes(line, 1);
            return n ? 0 : CHAR_CTRL_D;
        }
    }
}

// The interactive REPL owns the returned C string.
char *prompt(char *p) {
    char *line = NULL;
    size_t size = 0;
    fputs(p, stdout);
    fflush(stdout);
    ssize_t n = getline(&line, &size, stdin);
    if (n < 0) {
        free(line);
        if (ferror(stdin)) {
            perror("micropython: stdin");
            exit(1);
        }
        return NULL;
    }
    if (n && line[n - 1] == '\n') {
        line[n - 1] = 0;
    }
    return line;
}

void prompt_read_history(void) {}
void prompt_write_history(void) {}

// The shell handles foreground cancellation at the process boundary.
void mp_hal_set_interrupt_char(char c) { (void)c; }

mp_uint_t mp_hal_stdout_tx_strn(const char *str, size_t len) {
    size_t done = 0;
    while (done < len) {
        ssize_t n = write(STDOUT_FILENO, str + done, len - done);
        if (n < 0 && errno == EINTR) {
            continue;
        }
        if (n <= 0) {
            mp_raise_OSError(n < 0 ? errno : EIO);
        }
        done += n;
    }
    return done;
}

void mp_hal_stdout_tx_strn_cooked(const char *str, size_t len) {
    mp_hal_stdout_tx_strn(str, len);
}

void mp_hal_stdout_tx_str(const char *str) {
    mp_hal_stdout_tx_strn(str, strlen(str));
}

void mp_hal_delay_ms(mp_uint_t ms) {
    struct timespec delay = {ms / 1000, (ms % 1000) * 1000000};
    if (nanosleep(&delay, NULL)) {
        mp_raise_OSError(errno);
    }
}

static uint64_t now_ns(clockid_t clock) {
    struct timespec ts;
    if (clock_gettime(clock, &ts)) {
        mp_raise_OSError(errno);
    }
    return (uint64_t)ts.tv_sec * 1000000000 + ts.tv_nsec;
}

mp_uint_t mp_hal_ticks_ms(void) { return now_ns(CLOCK_MONOTONIC) / 1000000; }
mp_uint_t mp_hal_ticks_us(void) { return now_ns(CLOCK_MONOTONIC) / 1000; }
uint64_t mp_hal_time_ns(void) { return now_ns(CLOCK_REALTIME); }
