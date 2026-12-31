# 支持的游戏

sins 按游戏目录中的文件识别游戏，每个游戏由一个内置插件描述它的机台。新的游戏可以由第三方插件添加，无需修改 sins。

| 游戏 | ID | 游戏插件 | 情况 |
|---|---|---|---|
| maimai DX | SDEZ | `game.mai2` | 已实测 |
| maimai DX（国际版） | SDGA、SDGB | `game.mai2` | 未实测 |
| オンゲキ | SDDT | `game.mu3` | 已实测 |
| CHUNITHM（NEW 及之后） | SDHD | `game.chusan` | 已实测 |
| CHUNITHM（NEW 及之后，国际版） | SDGS | `game.chusan` | 未实测 |
| CHUNITHM（PARADISE LOST 及之前） | SDBT | `game.chuni` | 未实测 |

"已实测"指开发者在该游戏上运行过 sins；"未实测"指有对应的插件，但没有人反馈过运行结果。欢迎在 [GitHub](https://github.com/nerimoe/sins/issues) 反馈。

## maimai DX 的触摸

sins 有意不模拟 maimai DX 的触摸面板。触摸在游戏内部处理效果更好，已经有成熟的 Mod 专门做这件事，推荐使用：

- **[AquaMai](https://github.com/MuNET-OSS/AquaMai)**：让普通触摸屏可以游玩，并能调整触摸半径等参数。
- **[MuMod](https://github.com/MuNET-OSS/AquaMai/tree/HEAD/MuMod)**：启动游戏时自动下载并更新 AquaMai，不需要手动更换文件。

两者选其一，都需要先安装 MelonLoader，然后放进游戏目录的 `Mods` 文件夹，与 sins 互不影响。接有真实的触摸面板时不需要它们，游戏会直接与面板通信。

## 已知的限制

- 游戏运行后才加载的带壳 DLL 尚不支持，见[补丁与带壳程序](/guide/patches#带壳的程序)。
- sins 尚未发布 1.0，其余尚未完成的功能见仓库的 [README](https://github.com/nerimoe/sins#readme)。

## 其他游戏

sins 的核心不认识任何游戏：游戏的识别方式、机台有哪些设备、按键叫什么，都由游戏的插件说明。为新的游戏编写插件的方法见[编写插件](/dev/)。
