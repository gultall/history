# UI metadata and captions

A caption can change without changing what a command does, which icon it draws, or which result the caller receives. Use the following ownership rules when adding controls or applications.

## File icons

The optional `icons` map in [file-associations.jsonc](../config/file-associations.jsonc)
assigns a gallery ID to each MIME type. For example, both JavaScript extensions
resolve to `text/javascript`, which selects `/usr/icons/file-javascript.png`.
Changing the default application leaves the artwork unchanged.

Add entries to `~/etc/file-associations.jsonc` to override the system map.
An omitted key inherits the system choice and `null` clears it. For example,
this personal layer gives Markdown files the plain text icon.

```json
{
  "icons": {
    "text/markdown": "text-file"
  }
}
```

Use a gallery ID without a directory or extension. Start with a lowercase
ASCII letter, use lowercase letters, digits and internal hyphens, and keep
the ID within 251 bytes. Place new PNGs in `config/icons/files/` before
building the image. Run `python3 tools/file_icons.py` to regenerate the
original 32-pixel document badges.

File Manager reads a registry snapshot on the icon worker for each listing.
Refresh with F5 after editing the map. Folder choices and application
artwork take priority. A failed preview falls back to the MIME icon.
Unknown types and unavailable icons use stock artwork.

## Thumbnail generation

The [File Manager scheduler](../payloads/file_manager/previews.rs) runs
independently of directory enumeration and the icon worker. The icon worker
preloads a bounded set of gallery icons once per tab. The scheduler uses
visible rows or tiles as its queue and keeps one job or completed result
per visible item. Moving away cancels the work and discards late replies.
Each slot runs a native worker for one job. Switching tabs does not wait
for a decoder to return. The window reclaims worker storage after completion.

One to three online CPUs allow one preview job, four to seven allow two,
and eight or more allow four. A second limit caps simultaneous encoded
inputs at 64 MiB per File Manager process. Each fast decoder uses a 512 KiB
scratch mapping and a 96 × 96 pixel output mapping. The [C sampler](../payloads/lib/thumbnail.c)
uses [TJpgDec](../vendor/tjpgd/GULTALL.md) with table-driven Huffman
decoding at up to 1/8 scale for baseline JPEG and inflates non-interlaced
8-bit RGB and RGBA PNGs row by row. Both
paths reject images over 64 million pixels or 16384 pixels on either axis.
Other encodings, including progressive JPEG, can use the existing Wuffs
decoder within 4 MiB encoded and 2048 pixels per side. That fallback can
allocate a full canvas and only checks cancellation around the decode.

The [shared thumbnail code](../payloads/lib/thumbnail.rs) validates the
opened file, revision and current path before returning artwork. Each window
can retain 24 completed results across scrolling, folder changes and tab
switches, including failed decodes. Each retained result holds its source
open on the account's home filesystem. This keeps its revision valid.
Workers reopen the requested path and recheck permission, policy, filesystem
instance, inode, length, revision and image type before reusing the result
without reading any source bytes. Clearing the cache or changing thumbnail
settings discards retained results. The directory watch reports changes to
entries. An in-place edit can leave the visible thumbnail unchanged until
the next refresh or revisit.

The disk cache stores both list and grid sizes in one private record under
`~/var/cache/thumbnails/`. Revisions can repeat after the last handle closes
or after a reboot. Disk lookups therefore still compare a byte fingerprint
alongside filesystem instance, inode, length and revision. Workers read
directly into the input mapping in chunks of up to 64 KiB.
Backends without revisions skip disk caching. Fixed slots bound the
record count. A collision replaces an older entry. A failed decode stores
only the header, while cancellation and transient I/O errors are retried
on a later visit. Cache errors leave in-memory previews available.

See [account settings](../config/README.md#tab-and-folder-preferences).
After building the system image, run `just qualify-thumbnails` for the KVM
check and `just test-image-decoder` for host decoder tests.

## Launching a graphical executable

File Manager, Find and `open` recognize a non-allocated ELF
`SHT_PROGBITS` section named `.gultall.gui` containing the single byte
`0x01`. Preserve this section and its name when stripping a binary.
The desktop starts marked programs directly. Unmarked ELF files, including
older graphical applications, open in Terminal. An unreadable marker or a
section table with more than 512 entries also selects Terminal.

Link [gui_marker.S](../payloads/gui_marker.S) into a native graphical
program. The C and C++ UI header already emits the marker. Define
`GULTALL_CONSOLE_APP` before including it in a console program that
occasionally displays dialogs.

For executable scripts the desktop looks at the interpreter named by
`#!` and passes the original script to the system for execution. The
marker only selects presentation. It grants no permissions and has no
effect on commands typed in a shell or explicit desktop menu launches.

## About boxes

The application supplies its name, description and artwork. The first menu label supplies the name shown in the dialog. The renderer adds the system release and build label. Renaming a menu requires no changes to a lookup table.

Rust applications can pass an `AboutInfo` directly or use `app_menu::metadata!` with a description and a path to packed 32×32 RGBA8 artwork. The build prepares each PNG in `config/icons` as `build/about-<stem>.rgba`. Each application embeds its selected artwork.

Hosted forms use the window title and the optional `description` and `about_icon` fields of `gultall_ui_menus_v1`. Initialize the record to zero and set its size. The original v1 record size still works with generic artwork and an empty description.

## Commands

Use `MenuIcon::Generic`, a stock symbol such as `MenuIcon::Save`, or `MenuIcon::Custom(&pixels)`. Supply 14×14 row-major RGBA8 pixels. Alpha values below 128 leave the destination unchanged. Disabled items use the standard disabled color. Check and radio indicators take precedence.

Hosted C forms can pass one icon descriptor per supplied command in menu order. Automatic About and Exit items consume no descriptors. Retain the arrays and pixels unchanged until the form returns. See [the C header](../payloads/lib/ui.h).

Tray items cross a process boundary and support stock icons only. Byte 10 of each entry carries the stock ID. Zero selects Generic. The receiver rejects unknown IDs. Local artwork references never cross this boundary.

## Message boxes

Use a standard button set when possible. For a custom affirmative action, pass `Buttons::CustomCancel("Publish")` and choose either `Choice::Custom` or `Choice::Cancel` as the initial default. Check the result against `Some(Choice::Custom)` in the window adapter. Escape and window close return `None`.

The v1 C request for a custom action uses button set 6 and puts the caption before the body line descriptors. Up to eight body lines remain available. The provider still translates legacy request 5 for previously compiled programs.

## File and device presentation

Each picker takes a snapshot of the system and per-user file associations when it opens. The Type column uses the registered display name. Folder and Link come from filesystem metadata. Unknown extensions and unavailable registries fall back to File. Application filters remain independent of the displayed type.

The mount service and volume sidebar share the mount root and qualified volume name format. Selection and ejection use device identity. The visible label can be shortened to fit the available space.
