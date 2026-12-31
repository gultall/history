# OpenBSD `tr` and `diff` for Gultall

Source revision [36453a311c20f6c9e69538333c2c9c91392464e9](https://github.com/openbsd/src/tree/36453a311c20f6c9e69538333c2c9c91392464e9/usr.bin).
The respective sources are under upstream `usr.bin/tr` and `usr.bin/diff`.
Source notices remain in place. The image installs [NOTICE](NOTICE) at
`/usr/share/licenses/openbsd/NOTICE`.

The ports use mlibc with the Gultall console adapter and ordinary native
filesystem permissions. The embedded Gultall manuals describe the shipped
interfaces. The `diff` port uses the short option parser available in the
static sysroot and retains the upstream line comparison and formatting.
Nonseekable comparison inputs are staged in a private memory stream. This
uses memory proportional to the staged bytes and leaves no filesystem entry.
