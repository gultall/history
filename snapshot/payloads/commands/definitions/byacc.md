Run `byacc -d -b expr expr.y` to generate expr.tab.c and the token
header expr.tab.h. Include that header in the scanner. Supply yylex
and yyerror when linking the parser. The name `yacc` selects the
same Berkeley Yacc port.

License and attribution in `/usr/share/licenses/developer/byacc`.
