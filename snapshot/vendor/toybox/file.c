/* Adapted from Toybox 0.8.12 toys/posix/file.c and lib/elf.c.
 *
 * Copyright 2016 The Android Open Source Project
 * Copyright 2023 Rob Landley <rob@landley.net> (ELF helpers)
 * Copyright 2006 Rob Landley <rob@landley.net> (UTF-8 and tar helpers)
 *
 * See vendor/toybox/LICENSE.
 */
#include "gultall.h"
#include <stdarg.h>

#define ARRAY_LEN(array) (sizeof(array) / sizeof(*(array)))

static char toybuf[4096];
static int status;

static void xputc(char c) {
    put(&c, 1);
}

static void xputs(const char *s) {
    text(s);
    xputc('\n');
}

static void print_string(const char *s, size_t limit) {
    size_t n = 0;
    while (n < limit && s[n]) ++n;
    put(s, n);
}

// The conversions used by the pinned classifier. Strings with a precision
// are counted so ELF data need not have a terminating NUL.
__attribute__((format(printf, 1, 2)))
static void file_printf(const char *format, ...) {
    va_list args;
    va_start(args, format);
    while (*format) {
        if (*format != '%') {
            xputc(*format++);
            continue;
        }
        ++format;
        while (*format >= '0' && *format <= '9') ++format;
        size_t limit = SIZE_MAX;
        if (*format == '.') {
            ++format;
            if (*format == '*') {
                limit = (size_t)va_arg(args, int);
                ++format;
            } else {
                limit = 0;
                while (*format >= '0' && *format <= '9')
                    limit = 10 * limit + (size_t)(*format++ - '0');
            }
        }
        bool wide = *format == 'l';
        if (wide) ++format;
        switch (*format++) {
        case 's':
            print_string(va_arg(args, const char *), limit);
            break;
        case 'c':
            xputc((char)va_arg(args, int));
            break;
        case 'd': {
            int value = va_arg(args, int);
            if (value < 0) xputc('-');
            number(value < 0 ? (uint64_t)-(int64_t)value : (uint64_t)value);
            break;
        }
        case 'u':
            number(wide ? va_arg(args, unsigned long) : va_arg(args, unsigned));
            break;
        case 'x': {
            unsigned value = va_arg(args, unsigned);
            const char *digits = "0123456789abcdef";
            xputc(digits[(value >> 4) & 15]);
            xputc(digits[value & 15]);
            break;
        }
        }
    }
    va_end(args);
}

static uint64_t peek_be(const void *data, unsigned size) {
    const unsigned char *p = data;
    uint64_t value = 0;
    while (size--) value = (value << 8) | *p++;
    return value;
}

static uint64_t peek_le(const void *data, unsigned size) {
    const unsigned char *p = data;
    uint64_t value = 0;
    while (size) value = (value << 8) | p[--size];
    return value;
}

static int smemcmp(const void *left, const void *right, size_t n) {
    const unsigned char *a = left, *b = right;
    for (size_t i = 0; i < n; ++i)
        if (a[i] != b[i]) return a[i] - b[i];
    return 0;
}

static bool strstart(char **s, const char *prefix) {
    size_t n = user_strlen(prefix);
    if (smemcmp(*s, prefix, n)) return false;
    *s += n;
    return true;
}

static bool isdigit(char c) {
    return c >= '0' && c <= '9';
}

static bool isprint(unsigned char c) {
    return c >= 32 && c < 127;
}

static bool isspace(unsigned char c) {
    return ascii_space(c);
}

static unsigned decimal_prefix(const char **s) {
    unsigned result = 0;
    while (isdigit(**s)) result = result * 10 + (unsigned)(*(*s)++ - '0');
    return result;
}

static bool pdf_version(const char *s, int *major, unsigned *minor) {
    if (smemcmp(s, "%PDF-", 5)) return false;
    s += 5;
    if (!isdigit(*s)) return false;
    *major = -(int)(decimal_prefix(&s) & INT32_MAX);
    if (*s++ != '.' || !isdigit(*s)) return false;
    *minor = decimal_prefix(&s);
    return true;
}

static bool is_tar_header(const char *s) {
    if (s[257] && smemcmp("ustar", s+257, 5)) return false;
    if (s[148] != '0' && s[148] != ' ') return false;
    unsigned expected = 0, checksum = 8 * ' ';
    for (unsigned i = 148; i < 156; ++i) {
        if (!expected && s[i] == ' ') continue;
        if (s[i] < '0' || s[i] > '7') break;
        expected = 8 * expected + (unsigned)(s[i] - '0');
    }
    for (unsigned i = 0; i < 500; i += i == 147 ? 9 : 1) checksum += (unsigned char)s[i];
    return expected && expected == checksum;
}

static int64_t read_prefix(gultall_posix_file *file, char *dst, size_t capacity) {
    size_t count = 0;
    while (count < capacity) {
        int64_t n = file ? gultall_posix_read(file, dst + count, capacity - count)
                         : command_stdin(dst + count, capacity - count);
        if (n < 0) return n;
        if (!n) break;
        count += (size_t)n;
    }
    return (int64_t)count;
}

static int utf8towc(unsigned *wc, char *str, unsigned len)
{
  unsigned result, mask, first;
  char *s, c;

  // fast path ASCII
  if (len && (unsigned char)*str<128) return !!(*wc = (unsigned char)*str);

  result = first = (unsigned char)*(s = str++);
  if (result<0xc2 || result>0xf4) return -1;
  for (mask = 6; (first&0xc0)==0xc0; mask += 5, first <<= 1) {
    if (!--len) return -2;
    if (((c = *(str++))&0xc0) != 0x80) return -1;
    result = (result<<6)|(c&0x3f);
  }
  result &= (1<<mask)-1;
  c = str-s;

  // Avoid overlong encodings
  if (result<(unsigned []){0x80,0x800,0x10000}[c-2]) return -1;

  // Limit unicode so it can't encode anything UTF-16 can't.
  if (result>0x10ffff || (result>=0xd800 && result<=0xdfff)) return -1;
  *wc = result;

  return str-s;
}

static void print_elf_arch(int type)
{
  // Values from include/linux/elf-em.h (plus arch/*/include/asm/elf.h)
  // Names are linux/arch/ directory (sometimes before 32/64 bit merges)
  static const struct {int val; const char *name;} types[] = {{0x9026, "alpha"}, {93, "arc"},
    {195, "arcv2"}, {40, "arm"}, {183, "arm64"}, {0x18ad, "avr32"},
    {247, "bpf"}, {106, "blackfin"}, {140, "c6x"}, {23, "cell"}, {76, "cris"},
    {252, "csky"}, {0x5441, "frv"}, {46, "h8300"}, {164, "hexagon"},
    {50, "ia64"}, {258, "loongarch"}, {88, "m32r"}, {0x9041, "m32r"},
    {4, "m68k"}, {174, "metag"}, {189, "microblaze"},
    {0xbaab, "microblaze-old"}, {8, "mips"}, {10, "mips-old"}, {89, "mn10300"},
    {0xbeef, "mn10300-old"}, {113, "nios2"}, {92, "openrisc"},
    {0x8472, "openrisc-old"}, {15, "parisc"}, {20, "ppc"}, {21, "ppc64"},
    {243, "riscv"}, {22, "s390"}, {0xa390, "s390-old"}, {135, "score"},
    {42, "sh"}, {2, "sparc"}, {18, "sparc8+"}, {43, "sparc9"}, {188, "tile"},
    {191, "tilegx"}, {3, "386"}, {6, "486"}, {62, "x86-64"}, {94, "xtensa"},
    {0xabc7, "xtensa-old"}
  };

  for (size_t i = 0; i<ARRAY_LEN(types); i++) {
    if (type==types[i].val) {
      text(types[i].name);
      return;
    }
  }
  file_printf("unknown arch %d", type);
}

static void elf_print_flags(int arch, int flags)
{
  if (arch == 40) { // arm32
    file_printf(", EABI%u", (flags >> 24) & 0xf);
    if (flags & 0x200) file_printf(", soft float");
    else if (flags & 0x400) file_printf(", hard float");
  } else if (arch == 243) { // riscv
    if (flags & 1) file_printf(", C");
    if (flags & 8) file_printf(", E");
    if (flags & 0x10) file_printf(", TSO");
    file_printf(", %s float",
      (char *[]){"soft", "single", "double", "quad"}[(flags&0x6)/2]);
  }
}

// We don't trust elf.h to be there, and two codepaths for 32/64 is awkward
// anyway, so calculate struct offsets manually. (It's a fixed ABI.)
static void do_elf_file(const gultall_posix_file *file, const char *name, uint64_t size)
{
  unsigned endian = toybuf[5], bits = toybuf[4]-1, i, j, dynamic = 0,
           stripped = 1, phentsize, phnum, shsize, shnum, bail = 0, arch;
  uint64_t (*elf_int)(const void *ptr, unsigned size) = (endian==2)?peek_be:peek_le;
  const char *map = NULL;
  unsigned long phoff, shoff;

  file_printf("ELF ");

  // executable type
  i = elf_int(toybuf+16, 2);
  if (i == 1) file_printf("relocatable");
  else if (i == 2) file_printf("executable");
  else if (i == 3) file_printf("shared object");
  else if (i == 4) file_printf("core dump");
  else {
    file_printf("(bad type %d)", i);
    bail++;
  }
  if (elf_int(toybuf+36+12*!!bits, 4) & 0x8000) file_printf(" (fdpic)");
  file_printf(", ");

  // "64-bit"
  if (bits&~1) {
    file_printf("(bad class %d) ", bits);
    bail++;
  } else file_printf("%d-bit ", 32<<bits);

  // "LSB"
  if (endian == 1) file_printf("LSB ");
  else if (endian == 2) file_printf("MSB ");
  else {
    file_printf("(bad endian %d) ", endian);
    bail++;
  }

  // "x86".
  print_elf_arch(arch = elf_int(toybuf+18, 2));

  // If what we've seen so far doesn't seem consistent, bail.
  if (bail) goto bad;

  elf_print_flags(arch, elf_int(toybuf+36+12*bits, 4));

  // Stash what we need from the header; it's okay to reuse toybuf after this.
  phentsize = elf_int(toybuf+42+12*bits, 2);
  phnum = elf_int(toybuf+44+12*bits, 2);
  phoff = elf_int(toybuf+28+4*bits, 4+4*bits);
  shsize = elf_int(toybuf+46+12*bits, 2);
  shnum = elf_int(toybuf+48+12*bits, 2);
  shoff = elf_int(toybuf+32+8*bits, 4+4*bits);

  // With binutils, phentsize seems to only be non-zero if phnum is non-zero.
  // Such ELF files are rare, but do exist. (Android's crtbegin files, say.)
  if (phnum && (phentsize != 32+24*bits)) {
    file_printf(", bad phentsize %d?", phentsize);
    goto bad;
  }
  if (phoff>size || (uint64_t)phnum*phentsize>size-phoff) {
    file_printf(", bad phoff %lu?", phoff);
    goto bad;
  }
  if (shoff>size || (uint64_t)shnum*shsize>size-shoff) {
    file_printf(", bad shoff %lu?", shoff);
    goto bad;
  }

  // Parsing ELF means following tables that may point to data earlier in
  // the file, so sequential reading involves buffering unknown amounts of
  // data. Just skip it if we can't mmap.
  int64_t mapping = gultall_posix_mmap(NULL, size, GULTALL_POSIX_PROT_READ,
      GULTALL_POSIX_MAP_PRIVATE, file, 0);
  if (mapping < 0) {
    status = error("file: mmap", name, mapping);
    goto bad;
  }
  map = (const char *)(uintptr_t)mapping;
  // Read the phdrs for dynamic vs static. (Note: fields reordered on 64 bit)
  for (i = 0; i<phnum; i++) {
    const char *phdr = map+phoff+i*phentsize;
    unsigned p_type = elf_int(phdr, 4);
    unsigned long long p_offset, p_filesz;

    // TODO: what does PT_DYNAMIC without PT_INTERP mean?
    if (p_type-2>2) continue; // 2 = PT_DYNAMIC, 3 = PT_INTERP, 4 = PT_NOTE
    dynamic |= p_type==2;
    p_offset = elf_int(phdr+(4<<bits), 4<<bits);
    p_filesz = elf_int(phdr+(16<<bits), 4<<bits);
    if (p_type==3) {
      if (p_filesz>INT32_MAX || p_filesz>size || p_offset>size-p_filesz) {
        file_printf(", bad phdr %d?", i);
        goto bad;
      }
      file_printf(", dynamic (%.*s)", (int)p_filesz, map+p_offset);
    }
  }
  if (!dynamic) file_printf(", static");

  // We need to read the shdrs for stripped/unstripped and any notes.
  // Notes are in program headers *and* section headers, but some files don't
  // contain program headers, so check here. (Note: fields reordered on 64 bit)
  for (i = 0; i<shnum; i++) {
    const char *shdr = map+shoff+i*shsize;
    unsigned long sh_offset;
    unsigned sh_type;
    uint64_t sh_size;

    if (shsize < (unsigned)(40+24*bits)) {
      file_printf(", bad shdr %d?", i);
      goto bad;
    }
    sh_type = elf_int(shdr+4, 4);
    sh_offset = elf_int(shdr+8+(8<<bits), 4<<bits);
    sh_size = elf_int(shdr+8+(12<<bits), 4<<bits);
    if (sh_type == 8 /*SHT_NOBITS*/) sh_size = 0;
    if (sh_offset>size || sh_size>size-sh_offset) {
      file_printf(", bad shdr %d?", i);
      goto bad;
    }

    if (sh_type == 2 /*SHT_SYMTAB*/) {
      stripped = 0;
      break;
    } else if (sh_type == 7 /*SHT_NOTE*/) {
      const char *note = map+sh_offset;

      // An ELF note is a sequence of entries, each consisting of an
      // ndhr followed by n_namesz+n_descsz bytes of data (each of those
      // rounded up to the next 4 bytes, without this being reflected in
      // the header byte counts themselves).
      while (sh_size >= 3*4) { // Don't try to read a truncated entry.
        unsigned n_namesz, n_descsz, n_type;
        uint64_t notesz;

        if (note>map+size-3*4) {
          file_printf(", bad note %d?", i);
          goto bad;
        }

        n_namesz = elf_int(note, 4);
        n_descsz = elf_int(note+4, 4);
        n_type = elf_int(note+8, 4);
        notesz = 3*4 + (((uint64_t)n_namesz+3)&~3ULL) + (((uint64_t)n_descsz+3)&~3ULL);

        // Are the name/desc sizes consistent, and does the claimed size of
        // the note actually fit in the section?
        if (notesz<n_namesz || notesz<n_descsz || notesz>sh_size) {
          file_printf(", bad note %d size?", i);
          goto bad;
        }

        if (n_namesz==4 && !smemcmp(note+12, "GNU", 4) && n_type==3) {
          file_printf(", BuildID=");
          for (j = 0; j<n_descsz; j++) file_printf("%02x", (unsigned char)note[16+j]);
        } else if (n_namesz==8 && !smemcmp(note+12, "Android", 8)) {
          if (n_type==1 /*.android.note.ident*/ && n_descsz >= 4) {
            file_printf(", for Android %d", (int)elf_int(note+20, 4));
            // NDK r14 and later also include NDK version info. OS binaries
            // and binaries built by older NDKs don't have this.
            if (n_descsz >= 4+64+64)
              file_printf(", built by NDK %.64s (%.64s)", note+24, note+24+64);
          }
        }

        note += notesz;
        sh_size -= notesz;
      }
    }
  }
  file_printf(", %sstripped", stripped ? "" : "not ");
bad:
  xputc('\n');

  if (map) {
    int64_t result = gultall_posix_munmap(map, size);
    if (result < 0) status = error("file: munmap", name, result);
  }
}

static void do_regular_file(gultall_posix_file *file, const char *name, uint64_t size)
{
  char *s = toybuf;
  unsigned len, magic;
  int ii;

  // zero through elf shnum, just in case
  memset(s, 0, sizeof(toybuf));
  int64_t count = read_prefix(file, s, sizeof(toybuf)-8);
  if (count < 0) {
    status = error("file: read", name, count);
    xputc('\n');
    return;
  }
  len = (unsigned)count;

  if (!len) xputs("empty");
  // 45 bytes: https://www.muppetlabs.com/~breadbox/software/tiny/teensy.html
  else if (len>=45 && strstart(&s, "\177ELF")) do_elf_file(file, name, size);
  else if (strstart(&s, "!<arch>\n")) xputs("ar archive");
  else if (pdf_version(s, &ii, &magic))
    file_printf("PDF document, version %d.%u\n", -ii, magic);
  else if (len>28 && strstart(&s, "\x89PNG\x0d\x0a\x1a\x0a")) {
    // PNG is big-endian: https://www.w3.org/TR/PNG/#7Integers-and-byte-order
    int chunk_length = peek_be(s, 4);

    file_printf("PNG image data");

    // The IHDR chunk comes first: https://www.w3.org/TR/PNG/#11IHDR
    s += 4;
    if (chunk_length == 13 && strstart(&s, "IHDR")) {
      // https://www.w3.org/TR/PNG/#6Colour-values
      char *c = 0, *colors[] = {"grayscale", 0, "color RGB", "indexed color",
                                "grayscale with alpha", 0, "color RGBA"};

      unsigned color = (unsigned char)s[9];
      if (color < ARRAY_LEN(colors)) c = colors[color];
      file_printf(", %d x %d, %d-bit/%s, %sinterlaced", (int)peek_be(s, 4),
        (int)peek_be(s+4, 4), s[8], c ? : "unknown", s[12] ? "" : "non-");
    }

    xputc('\n');

  // https://www.w3.org/Graphics/GIF/spec-gif89a.txt
  } else if (len>16 && (strstart(&s, "GIF87a") || strstart(&s, "GIF89a")))
    file_printf("GIF image data, version %3.3s, %d x %d\n",
      s-3, (int)peek_le(s, 2), (int)peek_le(s+2, 2));

  // https://en.wikipedia.org/wiki/JPEG#Syntax_and_structure
  else if (len>32 && !smemcmp(s, "\xff\xd8", 2)) {
    char *types[] = {"baseline", "extended sequential", "progressive"};
    int marker;

    file_printf("JPEG image data");
    while (s < toybuf+len-8) { // TODO: refill for files with lots of EXIF data?
      marker = peek_be(s, 2);
      if (marker >= 0xffd0 && marker <= 0xffd9) s += 2; // No data.
      else if (marker >= 0xffc0 && marker <= 0xffc2) {
        file_printf(", %s, %dx%d", types[marker-0xffc0], (int) peek_be(s+7, 2),
                (int) peek_be(s+5, 2));
        break;
      } else {
        size_t step = peek_be(s + 2, 2) + 2;
        if (step > (size_t)(toybuf + len - s)) break;
        s += step;
      }
    }
    xputc('\n');

  } else if (len>8 && strstart(&s, "\xca\xfe\xba\xbe")) {
    unsigned count = peek_be(s, 4), i, arch;

    // 0xcafebabe can be a Java class file or a Mach-O universal binary.
    // Java major version numbers start with 0x2d for JDK 1.1, and realistically
    // you're never going to see more than 2 architectures in a binary anyway...
    if (count<0x2d && len>=8+count*20) {
      // https://eclecticlight.co/2020/07/28/universal-binaries-inside-fat-headers/
      file_printf("Mach-O universal binary with %u architecture%s:",
        count, count == 1 ? "" : "s");
      for (i = 0, s += 4; i < count; i++, s += 20) {
        arch = peek_be(s, 4);
        if (arch == 0x00000007) name = "i386";
        else if (arch == 0x01000007) name = "x86_64";
        else if (arch == 0x0000000c) name = "arm";
        else if (arch == 0x0100000c) name = "arm64";
        else name = "unknown";
        file_printf(" [%s]", name);
      }
      file_printf("\n");
    } else {
      // https://en.wikipedia.org/wiki/Java_class_file#General_layout
      file_printf("Java class file, version %d.%d (Java 1.%d)\n",
        (int)peek_be(s+2, 2), (int)peek_be(s, 2), (int)peek_be(s+2, 2)-44);
    }

  // https://source.android.com/devices/tech/dalvik/dex-format#dex-file-magic
  } else if (len>8 && strstart(&s, "dex\n") && !s[3])
    file_printf("Android dex file, version %s\n", s);

  // https://people.freebsd.org/~kientzle/libarchive/man/cpio.5.txt
  // the lengths for cpio are size of header + 9 bytes, since any valid
  // cpio archive ends with a record for "TARGET!!!"
  else if (len>6 && strstart(&s, "07070")) {
    char *cpioformat = "unknown type";

    if (*s == '7') cpioformat = "pre-SVR4 or odc";
    else if (*s == '1') cpioformat = "SVR4 with no CRC";
    else if (*s == '2') cpioformat = "SVR4 with CRC";
    file_printf("ASCII cpio archive (%s)\n", cpioformat);
  } else if (len>33 && ((magic=peek_le(s,2))==0143561 || magic==070707)) {
    if (magic == 0143561) file_printf("byte-swapped ");
    xputs("cpio archive");
  // tar archive (old, ustar/pax, or gnu)
  } else if (len>500 && is_tar_header(s))
    file_printf("%s tar archive%s\n", s[257] ? "POSIX" : "old",
      (s[262]!=' ' || s[263]!=' ')?"":" (GNU)");
  // zip/jar/apk archive, ODF/OOXML document, or such
  else if (len>5 && strstart(&s, "PK\03\04")) {
    file_printf("Zip archive data");
    if (*s) file_printf(", requires at least v%d.%d to extract", *s/10, *s%10);
    xputc('\n');
  } else if (len>9 && strstart(&s, "7z\xbc\xaf\x27\x1c")) {
    file_printf("7-zip archive data");
    if (*s || s[1]) file_printf(", version %d.%d", *s, s[1]);
    xputc('\n');
  } else if (len>4 && strstart(&s, "BZh") && isdigit(*s))
    file_printf("bzip2 compressed data, block size = %c00k\n", *s);
  else if (len>31 && peek_be(s, 7) == 0xfd377a585a0000ULL)
    xputs("xz compressed data");
  else if (len>10 && strstart(&s, "\x28\xb5\x2f\xfd"))
    xputs("zstd compressed data");
  else if (len>10 && strstart(&s, "\x1f\x8b")) xputs("gzip compressed data");
  else if (len>32 && !smemcmp(s+1, "\xfa\xed\xfe", 3)) {
    int bit = ((unsigned char)*s==0xce) ? 32 : 64;
    char *what = 0;

    file_printf("Mach-O %d-bit ", bit);

    if (s[4] == 7) what = (bit==32)?"x86":"x86-";
    else if (s[4] == 12) what = "arm";
    else if (s[4] == 18) what = "ppc";
    if (what) file_printf("%s%s ", what, (bit==32)?"":"64");
    else file_printf("(bad arch %d) ", s[4]);

    if (s[12] == 1) what = "object";
    else if (s[12] == 2) what = "executable";
    else if (s[12] == 6) what = "shared library";
    else what = NULL;
    if (what) file_printf("%s\n", what);
    else file_printf("(bad type %d)\n", s[9]);
  } else if (len>36 && !smemcmp(s, "OggS\x00\x02", 6)) {
    file_printf("Ogg data");
    // https://wiki.xiph.org/MIMETypesCodecs
    if (!smemcmp(s+28, "CELT    ", 8)) file_printf(", celt audio");
    else if (!smemcmp(s+28, "CMML    ", 8)) file_printf(", cmml text");
    else if (!smemcmp(s+28, "BBCD", 5)) file_printf(", dirac video");
    else if (!smemcmp(s+28, "\177FLAC", 5)) file_printf(", flac audio");
    else if (!smemcmp(s+28, "\x8bJNG\r\n\x1a\n", 8)) file_printf(", jng video");
    else if (!smemcmp(s+28, "\x80kate\0\0", 8)) file_printf(", kate text");
    else if (!smemcmp(s+28, "OggMIDI", 8)) file_printf(", midi text");
    else if (!smemcmp(s+28, "\x8aMNG\r\n\x1a\n", 8)) file_printf(", mng video");
    else if (!smemcmp(s+28, "OpusHead", 8)) file_printf(", opus audio");
    else if (!smemcmp(s+28, "PCM     ", 8)) file_printf(", pcm audio");
    else if (!smemcmp(s+28, "\x89PNG\r\n\x1a\n", 8)) file_printf(", png video");
    else if (!smemcmp(s+28, "Speex   ", 8)) file_printf(", speex audio");
    else if (!smemcmp(s+28, "\x80theora", 7)) file_printf(", theora video");
    else if (!smemcmp(s+28, "\x01vorbis", 7)) file_printf(", vorbis audio");
    else if (!smemcmp(s+28, "YUV4MPEG", 8)) file_printf(", yuv4mpeg video");
    xputc('\n');
  } else if (len>=36 && !smemcmp(s, "RIF", 3) && !smemcmp(s+8, "WAVEfmt ", 8)) {
    // https://en.wikipedia.org/wiki/WAV
    int le = (s[3] == 'F');
    int format = le ? peek_le(s+20, 2) : peek_be(s+20, 2);
    int channels = le ? peek_le(s+22, 2) : peek_be(s+22, 2);
    int hz = le ? peek_le(s+24, 4) : peek_be(s+24, 4);
    int bits = le ? peek_le(s+34, 2) : peek_be(s+34, 2);

    file_printf("WAV audio, %s, ", le ? "LE" : "BE");
    if (bits) file_printf("%d-bit, ", bits);
    if (channels==1||channels==2) file_printf("%s, ",(channels==1)?"mono":"stereo");
    else file_printf("%d-channel, ", channels);
    file_printf("%d Hz, ", hz);
    // See https://tools.ietf.org/html/rfc2361, though there appear to be bugs
    // in the RFC. This assumes wikipedia's example files are more correct.
    if (format == 0x01) file_printf("PCM");
    else if (format == 0x03) file_printf("IEEE float");
    else if (format == 0x06) file_printf("A-law");
    else if (format == 0x07) file_printf("µ-law");
    else if (format == 0x11) file_printf("ADPCM");
    else if (format == 0x22) file_printf("Truespeech");
    else if (format == 0x31) file_printf("GSM");
    else if (format == 0x55) file_printf("MP3");
    else if (format == 0x70) file_printf("CELP");
    else if (format == 0xfffe) file_printf("extensible");
    else file_printf("unknown format %d", format);
    xputc('\n');
  } else if (len>12 && peek_be(s, 4)==0x10000) xputs("TrueType font");
  else if (len>12 && !smemcmp(s, "ttcf", 5)) {
    file_printf("TrueType font collection, version %d, %d fonts\n",
            (int)peek_be(s+4, 2), (int)peek_be(s+8, 4));

  // https://docs.microsoft.com/en-us/typography/opentype/spec/otff
  } else if (len>12 && strstart(&s, "OTTO")) xputs("OpenType font");
  else if (strstart(&s, "BC\xc0\xde")) xputs("LLVM IR bitcode");
  else if (strstart(&s,"-----BEGIN CERTIFICATE-----")) xputs("PEM certificate");

  // https://msdn.microsoft.com/en-us/library/windows/desktop/ms680547(v=vs.85).aspx
  else if (len>0x70 && !smemcmp(s, "MZ", 2) &&
      (magic=peek_le(s+0x3c,4))<len-4 && !smemcmp(s+magic, "\x50\x45\0", 4)) {

    // Linux kernel images look like PE files.
    // https://www.kernel.org/doc/Documentation/arm64/booting.txt
    // I've only ever seen LE, 4KiB pages, so ignore flags for now.
    if (!smemcmp(s+0x38, "ARMd", 4)) {
      xputs("Linux arm64 kernel image");
      return;
    }
    else if (len>=0x210 && !smemcmp(s+0x202, "HdrS", 4)) {
      // https://www.kernel.org/doc/Documentation/x86/boot.txt
      unsigned ver_off = peek_le(s+0x20e, 2);

      file_printf("Linux x86-64 kernel image");
      if ((0x200 + ver_off) < len) {
        s += 0x200 + ver_off;
      } else {
        if (file) file->offset = 0x200 + ver_off;
        count = file ? read_prefix(file, s, sizeof(toybuf)-1) : -29;
        if (count < 0) {
          status = error("file: read", name, count);
          xputc('\n');
          return;
        }
        s[count] = 0;
      }
      file_printf(", version %s\n", s);
      return;
    }

    if (len - magic < 26) {
      xputs("MS PE executable");
      return;
    }
    file_printf("MS PE32%s executable %s", (peek_le(s+magic+24, 2)==0x20b)?"+":"",
        (peek_le(s+magic+22, 2)&0x2000)?"(DLL) ":"");
    if (len - magic >= 94 && peek_le(s+magic+20, 2)>70) {
      char *types[] = {0, "native", "GUI", "console", "OS/2", "driver", "CE",
          "EFI", "EFI boot", "EFI runtime", "EFI ROM", "XBOX", 0, "boot"}, *nn;
      unsigned type = peek_le(s+magic+92, 2);

      nn = (type<ARRAY_LEN(types)) ? types[type] : 0;
      file_printf("(%s) ", nn ? : "unknown");
    }
    file_printf("x86%s\n", (peek_le(s+magic+4, 2)==0x14c) ? "" : "-64");

    // https://en.wikipedia.org/wiki/BMP_file_format
  } else if (len>0x32 && !smemcmp(s, "BM", 2) && !peek_be(s+6, 4)) {
    file_printf("BMP image, %d x %d, %d bpp\n", (int)peek_le(s+18, 4),
            (int)peek_le(s+22,4), (int)peek_le(s+28, 2));

    // https://github.com/torvalds/linux/blob/master/tools/perf/Documentation/perf.data-file-format.txt
  } else if (len>=104 && strstart(&s, "PERFILE2")) xputs("Linux perf data");

    // https://android.googlesource.com/platform/system/core/+/master/libsparse/sparse_format.h
  else if (len>28 && peek_le(s, 4) == 0xed26ff3a) {
    file_printf("Android sparse image v%d.%d, %d %d-byte blocks (%d chunks)\n",
        (int)peek_le(s+4, 2), (int)peek_le(s+6, 2), (int)peek_le(s+16, 4),
        (int)peek_le(s+12, 4), (int)peek_le(s+20, 4));

    // https://android.googlesource.com/platform/system/tools/mkbootimg/+/refs/heads/master/include/bootimg/bootimg.h
  } else if (len>1632 && !smemcmp(s, "ANDROID!", 8)) {
    file_printf("Android boot image v%d\n", (int)peek_le(s+40, 4));

    // https://source.android.com/devices/architecture/dto/partitions
  } else if (len>32 && peek_be(s, 4) == 0xd7b7ab1e) {
    file_printf("Android DTB/DTBO v%d, %d entries\n", (int)peek_be(s+28, 4),
            (int)peek_be(s+16, 4));

    // frameworks/base/core/java/com/android/internal/util/BinaryXmlSerializer.java
  } else if (len>4 && !smemcmp(s, "ABX", 3)) {
    file_printf("Android Binary XML v%d\n", s[3]);

    // https://webassembly.github.io/spec/core/binary/modules.html#binary-module
  } else if (len>8 && !smemcmp(s, "\0asm", 4)) {
    file_printf("wasm binary module version %d\n", (int)peek_le(s+4, 4));

    // Text files, including shell scripts.
  } else {
    char *what = 0;
    unsigned i;
    int bytes;

    // If shell script, report which interpreter
    if (len>3 && strstart(&s, "#!")) {
      // Whitespace is allowed between the #! and the interpreter
      while (isspace(*s)) s++;
      if (strstart(&s, "/usr/bin/env")) while (isspace(*s)) s++;
      for (what = s; *s && !isspace(*s); s++);
      put(what, (size_t)(s - what));
      xputs(" script");
      return;

    // Distinguish ASCII text, UTF-8 text, or data
    } else for (i = 0; i<len; ++i) {
      if (!(isprint(s[i]) || isspace(s[i]))) {
        unsigned wc;

        if ((bytes = utf8towc(&wc, s+i, len-i))>0 && wc >= 0xa0) {
          i += bytes-1;
          if (!what) what = "UTF-8 text";
        } else {
          what = "data";
          break;
        }
      }
    }
    xputs(what ? what : "ASCII text");
  }
}

static void classify(const char *path) {
    if (user_equal(path, "-")) {
        do_regular_file(NULL, path, 0);
        return;
    }
    uint64_t flags = flag("follow") ? 0 : GULTALL_FS_NOFOLLOW;
    int64_t handle = open_path(path, flags, GULTALL_FS_METADATA);
    if (handle == -21) handle = open_path(path, flags | GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA);
    gultall_fs_metadata data;
    int64_t result = handle < 0 ? handle : metadata(handle, &data);
    if (handle >= 0) gultall_handle_close(handle);
    if (result < 0) {
        status = error("file", path, result);
        xputc('\n');
    } else if (data.kind == GULTALL_FS_DIRECTORY_KIND) xputs("directory");
    else if (data.kind == GULTALL_FS_SYMLINK_KIND) xputs("symbolic link");
    else if (data.kind == GULTALL_FS_DEVICE_KIND) xputs("device");
    else if (!data.bytes) xputs("empty");
    else {
        gultall_posix_file file;
        handle = open_path(path, flags | GULTALL_FS_REGULAR, GULTALL_FS_READ | GULTALL_FS_METADATA);
        if (handle < 0) {
            status = error("file", path, handle);
            xputc('\n');
            return;
        }
        file = (gultall_posix_file){(uint64_t)handle, 0};
        // Use the size of the same open file used for both prefix and mapping.
        result = metadata(file.handle, &data);
        if (result < 0) {
            status = error("file", path, result);
            xputc('\n');
        } else do_regular_file(&file, path, data.bytes);
        gultall_posix_close(&file);
    }
}

int payload_main(const gultall_startup *startup) {
    const char *const *argv = (const void *)startup->argv;
    bool brief = flag("brief");
    size_t width = 0;
    for (uint64_t i = 1; i < startup->argc; ++i) {
        size_t n = user_strlen(argv[i]);
        if (n > width) width = n;
    }
    for (uint64_t i = 1; i < startup->argc && !output_failed; ++i) {
        if (!brief) {
            text(argv[i]);
            text(": ");
            for (size_t n = user_strlen(argv[i]); n < width; ++n) xputc(' ');
        }
        classify(argv[i]);
    }
    command_stdin_close();
    return finish(status);
}
