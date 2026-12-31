**Usage**

`touch [-amch] [-r REFERENCE] FILE...`

Set the access and modification times to the current time or use `-r` to copy the corresponding times from REFERENCE. Select access time with `-a` or modification time with `-m`. By default, a missing file is created and symbolic links are followed, including when the referent needs to be created. Use `-c` to skip missing files and `-h` to update a link itself. The operand `-` updates the file bound to standard output. Filesystem permissions and timestamp support apply.
