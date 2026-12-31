import sys

assert input() == "one"
assert sys.stdin.readline() == "two\n"
assert sys.stdin.read(2) == "th"
assert input() == "ree"
try:
    input()
except EOFError:
    pass
else:
    raise AssertionError("expected EOF")

# Terminal supplies one Ctrl-D. Redirected streams remain at EOF.
if sys.argv[1:]:
    assert sys.stdin.readline() == ""
    sys.stdin.close()
    try:
        input()
    except (ValueError, OSError):
        pass
    else:
        raise AssertionError("closed stdin accepted")
print("Mixed stdin OK")
