# sbase sed and expr

Sources from [sbase revision c546c3a5724c81cee9a11d816a38ccdf17472129](https://git.suckless.org/sbase/commit/c546c3a5724c81cee9a11d816a38ccdf17472129.html).
The selected sources, upstream manuals, [MIT license](LICENSE), and
[component notices](NOTICE) are included.
The sed port reads interactive Terminal input through the shared byte adapter
and checks active two-address ranges against their closing address before
rechecking the opening address.
The expr port checks intermediate arithmetic for overflow, handles numeric
results in subsequent operations, and validates expression syntax before
accessing operands.
