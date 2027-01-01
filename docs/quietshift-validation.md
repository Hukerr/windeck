# QuietShift 接入验证记录

## QuietShift Auto 1.2.0 自动维护验收

2026-12-31，Windows 11 x64。WinDeck v0.2.16 是本轮开发版，v0.2.17 和工具 1.3.0 为隔离测试版本。本节记录本地测试，**未发布 WinDeck、未安装到系统、未更换用户正在运行的程序或资料**。来自真实发布渠道的测试只读下载，在独立 Windows 桌面与独立资料中运行。涉及签发、切换、授权拒绝和故障注入的演练使用独立测试密钥、工作目录与本机测试源。复核流程见[维护指南](quietshift.md#兼容构建更新)。

### 十项验证

| 项目 | 实测结果 |
| --- | --- |
| 1. 跨版本迁移 | 从原发布提交编译旧程序。v0.2.10 入口 → v0.2.14 宿主 → v0.2.15 迁移宿主 → v0.2.15 多组件 → v0.2.16 通过。另测 v0.2.14 直接开始，以及较晚升级时经固定 v0.2.15 宿主取得 v0.2.16 安装基线。保留原选择、窗口和输入。用 86 个签名分块重组本轮测试安装包，校验版本、签名、锁、拒绝记忆和显式重试，停止在实际提权之前。 |
| 2. 多组件升级与降级 | 已安装布局下的 v0.2.15 直接切换到 v0.2.16，对应 Worker 也为 v0.2.16。回放旧签名清单没有切换、没有再次请求机器授权。冷启故障后恢复原 v0.2.15 组。新装布局从 v0.2.16 启动，另测 v0.2.17 的试用、确认和离线回退。 |
| 3. 应用版本不变时更新 SDK | 取正式 v0.2.15 安装包解出的程序，内置 1.0.0 在隔离配置中收到官方 1.2.0，归档逐字节匹配。隔离测试源下同一进程 PID 52772 从 1.2.1 切换到 1.3.0，故障版本 1.4.0 被隔离。 |
| 4. 关闭应用检查 | 关闭应用间隔后，正式旧版和新测试版均继续检查 SDK，无新的应用检查时间戳。托盘冷启也完成检查。关闭总授权后两条计划均暂停。正式 SDK 计划为 3,600,000 ms，测试时钟设为 5 秒，未将加速测试当成整小时实测。应用默认 900 秒，1 分钟档实测 62,648 ms。 |
| 5. 仅上游发布兼容工具 | [双构建测试](../tests/quietshift-tools-build.cjs) 在隔离副本替换临时工具公钥及对应锁后，冻结 439 份输入。第一次正常 Tauri 构建使用 1.2.0，再只向临时源投放签名 1.3.0。第二次 EXE 中出现仅存在于新版 `verification.rs` 的探针，解出的 `start.cjs` 与签名模板逐字节相同，新增文件被纳入清单，78 项变 79 项。两次均核对构建标识和 Doctor，原有输入不变。 |
| 6. 摘要与安装布局 | 对生成的 Rust、桥接脚本、信任文件、额外 DLL、过期构建标识和损坏缓存分别测试拒绝。对签名包的独立副本分别改写 `windeck-session.cjs`、增加未列文件、损坏 Worker，真实 Windows 程序均进入 `rolledBack`。固定 Node 摘要、OpenJS 签名及项目专用脚本校验仍生效。 |
| 7. 中断和回退 | 注入离线状态后无新请求，恢复后 806 ms 补查。回环 HTTPS 强制截断，2,360,000 字节样本中重试传输 1,067,594 字节，Range 续传复用 83,830 字节，完整块复用 1,208,576 字节。签名错误、同版内容变化、越级、预发布、降级、损坏块和组件意见冲突均被拒。仅终止经核对的试验宿主，离线恢复上组，失败版本被记录，计时恢复。 |
| 8. 业务和权限 | 实际 Worker 的 `--windeck-worker-check` 返回 `windeck/admin/1 0.2.16 streaming`。拒绝 v0.2.10、错误作用域和不满足最低依赖的 Worker。模拟 UAC 拒绝未循环，主动重试后才继续。跨版保留组字后输入、搜索、反向选区 `[1,4]`、焦点、滚动、窗口边界和托盘，扫描完成后再交接。v0.2.16 → v0.2.17 保留天气窗和悬浮球。修复非活动桌面无法读取光标导致天气窗恢复失败，优先恢复保存位置，再回退主屏。真实界面通过 LinDeck 搜索进入串流，未启动安装。 |
| 9. 最终安装器 | 临时 Windows 签名证书和临时应用密钥的签名包通过 5 个 PE 项目签名、OpenJS、Defender 1.469.49.0、76 份前端资源和 118 个桥接目录文件的复核。Doctor 配合 `--adapter` 和 `--probe` 为 0 错误、0 警告，`fixed-gate`、`probe=matched`、`gatePinned=true`、`osVerified=false`。普通权限重放 NSIS 的 138 条写入与 141 条移除指令，验证 119 个新装文件，覆盖 v0.2.15 后仍保留 33 份旧块和管理文件，修复与移除通过。安装版和便携版均独立启动。 |
| 10. 实际发布路径 | 本地执行 CI 选版和制品校验，安装、便携、Worker 的构建标识一致。`deliverVerified` 第四参读取可信项目的策略，即使制品目录写入 `off` 仍采用签名测试工具。仅允许 `file:` 的 Git 仓库先后签发旧宿主、首次双清单和后续多组件，三份新版文件均按新版算法分为四个 131,072 字节块，逐块重组一致。重复发送保持原状。旧迁移清单和旧块不变。另核对已发布 v0.2.15 的原文和 30 个迁移分块，篡改会被发布回调拒绝。没有触发线上工作流。 |

### 可核验的输入和输出

[官方标签 v1.2.0](https://github.com/Hukerr/QuietShift/releases/tag/v1.2.0) 指向 `0534e9680991aa3e6c658234552dcf698995ee8f`。Release 与官方分发分支的两个签名归档一致，验签后核对 52 个运行时文件、91 个工具文件。WinDeck 的应用身份、签名公钥、项目证书、更新地址、SDK 信任根和 Node 下载脚本与迁移前一致。

| 文件 | SHA-256 |
| --- | --- |
| 官方 `quietshift-auto-1.2.0-kit.zip` | `a580dc5dd8abcaad48e6f5f20c24566bd5e7bd55b9ac974ca24d3e6e116a385c` |
| 官方 `auto-v1.qsu` | `99cc7ce9ed2b8332c137ef77fc769399027a1abeafd8fbd02b6546a6416cabcc` |
| 官方 `tools-v1.qsu` | `b6765153eca5605323d32705e0e683cd0176712fa0511cbdcc846c086f7699a0` |
| 已发布的 WinDeck v0.2.15 `latest.qsu` | `56334c019a15a195adb272c0f7b7b14033ec9f9959b28c92862899e258b9c13c` |
| 本地原项目未签名 NSIS | `0a2f25a4bee3ad46be9decfeff5c09353f859e36469a73887a704ba2faef7078` |
| 隔离临时签名 NSIS，32,937,752 字节 | `6bf842efd950619337cffae6edd2f69229801c341ed1d6df5adae9a2b79fe435` |
| 隔离临时签名便携版，12,805,080 字节 | `ade6d8ddf5c0e8c2925c8929a40e3e74e171d96f675c8c94185f1d7ef077ebb0` |
| 临时签名 `components.qsu`，121 块 | `4b288497b10ef9ee2202565f76a6e09702adfb901b8e7e842d74ae7a122d7d47` |

原项目的未签名构建使用生产信任配置。签名验收仅在独立副本使用临时密钥与叶证书，未导入系统受信任根。初次测试证书带有 CA 标记，被现有验证器正确拒绝。重建临时叶证书后通过。未签名桥接目录缺少生产 Gate，Doctor 会提示 `ADAPTER_UNVERIFIED`。本地测试哈希只标识本次验收，不能用于正式发布。

### 复测自动维护

在普通权限 Windows x64 开发机上安装项目构建工具和 7-Zip，从项目根运行。最后一项在系统临时目录生成测试信任和独立的 Cargo 目标目录，实际构建两份 NSIS，不启动安装器，也不使用正式签名密钥。

```powershell
node vendor/quietshift-auto tools status
node vendor/quietshift-auto tools check
node scripts/quietshift-build.cjs prepare
node --experimental-strip-types --test tests/*.test.mjs
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib
node tests/quietshift-tools-build.cjs
```

- 生产源 `tools check` 实测为 `compatible / 1.2.0 / bundled / unchanged`。项目 Node 测试 105 项通过，Rust 340 项通过、22 项默认忽略。另行执行真实签名迁移和串流回环专项。Svelte 检查 0 错误和 0 警告。发布与防火墙隔离检查通过。上游 Node 测试 90 项通过，另验 Go、Rust 原生互操作及 9 种迁移决策。
- [测试工具包](../tests/quietshift-tools-fixture.cjs) 使用独立签名域和临时目录。生产脚本没有测试公钥或改写下载地址的选项。[工具与发布测试](../tests/quietshift-tools.test.mjs) 另覆盖试用失败隔离、离线复用、同版冲突、错误签名和 Git 写入前的否决。
- [桌面测试](../tests/quietshift-sets-desktop.cjs) 复用下文的临时应用验收方法。v0.2.15 的完整源取自 `cb9270b2a67e42e4d9bad9aae5691af39c58a555`。搭配该版桥接器、v0.2.15 与 v0.2.16 的两个宿主和 Worker，设置 `WINDECK_TEST_INSTALLED=1` 即可从已安装组开始。另用 v0.2.16 的桥接器和 v0.2.16、v0.2.17 的程序，加上 `WINDECK_TEST_NEW=1` 验证新装交接。迟到用户测试关闭这两个变量，把 v0.2.15 程序和 Worker 放在 `lab/previous`，v0.2.14 放在 `lab/old`，其余用新装布局。每次使用全新测试资料，先保存同一选择生成的桥接器，再切换版本。
- [组件校验测试](../tests/quietshift-components.test.mjs) 用实际签名清单验证 `components verify --stdin`。它不激活新归档、不启动后台下载、不写坏版本记录。已确认的异常 SDK 返回与本地不同的结论时，中止该轮更新，不能用内置版复核同一请求后强行放行。SDK 探测失败另由独立更新流程处理。此行为更新了下文 v1.0.0 的历史描述。

### 仍需单独验证的系统操作

安装、机器写入与 UAC 同意或拒绝使用临时目录模拟，未在现用电脑请求系统提权。还需在获准的可还原测试机上核对实际 Program Files 权限、Gate 提权写入、跨账户 UAC、系统注册、真实安装和卸载、快捷方式与开机任务、Sunshine 安装和串流、驱动、服务及防火墙行为。未发布新版 WinDeck，正式工作站签名、GitHub Release 和线上分发回验留到明确授权的发版流程。

## QuietShift Auto 1.0.0 和 WinDeck v0.2.15 多组件验收

2026-12-31，Windows 11 x64，普通用户。下表中的 v0.2.15 和 v0.2.16 是开发验收构建。**这些本地制品没有用于 GitHub 发布、应用分发或安装到用户电脑。** 正式发布另行构建和签名。 已发布的 v0.2.14 客户端只在独立资料目录中连接过官方 SDK 源。升级步骤和发布过程见[维护指南](quietshift.md)。

### 验收范围

- **官方源实测**使用 v0.2.14 签名安装包解出的程序与原版桥接器。SDK 来自 [QuietShift 官方签名源](https://raw.githubusercontent.com/Hukerr/QuietShift/quietshift-sdk/auto-v1.qsu)。
- **Windows 隔离实测**使用独立桌面、WebView2、资料目录和真实 Rust 进程。跨版演练使用临时应用身份和测试密钥。原始版本从对应 Git 提交构建。测试版用相同的界面和交接协议，只有隔离构建允许本地更新源、网络状态注入和专用驱动。
- **安装与授权模拟**在临时目录展开预备好的安装基线，替代需要 UAC 的写入。正式包另做项目验签、受保护目录的访问检查、安装器文件指令和非提权启动测试。没有在现用电脑修改 Windows 注册、登录启动项、安全策略、服务、驱动或防火墙。

| # | 场景 | 结果和证据 |
| --- | --- | --- |
| 1 | 从旧版本升级 | 隔离实测。v0.2.10 启动入口 PID 54396 拉起 v0.2.14 宿主 5924，经单文件 v0.2.15 桥接宿主 31076 转交新安装布局的宿主 43776。另测从 v0.2.14 入口开始，保留 5 分钟间隔。 |
| 2 | 主程序与管理程序协作 | 隔离实测。升级到 v0.2.16 后，宿主 43304 对应 v0.2.16 管理程序。模拟拒绝写入后重复检查没有再次请求，显式重试才成功。另一轮仅升级界面，宿主 46472 使用原 v0.2.15 管理程序，机器授权请求为 0 次。签名文件的无副作用探针输出 `windeck/admin/1 0.2.15 streaming`，验证了串流指令反序列化。 |
| 3 | 应用不变，SDK 独立更新 | **官方源实测**。已发布的 v0.2.14 安装宿主保持 PID 65144，内置 rc.6 升至官方 1.0.0。活动记录与最高版本均为 1.0.0，下载包逐字节匹配官方附件。v0.2.15 的签名包再次启动也成功核对了 1.0.0。 |
| 4 | 应用检查关闭 | 官方源和隔离环境均通过。关闭应用检查时 SDK 仍能工作，应用检查时间未生成。测试签名源下 PID 20348 保持不变，1.0.1 升至 1.2.0，故障 1.3.0 被隔离。关闭总授权后两条计划均暂停。 |
| 5 | 离线和恢复 | 仅向隔离构建注入联网状态。离线启动没有新请求，恢复后 949 ms 触发一次 SDK 补查。开发者测试值为 5 秒，未改正式计划。真实应用 1 分钟间隔测得 66,360 ms，另验 5、15、30 分钟、6 小时、关闭及 304 后退避清零。没有断开电脑网络。 |
| 6 | 下载中断和续传 | 本机 HTTPS 服务主动截断响应，实测 HTTP 206 断点续传和已校验分块复用。2,360,000 字节样本的一轮重试传输 1,808,349 字节，复用部分块 141,352 字节、完整块 410,299 字节。未下载迁移包或请求机器授权。分块边界随样本变化。 |
| 7 | 验签及损坏 | 拒绝签名变化、错误应用、错版本、篡改分块及确认前损坏。损坏测试用户的活动宿主后，从签名基线重建。分别破坏安装目录副本中的固定加载器或管理程序，进入恢复状态并禁止串流维护。异常 SDK 在实际组件信封验证失败后回退至 1.0.1。 |
| 8 | 最低依赖 | 将管理程序改为 v0.2.10 或要求 v99.0.0，打包或接收时报 `DEPENDENCY`。拒绝将机器文件声明成用户文件。当前宿主最少要求 v0.2.15，不能选用旧入口处理新命令。 |
| 9 | 启动失败和回退 | 隔离实测。离线冷启动 v0.2.16 后，仅结束已核对 PID 和路径的测试宿主 58988。恢复到宿主 37420 和 v0.2.15 管理程序，阻断失败版本，保留 5 分钟间隔并恢复调度。另测复用管理程序的回退和试用确认前损坏。 |
| 10 | 迁移及数据 | 用本次签名收据和 91 个分块还原完整安装包，验签、版本、锁、忙碌推迟、拒绝记忆和手动重试通过。普通用户可写临时目录被拒，程序文件目录访问检查通过。迁移写入和授权使用模拟。原 24 小时选择、SQLite、更新授权和备份保留。签名版在测试资料上运行 `PRAGMA quick_check`，结果为 `ok`。 |
| 11 | 用户操作恢复 | 真实窗口。输入法组字和扫描期间等待。PID 20348 → 52276 后，设置页、搜索词 `QuietShift`、反向选区 `[1,4]`、焦点、滚动 165.33 和窗口边界 `[975,436,1890,1215]` 保持。验证托盘最小化启动、再次启动唤醒与页面跳转。 |
| 12 | 最终安装产物 | 从下表签名安装包解出并运行 WinDeck，未授权时没有自动更新请求，手动入口仍在。授权后启动及托盘重启均能检查 SDK。搜索 LinDeck 可打开「开启串流」。独立便携程序也能启动。未点击安装 Sunshine。另用普通权限执行安装脚本的 128 条复制相关指令和 131 条删除相关指令，空目录、已有 v0.2.14、损坏修复、移除均通过。 |
| 13 | 用户界面 | 静态搜索、内嵌前端资源对比及真实 WebView2 检查通过。设置页没有 SDK 检查字段、周期或后台记录。SDK 异常只写本地诊断。保留 WinDeck 应用间隔、检查时间和必要的授权重试操作。 |

### 来源和本地构建

[官方 v1.0.0](https://github.com/Hukerr/QuietShift/releases/tag/v1.0.0) 对应提交 `61f3905d5c3d5ed1277aeb6b1a4177b7600259a9`。校验发布的 SHA-256 清单、源码包、工具包和 49 个签名运行时文件。项目中 83 个上游文件与标签逐字节一致，差异范围见[来源说明](../vendor/quietshift-auto/WINDECK.md)。原应用身份、分发地址、公钥、项目证书和 SDK 信任配置与升级前一致，未重新初始化项目。

| 官方文件 | SHA-256 |
| --- | --- |
| `quietshift-auto-1.0.0-kit.zip` | `0ab380951f3696455b65e89821299a6757906adbcd6d96a030eb21a43db7beb2` |
| `quietshift-auto-1.0.0-source.zip` | `3c7f46ebef721352eefa5918084c4d26f59b37eea811d3614bd26f95117ef02e` |
| `auto-v1.qsu` | `c9c143cf393b695f14595efdfcf44c895a6679234d9b4a0dca7b8ac730da984a` |

下表只用于识别这次本机签名的验收构建。**不要在正式资料中安装测试包或混用同版本的其他签名构建。** 同一版本号下不同内容将触发冲突保护。

| 本地制品或包内文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| `WinDeck-0.2.15-x64-setup.exe` | 32502000 | `6ce7cd8e250244c6fb90a8587392f48b8f2fe236db8a3becbbdb8c50fbf3bc5a` |
| `WinDeck-0.2.15-x64-portable.exe` | 12757400 | `d029c5da5bb7a773ae16a2b06443ce8d2fec57af6659f52a8a1689d8ed40448b` |
| `windeck.exe` | 12757400 | `22f93cf4e392f2e8a8bc6a3e139d695c2e8f4defbce16328a4f460b648aa1ce0` |
| `admin/worker.exe` | 1132440 | `6985e8721764bb040467b8ad9e98e63d648d7202314c0b55e132dd3c02c96d8d` |
| `qs-gate.exe` | 3429272 | `2b3ed3220d638c8edc6cf3a718240d7add508cb23ff876c1168248816f49f76f` |

- `doctor` 对工程和最终提取的安装目录均报告 0 错误，`gatePinned=true`，3 个发布组件、2 个安装组件。SDK 策略为 `compatible`，默认 3,600,000 ms。应用默认 900,000 ms。正式周期通过计划值和时钟测试校验，没有把缩短测试周期的结果当作整小时实测。
- 签名前后逐个检查 PE 和桥接内容。安装版和便携版的 76 份前端资源与构建结果相符。固定清单 74 个文件，签名后桥接目录共 109 个文件。Defender 引擎 1.1.26110.12、情报 1.469.49.0 在本次扫描中未报告威胁。WinDeck 项目证书只用于项目内验证，没有加入系统根信任。
- 本机演练生成两份清单和 124 个内容分块，安装基线和分发清单的 `payload` 均为 `266e2b687b991cec3173844c402309883e19291797b920c92271e20b8e412032`。本地 Git 用隔离签名验证兼容清单、组件清单、同版冲突、重复发布、低版本重放和块重组。后续版本不再前移 `latest.qsu`。没有写入远端。
- Svelte 检查 0 错误、0 警告。项目 Node 测试 102 项通过。Rust 库测试 340 项通过、22 项默认忽略，签名迁移专项另行执行。上游 Node 测试 74 项通过。原生互操作演练包含 Go 授权端、Rust 迁移的 9 个决策及旧协议错误复现。Windows 发布检查和防火墙隔离检查通过。

### 在隔离环境复测

在普通权限 Windows x64 测试环境使用 [构建和签发指南](quietshift.md#维护者如何发布)。在项目根目录执行以下命令，最后一条中的 `$extracted` 指向签名安装包解出的根目录。

```powershell
pnpm check
node --experimental-strip-types --test tests/*.test.mjs
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib
pwsh -NoProfile -File tests/windows-release.test.ps1
pwsh -NoProfile -File tests/streaming-firewall.test.ps1
node vendor/quietshift-auto doctor --installed "$extracted/qs-bridge" --expect components
```

- [组件测试](../tests/quietshift-components.test.mjs)覆盖回环 HTTPS、续传、最低依赖、损坏、旧指针、复用和独立 SDK 对组件信封的处理。[SDK 测试](../tests/quietshift-sdk.test.mjs)覆盖计划、签名、试用隔离和回退。[Git 测试](../tests/quietshift-git.cjs)可用 `node tests/quietshift-git.cjs v0.2.13 $exe13 v0.2.14 $exe14 $worker $setup` 检查本地传输。前两份程序取自对应版本，后两份是本次管理程序和安装包。省略后两份文件时仅执行单宿主分发测试。传输测试会重复使用两个 PE 作为数据，真实版本校验另由签名验收和桌面用例覆盖。
- 在隔离桌面运行 `$root = node tests/quietshift-acceptance.cjs init` 只生成一次性**测试夹具**，不会改写 WinDeck 配置或项目密钥。设置 `$env:WINDECK_LOCAL_CONFIG = Join-Path $root 'lab/quietshift.auto.json'`。串行构建临时副本，在各自目录先运行 `pnpm build`，再运行 `cargo build --locked --manifest-path src-tauri/Cargo.toml --bin windeck --features tauri/custom-protocol,quietshift-local`。不要并发改写同一份 `dist`。每份编译产物须先复制到下方位置，避免下一次同名构建覆盖它。
- 归档提交 `3a74752e7cf20f8f72521789011fa57ad29d61e3` 和 `6e94cd8be4fb661121340bfac6fa3989b48da03a` 分别对应 v0.2.10 和 v0.2.14。将旧版测试 EXE 放入 `$root/lab/old10/windeck.exe` 和 `$root/lab/old/windeck.exe`。去掉第一份文件即可从 v0.2.14 入口直接开始。
- 本分支 v0.2.15 和测试副本 v0.2.16 分别放在 `$root/lab/windeck.exe`、`$root/next/windeck.exe`。副本中同步修改 Cargo、Tauri 和包版本。两份程序另加 `worker-only` 特性编译管理程序，放在各自的 `admin/worker.exe`。复制 `node scripts/quietshift-bridge.cjs` 生成的完整未签名桥接目录到 `$root/lab/qs-bridge`。
- 每轮用全新测试目录。分别运行 `node tests/quietshift-acceptance.cjs sets $root`、设 `$env:WINDECK_TEST_REUSE_WORKER='1'` 后的同一命令、以及 `node tests/quietshift-acceptance.cjs sdk $root`。前两轮见[桌面迁移测试](../tests/quietshift-sets-desktop.cjs)，后一轮见[计时与独立更新测试](../tests/quietshift-sdk-desktop.cjs)。测试会终止已核对路径的隔离进程。结束后清理对应测试变量、临时目录和一次性密钥。
- [签发前验证](../scripts/quietshift-components.cjs)支持 `WINDECK_CHECK_MIGRATION=1`。首个桥接版本的签名工作站可以运行 `signed_migration_stops_before_elevation`，它从本地已验签数据还原并校验安装包，测试结束前不会启动安装。测试夹具及其密钥不得进入正式签名目录。

### 上游反馈和待验证项

1. **组件清单与独立 SDK 的边界**。将 `quietshift/components/1` 交给 1.0.0 的单宿主 `native --stdin`，无法得到组件方案。`openComponents` 使用随安装包固定的事务管理器。WinDeck 让已确认的兼容 SDK 在普通进程通过 `channel` 复核同一签名信封，保留固定组件解析、路径选择和授权。此项已由 v1.2.0 的 `components verify --stdin` 接口解决，现有实现及拒绝规则见上文。更新 SDK 不会替换系统信任入口、Node 或组件管理器。
2. **原生管道缺少应用回调**。在官方 `start.cjs components` 文本协议中发起 `stage` 时，原生端无法在申请写入前回应业务空闲状态和项目证书校验。WinDeck 使用 [固定会话适配器](../scripts/quietshift-session.cjs) 对接 `verifyRelease`、`verifyMachine` 和 `canSwitch`。建议上游提供带请求号、超时和取消语义的双向协议，断开时默认拒绝。
3. **从用户级安装迁移到机器级安装**。旧入口不认识机器清单。Windows 不能把普通用户缓存直接当成受保护的提权入口。当前实现先复制到程序文件目录，复验后再请求运行。两步可能分别提示授权，第二步取消时可能留下受保护的迁移包。建议上游提供可审计的 Windows 引导流程、拒绝状态和中断清理接口。项目证书未获 Windows 公共信任，系统可能显示未知发布者。
4. **发版前仍需在可还原的 Windows 测试机验证**。从实际 v0.2.10 用户级安装起步，验证同账户与跨账户 UAC、复制取消、安装中断、重启、正常卸载、快捷方式、计划任务、开机启动和并发用户。确认原资料不被删、入口可恢复、拒绝不反复弹窗。随后用经授权的环境验证真正的管理员管道、Sunshine 安装、服务和防火墙管理。现有测试验证了权限边界和协议兼容性，未在真实系统执行这些管理操作，也未验证公网新版应用分发。

## 米家登录交接与旧版入口兼容性

2026-12-31 在 Windows 私有桌面运行真实 WinDeck 和 WebView2。两个临时构建均包含本次修复，测试版本号为 0.2.13 和 0.2.14，使用一次性本地签名源及单独的配置目录。米家网络层仅提供合成账号和设备，不访问真实账号。未发布这些构建。

| 场景 | 验收结果 |
| --- | --- |
| 临时登录 | 卡片上的记住登录可开关，取消勾选后本地文件删除。更新后收藏与提醒恢复，旧设备键作废。完全退出后再次启动回到扫码页。 |
| 已记住登录 | 从旧格式的 Windows DPAPI 文件恢复，更新时模拟读取超时，卡片显示重新连接。网络恢复后自动显示设备，重启仍有效，期间没有生成二维码，主动断开后文件删除。 |
| 候选程序异常退出 | 观察期内仅结束验明路径的测试宿主。退回上一进程版本后临时登录、收藏和提醒仍有效。 |
| 旧版入口 | 从 v0.2.10 源码编译的测试启动器加载已带修复的缓存宿主，再完成无感切换。临时登录和收藏恢复。未验证旧启动器的异常回退能保留临时登录。 |
| 串流管理 | 读取并核对四份签名发行文件。v0.2.10、v0.2.11 需要先更新入口，v0.2.12、v0.2.13 支持串流。未启动提权助手、安装 Sunshine 或修改系统服务。 |

这些测试不能确认小米云端票据的有效期。已经退出的旧版程序无法补交内存中的临时登录。单元测试见 [米家](../src-tauri/src/mijia/tests.rs)、[串流](../src-tauri/src/streaming/tests.rs) 和 [前端重试策略](../tests/mijia.test.mjs)。

## QuietShift Auto 1.0.0-rc.6 独立调度验收

2026-12-30 在 Windows 11 x64 上验证。WinDeck 仍为 0.2.11。未发布、未覆盖日常使用的安装或配置。

### 来源和开发者计划

- [官方标签](https://github.com/Hukerr/QuietShift/releases/tag/v1.0.0-rc.6) 对应 `42f4256f4888c010766d363f4434f0eb3e46a445`。工具包 SHA-256 为 `36bbe7bb60bb27b86e1740bdebd411c069eadec10a4a33b007e99e66fcabf1c8`，70 个文件和标签内容逐一匹配。保留 WinDeck 原有签发补丁和 MIT 许可。接入前后核对的 16 个文件摘要一致，覆盖应用身份、地址、公钥、SDK 信任配置、证书、签名实现、应用验签、用户间隔及设置页。
- [官方发布附件](https://github.com/Hukerr/QuietShift/releases/download/v1.0.0-rc.6/auto-v1.qsu) 验签为 RC6，313,109 字节。验收时 [SDK 分发分支](https://github.com/Hukerr/QuietShift/commit/90e3f7c13ebe3451c543c8bbe7ee0b238f050744) 的 API、提交地址和原配置的下载地址均返回签名有效的 RC4，312,797 字节。客户端继续运行内置 RC6，未降低版本，也没有修改更新地址。
- `doctor` 扫描原生入口、计时器、设置组件和实际解包的 `qs-bridge`。项目与安装包均为 `compatible`，`native --sdk-plan` 返回 `quietshift/sdk-plan/1`、`enabled=true`、`intervalMs=3600000`。应用默认值仍为 900,000 毫秒。隔离副本改成 30 分钟后仅桥接配置文件摘要变化，恢复默认值后配置与原项目一致。详见[维护说明](quietshift.md#维护者和-ai-助手如何调整配置)。

### 签名安装包与用户设置

- 最终 Windows x64 NSIS 包为 28,249,304 字节，SHA-256 为 `ef706b75b2f5441696b72eaf254719029bba52b9c647bda9e059a50e7aa22d6e`。签名前后核对 WinDeck 安装包、宿主和便携程序，Defender 安全情报 1.469.20.0 未检出威胁。安装包内 64 个桥接文件逐一匹配哈希锁，包含 Node.js 24.24.0、许可证和 `bootstrap/sdk-clock.cjs`。使用包内 Node 在隔离资料中执行 `sdk` 和 `sdk check`，活动版本仍为 RC6。
- 独立执行本次 NSIS 的资源复制和删除指令。空目录安装、覆盖上版宿主、修复缺失及损坏文件后，65 个文件均一致。卸载测试后无桥接残留。没有在日常系统运行完整安装向导。
- 私有桌面运行从最终包提取的原始签名程序。新资料默认 15 分钟，未授权时无 QuietShift 请求。旧资料保留 24 小时、关闭状态和自定义 37 小时。由 24 小时切换到 1 分钟，前后两次应用检查成功记录相隔 65 秒，SDK 检查时间未变。再次设置 5 分钟并重启，选择仍为 5 分钟。设置页、状态消息均未暴露 SDK 计划。单文件便携版保留 3 小时设置及原生验证，不加载外部 SDK。
- 只关闭应用检查时，启动仍独立检查 SDK，未触发应用请求。托盘启动时后台检查成功，唤醒后进入指定页面。改动隔离副本中 `sdk-clock.cjs` 一个字节，启动器拒绝加载，未写入成功检查时间。新资料可记录本机 `unavailable` 诊断。

### 真实客户端与隔离更新源

在私有桌面运行两份 WinDeck 实际程序。使用一次性签名密钥和本地源，仅测试配置把 SDK 等待时间设为 5 秒。应用按真实的分钟间隔运行。用测试构建的连接状态输入模拟离线和恢复，未更改整机网络。默认一小时通过安装程序的实际计划和 Rust 计时边界测试验证，未等待一整小时。

| 场景 | 实测结果 |
| --- | --- |
| 离线启动和恢复 | 未授权和离线时没有新检查。应用检查关闭期间，复测中一次检查在断网前 314 毫秒发起，断网后才完成。统计开始与结束时间确认没有离线发起的请求，恢复后 181 毫秒发起一次补查。计时测试另覆盖重复通知合并、在途成功不重试、在途失败补一次。 |
| SDK 独立切换 | 无应用发布时，兼容 SDK 测试版本 1.0.0 升到 1.2.0，窗口进程 65524、输入、焦点和选区不变。1.3.0 健康检查失败后被隔离，继续使用 1.2.0。错误签名、错误应用 ID、篡改、跨主版本及错误清单核对结果均未获准生效。 |
| 应用调度 | 同一进程切换关闭、1、5、15、30 分钟和 6 小时。1 分钟档两次请求相隔 66,050 毫秒，304 后失败计数清零。SDK 源不可用时应用继续用缓存的 1.2.0 核对清单。 |
| 交接与恢复 | 测试程序 0.2.11 等待组字、输入和扫描完成，切至 0.2.12。搜索词、反向选区、焦点、滚动、窗口位置、托盘和 5 分钟选择均保留。确认后离线冷启动，仅结束已验证路径的测试宿主，自动恢复 0.2.11。当前库和备份 `quick_check` 都为 `ok`。关闭总开关后跨过一个 SDK 测试周期未再检查。 |

WinDeck 的 Node 测试通过 85 项，Rust 通过 328 项，19 项按原设置忽略。Svelte 零错误、零警告。Windows 发布保护测试和本地 Git 签发、重放、冲突、重组测试通过。上游 55 项 Node 测试及 Rust、Go 原生测试通过。见下文[复测入口](#复测入口)。

## QuietShift Auto 1.0.0-rc.5 检查间隔验收

2026-12-30 在 Windows 11 x64 上验证。本轮采用 QuietShift 本地工作树中的 `docs/checks.md`、`auto/native/README.md` 和对应的 rc.5 源码。验收时 GitHub 的 `main` 仍为 `ed13bfadcdec7fcb11a9d7fbdefe801c5a004359`（rc.4）。WinDeck 保留 0.2.11 版本号、原应用公钥、项目证书和清单地址。以下为独立测试构建，未发布。

### 安装包和设置迁移

- 本地项目签名的 NSIS 安装包为 28,249,064 字节，SHA-256 为 `9c91efb25fa5dc0ce433bd311df31b4e60544f6a369c19e95950e33a0ebbe829`。签名前后验证宿主、便携程序和安装包，核对 63 个桥接文件及 Node.js 签名，Defender 安全情报 1.469.20.0 未检出威胁。
- 在临时目录单独执行签名构建的 NSIS 资源复制和删除指令。新装、覆盖旧版本宿主、修复缺失及损坏文件后，64 个文件逐一匹配。卸载后目录清空。未在日常系统运行完整安装向导。
- 在私有 Windows 桌面运行安装包中提取的签名程序和桥接目录，分别使用新的临时资料和旧格式 SQLite 资料。新用户默认 900 秒，授权前没有 QuietShift 后台检查。已有 24 小时及缺少设置记录的旧资料都保留 24 小时。原来关闭的仍关闭，自定义 37 小时仍可选。5 分钟保存后重新打开仍为 5 分钟。
- 从 24 小时改为 1 分钟时距上次成功已超过 66 秒，原窗口约 2.4 秒后完成公开源补查。随后两次成功记录间隔 66 秒，SDK 检查时间未变，清单核对为 `matched`。独立便携程序从 3 小时改为 1 分钟，成功记录间隔 62 秒。
- 应用检测关闭、总开关开启的旧资料在启动后只进行了 SDK 检查。关掉总开关后，授权记录为暂停。另在测试副本中改动桥接策略文件一个字节，启动器拒绝加载，界面提示计划不可用，没有应用检查记录。

### 隔离更新和回退

使用下文的[复测入口](#复测入口)。应用计时器运行实际时长，仅将测试用 SDK 周期缩至 5 秒。离线事件、304 和未发布的版本使用本地测试源，密钥与正式通道隔离。

| 场景 | 实测结果 |
| --- | --- |
| 即时修改 | 在同一 WebView2 进程中依次验证关闭、1、5、15、30 分钟、6 小时。1 分钟档的两次请求间隔为 63,008 毫秒。失败后按规则退避，304 清零。离线时不发请求，恢复联网后只补查一次，关闭时恢复联网没有补查。 |
| SDK 独立升级 | 应用检查关闭期间，SDK 依次升至测试版 1.0.0、1.2.0。健康检查失败的 1.3.0 被隔离。SDK 源断开后应用仍通过本地 1.2.0 核对清单。 |
| 应用切换 | 0.2.11 等待组字、连续输入及磁盘扫描结束后切换到 0.2.12。搜索词、反向选区、焦点、滚动位置、窗口位置和 5 分钟设置保持。观察通过，当前数据库和交接前备份的 `quick_check` 均为 `ok`。 |
| 故障回退 | 在离线冷启动后，核对进程和路径，仅结束测试目录中的 0.2.12 宿主。自动恢复 0.2.11，原有设置保留。总开关暂停后跨过 SDK 测试周期不再检查。 |

本次 WinDeck 的 Node 测试 84 项通过，Rust 测试 324 项通过、19 项默认忽略。Svelte 检查零错误、零警告。旧备份恢复、Windows 发布检查和本地 Git 签发、重放、冲突与文件重组通过。QuietShift 上游 42 项测试及 Rust、Go 原生示例通过。

## QuietShift Auto 1.0.0-rc.4 独立更新验收

2026-12-30 在 Windows 11 x64 上验证本地开发构建。WinDeck 版本号保持 0.2.11，以下安装包未对外发布。公开的 v0.2.11 安装包尚未包含本次改动。采用 [QuietShift 官方标签](https://github.com/Hukerr/QuietShift/tree/ed13bfadcdec7fcb11a9d7fbdefe801c5a004359)，应用通道配置仅增加 `sdk: compatible`，原有项目证书、应用验签公钥、地址与应用文件列表保持不变。

### 签名安装包和真实更新源

- Tauri 构建 Windows x64 NSIS 和单文件便携版，再用原有项目证书在本机签名。签名安装包为 28,225,176 字节，SHA-256 为 `20d95c9bb6353ab5504337072f7603112bb0a4ecff90e960f25f982c0fd1bbe2`。安装包包含签名宿主和 60 个桥接文件，含 OpenJS 签名的 Node.js 24.24.0 和许可证。签名前后均核对摘要及 Defender 扫描，安全情报 1.469.20.0 未检出威胁。项目证书未加入 Windows 信任库。
- 在隔离 Windows 桌面，以临时用户数据运行安装包中解出的原始签名程序和完整桥接目录。开启自动更新后，官方源返回 312,797 字节的 rc.4 基线，SHA-256 为 `8735effb2499c9a70ba2f6eda8767bc7795e3834ef3a43fd776261e8073ba1e1`。SDK 缓存的签名包与独立下载的官方文件完全相同，`high` 为 rc.4，`current` 为空。应用清单核对结果为 `matched`。输入法组字期间窗口、搜索框焦点和选区保留。
- 同一配置按原 24 小时间隔重启到托盘。SDK 独立检查时间更新，应用 `last-check` 和 `sdk-inspect.json` 均未变化。无主窗口弹出，第二次启动仍能唤醒原实例到 DNS 页面。
- 另一份签名构建副本仅给桥接信任文件末尾加一个空格，原生校验就拒绝加载，记录 `unavailable`，没有建立 SDK 缓存。应用原有检查仍然成功。独立便携程序也能沿用完整原生检查。
- 从签名构建的 NSIS 脚本提取全部桥接资源复制和删除指令，在带中文和空格的临时路径重新编译并执行。验证新装、覆盖已发布的旧宿主、重装修复、文件及目录清理。安装后 61 个文件逐字节匹配。未运行日常电脑上的完整安装向导、写入系统注册信息或覆盖个人安装。

### 独立签名源和真实 WinDeck 窗口

官方源尚无更高的兼容正式版。以下版本均为隔离测试数据，使用独立的应用和 SDK 临时密钥。测试使用两个实际编译的 WinDeck 和 WebView2 窗口，应用间隔缩至 2 秒，SDK 间隔缩至 5 秒。正式程序的独立 SDK 周期由单测核对为 21,600 秒。

| 场景 | 实测结果 |
| --- | --- |
| 未启用、启用后应用源一直缺失 | 启用前无请求。启用后应用仍是 0.2.11，进程 64584，SDK 自动从内置 rc.4 升至 1.0.0，再升至 1.2.0。页面、输入内容、焦点、反向选区和窗口位置不变。 |
| SDK 健康探测失败 | 1.3.0 被隔离，当前 SDK 保持 1.2.0。移除 SDK 源后，1.2.0 仍可成功核对新应用清单。 |
| 应用升级 | 0.2.11 等待组字和连续输入结束。旧窗口返回真实磁盘扫描结果，再切至 0.2.12，进程 50516。搜索词 `QuietShift`、选区 `[1,4,backward]`、焦点、滚动、窗口及托盘恢复，10 秒观察通过。SQLite 当前库和切换前备份的 `quick_check` 均为 `ok`。 |
| 两个源均离线 | 0.2.12 离线冷启动成功。仅在确认临时目录、程序内容、进程 ID 和路径后结束测试宿主，入口恢复到 0.2.11。关闭自动更新后，跨过一个 SDK 测试周期未产生新检查。 |
| 其他拒绝路径 | 拒绝错误签名、错误应用 ID、跨主版本、不兼容 API、过高 Node 版本、预发布和降级。错误清单结论触发 SDK 隔离。原生层对摘要、版本、大小等字段不一致的结果拒绝本轮安装。 |

### 复测入口

1. 普通权限使用 Node 24.5+、Rust MSVC 和 Windows x64。执行 `pnpm build`、`node scripts/quietshift-bridge.cjs` 和 `node --test tests/quietshift-sdk.test.mjs`。执行 `node tests/quietshift-acceptance.cjs init` 得到全新临时目录 `$root`。
2. 将 `WINDECK_LOCAL_CONFIG` 设为 `$root/lab/quietshift.auto.json` 的绝对路径。用本次开发源码和独立副本分别构建 0.2.11、0.2.12。只在副本更改 Cargo.toml、Cargo.lock 和 tauri.conf.json 中的应用版本，保留相同前端资源。执行 `cargo build --locked --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol,quietshift-local --bin windeck`。将各自可执行文件分别复制到 `$root/lab/windeck.exe` 和 `$root/next/windeck.exe`。恢复环境变量。
3. 把 `src-tauri/target/qs-bridge` 完整复制到 `$root/lab/qs-bridge`。执行 `node tests/quietshift-acceptance.cjs sdk $root`。该命令在专用目录内改用一次性信任配置，操作测试窗口，并主动终止一次已核对路径的测试子进程。不要将临时文件用于正式构建。运行 `node tests/quietshift-git.cjs v0.2.11 "$root/lab/windeck.exe" v0.2.12 "$root/next/windeck.exe"` 可复核本地签发、重放、冲突和分块重组。

本次项目 Node 测试 83 项通过，Rust 320 项通过、19 项默认忽略。Svelte 检查零错误、零警告。Windows 发布检查测试通过。上游 Auto 测试 31 项通过，官方原生 Rust 和 Go 示例都能核对 WinDeck 公开清单并独立加载测试 SDK。

## 正式版验收 · v0.2.8 → v0.2.9

2026-12-28，在 Windows x64 上用公开发行的 WinDeck 装载了 [v0.2.9](https://github.com/Hukerr/windeck/releases/tag/v0.2.9)。安装包内的程序和单文件便携版都从 v0.2.8 自动切换成功。测试使用独立 Windows 桌面、临时用户数据和真实 WebView2 窗口，保留原机安装和资料。详见[启用、发布与回退](quietshift.md)。

### 发布与分发

| 版本 | GitHub 构建与源码 | 正式发布（UTC） | QuietShift 分发提交 | 分块数 |
| --- | --- | --- | --- | ---: |
| [v0.2.8](https://github.com/Hukerr/windeck/releases/tag/v0.2.8) | [52264774352](https://github.com/Hukerr/windeck/actions/runs/52264774352) · [25b5b7f](https://github.com/Hukerr/windeck/commit/25b5b7f90ff71ecf5b59f592954c5e3efda817da) | 09:37:50 | [5427032](https://github.com/Hukerr/windeck/commit/54270325da3596d47ee0f2330b5871a4411ab823) | 24 |
| [v0.2.9](https://github.com/Hukerr/windeck/releases/tag/v0.2.9) | [52268480106](https://github.com/Hukerr/windeck/actions/runs/52268480106) · [68f3bfe](https://github.com/Hukerr/windeck/commit/68f3bfe36b0e6ba6a94e9156ba871879c232afd0) | 09:58:10 | [6206eb6](https://github.com/Hukerr/windeck/commit/6206eb6a7429931ea480a8bbc834516c3df4ce6f) | 27 |

两版均由 GitHub Actions 构建。维护者电脑核对原始制品 ID 和 ZIP 摘要，签名并复扫。每版执行一次 `node scripts/project-release.cjs $run $stage --publish $notes` 就完成了创建草稿、上传附件、公开发布、核对和 QuietShift 签发。客户端从 `raw.githubusercontent.com` 获取签名清单及分块。通过 GitHub Release 下载的三个附件与发布前文件逐字节一致。v0.2.7 的原更新器也分别选对安装包和便携版，下载验证均通过，未执行安装。

| 文件 | SHA-256 |
| --- | --- |
| v0.2.8 签名清单 | `74132fef2e6ac1cf4547a59dca8ba44ba1ee9f5caf040887f7fa6736f57aca45` |
| v0.2.8 安装包内程序及重组宿主 | `db1684fc44fbce4107976852a53fa563862fb0cbe89b0c3913f37e5625420664` |
| v0.2.9 签名清单 | `cdff467c15473fc875fd3498d7b2ec8c59577d5f8549cca921004c79c731d662` |
| v0.2.9 安装包内程序及重组宿主 | `e4d63ab901ac9d962f8cef639ff1c691252841993f08b29f371798bb674f1311` |
| v0.2.9 安装包 | `afb8f0bab921cc7c4aeae49c6c32398d7311797ca0a94ff0ceb8260479cf1dc6` |
| v0.2.9 便携版 | `7785ec8a61966bef319c768f4becbed7e66550a14bd3e3705c4bd78a7f8945eb` |

两版安装包、内置程序和便携版均通过 WinDeck 项目证书校验及当次 [Defender 检查](../SECURITY.md#release-checks-for-v029)。Windows 没有为项目证书提供公共信任，未修改系统证书信任设置。QuietShift 清单另有独立签名。

### 真实进程与窗口

先在隔离配置中启用自动更新。为在同一天复测 24 小时周期，只提前临时目录里的 `last-check` 到期时间。没有缩短正式版定时器、预置更新块或调用强制切换命令。通过 WebView2 在实际命令面板派发组字、输入和选区事件，约每 40 毫秒采样 Win32 窗口和版本记录。

| 场景 | 观察结果 |
| --- | --- |
| 安装包解出的程序 | 监督进程 `55884`，窗口进程 `29020 → 54264`。网络异常后保留已验证分块，自动续传至 27 块。连续输入期间维持旧版。切换后仍在软件设置，滚动位置约 165.33 像素，窗口不可见约 562 毫秒。 |
| 便携版 | 监督进程 `59496`，窗口进程 `40736 → 60348`。在 DNS 页等待组字时完成一次真实的只读磁盘分析，返回 33,462 个文件，未取消或截断。切换期间窗口不可见约 284 毫秒。 |
| 两次前台交接 | 窗口矩形 `[650,291,1925,1110]`、页面、`QuietShift`、反向选区 `[1,4]`、焦点和选中结果均保持。按回车进入更新设置，显示 v0.2.9 新增的上次成功检查时间。旧安装卡未出现。显示约 10.4 秒后写入 `current.qsu`。 |
| 纯托盘 | `--minimized` 启动，监督进程 `55124`，宿主 `34184 → 50564`，期间无主窗口弹出。第二次运行稳定入口并传入 `--open=network:diag-dns`，原宿主 `50564` 打开 DNS 页。 |
| 再次启动 | 正常退出后从同一个 v0.2.8 便携入口打开，监督进程 `19512` 直接启动已确认的 v0.2.9 `60856`，上次检查时间保持不变。 |
| 试运行异常 | 只结束测试目录下路径和摘要匹配的 v0.2.9 进程 `48356`。约 5.32 秒后 v0.2.8 `38424` 恢复 DNS 页、搜索词、选区和焦点。再开仍由 v0.2.8 `56456` 接手，检查后跳过失败版本。 |
| 已确认版本启动早期异常 | 启动 v0.2.9 `61016`，输入「磁盘空间分析」后模拟该测试进程异常退出。约 663 毫秒后 v0.2.8 `58664` 显示原 DNS 页、中文查询、反向选区和输入焦点。 |

窗口间隔只计算旧窗不可见至新窗可见，故障恢复从终止测试进程起算。网络下载、用户继续操作和健康观察另计。核对客户端的 `current.qsu` 或失败时的 `trial.qsu`、全部 27 个分块、重组的 11,620,760 字节程序和项目签名。当前数据库及 `before-switch.sqlite` 的 `PRAGMA quick_check` 均返回 `ok`。

### 验证边界

- 本次验证覆盖单机普通权限和项目签名通道。没有对日常使用的程序执行覆盖安装、卸载或提权，没有操作系统网络开关。撤下更新源后的离线重启、天气窗与悬浮球交接见下方本地验收。
- GitHub Raw 在发布初期短暂返回过上一版的有效清单。成功读到旧清单后可能等到下一轮检查。下载中断会自动重试。v0.2.8 打开设置页时每 15 秒轮询一次，回退提示可能稍晚出现。v0.2.9 使用状态事件刷新。
- 其他电脑、不同显示环境、SignPath 托管签名与受保护扫描机路径仍需独立验证。本次只验证了签名工作站流程。仅在 GitHub 网页手动发布不会触发这台工作站签名。

## 本地隔离验收 · v0.2.6 → v0.2.7

以下记录针对早期的两次本地构建，使用一次性密钥和隔离测试源。

| 项目 | 实际结果 |
| --- | --- |
| 输入期间等待 | 0.2.6 保持运行，未保存的电源预设、输入法组合事件和连续输入均推迟交接。电源预设仅撤销，未修改系统设置。 |
| 实际功能变化 | 输入 `QuietShift` 后，0.2.6 未提供专用搜索结果，0.2.7 新增「WinDeck 自动更新」。按回车后进入简化的更新设置，没有旧安装卡。 |
| 前台交接 | PID 40176 → 50508，切换至首次健康检查通过用时 856 ms。主窗外部位置和内部尺寸 `[105,79,1590,994]` 保持一致。搜索词、反向选区 `[1,4]`、焦点、约 165.33 像素主区滚动位置、托盘、天气窗与悬浮球均保留。 |
| 自动化复测 | 从新配置点击一次启用。PID 48884 → 54732，首次健康检查通过用时 548 ms。确认后撤下更新源，离线启动 PID 51504，仍为 0.2.7。本地清单与分发清单一致，重组的新版宿主与原程序逐字节一致。 |
| 真实扫描 | 使用真实 `analyze_disk_space` 扫描工程的构建目录。此前一轮 0.2.6 PID 54916 在扫描忙碌期间一直运行，完成后才交给 0.2.7 PID 51120，用时 461 ms。正在查看的报告也会阻止切换。 |
| 托盘及唤醒 | 从 `--minimized` 启动，主窗未打开时 PID 48168 → 41164，用时 477 ms。主窗口没有弹出。二次启动稳定入口并传 `--open=network:diag-dns`，PID 41164 直接打开 DNS 页面。另测关闭主窗后重建、完整退出和监督进程退出后的宿主清理。 |
| 观察期异常 | 在验证的早期轮次中，结束隔离的 0.2.7 试运行进程 53748 后，约 820 ms 恢复到旧版 PID 56020，保留最近上报的页面和选区。 |
| 冷启动异常 | 移开测试源后成功离线进入已确认的 0.2.7。只结束此隔离宿主 PID 39088，回到 0.2.6 PID 37616。从旧宿主启动到健康检查通过为 827 ms。保留 DNS 页面、「磁盘空间分析」、反向选区及焦点。恢复源后该序号仍被跳过。应用数据库和一致性备份的 `PRAGMA quick_check` 均返回 `ok`。 |
| 策略与拒绝路径 | 验证启用后暂停、重开仍保持暂停、旧版预下载不复活。损坏签名和首块均未导致执行，恢复有效来源后自动重试。单测覆盖通道、架构、路径、尺寸、帧边界、序号、封禁项、撤销和缓存回收。 |
| 本地 Git 分发 | 使用官方 Auto 和临时文件传输 Git 仓库，两个版本只产生两次分发提交。重放不新增提交，旧版迟到不能覆盖新版，同序号换内容会失败。分别以验收宿主和最终安装包解出的宿主复测，分块重组字节一致。临时密钥只用于隔离测试。 |

耗时取该轮进程日志的时间差，不含下载、用户继续输入的等待时间或后续 10 秒观察期。瞬时焦点、显卡和多屏行为仍可能随环境变化。本地验收没有执行提权、清理、卸载或远程发布。单机结果不代表所有 Windows 环境或未来版本。

## 构建和常规测试

使用 Node 24.22.3、pnpm 10、Rust MSVC 1.93.1。在项目根目录执行以下命令。桌面打包也可直接用 `node node_modules/@tauri-apps/cli/tauri.js build` 加相同参数。

```powershell
pnpm install --frozen-lockfile
pnpm check
pnpm build
node --experimental-strip-types --test tests/*.test.mjs
pwsh -NoProfile -File ./tests/windows-release.test.ps1
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib
go run github.com/rhysd/actionlint/cmd/actionlint@v1.7.12 -color=false .github/workflows/ci.yml .github/workflows/release.yml
pnpm tauri build --bundles nsis
pnpm tauri build --no-bundle
```

早期本地构建的 Svelte 诊断零错误、零警告，Node 54 项通过，Rust 277 项通过、13 项默认忽略。PowerShell 检查脚本、工作流静态检查、Vite 和两个桌面构建均通过。

v0.2.9 的 Svelte 诊断零错误、零警告，Node 57 项通过，Rust 278 项通过、13 项默认忽略，零失败。PowerShell 检查和两种 Windows 打包均通过。发布包的 61 份嵌入资源、7 种图标和中文安装界面均已核对。

### 本地未签名的 0.2.7 构建

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| `WinDeck-0.2.7-x64-setup.exe` | 4131381 | `a3587daafffe5fe0a67fafd7dd4c068edbd10496c6cebefb2ca6ebc27f551ff9` |
| 安装包内 `windeck.exe` | 11854336 | `1379dca1f9201db94a425122f7de91f22677639dfdf6b461ee8dc10a3546e973` |
| `WinDeck-0.2.7-x64-portable.exe` | 11854336 | `73323dbe281cae0964c054821750f58276038eb7c4f76fde4491cd9bed02a732` |

将两份文件的副本放入空目录并按表中名称命名，执行 `pwsh -NoProfile -File ./scripts/Test-WindowsRelease.ps1 -Directory <目录> -WriteManifest`。本次 Defender 引擎 1.1.26110.10、情报 1.467.208.0 对三个文件均未检出威胁，日志和哈希复核通过。两个程序均为 x64，内嵌 61 份 JS、CSS 和 WebP 与 `dist/assets` 一致，未发现本地验收驱动标识或密钥。结果只覆盖该次扫描。项目签名会改变文件摘要。v0.2.8 和 v0.2.9 签名后另行扫描和校验，结果见本文开头。

### 复测两个实际 WinDeck 版本

使用普通权限、可见且未锁定的 Windows 桌面。下面的检查会打开测试窗口、操作真实搜索框、产生测试数据和启动后台进程。应用目录、WebView2 数据、私钥和测试源均在独立临时目录。测试功能只在 `quietshift-local` 构建时编入，测试中缩短到两秒轮询。正式构建不读取该目录或环境变量。

`exercise` 固定检查 0.2.6 和 0.2.7。请在包含历史提交的开发仓库中运行。下面从 `f0f3abc` 的独立导出目录反向应用 `1c4d176` 的版本与搜索入口改动，可复现本机保留的 `quietshift/acceptance-026` 基线。第二份使用 `39c969d`。两个目录分别与原始修订的 287 和 288 份文件逐一核对过。命令不会切换开发工作树。

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = node tests/quietshift-acceptance.cjs init
$old = Join-Path $root 'source-026'
$new = Join-Path $root 'source-027'
git -c core.autocrlf=false archive -o "$root/base.zip" f0f3abc
git diff --output="$root/entry.patch" '1c4d176^' 1c4d176
git -c core.autocrlf=false archive -o "$root/next.zip" 39c969d
Expand-Archive -LiteralPath "$root/base.zip" -DestinationPath $old
Expand-Archive -LiteralPath "$root/next.zip" -DestinationPath $new
git -C $old -c core.autocrlf=false apply --reverse "$root/entry.patch"
$env:WINDECK_LOCAL_CONFIG = Join-Path $root 'lab/quietshift.auto.json'
try {
  foreach ($pair in @(@($old, 'lab'), @($new, 'next'))) {
    Push-Location $pair[0]
    try {
      pnpm install --frozen-lockfile
      pnpm build
      cargo build --manifest-path src-tauri/Cargo.toml --locked --features tauri/custom-protocol,quietshift-local --bin windeck
      Copy-Item src-tauri/target/debug/windeck.exe "$root/$($pair[1])/windeck.exe"
    } finally {
      Pop-Location
    }
  }
} finally {
  Remove-Item Env:WINDECK_LOCAL_CONFIG
}
node tests/quietshift-acceptance.cjs exercise $root
node tests/quietshift-git.cjs v0.2.6 "$root/lab/windeck.exe" v0.2.7 "$root/next/windeck.exe"
```

`init` 生成一次性验收密钥，和正式公钥不同。`exercise` 调用 `release()` 构造本地签名源，让 WinDeck 自行发现，不直接调用切换命令。它断言 PID、搜索结果、选区、滚动、窗口、托盘、确认记录、程序字节和离线冷启动。`quietshift-git.cjs` 使用另一个内存密钥，只允许本机文件传输。脚本不会签发到正式仓库。确认隔离进程已退出后可清理该轮临时目录。

本次验收 A 的 SHA-256 为 `91c04287bba8b091598f7726af1db172c49d6d2751122bd231716f922aa9be1a`，B 为 `a7ae28e6f6902954424de9c7ae00167ee70a44953e90a03591d3a342e99fd487`，B 的本地签名清单为 `df779dd380e4293c05b260d75b159cd8bbab2f266ae47885835dad53aa8d2d50`。每次新密钥和编译路径都会影响验收产物摘要。
