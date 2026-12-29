import type {
  DashboardLayoutConfig,
  DashboardSectionId,
  DashboardWidgetAccent,
  DashboardWidgetKind,
  DashboardWidgetSize,
  NativeToolId,
} from './types';

export const DEFAULT_DASHBOARD_SECTION_ORDER: DashboardSectionId[] = [
  'shortcuts',
  'telemetry',
  'guards',
  'widgets',
  'scenes',
  'keep_awake',
  'recent',
];

export function createDefaultDashboardLayout(): DashboardLayoutConfig {
  return {
    sectionOrder: [...DEFAULT_DASHBOARD_SECTION_ORDER],
    hiddenSections: [],
    widgets: [],
  };
}

export interface DashboardSectionMeta {
  id: DashboardSectionId;
  label: string;
  desc: string;
}

export const DASHBOARD_SECTIONS: DashboardSectionMeta[] = [
  { id: 'shortcuts', label: '常用操作', desc: '网络测速、缓存清理、显示与声音、应用管理和右键菜单' },
  { id: 'telemetry', label: '性能与遥测三卡', desc: '内存 / CPU 曲线、双通道网络与系统盘容量' },
  { id: 'guards', label: '后台守护开关', desc: 'IP 监控、内存守护、CPU 防卡顿与桌面悬浮球' },
  { id: 'widgets', label: '我的自定义组件', desc: '你固定到首页的绿色工具、实时信息与功能直达卡片' },
  { id: 'scenes', label: '工作场景', desc: '5 套预设与自定义一键场景方案' },
  { id: 'keep_awake', label: '临时防休眠条', desc: '快速切换正常睡眠、主机不眠或屏幕常亮' },
  { id: 'recent', label: '最近访问与快捷栏', desc: '最近打开过的功能胶囊与便携工具入口' },
];

export interface LiveWidgetMeta {
  kind: Exclude<DashboardWidgetKind, 'ext_tool' | 'ext_tools_group' | 'sub_tool' | 'native_tool'>;
  label: string;
  desc: string;
  defaultSize: DashboardWidgetSize;
  badge: string;
  defaultAccent: DashboardWidgetAccent;
  allowMultiple?: boolean;
}

export const LIVE_WIDGET_CATALOG: LiveWidgetMeta[] = [
  {
    kind: 'peripheral_battery',
    label: '无线外设电量',
    desc: '一眼查看蓝牙与 2.4G 鼠键/耳机/手柄实时电量与充电状态，支持热插拔自动刷新',
    defaultSize: 'md',
    badge: '按需扫描',
    defaultAccent: 'green',
  },
  {
    kind: 'proxy_traffic',
    label: '梯子流量统计',
    desc: '实时查看今日/本月走梯子消耗流量、当前速率与 Top 3 消耗软件排行，支持一键启停监控',
    defaultSize: 'md',
    badge: '实时统计',
    defaultAccent: 'teal',
  },
  {
    kind: 'cursor_guard',
    label: '鼠标锁定守护',
    desc: '实时显示 ClipCursor 监控开关、拦截统计与「一键解除锁定」急救按钮',
    defaultSize: 'md',
    badge: '急救',
    defaultAccent: 'amber',
  },
  {
    kind: 'all_disks',
    label: '全部磁盘空间',
    desc: '同卡展示本机全部固定盘符剩余空间与彩色占用条，直达大文件空间分析',
    defaultSize: 'md',
    badge: '零开销',
    defaultAccent: 'blue',
  },
  {
    kind: 'quick_tools',
    label: '快捷小工具',
    desc: '一键剪贴板转纯文本 / 清空剪贴板，直达屏幕像素取色器与字体试打预览',
    defaultSize: 'md',
    badge: '效率',
    defaultAccent: 'purple',
  },
  {
    kind: 'power_actions',
    label: '快捷电源操作',
    desc: '锁屏、仅熄屏一键触发；睡眠、休眠与重启进 UEFI BIOS 带二次点击防误触',
    defaultSize: 'md',
    badge: '安全确认',
    defaultAccent: 'rose',
  },
  {
    kind: 'system_brief',
    label: '硬件与系统摘要',
    desc: '集中展示 CPU、显卡、开机时长、S3 / 休眠 / 快速启动 / RDP 与审计快照数',
    defaultSize: 'md',
    badge: '零开销',
    defaultAccent: 'teal',
  },
  {
    kind: 'favorites_grid',
    label: '我的收藏夹',
    desc: '将星标收藏的功能页以组件卡片网格展示，可自由调整首页摆放位置',
    defaultSize: 'md',
    badge: '联动',
    defaultAccent: 'amber',
  },
  {
    kind: 'weather',
    label: '像素天气',
    desc: '按公网 IP 估算城市并获取天气，随城市切换像素风景。也可离线添加，稍后手选城市。',
    defaultSize: 'md',
    badge: '逐时预报',
    defaultAccent: 'auto',
  },
  {
    kind: 'calendar',
    label: '日历与节日',
    desc: '显示公历、农历、节日与法定节假日，支持离线查看当日状态和月历标记',
    defaultSize: 'md',
    badge: '离线可用',
    defaultAccent: 'blue',
  },
  {
    kind: 'note',
    label: '本地备忘便签',
    desc: '轻量纯文本备忘卡，存放常用命令、端口或待办，点击即可编辑（存在本地 SQLite）',
    defaultSize: 'sm',
    badge: '可多张',
    defaultAccent: 'amber',
    allowMultiple: true,
  },
  {
    kind: 'mijia',
    label: '米家',
    desc: '扫码连接米家，在首页查看收藏的设备并打开控制面板。仅限中国大陆地区。',
    defaultSize: 'md',
    badge: '实验功能',
    defaultAccent: 'teal',
  },
];

export interface NativeToolMeta {
  id: NativeToolId;
  label: string;
  cmd: string;
  desc: string;
}

export const NATIVE_TOOL_CATALOG: NativeToolMeta[] = [
  { id: 'task_manager', label: '任务管理器', cmd: 'taskmgr.exe', desc: '实时进程、性能与启动项' },
  { id: 'resource_monitor', label: '资源监视器', cmd: 'resmon.exe', desc: 'CPU / 磁盘 / 网络底层句柄' },
  { id: 'device_manager', label: '设备管理器', cmd: 'devmgmt.msc', desc: '硬件驱动与唤醒属性' },
  { id: 'services', label: '服务管理', cmd: 'services.msc', desc: 'Windows 后台系统服务' },
  { id: 'task_scheduler', label: '任务计划', cmd: 'taskschd.msc', desc: '系统与自定义定时任务' },
  { id: 'disk_management', label: '磁盘管理', cmd: 'diskmgmt.msc', desc: '分区、卷标与盘符管理' },
  { id: 'network_adapters', label: '网络连接', cmd: 'ncpa.cpl', desc: '有线 / 无线 / 虚拟网卡' },
  { id: 'firewall', label: '高级防火墙', cmd: 'wf.msc', desc: '入站与出站安全规则' },
  { id: 'environment_variables', label: '环境变量', cmd: 'sysdm.cpl', desc: '用户与系统 PATH 变量' },
  { id: 'power_options', label: '电源选项', cmd: 'powercfg.cpl', desc: '旧版控制面板电源计划' },
  { id: 'event_viewer', label: '事件查看器', cmd: 'eventvwr.msc', desc: '系统、应用与安全日志' },
  { id: 'group_policy', label: '本地组策略', cmd: 'gpedit.msc', desc: 'Windows 专业版高级策略' },
  { id: 'registry_editor', label: '注册表编辑器', cmd: 'regedit.exe', desc: '底层系统注册表键值' },
  { id: 'system_properties', label: '系统属性', cmd: 'sysdm.cpl', desc: '计算机名、还原点与远程' },
  { id: 'display_settings', label: '显示设置', cmd: 'ms-settings:display', desc: 'Windows 原生多屏与缩放' },
  { id: 'sound_settings', label: '声音面板', cmd: 'mmsys.cpl', desc: '旧版播放与录制设备属性' },
  { id: 'windows_update', label: 'Windows 更新', cmd: 'ms-settings:windowsupdate', desc: '系统补丁与更新历史' },
  { id: 'bluetooth_settings', label: '蓝牙与设备', cmd: 'ms-settings:bluetooth', desc: '配对与管理外设设备' },
  { id: 'startup_folder_user', label: '用户启动文件夹', cmd: 'shell:startup', desc: '当前用户开机自启目录' },
];

export const WIDGET_ACCENT_OPTIONS: {
  id: DashboardWidgetAccent;
  label: string;
  swatch: string;
}[] = [
  { id: 'auto', label: '自动', swatch: 'linear-gradient(135deg, #3b9eff, #30d158)' },
  { id: 'blue', label: '晴蓝', swatch: '#0071e3' },
  { id: 'green', label: '翠绿', swatch: '#249b41' },
  { id: 'teal', label: '青碧', swatch: '#0d9488' },
  { id: 'purple', label: '星紫', swatch: '#7c5cff' },
  { id: 'amber', label: '琥珀', swatch: '#e07a00' },
  { id: 'rose', label: '玫红', swatch: '#e11d48' },
];

const RESOLVED_ACCENTS: Exclude<DashboardWidgetAccent, 'auto'>[] = [
  'blue',
  'teal',
  'purple',
  'green',
  'amber',
  'rose',
];

export function hashAccent(seed: string): Exclude<DashboardWidgetAccent, 'auto'> {
  let h = 2166136261;
  for (let i = 0; i < seed.length; i++) {
    h ^= seed.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return RESOLVED_ACCENTS[Math.abs(h) % RESOLVED_ACCENTS.length];
}

export function resolveAccentPalette(
  accent: DashboardWidgetAccent,
  seed: string,
  opts: { isWarm: boolean; isDark: boolean },
): { grad: string; solid: string; soft: string; ink: string } {
  const key = accent === 'auto' ? hashAccent(seed) : accent;
  if (opts.isWarm && accent === 'auto' && key === 'blue') {
    return {
      grad: 'linear-gradient(180deg, #ef9f79 0%, #d4764c 100%)',
      solid: '#e8926a',
      soft: 'rgba(232,146,106,0.18)',
      ink: '#ffffff',
    };
  }
  switch (key) {
    case 'green':
      return {
        grad: 'linear-gradient(180deg, #4cd964 0%, #249b41 100%)',
        solid: '#249b41',
        soft: opts.isDark ? 'rgba(48,209,88,0.18)' : 'rgba(36,155,65,0.12)',
        ink: '#ffffff',
      };
    case 'teal':
      return {
        grad: 'linear-gradient(180deg, #2dd4bf 0%, #0d9488 100%)',
        solid: '#0d9488',
        soft: opts.isDark ? 'rgba(45,212,191,0.18)' : 'rgba(13,148,136,0.12)',
        ink: '#ffffff',
      };
    case 'purple':
      return {
        grad: 'linear-gradient(180deg, #a78bfa 0%, #6d5dfc 100%)',
        solid: '#7c5cff',
        soft: opts.isDark ? 'rgba(167,139,250,0.18)' : 'rgba(124,92,255,0.12)',
        ink: '#ffffff',
      };
    case 'amber':
      return {
        grad: 'linear-gradient(180deg, #ffb340 0%, #e07a00 100%)',
        solid: '#e07a00',
        soft: opts.isDark ? 'rgba(245,185,56,0.18)' : 'rgba(224,122,0,0.12)',
        ink: '#ffffff',
      };
    case 'rose':
      return {
        grad: 'linear-gradient(180deg, #fb7185 0%, #e11d48 100%)',
        solid: '#e11d48',
        soft: opts.isDark ? 'rgba(251,113,133,0.18)' : 'rgba(225,29,72,0.12)',
        ink: '#ffffff',
      };
    case 'blue':
    default:
      return {
        grad: 'linear-gradient(180deg, #3b9eff 0%, #0071e3 100%)',
        solid: '#0071e3',
        soft: opts.isDark ? 'rgba(56,152,255,0.18)' : 'rgba(0,113,227,0.12)',
        ink: '#ffffff',
      };
  }
}

export function toolGlyph(name: string): string {
  const s = name.trim();
  if (!s) return 'T';
  const first = Array.from(s)[0];
  if (first.charCodeAt(0) > 0x2e7f) {
    return first;
  }
  const parts = s.split(/[\s_\-./]+/).filter(Boolean);
  if (parts.length >= 2) {
    return (parts[0][0] + parts[1][0]).toUpperCase();
  }
  return s.slice(0, 2).toUpperCase();
}

export function exeFileName(fullPath: string): string {
  const clean = fullPath.trim().replace(/[/\\]+$/, '');
  const idx = Math.max(clean.lastIndexOf('\\'), clean.lastIndexOf('/'));
  return idx >= 0 ? clean.slice(idx + 1) : clean;
}

export function normalizeDriveLabel(drive: string): string {
  const base = drive.trim().replace(/[:\\/]+$/g, '');
  return base ? `${base}:` : drive;
}

export function widgetSizeColClass(size: DashboardWidgetSize): string {
  switch (size) {
    case 'lg':
      return 'sm:col-span-2 lg:col-span-12';
    case 'md':
      return 'sm:col-span-2 lg:col-span-6';
    case 'sm':
    default:
      return 'sm:col-span-1 lg:col-span-3';
  }
}

/** Mounts a fixed modal backdrop directly under document.body to avoid ancestor transform/will-change containing blocks. */
export function portal(node: HTMLElement) {
  if (typeof document !== 'undefined' && node.parentNode !== document.body) {
    document.body.appendChild(node);
  }
  return {
    destroy() {
      node.remove();
    },
  };
}
