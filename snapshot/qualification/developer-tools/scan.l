%option noyywrap noinput nounput never-interactive
%{
#include <stdlib.h>
#include "expr.tab.h"
extern int yylval;
%}
%%
[0-9]+  { yylval = atoi(yytext); return NUMBER; }
[ \t]+  ;
\n      { return '\n'; }
.       { return (unsigned char)yytext[0]; }
%%
