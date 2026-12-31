"""A two-interface USB HID test peripheral using QEMU's usb-redir transport.

The fixture provides USB descriptors and reports. QEMU still executes the
guest's xHCI commands, and the guest performs class binding and input routing.
"""

import socket
import struct
from threading import Event, Lock, Thread

# usbredirproto.h framing and message IDs.
HELLO_HEADER = struct.Struct("<III")
HEADER = struct.Struct("<IIQ")
# Endpoint packet lengths, 64-bit IDs and extended bulk lengths are
# required by the QEMU xHCI redirection backend.
CAPABILITIES = (1 << 4) | (1 << 5) | (1 << 6)
CONTROL = struct.Struct("<BBBBHHH")
HELLO, CONNECT, DISCONNECT, RESET, INTERFACES, ENDPOINTS = range(6)
SET_CONFIGURATION, CONFIGURATION_STATUS = 6, 8
START_INTERRUPT, STOP_INTERRUPT, INTERRUPT_STATUS = 15, 16, 17
CONTROL_PACKET, INTERRUPT_PACKET, CANCEL_DATA_PACKET = 100, 103, 105
SUCCESS, STALL = 0, 4

HUB_VENDOR, HUB_PRODUCT = 0x1209, 0x5046
HUB_DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x0200, 9, 0, 0, 8,
                         HUB_VENDOR, HUB_PRODUCT, 0x0100, 0, 1, 0, 1)
HUB_CONFIGURATION = (
    bytes([9, 2, 25, 0, 1, 1, 0, 0xe0, 0])
    + bytes([9, 4, 0, 0, 1, 9, 0, 0, 0])
    + bytes([7, 5, 0x81, 3, 1, 0, 255])
)
HUB_DESCRIPTOR = bytes([9, 0x29, 1, 0x01, 0x00, 1, 0, 0, 0xff])

VENDOR, PRODUCT = 0x1209, 0x5045
DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x0200, 0, 0, 0, 8,
                     VENDOR, PRODUCT, 0x0100, 0, 1, 0, 1)
KEYBOARD = bytes.fromhex(
    "05 01 09 06 a1 01 05 07 19 e0 29 e7 15 00 25 01 75 01 95 08 81 02 "
    "75 08 95 01 81 01 19 00 29 65 15 00 25 65 75 08 95 06 81 00 c0")
MOUSE = bytes.fromhex(
    "05 01 09 02 a1 01 09 01 a1 00 05 09 19 01 29 03 15 00 25 01 75 01 95 03 81 02 "
    "75 05 95 01 81 01 05 01 09 30 09 31 15 81 25 7f 75 08 95 02 81 06 c0 c0")
BOLT_MOUSE = bytes.fromhex(
    "05 01 09 02 a1 01 85 02 09 01 a1 00 95 10 75 01 15 00 25 01 05 09 19 01 29 10 81 02 "
    "95 02 75 10 16 01 80 26 ff 7f 05 01 09 30 09 31 81 06 95 01 75 08 15 81 25 7f 09 38 81 06 "
    "95 01 05 0c 0a 38 02 81 06 c0 c0 05 0c 09 01 a1 01 85 03 95 02 75 10 15 01 26 ff 02 19 01 "
    "2a ff 02 81 00 c0 05 01 09 80 a1 01 85 04 95 01 75 02 15 01 25 03 09 82 09 81 09 83 81 00 "
    "75 01 15 00 25 01 09 9b 81 06 75 05 81 03 c0 05 01 09 13 a1 01 85 0b 95 01 75 01 15 00 "
    "25 01 09 e1 81 06 75 0f 81 03 c0")
REPORTS = (KEYBOARD, MOUSE)
PACKETS = (8, 3)


def interface(number, reports=REPORTS, packets=PACKETS):
    report_len = len(reports[number])
    return (bytes([9, 4, number, 0, 1, 3, 1, number + 1, 0])
            + bytes([9, 0x21, 0x11, 1, 0, 1, 0x22, report_len & 0xff, report_len >> 8])
            + bytes([7, 5, 0x81 + number, 3, packets[number], 0, 10]))


def build_configuration(reports=REPORTS, packets=PACKETS):
    return (bytes([9, 2, 59, 0, 2, 1, 0, 0x80, 25])
            + interface(0, reports, packets)
            + interface(1, reports, packets))


CONFIGURATION = build_configuration()
INTERRUPT_EXHAUSTION = "M45C interrupt allocation: injected exhaustion"


class Peripheral:
    def __init__(self, path, reports=REPORTS, packets=PACKETS, initial_protocols=None):
        self.reports = reports
        self.packets = packets
        self.configuration = build_configuration(reports, packets)
        self.protocols = dict(initial_protocols) if initial_protocols is not None else {0: 1, 1: 1}
        self.set_protocols = []
        self.listen = socket.socket(socket.AF_UNIX)
        self.listen.bind(str(path))
        self.listen.listen(1)
        self.connection = None
        self.error = None
        self.ready = Event()
        self.writes = Lock()
        self.endpoints = set()
        self.configurations = []
        self.thread = Thread(target=self.serve, daemon=True)
        self.thread.start()

    def send(self, kind, body=b"", identifier=0):
        with self.writes:
            header = HELLO_HEADER if kind == HELLO else HEADER
            self.connection.sendall(header.pack(kind, len(body), identifier) + body)

    def plug(self):
        assert self.ready.wait(5), self.error
        types = bytes([0] + [255] * 15 + [0, 3, 3] + [255] * 13)
        intervals = bytes([0] * 17 + [10, 10] + [0] * 13)
        interfaces = bytes([0] * 18 + [1] + [0] * 13)
        packets = struct.pack("<32H", *([8] + [0] * 15 + [8, *self.packets] + [0] * 13))
        self.send(ENDPOINTS, types + intervals + interfaces + packets)
        self.send(INTERFACES, struct.pack("<I", 2) + b"".join(
            bytes(pair).ljust(32, b"\0") for pair in [(0, 1), (3, 3), (1, 1), (1, 2)]))
        self.send(CONNECT, struct.pack("<BBBBHH", 1, 0, 0, 0, VENDOR, PRODUCT))

    def unplug(self):
        self.endpoints.clear()
        self.send(DISCONNECT)

    def report(self, endpoint, data):
        assert self.error is None, self.error
        assert endpoint in self.endpoints, self.endpoints
        self.send(INTERRUPT_PACKET, struct.pack("<BBH", endpoint, SUCCESS, len(data)) + data)

    def close(self):
        if self.connection is not None:
            self.connection.shutdown(socket.SHUT_RDWR)
        self.listen.close()
        self.thread.join(timeout=2)
        if self.connection is not None:
            self.connection.close()

    def serve(self):
        try:
            self.connection, _ = self.listen.accept()
            self.send(HELLO, b"Gultall composite HID fixture".ljust(64, b"\0")
                      + struct.pack("<I", CAPABILITIES))
            with self.connection.makefile("rb") as stream:
                kind, size, _ = HELLO_HEADER.unpack(stream.read(HELLO_HEADER.size))
                hello = stream.read(size)
                assert kind == HELLO and struct.unpack_from("<I", hello, 64)[0] & CAPABILITIES == CAPABILITIES
                self.ready.set()
                while header := stream.read(HEADER.size):
                    kind, size, identifier = HEADER.unpack(header)
                    payload = stream.read(size)
                    if kind == CONTROL_PACKET:
                        self.control(payload, identifier)
                    elif kind == SET_CONFIGURATION:
                        self.send(CONFIGURATION_STATUS, bytes([SUCCESS, payload[0]]), identifier)
                    elif kind == START_INTERRUPT:
                        self.endpoints.add(payload[0])
                        self.send(INTERRUPT_STATUS, bytes([SUCCESS, payload[0]]), identifier)
                    elif kind == STOP_INTERRUPT:
                        self.endpoints.discard(payload[0])
                        self.send(INTERRUPT_STATUS, bytes([SUCCESS, payload[0]]), identifier)
                    elif kind == RESET:
                        self.endpoints.clear()
                    else:
                        raise ValueError(f"unexpected usbredir message {kind}")
        except (AssertionError, OSError, ValueError, struct.error) as error:
            self.error = error

    def control(self, payload, identifier):
        endpoint, request, request_type, _, value, index, length = CONTROL.unpack_from(payload)
        data = None
        if request == 6 and request_type in (0x80, 0x81):
            kind, number = divmod(value, 256)
            if kind == 1:
                data = DEVICE
            elif kind == 2:
                data = self.configuration
                if length >= len(data):
                    self.configurations.append(data)
            elif kind == 0x22 and index < len(self.reports):
                data = self.reports[index]
            elif kind == 3:
                if number == 0:
                    data = b"\x04\x03\x09\x04"
                elif number == 1:
                    name = "Composite HID Fixture".encode("utf-16-le")
                    data = bytes([len(name) + 2, 3]) + name
        elif request_type == 0x21 and request == 11 and index in self.protocols:
            self.protocols[index] = value & 0xff
            self.set_protocols.append((index, value & 0xff))
            data = b""
        elif request_type == 0xa1 and request == 3 and index in self.protocols:
            data = bytes([self.protocols[index]])
        status = STALL if data is None else SUCCESS
        response = (data or b"")[:length]
        self.send(CONTROL_PACKET, CONTROL.pack(endpoint, request, request_type, status,
                                               value, index, len(response)) + response, identifier)


class DelayedHub:
    """A 1-port USB 2.0 hub fixture that stalls port GET_STATUS past the
    xHCI timeout and then emits a late reply unless cancelled first."""

    def __init__(self, path, delay=1.35):
        self.delay = delay
        self.listen = socket.socket(socket.AF_UNIX)
        self.listen.bind(str(path))
        self.listen.listen(1)
        self.connection = None
        self.error = None
        self.ready = Event()
        self.stalled = Event()
        self.stop_wait = Event()
        self.writes = Lock()
        self.cancelled = 0
        self.late_sent = 0
        self.thread = Thread(target=self.serve, daemon=True)
        self.thread.start()

    def send(self, kind, body=b"", identifier=0):
        with self.writes:
            header = HELLO_HEADER if kind == HELLO else HEADER
            self.connection.sendall(header.pack(kind, len(body), identifier) + body)

    def plug(self):
        assert self.ready.wait(5), self.error
        types = bytes([0] + [255] * 15 + [0, 3] + [255] * 14)
        intervals = bytes([0] * 17 + [255] + [0] * 14)
        interfaces = bytes([0] * 18 + [0] * 14)
        packets = struct.pack("<32H", *([8] + [0] * 15 + [8, 1] + [0] * 14))
        self.send(ENDPOINTS, types + intervals + interfaces + packets)
        self.send(INTERFACES, struct.pack("<I", 1) + b"".join(
            bytes(pair).ljust(32, b"\0") for pair in [(0,), (9,), (0,), (0,)]))
        self.send(CONNECT, struct.pack("<BBBBHH", 1, 9, 0, 0, HUB_VENDOR, HUB_PRODUCT))

    def close(self):
        self.stop_wait.set()
        if self.connection is not None:
            try:
                self.connection.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
        self.listen.close()
        self.thread.join(timeout=3)
        if self.connection is not None:
            self.connection.close()

    def serve(self):
        try:
            self.connection, _ = self.listen.accept()
            self.send(HELLO, b"Gultall delayed hub fixture".ljust(64, b"\0")
                      + struct.pack("<I", CAPABILITIES))
            with self.connection.makefile("rb") as stream:
                kind, size, _ = HELLO_HEADER.unpack(stream.read(HELLO_HEADER.size))
                hello = stream.read(size)
                assert kind == HELLO and struct.unpack_from("<I", hello, 64)[0] & CAPABILITIES == CAPABILITIES
                self.ready.set()
                while header := stream.read(HEADER.size):
                    kind, size, identifier = HEADER.unpack(header)
                    payload = stream.read(size)
                    if kind == CONTROL_PACKET:
                        self.control(payload, identifier)
                    elif kind == SET_CONFIGURATION:
                        self.send(CONFIGURATION_STATUS, bytes([SUCCESS, payload[0]]), identifier)
                    elif kind == START_INTERRUPT:
                        self.send(INTERRUPT_STATUS, bytes([SUCCESS, payload[0]]), identifier)
                    elif kind == STOP_INTERRUPT:
                        self.send(INTERRUPT_STATUS, bytes([SUCCESS, payload[0]]), identifier)
                    elif kind == CANCEL_DATA_PACKET:
                        self.cancelled += 1
                    elif kind == RESET:
                        pass
                    else:
                        raise ValueError(f"unexpected usbredir message {kind}")
        except (AssertionError, OSError, ValueError, struct.error) as error:
            self.error = error

    def _delayed_reply(self, endpoint, request, request_type, value, index, length, identifier):
        if self.stop_wait.wait(self.delay):
            return
        try:
            response = (b"\x5a\x5a\x5a\x5a")[:length]
            self.send(
                CONTROL_PACKET,
                CONTROL.pack(endpoint, request, request_type, SUCCESS,
                             value, index, len(response)) + response,
                identifier,
            )
            self.late_sent += 1
        except OSError:
            pass

    def control(self, payload, identifier):
        endpoint, request, request_type, _, value, index, length = CONTROL.unpack_from(payload)
        if request_type == 0xa3 and request == 0 and index == 1:
            self.stalled.set()
            Thread(
                target=self._delayed_reply,
                args=(endpoint, request, request_type, value, index, length, identifier),
                daemon=True,
            ).start()
            return
        data = None
        if request == 6 and request_type == 0x80:
            kind, number = divmod(value, 256)
            if kind == 1:
                data = HUB_DEVICE
            elif kind == 2:
                data = HUB_CONFIGURATION
            elif kind == 3:
                if number == 0:
                    data = b"\x04\x03\x09\x04"
                elif number == 1:
                    name = "Delayed Hub Fixture".encode("utf-16-le")
                    data = bytes([len(name) + 2, 3]) + name
        elif request == 6 and request_type == 0xa0 and (value >> 8) == 0x29:
            data = HUB_DESCRIPTOR
        elif request_type == 0x23 and request in (1, 3):
            data = b""
        elif request_type == 0xa0 and request == 0:
            data = b"\x00\x00\x00\x00"
        status = STALL if data is None else SUCCESS
        response = (data or b"")[:length]
        self.send(CONTROL_PACKET, CONTROL.pack(endpoint, request, request_type, status,
                                               value, index, len(response)) + response, identifier)
