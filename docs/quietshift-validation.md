# QuietShift 接入验证记录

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
