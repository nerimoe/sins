# 插件

sins 的功能全部由插件提供。内置插件在 `sins.exe` 里；第三方插件是 DLL，放进文件夹即可使用。

## 安装

把插件放进 `sins.exe` 旁边的 `sins\plugins` 文件夹。文件夹不存在时 sins 会在首次运行时创建。

```txt
SDHD\
├─ sins.exe
├─ sins.toml
└─ sins\
   └─ plugins\
      └─ xbox_controller.dll
```

- sins 运行期间放进去的插件同样会被加载，无需重启。
- 插件首次运行时，它的设置连同说明写入 `sins.toml`。
- 文件夹的位置可以在 `[sins]` 的 `plugins` 中修改。

::: tip 不要与 MelonLoader 的 plugins 混淆
游戏目录下直接名为 `plugins` 的文件夹属于 MelonLoader，sins 的文件夹都在 `sins` 里。
:::

## 放在哪里

| 手里的文件 | 放在哪里 |
|---|---|
| sins 插件（64 位 DLL） | `sins\plugins`。32 位的游戏同样使用 64 位的插件，因为插件运行在 `sins.exe` 中 |
| segatools 的 IO DLL：`aimeio`、`mai2io`、`mu3io`、`chuniio` | `sins\plugins`，64 位与 32 位均可 |
| 修改机台描述的 `.toml` 文件，例如某块板在哪个端口 | `sins\plugins` |
| 直接加载进游戏的 Mod（`.dll` 或 `.asi`），例如 duolinguo | `sins\game`，见[下文](#直接加载进游戏的-mod) |
| BepInEx | 游戏的 exe 所在的文件夹，见[怎样使用 BepInEx](./faq#怎样使用-bepinex) |

## 直接加载进游戏的 Mod

有些 Mod 不是 sins 插件，而是直接在游戏进程中运行的 DLL，在 segatools 上用 `inject -k` 加载。把它放进 `sins\game` 即可，不需要修改配置：

```txt
SDHD\
├─ sins.exe
└─ sins\
   ├─ plugins\
   └─ game\
      └─ duolinguo.dll
```

- 按文件名顺序加载，重新启动游戏后生效。
- 与游戏位数不一致的，以及无法加载的，会被跳过并写入日志，游戏照常启动。
- 需要暂时停用全部 Mod 时，关闭 `[game_folder]`。

需要加载进 amdaemon 进程的 DLL，把路径写在 `[launch]` 的 `daemon_dlls` 中。

## 关闭与替换

- **关闭**：在插件的段中写入 `enable = false`，或在设置页的"插件"页中关闭。
- **替换**：内置插件可以被提供同一功能的第三方插件替换，放进文件夹即可。

## 更新

声明了更新地址的插件由 sins 自动检查新版本，在设置页的"更新"页可以查看。

sins 更新后，为旧版编译的插件可能无法加载。sins 会跳过它并在日志中写明原因，游戏照常启动。声明了更新地址的插件在有新版本时自动更新，其他的需要手动换成新版本。

## 可以使用的插件

| 插件 | 功能 |
|---|---|
| [HINATA IO](https://hinata.neri.moe/io/sins) | HINATA 读卡器，以及用手机无线刷卡 |

## 示例插件

仓库的 [examples](https://github.com/nerimoe/sins/tree/main/examples) 中有可以直接编译使用的插件：

| 插件 | 功能 |
|---|---|
| xbox-controller | 用 Xbox 手柄游玩 maimai DX 或オンゲキ |
| network-card | 通过 HTTP 发送卡号来刷卡 |
| net-router | 把游戏查询的域名指向其他服务器 |
| wled-lights | 把按键灯光输出到 LED 灯带 |
| serial-bridge | 把一台设备接到 COM 口或网络上的真实硬件 |
| nfc-monitor | 查看并改写读卡器的指令 |
| lights-c | 用 C 编写的示例：读取灯光、应答指令 |
