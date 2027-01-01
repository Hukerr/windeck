# WinDeck 的 QuietShift 自动更新

本开发树从 [QuietShift Auto 1.2.0](https://github.com/Hukerr/QuietShift/releases/tag/v1.2.0) 开始自动选择兼容的构建工具和客户端运行时。**v0.2.15 是首个多组件版本，旧版迁移指针始终保留在该版本。** WinDeck 从 v0.2.16 起支持构建工具自动更新。正式包从 [GitHub Releases](https://github.com/Hukerr/windeck/releases/latest) 获取。[验证记录](quietshift-validation.md) 区分了正式源、隔离签名源与 Windows 权限模拟。

## 用户如何使用

首次使用可信发行渠道的签名版。普通权限下选择一次「启用自动更新」，或选择「沿用原设置」。旧版的预下载偏好不会代替这次选择。原来关闭检查的用户需自行在软件设置打开检查，才能选择自动更新。请在 WinDeck 界面查看当前业务版本，快捷方式指向的文件可能仍保留初次安装版本。Windows 可能提示未知发布者，用户无需安装证书。

- 在「软件设置 → 正式版检查间隔」选择 1、5、15、30 分钟，1、3、4、5、6、8、12、24 小时，3 天、7 天或关闭。新用户默认 15 分钟。升级会保留已有间隔和开关，包括不在预设列表中的时长。选择「关闭」后不再发起新的应用自动检查。已在进行的下载、校验、交接等继续完成，安装版的 SDK 仍可独立检查。
- 启动、恢复联网或重新开启检查时会尽快检查一次，计划随机延后至多 2 秒。托盘也按同一计划检查。正常间隔从上次完成算起，另加 0 至 10% 的随机延迟，最多 60 秒。选择 1 分钟时通常为 60 至 66 秒。修改间隔立即重新计算，到期即查，无需重启。正在检查时等本轮完成再排下一次。离线暂停，失败后按 2、4、8 倍退避，基础等待上限取 24 小时和原间隔中较长的一个，成功或 HTTP 304 清零。
- 更新经过验证后，在输入结束、窗口可交接、重要任务结束时切换。按 `Ctrl+K` 搜索 `QuietShift` 可直达软件设置，查看版本、更新状态、间隔和发布说明。v0.2.9 起设置页还显示上次成功检查的时间。托管模式隐藏旧版安装横幅、倒计时和托盘安装按钮。
- 关闭「自动更新」总开关会暂停应用和 SDK 的新请求以及应用切换。正在读取的请求可以结束，尚未交接的候选会被放弃。关闭检查或重新启动不会重新开启旧版后台预下载。要继续时，在软件设置恢复检查和自动更新。
- 管理员会话、无法确认权限、未签名构建和普通开发构建使用原更新流程。自动更新需同时满足项目证书和应用清单签名要求。Windows 可能为安装或更换管理功能请求授权。取消后原版本可用，只有点击「重试更新」才会再请求。单独使用串流等功能仍有自己的操作确认和 UAC。

## 安装版的 SDK 独立更新

[原生接入指南](https://github.com/Hukerr/QuietShift/blob/v1.2.0/auto/native/README.md)中的自管 Rust 方案适用于 WinDeck。原有 Tauri Builder 继续拥有窗口、托盘、业务命令和单实例。普通权限的安装入口同时维护应用计划和官方 SDK 计划，共用后台执行位置。二者不共享到期时间、失败计数或界面状态。

WinDeck 以 SQLite 为准，`updateCheckIntervalSeconds` 优先，旧小时值换算成秒，旧版本未写间隔的配置保留 24 小时。保存时还写入向上取整的小时数供回退。安装版在首次发现差异或用户修改时，将秒数或 `off` 同步给 `start.cjs checks`。只有 `checks plan` 返回的延迟用于调度，读取或校验失败则暂停应用检查并提示修复。Rust 监督进程维护唯一的应用计时器，单文件便携版使用相同的本地计算规则。普通更新器仅在打开窗口或调整间隔时按同一时长检查是否到期。

普通权限下开启自动更新，意味着允许 QuietShift 维护者签发的兼容 SDK 在当前用户权限下执行。暂停自动更新会同时停止两路新检查。两路在后台串行工作，交接、排队及观察期间推迟下一轮调度。

| 通道 | 触发时机 | 保留的校验与恢复 |
| --- | --- | --- |
| WinDeck | 按用户选择的间隔或联网事件检查 | 安装版通过 `openComponents` 解析 `components.qsu`。固定管理器、WinDeck 原生验签和受保护文件授权各自校验。旧入口用 `latest.qsu`，带旧桥接器时通过 `native <tag> --stdin --cached-sdk` 比对原始清单，禁止把多组件清单发给该接口。 |
| QuietShift SDK | 授权后启动时查一次，下一次从检查结束起按安装计划等待，默认一小时。恢复联网补查一次。应用检查间隔和关闭选项不改变该计划。 | `sdk check` 独立请求[官方签名源](https://raw.githubusercontent.com/Hukerr/QuietShift/quietshift-sdk/auto-v1.qsu)，即使应用未到检查时间、没有新版或应用源不可用也能执行。使用[独立公钥](../vendor/quietshift-auto/bootstrap/trust.json)验证签名、名称、版本、接口、文件和 Node 兼容性。 |

`compatible` 只接收比内置版本更新、同主版本、接口及运行时兼容的正式版。候选先写试运行标记，再在独立进程探测。启动失败、试运行中断或结果异常时，SDK 会隔离问题版本并尝试上一份可用版本或内置版本。检查只切换 SDK，保留当前 WinDeck 进程、页面和任务。SDK 不能通过这条渠道更新 Rust 入口、引导器、Node、安装依赖或仓库内的构建工具。

启动 Node 前，[原生调用](../src-tauri/src/quietshift/qs_bridge.rs) 按编译时生成的完整清单验签、逐文件校验并持有文件锁，限制环境、输入、进程树和超时。SDK 自检只用 `sdk check`。[本机会话](../scripts/quietshift-session.cjs) 向 `start.cjs components verify --stdin` 传入固定解码器已接受的原始签名清单。这个只读复核路径复验已确认的本机 SDK，跳过待确认、试用和隔离版本，不下载、不提升权限、也不持有组件写锁。没有可用的已确认运行时时可用内置版。身份、版本、清单摘要、入口、机器目录摘要、资源统计或组件差异有冲突时拒绝本轮，不能换成旧校验再放行。`openComponents` 仍检查与活动组的差异。Rust 另外执行原生结构与签名验证、WinDeck 文件与角色限制、证书检查及权限复核。SDK 诊断留在本地。

### 维护者和 AI 助手如何调整配置

先读仓库中的 [AI 手册](../vendor/quietshift-auto/AGENTS.md)、[自动构建更新](https://github.com/Hukerr/QuietShift/blob/v1.2.0/docs/build-updates.md)、[SDK 更新](https://github.com/Hukerr/QuietShift/blob/v1.2.0/docs/sdk-updates.md)、[应用检查](https://github.com/Hukerr/QuietShift/blob/v1.2.0/docs/checks.md) 和 [原生多组件指南](https://github.com/Hukerr/QuietShift/blob/v1.2.0/auto/native/components.md)。以下命令在 WinDeck 根目录运行。**不得对本项目重新执行 `init` 或重新生成签名密钥。** 保留 `local.windeck.desktop`、目标平台、仓库和地址、`bootstrap/trust.json`、应用公钥、项目证书、已有用户授权和声明式组件限制。无需读取或输出私钥。

```powershell
node vendor/quietshift-auto doctor --host src-tauri/src/quietshift/qs_bridge.rs --host src-tauri/src/quietshift/supervisor.rs --host src-tauri/src/quietshift/schedule.rs --host src/components/QuietUpdates.svelte --adapter scripts/quietshift-adapter.json
node vendor/quietshift-auto tools status
node vendor/quietshift-auto tools check
node vendor/quietshift-auto sdk interval
node vendor/quietshift-auto checks status
```

- 开发者配置在 [quietshift.auto.json](../quietshift.auto.json)。此项目选择 `sdk: "compatible"`，省略 `sdkInterval` 即使用默认一小时的独立计划。需要调整时用 `node vendor/quietshift-auto sdk interval 30m`，恢复默认用 `node vendor/quietshift-auto sdk interval default`。支持正整数加小写 `s`、`m`、`h`，范围 1 秒至 168 小时。若要关闭 SDK 自更新，需将策略设为 `off`，时长参数只接受有效间隔。变更 SDK 信任策略须另外核对授权、打包断言和启动器的返回值校验。
- `checkInterval` 是 WinDeck 应用的新用户默认值。调整应用默认值时同步检查 `src-tauri/src/core/types.rs`、`src/lib/update-interval.ts`、桥接校验及迁移测试。保持现有 SQLite 选择、`checks.json`、授权和检查时间。不要向设置页、前端 IPC 或普通用户偏好添加 SDK 周期、状态或日志。
- [supervisor.rs](../src-tauri/src/quietshift/supervisor.rs) 复用同一后台任务槽。[qs_bridge.rs](../src-tauri/src/quietshift/qs_bridge.rs) 从已校验的安装文件读取 `native --sdk-plan`。[schedule.rs](../src-tauri/src/quietshift/schedule.rs) 的 `SdkClock` 只接受 `quietshift/sdk-plan/1`，启用时为 1,000 至 604,800,000 的整数毫秒，关闭时为 0。无效计划停止 SDK 调度。不要再加第二个计时器。系统联网状态由 Windows 本地连接提示提供，离线时不发起新请求。重连合并为一次，在途检查成功后不重复，失败则尽快补查。失败只记本机诊断。
- 如果确实要更改开发者计划或本地脚本，则复核配置、程序行为和对应测试。`quietshift.auto.json` 使用 `settings(root)` 输出、两个空格缩进和结尾 LF 的 SHA-256。`scripts/quietshift-session.cjs` 使用原始 LF 文件摘要。审核后只改[基线锁](../scripts/quietshift-bridge.lock.json)里对应条目。禁止根据未知目录反向生成一份能通过的锁。

## 兼容构建更新

**常规发版不再替换 vendor 目录、手改 Rust 模板或重新锁定所有摘要。** [构建策略](../quietshift.tools.json) 已通过 `node vendor/quietshift-auto tools compatible` 生成并随源码管理。它与客户端 `sdk` 是两份授权，普通用户只操作应用检查和总开关。`tools status` 只读本地状态，`tools check` 查询签名源并试用，均不发布。与基线同版返回 `bundled` 和 `unchanged` 正常。

1. [Tauri 构建前钩子](../src-tauri/tauri.conf.json) 运行 [prepare](../scripts/quietshift-build.cjs)，在新目录执行 `node vendor/quietshift-auto tools prepare rust <全新目录>`。从项目根读取策略，用仓库固定的 QuietShift 信任根验证 `tools-v1.qsu`。它与 `auto-v1.qsu` 属于不同签名域。只选允许的正式兼容版本，离线时可用已确认的缓存或经核对的基线。缓存、工具版本号、提取目录本身都不能作为信任凭据。
2. 基线的原生摘要来自 `tools/files.json`，桥接文件来自静态基线锁。选中更高版本后通过 `forAudit` 再次验证已确认的签名原包，按原始字节推导原生和桥接文件清单。强制保持项目配置、官方信任根、`windeck-session.cjs`、Node 和许可证的固定摘要，校验工具最低 Node 版本。缺项、多项、链接、哈希不符或归档不可验证时中止。生成目录 `src-tauri/target/qs-prepared` 仅供本次工作树使用，不提交。
3. [build.rs](../src-tauri/build.rs) 复核所选输入，将 Rust 文件逐份验哈希后复制到 Cargo 私有 `OUT_DIR`。[原生集成](../src-tauri/src/quietshift/mod.rs) 编译生成的 `admin.rs`、`migration.rs` 和 `verification.rs`。`components.rs` 的双向管道、业务空闲和证书回调，以及 Tauri、Supervisor、Job Object、单实例和交接仍由 WinDeck 控制。不要把上游独立示例当成应用入口。
4. 宿主内嵌本次 `bridge.lock.json` 和 `WINDECK_QS_BUNDLED`。构建标识覆盖策略、版本、签名归档的摘要以及两组逐文件 SHA-256。桌面、便携和新编译的 Worker 都嵌入同一个 `windeck/qs-build/1:…` 标识。[打包钩子](../scripts/quietshift-bridge.cjs) 仅复制同次选版的 `bridge/`，补入本地会话和固定运行时。签名站另核验 Gate、Worker、安装收据、分块和签名绑定。安装后固定入口仍逐文件复核，受保护组件按活动收据验证。
5. [CI](../.github/workflows/ci.yml) 与 [正式工作流](../.github/workflows/release.yml) 用 `node scripts/quietshift-build.cjs ci` 先选一次并把标识写入 `GITHUB_ENV`。签名站独立按同一受信根选版，与制品内标识、重打包和 `checked.json` 逐项比对。`WINDECK_QS_BUILD` 只能约束已验证结果，不能指定下载源、文件或密钥。若工具在编译与签名前发生变化，停止混用，核对两侧结果并重新构建。不要修改回执、缓存或跳过校验。

### 本地复核

在 WinDeck 项目根执行。`pnpm tauri build` 已包含自动选版。单独使用 Cargo 时，已有准备目录只会被复验，若需主动查询新版须先运行 `prepare`。不要并行重建同一份 `dist`、`qs-prepared` 或 Cargo 输出目录。

```powershell
node scripts/quietshift-build.cjs prepare
node scripts/quietshift-bridge.cjs
node vendor/quietshift-auto doctor --installed src-tauri/target/qs-bridge --expect bridge
node --test tests/quietshift-tools.test.mjs tests/quietshift-sdk.test.mjs tests/quietshift-components.test.mjs tests/quietshift-release.test.mjs
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib quietshift::
pnpm tauri build --bundles nsis --ci
node scripts/quietshift-build.cjs audit src-tauri/target/release/windeck.exe
```

正式签名后，将安装包里的 `windeck.exe` 和完整 `qs-bridge` 解压到 `$extracted` 指向的目录。`$receipt` 应是尚未创建的输出文件。若采用较新的签名工具，复核机要有同一份已确认的官方归档。

```powershell
node scripts/quietshift-components.cjs audit "$extracted/qs-bridge" $extracted $receipt
node vendor/quietshift-auto doctor --installed "$extracted/qs-bridge" --expect components --adapter scripts/quietshift-adapter.json --host src-tauri/src/quietshift/supervisor.rs --host src-tauri/src/quietshift/qs_bridge.rs --host src/components/QuietUpdates.svelte --host src/views/SettingsView.svelte
```

核对 `project.tools.policy` 与 `installed.signedTools`（使用内置版时看 `toolVersion`）、`versionMatches`、`gatePinned`、三个发布组件与两个安装组件。默认 SDK 计划为 `enabled=true`、`intervalMs=3600000`。只有未签名的桥接目录时，不将其声明为已有固定 Gate 的安装版。Doctor 可另传 `--probe` 检查实际观测记录，不能替代 Windows ACL、UAC 和系统操作测试。

### 哪些变更需要人工处理

已安装客户端可收到兼容运行时。后续常规构建可自动采用签名分块工具、通用 Rust 源码和引导模板。新宿主和机器程序随 WinDeck 发版，安装在受保护目录的旧引导器、Node 和 Gate 仍由可信安装包维护。升级主版本、最低 Node 或 Rust 要求、ABI、业务协议、信任根、固定 CLI、Doctor 或 WinDeck 适配时，重新审查官方来源、接口、[项目补丁](../vendor/quietshift-auto/WINDECK.md)和基线锁。不要把业务宿主更新当作固定入口替换。

### 查看 SDK 状态

在已安装的 `qs-bridge` 目录用普通用户 PowerShell 运行只读命令。无需在系统安装 Node。正式客户机的常规检查由 WinDeck 自动执行。

```powershell
.\runtime\node.exe --no-global-search-paths .\start.cjs sdk
```

核对 `policy` 为 `compatible`。`high` 记录 SDK 通道已接受的最高版本，`current` 为空代表仍使用内置版。升级后查看 `current`、`previous` 和 `blocked`。SDK 缓存位于 `%LOCALAPPDATA%\QuietShift\Auto` 的应用专属子目录。WinDeck 在 `%LOCALAPPDATA%\WinDeck\quietshift` 分别记录 `sdk-check.json` 和 `sdk-inspect.json`，只含时间、结果和可确认的活动版本。设置中的上次检查时间仍指应用通道。更多信息见[官方说明](https://github.com/Hukerr/QuietShift/blob/v1.2.0/docs/sdk-updates.md)。

## 接入位置

| 位置 | 责任 |
| --- | --- |
| [Auto 来源与许可](../vendor/quietshift-auto/WINDECK.md)、[原项目描述](../quietshift.project.json)、[公钥与源](../quietshift.auto.json)、[组件](../quietshift.components.json) | 保留原单宿主声明、MIT 许可、密钥及地址。多组件声明与旧协议并存。 |
| [Windows 工作流](../.github/workflows/release.yml)、[工作站发布](../scripts/project-release.cjs)、[签名校验](../src-tauri/src/quietshift/publisher.rs)、[安装包与运行时检查](../scripts/Test-WindowsRelease.ps1) | 将安装包、便携版、内置宿主、发布提交和 Defender 结果绑定到同一次构建。[受保护环境脚本](../scripts/quietshift-release.cjs) 供独立的 SignPath 流程使用。 |
| [原生入口](../src-tauri/src/main.rs)、[生命周期](../src-tauri/src/lib.rs)、[原生适配](../src-tauri/src/quietshift/mod.rs) | 稳定父进程接收单实例唤醒和 `--open`，保留计划任务、开机入口及托盘。新管理程序独立以 `worker-only` 构建，无法打开应用窗口。 |
| [监督进程](../src-tauri/src/quietshift/supervisor.rs)、[进程通信](../src-tauri/src/quietshift/peer.rs)、[宿主](../src-tauri/src/quietshift/host.rs) | 使用 `quietshift/desktop/1` 的交接顺序和 WinDeck 扩展，协调资源、健康观察、退出、恢复和托盘。 |
| [旧清单](../src-tauri/src/quietshift/image.rs)、[Windows 校验](../src-tauri/src/quietshift/platform.rs)、[版本组](../src-tauri/src/quietshift/sets.rs)、[旧入口迁移](../src-tauri/src/quietshift/upgrade.rs) | 绑定进程、签名收据、PE、试用状态、恢复和同组管理员入口。 |
| [会话白名单](../src/lib/quietshift-state.ts)、[Svelte 交接](../src/lib/quietshift.ts)、[命令面板](../src/components/CommandPalette.svelte)、[任务状态](../src/lib/stores/tasks.svelte.ts) | 记录实际页面，等待懒加载、布局和焦点恢复。同步业务忙碌状态。 |
| [更新偏好](../src/components/QuietUpdates.svelte)、[设置](../src/views/SettingsView.svelte)、[应用状态](../src/lib/stores/app.svelte.ts)、[托盘](../src-tauri/src/tray.rs)、[旧更新器](../src-tauri/src/core/updater.rs) | 统一更新通道选择，保留传统模式和异常修复入口。 |

### 安装目录和系统权限

旧版 v0.2.10 的 `entry()` 是原安装入口。v0.2.14 宿主发起管理员请求时仍会拉起旧入口，旧枚举不能解析 `streaming`。新架构将执行管理命令的程序从固定入口拆出。WinDeck 没有另行发布的私有服务或独立 DLL。WebView 资源嵌入宿主。Sunshine、驱动、Windows 服务和防火墙配置仍由原有业务流程确认和维护。

| 部分 | 如何部署及更新 |
| --- | --- |
| 固定入口 | [NSIS 钩子](../src-tauri/installer/QuietShift.nsh) 固定到 `C:\Program Files\WinDeck`。这里的 `windeck.exe` 负责单实例、管道、监督、恢复和应急界面。随包的 `qs-bridge` 包括固定管理器、授权程序、SDK 信任根、Node 和许可。改变这些文件、启动协议或系统注册仍需可信安装器。 |
| 业务宿主 | `desktop` 对应普通权限的 `windeck.exe`。每个集合单独存放于用户的 `QuietShift\Auto\app-…\components\sets\<收据摘要>\app`。只有父进程能启动该角色。 |
| 管理功能 | `worker` 存放在安装目录下的 `qs-bridge\component-machine\<目录摘要>\admin\worker.exe`。新宿主最少需要 v0.2.15。未变时复用原文件。新增机器内容必须先由安装时固定的 `qs-gate.exe` 经正常 UAC 核验 `quietshift/protected/1`，写入新目录。门程序不接收业务命令，也不执行下载的程序。 |
| 迁移包 | `setup` 仅用于从旧入口迁移，和本次签名安装包完全相同。安装基线省略安装包自身，联网清单其余部分必须与基线的 `payload` 一致。正常组更新只下载需要的分块。 |

[提权客户端](../src-tauri/src/elevation/client.rs) 通过 [verified_admin](../vendor/quietshift-auto/native/admin.rs) 重新核对活动收据、机器授权签名、最低版本、受保护目录、文件列表和每个文件的摘要。WinDeck 再核对禁用列表、PE、版本与项目签名，持有禁止改写和删除的句柄。试用期间、主机或管理程序损坏、目录可写或有重解析点时拒绝。受保护版本不允许退回旧入口提权。一旦真正执行任务，仍使用原有 SID、PID、管道权限、一次性令牌、TTL、操作白名单和 UAC。普通窗口不常驻管理员权限。

### 旧用户如何迁移

1. 签发 v0.2.15 时，原 `latest.qsu` 只包含一份带项目签名的独立桥接宿主，对旧客户端仍叫 `windeck.exe`。v0.2.8 至 v0.2.14 的已授权用户按原有计划接收。低于 v0.2.8、没有开启自动更新、签名不兼容或自动流程受策略限制的用户可以从正式渠道获取完整安装包。不要先卸载，不要删除用户目录。
2. 桥接宿主在原监督器完成试用、用户空闲且允许应用检查后，用 [迁移模块](../vendor/quietshift-auto/native/migration.rs) 从同一可信源获取 `components.qsu`。最低版本取本机正在运行版本、旧入口现存的当前、上次和试用记录的最大值。只重组迁移包，复用已验哈希的块。核对应用签名、平台、版本、整包哈希、禁用列表和项目证书。便携用户需在设置中主动选择「安装完整版本并保留设置」，单文件本身不安装后台运行时。
3. 旧用户目录可能同时存有程序和数据。新包并行安装到受保护目录。普通进程使用 Windows 文件操作请求复制权限，重新核对受保护副本的权限、签名与摘要，再以固定参数 `/S /UPDATE /WDTRANSFER` 请求安装授权。复制和执行可能分别出现 Windows 提示。禁止提权启动用户缓存中的程序。拒绝或授权结果不明会保留请求记录，重启或重复检查不会自动重试。
4. 新入口核验后先隐藏预热，原窗口在快照复核完成前继续使用。新旧进程绑定管道所有者、PID 和进程创建时间，等待旧父进程退出后接管。原安装和资料保留。旧快捷方式仍指向原入口时，已授权的桥接宿主可在离线时转交已验证的新入口。不要让两个版本同时写同一资料库。
5. 若目标已被其他安装占用、安装中断留下不完整目录、目录权限不安全或安装路径不同，自动迁移不会强行覆盖。继续使用原入口，保存工作并退出后通过正式签名安装包修复。安装失败与交接前失败保留旧版，不能保证系统登记、旧快捷方式或中途断电的安装结果原子回滚。

### 交接、任务和存储

1. 稳定入口验证当前权限与 WinDeck 项目签名，读取上次确认的版本。启动宿主时，父子进程通过双向标准流交换带请求序号的 JSON，单帧上限 1 MiB。宿主核对两个管道的所有者和路径。环境变量本身不能启动托管角色。
2. 兼容旧版的 `quietshift/native/1` 只接受单个 Windows x64 宿主。多组件客户端由本机 [ComponentSession](../src-tauri/src/quietshift/native/components.rs) 调用 `openComponents`，重用已有块，支持 HTTPS Range 续传。收据、身份、顺序、平台、摘要、主程序与管理程序最低依赖都要核对。启动和冷恢复时验证两份 PE，并运行 `--windeck-worker-check` 反序列化串流指令，不执行维护。
3. 候选进程隐藏预加载代码，执行 `hello → restore`。预热时没有数据库迁移、托盘、常驻监控或业务写权限。只有主 WebView 可连接交接 Channel。天气窗使用原有受限权限。销毁主 WebView 后，Rust 仍持有控制连接。
4. 输入、组字、拖动、确认弹窗、未保存编辑、查看扫描结果、提权会话、显示倒计时和进行中的清理、安装、扫描等会推迟切换。Rust 工作计数与最后一次交接共用原子状态。防休眠、受管理窗口和进程效率策略等长时间操作可能让更新一直等待。请按原有工作节奏结束操作，无需为更新强制关闭任务。
5. 空闲约两秒后，重复核对主窗状态。用 SQLite 在线备份 API 生成一致性备份。再核对输入、焦点、操作和策略，停止接收新业务并释放原宿主。接手经过 `show → engage → health`，`show` 只准备显示，候选取得独占 `session.lock` 后才激活实际业务。旧宿主退出和新窗口显示之间存在短暂间隔。常驻监控随宿主重新建立。
6. 只在进程内传递有版本号的会话，包含路由、分类、实际选项卡、滚动、所选盘、窗口位置、命令面板搜索、选区方向和焦点。排除表单内容、剪贴板、凭据、授权状态和命令参数。疑似敏感查询会阻止交接。恢复不重放历史操作。窗口最小化时等待还原，关闭到托盘后可以无主窗切换。切换时如用户转去其他应用，避免抢回前台。
7. 新宿主观察 10 秒，确认后再提升为当前版本。接手失败、观察期异常及使用缓存版本启动后前 30 秒内的异常退出可退回之前的健康宿主，跳过失败序号。正常退出不触发回退。窗口有变化时更新内存快照，故障恢复使用最近一次已上报的有效状态。超出观察窗口后的任意故障不承诺自动识别。

### 米家登录与安装入口

- 米家临时登录由[原生会话交接](../src-tauri/src/mijia/continuity.rs)处理。只有原生管道传递随机标识 `mijiaLive`，网页状态、启动参数、日志和 SQLite 均不包含登录票据。当前 Windows 用户的 DPAPI 保护绑定入口进程与随机标识的共享内存。候选程序先取得句柄，独占后才恢复，重新分配设备键并只读刷新。不会复用旧设备列表、待确认操作或二维码。
- 勾选记住登录后沿用现有 `mijia-session.dpapi`，如已开启临时提醒，只在内存中交接提醒设置。断开连接会撤销旧句柄中的密文并清除该用户保存的登录。完全退出时临时登录失效。支持此机制的新入口在早期回退期间短暂保留句柄，旧入口无法保证异常回退后的临时登录。旧宿主未提供交接时只能恢复已记住的登录。
- 开机启动和计划任务沿用稳定入口。机器设置和 Sunshine 仍由用户授权。跨账号提权、任务计划注册和真实服务操作需在专用 Windows 测试机验收。

普通用户数据仍位于 `%LOCALAPPDATA%\WinDeck`。`quietshift` 子目录保留兼容旧入口的清单和缓存、检查时间、`migration-v1` 与 `before-switch.sqlite`。新组使用 `sets.json` 的 `active`、`previous`、`trial`、`blocked` 和版本上限记录，切换前后按收据重新核验。备份按敏感数据保管。回退应用时继续读取目前已提交的数据，避免还原旧数据库覆盖新修改。数据库变更必须兼容前一版本。不要自动删除旧程序、回退组或其他账户仍使用的机器组件。

## 维护者如何发布

当前使用项目签名工作站。GitHub Actions 仍负责从开发分支构建 Windows 安装版和便携版，GitHub Release 仍是用户下载入口。项目签名及 QuietShift 签发在有两把私钥的维护者电脑上完成。只有发布附件及清单全部对应同一份构建，客户端才能收到它。仅在网页上创建一个 Release 或上传文件不会签发更新。

### 首次准备

- Windows 11 x64，Node.js 24.5 或更高的 24.x、PowerShell 7.3 或以上、Go Windows amd64（构建授权程序，验收用 1.26.1）、OpenSSL（回环 HTTPS 测试）、Rust MSVC、pnpm 10、Windows SDK SignTool、7-Zip、Git 和已登录对应仓库的 GitHub CLI。先按[开发指南](guide.md#从源码构建)准备环境，在源码根目录执行 `pnpm install --frozen-lockfile` 和 `pnpm build`。保持 Microsoft Defender 实时防护和事件日志开启，更新安全情报。
- Tauri 的 `beforeBundleCommand` 在构建和重新签名打包时调用 [quietshift-bridge.cjs](../scripts/quietshift-bridge.cjs)。它使用编译阶段已选定并复核的模板生成 `src-tauri/target/qs-bridge`，附带 Windows x64 Node.js 24.24.0 及许可证。[运行时脚本](../scripts/Get-QuietShiftRuntime.ps1) 从 nodejs.org 下载或读取 `WINDECK_NODE_ZIP` 指定的官方 ZIP，验证固定 SHA-256 和 OpenJS 签名。已核对的本地运行时可离线复用。升级 Node 前审查官方校验值、最低版本与签名，再同步更新固定下载脚本、构建版本检查、[基线锁](../scripts/quietshift-bridge.lock.json)和测试。不要重跑 `init`。
- [项目发布证书](../src-tauri/src/quietshift/publisher.b64) 只含公开证书，SHA-256 为 `f529dbb34a19282b6b2404903ae7f476152cc6723edbdc7078a48be75babb516`。签名使用维护者个人证书存储中的不可导出私钥。客户端只在本次验证的内存中使用该证书，不会把它放入系统受信任根。Windows 仍可能提示未知发布者。用户不需要安装证书。
- QuietShift 用另一把 Ed25519 私钥签署版本和宿主内容。公钥 SPKI DER 的 SHA-256 为 `3a0cb8129826f06cf1db47107cde019fe826508e4b794bc85ef99883ee186be7`。私钥保存在维护者用户目录下的 `.quietshift/auto-signing`，不进入源代码、日志、安装包或 CI。单独保护这台工作站，限制仓库和发布分支的写权限，保留可用的恢复方案。
- 自签名项目证书不提供系统级发布者信誉。首次安装需要从[项目正式发行页](https://github.com/Hukerr/windeck/releases/latest)获取并核对来源。更换项目证书、清单公钥或稳定入口需要提前发布兼容的入口。证书到期或私钥丢失时，原入口不能直接接受新证书签发的宿主。
- 正式路径是工作站签名。仓库保留的 SignPath 工作流没有本项目证书、应用私钥或组装全套组件的步骤。它不能代替工作站直接发布多组件包。缺少有效收据、基线或机器授权程序时必须停止。不要用未签名 CI 安装包覆盖签名版。

### 每次发版

获得发布授权后，同步调整 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock` 和 `src-tauri/tauri.conf.json` 的应用版本。前端从包配置读取兜底版本。确认本地提交与开发分支远端一致。默认分支可能仍是较早的程序代码。

先核对 [quietshift.components.json](../quietshift.components.json) 和 [组件打包脚本](../scripts/quietshift-components.cjs)。

- 首次桥接版本定为 `v0.2.15`，`legacyBridge.file` 从同一提交独立构建并签名的便携程序取得。首次正式交付后保留这个标签和原分块。后续版本只前移组件清单，仍附上当版安装包供迟到的客户端迁移。便携程序不含固定运行时，留在便携模式的用户可继续手动替换文件。
- `desktop.version` 和 `setup.version` 均取本次标签。管理员程序由 `cargo build --locked --release --manifest-path src-tauri/Cargo.toml --bin windeck --features tauri/custom-protocol,worker-only` 单独生成。先保存已构建的桌面程序，使用相同 Cargo 输出目录会覆盖同名文件。不要在 Vite 重建 `dist` 的同时编译桌面程序。
- 新增管理员操作、原生代码、构建特性、资源、依赖或工具链发生变化时，把 `worker.version` 提升到本次标签。若新宿主必须使用这项能力，同时提高 `desktop.requires.worker`，补充保留旧协议的能力探针与测试。协议和门程序已固定在旧用户的入口内，不能单方面改动。只增加受信 worker 的业务操作，无需更换入口。
- 本次原生输入已改变，`worker.version` 随本次发布提升到 `v0.2.16`。未新增管理员命令，`desktop.requires.worker` 仍为具有 `streaming` 能力的 `v0.2.15`。禁止将新字节重新标成同版。
- 仅前端变更可保留原 worker 版本。签名机检查原标签提交为本次祖先，比较 `src-tauri`、工具策略、构建及会话适配、原生模板、工具链与发布工作流，忽略三份清单中仅修改应用版本的变化。再验证上一次公开的组件收据、逐块还原、核实签名和哈希，复用原有签名文件。不得重新签同版本文件。机器文件摘要不变时无需申请写入权限。若检查不通过，修正输入或使用新的 worker 版本。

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
if ($LASTEXITCODE) { throw 'Staging failed' }
```

核对扫描结果、`checked.json`、文件版本、界面和签名。把发布说明以 UTF-8 保存到 `$notes` 指向的文件。确认对外发布后，在同一提交、同一 PowerShell 会话使用相同的目录运行下列命令。脚本会创建草稿、上传附件、公开 Release 并签发更新。

```powershell
node scripts/project-release.cjs $run $stage --publish $notes
```

1. [发布脚本](../scripts/project-release.cjs) 核对工作流、提交、运行编号、安装版、便携版和 worker 三个不可变制品的 ID 和 ZIP 摘要。在工作站扫描后，用 [签名脚本](../scripts/Sign-WinDeck.ps1) 签署程序，生成不含安装包自身的基线，构建、签名并固定授权程序。应用密钥签署组件清单、机器目录和安装文件绑定，最后重新封装并签名 NSIS。
2. [Windows 检查](../scripts/Test-WindowsRelease.ps1) 检查安装包、便携版、内置程序、worker、授权程序、固定文件、生成文件和 OpenJS 签名，并复查 Defender 输出、事件及扫描前后摘要。核对工作流的 PE 和已签名文件仅有签名相关差异，复用的 worker 必须匹配原有签名收据。正式发布之前本机先演练分块、签发、重组与同标签基线比较。
3. 发布时复扫，核验附件、公开标签、目标提交及 Latest。只有安装包、便携程序、`SHA256SUMS.txt` 作为 Release 附件。签发前分离 Git 传输目录、已核验文件目录和项目根目录，调用 `deliverVerified(transport, tag, payload, root, review)`。第四个参数是可信项目根。第五个参数接收 WinDeck 的三项校验回调，签发前核对选版，推送前核对签名组件版本、安装基线、已扫描文件、旧指针和迁移宿主全部历史块。不可启用 `portable.sameImage`。以一次快进提交把清单及分块写到 `quietshift-updates`。禁止强推、覆盖同版本或删除旧分块。
4. 看到 `Verified both public channels` 后再抽查旧版与安装版真实升级。对 `https://raw.githubusercontent.com/Hukerr/windeck/quietshift-updates/` 下的 `components.qsu` 检查当前版本、签名、组件、安装基线和已扫描文件摘要。对 `latest.qsu` 验证桥接标签、唯一宿主和首次制品的 SHA-256，后续发布时比较旧指针原始字节。网络或 CDN 暂时失败时核对 Git 分支及公开文件，使用同一批已签名制品、同一提交和同一目录重试，不要重签。

## 验收与复测

[验证记录](quietshift-validation.md) 包含 v1.2.0 的十项验收、v1.0.0 的历史验收、旧用户迁移、SDK 独立升级、分块续传、组回退、复测命令和未验证的系统操作。正式构建运行 `pnpm tauri build --bundles nsis` 和 `pnpm tauri build --no-bundle`。本地未签名程序用于检查打包结果。离线开发测试使用独立密钥及 `quietshift-local`。请勿将本地测试功能加入发布工作流。

## 回退

本轮自动维护改造基于 v0.2.15 之后的开发提交 `8dee4001842e1e5158b9a23cc06f65201c3f1a6a`。使用 `git status --short` 查看新增文件，配合 `git diff 8dee400` 核对已跟踪文件。提交和发布需要分别得到授权。以下是早期接入的历史记录。用 `git diff --name-status dd77656..68f3bfe` 查看到 v0.2.9 为止的[完整改动清单](https://github.com/Hukerr/windeck/compare/dd7765606647307b850731f06dc74306a4406679...68f3bfe36b0e6ba6a94e9156ba871879c232afd0)。先用 `git status`、`git log --first-parent --oneline dd77656..HEAD` 核实其后的改动。若需回退代码，在干净工作区按下表从下往上对目标提交逐一执行 `git revert <提交>`。跳过无关的文档同步合并，遇到冲突先核实需要保留的改动。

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

`quietshift/acceptance-026` 是本地保留的 0.2.6 验收基线，未创建发布标签。它不在当前分支的回退列表中。撤销代码不会降级已发客户端。正式版本出现问题时，暂停分发并用更高版本签发兼容修复。受保护的业务 worker 可随新组更新。若固定授权程序、安装入口或专用 Node 需要更换，使用可信安装渠道，复核任务、快捷方式和数据库。发生数据损坏时先完全退出、保存现有库与日志并做独立恢复验证。不要通过清空用户资料来回退。

## QuietShift 上游反馈

可复现的边界与建议见[验收记录中的反馈](quietshift-validation.md#上游反馈和待验证项)。本项目保留 Tauri 交接与机器信任策略。升级上游时重新检查这些边界，再决定是否移除本地适配。
