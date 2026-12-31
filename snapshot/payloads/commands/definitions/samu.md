Run `samu` in a directory containing build.ninja. Supply target names
to select outputs, `-f path` to choose a build file or `-v` to print
commands. Recipes use /bin/shell and run one job at a time.

To rebuild Samurai from its installed sources in a writable directory,
run `samu -f /usr/share/samurai/rebuild.ninja` and then
`./samu-rebuilt --version`.

License and attribution in `/usr/share/licenses/developer/samurai`.
