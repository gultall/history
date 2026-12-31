%{
#include <stdio.h>
#include <stdlib.h>
int yylex(void);
void yyerror(const char *message) { fprintf(stderr, "%s\n", message); }
%}
%token NUMBER
%left '+'
%left '*'
%%
input: expression '\n' { printf("%d\n", $1); };
expression: NUMBER
          | expression '+' expression { $$ = $1 + $3; }
          | expression '*' expression { $$ = $1 * $3; };
%%
int main(void) { return yyparse(); }
