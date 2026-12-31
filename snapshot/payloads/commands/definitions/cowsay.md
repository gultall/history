Pass message words as arguments or supply text through standard input.
Press Ctrl+D to end input from the console.
The bubble wraps at 40 columns by default. Use -W to select a positive
width or -n to preserve line breaks and spacing. Tabs expand to
eight-column stops. Output uses printable ASCII and newlines.

Use -l to list available animals and -f NAME to select one. Names can end
in .cow. Names search the colon-separated directories in COWPATH first
and then /usr/share/cowsay/cows. Empty path components and missing
directories are skipped. A name containing a slash goes directly to the
specified file. Listing shows regular .cow entries in directory order.
Use -e and -T to set two ASCII characters each for eyes and tongue.

### Create an animal

Save the following as otter.cow with Editor or cat, then run
cowsay -f ./otter.cow -e "^^" "Found a pebble".

    $the_cow = <<EOC;
     $thoughts  / $eyes \\
        (  .  )
         $tongue
    EOC

Double every literal backslash in the drawing in the file. Cowfiles use
a single $the_cow here-document with a bare or double-quoted delimiter.
Blank lines and # comments may surround the document. The art can contain
$eyes, $tongue, and $thoughts, optionally with braces around the name.
Escape a literal backslash, dollar sign, at sign, or double quote with a
backslash. Perl statements and unrecognized placeholders report an
unsupported or malformed cowfile error.

Status 0 indicates success, 1 indicates an input, cowfile, or output
failure, and 2 indicates invalid options or operands. Diagnostics go to
standard error.
