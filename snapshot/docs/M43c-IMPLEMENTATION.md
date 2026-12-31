# M43c system timezone

The Date and Time Settings **Time Zone** tab is available from the existing
Control Panel and calendar-flyout launch routes. Type to filter zone IDs,
select a result, and compare the current and proposed local times and offsets.
Both previews use the same UTC sample. Apply saves the zone and keeps the
window open. OK saves and closes after a successful reply. Cancel discards
the staged selection. The Taskbar Clock tab still writes its existing personal
preferences.

## Configuration and database

`/data/etc/timezone.jsonc` lives on the data volume and survives replacement
of the system image. Its default values are:

```jsonc
{
  "database": "/usr/share/zoneinfo",
  "zone": "America/Denver"
}
```

Both fields are optional. The database denotes an absolute directory and
the zone is a case-sensitive relative ID. Traversal components, empty
components and NULs are invalid. Zone IDs are at most 128 ASCII bytes
to fit the authenticated request. Database paths are at most 1024 bytes.
Ordinary accounts can read the machine settings. An administrator can
configure a different database, for example `/data/etc/zoneinfo`, with
ordinary filesystem administration. The directory, its files and alias
targets must be readable by all accounts and controlled by the administrator.
The directory is selected explicitly and fully replaces the packaged
database. Switching zones through the app leaves the database field,
unrelated JSONC text and existing ACL intact.

The system image contains the [IANA tzdb release 2026f](https://www.iana.org/time-zones)
under `/usr/share/zoneinfo`, with a version file and license. The build
verifies the vendored archive digest and runs host `zic -b slim` against
the public regional sources and backward aliases. Links in the shipped
database are packaged as regular copies. Updating the archive, pinned version
and digest updates the rules at the next system image release. Home settings,
`TZ` and `TZDIR` do not change the machine-zone lookup.

The library reads a snapshot of each regular TZif file, checks counts,
transition order, offsets, indices and abbreviations, and evaluates the POSIX
footer for recurring rules after the last explicit transition. It accepts
the Unix-time form of TZif versions 1 through 4, including non-hour offsets,
with a 1 MiB input limit. It excludes leap-second tables and skips the
conventional `right` and `posix` catalog subtrees. Directory links are not
walked. External TZif files must provide valid footer rules where recurrence
is required. When the configuration or lookup fails, the reader uses the
packaged Denver file and exposes that fallback to its caller. If Denver is
also unavailable, local-time conversion fails. A malformed JSONC document
or inaccessible override database can be repaired by an administrator.
An unknown zone in an otherwise valid configuration can be replaced in
Date and Time Settings.

## Shared userspace contract

`gultall_settings::timezone` owns config parsing, database discovery,
forward and reverse conversion, and persistence. Rust desktop applications
call it directly. The C adapter is declared in `payloads/lib/timezone.h`
and used by `now` and `cal`. Date and Time Settings, the taskbar and the
calendar use the same date and offset calculations. Running desktop clients
refresh the selected zone on their clock tick. The normal CLI entry points
load the current selection per invocation. The future installer can call
the same discovery, preview and save functions in its target namespace
under its installation authority.

The existing 2007–2099 UTC presentation interval is retained. Reverse
conversion subtracts each distinct candidate offset and retains only UTC
instants that round-trip to the entered fields. It reports a gap if there
are no candidates, and gives the user an explicit offset choice for an
overlap. More than two occurrences in a custom zone report an error in
the editor. Clock writes use the existing M40b authenticated request and
UTC RTC readback safeguards.

Zone selection adds operation 31 to the init-owned `account-management`
endpoint. It uses the existing 292-byte credential packet. The name field
is empty. The first counted credential contains the fresh owner password,
and the second counted field contains the zone ID. Init admits only the
direct owner on an installed system or on live media with its paired live
data volume, checks authenticated sender liveness before publication,
validates the requested ID against the machine database and uses the native
durable rename path. Unpaired live boots, non-owner accounts, delegated
requests, RTC writes and other administrative operations remain restricted.
Existing-inode replacement preserves ACLs and detects atomic replacement of
the source read by init. The endpoint serializes requests for the active
session. Failed authenticated changes open the shared error dialog with an
actionable message while preserving the staged selection for retry, and a
missing reply leaves the result uncertain. Credentials are scrubbed in the
caller and service.

Zone selection has no clock or RTC write path. Wall and monotonic reads,
UTC RTC interpretation, kernel syscall descriptors and the C and Rust
syscall wrappers retain their existing contracts.

## Qualification

Build the production image and supply an enrolled fixture with the two
standard accounts and automatic login off. The harness copies the disks
before boot. It drives the guest UI and reads durable files and native
clock evidence.

```sh
just build-system
for phase in main winter transitions custom; do
    just qualify-m43c build/gultall-system.img ENROLLED OUTPUT --phase "$phase" --accel kvm
done
```

See the [ThinkPad evidence requirements](THINKPAD-HARDWARE.md#m43c-timezone-settings)
for physical validation of the UTC RTC convention.
