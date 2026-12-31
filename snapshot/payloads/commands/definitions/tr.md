**Usage**

`tr [-Cc] [-s] SET1 [SET2]`
`tr [-Cc] -d [-s] SET1 [SET2]`

Translate bytes from SET1 to corresponding bytes in SET2. The last byte in SET2 extends a short set. Use `-C` or `-c` to complement SET1, `-d` to delete, and `-s` to squeeze repeated bytes. With both `-d` and `-s`, SET2 specifies bytes to squeeze. Sets support ranges, byte escapes and character classes in the C locale. Adapted from OpenBSD.
