# 按键、刷卡与设备

游戏连接的每台设备（IO4、读卡器、灯板等）默认都由 sins 接管：sins 模拟设备，输入来自键盘和各个插件。本页按使用场景说明需要改什么。

## 键盘

无需设置即可使用。默认的按键：

| 操作 | 按键 |
|---|---|
| 测试、服务、投币 | <kbd>F1</kbd>、<kbd>F2</kbd>、<kbd>F3</kbd> |
| 刷卡 | <kbd>Enter</kbd> |
| maimai DX 1P 按键 1 至 8 | <kbd>W</kbd> <kbd>E</kbd> <kbd>D</kbd> <kbd>C</kbd> <kbd>X</kbd> <kbd>Z</kbd> <kbd>A</kbd> <kbd>Q</kbd> |
| maimai DX 1P 选择键 | <kbd>3</kbd> |
| maimai DX 2P 按键 1 至 8 | 小键盘 <kbd>8</kbd> <kbd>9</kbd> <kbd>6</kbd> <kbd>3</kbd> <kbd>2</kbd> <kbd>1</kbd> <kbd>4</kbd> <kbd>7</kbd> |
| maimai DX 2P 选择键 | 小键盘 <kbd>*</kbd> |
| CHUNITHM 滑条，从左到右 | <kbd>S</kbd> <kbd>D</kbd> <kbd>F</kbd> <kbd>G</kbd> <kbd>H</kbd> <kbd>J</kbd> <kbd>K</kbd> <kbd>L</kbd>，每个键对应两列 |
| CHUNITHM 红外传感器 1 至 6 | <kbd>4</kbd> 至 <kbd>9</kbd> |

其余游戏的按键见设置页的"按键"页。要修改按键，也在这一页中操作，或在 `[keyboard]` 中填写完整的操作 ID：

```toml
[keyboard]
cabinet.test = 'F1'
chuni.slider.1.up = 'S'
nfc.scan = 'Enter'
```

`sins.exe --describe` 列出全部操作 ID。

## 刷卡

按住 `nfc.scan`（默认 <kbd>Enter</kbd>）时，卡号文件中的卡视为放在读卡器上。卡号文件的位置和卡的种类在 `[emulate.nfc.card_file]` 中设置。

## 读卡器

| 你的读卡器 | 做法 |
|---|---|
| 其他带有 sins 插件，或带有 `aimeio` DLL | 把插件或 DLL 放进 `sins\plugins` 文件夹，其余保持默认 |
| HINATA | 把 [HINATA IO](https://hinata.neri.moe/io/sins) 的 64 位 `hinata.dll` 放进 `sins\plugins` 文件夹 |
| 可以直接与游戏通信（官方读卡器或兼容产品，串口连接） | 在 `[devices]` 中关闭 `nfc` |

```toml
[devices]
nfc = false
```

关闭 `nfc` 后，游戏直接使用游戏所用 COM 口上的读卡器；刷卡键以及通过插件工作的读卡器不再起作用。

## 真实 IO4 与兼容板

无需设置。`[real]` 会自动接入真实的 IO4 或兼容板，并把它的输入与键盘等插件的输入合并，所以键盘和手柄仍然可用。

只有在需要游戏直接与真实板通信时，才在 `[devices]` 中关闭 `io4`。关闭后键盘、手柄等插件无法输入。

## 真实灯板

机台的灯板接在本机的 COM 口上时，在 `[real]` 中填写它的端口号，sins 会把游戏的灯光同时发给它。`0` 表示不使用。

```toml
[real]
# maimai DX
led_1p = 21
led_2p = 23
```

CHUNITHM（NEW 及之后）的灯板是 `led_left` 与 `led_right`。各项的名字和机台上的端口号写在 `sins.toml` 的说明中。这台设备在 `[devices]` 中须保持开启。

## 手柄与其他输入

输入由插件提供。例如示例插件 [xbox-controller](https://github.com/nerimoe/sins/tree/main/examples/xbox-controller) 用 Xbox 手柄游玩 maimai DX 或オンゲキ。插件的安装方法见[插件](./plugins)。

## `[devices]`

`[devices]` 中每一项是一台设备，名字就是设备的名字；这台机台有哪些设备由游戏的插件决定。设为 `false` 的设备 sins 不再接管，游戏改用本机的真实设备，没有则报错。

```toml
[devices]
# IO4
# io4 = true

# 读卡器接口
# nfc = true
```

- 修改在重新启动游戏后生效。
- 写了不是任何设备的名字时，sins 在游戏启动时于日志中指出，并把这一项移到文件末尾的[未使用区](./settings#未使用的设置)。
