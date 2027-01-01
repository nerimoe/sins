# 常见问题

## 装了 BepInEx 后，游戏黑屏或卡住

适用于 maimai DX、オンゲキ 等用 Unity 制作的游戏。先判断是不是下面这个原因：

1. 把游戏目录里的 `winhttp.dll` 改名，再启动游戏。恢复正常，说明与 BepInEx 有关。
2. 把 `winhttp.dll` 改回来，清空 `BepInEx\plugins`（先备份），再启动。仍然黑屏，多半就是下面的原因；恢复正常，则是其中某个 Mod 的问题。

**原因**：BepInEx 5.4.23.2 至 5.4.23.6 的 `winhttp.dll`（64 位）只能装入内存中一个固定的地址，脱壳后的 `amdaemon_api.dll` 往往也只能装入同一个地址。`winhttp.dll` 先占用了它，`amdaemon_api.dll` 便无法运行。不使用 sins 时同样会发生。

**解决方法**：换用 [BepInEx 5.4.22](https://github.com/BepInEx/BepInEx/releases/tag/v5.4.22) 的 x64 版本，它没有这个限制。`winhttp.dll`、`doorstop_config.ini` 与 `BepInEx\core` 文件夹要一起替换，只换 `winhttp.dll` 会使 BepInEx 不加载。`BepInEx\plugins` 中的 Mod 可以保留，但要求更新版本 BepInEx 的 Mod 可能无法使用。

修复已[提交给上游](https://github.com/NeighTools/UnityDoorstop/pull/126)，尚未合并。

## 从 segatools 迁移后，BepInEx 没有加载

segatools 可以通过 `segatools.ini` 的 `[unity]` 代为加载 BepInEx，游戏目录里因此可能没有 `winhttp.dll`。sins 不代为加载，由 BepInEx 自己的加载器完成：把 BepInEx 压缩包中的 `winhttp.dll` 与 `doorstop_config.ini` 放进游戏目录，与游戏的 exe 放在一起。

选择版本前请先看[上一条](#装了-bepinex-后-游戏黑屏或卡住)。

## 没有找到答案

可以在 QQ 群 [sins交流群](https://qm.qq.com/q/7lg30Bg9Vu)（群号 1137823647）提问，或到 [GitHub](https://github.com/nerimoe/sins/issues) 反馈。请附上 `sins.log`，发出前先看[日志](./logs)一页的说明。
