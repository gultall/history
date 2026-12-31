# When the reviewer got it wrong

In M45a the independent reviewer found a reason to block the release. The FAT filesystem worker refused to delete a file while it had the file open for reading. What if the caller handed the delete operation its own read handle? The reviewer concluded the caller could block itself.

The correction turned on the word *open*.

An application could hold a handle for minutes. The worker that talked to the filesystem opened the underlying file only while servicing a read, then released it. Between reads the application still had a handle, but the worker had already closed the file.

The fixup tested deletion with an idle read handle. It succeeded. Trying to read through that handle afterward returned “no such file.”

The [next review](../snapshot/MILESTONE_REVIEW.md?plain=1#L13218-L13225) explicitly corrected the earlier interpretation. The original finding still led to clearer documentation and more tests for FAT32 and exFAT. The team left one limit on the evidence in writing. Nobody had forced the deletion to coincide with an active worker read.

[Original R45A-11 finding](../snapshot/MILESTONE_REVIEW.md?plain=1#L13360-L13380) · [Fixup and test cases](../snapshot/MILESTONE_HANDOFF.md?plain=1#L5839-L5857)

[All stories](README.md)
