# rust-cowsay for Gultall

The speech bubble renderer and animal substitution in this port are based
on [rust-cowsay 0.1.0](https://github.com/msmith491/rust-cowsay/tree/8e7ba8a652af6194855d0b2ffd6115d155662838)
by Matthew Smith, under the MIT license in this directory. Gultall compiles
the adapted renderer as freestanding Rust and supplies the command parser,
file access and standard streams through its native command runtime.

The port keeps the upstream bubble border and face substitution model.
It replaces the wrapping loop with a bounded pass over ASCII lines and
parses a single cowfile template before rendering. Cowfiles are data
and only the three documented placeholders expand. The bundled drawings
in this directory were made for Gultall.
