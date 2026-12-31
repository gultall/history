# M47b PDF Viewer

Use **Menu → Programs → PDF Viewer**, double-click a PDF in File Manager,
or run `pdf-viewer [--] [PATH]`. The desktop launcher advertises
`application/pdf` and the case-insensitive PDF suffix. Existing user
association overrides still win. The shared picker filters for PDFs and
allows All Files. See the [command manual](../payloads/commands/definitions/pdf_viewer.md).

## Reading and scrolling

The toolbar groups zoom out and zoom in on the left. Reader View and
Page View on the right share their state with the View menu. Reader View
is the default. It fits the page width and scrolls continuously. Page View
(Alt+equals) fits a single page. After manual zoom, choosing the active
mode again restores automatic fitting. Page Up, Page Down, Home, End and
Go to Page work in either mode.

The [scroll controller](../payloads/pdf_viewer/scroll.rs) tracks a strip
of viewport-sized frames in screen coordinates. It requests additional
slices on demand, including adjacent pages separated by ten pixels.
Partially overlapping slices share the same page origin. The page nearest
the viewport center determines the status line and navigation position.
The viewer discards frames more than one viewport beyond the visible area.
A failed extension stops scrolling and leaves the rendered frames readable.

For a viewport height of H pixels, Up and Down move H / 10 pixels
and each discrete wheel notch moves H raised to the power 2/3. These
match the measured adjustments of Xreader 4.6.9. The viewer accumulates
fractional pixels between steps. At 388 pixels high the steps are 38.8
and 53.2 pixels, respectively. Manual zoom changes the amount of document
covered by a step. In Page View, when the current page fits vertically,
these inputs turn a page instead. When zoomed beyond that size they
stop at the page edges. Dragging allows smaller adjustments. Animation
uses elapsed monotonic time with quadratic ease-out over a nominal
170 ms segment. Updates target 60 Hz. A missing slice can pause motion
until the worker supplies it. When only the page pixels move, the viewer
patches the central strip including both incoming and outgoing page widths.
Changing pages, opening menus or resizing triggers a full repaint.

After painting, idle time can prepare the next and previous viewport.
Each of these two slots holds at most 2,097,152 pixels (8 MiB). Larger
viewports use demand rendering. Page turns can also retain the frame just
left for reverse navigation. The cache belongs to the open document and
is cleared on successful replacement. A hit still checks the file revision.
Failure to prefetch stops speculation silently. Explicit navigation retries
the request and reports any error. When idle the window blocks on events.

## Document and page ownership

The native UI uses the existing desktop protocol, shared menu, About box,
buttons and file dialogs. Each window starts one worker lazily and reuses
it for disk and renderer waits. When launched with a path, the viewer
starts rendering during the window handshake and font initialization.
A different negotiated size schedules a replacement frame. A futex parks
the worker between requests.
Foreground work takes priority over further speculation. An in-flight
prefetch can finish before the next interactive request runs. Navigation
and Open remain available during prefetch. The window disconnects before
signaling shutdown and joining the worker. There is no render timeout,
so a stalled decoder can delay navigation and process exit.

Open requests regular-file read and metadata access as the signed-in
caller. The UI pins that handle for the document lifetime. A replacement
candidate opens a new handle, even for a repeated path. The worker can
reuse the current session if the two live native handles have identical
filesystem, inode and revision values. Otherwise it renders through a
new session before replacing the active document. The worker returns
the original document on failure. Only a complete
frame can replace the display. A failed Open leaves the previous document
available. A release/acquire state word transfers ownership of the request and
reply slots. Shutdown prevents a late result from restarting work.

The worker spawns one `/usr/libexec/pdf-render` process per document with
two directional pipes and the file on fd 3. It receives no pathname or
desktop grants and runs as the same account without an additional sandbox.
The [private protocol](../payloads/pdf_viewer/protocol.rs) sends the file
length once. Requests specify page, zoom, viewport and pan. Replies give
the page count, dimensions in points and opaque BGRX pixels for the visible
rectangle. Both ends handle short transfers. After a failed request the UI
drops the pipes and can start a fresh helper on the pinned handle.

The helper maps the file read-only and private. Gultall captures pages
on first access. The worker checks native content revisions before and
after rendering so an in-place change requires reopening. Replacing the
path leaves the original handle open. A backend without private mappings
requires one input buffer in the helper. Where revisions are unavailable
the viewer cannot detect concurrent edits. There are no temporary files,
persistent caches or kernel changes.

## Scope and cost

Hayro 0.10 uses bundled fallback fonts and CMaps. The helper reuses a
parsed document and validates each visited page once per parser lifetime.
Hayro retains joined page content streams. Each unique page contributes
its decoded byte length to an 8 MiB retention budget. The helper releases
the parser after a render that exceeds the budget or on failure. Large
pages can still render. This budget excludes document metadata and
temporary decoding storage. The separate tile cache survives parser
recycling. At scaled page widths up to 2048 pixels the renderer combines
columns into full-width bands up to 512 pixels tall. This avoids repeating
page interpretation per column and bounds each raster to 4 MiB.
Wider pages use intersecting 512 × 512 tiles. The per-document
16 MiB cache charges pixel storage and tile metadata rounded up to 4 KiB.
Manual zoom ranges from 10% to 400%. Fit follows the window size and can
fall outside that range. If a step cannot move in the requested direction,
the corresponding toolbar button, menu item and shortcut are disabled.
The viewer compares the exact scale before rounding for the status line.

File size must fit the address space and scaled dimensions must fit
32-bit pixel coordinates. Memory also depends on touched file pages,
decoder working storage, decompressed objects and viewport buffers in
both processes. Opening another file can temporarily keep two sessions
alive. The tile budget does not bound total memory or CPU time.

Password prompts, scripts, interactive forms and document editing are
outside the viewer. Invalid headers, missing final EOF markers, rejected
PDFs, missing pages and unsupported sizes produce errors. Before caching a
parsed page, the helper resolves and decodes each content stream separately.
This prevents Hayro from silently dropping failed members of a contents
array. Absent or null contents and empty arrays are valid blank pages.
The helper checks for skipped filters and verifies a leading FlateDecode
stream with zlib-rs because Hayro can return partial data on corrupt input.
The check uses a fixed scratch buffer. Later stages of filter chains rely on
Hayro’s own decoder. Hayro tolerates
some damaged files and may omit unsupported drawing operations or substitute
fonts. This viewer is unsuitable for validating PDF conformance.

## Build and demonstration

The locked Cargo workspace in `payloads/pdf_render` targets Gultall std
and mlibc. It links at 16 MiB to avoid the task data and startup stack
reservations at 6 and 8 MiB. Other hosted applications retain the previous
default base. The image includes upstream notices at
`/usr/share/licenses/pdf-render/NOTICES`. The three-page original guide
uses Noto Sans subsets, the project's Granite Lake wallpaper and vector
curves. The system includes the Noto Sans OFL notice.

```sh
just test-pdf
just build-system
python3 tools/qualify_m47b.py build/gultall-system.img build/pdf-check --accel kvm
```

The driver uses a disposable copy, checks the splash, opens the guide
through File Manager and compares the fitted 310 × 388 page area against
Poppler at 144 dpi reduced with a box filter. Each RGB channel must have a
mean absolute difference below 7 on a 0–255 scale. It exercises jump,
previous and next, zoom, scrolling, fit, the Programs entry, the shared
picker and recovery after invalid, truncated and ACL-denied inputs. It
also checks the release in `fetch` and `/sys/summary`. The driver adds a
sparse 65 MiB PDF to the disposable data partition. Its 9000 × 11250 point
page would occupy 405 million pixels at 144 dpi. The driver checks colored
regions at fit, 100%, after scrolling and after restoring fit. It also checks
wheel navigation to a landscape page and back, a burst of wheel events,
the continuous page gap, both mode controls and all toolbar actions.
It compares exact translated pixels after wheel and arrow input at
automatic width and at 100% zoom, then verifies reverse movement.
It checks that a damaged neighbor stays silent until requested and exercises
document replacement and repeated page turns. The
driver tries single and mixed arrays with a corrupt stream while viewing
guide page 2 and verifies the error, retained page and navigation to page 1.
A 50 × 60 point page and the large page exercise the upper and lower zoom
limits through both the toolbar and View menu. Only the
original guide ships in the system image.

To repeat manually, open the guide from `/usr/share/documents`, jump
to page 3 and compare the curves to the reference. Zoom to 100%, scroll
and select Page View. In Terminal run
`head -n 2 /usr/share/documents/Guide.pdf > ~/damaged.pdf`. Open the
truncated copy with Ctrl+O. Dismiss the error, turn back to page 2
and verify the table is still readable.
