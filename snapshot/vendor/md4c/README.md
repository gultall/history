# MD4C

Pinned to upstream [MD4C v0.6.0](https://github.com/mity/md4c/releases/tag/v0.6.0)
under the MIT license reproduced in [LICENSE.md](LICENSE.md). The SHA-256
of the GitHub v0.6.0 source archive is
`4d151298125a81da3b2efa2e0eed8bdb7a9318569804e4fa4d7a2375ab83ef70`.

This subset contains the UTF-8 parser and entity table. Gultall's source
changes suppress hosted headers when compiled through the freestanding
adapter and poll its abort callback during initial line analysis. The
adapter provides allocation, sort, search, and string routines. The
HTML renderer and command-line converter are outside the port.
