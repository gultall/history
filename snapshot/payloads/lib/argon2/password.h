#pragma once
#include <stddef.h>
#include <stdint.h>

/* Fixed V1 Argon2id profile. Password is a writable, exclusive counted buffer.
 * The callee erases it, including on failure. Caller owns the output and must
 * serialize attempts before calling. Result is zero, ENOMEM, or EINVAL. */
int gultall_password_hash(uint8_t *password, size_t length, const uint8_t salt[16],
                        uint8_t hash[32]);
