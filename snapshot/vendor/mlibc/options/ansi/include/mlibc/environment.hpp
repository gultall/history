#ifndef MLIBC_ENVIRONMENT_HPP
#define MLIBC_ENVIRONMENT_HPP

namespace mlibc {

int putenv(char *string);

#ifdef MLIBC_GULTALL
int initialize_hosted_environment(char **envp, bool secure, int (*adopt_descriptors)());
#endif

} // namespace mlibc

#endif // MLIBC_ENVIRONMENT_HPP
