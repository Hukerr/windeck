> [!WARNING]
> **旧版安全提醒**　Microsoft Defender 曾在复测中隔离 v0.1.34 安装包内的 `windeck.exe`。请勿安装该版本或恢复已隔离文件。[查看检测记录与处理方法](./SECURITY.md#defender-report)

<div align="center">

<a href="https://github.com/Hukerr/windeck/releases/latest">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/hero-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/hero-light.svg" />
    <img src="./docs/assets/hero-dark.svg" alt="WinDeck — The Native Command Deck for Windows 11" width="100%" />
  </picture>
</a>

<br /><br />

<p>
  <a href="https://github.com/Hukerr/windeck/releases/latest"><img src="https://img.shields.io/github/v/release/Hukerr/windeck?style=flat-square&label=RELEASE&color=0071e3&labelColor=0f1624" alt="Latest Release" /></a>
  <img src="https://img.shields.io/badge/WIN11-x64-16a34a?style=flat-square&labelColor=0f1624" alt="Windows 11 x64" />
  <img src="https://img.shields.io/badge/RUST-TAURI%20v2-d97706?style=flat-square&labelColor=0f1624" alt="Tauri v2 + Rust" />
  <img src="https://img.shields.io/badge/UI-SVELTE%205-6d5dfc?style=flat-square&labelColor=0f1624" alt="Svelte 5" />
  <img src="https://img.shields.io/badge/TRAY-~0.95%20MB-0ea5e9?style=flat-square&labelColor=0f1624" alt="Tray ~0.95 MB" />
  <img src="https://img.shields.io/badge/TESTS-262%20Rust%20%2B%2046%20Node-22c55e?style=flat-square&labelColor=0f1624" alt="262 Rust and 46 Node.js tests passed" />
  <a href="./LICENSE"><img src="https://img.shields.io/badge/LICENSE-MIT-3b82f6?style=flat-square&labelColor=0f1624" alt="MIT License" /></a>
  <a href="https://github.com/Hukerr/windeck/releases"><img src="https://img.shields.io/github/downloads/Hukerr/windeck/total?style=flat-square&label=DOWNLOADS&color=475569&labelColor=0f1624" alt="Total Downloads" /></a>
</p>

<p>
  <strong>🌐 语言 / Language：</strong>
  <strong>简体中文</strong>
  &nbsp;&nbsp;|&nbsp;&nbsp;
  <a href="./README.en.md">English</a>
</p>

<p>
  <strong>
    <a href="#下载与快速上手">立即下载</a>
    &nbsp;&nbsp;·&nbsp;&nbsp;
    <a href="#界面实拍与核心场景">界面实拍</a>
    &nbsp;&nbsp;·&nbsp;&nbsp;
    <a href="#核心亮点">核心亮点</a>
    &nbsp;&nbsp;·&nbsp;&nbsp;
    <a href="#实测性能">实测性能</a>
    &nbsp;&nbsp;·&nbsp;&nbsp;
    <a href="#14-大模块全景">全部模块</a>
    &nbsp;&nbsp;·&nbsp;&nbsp;
    <a href="#安全架构与边界">安全架构</a>
    &nbsp;&nbsp;·&nbsp;&nbsp;
    <a href="#从源码构建">从源码构建</a>
  </strong>
</p>

</div>

<br />

> **把秩序还给 Windows 11。**  
> 将分散在「设置、控制面板、任务管理器、服务、计划任务、注册表、设备管理器与命令行」中的高频控制与守护能力，收束进一块 **原生 Win32 驱动、液态玻璃质感、托盘仅 `~0.95 MB`、本地操作记录与可撤销项** 的本地控制中心。

<br />

<div align="center">
  <a href="#界面实拍与核心场景">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/screenshots/overview-dark.png" />
      <source media="(prefers-color-scheme: light)" srcset="./docs/assets/screenshots/overview-light.png" />
      <img src="./docs/assets/screenshots/overview-dark.png" alt="WinDeck 总览与场景 — 12 列 Bento 仪表盘与自定义组件" width="100%" />
    </picture>
  </a>
  <p><sub><strong>WinDeck v0.2.0 · 首页工作台</strong>　截图使用示例设备数据，跟随 GitHub 深浅色主题切换。首页可自定义组件与区块顺序，保留深空暮蓝、烟熏钛金、暖夜曜石三种暗色调。</sub></p>
</div>

**从首页开始**　常用操作可直达网络测速、缓存清理、显示与声音、应用管理和右键菜单。如果之前调整过区块顺序或隐藏过区块，新增入口会排在末尾。打开「自定义」可移动或隐藏它。

按 **Ctrl + K** 输入“网慢”“C 盘满了”或“右键太多”，回车打开对应工具。缓存默认不选中，确认前可以逐项核对。右键菜单只统计 WinDeck 有记录且可以恢复的项目。

**四季与节日**　首页、侧栏、卡片、日历、桌面悬浮球和像素天气按电脑的本地日期换装。3 至 5 月为春季、6 至 8 月为夏季、9 至 11 月为秋季、12 至次年 2 月为冬季。30 个节日与四季共用 17 种图案。节日当天优先显示节日装扮，连休和调休不延长装饰。软件设置 → 界面模式与外观主题 → 季节装扮可选「四季与节日」「仅四季」或「关闭」。

![上海的四季和不同城市的节日像素天气](./docs/assets/screenshots/seasonal-weather.png)

第一行是上海同一时刻的四季，第二行依次是圣诞节、春节、中秋节和端午节。图中使用示例预报。装扮在本机绘制，不额外联网。天气数据与日出日落仍跟随所选城市。
桌面悬浮球只改变玻璃底色。仅从托盘启动或连续 32 天没有打开主窗口和天气窗时，它先使用季节色。打开任一窗口后，悬浮球会同步节日色。

---

## 界面实拍与核心场景

### 梯子 / 代理分软件实时流量统计与历史排行

不再盲猜“到底是谁偷偷跑掉了几十 GB 节点流量”。原生挂载 **Windows Kernel-Network ETW** + 内置 **离线 APNIC 中国 IPv4/IPv6 分流表**（并支持对接本机 **Clash / Mihomo / sing-box API** 细化到节点链路），自动剔除代理内核双计，按小时 / 天 / 月持久写入本地 SQLite，支持日/月配额提醒与 CSV 导出。

<div align="center">
  <img src="./docs/assets/screenshots/proxy-traffic.png" alt="WinDeck 梯子/代理分软件实时流量统计与历史排行" width="100%" />
</div>

<br />

### 智能 CPU 防卡顿守护（ProBalance）与卡顿真凶诊断

全核编译 Rust / C++ 或转码视频时鼠标动不了？纯 Rust 后台按 **进程名分组** 精准捕获 `24× rustc.exe` 等高并发集群，自动降权 / 开启 `EcoQoS` 并 **预留前 N 个高速核心给桌面与鼠标**，回落或退出时按 `create_time` 防 PID 复用安全还原；另支持单次 `NtQuerySystemInformation(5)` **免提权透视 PPL `MsMpEng.exe` 与 `Memory Compression`**。

<div align="center">
  <img src="./docs/assets/screenshots/cpu-guard.png" alt="WinDeck 智能 CPU 防卡顿守护 ProBalance 与实时曲线" width="100%" />
</div>

<br />

### 更多高频实战场景

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="./docs/assets/screenshots/wireless-battery.png">
        <img src="./docs/assets/screenshots/wireless-battery.png" alt="蓝牙与 2.4G 多品牌无线外设电量中心" width="100%" />
      </a>
      <p><strong>🔋 蓝牙 &amp; 2.4G 无线外设电量（免装全家桶）</strong><br />
      <sub>原生 CfgMgr32 + 14 种只读 HID 协议自动识别罗技 HID++、雷蛇、华硕 ROG OMNI、赛睿、HyperX、海盗船、迈从、Xbox XInput、Switch 与 BLE 设备；支持热插拔自动刷新、低电量气泡提醒与鼠标休眠缓存。</sub></p>
    </td>
    <td width="50%" valign="top">
      <a href="./docs/assets/screenshots/display-layout.png">
        <img src="./docs/assets/screenshots/display-layout.png" alt="多屏 CCD 2D 拓扑图与布局存档切换" width="100%" />
      </a>
      <p><strong>🖥️ 多屏 CCD 拓扑存档 &amp; 单应用音频路由</strong><br />
      <sub>等比例 2D 多屏布局图 + 原生大号屏幕编号浮层；按硬件路径精准保存/切换多屏存档（带 <strong>15 秒防黑屏自动还原</strong>），同页集成并行 DDC/CI 硬件亮度与 WASAPI 单软件独立音频输出路由。</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="./docs/assets/screenshots/memory-floatball.png">
        <img src="./docs/assets/screenshots/memory-floatball.png" alt="连续内存守护与纯 Rust 原生毛玻璃桌面悬浮球" width="100%" />
      </a>
      <p><strong>🧠 连续内存守护 &amp; 纯 Rust 桌面悬浮球</strong><br />
      <sub>实时内存曲线 + 防抖冷却静默深度释放（高提交防换页提醒）。内置 <code>PER_MONITOR_AWARE_V2</code> 纯 Rust Win32 分层毛玻璃胶囊 / 发光圆球，关闭主窗口彻底销毁 WebView2 后依然轻量驻留桌面。</sub></p>
    </td>
    <td width="50%" valign="top">
      <a href="./docs/assets/screenshots/ping-monitor.png">
        <img src="./docs/assets/screenshots/ping-monitor.png" alt="原生 ICMP 连续 Ping 与逐跳路由抖动图" width="100%" />
      </a>
      <p><strong>📈 原生 ICMP 连续 Ping 与逐跳路由抖动图</strong><br />
      <sub>零子进程调用 <code>IcmpSendEcho</code> 实时绘制延迟曲线、均值虚线与红柱丢包标线；一键发起逐跳 Traceroute，一眼定位是路由器、运营商骨干网还是跨境出口在抖动或丢包。</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="./docs/assets/screenshots/tweaks-26h2.png">
        <img src="./docs/assets/screenshots/tweaks-26h2.png" alt="Win11 26H2 双引擎经典右键菜单与系统偏好" width="100%" />
      </a>
      <p><strong>🖱️ Win11 26H2 双引擎经典右键 &amp; 系统修复</strong><br />
      <sub>完整兼容 Win11 21H2–26H2（Build 26300+）双右键引擎，一键找回经典完整右键与固定「在终端中打开」，兼顾 26H2 原生菜单微调、DISM / SFC 修复与安全无闪烁资源管理器刷新。</sub></p>
    </td>
    <td width="50%" valign="top">
      <a href="./docs/assets/screenshots/cursor-guard.png">
        <img src="./docs/assets/screenshots/cursor-guard.png" alt="ClipCursor 鼠标锁定抓凶与全局急救解锁" width="100%" />
      </a>
      <p><strong>🎯 鼠标锁定抓凶与全局热键急救 (<code>ClipCursor</code>)</strong><br />
      <sub>专治鼠标突然被隐形窗口框死在屏幕中间的怪病：后台自动捕捉锁定坐标与嫌疑窗口，虚拟桌面红框回放定位真凶，支持自动解锁与全局紧急热键 <code>Ctrl+Alt+Shift+U</code> 秒级释放。</sub></p>
    </td>
  </tr>
</table>

<details>
<summary><strong>🎨 对比深空暮蓝和晴昼浅色首页</strong></summary>

<br />

<table>
  <tr>
    <td width="50%" align="center">
      <img src="./docs/assets/screenshots/overview-dark.png" alt="WinDeck 液态玻璃深色模式 Dusk" width="100%" />
      <sub><strong>Dark · 深空暮蓝 (Dusk)</strong> · 另含 <code>Titanium</code> / <code>Warm</code> 调性</sub>
    </td>
    <td width="50%" align="center">
      <img src="./docs/assets/screenshots/overview-light.png" alt="WinDeck 液态玻璃浅色模式 Light" width="100%" />
      <sub><strong>Light · 晴昼毛玻璃</strong> · 支持跟随 Windows 系统深浅色</sub>
    </td>
  </tr>
</table>

</details>

---

## 核心亮点

<table>
  <tr>
    <td width="33.3%" valign="top">
      <h4>🪶 极轻托盘驻留</h4>
      <p>关闭主窗口默认<strong>彻底销毁 WebView2</strong> 并回收 SQLite 页缓存，纯 Rust 后台常驻仅 <code>~0.95 MB WS</code>；所有后台守护关闭时均 <code>Condvar</code> 挂起零轮询。</p>
    </td>
    <td width="33.3%" valign="top">
      <h4>⚡ 零 PowerShell 快路径</h4>
      <p>综合体检全面迁移至原生 Win32 / COM / NT API，子进程内存直降 <strong><code>-99.6%</code></strong>，前 5 项非缓存体检提速 <strong><code>11.3×</code></strong>，8 类长任务切页进托盘不中断。</p>
    </td>
    <td width="33.3%" valign="top">
      <h4>🧩 可定制 Bento 首页</h4>
      <p>提供 13 类自定义卡片（梯子流量、外设电量、绿色工具直启、鼠标守护、磁盘空间、便签等），支持拖拽排序、宽窄切换、双模式（简单/专业）与 <code>Ctrl+K</code> 全局直达。</p>
    </td>
  </tr>
  <tr>
    <td width="33.3%" valign="top">
      <h4>🌐 双通道隔离 IP 监控</h4>
      <p>国内直连（CN）与海外/代理出口（Global）严格隔离探测、<strong>零跨区回退</strong>；原生识别物理有线/Wi-Fi 与 <code>TUN</code> 覆盖层，联动悬浮球实时展示出口变化。</p>
    </td>
    <td width="33.3%" valign="top">
      <h4>🔁 本地审计与撤销</h4>
      <p>系统操作记录保存在本机 SQLite 数据库。可以撤销的项目提供恢复入口，清理缓存等不可撤销操作需要先确认。</p>
    </td>
    <td width="33.3%" valign="top">
      <h4>🔄 静默克制的自更新</h4>
      <p>每 24 小时至 7 天检查一次官方 GitHub Releases，v0.2.0 默认仅提醒。需要后台预下载时，请在软件设置中重新开启。安装前会核对更新来源、版本、文件格式和 SHA-256，下载后仍需确认安装。</p>
      <p>从 v0.1.33 起，普通权限下的安装版支持原地更新。手动打开安装包时显示简体中文向导。从 v0.1.32 或更早的安装版首次升级时，旧更新器仍可能打开一次向导。</p>
      <p>若 v0.2.1 或 v0.2.2 反复提示“以普通权限重新打开”，在「软件设置 → 版本与一键更新」中点击「打开文件夹」，确认文件名中的版本是 0.2.3 或更高。若仍是旧包，请从下方下载区获取最新版。然后从托盘退出 WinDeck。安装版双击已校验的 <code>…-setup.exe</code>。便携版将已校验的 <code>…-portable.exe</code> 复制到原程序目录，替换旧程序并保留原文件名。无需关闭 UAC 或更改脚本策略。</p>
      <p>从 v0.2.3 起，若当前账号可以切换，管理员模式下会提供「切换到普通权限」选项。切换后确认安装即可。如果无法切换，选择「定位更新包并退出 WinDeck」，按页面提示手动完成更新。</p>
    </td>
  </tr>
</table>

---

## 实测性能

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/benchmark-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/benchmark-light.svg" />
    <img src="./docs/assets/benchmark-dark.svg" alt="WinDeck Native Win32/COM Measured Benchmark" width="100%" />
  </picture>
</div>

<details>
<summary><strong>查看分项实测明细（Win11 Pro 26300 · Core Ultra 9 285K）</strong></summary>

| 指标 | 旧版 PowerShell 并发 | WinDeck 原生 Win32 / COM | 变化幅度 |
| --- | ---: | ---: | ---: |
| 体检并发子进程数 | `6`（5× `powershell.exe` + `pnputil`） | **`1`**（仅 `pnputil.exe`） | `-83.3%` |
| 子进程峰值工作集 (`WorkingSet`) | `364.8 MB` | **`5.4 MB`** | **`-98.5%`** |
| 子进程峰值私有内存 (`PrivateRAM`) | `306.4 MB` | **`1.2 MB`** | **`-99.6%`** |
| 含宿主进程总峰值内存 | `364.8 MB WS / 306.4 MB Priv` | **`27.3 MB WS / 6.3 MB Priv`** | **`-92.5% / -97.9%`** |
| 前 5 项非缓存体检耗时 | `2,519 ms` | **`223 ms`** | **`~11.3×`** |
| 完整 6 项热缓存体检耗时 | — | **`282–293 ms`** | 还原点 `0ms` · 磁盘 `1ms` · 驱动 `75ms` · 崩溃 `75ms` |
| 活跃驱动注册表枚举校验 | `44` 项 (`1,625–1,986 ms`) | **`45` 项 (`~1–2 ms`)** | `OnlyWmi(0)` 零漏判，更保守 |
| 关闭窗口后纯 Rust 托盘常驻 | — | **`~0.95 MB WS / ~2.46 MB Priv`** | 零子进程 · 默认 `0 Hz` 轮询 |

> 注：以上基于 Debug 未优化构建实测；冷 NTFS 页面缓存下的首次全量应用缓存遍历受物理磁盘 I/O 制约（约 `5.2–6.8 s`），前 5 项仍会在 `0–263 ms` 内流式呈现。

</details>

---

## 14 大模块全景

全应用划分为 **14 个按需懒加载路由（70+ 真实可用子功能）**，任意页面按 `Ctrl + K` 即可模糊搜索秒达。

| 分组 | 模块 | 核心能力摘要 |
| --- | --- | --- |
| **核心控制** | **总览与场景** | 12 列 Bento 实时仪表盘、**13 类自定义首页组件与绿色工具直启**、4 大守护开关、场景方案一键切换、一键综合体检 |
| | **开机自启动** | 7 大来源聚合（注册表 / 启动目录 / 计划任务 / MSIX & UWP）、`StartupApproved` 同步、软禁用回滚、延迟/管理员自启 |
| | **电源与休眠唤醒** | 电源方案与卓越性能解锁、AC 超时 / 休眠 / 快速启动、单设备唤醒防误触、临时防休眠（咖啡因）、Win11 **EcoQoS** |
| | **定时开关机与唤醒** | 倒计时电源动作、一键直进 UEFI BIOS、周期托管任务（进程白名单顺延）、S3/S4 定时唤醒、**NTP 校时与延迟探测** |
| **系统管理** | **服务与计划任务** | 原生 SCM 服务枚举、微软核心服务硬锁隔离、启动类型切换快照回滚、第三方驻留更新任务集中管理 |
| | **网络与远程连接** | **Codex 断联诊断**、**梯子/代理分软件实时流量统计与 SQLite 排行**、**双通道 IP 监控**、**4 路并发宽带测速**、**ICMP 连续 Ping / Traceroute**、DNS 测速、Hosts 分组、Wi-Fi 密码、端口查杀、RDP & WOL |
| | **显示、声音与自检** | 2D 多屏分布图、屏幕编号浮层、**CCD 布局存档（15s 防黑屏）**、DDC/CI 硬件亮度、WASAPI **单应用混音与输出路由**、**蓝牙/2.4G 外设电量**、坏点/键盘测试 |
| | **软件、驱动与组件** | 默认浏览器选择、WinGet 批量升级 / 搜索安装 / JSON 装机迁移、**Win11 预装 UWP 分级精简**、DriverStore 旧驱动清理与一键备份、运行库检测 |
| **进阶调优** | **硬件、磁盘与清理** | **CPU 防卡顿守护 & 卡顿真凶诊断**、**Cargo 并发核数**、**连续内存守护 & 桌面悬浮球**、免管理员 NVMe SMART IOCTL & TRIM、大文件分析、缓存清理 |
| | **实用工具箱** | 文件占用解锁（File Locksmith）、窗口置顶/透明/无边框/穿透、**鼠标锁定抓凶与解锁 (`ClipCursor` + 全局热键)**、**屏幕取色器 / 字体预览 / 剪贴板急救**、外部绿色工具收录 |
| | **系统偏好与修复** | **Win10 经典右键菜单（兼容 21H2–26H2 双引擎）与 26H2 原生菜单微调**、右键固定「在终端中打开」、**DISM / SFC / WinSxS 修复**、环境变量 & PATH 去重、WSL2 `.wslconfig` |
| | **安全与更新策略** | **可疑链接与文件云端查验（`urlscan.io` + `VirusTotal` 双云端防偷 IP 与实拍截图 / 文件指纹查毒）**、UAC 等级、暂停更新与防重启、**Defender 防护状态和排除项只读查看**、AI / Copilot / Recall / 广告去噪、流氓证书拦截 |
| **安全底座** | **审计、回滚与蓝屏** | SQLite WAL 本地操作记录与**可撤销项恢复**、系统还原点创建、**BSOD Minidump 与事件日志中文停机码解读** |
| | **软件设置** | **中 / EN 双语即时切换（默认中文，含托盘）**、Liquid Glass 主题与 DWM 透底材质、关窗销毁 WebView2 策略、UAC 短时授权窗（60–1800s）、更新提醒与可选后台预下载、配置备份导入 |

---

## 像素天气与置顶悬浮窗

![像素天气离线示例，依次为晨钓、晴天划船、雨中蓑衣、桥上撑伞、晚霞和夜灯](./docs/assets/screenshots/pixel-weather.png)

在 **首页工作台 → 自定义 → 实时组件** 中添加 **像素天气**，然后点击 **完成编辑**。

**自动定位与城市风景（v0.1.34 起）**

- 首次使用 WinDeck 时，首页会显示一次天气推荐。选择 **添加并自动定位** 即可查看所在城市的天气，也可 **离线添加** 或关闭推荐。升级不会覆盖已有城市。已添加天气的用户可以点击左上角的城市名，选择 **重新定位城市**。
- 每次点击定位，WinDeck 会向 IPIP 查询一次公网 IP 所在城市，无法确认时再尝试 IP.SB。代理、VPN 或运营商出口可能让结果偏到别处，可以手动选城。定位失败时已有城市不变，新卡片显示离线示例。
- 本地收录 725 个地点。上海的东方明珠、泰安的南天门、重庆的洪崖洞等 55 座城市有专属地标。其余地点按地区和坐标组合 13 种地貌与建筑风格。画面跟随城市、时间和天气变化，属于像素画创作。

![城市像素画，模拟天气下的上海、泰安、重庆、北京、桂林和敦煌](./docs/assets/screenshots/weather-cities.png)

**卡片与悬浮窗**

- **拖出置顶**　按住湖景往外拖，或点击画面左下的图钉，即可把天气窗放在其他应用上方。拖动湖景可以换位置。主窗口收到托盘后，天气窗仍会显示。
- **收起与恢复**　点击天气窗左下角的 × 只收起浮窗，首页卡片和城市设置都会保留。退出 WinDeck 时如果天气窗仍然打开，下次启动会恢复它的位置。
- **机械翻牌时钟（v0.1.34 起）**　首页和置顶天气窗每分钟只翻动发生变化的数字，冒号每秒闪动一次。点击时间可选「自动」（跟随 Windows 短时间格式）、「24 小时」或「12 小时」。选择保存在本机，两个窗口同步。开启系统「减少动态效果」后，数字直接更新，冒号的明暗变化也会减弱。
- **时间与预报**　像素时钟、星期、公历和农历跟随电脑本地时间。下方预报条使用城市当地时间。悬停预览，点击或拖动固定小时，左右方向键逐时切换，按 Esc 返回当前时段。
- **像素日历（v0.1.32 起）**　在首页天气卡或置顶天气窗中，点击公历日期、星期或下方农历即可打开日历。点击日期可查节日、放假和调休，切到「年历」可选月份，按 Esc 关闭。日历和时钟都使用电脑本地日期，切换城市或拖动预报条不会改变它们。

**日出日落与湖畔场景**（v0.1.30 起）

- 预报条左侧是日出，右侧是日落，均为所选城市当天的当地时间。实时湖景每分钟更新。日出前天空渐亮，日落后还有余晖，阴雨天云层会遮住太阳。缺少有效的日出日落时刻时，组件按天气服务的昼夜标识绘制，隐藏两侧时间。
- 晴天可能遇到划船或垂钓的人，雨天可以留意船夫的斗笠和蓑衣，或是栈桥上的伞。在离线示例里依次查看 **07:00、12:00、14:00、16:00** 就能看到这几种场景。细节随城市、日期、时段和天气变化，切回同一时段时会保留。

**湖景动画**（v0.1.31 起）

- 默认跟随 Windows 的「动画效果」。如果系统关闭了动画，点湖景右下角的 **▶ 播放动画** 即可单独开启天气动画。小卡片只显示图标。再次点击可暂停，首页和悬浮窗共用本机的选择。
- 阴天没有人或船活动时，湖面仍有轻微水波。窗口最小化或湖景滚出屏幕后会暂停，回到画面时自动恢复之前的状态。

**城市切换与当前天气**（v0.1.29 起）

- 点击左上角 **选择城市**。输入“泰安”“山东省泰安市”或 `taian`，可以直接选择 **泰安 · 山东 · 中国**。输入时在本地匹配，点击 **搜索** 可联网查找更多地点。遇到同名地点请核对地区。
- 点击 **添加城市** 或城市名，最多保存 8 个常用城市。用湖景右下角的左右箭头切换，点击序号或城市名可直接选取、移除城市或刷新天气。首页卡片和悬浮窗共用这份列表和选中项。
- 从 v0.1.30 起，**当前** 显示城市当地时刻。Open-Meteo 旁标注模型估算时间，小卡片可悬停在来源上查看。大号数字为气温，**体感** 单独显示。悬停在大号数字上可看小数。可见时通常每 15 分钟刷新，缺少有效当前数据时标为 **预报**，断网保留的当日预报会标注缓存。模型估算可能与附近气象站的实测值有偏差。
- 离线添加时不会查询位置或天气。点击 **搜索** 会向 Open-Meteo 发送关键词，查看天气时只发送所选城市的坐标。组件不读取设备定位，不在天气配置中保存公网 IP。选择 **清除城市，使用示例** 可以停止天气请求。

本地城市索引按 [2025 年行政区划代码](https://github.com/yescallop/areacodes/blob/master/data/2025.txt)（CC0）核对，采用 [Wikidata](https://www.wikidata.org/wiki/Wikidata:Licensing) 的城市名与坐标（CC0），淮安坐标来自 [GeoNames](https://www.geonames.org/1797873/) 经 [Open-Meteo](https://open-meteo.com/en/licence) 提供。

气温和天气来自 [Open-Meteo](https://open-meteo.com/)（[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)），温度取整为摄氏度，湖景根据预报绘制。免费接口适用于非商业用途，详见[服务条款](https://open-meteo.com/en/terms)。

## 磁盘空间与缓存清理（v0.2.1 起）

在 **性能与清理 → 磁盘空间与缓存清理** 选择要查看的本地固定磁盘。也可以按 **Ctrl + K** 搜索「空间都去哪了」或「哪些能删」。

1. **先找大头。** 点击「只读分析整盘」，按用途、目录或大文件查看占用。展开分类可查看主要位置和具体建议。游戏库可以通过游戏平台迁移，个人文件先备份，已安装的软件请通过应用管理卸载。分析页只提供定位和进一步分析。
2. **再看能清多少。** 「优先清理」列出影响较小的缓存和日志。「先看影响」列出可能引起重新下载、首次运行卡顿或丢失恢复文件的项目。「建议保留」只展示占用。三组只覆盖已识别的位置，不能用合计值推算整个磁盘可释放的空间。
3. **最后核对清单。** 默认不勾选。关闭相关应用，查看各项说明和目录，确认后会永久删除所列目录内可处理的内容。回收站仅针对当前磁盘，需单独确认。清理前后请对照可用空间。

从 v0.2.2 起，扫描时可以查看已用时间和当前占用最大的五个类别，排名随进度更新。点击「停止并查看」可保留已扫描部分的结果。Windows 确认所选卷没有寻道开销时，WinDeck 会按需并行读取目录，最多使用六个预读线程。机械硬盘或类型未知的卷保持顺序读取。

整盘分析只在本机读取目录和文件元数据。Windows 支持时按分配大小统计，并在同一卷内按文件 ID 排除重复硬链接。分类根据路径、项目标志文件和扩展名推断。权限、链接、云端占位、统计上限和扫描期间的文件变化都可能影响结果。清理范围采用独立的内置规则，分类结果不会授权删除。

## 应用清理与卸载（v0.1.32 起）

打开 **应用与隐私 → 应用清理与卸载**，或运行 `windeck.exe --open software:cleanup`。

- **应用清理**　展开应用查看已识别的缓存或日志目录。关闭相关应用，勾选要清理的项目，点击「预览清理」核对路径，再确认删除。大小为估算值，实际结果会列出清理量和跳过的项目数。微信仅列运行日志。
- **应用卸载**　可按名称、发布者或版本搜索桌面应用，按大小、安装日期或名称排序。确认后 WinGet 会调用选中应用的卸载程序。受保护的组件不可在此卸载。找不到 WinGet 或无法精确匹配时，可打开 Windows「已安装的应用」。预装应用有单独的管理入口。

清理和卸载需要分别确认。两项操作都有本机审计记录，均无法由 WinDeck 撤销。部分卸载程序会删除应用数据，请提前备份。

## 选择默认浏览器

打开 **应用与隐私 → 默认浏览器**，也可以运行 `windeck.exe --open software:browser`。选择目标浏览器，在 Windows 设置中点击「设为默认值」。返回 WinDeck 后，页面会自动读取 HTTP 和 HTTPS 的实际关联。如果两个协议使用不同的浏览器，页面会分别显示。列表中找不到目标浏览器时，可点击「所有默认应用」在 Windows 中查找。

## 排查提交内存耗尽

打开 **性能与清理 → 内存监控、泄漏诊断与释放**，或运行 `windeck.exe --open hardware:memory`。页面顶部显示已提交量、Windows 当前提交上限、剩余额度和开机峰值。物理内存占用率较低时，系统也可能接近提交上限。

- **提交内存守护默认关闭**。可先点「即时查看进程」，单次查询不保存。开启后，WinDeck 在托盘运行时也会记录，完全退出后停止。该开关不启用自启动或物理内存自动释放，不结束进程，不调整分页文件。
- **预警设置**可调整关注、警告、危险、紧急四级阈值，默认为 75%、85%、95%、98%。每秒检查系统提交量，平时每 15 秒保存进程快照，警告时每 3 秒，危险及以上每秒一次。升级时立即采样，警告及以上可发 Windows 通知。剩余额度很少或增长很快时会提前预警。
- **进程排行与增长**按私有提交量列出前 12 个进程和前 6 个同名程序合计。实时展开可查看 PID 和启动时间。WinDeck 以低完整性级别运行时，Windows 会限制可见进程范围，排名和 CSV 会标明这一限制。连续采样满 5 或 30 分钟后显示增量，5 分钟增长至少 512 MiB 或 30 分钟至少 2 GiB 且多个时段持续上升时标记线索。新开标签页、启动子进程也可能导致增长。请结合实际操作判断。
- **历史快照与导出**按本地时间回看并导出 CSV。数据保存在 `%LOCALAPPDATA%\WinDeck\memory-history.db`，普通快照最多保留 7 天，异常快照最多 30 天、200 条。数据库上限 192 MiB，空间不足时优先淘汰旧的普通快照。仅记录进程名、PID、启动时间和内存指标，不保存网页、窗口标题或命令行。清空历史不会删除已导出的文件。
- **综合体检和崩溃日志**即使未开启守护也能读取 Windows 资源耗尽事件。1003 和 2004 可确认耗尽，1008 表示诊断失败。关联记录合并展示。可点击「查看故障前快照」核对时间和进程增长。缺失的历史排名无法事后补录。

## 安全架构与边界

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/architecture-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/architecture-light.svg" />
    <img src="./docs/assets/architecture-dark.svg" alt="WinDeck 4-Layer Security and Rollback Architecture" width="100%" />
  </picture>
</div>

<br />

- **零监听端口 & 透明可控外联**：无内嵌后台 HTTP 服务；`ip_guard` / `proxy_traffic` / `cpu_guard` 等守护均默认关闭且 `Condvar` 零轮询挂起；低频更新仅在打开主窗口时按冷却查询官方 GitHub Releases（可一键设为仅检查或关闭）；全部外网请求严格锁定 HTTPS-443 域名白名单，Clash/sing-box 控制器仅允许回环地址（`127.0.0.1` / `localhost` / `::1`）。
- **操作权限**　系统变更通过有类型约束的命令和操作列表分发，审计记录保存在本机 SQLite 数据库中。
- **按需 UAC 短时提权通道**：无头 `--elevated-worker` + 受 SDDL / 父 PID 校验 / 一次性焚毁令牌 / 常量时间比较（`subtle`）保护的本地命名管道，后台守护**绝不静默弹 UAC**。
- **多层只读与硬锁保护**：关键内核进程、微软核心服务、活动驱动、系统核心 UWP、微信/QQ 聊天记录、Ollama / LM Studio 模型权重、WSL `.vhdx` 虚拟磁盘均设防误删硬锁。

**v0.2.0 的更新与防护**　更新器拒绝 v0.1.34 和已记录的三个文件哈希。应用内更新需使用普通用户权限，并遵循 Windows 脚本策略。Defender 面板仅供查看，不会增删排除项。主动扫描可能触发系统隔离。

<details>
<summary><strong>克制清单 — WinDeck 明确不做的事</strong></summary>

- ❌ 不集成存在内核漏洞风险的 `WinRing0` 驱动
- ❌ 不做“自动清理注册表垃圾”与制造焦虑的虚假体检跑分
- ❌ 不注入 Explorer 外壳 Hook、不捆绑推广或遥测埋点
- ❌ 不堆砌与系统控制无关的本地 AI 游乐场、音视频转码、FPS 浮层、云端跑分、虚拟局域网、硬件伪造或 ISO 制作器

</details>

---

## 下载与快速上手

[下载 WinDeck v0.2.3](https://github.com/Hukerr/windeck/releases/tag/v0.2.3)（Windows 11 x64，使用系统内置 WebView2）。

| 文件 | 用途 | 大小 |
| --- | --- | ---: |
| [`WinDeck-0.2.3-x64-setup.exe`](https://github.com/Hukerr/windeck/releases/download/v0.2.3/WinDeck-0.2.3-x64-setup.exe) | 标准安装包，含卸载项与快捷方式 | `3.68 MiB` |
| [`WinDeck-0.2.3-x64-portable.exe`](https://github.com/Hukerr/windeck/releases/download/v0.2.3/WinDeck-0.2.3-x64-portable.exe) | 单文件便携版，无需安装 | `10.68 MiB` |
| [`SHA256SUMS.txt`](https://github.com/Hukerr/windeck/releases/download/v0.2.3/SHA256SUMS.txt) | 两份下载文件的 SHA-256 校验清单 | `191 B` |

> v0.2.3 未签名，SmartScreen 可能提示发布者未知。SHA-256 一致仅说明文件与清单匹配。若 Windows 报告威胁，请停止安装，保留隔离状态，并查看「Windows 安全中心 → 病毒和威胁防护 → 保护历史记录」。[查看处理方法](./SECURITY.md#defender-report)

### 命令行快捷启动与深链

```powershell
# 启动后直接驻留纯 Rust 托盘（不创建 WebView2 窗口）
windeck.exe --minimized

# 深链直达任意模块或子标签（支持在「实用工具箱」一键生成桌面快捷方式）
windeck.exe --open network:traffic   # 直达梯子 / 代理分软件流量统计与排行
windeck.exe --open network:codex     # 直达 Codex 断联诊断与近 24 小时重试记录
windeck.exe --open hardware:cpu      # 直达 CPU 防卡顿与卡顿诊断
windeck.exe --open hardware:memory   # 直达连续内存守护与桌面悬浮球
windeck.exe --open display:bluetooth # 直达蓝牙 / 2.4G 外设电量与低电量提醒
windeck.exe --open network:ping      # 直达连续 Ping 与路由抖动图
windeck.exe --open toolbox:cursor    # 直达鼠标锁定抓凶与解锁
windeck.exe --open toolbox:utils     # 直达屏幕取色器与字体预览
windeck.exe --open security:inspector # 直达可疑链接与文件云端查验（防偷 IP / 判毒）
windeck.exe --open security:defender  # 查看 Defender 防护状态
```

> 数据目录位于 `%LOCALAPPDATA%\WinDeck\windeck.db`（SQLite WAL 模式；首次启动自动无损兼容迁移旧版 `%LOCALAPPDATA%\PCControl\pc_control.db`）。

---

## 从源码构建

**环境要求**：Windows 11 x64 · Node.js 20+ & `pnpm` · Rust `1.82+`（MSVC 工具链，当前使用 `1.93.1`）· WebView2 Runtime（Win11 自带）

```bash
# 1. 安装前端依赖
pnpm install --frozen-lockfile

# 2. 启动热重载桌面开发模式
pnpm tauri dev

# 3. 检查和测试（下面的 Node.js 测试需使用 Node.js 22.13 或更高版本）
pnpm check
pnpm build
node --experimental-strip-types --test tests/defender-verdict.test.mjs tests/command-search.test.mjs tests/storage.test.mjs tests/weather.test.mjs
cargo test --manifest-path src-tauri/Cargo.toml

# 4. 打包 Release 单文件可执行程序 / NSIS 安装包
pnpm tauri build --no-bundle
pnpm tauri build --bundles nsis
```

#### WinDeck 任务栏图标变成白纸

先从托盘完全退出 WinDeck，再从安装目录或便携版所在目录直接运行程序。如果程序图标正常，只有桌面快捷方式显示白纸，请检查它的目标路径。桌面目录的低完整性标记也可能使 Windows 忽略快捷方式的图标。可以先从开始菜单启动，保留其他程序的权限设置。

从 v0.1.33 起，主窗口使用程序内嵌图标，置顶天气窗不会单独占用任务栏。若多个程序的图标或缩略图都异常，可在「系统健康一键修复」中选择「重建图标与缩略图缓存」。确认前请先完成文件复制或移动。操作会重启当前会话的桌面资源管理器，并检查桌面和任务栏是否都已恢复。

#### 本地构建提示数据库只读

如果 EXE 从输出目录继承了 Windows 的[低完整性标记](https://learn.microsoft.com/zh-cn/windows/win32/secauthz/mandatory-integrity-control)，进程就无法写入普通用户目录中的数据库。可在项目根目录用 PowerShell 将构建输出放到普通用户目录，保留原数据库及其日志文件。

```powershell
$env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'WinDeck-Build\target'
pnpm tauri build --no-bundle
```

新版位于 `%LOCALAPPDATA%\WinDeck-Build\target\release\windeck.exe`。此设置仅对当前 PowerShell 会话及其子进程生效。

> 💡 **多核开发小贴士**：可在 `%USERPROFILE%\.cargo\config.toml`（或在 WinDeck 的 `CPU 防卡顿` 页一键配置）设置 `[build] jobs = <核心数-4>`，编译期间预留核心给桌面与鼠标。

<details>
<summary><strong>技术栈与项目目录总览</strong></summary>

- **桌面壳 & 原生后端**：Tauri v2 · Rust (Edition 2021) · `windows = "0.58"` · `rusqlite = "0.32"` (bundled WAL) · `parking_lot` · `subtle`
- **前端界面**：Svelte 5 (`Runes`) · TypeScript `5.8` · Vite 8 · Tailwind CSS v4 · `lucide-svelte`

```text
src/                              # Svelte 5 前端（按路由动态 import() 拆分）
├── App.svelte                    # 懒加载壳层、顶部跨页实时任务条、Ctrl+K 监听
├── app.css                       # Liquid Glass (Dark/Light/3 暗色调) 样式系统
├── components/                   # WinDeckLogo / Topbar / Sidebar / CommandPalette / ToastHost
│   └── panels/                   # ProxyTraffic / CpuGuard / Bluetooth / Ping / Cursor / FloatBall …
├── lib/                          # types.ts / api.ts / cache.ts / catalog.ts / widgets.ts / stores/
└── views/                        # 14 个按需拆分主视图
src-tauri/src/
├── main.rs                       # 最先拦截 --elevated-worker，无头模式零 WebView2 初始化
├── lib.rs                        # Tauri 入口、单实例深链转发、160 个 IPC 命令与 20 路事件桥接
├── tray.rs                       # 纯 Rust 托盘菜单、精简 WebView2 参数、关窗销毁与退出还原
├── elevation/                    # 按需 UAC 提权通道（SDDL + 父 PID + 焚毁令牌 + 常量时间校验）
└── core/                         # 零 tauri::* 依赖的纯 Rust 核心层
    ├── engine.rs / store.rs      # 统一 ActionEngine 与 SQLite WAL 快照/审计/流量历史存储
    ├── actions/                  # 94 项白名单 ActionHandler 注册表
    ├── proxy_traffic.rs / cn_ip.rs # Kernel-Network ETW + 离线 APNIC 分流 + Clash API 流量统计
    ├── cpu_guard.rs              # ProBalance CPU 防卡顿守护、NtQuerySystemInformation 诊断、Cargo 核数
    ├── cursor_guard.rs           # ClipCursor 鼠标锁定抓凶、RegisterHotKey 急救热键与潜伏窗口快查
    ├── bluetooth.rs              # CfgMgr32 蓝牙/BLE 电量、WM_DEVICECHANGE 热插拔与低电提醒守护
    ├── wireless_hid.rs / _vendors.rs # 14 种只读 2.4G/USB 无线外设电量协议引擎
    ├── ping_trace.rs             # iphlpapi 原生 ICMP 连续 Ping 与逐跳 Traceroute
    ├── quick_tools.rs            # PMv2 屏幕取色器、GDI 系统字体预览与剪贴板急救
    ├── commit_guard/               # 提交内存预警、进程增长与历史快照
    ├── mem_guard.rs / float_ball.rs # 连续内存守护 + 纯 Rust 分层毛玻璃桌面悬浮球
    ├── ip_guard.rs               # 双通道隔离公网 IP 监控（零跨区回退 + GBK 解码）
    ├── display_ccd.rs            # CCD 多屏拓扑引擎与 15s 防黑屏自动还原
    ├── specs.rs                  # 单飞 HealthCheckRunner + 45s 预热快照 + WMI COM 还原点
    ├── link_inspector.rs         # urlscan.io + VirusTotal 双云端查验、离线防偷 IP、DPAPI 密钥与只读文件体检
    └── hardware.rs / software.rs / startup.rs / power.rs / tweaks.rs / sys_repair.rs / security.rs …
docs/assets/                      # 深/浅色自适应 SVG 横幅、性能图、架构图与 10 张实拍截图
```

</details>

---

## 开源协议与代码签名政策（Code Signing Policy）

- **开源协议**：本项目以 [**MIT License**](./LICENSE) 完全开源，不含闭源专有代码、广告推广、遥测埋点或高危内核驱动（完整安全与隐私承诺见 [SECURITY.md](./SECURITY.md)）。
- **代码签名政策**：
  - 本版为未签名的 Windows x64 构建。项目保留 [SignPath](https://signpath.io/) 签名流程，需通过审批并配置凭证后才能启用。
  - **项目角色与审核人（Committers / Reviewers / Approvers）**：[@Hukerr](https://github.com/Hukerr)
  - [Windows 构建流程](https://github.com/Hukerr/windeck/actions/runs/51728540703)在 GitHub 托管的 Windows 环境中打包。发布前分别对安装包、其中的主程序和便携版运行 Defender 检查。[查看检查记录](./SECURITY.md#release-checks-and-safeguards-in-v020)

---

<div align="center">

<br />

<img src="./docs/assets/logo.svg" alt="WinDeck" width="42" height="42" />

<p><sub><strong>WINDECK</strong> — Engineered with Rust, native Win32 &amp; restraint.<br />如果这个工具帮你的 Windows 11 更干净、更顺手，欢迎点一颗 ⭐ Star 支持。</sub></p>

</div>
