Run `flex -o scan.c scan.l` to generate a scanner and
`clang -c scan.c -o scan.o` to compile it. Define yywrap or use
`%option noyywrap` for a single input stream. The native port invokes
GNU m4 and uses temporary files. The SDK includes libfl.a and FlexLexer.h.

License and attribution in `/usr/share/licenses/developer/flex`.
