"""Deterministic CNC and wire-contract regression tests (standard library only)."""
import contextlib
import importlib.util
import io
import json
import pathlib
import struct
import socket
import threading
import time
from unittest.mock import patch
import unittest

spec = importlib.util.spec_from_file_location('device', pathlib.Path(__file__).parents[1] / 'emulator/dshub_emulator.py')
d = importlib.util.module_from_spec(spec)
spec.loader.exec_module(d)


class CNCBehavior(unittest.TestCase):
    def setUp(self):
        # The rules of library 0.3; the class LibraryRules has the present ones.
        self.device = d.DSHubEmulator(library='0.3')
        self.c = self.device.cnc_controller
        self.r = self.device.user_registers
        self.p = self.device.parameters

    def ticks(self, seconds):
        for _ in range(int(seconds * 100)):
            self.c.update(.01)

    def packet(self, cmd, address=0, value=0, interface='TCP'):
        with contextlib.redirect_stdout(io.StringIO()):
            response = self.device._process_packet(struct.pack('<HHi', cmd, address, value), interface, ('127.0.0.1', 12345))
        if response is d.RESTART:
            return None
        return struct.unpack('<hHi', response)

    def test_all_axis_commands_jog_feedback_and_disable(self):
        for i, axis in enumerate('XYZ'):
            self.assertEqual(self.c.handle_sys_command(2 + i, 0), 0)
            self.assertTrue(self.c.motors[axis].enabled)
            self.c.handle_sys_command(20 + i * 2, 0)
            self.assertEqual(self.r.read(10 + i), 100)
            self.ticks(.2)
            self.assertGreater(self.c.motors[axis].position, 0)
            self.assertEqual(self.c.state, d.STATE_RUNNING)
            self.c.handle_sys_command(21 + i * 2, 0)
            self.assertEqual(self.r.read(10 + i), 0)
            self.c.handle_sys_command(5 + i, 0)
            self.assertFalse(self.c.motors[axis].enabled)
        self.c.handle_sys_command(0, 0)
        self.assertTrue(all(m.enabled for m in self.c.motors.values()))
        self.c.handle_sys_command(1, 0)
        self.ticks(2)
        self.assertTrue(all(m.velocity == 0 for m in self.c.motors.values()))

    def test_homing_from_disabled_position_keeps_targets_until_settled(self):
        for i, m in enumerate(self.c.motors.values()):
            m.position = 500 + i * 100
            self.p.write(22 + i, -100 * i)
            self.r.write(10 + i, 5000)
        self.c.handle_sys_command(10, 0)
        self.ticks(60)
        self.assertEqual(self.c.state, d.STATE_READY)
        for i, m in enumerate(self.c.motors.values()):
            self.assertAlmostEqual(m.position, -100 * i, delta=.5)
            self.assertEqual(self.r.read(10 + i), -100 * i)
        for i, axis in enumerate('XYZ'):
            self.c.motors[axis].position = 50
            self.c.handle_sys_command(11 + i, 0)
            self.ticks(60)
            self.assertEqual(self.c.state, d.STATE_READY)

    def test_moves_stop_on_target_without_overshoot(self):
        self.c.handle_sys_command(0, 0)
        for target in (5000, -3000, 37, 0):
            start = self.c.motors['X'].position
            self.r.write(10, target)
            worst = 0.0
            for _ in range(1000):
                self.c.update(.01)
                x = self.c.motors['X'].position
                worst = max(worst, (x - target) if target > start else (target - x))
                if self.c.motors['X'].at(target):
                    break
            self.assertTrue(self.c.motors['X'].at(target), target)
            self.assertLess(worst, .5, target)
        self.assertEqual(self.c.state, d.STATE_READY)

    def test_homing_moves_off_the_switch_even_from_home_and_sets_the_home_value(self):
        # An axis already at its home position still seeks, backs off and
        # approaches the switch, so homing is visible and reported.
        self.p.write(22, 250)
        self.assertEqual(self.c.handle_sys_command(11, 0), 0)
        self.assertTrue(self.c.motors['X'].enabled)
        self.c.update(.01)
        self.assertEqual(self.c.state, d.STATE_HOMING)
        furthest = 0.0
        for _ in range(500):
            self.c.update(.01)
            furthest = max(furthest, self.c.motors['X'].position)
            if self.c.state != d.STATE_HOMING:
                break
        self.assertGreater(furthest, 100)
        self.assertEqual(self.c.state, d.STATE_READY)
        self.assertEqual(self.c.motors['X'].get_encoder(), 250)
        self.assertEqual(self.r.read(10), 250)
        # Homing again from the new frame lands on the same value.
        self.c.handle_sys_command(11, 0)
        self.ticks(3)
        self.assertEqual(self.c.motors['X'].get_encoder(), 250)

    def test_a_homing_axis_ignores_written_targets_and_refuses_jogs(self):
        self.packet(5, 0, 1)  # Take Control over TCP
        self.p.write(22, 250)
        self.c.handle_sys_command(11, 0)
        # Like dsSetRegister(), the write is accepted; homing overrides it.
        self.assertEqual(self.packet(2, 10, 5000), (2, 10, 5000))
        self.assertEqual(self.c.handle_sys_command(20, 0), -1)
        self.assertEqual(self.packet(2, 11, 100)[0], 2)
        self.ticks(3)
        self.assertEqual(self.c.motors['X'].get_encoder(), 250)
        self.assertEqual(self.r.read(10), 250)
        self.assertEqual(self.packet(2, 10, 100)[0], 2)

    def test_writes_during_estop_are_accepted_and_replaced_on_reset(self):
        self.packet(5, 0, 1)
        self.packet(0, 0)
        self.packet(0, 14)
        self.assertEqual(self.packet(2, 10, 4000), (2, 10, 4000))
        self.ticks(1)
        self.assertEqual(self.c.motors['X'].get_encoder(), 0)
        self.packet(0, 15)
        self.assertEqual(self.r.read(10), 0)

    def test_parameters_drive_motion_and_spindle_clamps(self):
        self.p.write(0, 25)
        self.p.write(3, 50)
        self.p.write(6, struct.unpack('<i', struct.pack('<f', 3.25))[0])
        self.c.handle_sys_command(0, 0)
        self.r.write(10, 1000)
        self.ticks(2)
        self.assertLessEqual(abs(self.c.motors['X'].velocity), 25)
        self.assertEqual(self.c.motors['X'].kp, 3.25)
        self.p.write(18, 1000)
        self.p.write(19, 500)
        self.r.write(13, 5000)
        self.c.handle_sys_command(8, 0)
        self.ticks(1)
        self.assertAlmostEqual(self.c.spindle.rpm, 500)
        self.ticks(3)
        self.assertEqual(self.c.spindle.rpm, 1000)
        self.c.handle_sys_command(9, 0)
        self.ticks(3)
        self.assertEqual(self.c.spindle.rpm, 0)

    def test_estop_latches_blocks_commands_and_never_reverses_velocity(self):
        self.c.handle_sys_command(0, 0)
        self.r.write(10, 1000)
        self.ticks(.5)
        self.c.handle_sys_command(14, 0)
        for cmd in [0, 2, 3, 4, 8, 10, 11, 12, 13, 20, 21, 22, 23, 24, 25]:
            self.assertEqual(self.c.handle_sys_command(cmd, 0), -1)
        self.ticks(2)
        self.assertEqual(self.c.state, d.STATE_E_STOP)
        self.assertEqual(self.c.motors['X'].velocity, 0)
        self.c.handle_sys_command(16, 0)
        self.assertEqual(self.c.state, d.STATE_E_STOP)
        self.c.handle_sys_command(15, 0)
        self.assertEqual(self.c.state, d.STATE_IDLE)
        self.assertTrue(all(not m.enabled for m in self.c.motors.values()))

    def test_flash_load_save_and_firmware_reset(self):
        self.packet(5, 0, 1)
        self.packet(4, 0, 123)
        self.packet(0, 65001)
        self.packet(4, 0, 456)
        self.packet(0, 65000)
        self.assertEqual(self.p.read(0), 123)
        self.packet(0, 0)
        # The device restarts before it can reply.
        self.assertIsNone(self.packet(0, 65002))
        self.assertEqual(self.p.read(0), 123)
        self.assertEqual(self.device.cnc_controller.state, d.STATE_IDLE)
        self.assertTrue(all(not m.enabled for m in self.device.cnc_controller.motors.values()))
        self.assertEqual(self.packet(6, 2)[2], 0)

    def test_tcp_reads_one_frame_at_a_time_like_the_library(self):
        server, client = socket.socketpair()
        client.settimeout(2)
        self.device.running = True
        self.device.tcp_client_active.set()
        worker = threading.Thread(target=self.device._handle_tcp_client,
                                  args=(server, ('127.0.0.1', 12345)))
        worker.start()

        def replies(n):
            data = b''
            while len(data) < 8 * n:
                data += client.recv(8 * n - len(data))
            return [struct.unpack('<hHi', data[i:i + 8]) for i in range(0, len(data), 8)]
        try:
            # A partial frame is answered with PACKET_SIZE_ERROR and discarded.
            client.sendall(struct.pack('<HHi', 5, 0, 1)[:3])
            self.assertEqual(replies(1), [(-3, 0, 0)])
            # Whole frames arriving together are answered one by one.
            client.sendall(struct.pack('<HHi', 5, 0, 1) + struct.pack('<HHi', 2, 10, 321)
                           + struct.pack('<HHi', 1, 10, 0))
            self.assertEqual(replies(3), [(5, 0, 0), (2, 10, 321), (1, 10, 321)])
            # Reset firmware drops the connection without a reply.
            client.sendall(struct.pack('<HHi', 0, 65002, 0))
            self.assertEqual(client.recv(8), b'')
        finally:
            self.device.running = False
            client.close()
            worker.join(timeout=3)
            self.assertFalse(worker.is_alive())
            self.assertFalse(self.device.tcp_client_active.is_set())

    def test_updated_emulator_over_real_tcp_udp_and_discovery(self):
        # Reserve independent ports so a developer's running device is untouched.
        with socket.socket() as reserve:
            reserve.bind(('127.0.0.1', 0))
            tcp_port = reserve.getsockname()[1]
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as reserve:
            reserve.bind(('127.0.0.1', 0))
            udp_port = reserve.getsockname()[1]
        with patch.object(d, 'OLD_TCP_PORT', tcp_port), patch.object(d, 'OLD_UDP_PORT', udp_port):
            self.device.start()
            try:
                deadline = time.monotonic() + 3
                while True:
                    try:
                        tcp = socket.create_connection(('127.0.0.1', tcp_port), timeout=1)
                        break
                    except ConnectionRefusedError:
                        if time.monotonic() >= deadline:
                            raise
                        time.sleep(.01)
                with tcp, socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
                    tcp.settimeout(2)
                    # One TCP client at a time: a second one is closed.
                    with socket.create_connection(('127.0.0.1', tcp_port), timeout=2) as second:
                        try:
                            self.assertEqual(second.recv(8), b'')
                        except ConnectionResetError:
                            pass
                    udp.settimeout(2)
                    udp.sendto(struct.pack('<IB', d.DS_DISCOVERY_MAGIC, 1), ('127.0.0.1', udp_port))
                    discovery = udp.recv(1024)
                    self.assertEqual(struct.unpack('<IB', discovery[:5]), (d.DS_DISCOVERY_MAGIC, 2))
                    self.assertEqual(struct.unpack('<HH', discovery[16:20]), (tcp_port, udp_port))
                    # 44-byte ds_discovery_response_t: MAC at 20, reserved 26-27, name at 28.
                    self.assertEqual(len(discovery), 44)
                    self.assertEqual(discovery[26:28], b'\x00\x00')
                    self.assertEqual(discovery[28:44].rstrip(b'\x00'), self.device.board_name.encode()[:15])
                    for transport, owner in [(tcp, 1), (udp, 2)]:
                        def exchange(cmd, address, value=0):
                            packet = struct.pack('<HHi', cmd, address, value)
                            if owner == 1:
                                transport.sendall(packet)
                                data = b''
                                while len(data) < 8:
                                    data += transport.recv(8 - len(data))
                            else:
                                transport.sendto(packet, ('127.0.0.1', udp_port))
                                data = transport.recv(8)
                            return struct.unpack('<hHi', data)
                        self.assertEqual(exchange(5, 0, owner)[0], 5)
                        self.assertEqual(exchange(0, 0)[0], 0)
                        self.assertEqual(exchange(2, 10, 1000)[0], 2)
                        time.sleep(.1)
                        self.assertGreater(exchange(1, 1)[2], 0)
                        self.assertEqual(exchange(1, 0)[2], d.STATE_RUNNING)
                        self.assertEqual(exchange(0, 14)[0], 0)
                        self.assertLess(exchange(0, 0)[0], 0)
                        time.sleep(.15)
                        self.assertEqual(exchange(1, 0)[2], d.STATE_E_STOP)
                        self.assertEqual(exchange(0, 15)[0], 0)
            finally:
                self.device.stop()
                time.sleep(.02)

    def test_protocol_permissions_addresses_parameters_and_both_transports(self):
        # Without Control: CONTROL_INTERFACE_ERROR, as the datastream library answers.
        self.assertEqual(self.packet(2, 10, 100)[0], -6)
        self.assertEqual(self.packet(0, 0, 0)[0], -6)
        for interface, owner in [('TCP', 1), ('UDP', 2)]:
            # Control goes to the requesting transport whatever the value says.
            self.assertEqual(self.packet(5, 0, 0, interface), (5, 0, 0))
            self.assertEqual(self.packet(2, 10, -123, interface), (2, 10, -123))
            self.assertEqual(self.packet(1, 10, 0, interface), (1, 10, -123))
            for address in range(10):
                self.assertEqual(self.packet(2, address, 1, interface)[0], -5)
            for cmd in [1, 3, 6]:
                self.assertEqual(self.packet(cmd, 500, 0, interface)[0], -4)
            self.assertEqual(self.packet(4, 30, 1, interface)[0], -4)
            # Like dsSetParameter(), any value in range is stored.
            self.assertEqual(self.packet(4, 0, -1, interface), (4, 0, -1))
            self.assertEqual(self.packet(7, 0, 1, interface)[0], -5)
            self.assertEqual(self.packet(0, 0, 0, interface)[0], 0)
            self.assertLess(self.packet(0, 999, 0, interface)[0], 0)
            self.assertEqual(self.packet(6, 2, 0, interface), (1, 2, owner))
            self.assertEqual(self.packet(42, 0, 0, interface)[0], -2)
        # The controller uses defaults for values it cannot use.
        nan = struct.unpack('<i', struct.pack('<f', float('nan')))[0]
        self.assertTrue(self.p.write(6, nan))
        self.assertEqual(self.p.usable(6), self.p.defaults[6])
        self.assertEqual(self.p.usable(0), self.p.defaults[0])
        # A negative jog distance does not move the axis backwards.
        self.assertTrue(self.r.write(14, -1))
        before = self.r.read(10)
        self.c.handle_sys_command(0, 0)
        self.c.handle_sys_command(20, 0)
        self.assertEqual(self.r.read(10), before)


class LibraryRules(unittest.TestCase):
    """The rules of datastream library 0.5.1.0 (`--library 0.5`)."""
    def setUp(self):
        with contextlib.redirect_stdout(io.StringIO()):
            self.device = d.DSHubEmulator(library='0.5')
        self.assertEqual((self.device.tcp_port, self.device.udp_port), (22009, 22011))
        # Independent ports, so that a running device is not disturbed.
        with socket.socket() as tcp, socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
            tcp.bind(('127.0.0.1', 0))
            udp.bind(('127.0.0.1', 0))
            self.device._tcp_port = tcp.getsockname()[1]
            self.device._udp_port = udp.getsockname()[1]
        self.device.start()
        self.addCleanup(self.device.stop)

    def connect(self):
        for _ in range(200):
            try:
                client = socket.create_connection(('127.0.0.1', self.device.tcp_port), timeout=2)
                self.addCleanup(client.close)
                return client
            except ConnectionRefusedError:
                time.sleep(.01)
        self.fail('no connection')

    def reply(self, client):
        data = b''
        while len(data) < 8:
            part = client.recv(8 - len(data))
            self.assertTrue(part, 'the device closed the connection')
            data += part
        return struct.unpack('<hHi', data)

    def test_protocol_vectors(self):
        vectors = json.loads((pathlib.Path(__file__).parent / 'protocol-vectors.json').read_text())
        client = self.connect()
        for v in vectors['vectors'] + vectors['vectors_0_5']:
            client.sendall(struct.pack('<HHi', *v['request']))
            for want, got in zip(v['response'], self.reply(client)):
                if want is not None:
                    self.assertEqual(got, want, v['name'])

    def test_partial_and_joined_packets(self):
        client = self.connect()
        take, read = struct.pack('<HHi', 5, 0, 1), struct.pack('<HHi', 6, 2, 0)
        client.sendall(take[:3])
        time.sleep(.05)
        client.sendall(take[3:] + read + read[:5])
        self.assertEqual(self.reply(client), (5, 0, 0))
        self.assertEqual(self.reply(client), (1, 2, 1))
        client.sendall(read[5:])
        self.assertEqual(self.reply(client), (1, 2, 1))

    def test_tcp_control_ends_with_the_connection_and_a_second_client_is_closed(self):
        first = self.connect()
        first.sendall(struct.pack('<HHi', 5, 0, 1))
        self.assertEqual(self.reply(first)[0], 5)
        second = self.connect()
        try:
            self.assertEqual(second.recv(8), b'')
        except ConnectionResetError:
            pass
        self.assertEqual(self.device.system_registers.read(2), 1)
        first.close()
        time.sleep(.1)
        self.assertEqual(self.device.system_registers.read(2), 0)
        # The Control of a different interface does not change.
        third = self.connect()
        self.device.system_registers.set_control_interface(d.CONTROL_UDP_DATASTREAM)
        third.close()
        time.sleep(.1)
        self.assertEqual(self.device.system_registers.read(2), 2)


if __name__ == '__main__':
    unittest.main()
