# 日志

遇到问题时先看日志。sins 与它启动的各个游戏进程把日志写到同一处。

## 在哪里

- **控制台窗口**：运行 `sins.exe` 时显示。
- **`sins.log`**：在 `sins.toml` 旁边，每次启动重新开始。每一行带有时间和进程。
- **`sins\logs`**：每次启动的日志都保存在这里，文件名是启动的时间，例如 `2027-01-02_14-02-00.log`。保留最近 100 次，总共不超过 1 GB，更早的自动删除。

`sins.log` 与 `sins\logs` 中最新的一份内容相同。要查之前某一天的问题，按时间找对应的文件。

[反馈问题](./faq#没有找到答案)时请附上 `sins.log`；问题不是出在最近一次启动时，附上 `sins\logs` 中当时的那一份。日志中可能包含服务器地址与序列号，公开之前请先检查。

## 常见的几类内容

| 日志 | 含义 |
|---|---|
| `Config: WARNING: there is no '…', did you mean '…'?` | `sins.toml` 中有拼错的键 |
| `Auto: nothing uses …: turned off in sins.toml` | 没有插件使用的设置已移到文件末尾 |
| `Plugins: … is not used: …` | 某个插件没有运行，冒号后是原因 |
| `<文件名>.dll: …` | 32 位 IO DLL 自己输出的内容，例如找不到手台 |
| `CrackProof: … is packed, and runs as what it unpacks to` | 该文件带壳，已经解开。见[带壳的程序](./patches#带壳的程序) |
| `DNS: Redirect … -> …` | 游戏查询的域名指向了哪个服务器。见[联网](./network) |
| `Devices: WARNING: there is no device '…'` | `[devices]` 中写了不是设备的名字 |

## 更详细的日志

| 做法 | 效果 |
|---|---|
| `sins.exe -d` | 同时记录游戏自己通过 `OutputDebugString` 输出的内容 |
| 环境变量 `SINS_LOG_COMMANDS=1` | 记录游戏发给设备的每一条指令 |
| 环境变量 `SINS_LOG_STDERR=0` | 控制台不显示日志，只写入文件 |

## 查看当前的状态

```powershell
sins.exe --describe
```

列出每个服务与操作当前的值，以及这个值来自哪个插件。用来确认某个按键、某台设备由谁提供。
