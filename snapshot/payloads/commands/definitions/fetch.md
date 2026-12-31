Print the running Gultall release, kernel build version, uptime, processor,
online logical CPU count, architecture, physical memory summary, hardware model, and firmware version. A physical
core count appears when the kernel can identify the complete topology. Memory
use is allocator-managed total memory minus immediately free memory.

Terminal output includes Gultall artwork when the window has room. Output
redirected to a file or pipe contains the plain summary. Unavailable runtime
values are identified individually. A successful write returns status zero
even with unavailable fields. An output error returns status 1. Arguments
are rejected with status 2.
