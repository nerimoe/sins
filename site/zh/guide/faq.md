# 常见问题

## 怎样使用 BepInEx

适用于 maimai DX、オンゲキ 等用 Unity 制作的游戏。把 [BepInEx 5](https://github.com/BepInEx/BepInEx/releases) 的 x64 版本解压到游戏的 exe 所在的文件夹，启动游戏即可，sins 会自动加载它。已经有 `BepInEx` 文件夹的无需任何操作，包括从 segatools 迁移来的。

### 为什么 winhttp.dll 不见了

`winhttp.dll` 是 BepInEx 自带的加载器，放在游戏文件夹中会干扰游戏：5.4.22 的会使 amdaemon 退出，5.4.23.2 至 5.4.23.6 的会占用脱壳后的 `amdaemon_api.dll` 所需的内存地址，使游戏黑屏。sins 自己加载 BepInEx，不需要这个文件，因此把它移入了 `BepInEx` 文件夹。

不通过 sins 启动游戏时，把它移回游戏文件夹即可。

### BepInEx 没有加载

- 日志中有 `BepInEx: … starts` 时，说明已经加载，请查看 `BepInEx\LogOutput.log`，并检查 Mod 本身。
- 日志中有 `BepInEx: it is not started` 时，后面写明了原因。
- 两者都没有时，请确认 `BepInEx\core\BepInEx.Preloader.dll` 存在，并且 `BepInEx` 文件夹与游戏的 exe 在一起。
- 不能与 MelonLoader 同时使用：两者带有相互冲突的组件，此时只有 MelonLoader 能够工作。

## CHUNITHM 第一次启动停在“設定同期中”

画面上显示“Aグループ基準機から設定を取得します”时，游戏在等同一店铺的另一台机台给出设置。只有一台机台时，把它设为基准机，只需设置一次：

1. 按测试键（<kbd>F1</kbd>）进入测试菜单。用服务键移动，测试键确定。
2. 进入“ゲーム設定”，把“グループ内基準機設定”改为“基準機”。
3. 选择“終了”退出，再选择“終了”离开测试菜单。

服务键的位置在设置页的“按键”中查看。

## 没有找到答案

可以在 QQ 群 [sins交流群](https://qm.qq.com/q/7lg30Bg9Vu)（群号 1137823647）提问，或到 [GitHub](https://github.com/nerimoe/sins/issues) 反馈。请附上当时的日志，发出前先看[日志](./logs)一页的说明。
