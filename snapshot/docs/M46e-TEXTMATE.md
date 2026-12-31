# TextMate highlighting in Editor

Editor detects C source and headers from `.c` and `.h`, JSON from
`.json` and `.jsonc`, and Lua from `.lua`. Detection uses the final path
component and ignores ASCII case. View offers Automatic Syntax, Plain Text,
C, JSON, and Lua.
An override applies to the current document and survives Save As. Opening
another document or choosing New restores automatic detection. The status
line shows the active syntax or reports that syntax is unavailable.

The grammar files ship in `/usr/share/editor/grammars/` on the
read-only system volume. Their provenance and license notices are
[recorded with the grammars](../vendor/textmate-grammars/README.md).
The image installs those notices and the regex engine notice under
`/usr/share/licenses/`.

## Engine and grammar compatibility

Editor reads the JSON representation of TextMate grammars from the VFS
and uses the same JSONC tree parser as its settings. Its tokenizer uses
[Oniguruma 6.9.10](../vendor/oniguruma/README.md) for UTF-8 regular
expressions. The build uses Clang and the existing mlibc headers. The
regex engine is linked into the native Editor executable and uses
Gultall anonymous mappings for its fallible private allocations. The
port uses the existing native Editor entry and UI library, with no hosted
runtime, worker process, or additional runtime library.

The tokenizer supports ordered `patterns`, `match`, `begin` and `end`
contexts, `name` and `contentName`, scoped numbered and named captures,
`applyEndPatternLast`, top-level repository includes, and `$self` and
`$base`. It considers the earliest match and resolves ties by grammar
order, with the current context's end first by default. The regex engine
sees each physical line with a trailing newline, including the last line
of a document. Contexts carry across lines. Scope prefixes map to the
existing dark canvas palette. Selected text uses the existing foreground
color, and the caret keeps its existing color.

An end pattern can contain one reference to a numbered group from its begin
match, using `\1` through `\9`. The tokenizer substitutes the captured text as a
literal and caches the compiled end expression for that grammar instance.
Cached line states carry the resolved pattern so Lua long strings and
comments close only on the matching number of equals signs.

This version omits external scope includes, injections, nested repositories,
capture retokenization, and dynamic scope names. It rejects `while` rules.
For example, the bundled C grammar's platform-specific external includes
provide no extra scopes. Filename detection and the View override are
independent of grammar-declared file types.

## Work and error handling

The Editor event thread owns each compiled grammar, its search region,
and the cache of per-line continuation states and color runs. An edit or
Undo drops cache entries from the modified line onward. Untouched
preceding lines retain their cache. Tokenization advances to the visible
region in slices capped at 64 lines and checked against a 2 ms deadline
between lines. Editor services input between slices and paints unready
rows in the regular foreground color. Rendering looks up colors in
completed runs using byte offsets in the gap buffer. UTF-8 characters,
grapheme navigation, and tab widths keep their original document and
display semantics.

Grammar input is limited to 128 KiB and 512 rule slots, with bounded
include expansion and a 32-context stack. Highlighting accepts up to
4096 source bytes per physical line and uses bounded regex retries,
search attempts, and match stack use. It also checks a per-line deadline
while matching. If a grammar fails to load or tokenize, or cache growth
fails, Editor releases the grammar and cache and falls back to Plain Text
for the document. The embedded engine preserves ownership of the search
region's capture arrays on allocation failure so discarding the grammar
releases their storage. Editing, Undo, and save still work. The View menu can
retry a grammar after the condition is corrected. These budgets limit
syntax work and leave document size and line length governed by the
existing editor buffer.

## Qualification

Run `just test-editor` for host coverage, including injected initial and
growth failures in the embedded regex engine, and `just build-system` for
the production image. The QEMU demonstration exercises the bundled grammars,
syntax overrides, delimiter edits, a 40,000-line file, and Plain Text
fallback on an oversized line. It also saves and compiles a C file with
the native compiler and saves and runs a Lua script with the bundled Lua
interpreter.

```sh
just qualify-m46e build/gultall-system.img build/m46e-guest
```

On the designated ThinkPad P16 Gen 2, boot the production image using
the [hardware test instructions](M30a-INSTALLER-TEST.md). Open the C,
JSONC, and Lua examples created by the demonstration. Check string, comment,
keyword, property, and number colors. Remove and restore the opening
multiline comment delimiter and watch the following lines update. Type
and scroll through the large file while changing its first delimiter.
Switch through Plain Text and Automatic Syntax. Open the oversized-line
fixture and verify the fallback status and that its edits save. Save an
edited C file and compile and run it from Terminal with `clang`.
