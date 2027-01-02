# sins 架构说明

本文档描述 `sins`（sins is not segatools）当前的运行时架构、总线原语、插件生命周期（ABI 1）与配置模型。关于设计动机与历次重构脉络，见 [docs/HISTORY.md](./HISTORY.md)；插件开发接口见 [docs/plugins.md](./plugins.md)。

## 1. 进程模型与分层边界

`sins` 由两部分组成：注入目标游戏进程的轻量代理 DLL（`sins_hook.dll`），以及托管总线与全部插件的主进程（`sins.exe`）。`sins.exe` 内嵌 x64 和 x86 两份 hook，按游戏进程的位数注入对应的一份，所以同一个 `sins.exe` 能同时带 x64 的 amdaemon 和 x86 的中二本体；插件始终跑在 x64 的 `sins.exe` 里，与游戏位数无关。所有游戏子进程共享同一个 `sins.exe` 实例，通过 Named Pipe IPC 通信。

```text
游戏进程 (amdaemon / game)
  │  sins_hook.dll：平台钩子 + 纯原始 Win32 I/O 代理 (COM / HID / IOCTL) + Named Pipe IPC
  ▼
sins.exe 总线 (bus)，以下每一行都是平级的插件，彼此只通过服务相连
  │
  ├─ devices          声明机台有哪些设备，以及它们在 Windows 里的样子
  │     │ 独占
  ├─ frame.<设备>     帧解析：字节 ↔ 命令。懂怎么说话，不懂命令的含义
  │     │ 独占
  ├─ mux.<设备>       复用器：一条命令分给多个处理器，收回一个回复。不认识任何设备
  │     │ 共享
  ├─ emulate.<设备>   内置处理器，同时以服务 <设备> 提供简单抽象（State / Hook）
  ├─ 外部处理器       与 emulate 平级，接口完全相同
  │     │
  └─ 其余插件         只使用简单抽象，例如按下按钮、放一张卡
```

内建模块与第三方插件在总线上完全平权：全部通过统一 ABI（`State`、`Hook`，设备也是钩子）协作，并受同样的启动检查约束。配置由内核解析，不属于任何插件。

## 2. 总线核心原语与拓扑模型

核心原则：**总线内核绝不在另一个插件的线程上运行插件代码，唯一例外是显式使用、有序串联的 `Hook`**。行为异常的插件只能伤害它自己和主动依赖其数据的消费者。

内核 `bus` 保持完全的语义无关，只围绕 **Member / Ref / Connection / Value** 四要素组织服务成员，并只提供 **`State`** 与 **`Hook`** 两种原语（原 `Event` 已并入 `State` 并移除）：

1. **`Member`**（`State` / `Hook`）：挂载在服务的 `Interface` 上，可附带由服务提供方写入的不透明描述字节（`descriptor`）；总线原样存储与返回，不解析其内容。SDK 使用紧凑二进制 `Control`（`SINS\x01`）在描述字节中编码控件类型（`Button` / `Pressure` / `Axis` / `Analog`）、可见层级（`Normal` / `Advanced` / `Hidden`）、分组、排序与多语言文本。
2. **`Ref`**：把本服务的 `State` 成员指向另一个服务的 `State`（替代旧的回调转发与代码编解码），由创建者附带内核执行的**声明式 `RefTransform`**：`Identity`（透传）、`BitRemap`（按位重映射表；内置插件目前不用，按键一律逐键写）、`IntConvert`（带偏移与反转的 `i16` ↔ `u16` 整数转换，用于 `mu3.lever` ↔ `io4.adc.0`）。写入时 `encode`，读取、`sources`、`value` 与订阅更新时 `decode`，始终保留原始调用方身份、优先级与连接标签。
3. **`Connection`**：插件通过 `Interface::state_as(member, label)` 获取带标签句柄时立即登记在总线上，记录 `(plugin, via service.member, label)`，丢弃最后一份克隆即自动关闭连接并撤回其源。`Interface::state(member)` 则是插件自己在该成员上的共享句柄：多次获取都是同一个句柄，仅在首次 `set()` 时惰性连接（只读或订阅不建立连接），也不因句柄 `drop` 关闭，直到插件或 `when` 作用域停止；`release()` 撤回当前源并通知订阅者但保持句柄可用。
4. **`Sources` 与同步 `Value`**：`State` 在内核中按连接保存各源 `(plugin_id, plugin_name, label, data, rev, changed_rev)`（`changed_rev` 记录该源数据最后真正变化的版本），并按服务提供方在创建 `State` 时选定（随后固定）的 **`MergeMode`** 在内核内同步计算并缓存合并结果 `value`：
   - **`Highest`**（默认）：按 `PluginOrder` 取最高优先级、同插件取最新连接；用于配置与fallback。
   - **`Or`**：逐字节按位或（OR）；用于按钮。
   - **`Max`**：逐字节取最大值；用于压感 / 滑条压力。
   - **`Latest`**：取 `changed_rev` 最新变化的一条源（写入相同字节不夺取 `Latest`）；用于最后变化的状态。
   - **`Keyed`**：按每行首个空白分隔键合并文本行，每个键取最高优先级源的行；用于 `devices.declare`、`amdaemon.change`。
   - **`Event`**：事件，不合并也不保存。每次 `set` 只投递给当时已订阅的插件，之后什么都不留：没有 `value`，没有 `sources`，相同字节写两次就是两次事件，后来才订阅的插件听不到之前发生的；用于投币、刷卡、进程启动退出、`refresh` 这类"刚发生了一次"的通知。状态是值还是事件由提供方在创建时声明，读的一方不用选。

| 原语 | 语义 | 典型用途 |
| :--- | :--- | :--- |
| **`State`** | 多源状态 + 内核同步合并 + 异步更新：提供 `set(data)`、`release()`、零分配 `value()` 与 `sources()` 枚举，以及 `subscribe(cb) -> Subscription`（投递 `StateUpdate { plugin_id, plugin_name, conn, label, data, value, changed }`（`conn` 即 `sources()` 与 `connections()` 中的连接 ID，同一插件同名标签的多个连接也能区分）到订阅方自带队列，有界丢最旧；订阅时先投递当前已有的内容（每个源一条，附带当时的合并值），事件没有可补发的；之后每次 `set` 都会投递并附带 `changed` 标记供只关心结果变化者过滤；丢弃 `Subscription` 不取消，仅 `cancel()` 或插件停止时结束并安全释放回调；无订阅者时零通知开销） | `io4` 开关/摇杆/投币/按键边沿/快照触发 `refresh`、`nfc` `card`/`scan`/通知、`sins` `names`、`devices` `declare`、灯光、`sins.hook.ready`、`sins.settings.declared`、`exit`、`mux` `snapshot` |
| **`Hook`** | 单条有序链：返回 `Flow::Continue`（传递/改写）或 `Flow::Stop`（接管截断）；服务默认实现排在链尾。`Export::hook` / `exclusive_hook` 返回拥有调用与摘除权的 `Hook`，`Interface::hook` 返回只读的 `HookRef` | `mux.<设备>` `command`、`nfc` `emulate`、`io4` `frame`、`http` `request` |

总线提供完整图谱枚举（服务、成员、`merge_mode`、引用边与声明式 `RefTransform`、描述字节、活跃连接）和 `on_topology` 变更回调（服务、成员、引用、连接、订阅者与钩子处理者有变化时，在插件自己的队列上调用，没有任何等待式接口）；SDK 将其封装为只读 `Ctx::graph()`（`Graph`）与 `Ctx::on_topology`。

### 不采用的来源（`Ignore`）

总线可以让一个 `State` 不采用某个来源：规则是“状态名 + 插件名 + 可选的标签”（`Bus::set_ignored`）。被规则命中的连接照常可以 `set`，值也留着，但对合并结果、订阅者、`sources()` 和镜像应答都如同它已经 `release`；规则撤掉时如同它刚刚 `set`。总线只做这一件事，不知道状态是什么，也不知道为什么不要这个来源。

- **成员的名字**：配置、页面、`ignore` 规则和 `--describe` 里写的是 `<名字>.<成员>`，其中 `<名字>` 是服务名里 `/` 之前的部分；`/` 之后只用来区分共用一个名字、各自独立出现的服务。同名的几个服务之间，一个名字只能有一个成员。
- **按最终状态生效**：规则里的名字是引用时，命中的是它指向的那个状态，所以来源不论用哪个名字写入都算（`cabinet.test` 与 `io4.switch.0.9` 是同一个）。规则写的名字还不存在时，等它出现的那一刻起生效。
- **规则是一张表**：`sins` 服务的 `ignored` 状态，每行 `<状态> <插件> [<标签>]`，所有插件写的行合在一起、立即生效；`[sins] ignore` 是玩家写的那一份。
- **看得见**：`sins.exe --describe` 在被命中的来源后标 `(ignored)`，日志在命中和恢复时各记一行。
- **粒度是状态**：每个按键、`test`、`service`、`coin` 各是单独的状态，`legacy` 也逐键写（`sins_sega::Buttons`），所以任何来源的任何一个键都可以单独不采用。

### 排序规则（`PluginOrder`）
- 运行时钩子与状态优先级由 `PluginOrder` 决定，与拓扑启动顺序解耦，不暴露手写数字优先级。
- 同一条 `Hook` 链内严格按 `PluginOrder` 倒序执行：外部插件永远优先于所有内置插件；多个外部插件按 `sins\plugins` 目录文件名顺序，后加载者先执行；内置插件天然排在链尾兜底。例外由处理函数自己声明：用 `attach_early` 挂上的排在所有普通处理函数之前，它们之间仍按上面的顺序。这是给“别人要在其结果上继续”的处理函数用的（如 `crackproof`），提供钩子的一方不需要知道有这样的先后。
- 启动时总线打印完整链条日志（如 `hook.mux.nfc.command -> my_reader.dll -> emulate.nfc`），便于排查执行顺序。

## 3. 设备的四层与接管

### 每层的输出只有一个主人
设备和“独占 `Hook`”（`Export::exclusive_hook`）同一时刻只属于 `PluginOrder` 最高的申请者。申请的东西一样都没得到的插件会停下待命，依赖它的插件随之停止；占用者停止或归还（`Device::release`）后依次恢复。只有复用器把一份命令变成多份。

| 想做什么 | 接到哪里 | 结果 |
| :--- | :--- | :--- |
| 放一张卡、按一个按钮 | `emulate.*` 的服务 | 互不影响 |
| 回答一部分命令，或只改某条回复 | `mux.<设备>` | 与内置处理器并存 |
| 独自回答全部命令 | `frame.<设备>` | 复用器及其上的插件停止 |
| 自己解析字节，或直通真实硬件 | `devices` | 帧解析及其上的插件停止 |

替换者若同时提供被替换的服务（`provides = ["frame.nfc"]`、`["mux.nfc"]` 等），依赖这个服务的插件会自动恢复。帧解析与复用器的约定在 SDK 的 `command` 模块里：`Dispatcher` 是帧解析一侧，`Commands::claim` 独占全部命令，`Handlers` 是复用器一侧，`serve_mux` 是复用器本身。

### 复用器的规则
- **回复与传递是两回事**：`Flow::Stop` 表示到此为止；先回复再 `Flow::Continue` 表示“后面的也看看，有更好的答案就用它的”；什么都没做就 `Continue` 表示与自己无关。
- **接管**（`Request::hold`）：之后的命令先问接管者，直到它放手、别人接管、设备重新打开或插件停止。连续的流程因此不会中途被别人插进来，无论优先级多高。
- **没人回答就是错误**：由帧解析按自己的协议告诉游戏，不会假装成功。
- **游戏不应察觉插件来去，也不应被单个慢插件拖垮**：游戏在设备 2 秒没有回应后就可能放弃它，而且之后恢复了也没用。所以有插件正在启停时命令会等待；没人回答或处理器卡死（1.5 秒）时，重复处理器用 `Request::keep` 标记过的上一个回复，即设备空闲时的样子（没有卡、没有按钮按下）。
- **慢调用点名与卡死隔离**：`Hook` 层会为每次非独占回调计时，超过 50 ms 时按插件名和钩子名告警（限频）。若 `mux` 内的处理器卡住超过 1.5 秒，复用器会立刻将卡住线程的那个插件（处理器内部再运行别的 `Hook` 时，是其中最内层、同样超时未返回的那个，而不是等它返回的外层处理器）从它所在的 `Hook` 摘除、清理它持有的 `hold`，并启用新的工作线程继续服务，同设备的内置模拟和其他正常插件不受阻塞；宿主同时在后台隔离该插件（若随后返回则标记为 `Failed`、一直不返则标记为 `Stuck`），直到改配置或热重载 DLL 时才重启。处理器在复用器自己的线程上运行，卡死的不会拖住游戏。

### 简单抽象与共享内存镜像（Keyed `State` Mirror）
属于设备四层的声明式传输镜像，内核与 hook 不理解具体设备语义：
- **`State` 镜像映射（最多 16 槽位）**：`frame.<设备>` 通过 `Device::mirror(key, &MirrorSpec, &answer_state)`（SDK 侧用 `Dispatcher::answer_state` + `Device::mirror`）声明“请求键/掩码 + 通用声明式 `WireFraming`（帧界/转义/校验参数）+ 请求→应答字节补丁（`with_patch`）→ 响应 `State`”。内核把每个活跃响应 `State` 与心跳、写入代次同步镜像进游戏进程共享内存的 SeqLock 槽位；`frame.<dev>::answer.<name>` 作为普通 `State` 直接出现在 Graph、`--describe` 与 WebUI 中，随 `frame` 停止自动撤回。缺值、心跳过期、槽位正被改写或 `sins` 退出时 hook 立即退回 Named Pipe IPC，由 `frame` 经 `mux` 链现做一份应答，所以两条路径必须给出同样的结果：这些 `State` 只由 `frame` 自己写，别的插件要改应答就参与 `mux` 的 `command` / `reply` 链（预构建和现做都经过它），直接往 `answer.<name>` 里写的值只有走镜像的那些读取看得到。
- **异步观测环（`mux.<dev>.commands` & `SINS_LOG_COMMANDS`）**：hook 在本地通过镜像直接应答读请求时，将请求与应答摘要写入同页无锁 SPSC 环形缓冲区（写入后滞的命令随后按游戏写入的顺序经 `mux` 执行，与游戏等待应答的命令走同一条路并同样记录，因此记录总在它所设置的状态之后，环形满时也不丢；hook 在 HID 写之后只查看镜像是否已跟上，不算游戏的读，不写入环）。环中每条记录带着它读自哪个应答：`sins` 的心跳线程异步排空，处理游戏的每条消息之前也先排空，交付给做出该应答的插件、在它自己的线程上（与状态更新相同，心跳线程从不运行插件代码，卡住的插件不会让其他设备的镜像过期）；应答已不存在的读不再交付。帧解析器在自己的线程上把它标记 `[mirror]` 写入 `frame.<dev>::done`；`mux` 把游戏请求的命令在得到应答时写入 `frame.<dev>::asked`，解析器在同一线程上转写到 `done`，因此排在此前交付的本地读之后。`mux` 再把 `done` 转入 `mux.<dev>.commands`（`CommandRecord::mirrored`）与 `SINS_LOG_COMMANDS`，记录的顺序就是游戏对设备做事的顺序。环形满时丢弃并累计写入 `mux.<dev>.commands.dropped`（日志按 5 秒限频告警）。因此开启 `commands` 订阅或 `SINS_LOG_COMMANDS` **不再**关闭快路径。
- **经完整 `mux` 链预构建 + 显式退出开关**：只要 `mux.<dev>.mirror.per_read` 为空，当上游 `emulate`、`mux.<dev>.refresh` 信号、以及 `mux.<dev>` 的 `command` 链、`reply` 链、持有人（`holders`）变化时，`frame` 通过 `mux` 完整链路（所有 `command` 处理器、holder 路由、`reply` 钩子、`emulate` 与 `io4.frame`）以只读预构建（`Request::is_prebuild()`）提前生成应答并写入对应 `answer.<name>` `State`。只有真正需要每次读取实时执行的处理器才需显式调用 `Handlers::require_per_read(ctx, reason)`，这只禁用对应设备的镜像，并把 `<plugin> <reason>` 写进可见状态 `mux.<dev>.mirror.per_read`；`frame` 拿到第一份逐次现做的应答时就把预构建的应答收回，所以这份应答返回给游戏之后，游戏不会再读到更早做好的那份；原有的多种推断式关闭条件已全部移除。
- **泛化设备覆盖与跳过说明**：
  - 已启用镜像/流式/write-behind：`io4`（HID 读报告，1 kHz 节拍）、`hwmon`（CPU 温度 IOCTL `0x8000_6000`）、`nfc`（仅在轮询中且无卡/无扫卡/无卡会话时镜像空闲 `0x42 card_detect` 并按声明式字节位置修补序号，LED `0x80`/`0x81`/`0x82` 走有序 write-behind；预构建严格不消耗刷卡事件）、`slider`（扫条开启后以协议流周期本地按 1 kHz 生成 36 字节扫描报告，`0x02 set_led` 走 write-behind）、`led15070` / `led15093`（应答标志/地址就绪后的灯光更新包走固定应答补丁 write-behind，后续任意同步控制指令自动先刷空异步队列）。
  - 跳过镜像的设备与原因：`nusec`（计费 NVRAM/日志读取带状态变更、多 KB 载荷超 256 B 上限、低频启动调用）、`vfd`（无帧头内联文本流 + 大图位图写入、无高频热循环）。
- **转发与待定应答（`State::forward_to`、`Subscription::feeds`）**：应答由哪些 `State` 生成一律显式声明，不靠名字推断。`Handlers::refresh_on(&state)` 让内核在该状态每次变化时同步写入 `mux.<dev>.refresh`（不经过任何线程），镜像开启时 `mux` 再把 `refresh` 转发到 `frame.<dev>.snapshot`；回调需先算出结果再刷新的订阅（如投币计数）用 `Handlers::refresh_after(&subscription)` 声明；`frame` 的 `Dispatcher::on_snapshot(answers, f)` 声明它重建哪些 `answer.<name>`。状态变化时，内核沿这些转发与供给订阅找到受影响的镜像应答，在 `set` 返回前把它们标为“待定”，直到每个供给回调处理完这次变化（或其投递被丢弃）为止。游戏读到待定应答时最多等待 `MIRROR_PENDING_WAIT`（100 µs）取新应答，之后照读当前值，因此不会读到变化发生前的旧应答，`sins` 卡住或退出也只让一次读取多等这么久；无待定时读取仍约 1 µs 且零分配。
- **线程优先级（按线程承载什么决定，不看插件名）**：游戏会等的线程以 `THREAD_PRIORITY_HIGHEST` 运行，否则游戏自己的忙线程（普通与高于普通）能让它们几十毫秒得不到 CPU。它们是：承载游戏 I/O 的线程（hook 的 write-behind 转发线程、`sins` 每个设备连接的 IPC 线程），以及输入路径上的线程——设置带有转发或供给订阅的 `State` 的线程（从第一次设置起，无论游戏是否已在读应答）、运行待定投递的线程、复用器的工作线程。这类线程投递给其他插件的消息按投递者的优先级运行：接收插件的投递线程在被唤醒前提升，到下一条普通消息运行前才回到普通优先级，所以游戏写出的灯光等沿途每一跳都按游戏的路径运行，而观察者插件平时仍是普通优先级。DLL 宿主进程替提升了的调用者运行调用时同样提升。这些线程在路径建立时就已创建（设备连接时、订阅时），不在游戏第一次读写时才创建：负载下新线程要几十毫秒才能执行第一条指令。
- **外部时变输入说明**：`mux.<dev>` 提供单一 `refresh` 状态（`Handlers::refresh()`），任何依赖时间或外部状态的 `frame`/`command`/`reply` 处理器可在值变化时写入 `mux.<dev>.refresh`；纯连发/宏推荐直接在插件定时器线程写入 `io4`/游戏 `State`。
- `nfc`：`State("card")` 或 `card_file` 给出一张卡，经 `Hook("emulate")` 改写后模拟成完整的卡。因此提供改写的插件对所有只给卡号的插件都有效。

## 4. 插件生命周期、依赖解析与覆盖裁决（ABI 1）

### 登记与启动

1. **登记（`sins_plugin_register`）**：内置插件、外部 DLL 与加载器插件产出的插件都用同一个函数（`add_plugin`）说明自己：名称、版本、支持的游戏、提供与使用的服务、设置项（键、类型、默认值、注释）、是否常驻。Rust 插件只需实现 `Plugin` trait，SDK 据此登记。
2. **启动**：插件在它 `Uses` 的服务全部就绪时启动，缺少任何一个就等待，日志说明缺哪个。宿主把检查过的设置和服务直接传入 `start`。可有可无的服务写在 `Ctx::when` 里。
   - 只能打开或取得登记过的服务，否则报错。**服务在它被打开的期间存在**，不看插件是否在运行：插件可以在启动时打开，也可以在只随其他服务运行的那一部分（`Ctx::when`）里打开，那部分停了服务就没了。登记时名字以 `.*` 或 `/*` 结尾的（如 `raw.*`、`mai2/*`）代表这一前缀下的任意服务，插件运行中知道有哪些才逐个打开（`Ctx::provide`），不再有时收回（`Export::withdraw`）。服务出现或消失时，依赖它的插件按同一套规则启动或停止。
   - **只有服务提供方可以创建 `state` / `hook` 槽位**；消费方查找不存在的槽位立即返回错误。创建 `hook` 返回的 `Hook`（C ABI 为 `sins_hook *`）与消费端 `HookRef`（`sins_hook_ref *`）类型分离，在编译期即约束只有创建者能运行或摘除 `Hook`（底层 C ABI 仍保留运行时校验以防强转）。

### ABI 版本与故障隔离
- 插件 DLL 通过导出的数据说明自己是什么、用到 sins 的哪些函数：`sins_plugin_interface`（名字、版本、更新地址）和 `sins_plugin_functions`（函数清单），Rust SDK 与 C 头文件自动导出，见 `sins_plugin::interface`。sins 提供给插件的函数就是 `Api` 的各项；清单里每个函数写的是名字和一个签名数，签名数由 `abi.rs` 里这个函数的声明连同它用到的类型算出，注释不算。加载器**从文件里读出清单，在加载 DLL、运行它的任何代码之前按名字逐个核对**：全部存在且签名一致才加载，否则跳过并在日志里指出是哪个函数，sins 照常运行。插件注册时，sins 按清单的顺序把函数表交给它（`sins_plugin_register` 的第一个参数），插件只通过这张表调用 sins；第二个参数是登记用的句柄。登记本身（`add_plugin`）也是表里的一个函数，所以 sins 和插件之间固定不变的只有这两个参数和 DLL 的导出数据，其余一切都按名字和签名核对。所以 sins 新增函数、调整顺序都不影响已编译的插件；某个函数被删除或改变时，用到它的插件要用新 SDK 重新编译。sins 交给插件的句柄（上下文、服务、状态、钩子）是不透明的，内部只有 sins 知道。没有任何地方保存签名数：它们编在 `sins.exe`、每个 DLL 和 C 头文件里，头文件里的由测试保证与 `abi.rs` 一致。`ABI_VERSION` 混在每个签名数里，只在“看起来一样但含义变了”时才改。**核心只认识为当前接口编译的 sins 插件**：内置插件和这样的 DLL 由核心直接登记，发函数表本来就是核心自己的事。核心不加载的文件交给各加载器插件（`Ctx::add_loader`），它们处理核心不认识的东西，例如 segatools 的 IO DLL（`legacy`）。加载器同样可以为一个 DLL 拼函数表（`sins_plugin::interface::table`），以后运行旧接口的插件靠的就是这一点。不管由谁加载，由文件得到的插件待遇相同：文件发生变化时重新看一遍，由此得到的插件替换正在运行的旧插件；没有得到插件的文件变化后也重新看。文件若在导出数据里说明了自己的名字、版本和更新地址，核心不运行它就能读到，并以此为准。`legacy` 不接手导出 `sins_plugin_register` 的 DLL。
- **已发布的函数不会无声消失**：`crates/sins-plugin/samples/functions.txt` 记着插件编译时用过的每个函数（名字和签名数）。新函数或改过的函数由测试追加一行；sins 这边的测试要求其中每一行 sins 都还提供，所以改动或删除函数时测试会失败并指出是哪一行。要么保留它，要么手动删掉那一行，表示 sins 从此不再加载用它编译的插件：它们要么不再可用，要么由认识旧函数的转换插件接手。正式发布前可以直接删行，发布后删行就是一次明确的决定。
- **正式发布之后的接口变更**：函数只增加时不需要任何处理。必须删除或改变函数时，计划由一个转换插件接手旧插件，旧插件不用重新编译。转换插件是一个加载器，和 `legacy` 一样只用公开接口：sins 不加载的文件本来就会交给加载器，它认出为旧接口编译的 DLL，自己加载，自己拼一张旧样子的函数表（没变的函数填 sins 现在的，变了的填它自己的实现），再调用那个 DLL 的注册函数。所以**函数始终只由 sins 提供**，核心不为兼容增加任何东西，旧插件用的仍是 sins 的句柄和同一条总线。转换插件随 `sins.exe` 分发，本身是新接口的普通插件，写完后不再修改；sins 再变时它自己也由下一个转换插件接手，多代之间逐级相接。服务这一层的改动不需要它：新格式用新的成员名，旧成员由提供方或任何一个普通插件继续提供。正式发布前不做这件事，旧插件直接重新编译。
- **函数之外的约定各有检查**：接口里的常量（`MERGE_*`、`DEVICE_*` 等）由测试锁定数值并与 C 头文件对照；文本格式（清单、设备与镜像描述、变换、`graph` 的输出等）和服务载荷（控制描述符、命令记录、卡片等）各有样本文件（`crates/sins-plugin/samples`、`crates/sins-sega/samples`），由一侧写出、另一侧读取，写法或读法一变测试就失败。文本只增加键或在行末增加字段，已有内容含义不变。载荷里自己带长度、或读取方只读到已知部分为止的（如控制描述符）同样只在末尾增加；其余的（卡片、卡片事件、命令记录、网络转发）读到最后一段结束为止，没有余地，发布后格式不变，要换格式就另起一个成员名，旧成员照常提供。
- **函数表里只有两类东西**：搭建服务所需的（服务、状态、引用、钩子、设备，以及查看总线的 `graph` 和 `on_topology`），和关于调用者自己的（日志、名称、停止、`when`、设置、加载器），后者由句柄认出是谁。一件事若能由插件用这些函数做出来，它就是服务的成员而不是函数。sins 自己知道和能做的其他事都在 `sins` 服务里，**以后的新功能也加在服务里，不加函数**：成员不存在时插件得到一个错误，可以自己决定怎么办，所以新插件在旧 sins 上仍能运行；缺一个函数的插件则根本不会被加载。
- **接口只有原语，描述性的内容都是文本**：函数和结构体只用于服务、状态、钩子，以及插件的启动和停止。插件是什么（注册时给出的清单，TOML，见 `sins_plugin::manifest`）、有哪些设置、游戏怎样连到一个设备、sins 替它自动应答什么、引用怎样变换数值、总线上谁和谁有关系（`graph`），都以文本传递：要多说一件事就多一个键或一个词，不改接口。sins 对文本里不认识的内容忽略并在日志里说明；已有内容的含义改变时才改 `ABI_VERSION`。插件 DLL 的名字、版本和更新地址写在 `sins_plugin_interface` 里，sins 不运行它的任何代码就能读到，清单里若也写了则必须一致。
- SDK 在每个回调边界捕获 panic：`start` 中的 panic 等同于初始化失败并回滚；其余回调记录一次日志后按 `Flow::Continue` 处理，裸设备回调则返回错误。C 插件的崩溃无法隔离。

### 停止与副作用归属
- 插件经句柄留下的一切（服务、`State` 值、`Hook`、订阅、设备接管、裸传输、加载器）都记在它名下。停止时依次：先停依赖它的插件 → 拒绝新的调用并撤销全部注册 → 等正在执行的回调返回（最多 5 秒）→ 按相反顺序执行 `on_stop`、结束 `Ctx::spawn` 的线程并释放回调 → 句柄失效。
- 初始化失败与 `sins` 退出走同一条路径。实现见 `bus::Plugin::stop` 与 `plugins::instances`。
- 游戏打开的设备通道与插件无关：每次请求现查当前接管者。

### 响应式依赖
由 `plugins::instances` 决定谁该运行：每当有变化，就重复"挑一个该启动或该让位的"直到稳定。
- 服务消失或换了提供者，使用它的插件随之停止，条件恢复后重新启动；`Ctx::when` 里的部分只影响它自己。
- 同一服务有多个提供者时，`PluginOrder` 最高的运行，其余候补；它停止或失败时自动接手。开机时低优先级的先等高优先级的出结果，避免来回切换。
- 替换自己所依赖的服务、相互等待等情况不会反复切换，只会停在等待状态。
- 设备换手期间，写入与 IOCTL 最多等 1.5 秒；新的接管者会补收到一次 `on_open`。

### 服务覆盖与槽位缺失裁决
- 当外部插件 `custom_nfc` 与内置 `nfc` 同时声明 `provides = ["nfc"]` 时，`custom_nfc` 整块覆盖内置 `nfc`（内置版不启动）；仅当 `custom_nfc` 初始化失败并回滚时，内置版作为 fallback 启动。
- 若第三个插件依赖内置 `nfc` 独有的私有槽位 `stateA`，则**仅停用第三个插件自身**并精确报错提示如何在 `sins.toml` 中禁用 `custom_nfc`，绝不反向停用用户显式安装的主驱动。

## 5. 单轮平铺拓扑与内置插件组成

所有内置插件与外部 DLL 在同一轮 `start_in_order` 拓扑中平权调度，任一插件初始化失败均可独立 `remove_plugin` 回滚：

| 插件 / 服务 | 依赖 | 职责 |
| :--- | :--- | :--- |
| **`sins`** | `provides = ["sins"]` | 内核对插件的出口：配置路径、命令行、hook DLL 路径（`hooks`，x64 与 x86 各一）、调试开关、配置语言、`exit`、`sins.hook.ready`、`sins.settings.declared`、`sins.settings.unused`（配置里没有任何插件使用的键，每行一个；判断时算上已登记但没在运行的插件，所以被关掉的插件的设置不在其中）、`sins.settings.dropped`（要从配置里删掉的键，每行一个：所在段的插件用 `unused_settings` 说它不可能是自己的设置）、`sins.plugins.updatable`（声明了更新地址的插件 DLL，每行一个：名字、版本、更新清单地址、DLL 路径）（均已统一为 `State`）；`dipsw.1`..`dipsw.8` 状态（机台的 DIP 开关，由插件设置，插件 `system` 在游戏握手时写给游戏）；`game`、`game_id`、`platform_id`（这台机台是什么：游戏族、游戏 ID、平台 ID。每一项都是 `[sins.platform]` 里写的值，没写时取游戏插件提议的，都没有则为空；`sins` 只是保管它们，不知道含义，也没有任何插件因它们而运行或不运行）；`platform.game`、`platform.game_id`、`platform.platform_id`（`[sins.platform]` 里原样写的值，没写为空，游戏插件按第一项判断）；`proposed.game`、`proposed.game_id`、`proposed.platform_id`（游戏插件在认领游戏期间写入，多个写入时按插件优先级取值并在日志里提示）；`registry` 状态（`MergeMode::Keyed`，游戏在 Windows 注册表里读到的虚拟键值，每行一个 `<根>\<键>\<值名> <类型> <数据>`，由插件写，hook 握手时整张取走；hook 只有"按表回答"的机制，自己不认识任何键）；`paths` 状态（同样是 `Keyed`，游戏访问的路径实际落在哪里，每行一个 `<原路径前缀> <目标>`，匹配最长的前缀，同样由插件写、hook 握手时取走）；`names` 状态（`Keyed`，游戏查询的域名指向哪里，每行一个 `<域名> <目标>`，只有域名表示不存在，目标为 `*` 表示交给 Windows，域名以 `*` 开头表示所有以其余部分结尾的域名）；`network` 状态（`Keyed`，游戏以为这台电脑所在的网络，`local`、`router`、`subnet`、`mac`、`broadcast` 各一行）；`addresses` 状态（`Keyed`，游戏到某个地址的连接实际连到哪个地址，每行一个 `<原地址> <目标地址>`，端口不变）；`certificates` 状态（`Keyed`，游戏在 Windows 信任的之外再信任的根证书，每行一张，DER 的 base64；只在游戏的进程里有效，不改 Windows，域名与有效期仍由游戏检查，见 `winhook::certs`）；`pc` 状态（`Keyed`，这台电脑在游戏眼里的样子：`name`、`timezone`、`day`、`set_clock`、`restart`、`hidden` 各一行）；`functions` 状态（`Keyed`，某个 DLL 的某个函数回答什么，每行一个 `<DLL>!<函数>[@<序号>] <类型> <值>`，DLL 名以 `$` 开头表示它本来就不存在）；这些表同样由插件写、hook 握手时取走；`ignored` 状态（`Latest`，状态不采用的来源，每行一个 `<状态> <插件> [<标签>]`，所有插件写的行合在一起，立即生效，见第 2 节）；`handshake` 钩子，游戏进程连上、拿到设备和设置之前运行 |
| **`auto`** | `provides = ["auto"]`, `uses = ["sins"]` | 只补全 `sins.toml`，不识别游戏，也不往文件里写游戏族和 ID：是哪个游戏由游戏插件每次启动时现认（`sins` 的状态 `game`），所以同一份配置换了游戏照样能用。文件夹里没有 `sins.toml` 时，等插件都启动过、且有游戏被认领才生成一份（没有游戏的文件夹不生成），内容是说明和钩子 `import` 里各插件加进来的设置（`sins.toml` 的写法，`#` 开头的行是给玩家看的说明）；每次启动收到 `sins.settings.declared` 时都按声明把整个文件重写一遍：顺序与多语言说明来自声明，值保留用户写的，缺的补默认值；没有运行中插件声明的项及其注释、文件开头用户自己的注释都原样保留；`sins.settings.unused` 里的键（拼错的、插件已不在的）不删除，而是停用：挪到文件末尾写成 `#~ <完整键> = <值>`，对其他一切而言它只是注释；之后只要有插件认得它（例如插件放回来了），就自动恢复成原来的设置；登记了 `*` 的插件自己管这一节有哪些键：它用 `unused_settings` 指出的键同样停用，停用后只有它按名字描述了这个键才恢复，光靠 `*` 不恢复；`sins.settings.dropped` 里的键直接从文件里删除；有读不懂的内容时不动文件 |
| **`migrate.segatools`** | `uses = ["sins"]`，`auto`、`launch` 可有可无 | 挂在 `auto` 的钩子 `import` 上，只在生成 `sins.toml` 的那一次起作用：把 `segatools.ini` 里玩家的设置交给 `auto`，并收拾文件夹（见规则 2）。迁移自别的工具就是另一个 `migrate.*` 插件，`auto` 不认识任何工具 |
| **`update`** | `provides = ["update"]`, `uses = ["sins"]` | 启动几秒后在后台依次检查 `sins.exe`（`[update] url`）和每个声明了更新地址的插件 DLL（`Plugin::UPDATE_URL` / `sins_reg_update_url`，经 `sins.plugins.updatable` 得知），方法完全相同：取 JSON 清单（可以列出多个版本，各自写明需要的最低 sins 版本 `min_sins`；sins 取其中自己能运行的最高版本，其余不下载）、按版本比较（插件用它自己登记的版本）、下载、校验 SHA-256 与 x64 PE；`sins.exe` 再跑 `--self-check`，插件 DLL 须导出 `sins_plugin_register` 并且接口与当前 sins 相符，并从一份副本登记（不启动）出同样的名字与清单里的版本；最后先存下再改名换掉原文件，下次启动生效：`sins.exe` 存为旁边的 `.tmp`，插件 DLL 存在插件目录下的 `.sins-update` 文件夹里（sins 只从插件目录本层的文件加载插件，sins 中途退出留下的下载不会被当成插件或交给加载器）。插件 DLL 换的是插件目录里的原文件，运行中的副本不动，内核也不为它热重载（`loader::defer`）。`[update]` 的 `enable = false` 全关，`skip` 按名字跳过（`sins` 指 `sins.exe`），`mirror` 加在每个下载地址前。`[update.urls]` 按插件名指定清单地址，代替插件自己声明的（例如测试版通道）；每个声明了更新地址的插件都在那里列出一项，默认值是它声明的地址（运行时用 `describe_settings` 说明，随 `sins.plugins.updatable` 变化）。内核只知道 DLL 与地址，不懂插件的业务 每一项的状态写在状态 `items` 里（每行 `<名称>\t<版本>\t<状态>\t<备注>`）；有 `http` 和 `webui` 时自己登记“更新”页，页上可以要求重新检查（`POST /pages/update/check`）。有失败的项目时自己再试：先等 1 分钟，之后每次加倍，最长 1 小时；有人要求重新检查时从头算。网络类的失败按语言说明原因。下载时发现新版先说一声，进度写在 `items` 的备注里；30 秒内收不到 32 KB 就算太慢而放弃，已收到的部分留在暂存位置旁的 `.part` 文件里，下次（包括重启之后）用 `Range` 从断点接着下。各个项目同时检查；1 MB 以上的文件在服务器支持 `Range` 时分成 8 段同时下，每段各有自己的 `.part` 文件 |
| **`patch`** | `provides = ["patch"]`, `uses = ["sins"]` | 补丁，开关依次听玩家的（`[patch.set]`）、插件的（状态 `set`，`Keyed`，写法与 `[patch.set]` 相同）、补丁文件的 `default`，都没说就保持文件原样。挂在 `launch` 的钩子 `program` 上改将要运行的程序，游戏文件不动，sins 自己不带任何补丁。每个程序一个补丁文件，适用于它的所有版本，名字是全小写的程序文件名加 `.toml`，例如 `chusanapp.exe.toml`，格式见 `patch.rs` 开头和官网的“补丁与带壳程序”。文件名不带版本，版本是补丁自己的事：每处改动用 `find` 写明那里的字节（`??` 为任意），由插件在程序里找，数量与 `count`（默认 1）不符就不提供；`replace` 与 `find` 逐字节对齐。只靠字节分辨不出的地方用 `at` 写明位置（模块加载后相对起始的内存位置，不是文件偏移：同一版本的不同脱壳文件布局不同，加载后的位置相同），这样的补丁必须用 `build` 写明版本（PE 头里的时间戳，同一版本的各份脱壳文件相同，入口点不一定）。`id` 相同的是同一个补丁的几种写法，取第一个适用的；有不认识的键的补丁不用，其他照常，因为少看一个键可能就改错了意思。补丁文件可以有多个来源，一个来源是一个文件夹，依次是：`sins\patches` 本身（用户自己的）、其中的各个文件夹（别人给的，按名字排序）、`[patch] url` 里的各个地址（默认是 github.com/nerimoe/sins-patches）。来源之间不互相引用，只按 `id` 合并，所以第三方只需写自己的补丁，用户用了哪些来源也都是自己填的。地址上的 `<url>/<文件名>` 每次启动为每个程序各取一次，页面上的“重新获取”再取一次，存在 `sins\patches\online` 里，每个地址一个文件夹，不碰用户的文件；取不到时用上次的，服务器回答没有（404）时删掉上次的。游戏启动不等下载，用的是启动那一刻本地已有的文件。要给哪些程序找补丁，看 `launch` 用钩子给它看的是哪些；游戏的 DLL 不在其中，所以改不了。每个补丁是 `[patch.set]` 里的一个开关，默认值就是游戏文件现在的状态，所以文件里已经打上的补丁也能关掉；不适用的补丁不提供，并记入日志。程序真正启动时按当时的文件和开关再改一遍；新的补丁文件下载到后，用 `Launch::look_again` 让 `launch` 再给看一次。BemaniPatcher 的网页用 `tools/patches/from_bemanipatcher.py` 转成这种文件 |
| **`crackproof`** | `uses = ["launch"]` | 提前挂在 `launch` 的钩子 `program` 上（`on_program_early`），把加壳（CrackProof）的程序换成解开后的，其他插件看到的就是解开的程序：用 `third_party/senbei`（Senbei 中解开 EXE 与 DLL 的部分，AGPL，解法与原版一致，只是保留 EXE 的重定位表）当场解出，几十毫秒，不落盘。壳的代码从不运行，不需要机台上的驱动。DLL 也一样：启动前在 `places` 以及 Unity 的 `*_Data\Managed`、`*_Data\Plugins` 里按文件开头找出带壳的，用 `Launch::set_files` 报给 `launch`，走同一个钩子解开；游戏打开文件（Unity、Mono、Mod 加载器读 .NET DLL）或让 Windows 加载 DLL（`LoadLibrary`）时拿到的是解开的。.NET 的 DLL 会补上“只有 IL”的标记，否则 BepInEx 的预加载器不肯改它。别的壳由第三方插件用同样的办法支持 |
| **`devices`** | `provides = ["devices", "raw.*"]`, `uses = ["sins"]` | **每一类由 sins 接管的设备对应一个服务 `raw.<种类>`**（如 `raw.nfc`、`raw.led15093`），只在机台有这类设备且没被玩家全部关掉时存在。**设备就是这个服务上的钩子**：每台设备一个，以设备名为名，只归一个插件（独占钩子），挂上去就是认领（`device::Device::of(&服务, 名字)` 后 `claim`，C 里是 `sins_device` 与 `sins_claim_device`），优先级最高的插件拿到，其余的照独占钩子的规矩停下等待。游戏对设备的每次打开、关闭、读、写、ioctl 都是一条消息（首字节是操作码，格式见 `abi::Api::add_device` 与头文件的 `sins_add_device`），内核把它交给钩子，把处理者写回的内容交还游戏；游戏进程自己用预先应答答掉的请求，事后在插件自己的线程上以同一个钩子的 `DEVICE_MIRROR_EVENT` 消息告知。内核里设备专用的接口只剩两个：给服务加一台带连接方式的设备（`add_device`，只有 `devices` 用），和把一个状态绑成某台设备的预先应答（`hook_mirror`）。服务的状态 `devices` 列出这一类的各台设备（格式同 `declare`）；玩家开关设备在下一次游戏握手时生效。设备由插件经状态 `declare` 声明（`device::Devices::declare`，每行 `<id> serial <口> <速率>` / `hid` / `ioctl` / `off`。机台上同类有多块的设备（如两块灯光板）各有玩家认得的名字，名字后跟 `<种类>.<序号>` 说明它是什么：`led_1p led15070.0 serial 21 115200`；序号由 `Devices::declare` 按声明顺序给，只有与这类设备通信的插件用；没写种类的设备，种类就是它的名字、序号为 0，如 `nfc`）。`frame.*` 一律按种类认领：声明里种类是自己的设备全部接管，声明晚到的也一样，同一设备取最后加载的插件的；每台机台都有的 io4、读卡器、VFD、keychip、hwmon 是它自己声明的。玩家只能在 `[devices]` 里写 `<id> = false`，表示接了真设备、sins 别管；机台上声明了的每台设备各有一项（运行时按声明描述，默认 `true`），`[devices]` 下没有以设备命名的小节；这一节里凡不是已声明设备名的键，`devices` 在游戏握手时（那时该声明的都已声明）各提示一次，并用 `Ctx::unused_settings` 交代去向：不是任何设备的名字暂存到文件末尾，等有人声明了这台设备再回来；根本不是名字的（如设备名下的小节）直接删除。游戏握手时（`sins` 的 `handshake`）按当时的声明更新各服务里的设备，没人声明的名字不是设备：插件要一台自己的设备（如游戏会打开的某个 COM 口），就自己声明它，再用 `Devices::when_device` 按名字取；仅被认领的设备才通知 `hook` 拦截，其余直通真实硬件 |
| **`launch`** | `provides = ["launch"]`, `uses = ["sins"]`，`amdaemon` 可有可无 | 按命令行或 `[launch]` 启动 daemon 与游戏、注入 hook（进程注入本身在 `winhook::inject`，x64 / x86 都由它处理）、游戏结束时让 sins 退出；状态 `places` 公布它找程序的地方，每行一个文件夹：命令行或 `[launch] game` 写了带路径的程序时是那个文件夹，否则是 sins 所在的文件夹及其中的 `bin`、`Package`；只写了文件名的程序从其中第一个有它的文件夹启动，找游戏和 amdaemon 的插件也看这里；`game` 留空时用状态 `game`（游戏插件给的 exe 名和参数），它不在 `places` 的任何一处时不启动游戏，只启动 daemon 并随它退出；`daemon` 留空时运行自己的钩子 `daemon`（`amdaemon` 在上面填命令行），游戏本体是否加载 hook 看状态 `game_devices`（游戏插件给的：游戏主程序自己打开的设备，只给它挂这些；没给则和 amdaemon 一样全挂）、`game_args`（游戏插件给的启动参数，例如画面大小）；`game_dlls` / `daemon_dlls`（配置加上插件经同名状态添加的）按角色注入、按位数筛选，加载失败的跳过；hook 最后注入，这样程序入口处最先运行的是它，也挂钩入口的 mod 看到的已经是 sins 处理过的函数；广播 `launch.process.started`、`launch.process.exited`。**实际运行的程序由插件决定**：它读出程序文件，运行钩子 `program`，各插件依次修改。它不知道有加壳这回事：解壳的插件自己声明提前。每个程序在启动时跑一遍；只做设置（`sins.exe --setup`）时，知道会启动什么后跑一遍，让插件能说明自己有什么（如 `patch` 的开关）；插件写事件 `look` 可以让它再跑。结果与文件不同时，创建进程后、在它一条指令都没执行之前把 PE 头和各段写进已映射的映像（`winhook::inject::fill_image`），映像不在首选基址时按重定位表修正，并把主线程的起始地址改成真正的入口；之后导入表、TLS 都由 Windows 的加载器按新的映像处理，不落盘。launch 自己不认识壳，也不认识补丁。关掉它，sins 只托管设备 玩家可以打开 `[launch] game_without_sins` 让 sins 完全不进游戏本体的进程 |
| **`data`** | 加载器 | 插件目录里的每个 `.toml` 是一个不写代码的插件 `data.<文件名>`：表是服务，键是状态，原样写到总线上（字符串、字符串列表按行、`true`/`false`、字节或字节列表）；`uses = [...]` 让它只在这些服务在的时候运行，例如某个游戏的服务。它在内置插件之后加载，所以它的值优先；放进去就生效，删掉就恢复 |
| **`bepinex`** | `uses = ["sins", "launch"]` | 游戏所在文件夹里有 `BepInEx\core` 时，让游戏启动时加载它：把自己带的一个小 DLL（`crates/bepinex`，只有 x64）加进 `launch` 的 `game_dlls`，它在游戏进程里等 Mono 启动，随即运行 BepInEx 的预加载器，环境变量与 Doorstop 设置的相同。BepInEx 自带的加载器 `winhttp.dll`（即 Doorstop）会被同一文件夹里的 amdaemon 也加载，有的版本还占用脱壳的 `amdaemon_api.dll` 要用的地址，所以移进 `BepInEx` 文件夹；同名的其他 DLL 不动 |
| **`game_folder`** | `uses = ["sins", "launch"]` | 把插件目录旁边的文件夹 `game`（即 `sins\game`）里的 `.dll` 与 `.asi` 按文件名顺序加进 `launch` 的 `game_dlls`。这些是 mod，不是 sins 插件，sins 对它们一无所知，也不认识其中任何一个；位数不符、加载失败时怎么办由 `launch` 决定，与其他插件加进来的一样 |
| **`real`** | `provides = ["real"]`, `uses = ["devices"]` | 机台上哪些设备接了实体、接在哪，玩家在 `[real]` 里按设备名（与 `devices` 相同）填写：串口设备填 COM 口号，0 为不使用，说明里带上机台上的口号；按硬件标识自动找到的设备（IO4）填开或关，默认开。它自己不和任何设备通信：驱动插件用状态 `kinds`（`Keyed`）报自己会的设备种类（`Real::speaks`），它为机台上属于这些种类的每台设备列出一项设置（运行时描述），并在状态 `attached` 里给出玩家接了实体的那些设备（格式同 `devices.declare`，位置换成实体所在处）。驱动因此不用自己区分同类的多台设备，也没有自己的设置；`[real] enable = false` 关掉全部 `real.*` |
| **`real.io4`** | `io4`、`real` | 接在这台电脑上的真实 IO4 板或兼容板的驱动，`[real] io4 = false` 时不使用（HID `0CA3:0021`，64 字节输入报告）。游戏仍然只和 `emulate.io4` 通信，看不到真实的板；本插件读板子的报告，把每个开关、ADC、旋钮、投币按原样写成 `io4` 上各自状态的一个来源（标签 `board`），和键盘等来源一起合并，也能被 `Ignore` 单独排除；游戏写给板子的输出（`io4.gpio/pwm/unique.changed`）转发给真实的板。板子可以随时插拔：每秒找一次，插上时才建立来源并补发最近的输出，拔掉时来源随之撤回。开关按板子的电平读入，与 `io4.active_low` 异或成“按下”再写入，`emulate.io4` 再翻回去，所以游戏看到的和板子给的一致。与 `[devices.io4] enable = false`（游戏自己直连真实的板，sins 不经手）是两回事 |
| **`real.led15070`** / **`real.led15093`** | `mux.led15070` / `mux.led15093`、`real`、`led15070` / `led15093` | 接在这台电脑上的真实串口灯板的驱动，没有自己的设置。游戏仍和模拟灯板通信，真实灯板归本插件自己管，不是把游戏的数据包照搬过去：① 找板靠插件自己的节拍，和游戏发不发命令无关，板子可以随时插拔，拔掉后每 2 秒再找一次；② 板子一到，先问它是什么（`0xF0`，回答里没有型号就什么都不发，过后再问），再由插件告诉它怎么工作（15093：不超时熄灯、不回应），然后按模拟灯板此刻的状态恢复（15070：每盏灯的亮度、三路输出、颜色；15093：颜色），因为游戏有些东西只在开机时设一次（舞萌的亮度），靠“之后收到的命令”补不回来；③ 板子在的期间，游戏设置灯光的命令（15070：`0x30`–`0x3F`；15093：`0x3F`、`0x80`–`0x86`）在处理完时（`Handlers::on_done`）按原样写过去，渐变因此和游戏一致，其余命令（复位、读写 EEPROM、应答开关、查询、boot loader 和固件）一概不发。有哪些板、各在哪个串口由 `real` 给出（`Real::attached`）；游戏没在模拟灯板上设过任何东西的板不去找，所以 `[devices]` 里关掉、由游戏直连的板不会被打开。恢复用的状态是模拟灯板每块板自己的状态（`<板号>.gs` 等），随时可读，所以插件什么时候启动都一样 |
| **`amdaemon`** | `provides = ["amdaemon"]` | 设置 `delivery`（server / client → dipsw1）和 `path`（amdaemon 在哪；留空时自己找：先看 `launch` 的 `places`，也就是游戏旁边，再看 sins 所在的文件夹）。状态 `files`（游戏插件给：这个游戏给 amdaemon 的 JSON 文件名，每行一个，按游戏让它读的顺序，文件在 amdaemon 旁边）、`change`（游戏插件给，每行 `key = <JSON>`）、`settings`（它自己给：本机此刻生效的整份配置，JSON，随文件清单、改动、DIP 开关、地区变化；找不到 amdaemon 时没有。要按游戏文件办事的插件读它，比如游戏插件从里面的 `input` / `output` 查按键和输出在 IO 板上的位置）。sins 自己把这些文件合成一份：按文件里的 `condition` 挑出适用于本机的（`dipsw` 对照 DIP 开关，`region` 的 `JPN` / `EXP` / `CHN` 对照 `keychip` 的状态 `region`；含有 sins 判断不了的条件的文件不用，并记入日志），表逐项合并、后面的盖过前面的，数组整个替换，最后套上各插件的改动，写到 `%LOCALAPPDATA%\sins`，amdaemon 只读这一份，所以 sins 认为的配置就是 amdaemon 实际读到的配置。游戏插件没有列出的文件（如 `config_hook.json`）不读，想改的内容写进 `change`。amdaemon 自己读多份文件时也几乎如此（读自它的 `ConfigJson::merge`，并用它实测过），不同之处在已知游戏的文件里都没有出现：某个文件里关掉（`enable: false`）的小节，它不取该文件这一节的其他内容，后面的文件若只写一句打开，必填项就缺了，它会拒绝启动，而 sins 这里那些内容照常算数；某个文件的小节里没写 `enable`，它就当作打开，哪怕前面的文件关了它，而 sins 这里保持原样；`input`、`output`、`jvs`、`credit.coin_selector_AS6DB` 里的数组它另有合并方式。它另外声明注册表里 `HKLM\SOFTWARE\TFPaymentService` 整棵子树归游戏自己（e-money 打开时 amdaemon 要在那里建键写值，非管理员会被系统拒绝，随后既不收币也不扣点），经 `launch` 的钩子 `daemon` 交出命令行；游戏握手时按当时的机台算出生效的配置，把读卡器的口与速率声明给 `devices`。sins 不往游戏目录写文件 |
| **`dns`** | `uses = ["sins"]` | SEGA 各类服务器的域名表。按 `[dns]`（`default`、`router`、`startup`、`billing`、`aimedb`）经 `sins` 的 `names` 写出；hook 握手时取走，改动在游戏下次启动时生效（游戏本体的服务器地址本来就是启动认证时拿到的，运行中只换域名会让查卡和游戏数据分属两个服务器）。关掉它，游戏连真实的服务器 |
| **`netenv`** | `uses = ["sins"]` | 店内局域网。按 `[netenv]`（本机与路由器编号、MAC、广播转发）经 `sins` 的 `network` 写出，网段取 `keychip` 的 `subnet`（没有 `keychip` 插件时用自己的 `subnet` 设置）；hook 握手时取走，改动在游戏下次启动时生效。关掉它，游戏看到的是这台电脑真实的网络 |
| **`relay`** | `provides = ["relay"]`, `uses = ["sins"]`（默认关闭） | 转发：让游戏发往服务器的流量都经过 sins 并记入日志。它不往 `names` 里写，而是挂在 `sins` 的 Hook `tables` 上改写各插件合并之后的结果，所以无论是谁、以什么优先级写的域名都经过它。对其中指向服务器的每个域名，在本机 `127.83.82.x` 上监听（首次见到时指向同一服务器的域名共用一个地址，因为 amdaemon 要求其中一些解析结果相同，例如两个路由器域名；端口取 `[relay] ports`），收到的连接原样转发给该域名当前指向的服务器；HTTP 请求会把 `Host` 改回服务器的名字，并且每个请求一条连接，所以每个请求都在日志里。amdaemon 不接受本机地址作为服务器，所以域名实际指向没有人使用的 `192.0.2.x`，再由 `addresses` 把到那里的连接转到监听地址。它不懂任何协议内容；别的插件可以通过它的服务 `relay` 看到并改写 HTTP 回复，还能用它的一个固定地址顶替回复里提到的另一台服务器（`sins_sega::relay::Exchange`），例如下面的 `allnet`。**在线换服**：游戏运行中 `names` 的指向变了（例如改了 `[dns] default`），之后到达的连接就转发给新服务器；凡是引出过另一台服务器的请求，它会向新服务器原样再问一次，换成新服务器给的那台，游戏不知情。只应在两局之间换；游戏启动时从旧服务器拿到的设置和活动要到重启游戏才更新；游戏本体服务器是 `https://` 的不接管。关掉它，一切和没有它时一样 |
| **`allnet`** | 有 `relay` 时用它 | SEGA 启动认证（PowerOn）的知识：回复里有游戏本体服务器的地址，游戏之后不再解析域名，所以把它换成转发的地址，否则游戏会绕过转发。没开转发时什么都不做 |
| **`vfs`** | `uses = ["sins"]` | 机台的各个盘在这台电脑上是哪些文件夹：按 `[vfs]`（`amfs`、`appdata`、`option`）经 `sins` 的 `paths` 写出 `E:`、`Y:`、`C:\Mount\Option` 和 AppUser 目录的去向，并在 `registry` 里写出盘符；缺的文件夹在游戏握手时由它创建，`amfs` 里没有 `ICF1` / `ICF2` 时也由它按游戏 ID 与 `game_version` 生成一份（已有的绝不改动；不知道版本时只提示）；三个文件夹的默认值就是游戏旁边的 `amfs`、`appdata`、`option`。关掉它，游戏去找机台上的盘。amdaemon 自己的 API 里说这些盘在哪的两个函数，也由它经 `functions` 按同一张表回答 |
| **`keychip`** | `provides = ["keychip"]`, `uses = ["sins"]` | 机台系统告诉游戏的 keychip 信息，是注册表里的一组值：按 `[keychip]`（序列号、游戏与平台 ID、店铺网段、地区、系统标志）经 `sins` 的 `registry` 写出；状态 `subnet` 把店铺网段、`region` 把地区告诉其他插件。关掉它，游戏去找真实的 keychip。keychip 的安全功能是设备 `nusec`：`emulate.nusec` 内置 segatools 的那组计费证书与公钥（开着 accounting 的游戏要向 keychip 取这两样，取不到就报 949），`[emulate.nusec]` 的 `billing_ca`、`billing_pub` 可以另指文件 |
| **`system_info`** | `uses = ["sins"]` | 机台系统关于自己的信息（系统版本、平台名、温度阈值等），游戏要在注册表里读到；没有设置，经 `sins` 的 `registry` 写出 |
| **`system`** | `uses = ["sins"]` | 机台主板保存的设置，游戏从系统文件盘上的 `sysfile.dat` 读：免费游玩（`[system] freeplay`）和 DIP 开关（`sins` 的 `dipsw.*`）。游戏握手时由它改写这个文件，文件在哪里按 `sins` 的 `paths` 查；文件由游戏第一次启动时自己生成，所以从第二次启动起生效。关掉它，文件保持原样 |
| **`amvideo`** | `uses = ["sins"]` | 经 `sins` 的 `registry` 告诉游戏用哪个 DLL 设置屏幕、屏幕是什么样。指向的 `$amvideo` 并不存在，它的几个函数由这个插件经 `functions` 写出，什么都不做；关掉它，游戏去找真实的 amvideo.dll |
| **`pcbid`** | `uses = ["sins"]` | 机台主板的序列号（`[pcbid] serial_no`），游戏把电脑名当作它，经 `sins` 的 `pc` 写出。关掉它，游戏看到真实的电脑名 |
| **`clock`** | `uses = ["sins"]` | 游戏看到的时间：日本时区、把每天压缩成 19 小时以跳过维护、拦下改时间，经 `sins` 的 `pc` 写出。关掉它，游戏直接用 Windows 的时间 |
| **`dvd`** | `uses = ["sins"]` | 对游戏隐藏光驱，经 `sins` 的 `pc` 写出 |
| **`display`** | `uses = ["sins"]` | 游戏画面的显示方式（窗口或全屏、边框、大小、显示器），经 `sins` 的 `display` 写出。它不认识任何游戏：每个游戏的插件读出后用自己游戏吃的方式落实——Unity 游戏翻译成启动参数（`launch` 的 `game_args`），Direct3D 9 游戏写进 `sins` 的 `d3d9`，由游戏进程里的钩子照着改窗口。关掉它则游戏按自身方式显示 |
| **`windows`** | `uses = ["sins"]` | 游戏可以对 Windows 做什么：默认拦下重启，经 `sins` 的 `pc` 写出 |
| **`frame.*`（8 个）** | `provides = ["frame.<dev>"]`, `uses = ["devices", "raw.<dev>"]` | 申请 `raw.<dev>` 列出的这一类全部设备，在字节与命令之间转换。机台没有这一类设备、或玩家把它们都留给了游戏时，`raw.<dev>` 不存在，本插件连同其上的 `mux.*`、`emulate.*` 和所有依赖该设备服务的插件都不运行。`nusec`、`hwmon` 没有帧，原样转发 |
| **`mux.*`（8 个）** | `provides = ["mux.<dev>"]`, `uses = ["frame.<dev>"]` | 同一份实现，把命令分给任意多个插件 |
| **`emulate.*`（8 个）** | `provides = ["<dev>"]`, `uses = ["mux.<dev>"]` | 内置处理器，管理 `[emulate.<dev>.*]` 配置并提供简单抽象 |
| **`game.*`（4 个）** | `provides = ["<game>", "<game>/*", "<机台>/*", "cabinet/*"]` | `game.mai2`、`game.mu3`、`game.chusan`、`game.chuni`：机台知识。四个都在运行，各自判断游戏是不是自己的，不是就待命（四个共用 `recognize.rs`。它们是普通插件，只用公开的原语；SDK 的 `sins_plugin::game` 只管从游戏文件里读出 exe 在哪、ID 和版本，第三方游戏插件照 `docs/plugins.md` 的 Games 一节写）：`[sins.platform] game` 写了游戏族时，那一族的插件干活，其余不干，谁都不看文件；没写时，在 `launch` 的 `places` 里找到自己 exe 的那个干活。干活期间它打开以游戏族命名的服务（`mai2`、`chusan` 等，没有成员，存在即表示“游戏是这个”），其余的事都在依赖这个服务的部分里做，所以不再干活时全部自动收回，只为某个游戏工作的其他插件也依赖它；它向 `sins` 提议游戏族、ID（游戏自己的文件 → `amfs` 里的 ICF → 默认 ID，最后一种是猜的，日志说明）、平台和版本，向 `launch` 给出 exe 名和参数，自己的设置也只在这时写进配置（登记时标为隐藏，在依赖游戏服务的部分里用 `describe_settings` 描述）。用哪个游戏插件和游戏 ID 互不决定，插件不因为 ID 不在自己的列表里而拒绝。干活时：给机台的输入起名字（硬件地址 → 名字），包括 `test`、`service`、脉冲 `coin`、摇杆、滑条的列，不碰键盘。这些输入属于机台，按机台的部分各成一个服务：IO 板上的（`mai2/io`、`mu3/io`、`chuni/io`，这几个游戏里是 IO4，别的游戏可以是别的板）和滑条上的（`chuni/slider`），游戏插件有对应的设备时才有；成员的名字只取服务名里 `/` 之前的部分，所以不论接在哪块板子上都是 `mai2.p1_button1`、`chuni.slider.1.up`。每个机台都有的 `test`、`service`、投币不跟机台走，统一在 `cabinet/io`（`cabinet.test`、`cabinet.coin`），由干活的游戏插件提供，只管这几样的插件写一遍就能用于所有游戏。两个 CHUNITHM 共用一种机台，`game.chuni` 和 `game.chusan` 都把按键放在 `chuni/io` 下，谁干活谁打开，只有新版独有的东西才用 `chusan` 这个名字，比如广告牌和风塔的灯在 `chusan/led`。IO 板上每样东西在第几位，游戏插件不写：它只写游戏给每个按键起的名字（`button_01`、`photo_sensor_1`）、按下时是高是低、给人看的文字，位置从 `amdaemon` 的 `settings` 里查（游戏自带的 amdaemon 配置就是这么写的），所以 `/io` 服务在查得到之后才有，配置变了就按新的重建，配置里没写的按键就没有并记入日志。没有 amdaemon 的旧版 CHUNITHM 由插件自己写位置。ONGEKI 的配置里每个开关只按位置起名（`switch_player_0_05`），输出则是几路合起一个名字（`switch_00_15`），没有别的信息；哪个是哪个键、哪盏灯写在游戏程序自己的表里，游戏插件照那张表按这些名字写。灯也是机台层的东西：灯板上的在 `<game>/led`（`mai2/led`、`mu3/led`、`chusan/led`，指向设备层灯板的引用，每块板一个状态，按它在机台上是什么起名：`mai2.led.1p.gs`、`chusan.led.left`、`mu3.led.lights`），接在 IO 板上的灯由游戏插件从 IO 板的输出里解出来：maimai 的读码器灯、摄像头灯是 `mai2.led.reader.1p` / `.2p`、`mai2.led.camera.ring` / `.rec`（位置同样查自配置），顶部灯是 `mai2.led.billboard`，ONGEKI 六个按键的灯是 `mu3.led.buttons`，各在自己的 `/io` 服务里，所以带灯的插件也不用碰设备层。`cabinet.coin.block` 在机台不收币时为 1：游戏收币时让板子的一路输出保持打开（机台上它放行投币口），不收时松开，所以这个状态在那路输出关着时为 1（配置里叫 `coin_block`，ONGEKI 是 `switch_20_23` 的第二路，各游戏位置不同）。这些输出和按键一样带描述，种类是 `Lamp`（开 / 关）或 `Colors`（每盏灯的 R、G、B），`ControlKind::is_output` 区分“游戏设、插件读”和“插件设、游戏读”。设备层只有板子本身的东西：`slider` 是按板子上报顺序编号的 32 格（`cell.<n>`）和灯，“第几列、上格下格”是机台层 `chuni/slider` 的映射；把灯板、滑条等设备声明给 `devices`，DIP 开关交给 `sins`，给 amdaemon 的文件清单和改动交给 `amdaemon`，游戏本体要不要 hook 交给 `launch`。`[game.chusan] cabinet = "sp" / "cvt"` 决定其中的差别 |
| **`keyboard`** | `RESIDENT`，按需 `when_service` | 单一内置键盘/鼠标映射插件，根据 `[keyboard]` 与 `Graph` 中的已描述控件动态建立绑定，使用带按键标签的连接写入 `State`。它不认识任何游戏：默认用哪个键由控件自己说明（`Control::key`），内置与第三方插件相同 |
| **`http`** | `provides = ["http"]` | 仅基于公共 SDK 与 `std::net` 实现的只读 HTTP + RFC 6455 WebSocket API：提供只读 `/api/graph`、`/api/states`，以及唯一实时/输入通道 `GET /api/ws`；按客户端请求按需引用计数订阅状态（无客户端时零订阅，`prefixes` 默认不匹配 `mux.*.commands` 等高频内部日志以保住共享内存快照快路径），仅允许向已描述控件发送输入并在断开或心跳超时时立即释放该连接打开的全部输入；自己不处理的请求（含其他 `/api/*`）经 `Hook("request")` 交给别的插件，并注明是否来自本机（`x-sins-peer`）。默认仅允许 loopback 地址，绑定非回环地址需显式开启 `allow_remote`；无 CORS，WebSocket 握手同样严格校验 `Origin`、`Sec-Fetch-Site` 与 `Host`（`Host` 须指本机：`localhost`、地址（未开 `allow_remote` 时仅回环地址）或 `[http] names` 中的名称，开了 `allow_remote` 也挡住 DNS 重绑定）；`http` 停止后连接线程不再调用它（等正在进行的调用结束，并关闭套接字） |
| **`webui`** | `provides = ["webui"]`, `uses = ["http"]` | 网页外壳：把各插件在状态 `pages` 里声明的页面各放进一个标签页（独立 iframe），并提供公共的 `/ui/sins.css`、`/ui/sins.js`。它不认识任何页面，第三方插件用同一条路（`sins_plugin::web`）。`sins.exe --setup`（状态 `sins.setup`）时打开浏览器，`launch` 则不启动游戏 |
| **`page.dashboard`** | `uses = ["http", "webui"]` | 仪表板：按 `webui` 的状态 `panels` 画出机台，同步灯光，点按即输入，并标出哪些插件能按到哪里。它不懂任何机台，图由 `game.*` 声明（`crates/plugins/src/panels.rs`） |
| **`page.settings`** | `uses = ["http", "webui"]` | 设置页与 `/api/settings`，表单由各插件声明的设置项生成。和 `sins` 一样由宿主直接交给它能力（`manage.rs`：列出插件与设置、校验并就地改 `sins.toml`、保留注释），因为插件之间看不到彼此的设置。只接受本机请求；`secret` 的设置只说有没有设 |
| **`page.about`** | `uses = ["http", "webui"]` | 版本、路径与插件状态 |
| **游戏与兼容插件** | 按需声明 | `mai2`、`mu3`、`chusan`、`chuni` 等游戏适配插件，以及加载 segatools 的 `aimeio` / `mai2io` / `mu3io` / `chuniio` DLL 的 `legacy` 插件（DLL 导出的每一组都会初始化，与游戏无关，因为 DLL 内部可能互相依赖）。各适配器只通过 `dllhost` 按名字调用函数：x64 DLL 在 sins.exe 里调用；x86 DLL 由 SysWOW64 的 rundll32 加载 x86 hook（入口 `DllHostW`）作宿主，经两条命名管道（调用 / 回调）转发，宿主随 sins 退出；DLL 打印的内容（`printf` 等与 `OutputDebugString`）经宿主的标准输出进 sins 的日志，每行带 DLL 文件名，每秒最多 50 行 |

### 配置
- 来源只有 `sins.toml`，由内核读取，不可替换。`[sins.*]` 是 sins 自己（游戏进程里的 hook）的设置，其余每一段都属于同名插件，内置和第三方没有区别；插件不能叫 `sins`。插件启动时可以写这个文件（如 `auto`）：全部启动之后内核若发现它变了，就重新读一次再配置，此时游戏还没启动，什么都可以变。
- 每个 `[<name>]` 对应插件的一个实例；`use = "<插件>"` 为同一插件再开一份。与插件同名的服务随实例改名，其他服务仍只有一份，后来者候补。
- `plugins::config` 按插件登记的设置项检查配置：类型或范围不符时用默认值并指出该键，拼错的键给出最接近的候选。
- 配置变化时，受影响的实例先收到 `update`，不能就地应用才重新启动。补写默认值不算变化。
- 默认值只在声明处写一次：插件的 `config!`，以及内核 `sins` 插件为 `[sins.*]` 声明的设置。hook 拿到的是 `sins` 填好默认值的设置，不再有自己的一份。
- 平台等段在插件之外。IPC 服务先于插件启动，hook 连接时拿到的是当时的配置，在 IPC 握手时下发给各游戏进程内的 `sins_hook.dll`，后者不自行读取 `sins.toml`；这些段改动后需要重启 `sins`。
- 点号前缀按组级联 `enable`，例如 `[emulate]`。

## 6. 配置与状态

> 已经实现。

sins 里的每个值只属于两层之一，判断标准只有一条：**谁有资格决定它**。

| 层 | 是什么 | 谁来定 | 在哪里 | 例子 |
| :--- | :--- | :--- | :--- | :--- |
| **配置** | 玩家的意图：只有玩家知道、要玩家拍板的事 | 只有玩家 | `sins.toml`，一次运行中不变 | 服务器、keychip、游戏 exe、`[game.chusan] cabinet = "sp"`、`[amdaemon] delivery = "client"`、键位、开关插件、"用的是真读卡器" |
| **状态** | 其余一切：由意图和知识推出来的、或者玩的过程中在变的 | 只有插件 | 总线，随时可变 | 设备与 COM 口、dipsw、amdaemon 读哪些 JSON 及其改动、往哪个进程注入哪些 DLL、按键、滑条、灯光、卡片 |

dipsw 和一个 io4 按键在总线看来是同一种东西：某个插件以自己的身份写下的值。它们的区别不在值本身，而在**读的一方什么时候读**（见下）。

### 规则

1. **配置只表达意图。** `sins.toml` 里只有插件用 `config!` / `Setting` 声明过、带多语言说明的项。能由插件推出来的值不是配置，不在 `sins.toml` 里，也不能在那里指定。
2. **插件不写配置。** 认出来的结果不写进配置：是哪个游戏由游戏插件每次启动现认并作为状态发布，`[sins.platform]` 的三项默认都是空的，写了才算数。唯一的例外是第一次生成 `sins.toml` 时，`auto` 把 `migrate.segatools` 从 `segatools.ini` 里读到的设置填进去：这些本就是玩家的选择，只是先给个起点，之后归玩家改。同一次里 `migrate.segatools` 还把文件夹从 segatools 的样子收拾成 sins 的样子：`segatools.ini` 里 `[…io] path` / `path32` / `path64` 指的 IO DLL 移进插件目录（和任何运行中放进插件目录的文件一样，随即被加载），只有 segatools 才用得到的文件（调用 `inject` 的启动脚本、`inject` 本身、脚本里 `-k` 指的以及名字带 `hook` 且会读 `segatools.ini` 的 DLL）移进 `segatools_backup`；`segatools.ini` 也移进去；有 IO DLL 时在工作目录（`sins.toml` 旁边）留一份副本，因为它们按 `.\segatools.ini` 自己去读，副本开头注明 sins 不读它。`[io3]`、`[io4]`、`[ir]`、`[slider]` 里的按键是 segatools 自带的 IO DLL 的设置：没有别的游戏 IO DLL 时导入到 `[keyboard]`，有就留给它；没导入的一律只说“DLL 可能会读”，sins 不收集各家 DLL 的段名。不删除、不覆盖任何文件，移不了的留在原处，做了什么写在 `sins.toml` 开头的说明里。`sins.toml` 只有玩家会写；sins 只在里面生成说明，并以注释形式列出可设置的项和它们的默认值，只有没被注释掉的行才是玩家的设置。没有任何插件使用的设置，sins 会把它停用（`#~` 行）而不是删除，值不变，用得上时自动恢复。
3. **状态只能由插件改。** 想改某个状态就写插件（或装一个现成的）。每个插件以自己的身份写值，取值规则是总线已有的那套，不另设"配置覆盖插件"的规矩：
   - 单个值：取优先级最高的来源（外部插件排在内置插件之后，优先级更高；同类按 `order` 与加载顺序）。
   - 列表：所有来源的并集。
4. **插件停掉，它写的状态由总线撤回**，下一个来源的值接上；再加载就回来。状态因此始终一致，不会残留旧值。
5. **读状态的一方写明自己什么时候读。** 有的持续读（io4 每次轮询读按键，立即生效）；有的只在某个时刻读一次（launch 在启动进程时读命令与注入的 DLL，hook 在握手时读设备端口，`system` 在握手时读 dipsw，游戏在启动时读 dipsw）。只读一次的，之后的变化记一条日志"下次启动生效"，和真机拨了 DIP 开关要重启一样。
6. **改写状态的插件读的是它自己的数据，不是配置。** 不写代码也能用的改写插件，数据文件跟插件放在一起（如 `sins\plugins` 里的 `.toml`），不进 `sins.toml`：放进去就生效，删掉就恢复。

### 机台描述

机台描述不是静态文档，而是各服务下的成员、引用关系与按连接记录的活跃状态。`sins.exe --describe` 启动全部插件、不启动外部游戏进程，按服务打印所有状态值、引用边（`ref name -> target`）、每条连接的插件名与标签（`<- keyboard [F1]`）以及钩子链：

```
[devices]  (devices)
  declare = led_left led15093.0 serial 22 115200  <- data.my-cabinet
  declare  <- game.chusan
    led_left led15093.0 serial 20 115200
    led_right led15093.1 serial 21 115200
    slider serial 1 115200
  declare = nfc serial 4 115200  <- amdaemon
[mai2/io]  (game.mai2)
  p1_button1 -> io4.switch.0.2
  coin -> io4.coin
[sins]  (sins)
  dipsw.1 = 00  <- data.my-cabinet
  dipsw.1 = 01  <- amdaemon
  dipsw.2 = 00  <- game.chusan
  hook handshake: amdaemon -> devices
  hook tables: relay
  conn test <- keyboard [F1]
[nfc]  (emulate.nfc)
  conn scan <- keyboard [Enter]
```

### 各插件的分工

- **`auto`**：只补全配置文件，不识别游戏。第一次生成 `sins.toml` 时用钩子 `import` 问各插件有什么要带过来（见规则 2）。
- **游戏插件**（如 `game.chusan`）：机台知识。由 `cabinet` 推出 dipsw2/3、LED 板的端口、有没有 VFD、滑条、游戏本体要不要 hook；把这个游戏给 amdaemon 的文件清单和需要的改动（如 2.55 的旧版认证）交给 `amdaemon`；把设备登记给 `devices`。
- **`amdaemon`**：amdaemon 的知识，不认识任何具体游戏。由 `delivery` 推出 dipsw1；游戏插件列出的 JSON 文件由它按各自的 `condition`（`dipsw`：sp / cvt 看开关 3，server / client 看开关 1；`region`：对照 keychip 的地区）挑出适用的，连同各插件交来的改动合成一份交给 amdaemon，所以游戏插件只列文件名，不必挑文件。从合成的结果里读出读卡器的口与速率交给 `devices`；拼出启动命令。
- **`devices`**：内置每台机台都有的设备（io4、读卡器、keychip 等），加上插件登记的设备，注册为传输通道。
- **`sins`（内核）**：dipsw 等发给 hook 的值，由插件经总线交给内核，在 IPC 握手时下发。

### 输入：地址、名字与按键

三件事分属三个地方：

| 映射 | 是什么 | 归谁 |
| :--- | :--- | :--- |
| 硬件地址 → 名字与控件描述 | 机台知识，固定不变：`chuni.ir1` 是 `io4.switch.0.13` | 游戏插件，用 `Export::control` 一步定义引用、声明式 `RefTransform` 与 `Control` 描述 |
| 名字 → 按键 | 玩家的意图 | 单一 `keyboard` 插件的配置 `[keyboard]`（如 `chuni.ir1 = "4"`、`io4.switch.0.2 = "Space"`、`nfc.scan = "Enter"`） |
| 输入设备本身 | 键盘、鼠标、手柄、网页面板、手台 | 各自独立的插件，通过 `Graph` 发现控件并打开带标签的 `Interface::state_as` 连接 |

- `emulate.io4`、`emulate.slider` 将硬件引脚/滑条列描述为 `Advanced` 控件；`emulate.nfc` 提供 `Normal` 级别的 `scan` 状态供 `card_file` 触发，彻底不再直接读键盘。
- 游戏插件用 `control` 在单一真值表上声明玩家按键（`Normal` 级别，含多语言、分组、顺序）、每个机台都有的 `cabinet.test`/`.service`/`.coin`（作为到 `io4` 的透明 `Ref`）、`mu3.lever`（双向 `IntConvert` `Axis`）以及 `chuni.slider.1..16.up`/`.down`（滑条每列的上下两格）；滑条整排的 `slider.touch` 和游戏打在滑条上的灯 `slider.lights` 是无描述的引用，给自带滑条的插件用（`legacy/*` 的 `chuniio` 就只用 `chuni/slider`）。按键没有整块位图入口：一次读出多个键的来源（`legacy/*`）用 `sins_sega::Buttons` 逐键写，只写变了的键。
- 单一 `keyboard` 插件通过 `Ctx::graph()` 发现活跃控件，为需要的服务动态挂载 `ctx.when_service`，并在专用线程上用一个不可见窗口接收 Raw Input（`WM_INPUT`：键盘常开，绑定 `Mouse` 时才加上鼠标；无论谁在前台都收得到）。按键的状态只来自这些事件：每个事件说明哪个键按下或松开，鼠标事件说明移动了多少（会报绝对位置的设备，如远程桌面，则按它报的位置）。不安装钩子，不向系统查询按键状态，也没有定时器和轮询；Windows 在通知按键变化的那一刻，查询到的仍是变化之前的状态，两者并用会把一次按键算成两次。事件按不可变快照即时写入 `State`；服务或拓扑变更时重建并释放消失的连接，保证不卡键。
- 只能依赖轮询的旧式 segatools IO DLL（`legacy`）支持通过 `[legacy].poll_rate_hz`（默认 `1000` Hz，范围 `60..=4000`）配置并热更新轮询频率：更高频率缩短采样延迟但提高 CPU 与 `dllhost` IPC 开销，更低频率省 CPU 但增加最多一个周期延迟。

### 和现状相比要改的

- ~~`devices`、`launch`、内核从总线读结构类的值；`auto` 不再写；`game.chusan` 的 `cabinet`、`amdaemon` 的 `delivery`。~~ 已完成。`[launch] daemon` 和 `game` 一样留作玩家的选择，留空时用插件给的。
- ~~键盘移到 `keyboard` 插件；`emulate.slider` 按列的状态。~~ 已完成。
- ~~刷新时没被玩家设置的项以注释列出；`sins.exe --describe`；`sins\plugins` 里的 `.toml` 数据插件（`data`）；`io4` 的 `active_low` 改成状态，取最后加载的插件的，`[emulate.io4.switch]` 去掉。~~ 已完成。

### 待定：玩家的设置与插件的要求走同一条路

> 没有实现，1.0 之前定下来：它要改插件接口。

有些事玩家有设置，插件也有要求，例如私服插件需要某个补丁关闭。现在由拥有者自己裁决：`patch` 先看 `[patch.set]`，再看状态 `patch.set`（各插件的要求），再看补丁文件的默认值；`amdaemon.change` 只有后两层。够用，但“哪个设置对应哪个状态”只写在拥有者的代码里，总线和设置页不知道，别的设置（服务器、keychip）被插件改了也看不出来。设想是：

- **状态分输入与自有，默认自有。** 自有的只有提供该服务的插件能写，是它报告的事实（如 `patch.items`）；输入是别人能写的要求（如 `patch.set`、`nfc.card`）。现在任何插件都能写任何状态，事实可能被误改。这只防误写，不防恶意：插件与 sins 同一进程，读取也不限制。
- **设置项可以绑定到一个输入状态。** sins 以“玩家”的身份把 `sins.toml` 里写明的值写进去，优先级是玩家 > 外部插件 > 内置插件。玩家删掉那一行，值就撤回。来源列表里因此看得到是谁的意见，设置页直接用它。
- **设置项只绑定输入，不绑定事实。** 拥有者仍是两者之间唯一的中介，可以检查、可以不照做并说明原因。只在启动时用一次的（端口、路径）不绑定。

`patch.set` 与 `[patch.set]` 同名、同键、同写法，就是为了以后能这样绑定而插件不用改。等第二个需要它的地方出现，或者到 1.0 之前再做。

## 7. 设备告知的值与事件：命名与性能红线

值和事件都是 `State`，区别在创建时声明的 `MergeMode`：值保存到下次变化，随时可读，订阅时先收到当前值；事件（`MergeMode::Event`）只投递给当时的订阅者，不保存。沿用三段式命名 **`<域>.<对象>.<动词过去式>`**（及简短信号状态名）：

| 服务 / 域 | 状态名 | 类型 | 触发时机与载荷 |
| :--- | :--- | :--- | :--- |
| `nfc` | `nfc.polling.changed` | 值 | `START_POLLING` (`1`) / `STOP_POLLING` (`0`) |
| `nfc` | `nfc.card.detected` | 事件 | 边沿触发：卡片出现或更换 (`CardEvent`) |
| `nfc` | `nfc.card.read` | 事件 | 每次 `CARD_DETECT` 向游戏返回卡片 (`CardEvent`) |
| `nfc` | `nfc.card.removed` | 事件 | 边沿触发：卡片离开读卡器 |
| `nfc` | `nfc.led.changed` | 值 | RGB 灯光变更 (`r, g, b`) |
| `nfc` | `nfc.led.thinca` | 值 | 原始 `0x82` Thinca 灯光载荷 |
| `nfc` | `nfc.mode.normal` | 事件 | 收到 `TO_NORMAL_MODE` (`0x62`) |
| `io4` | `io4.coin` | 值 | 0 号投币口的投币开关，是按钮（`MergeMode::Or`，一个字节，非 0 为闭合）：闭合的那一刻计一枚。多个来源同时按着只算一次闭合，所以键盘插件和同样读键盘的 IO DLL 读到同一次按键时只投一枚 |
| `io4` | `io4.coin.add` | 事件 | 别处已经数好的硬币（实体板的计数器、`chuniio` 的计数、`Io4::insert_coin`）：`chute: u8, count: u16` |
| `io4` | `io4.button.changed` | 值 | 游戏读到的开关位图，变化时更新 (`[u16; 2]` LE) |
| `io4` | `io4.coin.inserted` | 事件 | 投币计数增加 (`chute: u8, added: u16, total: u16`) |
| `io4` | `io4.gpio.changed` | 值 | OUT 报告 `0x04` GPIO 载荷 |
| `io4` | `io4.pwm.changed` | 值 | OUT 报告 `0x05` PWM 载荷 |
| `io4` | `io4.unique.changed` | 值 | OUT 报告 `0x41` Unique 载荷 |
| `led15070` | `<板号>.fet` / `<板号>.dc` / `<板号>.gs` | 值 | 每块灯光板现在显示的内容，每块板各有自己的状态，一直保留到下次变化 |
| `led15093` | `<板号>.lights` | 值 | 中二灯光板（看板、AIR 塔）每块板现在显示的颜色 |
| `slider` | `slider.lights` | 值 | 中二滑条灯光更新 |
| `vfd` | `vfd.state.changed` / `vfd.text.written` / `vfd.image.drawn` | `vfd.state.changed` 是值，另两个是事件 | VFD 显示更新 |
| `nusec` | `nusec.play_count.added` | 事件 | 游玩次数增加 |
| `sins` | `sins.hook.ready` / `sins.settings.declared` / `exit` | `sins.settings.declared` 是值，另两个是事件 | 带 hook 的进程已读到配置；运行中插件声明的设置与段；退出请求（`code: u32`） |
| `launch` | `launch.process.started` / `launch.process.exited` | 事件 | 子进程启动/退出 |
| `mux.<device>` | `commands` | 事件 | 原始命令与回复快照（仅在有订阅者时构造与广播） |

**性能红线**：
1. 禁止对高频无变化轮询帧（如 1000Hz 空 `io4` poll）无条件广播，仅广播状态边沿变化。
2. 所有广播点在构造载荷前先检查 `has_subscribers()`（无锁原子计数），0 订阅者时零分配跳过。
3. C ABI (`include/sins_plugin.h`) 与 Rust SDK (`crates/sins-plugin`) 暴露对等的原语与载荷布局，载荷格式见 [docs/plugins.md](./plugins.md#payloads)。
