# QuietShift 接入验证记录

本轮于 2026-12-28 在 Windows x64 完成。应用改动位于 WinDeck 正式开发工作树。没有创建公开发布、写入 GitHub 分支或机密，也没有替换正在使用的 WinDeck。操作界面和进程均来自 WinDeck 本身。详见[接入、发布与回退](quietshift.md)。

## 验收范围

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

耗时取该轮进程日志的时间差，不含下载、用户继续输入的等待时间或后续 10 秒观察期。瞬时焦点、显卡和多屏行为仍可能随环境变化。没有在真实凭据下执行提权、清理或卸载，也未进行真实远程发版。单机结果不代表所有 Windows 环境或未来版本。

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

Svelte 诊断零错误、零警告。Node 54 项通过。Rust 277 项通过、13 项默认忽略，零失败。PowerShell 检查脚本、工作流静态检查、Vite 和两个桌面构建均通过。

### 本地未签名的 0.2.7 构建

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| `WinDeck-0.2.7-x64-setup.exe` | 4131381 | `a3587daafffe5fe0a67fafd7dd4c068edbd10496c6cebefb2ca6ebc27f551ff9` |
| 安装包内 `windeck.exe` | 11854336 | `1379dca1f9201db94a425122f7de91f22677639dfdf6b461ee8dc10a3546e973` |
| `WinDeck-0.2.7-x64-portable.exe` | 11854336 | `73323dbe281cae0964c054821750f58276038eb7c4f76fde4491cd9bed02a732` |

将两份文件的副本放入空目录并按表中名称命名，执行 `pwsh -NoProfile -File ./scripts/Test-WindowsRelease.ps1 -Directory <目录> -WriteManifest`。本次 Defender 引擎 1.1.26110.10、情报 1.467.208.0 对三个文件均未检出威胁，日志和哈希复核通过。两个程序均为 x64，内嵌 61 份 JS、CSS 和 WebP 与 `dist/assets` 一致，未发现本地验收驱动标识或密钥。结果只覆盖该次扫描。生产签名会改变摘要，线上须重新核对签名后的实际文件并生成扫描凭据。

### 复测两个实际 WinDeck 版本

使用普通权限、可见且未锁定的 Windows 桌面。下面的检查会打开测试窗口、操作真实搜索框、产生测试数据和启动后台进程。应用目录、WebView2 数据、私钥和测试源均在独立临时目录。测试功能只在 `quietshift-local` 构建时编入，测试中缩短到两秒轮询。正式构建不读取该目录或环境变量。

本地基线 `quietshift/acceptance-026` 对应 `80ba239`。它与 `f0f3abc` 的产品代码仅相差六处版本信息以及命令面板搜索入口和英文翻译。以下命令用 Git 只读导出已记录的旧版本并在当前开发树构建第二版，不切换工作树。若该本地引用不可用，可从两次保存的源代码修订中取得对应版本。每轮使用新的测试目录。

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = node tests/quietshift-acceptance.cjs init
$env:WINDECK_LOCAL_CONFIG = Join-Path $root 'lab/quietshift.auto.json'
$old = Join-Path $root 'source-026'
git archive -o "$root/base.zip" quietshift/acceptance-026
Expand-Archive -LiteralPath "$root/base.zip" -DestinationPath $old
Push-Location $old
try {
  pnpm install --frozen-lockfile
  pnpm build
  cargo build --manifest-path src-tauri/Cargo.toml --locked --features tauri/custom-protocol,quietshift-local --bin windeck
  Copy-Item src-tauri/target/debug/windeck.exe "$root/lab/windeck.exe"
} finally {
  Pop-Location
}
pnpm build
cargo build --manifest-path src-tauri/Cargo.toml --locked --features tauri/custom-protocol,quietshift-local --bin windeck
Copy-Item src-tauri/target/debug/windeck.exe "$root/next/windeck.exe"
Remove-Item Env:WINDECK_LOCAL_CONFIG
node tests/quietshift-acceptance.cjs exercise $root
node tests/quietshift-git.cjs v0.2.6 "$root/lab/windeck.exe" v0.2.7 "$root/next/windeck.exe"
```

`init` 生成一次性验收密钥，和正式公钥不同。`exercise` 调用 `release()` 构造本地签名源，让 WinDeck 自行发现，不直接调用切换命令。它断言 PID、搜索结果、选区、滚动、窗口、托盘、确认记录、程序字节和离线冷启动。`quietshift-git.cjs` 使用另一个内存密钥，只允许本机文件传输。脚本不会签发到正式仓库。确认隔离进程已退出后可清理该轮临时目录。

本次验收 A 的 SHA-256 为 `91c04287bba8b091598f7726af1db172c49d6d2751122bd231716f922aa9be1a`，B 为 `a7ae28e6f6902954424de9c7ae00167ee70a44953e90a03591d3a342e99fd487`，B 的本地签名清单为 `df779dd380e4293c05b260d75b159cd8bbab2f266ae47885835dad53aa8d2d50`。每次新密钥和编译路径都会影响验收产物摘要。

## 尚待实网核验

- 生产环境的 SignPath、受保护扫描机、`quietshift-production` 和分发分支权限配置。
- 真实正式 Release 的两个触发顺序、对应制品和凭据、安全环境中的签发以及 GitHub Raw 缓存可见性。
- 在其他普通用户电脑上，从首个受信 Windows 签名版自动接收到更高版本并观察实际 PID、业务状态和离线冷启动。
