# Security & Privacy Policy

## Supported Versions

Security fixes target the latest release. WinDeck v0.2.8 through v0.2.16 use a self-signed project certificate. Windows may show an unknown publisher. You do not need to install a certificate. Windows binaries for v0.2.7, v0.2.5, v0.2.4, v0.2.3, v0.2.2, v0.2.1, v0.2.0 and v0.1.34 are unsigned.

## Defender report

**v0.1.34** — A verification scan of the [public build](https://github.com/Hukerr/windeck/actions/runs/51614950408) on 2026-12-24 detected [`Program:Win32/Contebrew.A!ml`](https://www.microsoft.com/en-us/wdsi/threats/malware-encyclopedia-description?Name=Program%3AWin32%2FContebrew.A!ml&ThreatID=251873) in the installed application file. Defender recorded detection and quarantine events 1116 and 1117. The file was scanned after extraction without running it.

| File scanned | SHA-256 | Result with Defender intelligence 1.467.149.0 |
| --- | --- | --- |
| `WinDeck-0.1.34-x64-setup.exe` | `58a924bbe51f3494d3a25eb47e35a7b08dbcf3d288e8491a35a234a5dd878414` | No detection in this scan |
| `windeck.exe` inside that installer | `36112cf94f850919658ecd7ebfc564fd7a648893c798774936a2b7b3bd79aba9` | Quarantined |
| `WinDeck-0.1.34-x64-portable.exe` | `c4ed20f243df2f5eaa4213a83c5e4cfa4553cd9634dd7641bcd03a4624f3c306` | No detection in this scan |

The cause is unresolved. Matching hashes establish file identity only. [SmartScreen reputation](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation) and Defender malware detections are separate checks.

- **用户处理**　请勿安装或升级到 v0.1.34，保留隔离，不要关闭防护或添加排除项。若已运行，请更新安全情报并进行完整扫描。打开「Windows 安全中心 → 病毒和威胁防护 → 保护历史记录」，记录威胁名、受影响的文件名、版本及检测时间。分享截图前遮住用户名和完整路径。
- **If affected** — Do not install or upgrade to v0.1.34. Keep the file quarantined and protection enabled. Avoid exclusions. If you ran it, update security intelligence and run a full scan. In Windows Security, open **Virus & threat protection → Protection history**. Record the detection name, affected filename, version and time. Redact usernames and private paths.
- **Maintainers** — Pause distribution while reviewing the affected build. Check the source, dependencies, signing status and provenance. Recheck the final installer, its extracted program and the portable file before distribution. Preserve the original detection record.

### Release checks for v0.2.16

On 2027-01-01, Microsoft Defender (security intelligence 1.469.58.0) found no threats in the [WinDeck v0.2.16 installer and portable program](https://github.com/Hukerr/windeck/releases/tag/v0.2.16), the extracted application or the 113 bundled QuietShift files. The installer, portable program, application, administrator worker and gate from [build 53072605388](https://github.com/Hukerr/windeck/actions/runs/53072605388) passed WinDeck project signature checks after signing. The Node.js runtime passed OpenJS signature verification. These checks apply to the scanned files at the time of testing.

Using the signed component manifest and public download blocks, we reconstructed the published installer, desktop application and administrator worker byte for byte. The desktop application has SHA-256 `aa1b409fa9556cb290a9a63e19380ca7b4a381d0983a351f4fab2b539393a5c9` and the worker has SHA-256 `f312ac1458a0ba6cb39587982c2b4adcb93fa78d7291219a49bdc3d0c787e285`. The v0.2.15 migration manifest and all 306 existing blocks were unchanged. In an isolated Windows profile, v0.2.15 resumed an interrupted download and verified both updated executables. Starting v0.2.16 from the extracted installer preserved the five-minute setting. A separate migration test verified the signed v0.2.16 installer. These tests stopped before requesting Windows elevation.

### Release checks for v0.2.15

On 2026-12-31, Microsoft Defender (security intelligence 1.469.49.0) found no threats in the [WinDeck v0.2.15 installer and portable program](https://github.com/Hukerr/windeck/releases/tag/v0.2.15), the extracted application or the 111 bundled QuietShift files. The installer, portable program, application, administrator worker and gate passed WinDeck project signature checks after signing [build 52943469578](https://github.com/Hukerr/windeck/actions/runs/52943469578). The Node.js runtime passed OpenJS signature verification. These results apply to those files at the time of the scan.

Both public QuietShift manifests passed signature checks. The downloaded blocks reconstructed the installer, desktop application, administrator worker and portable program byte for byte. The desktop application has SHA-256 `ea05884390999e7c90e92f962d94019ca39c9da18cbd1c428cd61409ac5fd707` and the administrator worker has SHA-256 `1899928887da5e6cab2a776ee4aa29a72737206e4acd14393d1c9bcadad38dd3`.

In an isolated Windows profile, WinDeck v0.2.15 loaded the bundled QuietShift 1.0.0 and accepted the [signed 1.1.0 SDK](https://github.com/Hukerr/QuietShift/releases/tag/v1.1.0) after opt-in. The package matched the upstream `auto-v1.qsu` SHA-256. On the next launch, SDK checks continued with WinDeck checks turned off. The migration test verified the signed installer and stopped before requesting Windows elevation.

### Release checks for v0.2.14

On 2026-12-31, Microsoft Defender (security intelligence 1.469.41.0) found no threats in the [WinDeck v0.2.14 installer and portable program](https://github.com/Hukerr/windeck/releases/tag/v0.2.14), the extracted application or the 64 bundled QuietShift files. The installer, application and portable program passed WinDeck project signature checks after signing [build 52812159102](https://github.com/Hukerr/windeck/actions/runs/52812159102). The Node.js runtime passed OpenJS signature verification. The extracted application and the QuietShift host share SHA-256 `a3e8ce901f706b74c916fc34b102ec981491b1548bc0148c8bfe730534573817`. These results apply to those files at the time of the scan.

### Release checks for v0.2.13

On 2026-12-30, Microsoft Defender (security intelligence 1.469.20.0) found no threats in the [WinDeck v0.2.13 installer and portable program](https://github.com/Hukerr/windeck/releases/tag/v0.2.13), the extracted application or the 64 bundled QuietShift files. The installer, application and portable program passed WinDeck project signature checks after signing [build 52770175129](https://github.com/Hukerr/windeck/actions/runs/52770175129). The Node.js runtime passed OpenJS signature verification. The extracted application and the QuietShift host share SHA-256 `6cc7c3fed6bd8f40676a17e063807d05b028ec70b527c73f829759b084a513a4`. These results apply to those files at the time of the scan.

### Release checks for v0.2.12

On 2026-12-30, Microsoft Defender (security intelligence 1.469.20.0) found no threats in the [WinDeck v0.2.12 installer and portable program](https://github.com/Hukerr/windeck/releases/tag/v0.2.12), the extracted application or the 64 bundled QuietShift files. The installer, application and portable program passed WinDeck project signature checks after signing [build 52744811853](https://github.com/Hukerr/windeck/actions/runs/52744811853). The Node.js runtime passed OpenJS signature verification. The extracted application and the QuietShift host share SHA-256 `a78a33e93b394b1b20fccd6946e032f3fd2383ac58fc9f63b02f7ae920d844e2`. These results apply to those files at the time of the scan.

### Release checks for v0.2.11

On 2026-12-29, Microsoft Defender (security intelligence 1.469.14.0) found no threats in the [WinDeck v0.2.11 installer and portable program](https://github.com/Hukerr/windeck/releases/tag/v0.2.11) or in the application extracted from the installer. All three passed the WinDeck project signature check after signing the output of [build 52444319847](https://github.com/Hukerr/windeck/actions/runs/52444319847). The extracted program and the QuietShift host share SHA-256 `374ac406219604ca0ccbbb9bafd6c3277cb42b9c7f321d1812f039cc420e7ab2`. This scan covers only those files at that time.

### Release checks for v0.2.10

On 2026-12-28, Microsoft Defender (security intelligence 1.467.208.0) found no threats in the [WinDeck v0.2.10 installer and portable program](https://github.com/Hukerr/windeck/releases/tag/v0.2.10) or in the application extracted from the installer. All three passed the WinDeck project signature check after signing the output of [build 52288259203](https://github.com/Hukerr/windeck/actions/runs/52288259203). The extracted program and the QuietShift host share SHA-256 `590a9cb2c8b0efdc3d844119a6257da3abb920ca790590f85c7f4dac820d20b0`. This scan covers only those files at that time.

### Release checks for v0.2.9

On 2026-12-28, Microsoft Defender (security intelligence 1.467.208.0) found no threats in the [WinDeck v0.2.9 installer and portable program](https://github.com/Hukerr/windeck/releases/tag/v0.2.9) or in the application extracted from the installer. All three passed the WinDeck project signature check after signing the output of [build 52268480106](https://github.com/Hukerr/windeck/actions/runs/52268480106). The extracted program and the QuietShift host share SHA-256 `e4d63ab901ac9d962f8cef639ff1c691252841993f08b29f371798bb674f1311`. This scan covers only those files at that time.

### Release checks for v0.2.8

On 2026-12-28, Microsoft Defender (security intelligence 1.467.208.0) found no threats in the [WinDeck v0.2.8 installer and portable program](https://github.com/Hukerr/windeck/releases/tag/v0.2.8) or in the application extracted from the installer. All three passed the WinDeck project signature check after signing the output of [build 52264774352](https://github.com/Hukerr/windeck/actions/runs/52264774352). The extracted program and the QuietShift host share SHA-256 `db1684fc44fbce4107976852a53fa563862fb0cbe89b0c3913f37e5625420664`. This scan covers only those files at that time.

### Release checks for v0.2.7

On 2026-12-28, Microsoft Defender (security intelligence 1.467.208.0) reported no threats in the [WinDeck v0.2.7 installer and portable file](https://github.com/Hukerr/windeck/releases/tag/v0.2.7) or the application extracted from the installer. All three came from [build 52258799316](https://github.com/Hukerr/windeck/actions/runs/52258799316). The extracted `windeck.exe` had SHA-256 `3d17ff70c8e8ca6a916ecfd94e228db1c2526f5e3a5088a0153604dddb724827`. These results apply only to the files and security intelligence used at scan time. The unsigned packages use the standard updater. These packages cannot receive QuietShift updates.

### Release checks for v0.2.5

On 2026-12-28, Microsoft Defender (security intelligence 1.467.208.0) reported no threats in the [WinDeck v0.2.5 installer and portable file](https://github.com/Hukerr/windeck/releases/tag/v0.2.5) or the extracted application from [build 52231224985](https://github.com/Hukerr/windeck/actions/runs/52231224985). The extracted `windeck.exe` had SHA-256 `3585cf23051743a5196ce938bd90a71965879eb6c64839bd46a6365dddef5023`. The scan covers only these WinDeck files at that time. Downloads from third-party sites are outside its scope.

### Release checks for v0.2.4

On 2026-12-27, Microsoft Defender (security intelligence 1.467.189.0) reported no threats in the [WinDeck v0.2.4 installer and portable file](https://github.com/Hukerr/windeck/releases/tag/v0.2.4) or the extracted application from [build 52063143677](https://github.com/Hukerr/windeck/actions/runs/52063143677). The extracted `windeck.exe` had SHA-256 `c5dae5c35f683a7f03af5ea31c9c89fb0ff27ca5832dd4634a6facec1fdc88e5`. The scan covers only these WinDeck files at that time. Downloads from third-party sites are outside its scope.

### Release checks for v0.2.3

On 2026-12-25, Microsoft Defender (security intelligence 1.467.164.0) reported no threats in the [v0.2.3 installer and portable file](https://github.com/Hukerr/windeck/releases/tag/v0.2.3) or the extracted application from [build 51774828839](https://github.com/Hukerr/windeck/actions/runs/51774828839). The extracted `windeck.exe` had SHA-256 `5b7f5597edb2a4e7b4220991d75a9388b87b304b0fd59fdbab7124ef15f7253a`. This result applies only to the files checked at the time of the scan.

### Release checks for v0.2.2

On 2026-12-25, Microsoft Defender (security intelligence 1.467.162.0) reported no threats in the [v0.2.2 installer and portable file](https://github.com/Hukerr/windeck/releases/tag/v0.2.2) or the extracted application from [build 51765901749](https://github.com/Hukerr/windeck/actions/runs/51765901749). The extracted `windeck.exe` had SHA-256 `a7eebaac1dbbabae1ab7f7de3fd53b61298daacdaa8dbb13c4984b0722c5e0a4`. The result applies only to these files at the time of the scan.

### Release checks for v0.2.1

On 2026-12-25, Microsoft Defender (security intelligence 1.467.162.0) reported no threats in the [v0.2.1 installer and portable file](https://github.com/Hukerr/windeck/releases/tag/v0.2.1) or the extracted application from [build 51754147962](https://github.com/Hukerr/windeck/actions/runs/51754147962). The extracted `windeck.exe` had SHA-256 `e2ebb7be5f0dbaab0848cae1d4fe04ff744bf510024e4b3aa072e5caacc36cea`. The result applies only to these files at the time of the scan.

### Update permissions starting with v0.2.3

The download and the permission to install it are checked separately. An elevated process cannot write or launch the update script. On explicit request it can reopen the same executable on the update page once using the current account’s linked standard token. The new process checks its own privileges and requires new confirmation. This handoff does not use another desktop user’s token. If the handoff is unavailable or script policy prevents installation, the app offers manual steps. The file picker action rechecks the package name, version, path, PE header and SHA-256 before asking Explorer to select it. A failed check cancels the requested exit.

### Release checks and safeguards in v0.2.0

On 2026-12-25, Microsoft Defender (security intelligence 1.467.152.0) reported no threats in the [v0.2.0 installer, portable file](https://github.com/Hukerr/windeck/releases/tag/v0.2.0) or the extracted application from [build 51728540703](https://github.com/Hukerr/windeck/actions/runs/51728540703). The extracted `windeck.exe` had SHA-256 `c8ab2de5e169fa7c31289231f42374f33a04d3ace2f32cd4791bbb79094b6607`. These results apply only to the files and scan recorded here. The cause of the earlier detection remains unresolved. Keep previously quarantined files isolated.

- The updater rejects v0.1.34, its staged metadata and the three listed file hashes. It requires the expected Windows package name and checksum manifest from the same official release, rejects downgrades and checks the package again before handoff. In-app installation requires confirmed standard-user privileges, a writable destination for portable updates and a system policy that permits the update script. WinDeck leaves the execution policy unchanged.
- The Defender panel reads real-time protection status. An explicit administrator request can display excluded paths. WinDeck cannot add or remove exclusions, including via old action history. Previously configured exclusions remain under Windows control.
- Static inspection does not run the file. An optional Defender scan may quarantine it under Windows policy. A clean result requires explicit success for the requested path and an unchanged SHA-256 before and after scanning. An unfamiliar scanner message, a missing file or a changed file cannot produce a clean result. A rescan preserves previously reported threats in the current report.

## Privacy & Local-First Guarantee

- **Zero Telemetry & Zero Analytics**: WinDeck does not collect usage statistics, crash telemetry, or advertising identifiers.
- **Standard updates** check GitHub Releases over HTTPS when the main window opens or the user changes the interval, subject to the selected cooldown. Background downloads require their own opt-in. Installation requires a user action. These preferences do not authorize QuietShift.
- **QuietShift automatic updates** require a release signed with the pinned WinDeck certificate, standard privileges and a separate explicit opt-in. The application interval defaults to 15 minutes for new profiles. Off stops new automatic application checks while allowing work already in progress to finish. With checks enabled, the supervisor can check from the tray, retry failed checks and apply verified user-level updates when the application is idle. The application channel reads signed release manifests and content-addressed blocks on `raw.githubusercontent.com`. Pausing stops new requests and switches without re-enabling previous background downloads. An in-flight read can finish. Only the confirmed build is used offline.
- **QuietShift SDK updates** in the new installer run under the same opt-in. This authorizes SDK code signed by QuietShift to execute as the standard user. The installed bridge checks the [official SDK source](https://raw.githubusercontent.com/Hukerr/QuietShift/quietshift-sdk/auto-v1.qsu) on startup, after connectivity returns and on the schedule set by the developer in the verified installation. A rejected SDK plan disables SDK polling. Application checks use only the local verified SDK and never trigger an extra SDK download. Turning off the application interval leaves SDK checks enabled. Pausing automatic updates stops both channels. GitHub receives normal connection metadata. SDK checks require no GitHub credentials. Only compatible, newer stable releases within major version 1 qualify. The SDK authority and application signing keys are separate. The loader verifies the signature, package structure, API and runtime requirements, probes candidates and quarantines failed versions. These checks do not sandbox signed code. The SDK cache and diagnostics are local to the user. No diagnostic report is sent automatically.
- **Session data** stays local. The supervisor retains an in-memory snapshot of navigation, window position and the command palette's search and selection. Sensitive-looking queries defer a switch. The snapshot excludes form contents, clipboard state, elevated credentials and executable commands. An SQLite backup in the user profile contains local application data. Treat it as sensitive like the original database. Never attach it to an issue.
- **HMCL runtime checks** run locally when the optional launcher panel opens or you recheck it. WinDeck reads Java metadata from common installation directories, environment variables and registry entries, checks the Windows architecture, available space on the Downloads drive and physical RAM, and shows the results in that panel. It does not run Java, install dependencies or upload the inventory. The Java link opens Eclipse Adoptium in the system browser on request.
- **HMCL launcher downloads** require an explicit click. Opening the panel makes no request. WinDeck reads the stable Windows release and its SHA-256 from `hmcl.huangyuhui.net` and accepts only HTTPS links to the HMCL project and its distribution hosts on Glavo, CNB and GitHub. The app checks the executable header and SHA-256, marks the file as an Internet download and saves it to the local Downloads folder without replacing an existing file. WinDeck never runs the launcher or adds it to its own updates.
- **[Streaming](https://github.com/Hukerr/windeck/blob/v0.2.16/docs/streaming.md)** uses Sunshine for Windows and Moonlight on the handheld. Pairing grants remote control of the desktop. Accept requests only from trusted devices on a private network. WinDeck verifies the local management endpoint, protects saved credentials with Windows DPAPI and keeps pairing PINs out of its audit log. Sunshine runs independently of the WinDeck window. Software release checks and downloads contact GitHub. Installation and service or firewall changes require confirmation.
- **Optional services** include the public IP monitor and cloud link and file checks. A VirusTotal file lookup sends the file hash. A cloud link check sends the submitted URL to the configured services.
- **Xiaomi Home (experimental)** uses Xiaomi’s unofficial mainland China cloud interface over HTTPS. Signing in may grant access to more devices than WinDeck supports. The optional dashboard widget is off by default. When added and connected, it reads the device list, room assignments, shares and selected properties. The visible widget refreshes about once per minute. Tray polling requires enabling alerts for this session.
- **Product specifications** come from `miot-spec.org` on demand when a generic panel opens. The public requests fetch the released index and a public product type. They disclose the caller’s network address and requested product type to that site. Device identifiers, account credentials, home and room names stay out of those requests. Specifications are cached in memory. The native client restricts device, service and property combinations, checks ranges, verifies current readings and limits actions to reviewed operations. Online and sharing permissions can restrict controls further. Each operation requires confirmation. Commands affect real appliances and cannot be undone through WinDeck. Check the appliance after an uncertain reply.
- **Xiaomi session storage** defaults to the current run. During a live update, WinDeck can pass a temporary sign-in and favorites between native hosts through a Windows pagefile-backed mapping protected with per-user DPAPI. The protection context includes the launcher PID, its creation time and a random ID. Only the ID travels over the native update pipe. The supervisor can hold a handle during early rollback. This mechanism creates no session file. Quitting ends a temporary login. A transient read failure never triggers an appliance command.
- Choosing **Remember me on this PC** saves a Windows DPAPI-protected session and per-login favorites in `mijia-session.dpapi` in the WinDeck profile, outside the settings database and exports. The renderer receives the QR image, product models, names, rooms, opaque keys and filtered fields. Service credentials and raw device identifiers stay in the native client. Disconnect to clear the local session and favorites and stop alerts. Removing the dashboard widget alone retains saved sign-in. A new sign-in resets favorites. Keep QR codes, session files and personal device details out of bug reports.
- **Weather city lookup** runs only when you choose **Add & locate**, **Locate my city** or **Locate again**. The first-run invitation and **Add offline** make no location request. A lookup connects to `myip.ipip.net/json` over HTTPS, then to `api-ipv4.ip.sb/geoip` if the first result is unusable. Each contacted provider sees your public IP. The native weather command discards the IP and passes only city, region, country and optional approximate coordinates to the widget. There is no periodic location tracking.
- **Pixel Weather** draws city scenes locally. Typing matches a local city index. Submitting a search sends the query to `geocoding-api.open-meteo.com`. The dashboard layout stores up to eight cities locally, including names, regions, coordinates and the active selection. The dashboard card and floating window request current estimates and hourly forecasts from `api.open-meteo.com` using the selected city’s coordinates, normally refreshing every 15 minutes while visible. Each window caches recently viewed forecasts in memory. A pinned weather window can stay active when WinDeck is in the tray. Its open state and position are saved locally. No device geolocation is requested. Clear all cities or remove the widget to stop requests.
- **Local Encrypted Secrets**: Optional third-party API keys (e.g., user-supplied `urlscan.io` / `VirusTotal` keys) are encrypted at rest via Windows DPAPI (`CryptProtectData`), stored only in the local SQLite database, and excluded from configuration exports.
- **Desktop app management** reads local uninstall registrations and estimates sizes for recognized caches and logs. Cleanup rechecks selected folders against built-in rules and skips reparse points. Uninstall rechecks the selected registration and runs WinGet with the exact product code and scope. WinGet may contact its package source and launch the vendor's uninstaller.
- **Disk usage** reads local filesystem metadata on demand. Large files and category matches are for inspection only. Cache cleanup checks the selected drive and reviewed paths against built-in rules, including a second path check in the elevated helper for system caches. The Recycle Bin requires a separate confirmation for the selected drive. A confirmed folder can change between review and deletion, so close affected apps before proceeding.
- **Action history and rollback** use local SQLite storage. The app records selected paths or installation details for cleanup and uninstall. These operations require separate confirmations and cannot be rolled back. Reversible actions retain snapshots for rollback.

## Code Signing Policy

- GitHub Actions builds the release candidates. The maintainer signs the application, installer and portable file on the signing workstation. WinDeck checks the exact project certificate with SHA-256 `f529dbb34a19282b6b2404903ae7f476152cc6723edbdc7078a48be75babb516`. It uses a private in-memory trust store and leaves Windows trust settings unchanged. This certificate has no public Windows trust or SmartScreen reputation guarantee.
- The Authenticode private key stays in the maintainer’s personal Windows certificate store. A separate Ed25519 key signs QuietShift manifests. Neither key goes into the source tree, public downloads or GitHub Actions. A change to either trust anchor requires a migration through a compatible trusted entry point.
- **Committers, Reviewers, and Approvers**: Repository maintainer [@Hukerr](https://github.com/Hukerr).
- No third-party proprietary binaries or kernel drivers (such as WinRing0) are bundled or signed.

### Compatible build tools

WinDeck checks the [project build policy](https://github.com/Hukerr/windeck/blob/v0.2.16/quietshift.tools.json) separately from the installed runtime policy. The CLI consults the signed QuietShift `tools-v1.qsu` channel during normal builds. Compatible signed tools may change the build's block plan, Rust sources and packaged bootstrap. They run as trusted build inputs. Keep the signing workstation isolated and never provide signing keys to build subprocesses.

[Build verification](https://github.com/Hukerr/windeck/blob/v0.2.16/scripts/quietshift-build.cjs) uses the reviewed kit or revalidates a confirmed signed archive. It checks the complete generated file list and SHA-256 values. The installed trust anchor, application configuration, WinDeck session script, Node executable and Node license keep their project pins. The native build embeds its selected version, hash list and build identifier. CI and the signing computer must agree on the selection before publication. Reject a mismatched or unverified build and investigate its source. Never regenerate trust from a downloaded directory.

The installed supervisor uses offline `components verify --stdin` alongside the fixed manager, Rust signature checks, protected worker and UAC. An SDK disagreement rejects that update. A compatible runtime update does not replace the fixed Windows entry, Node, authorization gate or trust anchors. See the [integration and release instructions](https://github.com/Hukerr/windeck/blob/v0.2.16/docs/quietshift.md).

### QuietShift release policy

Install the first signed version from the [official releases](https://github.com/Hukerr/windeck/releases/latest) and check the published hashes. The production client verifies the signed QuietShift manifest for WinDeck’s stable channel, then checks the image size, block and host hashes, x64 PE, version and pinned Authenticode signature. The client skips a failed trial locally. A fix must use a higher version. The isolated `quietshift-local` feature is for tests only.

Starting with v0.2.15, the signed NSIS installer targets the protected `C:\Program Files\WinDeck` directory. The supervisor verifies the installed Auto bootstrap, runtime, installation receipt and gate. Each user-level host and protected administrator worker must satisfy the signed release, platform, minimum dependencies, executable version, held-build policy and project certificate. The supervisor checks the worker's streaming protocol before confirming a group. A trial cannot perform privileged work. A failed group falls back to a previously verified group. A damaged baseline can open the recovery interface with management disabled.

Legacy supervisors accept a single bridge host on `latest.qsu`. This host verifies the signed `components.qsu` from the same origin and reconstructs only the matching installer. Windows may ask separately for permission to copy the installer to Program Files and to run it there. The standard user cache is never the target of this elevation. Declining or interrupting authorization keeps the previous version available and requires an explicit retry. Portable users choose whether to install.

After migration a pinned gate can deploy signed machine files to a new protected directory with Windows authorization. It cannot perform streaming administration. Running a business action still requires the existing confirmation, named pipe and UAC policy. An unchanged worker can be reused with its original signature. Replacing the trust root, native entry, gate, component manager or private Node.js runtime still requires a trusted installation. Preserve existing user data and previous components during recovery. Never install a local acceptance build on a production profile.

The [project release script](https://github.com/Hukerr/windeck/blob/v0.2.16/scripts/project-release.cjs) checks the workflow, source commit, artifact IDs and digests, scans the builds and verifies the signed packages. It issues signed manifests only after checking the public release tag, commit, latest status and attachment digests. The component manifest binds the desktop application and worker from the reviewed installer to the installer itself. The legacy manifest points to the signed v0.2.15 portable program for migration. The optional SignPath workflow uses its own protected runner and signing credentials. Changing signing methods requires a compatible client. See [deployment, recovery and tests](https://github.com/Hukerr/windeck/blob/v0.2.16/docs/quietshift.md).

## Windows release checks

Use a trusted, isolated Windows machine with Defender in normal mode, real-time protection, a readable Defender operational log, security intelligence updated in the last 48 hours, PowerShell 7.3+ and 7-Zip in Program Files. For project signatures, install the [Windows build prerequisites](docs/guide.en.md) and build the frontend with `pnpm install --frozen-lockfile` and `pnpm build` before running the verifier. Use staging copies of the two final, versioned files. Defender may quarantine files. The script never launches a candidate or changes protection settings.

```powershell
# Run in the checked-out release tag with Rust MSVC and Cargo.
node scripts/quietshift-build.cjs prepare
pwsh -NoProfile -File ./scripts/Test-WindowsRelease.ps1 -Directory ./dist-signed -ProjectSigned

# For a publicly trusted Windows certificate, use the separate Windows trust check.
pwsh -NoProfile -File ./scripts/Test-WindowsRelease.ps1 -Directory ./dist-signed -RequireSigned

# Review a build-only candidate locally. Write a missing manifest after successful scans.
pwsh -NoProfile -File ./scripts/Test-WindowsRelease.ps1 -Directory ./dist-unsigned -WriteManifest
```

The version defaults to `package.json`. The installer, portable file, extracted host and complete bridge directory must all scan clean. The verifier checks the bridge against the pinned file list before and after scanning, including the OpenJS-signed Node.js runtime. The script also checks for matching Defender events, missing files, changed hashes and invalid signatures. It stops on unknown scanner output, including unsupported localizations. An unresolved detection still requires review even if a later scan passes.

The build-only workflow produces **unverified** artifacts. A manual release needs a separate review of the final files. SignPath workflow uploads require the release signing policy, matching valid signing certificates on all three executables, a matching manifest and a successful Defender check of the same artifact ID. The default hosted [Windows image](https://github.com/actions/runner-images/blob/main/images/windows/scripts/build/Configure-WindowsDefender.ps1) can have Defender disabled. For SignPath uploads, set `WINDECK_SCAN_RUNNER` to the label of a trusted, isolated Windows runner with active protection. A missing or inactive scanner blocks the upload.

## Reporting a Vulnerability

If you discover a security vulnerability, please report it responsibly via [GitHub Security Advisories](https://github.com/Hukerr/windeck/security/advisories/new) or open a minimal issue requesting private contact without publishing exploit details. Reports will be acknowledged and addressed promptly.
