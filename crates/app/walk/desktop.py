"""A desktop that only says whether it is light or dark, for one app on a private message bus.

Real desktops say this through the settings portal. This has just enough of D-Bus for that, in one process, because no
program for a private bus is installed everywhere. The socket is a file in the temporary folder of the walk.

It answers what GPUI 0.3.0 asks, and gives an error for any other call. A newer GPUI can ask something else.

https://dbus.freedesktop.org/doc/dbus-specification.html
https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Settings.html
"""

import os
import socket
import struct
import threading

BUS, PORTAL, OWNER = "org.freedesktop.DBus", "org.freedesktop.portal.Desktop", ":1.1"
SETTINGS, PLACE = "org.freedesktop.portal.Settings", "/org/freedesktop/portal/desktop"
SETTING = ("org.freedesktop.appearance", "color-scheme")
COLORS = {"dark": 1, "light": 2}
CALL, RETURN, ERROR, SIGNAL = 1, 2, 3, 4
# The fields of a header by their number, with the type of each.
FIELDS = {1: "o", 2: "s", 3: "s", 4: "s", 5: "u", 6: "s", 7: "s", 8: "g"}
INTERFACE, MEMBER, NAME, REPLY_TO, SENDER, SIGNATURE = 2, 3, 4, 5, 7, 8


def padded(data, to):
    return data + b"\0" * (-len(data) % to)


def written(data, kind, value):
    """The data with a value of this type at its end: a number, a text, a signature, or a number that says its type."""
    if kind == "u":
        return padded(data, 4) + struct.pack("<I", value)
    if kind == "g":
        return data + bytes([len(value)]) + value.encode() + b"\0"
    if kind == "v":
        return written(written(data, "g", "u"), "u", value)
    return padded(data, 4) + struct.pack("<I", len(value.encode())) + value.encode() + b"\0"


def message(kind, serial, fields, signature="", values=()):
    body = b""
    for of, value in zip(signature, values):
        body = written(body, of, value)
    fields = fields | ({SIGNATURE: signature} if signature else {})
    head = struct.pack("<cBBBII", b"l", kind, 1, 1, len(body), serial)
    # Each field starts at a multiple of 8, and so does the list of them.
    listed = b""
    for number, value in fields.items():
        listed = written(written(padded(listed, 8) + bytes([number]), "g", FIELDS[number]), FIELDS[number], value)
    return padded(head + struct.pack("<I", len(listed)) + listed, 8) + body


class Desktop:
    """Answers until it is closed. `ready` is set once the app would hear of a change."""

    def __init__(self, path, color):
        self.color, self.serial, self.clients, self.ready = color, 0, [], threading.Event()
        self.socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.socket.bind(str(path))
        os.chmod(path, 0o600)
        self.socket.listen()
        threading.Thread(target=self._welcome, daemon=True).start()

    def _welcome(self):
        while True:
            try:
                client, _ = self.socket.accept()
            except OSError:
                return
            threading.Thread(target=self._serve, args=(client,), daemon=True).start()

    def _serve(self, client):
        with client, client.makefile("rb") as sent:
            sent.read(1)
            while (line := sent.readline()) and line != b"BEGIN\r\n":
                # The system has already made sure that only this user can open the socket.
                client.sendall(b"OK " + b"0" * 32 + b"\r\n" if line.startswith(b"AUTH EXTERNAL") else b"ERROR\r\n")
            self.clients.append(client)
            while start := sent.read(16):
                order = "<" if start[:1] == b"l" else ">"
                kind, body, serial, listed = start[1], *struct.unpack(order + "III", start[4:16])
                fields = self._fields(order, padded(sent.read(-(-listed // 8) * 8), 8)[:listed])
                values = sent.read(body)
                if kind == CALL:
                    self._answer(client, order, serial, fields, values)

    @staticmethod
    def _fields(order, listed):
        fields, at = {}, 0
        while at < len(listed):
            at = -(-at // 8) * 8
            number, kind = listed[at], chr(listed[at + 2])
            at += 4
            if kind == "g":
                length, start = listed[at], at + 1
            elif kind == "u":
                fields[number], at = struct.unpack_from(order + "I", listed, at)[0], at + 4
                continue
            else:
                length, start = struct.unpack_from(order + "I", listed, at)[0], at + 4
            fields[number], at = listed[start:start + length].decode(), start + length + 1
        return fields

    def _texts(self, order, values):
        texts, at = [], 0
        while at < len(values):
            at = -(-at // 4) * 4
            length, = struct.unpack_from(order + "I", values, at)
            texts.append(values[at + 4:at + 4 + length].decode())
            at += length + 5
        return tuple(texts)

    def _answer(self, client, order, serial, fields, values):
        call = fields.get(INTERFACE), fields.get(MEMBER)
        texts = self._texts(order, values) if fields.get(SIGNATURE) in ("s", "ss") else ()
        sender, answer = BUS, None
        if call == (BUS, "Hello"):
            answer = "s", [":1.7"]
        elif call == (BUS, "GetNameOwner") and texts == (PORTAL,):
            answer = "s", [OWNER]
        elif call == (BUS, "AddMatch"):
            answer = "", []
        elif call == (SETTINGS, "Read") and texts == SETTING:
            sender, answer = OWNER, ("v", [COLORS[self.color]])
        elif call == ("org.freedesktop.DBus.Properties", "Get") and texts == (SETTINGS, "version"):
            sender, answer = OWNER, ("v", [2])
        if answer:
            self._send(client, RETURN, {REPLY_TO: serial, SENDER: sender}, *answer)
        else:
            self._send(client, ERROR, {NAME: f"{BUS}.Error.UnknownMethod", REPLY_TO: serial, SENDER: sender})
        if call == (BUS, "AddMatch") and SETTING[1] in texts[0]:
            self.ready.set()

    def _send(self, client, kind, fields, *values):
        self.serial += 1
        client.sendall(message(kind, self.serial, fields, *values))

    def turn(self, color):
        """The user picks the other colors."""
        self.color = color
        for client in self.clients:
            fields = {1: PLACE, INTERFACE: SETTINGS, MEMBER: "SettingChanged", SENDER: OWNER}
            self._send(client, SIGNAL, fields, "ssv", [*SETTING, COLORS[color]])

    def close(self):
        self.socket.close()
