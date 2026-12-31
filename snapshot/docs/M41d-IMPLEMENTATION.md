# M41d hosted Terminal utilities

The production image installs individual static mlibc ELFs and embedded
manuals for sed, awk, xargs, patch, tar, gzip, gunzip, and expr.
The pinned [sbase sources](../vendor/sbase/GULTALL.md) supply sed and expr.
[One True Awk](../vendor/onetrueawk/GULTALL.md) supplies awk. Bison and the
upstream table generator run on the host. The build works offline, and the
host-generated sources enter the ordinary payload compiler and cache.
[zlib](../vendor/zlib/GULTALL.md) implements the compression codec.
The Gultall gzip front end controls streams, file names, and cleanup.

- xargs constructs argument vectors and launches through mlibc's
  `posix_spawnp`. It assigns each child a readable pipe at EOF so child
  reads leave the argument stream owned by xargs. Spawns are sequential.
  A batch that exceeds the launch interface's argument size is split in
  order unless `-x` was supplied. AWK command pipes and `system()` use the
  existing hosted spawn-backed libc functions. AWK append redirection uses
  the native append handle also used by tee.
- patch accepts unified changes at their declared line numbers with complete
  context matching and supports creation and deletion. It streams the
  input and stages one output file at a time. Replacement stages are created
  with a private owner-only ACL before publication. Existing targets and stages
  are retained through the conditional rename or removal. The ext4 rename
  preserves the target's current native ACL and verifies both file
  identities. A failed hunk leaves that file unchanged. Earlier files in
  a multi-file run may already have committed. Concurrent content editing
  of the same inode remains the caller's responsibility.
- tar streams POSIX ustar regular files and directories. Extraction
  publishes new names exclusively, with one retained handle per directory
  created under the selected root. Archive paths are checked and walked as
  single components, with no symlink following during child creation.
  Successful extraction uses native ACL inheritance. Existing paths, link
  and special-file members, and extensions such as PAX are outside the
  extraction profile. A failure can leave complete entries from earlier
  in the archive. Use gzip and gunzip as separate pipeline stages.
- gzip and gunzip finish one file at a time and verify the checksums in
  every gzip member on decode. File conversion creates the output
  exclusively, preserves the source file's native access ACL, rolls back
  incomplete output by its retained handle,
  and removes the input only after successful output. Stream output may
  already have been delivered when a later integrity error is detected.

These commands use the existing hosted runtime and native syscall contracts,
with one ABI extension: Call 55 adds `ACL_HANDLE` (flag `2`) so `gzip` and
`gunzip` bind ACL inspection and access-policy updates to open file handles.
Required license notices are installed under `/usr/share/licenses` and linked
from each port's provenance record in the repository.

## Installed qualification

Build the production image with `just build-system`. Run the installed
Terminal demonstration with a disposable copy of a Bitblast-enrolled test
image containing the Alice account. The runner injects only a shell script
and input fixtures, boots the image, launches Terminal, and reads the
guest's output and status witnesses.

```sh
python3 tools/qualify_m41d.py build/gultall-system.img enrolled.img \
    build/m41d-installed --build-date YYYY.MM.DD --accel kvm
```
