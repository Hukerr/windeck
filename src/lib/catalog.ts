import type { NativeToolId, RouteId } from './types';
import { hasMirrorReceiver } from './mirror-build.ts';

export interface NativeShortcut {
  id: NativeToolId;
  label: string;
  hint: string;
}

export interface ModuleMeta {
  id: RouteId;
  group: 'core' | 'manage' | 'advanced' | 'base';
  code: string;
  label: string;
  shortDesc: string;
  phase: 'Phase 0' | 'Phase 1' | 'Phase 2' | 'Phase 3';
  ready: boolean;
  keywords: string[];
  scatteredEntries: string[];
  plannedFeatures: {
    title: string;
    detail: string;
    risk: 'safe' | 'elevated' | 'high';
  }[];
  nativeTools: NativeShortcut[];
  note?: string;
}

export const MODULE_GROUPS: { id: ModuleMeta['group']; label: string }[] = [
  { id: 'core', label: '核心控制' },
  { id: 'manage', label: '系统管理' },
  { id: 'advanced', label: '进阶调优' },
  { id: 'base', label: '安全与底座' },
];

export const MODULES: ModuleMeta[] = [
  {
    id: 'overview',
    group: 'core',
    code: 'I',
    label: '总览与场景',
    shortDesc: '实时硬件状态、一键综合体检、场景方案切换与常用控制入口',
    phase: 'Phase 0',
    ready: true,
    keywords: ['总览', '仪表盘', '场景', '体检', '健康检查', 'dashboard', 'profile', '内存', '咖啡因', '状态', '自定义组件', '组件', '卡片', 'widget', 'bento', '首页布局'],
    scatteredEntries: ['任务管理器', '设置 → 系统', '电源选项'],
    plannedFeatures: [],
    nativeTools: [
      { id: 'task_manager', label: '任务管理器', hint: 'taskmgr.exe' },
      { id: 'resource_monitor', label: '资源监视器', hint: 'resmon.exe' },
    ],
  },
  {
    id: 'startup',
    group: 'core',
    code: 'A',
    label: '开机自启动',
    shortDesc: '聚合 7 大来源（注册表 / 文件夹 / 计划任务 / UWP）',
    phase: 'Phase 1',
    ready: true,
    keywords: ['自启', '开机', 'startup', 'run', 'autorun', '延迟启动', '注册表'],
    scatteredEntries: [
      '任务管理器 → 启动应用',
      '设置 → 应用 → 启动',
      'shell:startup / shell:common startup',
      'HKCU / HKLM / WOW6432Node Run & RunOnce',
      'StartupApproved 禁用表',
      '任务计划程序 (AtLogOn / AtStartup)',
    ],
    plannedFeatures: [
      { title: '7 大来源聚合扫描', detail: '统一列出注册表、启动目录、任务计划与 UWP 启动项，附路径校验与发布者信息', risk: 'safe' },
      { title: '软禁用与一键恢复', detail: '禁用时保留原始启动项快照，避免直接硬删后找不回命令参数', risk: 'elevated' },
      { title: '新增自定义 / 延迟启动', detail: '支持参数、工作目录、延迟 N 秒启动及计划任务免弹窗管理员自启', risk: 'elevated' },
      { title: '失效与残留项清理', detail: '标红目标 exe 已不存在的僵尸启动项，批量备份清理', risk: 'elevated' },
    ],
    nativeTools: [
      { id: 'task_manager', label: '任务管理器', hint: 'taskmgr.exe' },
      { id: 'startup_folder_user', label: '用户启动文件夹', hint: 'shell:startup' },
      { id: 'task_scheduler', label: '任务计划程序', hint: 'taskschd.msc' },
      { id: 'registry_editor', label: '注册表编辑器', hint: 'regedit.exe' },
    ],
  },
  {
    id: 'power',
    group: 'core',
    code: 'B',
    label: '电源与休眠唤醒',
    shortDesc: '电源方案、S3/S4 超时、快速启动、防休眠与唤醒防误触',
    phase: 'Phase 1',
    ready: true,
    keywords: ['电源', '睡眠', '休眠', '快速启动', 'power', 'sleep', 'hibernate', '唤醒', 'lastwake', '鼠标唤醒', '卓越性能', 's3'],
    scatteredEntries: [
      '设置 → 系统 → 电源',
      '旧版控制面板 → 电源选项 / 高级电源设置',
      '选择电源按钮的功能',
      '设备管理器逐个键鼠/网卡电源管理页',
      'powercfg 命令行',
    ],
    plannedFeatures: [
      { title: '电源方案与卓越性能', detail: '切换平衡 / 高性能 / 节能，一键解锁「卓越性能」与编辑常用细项', risk: 'elevated' },
      { title: '息屏 / S3 睡眠 / S4 休眠超时', detail: '针对台式机自动隐藏电池与合盖项，一页调整全部交流超时', risk: 'safe' },
      { title: '休眠文件与快速启动开关', detail: '控制 hiberfil.sys 模式与 HiberbootEnabled，联动提示对 WOL 的影响', risk: 'elevated' },
      { title: '单设备唤醒开关与诊断', detail: '一键开关鼠标/键盘/网卡/USB4 的唤醒权限，查看上次唤醒原因与阻止睡眠进程', risk: 'elevated' },
    ],
    nativeTools: [
      { id: 'power_options', label: '旧版电源选项', hint: 'powercfg.cpl' },
      { id: 'device_manager', label: '设备管理器', hint: 'devmgmt.msc' },
    ],
    note: '提示：「临时防休眠（咖啡因模式）」已在 Phase 0 落地，可在「总览与场景」或系统托盘右键菜单直接启用。',
  },
  {
    id: 'schedule',
    group: 'core',
    code: 'C',
    label: '定时开关机与唤醒',
    shortDesc: '倒计时动作、一键进 BIOS、周期开关机与 S3/S4 定时唤醒',
    phase: 'Phase 1',
    ready: true,
    keywords: ['定时', '关机', '重启', '自动开机', 'bios', 'uefi', 'shutdown', 'wake', 'rtc', 'wol', '倒计时'],
    scatteredEntries: ['shutdown 命令行', '任务计划程序 (taskschd.msc)', '电源唤醒定时器', '主板 UEFI BIOS APM'],
    plannedFeatures: [
      { title: '即刻 / 倒计时电源操作', detail: '关机、重启、重启直进 UEFI BIOS、睡眠、休眠、锁屏、仅熄屏与取消关机', risk: 'elevated' },
      { title: '\\PCControl\\ 定时任务托管', detail: '一次性 / 每天 / 工作日 / 自定义周期，支持空闲检测与进程白名单顺延', risk: 'elevated' },
      { title: 'S3 / S4 纯软件定时唤醒', detail: '通过 WakeToRun + RTCWAKE 校验实现休眠/睡眠状态到点自动唤醒', risk: 'elevated' },
      { title: 'S5 完全关机开机指引与 WOL', detail: '清晰标注华硕 Z890 BIOS RTC / WOL / 来电自启配置步骤，并支持直进 BIOS', risk: 'safe' },
    ],
    nativeTools: [
      { id: 'task_scheduler', label: '任务计划程序', hint: 'taskschd.msc' },
      { id: 'power_options', label: '电源选项', hint: 'powercfg.cpl' },
    ],
    note: '硬件边界：完全断电关机 (S5) 无法由软件直接改写主板 BIOS RTC 闹钟；S3 睡眠与 S4 休眠支持纯软件定时唤醒。',
  },
  {
    id: 'services',
    group: 'manage',
    code: 'D',
    label: '服务与计划任务',
    shortDesc: '隔离保护微软核心服务，精简第三方驻留服务与更新任务',
    phase: 'Phase 2',
    ready: true,
    keywords: ['服务', 'service', '计划任务', 'schtasks', '后台', '驻留', '禁用服务'],
    scatteredEntries: ['services.msc', 'msconfig', 'taskschd.msc'],
    plannedFeatures: [
      { title: '核心服务安全隔离', detail: '默认隐藏/保护微软关键系统服务，优先聚焦第三方后台服务', risk: 'high' },
      { title: '启停与启动类型切换', detail: '支持自动 / 延迟自动 / 手动 / 禁用，改动前自动写入快照可一键回滚', risk: 'high' },
      { title: '计划任务聚合管理', detail: '分组展示本软件托管任务与第三方驻留更新任务，查看上次返回码', risk: 'elevated' },
    ],
    nativeTools: [
      { id: 'services', label: '服务管理器', hint: 'services.msc' },
      { id: 'task_scheduler', label: '任务计划程序', hint: 'taskschd.msc' },
    ],
  },
  {
    id: 'network',
    group: 'manage',
    code: 'E',
    label: '网络与远程连接',
    shortDesc: '梯子分软件流量统计、IP 监控、宽带/DNS 测速、Ping 抖动、Hosts 与端口',
    phase: 'Phase 2',
    ready: true,
    keywords: ['网络', '网卡', '梯子', '代理流量', '流量统计', '软件流量', '流量排行', 'tun', 'v2rayn', 'sing-box', 'clash', 'mihomo', 'etw', '宽带测速', '网速测试', 'speedtest', 'dns', '测速', 'wifi', '密码', '流量', '监控', 'ip 监控', 'ip监控', '公网ip', '修复', 'winsock', 'ip', '代理', 'proxy', 'hosts', '端口', 'port', 'rdp', '远程桌面', 'wol', '防火墙', '蓝牙'],
    scatteredEntries: ['ncpa.cpl', 'hosts 文件', 'netstat / taskkill', 'wf.msc 高级防火墙', '系统属性 → 远程'],
    plannedFeatures: [
      { title: '网卡与 DNS 预设切换', detail: '管理有线 2.5G / Wi-Fi 7 / 虚拟网卡，一键切换 DHCP、预设 DNS 与刷新缓存', risk: 'high' },
      { title: '代理与 Hosts 可视化分组', detail: '系统代理开关与 Hosts 规则分组启用/禁用，修改前强制备份原文件', risk: 'elevated' },
      { title: '端口占用排查与结束', detail: '秒查占用端口的进程名与路径，支持一键定位或结束进程', risk: 'elevated' },
      { title: 'RDP / 防火墙 / WOL 体检', detail: '远程桌面一键开关、防火墙快捷放行、WOL 网卡魔术封包体检与局域网发包', risk: 'high' },
    ],
    nativeTools: [
      { id: 'network_adapters', label: '网络连接', hint: 'ncpa.cpl' },
      { id: 'firewall', label: '高级安全防火墙', hint: 'wf.msc' },
      { id: 'system_properties', label: '系统属性（远程）', hint: 'sysdm.cpl' },
    ],
  },
  {
    id: 'streaming',
    group: 'manage',
    code: 'N',
    label: '串流中心',
    shortDesc: '在 Steam Deck 上玩电脑游戏，或使用 Windows 桌面',
    phase: 'Phase 2',
    ready: true,
    keywords: ['串流', 'Steam Deck', '掌机', '桌面', '游戏', '配对', 'LinDeck', 'Sunshine', 'Moonlight', 'streaming'],
    scatteredEntries: ['Sunshine'],
    plannedFeatures: [],
    nativeTools: [],
  },
  {
    id: 'display',
    group: 'manage',
    code: 'F',
    label: '显示、声音与自检',
    shortDesc: '多屏布局、15 秒防黑屏恢复、DDC 亮度、音频、坏点与键盘测试',
    phase: 'Phase 2',
    ready: true,
    keywords: ['显示', '多屏', '虚拟屏', '分辨率', '刷新率', '亮度', 'ddc', 'hdr', '夜间模式', '音频', '声音', '音量', '坏点', '漏光', '屏幕检测', '键盘测试', '按键'],
    scatteredEntries: ['设置 → 显示', 'NVIDIA 控制面板', '设置 → 声音', '音量合成器', 'mmsys.cpl'],
    plannedFeatures: [
      { title: '多屏布局预设一键切换', detail: '保存并切换「本地物理屏」与「远程虚拟屏」组合、主屏、分辨率与刷新率', risk: 'safe' },
      { title: '外接屏 DDC/CI 亮度对比度', detail: '无需按显示器物理按键，直接调节硬件亮度与对比度', risk: 'safe' },
      { title: 'HDR / 夜间模式开关', detail: '常用显示观感参数集中开关', risk: 'safe' },
      { title: 'WASAPI 音频设备与应用音量', detail: '默认输入/输出设备一键切换及单应用独立静音/音量滑块', risk: 'safe' },
    ],
    nativeTools: [
      { id: 'display_settings', label: 'Windows 显示设置', hint: 'ms-settings:display' },
      { id: 'sound_settings', label: '旧版声音面板', hint: 'mmsys.cpl' },
    ],
  },
  {
    id: 'software',
    group: 'manage',
    code: 'K',
    label: '软件、驱动与组件',
    shortDesc: '应用清理与卸载、WinGet 升级与迁移、预装应用、驱动和可选功能',
    phase: 'Phase 3',
    ready: true,
    keywords: ['软件', 'winget', '升级', '更新', '卸载', '导出', '迁移', '装机', 'uwp', 'appx', '预装', 'debloat', '商店', '驱动', '备份', 'driver', 'driverstore', 'pnputil', 'nvidia', '可选功能', 'hyper-v', '沙盒', '运行库', 'vc++', 'dotnet', 'directx'],
    scatteredEntries: ['设置 → 应用', 'winget CLI', 'pnputil / DriverStore', '启用或关闭 Windows 功能'],
    plannedFeatures: [],
    nativeTools: [
      { id: 'device_manager', label: '设备管理器', hint: 'devmgmt.msc' },
    ],
  },
  {
    id: 'hardware',
    group: 'advanced',
    code: 'L',
    label: '硬件、磁盘与清理',
    shortDesc: '完整硬件配置单、硬盘 SMART/TRIM、大文件分析、国产/AI 缓存与内存释放',
    phase: 'Phase 3',
    ready: true,
    keywords: ['硬件', '配置单', '主板', '显卡', '内存条', '磁盘', '硬盘', 'smart', 'nvme', 'ssd', 'trim', '温度', '寿命', '空间', '大文件', '文件夹大小', '缓存', '清理', '垃圾', '微信', 'qq', 'ollama', 'cursor', 'claude', 'steam', 'nvidia', 'chrome', 'edge', 'vscode', 'npm', 'pip', '内存', 'ram', '备用列表', 'standby', 'cpu', '防卡顿', '卡顿', '鼠标卡顿', 'probalance', 'cargo', '压缩内存', '留核', '悬浮球'],
    scatteredEntries: ['CrystalDiskInfo / Get-PhysicalDisk', '优化驱动器 (defrag)', '设置 → 存储', '任务管理器 → 内存'],
    plannedFeatures: [],
    nativeTools: [
      { id: 'disk_management', label: '磁盘管理', hint: 'diskmgmt.msc' },
      { id: 'resource_monitor', label: '资源监视器', hint: 'resmon.exe' },
    ],
  },
  {
    id: 'toolbox',
    group: 'advanced',
    code: 'M',
    label: '实用工具箱',
    shortDesc: '文件占用解除、窗口置顶/透明/无边框管理、外部绿色工具收录',
    phase: 'Phase 3',
    ready: true,
    keywords: ['工具箱', '占用', '解锁', '删不掉', 'locksmith', '句柄', '窗口', '置顶', '透明', '无边框', '穿透', '隐藏窗口', '绿色工具', '便携', '启动器', 'external'],
    scatteredEntries: ['PowerToys File Locksmith', 'AlwaysOnTop', '桌面杂乱的绿色软件文件夹'],
    plannedFeatures: [],
    nativeTools: [
      { id: 'task_manager', label: '任务管理器', hint: 'taskmgr.exe' },
    ],
  },
  {
    id: 'system',
    group: 'advanced',
    code: 'H',
    label: '系统偏好与修复',
    shortDesc: 'SFC/DISM 一键修复、Win11 外观与游戏微调、右键菜单、环境变量与 WSL2',
    phase: 'Phase 3',
    ready: true,
    keywords: ['修复', 'sfc', 'dism', 'winsxs', '图标缓存', '白纸', '更新重置', 'hags', 'mpo', '游戏模式', 'vbs', '环境变量', 'env', 'path', '右键', '菜单', '经典右键', '26h2', '终端', '在终端中打开', 'sendto', 'winx', '扩展名', '主题', '存储', '清理', '虚拟内存', 'wsl', 'wslconfig', '系统工具'],
    scatteredEntries: ['sysdm.cpl 环境变量', '资源管理器选项', '注册表外观项', '%USERPROFILE%\\.wslconfig', '设置 → 存储'],
    plannedFeatures: [
      { title: '环境变量 PATH 可视化编辑', detail: '按行拆分、去重、无效路径标红，改前自动生成回滚快照', risk: 'elevated' },
      { title: 'Win11 常用外观偏好', detail: '经典右键菜单（兼容 Win11 26H2 双引擎）、右键在终端中打开、文件扩展名、隐藏文件、任务栏与深浅色切换', risk: 'safe' },
      { title: '存储与缓存清理', detail: '按磁盘查看临时文件、更新缓存与回收站，确认后清理', risk: 'elevated' },
      { title: 'WSL2 快捷控制面板', detail: '查看运行中发行版、一键 wsl --shutdown 释放内存、可视化编辑 .wslconfig', risk: 'safe' },
    ],
    nativeTools: [
      { id: 'environment_variables', label: '环境变量', hint: 'sysdm.cpl' },
      { id: 'disk_management', label: '磁盘管理', hint: 'diskmgmt.msc' },
      { id: 'event_viewer', label: '事件查看器', hint: 'eventvwr.msc' },
      { id: 'registry_editor', label: '注册表编辑器', hint: 'regedit.exe' },
    ],
  },
  {
    id: 'security',
    group: 'advanced',
    code: 'G',
    label: '安全与更新策略',
    shortDesc: 'UAC、暂停更新、Defender 状态、AI/Bing/广告去噪、证书拦截与隐私',
    phase: 'Phase 3',
    ready: true,
    keywords: ['安全', '更新', 'update', 'uac', 'defender', '排除目录', '证书', '拦截', '流氓软件', '签名', '锁屏', '密码', '隐私', 'bing', 'copilot', 'recall', '遥测', '广告', '去噪', '勿扰', '组策略'],
    scatteredEntries: ['netplwiz', 'gpedit.msc 组策略', 'Windows 安全中心', '设置 → Windows 更新 / 隐私'],
    plannedFeatures: [
      { title: '登录与锁屏策略', detail: '唤醒后免密/锁屏超时与屏幕保护集中管理', risk: 'elevated' },
      { title: 'Windows 更新策略控制', detail: '暂停更新、活跃时间设置、禁止更新后无人值守自动重启', risk: 'high' },
      { title: 'Microsoft Defender 防护状态', detail: '查看实时防护状态，按需只读查看排除项', risk: 'safe' },
      { title: '隐私与通知勿扰开关', detail: '专注助手、剪贴板历史、开始菜单与锁屏推荐开关', risk: 'safe' },
    ],
    nativeTools: [
      { id: 'windows_update', label: 'Windows 更新', hint: 'ms-settings:windowsupdate' },
      { id: 'group_policy', label: '本地组策略', hint: 'gpedit.msc' },
    ],
  },
  {
    id: 'audit',
    group: 'base',
    code: 'J',
    label: '审计、回滚与蓝屏',
    shortDesc: 'SQLite 操作日志与一键撤销、系统还原点、蓝屏 (BSOD) 与崩溃解读',
    phase: 'Phase 0',
    ready: true,
    keywords: ['审计', '日志', '快照', '回滚', '撤销', '蓝屏', 'bsod', 'minidump', '崩溃', '重启', 'audit', 'snapshot', 'rollback', '测试', 'ping', 'uac'],
    scatteredEntries: ['无（Windows 原生修改大多无统一撤销日志）'],
    plannedFeatures: [],
    nativeTools: [
      { id: 'event_viewer', label: '事件查看器', hint: 'eventvwr.msc' },
      { id: 'system_properties', label: '系统保护（还原点）', hint: 'sysdm.cpl' },
    ],
  },
  {
    id: 'settings',
    group: 'base',
    code: '⚙',
    label: '软件设置',
    shortDesc: '语言切换、托盘销毁 WebView2 策略、UAC 短时授权窗、主题与数据库信息',
    phase: 'Phase 0',
    ready: true,
    keywords: ['设置', '偏好', '语言', '中英', '中文', '英文', 'language', 'english', 'i18n', '托盘', 'webview', '内存', '主题', '深色', '浅色', '液态玻璃', '透底', '装扮', '节日', '四季', '季节', 'seasonal', 'decorations', '悬浮球', 'uac', '授权窗', '局域网', '更新', '自动更新', '预下载', '提醒', 'update', 'settings'],
    scatteredEntries: [],
    plannedFeatures: [],
    nativeTools: [],
  },
];

export function getModuleMeta(id: RouteId): ModuleMeta {
  return MODULES.find((m) => m.id === id) ?? MODULES[0];
}

export interface PaletteItem {
  id: string;
  category: '导航模块' | '子功能直达' | '我的外部工具' | '快捷操作' | '系统原生工具';
  title: string;
  subtitle: string;
  keywords: string[];
  badge?: string;
  route?: RouteId;
  tab?: string;
  externalToolId?: string;
  nativeTool?: NativeToolId;
  action?: 'awake_off' | 'awake_sys' | 'awake_disp' | 'unlock_uac' | 'lock_uac' | 'ping_uac' | 'unlock_cursor' | 'tray_only' | 'theme_toggle' | 'ui_mode_toggle' | 'lang_toggle';
}

export interface SubToolShortcut {
  id: string;
  route: RouteId;
  tab: string;
  label: string;
  desc: string;
  keywords: string[];
}

export const SUB_TOOL_SHORTCUTS: SubToolShortcut[] = [
  { id: 'sub:health', route: 'overview', tab: 'health', label: '一键综合体检', desc: '按需并发扫描自启残留、缓存、旧驱动、SMART、蓝屏与还原点（不搞虚假打分）', keywords: ['体检', '健康', '一键体检', '扫描', '优化', 'health'] },
  { id: 'sub:speedtest', route: 'network', tab: 'speed', label: '一键宽带测速', desc: '手动触发的多流并发下载/延迟/抖动测速（含国内镜像与 Cloudflare 上传）', keywords: ['测速', '宽带', '网速', 'speedtest', '下载速度', '上传', '延迟', '千兆'] },
  { id: 'sub:ecoqos', route: 'power', tab: 'ecoqos', label: '后台自动节流（效率模式）', desc: '自动将后台进程切至 Win11 EcoQoS 省电降温，前台满血', keywords: ['ecoqos', '节流', '效率模式', 'energystar', '省电', '大小核'] },
  { id: 'sub:ntp', route: 'schedule', tab: 'ntp', label: 'NTP 时间同步与校时', desc: '切换阿里云/腾讯云/国家授时中心，测延迟与一键校时', keywords: ['ntp', '时间', '同步', '校时', 'w32time', '时钟'] },
  { id: 'sub:wifi', route: 'network', tab: 'wifi', label: '已存 Wi-Fi 密码查看', desc: '一键查看本机连过的 Wi-Fi 名称与明文密码', keywords: ['wifi', '密码', '无线', 'wlan', '热点'] },
  { id: 'sub:diag', route: 'network', tab: 'diag-dns', label: 'DNS 测速与断网修复', desc: '并发测常用 DNS 延迟、查公网 IP、DHCP 续约与重置网络', keywords: ['dns', '测速', '公网ip', 'ip', 'winsock', 'dhcp', '断网修复'] },
  { id: 'sub:traffic', route: 'network', tab: 'traffic', label: '梯子流量统计与软件排行', desc: '实时记录走梯子/TUN/代理的消耗速率、各软件流量排行与日/周/月 SQLite 历史统计', keywords: ['梯子', '代理流量', '流量统计', '流量排行', '消耗', '哪个软件', 'tun', 'v2rayn', 'sing-box', 'clash', 'mihomo', 'etw', '流量', '网速', '监控', '连接', 'tcp'] },
  { id: 'sub:codex', route: 'network', tab: 'codex', label: 'Codex 断联诊断', desc: '统计响应流重试，对照网页断联时间、代理链路和 OpenAI 服务状态', keywords: ['codex', 'chatgpt', 'openai', '断联', '掉线', '重试', '代理', '梯子', 'websocket'] },
  { id: 'sub:ping', route: 'network', tab: 'ping', label: '连续 Ping 与路由抖动图', desc: '原生 ICMP 实时延迟/抖动/丢包曲线与逐跳 Traceroute（仅开页手动触发）', keywords: ['ping', 'icmp', '抖动', 'jitter', '丢包', '路由追踪', 'traceroute', 'tracert', '延迟', '跳ping'] },
  ...(hasMirrorReceiver ? [{ id: 'sub:mirror', route: 'display', tab: 'mirror', label: 'iPhone 镜像', desc: '通过 AirPlay 在独立窗口查看 iPhone，配对蓝牙后可用鼠标和键盘操作', keywords: ['手机', '苹果', 'airplay', 'iphone', '投屏', '镜像', '反控', 'mirror'] } satisfies SubToolShortcut] : []),
  { id: 'sub:bluetooth', route: 'display', tab: 'bluetooth', label: '无线外设电量（蓝牙 / 2.4G）', desc: '热插拔自动识别：免驱动读取蓝牙与罗技/雷蛇/ROG/赛睿/HyperX/海盗船/ATK/VXE/迈从/手柄 2.4G 电量与低电提醒', keywords: ['蓝牙', 'bluetooth', '2.4g', '2.4ghz', '无线', '热插拔', '接收器', 'dongle', '电量', '电池', '低电量', '提醒', '耳机', '手柄', '鼠标', '键盘', '罗技', 'logitech', 'lightspeed', 'unifying', 'bolt', '雷蛇', 'razer', 'hyperspeed', '华硕', 'rog', 'omni', '赛睿', 'steelseries', 'arctis', 'nova', 'aerox', 'hyperx', '海盗船', 'corsair', 'atk', 'vxe', 'vgn', 'pulsar', 'lamzu', '迈从', 'mchose', '黑爵', 'ajazz', 'xbox', 'xinput', 'dualsense', 'switch', 'joycon', 'hid++'] },
  { id: 'sub:audioroute', route: 'display', tab: 'main', label: '单应用音频输出路由', desc: '将浏览器/游戏/音乐等单个程序独立切到耳机或音箱（支持一键恢复默认）', keywords: ['音频路由', '耳机', '音箱', '分流', 'eartrumpet', '单应用', '声音', '输出设备'] },
  { id: 'sub:screen_test', route: 'display', tab: 'screentest', label: '屏幕坏点 / 漏光检测', desc: '全屏纯色、灰阶与网格图案快速检查显示器', keywords: ['坏点', '漏光', '屏幕', '检测', '色阶', '纯色'] },
  { id: 'sub:kbd_test', route: 'display', tab: 'keyboard', label: '键盘按键触发测试', desc: '区分左右 Shift/Ctrl/Alt/Win 与小键盘的交互式按键检测', keywords: ['键盘', '按键', '测试', '无冲', '外设'] },
  { id: 'sub:app-cleanup', route: 'software', tab: 'cleanup', label: '应用清理与卸载', desc: '按应用查看缓存占用，确认清理目录，或搜索和卸载已安装的桌面软件', keywords: ['应用清理', '应用卸载', '软件卸载', '缓存', '卸载软件', 'app cleanup', 'uninstall'] },
  { id: 'sub:winget', route: 'software', tab: 'apps', label: 'WinGet 软件升级与装机迁移', desc: '一键批量升级、搜索安装、导出/导入 JSON 软件清单', keywords: ['winget', '软件', '升级', '导出', '迁移', '装机', '商店', '卸载'] },
  { id: 'sub:default-browser', route: 'software', tab: 'browser', label: '默认浏览器', desc: '查看网页链接由哪个浏览器打开，选择浏览器并在 Windows 中确认更改', keywords: ['默认应用', '浏览器', '网页链接', 'http', 'https', 'default browser'] },
  { id: 'sub:uwp', route: 'software', tab: 'uwp', label: 'Win11 预装应用卸载 (UWP)', desc: '分级卸载微软预装冗余应用（Copilot/资讯/天气等），核心组件硬锁定', keywords: ['uwp', 'appx', '预装', '卸载', 'debloat', 'copilot', '臃肿'] },
  { id: 'sub:drivers', route: 'software', tab: 'drivers', label: '驱动备份与旧驱动清理', desc: '一键备份全部第三方驱动，清理 NVIDIA 等更新残留的旧驱动包', keywords: ['驱动', '备份', 'driver', 'driverstore', 'pnputil', 'nvidia', '清理', 'oem'] },
  { id: 'sub:features', route: 'software', tab: 'features', label: 'Windows 可选功能与运行库', desc: '开关 WSL/沙盒/Hyper-V 与检测 VC++/.NET/DirectX 缺失', keywords: ['可选功能', 'hyper-v', '沙盒', '运行库', 'vc++', 'dotnet', 'dx9'] },
  { id: 'sub:specs', route: 'hardware', tab: 'specs', label: '本机完整硬件配置单', desc: 'CPU/主板/BIOS/内存条/显卡/硬盘/显示器/网卡汇总，一键复制导出', keywords: ['硬件', '配置单', '规格', 'specs', '主板', '内存条', 'bios', '显卡'] },
  { id: 'sub:smart', route: 'hardware', tab: 'smart', label: '硬盘 SMART 健康与 TRIM', desc: '查看 NVMe 温度、剩余寿命、通电小时并执行 SSD TRIM', keywords: ['smart', '硬盘', '温度', '寿命', 'nvme', 'ssd', 'trim'] },
  { id: 'sub:space', route: 'hardware', tab: 'space', label: '空间占用与大文件分析', desc: '按用途查看整盘或文件夹，定位大文件并了解处理建议', keywords: ['空间', '大文件', '占满', 'c盘', '体积', '分析'] },
  { id: 'sub:caches', route: 'hardware', tab: 'caches', label: '磁盘空间与缓存清理', desc: '按清理影响分组，查看每项的用途和清理后果', keywords: ['缓存', '清理', '垃圾', '微信', 'qq', 'ollama', 'cursor', 'claude', 'steam', 'nvidia', 'chrome', 'vscode'] },
  { id: 'sub:memory', route: 'hardware', tab: 'memory', label: '内存异常守护与泄漏诊断', desc: '提交内存预警、进程增长排行、历史快照与物理内存释放', keywords: ['内存', 'ram', 'commit', 'oom', '内存耗尽', '泄漏', '泄露', '提交', '内存不足', '快照', '释放', 'standby', '备用列表', '卡顿', '悬浮球'] },
  { id: 'sub:cpuguard', route: 'hardware', tab: 'cpu', label: 'CPU 防卡顿守护与真凶诊断', desc: '高负载自动降权留核（ProBalance）、按进程名分组排行、压缩内存透视与 Cargo 并发核数', keywords: ['cpu', '防卡顿', '卡顿', '鼠标卡顿', '卡顿诊断', 'probalance', '亲和性', '留核', 'cargo', '编译', '压缩内存', 'msmpeng'] },
  { id: 'sub:defender', route: 'security', tab: 'defender', label: 'Microsoft Defender 防护状态', desc: '查看实时防护状态，按需只读查看排除项', keywords: ['defender', '杀毒', '白名单', '排除目录', 'msmpeng', '隔离', '防护'] },
  { id: 'sub:filelock', route: 'toolbox', tab: 'filelock', label: '文件占用解除 (File Locksmith)', desc: '删文件提示“正在使用”时，秒查占用进程并一键解锁', keywords: ['占用', '解锁', '删不掉', 'locksmith', '文件锁'] },
  { id: 'sub:windows', route: 'toolbox', tab: 'windows', label: '窗口置顶与透明度管理', desc: '一键置顶、调透明、居中改尺寸、无边框全屏、鼠标穿透与隐藏', keywords: ['窗口', '置顶', '透明', '无边框', '穿透', '隐藏'] },
  { id: 'sub:cursor', route: 'toolbox', tab: 'cursor', label: '鼠标锁定抓凶与解锁 (ClipCursor)', desc: '后台蹲守抓出把鼠标框在小范围的进程/窗口，支持全局紧急热键、自动解锁与尺寸快查', keywords: ['鼠标', '光标', '锁定', '框住', '范围', '限制', 'clipcursor', '解锁', '1280', '720', '抓凶', '指针'] },
  { id: 'sub:quicktools', route: 'toolbox', tab: 'utils', label: '屏幕取色器、字体预览与剪贴板', desc: '11×11 物理像素放大镜取色 (HEX/RGB/HSL)、已装字体实时试打与剪贴板纯文本/清空', keywords: ['取色', '颜色', '吸管', 'color', 'hex', 'rgb', 'hsl', '字体', 'font', '预览', '剪贴板', '纯文本', '小工具'] },
  { id: 'sub:exttools', route: 'toolbox', tab: 'external', label: '外部绿色工具箱', desc: '收录 CPU-Z / Everything 等本机便携 exe，零体积膨胀', keywords: ['绿色', '便携', '工具', 'exe', '启动器', 'cpuz'] },
  { id: 'sub:repair', route: 'system', tab: 'repair', label: '系统健康与一键修复 (SFC/DISM)', desc: 'DISM 映像修复、SFC 文件校验、WinSxS 清理、重建白纸图标缓存与更新重置', keywords: ['修复', 'sfc', 'dism', 'winsxs', '图标', '白纸', '缩略图', '更新卡死'] },
  { id: 'sub:env', route: 'system', tab: 'env', label: '全量环境变量编辑器', desc: '管理全部用户/系统环境变量与专用 PATH 可视化编辑', keywords: ['环境变量', 'env', 'path', 'java_home', '导出'] },
  { id: 'sub:ctxmenu', route: 'system', tab: 'context', label: '完整右键菜单管理', desc: '软禁用/恢复右键文件、文件夹、发送到与 Win+X 菜单项', keywords: ['右键', '菜单', 'sendto', 'winx', '清理右键'] },
  { id: 'sub:ime', route: 'system', tab: 'ime', label: '输入法与键盘修复', desc: '检查中英文切换、大小写锁定和输入服务，调整默认输入法与按键习惯', keywords: ['输入法', '切换', '大小写', '键盘', '微信输入法', 'shift', 'capslock', 'ime', 'ctfmon'] },
  { id: 'sub:certs', route: 'security', tab: 'certs', label: '流氓软件证书拦截', desc: '将指定软件厂商签名证书加入系统不受信任列表（可撤销）', keywords: ['证书', '拦截', '流氓', '签名', '不信任'] },
  { id: 'sub:crash', route: 'audit', tab: 'crash', label: '蓝屏 (BSOD) 与崩溃日志解读', desc: '扫描 Minidump 与事件日志，自动翻译停机码与异常重启原因', keywords: ['蓝屏', 'bsod', '崩溃', 'minidump', '黑屏', '重启', '4101', 'whea', '内存耗尽', '2004', '1003', '1008', 'oom'] },
];

export const PALETTE_ITEMS: PaletteItem[] = [
  ...MODULES.map<PaletteItem>((m) => ({
    id: `nav:${m.id}`,
    category: '导航模块',
    title: m.label,
    subtitle: m.shortDesc,
    keywords: [m.label, m.id, m.code, m.phase, ...m.keywords],
    badge: '模块',
    route: m.id,
  })),
  ...SUB_TOOL_SHORTCUTS.map<PaletteItem>((s) => ({
    id: s.id,
    category: '子功能直达',
    title: s.label,
    subtitle: s.desc,
    keywords: [s.label, s.desc, s.route, s.tab, ...s.keywords],
    badge: '直达',
    route: s.route,
    tab: s.tab,
  })),
  {
    id: 'act:awake_sys',
    category: '快捷操作',
    title: '开启防休眠（仅保持系统唤醒，允许熄屏）',
    subtitle: '调用 Win32 SetThreadExecutionState，适合挂机下载或远程连接',
    keywords: ['防休眠', '咖啡因', '唤醒', 'awake', 'caffeine', '熄屏'],
    badge: '可用',
    action: 'awake_sys',
  },
  {
    id: 'act:awake_disp',
    category: '快捷操作',
    title: '开启防休眠（保持系统与屏幕常亮）',
    subtitle: '阻止自动熄屏与 S3 睡眠',
    keywords: ['常亮', '防息屏', '防休眠', 'awake', 'display'],
    badge: '可用',
    action: 'awake_disp',
  },
  {
    id: 'act:awake_off',
    category: '快捷操作',
    title: '关闭临时防休眠（恢复系统电源超时）',
    subtitle: '清除 ES_SYSTEM_REQUIRED / ES_DISPLAY_REQUIRED',
    keywords: ['关闭防休眠', '恢复睡眠', 'awake off'],
    badge: '可用',
    action: 'awake_off',
  },
  {
    id: 'act:ping_uac',
    category: '快捷操作',
    title: '验证按需 UAC 提权通道（只读 Ping）',
    subtitle: '测试命名管道与 5 分钟授权窗，不改动任何系统设置',
    keywords: ['uac', '提权', '管理员', 'ping', 'admin', '验证'],
    badge: 'UAC',
    action: 'ping_uac',
  },
  {
    id: 'act:unlock_uac',
    category: '快捷操作',
    title: '提前解锁管理员授权窗',
    subtitle: '拉起短时提权 Worker，避免连续操作重复弹窗',
    keywords: ['解锁', '管理员', 'uac', 'unlock'],
    badge: 'UAC',
    action: 'unlock_uac',
  },
  {
    id: 'act:lock_uac',
    category: '快捷操作',
    title: '立即锁定并销毁提权 Worker',
    subtitle: '主动回收管理员令牌与命名管道会话',
    keywords: ['锁定', '退出管理员', 'lock', 'uac'],
    badge: '安全',
    action: 'lock_uac',
  },
  {
    id: 'act:unlock_cursor',
    category: '快捷操作',
    title: '立即解除鼠标范围锁定 (ClipCursor)',
    subtitle: '先记录当前嫌疑窗口快照，再调用 ClipCursor(NULL) 恢复完整多屏虚拟桌面',
    keywords: ['鼠标', '光标', '解锁', '锁定', '框住', 'clipcursor', '限制', '范围'],
    badge: '急救',
    action: 'unlock_cursor',
  },
  {
    id: 'act:tray_only',
    category: '快捷操作',
    title: '转入纯托盘模式（销毁 WebView2 释放内存）',
    subtitle: '仅保留 ~2.5 MB 纯 Rust 托盘进程常驻，单击托盘随时重建窗口',
    keywords: ['托盘', '释放内存', 'webview', 'tray', '最小化', '轻量'],
    badge: '省内存',
    action: 'tray_only',
  },
  {
    id: 'act:ui_mode_toggle',
    category: '快捷操作',
    title: '切换「简单模式 / 专业模式」',
    subtitle: '简单模式只看人话软件名与常用开关，专业模式显示完整底层路径',
    keywords: ['简单', '专业', '复杂', '小白', '模式', 'simple', 'expert'],
    badge: '界面',
    action: 'ui_mode_toggle',
  },
  {
    id: 'act:theme_toggle',
    category: '快捷操作',
    title: '切换浅色 / 深色主题',
    subtitle: '循环切换跟随系统、浅色与深色外观',
    keywords: ['主题', '深色', '浅色', 'dark', 'light', 'theme'],
    action: 'theme_toggle',
  },
  {
    id: 'act:lang_toggle',
    category: '快捷操作',
    title: '切换界面语言（简体中文 / English）',
    subtitle: '即时切换全站与系统托盘语言（无需重启）',
    keywords: ['语言', '中文', '英文', '英语', '中英', 'language', 'english', 'chinese', 'i18n', 'locale'],
    badge: '中/EN',
    action: 'lang_toggle',
  },
  // High-frequency native tools
  { id: 'tool:power', category: '系统原生工具', title: '打开旧版电源选项', subtitle: 'powercfg.cpl', keywords: ['电源', 'powercfg', '休眠', '睡眠'], nativeTool: 'power_options' },
  { id: 'tool:taskmgr', category: '系统原生工具', title: '打开任务管理器', subtitle: 'taskmgr.exe', keywords: ['任务管理器', '启动', '进程', 'taskmgr'], nativeTool: 'task_manager' },
  { id: 'tool:taskschd', category: '系统原生工具', title: '打开任务计划程序', subtitle: 'taskschd.msc', keywords: ['计划任务', '定时', 'taskschd'], nativeTool: 'task_scheduler' },
  { id: 'tool:services', category: '系统原生工具', title: '打开服务管理器', subtitle: 'services.msc', keywords: ['服务', 'services'], nativeTool: 'services' },
  { id: 'tool:devmgmt', category: '系统原生工具', title: '打开设备管理器', subtitle: 'devmgmt.msc', keywords: ['设备', '驱动', '唤醒', 'devmgmt'], nativeTool: 'device_manager' },
  { id: 'tool:ncpa', category: '系统原生工具', title: '打开网络连接（网卡）', subtitle: 'ncpa.cpl', keywords: ['网卡', '网络', 'dns', 'ncpa'], nativeTool: 'network_adapters' },
  { id: 'tool:wf', category: '系统原生工具', title: '打开高级安全防火墙', subtitle: 'wf.msc', keywords: ['防火墙', '端口', 'firewall'], nativeTool: 'firewall' },
  { id: 'tool:env', category: '系统原生工具', title: '打开环境变量编辑器', subtitle: 'sysdm.cpl,EditEnvironmentVariables', keywords: ['环境变量', 'path', 'env'], nativeTool: 'environment_variables' },
  { id: 'tool:gpedit', category: '系统原生工具', title: '打开本地组策略编辑器', subtitle: 'gpedit.msc (Win11 专业版)', keywords: ['组策略', 'gpedit', '策略'], nativeTool: 'group_policy' },
  { id: 'tool:regedit', category: '系统原生工具', title: '打开注册表编辑器', subtitle: 'regedit.exe', keywords: ['注册表', 'regedit'], nativeTool: 'registry_editor' },
  { id: 'tool:disk', category: '系统原生工具', title: '打开磁盘管理', subtitle: 'diskmgmt.msc', keywords: ['磁盘', '分区', 'diskmgmt'], nativeTool: 'disk_management' },
  { id: 'tool:event', category: '系统原生工具', title: '打开事件查看器', subtitle: 'eventvwr.msc', keywords: ['事件', '日志', 'eventvwr'], nativeTool: 'event_viewer' },
  { id: 'tool:startup', category: '系统原生工具', title: '打开当前用户启动文件夹', subtitle: 'shell:startup', keywords: ['启动文件夹', 'startup', '自启动'], nativeTool: 'startup_folder_user' },
];
