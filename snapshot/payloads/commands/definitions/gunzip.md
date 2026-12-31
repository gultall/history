**Usage**

`gunzip [-cdkt] [-1..-9] [file ...]`

Use gzip to compress and gunzip or gzip -d to decompress. With no paths or with -, use standard input and output. -c sends output to standard output and leaves input files in place. -t validates gzip framing and checksums without writing output. -1 to -9 select the compression level. Concatenated gzip members are decoded in order.

With named files, compression appends .gz and decompression removes it. An existing output path causes an error. Input files are removed only after a successful output unless -k is given. Named conversion preserves the source file's native access ACL on backends that support native ACLs and fails without removing the input when the caller does not own the source file. The file-replacement mode accepts regular files, with no final symbolic link. This port uses zlib.
