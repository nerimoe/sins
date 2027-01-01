# 与 Mod 和其他工具的区别

sins 只负责让游戏在普通电脑上运行起来：模拟机台的系统与外围设备，并在需要时应用为此必需的补丁。**它不改变游戏的玩法**，没有自动游玩、解锁内容、跳过动画这类功能，将来也不会内置。

这些功能由各个游戏的 Mod 提供。Mod 修改的是游戏内部的逻辑，多数情况下与 sins 不是二选一，而是一起使用。这类功能也可以做成 sins 的第三方插件，见[玩法功能能做成 sins 的插件吗](#玩法功能能做成-sins-的插件吗)。

## 对照

| | 做什么 | 适用的游戏 | 与 sins 的关系 |
|---|---|---|---|
| **sins** | 模拟系统与外围设备 | maimai DX、オンゲキ、CHUNITHM | |
| **segatools** | 同上 | 更多 | 二选一，见[为什么用 sins](./why) |
| **[spice2x](https://spice2x.github.io/)** | 同上 | KONAMI 的游戏 | 没有共同支持的游戏 |
| **[TeknoParrot](https://teknoparrot.com/)** | 同上 | 两千多款，类型很广 | 没有共同支持的游戏 |
| **[AquaMai](https://github.com/MuNET-OSS/AquaMai)** | 修改游戏逻辑，另支持触摸屏与部分手台 | maimai DX | 一起使用 |
| **[mu3-mods](https://gitea.tendokyu.moe/akanyan/mu3-mods)** | 修改游戏逻辑 | オンゲキ | 一起使用 |
| **[AppleChu](https://github.com/MuNET-OSS/AppleChu)** | 修改游戏逻辑，同时模拟系统与外围设备 | CHUNITHM（NEW 及之后） | 功能有重叠，不建议同时使用 |

## spice2x

运行 KONAMI 街机游戏的工具，例如 beatmania IIDX、SOUND VOLTEX、DanceDanceRevolution，是 SpiceTools 的后续版本。它与 sins 的思路最接近：一个程序适用于多个游戏，输入、读卡器与补丁都在图形界面中设置。

两者的主要区别是扩展方式：spice2x 的功能做在程序自身里，另外可以注入 DLL，或由其他程序通过网络接口控制；sins 的每一部分都是可以增加和替换的插件。

## TeknoParrot

支持范围很广的街机启动器，涵盖多家厂商的格斗、竞速、射击等游戏，兼容列表中有两千多个条目，其中一部分需要付费会员。

列表中没有 CHUNITHM 与オンゲキ，maimai 只有 DX 之前的 maimai GreeN，因此与 sins 没有重合。

## AquaMai

maimai DX 的 Mod，通过 MelonLoader 加载。它可以跳过动画、重开乐曲、自定义外观、修复游戏自身的问题，也能让普通触摸屏用来游玩。

sins 不模拟触摸面板，推荐用它补上这一部分，见[maimai DX 的触摸](/games#maimai-dx-的触摸)。它需要另有程序模拟机台的其余部分，sins 做的就是这件事。

## mu3-mods

オンゲキ 的一组 Mod，通过 BepInEx 加载，每个功能是一个单独的文件：暂停、缩短加载时间、关闭倒计时、解锁乐曲等。支持哪些游戏版本以它的说明为准。

安装方法见[怎样使用 BepInEx](./faq#怎样使用-bepinex)。

## AppleChu

CHUNITHM 的 Mod，与前两者不同，它自己也模拟 IO、读卡器、灯板和 keychip，并能启动 amdaemon，因此不需要 segatools 或 sins 就能运行游戏。

与 sins 的区别：

- **范围**：sins 自身不包含玩法方面的功能，但第三方插件可以提供；AppleChu 把玩法修改与设备模拟做在同一个程序里。
- **输入**：sins 可以让几种来源同时工作，见[多种输入同时工作](./why#多种输入同时工作)；AppleChu 的触摸条、AIR 与读卡器各选择一种来源，接入手台后测试、服务与投币仍可用键盘。
- **游戏**：sins 在各个游戏中的设置方式相同；AppleChu 只用于 CHUNITHM。

同时使用时，两者会模拟同一批设备。我们没有测试过这种组合。

## MelonLoader 与 BepInEx

它们是 Mod 加载器，自身不修改游戏，也不模拟设备，只负责把 Mod 加载进用 Unity 制作的游戏。AquaMai 需要前者，mu3-mods 需要后者，都可以与 sins 一起使用，但两者不能同时使用。BepInEx 由 sins 自动加载，见[怎样使用 BepInEx](./faq#怎样使用-bepinex)。

## 玩法功能能做成 sins 的插件吗

能。sins 不内置这些功能，但插件接口不限制第三方去做。按功能的不同有两种做法：

| 功能 | 做法 |
|---|---|
| 共享音频、双声道、跳过显示器检查、关闭通信加密 | [补丁](./patches)，改几个字节即可，不需要写代码 |
| 免费游玩、关闭选歌倒计时、解锁乐曲、始终自动游玩 | 同上 |
| 重开或跳过当前乐曲、显示帧率、游玩中按键切换自动游玩 | 插件，把自己的 DLL 加载进游戏进程，在游戏运行时执行 |

插件本体运行在 `sins.exe` 中，需要在游戏里执行的部分由它交给 sins，在游戏自己的代码运行之前加载。内置的 BepInEx 支持用的就是这个接口。写法见[在游戏进程中运行代码](/dev/#在游戏进程中运行代码)。
