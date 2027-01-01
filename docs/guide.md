# WinDeck 使用与构建指南

[English](./guide.en.md) · [功能介绍](../README.md) · [最新发布](https://github.com/Hukerr/windeck/releases/latest)

[下载与更新](#下载与更新) · [串流](#串流) · [磁盘清理](#磁盘空间与缓存清理) · [天气与日历](#像素天气与日历) · [应用管理](#应用清理与卸载) · [安全与隐私](#安全与隐私) · [排错](#使用技巧与排错) · [构建](#从源码构建)

## 下载与更新

[**WinDeck v0.2.16**](https://github.com/Hukerr/windeck/releases/tag/v0.2.16) 适用于 **Windows 11 x64**，需要 WebView2 运行时。首次使用建议下载 **安装版**。升级时请沿用已有的安装版或便携版。

| 下载 | 适用场景 | 大小 |
| --- | --- | ---: |
| [`WinDeck-0.2.16-x64-setup.exe`](https://github.com/Hukerr/windeck/releases/download/v0.2.16/WinDeck-0.2.16-x64-setup.exe) | 标准安装包，含卸载项与快捷方式 | `31.17 MiB` |
| [`WinDeck-0.2.16-x64-portable.exe`](https://github.com/Hukerr/windeck/releases/download/v0.2.16/WinDeck-0.2.16-x64-portable.exe) | 单文件便携版，无需安装 | `11.97 MiB` |
| [`SHA256SUMS.txt`](https://github.com/Hukerr/windeck/releases/download/v0.2.16/SHA256SUMS.txt) | 两份下载文件的 SHA-256 校验清单 | `193 B` |

> [!IMPORTANT]
> WinDeck 使用项目自签名证书。Windows 仍可能提示发布者未知，无需安装证书。若系统报告威胁，请停止安装并保留隔离，勿关闭防护或添加排除项。**请勿使用曾触发 Defender 告警的 v0.1.34。** [查看检测记录与处理方法](../SECURITY.md#defender-report) · [本版构建记录](https://github.com/Hukerr/windeck/actions/runs/53072605388) · [发布前扫描记录](../SECURITY.md#release-checks-for-v0216)

**启用 [QuietShift 无感更新](https://github.com/Hukerr/windeck/blob/v0.2.16/docs/quietshift.md)**

> **从旧安装版迁移**　v0.2.8 至 v0.2.14 开启自动更新和应用检查后，可先收到兼容更新。WinDeck 会下载并验证安装包。Windows 可能分别提示复制和安装授权。取消后仍可使用原版本，准备好时在软件设置中点 **重试更新**。原有设置和用户资料保留，无需先卸载。

> **从 v0.2.15 安装版升级**　本次自动更新会升级主程序和管理组件。Windows 请求授权时，确认后即可继续。取消后可在软件设置中点 **重试更新**。请在 WinDeck 窗口中查看当前版本。快捷方式仍指向原启动器，如需一并更新启动器，请完全退出 WinDeck 后运行上方的安装包。

1. v0.2.7 及更早版本先用原更新器升级一次，或下载上表中对应的文件。
2. 以普通用户身份打开 WinDeck，选择一次 **启用自动更新**。也可以按 `Ctrl+K` 搜索 `QuietShift`，在软件设置中打开 **自动更新**。如果之前关过更新检查，请先恢复检查。
3. 在托盘运行时也会检查。下载并验证完成后，WinDeck 会等你输入结束、任务完成再切换。普通应用更新无需手动重启。新版未通过初期运行检查时，会自动恢复之前可用的版本。

在 **软件设置 → 正式版检查间隔** 可以选择 1、5、15、30 分钟，1、3、4、5、6、8、12、24 小时，3 天、7 天或关闭。新用户默认 15 分钟，老用户保留原来的间隔和开关。修改后立即重新计时，无需重启。关闭间隔会停止新的 WinDeck 自动检查，已开始的更新仍会完成。关闭 **自动更新** 总开关会同时暂停应用和 SDK。以管理员身份运行时沿用原更新方式。

**使用分钟选项** 需要带新版启动器的签名安装包，便携用户需要替换入口程序。v0.2.11 及更早版本的启动器只支持整小时。旧启动器仅收到应用更新后，设置页会提示如何升级。

**QuietShift SDK 独立更新**　启用自动更新后，安装版会以普通用户权限验证并运行 QuietShift 官方签名的兼容正式版。即使 WinDeck 没有发版，SDK 也能更新。便携用户可以在设置中选择 **安装完整版本并保留设置** 继续自动更新，也可以保留便携模式，手动替换文件。

**从 v0.2.8 或 v0.2.9 提前升级**

这两个版本最短每 24 小时检查一次。关闭再开启自动更新不会提前检查。如需立即升级，请保存工作，从托盘完全退出 WinDeck，运行上方安装包。新版安装在 `C:\Program Files\WinDeck`，保留原有用户资料。继续使用便携版时，手动替换原文件。

<details>
<summary><strong>更新时反复提示「请先退出 WinDeck，以普通权限重新打开后再更新」</strong></summary>

1. 在 **软件设置 → 版本与一键更新** 查看已下载的文件。v0.2.3 起，如果显示 **切换到普通权限**，点击后在重新打开的页面确认安装即可，已验证的包可以复用。
2. 如果仍无法自动安装，选 **定位更新包并退出 WinDeck**。在 v0.2.1 或 v0.2.2 中，先点 **打开文件夹**，再从系统托盘退出 WinDeck。若文件夹里只有更早的更新包，请下载上表中的对应文件。
3. **安装版**双击安装包，按向导操作。**便携版**将新文件复制到原目录，替换旧程序并保留原文件名。如果目录不可写，请联系管理员或将便携版放在有写入权限的目录。

使用原更新器时，自动检查默认只提醒。后台预下载需要单独开启，下载结束后仍由你确认安装。请保留现有 Windows 安全策略。

</details>

<details>
<summary>如何校验下载文件</summary>

把程序和 `SHA256SUMS.txt` 下载到同一文件夹，在该目录打开 PowerShell。以安装版为例，核对命令输出与清单中同名文件的 SHA-256 是否一致。

```powershell
Get-FileHash .\WinDeck-0.2.16-x64-setup.exe -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

如果两者不同，请勿运行该文件，回到正式发布页重新下载。哈希一致仅说明文件与清单匹配。[发布安全检查](../SECURITY.md#defender-report)

</details>

## 串流

打开 **网络与流量 → 串流**。让电脑和 Steam Deck 接入同一个家庭网络，电脑可以接网线。选择 **开启串流**，阅读安装说明并确认 Windows 授权。检测到已有 Sunshine 时，按提示启动服务或登录原管理账户。检测到 Apollo 时会保留现有环境。

如果提示需要更新管理组件，请打开软件设置完成更新。之前取消过 Windows 授权时可点 **重试更新**。也可以从系统托盘完全退出 WinDeck，运行上方安装包。迁移完成后，开启串流仍需单独确认。

在掌机 LinDeck 中选这台电脑并发起配对，在 WinDeck 点击 **配对新设备**，输入掌机显示的四位码。只允许你信任的设备。回到掌机选 **Desktop** 或 **Steam Big Picture**。再次连接无需重复配对。服务可以随 Windows 启动，关闭 WinDeck 也能继续使用。

如果找不到电脑，先点 **检测并修复**。手柄支持可在 **高级设置** 单独选择。安装、更新、已有配置、驱动许可与限制见[串流说明](https://github.com/Hukerr/windeck/blob/v0.2.16/docs/streaming.md)。

## 磁盘空间与缓存清理

**先看谁占空间，再决定清什么。** 在下方示例中，游戏库占了 155 GB，优先清理项合计约 4.4 GB。想腾出几十 GB，可以先检查游戏库，备份存档后通过游戏平台迁移游戏。

| 空间去向 · 按用途查看 | 清理建议 · 逐项核对影响 |
| --- | --- |
| [![磁盘占用报告示例](./assets/screenshots/space.png)](./assets/screenshots/space.png) | [![缓存清理建议示例](./assets/screenshots/cleanup.png)](./assets/screenshots/cleanup.png) |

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

![像素天气示例，上海四季与不同城市的节日装扮](./assets/screenshots/seasonal-weather.png)

- **选城市**　点击城市名，输入「泰安」「山东省泰安市」或 `taian`。最多保留 8 个地点，通过箭头切换。首页和悬浮窗共用城市列表。
- **看预报**　拖动 24 小时预报条，湖景会跟着城市的日出、日落和天气变化。按 Esc 回到当前时刻。右下角可以单独播放或暂停动画。
- **看日历**　点击公历日期、星期或农历打开月历、年历，查看节日和 2025–2027 年中国大陆放假调休安排。点击翻牌时钟可切换跟随系统、24 小时和 12 小时制。时钟和日历使用电脑本地时间，预报条使用所选城市时间。
- **换装扮**　进入 **软件设置 → 季节装扮**，可选「四季与节日」「仅四季」或「关闭」。春夏秋冬分别从 3 月、6 月、9 月、12 月开始。节日当天的装扮会同步到侧栏、卡片、日历、悬浮球和天气。

<details>
<summary>城市风景、定位方式与天气数据来源</summary>

本地索引收录 725 个地点。55 座城市有专属地标，其他地点结合 13 种地域风格生成景观。下图是模拟天气下的上海、泰安、重庆、北京、桂林和敦煌。

![城市像素风景](./assets/screenshots/weather-cities.png)

只有选择定位时，WinDeck 才向 IPIP 请求一次公网 IP 所在城市，必要时再查 IP.SB。代理或 VPN 可能影响结果，可手动改选。输入地名时先在本地匹配，提交在线搜索才发送关键词。选择城市后按该城市坐标请求天气，正常情况下每 15 分钟刷新。模型估算与附近观测站可能存在差异。清空城市或移除组件可停止天气请求。

本地城市索引按 [2025 年行政区划代码](https://github.com/yescallop/areacodes/blob/master/data/2025.txt)（CC0）核对，采用 [Wikidata](https://www.wikidata.org/wiki/Wikidata:Licensing) 的城市名与坐标（CC0），淮安坐标来自 [GeoNames](https://www.geonames.org/1797873/) 经 [Open-Meteo](https://open-meteo.com/en/licence) 提供。

气温和天气来自 [Open-Meteo](https://open-meteo.com/)（[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)），温度取整为摄氏度，湖景根据预报绘制。免费接口适用于非商业用途，详见[服务条款](https://open-meteo.com/en/terms)。

</details>

<details>
<summary>可选组件 · 米家（实验功能）</summary>

米家默认不显示。在「首页工作台 → 自定义 → 实时组件」找到「米家」，点「添加 → 完成」。在卡片上点「扫码连接米家」。在手机米家 App 里点「＋ → 扫一扫」，核对后确认登录。已有有效登录时可以直接查看设备。仅支持中国大陆地区，使用非公开米家云接口。登录权限可能涵盖账号下的其他设备，请勿分享二维码。

- 在卡片里点 **全部设备**，可搜索名称、型号或房间，筛选共享、在线或离线设备。账号下的自有设备、单独共享和共享家庭会合并去重。房间信息以米家返回的内容为准。目录上限为 512 台，最多补查 8 个家庭。页面提示加载不全时，请稍后刷新并核对手机上的共享权限。
- 在「全部设备」里点设备右上角的星标，即可**收藏到卡片**。最多收藏 64 台，首页最多显示 4 台。没有收藏时，组件会从设备列表选取。
- **查看通用面板**时，WinDeck 按需从 `miot-spec.org` 获取公开的 MIoT 型号规格，在本次会话中缓存。WinDeck 只向该站点查询公开产品类型，不向它发送设备编号、房间、账号或登录凭据。温度范围、步长、档位等按机型显示。每次只预览一项更改，点「确认发送」后才会向米家提交。
- **可调范围**取决于设备和权限。部分灯具、风扇、空调、加湿器、净化器和音箱可控制常用功能。空调只在制冷、除湿或送风时开放调节，音箱静音仅作用于扬声器。通用面板不提供加热、解锁、插座通断、麦克风控制或启动清扫。其他设备可能只显示读数或基础信息。离线、只读、状态不完整或安全限制会阻止相应操作。部分蓝牙设备仍需网关。
- **专属面板**支持部分米家智能电热水瓶 5L 和智投洗 Pro 滚筒 10kg 型号。点卡片可查看水温、保温设定、洗衣进度和耗材。首次连接只读取状态。
- **洗衣机设置**。在「洗涤方案」点「全部 26 种」选程序，再选温度、漂洗次数和脱水转速。关机时可预选，关闭面板会清除未应用的选择。开机后，先确认切换程序，等洗衣机返回新预设，再核对并应用其他改动。「更多设置」提供浸泡、洗涤时长、蒸汽除菌等选项。「智能投放」提供自动投放开关和用量。实际可用的组合取决于当前程序、固件、共享权限和安全保护。
- **操作前确认**。每次确认后会重新查询设备状态。应用设置不会自动启动洗衣。若回读的设置不一致，请稍后刷新。加热或开始洗衣前需额外检查现场安全。收到「结果未知」提示时，先在设备或米家 App 上核实，避免重复操作。WinDeck 不提供远程出水或解锁。
- **桌面提醒**可在卡片右上角的「管理米家连接」里开启。本次运行期间，WinDeck 会在托盘继续查询洗衣完成、加热结束、耗材不足和可读取的设备故障。提醒取决于相邻读数，可能延迟或漏报。
- **登录与收藏**默认只在本次运行有效。支持登录交接的版本之间无感更新时，登录和收藏会跟随当前会话。完全退出后，临时登录会清除。需要重启后继续使用时，在扫码页或「管理米家连接」勾选「在此电脑上记住登录」。Windows 会为当前用户加密保存登录和收藏。取消勾选会删除保存的副本，本次运行仍可使用。
- **连接中断**时先等网络恢复，或点击「重新连接」。自动重试只读取设备。旧版本退出前未记住的登录无法找回。米家确认登录过期时需要重新扫码。要切换账号，在「管理米家连接」里点「重新扫码」。新登录会重置收藏。选择「断开连接」会清除本机登录和收藏。移除卡片会停止提醒。重新添加后可继续使用有效的登录和收藏。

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
- Defender 面板只读。主动请求扫描时，Windows 可以按系统策略隔离文件。详见[安全与隐私政策](../SECURITY.md)和[漏洞报告方式](../SECURITY.md#reporting-a-vulnerability)。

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

WinDeck 使用 Tauri 2、Rust、Svelte 5 和 SQLite。下列命令检出与下载包对应的 [v0.2.16 源码](https://github.com/Hukerr/windeck/tree/v0.2.16)。默认分支的程序代码可能落后于正式版。

建议使用 Windows 11 x64、Git、Node.js 24.5 以上的 24.x 版本、pnpm 10、Rust stable MSVC 和 PowerShell 7.3 以上版本。按 [Tauri 的 Windows 环境说明](https://v2.tauri.app/start/prerequisites/#windows) 安装 C++ 构建工具、Windows SDK 和 WebView2。

```powershell
git clone --depth 1 --branch v0.2.16 https://github.com/Hukerr/windeck.git
cd windeck
pnpm install --frozen-lockfile
pnpm tauri dev
```

退出开发模式后，运行发布流程使用的检查。

```powershell
pnpm check
pnpm build
node scripts/quietshift-build.cjs prepare
node --experimental-strip-types --test tests/defender-verdict.test.mjs tests/update-action.test.mjs tests/command-search.test.mjs tests/storage.test.mjs tests/weather.test.mjs tests/hmcl-environment.test.mjs tests/quietshift-release.test.mjs tests/quietshift-state.test.mjs tests/quietshift-sdk.test.mjs tests/quietshift-components.test.mjs tests/quietshift-tools.test.mjs tests/streaming.test.mjs tests/mirror.test.mjs
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib
pwsh -NoProfile -File ./tests/windows-release.test.ps1
pwsh -NoProfile -File ./tests/streaming-firewall.test.ps1
```

常规构建会自动选择已验证的兼容版 QuietShift 工具，Rust 模块和启动模板使用同一版本。详见[构建与发布说明](https://github.com/Hukerr/windeck/blob/v0.2.16/docs/quietshift.md)。打包 NSIS 时会自动准备 Node.js 24.24.0 和桥接文件。离线构建可用 `WINDECK_NODE_ZIP` 指向官方 Windows x64 ZIP。

单文件程序和 NSIS 安装包分别用以下命令构建，按需选一条。

```powershell
pnpm tauri build --no-bundle
pnpm tauri build --bundles nsis --ci
```

构建结果位于 `src-tauri/target/release/`，安装包在其 `bundle/nsis/` 子目录。分发前请阅读 [Windows 发布检查](../SECURITY.md#windows-release-checks)。

<details>
<summary>本地构建提示数据库只读</summary>

如果 EXE 从输出目录继承了 Windows 的[低完整性标记](https://learn.microsoft.com/zh-cn/windows/win32/secauthz/mandatory-integrity-control)，进程就无法写入普通用户目录中的数据库。可在项目根目录用 PowerShell 将构建输出放到普通用户目录，保留原数据库及其日志文件。

```powershell
$env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'WinDeck-Build\target'
pnpm tauri build --no-bundle
```

新版位于 `%LOCALAPPDATA%\WinDeck-Build\target\release\windeck.exe`。此设置仅对当前 PowerShell 会话及其子进程生效。

</details>

代码采用 [MIT 许可证](../LICENSE)。欢迎通过 [Issues](https://github.com/Hukerr/windeck/issues) 提交可复现的问题，截图前请遮挡设备名称、IP 和个人路径。
