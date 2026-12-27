<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/hero-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/hero-light.svg">
    <img src="./docs/assets/hero-dark.svg" alt="WinDeck · Windows 11 x64" width="100%">
  </picture>
  <p>
    <a href="./README.md">简体中文</a> &nbsp;·&nbsp; <strong>English</strong>
    &nbsp;│&nbsp; <a href="https://github.com/Hukerr/windeck/releases/latest">Latest release</a>
    &nbsp;·&nbsp; <a href="#quick-tour">Quick tour</a>
    &nbsp;·&nbsp; <a href="#storage-and-cache-cleanup">Storage</a>
    &nbsp;·&nbsp; <a href="#pixel-weather-and-calendar">Pixel Weather</a>
    &nbsp;·&nbsp; <a href="#build-from-source">Build from source</a>
    &nbsp;·&nbsp; <a href="./LICENSE">MIT</a>
  </p>
</div>

# WinDeck for Windows 11

Monitor CPU and memory, find out what fills a drive, test a connection and switch audio devices from one dashboard. Press **Ctrl + K** and type **disk full**, **slow internet** or **no sound** to open the relevant tool. Pin frequent tasks to Home and keep Pixel Weather above other windows.

## Download and update

[**WinDeck v0.2.3**](https://github.com/Hukerr/windeck/releases/tag/v0.2.3) runs on **Windows 11 x64** with the WebView2 Runtime. Choose the **installer** for a first installation. For an update, match your current installation type.

| Download | When to use it | Size |
| --- | --- | ---: |
| [`WinDeck-0.2.3-x64-setup.exe`](https://github.com/Hukerr/windeck/releases/download/v0.2.3/WinDeck-0.2.3-x64-setup.exe) | Standard installer with shortcuts and an uninstaller | `3.68 MiB` |
| [`WinDeck-0.2.3-x64-portable.exe`](https://github.com/Hukerr/windeck/releases/download/v0.2.3/WinDeck-0.2.3-x64-portable.exe) | Portable program, no installation required | `10.68 MiB` |
| [`SHA256SUMS.txt`](https://github.com/Hukerr/windeck/releases/download/v0.2.3/SHA256SUMS.txt) | SHA-256 checksums for both packages | `191 B` |

> [!IMPORTANT]
> The Windows binaries for v0.2.3 are unsigned. SmartScreen may show an unknown publisher. If Windows reports a threat, stop the installation and keep the file quarantined. Leave protection enabled and avoid exclusions. **Avoid v0.1.34, which triggered a Defender detection.** [Detection history and guidance](./SECURITY.md#defender-report)

<details>
<summary><strong>WinDeck keeps asking you to reopen as a standard user</strong></summary>

1. Open **Settings → Version & One-Click Updates**. Starting with v0.2.3, choose **Reopen as standard user** if offered. Confirm installation when the page reopens. WinDeck can reuse the verified download.
2. If automatic installation is unavailable, select **Show file and quit WinDeck**. On v0.2.1 or v0.2.2, select **Open Folder**, then quit WinDeck from the system tray. If the folder contains only an older package, download the matching file above.
3. For an **installed copy**, run the installer and follow the Simplified Chinese wizard. For a **portable copy**, replace the old executable in its original folder and keep the original filename. If the folder is read-only, contact your administrator or move the portable app to a writable folder.

Automatic checks notify you by default. Background downloads are opt-in. Installing an update still requires confirmation. Leave your Windows security policies in place.

</details>

<details>
<summary>Verify a download in PowerShell</summary>

Save the executable and `SHA256SUMS.txt` in the same folder. Open PowerShell there and compare the hash with the line for that filename. This example checks the installer.

```powershell
Get-FileHash .\WinDeck-0.2.3-x64-setup.exe -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

If the values differ, discard the file and download a fresh copy from the official release. A matching hash confirms that the file matches the manifest. [Windows build](https://github.com/Hukerr/windeck/actions/runs/51774828839) · [Pre-release scans](./SECURITY.md#release-checks-for-v023)

</details>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/screenshots/overview-en-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="./docs/assets/screenshots/overview-en-light.png">
  <img src="./docs/assets/screenshots/overview-en-dark.png" alt="WinDeck dashboard with system graphs, shortcuts, background monitors and power profiles" width="100%">
</picture>

Dashboard with sample data · [Dark](./docs/assets/screenshots/overview-en-dark.png) / [Light](./docs/assets/screenshots/overview-en-light.png)

## Quick tour

Open **Home → Customize** to reorder sections and add widgets. Scenes combine power plans with sleep settings. Temporary keep-awake settings revert when WinDeck exits.

| Task | Where to start |
| --- | --- |
| Find large files and decide which caches to clear | **Performance & Cleanup** → [Disk Space & Large Files](#storage-and-cache-cleanup), Storage & cache cleanup |
| Diagnose slowdowns or memory pressure | **Performance & Cleanup** → CPU guard, memory monitor, startup apps and disk health |
| See which apps use a proxy or troubleshoot a slow connection | **Network & Traffic** → Per-app usage, dual-channel public IP monitor, broadband and DNS tests, continuous ping |
| Arrange monitors or switch speakers and microphones | **Display & Devices** → Display layout, brightness, audio routing, peripheral batteries and hardware tests |
| Organize context menus or find an app locking the cursor | **Desktop & Control** → Context menu manager, cursor recovery, window pinning and floating monitor |
| Remove software or change your default browser | **Apps & Privacy** → [App Cleanup & Uninstall](#app-cleanup-and-uninstall), default browser, WinGet and Defender status |
| Schedule a shutdown or find the app holding a file open | **Tools & Power** → Schedules, power plans, file locks and color picker |
| Manage services, edit PATH or review changes | **Advanced & Maintenance** → Services and tasks, environment variables, WSL2, audit log and rollback |

<details>
<summary>More screenshots from earlier versions in Chinese</summary>

| Per-app network usage | CPU guard |
| --- | --- |
| [![Per-app network usage](./docs/assets/screenshots/proxy-traffic.png)](./docs/assets/screenshots/proxy-traffic.png) | [![CPU guard](./docs/assets/screenshots/cpu-guard.png)](./docs/assets/screenshots/cpu-guard.png) |
| **Wireless batteries** | **Display layouts** |
| [![Wireless batteries](./docs/assets/screenshots/wireless-battery.png)](./docs/assets/screenshots/wireless-battery.png) | [![Display layouts](./docs/assets/screenshots/display-layout.png)](./docs/assets/screenshots/display-layout.png) |
| **Memory monitor** | **Ping and routes** |
| [![Memory monitor](./docs/assets/screenshots/memory-floatball.png)](./docs/assets/screenshots/memory-floatball.png) | [![Ping and routes](./docs/assets/screenshots/ping-monitor.png)](./docs/assets/screenshots/ping-monitor.png) |
| **Context menu** | **Cursor recovery** |
| [![Context menu](./docs/assets/screenshots/tweaks-26h2.png)](./docs/assets/screenshots/tweaks-26h2.png) | [![Cursor recovery](./docs/assets/screenshots/cursor-guard.png)](./docs/assets/screenshots/cursor-guard.png) |

</details>

## Storage and cache cleanup

**Start with the largest categories.** The example below shows 155 GB in the game library and about 4.4 GB of low-impact cleanup candidates. To free tens of gigabytes, consider backing up your saves and moving games through their launcher.

| Disk usage by category | Cleanup options and their effects |
| --- | --- |
| [![Sample drive report](./docs/assets/screenshots/space-en.png)](./docs/assets/screenshots/space-en.png) | [![Sample cleanup review](./docs/assets/screenshots/cleanup-en.png)](./docs/assets/screenshots/cleanup-en.png) |

1. In **Performance & Cleanup → Storage & cache cleanup**, pick a fixed local drive and select **Analyze drive**. Watch elapsed time and the top five categories as the scan runs. **Stop and view** keeps a partial report.
2. Explore **Categories**, **Folders** and **Large files** in the read-only report. Select **Cleanup** to see **Low impact** items, **Review first** items with potential side effects, and a read-only **Keep** group.
3. Nothing is preselected. Close affected apps and review the paths. **Confirmation permanently removes the selected contents.** Emptying the drive’s Recycle Bin requires a separate confirmation. Actual savings can be lower than the estimate.

<details>
<summary>Why totals can differ from the used space reported by Windows</summary>

The scan runs locally and reads file and folder metadata. Where supported, WinDeck counts allocated bytes and deduplicates hard links by file ID within a volume. Categories are inferred from paths, project markers and extensions. Permissions, links, cloud placeholders, scan limits and changes during scanning can affect totals. Separate built-in rules determine cleanup eligibility.

When Windows reports no seek penalty for a volume, WinDeck can read ahead with up to six workers. Mechanical drives and volumes with unknown seek characteristics use sequential reads.

</details>

## Pixel Weather and calendar

Go to **Home → Customize → Live Widgets** and add **Pixel Weather**. Choose **Add offline** for the demo or **Add & locate** for a local forecast. Drag the landscape out of the dashboard or click the pin at the lower left to keep it above other windows.

![Sample seasonal scenes in Shanghai and holiday decorations in other cities](./docs/assets/screenshots/seasonal-weather.png)

- **Cities** — Click the city name and type `泰安`, `山东省泰安市` or `taian`. Save up to eight places and switch with the arrows. Home and the floating window share the same list.
- **Forecast** — Drag across the 24-hour chart to see the city’s weather, sunrise and sunset. Press Esc to return to the current hour. Play or pause the animation at the lower right.
- **Clock and calendar** — Click the date, weekday or Chinese lunar date to view a month or year. The calendar includes festivals and mainland China’s holiday and make-up workday schedules for 2025–2027. Click the flip clock for automatic, 24-hour or 12-hour time. The clock and calendar use the PC’s time. Forecast hours use the city’s time.
- **Seasonal decorations** — In Settings, choose **Seasons & holidays**, **Seasons only** or **Off**. Seasons begin in March, June, September and December. Holiday artwork appears on the day itself across the sidebar, widgets, calendar, floating monitor and weather window.

<details>
<summary>City artwork, location lookup and data credits</summary>

The local index covers 725 places. Fifty-five cities have dedicated landmarks. Other locations draw on 13 regional styles. These sample scenes show Shanghai, Tai’an, Chongqing, Beijing, Guilin and Dunhuang.

![Pixel art for six cities](./docs/assets/screenshots/weather-cities.png)

When you choose automatic location, WinDeck asks IPIP to estimate your city from your public IP address and uses IP.SB as a fallback. VPNs and proxies can affect the result. You can always select a city manually. Typing matches local entries. Submitting an online search sends the query to Open-Meteo. Forecasts use the selected city’s coordinates and normally refresh every 15 minutes. Model estimates can differ from nearby observations. Clear all cities or remove the widget to stop requests.

The local city index is checked against [2025 administrative codes](https://github.com/yescallop/areacodes/blob/master/data/2025.txt) (CC0) and uses names and coordinates from [Wikidata](https://www.wikidata.org/wiki/Wikidata:Licensing) (CC0). Coordinates for Huai'an come from [GeoNames](https://www.geonames.org/1797873/) via [Open-Meteo](https://open-meteo.com/en/licence).

Weather data by [Open-Meteo](https://open-meteo.com/) under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The widget rounds temperatures to whole degrees Celsius and illustrates the forecast with pixel art. The free API is for non-commercial use under the [service terms](https://open-meteo.com/en/terms).

</details>

## App cleanup and uninstall

Open **Apps & Privacy → App Cleanup & Uninstall** or run `windeck.exe --open software:cleanup`.

- **App cleanup** lets you expand an app to see its recognized cache or log folders. Close the affected apps, select the items, choose **Review cleanup** and check the paths before confirming. Sizes are estimates. The result shows the amount removed and how many entries were skipped. WeChat cleanup covers only logs.
- **Uninstall** lets you search desktop apps by name, publisher or version and sort by size, install date or name. After confirmation, WinGet runs the selected app’s uninstaller. Protected components are locked. If WinGet is unavailable or the registration is ambiguous, use Windows **Installed apps**. There is a separate link for preinstalled apps.

Each action requires its own confirmation and creates a local audit entry. WinDeck cannot undo either action. Back up app data before uninstalling.

### Choose a default browser

Open **Apps & Privacy → Default Browser** or run `windeck.exe --open software:browser`. Choose a browser, then click **Set default** in Windows Settings. When you return, WinDeck checks which browser opens HTTP and HTTPS links and shows them separately if they differ. If your browser is missing, select **All default apps** to look for it in Windows.

## Security and privacy

- Run WinDeck with standard privileges for everyday use. Approve elevation for individual tasks when prompted. Settings and action history live in `%LOCALAPPDATA%\WinDeck\windeck.db`. Reversible actions keep snapshots. **Cleanup and uninstall cannot be undone.**
- WinDeck collects no usage analytics. Automatic update checks contact GitHub and can be disabled in Settings. Public IP monitoring, weather and cloud reputation checks contact their respective services when used. VirusTotal receives a file hash for file lookups. Link checks send the URL to the selected services.
- The Defender panel is read-only. Windows can quarantine a file when you request a scan. See the [security and privacy policy](./SECURITY.md) and [vulnerability reporting instructions](./SECURITY.md#reporting-a-vulnerability).

## Tips and troubleshooting

<details>
<summary>Open a tool directly from PowerShell</summary>

Run these commands in the executable’s folder. For the portable build, replace `windeck.exe` with your filename. The examples start WinDeck in the tray or open storage, memory, per-app traffic, app cleanup and update settings.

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
<summary>Windows reports low memory even though RAM usage looks modest</summary>

Open **Performance & Cleanup → Memory Monitor, Leak Diagnosis & Cleanup** or run `windeck.exe --open hardware:memory`. The top panel shows system commit, the current Windows limit, remaining headroom and the peak since boot. Windows can reach the commit limit even when physical RAM usage is moderate.

- **Background recording is off by default.** Use **Inspect now** for a single, unsaved sample. Once enabled, recording continues in the tray until WinDeck exits. The switch leaves startup, automatic RAM cleanup and page file settings alone. The guard never terminates processes.
- **Alerts & thresholds** sets Watch, Warning, Danger and Urgent at 75%, 85%, 95% and 98% by default. Windows commit is checked every second. Process snapshots are saved every 15 seconds, every 3 seconds at Warning and every second at Danger or above. Escalation triggers an immediate capture and optional Windows notifications starting at Warning. Low headroom or rapid growth can trigger earlier alerts.
- **Process trends** ranks the top 12 individual processes and the top 6 programs by private commit, grouping processes with the same executable name for the program totals. Expand live groups to see PIDs and start times. If Windows runs WinDeck at low integrity, it can hide processes. These samples are flagged in the rankings and CSV. Changes appear after 5 or 30 minutes of continuous recording. A rise of at least 512 MiB over 5 minutes or 2 GiB over 30 minutes across multiple intervals warrants investigation. Opening tabs or starting new processes can also increase totals.
- **History & CSV** supports local time lookup and export. Snapshots in `%LOCALAPPDATA%\WinDeck\memory-history.db` are kept for up to 7 days, with up to 200 events kept for 30 days. The 192 MiB database drops older ordinary samples first. Only image names, PIDs, start times and memory counters are recorded. Web pages, window titles and command lines are excluded. Clearing history leaves exported files in place.
- **Health checks and crash logs** can read Windows events even with recording off. Events 1003 and 2004 confirm exhaustion. Event 1008 indicates a failed diagnosis. Related events are grouped. Use **Review earlier snapshots** to check process trends around an incident. Missing historical rankings cannot be reconstructed.

</details>

<details>
<summary>Blank taskbar icon</summary>

Quit WinDeck from the tray and launch the executable directly from its installation or portable folder. If only the desktop shortcut shows a blank page, check its target. A low integrity label inherited from the desktop folder can also prevent Windows from loading the shortcut icon. Try launching from the Start menu before changing any folder permissions.

WinDeck uses the executable's embedded icon for the main window and keeps the weather window off the taskbar. If multiple applications have missing icons or thumbnails, open **System Health Repair** and select **Rebuild Icon & Thumbnail Cache**. Finish any file transfers before confirming. The repair restarts the current session's desktop shell and checks that both the desktop and taskbar return.

</details>

## Build from source

WinDeck uses Tauri 2, Rust, Svelte 5 and SQLite. These commands check out the [v0.2.3 source](https://github.com/Hukerr/windeck/tree/v0.2.3) for the binaries above. The default branch may contain older application code.

Use Windows 11 x64, Git, Node.js 22.13 or later, pnpm 10, stable Rust with MSVC and PowerShell 7.3 or later. Follow the [Tauri Windows prerequisites](https://v2.tauri.app/start/prerequisites/#windows) for the C++ build tools, Windows SDK and WebView2.

```powershell
git clone --depth 1 --branch v0.2.3 https://github.com/Hukerr/windeck.git
cd windeck
pnpm install --frozen-lockfile
pnpm tauri dev
```

After closing the development window, run the checks used by the release workflow.

```powershell
pnpm check
pnpm build
node --experimental-strip-types --test tests/defender-verdict.test.mjs tests/update-action.test.mjs tests/command-search.test.mjs tests/storage.test.mjs tests/weather.test.mjs tests/hmcl-environment.test.mjs
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib
pwsh -NoProfile -File ./tests/windows-release.test.ps1
```

Choose the first command for the standalone executable, or the second for an NSIS installer.

```powershell
pnpm tauri build --no-bundle
pnpm tauri build --bundles nsis
```

Look for the executable in `src-tauri/target/release/` and the installer in its `bundle/nsis/` subdirectory. Review the [Windows release checks](./SECURITY.md#windows-release-checks) before distribution.

<details>
<summary>Read-only database error in a local build</summary>

If the executable inherits a [low integrity label](https://learn.microsoft.com/en-us/windows/win32/secauthz/mandatory-integrity-control) from its build directory, Windows prevents it from writing to the database in a regular user directory. From the project root, use PowerShell to build into a regular user directory. Keep the existing database and its journal files intact.

```powershell
$env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'WinDeck-Build\target'
pnpm tauri build --no-bundle
```

The executable lands in `%LOCALAPPDATA%\WinDeck-Build\target\release\windeck.exe`. This setting applies only to the current PowerShell session and its child processes.

</details>

Released under the [MIT license](./LICENSE). To report a reproducible problem, open an [issue](https://github.com/Hukerr/windeck/issues). Redact machine names, IP addresses and personal paths from screenshots.
