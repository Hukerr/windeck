> [!WARNING]
> **Security notice for v0.1.34** Microsoft Defender quarantined the `windeck.exe` inside that installer during a verification scan. Do not install that version or restore quarantined files. [Detection details and guidance](./SECURITY.md#defender-report)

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
  <strong>🌐 Language / 语言：</strong>
  <a href="./README.md">简体中文</a>
  &nbsp;&nbsp;|&nbsp;&nbsp;
  <strong>English</strong>
</p>

<p>
  <strong>
    <a href="#download-and-quick-start">Download</a>
    &nbsp;&nbsp;·&nbsp;&nbsp;
    <a href="#visual-tour">Visual Tour</a>
    &nbsp;&nbsp;·&nbsp;&nbsp;
    <a href="#core-highlights">Highlights</a>
    &nbsp;&nbsp;·&nbsp;&nbsp;
    <a href="#measured-benchmarks">Benchmarks</a>
    &nbsp;&nbsp;·&nbsp;&nbsp;
    <a href="#14-modules-overview">14 Modules</a>
    &nbsp;&nbsp;·&nbsp;&nbsp;
    <a href="#security-architecture">Security</a>
    &nbsp;&nbsp;·&nbsp;&nbsp;
    <a href="#build-from-source">Build</a>
  </strong>
</p>

</div>

<br />

> **Bring order back to Windows 11.**  
> Consolidates high-frequency controls scattered across Settings, legacy Control Panel, Task Manager, Services, Task Scheduler, Registry, Device Manager, and CLI tools into one **native Win32-powered, Liquid Glass, `~0.95 MB` tray-resident, locally auditable & rollback-capable** command deck — with instant **Chinese / English** switching built into Settings and the system tray.

<br />

<div align="center">
  <a href="#visual-tour">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/screenshots/overview-en-dark.png" />
      <source media="(prefers-color-scheme: light)" srcset="./docs/assets/screenshots/overview-en-light.png" />
      <img src="./docs/assets/screenshots/overview-en-dark.png" alt="WinDeck Overview & Scenes — 12-Column Liquid Glass Bento Dashboard" width="100%" />
    </picture>
  </a>
  <p><sub><strong>WinDeck v0.2.0 · Dashboard</strong> · The screenshot uses sample device data and follows your GitHub theme. Arrange the dashboard widgets and sections to suit you. Dark mode includes Dusk, Titanium and Warm tints.</sub></p>
</div>

**Start on the dashboard** with shortcuts to speed tests, cache cleanup, display and audio, app management and the context menu. If you previously rearranged or hid sections, the new shortcuts appear at the end. Use **Customize** to move or hide them.

Press **Ctrl + K** and try “slow internet”, “disk full” or “right click”. Enter opens the matching tool. Cache cleanup starts with nothing selected and shows a list for review before deletion. The context menu counts only entries WinDeck can restore from its records.

**Seasons and holidays** follow the PC’s local date across the dashboard, sidebar, cards, calendar, floating monitor and Pixel Weather. The four seasons start in March, June, September and December. WinDeck uses 17 designs for four seasons and 30 holidays. Only actual festival dates override the season. Choose **Seasons & holidays**, **Seasons only** or **Off** in Settings under **Seasonal decorations**.

![Seasons in Shanghai and holiday scenes in Pixel Weather](./docs/assets/screenshots/seasonal-weather.png)

The first row shows Shanghai at the same hour in four seasons. The second shows Christmas, Spring Festival, Mid-Autumn Festival and Dragon Boat Festival with sample forecasts. Decorations work offline. Weather, sunrise and sunset still follow the selected city.
The floating monitor changes only its glass tint. On a tray-only start, or after 32 days with both windows closed, it uses seasonal colors until the dashboard or weather window opens.

---

## Visual Tour

### Per-App Proxy / VPN Traffic Monitor & SQLite History

Stop guessing which background app quietly burned through tens of gigabytes of proxy bandwidth. Attaches natively to **Windows Kernel-Network ETW** paired with an embedded **offline APNIC CN IPv4/IPv6 table** (plus optional loopback **Clash / Mihomo / sing-box Controller API** for per-node attribution), excludes proxy core PIDs to prevent double counting, and persists hourly/daily/monthly stats locally in SQLite with quota alerts & CSV export.

<div align="center">
  <img src="./docs/assets/screenshots/proxy-traffic.png" alt="WinDeck Per-App Proxy and VPN Traffic Monitor" width="100%" />
</div>

<br />

### Smart CPU Anti-Stutter Guard (ProBalance) & Stutter Diagnosis

Mouse freezing during all-core Rust / C++ builds or video encodes? The pure-Rust guard tracks processes **grouped by executable name** (catching clusters like `24× rustc.exe`), automatically lowers priority / enables `EcoQoS`, and **reserves the lowest N fast P-cores for desktop & cursor input**, cleanly restoring original affinity and priority on cooldown or exit (with `create_time` PID-reuse verification). Also runs single-syscall `NtQuerySystemInformation(5)` diagnosis to expose PPL-protected `MsMpEng.exe` and `Memory Compression` without UAC or PowerShell.

<div align="center">
  <img src="./docs/assets/screenshots/cpu-guard.png" alt="WinDeck Smart CPU Anti-Stutter Guard and ProBalance Curve" width="100%" />
</div>

<br />

### Everyday System Control Scenarios

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="./docs/assets/screenshots/wireless-battery.png">
        <img src="./docs/assets/screenshots/wireless-battery.png" alt="Bluetooth and 2.4G Wireless Peripheral Battery Hub" width="100%" />
      </a>
      <p><strong>🔋 Bluetooth &amp; 2.4G Wireless Peripheral Battery</strong><br />
      <sub>Zero vendor bloatware or kernel drivers: reads live battery via native CfgMgr32 + 14 read-only HID protocols (Logitech HID++, Razer, ASUS ROG OMNI, SteelSeries, HyperX, Corsair, CompX, MCHOSE, Xbox XInput, Switch &amp; BLE) with hotplug auto-refresh, low-battery alerts &amp; sleep cache.</sub></p>
    </td>
    <td width="50%" valign="top">
      <a href="./docs/assets/screenshots/display-layout.png">
        <img src="./docs/assets/screenshots/display-layout.png" alt="Multi-Monitor CCD Topology and Layout Presets" width="100%" />
      </a>
      <p><strong>🖥️ Multi-Monitor CCD Presets &amp; Per-App Audio Routing</strong><br />
      <sub>Proportional 2D monitor map + native oversized screen-number overlays; save and switch exact hardware-path layouts with a <strong>15-second anti-black-screen auto-revert</strong>, alongside parallel DDC/CI hardware brightness and WASAPI per-app audio output routing.</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="./docs/assets/screenshots/memory-floatball.png">
        <img src="./docs/assets/screenshots/memory-floatball.png" alt="Continuous Memory Guard and Pure-Rust Desktop Floating Ball" width="100%" />
      </a>
      <p><strong>🧠 Continuous Memory Guard &amp; Pure-Rust Floating Ball</strong><br />
      <sub>Live RAM curve with debounced cooldown silent release and high-commit swap warnings. Includes a <code>PER_MONITOR_AWARE_V2</code> native Win32 layered glass capsule/orb overlay that stays resident even after WebView2 is completely destroyed.</sub></p>
    </td>
    <td width="50%" valign="top">
      <a href="./docs/assets/screenshots/ping-monitor.png">
        <img src="./docs/assets/screenshots/ping-monitor.png" alt="Native ICMP Continuous Ping and Traceroute Jitter Chart" width="100%" />
      </a>
      <p><strong>📈 Native ICMP Continuous Ping &amp; Traceroute Map</strong><br />
      <sub>Zero-subprocess <code>IcmpSendEcho</code> polling draws live RTT/jitter curves with average line and red packet-loss bars; run hop-by-hop Traceroute to pinpoint whether spikes occur at your router, ISP backbone, or international hop.</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="./docs/assets/screenshots/tweaks-26h2.png">
        <img src="./docs/assets/screenshots/tweaks-26h2.png" alt="Windows 11 26H2 Dual-Engine Classic Context Menu and Tweaks" width="100%" />
      </a>
      <p><strong>🖱️ Win11 26H2 Classic Context Menu &amp; System Repair</strong><br />
      <sub>Full Win11 21H2–26H2 (Build 26300+) dual-engine classic context menu restoration, reversible HKCU "Open in Windows Terminal" pinning, native 26H2 modern menu tweaks, DISM/SFC repair, and safe non-elevated Explorer refresh.</sub></p>
    </td>
    <td width="50%" valign="top">
      <a href="./docs/assets/screenshots/cursor-guard.png">
        <img src="./docs/assets/screenshots/cursor-guard.png" alt="ClipCursor Trap Detector and Global Hotkey Unlocker" width="100%" />
      </a>
      <p><strong>🎯 Cursor Trap Detector &amp; Global Hotkey Unlocker</strong><br />
      <sub>Catches rogue windows trapping your mouse inside an invisible <code>ClipCursor</code> box, replays exact clip bounds across your multi-monitor layout, and frees your cursor automatically or via global hotkey <code>Ctrl+Alt+Shift+U</code>.</sub></p>
    </td>
  </tr>
</table>

<details>
<summary><strong>🎨 Compare the Dusk and Light dashboards</strong></summary>

<br />

<table>
  <tr>
    <td width="50%" align="center">
      <img src="./docs/assets/screenshots/overview-en-dark.png" alt="WinDeck Dark Liquid Glass Dusk Mode" width="100%" />
      <sub><strong>Dark · Dusk</strong> · Also includes <code>Titanium</code> &amp; <code>Warm</code> dark tints</sub>
    </td>
    <td width="50%" align="center">
      <img src="./docs/assets/screenshots/overview-en-light.png" alt="WinDeck Frosted Light Mode" width="100%" />
      <sub><strong>Light · Frosted Glass</strong> · Follows Windows system theme automatically</sub>
    </td>
  </tr>
</table>

</details>

---

## Core Highlights

<table>
  <tr>
    <td width="33.3%" valign="top">
      <h4>🪶 Ultra-Light Tray Residency</h4>
      <p>Closing the window <strong>destroys WebView2</strong> and shrinks SQLite page caches, leaving pure Rust at <code>~0.95 MB WS</code>; disabled guards park on a <code>Condvar</code> with zero polling.</p>
    </td>
    <td width="33.3%" valign="top">
      <h4>⚡ Zero-PowerShell Fast Paths</h4>
      <p>Health checks migrated completely to native Win32 / COM / NT APIs — cutting child RAM by <strong><code>-99.6%</code></strong> and speeding up the first 5 checks by <strong><code>11.3×</code></strong> across an 8-task background hub.</p>
    </td>
    <td width="33.3%" valign="top">
      <h4>🧩 Customizable Bento Deck</h4>
      <p>13 pin-able widget cards (Proxy Traffic, Wireless Battery, Portable Tools, Cursor Guard, Disks, Notes, etc.), drag-and-drop layout, Simple/Expert toggle, <strong>Chinese/English switch</strong>, and <code>Ctrl+K</code> palette.</p>
    </td>
  </tr>
  <tr>
    <td width="33.3%" valign="top">
      <h4>🌐 Isolated Dual-Channel IP Monitor</h4>
      <p>Strictly separates CN direct and Global/Proxy exit probes with <strong>zero cross-region fallback</strong>; natively detects physical Ethernet/Wi-Fi vs <code>TUN</code> overlays and syncs to the Floating Ball.</p>
    </td>
    <td width="33.3%" valign="top">
      <h4>🔁 Local audit history and undo</h4>
      <p>WinDeck stores action records in a local SQLite database. Reversible actions offer an undo option. Irreversible actions such as cache cleanup require confirmation.</p>
    </td>
    <td width="33.3%" valign="top">
      <h4>🔄 Quiet Self-Updater</h4>
      <p>WinDeck checks official GitHub Releases every 24 hours to 7 days. Version 0.2.0 defaults to notifications only. Re-enable background downloads in Settings if desired. The updater checks the source, version, PE headers and SHA-256 before installation. Downloading alone never installs an update.</p>
      <p>Starting with v0.1.33, installed copies running with standard privileges support in-place updates. Manually opening the installer shows a Simplified Chinese wizard. Installed versions up to v0.1.32 may still open that wizard once when upgrading.</p>
      <p>If v0.2.1 or v0.2.2 keeps asking you to reopen WinDeck as a standard user, use the folder button in Settings under updates. Check that the filename shows 0.2.3 or later. If the file is older, download the latest release below. Then quit WinDeck from the tray. For an installed copy, open the verified <code>…-setup.exe</code>. For a portable copy, replace the old executable with the verified <code>…-portable.exe</code> in its original folder and keep the old filename. Leave UAC and script policies unchanged.</p>
      <p>Starting with v0.2.3, WinDeck offers “Reopen as standard user” when your account supports it. Confirm installation after the update page reopens. Otherwise choose “Show file and quit WinDeck” and follow the manual instructions.</p>
    </td>
  </tr>
</table>

---

## Measured Benchmarks

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/benchmark-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/benchmark-light.svg" />
    <img src="./docs/assets/benchmark-dark.svg" alt="WinDeck Native Win32/COM Measured Benchmark" width="100%" />
  </picture>
</div>

<details>
<summary><strong>View Measured Breakdown (Win11 Pro 26300 · Core Ultra 9 285K)</strong></summary>

| Metric | Legacy PowerShell Fan-Out | WinDeck Native Win32 / COM | Delta |
| --- | ---: | ---: | ---: |
| Concurrent Health-Check Subprocesses | `6` (`5× powershell.exe` + `pnputil`) | **`1`** (`pnputil.exe` only) | `-83.3%` |
| Peak Subprocess Working Set (`WorkingSet`) | `364.8 MB` | **`5.4 MB`** | **`-98.5%`** |
| Peak Subprocess Private RAM (`PrivateRAM`) | `306.4 MB` | **`1.2 MB`** | **`-99.6%`** |
| Total Host + Child Peak RAM | `364.8 MB WS / 306.4 MB Priv` | **`27.3 MB WS / 6.3 MB Priv`** | **`-92.5% / -97.9%`** |
| First 5 Uncached Health Checks | `2,519 ms` | **`223 ms`** | **`~11.3×`** |
| Warm-Snapshot 6-Step Health Check | — | **`282–293 ms`** | Restore `0ms` · Disk `1ms` · Drivers `75ms` · Crash `75ms` |
| Active Driver Registry Enumeration | `44` items (`1,625–1,986 ms`) | **`45` items (`~1–2 ms`)** | `OnlyWmi(0)` conservative parity |
| Pure-Rust Tray Resident (Window Closed) | — | **`~0.95 MB WS / ~2.46 MB Priv`** | `0` child processes · `0 Hz` default idle |

> Measured on unoptimized Debug builds; cold-NTFS first-pass app cache traversal is bounded by physical disk I/O (`~5.2–6.8 s`), while the first 5 checks still stream into the UI within `0–263 ms`.

</details>

---

## 14 Modules Overview

Organized into **14 lazily-loaded routes (70+ real capabilities)** — press `Ctrl + K` anywhere to fuzzy-search in English or Chinese.

| Group | Module | Key Capabilities |
| --- | --- | --- |
| **Core Control** | **Overview & Scenes** | 12-column Bento telemetry, **13 customizable widgets & portable app launcher**, 4 guard toggles, scene profiles, one-click health check |
| | **Startup Apps** | Aggregates 7 sources (Registry / Startup folders / Task Scheduler / MSIX & UWP), `StartupApproved` sync, soft-disable rollback, delayed/admin startup |
| | **Power & Sleep** | Power plans & Ultimate Performance unlock, AC timeouts / Hibernate / Fast Startup, per-device wake control, Keep Awake, Win11 **EcoQoS** |
| | **Schedules & Wake** | Countdown power actions, reboot straight to UEFI BIOS, managed recurring tasks (process-whitelist deferral), S3/S4 timed wake, **NTP sync & probe** |
| **System Management** | **Services & Tasks** | Native SCM enumeration, hard-locked Microsoft core protection, start-mode snapshots & rollback, 3rd-party background task manager |
| | **Network & Remote** | **Codex connection diagnostics**, **per-app Proxy/VPN traffic monitor & SQLite history**, **dual-channel IP monitor**, **4-stream speed test**, **ICMP Ping / Traceroute**, DNS bench, Hosts groups, Wi-Fi passwords, port inspector, RDP & WOL |
| | **Display & Audio** | 2D multi-monitor map, native screen ID badges, **CCD presets (15s auto-revert)**, DDC/CI brightness, WASAPI **per-app mixer & output routing**, **BT/2.4G wireless battery**, pixel/keyboard tests |
| | **Software & Drivers** | Default browser selection, WinGet batch upgrade / search / JSON migration, **tiered Win11 UWP debloat**, DriverStore cleanup & backup, runtime checker |
| **Advanced Tuning** | **Hardware & Cleanup** | **CPU Anti-Stutter Guard & stutter diagnosis**, **Cargo build jobs**, **Memory Guard & Floating Ball**, unprivileged NVMe SMART IOCTL & TRIM, space analyzer, cache cleanup |
| | **Toolbox** | File Locksmith, Window Manager (pin/opacity/borderless/click-through), **Cursor Lock Guard (`ClipCursor` + global hotkey)**, **color picker / font preview / clipboard rescue**, external portable tool launcher |
| | **Tweaks & Repair** | **Classic Win10 context menu (Win11 21H2–26H2 dual-engine) & 26H2 modern tweaks**, pinned Windows Terminal menu, **DISM / SFC / WinSxS repair**, Env Vars & PATH dedupe, WSL2 `.wslconfig` |
| | **Security & Updates** | **Cloud Link & File Inspector (`urlscan.io` + `VirusTotal` anti-IP-leak screenshots & hash-only file check)**, UAC levels, update pause & anti-reboot, **read-only Defender status and exclusion list**, AI / Copilot / Recall / ad cleanup, rogue cert blocker |
| **Security & Core** | **Audit & BSOD** | SQLite WAL action history and **undo for reversible actions**, System Restore Points, **BSOD Minidump & Event Log stop-code analyzer** |
| | **Settings** | **Instant Chinese / English switch (default Chinese, synced to tray)**, Liquid Glass themes & DWM backdrop, WebView2 disposal policy, UAC timed window (60–1800s), update notifications, optional background downloads & JSON backup |

---

## Pixel Weather and its floating window

![Pixel Weather demo with morning fishing, rowing, a straw cape, an umbrella on the jetty, sunset and a lantern](./docs/assets/screenshots/pixel-weather.png)

Under **Home → Customize → Live Widgets**, add **Pixel Weather** and select **Done Editing**.

**City lookup and local scenery (v0.1.34 and later)**

- New profiles see a one-time invitation on Home. Choose **Add & locate**, **Add offline**, or dismiss the invitation. Upgrades keep existing cities. If the widget is already on your dashboard, select the city name and **Locate again**.
- Each lookup asks IPIP to estimate your city from your public IP, then tries IP.SB if necessary. A VPN, proxy or ISP gateway can put you in another city. You can select a city manually. If lookup fails, an existing card keeps your current selection and a new card shows the offline demo.
- The local index covers 725 places. Fifty-five cities have dedicated landmarks, including Shanghai’s Oriental Pearl Tower, Mount Tai’s South Gate to Heaven and Chongqing’s Hongya Cave. Other scenes combine 13 regional styles with location-specific terrain and buildings. Lighting and weather change with the selected hour.

![Simulated weather in Shanghai, Tai’an, Chongqing, Beijing, Guilin and Dunhuang](./docs/assets/screenshots/weather-cities.png)

**Card and floating window**

- **Pin on top** by dragging the lake out of the dashboard or clicking the pin at the bottom left of the scene. Drag the landscape to move the floating window. It stays above other apps when WinDeck is in the system tray.
- **Close the floating window** with the × at the bottom left. The dashboard card keeps your chosen city. If the window is open when you quit WinDeck, it reopens in its last position on the next launch.
- **Mechanical flip clock (v0.1.34 and later)** — Only digits that change flip forward, and the colon pulses once per second. Click the time to choose **Auto** (Windows short time), **24-hour** or **12-hour**. The dashboard and floating window share the setting on this PC. With reduced motion enabled, the digits change instantly and the colon pulses more gently.
- **Read the clock and forecast** separately. The pixel clock, weekday, Gregorian date and Chinese lunar date use the PC’s local time. The chart uses the city’s time. Hover to preview, click or drag to hold an hour, use the arrow keys to step through the day, or press Esc to return.
- **Pixel calendar (v0.1.32 and later)** opens when you click the date, weekday or lunar date in the dashboard card or floating window. Select a day for festivals and Chinese public holidays, use **Year** to choose a month, or press Esc to close. The calendar follows the PC’s date even when you change cities or preview another hour.

**Sunrise, sunset and life on the lake** (v0.1.30 and later)

- The chart shows today's sunrise on the left and sunset on the right, in the selected city's time zone. The live scene updates each minute. The sky brightens before sunrise, stays warm after sunset and hides the sun in overcast or wet weather. When either event is unavailable, the scene uses the provider's day/night flag and hides both times.
- Look for an angler, a rower, a boatman in a straw cape or someone with an umbrella on the jetty. Try **07:00, 12:00, 14:00 and 16:00** in the offline demo. The same city, date and hour keep the same details unless the weather changes.

**Lake animation** (v0.1.31 and later)

- The lake follows the Windows **Animation effects** setting by default. If animations are off, select **▶ Play** at the bottom right of the lake to animate just the weather. Small cards show only the icon. Select it again to pause. The dashboard and floating window share your choice on this PC.
- Gentle ripples keep the water moving even on a quiet overcast day. Minimizing the window or scrolling the scene off screen suspends playback until the lake is visible again.

**City switching and current conditions** (v0.1.29 and later)

- Select **Choose city** at the top left. Type `泰安`, `山东省泰安市` or `taian` to find **Tai'an in Shandong, China**. Typing searches locally. Select **Search** to look up more places online. Check the region when names match.
- Select **Add city** or the city name to save up to eight locations. The arrows at the bottom right of the lake switch between cities. Select the counter or the city name to pick or remove a city or refresh the weather. The dashboard and floating window share the list and selection.
- Starting with v0.1.30, **Now** shows the city's local time. The model estimate time appears beside Open-Meteo. On compact cards, hover over the credit to see it. The large digits show air temperature, with **Feels like** listed separately. Hover over the digits for decimal values. Visible widgets normally refresh every 15 minutes. If current data is unavailable, the widget labels hourly values **Forecast** and flags cached data after a failed refresh. Estimates can differ from nearby station observations.
- **Add offline** skips both location and weather requests. Selecting **Search** sends the query to Open-Meteo. Only the selected city’s coordinates are used for weather requests. The widget never requests device geolocation or saves your public IP. Select **Clear cities & use demo** to stop weather requests.

The local city index is checked against [2025 administrative codes](https://github.com/yescallop/areacodes/blob/master/data/2025.txt) (CC0) and uses names and coordinates from [Wikidata](https://www.wikidata.org/wiki/Wikidata:Licensing) (CC0). Coordinates for Huai'an come from [GeoNames](https://www.geonames.org/1797873/) via [Open-Meteo](https://open-meteo.com/en/licence).

Weather data by [Open-Meteo](https://open-meteo.com/) under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The widget rounds temperatures to whole degrees Celsius and illustrates the forecast with pixel art. The free API is for non-commercial use under the [service terms](https://open-meteo.com/en/terms).

## Storage & cache cleanup (v0.2.1 and later)

Open **Performance & Cleanup → Storage & cache cleanup** and select a fixed local drive. You can also press **Ctrl + K** and search for “disk full” or “cache cleanup”.

1. **Find the largest items.** Choose **Analyze drive** to explore categories, folders and large files. Expand a category for its main locations and advice. Move games through their launcher, back up personal files and uninstall apps through the app manager. The report offers inspection only.
2. **Estimate how much cleanup can help.** **Low impact** covers selected caches and logs. **Review first** explains possible downloads, slow first launches and loss of recovery files. **Keep** is read-only. These estimates cover known locations and can overlap.
3. **Check the list.** Nothing is preselected. Close affected apps and inspect the paths before confirming permanent deletion of eligible contents. Emptying the selected drive’s Recycle Bin requires a separate confirmation. Compare free space before and after cleanup.

Starting with v0.2.2, WinDeck shows elapsed time and the five largest categories counted so far during a scan. Select **Stop and view** to keep a partial report. When Windows confirms the selected volume has no seek penalty, WinDeck can read ahead with up to six workers. Mechanical drives and drives with unknown seek characteristics use sequential reads.

The scan runs locally and reads file and folder metadata. Where supported, WinDeck counts allocated bytes and deduplicates hard links by file ID within a volume. Categories are inferred from paths, project markers and extensions. Permissions, links, cloud placeholders, scan limits and changes during scanning can affect totals. Separate built-in rules determine cleanup eligibility.

## App cleanup and uninstall (v0.1.32 and later)

Open **Apps & Privacy → App Cleanup & Uninstall** or run `windeck.exe --open software:cleanup`.

- **App cleanup** lets you expand an app to see its recognized cache or log folders. Close the affected apps, select the items, choose **Review cleanup** and check the paths before confirming. Sizes are estimates. The result shows the amount removed and how many entries were skipped. WeChat cleanup covers only logs.
- **Uninstall** lets you search desktop apps by name, publisher or version and sort by size, install date or name. After confirmation, WinGet runs the selected app’s uninstaller. Protected components are locked. If WinGet is unavailable or the registration is ambiguous, use Windows **Installed apps**. There is a separate link for preinstalled apps.

Each action requires its own confirmation and creates a local audit entry. WinDeck cannot undo either action. Back up app data before uninstalling.

## Choose a default browser

Open **Apps & Privacy → Default Browser** or run `windeck.exe --open software:browser`. Choose a browser, then click **Set default** in Windows Settings. When you return, WinDeck checks which browser opens HTTP and HTTPS links and shows them separately if they differ. If your browser is missing, select **All default apps** to look for it in Windows.

## Investigating commit exhaustion

Open **Performance & Cleanup → Memory Monitor, Leak Diagnosis & Cleanup** or run `windeck.exe --open hardware:memory`. The top panel shows system commit, the current Windows limit, remaining headroom and the peak since boot. Windows can reach the commit limit even when physical RAM usage is moderate.

- **Background recording is off by default.** Use **Inspect now** for a single, unsaved sample. Once enabled, recording continues in the tray until WinDeck exits. The switch leaves startup, automatic RAM cleanup and page file settings alone. The guard never terminates processes.
- **Alerts & thresholds** sets Watch, Warning, Danger and Urgent at 75%, 85%, 95% and 98% by default. Windows commit is checked every second. Process snapshots are saved every 15 seconds, every 3 seconds at Warning and every second at Danger or above. Escalation triggers an immediate capture and optional Windows notifications starting at Warning. Low headroom or rapid growth can trigger earlier alerts.
- **Process trends** lists the top 12 processes and 6 image totals by private commit. Expand live groups to see PIDs and start times. If Windows runs WinDeck at low integrity, it can hide processes. These samples are flagged in the rankings and CSV. Changes appear after 5 or 30 minutes of continuous recording. A rise of at least 512 MiB over 5 minutes or 2 GiB over 30 minutes across multiple intervals warrants investigation. Opening tabs or starting new processes can also increase totals.
- **History & CSV** supports local time lookup and export. Snapshots in `%LOCALAPPDATA%\WinDeck\memory-history.db` are kept for up to 7 days, with up to 200 events kept for 30 days. The 192 MiB database drops older ordinary samples first. Only image names, PIDs, start times and memory counters are recorded. Web pages, window titles and command lines are excluded. Clearing history leaves exported files in place.
- **Health checks and crash logs** can read Windows events even with recording off. Events 1003 and 2004 confirm exhaustion. Event 1008 indicates a failed diagnosis. Related events are grouped. Use **Review earlier snapshots** to check process trends around an incident. Missing historical rankings cannot be reconstructed.

## Security Architecture

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/architecture-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/architecture-light.svg" />
    <img src="./docs/assets/architecture-dark.svg" alt="WinDeck 4-Layer Security and Rollback Architecture" width="100%" />
  </picture>
</div>

<br />

- **Zero Listening Ports & Explicit Network Boundaries**: No embedded background HTTP server; background guards (`ip_guard`, `proxy_traffic`, `cpu_guard`, etc.) default to `off` with `Condvar` zero-polling; update checks are strictly cooldown-gated against official GitHub Releases HTTPS-443 allowlists, and Clash/sing-box controller queries are locked to loopback (`127.0.0.1` / `localhost` / `::1`).
- **Permissions** — System changes use typed commands and a list of supported actions. Audit records stay in the local SQLite database.
- **On-Demand Short-Lived UAC Elevation**: Headless `--elevated-worker` communicates over a local named pipe hardened with SDDL ACLs, parent PID verification, one-time burn tokens, and constant-time comparison (`subtle`). Background guards **never trigger surprise UAC prompts**.
- **Data protection** — WinDeck restricts changes to critical kernel processes, core Microsoft services, active drivers, core UWP packages, WeChat and QQ chat logs, Ollama and LM Studio weights, and WSL `.vhdx` disks.

**Updates and protection in v0.2.0** — The updater rejects v0.1.34 and the three recorded hashes. In-app installation requires standard-user privileges and respects Windows script policy. The Defender panel is read-only and leaves existing exclusions unchanged. A requested scan may quarantine files.

<details>
<summary><strong>Restraint List — What WinDeck Deliberately Refuses to Include</strong></summary>

- ❌ No vulnerable `WinRing0` kernel drivers
- ❌ No fake "registry junk cleaner" or anxiety-inducing health scores
- ❌ No Explorer shell hook injection, adware, or telemetry
- ❌ No unrelated bloat: local AI playgrounds, media transcoders, FPS overlays, cloud leaderboards, VPN tunnels, hardware spoofers, or ISO builders

</details>

---

## Download and Quick Start

[Download WinDeck v0.2.3](https://github.com/Hukerr/windeck/releases/tag/v0.2.3) for Windows 11 x64 with the built-in WebView2 runtime.

| File | Use | Size |
| --- | --- | ---: |
| [`WinDeck-0.2.3-x64-setup.exe`](https://github.com/Hukerr/windeck/releases/download/v0.2.3/WinDeck-0.2.3-x64-setup.exe) | Standard installer with shortcuts and an uninstaller | `3.68 MiB` |
| [`WinDeck-0.2.3-x64-portable.exe`](https://github.com/Hukerr/windeck/releases/download/v0.2.3/WinDeck-0.2.3-x64-portable.exe) | Portable program, no installation required | `10.68 MiB` |
| [`SHA256SUMS.txt`](https://github.com/Hukerr/windeck/releases/download/v0.2.3/SHA256SUMS.txt) | SHA-256 checksums for both packages | `191 B` |

> v0.2.3 is unsigned. SmartScreen may show an unknown publisher. A SHA-256 match only confirms that the file matches the manifest. If Windows reports a threat, stop installation, keep the file quarantined and check **Windows Security → Virus & threat protection → Protection history**. [See the guidance](./SECURITY.md#defender-report).

### CLI Launch & Deep Links

```powershell
# Start directly into the pure-Rust system tray (zero WebView2 window created)
windeck.exe --minimized

# Jump directly to any module or tab (desktop shortcuts can also be generated in Toolbox)
windeck.exe --open network:traffic   # Per-app proxy / VPN traffic monitor
windeck.exe --open network:codex     # Codex connection diagnostics and 24-hour retry history
windeck.exe --open hardware:cpu      # CPU Anti-Stutter Guard & stutter diagnosis
windeck.exe --open hardware:memory   # Continuous Memory Guard & Floating Ball
windeck.exe --open display:bluetooth # Bluetooth & 2.4G wireless peripheral battery
windeck.exe --open network:ping      # Continuous ICMP Ping & Traceroute
windeck.exe --open toolbox:cursor    # ClipCursor trap detector & unlocker
windeck.exe --open toolbox:utils     # Color picker, font preview & clipboard rescue
windeck.exe --open security:inspector # Cloud Link & File Inspector (anti-IP-leak / AV check)
windeck.exe --open security:defender  # View Defender protection status
```

> Local data is stored at `%LOCALAPPDATA%\WinDeck\windeck.db` (SQLite WAL; automatically migrates legacy `%LOCALAPPDATA%\PCControl\pc_control.db` losslessly on first launch).

---

## Build from Source

**Requirements**: Windows 11 x64 · Node.js 20+ & `pnpm` · Rust `1.82+` (MSVC toolchain, tested on `1.93.1`) · WebView2 Runtime (built into Win11)

```bash
# 1. Install frontend dependencies
pnpm install --frozen-lockfile

# 2. Run hot-reload desktop dev mode
pnpm tauri dev

# 3. Check and build. Use Node.js 22.13 or later for the tests below.
pnpm check
pnpm build
node --experimental-strip-types --test tests/defender-verdict.test.mjs tests/command-search.test.mjs tests/storage.test.mjs tests/weather.test.mjs
cargo test --manifest-path src-tauri/Cargo.toml

# 4. Build Release portable binary / NSIS installer
pnpm tauri build --no-bundle
pnpm tauri build --bundles nsis
```

#### Blank WinDeck taskbar icon

Quit WinDeck from the tray and launch the executable directly from its installation or portable folder. If only the desktop shortcut shows a blank page, check its target. A low integrity label inherited from the desktop folder can also prevent Windows from loading the shortcut icon. Try launching from the Start menu before changing any folder permissions.

Starting with v0.1.33, WinDeck uses the executable's embedded icon for the main window and keeps the weather window off the taskbar. If multiple applications have missing icons or thumbnails, open **System Health Repair** and select **Rebuild Icon & Thumbnail Cache**. Finish any file transfers before confirming. The repair restarts the current session's desktop shell and checks that both the desktop and taskbar return.

#### Read-only database errors in local builds

If the executable inherits a [low integrity label](https://learn.microsoft.com/en-us/windows/win32/secauthz/mandatory-integrity-control) from its build directory, Windows prevents it from writing to the database in a regular user directory. From the project root, use PowerShell to build into a regular user directory. Keep the existing database and its journal files intact.

```powershell
$env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'WinDeck-Build\target'
pnpm tauri build --no-bundle
```

The executable lands in `%LOCALAPPDATA%\WinDeck-Build\target\release\windeck.exe`. This setting applies only to the current PowerShell session and its child processes.

> 💡 **Multi-Core Build Tip**: Set `[build] jobs = <cores - 4>` in `%USERPROFILE%\.cargo\config.toml` (or configure it in one click inside WinDeck's `CPU Anti-Stutter` tab) to reserve fast cores for smooth desktop responsiveness while compiling.

<details>
<summary><strong>Tech Stack & Repository Layout</strong></summary>

- **Desktop Shell & Native Core**: Tauri v2 · Rust (Edition 2021) · `windows = "0.58"` · `rusqlite = "0.32"` (bundled WAL) · `parking_lot` · `subtle`
- **Frontend UI**: Svelte 5 (`Runes`) · TypeScript `5.8` · Vite 8 · Tailwind CSS v4 · `lucide-svelte`

```text
src/                              # Svelte 5 frontend (route-level dynamic import() chunks)
├── App.svelte                    # Lazy shell, cross-tab background task bar, Ctrl+K listener
├── app.css                       # Liquid Glass (Dark/Light/3 dark tints) styling system
├── components/                   # WinDeckLogo / Topbar / Sidebar / CommandPalette / ToastHost
│   └── panels/                   # ProxyTraffic / CpuGuard / Bluetooth / Ping / Cursor / FloatBall …
├── lib/                          # types.ts / api.ts / i18n.ts / i18n-en.ts (lazy) / catalog.ts / stores/
└── views/                        # 14 lazily-loaded main views
src-tauri/src/
├── main.rs                       # Intercepts --elevated-worker before WebView2 initialization
├── lib.rs                        # Tauri entry, single-instance deep links, 160 IPCs & 20 events
├── tray.rs                       # Pure-Rust bilingual tray menu, WebView2 disposal & cleanup
├── elevation/                    # On-demand UAC pipe (SDDL + parent PID + burn token + subtle)
└── core/                         # Pure-Rust core layer (zero tauri::* dependencies)
    ├── engine.rs / store.rs      # Unified ActionEngine & SQLite WAL snapshots/audits/traffic DB
    ├── actions/                  # 94 allowlisted ActionHandlers
    ├── proxy_traffic.rs / cn_ip.rs # Kernel-Network ETW + offline APNIC tables + Clash API
    ├── cpu_guard.rs              # ProBalance CPU guard, NtQuerySystemInformation(5), Cargo jobs
    ├── cursor_guard.rs           # ClipCursor trap detector, RegisterHotKey & window matcher
    ├── bluetooth.rs              # CfgMgr32 BT/BLE battery, WM_DEVICECHANGE hotplug & alerts
    ├── wireless_hid.rs / _vendors.rs # 14 read-only 2.4G/USB wireless battery protocol engines
    ├── ping_trace.rs             # iphlpapi native ICMP continuous Ping & Traceroute
    ├── quick_tools.rs            # PMv2 pixel color picker, GDI font preview & clipboard rescue
    ├── commit_guard/               # Commit alerts, process growth and history
    ├── mem_guard.rs / float_ball.rs # Continuous memory guard + pure-Rust layered Floating Ball
    ├── ip_guard.rs               # Isolated dual-channel public IP monitor (zero cross-fallback)
    ├── display_ccd.rs            # CCD multi-monitor topology engine & 15s auto-revert
    ├── specs.rs                  # Single-flight HealthCheckRunner + 45s warm cache + WMI COM
    ├── link_inspector.rs         # urlscan.io + VirusTotal dual-cloud inspector, offline anti-IP-leak & DPAPI keys
    └── hardware.rs / software.rs / startup.rs / power.rs / tweaks.rs / sys_repair.rs / security.rs …
docs/assets/                      # Dark/light adaptive SVG banners, charts & UI screenshots
```

</details>

---

## License & Code Signing Policy

- **Open Source License**: WinDeck is licensed under the OSI-approved [**MIT License**](./LICENSE). It contains no proprietary components, adware, telemetry, or vulnerable kernel drivers (see [SECURITY.md](./SECURITY.md) for our full privacy & security policy).
- **Code Signing Policy**:
  - The v0.2.3 Windows x64 binaries are unsigned. The optional [SignPath](https://signpath.io/) workflow requires approval and configured credentials.
  - **Committers, Reviewers, and Approvers**: [@Hukerr](https://github.com/Hukerr)
  - The [Windows build](https://github.com/Hukerr/windeck/actions/runs/51728540703) ran on a GitHub-hosted Windows runner. Defender scanned the final installer, the application inside it and the portable program before release. [Review the scan record](./SECURITY.md#release-checks-and-safeguards-in-v020).

---

<div align="center">

<br />

<img src="./docs/assets/logo.svg" alt="WinDeck" width="42" height="42" />

<p><sub><strong>WINDECK</strong> — Engineered with Rust, native Win32 &amp; restraint.<br />If WinDeck makes your Windows 11 cleaner and smoother, consider leaving a ⭐ Star.</sub></p>

</div>
