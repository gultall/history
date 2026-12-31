# One True Awk

Sources from [revision 72e9b56caddb4a6f8d1405315a5183c26b8650a4](https://github.com/onetrueawk/awk/tree/72e9b56caddb4a6f8d1405315a5183c26b8650a4)
(version 20261106), under the included [license](LICENSE). The upstream grammar
and program table generator build on the host. The resulting interpreter runs
against static mlibc, with the Gultall console adapter for interactive input.
Awk pipes and system() use the existing mlibc spawn implementations.
The append redirection uses the native atomic append handle, also used by tee.
Startup skips SIGFPE handler registration because hosted mlibc does not
implement sigaction, and the record reader propagates stream errors for main
input and getline.
