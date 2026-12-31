#!/usr/bin/env python3
"""Exercise the same memory-only codec adapter used by the native payload."""
from ctypes import (CFUNCTYPE, c_int, create_string_buffer, CDLL, POINTER, Structure, byref, c_bool, c_char_p, c_size_t,
                    c_uint32, c_void_p)
from io import BytesIO
from pathlib import Path
import struct
import tempfile
import unittest
import zlib

from PIL import Image

from gultall import BUILD, call, prepare_image_decoder


class Frame(Structure):
    _fields_ = [('pixels', POINTER(c_uint32)), ('width', c_uint32),
                ('height', c_uint32), ('delay', c_uint32)]


def encoded(image, kind, **options):
    target = BytesIO()
    image.save(target, format=kind, **options)
    return target.getvalue()


def fixtures():
    icon = Image.new('RGBA', (32, 24))
    icon.paste((232, 55, 73, 255), (8, 4, 24, 20))
    icon.paste((27, 140, 240, 128), (12, 8, 20, 16))
    red = Image.new('RGB', (52, 40), '#e84a3f')
    blue = Image.new('RGB', red.size, '#286dde')
    wallpaper = Image.new('RGB', (960, 640), '#6268a4')
    wallpaper.paste('#5a9586', (0, 0, 300, 640))
    wallpaper.paste('#ca9454', (600, 0, 960, 640))
    return {
        'icon.png': encoded(icon, 'PNG'),
        'icon.webp': encoded(icon, 'WEBP', lossless=True),
        'wall.png': encoded(wallpaper, 'PNG'),
        'sample.bmp': encoded(red, 'BMP'),
        'moving.gif': encoded(red, 'GIF', save_all=True, append_images=[blue],
                              duration=[180, 620], loop=0),
        'bad.png': b'\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR',
    }


class Thumbnail(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.temp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.temp.cleanup)
        library = Path(cls.temp.name) / 'thumbnail.so'
        call(['clang', '-shared', '-fPIC', '-O2', '-Wall', '-Wextra', '-Werror',
              '-DZ_SOLO', '-Ivendor/zlib', '-Ivendor/tjpgd',
              'payloads/lib/thumbnail.c', 'vendor/tjpgd/tjpgd.c',
              *[f'vendor/zlib/{name}.c' for name in
                ('adler32', 'crc32', 'inflate', 'inftrees', 'inffast', 'zutil')],
              '-o', library])
        cls.cancel_type = CFUNCTYPE(c_int, c_void_p)
        cls.sample = CDLL(library).thumbnail_decode
        cls.sample.argtypes = [c_char_p, c_size_t, c_void_p, POINTER(c_uint32),
                               POINTER(c_uint32), POINTER(c_uint32), cls.cancel_type, c_void_p]

    def render(self, data, cancel=False):
        width, height = c_uint32(), c_uint32()
        surface = (c_uint32 * (96 * 96))()
        result = self.sample(data, len(data), create_string_buffer(512 * 1024), surface,
                             byref(width), byref(height), self.cancel_type(lambda _: int(cancel)), None)
        return result, width.value, height.value, surface[:width.value * height.value]

    def test_scaled_jpeg_and_streaming_png(self):
        image = Image.new('RGB', (3072, 2048), '#ef4380')
        image.paste('#39b6ed', (1536, 0, 3072, 2048))
        for kind in ['PNG', 'JPEG']:
            data = encoded(image, kind)
            rc, w, h, pixels = self.render(data)
            self.assertEqual((rc, w, h), (0, 96, 64))
            self.assertGreater((pixels[0] >> 16) & 255, 225)
            self.assertGreater(pixels[-1] & 255, 225)
            self.assertNotEqual(self.render(data, cancel=True)[0], 0)

    def test_baseline_jpeg_huffman_tables(self):
        for mode, sampling in [('L', 0), ('RGB', 0), ('RGB', 1), ('RGB', 2)]:
            with self.subTest(mode=mode, sampling=sampling):
                image = Image.linear_gradient('L').resize((512, 512)).convert(mode)
                data = encoded(image, 'JPEG', subsampling=sampling, optimize=True)
                rc, w, h, pixels = self.render(data)
                self.assertEqual((rc, w, h), (0, 96, 96))
                self.assertLess(pixels[0] & 255, 10)
                self.assertGreater(pixels[-1] & 255, 245)

    def test_transparency_limits_and_fallback(self):
        data = encoded(Image.new('RGBA', (40, 30), (200, 80, 40, 128)), 'PNG')
        self.assertEqual(set(self.render(data)[3]), {0x80642814})
        self.assertEqual(self.render(data[:-8])[0], -74)
        huge = encoded(Image.new('RGB', (16385, 1)), 'PNG')
        self.assertEqual(self.render(huge)[0], -27)
        palette = encoded(Image.new('P', (50, 10)), 'PNG')
        self.assertEqual(self.render(palette)[0], -95)


class Codec(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        prepare_image_decoder()
        cls.temp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.temp.cleanup)
        library = Path(cls.temp.name) / 'decoder.so'
        call(['clang', '-shared', '-fPIC', '-O2', '-Wall', '-Wextra', '-Werror',
              '-DGULTALL_IMAGE_HOST', '-I', BUILD / 'wuffs', 'payloads/lib/image_decode.c',
              '-o', library])
        cls.lib = CDLL(library)
        cls.lib.image_open.argtypes = [c_char_p, c_size_t, c_bool, POINTER(c_void_p), POINTER(Frame)]
        cls.lib.image_open_bounded.argtypes = [
            c_char_p, c_size_t, c_bool, c_uint32, POINTER(c_void_p), POINTER(Frame)]
        cls.lib.image_advance.argtypes = [c_void_p, c_char_p, c_size_t, POINTER(Frame)]
        cls.lib.image_close.argtypes = [c_void_p]
        cls.lib.image_close.restype = None

    def decode(self, data, *, animate=True):
        frame = Frame()
        decoder = c_void_p()
        rc = self.lib.image_open(data, len(data), animate, byref(decoder), byref(frame))
        self.addCleanup(self.lib.image_close, decoder)
        return rc, decoder, frame

    def advance(self, decoder, data, frame):
        return self.lib.image_advance(decoder, data, len(data), byref(frame))

    def test_thumbnail_bound_checks_the_canvas(self):
        still = Image.new('RGB', (33, 2), '#c32255')
        changed = Image.new('RGB', still.size, '#465fea')
        for data in (encoded(still, 'PNG'),
                     encoded(still, 'WEBP', save_all=True, append_images=[changed],
                             lossless=True, duration=[100, 100])):
            decoder = c_void_p()
            frame = Frame()
            self.assertEqual(self.lib.image_open_bounded(
                data, len(data), False, 32, byref(decoder), byref(frame)), -27)
            self.assertFalse(decoder)
            self.assertFalse(frame.pixels)
            self.assertEqual(self.lib.image_open_bounded(
                data, len(data), False, 33, byref(decoder), byref(frame)), 0)
            self.addCleanup(self.lib.image_close, decoder)
            self.assertEqual((frame.width, frame.height), (33, 2))

    def test_static_pixel_formats(self):
        data = fixtures()
        with Image.open(BytesIO(data['icon.webp'])) as icon:
            extended = encoded(icon, 'WEBP', lossless=True, exif=b'Exif\0\0II*\0\0\0\0\0')
        for payload in (data['icon.png'], data['icon.webp'], extended):
            rc, _, frame = self.decode(payload)
            self.assertEqual((rc, frame.width, frame.height, frame.delay), (0, 32, 24, 0))
            self.assertEqual(frame.pixels[0], 0)
            self.assertEqual(frame.pixels[4 * 32 + 8], 0xffe83749)
            self.assertEqual(frame.pixels[8 * 32 + 12], 0x800d4678)
        rc, _, frame = self.decode(data['sample.bmp'])
        self.assertEqual((rc, frame.width, frame.height, frame.pixels[0]), (0, 52, 40, 0xffe84a3f))
        rgb = Image.new('RGB', (66, 42), '#e84a3f')
        for progressive in (False, True):
            rc, _, frame = self.decode(encoded(rgb, 'JPEG', progressive=progressive))
            self.assertEqual((rc, frame.width, frame.height), (0, 66, 42))
            self.assertLessEqual(abs((frame.pixels[0] & 255) - 63), 2)

    def test_gif_timing_loop_and_first_frame(self):
        data = fixtures()['moving.gif']
        rc, decoder, frame = self.decode(data)
        self.assertEqual((rc, frame.delay, frame.pixels[0]), (0, 180, 0xffe84a3f))
        self.assertEqual(self.advance(decoder, data, frame), 1)
        self.assertEqual((frame.delay, frame.pixels[0]), (620, 0xff286dde))
        self.assertEqual(self.advance(decoder, data, frame), 1)
        self.assertEqual((frame.delay, frame.pixels[0]), (180, 0xffe84a3f))
        rc, still, frame = self.decode(data, animate=False)
        self.assertEqual((rc, frame.delay, frame.pixels[0]), (0, 0, 0xffe84a3f))
        self.assertEqual(self.advance(still, data, frame), 0)

    def test_gif_previous_canvas_and_finite_loop(self):
        red = Image.new('RGBA', (32, 32), 'red')
        middle = red.copy()
        middle.paste('blue', (10, 10, 16, 16))
        last = red.copy()
        last.paste('white', (20, 20, 26, 26))
        data = encoded(red, 'GIF', save_all=True, append_images=[middle, last],
                       duration=[100, 200, 300], disposal=[1, 3, 1], loop=1)
        rc, decoder, frame = self.decode(data)
        self.assertEqual(rc, 0)
        for _ in range(2):  # GIF's count is repeats after the initial play.
            self.assertEqual(frame.pixels[11 * 32 + 11], 0xffff0000)
            self.assertEqual(self.advance(decoder, data, frame), 1)
            self.assertEqual(frame.pixels[11 * 32 + 11], 0xff0000ff)
            self.assertEqual(self.advance(decoder, data, frame), 1)
            self.assertEqual(frame.pixels[11 * 32 + 11], 0xffff0000)
            self.assertEqual(frame.pixels[21 * 32 + 21], 0xffffffff)
            result = self.advance(decoder, data, frame)
        self.assertEqual(result, 0)

    def test_first_animated_webp_preserves_canvas_and_alpha(self):
        first = Image.new('RGBA', (80, 60))
        first.paste((0, 160, 240, 128), (10, 8, 34, 28))
        second = Image.new('RGBA', first.size, 'red')
        for lossless in (True, False):
            data = encoded(first, 'WEBP', lossless=lossless, save_all=True,
                           append_images=[second], duration=[300, 200], loop=0)
            rc, _, frame = self.decode(data)
            self.assertEqual((rc, frame.width, frame.height, frame.delay), (0, 80, 60, 0))
            self.assertEqual(frame.pixels[0], 0)
            self.assertEqual(frame.pixels[10 * 80 + 14] >> 24, 128)
            self.assertLessEqual(abs((frame.pixels[10 * 80 + 14] & 255) - 120), 5)

    def test_invalid_inputs_and_canvas_bound(self):
        data = fixtures()
        for payload in (b'', b'text', data['bad.png'], data['sample.bmp'][:40],
                        data['moving.gif'][:20], data['icon.webp'][:25]):
            rc, decoder, frame = self.decode(payload)
            self.assertLess(rc, 0)
            self.assertFalse(decoder)
            self.assertFalse(frame.pixels)
        png = bytearray(fixtures()['icon.png'])
        png[16:24] = struct.pack('>II', 8192, 8192)
        png[29:33] = struct.pack('>I', zlib.crc32(png[12:29]))
        self.assertEqual(self.decode(bytes(png))[0], -27)


if __name__ == '__main__':
    unittest.main()
