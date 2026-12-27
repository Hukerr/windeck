<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/hero-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/hero-light.svg">
    <img src="./docs/assets/hero-dark.svg" alt="WinDeck · Windows 11 x64" width="100%">
  </picture>
  <p>
    <strong>简体中文</strong> &nbsp;·&nbsp; <a href="./README.en.md">English</a>
    &nbsp;│&nbsp; <a href="https://github.com/Hukerr/windeck/releases/latest">最新发布</a>
    &nbsp;·&nbsp; <a href="#功能速览">功能速览</a>
    &nbsp;·&nbsp; <a href="#磁盘空间与缓存清理">磁盘清理</a>
    &nbsp;·&nbsp; <a href="#像素天气与日历">像素天气</a>
    &nbsp;·&nbsp; <a href="#从源码构建">从源码构建</a>
    &nbsp;·&nbsp; <a href="./LICENSE">MIT</a>
  </p>
</div>

# WinDeck · Windows 11 系统控制中心

在一个工作台里看 CPU 和内存、查磁盘占用、测网速、切换音频设备。按 **Ctrl + K** 输入「C 盘满了」「网慢」或「没声音」，就能打开对应工具。可以把常用操作放到首页，把像素天气留在桌面。

## 下载与更新

[**WinDeck v0.2.3**](https://github.com/Hukerr/windeck/releases/tag/v0.2.3) 适用于 **Windows 11 x64**，需要 WebView2 运行时。首次使用建议下载 **安装版**。升级时请沿用已有的安装版或便携版。

| 下载 | 适用场景 | 大小 |
| --- | --- | ---: |
| [`WinDeck-0.2.3-x64-setup.exe`](https://github.com/Hukerr/windeck/releases/download/v0.2.3/WinDeck-0.2.3-x64-setup.exe) | 标准安装包，含卸载项与快捷方式 | `3.68 MiB` |
| [`WinDeck-0.2.3-x64-portable.exe`](https://github.com/Hukerr/windeck/releases/download/v0.2.3/WinDeck-0.2.3-x64-portable.exe) | 单文件便携版，无需安装 | `10.68 MiB` |
| [`SHA256SUMS.txt`](https://github.com/Hukerr/windeck/releases/download/v0.2.3/SHA256SUMS.txt) | 两份下载文件的 SHA-256 校验清单 | `191 B` |

> [!IMPORTANT]
> v0.2.3 的 Windows 程序未签名，SmartScreen 可能提示发布者未知。若系统报告威胁，请停止安装并保留隔离，勿关闭防护或添加排除项。**请勿使用曾触发 Defender 告警的 v0.1.34。** [查看检测记录与处理方法](./SECURITY.md#defender-report)

<details>
<summary><strong>更新时反复提示「请先退出 WinDeck，以普通权限重新打开后再更新」</strong></summary>

1. 在 **软件设置 → 版本与一键更新** 查看已下载的文件。v0.2.3 起，如果显示 **切换到普通权限**，点击后在重新打开的页面确认安装即可，已验证的包可以复用。
2. 如果仍无法自动安装，选 **定位更新包并退出 WinDeck**。在 v0.2.1 或 v0.2.2 中，先点 **打开文件夹**，再从系统托盘退出 WinDeck。若文件夹里只有更早的更新包，请下载上表中的对应文件。
3. **安装版**双击安装包，按向导操作。**便携版**将新文件复制到原目录，替换旧程序并保留原文件名。如果目录不可写，请联系管理员或将便携版放在有写入权限的目录。

自动检查默认只提醒。后台预下载需要单独开启，下载结束后仍由你确认安装。请保留现有 Windows 安全策略。

</details>

<details>
<summary>如何校验下载文件</summary>

把程序和 `SHA256SUMS.txt` 下载到同一文件夹，在该目录打开 PowerShell。以安装版为例，核对命令输出与清单中同名文件的 SHA-256 是否一致。

```powershell
Get-FileHash .\WinDeck-0.2.3-x64-setup.exe -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

如果两者不同，请勿运行该文件，回到正式发布页重新下载。哈希一致仅说明文件与清单匹配。[本版构建记录](https://github.com/Hukerr/windeck/actions/runs/51774828839) · [发布前扫描记录](./SECURITY.md#release-checks-for-v023)

</details>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/screenshots/overview-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="./docs/assets/screenshots/overview-light.png">
  <img src="./docs/assets/screenshots/overview-dark.png" alt="WinDeck 首页工作台，包含常用操作、实时曲线、后台守护和工作场景" width="100%">
</picture>

首页工作台使用示例数据 · [深色](./docs/assets/screenshots/overview-dark.png) / [浅色](./docs/assets/screenshots/overview-light.png)

## 功能速览

通过 **首页工作台 → 自定义** 调整区块顺序、添加组件。工作场景可以一起切换电源方案和休眠设置，临时防休眠会在退出时恢复。

| 想做什么 | 在哪里找 |
| --- | --- |
| 找出占空间的文件，判断哪些缓存值得清 | **性能与清理** → [空间占用与大文件分析](#磁盘空间与缓存清理)、磁盘空间与缓存清理 |
| 排查卡顿和内存不足 | **性能与清理** → CPU 防卡顿守护、内存监控、开机自启动、硬盘健康 |
| 查哪个应用在走代理，排查网络问题 | **网络与流量** → 分软件流量统计、双通道公网 IP、宽带与 DNS 测速、连续 Ping |
| 调整多屏位置，切换默认扬声器和麦克风 | **显示与外设** → 多屏显示、亮度与声音切换、无线外设电量、屏幕与键盘检测 |
| 整理右键菜单、找出锁住鼠标的程序 | **桌面与操控** → 右键菜单管家、鼠标锁定与解锁、窗口置顶、桌面悬浮球 |
| 清理或卸载应用、更换默认浏览器 | **应用与隐私** → [应用清理与卸载](#应用清理与卸载)、默认浏览器、WinGet、Defender 防护状态 |
| 定时关机、查找占用文件的程序 | **工具与电源** → 定时计划、电源方案、文件占用解除、屏幕取色器 |
| 管理服务、环境变量或查看操作记录 | **高级与系统维护** → 服务与计划任务、PATH、WSL2、审计与回滚 |

<details>
<summary>更多功能截图（早期版本，布局以当前版本为准）</summary>

| 分应用流量 | CPU 防卡顿 |
| --- | --- |
| [![分应用流量](./docs/assets/screenshots/proxy-traffic.png)](./docs/assets/screenshots/proxy-traffic.png) | [![CPU 防卡顿](./docs/assets/screenshots/cpu-guard.png)](./docs/assets/screenshots/cpu-guard.png) |
| **无线外设电量** | **多屏布局** |
| [![无线外设电量](./docs/assets/screenshots/wireless-battery.png)](./docs/assets/screenshots/wireless-battery.png) | [![多屏布局](./docs/assets/screenshots/display-layout.png)](./docs/assets/screenshots/display-layout.png) |
| **内存与悬浮球** | **连续 Ping 与路由** |
| [![内存与悬浮球](./docs/assets/screenshots/memory-floatball.png)](./docs/assets/screenshots/memory-floatball.png) | [![连续 Ping 与路由](./docs/assets/screenshots/ping-monitor.png)](./docs/assets/screenshots/ping-monitor.png) |
| **右键菜单** | **鼠标锁定与解锁** |
| [![右键菜单](./docs/assets/screenshots/tweaks-26h2.png)](./docs/assets/screenshots/tweaks-26h2.png) | [![鼠标锁定与解锁](./docs/assets/screenshots/cursor-guard.png)](./docs/assets/screenshots/cursor-guard.png) |

</details>

## 磁盘空间与缓存清理

**先看谁占空间，再决定清什么。** 在下方示例中，游戏库占了 155 GB，优先清理项合计约 4.4 GB。想腾出几十 GB，可以先检查游戏库，备份存档后通过游戏平台迁移游戏。

| 空间去向 · 按用途查看 | 清理建议 · 逐项核对影响 |
| --- | --- |
| [![磁盘占用报告示例](./docs/assets/screenshots/space.png)](./docs/assets/screenshots/space.png) | [![缓存清理建议示例](./docs/assets/screenshots/cleanup.png)](./docs/assets/screenshots/cleanup.png) |

1. 在 **性能与清理 → 磁盘空间与缓存清理** 选择本地固定磁盘，点 **只读分析整盘**。如果已在「空间去向」页，点 **分析整盘**。扫描时会显示已用时间和当前占用最大的五类，可随时 **停止并查看** 部分结果。
2. 从 **按用途、按目录、大文件** 找到具体位置。报告只供查看。切到 **清理建议** 后，「优先清理」列出影响较小的项目，「先看影响」说明可能的后果，「建议保留」只读。
3. 默认不勾选。先关闭相关应用，再核对路径和清单。**确认后会永久删除选中的内容**，清空所选盘的回收站还需要单独确认。实际释放量可能小于估算值。

<details>
<summary>为什么扫描结果与 Windows 显示的已用空间有差异</summary>

整盘分析只在本机读取目录和文件元数据。Windows 支持时按分配大小统计，并在同一卷内按文件 ID 排除重复硬链接。分类根据路径、项目标志文件和扩展名推断。权限、链接、云端占位、统计上限和扫描期间的文件变化都可能影响结果。清理范围采用独立的内置规则，分类结果不会授权删除。

当 Windows 确认所选卷没有寻道开销时，最多使用 6 个工作线程预读目录。机械盘或特性未知的卷使用顺序读取。

</details>

## 像素天气与日历

在 **首页工作台 → 自定义 → 实时组件** 添加 **像素天气**。可以先选 **离线添加** 看湖景，或选 **添加并自动定位** 获取本地预报。拖动湖景或点击左下角的置顶按钮，天气就能独立悬浮在其他窗口上方。

![像素天气示例，上海四季与不同城市的节日装扮](./docs/assets/screenshots/seasonal-weather.png)

- **选城市**　点击城市名，输入「泰安」「山东省泰安市」或 `taian`。最多保留 8 个地点，通过箭头切换。首页和悬浮窗共用城市列表。
- **看预报**　拖动 24 小时预报条，湖景会跟着城市的日出、日落和天气变化。按 Esc 回到当前时刻。右下角可以单独播放或暂停动画。
- **看日历**　点击公历日期、星期或农历打开月历、年历，查看节日和 2025–2027 年中国大陆放假调休安排。点击翻牌时钟可切换跟随系统、24 小时和 12 小时制。时钟和日历使用电脑本地时间，预报条使用所选城市时间。
- **换装扮**　进入 **软件设置 → 季节装扮**，可选「四季与节日」「仅四季」或「关闭」。春夏秋冬分别从 3 月、6 月、9 月、12 月开始。节日当天的装扮会同步到侧栏、卡片、日历、悬浮球和天气。

<details>
<summary>城市风景、定位方式与天气数据来源</summary>

本地索引收录 725 个地点。55 座城市有专属地标，其他地点结合 13 种地域风格生成景观。下图是模拟天气下的上海、泰安、重庆、北京、桂林和敦煌。

![城市像素风景](./docs/assets/screenshots/weather-cities.png)

只有选择定位时，WinDeck 才向 IPIP 请求一次公网 IP 所在城市，必要时再查 IP.SB。代理或 VPN 可能影响结果，可手动改选。输入地名时先在本地匹配，提交在线搜索才发送关键词。选择城市后按该城市坐标请求天气，正常情况下每 15 分钟刷新。模型估算与附近观测站可能存在差异。清空城市或移除组件可停止天气请求。

本地城市索引按 [2025 年行政区划代码](https://github.com/yescallop/areacodes/blob/master/data/2025.txt)（CC0）核对，采用 [Wikidata](https://www.wikidata.org/wiki/Wikidata:Licensing) 的城市名与坐标（CC0），淮安坐标来自 [GeoNames](https://www.geonames.org/1797873/) 经 [Open-Meteo](https://open-meteo.com/en/licence) 提供。

气温和天气来自 [Open-Meteo](https://open-meteo.com/)（[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)），温度取整为摄氏度，湖景根据预报绘制。免费接口适用于非商业用途，详见[服务条款](https://open-meteo.com/en/terms)。

</details>

## 应用清理与卸载

打开 **应用与隐私 → 应用清理与卸载**，或运行 `windeck.exe --open software:cleanup`。

- **应用清理**　展开应用查看已识别的缓存或日志目录。关闭相关应用，勾选要清理的项目，点击「预览清理」核对路径，再确认删除。大小为估算值，实际结果会列出清理量和跳过的项目数。微信仅列运行日志。
- **应用卸载**　可按名称、发布者或版本搜索桌面应用，按大小、安装日期或名称排序。确认后 WinGet 会调用选中应用的卸载程序。受保护的组件不可在此卸载。找不到 WinGet 或无法精确匹配时，可打开 Windows「已安装的应用」。预装应用有单独的管理入口。

清理和卸载需要分别确认。两项操作都有本机审计记录，均无法由 WinDeck 撤销。部分卸载程序会删除应用数据，请提前备份。

### 选择默认浏览器

打开 **应用与隐私 → 默认浏览器**，也可以运行 `windeck.exe --open software:browser`。选择目标浏览器，在 Windows 设置中点击「设为默认值」。返回 WinDeck 后，页面会自动读取 HTTP 和 HTTPS 的实际关联。如果两个协议使用不同的浏览器，页面会分别显示。列表中找不到目标浏览器时，可点击「所有默认应用」在 Windows 中查找。

## 安全与隐私

- 日常使用建议以普通权限启动。需要管理员权限的操作按提示授权。应用设置和操作记录保存在本机的 `%LOCALAPPDATA%\WinDeck\windeck.db`。支持回滚的操作会保留快照，**清理和卸载无法撤销**。
- WinDeck 不收集使用统计。自动更新检查会连接 GitHub，可在软件设置中关闭。公网 IP 监控、天气和云端查验会按所选功能联网。查验文件时，VirusTotal 接收文件哈希。查验链接时，所选服务会收到网址。
- Defender 面板只读。主动请求扫描时，Windows 可以按系统策略隔离文件。详见[安全与隐私政策](./SECURITY.md)和[漏洞报告方式](./SECURITY.md#reporting-a-vulnerability)。

## 使用技巧与排错

<details>
<summary>从 PowerShell 直接打开指定工具</summary>

在程序所在目录执行。便携版请将 `windeck.exe` 换成实际文件名。以下命令依次对应启动到托盘、空间分析、内存监控、应用流量、应用清理与卸载、更新设置。

```powershell
.\windeck.exe --minimized
.\windeck.exe --open hardware:space
.\windeck.exe --open hardware:memory
.\windeck.exe --open network:traffic
.\windeck.exe --open software:cleanup
.\windeck.exe --open settings:update
```

</details>

<details>
<summary>内存占用不高，为什么 Windows 仍提示内存不足</summary>

打开 **性能与清理 → 内存监控、泄漏诊断与释放**，或运行 `windeck.exe --open hardware:memory`。页面顶部显示已提交量、Windows 当前提交上限、剩余额度和开机峰值。物理内存占用率较低时，系统也可能接近提交上限。

- **提交内存守护默认关闭**。可先点「即时查看进程」，单次查询不保存。开启后，WinDeck 在托盘运行时也会记录，完全退出后停止。该开关不启用自启动或物理内存自动释放，不结束进程，不调整分页文件。
- **预警设置**可调整关注、警告、危险、紧急四级阈值，默认为 75%、85%、95%、98%。每秒检查系统提交量，平时每 15 秒保存进程快照，警告时每 3 秒，危险及以上每秒一次。升级时立即采样，警告及以上可发 Windows 通知。剩余额度很少或增长很快时会提前预警。
- **进程排行与增长**按私有提交量列出占用最高的 12 个进程，以及合并同名进程后占用最高的 6 个程序。实时展开可查看 PID 和启动时间。WinDeck 以低完整性级别运行时，Windows 会限制可见进程范围，排名和 CSV 会标明这一限制。连续采样满 5 或 30 分钟后显示增量，5 分钟增长至少 512 MiB 或 30 分钟至少 2 GiB 且多个时段持续上升时标记线索。新开标签页、启动子进程也可能导致增长。请结合实际操作判断。
- **历史快照与导出**按本地时间回看并导出 CSV。数据保存在 `%LOCALAPPDATA%\WinDeck\memory-history.db`，普通快照最多保留 7 天，异常快照最多 30 天、200 条。数据库上限 192 MiB，空间不足时优先淘汰旧的普通快照。仅记录进程名、PID、启动时间和内存指标，不保存网页、窗口标题或命令行。清空历史不会删除已导出的文件。
- **综合体检和崩溃日志**即使未开启守护也能读取 Windows 资源耗尽事件。1003 和 2004 可确认耗尽，1008 表示诊断失败。关联记录合并展示。可点击「查看故障前快照」核对时间和进程增长。缺失的历史排名无法事后补录。

</details>

<details>
<summary>任务栏图标变成白纸</summary>

先从托盘完全退出 WinDeck，再从安装目录或便携版所在目录直接运行程序。如果程序图标正常，只有桌面快捷方式显示白纸，请检查它的目标路径。桌面目录的低完整性标记也可能使 Windows 忽略快捷方式的图标。可以先从开始菜单启动，保留其他程序的权限设置。

主窗口使用程序内嵌图标，置顶天气窗不会单独占用任务栏。若多个程序的图标或缩略图都异常，可在「系统健康一键修复」中选择「重建图标与缩略图缓存」。确认前请先完成文件复制或移动。操作会重启当前会话的桌面资源管理器，并检查桌面和任务栏是否都已恢复。

</details>

## 从源码构建

WinDeck 使用 Tauri 2、Rust、Svelte 5 和 SQLite。下列命令检出与下载包对应的 [v0.2.3 源码](https://github.com/Hukerr/windeck/tree/v0.2.3)。默认分支的程序代码可能落后于正式版。

建议使用 Windows 11 x64、Git、Node.js 22.13 或更高版本、pnpm 10、Rust stable MSVC 和 PowerShell 7.3 以上版本。按 [Tauri 的 Windows 环境说明](https://v2.tauri.app/start/prerequisites/#windows) 安装 C++ 构建工具、Windows SDK 和 WebView2。

```powershell
git clone --depth 1 --branch v0.2.3 https://github.com/Hukerr/windeck.git
cd windeck
pnpm install --frozen-lockfile
pnpm tauri dev
```

退出开发模式后，运行发布流程使用的检查。

```powershell
pnpm check
pnpm build
node --experimental-strip-types --test tests/defender-verdict.test.mjs tests/update-action.test.mjs tests/command-search.test.mjs tests/storage.test.mjs tests/weather.test.mjs tests/hmcl-environment.test.mjs
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib
pwsh -NoProfile -File ./tests/windows-release.test.ps1
```

单文件程序和 NSIS 安装包分别用以下命令构建，按需选一条。

```powershell
pnpm tauri build --no-bundle
pnpm tauri build --bundles nsis
```

构建结果位于 `src-tauri/target/release/`，安装包在其 `bundle/nsis/` 子目录。分发前请阅读 [Windows 发布检查](./SECURITY.md#windows-release-checks)。

<details>
<summary>本地构建提示数据库只读</summary>

如果 EXE 从输出目录继承了 Windows 的[低完整性标记](https://learn.microsoft.com/zh-cn/windows/win32/secauthz/mandatory-integrity-control)，进程就无法写入普通用户目录中的数据库。可在项目根目录用 PowerShell 将构建输出放到普通用户目录，保留原数据库及其日志文件。

```powershell
$env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'WinDeck-Build\target'
pnpm tauri build --no-bundle
```

新版位于 `%LOCALAPPDATA%\WinDeck-Build\target\release\windeck.exe`。此设置仅对当前 PowerShell 会话及其子进程生效。

</details>

代码采用 [MIT 许可证](./LICENSE)。欢迎通过 [Issues](https://github.com/Hukerr/windeck/issues) 提交可复现的问题，截图前请遮挡设备名称、IP 和个人路径。
