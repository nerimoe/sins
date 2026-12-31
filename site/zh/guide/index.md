# 开始使用

sins 在普通的 64 位 Windows 电脑上运行街机游戏：它模拟机台的系统与硬件，游戏文件保持原样。本页说明从下载到进入游戏的步骤。

## 1. 下载

在 [GitHub 的发布页](https://github.com/nerimoe/sins/releases/latest)下载 `sins.exe`。只有这一个文件，无需安装。

## 2. 放进游戏目录

把 `sins.exe` 放在游戏目录中。游戏程序在该目录下，或在其中的 `bin`、`Package` 文件夹里，sins 都能找到。

```txt
SDHD\
├─ amfs\
├─ bin\
│  ├─ amdaemon.exe
│  └─ chusanApp.exe
└─ sins.exe
```

sins 支持哪些游戏见[支持的游戏](/games)。

## 3. 运行

运行 `sins.exe`。首次运行时它会：

1. 识别游戏，在同一目录写出 `sins.toml`，其中列出 sins 与各插件的全部设置及说明。说明的语言随 Windows 的显示语言，支持中文、英文、日文。
2. 目录里有 `segatools.ini` 时导入其中的设置，见[从 segatools 迁移](./from-segatools)。
3. 启动游戏。

之后每次运行都直接启动游戏。游戏退出时 sins 一并退出。

## 4. 操作

默认用键盘操作，无需设置：

- **刷卡**：按住 <kbd>Enter</kbd>，卡号文件中的卡视为放在读卡器上。
- **TEST**：<kbd>F1</kbd>。
- **其余按键**：在下面的设置页中打开"按键"页查看和修改。

接入读卡器、真实 IO4 或手柄的方法见[按键、刷卡与设备](./devices)。

## 5. 设置页

sins 运行期间，浏览器打开 <http://127.0.0.1:48080> 可以看到机台的灯光、当前的输入和全部设置。

只想修改设置而不启动游戏时，运行：

```powershell
sins.exe --setup
```

设置页默认只有本机可以访问。设置的写法见[配置文件与设置页](./settings)。

## 更新

sins 启动后在后台检查 `sins.exe` 的新版本，下载后在下次启动时生效。不需要自动更新时，关闭 `[update]`。

## 直接指定要启动的程序

`sins.exe` 后面可以直接写要启动的程序及其参数。此时启动的是命令行给出的程序，而不是 `[launch]` 中填写或 sins 自己找到的那个：

```powershell
sins.exe amdaemon.exe -f -c config_common.json config_server.json config_client.json
```
