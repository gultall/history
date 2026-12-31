#include "font.h"
#include "gultall.h"
#include "freetype/platform.h"

#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MODULE_H
#include FT_RENDER_H
#include <freetype/internal/ftdrv.h>

/* Check the effective options after FreeType's configuration headers. */
#if defined(TT_CONFIG_OPTION_BYTECODE_INTERPRETER) || defined(TT_USE_BYTECODE_INTERPRETER) || \
    defined(TT_CONFIG_OPTION_SUBPIXEL_HINTING) || defined(TT_SUPPORT_SUBPIXEL_HINTING_MINIMAL)
#error "Gultall's FreeType port requires interpreter-free TrueType"
#endif
#if defined(TT_CONFIG_OPTION_COLOR_LAYERS) || defined(TT_SUPPORT_COLRV1)
#error "Gultall's FreeType port requires grayscale TrueType outlines"
#endif

/* One committed, private mapping per allocation. The padded header preserves
 * C's maximum alignment and records the exact interval for release. */
enum { PAGE_BYTES = 4096 };
typedef union {
    size_t mapped;
    max_align_t align;
} allocation;

typedef struct {
    size_t used, limit;
    int exhausted;
} budget;

typedef struct cached_glyph {
    struct cached_glyph *next;
    uint32_t px, index;
    gultall_font_glyph glyph;
    uint8_t mask[];
} cached_glyph;

struct gultall_font {
    budget work, cache;
    struct FT_MemoryRec_ memory;
    FT_Library library;
    FT_Face face;
    uint8_t *file;
    uint32_t px;
    cached_glyph *recent;
};

static size_t allocation_size(size_t bytes) {
    if (bytes > PTRDIFF_MAX - sizeof(allocation) - (PAGE_BYTES - 1))
        return 0;
    return (bytes + sizeof(allocation) + PAGE_BYTES - 1) & ~(size_t)(PAGE_BYTES - 1);
}

static void *allocate(budget *owner, size_t bytes) {
    size_t mapped = allocation_size(bytes);
    if (mapped && mapped <= owner->limit - owner->used) {
        int64_t base = gultall_allocate(0, mapped, 3);
        if (base > 0) {
            allocation *header = (allocation *)(uintptr_t)base;
            header->mapped = mapped;
            owner->used += mapped;
            return header + 1;
        }
    }
    owner->exhausted = 1;
    return NULL;
}

static void release(budget *owner, void *block) {
    if (block) {
        allocation *header = (allocation *)block - 1;
        size_t mapped = header->mapped;
        gultall_release((uintptr_t)header, mapped);
        owner->used -= mapped;
    }
}

static void *ft_allocate(FT_Memory memory, long bytes) {
    return bytes > 0 ? allocate(memory->user, (size_t)bytes) : NULL;
}

static void ft_release(FT_Memory memory, void *block) {
    release(memory->user, block);
}

static void *ft_resize(FT_Memory memory, long old, long bytes, void *block) {
    if (!block)
        return ft_allocate(memory, bytes);
    if (bytes <= 0) {
        ft_release(memory, block);
        return NULL;
    }
    if ((size_t)bytes <= ((allocation *)block - 1)->mapped - sizeof(allocation))
        return block;
    void *next = ft_allocate(memory, bytes);
    if (next) {
        memcpy(next, block, (size_t)old);
        ft_release(memory, block);
    }
    return next;
}

static int font_error(const gultall_font *font, FT_Error error) {
    if (font->work.exhausted || error == FT_Err_Out_Of_Memory)
        return -12;
    switch (error) {
    case FT_Err_Ok:
        return 0;
    case FT_Err_Invalid_Pixel_Size:
        return -22;
    case FT_Err_Raster_Overflow:
    case FT_Err_Array_Too_Large:
        return -75;
    default:
        return -74;
    }
}

static int read_file(gultall_font *font, const uint8_t *path, size_t path_bytes,
                     size_t *length) {
    gultall_fs_open_desc request = {
        sizeof(request), 1, 0, (uintptr_t)path, path_bytes, GULTALL_FS_READ | GULTALL_FS_METADATA
    };
    int64_t handle = gultall_fs_open((uintptr_t)&request);
    if (handle < 0)
        return (int)handle;
    gultall_fs_metadata metadata;
    gultall_fs_metadata_desc stat = {sizeof(stat), 1, 0, handle, (uintptr_t)&metadata};
    int rc = (int)gultall_fs_stat((uintptr_t)&stat);
    if (!rc) {
        if (metadata.kind != GULTALL_FS_FILE_KIND || metadata.bytes < 12)
            rc = -74;
        else {
            *length = metadata.bytes;
            font->file = allocate(&font->work, *length);
            if (!font->file)
                rc = -12;
        }
    }
    for (size_t offset = 0; !rc && offset < *length;) {
        gultall_fs_io_desc read = {
            sizeof(read), 1, 0, handle, (uintptr_t)(font->file + offset), *length - offset, offset
        };
        int64_t count = gultall_fs_read((uintptr_t)&read);
        if (count <= 0)
            rc = count < 0 ? (int)count : -74;
        else
            offset += (size_t)count;
    }
    gultall_handle_close(handle);
    return rc;
}

extern const FT_Module_Class sfnt_module_class;
extern const FT_Driver_ClassRec tt_driver_class;
extern const FT_Renderer_Class ft_smooth_renderer_class;

int gultall_font_open(const uint8_t *path, size_t length, size_t work_bytes,
                    size_t cache_bytes, gultall_font **out) {
    *out = NULL;
    budget work = {.limit = work_bytes};
    gultall_font *font = allocate(&work, sizeof(*font));
    if (!font)
        return -12;
    *font = (gultall_font){.work = work, .cache = {.limit = cache_bytes}};
    font->memory = (struct FT_MemoryRec_){&font->work, ft_allocate, ft_release, ft_resize};
    size_t bytes = 0;
    int rc = read_file(font, path, length, &bytes);
    if (!rc && memcmp(font->file, "\0\1\0\0", 4) && memcmp(font->file, "true", 4))
        rc = -74;

    if (!rc)
        rc = font_error(font, FT_New_Library(&font->memory, &font->library));
    if (!rc)
        rc = font_error(font, FT_Add_Module(font->library, &sfnt_module_class));
    if (!rc)
        rc = font_error(font, FT_Add_Module(font->library, (const FT_Module_Class *)&tt_driver_class));
    if (!rc)
        rc = font_error(font, FT_Add_Module(font->library, &ft_smooth_renderer_class.root));
    if (!rc)
        rc = font_error(font, FT_New_Memory_Face(font->library, font->file, (long)bytes, 0, &font->face));
    if (!rc)
        rc = font_error(font, FT_Select_Charmap(font->face, FT_ENCODING_UNICODE));
    if (rc)
        gultall_font_close(font);
    else
        *out = font;
    return rc;
}

void gultall_font_clear_cache(gultall_font *font) {
    while (font->recent) {
        cached_glyph *glyph = font->recent;
        font->recent = glyph->next;
        release(&font->cache, glyph);
    }
}

size_t gultall_font_cache_bytes(const gultall_font *font) {
    return font->cache.used;
}

void gultall_font_close(gultall_font *font) {
    gultall_font_clear_cache(font);
    if (font->face)
        FT_Done_Face(font->face);
    if (font->library)
        FT_Done_Library(font->library);
    release(&font->work, font->file);
    budget work = font->work;
    release(&work, font);
}

static int set_size(gultall_font *font, uint32_t px) {
    /* The TrueType scaler accepts ppem up to 65535 in FT_Size_Metrics. */
    if (!px || px > UINT16_MAX)
        return -22;
    font->work.exhausted = 0;
    if (px == font->px)
        return 0;
    font->px = 0;
    int rc = font_error(font, FT_Set_Pixel_Sizes(font->face, 0, px));
    if (!rc)
        font->px = px;
    return rc;
}

int gultall_font_get_metrics(gultall_font *font, uint32_t px, gultall_font_metrics *out) {
    int rc = set_size(font, px);
    if (rc)
        return rc;
    FT_Size_Metrics m = font->face->size->metrics;
    if (m.ascender > INT32_MAX || m.ascender < INT32_MIN ||
        m.descender > INT32_MAX || m.descender < INT32_MIN ||
        m.height > INT32_MAX || m.height < INT32_MIN ||
        m.max_advance > INT32_MAX || m.max_advance < INT32_MIN)
        return -75;
    *out = (gultall_font_metrics){
        m.ascender, m.descender, m.height, m.max_advance, FT_IS_FIXED_WIDTH(font->face) != 0
    };
    return 0;
}

/* The driver keeps NO_HINTING on tricky faces when NO_AUTOHINT is also set. */
#define LOAD_FLAGS (FT_LOAD_NO_HINTING | FT_LOAD_NO_AUTOHINT | FT_LOAD_NO_BITMAP)

bool gultall_font_covers(gultall_font *font, uint32_t scalar) {
    return FT_Get_Char_Index(font->face, scalar) != 0;
}

int gultall_font_get_advance(gultall_font *font, uint32_t px, uint32_t scalar, int32_t *out) {
    int rc = set_size(font, px);
    if (rc)
        return rc;
    FT_UInt index = FT_Get_Char_Index(font->face, scalar);
    rc = font_error(font, FT_Load_Glyph(font->face, index, LOAD_FLAGS));
    if (!rc) {
        FT_Pos advance = font->face->glyph->advance.x;
        if (advance < 0 || advance > INT32_MAX)
            return -74;
        *out = (int32_t)advance;
    }
    return rc;
}

static void evict_oldest(gultall_font *font) {
    cached_glyph **link = &font->recent;
    while ((*link)->next)
        link = &(*link)->next;
    cached_glyph *old = *link;
    *link = NULL;
    release(&font->cache, old);
}

int gultall_font_get_glyph(gultall_font *font, uint32_t px, uint32_t scalar, gultall_font_glyph *out) {
    int rc = set_size(font, px);
    if (rc)
        return rc;
    FT_UInt index = FT_Get_Char_Index(font->face, scalar);
    for (cached_glyph **link = &font->recent; *link; link = &(*link)->next) {
        cached_glyph *glyph = *link;
        if (glyph->px == px && glyph->index == index) {
            *link = glyph->next;
            glyph->next = font->recent;
            font->recent = glyph;
            *out = glyph->glyph;
            return 0;
        }
    }
    FT_GlyphSlot slot = font->face->glyph;
    rc = font_error(font, FT_Load_Glyph(font->face, index, LOAD_FLAGS));
    if (!rc)
        rc = font_error(font, FT_Render_Glyph(slot, FT_RENDER_MODE_NORMAL));
    if (rc)
        return rc;

    FT_Bitmap bitmap = slot->bitmap;
    if (slot->advance.x < 0 || slot->advance.x > INT32_MAX ||
        (bitmap.width && bitmap.rows &&
         (!bitmap.buffer || bitmap.pixel_mode != FT_PIXEL_MODE_GRAY ||
          bitmap.pitch < 0 || (uint32_t)bitmap.pitch < bitmap.width)))
        return -74;
    *out = (gultall_font_glyph){
        slot->bitmap_left, slot->bitmap_top, slot->advance.x,
        bitmap.width, bitmap.rows, (uint32_t)bitmap.pitch, index == 0, bitmap.buffer
    };

    /* Pitch is bounded by FreeType's gray renderer. Pack cached rows tightly. */
    size_t bytes = (size_t)bitmap.width * bitmap.rows;
    if (bytes > SIZE_MAX - sizeof(cached_glyph))
        return -75;
    size_t charge = allocation_size(sizeof(cached_glyph) + bytes);
    if (!charge || charge > font->cache.limit)
        return 0;
    while (font->cache.used > font->cache.limit - charge)
        evict_oldest(font);
    cached_glyph *glyph = allocate(&font->cache, sizeof(*glyph) + bytes);
    if (!glyph)
        return -12;
    if (bytes) {
        for (size_t y = 0; y < bitmap.rows; ++y)
            memcpy(glyph->mask + y * bitmap.width, bitmap.buffer + y * bitmap.pitch, bitmap.width);
    }
    out->pitch = bitmap.width;
    out->coverage = glyph->mask;
    *glyph = (cached_glyph){font->recent, px, index, *out};
    font->recent = glyph;
    return 0;
}
