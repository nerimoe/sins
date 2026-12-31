# 从 segatools 迁移

已经用 segatools 配置好的游戏目录可以直接改用 sins：把 `sins.exe` 放进去运行一次即可，无需手动改写配置。

## 首次运行时发生什么

sins 在目录中找到 `segatools.ini` 后，只在生成 `sins.toml` 的这一次做以下事情：

- **导入设置**：`segatools.ini` 中的设置写入 `sins.toml` 的对应位置，例如 keychip、联网地址、各设备的开关。
- **移动 IO DLL**：`segatools.ini` 中指定的 `aimeio`、`mai2io`、`mu3io`、`chuniio` DLL 移入 `sins\plugins` 文件夹，作为插件使用。
- **收起 segatools 专用的文件**：启动脚本、`inject` 和各 hook DLL 移入 `segatools_backup` 文件夹。

没有任何文件被删除。要改回 segatools，把 `segatools_backup` 中的文件，以及移入 `sins\plugins` 的 IO DLL 移回原处即可。

## 对照

| segatools | sins |
|---|---|
| `start.bat` | 运行 `sins.exe` |
| `segatools.ini` | `sins.toml`，首次运行时生成 |
| `[aime] enable=0`，游戏直接连接读卡器 | `[devices]` 中的 `nfc = false` |
| `[aimeio] path=` 等 IO DLL | 放进 `sins\plugins` 文件夹 |
| `inject -k` 加载的 DLL | `[launch]` 的 `game_dlls` / `daemon_dlls` |
| `[unity] targetAssembly=` 加载 BepInEx | BepInEx 自己的 `winhttp.dll`，见[常见问题](./faq#从-segatools-迁移后-bepinex-没有加载) |
| 每个游戏一套 hook DLL | 同一个 `sins.exe` |

## IO DLL

segatools 的 `aimeio`、`mai2io`、`mu3io`、`chuniio` DLL 都可以作为插件使用，64 位与 32 位均可。32 位的 DLL（CHUNITHM 的 IO DLL 多为 32 位）由 sins 另起一个 32 位进程运行，无需额外设置。

一个 DLL 导出的全部功能都会被使用，与游戏无关：例如 `mu3io` DLL 中的读卡器在 maimai DX 中同样可用。

## 设置对不上时

导入的设置如果没有任何插件使用，sins 会在日志中指出，并把它移到 `sins.toml` 末尾的"未使用"区，见[配置文件与设置页](./settings#未使用的设置)。
