# SHELL-005 — Show the signed-in username in the shell prompt

**Resolved during independent [M46f](../../milestones/46/46f.md) review at 87e8d5f0.**

Verified the documented `{user}` marker and shipped default. The KVM
Terminal checks in `build/r46f/accept/shell` matched account names for
user and bob in /tmp after separate sign-ins. Custom styling, adjacent
markers, escaped braces, omission of the marker and cursor editing passed.

## Original report

The [default prompt](../../config/shell.jsonc) shows the system name and
working directory. Two accounts in the same directory see identical prompts.
The [prompt renderer](../../payloads/shell/prompt.rs) supports `{cwd}` but
has no marker for the signed-in account. Users would have to hardcode a name
that can become stale.

## Closure criteria

- Add a marker such as `{user}` to the `shell.jsonc` prompt segment syntax.
  Expand it to the logged-in user's account name. Include the marker in
  the shipped default and document it in the [configuration guide](../../config/README.md).
- Sign in as two different users in turn and verify that the default prompt
  shows the correct name in the same directory. Check a custom prompt with
  the marker beside `{cwd}`, then one without it. Preserve literal brace
  escaping, styling and cursor placement during editing.
