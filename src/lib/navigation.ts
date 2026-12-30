import type { RouteId } from './types';
import { hasMirrorReceiver } from './mirror-build.ts';

export type PrimaryHubId = 'desktop' | 'net' | 'devices' | 'perf' | 'apps' | 'tools';

export type FeatureIconId =
  | 'palette'
  | 'mouse-pointer'
  | 'crosshair'
  | 'app-window'
  | 'gauge'
  | 'activity'
  | 'globe'
  | 'route'
  | 'wifi'
  | 'key-round'
  | 'file-code'
  | 'plug'
  | 'radio'
  | 'gamepad'
  | 'monitor'
  | 'bluetooth'
  | 'smartphone'
  | 'scan-eye'
  | 'scan-search'
  | 'keyboard'
  | 'rocket'
  | 'cpu'
  | 'memory'
  | 'folder-search'
  | 'sparkles'
  | 'trash'
  | 'hard-drive'
  | 'clipboard-list'
  | 'package'
  | 'package-x'
  | 'driver'
  | 'layers'
  | 'shield-check'
  | 'shield-alert'
  | 'wrench'
  | 'box'
  | 'file-key'
  | 'pipette'
  | 'zap'
  | 'leaf'
  | 'clock'
  | 'server'
  | 'variable'
  | 'terminal'
  | 'ban'
  | 'history';

export type InlineToggleKind =
  | 'proxy_traffic'
  | 'ip_guard'
  | 'cpu_guard'
  | 'mem_guard'
  | 'cursor_guard'
  | 'float_ball';

export interface HubFeatureItem {
  id: string;
  route: RouteId;
  tab: string | null;
  /** Extra tab aliases that should resolve to this same feature card */
  tabAliases?: string[];
  title: string;
  desc: string;
  icon: FeatureIconId;
  iconBg: string;
  badge?: string;
  inlineToggle?: InlineToggleKind;
  expertOnly?: boolean;
  /** If true, another hub owns the canonical home for this (route, tab) unless entered from this hub */
  secondaryAlias?: boolean;
  keywords: string[];
}

export interface HubSection {
  id: string;
  title: string;
  collapsibleInSimple?: boolean;
  items: HubFeatureItem[];
}

export interface HubDefinition {
  id: PrimaryHubId;
  label: string;
  shortDesc: string;
  gradient: string;
  icon: FeatureIconId;
  keywords: string[];
  /** Primary routes to prefetch silently when hovering the sidebar item */
  prefetchRoutes: RouteId[];
  sections: HubSection[];
}

export interface AdvancedNavItem {
  id: string;
  route: RouteId;
  tab: string | null;
  tabAliases?: string[];
  label: string;
  desc: string;
  icon: FeatureIconId;
  iconBg: string;
  /** Whether to hide parent view's multi-tab strip when entering directly */
  focusedSingleTab?: boolean;
}

export interface QuickJumpShortcut {
  id: string;
  label: string;
  hint: string;
  route: RouteId;
  tab: string | null;
  icon: FeatureIconId;
  iconBg: string;
}

export const PRIMARY_HUBS: HubDefinition[] = [
  {
    id: 'desktop',
    label: '桌面与操控',
    shortDesc: '输入法与键盘、右键菜单、Win11 顺手设置、鼠标防锁死、窗口置顶与桌面悬浮球',
    gradient: 'linear-gradient(180deg, #7c8cf8 0%, #4f46e5 100%)',
    icon: 'mouse-pointer',
    keywords: ['桌面', '操控', '右键', '外观', '窗口', '鼠标', '悬浮球', 'win11', '任务栏', 'desktop'],
    prefetchRoutes: ['system', 'toolbox'],
    sections: [
      {
        id: 'desktop-feel',
        title: '右键与系统顺手设置',
        items: [
          {
            id: 'feat:win11-tweaks',
            route: 'system',
            tab: 'appearance',
            title: 'Win11 顺手设置与外观',
            desc: '恢复 Win10 经典右键、显示文件后缀与隐藏文件、任务栏对齐、深浅色与游戏模式',
            icon: 'palette',
            iconBg: 'linear-gradient(180deg, #60a5fa 0%, #2563eb 100%)',
            badge: '常用',
            keywords: ['win11', '顺手设置', '经典右键', '后缀名', '隐藏文件', '任务栏', '外观', '深浅色', '游戏模式', '在终端中打开'],
          },
          {
            id: 'feat:context-menu',
            route: 'system',
            tab: 'context',
            title: '完整右键菜单管家',
            desc: '全面管住 COM 扩展插件、「新建」模板、常规命令与发送到，支持 Shift+右键收纳、一键精简与自定义添加',
            icon: 'mouse-pointer',
            iconBg: 'linear-gradient(180deg, #818cf8 0%, #4f46e5 100%)',
            badge: '推荐',
            keywords: ['右键', '右键太乱', '右键很多', '清理右键', '精简右键', '新建菜单', '扩展插件', 'shellex', '发送到', 'sendto', 'winx', '自定义右键'],
          },
          {
            id: 'feat:ime',
            route: 'system',
            tab: 'ime',
            title: '输入法与键盘修复',
            desc: '检查中英文切换、大小写锁定和输入服务，调整默认输入法与按键习惯',
            icon: 'keyboard',
            iconBg: 'linear-gradient(180deg, #0dc9ac 0%, #00857b 100%)',
            keywords: ['输入法', '打字', '中文', '英文', '切换不了', '大小写', '大写', '微信输入法', '微软拼音', '全角', '半角', '粘滞键', '筛选键', '语言栏', 'caps lock', 'capslock', 'shift', 'ime', 'ctfmon', 'keyboard', 'input method'],
          },
        ],
      },
      {
        id: 'desktop-control',
        title: '鼠标、窗口与桌面悬浮',
        items: [
          {
            id: 'feat:cursor-guard',
            route: 'toolbox',
            tab: 'cursor',
            title: '鼠标锁定抓凶与解锁',
            desc: '后台拦截把鼠标框在小范围的异常软件，支持全局急救热键与一键解除锁定',
            icon: 'crosshair',
            iconBg: 'linear-gradient(180deg, #fb923c 0%, #ea580c 100%)',
            inlineToggle: 'cursor_guard',
            keywords: ['鼠标', '鼠标被框住', '光标锁定', 'clipcursor', '鼠标不动', '范围限制', '解锁鼠标'],
          },
          {
            id: 'feat:window-mgr',
            route: 'toolbox',
            tab: 'windows',
            title: '窗口置顶与透明管理',
            desc: '让任意窗口置顶、调半透明、居中改尺寸、无边框全屏或鼠标穿透',
            icon: 'app-window',
            iconBg: 'linear-gradient(180deg, #38bdf8 0%, #0284c7 100%)',
            keywords: ['窗口', '置顶', '透明', '无边框', '居中', '隐藏窗口', '鼠标穿透'],
          },
          {
            id: 'feat:float-ball',
            route: 'hardware',
            tab: 'memory',
            title: '桌面悬浮球与实时监测',
            desc: '桌面轻量悬浮显示内存、CPU、GPU 温度与双通道 IP，支持自由缩放与贴边',
            icon: 'gauge',
            iconBg: 'linear-gradient(180deg, #a78bfa 0%, #6d5dfc 100%)',
            inlineToggle: 'float_ball',
            secondaryAlias: true,
            keywords: ['悬浮球', '桌面浮窗', '网速球', '内存球', '监控条'],
          },
        ],
      },
    ],
  },
  {
    id: 'net',
    label: '网络与流量',
    shortDesc: '梯子分软件流量排行、双通道 IP 监控、宽带测速、Ping 抖动、Wi-Fi 密码与断网修复',
    gradient: 'linear-gradient(180deg, #4cd964 0%, #249b41 100%)',
    icon: 'wifi',
    keywords: ['网络', '流量', '梯子', '代理', 'ip', '测速', 'ping', 'wifi', '密码', 'dns', '断网', 'hosts', '端口', 'network'],
    prefetchRoutes: ['network', 'streaming'],
    sections: [
      {
        id: 'net-monitor',
        title: '流量统计与实时监控',
        items: [
          {
            id: 'feat:proxy-traffic',
            route: 'network',
            tab: 'traffic',
            title: '梯子分软件流量统计',
            desc: '实时追踪走代理 / TUN 消耗的流量与速率，按软件排行并保留日 / 周 / 月统计记录',
            icon: 'activity',
            iconBg: 'linear-gradient(180deg, #2dd4bf 0%, #0d9488 100%)',
            badge: '热门',
            inlineToggle: 'proxy_traffic',
            keywords: ['梯子', '谁在偷流量', '流量消耗', '代理流量', '软件流量排行', 'clash', 'mihomo', 'sing-box', 'v2rayn', 'tun'],
          },
          {
            id: 'feat:ip-guard',
            route: 'network',
            tab: 'ip',
            title: '双通道公网 IP 监控',
            desc: '国内直连与海外代理严格隔离探测，IP 或归属地变更自动记录并提醒',
            icon: 'globe',
            iconBg: 'linear-gradient(180deg, #4cd964 0%, #249b41 100%)',
            inlineToggle: 'ip_guard',
            keywords: ['ip', '公网ip', 'ip变更', '分流', '代理ip', '双通道'],
          },
          {
            id: 'feat:codex',
            route: 'network',
            tab: 'codex',
            title: 'Codex 断联诊断',
            desc: '统计响应流重试，对照网页断联时间、代理链路和 OpenAI 服务状态',
            icon: 'terminal',
            iconBg: 'linear-gradient(180deg, #64748b 0%, #1e293b 100%)',
            keywords: ['codex', 'openai', 'chatgpt', 'connect failed', 'connect field', 'websocket', '重试', '断联', '梯子', '代理', '掉线', '重连', 'tun'],
          },
        ],
      },
      {
        id: 'net-streaming',
        title: '家庭局域网',
        items: [
          {
            id: 'feat:streaming',
            route: 'streaming',
            tab: null,
            title: '串流中心',
            desc: '在 Steam Deck 上玩电脑游戏，或使用 Windows 桌面',
            icon: 'gamepad',
            iconBg: 'linear-gradient(160deg, #32bcb1, #2376e4)',
            keywords: ['串流', '掌机', '电脑游戏', '配对', 'Steam Deck', 'steamdeck', 'LinDeck', 'sunshine', 'moonlight', 'streaming'],
          },
        ],
      },
      {
        id: 'net-daily',
        title: '测速、Wi-Fi 与网络诊断',
        items: [
          {
            id: 'feat:net-diag',
            route: 'network',
            tab: 'diag',
            tabAliases: ['speed', 'diag-dns', 'diag-ip', 'diag-repair'],
            title: '宽带 / DNS 测速与断网修复',
            desc: '测网速、比较 DNS 延迟、查询公网 IP，或按步骤修复网络',
            icon: 'gauge',
            iconBg: 'linear-gradient(180deg, #38bdf8 0%, #0284c7 100%)',
            keywords: ['测速', '网速慢', '宽带测速', '网速', '宽带', 'speedtest'],
          },
          {
            id: 'feat:net-ping',
            route: 'network',
            tab: 'ping',
            title: '连续 Ping 与路由抖动图',
            desc: '实时绘制延迟 / 丢包 / 抖动曲线与逐跳路由追踪，排查游戏跳 Ping 或节点卡顿',
            icon: 'route',
            iconBg: 'linear-gradient(180deg, #60a5fa 0%, #3b82f6 100%)',
            keywords: ['ping', '跳ping', '丢包', '抖动', '路由追踪', 'traceroute', '延迟'],
          },
          {
            id: 'feat:net-basic',
            route: 'network',
            tab: 'basic',
            title: '网卡、DNS 与系统代理',
            desc: '查看本机有线 / 无线网卡状态，一键切换常用公共 DNS 与开关系统代理',
            icon: 'wifi',
            iconBg: 'linear-gradient(180deg, #34d399 0%, #059669 100%)',
            keywords: ['网卡', '改dns', '系统代理', '网络适配器', 'dhcp'],
          },
          {
            id: 'feat:net-wifi',
            route: 'network',
            tab: 'wifi',
            title: '已存 Wi-Fi 密码查看',
            desc: '一键查看这台电脑连接过的全部 Wi-Fi 名称与明文密码，方便分享给手机',
            icon: 'key-round',
            iconBg: 'linear-gradient(180deg, #fbbf24 0%, #d97706 100%)',
            keywords: ['wifi密码', '无线密码', '忘记wifi密码', '热点'],
          },
        ],
      },
      {
        id: 'net-advanced',
        title: '进阶网络工具',
        collapsibleInSimple: true,
        items: [
          {
            id: 'feat:net-hosts',
            route: 'network',
            tab: 'hosts',
            title: '网址跳转 (Hosts 分组编辑)',
            desc: '按分组启用或停用 Hosts 映射规则，修改前自动留快照随时可撤销',
            icon: 'file-code',
            iconBg: 'linear-gradient(180deg, #94a3b8 0%, #475569 100%)',
            expertOnly: true,
            keywords: ['hosts', '域名映射', '网址跳转'],
          },
          {
            id: 'feat:net-ports',
            route: 'network',
            tab: 'ports',
            title: '端口占用排查与结束',
            desc: '秒查本地端口被哪个软件占着，支持一键定位或安全结束进程',
            icon: 'plug',
            iconBg: 'linear-gradient(180deg, #94a3b8 0%, #475569 100%)',
            expertOnly: true,
            keywords: ['端口占用', 'netstat', '8080', '3000', '查端口'],
          },
          {
            id: 'feat:net-remote',
            route: 'network',
            tab: 'remote',
            title: '远程桌面与远程开机 (RDP / WOL)',
            desc: '一键开启 Windows 远程桌面、放行防火墙端口及局域网魔术封包开机',
            icon: 'radio',
            iconBg: 'linear-gradient(180deg, #94a3b8 0%, #475569 100%)',
            expertOnly: true,
            keywords: ['远程桌面', 'rdp', 'wol', '远程开机', '防火墙'],
          },
        ],
      },
    ],
  },
  {
    id: 'devices',
    label: '显示与外设',
    shortDesc: '多屏布局与亮度、单应用音频切换、蓝牙 / 2.4G 外设电量与屏幕键盘自检',
    gradient: 'linear-gradient(180deg, #64d2ff 0%, #2563eb 100%)',
    icon: 'monitor',
    keywords: ['显示', '屏幕', '多屏', '亮度', '声音', '耳机', '音箱', '蓝牙', '2.4g', '外设', '电量', '键盘', '坏点', 'display', ...(hasMirrorReceiver ? ['iPhone', 'airplay', '投屏', '手机镜像'] : [])],
    prefetchRoutes: ['display'],
    sections: [
      {
        id: 'dev-screen-audio',
        title: '屏幕显示与声音路由',
        items: [
          {
            id: 'feat:display-main',
            route: 'display',
            tab: 'main',
            title: '多屏显示、亮度与声音切换',
            desc: '保存/一键切换多屏方案（15 秒防黑屏）、调节外接屏亮度、单软件独立切换耳机或音箱',
            icon: 'monitor',
            iconBg: 'linear-gradient(180deg, #64d2ff 0%, #2563eb 100%)',
            badge: '常用',
            keywords: ['多屏', '分辨率', '刷新率', '亮度', 'ddc', '声音', '切耳机', '切音箱', '单应用音量', '没声音', 'hdr', '夜间模式'],
          },
          ...(hasMirrorReceiver ? [{
            id: 'feat:phone-mirror',
            route: 'display',
            tab: 'mirror',
            title: 'iPhone 镜像',
            desc: '通过 AirPlay 在独立窗口查看 iPhone，配对蓝牙后可用鼠标和键盘操作',
            icon: 'smartphone',
            iconBg: 'linear-gradient(160deg, #48c6dd, #2465cc)',
            badge: '体验版',
            keywords: ['iphone', '手机', '镜像', '苹果', '投屏', 'airplay', '反控', '蓝牙', '键鼠', 'mirror'],
          } satisfies HubFeatureItem] : []),
        ],
      },
      {
        id: 'dev-peripherals',
        title: '无线外设与硬件自检',
        items: [
          {
            id: 'feat:bt-battery',
            route: 'display',
            tab: 'bluetooth',
            title: '无线外设电量（蓝牙 / 2.4G）',
            desc: '插上自动识别：查看蓝牙与罗技 / 雷蛇 / ROG / 赛睿 / ATK / 手柄等 2.4G 外设电量与低电提醒',
            icon: 'bluetooth',
            iconBg: 'linear-gradient(180deg, #3b9eff 0%, #1d4ed8 100%)',
            badge: '自动识别',
            keywords: ['蓝牙', '2.4g', '外设电量', '鼠标电量', '耳机电量', '手柄电量', '低电量', '罗技', '雷蛇', 'rog'],
          },
          {
            id: 'feat:screen-test',
            route: 'display',
            tab: 'screentest',
            title: '屏幕坏点与漏光检测',
            desc: '全屏纯色、灰阶与网格图案快速检验新显示器或排查亮点 / 暗点',
            icon: 'scan-eye',
            iconBg: 'linear-gradient(180deg, #38bdf8 0%, #0284c7 100%)',
            keywords: ['坏点', '漏光', '屏幕检测', '纯色测试'],
          },
          {
            id: 'feat:kbd-test',
            route: 'display',
            tab: 'keyboard',
            title: '键盘按键触发测试',
            desc: '交互式按压检测每个按键与无冲表现，精准区分左右 Shift / Ctrl / Alt / Win',
            icon: 'keyboard',
            iconBg: 'linear-gradient(180deg, #818cf8 0%, #4f46e5 100%)',
            keywords: ['键盘测试', '按键失灵', '无冲', '机械键盘'],
          },
        ],
      },
    ],
  },
  {
    id: 'perf',
    label: '性能与清理',
    shortDesc: '开机自启、CPU 防卡顿、内存自动释放、各盘空间分析与缓存清理、硬盘健康',
    gradient: 'linear-gradient(180deg, #5e8aff 0%, #4361ee 100%)',
    icon: 'cpu',
    keywords: ['性能', '清理', '卡顿', '开机慢', '自启动', 'cpu', '内存', 'c盘', '空间', '大文件', '缓存', '硬盘', 'smart', '配置单'],
    prefetchRoutes: ['startup', 'hardware'],
    sections: [
      {
        id: 'perf-smooth',
        title: '流畅度与开机加速',
        items: [
          {
            id: 'feat:startup',
            route: 'startup',
            tab: null,
            title: '开机自启动管理',
            desc: '聚合 7 大来源扫描全部开机项，用人话标注用途，一键关闭拖慢开机的程序',
            icon: 'rocket',
            iconBg: 'linear-gradient(180deg, #5ac8fa 0%, #0a84ff 100%)',
            badge: '常用',
            keywords: ['开机慢', '自启动', '开机项', 'startup', '禁止自启'],
          },
          {
            id: 'feat:cpu-guard',
            route: 'hardware',
            tab: 'cpu',
            title: 'CPU 防卡顿守护与真凶诊断',
            desc: '高负载自动为鼠标和前台留核防卡顿，450ms 快速按程序揪出是谁拖慢了电脑',
            icon: 'cpu',
            iconBg: 'linear-gradient(180deg, #6366f1 0%, #4338ca 100%)',
            inlineToggle: 'cpu_guard',
            keywords: ['cpu', '防卡顿', '电脑卡', '鼠标卡顿', '卡顿诊断', 'probalance', '留核', 'cargo'],
          },
          {
            id: 'feat:mem-guard',
            route: 'hardware',
            tab: 'memory',
            title: '内存监控、泄漏诊断与释放',
            desc: '提交内存预警、进程增长排行、历史快照与物理内存释放',
            icon: 'memory',
            iconBg: 'linear-gradient(180deg, #3b9eff 0%, #1d4ed8 100%)',
            inlineToggle: 'mem_guard',
            keywords: ['内存', '内存高', '释放内存', '内存守护', 'ram', '备用列表', 'commit', '内存耗尽', '内存异常', '泄漏', '泄露', '提交', 'oom'],
          },
        ],
      },
      {
        id: 'perf-storage',
        title: '空间清理与硬盘健康',
        items: [
          {
            id: 'feat:disk-space',
            route: 'hardware',
            tab: 'space',
            title: '空间占用与大文件分析',
            desc: '按用途查看各盘占用，逐层定位大文件，了解哪些应该保留或迁移',
            icon: 'folder-search',
            iconBg: 'linear-gradient(180deg, #fb923c 0%, #ea580c 100%)',
            keywords: ['c盘红了', 'c盘满', '空间不足', '大文件', '文件夹大小', '占空间'],
          },
          {
            id: 'feat:app-caches',
            route: 'hardware',
            tab: 'caches',
            title: '磁盘空间与缓存清理',
            desc: '先看整盘占用，再按清理影响选择缓存。可逐项核对路径和清理后果',
            icon: 'sparkles',
            iconBg: 'linear-gradient(180deg, #34d399 0%, #059669 100%)',
            keywords: ['清理缓存', '垃圾清理', '微信占空间', 'qq缓存', 'ollama', 'steam', 'nvidia', 'chrome'],
          },
          {
            id: 'feat:sys-storage',
            route: 'system',
            tab: 'storage',
            title: '系统缓存与回收站',
            desc: '按磁盘检查系统临时文件、更新缓存和回收站，查看休眠文件与虚拟内存占用',
            icon: 'trash',
            iconBg: 'linear-gradient(180deg, #60a5fa 0%, #2563eb 100%)',
            keywords: ['临时文件', '回收站', '更新缓存', '休眠文件', '虚拟内存'],
          },
          {
            id: 'feat:disk-smart',
            route: 'hardware',
            tab: 'smart',
            title: '硬盘 SMART 健康与 TRIM',
            desc: '免管理员查看 NVMe 固态硬盘温度、剩余寿命与通电时长，支持一键执行 SSD TRIM',
            icon: 'hard-drive',
            iconBg: 'linear-gradient(180deg, #2dd4bf 0%, #0d9488 100%)',
            keywords: ['硬盘健康', 'smart', '固态寿命', '硬盘温度', 'nvme', 'trim'],
          },
          {
            id: 'feat:hw-specs',
            route: 'hardware',
            tab: 'specs',
            title: '本机完整硬件配置单',
            desc: '一键汇总 CPU、主板、内存条、显卡、硬盘与显示器型号，支持直接复制分享',
            icon: 'clipboard-list',
            iconBg: 'linear-gradient(180deg, #94a3b8 0%, #475569 100%)',
            keywords: ['配置单', '看配置', '显卡型号', '主板型号', '内存条', 'specs'],
          },
        ],
      },
    ],
  },
  {
    id: 'apps',
    label: '应用与隐私',
    shortDesc: '可疑链接与文件云端查验、软件更新卸载、Win11 预装精简、驱动备份、暂停更新与反广告',
    gradient: 'linear-gradient(180deg, #a78bfa 0%, #6d5dfc 100%)',
    icon: 'shield-check',
    keywords: ['软件', '卸载', '升级', '预装', '驱动', '更新', '广告', '隐私', '安全', '修复', '白纸图标', 'defender', '链接查验', '钓鱼', '偷ip', 'urlscan', 'virustotal', '查毒', '沙盒'],
    prefetchRoutes: ['software', 'security'],
    sections: [
      {
        id: 'apps-software',
        title: '软件、预装与驱动管理',
        items: [
          {
            id: 'feat:app-cleanup',
            route: 'software',
            tab: 'cleanup',
            title: '应用清理与卸载',
            desc: '按应用查看缓存占用，确认清理目录，或搜索和卸载已安装的桌面软件',
            icon: 'trash',
            iconBg: 'linear-gradient(180deg, #33c6bd 0%, #078888 100%)',
            keywords: ['应用清理', '清理应用', '应用卸载', '软件卸载', '卸载软件', '卸载应用', '已安装的应用', '缓存', '垃圾', '释放空间', 'app cleanup', 'uninstall'],
          },
          {
            id: 'feat:winget-apps',
            route: 'software',
            tab: 'apps',
            title: '软件升级与装机迁移 (WinGet)',
            desc: '一键批量更新常用软件、搜索安装新软件，或导出/导入重装系统用的软件清单',
            icon: 'package',
            iconBg: 'linear-gradient(180deg, #a78bfa 0%, #6d5dfc 100%)',
            keywords: ['软件升级', 'winget', '装机清单', '重装迁移'],
          },
          {
            id: 'feat:default-browser',
            route: 'software',
            tab: 'browser',
            title: '默认浏览器',
            desc: '查看网页链接由哪个浏览器打开，选择浏览器并在 Windows 中确认更改',
            icon: 'globe',
            iconBg: 'linear-gradient(180deg, #39c4ed 0%, #1576e8 100%)',
            keywords: ['默认应用', '网页链接', '浏览器切换', 'default browser', 'http', 'https', 'edge', 'chrome', 'firefox', 'brave', '夸克'],
          },
          {
            id: 'feat:uwp-debloat',
            route: 'software',
            tab: 'uwp',
            title: 'Win11 预装应用精简 (UWP)',
            desc: '安全卸载用不到的微软预装应用（如资讯、天气、Copilot 等），核心组件自动加锁保护',
            icon: 'package-x',
            iconBg: 'linear-gradient(180deg, #f472b6 0%, #db2777 100%)',
            keywords: ['预装软件', '卸载自带', 'uwp', 'appx', '精简', 'copilot'],
          },
          {
            id: 'feat:drivers',
            route: 'software',
            tab: 'drivers',
            title: '驱动备份与旧驱动清理',
            desc: '一键备份电脑全部第三方驱动，顺手清掉显卡更新残留的几个 GB 旧驱动包',
            icon: 'driver',
            iconBg: 'linear-gradient(180deg, #60a5fa 0%, #2563eb 100%)',
            keywords: ['驱动备份', '旧驱动清理', 'nvidia旧驱动', 'driverstore'],
          },
          {
            id: 'feat:win-features',
            route: 'software',
            tab: 'features',
            title: 'Windows 可选功能与运行库',
            desc: '开关 WSL / Windows 沙盒 / Hyper-V，并检测游戏和软件常见的 VC++ / .NET 运行库缺失',
            icon: 'layers',
            iconBg: 'linear-gradient(180deg, #94a3b8 0%, #475569 100%)',
            keywords: ['运行库', 'vc++', 'dotnet', 'directx', '沙盒', 'hyper-v', '缺少dll'],
          },
        ],
      },
      {
        id: 'apps-privacy-repair',
        title: '系统更新、隐私去噪与修复',
        items: [
          {
            id: 'feat:link-inspector',
            route: 'security',
            tab: 'inspector',
            title: '可疑链接与文件云端查验',
            desc: '本机零接触目标链接防偷 IP：双云端 (urlscan.io + VirusTotal) 全中文判毒与网页截图，支持文件指纹查毒',
            icon: 'scan-search',
            iconBg: 'linear-gradient(180deg, #2dd4bf 0%, #0d9488 100%)',
            badge: '防偷 IP',
            keywords: ['可疑链接', '链接查验', '防钓鱼', '钓鱼链接', '偷ip', '抓ip', 'webhook', 'grabify', 'urlscan', 'virustotal', '云端沙盒', '沙盒', '查毒', '可疑文件', '文件体检'],
          },
          {
            id: 'feat:security-main',
            route: 'security',
            tab: 'main',
            title: '暂停更新、反广告与隐私策略',
            desc: '暂停烦人的 Windows 更新并防半夜自动重启，一键关闭系统推广广告、Bing 与遥测',
            icon: 'shield-check',
            iconBg: 'linear-gradient(180deg, #ff6b6b 0%, #e11d48 100%)',
            badge: '常用',
            keywords: ['暂停更新', '关闭更新', '防自动重启', '去广告', '关闭广告', '隐私', 'uac', '锁屏推荐', 'copilot'],
          },
          {
            id: 'feat:defender-excl',
            route: 'security',
            tab: 'defender',
            title: 'Microsoft Defender 防护状态',
            desc: '查看实时防护状态，按需只读查看排除项',
            icon: 'shield-alert',
            iconBg: 'linear-gradient(180deg, #fb923c 0%, #ea580c 100%)',
            keywords: ['defender', '杀毒白名单', '排除目录', '误杀', 'msmpeng', '隔离', '防护', '安全中心'],
          },
          {
            id: 'feat:sys-repair',
            route: 'system',
            tab: 'repair',
            title: '系统健康一键修复 (SFC / DISM)',
            desc: '桌面图标变白纸、系统组件异常或更新卡死时，一键运行官方修复与重建图标缓存',
            icon: 'wrench',
            iconBg: 'linear-gradient(180deg, #34d399 0%, #059669 100%)',
            keywords: ['系统修复', '图标变白纸', '白纸图标', 'sfc', 'dism', '系统坏了', '更新卡死'],
          },
        ],
      },
    ],
  },
  {
    id: 'tools',
    label: '工具与电源',
    shortDesc: '我的绿色便携工具、删不掉文件解锁、取色与字体、电源方案与定时开关机',
    gradient: 'linear-gradient(180deg, #ff9f40 0%, #f59e0b 100%)',
    icon: 'wrench',
    keywords: ['工具', '绿色工具', '文件占用', '删不掉', '取色', '字体', '剪贴板', '电源', '休眠', '定时关机', '校时', 'bios'],
    prefetchRoutes: ['toolbox', 'power', 'schedule'],
    sections: [
      {
        id: 'tools-util',
        title: '日常效率小工具',
        items: [
          {
            id: 'feat:ext-tools',
            route: 'toolbox',
            tab: 'external',
            title: '我的外部绿色工具箱',
            desc: '集中收纳本机绿色便携 exe（如 Everything / CPU-Z），支持一键启动并固定到首页卡片',
            icon: 'box',
            iconBg: 'linear-gradient(180deg, #fbbf24 0%, #d97706 100%)',
            badge: '可钉首页',
            keywords: ['绿色工具', '便携软件', '启动器', '我的工具', 'exe'],
          },
          {
            id: 'feat:file-lock',
            route: 'toolbox',
            tab: 'filelock',
            title: '文件占用解除（删不掉解锁）',
            desc: '删除文件或文件夹提示“已在另一程序中打开”时，秒查占用进程并一键解除',
            icon: 'file-key',
            iconBg: 'linear-gradient(180deg, #fb7185 0%, #e11d48 100%)',
            keywords: ['删不掉', '正在使用', '文件占用', '解锁文件', 'locksmith'],
          },
          {
            id: 'feat:quick-utils',
            route: 'toolbox',
            tab: 'utils',
            title: '屏幕取色器、字体预览与剪贴板',
            desc: '11×11 物理像素放大镜吸色、已装字体实时试打预览，以及剪贴板一键转纯文本 / 清空',
            icon: 'pipette',
            iconBg: 'linear-gradient(180deg, #c084fc 0%, #9333ea 100%)',
            keywords: ['取色器', '吸管', '颜色', '字体预览', '剪贴板', '纯文本'],
          },
        ],
      },
      {
        id: 'tools-power',
        title: '电源、省电与定时计划',
        items: [
          {
            id: 'feat:power-main',
            route: 'power',
            tab: 'main',
            title: '电源方案、休眠与唤醒控制',
            desc: '切换平衡 / 高性能 / 卓越性能、调整息屏与睡眠时长、禁止半夜碰鼠标误唤醒',
            icon: 'zap',
            iconBg: 'linear-gradient(180deg, #ffd426 0%, #f59e0b 100%)',
            keywords: ['电源', '高性能', '息屏', '睡眠', '休眠', '鼠标误唤醒', '半夜自动开机', '快速启动'],
          },
          {
            id: 'feat:power-ecoqos',
            route: 'power',
            tab: 'ecoqos',
            title: '后台自动节流（效率模式）',
            desc: '自动把后台程序切入 Win11 EcoQoS 省电降温模式，前台正在用的窗口保持满血',
            icon: 'leaf',
            iconBg: 'linear-gradient(180deg, #4cd964 0%, #249b41 100%)',
            keywords: ['省电', '降温', 'ecoqos', '效率模式', '后台节流'],
          },
          {
            id: 'feat:schedule-main',
            route: 'schedule',
            tab: 'main',
            tabAliases: ['ntp'],
            title: '定时开关机、进 BIOS 与时间同步',
            desc: '设置倒计时关机、每天定时睡眠或唤醒、一键重启直进 UEFI BIOS 与 NTP 精准校时',
            icon: 'clock',
            iconBg: 'linear-gradient(180deg, #ff9f40 0%, #ea580c 100%)',
            keywords: ['定时关机', '倒计时关机', '自动开机', '进bios', 'uefi', '时间不准', 'ntp校时'],
          },
        ],
      },
    ],
  },
];

export const ADVANCED_NAV_ITEMS: AdvancedNavItem[] = [
  {
    id: 'adv:services',
    route: 'services',
    tab: null,
    tabAliases: ['services', 'tasks'],
    label: '服务与计划任务',
    desc: '隔离微软核心服务，管理第三方后台服务与系统计划任务',
    icon: 'server',
    iconBg: 'linear-gradient(180deg, #8e8e93 0%, #636366 100%)',
    focusedSingleTab: false,
  },
  {
    id: 'adv:env',
    route: 'system',
    tab: 'path',
    tabAliases: ['env'],
    label: '环境变量与 PATH',
    desc: '可视化编辑用户/系统 PATH 与全量环境变量，自动备份可回滚',
    icon: 'variable',
    iconBg: 'linear-gradient(180deg, #64748b 0%, #475569 100%)',
    focusedSingleTab: true,
  },
  {
    id: 'adv:wsl',
    route: 'system',
    tab: 'wsl',
    label: 'WSL2 内存与配置',
    desc: '一键关闭 WSL2 释放内存并可视化编辑 .wslconfig 限额',
    icon: 'terminal',
    iconBg: 'linear-gradient(180deg, #64748b 0%, #475569 100%)',
    focusedSingleTab: true,
  },
  {
    id: 'adv:certs',
    route: 'security',
    tab: 'certs',
    label: '流氓软件证书拦截',
    desc: '将指定软件厂商签名证书加入系统不受信任列表（可撤销）',
    icon: 'ban',
    iconBg: 'linear-gradient(180deg, #f87171 0%, #dc2626 100%)',
    focusedSingleTab: false,
  },
  {
    id: 'adv:audit',
    route: 'audit',
    tab: null,
    tabAliases: ['logs', 'crash'],
    label: '审计、回滚与蓝屏',
    desc: '后悔药中心：一键撤销历史修改、系统还原点与蓝屏崩溃解读',
    icon: 'history',
    iconBg: 'linear-gradient(180deg, #38bdf8 0%, #0284c7 100%)',
    focusedSingleTab: false,
  },
];

/** High-frequency direct feature shortcuts shown when opening Ctrl+K search. */
export const QUICK_JUMP_SHORTCUTS: QuickJumpShortcut[] = [
  {
    id: 'quick:ctx',
    label: '右键菜单管理',
    hint: '管理与精简右键菜单',
    route: 'system',
    tab: 'context',
    icon: 'mouse-pointer',
    iconBg: 'linear-gradient(180deg, #818cf8 0%, #4f46e5 100%)',
  },
  {
    id: 'quick:traffic',
    label: '梯子流量统计',
    hint: '分软件实时流量与排行',
    route: 'network',
    tab: 'traffic',
    icon: 'activity',
    iconBg: 'linear-gradient(180deg, #2dd4bf 0%, #0d9488 100%)',
  },
  {
    id: 'quick:cspace',
    label: '磁盘空间分析',
    hint: '大文件扫描与目录占用',
    route: 'hardware',
    tab: 'space',
    icon: 'folder-search',
    iconBg: 'linear-gradient(180deg, #fb923c 0%, #ea580c 100%)',
  },
  {
    id: 'quick:cursor',
    label: '鼠标锁定解锁',
    hint: 'ClipCursor 抓凶与急救',
    route: 'toolbox',
    tab: 'cursor',
    icon: 'crosshair',
    iconBg: 'linear-gradient(180deg, #fb923c 0%, #ea580c 100%)',
  },
  {
    id: 'quick:filelock',
    label: '文件占用解除',
    hint: '查看占用进程并解锁',
    route: 'toolbox',
    tab: 'filelock',
    icon: 'file-key',
    iconBg: 'linear-gradient(180deg, #fb7185 0%, #e11d48 100%)',
  },
  {
    id: 'quick:bt',
    label: '无线外设电量',
    hint: '蓝牙与 2.4G 设备电量',
    route: 'display',
    tab: 'bluetooth',
    icon: 'bluetooth',
    iconBg: 'linear-gradient(180deg, #3b9eff 0%, #1d4ed8 100%)',
  },
];

export function getHubById(id: PrimaryHubId): HubDefinition {
  return PRIMARY_HUBS.find((h) => h.id === id) ?? PRIMARY_HUBS[0];
}

export function getHubAllFeatures(hub: HubDefinition): HubFeatureItem[] {
  return hub.sections.flatMap((s) => s.items);
}

/** Canonical default tab when a multi-tab route is navigated to without an explicit tab. */
export function defaultTabForRoute(route: RouteId): string | null {
  switch (route) {
    case 'network':
      return 'basic';
    case 'hardware':
      return 'smart';
    case 'system':
      return 'appearance';
    case 'toolbox':
      return 'filelock';
    case 'software':
      return 'apps';
    case 'display':
      return 'main';
    case 'power':
      return 'main';
    case 'schedule':
      return 'main';
    case 'security':
      return 'main';
    default:
      return null;
  }
}

export interface FeatureResolution {
  hub: HubDefinition | null;
  feature: HubFeatureItem | null;
  advanced: AdvancedNavItem | null;
}

export function resolveFeatureLocation(
  route: RouteId,
  tab: string | null,
  preferredHub: PrimaryHubId | null = null,
): FeatureResolution {
  if (route === 'overview' || route === 'settings') {
    return { hub: null, feature: null, advanced: null };
  }
  const effectiveTab = tab ?? defaultTabForRoute(route);

  // 1. Check exact match in Advanced Drawer first (so system:path, system:wsl, security:certs resolve accurately)
  for (const adv of ADVANCED_NAV_ITEMS) {
    if (adv.route !== route) continue;
    if (adv.tab === null && (tab === null || adv.tabAliases?.includes(tab))) {
      return { hub: null, feature: null, advanced: adv };
    }
    if (adv.tab !== null && (effectiveTab === adv.tab || (tab !== null && adv.tabAliases?.includes(tab)))) {
      return { hub: null, feature: null, advanced: adv };
    }
  }

  // 2. If entered from a specific Hub, prefer a match inside that Hub first
  if (preferredHub) {
    const hub = getHubById(preferredHub);
    for (const sec of hub.sections) {
      for (const item of sec.items) {
        if (item.route !== route) continue;
        if (
          item.tab === null ||
          item.tab === effectiveTab ||
          (tab !== null && item.tabAliases?.includes(tab))
        ) {
          return { hub, feature: item, advanced: null };
        }
      }
    }
  }

  // 3. Check canonical exact match across Primary Hubs (skip secondary aliases on first pass)
  let aliasHit: FeatureResolution | null = null;
  for (const hub of PRIMARY_HUBS) {
    for (const sec of hub.sections) {
      for (const item of sec.items) {
        if (item.route !== route) continue;
        const matched =
          item.tab === null ||
          item.tab === effectiveTab ||
          (tab !== null && item.tabAliases?.includes(tab));
        if (!matched) continue;
        if (!item.secondaryAlias) {
          return { hub, feature: item, advanced: null };
        }
        if (!aliasHit) {
          aliasHit = { hub, feature: item, advanced: null };
        }
      }
    }
  }
  if (aliasHit) return aliasHit;

  // 4. Fallback: first hub owning this route
  for (const hub of PRIMARY_HUBS) {
    const first = getHubAllFeatures(hub).find((f) => f.route === route);
    if (first) {
      return { hub, feature: first, advanced: null };
    }
  }

  return { hub: null, feature: null, advanced: null };
}
