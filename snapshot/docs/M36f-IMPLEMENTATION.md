# M36f Calculator

## Source state

The local `m36f-preview` branch starts at the accepted M36b commit
`1ddaa7cde33b83bf7a81c8621bef414ba63e10df`. This parallel development
candidate is for transplant onto accepted M36e. The release workflow
requires renewed checks on `milestone_36f_dev` after that transplant.

- `882a65f5` adds bounded typed expression parsing and numeric tests.
- `2e90b81b` adds the native client, its launcher entry, command metadata,
  version and installed-guest exercise.

## Application and contracts

Programs and launcher search open `/bin/calculator` as the signed-in user.
The ELF command section and manual use
[one definition](../payloads/commands/definitions/calculator.jsonc).
The user switches between Basic, Scientific and Programmer with
the buttons or F2, F3 and F4. Escape, Delete or the Clear button resets
entry and answer. Backspace edits the retained expression. Displayed
digits are rounded to 12 significant digits in Basic and Scientific.
Chained expressions use the unrounded answer. Editing a completed
expression retains the answer operand that was present at its start.

Scientific evaluation uses the pinned Rust freestanding target's
compiler-builtins math symbols for exponentiation, roots, logarithms
and trigonometry. Degrees and Radians affect subsequent evaluations.
Programmer retains an unsigned 64-bit word across base changes, including
conversion of a valid unevaluated entry. The application displays active
base and word width. Arithmetic wraps, division truncates and right
shift zero-fills. Division by zero, a shift beyond the word, an
out-of-range literal, a malformed expression and a mathematical
domain error leave the entry available for correction.

The entry has a 192-byte ASCII editing capacity. That capacity limits
parser recursion and storage on the 128 KiB application thread stack
shared with the existing TrueType renderer. The engine has no heap
allocation. A compact, manually resized window may require expansion
to show the whole keypad or a long binary result. Keyboard input
continues to work at compact sizes.

The window thread owns the numeric state, font and up to two frame-sized
VM mappings. It prepares each frame in private memory and uses the
managed compositor's transactional rectangle upload for subsequent
changes. Window allocation and transport errors unwind through normal
client/mapping cleanup. The existing watchdog owns the reply timeout.
The client uses the shared App menu, close handling and seat lock
reports. No new syscall, compositor operation, credentials or filesystem
permissions are involved. The existing ABI reference and C and Rust
wrappers retain their documented meanings without edits. No recorded
debt gate applies to M36f.

## Qualification

- `just --tempdir /tmp fmt`, `git diff --check milestone_36b...HEAD` and
  the configured freestanding Calculator Clippy command passed.
- `just --tempdir /tmp test-calculator` passed 20 tests including mixed
  input, menu exit, numerical errors, result editing and base switching.
  `just --tempdir /tmp test-window-policy test-card-games` passed 43
  compositor, 13 desktop shell and 20 game/menu tests.
- `SOURCE_DATE_EPOCH=1795737600 python3 tools/gultall.py build --system
  --system-image build/gultall-m36f-final.img` built the tested image
  with SHA-256
  `cff8f581c9b4283f9f22c31833733d5d1b02b9335aaddb364d5ef260c35a8c19`.
  The installed version file, launcher descriptor and Calculator ELF
  matched their build inputs. The ELF contained both command metadata
  and icon sections.
- `python3 tools/qualify_m36f.py build/gultall-m36f-final.img
  /tmp/m36a-smoke-__mo3ygs/fixture.img build/m36f-final-guest --accel kvm`
  passed on four vCPUs and a disposable enrolled desktop. The splash
  displayed **Build M36f (2026.11.27)**. Programs launched Calculator.
  Pointer and keyboard entered `7+2` and evaluated it to 9. Division
  by zero showed a readable error and pointer Clear returned to zero.
  Scientific displayed 0.5 from `sin(30)` in Degrees and switched the
  selected setting to Radians. In Programmer, pointer and keyboard
  entered hex `2A`, Dec converted it to 42, and a left shift by one
  produced 84. App Exit dismissed the window. No physical hardware test
  was performed. M36f defines no hardware-specific acceptance criterion.

[Splash](../qualification/evidence/m36f/version.png) ·
[Basic](../qualification/evidence/m36f/basic.png) ·
[Division error](../qualification/evidence/m36f/divide-by-zero.png) ·
[Scientific](../qualification/evidence/m36f/scientific.png) ·
[Base conversion](../qualification/evidence/m36f/decimal-conversion.png) ·
[Programmer](../qualification/evidence/m36f/programmer.png) ·
[Guest serial](../qualification/evidence/m36f/serial.log.gz)
