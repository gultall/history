#include "launch.h"
#include <stdbool.h>

struct batch {
    char **args;
    size_t count, fixed, capacity, bytes, fixed_bytes, limit, items;
    bool literal, trace, no_empty, exact;
    const char *end;
    posix_spawn_file_actions_t actions;
    int empty;
    int status;
};

static size_t positive(const char *text) {
    char *end;
    errno = 0;
    unsigned long value = strtoul(text, &end, 10);
    if (*text < '0' || *text > '9' || *end || errno || !value || value == SIZE_MAX)
        errx(1, "invalid positive limit: %s", text);
    return value;
}

static void push(struct batch *batch, char *word) {
    if (batch->count + 1 >= batch->capacity) {
        size_t count = batch->capacity ? batch->capacity * 2 : 16;
        if (count < batch->capacity || count > SIZE_MAX / sizeof(char *))
            errx(1, "too many arguments");
        char **args = realloc(batch->args, count * sizeof(*args));
        if (!args)
            err(1, "arguments");
        batch->capacity = count;
        batch->args = args;
    }
    batch->args[batch->count++] = word;
    batch->args[batch->count] = NULL;
}

static void dispatch(struct batch *batch, char **argv, size_t count) {
    char *saved = argv[count];
    argv[count] = NULL;
    if (batch->trace) {
        for (size_t i = 0; i < count; i++)
            fprintf(stderr, "%s%s", i ? " " : "", argv[i]);
        fputc('\n', stderr);
    }
    pid_t pid;
    int error = posix_spawnp(&pid, argv[0], &batch->actions, NULL, argv, environ);
    argv[count] = saved;
    if (error == E2BIG && !batch->exact && count - batch->fixed > 1) {
        size_t split = batch->fixed + (count - batch->fixed) / 2;
        size_t right_count = batch->fixed + count - split;
        char **right = malloc((right_count + 1) * sizeof(*right));
        if (!right)
            err(1, "argument batch");
        memcpy(right, argv, batch->fixed * sizeof(*right));
        memcpy(right + batch->fixed, argv + split, (count - split) * sizeof(*right));
        right[right_count] = NULL;
        dispatch(batch, argv, split);
        dispatch(batch, right, right_count);
        free(right);
        return;
    }
    if (error) {
        errno = error;
        err(error == ENOENT ? 127 : error == E2BIG ? 1 : 126, "%s", batch->args[0]);
    }
    int status;
    while (waitpid(pid, &status, 0) == -1) {
        if (errno != EINTR)
            err(1, "waitpid");
    }
    if (WIFSIGNALED(status))
        errx(125, "%s terminated by signal %d", batch->args[0], WTERMSIG(status));
    if (command_status(status) == 255)
        errx(124, "%s exited with status 255", batch->args[0]);
    if (command_status(status))
        batch->status = 123;
}

static void run_batch(struct batch *batch) {
    dispatch(batch, batch->args, batch->count);
    for (size_t i = batch->fixed; i < batch->count; i++)
        free(batch->args[i]);
    batch->count = batch->fixed;
    batch->bytes = batch->fixed_bytes;
}

static bool separator(int c) {
    return c == ' ' || c == '\t' || c == '\n';
}

static bool read_word(const struct batch *batch, char **result) {
    size_t length = 0, capacity = 0;
    bool started = false;
    int quote = 0;
    char *word = NULL;
    for (;;) {
        int c = getchar();
        if (c == EOF) {
            if (ferror(stdin))
                err(1, "stdin");
            if (quote)
                errx(1, "unterminated quote");
            if (!started) {
                free(word);
                return false;
            }
        } else if (!batch->literal && c == '\n' && quote) {
            errx(1, "unterminated quote");
        } else if (!batch->literal && !quote && (c == '\'' || c == '"')) {
            started = true;
            quote = c;
            continue;
        } else if (!batch->literal && c == quote && quote) {
            quote = 0;
            continue;
        } else if (!batch->literal && !quote && c == '\\') {
            c = getchar();
            if (c == EOF)
                errx(1, "unterminated escape");
        } else if (batch->literal ? c == 0 : !quote && separator(c)) {
            if (!started && !batch->literal)
                continue;
            c = EOF;
        }
        if (c == 0)
            errx(1, "NUL on input (use -0 for NUL-delimited input)");
        if (length >= batch->limit - batch->fixed_bytes)
            errx(1, "input argument exceeds size limit");
        if (length == capacity) {
            capacity = capacity > batch->limit / 2 ? batch->limit : capacity ? capacity * 2 : 64;
            char *replacement = realloc(word, capacity);
            if (!replacement)
                err(1, "argument");
            word = replacement;
        }
        if (c == EOF)
            break;
        word[length++] = (char)c;
        started = true;
    }
    word[length] = '\0';
    *result = word;
    return true;
}

int main(int argc, char **argv) {
    struct batch batch = {.limit = 128 * 1024, .items = SIZE_MAX};
    int option;
    while ((option = getopt(argc, argv, "+0E:n:rs:tx")) != -1) {
        switch (option) {
        case '0': batch.literal = true; break;
        case 'E': batch.end = *optarg ? optarg : NULL; break;
        case 'n': batch.items = positive(optarg); break;
        case 'r': batch.no_empty = true; break;
        case 's': batch.limit = positive(optarg); break;
        case 't': batch.trace = true; break;
        case 'x': batch.exact = true; break;
        default: errx(1, "usage: xargs [-0rtx] [-E eof] [-n count] [-s bytes] [command [argument ...]]");
        }
    }
    if (optind == argc) {
        push(&batch, "echo");
        batch.bytes = sizeof("echo");
    }
    for (int i = optind; i < argc; i++) {
        size_t bytes = strlen(argv[i]) + 1;
        if (bytes > batch.limit - batch.bytes)
            errx(1, "initial arguments exceed size limit");
        push(&batch, argv[i]);
        batch.bytes += bytes;
    }
    if (batch.bytes > batch.limit)
        errx(1, "initial arguments exceed size limit");
    batch.fixed = batch.count;
    batch.fixed_bytes = batch.bytes;
    hosted_input();

    int pipe_fds[2];
    if (pipe(pipe_fds) || close(pipe_fds[1]))
        err(1, "empty input pipe");
    batch.empty = pipe_fds[0];
    int error = posix_spawn_file_actions_init(&batch.actions);
    if (!error && batch.empty != STDIN_FILENO)
        error = posix_spawn_file_actions_adddup2(&batch.actions, batch.empty, STDIN_FILENO);
    if (!error && batch.empty != STDIN_FILENO)
        error = posix_spawn_file_actions_addclose(&batch.actions, batch.empty);
    if (error) {
        errno = error;
        err(1, "spawn file actions");
    }

    char *word;
    bool saw_input = false;
    while (read_word(&batch, &word)) {
        if (!batch.literal && batch.end && strcmp(word, batch.end) == 0) {
            free(word);
            break;
        }
        size_t bytes = strlen(word) + 1;
        if (bytes > batch.limit - batch.bytes) {
            if (batch.exact)
                errx(1, "argument batch exceeds size limit");
            run_batch(&batch);
        }
        push(&batch, word);
        batch.bytes += bytes;
        saw_input = true;
        if (batch.count - batch.fixed == batch.items)
            run_batch(&batch);
    }
    if (batch.count != batch.fixed || (!saw_input && !batch.no_empty))
        run_batch(&batch);
    free(batch.args);
    posix_spawn_file_actions_destroy(&batch.actions);
    close(batch.empty);
    return batch.status;
}
