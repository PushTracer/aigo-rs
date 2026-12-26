# Byyeetek / AIGO USB LCD Protocol Specification (English)

[简体中文](protocol.zh-CN.md) · **English**

This document specifies the USB HID protocol used by **Byyeetek / AIGO** AIO cooler LCD displays and chassis secondary screens. All descriptors, framing rules, control commands, and realtime streaming packet layouts below were verified on hardware with the **AIGO Bingpo R360** (`VID 0x1D6B / PID 0x011D`, firmware `V1.2.7`, App `V1.0.1`).

---

## 1. USB HID Transport Layer

### 1.1 Device Descriptors & Endpoints (`0x1D6B:0x011D`)

Captured via USBPcap:

| Field | Value | Description |
| --- | --- | --- |
| `bcdUSB` | `0x0200` | USB 2.0 High-Speed |
| `idVendor` | `0x1D6B` | Reused Linux Foundation VID; manufacturer string `"Aigo Inc."` |
| `idProduct` | `0x011D` | Project code `C03P05S0273` (`320×320` 1:1) |
| `bcdDevice` | `0x0100` | Device version 1.00 |
| `bMaxPower` | `250 mA` | `0x7D × 2 mA` |
| Interface 0 | Class `0x03` (HID) | SubClass `0x00`, Protocol `0x00` |
| Endpoint `0x81` **IN** | Interrupt, `wMaxPacketSize = 1024`, `bInterval = 4` | Device → Host control responses |
| Endpoint `0x01` **OUT** | Interrupt, `wMaxPacketSize = 1024`, `bInterval = 1` | Host → Device control requests & realtime video |

### 1.2 Host Write Buffer Layout

- On Windows (`hidapi` / `node-hid` / raw `WriteFile`), each write is **1025 bytes**:
  - Byte `0`: HID Report ID `0x00` (stripped by the Windows HID stack)
  - Bytes `1..1024`: 1024-byte HID report payload (zero-padded)
- Each USB Interrupt OUT packet on the wire is **1024 bytes**.

---

## 2. Control Plane Framing: `MessageFrame`

```text
+------+-------------------+-----------------------+----------+------+
| 0x5A | total_len (u16BE) | escaped(payload_bytes)| checksum | 0x5A |
+------+-------------------+-----------------------+----------+------+
  1 B         2 B                 variable               1 B       1 B
```

1. **Header / Footer**: Fixed `0x5A`.
2. **`total_len` (u16 BE)**: `len(unescaped_payload) + 5` (before byte escaping).
3. **Byte Escaping** (applied only to `payload_bytes`):
   - `0x5A` → `0x5B 0x01`
   - `0x5B` → `0x5B 0x02`
4. **Checksum (1 byte)** (verified on 5/5 captured control frames):
   ```text
   checksum = ((total_len >> 8) + (total_len & 0xFF) + sum(unescaped_payload)) & 0xFF
   ```
5. **Zero Padding**: Trailing bytes in the 1024-byte report are padded with `0x00`.

### Escape Example (`conn` response)

- JSON bracket `[` (`0x5B`) escapes to `5B 02`.
- Letter `Z` (`0x5A`) inside serial numbers escapes to `5B 01`.
- Unescaped payload 304 B → `total_len = 309 (0x0135)`, escaped wire frame 311 B.

---

## 3. HTTP/1-Like Text Control Protocol

Request format:
```text
<METHOD> <command> 1\r\n
SeqNumber=<int>\r\n
Date=<unix_ms>\r\n
[ContentType=json\r\n]
[ContentLength=<byte_len>\r\n]
\r\n
[<body>]
```

Response format:
```text
1 <status_code>\r\n
AckNumber=<seq + 1>\r\n
[ContentType=json\r\n]
[ContentLength=<byte_len>\r\n]
\r\n
[<body>]
```

### Verified Commands

- `POST conn 1`: Handshake returning JSON containing `attribute`, `OS`, `productId`, `version`, `space` (free KB), `brightness`, `degree`, `sn`, `osdState`, `mode`, `logo`, `timeout`.
- `POST power 1` + `{"event":"resume"}` / `{"event":"suspend"}`: Wake / suspend LCD display.
- `STATE all 1` + `{"heartbeat":1}`: Keep-alive heartbeat & state sync.
- `POST realtimeDisplay 1` + `{"enable":true|false}`: Toggle realtime JPEG stream mode.
- `POST brightness 1` + `{"value":0..100}`: Screen brightness (verified: `"brightness"` returns `400`; must use `"value"`).
- `POST rotate 1` + `{"degree":0|90|180|270}`: Screen rotation angle.
- `POST timeout 1` + `{"value":<secs>}`: Sleep timeout (verified: missing `"value"` sets firmware timeout to `2147483647`).
- `POST mode 1` + `{"value":<u8>}`: Display mode (verified: missing `"value"` sets firmware mode to `2147483647`).
- `POST displayInSleep 1` + `{"enable":true|false}`: Control whether LCD stays on during sleep/shutdown (`200 OK`).

### Full Identified Command Set (18)

`conn` (verified), `power` (verified), `all` (verified), `realtimeDisplay` (verified), `brightness` (verified), `rotate` (verified), `timeout` (verified), `mode` (verified), `displayInSleep` (`200 OK`), `reboot`, `recovery`, `sysinfoDisplay`, `config`, `waterBlockScreen`, `waterBlockScreenId`, `fanLCDSet`, `mediaDelete`, `snSet`.

---

## 4. Realtime Image Stream: `DataFrameTLV`

After enabling `realtimeDisplay`, the host streams **`DataFrameTLV`** packets directly to Interrupt OUT EP `0x01` (**no `0x5A` framing, no `0x5B` escaping, no checksum, no per-packet ACK**):

```text
Offset   Size    Field          Description
------   -----   ------------   ----------------------------------------------------
0x00     1       tag            0x5C (DataFrameTLV start tag)
0x01     2       length         u16 BE = 21 + chunk_len (1021 = 0x03FD when full)
0x03     1       seq_sec        u8, matches local clock seconds 0..59
0x04     2       total_blocks   u16 BE = ceil(jpeg_len / 1000)
0x06     2       block_index    u16 BE, 0..total_blocks - 1
0x08     1       media_type     0x01 (realtime JPEG frame)
0x09     15      reserved       15 × 0x00
0x18     ≤1000   jpeg_chunk     Raw JPEG slice (SOI FF D8 FF ... EOI FF D9)
Tail     pad     zero_padding   Zero-padded to 1024 bytes
```

### Hardware Capture Baseline (AIGO Bingpo R360)

4.203 s USBPcap capture (1,998 Interrupt OUT packets):
- Reassembled JPEGs: **98 / 98** (`SOF0 320×320`, 8-bit, 3-channel, valid `FF D8` / `FF D9`)
- Sustained FPS: **23.08 FPS**
- JPEG size (Q=85): `19,389 ~ 20,536` bytes (avg `19,950` B, 20–21 packets/frame)
- Average inter-packet interval: **0.25 ms**; average inter-frame interval: **38.38 ms**

---

## 5. Other Channels & Bootloader Warning

- **ADB Channel**: Large chassis sub-screens (`1480×720`, `1920×462`) use ADB forwarding and local socket `socket/shtksk2023`.
- **Firmware Bootloader**: `VID 0x33C3 / PID 0x6677` (`libusbK` `"Byyeetek Device"`). **NEVER** send display protocol packets to this device.
