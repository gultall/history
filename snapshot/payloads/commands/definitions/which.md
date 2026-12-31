Checks native ELF and shebang prefixes with ordinary VFS access. Spawn validates the complete image. Paths containing slash are probed directly. An empty PATH component means the current working directory.

Adapted from Toybox 0.8.12. See the Toybox license shipped with Gultall.
