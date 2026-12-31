The default input is stdin. Each manifest line contains a 64-digit hexadecimal digest, two ASCII spaces, and the exact filename. Check mode also accepts a single ASCII whitespace separator. Two consecutive spaces after the digest always form the separator. Further spaces, tabs, and other filename bytes are preserved.

A line feed ends a manifest record. Generating a record for a filename containing a line feed reports an error. Use `-b` to obtain just the digest for such a file. Status mode requires check mode. Manifest entries cannot reuse stdin when stdin supplies the manifest.

Adapted from Toybox 0.8.12. See the Toybox license shipped with Gultall.
