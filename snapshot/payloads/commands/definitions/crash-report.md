Run `crash-report ./lanterns` to locate the latest matching crash from
your current login. Recent personal events become available after the
crash daemon saves them. The desktop also displays an Application error
notice. Choose More details to see the fault and available source location.
The scrollable panel includes the faulting thread’s registers, exception
code and, for page faults, the memory address. These extra values are
available in the desktop notice and stay out of the shared disk log.
Close or Escape dismisses the notice without removing the record.

Only Administrator can read the system-wide history, including earlier
logins. The personal view covers up to 64 recent signed-in faults.
Keep the original binary built with `clang -g -O0` until after reading
the report. Rebuilding
or stripping the binary can change its SHA-256 digest.

The report identifies the process and thread and looks up the relocated
instruction in the matching ELF's debug information. For a fault in a
shared library or interpreter, pass that module's exact file instead.
The history keeps the main executable digest and records a separate
module digest and relocation slide when available. A stripped file,
a missing module identity or an older record without a load address
can prevent source lookup.

License and attribution in `/usr/share/licenses/llvm/llvm.txt`.
