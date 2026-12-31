**Usage**

`expr [--] expression ...`

Pass each operand and operator as a separate argument. Quote shell
metacharacters such as `*`, `|`, and parentheses. From highest to lowest
precedence, the operators are:

- `:` matches a basic regular expression at the start of a string. It
  returns the first captured group if the expression has one, or the
  matched character count otherwise. A failed match returns an empty
  string or zero, respectively.
- `*`, `/`, and `%` multiply, divide, and take the remainder.
- `+` and `-` add and subtract signed integers.
- `=`, `!=`, `<`, `<=`, `>`, and `>=` compare two integers if both
  are numeric or compare their string values otherwise.
- `&` returns the left operand when both operands are true, or zero.
  `|` returns the left operand when it is true, or the right operand.

Use parentheses to override precedence. Status 0 means the result is
nonempty and nonzero, 1 means empty or zero, and larger values report an
error. Division by zero and signed integer overflow are errors.
