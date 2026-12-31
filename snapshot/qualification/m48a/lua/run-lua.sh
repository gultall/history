export TMPDIR=/home/user
export M48A_TEST=visible
man lua > lua-manual && man luac > luac-manual || exit 1
clang -fPIC -shared lua-module.c -o example.so || exit 2
luac -o lua-check.luac lua-check.lua || exit 3
lua lua-check.luac 'two words' || exit 4
echo 'print(48)' | lua - > lua-pipe-output || exit 5
echo 48 > lua-expected && cmp lua-pipe-output lua-expected || exit 6
clang lua-host.c -llua -o lua-host && ./lua-host || exit 7
echo '#!/bin/lua' > executable.lua && echo 'print(arg[1])' >> executable.lua || exit 8
acl edit executable.lua --owner rwxm && ./executable.lua 48 > lua-direct || exit 9
cmp lua-direct lua-expected || exit 10
echo 'M48a Lua PASS'
