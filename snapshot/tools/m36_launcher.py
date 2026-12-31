"""Launcher and window observations shared by the M36 installed guest drivers."""
from qualify_m16 import button, capture_when, mouse, pixel
from qualify_m18a import DESKTOP, Desktop, TIP
from qualify_m19b import type_text
from qualify_m34a import Launcher, ROW as LEGACY_ROW, artwork
from qualify_m34c import active_origin as legacy_origin, origins

TEAL = bytes.fromhex('008080')
BLUE = bytes.fromhex('1e4d99')
ACTIVE = bytes.fromhex('305fa6')
ROW = 29
MENU_SPACING = 8
CASCADE_LEFT = 222
PANEL_RIM = bytes.fromhex('657995')
SELECTION_RIM = bytes.fromhex('3569ad')


class ModernLauncher(Desktop):
    def __init__(self, guest, background):
        self.guest = guest
        self.display = 1
        image = self.see('desktop-ready', lambda im: (
            pixel(im, im[0] // 2, im[1] // 2) == TIP
            and pixel(im, 12, 12) == background))
        self.width, self.height = image[:2]
        self.x, self.y = self.width // 2, self.height // 2
        self.top = self.height - 44
        self.main = self.top - 7 * ROW - 4 * MENU_SPACING

    def menu_open(self, image):
        return pixel(image, 80, self.top - 1) == PANEL_RIM

    def menu(self):
        self.click(46, self.top + 22)
        image = self.see('menu-open', lambda im: self.menu_open(im)
                         and pixel(im, 80, self.top - 1) == PANEL_RIM)
        self.main = next(
            y for y in range(self.top)
            if all(pixel(image, x, y) == PANEL_RIM for x in (8, 80, 100))
        )

    def search(self, query, icon, label='search-result'):
        self.menu()
        type_text(self.guest, query)
        y = self.main + MENU_SPACING + 8
        self.see(label, lambda im: artwork(im, CASCADE_LEFT + 11, y, icon))
        return y

    def program(self, icon, label):
        self.menu()
        y = self.main + 2 * MENU_SPACING + ROW + ROW // 2
        self.move(175, y)
        image = self.see('programs-open', lambda im: pixel(im, CASCADE_LEFT, y) == PANEL_RIM)
        self.move(CASCADE_LEFT + 65, y)
        # Observe the icon column after each wheel event. A stationary list
        # without the requested artwork fails the qualification.
        x = CASCADE_LEFT + 11
        def column(im):
            return tuple(pixel(im, x + 12, y) for y in range(self.top))
        while True:
            row = next((y for y in range(self.top - 24) if artwork(image, x, y, icon)), None)
            if row is not None:
                self.click(x + 40, row + 12)
                return
            previous = column(image)
            mouse(self.guest, button(True, 'wheel-down'), button(False, 'wheel-down'))
            image = self.see(label, lambda im: column(im) != previous)


def launch_program(screen, icon, label):
    if isinstance(screen, ModernLauncher):
        screen.program(icon, label)
        return
    screen.menu()
    screen.move(40, screen.main + LEGACY_ROW + 14)

    def icon_row(im):
        return next((y for y in range(screen.top - 24) if artwork(im, 227, y, icon)), None)

    image = screen.see(label, lambda im: icon_row(im) is not None)
    screen.click(263, icon_row(image) + 12)


def launcher(guest, legacy=Launcher):
    image = capture_when(guest, 'launcher-profile', lambda im:
                         pixel(im, im[0] // 2, im[1] // 2) == TIP
                         and pixel(im, 12, 12) in (TEAL, DESKTOP))
    if pixel(image, 12, 12) == TEAL:
        return ModernLauncher(guest, TEAL)
    return legacy(guest, find_row=True)


def active_origin(image, contents):
    return next(((x, y) for x, y in origins()
                 if pixel(image, x + 1, y + 1) == contents
                 and pixel(image, x + 100, y - 24) == ACTIVE), None) or legacy_origin(image, contents)
