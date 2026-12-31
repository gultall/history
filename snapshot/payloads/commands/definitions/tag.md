Run `tag show TAG` to print the tag's UUID as 32 hexadecimal digits. Use
that UUID in `acl` rules.

The directly signed-in machine owner or Administrator can create a tag with `tag add TAG` and
retire one with `tag remove TAG`. Recreating a retired name assigns a
fresh UUID. Use `tag assign TAG USER` to add membership or
`tag unassign TAG USER` to remove it. Newly admitted file operations use
the updated membership once the command succeeds.

Exit status is 0 on success, 1 on operation failure and 2 on invalid
invocation.
