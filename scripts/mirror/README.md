# WinDeck 的 iPhone 镜像接收器

本地 Windows x64 体验版。路径为「显示与外设 → iPhone 镜像」。可在首页的「自定义 → 功能直达」中添加快捷方式。打开面板只检查接收器是否存在和电脑的蓝牙能力。接收器、蓝牙配对、传送输入分别由用户开启。

## 试用与排查

1. 用普通权限打开体验版。手机连接 Wi-Fi，电脑可接同一路由器的网线。保持 iPhone 解锁。确认是可信的家庭网络后，先选「流畅」，再点击「开始接收投屏」。若出现防火墙提示，仅在可信的专用网络允许接收器通信。
2. 在 iPhone 控制中心打开「屏幕镜像」，选取窗口显示的 `WinDeck-xxxx`，在手机上输入镜像窗口里的四位码。每次启动名称可能变化。若列表没有电脑，检查同一局域网、访客隔离、VPN 对本地组播的限制及防火墙。首次连接不需要安装手机应用。
3. 只看画面可跳过蓝牙。需要操作时，在镜像窗口点「控制 → 开启蓝牙配对」。在 iPhone「设置 → 蓝牙」下选择这台电脑，核对两端的配对提示。等窗口显示手机名称，确认它属于正在投屏的手机，再点「确认是这台 iPhone，开始控制」。
4. 直接触控模式尝试开启 iPhone「设置 → 辅助功能 → 缩放」，保持 1 倍。兼容鼠标模式需开启「辅助功能 → 触控 → 辅助触控」，以手机上的指针为准。按键按物理键盘发送，输入法由 iPhone 决定。按 Esc 或切到其他窗口退出控制。关闭镜像窗口停止接收和蓝牙服务，系统配对记录由 Windows 和 iOS 管理。

## iPhone 已显示蓝牙连接，窗口仍无法控制

AirPlay 传画面，蓝牙低功耗键鼠服务传输入。Windows 可能已经通过普通蓝牙连接了手机。WinDeck 只在有一台已配对设备接通了输入服务、能核实名称且用户确认后才转发操作。

- 显示「普通蓝牙已连接，键鼠未接通」或「已有配对记录」时，点「控制」。若看到「连接已配对的 iPhone」，核对名称后点击，在手机解锁状态下停留在「设置 → 蓝牙」。WinDeck 会向 Windows 请求连接对应的低功耗蓝牙设备，等待约 20 秒。点「取消尝试并关闭蓝牙控制」可以提前结束，保留投屏。
- 若未出现连接按钮、连接超时或 Windows 无法主动连接，在 iPhone「设置 → 蓝牙 → 其他设备」找同名电脑，若有就选择它，核对两端的配对提示。只有 Windows 低功耗蓝牙已配对列表中名称含 iPhone 或 iPad 且名称唯一的记录才会出现按钮。普通蓝牙连接本身不能接收键鼠。
- 若提示「蓝牙已响应，iPhone 未接入键鼠」，表示本次低功耗连接有响应，但手机未启用输入通知。保持 WinDeck 控制开启，从手机连接指针设备。若连接的设备与主动选择的记录不符，WinDeck 会阻止控制。断开其他输入设备后再点「重新广播」。
- 也可以按[苹果的指针连接说明](https://support.apple.com/zh-cn/111775)，在 iPhone「设置 → 辅助功能 → 触控 → 辅助触控 → 设备 → 蓝牙设备」中选择电脑，开启辅助触控。接通后在 WinDeck 选「兼容鼠标」。低功耗蓝牙已连接但没有指针时，也可通过此入口连接。
- 在手机上找不到电脑时，点「重新广播」，保持手机解锁再查看。它只重建本窗口的键鼠服务，保留画面和系统配对。广播失败时先检查电脑蓝牙，再点「重试蓝牙」。
- 普通蓝牙和低功耗连接提示仅根据 Windows 已配对列表中名称含 iPhone 或 iPad 的端点判断。改名的手机可能没有提示，多台设备时也可能对应其他手机。程序不会根据名称或历史配对自动选择控制对象。若有多个键鼠订阅者，先断开其他订阅设备。

## 选择画面模式

- 「流畅」为默认模式，向 iPhone 请求最高 1600 × 900、60 帧/秒。优先用它测试滑动和打字。
- 「高清」请求最高 1920 × 1080、60 帧/秒。以上两档把 H.264 直接交给 WebView2 解码。网络或解码出现中断时，等待新的关键帧再继续显示。
- 「兼容」请求最高 1280 × 720、30 帧/秒，改由接收器解码。前两档无画面时可选此模式。切换模式需要先结束投屏，再重新连接。

窗口顶部显示最近的实际绘制帧率。手机画面静止、网络和电脑性能都会影响读数。无声音、录屏、剪贴板同步或后台解锁。受保护视频可能黑屏。iOS 版本、设备订阅的蓝牙报告及应用本身都可能限制可用操作。若画面暂停，先在手机上唤醒或滑动，再重新确认控制。

## 维护者构建

主程序使用仓库的 Windows/Tauri 工具链。接收器是单独编译的 [UxPlay 1.74](https://github.com/FDH2/UxPlay/tree/026f9ba0a59d41002958e32f594c50d4be12c687) GPL 程序。使用新的源码目录。`prepare.py` 只接受预期的源码片段，会就地改动文件。修改涉及视频输出、状态事件、随机码生成失败时退出，以及优先选用物理以太网或 Wi-Fi 进行本机发现。采用内置 mDNS，无须安装 Bonjour。

以下 PowerShell 示例在仓库根目录执行。先备好 Python 3.10+、CMake、Git 和 MSYS2 UCRT64 的 gcc、binutils、ninja、pkgconf、libplist、OpenSSL 3 或更高版本、GLib、GStreamer 与 base/good/bad 插件和开发文件、OpenH264、libjpeg-turbo。按本机工具链路径调整 `$ucrt`。

```powershell
$work = Join-Path $env:TEMP (New-Guid).Guid
$ucrt = 'C:\msys64\ucrt64'
$src = Join-Path $work 'ux'
$build = Join-Path $work 'build'
$runtime = Join-Path $work 'receiver'
$env:PATH = "$ucrt\bin;$env:PATH"
$env:PKG_CONFIG_LIBDIR = "$ucrt\lib\pkgconfig"
git clone https://github.com/FDH2/UxPlay.git $src
git -C $src checkout --detach 026f9ba0a59d41002958e32f594c50d4be12c687
python scripts/mirror/prepare.py $src
cmake -S $src -B $build -G Ninja -DCMAKE_C_COMPILER=gcc -DCMAKE_CXX_COMPILER=g++ -DCMAKE_BUILD_TYPE=Release "-DCMAKE_PREFIX_PATH=$ucrt" "-DOPENSSL_ROOT_DIR=$ucrt" -DUSE_MDNS=1 -DCMAKE_EXE_LINKER_FLAGS=-s
cmake --build $build
$hash = python scripts/mirror/stage.py $ucrt "$build\uxplay.exe" $runtime
if ($LASTEXITCODE -ne 0 -or $hash -notmatch '^[a-f0-9]{64}$') { throw 'Receiver staging failed' }
$env:WINDECK_RECEIVER_SHA256 = $hash
$env:WINDECK_TEST_RECEIVER = $runtime
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib mirror:: -- --include-ignored --test-threads=1
pnpm tauri build --no-bundle
```

在新目录下并排放置 `src-tauri/target/release/windeck.exe` 和整个 `receiver/`。只在编译时读取清单摘要。运行时不从 PATH 搜索程序，不自动下载组件。缺少编译时摘要的普通构建无法启动接收器。更换运行库时要从干净目录重新生成清单并编译。现有单文件更新通道不会分发这个目录。发布前需另外处理运行库与主程序的配套更新、许可证和对应源代码。

## 检查边界

- `mirror::receiver::tests::local_video_preflight` 需要本地打包目录。以先于网络服务的预检路径验证插件和子进程。`mirror::hid::tests::provision_without_advertising` 需要支持 BLE 外设模式且蓝牙已开启的 Windows 电脑，只创建服务，不广播。另一个本机测试 `mirror::hid::tests::check_advertising` 还需要显式设置 `WINDECK_BLE_CHECK=1`。它会短暂广播蓝牙键鼠服务，检查首次启动和重新广播能否进入可发现状态，不确认配对或发送按键。`mirror::hid::link::tests::system_links` 只读查询当前蓝牙连接和已配对记录，测试输出不含名称和地址。
- 只有用户在前台镜像窗口点击配对记录，程序才对重新验证过的设备标识发起 [GattSession.MaintainConnection](https://learn.microsoft.com/en-us/uwp/api/windows.devices.bluetooth.genericattributeprofile.gattsession.maintainconnection) 请求。连接超时、关闭服务或重建广播会释放本次请求，已提交的系统连接操作可能稍后才结束。成功时仅为本次键鼠会话保留连接，不自动重连，不代为配对，不读写手机端特征值。这个请求无法强制 iOS 订阅电脑的键鼠服务。
- `node --test tests/mirror*.test.mjs` 检查入口、裁切、黑边、坐标、键盘映射、蓝牙状态、H.264 参考帧丢失和关键帧恢复。可用隔离配置在 Windows 上核对窗口关闭、未知插件和清单丢失。真实 iPhone 验收需另外检查发现、配对码、画面旋转、点击、滑动、键盘、失焦及断开后的行为。
- 独立接收器通过子进程标准输出发送事件，帧仅在内存中传递。普通日志与此管道隔离。5 分钟未连接自动结束，画面超过 8 秒未刷新则暂停输入。只向当次确认且已配对的唯一订阅设备发送报告。关闭窗口或退出主进程后回收接收器。
- HID 报告描述符改编自 [IceScreenTouch](https://github.com/shinplaster/IceScreenTouch)，其 MIT 声明位于 `src-tauri/src/mirror/IceScreenTouch.LICENSE`。交付体验版要附上该声明及独立接收器和依赖的许可材料。
