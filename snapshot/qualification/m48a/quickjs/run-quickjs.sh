export TMPDIR=/home/user
export M48A_JS=visible
man qjs > qjs-manual || exit 1
qjs --version || exit 2
qjs qjs-check.mjs 'two words' > qjs-output || exit 3
echo 42 > qjs-expected && cmp qjs-output qjs-expected || exit 4
echo 'print(6 * 7)' | qjs - > qjs-output && cmp qjs-output qjs-expected || exit 5
qjs -e 'Promise.resolve(42).then(console.log)' > qjs-output && cmp qjs-output qjs-expected || exit 6
qjs qjs-error.js 2> qjs-diagnostic && exit 7
grep 'qjs-error.js:2:' qjs-diagnostic || exit 8
qjs -m -e 'await new Promise(() => {})' 2> qjs-diagnostic && exit 9
grep 'no runnable jobs' qjs-diagnostic || exit 10
clang qjs-host.c -lquickjs -o qjs-host && ./qjs-host || exit 11
qjs -e 'function recurse(){ recurse() } recurse()' 2> qjs-diagnostic && exit 12
grep 'stack overflow' qjs-diagnostic || exit 13
echo '#!/bin/qjs' > qjs-direct && echo 'print(48)' >> qjs-direct || exit 14
acl edit qjs-direct --owner rwxm && ./qjs-direct > qjs-result || exit 15
echo 48 > qjs-expected && cmp qjs-result qjs-expected || exit 16
# Without static imports or exports, only the suffix enables top-level await.
echo 'if (scriptArgs[0] !== scriptArgs[1]) throw Error("path changed"); print(await Promise.resolve(91))' > Case.mjs || exit 17
echo 91 > qjs-expected || exit 18
qjs Case.mjs Case.mjs > qjs-result && cmp qjs-result qjs-expected || exit 19
mv Case.mjs Case.MJS && qjs Case.MJS Case.MJS > qjs-result && cmp qjs-result qjs-expected || exit 20
mv Case.MJS Case.mJs && qjs Case.mJs Case.mJs > qjs-result && cmp qjs-result qjs-expected || exit 21
mv Case.mJs Case.MJS.js || exit 22
qjs Case.MJS.js Case.MJS.js 2> qjs-diagnostic && exit 23
grep 'SyntaxError' qjs-diagnostic || exit 24
echo 'M48a QuickJS PASS'
