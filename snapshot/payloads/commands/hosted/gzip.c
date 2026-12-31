#include "input.h"
#include "native_file.h"
#include "../../../vendor/zlib/zlib.h"

struct codec {
    z_stream stream;
    unsigned char input[8192], output[8192];
    bool eof;
};

static bool refill(struct codec *codec, FILE *input) {
    if (!codec->stream.avail_in && !codec->eof) {
        size_t size = fread(codec->input, 1, sizeof(codec->input), input);
        if (ferror(input))
            return false;
        codec->eof = feof(input);
        codec->stream.next_in = codec->input;
        codec->stream.avail_in = size;
    }
    return true;
}

static bool transform(FILE *input, FILE *output, bool decode, int level) {
    struct codec *codec = calloc(1, sizeof(*codec));
    if (!codec) {
        warn("gzip buffer");
        return false;
    }
    z_stream *stream = &codec->stream;
    int result = decode ? inflateInit2(stream, 15 + 16)
                        : deflateInit2(stream, level, Z_DEFLATED, 15 + 16, 8, Z_DEFAULT_STRATEGY);
    if (result != Z_OK) {
        warnx("gzip: %s", zError(result));
        free(codec);
        return false;
    }
    bool success = false;
    for (;;) {
        if (!refill(codec, input)) {
            warn("gzip input");
            break;
        }
        stream->next_out = codec->output;
        stream->avail_out = sizeof(codec->output);
        result = decode ? inflate(stream, Z_NO_FLUSH)
                        : deflate(stream, codec->eof ? Z_FINISH : Z_NO_FLUSH);
        size_t size = sizeof(codec->output) - stream->avail_out;
        if (output && fwrite(codec->output, 1, size, output) != size) {
            warn("gzip output");
            break;
        }
        if (result == Z_STREAM_END) {
            if (!decode) {
                success = true;
                break;
            }
            /* Keep unconsumed bytes when resetting for the next gzip member. */
            if (!refill(codec, input)) {
                warn("gzip input");
                break;
            }
            if (codec->eof && !stream->avail_in) {
                success = true;
                break;
            }
            result = inflateReset(stream);
            if (result == Z_OK)
                continue;
        }
        if (result != Z_OK) {
            warnx("gzip: %s", stream->msg ? stream->msg :
                  result == Z_BUF_ERROR && codec->eof ? "truncated stream" : zError(result));
            break;
        }
    }
    if (decode)
        inflateEnd(stream);
    else
        deflateEnd(stream);
    free(codec);
    return success;
}

static char *output_path(const char *input, bool decode) {
    char *result;
    if (decode) {
        size_t length = strlen(input);
        if (length <= 3 || strcmp(input + length - 3, ".gz") || input[length - 4] == '/') {
            warnx("%s: expected a .gz suffix", input);
            return NULL;
        }
        result = strndup(input, length - 3);
        if (!result)
            warn("output filename");
    } else if (asprintf(&result, "%s.gz", input) < 0) {
        warn("output filename");
        result = NULL;
    }
    return result;
}

static bool convert_file(const char *name, bool decode, bool keep, int level) {
    static const unsigned char private_policy[4] = {1 | 2 | 8, 0, 0, 0};
    char *path = output_path(name, decode);
    if (!path)
        return false;
    int64_t input = native_open(name, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                                GULTALL_FS_READ | GULTALL_FS_METADATA);
    if (input < 0 && errno == EACCES)
        input = native_open(name, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW, GULTALL_FS_READ);
    if (input < 0) {
        warn("%s", name);
        free(path);
        return false;
    }
    unsigned char *acl_buf = malloc(GULTALL_ACL_MAX_BYTES);
    unsigned char *out_acl_buf = malloc(GULTALL_ACL_MAX_BYTES);
    if (!acl_buf || !out_acl_buf) {
        warn("%s", name);
        free(out_acl_buf);
        free(acl_buf);
        gultall_handle_close(input);
        free(path);
        return false;
    }
    bool has_acl = false;
    const unsigned char *policy = NULL;
    size_t policy_bytes = 0;
    int64_t acl_len = native_acl_inspect_handle((uint64_t)input, acl_buf, GULTALL_ACL_MAX_BYTES);
    if (acl_len < 0) {
        if (errno != EOPNOTSUPP) {
            warn("%s", name);
            free(out_acl_buf);
            free(acl_buf);
            gultall_handle_close(input);
            free(path);
            return false;
        }
    } else {
        if (acl_len < 24 || (acl_buf[0] != 1 && acl_buf[0] != 2) ||
            acl_buf[1] != 0 || acl_buf[2] != 0 || acl_buf[3] != 0) {
            errno = EIO;
            warn("%s", name);
            free(out_acl_buf);
            free(acl_buf);
            gultall_handle_close(input);
            free(path);
            return false;
        }
        has_acl = true;
        policy = acl_buf + 20;
        policy_bytes = (size_t)(acl_len - 20);
    }
    struct native_stream source = {(uint64_t)input, 0};
    FILE *from = native_input(&source);
    bool ok = false;
    if (!from) {
        warn("%s", name);
    } else {
        int64_t output = has_acl
            ? native_open_acl(path, GULTALL_FS_CREATE,
                              GULTALL_FS_WRITE | GULTALL_FS_METADATA,
                              private_policy, sizeof(private_policy))
            : native_open(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE);
        if (output < 0) {
            warn("%s", path);
        } else {
            bool owner_ok = true;
            if (has_acl) {
                int64_t out_acl_len = native_acl_inspect_handle(
                    (uint64_t)output, out_acl_buf, GULTALL_ACL_MAX_BYTES);
                if (out_acl_len < 0) {
                    warn("%s", path);
                    owner_ok = false;
                } else if (out_acl_len < 24 || (out_acl_buf[0] != 1 && out_acl_buf[0] != 2) ||
                           out_acl_buf[1] != 0 || out_acl_buf[2] != 0 || out_acl_buf[3] != 0) {
                    errno = EIO;
                    warn("%s", path);
                    owner_ok = false;
                } else if (memcmp(acl_buf + 4, out_acl_buf + 4, 16) != 0) {
                    errno = EACCES;
                    warn("%s: cannot preserve ACL owned by another principal", name);
                    owner_ok = false;
                }
            }
            if (owner_ok) {
                struct native_stream target = {(uint64_t)output, 0};
                FILE *to = native_output(&target);
                if (!to)
                    warn("%s", path);
                ok = to && transform(from, to, decode, level);
                if (to && fclose(to) == EOF) {
                    warn("%s", path);
                    ok = false;
                }
                if (ok && has_acl &&
                    native_acl_set_access_handle((uint64_t)output, policy, policy_bytes)) {
                    warn("%s", path);
                    ok = false;
                }
            }
            if (!ok && native_remove((uint64_t)output))
                warn("cannot remove incomplete %s", path);
            gultall_handle_close(output);
        }
        fclose(from);
    }
    if (ok && !keep && native_remove((uint64_t)input)) {
        warn("%s: output saved but could not remove input", name);
        ok = false;
    }
    free(out_acl_buf);
    free(acl_buf);
    gultall_handle_close(input);
    free(path);
    return ok;
}

int main(int argc, char **argv) {
    const char *name = strrchr(argv[0], '/');
    name = name ? name + 1 : argv[0];
    bool decode = !strcmp(name, "gunzip"), console = false, keep = false, test = false;
    int level = Z_DEFAULT_COMPRESSION, option;
    while ((option = getopt(argc, argv, "cdkt123456789")) != -1) {
        switch (option) {
        case 'c': console = true; break;
        case 'd': decode = true; break;
        case 'k': keep = true; break;
        case 't': test = decode = true; break;
        case '?': errx(1, "usage: %s [-cdkt] [-1..-9] [file ...]", name);
        default: level = option - '0'; break;
        }
    }
    bool ok = true;
    if (optind == argc || console || test) {
        if (!test && !decode && isatty(STDOUT_FILENO))
            errx(1, "gzip: redirect compressed output or specify a file");
        if (optind == argc) {
            if (decode && isatty(STDIN_FILENO))
                errx(1, "gzip: redirect compressed input or specify a file");
            hosted_input();
            ok = transform(stdin, test ? NULL : stdout, decode, level);
        }
    }
    for (int i = optind; i < argc; i++) {
        const char *path = argv[i];
        if (strcmp(path, "-") && !console && !test) {
            if (!convert_file(path, decode, keep, level))
                ok = false;
            continue;
        }
        if (!test && !decode && isatty(STDOUT_FILENO))
            errx(1, "gzip: redirect compressed output");
        if (!strcmp(path, "-")) {
            if (decode && isatty(STDIN_FILENO))
                errx(1, "gzip: redirect compressed input");
            hosted_input();
        }
        FILE *file = input_file(path);
        if (!file) {
            warn("%s", path);
            ok = false;
        } else {
            if (!transform(file, test ? NULL : stdout, decode, level))
                ok = false;
            if (file != stdin && fclose(file) == EOF) {
                warn("%s", path);
                ok = false;
            }
        }
    }
    return finish_output(!ok);
}
