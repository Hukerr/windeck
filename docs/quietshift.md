# WinDeck 的 QuietShift 自动更新

**从 [WinDeck v0.2.8](https://github.com/Hukerr/windeck/releases/tag/v0.2.8) 起，安装版和便携版均支持 QuietShift。** v0.2.7 和更早版本先通过原有更新器升级一次，或从[发行页](https://github.com/Hukerr/windeck/releases/latest)下载新版。每个用户只需在普通权限下选择一次「启用自动更新」。Windows 仍可能提示未知发布者，无需安装额外证书。

## 用户如何使用

首次通过可信发布渠道安装或替换为带接入能力的签名版。更新后仍用原快捷方式或原 EXE 启动。入口文件的属性可能继续显示旧版本，请在 WinDeck 界面查看实际运行版本。普通用户权限下，如果原来允许检查更新，首次会提供「启用自动更新」和「沿用原设置」。旧版预下载偏好不会代替这次选择。原来关闭检查的用户需自行在软件设置打开检查，才能选择自动更新。

- 在「软件设置 → 正式版检查间隔」选择 1、5、15、30 分钟，1、3、4、5、6、8、12、24 小时，3 天、7 天或关闭。新用户默认 15 分钟。升级会保留已有间隔和开关，包括不在预设列表中的时长。选择「关闭」后不再发起新的应用自动检查。已在进行的下载、校验、交接等继续完成，安装版的 SDK 仍可独立检查。
- 启动、恢复联网或重新开启检查时会尽快检查一次，计划随机延后至多 2 秒。托盘也按同一计划检查。正常间隔从上次完成算起，另加 0 至 10% 的随机延迟，最多 60 秒。选择 1 分钟时通常为 60 至 66 秒。修改间隔立即重新计算，到期即查，无需重启。正在检查时等本轮完成再排下一次。离线暂停，失败后按 2、4、8 倍退避，基础等待上限取 24 小时和原间隔中较长的一个，成功或 HTTP 304 清零。
- 更新经过验证后，在输入结束、窗口可交接、重要任务结束时切换。按 `Ctrl+K` 搜索 `QuietShift` 可直达软件设置，查看版本、更新状态、间隔和发布说明。v0.2.9 起设置页还显示上次成功检查的时间。托管模式隐藏旧版安装横幅、倒计时和托盘安装按钮。
- 关闭「自动更新」总开关会暂停应用和 SDK 的新请求以及应用切换。正在读取的请求可以结束，尚未交接的候选会被放弃。关闭检查或重新启动不会重新开启旧版后台预下载。要继续时，在软件设置恢复检查和自动更新。
- 管理员会话、无法确认权限、未签名构建和普通开发构建使用原更新流程。正式自动通道会同时检查 WinDeck 固定的项目签名和独立的 QuietShift 清单签名。安装基础入口、任务计划和提权助手的维护仍走受信安装渠道。必要时从软件设置打开发布页手动修复。

## 安装版的 SDK 独立更新

本分支使用 [QuietShift Auto v1.0.0-rc.6](https://github.com/Hukerr/QuietShift/tree/v1.0.0-rc.6)，由安装时固定的 Rust 启动器调度应用和 SDK 两条通道。具体来源见[验证记录](quietshift-validation.md)。已有用户需要**一次覆盖安装包含新版启动器和 `qs-bridge` 的签名安装包**，从托盘完全退出后按原路径安装即可。便携版使用新版签名入口文件。仅收到应用或 SDK 更新时，启动器仍沿用安装时的调度。若入口只支持整小时，分钟选项会禁用并提示升级。此次切换保留原更新授权和间隔。

WinDeck 以 SQLite 为准，`updateCheckIntervalSeconds` 优先，旧小时值换算成秒，旧版本未写间隔的配置保留 24 小时。保存时还写入向上取整的小时数供回退。安装版在首次发现差异或用户修改时，将秒数或 `off` 同步给 `start.cjs checks`。只有 `checks plan` 返回的延迟用于调度，读取或校验失败则暂停应用检查并提示修复。Rust 监督进程维护唯一的应用计时器，单文件便携版使用相同的本地计算规则。普通更新器仅在打开窗口或调整间隔时按同一时长检查是否到期。

普通权限下开启自动更新，意味着允许 QuietShift 维护者签发的兼容 SDK 在当前用户权限下执行。暂停自动更新会同时停止两路新检查。两路在后台串行工作，交接、排队及观察期间推迟下一轮调度。

| 通道 | 触发时机 | 保留的校验与恢复 |
| --- | --- | --- |
| WinDeck | 按用户间隔检查，离线暂停，联网补查 | Rust 先验应用签名、格式和目标平台，收到有效清单后将相同的原始字节送入 `native <当前版本标签> --stdin --cached-sdk`，复用已验签的本机 SDK。比对应用 ID、状态、版本、标签、清单摘要、入口、资源数、大小和程序摘要。有分歧就取消本轮。仍由 Rust 控制序号、封禁列表、分块、PE、项目证书、交接与回退。 |
| QuietShift SDK | 授权后启动时查一次，下一次从检查结束起按安装计划等待，默认一小时。恢复联网补查一次。应用检查间隔和关闭选项不改变该计划。 | `sdk check` 独立请求[官方签名源](https://raw.githubusercontent.com/Hukerr/QuietShift/quietshift-sdk/auto-v1.qsu)，即使应用未到检查时间、没有新版或应用源不可用也能执行。使用[独立公钥](../vendor/quietshift-auto/bootstrap/trust.json)验证签名、名称、版本、接口、文件和 Node 兼容性。 |

`compatible` 只接收比内置版本更新、同主版本、接口及运行时兼容的正式版。候选先写试运行标记，再在独立进程探测。启动失败、试运行中断或结果异常时，SDK 会隔离问题版本并尝试上一份可用版本或内置版本。检查只切换 SDK，保留当前 WinDeck 进程、页面和任务。SDK 不能通过这条渠道更新 Rust 入口、引导器、Node、安装依赖或仓库内的构建工具。

[原生调用](../src-tauri/src/quietshift/qs_bridge.rs)从安装入口定位 `qs-bridge`，在每次运行前核对内嵌摘要清单。只调用随包的 `runtime/node.exe`，限制环境、输出及进程树运行时间，单次超时 30 秒。安装版无法取得有效计划时暂停新的应用检查。已经开始的检查若在核对清单时无法启动桥接程序，仍需通过完整的原生验签。来自核对程序的明确拒绝和无效结果会阻止本轮应用更新。管理员、服务、未签名和关闭自动更新的会话不会运行可更新的 SDK。

### 维护者和 AI 助手如何调整配置

先读仓库中的 [RC6 维护手册](../vendor/quietshift-auto/AGENTS.md) 和 [原生接入指南](https://github.com/Hukerr/QuietShift/blob/v1.0.0-rc.6/auto/native/README.md)。在包含 `quietshift.auto.json` 和 `quietshift.project.json` 的 WinDeck 根目录执行以下 PowerShell 命令。已有项目不要重新执行 `init`。保留 `local.windeck.desktop`、更新地址、`bootstrap/trust.json`、应用公钥、项目证书、独立签发补丁和用户授权。无需读取任何私钥。

```powershell
node vendor/quietshift-auto doctor --host src-tauri/src/quietshift/qs_bridge.rs --host src-tauri/src/quietshift/supervisor.rs --host src-tauri/src/quietshift/schedule.rs --host src/components/QuietUpdates.svelte
node vendor/quietshift-auto sdk interval
node vendor/quietshift-auto checks status
```

- 开发者配置在 [quietshift.auto.json](../quietshift.auto.json)。此项目选择 `sdk: "compatible"`，省略 `sdkInterval` 即使用 RC6 默认一小时。需要调整时用 `node vendor/quietshift-auto sdk interval 30m`，恢复默认用 `node vendor/quietshift-auto sdk interval default`。支持正整数加小写 `s`、`m`、`h`，范围 1 秒至 168 小时。若要关闭 SDK 自更新，需将策略设为 `off`，时长参数只接受有效间隔。变更 SDK 信任策略须另外核对授权、打包断言和启动器的返回值校验。
- `checkInterval` 是 WinDeck 应用的新用户默认值。调整应用默认值时同步检查 `src-tauri/src/core/types.rs`、`src/lib/update-interval.ts`、桥接校验及迁移测试。保持现有 SQLite 选择、`checks.json`、授权和检查时间。不要向设置页、前端 IPC 或普通用户偏好添加 SDK 周期、状态或日志。
- [supervisor.rs](../src-tauri/src/quietshift/supervisor.rs) 复用同一后台任务槽。[qs_bridge.rs](../src-tauri/src/quietshift/qs_bridge.rs) 从已校验的安装文件读取 `native --sdk-plan`。[schedule.rs](../src-tauri/src/quietshift/schedule.rs) 的 `SdkClock` 只接受 `quietshift/sdk-plan/1`，启用时为 1,000 至 604,800,000 的整数毫秒，关闭时为 0。无效计划停止 SDK 调度。不要再加第二个计时器。系统联网状态由 Windows 本地连接提示提供，离线时不发起新请求。重连合并为一次，在途检查成功后不重复，失败则尽快补查。失败只记本机诊断。
- 改配置或工具后，先在空的临时目录生成桥接文件。核对工具标签、官方摘要清单、差异和身份。仅调整周期时，安装目录中应只有 `quietshift.auto.json` 的摘要变化。用下列命令得到其实际摘要，同步 [哈希锁](../scripts/quietshift-bridge.lock.json) 对应条目。调整周期后同步 [项目测试](../tests/quietshift-sdk.test.mjs) 的默认计划断言。升级 SDK 版本时还要审查新增和修改的文件、`BUNDLED` 和测试中的版本断言。保留 Node 和许可证的校验。

```powershell
$review = Join-Path ([IO.Directory]::CreateTempSubdirectory('qs-review-').FullName) 'qs-bridge'
node vendor/quietshift-auto bridge $review
node vendor/quietshift-auto doctor --installed $review --expect bridge
(Get-FileHash (Join-Path $review 'quietshift.auto.json') -Algorithm SHA256).Hash.ToLowerInvariant()

# 审核并同步哈希锁后，执行完整校验
node scripts/quietshift-bridge.cjs
node vendor/quietshift-auto doctor --installed src-tauri/target/qs-bridge --expect bridge
$bridge = Resolve-Path src-tauri/target/qs-bridge
& (Join-Path $bridge 'runtime/node.exe') --no-global-search-paths (Join-Path $bridge 'start.cjs') native --sdk-plan
node --test tests/quietshift-sdk.test.mjs
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib quietshift::
pnpm tauri build --bundles nsis --ci
```

`doctor` 应无错误，项目和安装目录的 SDK 及应用计划分别一致。核对 `NATIVE_PLAN`、`CACHE_ONLY`、`SDK_REFRESH` 与版本声明，排查 `SIX_HOUR_LITERAL`、`INTERVAL_TEXT`、`INTERVAL_OVERRIDE`。当前计划应为 `enabled=true`、`intervalMs=3600000`。从实际安装包提取 `qs-bridge` 再验一次，按[隔离客户端复测步骤](quietshift-validation.md#复测入口)测试应用检测关闭、重连、签名失败和回退。发布页的 SDK 附件和 `quietshift-sdk` 分支可能处于不同版本。应分别核对签名和版本，保留原分发地址以及禁止降级的规则。临时加速周期仅写入验收配置。固定启动器和桥接文件需要重新编译并随可信安装包交付，单独发布应用清单无法替换它们。

### 查看 SDK 状态

在已安装的 `qs-bridge` 目录用普通用户 PowerShell 运行只读命令。无需在系统安装 Node。正式客户机的常规检查由 WinDeck 自动执行。

```powershell
.\runtime\node.exe --no-global-search-paths .\start.cjs sdk
```

核对 `policy` 为 `compatible`。`high` 记录 SDK 通道已接受的最高版本，`current` 为空代表仍使用内置版。升级后查看 `current`、`previous` 和 `blocked`。SDK 缓存位于 `%LOCALAPPDATA%\QuietShift\Auto` 的应用专属子目录。WinDeck 在 `%LOCALAPPDATA%\WinDeck\quietshift` 分别记录 `sdk-check.json` 和 `sdk-inspect.json`，只含时间、结果和可确认的活动版本。设置中的上次检查时间仍指应用通道。更多信息见[官方说明](https://github.com/Hukerr/QuietShift/blob/v1.0.0-rc.6/docs/sdk-updates.md)。

## 接入位置

| 位置 | 责任 |
| --- | --- |
| [Auto 来源与许可](../vendor/quietshift-auto/WINDECK.md)、[项目描述](../quietshift.project.json)、[公钥与源](../quietshift.auto.json) | 内置 Auto 1.0.0-rc.6，保留原 MIT 许可。使用官方分块、打包、签发和 Git 分发实现。正式项目只声明 `windeck.exe`。 |
| [Windows 工作流](../.github/workflows/release.yml)、[工作站发布](../scripts/project-release.cjs)、[签名校验](../src-tauri/src/quietshift/publisher.rs)、[安装包与运行时检查](../scripts/Test-WindowsRelease.ps1) | 将安装包、便携版、内置宿主、发布提交和 Defender 结果绑定到同一次构建。[受保护环境脚本](../scripts/quietshift-release.cjs) 供独立的 SignPath 流程使用。 |
| [原生入口](../src-tauri/src/main.rs)、[应用生命周期](../src-tauri/src/lib.rs)、[原生适配](../src-tauri/src/quietshift/mod.rs) | 保留 WinDeck 的命令、窗口权限和 CSP。提权助手、计划任务在启动 Tauri 前分流。稳定入口接收单实例唤醒和 `--open`。 |
| [监督进程](../src-tauri/src/quietshift/supervisor.rs)、[进程通信](../src-tauri/src/quietshift/peer.rs)、[宿主](../src-tauri/src/quietshift/host.rs) | 使用 `quietshift/desktop/1` 的交接顺序和 WinDeck 扩展，协调资源、健康观察、退出、恢复和托盘。 |
| [清单与分块](../src-tauri/src/quietshift/image.rs)、[Windows 校验](../src-tauri/src/quietshift/platform.rs) | 解析官方 `quietshift/1` 签名信封和 `quietshift/native/1` 单宿主镜像，逐级核对版本、架构与来源。 |
| [会话白名单](../src/lib/quietshift-state.ts)、[Svelte 交接](../src/lib/quietshift.ts)、[命令面板](../src/components/CommandPalette.svelte)、[任务状态](../src/lib/stores/tasks.svelte.ts) | 记录实际页面，等待懒加载、布局和焦点恢复。同步业务忙碌状态。 |
| [更新偏好](../src/components/QuietUpdates.svelte)、[设置](../src/views/SettingsView.svelte)、[应用状态](../src/lib/stores/app.svelte.ts)、[托盘](../src-tauri/src/tray.rs)、[旧更新器](../src-tauri/src/core/updater.rs) | 统一更新通道选择，保留传统模式和异常修复入口。 |

官方 Tauri 0.7.1 适配器预设自己的窗口和命令表。WinDeck 复用了它的交接设计，在原有 Builder 上实现 Rust 监督进程和主窗 Channel。安装包内的 Node 只执行原生桥接调用，无需启动第二个 Tauri 宿主。测试驱动和签发私钥留在安装包外。

### 交接、任务和存储

1. 稳定入口验证当前权限与 WinDeck 项目签名，读取上次确认的版本。启动宿主时，父子进程通过双向标准流交换带请求序号的 JSON，单帧上限 1 MiB。宿主核对两个管道的所有者和路径。环境变量本身不能启动托管角色。
2. 签名清单只能指定一个 `win32-x64` 的 `windeck.exe`。验证固定应用 ID、公钥、稳定版序号、封禁版本与摘要、清单结构、分块大小和 SHA-256。检查 PE、程序版本和 Authenticode，在创建进程前锁住已验证文件。每次冷启动也会重新验证本地宿主。
3. 候选进程隐藏预加载代码，执行 `hello → restore`。预热时没有数据库迁移、托盘、常驻监控或业务写权限。只有主 WebView 可连接交接 Channel。天气窗使用原有受限权限。销毁主 WebView 后，Rust 仍持有控制连接。
4. 输入、组字、拖动、确认弹窗、未保存编辑、查看扫描结果、提权会话、显示倒计时和进行中的清理、安装、扫描等会推迟切换。Rust 工作计数与最后一次交接共用原子状态。防休眠、受管理窗口和进程效率策略等长时间操作可能让更新一直等待。请按原有工作节奏结束操作，无需为更新强制关闭任务。
5. 空闲约两秒后，重复核对主窗状态。用 SQLite 在线备份 API 生成一致性备份。再核对输入、焦点、操作和策略，停止接收新业务并释放原宿主。接手经过 `show → engage → health`，`show` 只准备显示，候选取得独占 `session.lock` 后才激活实际业务。旧宿主退出和新窗口显示之间存在短暂间隔。常驻监控随宿主重新建立。
6. 只在进程内传递有版本号的会话，包含路由、分类、实际选项卡、滚动、所选盘、窗口位置、命令面板搜索、选区方向和焦点。排除表单内容、剪贴板、凭据、授权状态和命令参数。疑似敏感查询会阻止交接。恢复不重放历史操作。窗口最小化时等待还原，关闭到托盘后可以无主窗切换。切换时如用户转去其他应用，避免抢回前台。
7. 新宿主观察 10 秒，确认后再提升为当前版本。接手失败、观察期异常及使用缓存版本启动后前 30 秒内的异常退出可退回之前的健康宿主，跳过失败序号。正常退出不触发回退。窗口有变化时更新内存快照，故障恢复使用最近一次已上报的有效状态。超出观察窗口后的任意故障不承诺自动识别。

### 米家登录与安装入口

- 米家临时登录由[原生会话交接](../src-tauri/src/mijia/continuity.rs)处理。只有原生管道传递随机标识 `mijiaLive`，网页状态、启动参数、日志和 SQLite 均不包含登录票据。当前 Windows 用户的 DPAPI 保护绑定入口进程与随机标识的共享内存。候选程序先取得句柄，独占后才恢复，重新分配设备键并只读刷新。不会复用旧设备列表、待确认操作或二维码。
- 勾选记住登录后沿用现有 `mijia-session.dpapi`，如已开启临时提醒，只在内存中交接提醒设置。断开连接会撤销旧句柄中的密文并清除该用户保存的登录。完全退出时临时登录失效。支持此机制的新入口在早期回退期间短暂保留句柄，旧入口无法保证异常回退后的临时登录。旧宿主未提供交接时只能恢复已记住的登录。
- 无感更新会保留已有安装入口。管理员操作仍从该入口执行，不能从缓存宿主启动提权助手。串流维护需要 v0.2.12 或更新的入口。旧入口仍能查看状态，也能使用已有管理授权配对。安装版需覆盖安装，便携版需替换原启动文件。

运行数据仍位于当前用户的 `%LOCALAPPDATA%\WinDeck`。`quietshift` 目录保存 `current.qsu`、`previous.qsu`、`trial.qsu`、`last-check`、校验后的分块和按摘要分开的宿主。确认新版本后回收已淘汰版本的专属文件。当启动入口仍为 v0.2.8 或 v0.2.9 时，宿主会在短周期到期后将 `last-check` 原子移至 `last-check.previous`，保留真实检查时间，通知旧入口重新计时。后续成功检查会写入新的 `last-check`。`before-switch.sqlite` 包含本地应用数据，按原库的敏感级别保管。自动回退会重读现有已提交数据，避免覆盖用户的新修改。模式变更必须向前一宿主兼容。不要自动还原整个数据库或在使用中复制单个 `.db` 文件。

## 维护者如何发布

当前使用项目签名工作站。GitHub Actions 仍负责从开发分支构建 Windows 安装版和便携版，GitHub Release 仍是用户下载入口。项目签名及 QuietShift 签发在有两把私钥的维护者电脑上完成。只有发布附件及清单全部对应同一份构建，客户端才能收到它。仅在网页上创建一个 Release 或上传文件不会签发更新。

### 首次准备

- Windows 11 x64，Node.js 24.5 或更高的 24.x、PowerShell 7.3 或以上、Rust MSVC、pnpm 10、Windows SDK SignTool、7-Zip、Git 和已登录对应仓库的 GitHub CLI。先按[开发指南](guide.md#从源码构建)准备环境，在源码根目录执行 `pnpm install --frozen-lockfile` 和 `pnpm build`。保持 Microsoft Defender 实时防护和事件日志开启，更新安全情报。
- Tauri 的 `beforeBundleCommand` 在构建和重新签名打包时调用 [quietshift-bridge.cjs](../scripts/quietshift-bridge.cjs)。它使用官方 `bridge` 生成 `src-tauri/target/qs-bridge`，附带 Windows x64 Node.js 24.24.0 及许可证。[运行时脚本](../scripts/Get-QuietShiftRuntime.ps1) 从 nodejs.org 下载或读取 `WINDECK_NODE_ZIP` 指定的官方 ZIP，验证固定 SHA-256 和 OpenJS 签名。已核对的本地运行时可离线复用。升级依赖前审查源码与官方校验值，再同步更新[文件清单](../scripts/quietshift-bridge.lock.json)、内置版本和测试。不要重跑 `init`。
- [项目发布证书](../src-tauri/src/quietshift/publisher.b64) 只含公开证书，SHA-256 为 `f529dbb34a19282b6b2404903ae7f476152cc6723edbdc7078a48be75babb516`。签名使用维护者个人证书存储中的不可导出私钥。客户端只在本次验证的内存中使用该证书，不会把它放入系统受信任根。Windows 仍可能提示未知发布者。用户不需要安装证书。
- QuietShift 用另一把 Ed25519 私钥签署版本和宿主内容。公钥 SPKI DER 的 SHA-256 为 `3a0cb8129826f06cf1db47107cde019fe826508e4b794bc85ef99883ee186be7`。私钥保存在维护者用户目录下的 `.quietshift/auto-signing`，不进入源代码、日志、安装包或 CI。单独保护这台工作站，限制仓库和发布分支的写权限，保留可用的恢复方案。
- 自签名项目证书不提供系统级发布者信誉。首次安装需要从[项目正式发行页](https://github.com/Hukerr/windeck/releases/latest)获取并核对来源。更换项目证书、清单公钥或稳定入口需要提前发布兼容的入口。证书到期或私钥丢失时，原入口不能直接接受新证书签发的宿主。
- 仓库中也保留了基于 SignPath 和受保护扫描机凭据的工作流。它没有在本次发布中使用。更换签名方案前要先安排信任迁移，避免向现有客户端分发无法通过项目签名校验的宿主。

### 每次发版

在正式开发分支提交并推送变更。版本号应同步更新 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`、`src-tauri/tauri.conf.json` 及 `Sidebar.svelte`、`SettingsView.svelte` 的版本兜底值。核对本地 HEAD 与远端一致，默认分支可能仍是较早的程序代码。

在仓库根目录运行以下 PowerShell 命令。`$stage` 是仓库以外的空目录。首次执行时先让脚本准备签名和扫描结果。

```powershell
$tag = 'v' + (Get-Content -Raw package.json | ConvertFrom-Json).version
$branch = git branch --show-current
gh workflow run release.yml -R Hukerr/windeck --ref $branch -f tag=$tag -f signing_policy=release-signing -f publish_release=false

# 构建成功后，选择提交与本地 HEAD 一致的运行编号
gh run list -R Hukerr/windeck -w release.yml -b $branch --commit (git rev-parse HEAD) --event workflow_dispatch
$run = Read-Host 'GitHub Actions run ID'
$stage = Join-Path $env:LOCALAPPDATA "WinDeck-Build\$tag-$run"
$notes = Join-Path $env:LOCALAPPDATA "WinDeck-Build\$tag-notes.md"
node scripts/project-release.cjs $run $stage
```

核对扫描结果、`checked.json`、文件版本、界面和签名。把发布说明以 UTF-8 保存到 `$notes` 指向的文件。确认对外发布后，在同一提交、同一 PowerShell 会话使用相同的目录运行下列命令。脚本会创建草稿、上传附件、公开 Release 并签发更新。

```powershell
node scripts/project-release.cjs $run $stage --publish $notes
```

1. [发布脚本](../scripts/project-release.cjs) 按工作流、运行编号、提交和不可变制品 ID 下载原始 ZIP，核对 GitHub SHA-256，再解包并扫描。在独立目录中用 [Sign-WinDeck.ps1](../scripts/Sign-WinDeck.ps1) 签名内置程序和便携版，重新封装并签名安装包。
2. [Windows 检查](../scripts/Test-WindowsRelease.ps1) 验证项目签名、版本、安装包、便携版、内置程序、桥接目录、Node 官方签名、Defender 结果和校验清单。比较签名前后的主程序，除 PE 校验和及证书信息外，程序字节必须一致。任何告警均停止分发。
3. 发布时再次扫描，核对 GitHub 草稿、正式标签、目标提交、公开附件和 Latest 状态。从扫描过的安装包中提取同一份 `windeck.exe`，用 Auto 分块并签发，快进更新独立分支 `quietshift-updates`。分支中只有签名清单和内容分块。禁止强推、覆盖同版本或删除旧块。
4. 以 `Public signed manifest verified` 和客户端实际切换确认生效。清单地址固定为 `https://raw.githubusercontent.com/Hukerr/windeck/quietshift-updates/latest.qsu`。GitHub 的缓存和客户端自己的检查间隔会影响接收时间。网络异常时检查已上传附件和分支，再以完全相同的工作目录和版本重试，切勿重新签署同一版本的不同内容。

## 验收与复测

[验证记录](quietshift-validation.md) 包含 RC6 开发者计划、离线重连、分钟间隔、旧配置迁移、SDK 独立升级、安装与回退、v0.2.8 到 v0.2.9 的公网自动更新和早期本地隔离测试。正式构建运行 `pnpm tauri build --bundles nsis` 和 `pnpm tauri build --no-bundle`。本地未签名程序用于检查打包结果。离线开发测试使用独立密钥及 `quietshift-local`。请勿将本地测试功能加入发布工作流。

## 回退

本次开发从 `dd77656` 开始。用 `git diff --name-status dd77656..68f3bfe` 查看到 v0.2.9 为止的[完整改动清单](https://github.com/Hukerr/windeck/compare/dd7765606647307b850731f06dc74306a4406679...68f3bfe36b0e6ba6a94e9156ba871879c232afd0)。先用 `git status`、`git log --first-parent --oneline dd77656..HEAD` 核实其后的改动。若需回退代码，在干净工作区按下表从下往上对目标提交逐一执行 `git revert <提交>`。跳过无关的文档同步合并，遇到冲突先核实需要保留的改动。

| 开发分支提交 | 内容 |
| --- | --- |
| `911901f` | Auto 发布模块、配置和 GitHub 工作流 |
| `7e57463` | 0.2.6 稳定入口、宿主和原生业务接入 |
| `6770932` | 前端选择、状态恢复和操作保护 |
| `cfd0bbc` | 真实 WebView2 隔离验证驱动 |
| `1c4d176` | 0.2.7 自动更新设置搜索入口 |
| `caeaee2` | 新旧更新互斥、暂停和冷启动恢复 |
| `815f4f2` | 草稿和操作结果保护 |
| `f0f3abc` | 原生窗口及 Git 分发验收 |
| `39c969d` | Windows 版本检查和真实会话验收脚本 |
| `e396500` | 接入说明与隔离验证记录 |
| `2ae8f19` | v0.2.7 原更新渠道和工作流发布条件 |
| `25b5b7f` | v0.2.8 固定项目签名证书、校验程序和正式更新入口 |
| `68f3bfe` | v0.2.9 工作站签名发布脚本、事件通知和上次成功检查时间 |

`quietshift/acceptance-026` 是本地保留的 0.2.6 验收基线，未创建发布标签。它不在当前分支的回退列表中。撤销代码不会降级已发客户端。正式版本出现问题时，暂停分发并用更高版本签发兼容修复。若稳定入口或提权助手自身需要更新，走原有 Windows 安装渠道，再核实计划任务、快捷方式和数据库。发生数据损坏时先完全退出、保存现有库与日志并做独立恢复验证。不要通过清空用户资料来回退。

## 建议 QuietShift 通用化的部分

- Tauri 支持沿用应用 Builder、窗口标签、现有命令表和非全局 JS API。原生管道应独立于可销毁的 WebView。
- 将签发输入、源码仓库、已验证产物凭据和触发器分开。提供明确的受验证制品入口，同时保留官方事件和 HEAD 校验。
- 提供无需 Node 的稳定 Windows 入口，支持单实例转发、纯托盘、可撤销的写入交接、按 Windows 输入时间让出焦点，以及启动前的宿主验证钩子。
- 支持暂停调度、断网退避、独立版本隔离、冷启动观察期、SQLite 一致性备份和宿主可声明的任务屏障。将“启动或接手失败”和“用户主动退出”分开处理。
