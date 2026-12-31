/* See LICENSE file for copyright and license details. */
#include <limits.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "utf.h"
#include "util.h"

/* tokens, one-character operators represent themselves */
enum {
	VAL = CHAR_MAX + 1, GE, LE, NE
};

struct val {
	char *str;
	long long num;
	bool allocated;
};

static void
tonum(struct val *v)
{
	const char *errstr;
	long long d;

	/* check if val is the result of an earlier calculation */
	if (!v->str)
		return;

	d = strtonum(v->str, LLONG_MIN, LLONG_MAX, &errstr);
	if (errstr)
		enprintf(2, "error: expected integer, got %s\n", v->str);
	v->num = d;
}

static void
ezero(struct val *v)
{
	if (v->num != 0)
		return;
	enprintf(2, "division by zero\n");
}

static const char *
text(const struct val *v, char buffer[32])
{
	if (v->str)
		return v->str;
	snprintf(buffer, 32, "%lld", v->num);
	return buffer;
}

static bool
truth(const struct val *v)
{
	const char *error;
	if (!v->str)
		return v->num != 0;
	if (!*v->str)
		return false;
	long long number = strtonum(v->str, LLONG_MIN, LLONG_MAX, &error);
	return error || number != 0;
}

static int
valcmp(const struct val *a, const struct val *b)
{
	char a_buffer[32], b_buffer[32];
	const char *a_text = text(a, a_buffer), *b_text = text(b, b_buffer);
	const char *a_error, *b_error;
	long long x = strtonum(a_text, LLONG_MIN, LLONG_MAX, &a_error);
	long long y = strtonum(b_text, LLONG_MIN, LLONG_MAX, &b_error);
	return a_error || b_error ? strcmp(a_text, b_text) : (x > y) - (x < y);
}

static void
match(const struct val *vstr, const struct val *vregx, struct val *ret)
{
	regex_t re;
	regmatch_t matches[2];
	char lhs[32], rhs[32];
	const char *str = text(vstr, lhs), *regx = text(vregx, rhs);

	enregcomp(2, &re, regx, 0);
	int result = regexec(&re, str, 2, matches, 0);
	size_t groups = re.re_nsub;
	regfree(&re);
	if (result && result != REG_NOMATCH)
		enprintf(2, "regular expression matching failed\n");
	if (result || matches[0].rm_so != 0) {
		ret->str = groups ? "" : NULL;
	} else if (groups) {
		if (matches[1].rm_so < 0) {
			ret->str = "";
		} else {
			ret->str = enstrndup(2, str + matches[1].rm_so, matches[1].rm_eo - matches[1].rm_so);
			ret->allocated = true;
		}
	} else {
		ret->num = utfnlen(str, matches[0].rm_eo);
	}
}

static void
doop(int op, struct val *valhead, struct val **values)
{
	struct val *valp = *values;
	struct val ret = {0}, *a, *b;
	bool overflow = false;

	if (op == '(' || valp - valhead < 2)
		enprintf(2, "syntax error: missing expression or extra operator\n");
	a = valp - 2;
	b = valp - 1;

	switch (op) {
	case '|':
		ret = truth(a) ? *a : *b;
		break;
	case '&':
		if (truth(a) && truth(b))
			ret = *a;
		break;

	case '=': ret.num = (valcmp(a, b) == 0); break;
	case '>': ret.num = (valcmp(a, b) >  0); break;
	case GE : ret.num = (valcmp(a, b) >= 0); break;
	case '<': ret.num = (valcmp(a, b) <  0); break;
	case LE : ret.num = (valcmp(a, b) <= 0); break;
	case NE : ret.num = (valcmp(a, b) != 0); break;

	case '+': case '-': case '*': case '/': case '%':
		tonum(a);
		tonum(b);
		switch (op) {
		case '+': overflow = __builtin_add_overflow(a->num, b->num, &ret.num); break;
		case '-': overflow = __builtin_sub_overflow(a->num, b->num, &ret.num); break;
		case '*': overflow = __builtin_mul_overflow(a->num, b->num, &ret.num); break;
		default:
			ezero(b);
			overflow = a->num == LLONG_MIN && b->num == -1;
			if (!overflow)
				ret.num = op == '/' ? a->num / b->num : a->num % b->num;
			break;
		}
		if (overflow)
			enprintf(2, "integer overflow\n");
		break;

	case ':': match(a, b, &ret); break;
	}

	if (a->allocated && a->str != ret.str)
		free(a->str);
	if (b->allocated && b->str != ret.str)
		free(b->str);
	*(*values -= 2) = ret;
	++*values;
}

static int
lex(char *s)
{
	int type = VAL;
	char *ops = "|&=><+-*/%():";

	if (s[0] && strchr(ops, s[0]) && !s[1]) {
		/* one-char operand */
		type = s[0];
	} else if (s[0] && strchr("><!", s[0]) && s[1] == '=' && !s[2]) {
		/* two-char operand */
		type = (s[0] == '>') ? GE : (s[0] == '<') ? LE : NE;
	}

	return type;
}

static int
parse(char *expr[], int numexpr)
{
	struct val *valhead, *valp;
	int *ophead, *opp, type;
	bool expect_value = true;
	char prec[] = {
		[ 0 ] = 0, [VAL] = 0, ['('] = 0, [')'] = 0,
		['|'] = 1,
		['&'] = 2,
		['='] = 3, ['>'] = 3, [GE] = 3, ['<'] = 3, [LE] = 3, [NE] = 3,
		['+'] = 4, ['-'] = 4,
		['*'] = 5, ['/'] = 5, ['%'] = 5,
		[':'] = 6,
	};

	valp = valhead = enreallocarray(3, NULL, numexpr, sizeof(*valp));
	opp = ophead = enreallocarray(3, NULL, numexpr, sizeof(*opp));
	for (; *expr; expr++) {
		switch ((type = lex(*expr))) {
		case VAL:
			/* treatment of *expr is not known until
			 * doop(); treat as a string for now */
			if (!expect_value)
				enprintf(2, "syntax error: extra expression\n");
			*valp++ = (struct val){.str = *expr};
			expect_value = false;
			break;
		case '(':
			if (!expect_value)
				enprintf(2, "syntax error: extra opening parenthesis\n");
			*opp++ = type;
			break;
		case ')':
			if (expect_value)
				enprintf(2, "syntax error: empty ( )\n");
			while (opp > ophead && opp[-1] != '(')
				doop(*--opp, valhead, &valp);
			if (opp == ophead)
				enprintf(2, "syntax error: extra )\n");
			opp--;
			break;
		default: /* operator */
			if (expect_value)
				enprintf(2, "syntax error: extra operator\n");
			while (opp > ophead && prec[opp[-1]] >= prec[type])
				doop(*--opp, valhead, &valp);
			*opp++ = type;
			expect_value = true;
			break;
		}
	}
	if (expect_value)
		enprintf(2, "syntax error: expected expression\n");
	while (opp > ophead)
		doop(*--opp, valhead, &valp);
	if (valp == valhead)
		enprintf(2, "syntax error: missing expression\n");
	if (--valp > valhead)
		enprintf(2, "syntax error: extra expression\n");

	if (valp->str)
		puts(valp->str);
	else
		printf("%lld\n", valp->num);

	bool result = truth(valp);
	if (valp->allocated)
		free(valp->str);
	free(valhead);
	free(ophead);
	return result;
}

int
main(int argc, char *argv[])
{
	int ret;

	argv0 = *argv++;
	argc--;
	if (argc && !strcmp(*argv, "--")) {
		argv++;
		argc--;
	}
	if (!argc)
		enprintf(2, "missing expression\n");

	ret = !parse(argv, argc);

	if (fshut(stdout, "<stdout>"))
		ret = 3;

	return ret;
}
