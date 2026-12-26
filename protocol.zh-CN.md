# Byyeetek / AIGO USB LCD 通信协议规范（简体中文）

**简体中文** · [English](protocol.en.md)

本文档详细描述 **Byyeetek / AIGO（爱国者）** 一体式水冷冷头屏与机箱副屏的 USB HID 通信协议。文中全部描述符、成帧规则、控制指令及实时推流数据格式均已在 **爱国者冰魄 R360**（`VID 0x1D6B / PID 0x011D`，固件 `V1.2.7`，App `V1.0.1`）上实机验证。

---

## 1. USB HID 传输层

### 1.1 设备描述符与端点（`0x1D6B:0x011D`）

通过 USBPcap 注入描述符实测获取：

| 字段 | 值 | 说明 |
| --- | --- | --- |
| `bcdUSB` | `0x0200` | USB 2.0 High-Speed |
| `idVendor` | `0x1D6B` | 复用的 Linux Foundation VID，厂商字符串为 `"Aigo Inc."` |
| `idProduct` | `0x011D` | 项目代号 `C03P05S0273`（`320×320` 1:1） |
| `bcdDevice` | `0x0100` | 设备版本号 1.00 |
| `bMaxPower` | `250 mA` | `0x7D × 2 mA` |
| Interface 0 | Class `0x03` (HID) | SubClass `0x00`，Protocol `0x00` |
| 端点 `0x81` **IN** | Interrupt，`wMaxPacketSize = 1024`，`bInterval = 4` | 设备 → 主机控制响应 |
| 端点 `0x01` **OUT** | Interrupt，`wMaxPacketSize = 1024`，`bInterval = 1` | 主机 → 设备控制请求与实时图像流 |

### 1.2 宿主写入缓冲布局

- Windows（`hidapi` / `node-hid`）每次写入固定为 **1025 字节**：
  - 字节 `0`：HID Report ID `0x00`（发送前由 Windows HID 协议栈剥离）
  - 字节 `1..1024`：实际 1024 字节 HID 报告负载（不足部分补 `0x00`）
- USB 总线上的每个 Interrupt OUT 包固定为 **1024 字节**。

---

## 2. 控制面成帧：`MessageFrame`

```text
+------+-------------------+-----------------------+----------+------+
| 0x5A | total_len (u16BE) | escaped(payload_bytes)| checksum | 0x5A |
+------+-------------------+-----------------------+----------+------+
  1 B         2 B                   可变长度             1 B       1 B
```

1. **帧头 / 帧尾**：固定为 `0x5A`。
2. **`total_len`（2 字节大端）**：`len(unescaped_payload) + 5`（不包含转义后的字节膨胀）。
3. **字节转义**（仅作用于 `payload_bytes`）：
   - `0x5A` → `0x5B 0x01`
   - `0x5B` → `0x5B 0x02`
4. **校验和（1 字节）**（5/5 实测控制帧 100% 匹配）：
   ```text
   checksum = ((total_len >> 8) + (total_len & 0xFF) + sum(unescaped_payload)) & 0xFF
   ```
5. **零填充**：1024 字节报告中尾随 `0x5A` 之后的字节全补 `0x00`。

### 转义示例（`conn` 响应）

- JSON 数组括号 `[`（`0x5B`）被转义为 `5B 02`。
- 序列号中的字母 `Z`（`0x5A`）被转义为 `5B 01`。
- 未转义 payload 长度 304 B，`total_len = 309 (0x0135)`，而线上实际转义后帧长为 `311 B`。

---

## 3. 类 HTTP/1 文本控制协议

请求格式：
```text
<METHOD> <command> 1\r\n
SeqNumber=<int>\r\n
Date=<unix_ms>\r\n
[ContentType=json\r\n]
[ContentLength=<byte_len>\r\n]
\r\n
[<body>]
```

响应格式：
```text
1 <status_code>\r\n
AckNumber=<seq + 1>\r\n
[ContentType=json\r\n]
[ContentLength=<byte_len>\r\n]
\r\n
[<body>]
```

### 已验证指令

- `POST conn 1`：握手建连，返回包含 `attribute`、`OS`、`productId`、`version`、`space`（剩余存储，KB）、`brightness`、`degree`、`sn`、`osdState`、`mode`、`logo`、`timeout` 的 JSON。
- `POST power 1` + `{"event":"resume"}` / `{"event":"suspend"}`：唤醒/亮屏控制。
- `STATE all 1` + `{"heartbeat":1}`：心跳保活与状态同步。
- `POST realtimeDisplay 1` + `{"enable":true|false}`：开关实时 JPEG 推图模式。
- `POST brightness 1` + `{"value":0..100}`：调节屏幕亮度（实机验证：`{"brightness":...}` 返回 `400`，必须用 `"value"`；回读 `ConnInfo.brightness` 已确认生效）。
- `POST rotate 1` + `{"degree":0|90|180|270}`：设置屏幕旋转角度（实机验证：回读 `ConnInfo.degree` 已确认生效）。
- `POST timeout 1` + `{"value":<秒>}`：设置息屏超时（实机验证：若缺少 `"value"` 键，固件会将 `timeout` 置为 `2147483647`）。
- `POST mode 1` + `{"value":<u8>}`：设置显示模式（实机验证：若缺少 `"value"` 键，固件会将 `mode` 置为 `2147483647`）。
- `POST displayInSleep 1` + `{"enable":true|false}`：控制休眠时是否显示（实机返回 `200 OK`）。

### 完整已识别指令枚举（18 个）

`conn`（已验证）、`power`（已验证）、`all`（已验证）、`realtimeDisplay`（已验证）、`brightness`（已验证）、`rotate`（已验证）、`timeout`（已验证）、`mode`（已验证）、`displayInSleep`（已返回 200）、`reboot`、`recovery`、`sysinfoDisplay`、`config`、`waterBlockScreen`、`waterBlockScreenId`、`fanLCDSet`、`mediaDelete`、`snSet`。

---

## 4. 实时图像流：`DataFrameTLV`

开启 `realtimeDisplay` 后，主机直接向 Interrupt OUT EP `0x01` 发送 **`DataFrameTLV`** 包（**无 `0x5A` 外帧、无 `0x5B` 转义、无校验和、无逐包/逐帧 ACK**）：

```text
偏移     长度    字段           说明
------   -----   ------------   ----------------------------------------------------
0x00     1       tag            0x5C（DataFrameTLV 起始标记）
0x01     2       length         u16 BE = 21 + chunk_len（满块时为 1021 = 0x03FD）
0x03     1       seq_sec        u8，实测与本机时钟秒数 0..59 一致（如 21:40:33→0x21）
0x04     2       total_blocks   u16 BE = ceil(jpeg_len / 1000)
0x06     2       block_index    u16 BE，从 0 到 total_blocks - 1
0x08     1       media_type     0x01（实时 JPEG 帧）
0x09     15      reserved       15 × 0x00
0x18     ≤1000   jpeg_chunk     原始 JPEG 字节分片（SOI FF D8 FF ... EOI FF D9）
末尾     补齐    zero_padding   补 0x00 至 1024 字节
```

### 实机抓包基准数据（爱国者冰魄 R360）

4.203 秒 USBPcap 抓包（共 1,998 个 Interrupt OUT 包）：
- 完整还原 JPEG 帧数：**98 / 98**（全部为 `SOF0 320×320`，8-bit，3 通道，含合法 `FF D8` / `FF D9`）
- 持续帧率：**23.08 FPS**
- 单帧 JPEG 体积（Q=85）：`19,389 ~ 20,536` 字节（均值 `19,950` B，每帧 20~21 包）
- 单包最大 JPEG 分片：`1000` 字节
- 包间平均间隔：**0.25 ms**；帧间平均间隔：**38.38 ms**
- `byte[3]` 在抓包期间精确按整秒跳变：`0x21 → 0x22 → 0x23 → 0x24 → 0x25`（对应 `21:40:33..37`）。

---

## 5. 其他传输通道与刷机模式

- **ADB 通道**：大尺寸机箱副屏（如 `1480×720`、`1920×462`）使用 ADB 转发及本地 Socket（`socket/shtksk2023`）。
- **固件刷写 Bootloader**：`VID 0x33C3 / PID 0x6677`（`libusbK` `"Byyeetek Device"`），仅用于固件升级，切勿向该 PID 发送常规显示协议数据。
