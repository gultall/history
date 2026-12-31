set(CMAKE_SYSTEM_NAME Gultall)
set(CMAKE_SYSTEM_PROCESSOR x86_64)
list(PREPEND CMAKE_MODULE_PATH "${CMAKE_CURRENT_LIST_DIR}")
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)
list(APPEND CMAKE_TRY_COMPILE_PLATFORM_VARIABLES
    GULTALL_MLIBC_SYSROOT GULTALL_LLVM_RUNTIMES GULTALL_LLVM_BUILTINS)

# The existing host Clang knows the underlying SysV ELF ABI. The compiler
# built from the patched sources also recognizes the Gultall OS triple.
set(CMAKE_C_COMPILER clang)
set(CMAKE_CXX_COMPILER clang++)
set(CMAKE_ASM_COMPILER clang)
set(CMAKE_C_COMPILER_TARGET x86_64-none-elf)
set(CMAKE_CXX_COMPILER_TARGET x86_64-none-elf)
set(CMAKE_ASM_COMPILER_TARGET x86_64-none-elf)
set(CMAKE_AR llvm-ar)
set(CMAKE_RANLIB llvm-ranlib)
set(CMAKE_SYSROOT "${GULTALL_MLIBC_SYSROOT}")

set(abi_flags "-D_GNU_SOURCE -D__gultall__ -mno-red-zone -fno-direct-access-external-data")
set(CMAKE_C_FLAGS_INIT "${abi_flags} -isystem \"${CMAKE_SYSROOT}/include\"")
set(CMAKE_CXX_FLAGS_INIT "${CMAKE_C_FLAGS_INIT}")
set(CMAKE_EXE_LINKER_FLAGS_INIT
    "-fuse-ld=lld -nostdlib -Wl,-pie,-Bdynamic,-z,relro,-z,now,--dynamic-linker=/lib/ld.so,-z,stack-size=8388608 \"${CMAKE_SYSROOT}/lib/Scrt1.o\" \"${CMAKE_SYSROOT}/lib/crtbeginS.o\"")
set(CMAKE_C_STANDARD_LIBRARIES
    "\"${CMAKE_SYSROOT}/lib/libc.so\" \"${CMAKE_SYSROOT}/lib/crtendS.o\"" CACHE STRING "")
set(CMAKE_CXX_STANDARD_LIBRARIES "${CMAKE_C_STANDARD_LIBRARIES}" CACHE STRING "")
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

if(GULTALL_LLVM_RUNTIMES)
    string(PREPEND CMAKE_CXX_FLAGS_INIT
           "-nostdinc++ -isystem \"${GULTALL_LLVM_RUNTIMES}/include/c++/v1\" ")
    set(CMAKE_CXX_STANDARD_LIBRARIES
        "\"${GULTALL_LLVM_RUNTIMES}/lib/libc++.a\" \"${GULTALL_LLVM_RUNTIMES}/lib/libunwind.a\" \"${GULTALL_LLVM_BUILTINS}\" ${CMAKE_C_STANDARD_LIBRARIES}"
        CACHE STRING "" FORCE)
else()
    # Bootstrapping compiler-rt and libc++ only needs target objects and
    # headers. Building the tools uses the real hosted linker probe.
    set(CMAKE_TRY_COMPILE_TARGET_TYPE STATIC_LIBRARY)
endif()
