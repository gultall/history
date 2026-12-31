**Usage**

`seq [-w] [-s SEPARATOR] [FIRST [STEP]] LAST`

FIRST and STEP default to 1. Use a negative STEP for descending sequences. Numeric operands may have a fractional part or decimal exponent. Values are exact within a shared signed 64-bit decimal unit with up to 18 fractional places. Out-of-range inputs return an error. Use `-w` for equal-width zero padding and `-s` to set the separator between values. A nonempty sequence ends with a newline.
