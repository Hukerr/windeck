# WinDeck 的 iPhone 镜像接收器

本地 Windows x64 体验版。路径为「显示与外设 → iPhone 镜像」。可在首页的「自定义 → 功能直达」中添加快捷方式。打开面板只检查接收器是否存在和电脑的蓝牙能力。接收器、蓝牙配对、传送输入分别由用户开启。

## 试用与排查

1. 用普通权限打开体验版。手机连接 Wi-Fi，电脑可接同一路由器的网线。保持 iPhone 解锁。确认是可信的家庭网络后，先选「流畅」，再点击「开始接收投屏」。若出现防火墙提示，仅在可信的专用网络允许接收器通信。
2. 在 iPhone 控制中心打开「屏幕镜像」，选取窗口显示的 `WinDeck-xxxx`，在手机上输入镜像窗口里的四位码。每次启动名称可能变化。若列表没有电脑，检查同一局域网、访客隔离、VPN 对本地组播的限制及防火墙。首次连接不需要安装手机应用。
3. 只看画面可跳过蓝牙。需要操作时，打开镜像窗口的「控制 → 开启蓝牙配对」，等到窗口显示「等待 iPhone 配对并连接」，再到 iPhone「设置 → 蓝牙」选择电脑名称，核对两端的配对提示。AirPlay 和蓝牙分别建立连接。确认窗口显示的设备名属于正在投屏的手机，再点「确认是这台 iPhone，开始控制」。如果出现广播失败提示，先检查电脑蓝牙，再点「重试蓝牙」，投屏可以继续。
4. 直接触控模式尝试开启 iPhone「设置 → 辅助功能 → 缩放」，保持 1 倍。兼容鼠标模式需开启「辅助功能 → 触控 → 辅助触控」，以手机上的指针为准。按键按物理键盘发送，输入法由 iPhone 决定。按 Esc 或切到其他窗口退出控制。关闭镜像窗口停止接收和蓝牙服务，系统配对记录由 Windows 和 iOS 管理。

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

- `mirror::receiver::tests::local_video_preflight` 需要本地打包目录。以先于网络服务的预检路径验证插件和子进程。`mirror::hid::tests::provision_without_advertising` 需要支持 BLE 外设模式且蓝牙已开启的 Windows 电脑，只创建服务，不广播。另一个本机测试 `mirror::hid::tests::check_advertising` 还需要显式设置 `WINDECK_BLE_CHECK=1`。它会短暂广播蓝牙键鼠服务，检查启动能否稳定进入等待配对状态，不确认配对或发送按键。
- `node --test tests/mirror*.test.mjs` 检查入口、裁切、黑边、坐标、键盘映射、蓝牙状态、H.264 参考帧丢失和关键帧恢复。可用隔离配置在 Windows 上核对窗口关闭、未知插件和清单丢失。真实 iPhone 验收需另外检查发现、配对码、画面旋转、点击、滑动、键盘、失焦及断开后的行为。
- 独立接收器通过子进程标准输出发送事件，帧仅在内存中传递。普通日志与此管道隔离。5 分钟未连接自动结束，画面超过 8 秒未刷新则暂停输入。只向当次确认且已配对的唯一订阅设备发送报告。关闭窗口或退出主进程后回收接收器。
- HID 报告描述符改编自 [IceScreenTouch](https://github.com/shinplaster/IceScreenTouch)，其 MIT 声明位于 `src-tauri/src/mirror/IceScreenTouch.LICENSE`。交付体验版要附上该声明及独立接收器和依赖的许可材料。
