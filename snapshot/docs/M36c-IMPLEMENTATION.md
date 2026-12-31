# M36c Image Viewer

Launch **Image Viewer** from Programs or Menu search, or run
`image-viewer [--] [PATH...]` in a signed-in graphical session. With
multiple paths, use View → Previous Image and Next Image or Alt+Left and
Alt+Right to navigate in argument order. The viewer decodes one requested
image at a time and keeps the last successful frame if a path fails. A
successful picker selection starts a new single-image list. Open a path
with the window's Open button, File → Open or Ctrl+O. Enter submits,
Escape cancels and Ctrl+A selects the path. A failed open reports the
reason and keeps the previous image. The status line shows the source
dimensions and zoom. The View menu provides Zoom In (Alt+plus), Zoom Out
(Alt+minus), Fit to Window (Alt+equals), and Actual Size. Fit preserves aspect
ratio as the window resizes. Actual Size displays one image pixel per client
pixel. Each zoom step changes the scale by a factor of 1.25. Menu and
keyboard zoom anchor at the viewport center. The wheel anchors zoom at the
pointer, as far as the image edges allow. Left-button dragging or the arrow
keys pan within the overflow on each axis. Transparent pixels appear over a
checkerboard.

The system disk ships two JPEGs under `/usr/share/wallpapers` for viewing
or use as wallpaper. [Provenance and license](../config/wallpapers/README.md)

## Native decoding contract

The image adapter accepts memory slices holding PNG, JPEG, BMP, GIF or WebP
and selects the codec from the file signature. The Rust wrapper's VFS entry
opens a regular file with the caller's ordinary read and metadata rights
and reads the initial extent into private memory. Short reads fail the
open. A concurrent writer can alter those bytes before the read completes,
so decoders treat the entire snapshot as untrusted.

The [C adapter](../payloads/lib/image_decode.h) and
[Rust wrapper](../payloads/lib/image.rs) publish a frame only after decode.
The pixel slice is top-down, tightly packed, premultiplied ARGB. It borrows
an owned decoder and expires before stepping or closing it. A failed
animation step invalidates the frame and is reported in the window. For
wallpaper, icons and Paint, `Image::first_frame` accepts a borrowed slice
and returns one owned frame without retaining the input. The library has
no desktop session assumptions or shared decoder state. Decoding runs in
userspace and uses the pinned freestanding Wuffs source.
[Source and licenses](../vendor/wuffs/README.md)

GIF playback keeps the compressed input and the current canvas. It saves
one additional canvas on demand for restore-previous disposal. Looping
rewinds the codec and the input without retaining a list of frames. The
viewer respects reported frame durations and repeat counts. Delays below
20 ms use a 20 ms floor to avoid submitting frames faster than they can
be presented. A single-frame GIF stops on its first advancement. For
animated WebP the adapter decodes the first complete frame, places it at
its encoded offset and retains the logical canvas dimensions. Uncovered
pixels are transparent. The same adapter supports extended lossless
WebP, including the VP8X alpha flag, by passing its self-contained VP8L
bitstream to Wuffs.

Each file has a 64 MiB encoded limit, a 32 Mi-pixel canvas limit (enough
for 8K UHD) and a 256 MiB codec scratch limit. The combined decode budget
for source, canvases and scratch is 320 MiB, excluding small decoder state
and page rounding. These bounds apply to each open and prevent compressed
inputs from demanding arbitrarily large resident allocations. Actual
allocation can fail below these limits. Failed initialization releases
all partial allocations. Still images retain only their decoded canvas.
The viewer uses nearest-neighbor sampling at every scale and clips drawing
to the viewport without allocating a scaled copy. Color profiles, EXIF
orientation and formats beyond the five
listed formats are outside this viewer's current behavior. Codec support
for less common format variants follows the pinned implementation.

## Window lifetime

The window continuation owns the active decoder, editing state and drawing
mapping. One admitted Open worker owns its path snapshot and candidate
decoder, leaving the window and keepalives responsive while VFS I/O is
pending. The worker publishes its complete result with release/acquire
ordering before notifying the window queue. Closing retires the managed
window before joining an admitted worker. An independent deadline
worker waits on a semaphore when idle and posts an event to the client's
ordered reply queue when a GIF frame is due. The event carries its
deadline so a stale wake cannot advance a replacement image. Playback
starts its next delay after the current frame commits. Joining the
deadline worker precedes release of its semaphore, signal and queue.
The viewer uses the existing managed-window protocol, lock events and
bounded bulk transport with the ordinary upload fallback. There are no
syscall or wrapper contract changes.
