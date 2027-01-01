# 编写插件

插件是一个 64 位 DLL，它需要的导出项由 SDK 或头文件自动生成。它运行在 `sins.exe` 中，而不是游戏进程中，所以 32 位的游戏同样使用 64 位的插件。插件可以用 Rust（`sins-plugin`）或 C / C++（`include/sins_plugin.h`）编写。

本页给出最小的例子。完整的说明在仓库的 [docs/plugins.md](https://github.com/nerimoe/sins/blob/main/docs/plugins.md)（英文）。

::: warning 接口仍可能变动
sins 尚未发布 1.0，接口仍可能变动。插件 DLL 中写有它用到 sins 的哪些函数，sins 在加载前先读出来核对：这些函数都没有变时，插件无需重新编译；缺少其中任何一个时，sins 不加载它并在日志中指出是哪一个，需要用新的 SDK 重新编译。
:::

## 许可证

插件可以使用任何许可证，包括闭源。SDK（`sins-plugin`、`sins-sega`）、C 头文件与示例使用 MIT 许可证；sins 本体使用 AGPL-3.0，并附有[插件例外](https://github.com/nerimoe/sins/blob/main/LICENSE-EXCEPTION)，通过公开的插件接口工作的插件不受其约束。为 segatools 编写的 IO DLL 同样如此。

## 插件能做什么

- **提供输入**：写入状态，例如按下一个按键、放上一张卡。
- **订阅状态**：例如读卡器的灯光、按键的灯光。回调运行在插件自己的线程上，不会阻塞游戏或其他插件。
- **应答指令**：应答游戏发给设备的某一条指令。
- **接管设备**：把一整台设备接到真实硬件上。
- **修改将要运行的程序**：例如支持另一种壳，或打自己的补丁。内置的脱壳与补丁用的是同一个接口。
- **提供服务**：给其他插件使用的状态，或一个新游戏的机台描述。
- **提供页面**：在设置页中增加自己的一页。

## Rust

`Cargo.toml`：

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
sins-plugin = { git = "https://github.com/nerimoe/sins" }
sins-sega = { git = "https://github.com/nerimoe/sins" }
```

`src/lib.rs`：

```rust
use std::time::Duration;

use sins_sega::{Card, Nfc};
use sins_plugin::{config, export, Ctx, Plugin, Result};

config! {
    #[name(en = "My plugin", zh = "我的插件")]
    struct Settings {
        #[name(en = "Port", zh = "端口")]
        #[doc(en = "Where the reader is connected.", zh = "读卡器连接的端口。")]
        port: String = "COM5",
    }
}

struct MyPlugin;
export!(MyPlugin);

impl Plugin for MyPlugin {
    const NAME: &'static str = "my_plugin";
    type Config = Settings;
    type Uses = Nfc;

    fn start(ctx: Ctx, config: Settings, nfc: Nfc) -> Result<Self> {
        // 状态的回调运行在插件自己的线程上。
        nfc.on_led_changed(move |r, g, b| ctx.log(format!("light: {r},{g},{b}")))?;

        // 可以在自己的线程里更新状态，不会阻塞别人。
        ctx.spawn("reader", move |stop| {
            ctx.log(format!("waiting for cards on {}", config.port));
            while stop.sleep(Duration::from_millis(50)) {
                nfc.set_card(Some(Card::aime([0; 10])));
            }
        })?;
        Ok(Self)
    }
}
```

- **`Config`**：插件的设置。sins 据此检查用户的填写，并把每项设置连同说明写入 `sins.toml`。
- **`Uses`**：插件需要的服务。这些服务不存在时插件不运行，出现后自动启动。
- **`start` 的返回值**在插件停止后被丢弃，需要清理的东西放在里面。

编译后把 `target\release\` 中的 DLL 放进 `sins\plugins` 文件夹。

## C / C++

只需要一个头文件 [include/sins_plugin.h](https://github.com/nerimoe/sins/blob/main/include/sins_plugin.h)。示例见 [examples/lights-c](https://github.com/nerimoe/sins/tree/main/examples/lights-c)，在"x64 Native Tools Command Prompt for VS"中编译：

```bat
cl /nologo /utf-8 /W3 /O2 /LD /I include lights.c /Fe:lights.dll
```

## 调试

```powershell
sins.exe --describe
```

列出全部服务、状态和钩子，以及每个值来自哪个插件。运行期间，设置页的"仪表板"页显示同样的内容随输入变化的情况。

## 进一步阅读

- [docs/plugins.md](https://github.com/nerimoe/sins/blob/main/docs/plugins.md)：完整的插件手册
- [docs/ARCHITECTURE.md](https://github.com/nerimoe/sins/blob/main/docs/ARCHITECTURE.md)：sins 的架构
- [examples](https://github.com/nerimoe/sins/tree/main/examples)：示例插件
