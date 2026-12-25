"""Sends real mouse and keyboard events to a window through the X server, and takes pictures of it.

It only works on the private display of `display.sh`, so it can't click on a real desktop.
"""

import ctypes
import os
import struct
import time
import zlib
from ctypes import POINTER, byref, c_char_p, c_int, c_long, c_uint, c_ulong, c_void_p

if not os.environ.get("WALK_DISPLAY") or os.environ["WALK_DISPLAY"] != os.environ.get("DISPLAY"):
    raise SystemExit("run this inside walk/display.sh, so that it can't click on a real desktop")

x = ctypes.CDLL("libX11.so.6")
xtest = ctypes.CDLL("libXtst.so.6")


class Message(ctypes.Structure):
    """`XClientMessageEvent`, with the padding of `XEvent`."""

    _fields_ = [
        ("type", c_int), ("serial", c_ulong), ("send_event", c_int), ("display", c_void_p), ("window", c_ulong),
        ("message_type", c_ulong), ("format", c_int), ("data", c_long * 5), ("padding", c_long * 24),
    ]


class Image(ctypes.Structure):
    """The start of `XImage`."""

    _fields_ = [
        ("width", c_int), ("height", c_int), ("xoffset", c_int), ("format", c_int), ("data", c_void_p),
        ("byte_order", c_int), ("bitmap_unit", c_int), ("bitmap_bit_order", c_int), ("bitmap_pad", c_int),
        ("depth", c_int), ("bytes_per_line", c_int), ("bits_per_pixel", c_int),
    ]


for name, result, arguments in [
    ("XOpenDisplay", c_void_p, [c_char_p]),
    ("XDefaultRootWindow", c_ulong, [c_void_p]),
    ("XQueryTree", c_int, [c_void_p, c_ulong, POINTER(c_ulong), POINTER(c_ulong), POINTER(POINTER(c_ulong)), POINTER(c_uint)]),
    ("XFetchName", c_int, [c_void_p, c_ulong, POINTER(c_char_p)]),
    ("XFree", c_int, [c_void_p]),
    ("XSync", c_int, [c_void_p, c_int]),
    ("XSetInputFocus", c_int, [c_void_p, c_ulong, c_int, c_ulong]),
    ("XStringToKeysym", c_ulong, [c_char_p]),
    ("XKeysymToKeycode", ctypes.c_ubyte, [c_void_p, c_ulong]),
    ("XTranslateCoordinates", c_int, [c_void_p, c_ulong, c_ulong, c_int, c_int, POINTER(c_int), POINTER(c_int), POINTER(c_ulong)]),
    ("XGetGeometry", c_int, [c_void_p, c_ulong, POINTER(c_ulong)] + [POINTER(c_int)] * 2 + [POINTER(c_uint)] * 4),
    ("XGetImage", POINTER(Image), [c_void_p, c_ulong, c_int, c_int, c_uint, c_uint, c_ulong, c_int]),
    ("XDestroyImage", c_int, [POINTER(Image)]),
    ("XResizeWindow", c_int, [c_void_p, c_ulong, c_uint, c_uint]),
    ("XInternAtom", c_ulong, [c_void_p, c_char_p, c_int]),
    ("XSendEvent", c_int, [c_void_p, c_ulong, c_int, c_long, c_void_p]),
]:
    function = getattr(x, name)
    function.restype, function.argtypes = result, arguments
xtest.XTestFakeKeyEvent.argtypes = [c_void_p, c_uint, c_int, c_ulong]
xtest.XTestFakeButtonEvent.argtypes = [c_void_p, c_uint, c_int, c_ulong]
xtest.XTestFakeMotionEvent.argtypes = [c_void_p, c_int, c_int, c_int, c_ulong]

KEYS = {"enter": "Return", "escape": "Escape", "tab": "Tab", "space": "space", "up": "Up", "down": "Down", "home": "Home",
        "end": "End", "left": "Left", "right": "Right", "pageup": "Prior", "pagedown": "Next"}


class Window:
    """The window with this title that belongs to the display, once it is there."""

    def __init__(self, title, seconds=20):
        self.display = x.XOpenDisplay(None)
        if not self.display:
            raise SystemExit("the private display doesn't answer")
        self.root = x.XDefaultRootWindow(self.display)
        end = time.monotonic() + seconds
        while not (window := self._search(self.root, title.encode())):
            if time.monotonic() > end:
                raise TimeoutError(f"no window is called {title!r}")
            time.sleep(0.02)
        self.window = window

    def _search(self, parent, title):
        root, above, children, count = c_ulong(), c_ulong(), POINTER(c_ulong)(), c_uint()
        x.XQueryTree(self.display, parent, byref(root), byref(above), byref(children), byref(count))
        found = [children[at] for at in range(count.value)]
        if found:
            x.XFree(children)
        for child in found:
            name = c_char_p()
            if x.XFetchName(self.display, child, byref(name)) and name.value == title:
                return child
            if inside := self._search(child, title):
                return inside
        return None

    def _sync(self):
        x.XSync(self.display, 0)
        time.sleep(0.012)

    def move(self, at_x, at_y):
        root_x, root_y, child = c_int(), c_int(), c_ulong()
        x.XTranslateCoordinates(self.display, self.window, self.root, at_x, at_y, byref(root_x), byref(root_y), byref(child))
        xtest.XTestFakeMotionEvent(self.display, -1, root_x.value, root_y.value, 0)
        self._sync()

    def _button(self, button):
        for down in (1, 0):
            xtest.XTestFakeButtonEvent(self.display, button, down, 0)
            self._sync()

    def click(self, at_x, at_y):
        self.move(at_x, at_y)
        self._button(1)

    def wheel(self, at_x, at_y, notches):
        self.move(at_x, at_y)
        for _ in range(abs(notches)):
            self._button(5 if notches > 0 else 4)

    def key(self, name):
        # There is no window manager that would give it the keyboard.
        x.XSetInputFocus(self.display, self.window, 2, 0)
        code = x.XKeysymToKeycode(self.display, x.XStringToKeysym(KEYS[name].encode()))
        for down in (1, 0):
            xtest.XTestFakeKeyEvent(self.display, code, down, 0)
            self._sync()

    def resize(self, width, height):
        x.XResizeWindow(self.display, self.window, width, height)
        self._sync()

    def close(self):
        """Does what the close button of a window does."""

        def atom(name):
            return x.XInternAtom(self.display, name, 0)

        message = Message(type=33, window=self.window, message_type=atom(b"WM_PROTOCOLS"), format=32)
        message.data[0] = atom(b"WM_DELETE_WINDOW")
        x.XSendEvent(self.display, self.window, 0, 0, byref(message))
        self._sync()

    def picture(self):
        """The size of the window and its pixels, four bytes for each."""
        root, numbers, sizes = c_ulong(), [c_int(), c_int()], [c_uint() for _ in range(4)]
        x.XGetGeometry(self.display, self.window, byref(root), *map(byref, numbers), *map(byref, sizes))
        width, height = sizes[0].value, sizes[1].value
        image = x.XGetImage(self.display, self.window, 0, 0, width, height, c_ulong(-1).value, 2)
        if not image or image.contents.bits_per_pixel != 32:
            raise RuntimeError("the X server gives no picture that this can read")
        pixels = ctypes.string_at(image.contents.data, image.contents.bytes_per_line * height)
        x.XDestroyImage(image)
        return width, height, pixels

    def save(self, path, picture):
        """Writes a picture into a new PNG file."""
        width, height, pixels = picture
        rgb = bytearray(width * height * 3)
        rgb[0::3], rgb[1::3], rgb[2::3] = pixels[2::4], pixels[1::4], pixels[0::4]
        rows = b"".join(b"\0" + rgb[row * width * 3:(row + 1) * width * 3] for row in range(height))

        def chunk(kind, data):
            return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

        header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
        with open(path, "xb") as file:
            file.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows, 6)) + chunk(b"IEND", b""))
