// Models supported by the native adapter. No account or MIoT identifiers are
// needed here. Keys and revisions are scoped to the running session.
export type MijiaAction = 'powerOn' | 'powerOff' | 'startWash' | 'pause' | 'stopWash' | 'washSettings'
  | 'startHeat' | 'stopHeat' | 'warmOn' | 'warmOff'
  | 'warmTemp' | 'waterMode' | 'targetTemp' | 'coolOn' | 'coolOff' | 'chlorineOn' | 'chlorineOff';

export type WasherField = 'washMode' | 'washTemp' | 'rinses' | 'spin' | 'soakTime' | 'washTime'
  | 'steam' | 'highWater' | 'sleep' | 'shakeTime' | 'beads' | 'recommend' | 'sound'
  | 'detergentAuto' | 'detergentDose' | 'softenerAuto' | 'softenerDose';
export type WasherValues = Partial<Record<WasherField, boolean | number>>;

export interface Appliance {
  key: string;
  revision: string;
  model: string;
  room?: string;
  home?: string;
  shared?: boolean;
  favorite?: boolean;
  readonly?: boolean;
  generic?: {
    type: string | null;
    fields: HomeField[];
    loaded: boolean;
    guarded?: boolean;
  };
  name: string;
  issue: string | null;
  online: boolean | null;
  ops: MijiaAction[];
  status: number | null;
  mode: number | null;
  fault: number | null;
  washer?: {
    settings: WasherValues;
    cycles: number | null;
    filterDirty: boolean | null;
    remoteProtection: boolean | null;
    reservation: number | null;
    reservationTime: number | null;
    shakeReminder: boolean | null;
    disinfectant: boolean | null;
    stage: number | null;
    minutes: number | null;
    door: number | null;
    locked: boolean | null;
    protected: boolean | null;
    detergentLow: boolean | null;
    softenerLow: boolean | null;
    temperature: number | null;
    rpm: number | null;
    rinses: number | null;
  };
  kettle?: {
    temperature: number | null;
    target: number | null;
    warm: boolean | null;
    warmTemp: number | null;
    cooling: boolean | null;
    dechlorination: boolean | null;
    childLock: boolean | null;
    outlet: number | null;
    boil: boolean | null;
  };
}

export interface HomeField {
  id: number;
  service: string;
  name: string;
  unit: string;
  value: number | boolean | null;
  action: boolean;
  writable: boolean;
  choices: [number, string][];
  range: [number, number, number] | null;
}
export type Adjustment = { key: string; revision: string; field: number; value: number | boolean };
export interface HomeConnection { remembered: boolean; alerts: boolean }
export interface HomeSnapshot extends HomeConnection { devices: Appliance[]; partial?: boolean }
export interface LoginCode { id: string; png: string; seconds: number }
export interface Change { key: string; revision: string; op: MijiaAction; value?: number; changes?: WasherValues }
export type HomeRequest = { kind: 'begin' | 'connection' | 'snapshot' | 'disconnect' }
  | { kind: 'remember'; enabled: boolean }
  | { kind: 'poll' | 'cancel'; id: string }
  | { kind: 'finish'; id: string; remember: boolean }
  | { kind: 'alerts'; enabled: boolean; english: boolean }
  | { kind: 'inspect'; key: string }
  | { kind: 'favorite'; key: string; enabled: boolean }
  | { kind: 'adjust'; change: Adjustment }
  | { kind: 'control'; control: Change };

type Copy = readonly [string, string];
export type Translate = (zh: string, en: string) => string;
const washerStates: Copy[] = [
  ['已关机', 'Off'], ['待机', 'Ready'], ['已暂停', 'Paused'], ['运行中', 'Running'],
  ['已预约', 'Scheduled'], ['洗衣完成', 'Finished'],
];
const washSteps: Copy[] = [
  ['未运行', 'Idle'], ['预约中', 'Scheduled'], ['称重中', 'Weighing'], ['蒸汽除菌', 'Steam'],
  // This model's English MIoT descriptions are offset. Follow its numbered Chinese labels.
  ['预洗中', 'Prewashing'], ['洗涤浸泡', 'Soaking'], ['主洗中', 'Washing'], ['漂洗中', 'Rinsing'],
  ['防皱浸泡', 'Anti-crease'], ['脱水中', 'Spinning'], ['烘干中', 'Drying'], ['烘干后冷却', 'Cooling'],
  ['等待吹风抖散', 'Waiting to tumble'], ['吹风抖散', 'Tumbling'], ['衣物护理', 'Fabric care'], ['洗衣完成', 'Finished'],
];
const waterStates: Copy[] = [
  ['已关机', 'Off'], ['待机', 'Ready'], ['烧水中', 'Heating'], ['烧水完成', 'Heated'],
  ['除氯中', 'Dechlorinating'], ['风冷中', 'Fan cooling'], ['保温中', 'Keeping warm'],
  ['保温结束', 'Keep warm ended'], ['降温中', 'Cooling'], ['故障', 'Fault'], ['升级中', 'Updating'],
];
const waterModes: Record<number, Copy> = {
  1: ['自来水', 'Tap water'], 2: ['纯净水', 'Purified'], 3: ['凉白开', 'Cooled boiled water'],
};
const washerModes: Record<number, Copy> = {
  1: ['混合洗', 'Mixed'], 3: ['快速洗', 'Quick'], 4: ['轻柔洗', 'Delicates'], 5: ['大件洗', 'Bulky'],
  6: ['漂洗＋脱水', 'Rinse & spin'], 7: ['单脱水', 'Spin only'], 10: ['自定义', 'Custom'], 11: ['强力洗', 'Intensive'],
  12: ['婴童洗', 'Baby care'], 13: ['筒清洁', 'Drum clean'], 15: ['羊毛洗', 'Wool'], 16: ['羽绒服', 'Down'],
  18: ['棉麻洗', 'Cotton'], 19: ['化纤洗', 'Synthetics'], 20: ['内衣洗', 'Underwear'], 21: ['高温洗', 'Hot'],
  22: ['冲锋衣', 'Outerwear'], 24: ['智能洗', 'Smart'], 25: ['运动服', 'Sportswear'], 27: ['新衣洗', 'New clothes'],
  28: ['真丝洗', 'Silk'], 29: ['牛仔洗', 'Denim'], 55: ['随心洗', 'Flexible'], 57: ['香薰洗', 'Aroma'],
  59: ['祛味熨烫', 'Steam care'], 62: ['除菌螨', 'Hygiene'],
};

export function applianceName(d: Appliance, t: Translate) {
  if (d.generic) return d.name || d.model || t('未命名设备', 'Unnamed device');
  return d.name || (d.washer ? t('智投洗 Pro 10kg', 'Pro washer 10 kg') : t('智能电热水瓶 5L', 'Water dispenser 5 L'));
}

export function modeText(d: Appliance, t: Translate, value = d.mode) {
  const label = value == null ? undefined : (d.washer ? washerModes : waterModes)[value];
  return label ? t(...label) : '—';
}

export function statusText(d: Appliance, t: Translate) {
  if (d.online === false) return t('离线', 'Offline');
  if (d.issue === 'unknownModel') return t('基础信息', 'Details only');
  if (d.issue) return t('暂时无法读取', 'Unavailable');
  if (d.fault) return t(`故障 ${d.fault}`, `Fault ${d.fault}`);
  if (d.generic) {
    const state = d.generic.fields.find(f => f.name === 'on' && typeof f.value === 'boolean');
    if (state) return state.value ? t('已开启', 'On') : t('已关闭', 'Off');
    return d.online ? t('在线', 'Online') : t('状态未知', 'Unknown');
  }
  if (d.washer && d.status === 3 && d.washer.stage && washSteps[d.washer.stage]) return t(...washSteps[d.washer.stage]);
  const state = d.status == null ? undefined : (d.washer ? washerStates : waterStates)[d.status];
  return state ? t(...state) : t('状态未知', 'Unknown');
}

export function metric(d: Appliance, t: Translate): [string, string] {
  if (d.online === false || d.issue) return ['—', ''];
  if (d.kettle?.temperature != null) return [String(+d.kettle.temperature.toFixed(1)), '°C'];
  if (d.washer && d.washer.minutes != null && (d.status === 2 || d.status === 3)) {
    return [String(d.washer.minutes), t('分钟', 'min')];
  }
  return [statusText(d, t), ''];
}

export const options = {
  waterMode: [1, 2, 3], washMode: [24, 1, 3, 5, 6, 7, 4, 11, 12, 15, 16, 18, 19, 20, 22, 25, 27, 28, 29, 57, 59, 21, 62, 13, 55, 10],
  washTemp: [0, 40, 60, 95], spin: [0, 400, 600, 800, 1000, 1200], rinses: [0, 1, 2, 3, 4, 5],
};
export type Selection = keyof typeof options;
export function choiceText(d: Appliance, op: Selection, value: number, t: Translate) {
  if (op === 'waterMode' || op === 'washMode') return modeText(d, t, value);
  if (op === 'washTemp') return value ? `${value} °C` : t('常温', 'Cold');
  if (op === 'rinses') return t(`${value} 次`, `${value}`);
  return value ? `${value} rpm` : t('不脱水', 'No spin');
}

const washerLabels: Record<WasherField, Copy> = {
  washMode: ['洗涤程序', 'Program'], washTemp: ['洗涤温度', 'Temperature'],
  spin: ['脱水转速', 'Spin speed'], rinses: ['漂洗次数', 'Rinses'],
  soakTime: ['浸泡时长', 'Soak time'], washTime: ['洗涤时长', 'Wash time'], shakeTime: ['抖散时长', 'Tumble time'],
  steam: ['蒸汽除菌', 'Steam sanitizing'], highWater: ['高水位', 'Extra water'], sleep: ['睡眠模式', 'Sleep mode'],
  beads: ['洗衣凝珠', 'Laundry pods'], recommend: ['智能推荐', 'Smart suggestions'], sound: ['提示音', 'Sounds'],
  detergentAuto: ['洗衣液自动投放', 'Auto-dose detergent'], detergentDose: ['洗衣液投放量', 'Detergent dose'],
  softenerAuto: ['柔顺剂自动投放', 'Auto-dose softener'], softenerDose: ['柔顺剂投放量', 'Softener dose'],
};
export function washerLabel(field: WasherField, t: Translate) { return t(...washerLabels[field]); }

const doses: Copy[] = [['少量', 'Low'], ['标准', 'Normal'], ['多量', 'High'], ['大量', 'Extra']];
export function washerValue(d: Appliance, field: WasherField, value: boolean | number | undefined, t: Translate) {
  if (value == null) return '—';
  if (typeof value === 'boolean') return value ? t('开启', 'On') : t('关闭', 'Off');
  if (field === 'washMode' || field === 'washTemp' || field === 'spin' || field === 'rinses') {
    return choiceText(d, field, value, t);
  }
  if (field === 'detergentDose' || field === 'softenerDose') return doses[value] ? t(...doses[value]) : '—';
  return t(`${value} 分钟`, `${value} min`);
}

export function washerSettingsMatch(d: Appliance | undefined, changes: WasherValues) {
  const live = d?.washer?.settings;
  return !!live && d.online === true && !d.issue
    && (Object.keys(changes) as WasherField[]).every(k => changes[k] != null && changes[k] === live[k]);
}

// Drafts belong to one open washer sheet. Only values explicitly picked here
// can be sent. A power-on or program change can replace all other defaults.
export function washerPlan(d: Appliance, draft: WasherValues) {
  const live = d.washer?.settings ?? {};
  const fields = (Object.keys(washerLabels) as WasherField[])
    .filter(k => draft[k] != null && draft[k] !== live[k]);
  const missing = fields.filter(k => live[k] == null);
  const ready = d.online === true && !d.issue && (d.status === 1 || d.status === 5)
    && d.ops.includes('washSettings');
  const mode = fields.includes('washMode');
  const step = !ready || missing.includes('washMode') ? [] : mode ? ['washMode' as const]
    : fields.filter(k => live[k] != null).slice(0, 15);
  const changes: WasherValues = {};
  for (const k of step) changes[k] = draft[k];
  return { fields, missing, step, changes, mode };
}

const actions: Record<MijiaAction, Copy> = {
  powerOn: ['开机', 'Power on'], powerOff: ['关机', 'Power off'], startWash: ['开始洗衣', 'Start wash'],
  pause: ['暂停', 'Pause'], stopWash: ['结束洗衣', 'Stop wash'], washSettings: ['应用设置', 'Apply settings'],
  startHeat: ['开始加热', 'Start heating'], stopHeat: ['停止当前任务', 'Stop cycle'],
  warmOn: ['开启自动保温', 'Enable keep warm'], warmOff: ['关闭自动保温', 'Disable keep warm'],
  warmTemp: ['保温温度', 'Keep warm temperature'], targetTemp: ['目标温度', 'Target temperature'],
  waterMode: ['用水模式', 'Water mode'], coolOn: ['开启风冷', 'Enable fan cooling'], coolOff: ['关闭风冷', 'Disable fan cooling'],
  chlorineOn: ['开启除氯', 'Enable dechlorination'], chlorineOff: ['关闭除氯', 'Disable dechlorination'],
};
export function actionText(d: Appliance, op: MijiaAction, t: Translate) {
  if (op === 'startWash' && d.status === 2) return t('继续洗衣', 'Resume wash');
  if (op === 'stopWash' && d.status === 4) return t('取消预约', 'Cancel schedule');
  return t(...actions[op]);
}

const errors: Record<string, Copy> = {
  capacity: ['最多收藏 64 台设备。', 'You can pin up to 64 devices.'],
  range: ['超出设备支持的取值范围，请重新选择。', 'Choose a value supported by the device.'],
  spec: ['暂时无法获取设备规格，稍后可刷新重试。', 'Device specifications are unavailable. Refresh to try again.'],
  unknownModel: ['没有找到与此型号匹配的公开规格，暂时只能查看基础信息。', 'No matching public specification. Only device details are available.'],
  unreadable: ['米家没有返回可用读数。请核对设备连接和共享权限。', 'No readings available. Check the connection and sharing permissions.'],
  pendingRead: ['米家已接收，读数还未更新。请稍后刷新核对，避免重复操作。', 'Request accepted. Refresh to check the actual reading before trying again.'],
  busy: ['正在读取米家，请稍后再试。', 'Xiaomi Home is busy. Try again shortly.'],
  expired: ['二维码已过期，请刷新后重新扫码。', 'This code expired. Request a new one.'],
  login: ['小米未确认登录。请检查手机上的提示后重新扫码。', 'Sign-in was not confirmed. Check your phone and scan again.'],
  session: ['登录已失效，请重新扫码。', 'Session expired. Please sign in again.'],
  limited: ['请求过于频繁，请稍后刷新。', 'Too many requests. Try again later.'],
  storage: ['暂时无法读写本机登录信息。请稍后刷新，或确认使用的是原 Windows 账户。', 'Cannot access the saved sign-in. Refresh later or check that you are using the same Windows account.'],
  denied: ['米家未允许此操作。请检查共享权限和设备上的安全限制。', 'Request denied. Check sharing permissions and safety controls on the appliance.'],
  changed: ['设备状态或设置已变化，本次没有发送指令。请核对后再操作。', 'The appliance changed. No command was sent. Check the latest settings.'],
  unconfirmed: ['米家已接收，洗衣机还没返回一致的设置。请稍后刷新核对，避免重复操作。', 'Xiaomi accepted the request, but washer readings still differ. Refresh and check before trying again.'],
  partial: ['部分设置未被接受。请刷新并核对洗衣机当前值。', 'Some settings were rejected. Refresh and check the washer.'],
  uncertain: ['未收到明确回执。请先查看电器的实际状态，避免重复操作。', 'No clear reply. Check the appliance before trying again.'],
  unsupported: ['设备不支持此设置。', 'This setting is unsupported.'],
  address: ['小米返回了无法验证的地址，连接已停止。', 'Unrecognized Xiaomi endpoint. Connection stopped.'],
  protocol: ['米家返回的数据格式已变化，请稍后再试。', 'Unexpected Xiaomi response. Please try again later.'],
  platform: ['请在 Windows 版 WinDeck 中连接米家。', 'Use WinDeck on Windows to connect.'],
};
// Only automatic device reads use this schedule. A server rejecting a session,
// rate limits, permissions or a user command never trigger a retry here.
export function recoveryDelay(issue: string | null, failures: number) {
  if (!issue || !['network', 'timeout', 'busy', 'system', 'storage'].includes(issue)) return null;
  return [2500, 8000, 20000][failures] ?? null;
}

// IPC failures may include request information. Render only fixed messages.
export function issueText(code: unknown, t: Translate) {
  if (typeof code === 'string' && Object.hasOwn(errors, code)) return t(...errors[code]);
  return t('暂时无法连接米家，请检查网络后刷新。', 'Cannot reach Xiaomi Home. Check the network and refresh.');
}
