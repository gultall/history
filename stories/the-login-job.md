# Could you run one job at login?

The login service worked. Its configuration file said when it should start, which permissions it should receive, and what to do if it exited. The system did exactly what the file said.

During M38c, a question came up in review. What if you wanted a program to run once at login, with no special privileges?

The parser rejected it. For a login event, the only acceptable answer was the one already in the file, a broker that restarted whenever it exited. Even if the parser had accepted a different answer, the code that launched the process still chose its privileges.

The [finding](../snapshot/MILESTONE_REVIEW.md?plain=1#L21640-L21644) records the founder’s direction during review. The [handoff](../snapshot/MILESTONE_HANDOFF.md?plain=1#L10803-L10813) gave the next agent a practical demonstration to perform.

1. Start the broker and an ordinary job at login. Check which permissions each actually receives.
2. Let the ordinary job exit.
3. Change its restart policy in the configuration file. Keep the kernel, service manager and test program identical.
4. Let it exit again. Does it come back?

The [test record](../snapshot/qualification/evidence/m38c/fixup/README.md?plain=1#L20) shows both behaviors with the same binaries. Logging out stopped further launches. The next reviewer found [another lifetime problem](../snapshot/MILESTONE_REVIEW.md?plain=1#L21556-L21558) in the compositor.

[All stories](README.md)
