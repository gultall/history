Read the selected directory's regular, non-symlink .folder.jsonc manifest.
List shows the declared actions in order, marks the default, and reports
the folder's quarantine state. Execute takes exactly one of --name NAME
and --default before PATH. A missing action, a malformed manifest, or a
quarantine restriction is an error.

Commands use the selected folder as the working directory and run under
the caller's account. Absolute commands use VFS lookup. Bare commands name
a regular child of the folder. Arguments pass directly to the application,
including literal spaces and empty arguments. No shell expansion occurs.
The command waits for the child and returns its exit status.
