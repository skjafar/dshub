# DSHub Wire Protocol

This is the protocol of the datastream firmware library **0.5.1.0**. DSHub needs library 0.5.0.0 or later. It does not block a device with an older library, but it does not support it: see [Compatibility notes](#compatibility-notes).

This document describes what devices running the datastream library actually send and accept. It was written from the library sources (`datastream.h`, `datastream.c`, `dsRegisters.c`, `dsParameters.c`, `dsTCP.c`, `dsUDP.c`, `ds_default_config.h`). DSHub and the Python emulator follow it; [Compatibility notes](#compatibility-notes) lists firmware requirements and older library defects.

All multi-byte fields are **little-endian** unless stated otherwise.

A device can also send a continuous stream of samples over UDP. That is a separate protocol with its own port and version: see [Stream protocol](#stream-protocol).

---

## Transports

| Transport | Default port | Role |
|-----------|--------------|------|
| UDP | 22011 (`DS_UDP_PORT`) | Discovery and data, on the same socket |
| TCP | 22009 (`DS_TCP_PORT`) | Data |
| UDP | 22012 (`DS_STREAM_PORT`) | Optional sample stream, see [Stream protocol](#stream-protocol) |
| TCP | 22013 (`DS_CLI_PORT`) | Optional text CLI (`DS_CLI_ENABLE`, off by default); not used by DSHub |

Ports are build-time settings; the device reports its TCP and UDP data ports in its discovery response. Before library 0.5.1.0, the default ports were 2009, 2011, 2012 and 2013. In DSHub, the user can change the default ports for TCP, for UDP and discovery, and for the stream.

**TCP** serves **one client at a time**. The device accepts a second client, and then closes its connection with no reply, in approximately 50 ms (`DS_TCP_ACCEPT_POLL_MS`). Thus an open TCP connection does not show that the device serves the client: DSHub shows "Connected" only after the first reply. A client that connects again directly after its own close is served.

The device joins the parts of a frame, and one receive can contain many requests. DSHub sends one request at a time, as a whole frame with `TCP_NODELAY`. If the network stops, the device can keep the old connection for some time, and it closes each new connection until then.

**UDP** answers each datagram to the address and port it came from. A datagram is classified by its size:

| Datagram size | Handling |
|---------------|----------|
| Frame size (8 bytes, or 9 with CRC) | Data frame |
| 5 bytes | Discovery request; ignored without reply if the magic or command byte is wrong |
| Anything else | `PACKET_SIZE_ERROR` reply. The device reads at most one frame's worth of bytes, so a longer datagram is truncated and processed as a data frame. |

---

## Discovery

Enabled by `DS_AUTO_DETECTION_ENABLE` (on by default).

### Request (5 bytes, UDP broadcast → UDP data port)

```
Offset  Size  Field
  0      4    Magic       0xDEADBEEF (u32 LE, DS_DISCOVERY_MAGIC)
  4      1    Command     0x01 (DS_DISCOVERY_REQUEST)
```

### Response (44 bytes, UDP unicast to the requester's address and port)

```
Offset  Size  Field
  0      4    Magic              0xDEADBEEF (u32 LE)
  4      1    Command            0x02 (DS_DISCOVERY_RESPONSE)
  5      1    Board Type         DS_BOARD_TYPE (0 unknown, 1–3 custom by default)
  6      2    Firmware Version   u16 LE, DS_FIRMWARE_VERSION (default 0x0200)
  8      4    Board ID           u32 LE, DS_BOARD_ID
 12      4    IP Address         network byte order: bytes 12–15 read a.b.c.d
 16      2    TCP Data Port      u16 LE
 18      2    UDP Data Port      u16 LE
 20      6    MAC Address        6 raw bytes; all zero if the platform cannot report it
 26      2    Reserved           zero
 28     16    Board Name         ASCII, null-terminated, at most 15 characters
```

The IP address is the device's own interface address (0 if unavailable). The board name defaults to `DS_BOARD_NAME` and can be changed at run time; `WRITE_FLASH` persists it.

The host broadcasts the request on every non-loopback IPv4 interface and collects responses for 5 seconds.

---

## Data Frames

Requests and responses are **8 bytes**. If the firmware is built with `CRC8_ENABLE` (off by default), both are **9 bytes**: a CRC-8 byte follows the eight below. DSHub supports only the 8-byte format.

### Request (host → device)

```
Offset  Size  Field     Type
  0      2    Type      u16   — operation (see Operation Types)
  2      2    Address   u16   — register / parameter address, or system command code
  4      4    Value     u32   — write payload; ignored by reads
```

### Response (device → host)

```
Offset  Size  Field     Type
  0      2    Status    i16   — success code (≥ 0) or error (< 0)
  2      2    Address   u16   — echo of the request address
  4      4    Value     u32   — see below
```

The library declares `Value` as `u32`. DSHub handles it as `i32`; both carry the same 32 bits, and the map type decides how they are shown.

| Operation | Response `Value` |
|-----------|------------------|
| Read (register, parameter, system register) | The value read; 0 on error |
| Write register / parameter, success | Echo of the value written |
| Write, refused | 0 |
| `SYS_COMMAND` | Set by the command handler; 0 for built-in commands and on error |
| `CONTROL_INTERFACE` | 0 |
| `PACKET_SIZE_ERROR` | 0, with `Address` 0 |

### CRC-8 (optional)

Polynomial 0x07, initial value 0x00, no reflection, no final XOR, computed over the first 8 bytes. A request whose CRC does not match is answered with status `CRC_ERROR` (-9).

### Operation Types

| Type | Name in library | Description | Needs Control |
|------|-----------------|-------------|---------------|
| 0 | `ds_type_SYS_COMMAND` | System command; `Address` carries the command code | Yes |
| 1 | `ds_type_READ_REGISTER` | Read user register at `Address` | No |
| 2 | `ds_type_WRITE_REGISTER` | Write `Value` to user register at `Address` | Yes |
| 3 | `ds_type_READ_PARAMETER` | Read parameter at `Address` | No |
| 4 | `ds_type_WRITE_PARAMETER` | Write `Value` to parameter at `Address` | Yes |
| 5 | `ds_type_CONTROL_INTERFACE` | `Value` 0 releases Control. Each other value takes Control for the transport this request arrived on | — |
| 6 | `ds_type_READ_SYSTEM_REGISTER` | Read library system register at `Address` | No |
| 7 | `ds_type_WRITE_SYSTEM_REGISTER` | Always refused with `PERMISSION_ERROR` | — |
| 8–99 | — | Reserved for the library. Like 100 and above, passed to the firmware's `dsProcessUserDefinedType()`, which answers `INPUT_TYPE_ERROR` unless the firmware handles them | — |
| 100–65535 | `ds_type_USER_DEFINED_START`… | Application-defined; firmware that does not handle them answers `INPUT_TYPE_ERROR` | Firmware-defined |

### Status Codes

| Status | Library name | Meaning |
|--------|--------------|---------|
|  0 | `SYS_COMMAND_OK` | System command executed |
|  1 | `READ_REGISTER_OK` | Register read — **also returned for system register reads** |
|  2 | `WRITE_REGISTER_OK` | Register written |
|  3 | `READ_PARAMETER_OK` | Parameter read |
|  4 | `WRITE_PARAMETER_OK` | Parameter written |
|  5 | `CONTROL_INTERFACE_OK` | Control taken or released |
| -1 | `SYS_COMMAND_ERROR` | Unknown system command, or the command handler failed |
| -2 | `INPUT_TYPE_ERROR` | Unknown operation type |
| -3 | `PACKET_SIZE_ERROR` | Datagram had the wrong length (UDP) |
| -4 | `ADDRESS_OUT_OF_RANGE_ERROR` | Address past the end of the addressed map |
| -5 | `PERMISSION_ERROR` | Write to a read-only register, or `WRITE_SYSTEM_REGISTER` |
| -6 | `CONTROL_INTERFACE_ERROR` | This transport does not hold Control (write or command), Take Control came from an unregistered task, or a release came when nobody had Control |
| -7 | `SYNTAX_ERROR` | Defined for the CLI; not sent on data frames by the library |
| -8 | `PARAMETERS_ERROR` | Defined for the CLI; not sent on data frames by the library |
| -9 | `CRC_ERROR` | CRC mismatch (only with `CRC8_ENABLE`). The reply's CRC byte and `Value` are not updated |
| -10 | `VALUE_ERROR` | The firmware does not permit this value. Nothing is written |

Every response with a negative status increments `DS_ERROR_COUNT` (when statistics are enabled).

Checks are made in this order: Control first, then the address, then read-only protection, then the value. A write to a read-only register from a transport without Control therefore returns -6, not -5.

`tests/protocol-vectors.json` lists request and response frames; `cargo test --test conformance -- --ignored` replays them against the emulator, or against a device on a bench with `DSHUB_CONFORMANCE_ADDR=ip:port`. The vectors follow the library's behaviour, including its fixed `SYS_COMMAND` status.

---

## Address spaces

Registers, parameters and system registers are three separate address spaces, each indexed from 0 in 32-bit words.

- **User registers** (types 1 and 2): the first `DS_REGISTERS_READ_ONLY_COUNT` registers are read-only from the wire; the rest are read/write. Firmware updates read-only registers itself. The firmware can refuse a value for a read/write register (`dsRegisterValidateCallback()`): the reply is then `VALUE_ERROR`, and the register keeps its value. By default, it accepts each value.
- **Parameters** (types 3 and 4): all writable. The firmware can refuse a value (`dsParameterValidateCallback()`), as for registers. `READ_FLASH` and `WRITE_FLASH` load and store them.
- **System registers** (types 6 and 7): owned by the library, read-only from the wire.

The firmware's register and parameter layout is defined in its `ds_app_register_names.h` / `ds_app_parameter_names.h`; DSHub's map files must describe the same layout. Firmware may run callbacks on every register or parameter read and write.

### System Registers

| Address | Name | Description |
|---------|------|-------------|
| 0 | `DS_PACKET_COUNT` | Data frames received with a valid CRC |
| 1 | `DS_ERROR_COUNT` | Responses with a negative status |
| 2 | `CONTROL_INTERFACE` | Transport that holds Control (see below) |
| 3 | `COUNTER_1HZ` | A 1 Hz counter. The library does not advance it; the application must, so it only counts seconds if the firmware does so |

`DS_PACKET_COUNT` and `DS_ERROR_COUNT` exist only when the firmware is built with `DS_STATS_ENABLE` (the default). Without it the space shrinks to `CONTROL_INTERFACE` at 0 and `COUNTER_1HZ` at 1. DSHub's heartbeat assumes the default layout.

### Control Interface Values

| Value | Interface |
|-------|-----------|
| 0 | `UNDECIDED` — nobody holds Control (at power-on, and after a release) |
| 1 | `TCP_DATASTREAM` |
| 2 | `UDP_DATASTREAM` |
| 101 | `TCP_CLI` (optional CLI) |
| 102 | `USB` (example application interface) |
| 103 | The control panel (SCE-CC) |
| 100+ | Other application-defined interfaces |

---

## Control

Control decides which interface may write and send system commands. Reads never need it.

- **Take Control** (type 5) gives Control to the task that received the request: the TCP datastream task, the UDP datastream task, or another registered interface. The `Value` must not be 0. DSHub sends 1 for TCP and 2 for UDP, but the transport decides who gets Control, not the value.
- **Release Control** (type 5 with `Value` 0) sets `CONTROL_INTERFACE` to 0, also if a different interface has Control. If nobody has Control, the reply is -6.
- **CAUTION: a library before 0.5.0.0 ignores the value, so a release takes Control there.** DSHub reads the owner after a release and tells the user if this occurred.
- Control belongs to the **transport task, not to a client**. On TCP, it ends with the connection, and the next client must take Control itself. On UDP there is no connection: all UDP clients share one Control, and it stays until a release or until a different interface takes it.
- A request from a task that never registered (not normally reachable from the network) is refused with -6 and changes nothing.

How DSHub uses this:

- DSHub holds Control only after its own Take Control on the present connection. On UDP, another client can have the same Control.
- Before a release, DSHub reads the owner. If the owner changed, DSHub sends no release.
- When DSHub disconnects or ends, it releases the Control that it took, on TCP and UDP. It waits at most 100 ms for this.

---

## SYS_COMMAND (Type 0)

`SYS_COMMAND` frames carry their command code in the `Address` field and an argument in `Value`. They require Control; without it the reply is -6.

### Library commands (65000–65535)

| Code | Name | Effect |
|------|------|--------|
| 65000 | `READ_FLASH` | Reload parameters and the board name from flash |
| 65001 | `WRITE_FLASH` | Store parameters and the board name to flash |
| 65002 | `RESET_FIRMWARE` | Restart the device (ESP32 and STM32). The reset happens before a reply is sent, so the host sees the connection drop rather than an acknowledgement |

### Application commands (0–64999)

Any other code is passed to the firmware's `dsProcessUserSysCommand(command, inValue, &outValue, &reply)`. The firmware chooses the reply status (normally 0 or -1) and the response `Value`. Codes the firmware does not handle return -1 (`SYS_COMMAND_ERROR`).

The bundled emulator implements this CNC catalogue:

| Codes | Command |
|-------|---------|
| 0 / 1 | Enable / disable all motors |
| 2–4 / 5–7 | Enable / disable motor X / Y / Z |
| 8 / 9 | Enable / disable spindle |
| 10 / 11–13 | Home all axes / X / Y / Z |
| 14 / 15 / 16 | Emergency stop / reset E-stop / clear errors |
| 20 / 21 | Jog X positive / negative by `JOG_DISTANCE` |
| 22 / 23 | Jog Y positive / negative |
| 24 / 25 | Jog Z positive / negative |

---

## Connection Lifecycle

1. **Discover** (optional) — UDP broadcast; collect responses for 5 s. A firewall on the computer can drop the replies, because they come from an address that got no request. The user can then start a scan that sends the request to each address of one network.
2. **Connect** — TCP `connect()` to the TCP data port, or send datagrams to the UDP data port. DSHub then reads `CONTROL_INTERFACE`, and the first reply completes the connection.
3. **Take Control** — send type 5 before any write or system command.
4. **Read / Write** — types 1–4 and 6, one request at a time.
5. **Heartbeat** — DSHub reads `CONTROL_INTERFACE` (type 6, address 2) every second to detect a lost device and to see whether another interface has taken Control.
6. **Disconnect** — release Control, then close the TCP socket or stop sending datagrams (see [Control](#control)).

DSHub sends all requests for a connection through one queue, so only one request is ever in flight.

---

## Conventions

### Float values

The 32-bit `Value` field carries IEEE 754 `float` values by bit pattern, not numeric conversion. An entry declared `float` in a map file is sent and received as its raw 32 bits. DSHub's implementation is `Entry::decode` / `Entry::encode` in [crates/core/src/model.rs](crates/core/src/model.rs); the emulator uses `struct.pack('<i', ...)` / `struct.unpack('<f', ...)`.

### Map files

Register and parameter names are defined in plain-text map files, not in the protocol. See [assets/maps/](assets/maps/) for examples and `parse_map` in [crates/core/src/model.rs](crates/core/src/model.rs) for the grammar. In a register map, the read-only section must match the firmware's `DS_REGISTERS_READ_ONLY_COUNT`; writes to read-only addresses return `PERMISSION_ERROR`.

### Endianness

Every multi-byte field is little-endian, except the discovery IP address, which is in network byte order (its four bytes read in dotted-quad order).

---

## Stream protocol

The sample stream has its own document in the library: [stream-protocol.md](https://github.com/skjafar/datastream/blob/42e4912/docs/stream-protocol.md), protocol version 1. At this commit, it is on the library branch `ds/udp-streaming`. This document does not repeat it. The main facts:

- The host sends DESCRIBE, SUBSCRIBE, RENEW, UNSUBSCRIBE and STATUS to UDP port 22012. The device sends the data to the address and the port of the subscriber.
- A device has one subscriber at a time. The subscription ends if the host does not renew its lease.
- A subscription does not need Control, and it does not use the TCP or UDP data connection.

DSHub implements it in [crates/core/src/backend/stream/](crates/core/src/backend/stream/). `tests/stream-vectors.json` has byte vectors from the device core of the library.

---

## Compatibility notes

DSHub and the bundled emulator follow this document. The emulator has the rules of library 0.3.3.1 also (`--library 0.3`). Remaining limits and firmware requirements:

| Area | Library | DSHub | Effect |
|------|---------|-------|--------|
| Library before 0.5.1.0 | The default ports are 2009, 2011 and 2012 | Uses 22009, 22011 and 22012 | The scan does not find the device. Update the firmware, or change the default ports in DSHub |
| Library before 0.5.0.0 | A release takes Control. Control stays after a TCP client leaves | Not supported | DSHub cannot release Control, and tells the user. Update the firmware |
| Library before 0.3.5.0 | A second TCP client is refused or waits | Not supported | DSHub shows that the connection failed |
| CRC-8 frames | Optional 9-byte frames | Not supported | Build firmware with `CRC8_ENABLE 0` |
| System registers without statistics | `CONTROL_INTERFACE` moves to address 0 | Reads address 2 | Build firmware with `DS_STATS_ENABLE 1` |

---

## Reference

- Firmware library: datastream 0.5.1.0 (`include/datastream.h`, `src/datastream.c`, `src/dsTCP.c`, `src/dsUDP.c`)
- Rust constants: [crates/core/src/backend/types.rs](crates/core/src/backend/types.rs)
- TCP/UDP communicator: [crates/core/src/backend/communicator.rs](crates/core/src/backend/communicator.rs)
- Sample stream: [crates/core/src/backend/stream/](crates/core/src/backend/stream/)
- Discovery scanner: [crates/core/src/backend/scanner.rs](crates/core/src/backend/scanner.rs)
- Python constants and the CNC catalogue: [emulator/dshub_emulator.py](emulator/dshub_emulator.py)
- Emulator guide: [emulator/README.md](emulator/README.md)
