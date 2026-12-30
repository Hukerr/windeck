# WinDeck 串流中心

WinDeck 从 v0.2.12 起提供串流中心。Windows 服务端使用 Sunshine，Steam Deck 的 LinDeck 调用 Moonlight Qt。入口在 **网络与流量 → 串流中心**，也可以按 `Ctrl+K` 搜索「串流」「掌机」「LinDeck」。

## 第一次使用

1. 电脑和掌机接入同一可信的家庭网络。电脑接网线也可以。请在 Windows 中检查网络类型，只把自己信任的家庭网络标为专用。
2. 点击 **开启电脑串流**。确认安装说明和 Windows 提示。WinDeck 核对官方安装包，安装后台服务，为家庭网段放行串流，检查本机管理连接并设置独立账户。若电脑已有 Sunshine，先沿用原服务和原管理账户。安装在非标准位置、使用自定义证书或检测到 Apollo 时，保留原有环境。
3. 在掌机打开 LinDeck，选择这台电脑并发起配对。回到 WinDeck 选 **配对新设备**，输入掌机显示的四位码。多台设备同时请求时先选中本次请求。若请求过期，在掌机重新发起。只授权你信任的设备，配对后它能控制整个桌面。
4. 在掌机选择 **Desktop** 操作桌面，或选择 **Steam Big Picture** 启动 Steam 大屏。以后可以直接从 LinDeck 发起连接。电脑需开机，Windows 登录后显示设备及编码器需可用。关闭 WinDeck 不会结束 Sunshine 服务。
5. 手柄由服务端能力决定。现有可用驱动优先复用。如果只有画面和按键，打开 **高级设置 → 掌机手柄**。两个驱动选项分别列出许可、支持范围、维护状态和重启提示。不会静默购买许可或一起安装两套驱动。

## 日常管理与排错

| 遇到的情况 | 怎么做 |
| --- | --- |
| 掌机没有发现电脑 | 点击 **检测并修复**。检查两端是否在同一路由器后面，访客网络或设备隔离可能阻止发现。也可在高级设置查看家庭网地址，在 LinDeck 手动添加。 |
| 服务已停止 | 点 **启动串流服务**。自动启动开关位于高级设置。设为手动只影响以后的开机启动。 |
| 已有管理账户 | 用原管理账户登录。只在认证成功后加密保存。旧版 API 不支持的操作可通过本机官方页面完成。 |
| 需要浏览器管理 | 对于自动创建的账户，先在高级设置点 **设置网页登录账户**。只有原登录仍可验证时才能更换。妥善保管自己的密码。删除 Windows 用户、清除 WinDeck 资料或轮换证书可能需要按官方说明恢复访问。 |
| 已配对设备 | 显示服务返回的名称、授权或停用状态。解除授权需确认，解除全部会额外明确告知所有设备需重新配对。游戏或桌面仍打开时暂停解除。 |
| 更新或修复按钮不可用 | 在掌机主动退出当前游戏或桌面。断开画面后会话仍可能保留。待服务明确空闲后重试。 |
| 安装或更新失败 | 先重新检测。网络或校验错误可重试下载，UAC 取消不会循环弹窗。已有残留、服务不完整或 Windows 策略阻止操作时，按提示使用官方安装器或系统设置。 |
| 画面异常或无声音 | 先打开显示器，检查显卡驱动、Windows 音频服务和播放设备。实际编码器需在 Sunshine 探测成功后确认。会话内音频路由由 Sunshine 和客户端决定。 |
| 不再使用 | 先结束会话。高级设置里可以停服务、改为手动或打开 Windows 已安装应用。卸载由 Windows 和原安装程序处理。WinDeck 不自动清除配置、授权、备份、系统规则或驱动。 |

## 与 LinDeck 的约定

- 客户端是 Flatpak `com.moonlight_stream.Moonlight`。沿用 Moonlight Qt 的 `pair <host>`、`list <host>`、`stream <host> <app>`。传入真实应用名，带空格的名字作为同一个参数传递。使用标准配对流程，四位码停留在掌机和本地授权界面，不需要 LinDeck 额外发送 PIN。
- 使用 Sunshine 自带的 `_nvstream._tcp.local` 广播，基准 HTTP 端口为 47989。自动发现由 Windows DNS 服务和 Sunshine 实现。WinDeck 不启动第二个广播器，没有自定义协议、外网中转或额外注册步骤。现有自定义端口不强行改写。
- 画质在 LinDeck 按电脑保存。常用组合为 1280×800 / 60 FPS / 15 Mbps，1280×720 / 60 FPS / 8 Mbps，1280×800 / 90 FPS / 25 Mbps（OLED），1920×1080 / 60 FPS / 30 Mbps。实际帧率还受屏幕、编码器和网络影响。
- 已配对设备的 `name`、`uuid`、`enabled` 来自 Sunshine。该版本没有提供逐台最后连接时间或逐台当前连接标志。WinDeck 只显示整台电脑的会话状态，无法确定时不做中断性维护。掌机连接后如需显示逐台实时状态，可在 LinDeck 本机记录，无需修改配对协议。

## Windows 端实现

核验基线为 [Sunshine v2026.914.233613](https://github.com/SunshineStream/Sunshine/releases/tag/v2026.914.233613)（`63d35f702ee9e362e43263742981836ec0710384`）与 [Moonlight Qt v6.2.0](https://github.com/moonlight-stream/moonlight-qt/tree/v6.2.0/app/cli)（`de2467e433821664cdd2224aad8c89a625be1ad9`）。原 LizardByte/Sunshine 链接已重定向。稳定版查询使用 GitHub 的固定仓库 ID `438803890`。

- [官方安装和驱动说明](https://github.com/SunshineStream/Sunshine/blob/v2026.914.233613/docs/getting_started.md) 和 [配置说明](https://github.com/SunshineStream/Sunshine/blob/v2026.914.233613/docs/configuration.md)。WinDeck 的自动安装面向 Windows 11 x64，不向 Windows ARM64、旧版系统或非标准安装投放 AMD64 MSI。
- [设备管理源码](https://github.com/SunshineStream/Sunshine/blob/v2026.914.233613/src/confighttp.cpp)、[配对与会话](https://github.com/SunshineStream/Sunshine/blob/v2026.914.233613/src/nvhttp.cpp)、[Windows 发现](https://github.com/SunshineStream/Sunshine/blob/v2026.914.233613/src/platform/windows/publish.cpp)、[官方应用模板](https://github.com/SunshineStream/Sunshine/blob/v2026.914.233613/src_assets/windows/assets/apps.json)。这些接口随官方版本变化。缺少字段、回复不明确或服务不可达时，按未知处理或引导到官方管理页。
- `src-tauri/src/streaming/` 实现本机检测、下载安装、管理员操作、接口调用和更新。入口限主窗口，复用 WinDeck 的提权通道、WinHTTP 流式下载、服务管理、DPAPI、SQLite 和 QuietShift 工作保护。操作串行执行。审计只记服务维护类型和结果。
- `src/views/StreamingView.svelte` 与 `src/components/panels/StreamingDialog.svelte` 负责状态、授权与确认。默认折叠技术信息，配对码按字符串处理。密钥、用户名和 PIN 不进入操作历史、启动参数、通知、日志、配置导出或 QuietShift 页面恢复数据。

### 安装、安全边界和恢复

1. 只采用 `Sunshine-Windows-AMD64-installer.msi`。元数据、稳定版标识、精确 URL、重定向域、体积、GitHub SHA-256、有效 Authenticode 发布者、MSI 产品和功能结构均须匹配。用户进程下载并标记互联网来源，管理员进程再查上游，复制到受保护的新目录并加读锁复验。发布者、包结构或来源变化时停止自动安装，维护者应先核对新版本。
2. 实际 MSI 的 `InstallExecuteSequence` 在 `UILevel <= 3` 下调用 `CA_SunshineInstallSilent`。WinDeck 使用 `msiexec /i <包> /qn /norestart ADDLOCAL=ALL REMOVE=CM_C_firewall MSIRESTARTMANAGERCONTROL=Disable`。保留官方服务、启动脚本和安装器自身的 PATH 处理，排除会宽泛放行程序的可选防火墙脚本。使用 Windows 正常提权，不禁用防护、不自动重启。服务为 `SunshineService`，路径为 `%ProgramFiles%\Sunshine\tools\sunshinesvc.exe`，配置在 `%ProgramFiles%\Sunshine\config`。旧 `SunshineSvc`、Apollo、未知服务程序及文件残留不会触发覆盖安装。
3. 仅为全新安装写入 `origin_web_ui_allowed = pc`、`upnp = disabled`、`gamepad_driver = all`、`dd_configuration_option = disabled`、`install_steam_audio_drivers = disabled`。保留官方自动编码选择。既有安装不重写这些值。WinDeck 不永久改变分辨率、主屏、刷新率、HDR 或默认声音设备。
4. 防火墙限定标准 Sunshine 程序、专用配置、LocalSubnet、入站且无边缘穿越。TCP 47984、47989、48010，UDP 47998–48000 和发现用 5353。管理端口 47990 不向网络放行。只修复自有缺失规则，冲突回撤本轮新增项，不覆盖第三方规则。原有外网规则或 UPnP 开关需要用户自行核对。
5. 只在回环上向本机服务发送管理请求。通过本地公开证书指纹校验 Schannel 对端，必要时经 Windows 授权读取公开证书，系统信任库不变。不会导出 Sunshine 私钥。账户凭据在 Windows 当前用户下经 DPAPI 加密，绑定服务证书。首次登录候选先加密暂存，避免丢失回执时重复设密。
6. 更新与 WinDeck 版本及 QuietShift 渠道独立。新建安装默认每天检查一次，原有安装由用户开启。自动安装需另行确认，只适用于 WinDeck 管理的标准安装。WinDeck 运行或驻留托盘时执行，每五分钟核对到期状态。失败一小时后可再检查，游戏、用户输入或不宜弹窗时推迟。自动维护要求用户至少一分钟无输入。已尝试的版本不会循环触发 UAC。
7. 更新前在 Program Files 下新建 `WinDeck-Sunshine-backup-<随机编号>`，仅管理员和 SYSTEM 可读取。对配置目录做有限备份，跳过日志，遇到链接、超限或不能安全复制时停止。停止服务前再次检查会话，停后核对备份；配置有变则取消并尝试重启。优先依靠 MSI 自身事务恢复，缺失文件只在权限可确认时补回，不覆盖已有新状态。安装异常且原程序仍在时尝试恢复原启动方式和服务。备份保留给管理员核对，无法保证第三方安装失败后一定恢复旧二进制。备份包含敏感资料，确认服务可用后由管理员按需清理，勿上传。

### 接口与手柄

| 操作 | 已核对的本机接口 |
| --- | --- |
| 判断会话 | HTTP 47989 的 `GET /serverinfo`。仅 `SUNSHINE_SERVER_FREE` 和 `currentgame=0` 同时满足才判定空闲。 |
| 初始化、授权 | HTTPS 47990 的 `GET /api/config`。只有明确返回 307 到 `/welcome` 才可首次创建账户。已有账户走 Basic 认证。通过 `POST /api/password` 初始化或在验证现有凭据后更换自动创建的账户。 |
| 写操作 | 已认证的操作先取 `GET /api/csrf-token`，通过 `X-CSRF-Token` 提交。禁止把凭据放在 URL 里。 |
| 掌机配对 | `GET /api/pin` 读取待授权请求，按局域网地址和请求 ID 过滤。提交前核对网络及唯一对应的请求。`POST /api/pin` 提交 `pairing_id`、`pin`、`name`，以返回的状态为准，不重发。 |
| 授权管理 | `GET /api/clients/list`，`POST /api/clients/unpair` 和 `POST /api/clients/unpair-all`。解除前检查会话，之后回读。 |
| 应用 | `GET /api/apps`。只向 `POST /api/apps` 发送 `index=-1` 的缺失官方入口。新装无 Steam 时仅预置 Desktop。 |
| 手柄 | `GET /api/virtual-input/status`，必要时读取 `GET /api/virtual-input/license` 的许可布尔值。 |

当前基线的 [Virtual HID](https://github.com/LizardByte/libvirtualhid/releases/tag/v2026.914.1218.10) 需要兼容驱动和付费机器许可。[ViGEmBus v1.22.0](https://github.com/nefarius/ViGEmBus/releases/tag/v1.22.0) 已结束维护，可用于 Xbox 360 和 DualShock 4 兼容模式。后者的旧发布页缺少 GitHub 文件摘要，WinDeck 固定已核实发布者、长度和 SHA-256。用户选择后才启动驱动安装程序，Windows 可能要求重启。不能根据驱动文件存在就认定手柄已经可用。

## 官方发布审查与镜像建议

当前仓库未找到现成的 GitCode 二进制镜像。WinDeck 直接获取官方原文件。没有在 WinDeck 仓库创建第三方 Release，也没有启用自动上传任务。

提供了只读检查脚本 `scripts/Check-SunshineRelease.ps1`，输出上游地址、版本、字节数、SHA-256、签名结论和许可链接。它不运行安装包，不写远程服务。可在独立的镜像审核仓库中按以下模板每日检查，审核仓库需同时具有脚本和 `src-tauri/src/streaming/verify.ps1`。

```yaml
name: Review Sunshine
on:
  workflow_dispatch:
  schedule:
    - cron: '17 2 * * *'
permissions:
  contents: read
jobs:
  check:
    runs-on: windows-latest
    steps:
      - uses: actions/checkout@v4
        with:
          persist-credentials: false
      - shell: pwsh
        run: ./scripts/Check-SunshineRelease.ps1
```

如后续批准镜像，建议采用以下步骤。

1. 将原始签名文件、上游标签和提交、SHA-256、署名、GPL-3.0 全文、构建说明、第三方声明和对应完整源码一起审查。参考[官方法律说明](https://github.com/SunshineStream/Sunshine/blob/v2026.914.233613/docs/legal.md) 和 [GPL-3.0 第 6 条](https://www.gnu.org/licenses/gpl-3.0.html#section6)。上游使用子模块，GitHub 默认源码压缩包不一定包含完整对应源码。确认编解码器及第三方再分发权利前，只提供原站链接。两种驱动需另做许可审查。
2. 审查任务和发布任务分开。发布任务从受保护环境取得目标镜像仓库的最小权限令牌，再次核对上游，按版本和摘要去重。同一版本内容变化时阻止覆盖。GitHub 使用独立仓库和 [Release API](https://docs.github.com/en/rest/releases/releases#create-a-release)，显式设 `make_latest: "false"`，不写入 WinDeck Release 或 QuietShift 分支。
3. GitCode 在独立仓库[创建发布](https://docs.gitcode.com/docs/apis/post-api-v-5-repos-owner-repo-releases)，按 tag 和文件名[申请上传地址](https://docs.gitcode.com/docs/apis/get-api-v-5-repos-owner-repo-releases-tag-upload-url)，使用返回的请求头 PUT 原文件。令牌、临时 URL 和上传头不得写入日志。上传后从两端回读并比较字节、SHA-256 和签名，均一致后才更新独立索引。
4. 客户端未来增加镜像时，仍需从可信来源取得版本和摘要，核对独立索引签名、有效期和版本单调性。下载失败可回退到官方源，校验不一致应中止。当前实现不信任任何未配置的镜像。

## 开发验证

在 Windows 上从仓库根目录执行。常规测试不安装服务或驱动。

```powershell
pnpm check
node --test tests/*.test.mjs
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib
python -B tests/streaming-loopback.py
pwsh -NoProfile -File tests/streaming-firewall.test.ps1
pwsh -NoProfile -File scripts/Check-SunshineRelease.ps1
pnpm tauri build --bundles nsis --ci
```

回环测试需要 Python、OpenSSL 和本机 Rust 环境，使用两个随机回环端口、一次性证书和单独的数据库。它覆盖管理接口契约，不模拟 Moonlight 视频流。防火墙测试将 COM 对象替换成内存集合。要另外核对下载好的真实安装包，可将官方发布元数据保存为 `latest.json`，与上述三份原名安装包放在同一临时目录。把 `WINDECK_SUNSHINE_TEST_DIR` 指向该目录，设置 `WINDECK_SUNSHINE_TEST_DOWNLOAD=yes` 可额外测试在线下载，然后运行 `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib streaming::tests::official_packages_read_only -- --ignored --exact`。

### 本次本机验收

- Svelte 类型检查无错误和警告。91 项 Node 测试通过。Rust 常规测试 333 项通过、21 项默认忽略，其中两项串流专项另行执行通过。
- 本机服务和网络仅作只读检测。Rust 在线获取的官方稳定版 MSI 与独立 PowerShell 审查结果相同，版本 `2026.914.233613`，大小 33,710,080 字节，SHA-256 为 `1d7fed8beecd5889dc7ff14cf9f42d6d38f37c3066c13c6c2a5f4e91847e0ccf`。两种手柄安装包也已核对长度、SHA-256 和发布者。三个第三方安装程序均未运行。
- 在回环 HTTPS 服务中验证首次初始化、已有账户、错误证书、公网地址过滤、一次性配对、应用补缺和撤销。内存防火墙规则测试在 Windows PowerShell 5.1 和 PowerShell 7 中通过。临时文件测试覆盖备份变更检测、仅补回缺失文件和清理新装默认值。
- 模拟界面验证首次取消、PIN 前置零、请求过期、双击、游戏中禁止维护、单台和全部撤销、更新选择及 Apollo 冲突。未连接真实掌机。
- 本地构建未签名的 Windows x64 NSIS 包。解包核对应用和 64 份 QuietShift 引导资源。Defender 1.469.20.0 扫描安装包、内置应用、独立程序和引导资源均未报告威胁。使用私有 Windows 桌面、独立资料和解出的 WinDeck 程序验证直接进入串流中心、从分类再次进入、取消安装、展示真实只读检测结果、在线查询更新说明和保留检查结果。未运行 WinDeck 安装包。

### 仍需 Windows 测试机与 Steam Deck 联调

- 在干净 Windows 11 x64 测试机上确认实际 UAC、MSI 组件选择、服务路径、家庭专用规则、管理口隔离、开机启动和卸载。分别测试拒绝 UAC、断网、安装失败和已有 Apollo。
- 在真实局域网检查有线 PC 与无线 Deck 的自动发现、多端同时配对、错误 PIN、撤销授权和重连。用 Desktop 和 Steam Big Picture 分别验证图像、控制、音频、结束会话及重启后的授权保留。
- 对不同 GPU、显示器和手柄驱动验证实际编码及四种画质。对正在游戏、空闲和升级中断分别验证等待、MSI 回退、设置与配对保留。未获许可时不要在日常使用的电脑做这些系统级试验。
