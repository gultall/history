sysdep_supported_options = {'posix': true}

native_sdk = include_directories('../../../../payloads/lib')
rtld_dso_sources += files('rtld_sysdeps.cpp', 'native_syscalls.c')
rtld_dso_args += ['-DMLIBC_GULTALL_SHARED_RTLD', '-ffreestanding']
if get_option('gultall_rtld_tests')
	rtld_dso_args += '-DMLIBC_GULTALL_RTLD_TESTS'
endif
libc_dso_args += ['-fstack-protector-strong']
rtld_include_dirs += [include_directories('include'), native_sdk]
libc_static_sources += files('entry.c')
libc_sources += files(
	'sysdeps.cpp',
	'native.c',
	'native_syscalls.c',
	'descriptors.c',
	'threads.cpp',
	'pthread_entry.S',
	'spawn.c',
	'../demo/entry.cpp',
	'compiler-rt/mulsc3.c',
	'compiler-rt/muldc3.c',
	'compiler-rt/mulxc3.c',
)
libc_include_dirs += [include_directories('include'), native_sdk]

if not no_headers
	install_headers('include/sys/gultall.h', subdir: 'sys')
	install_subdir('include/abi-bits', install_dir: get_option('includedir'), follow_symlinks: true)
endif

if not headers_only
	foreach name : ['crt1', 'Scrt1', 'crtbeginS', 'crtendS']
		custom_target(name,
			build_by_default: true,
			command: c_compiler.cmd_array() + ['-c', '-fPIC', '-fno-stack-protector',
				'-mno-red-zone', '-o', '@OUTPUT@', '@INPUT@'],
			input: name + '.S',
			output: name + '.o',
			install: true,
			install_dir: get_option('libdir')
		)
	endforeach
	custom_target('ncrt1',
		build_by_default: true,
		command: c_compiler.cmd_array() + ['-c', '-fPIE', '-ffreestanding',
			'-fno-stack-protector', '-mno-red-zone', '-I',
			meson.project_source_root() / '../../payloads/lib', '-o', '@OUTPUT@', '@INPUT@'],
		input: 'ncrt1.c',
		output: 'ncrt1.o',
		install: true,
		install_dir: get_option('libdir')
	)
	# The shared runtime owns its hidden image handle. Link the same
	# per-image fini object as shared applications and libraries.
	libc_dso_sources += files('crtbeginS.S', 'crtendS.S')
endif
