**Usage**

`cut -b LIST [FILE...]`
`cut -c LIST [FILE...]`
`cut -f LIST [-d DELIMITER] [-s] [FILE...]`

Select bytes with `-b`, UTF-8 characters with `-c`, or fields with `-f`. LIST contains one-based positions and inclusive ranges such as `1,4-6,9-`. Ranges are sorted and overlapping positions are emitted once. Fields are split on a tab by default or on the single byte supplied to `-d`. Lines without that delimiter are copied unless `-s` is set. With no files or with `-`, read standard input.
