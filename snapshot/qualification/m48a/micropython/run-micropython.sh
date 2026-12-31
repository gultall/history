export M48A_MPY=guest
man --plain micropython > mpy-manual || exit 1
micropython mpy_check.py 'two words' 48 || exit 2
echo 'print(6 * 8)' | micropython > mpy-out || exit 3
echo 48 > mpy-expected && cmp mpy-out mpy-expected || exit 4
echo 48 | micropython -c 'print(input())' > mpy-out || exit 5
cmp mpy-out mpy-expected || exit 6
micropython -c 'import sys; sys.exit(37)'
test "$?" -eq 37 || exit 7
micropython mpy_fail.py 2> mpy-err
test "$?" -eq 1 || exit 8
grep 'mpy_fail.py", line 2' mpy-err && grep 'ValueError: guest error' mpy-err || exit 9
micropython -X compile-only mpy_fail.py || exit 10
micropython -X heapsize=9223372036854775807M -c 'pass' && exit 11
echo '#!/bin/micropython' > micropython-direct && echo 'print(48)' >> micropython-direct || exit 14
acl edit micropython-direct --owner rwxm && ./micropython-direct > micropython-result || exit 15
echo 48 > micropython-expected && cmp micropython-result micropython-expected || exit 16
micropython mpy_stdin.py file < mpy_records || exit 17
cat mpy_records | micropython mpy_stdin.py pipe || exit 18
echo 'M48a MicroPython PASS'
