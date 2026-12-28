# WinDeck 的 QuietShift 自动更新

**从 [WinDeck v0.2.8](https://github.com/Hukerr/windeck/releases/tag/v0.2.8) 起，安装版和便携版均支持 QuietShift。** v0.2.7 和更早版本先通过原有更新器升级一次，或从[发行页](https://github.com/Hukerr/windeck/releases/latest)下载新版。每个用户只需在普通权限下选择一次「启用自动更新」。Windows 仍可能提示未知发布者，无需安装额外证书。

## 用户如何使用

首次通过可信发布渠道安装或替换为带接入能力的签名版。更新后仍用原快捷方式或原 EXE 启动。入口文件的属性可能继续显示旧版本，请在 WinDeck 界面查看实际运行版本。普通用户权限下，如果原来允许检查更新，首次会提供「启用自动更新」和「沿用原设置」。旧版预下载偏好不会代替这次选择。原来关闭检查的用户需自行在软件设置打开检查，才能选择自动更新。

- 启用后，可在「软件设置 → 正式版检查间隔」选择 1、3、4、5、8、12、24 小时或 3、7 天。默认 24 小时，升级保留原选择。WinDeck 在托盘运行时也会检查。间隔从上次成功检查算起，调短后如果已经到期，会在下一轮后台调度时检查。失败后从 5 秒起逐步延长重试时间。
- 更新经过验证后，在输入结束、窗口可交接、重要任务结束时切换。按 `Ctrl+K` 搜索 `QuietShift` 可直达软件设置，查看版本、更新状态、间隔和发布说明。v0.2.9 起设置页还显示上次成功检查的时间。托管模式隐藏旧版安装横幅、倒计时和托盘安装按钮。
- 关闭自动更新会暂停新请求和切换。正在读取的请求可以结束，尚未交接的候选会被放弃。关闭检查或重新启动不会重新开启旧版后台预下载。要继续时，在软件设置恢复检查和自动更新。
- 管理员会话、无法确认权限、未签名构建和普通开发构建使用原更新流程。正式自动通道会同时检查 WinDeck 固定的项目签名和独立的 QuietShift 清单签名。安装基础入口、任务计划和提权助手的维护仍走受信安装渠道。必要时从软件设置打开发布页手动修复。

## 接入位置

| 位置 | 责任 |
| --- | --- |
| [Auto 来源与许可](../vendor/quietshift-auto/WINDECK.md)、[项目描述](../quietshift.project.json)、[公钥与源](../quietshift.auto.json) | 固定 Auto 1.0.0-rc.2，保留原 MIT 许可。使用官方分块、打包、签发和 Git 分发实现。正式项目只声明 `windeck.exe`。 |
| [Windows 工作流](../.github/workflows/release.yml)、[工作站发布](../scripts/project-release.cjs)、[签名校验](../src-tauri/src/quietshift/publisher.rs)、[三文件检查](../scripts/Test-WindowsRelease.ps1) | 将安装包、便携版、内置宿主、发布提交和 Defender 结果绑定到同一次构建。[受保护环境脚本](../scripts/quietshift-release.cjs) 供独立的 SignPath 流程使用。 |
| [原生入口](../src-tauri/src/main.rs)、[应用生命周期](../src-tauri/src/lib.rs)、[原生适配](../src-tauri/src/quietshift/mod.rs) | 保留 WinDeck 的命令、窗口权限和 CSP。提权助手、计划任务在启动 Tauri 前分流。稳定入口接收单实例唤醒和 `--open`。 |
| [监督进程](../src-tauri/src/quietshift/supervisor.rs)、[进程通信](../src-tauri/src/quietshift/peer.rs)、[宿主](../src-tauri/src/quietshift/host.rs) | 使用 `quietshift/desktop/1` 的交接顺序和 WinDeck 扩展，协调资源、健康观察、退出、恢复和托盘。 |
| [清单与分块](../src-tauri/src/quietshift/image.rs)、[Windows 校验](../src-tauri/src/quietshift/platform.rs) | 解析官方 `quietshift/1` 签名信封和 `quietshift/native/1` 单宿主镜像，逐级核对版本、架构与来源。 |
| [会话白名单](../src/lib/quietshift-state.ts)、[Svelte 交接](../src/lib/quietshift.ts)、[命令面板](../src/components/CommandPalette.svelte)、[任务状态](../src/lib/stores/tasks.svelte.ts) | 记录实际页面，等待懒加载、布局和焦点恢复。同步业务忙碌状态。 |
| [更新偏好](../src/components/QuietUpdates.svelte)、[设置](../src/views/SettingsView.svelte)、[应用状态](../src/lib/stores/app.svelte.ts)、[托盘](../src-tauri/src/tray.rs)、[旧更新器](../src-tauri/src/core/updater.rs) | 统一更新通道选择，保留传统模式和异常修复入口。 |

官方 Tauri 0.7.1 适配器预设自己的窗口和命令表。WinDeck 复用了它的交接设计，在原有 Builder 上实现 Rust 监督进程和主窗 Channel。正式包中不携带 Node、测试命令、签发私钥或独立的第二个安装器。Node 仅用于开发和 GitHub 签发。原始 SDK 目录保持原状。

### 交接、任务和存储

1. 稳定入口验证当前权限与 WinDeck 项目签名，读取上次确认的版本。启动宿主时，父子进程通过双向标准流交换带请求序号的 JSON，单帧上限 1 MiB。宿主核对两个管道的所有者和路径。环境变量本身不能启动托管角色。
2. 签名清单只能指定一个 `win32-x64` 的 `windeck.exe`。验证固定应用 ID、公钥、稳定版序号、封禁版本与摘要、清单结构、分块大小和 SHA-256。检查 PE、程序版本和 Authenticode，在创建进程前锁住已验证文件。每次冷启动也会重新验证本地宿主。
3. 候选进程隐藏预加载代码，执行 `hello → restore`。预热时没有数据库迁移、托盘、常驻监控或业务写权限。只有主 WebView 可连接交接 Channel。天气窗使用原有受限权限。销毁主 WebView 后，Rust 仍持有控制连接。
4. 输入、组字、拖动、确认弹窗、未保存编辑、查看扫描结果、提权会话、显示倒计时和进行中的清理、安装、扫描等会推迟切换。Rust 工作计数与最后一次交接共用原子状态。防休眠、受管理窗口和进程效率策略等长时间操作可能让更新一直等待。请按原有工作节奏结束操作，无需为更新强制关闭任务。
5. 空闲约两秒后，重复核对主窗状态。用 SQLite 在线备份 API 生成一致性备份。再核对输入、焦点、操作和策略，停止接收新业务并释放原宿主。接手经过 `show → engage → health`，`show` 只准备显示，候选取得独占 `session.lock` 后才激活实际业务。旧宿主退出和新窗口显示之间存在短暂间隔。常驻监控随宿主重新建立。
6. 只在进程内传递有版本号的会话，包含路由、分类、实际选项卡、滚动、所选盘、窗口位置、命令面板搜索、选区方向和焦点。排除表单内容、剪贴板、凭据、授权状态和命令参数。疑似敏感查询会阻止交接。恢复不重放历史操作。窗口最小化时等待还原，关闭到托盘后可以无主窗切换。切换时如用户转去其他应用，避免抢回前台。
7. 新宿主观察 10 秒，确认后再提升为当前版本。接手失败、观察期异常及使用缓存版本启动后前 30 秒内的异常退出可退回之前的健康宿主，跳过失败序号。正常退出不触发回退。窗口有变化时更新内存快照，故障恢复使用最近一次已上报的有效状态。超出观察窗口后的任意故障不承诺自动识别。

运行数据仍位于当前用户的 `%LOCALAPPDATA%\WinDeck`。`quietshift` 目录保存 `current.qsu`、`previous.qsu`、`trial.qsu`、`last-check`、校验后的分块和按摘要分开的宿主。确认新版本后回收已淘汰版本的专属文件。当启动入口仍为 v0.2.8 或 v0.2.9 时，宿主会在短周期到期后将 `last-check` 原子移至 `last-check.previous`，保留真实检查时间，通知旧入口重新计时。后续成功检查会写入新的 `last-check`。`before-switch.sqlite` 包含本地应用数据，按原库的敏感级别保管。自动回退会重读现有已提交数据，避免覆盖用户的新修改。模式变更必须向前一宿主兼容。不要自动还原整个数据库或在使用中复制单个 `.db` 文件。

## 维护者如何发布

当前使用项目签名工作站。GitHub Actions 仍负责从开发分支构建 Windows 安装版和便携版，GitHub Release 仍是用户下载入口。项目签名及 QuietShift 签发在有两把私钥的维护者电脑上完成。只有发布附件及清单全部对应同一份构建，客户端才能收到它。仅在网页上创建一个 Release 或上传文件不会签发更新。

### 首次准备

- Windows 11 x64，Node.js 24.5 或更高的 24.x、PowerShell 7.3 或以上、Rust MSVC、pnpm 10、Windows SDK SignTool、7-Zip、Git 和已登录对应仓库的 GitHub CLI。先按[开发指南](guide.md#从源码构建)准备环境，在源码根目录执行 `pnpm install --frozen-lockfile` 和 `pnpm build`。保持 Microsoft Defender 实时防护和事件日志开启，更新安全情报。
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
2. [Windows 检查](../scripts/Test-WindowsRelease.ps1) 验证证书、版本、三个 Windows 文件、Defender 结果和校验清单。比较签名前后的主程序，除 PE 校验和及证书信息外，程序字节必须一致。任何告警均停止分发。
3. 发布时再次扫描，核对 GitHub 草稿、正式标签、目标提交、公开附件和 Latest 状态。从扫描过的安装包中提取同一份 `windeck.exe`，用 Auto 分块并签发，快进更新独立分支 `quietshift-updates`。分支中只有签名清单和内容分块。禁止强推、覆盖同版本或删除旧块。
4. 以 `Public signed manifest verified` 和客户端实际切换确认生效。清单地址固定为 `https://raw.githubusercontent.com/Hukerr/windeck/quietshift-updates/latest.qsu`。GitHub 的缓存和客户端自己的检查间隔会影响接收时间。网络异常时检查已上传附件和分支，再以完全相同的工作目录和版本重试，切勿重新签署同一版本的不同内容。

## 验收与复测

[验证记录](quietshift-validation.md) 分列 v0.2.8 到 v0.2.9 的公网自动更新、异常回退和早期本地隔离测试。正式构建运行 `pnpm tauri build --bundles nsis` 和 `pnpm tauri build --no-bundle`。本地未签名程序用于检查打包结果。离线开发测试使用独立密钥及 `quietshift-local`。请勿将本地测试功能加入发布工作流。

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
