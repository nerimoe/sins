---
layout: home
title: sins
titleTemplate: 在普通 Windows 电脑上运行街机游戏

hero:
  name: sins
  text: 在普通 Windows 电脑上运行街机游戏
  tagline: 一个 sins.exe 适用于所有游戏。放进游戏目录后运行，配置自动生成。
  actions:
    - theme: brand
      text: 下载
      link: https://github.com/nerimoe/sins/releases/latest
    - theme: alt
      text: 开始使用
      link: /guide/
    - theme: alt
      text: 从 segatools 迁移
      link: /guide/from-segatools
---

## 为什么用 sins

segatools 的每种输入接口只能指定一个 DLL，接口之外的功能要靠改它的源码，于是出现了许多互不相通的修改版。sins 把每一部分都做成插件，从结构上避免这些问题。

| | segatools | sins |
|---|---|---|
| 接上手台后 | 键盘能否使用，取决于手台的 DLL | 键盘、手台、读卡器同时可用 |
| 增加功能 | 接口之外的功能需要换用修改版 | 放入一个插件，与其他插件共存 |
| 电脑繁忙时 | 99.9% 的输入在 6.7–61 毫秒内到达 | 使用原生插件时，在 1.2 毫秒内到达 |
| 配置 | 每个游戏一套文件，手动编辑 `segatools.ini` | 同一个 `sins.exe`，配置自动生成，可在浏览器中修改 |
| 带壳的原版文件 | 需要另备脱壳文件 | 直接使用 |

延迟由模拟程序测得，条件见[输入延迟](/guide/why#输入延迟)。现有的 segatools IO DLL 可以继续使用，迁移后也能[换回 segatools](/guide/from-segatools)。

详细的说明，以及什么时候仍应使用 segatools，见[为什么用 sins](/guide/why)。

## 能做什么

sins 是 sins is not segatools 的缩写。它模拟机台的系统与硬件，让游戏按原来的方式运行。它自身不改变游戏的玩法，这类功能由 Mod 或第三方插件提供，见[与 Mod 和其他工具的区别](/guide/compare)。

<div class="home-cards">

<HomeCard title="配置自动生成">

首次运行时识别游戏，写出带说明的 `sins.toml`；目录里有 `segatools.ini` 时，其中的设置一并导入。

```txt
SDHD\
├─ bin\
├─ sins.exe      放在这里并运行
└─ sins.toml     首次运行时生成
```

</HomeCard>

<HomeCard title="功能全部由插件提供">

读卡器、IO、灯板、联网都是插件，内置插件与第三方插件地位相同。segatools 的 IO DLL 可直接作为插件使用。

```txt
sins\plugins\
├─ xbox_controller.dll
└─ aimeio.dll
```

</HomeCard>

<HomeCard title="在浏览器中设置">

运行期间打开设置页，可查看机台的灯光与当前输入，修改全部设置、按键与补丁。多数设置修改后立即生效。

```txt
http://127.0.0.1:48080
```

</HomeCard>

<HomeCard title="游戏文件保持原样">

补丁在游戏启动时写入内存，每个补丁是一个开关。带壳的原版文件可以直接使用，游戏文件夹中的文件不会被修改。

```toml
[patch.set]
chusanapp_shared_audio = true
```

</HomeCard>

</div>

## 支持的游戏

maimai DX、オンゲキ、CHUNITHM。各版本的实测情况见[支持的游戏](/games)。

## 编写插件

插件是运行在 `sins.exe` 中的 64 位 DLL，可以用 Rust 或 C / C++ 编写：提供输入、订阅状态、应答游戏发给设备的单条指令，接管整台设备，或把自己的代码加载进游戏。

```rust
impl Plugin for MyPlugin {
    const NAME: &'static str = "my_plugin";
    type Config = Settings;
    type Uses = Nfc;

    fn start(ctx: Ctx, config: Settings, nfc: Nfc) -> Result<Self> {
        nfc.on_led_changed(move |r, g, b| ctx.log(format!("light: {r},{g},{b}")))?;
        Ok(Self)
    }
}
```

完整示例与说明见[编写插件](/dev/)。

## 链接

<HomeLinks />

<p class="home-note">sins 尚未发布 1.0，配置与插件接口仍可能变动。</p>
