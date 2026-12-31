# Selected Toybox 0.8.12 applets for Gultall

Source release: <https://landley.net/toybox/downloads/toybox-0.8.12.tar.gz>

SHA-256: `ad88a921133ae2231d9f2df875ec0bd42af4429145caea7d7db9e02208a6fd2e`

The adapted source files retain the upstream file origins and copyright
notices. See [LICENSE](LICENSE). Production and ramfs builds install the
notice at `/usr/share/licenses/toybox/LICENSE`. The Gultall repository carries
the full source and build inputs for these variants. Upstream sources outside
the selected applets and helpers are available in the pinned archive.

`tools/gultall.py` packages each command as its own static ELF executable in
`/bin`. The adaptations replace Toybox option and fatal-I/O helpers with
Gultall command metadata, the POSIX SDK, and Gultall's existing stream helpers.
The parser definition and manual for each command are under
`payloads/commands/definitions`. To update, compare these files against the
corresponding source origins in the new pin, retain applicable notices, and
run the guest comparisons with the new host build and additional fixtures for
behavioral changes. The Gultall image build works offline.

M41c adds the hosted ports under `hosted/`. At the same Toybox pin, `seq`
comes from `toys/lsb`, `xxd` from `toys/other`, and `tee`, `cut`,
`nl`, `fold`, and `touch` from `toys/posix`. These static mlibc programs
use the existing native console byte adapter and one embedded manual each.
