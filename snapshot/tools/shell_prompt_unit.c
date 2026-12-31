#include "../payloads/shell/shell.h"
#include "../payloads/lib/settings.h"
#include <assert.h>
#include <stdlib.h>
#include <string.h>

static const char *file, *directory;
static int64_t feature, live, allocation_budget = -1;
static char output_bytes[8192];
static size_t written;

int64_t gultall_test_raw(uint64_t call, uint64_t a, uint64_t b, uint64_t c) {
    switch (call) {
        case 0:
            assert(written + b < sizeof output_bytes);
            memcpy(output_bytes + written, (const void *)a, b);
            written += b;
            output_bytes[written] = 0;
            return (int64_t)b;
        case 3: {
            if (allocation_budget == 0) return -12;
            if (allocation_budget > 0) allocation_budget--;
            void *mem = calloc(1, b);
            assert(mem);
            live++;
            return (int64_t)mem;
        }
        case 4:
            free((void *)a);
            live--;
            return 0;
        case 36: {
            const gultall_fs_buffer_desc *d = (const void *)a;
            if (!directory) return -2;
            size_t n = strlen(directory);
            assert(n <= d->capacity);
            memcpy((void *)d->buffer, directory, n);
            return (int64_t)n;
        }
        case 44:
            if (a == 1) return 48;
            assert(a == 3);
            return feature;
        case 52:
            assert(a == 2);
            return gultall_test_raw(0, b, c, 0);
        default:
            abort();
    }
}

/* The Rust settings tests cover parsing and merging the layers. Here the
 * shell receives a snapshot to exercise its own schema, ownership and output. */
int64_t gultall_settings_load(const char *name, const gultall_settings_personal *policy,
    int64_t (*consume)(void *, const unsigned char *, size_t), void *context) {
    assert(strcmp(name, "shell.jsonc") == 0 && !policy);
    return file ? consume(context, (const unsigned char *)file, strlen(file)) : -2;
}

static void start(const char *config, int64_t ansi) {
    file = config;
    feature = ansi;
    directory = "/";
    written = 0;
    output_bytes[0] = 0;
    shell_prompt_start(&(gultall_environment){0});
}

static void expect(const char *expected) {
    assert(strcmp(expected, output_bytes) == 0);
    written = 0;
    output_bytes[0] = 0;
}

static void end(void) {
    shell_prompt_end();
    assert(live == 0);
}

int main(void) {
    const char *valid = "{/* prompt */\"prompt\":["
        "{\"foreground\":\"bright-green\",\"text\":\"dev {{box}}\",\"bold\":true},"
        "{\"text\":\":{cwd}$ \",\"bold\":false},],\"version\":1,}";
    start(valid, 1);
    shell_prompt();
    expect("\x1b[0;92;1mdev {box}\x1b[0m:/$ ");
    shell_redraw(2, (const unsigned char *)"next", 4);
    expect("\b\b\b\b\b\b\b\b\b\b\b\b\b\b\b"
           "\x1b[0;92;1mdev {box}\x1b[0m:/$ next");
    directory = "/a\x1b[31m\n";
    shell_prompt();
    expect("\x1b[0;92;1mdev {box}\x1b[0m:/a\\x1b[31m\\x0a$ ");
    directory = NULL;
    shell_prompt();
    expect("\x1b[0;92;1mdev {box}\x1b[0m:<cwd unavailable>$ ");
    end();

    start(valid, 0);
    shell_prompt();
    expect("dev {box}:/$ ");
    end();

    start(NULL, 1);
    shell_prompt();
    expect("gultall:/ $ ");
    assert(shell_edit_display((const unsigned char *)"echo abc", 8, 7));
    expect("\x1b[13G\x1b[Kecho abc\x1b[20G");
    unsigned char long_line[80];
    memset(long_line, 'a', sizeof long_line);
    assert(shell_edit_display(long_line, sizeof long_line, 79));
    expect("\n\r\x1b[2K<aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa>\x1b[47G");
    assert(shell_edit_display(long_line, sizeof long_line, 0));
    expect("\r\x1b[2K aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa>\x1b[2G");
    assert(shell_edit_display(long_line, 0, 0));
    expect("\r\x1b[2Kgultall:/ $ ");
    end();

    const char *invalid[] = {
        "{\"version\":2}", "{\"version\":1,\"prompt\":[]}",
        "{\"version\":1,\"prompt\":[{\"text\":\"{user}\"}]}",
        "{\"version\":1,\"prompt\":[{\"text\":\"\\u001b[x\"}]}",
        "{\"version\":1,\"prompt\":[{\"text\":\"example}\"}]}",
        "{\"version\":1,\"prompt\":[{\"text\":\"x\",\"foreground\":\"pink\"}]}",
        "{\"version\":1,\"prompt\":[{\"text\":\"x\",\"bold\":true,\"bold\":false}]}",
        "{\"version\":1,\"prompt\":[{\"text\":\"x\",\"bold\":falsex}]}",
    };
    for (size_t i = 0; i < sizeof invalid / sizeof *invalid; i++) {
        start(invalid[i], 1);
        expect("shell: shell.jsonc (using built-in prompt): error -74: Invalid data format\n");
        shell_prompt();
        expect("gultall:/ $ ");
        end();
    }

    for (int n = 0; n < 2; n++) {
        allocation_budget = n;
        start(valid, 1);
        allocation_budget = -1;
        expect("shell: shell.jsonc (using built-in prompt): error -12: Out of memory\n");
        shell_prompt();
        expect("gultall:/ $ ");
        end();
    }

    char large[4098];
    memset(large, ' ', sizeof large);
    memcpy(large, valid, strlen(valid));
    large[4096] = 0;
    start(large, 1);
    shell_prompt();
    expect("\x1b[0;92;1mdev {box}\x1b[0m:/$ ");
    end();
    large[4096] = ' ';
    large[4097] = 0;
    start(large, 1);
    shell_prompt();
    expect("\x1b[0;92;1mdev {box}\x1b[0m:/$ ");
    end();
}
