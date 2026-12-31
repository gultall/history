# FatFs R0.16

Source release from <https://elm-chan.org/fsw/ff/arc/ff16.zip>.
The vendor's patches `ff16p1.diff` and `ff16p2.diff` from
<https://elm-chan.org/fsw/ff/patches.html> are applied in order to `ff.c`.
The source files retain their upstream license notices.

Gultall configures one volume per process, exFAT and 64-bit logical block
addresses, UTF-8 long names and variable 512–4096-byte sectors. Legacy
short names use code page 437. Each process runs one filesystem thread.
