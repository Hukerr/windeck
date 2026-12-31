export type ServiceOp = 'enable' | 'start' | 'stop' | 'manual' | 'automatic' | 'upgrade' | 'repair' | 'viGem' | 'virtualHid' | 'trust';
export type Page = 'console' | 'pin' | 'apps' | 'config' | 'logs' | 'release' | 'instructions';
export type Session = 'stopped' | 'unknown' | 'free' | 'busy';
export interface Host {
  installed: boolean; root: string; standard: boolean; executable: boolean; registered: boolean; version: string;
  apollo: boolean; foreign: boolean; supported: boolean; steam: boolean; computer: string;
  gpus: string[]; screens: number; audio: boolean; connected: boolean; privateLan: boolean;
  firewall: 'home' | 'missing' | 'custom' | 'disabled' | 'policy' | 'broad' | 'blocked' | 'unknown';
  service: string; serviceOk: boolean; automatic: boolean; managed: boolean; config: boolean;
  addresses: string[]; residue: boolean; port: number; ports: number[]; portsKnown: boolean; vigem: boolean; hid: boolean;
  encoder: string; configuredEncoder: string; upnp: boolean; webScope: string; customCert: boolean;
  externalState: boolean; padPolicy: string; padDisabled: boolean; errorHint: string; discovery: string;
}
export interface Access {
  state: 'new' | 'ready' | 'login' | 'inactive' | 'trust' | 'unavailable';
  generated: boolean; message: string; hostName: string;
  clients: { uuid: string; name: string; enabled: boolean }[] | null;
  apps: string[] | null; vigem: boolean | null; hid: boolean | null; licensed: boolean | null;
}
export interface Snapshot {
  host: Host; access: Access; session: Session; message: string;
  prefs: { daily: boolean; automatic: boolean; checked: number; notice: string; latest: { version: string; notes: string; date: string; bytes: number } | null };
  hasUpdate: boolean; canUpgrade: boolean;
  workerUpdate: { version: string | null; mode: 'nsis' | 'portable'; release: string } | null;
}
export interface Progress { phase: string; received: number; total: number }
export interface Pending { id: string; name: string }
export type Input = { kind: 'inspect' | 'session' | 'check' | 'pending' }
  | { kind: 'maintain'; op: ServiceOp; confirmed: true }
  | { kind: 'preferences'; daily: boolean; automatic: boolean; confirmed: boolean }
  | { kind: 'open'; page: Page }
  | { kind: 'initialize' | 'revokeAll' | 'addDefaults'; confirmed: true }
  | { kind: 'revoke'; id: string; confirmed: true }
  | { kind: 'login' | 'personalize'; user: string; secret: string; confirmed?: true }
  | { kind: 'pair'; id: string; pin: string; name: string };
export type Choice = ServiceOp | 'initialize' | 'addDefaults' | 'revoke' | 'revokeAll' | 'autoInstall' | 'login' | 'personalize' | 'pair' | 'diagnose';
export type Translate = (zh: string, en: string) => string;
export const targets = [
  ['1280 × 800', 60, 15], ['1280 × 720', 60, 8],
  ['1280 × 800', 90, 25], ['1920 × 1080', 60, 30],
] as const;

export function canManage(h: Host) {
  return h.supported && h.standard && !h.apollo && !h.foreign && h.installed && h.executable && h.serviceOk;
}
export function canOpen(h: Host) {
  return h.serviceOk && !h.apollo && !h.foreign && h.service === 'Running' && h.config;
}
export function padStatus(s: Snapshot) {
  const { access: a, host: h } = s;
  if (h.padDisabled) return 'disabled';
  if (!h.padPolicy && a.state === 'ready' && (a.vigem || a.hid) && !a.licensed) return 'choice';
  if (h.padPolicy !== 'vigembus' && a.hid && a.licensed) return 'virtualHid';
  if (h.padPolicy !== 'virtualhid' && a.vigem) return 'viGem';
  if (a.hid && a.licensed === false) return 'license';
  if (h.hid || h.vigem) return 'check';
  return 'missing';
}
export function missingApps(s: Snapshot) {
  const apps = s.access.apps?.map(name => name.toLowerCase());
  if (!apps) return [];
  return ['Desktop', ...(s.host.steam ? ['Steam Big Picture'] : [])].filter(name => !apps.includes(name.toLowerCase()));
}
export function primary(s: Snapshot): Choice {
  const { host: h, access: a, session } = s;
  if (!h.supported || h.apollo || h.foreign || !h.standard || h.residue) return 'diagnose';
  const network = h.privateLan && h.connected && h.portsKnown && !h.ports.length && h.port === 47989;
  if (!h.installed) return network && ['missing', 'home', 'custom'].includes(h.firewall) ? 'enable' : 'diagnose';
  if (!canManage(h)) return 'diagnose';
  if (h.service === 'Stopped' && !h.ports.length) return 'start';
  if (h.service !== 'Running' || !h.config || h.customCert) return 'diagnose';
  if (a.state === 'trust') return 'trust';
  if (a.state === 'login') return 'login';
  if (a.state === 'new') return 'initialize';
  if (a.state !== 'ready' || session === 'unknown' || session === 'stopped' || !network || !h.screens || h.errorHint) return 'diagnose';
  if (h.firewall === 'missing') return session === 'free' && !h.upnp ? 'repair' : 'diagnose';
  if (['blocked', 'policy', 'unknown', 'disabled'].includes(h.firewall) || h.discovery === 'failed') return 'diagnose';
  return 'pair';
}
export function requiresWorker(choice: Choice): boolean {
  return ['enable', 'start', 'stop', 'manual', 'automatic', 'upgrade', 'repair', 'viGem', 'virtualHid', 'trust', 'autoInstall'].includes(choice);
}

export function helperInstructions(s: Snapshot, t: Translate, assisted = false, retry = false) {
  const entry = s.workerUpdate;
  if (!entry) return '';
  if (assisted) {
    if (retry) return t('已保留当前版本。请在更新设置中选择「重试更新」，并按 Windows 提示授权。',
      'Your version is unchanged. Choose Retry update in update settings and follow the Windows prompts.');
    return entry.mode === 'portable'
      ? t('在更新设置中选择安装完整版本即可保留设置，原便携文件不会被替换。',
        'Install the full edition from update settings to keep your preferences and the original portable file.')
      : t('WinDeck 将在空闲时准备更新。按 Windows 提示授权后即可继续，无需卸载。',
        'WinDeck will prepare the update when idle. Follow the Windows permission prompts to continue.');
  }
  const version = entry.version ? ' v' + entry.version : '';
  return t('本机管理组件' + version + ' 暂不支持串流维护。请从托盘完全退出 WinDeck，',
    'The installed helper' + version + ' cannot manage streaming. Quit WinDeck from the tray, then ') +
    (entry.mode === 'nsis'
      ? t('下载并运行 setup 安装包，覆盖安装一次即可，无需卸载。', 'run the setup installer once. No uninstall is needed.')
      : t('用新版 portable 便携程序替换原来的启动文件。', 'replace the original launcher with the new portable executable.'));
}

export function canRepair(s: Snapshot) {
  const h = s.host;
  return !s.workerUpdate && canManage(h) && (s.session === 'free' || h.service === 'Stopped') && h.privateLan && h.portsKnown &&
    !h.ports.length && h.port === 47989 && !h.customCert && !h.upnp && ['missing','custom'].includes(h.firewall);
}
export function retainRequest(previous: string, requests: Pending[]) {
  if (previous) return requests.find(item => item.id === previous)?.id ?? '';
  return requests.length === 1 ? requests[0].id : '';
}
export function validPin(value: string) { return /^[0-9]{4}$/.test(value); }

export function checks(s: Snapshot, t: Translate) {
  const {host: h, access: a, session} = s;
  const rows: { label: string; ok: boolean; detail: string }[] = [];
  function add(label: string, ok: boolean, detail: string) { rows.push({label, ok, detail}); }
  const safeHost = !h.residue && !h.apollo && !h.foreign && h.standard;
  add(t('串流环境', 'Host'), safeHost && h.supported,
    h.apollo ? t('发现 Apollo。请先使用原有服务，WinDeck 不会再装一套。', 'Apollo detected. Keep using your current host.') :
    h.residue ? t('发现残留的串流文件，为防止覆盖，请先用官方安装程序确认。','Existing files detected. Check them with the official installer.') :
    !safeHost ? t('发现其他串流进程或非标准安装，已保留原配置。', 'Another host or a custom installation was found.') :
    h.supported ? t('未发现冲突', 'No conflicts detected') : t('自动安装需要 Windows 11 x64。', 'Requires Windows 11 x64.'));
  add(t('家庭网络', 'Home network'), h.privateLan && h.connected,
    !h.connected ? t('请先连接网络。', 'Connect to a network.') : h.privateLan ? t('已连接专用网络，请让掌机接入同一路由器。','Private network. Use the same router on both devices.') :
    t('仅在可信的家中网络，把 Windows 网络配置文件改为“专用”。','Only mark a trusted home network as Private in Windows.'));
  const ports = h.portsKnown && h.port === 47989 && !h.ports.length;
  add(t('连接端口', 'Connection'), ports, !h.portsKnown ? t('无法确认端口，请重试。','Unable to check ports. Try again.') :
    h.ports.length ? t('其他程序占用了端口 ', 'Port conflict on ') + h.ports.join(', ') :
    h.port !== 47989 ? t('已有自定义端口，自动发现可能受限。','A custom port may limit discovery.') : t('标准端口可用','Standard ports available'));
  const fw = {
    home: t('只放行家庭专用网络','Home subnet only'), missing: h.installed ? t('还未放行家庭网络。','Home network rules are missing.') : t('安装时配置','Set up during installation'),
    custom: t('已有专用规则，未改动。无法连接时可补齐规则。','Existing private rules preserved. Repair can add missing rules.'),
    disabled: t('检测到防火墙未开启，请先开启保护。','Turn on Windows Firewall first.'),
    broad: t('已有规则允许更大范围的访问，建议在 Windows 中检查。','Existing access extends beyond the home network. Review in Windows.'),
    blocked: t('已有阻止规则，请在 Windows 防火墙中核对。','Review existing blocking rules in Windows Firewall.'),
    policy: t('系统策略限制了入站连接，请联系管理员。','Inbound access is limited by Windows policy.'),
    unknown: t('无法确认防火墙状态。','Firewall status is unavailable.'),
  };
  add(t('防火墙','Firewall'), h.firewall === 'home' || !h.installed && h.firewall === 'missing', fw[h.firewall]);
  add(t('显示器','Displays'), h.screens > 0, h.screens ? t('可用显示器数量 ', 'Available displays ') + h.screens : t('请接通并打开显示器。','Connect and turn on a display.'));
  add(t('声音','Audio'), h.audio, h.audio ? t('有可用的播放设备','Playback device available') : t('请检查扬声器和 Windows 音频服务。','Check your speakers and Windows Audio.'));
  const enc = h.encoder || h.gpus.join(' / ');
  add(t('画面编码','Encoding'), !!h.encoder && !h.errorHint, h.errorHint || (h.encoder ? enc : (enc ? enc + ' · ' : '') + t('服务启动后核对实际编码器','Encoder confirmed after host startup')));
  if (!h.installed) return rows;
  add('Sunshine', h.executable && h.serviceOk && h.config, h.executable && h.serviceOk && h.config ? h.version :
    t('安装、服务或配置不完整，请用官方安装器修复。','Incomplete installation. Use the official installer to repair.'));
  add(t('串流服务','Streaming service'), session === 'free' || session === 'busy', session === 'busy' ? t('串流尚未结束，已暂停维护。','Maintenance is on hold until streaming ends.') :
    session === 'free' ? t('可以接受连接','Accepting connections') : session === 'stopped' ? t('服务已停止','Stopped') : t('服务暂时没有响应，已暂停维护。','No response. Maintenance is on hold.'));
  add(t('自动发现','Auto-discovery'), h.discovery === 'ready', h.discovery === 'ready' ? t('服务已注册','Registered') :
    t('暂未确认自动发现，可在 LinDeck 手动添加电脑。','Discovery not confirmed. Add the PC manually in LinDeck.'));
  add(t('管理连接','Local management'), a.state === 'ready' && !h.upnp && h.webScope === 'pc',
    h.upnp || h.webScope !== 'pc' ? t('已有网络共享设置，请在官方管理页面检查。','Check existing network sharing settings.') : a.message ||
    (a.state === 'ready' ? t('已验证本机服务','Local identity verified') : t('等待本机管理授权','Waiting for local authorization')));
  const pad = padStatus(s);
  add(t('掌机手柄','Gamepad'), pad === 'virtualHid' || pad === 'viGem',
    ({ virtualHid:'Virtual HID', viGem:'ViGEmBus', disabled:t('原配置已禁用手柄。','Gamepad disabled in existing configuration.'),
      choice:t('请在官方设置的“输入”中选择手柄驱动并保存，建议选择全部可用驱动。','In the official input settings, choose and save a gamepad policy. All available drivers is recommended.'),
      license:t('Virtual HID 还需要有效许可。','Virtual HID requires a license.'),
      missing:t('需补充手柄支持。触屏和键鼠仍可使用。','Add gamepad support. Touch, mouse and keyboard remain available.'),
      check:t('已检测到驱动，尚未确认可用。请检查版本和服务配置。','Driver detected. Check its version and host settings.') })[pad]);
  return rows;
}
