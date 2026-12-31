%name Quantity
%token_type {int}
%extra_argument {int *result}
%type value {int}
input ::= value(N). { *result = N; }
value(N) ::= NUMBER(A) DOZEN. { N = A * 12; }
