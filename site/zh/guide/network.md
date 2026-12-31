# 联网

游戏联网只需要两项设置：服务器地址，以及服务器分配的序列号。

```toml
[dns]
default = "your.server.example"

[keychip]
id = "A69E-01A00000000"
```

- **`[dns]` 的 `default`**：服务器地址。游戏查询的域名都指向这里。
- **`[keychip]` 的 `id`**：keychip 的序列号。服务器为你分配了序列号时填写，否则保持默认。

两项都在重新启动游戏后生效，也都可以在设置页的"插件"页中修改。

## 从 segatools 迁移

`segatools.ini` 中 `[dns]` 与 `[keychip]` 的设置会在首次运行时导入，无需重新填写。
