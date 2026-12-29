import type { Appliance, HomeField, Translate } from './mijia';

type Pair = readonly [string, string];
const kinds: Record<string, Pair> = {
  light: ['灯具', 'Light'], fan: ['风扇', 'Fan'], 'air-conditioner': ['空调', 'Air conditioner'],
  'air-purifier': ['空气净化器', 'Air purifier'], humidifier: ['加湿器', 'Humidifier'],
  washer: ['洗衣机', 'Washer'], kettle: ['电热水瓶', 'Water dispenser'],
  'temperature-humidity-sensor': ['温湿度计', 'Climate sensor'], speaker: ['音箱', 'Speaker'],
  outlet: ['插座', 'Outlet'], vacuum: ['扫地机器人', 'Vacuum'], curtain: ['窗帘', 'Curtain'],
  sensor: ['传感器', 'Sensor'], refrigerator: ['冰箱', 'Refrigerator'], lock: ['门锁', 'Lock'],
  television: ['电视', 'Television'], switch: ['开关', 'Switch'], heater: ['取暖器', 'Heater'],
  camera: ['摄像机', 'Camera'], device: ['米家设备', 'Xiaomi device'],
};
const hints: Record<string, string> = {
  wifispeaker: 'speaker', aircondition: 'air-conditioner', airpurifier: 'air-purifier',
  weather: 'temperature-humidity-sensor', plug: 'outlet', lamp: 'light', fridge: 'refrigerator',
  acpartner: 'air-conditioner', tv: 'television', bulb: 'light', magnet: 'sensor',
};

// Product hints are for icons and captions only. No control is inferred here.
export function deviceKind(d: Appliance) {
  if (d.washer) return 'washer';
  if (d.kettle) return 'kettle';
  const hint = d.model?.split('.')[1] || '';
  const name = d.generic?.type || (Object.hasOwn(hints, hint) ? hints[hint] : hint);
  return Object.hasOwn(kinds, name) ? name : 'device';
}
export function deviceLabel(d: Appliance, t: Translate) { return t(...kinds[deviceKind(d)]); }
export function locationText(d: Appliance) { return [d.home, d.room].filter(Boolean).join(' · '); }
export function roomKey(d: Appliance) { return JSON.stringify([d.home || '', d.room || '']); }
export function matchesRoom(d: Appliance, room: string, query: string, t: Translate) {
  const fields = [d.name, d.model, d.room, d.home, deviceLabel(d, t)].join(' ').toLowerCase();
  return (!room || roomKey(d) === room) && query.trim().toLowerCase().split(/\s+/).every(token => fields.includes(token));
}
export function orderedDevices(devices: Appliance[]) {
  const rank = (d: Appliance) => (d.favorite ? 0 : 4) + (d.online === false ? 2 : 0) + (d.generic ? 1 : 0);
  return [...devices].sort((a, b) => rank(a) - rank(b));
}
export function quickDevices(devices: Appliance[]) {
  const pinned = devices.filter(d => d.favorite);
  return orderedDevices(pinned.length ? pinned : devices).slice(0, 4);
}

const labels: Record<string, Pair> = {
  on: ['电源', 'Power'], status: ['运行状态', 'Status'], fault: ['故障', 'Fault'], mode: ['模式', 'Mode'],
  brightness: ['亮度', 'Brightness'], 'color-temperature': ['色温', 'Color temperature'], color: ['颜色', 'Color'],
  'fan-level': ['风速', 'Fan speed'], 'speed-level': ['速度', 'Speed'], 'horizontal-swing': ['左右摆风', 'Horizontal swing'],
  'vertical-swing': ['上下摆风', 'Vertical swing'], 'target-temperature': ['目标温度', 'Target temperature'],
  temperature: ['温度', 'Temperature'], 'target-humidity': ['目标湿度', 'Target humidity'],
  'relative-humidity': ['相对湿度', 'Humidity'], 'pm2.5-density': ['PM2.5', 'PM2.5'],
  'pm10-density': ['PM10', 'PM10'], 'co2-density': ['二氧化碳', 'CO₂'], 'tvoc-density': ['挥发性有机物', 'TVOC'],
  'air-quality': ['空气质量', 'Air quality'], 'atmospheric-pressure': ['气压', 'Pressure'], illumination: ['照度', 'Illuminance'],
  'battery-level': ['电量', 'Battery'], 'charging-state': ['充电状态', 'Charging'], 'filter-life-level': ['滤芯剩余', 'Filter life'],
  'filter-used-time': ['滤芯已用', 'Filter use'], 'water-level': ['水位', 'Water level'], 'power-consumption': ['用电量', 'Energy use'],
  'electric-power': ['功率', 'Power usage'], power: ['功率', 'Power usage'], voltage: ['电压', 'Voltage'],
  'electric-current': ['电流', 'Current'], 'current-position': ['当前位置', 'Position'], 'target-position': ['目标位置', 'Target position'],
  volume: ['音量', 'Volume'], mute: ['静音', 'Mute'], 'playing-state': ['播放状态', 'Playback'], play: ['播放', 'Play'], pause: ['暂停', 'Pause'],
  'physical-controls-locked': ['面板锁', 'Panel lock'], 'child-lock': ['童锁', 'Child lock'], 'left-time': ['剩余时间', 'Time left'],
  'remaining-time': ['剩余时间', 'Time left'], 'countdown-time': ['倒计时', 'Timer'], speed: ['速度', 'Speed'], 'heat-level': ['加热档位', 'Heating level'],
  eco: ['节能', 'Eco'], 'sleep-mode': ['睡眠', 'Sleep mode'], heater: ['加热', 'Heating'], 'drying-level': ['烘干档位', 'Drying level'],
  'tds-in': ['进水 TDS', 'Inlet TDS'], 'tds-out': ['出水 TDS', 'Outlet TDS'],
};
const units: Record<string, string> = {
  none: '', percentage: '%', celsius: '°C', fahrenheit: '°F', kelvin: 'K', rgb: '', second: 's',
  minute: 'min', minutes: 'min', hour: 'h', hours: 'h', day: 'd', days: 'd', watt: 'W', volt: 'V', ampere: 'A', lux: 'lx', pascal: 'Pa',
  'μg/m3': 'μg/m³', 'ug/m3': 'μg/m³', 'microgram-per-cubic-meter': 'μg/m³', 'kilowatt-hour': 'kWh',
};
const translated: Record<string, string> = {
  auto: '自动', idle: '待机', off: '关闭', on: '开启', sleep: '睡眠', cool: '制冷', cooling: '制冷', heat: '制热',
  heating: '制热', fan: '送风', 'fan only': '送风', dry: '除湿', dehumidify: '除湿', low: '低', medium: '中', high: '高',
  favorite: '最爱', playing: '播放中', pause: '暂停', paused: '已暂停', stop: '已停止', stopped: '已停止', silent: '静音', eco: '节能',
  reading: '阅读', computer: '电脑', 'night reading': '夜读', 'anti-blue': '防蓝光', 'effective work': '专注工作',
  'straight wind': '直吹风', 'natural wind': '自然风', consthumidity: '恒湿', normal: '正常', none: '无', charging: '充电中',
  'no fault': '正常', 'no faults': '正常', 'no error': '正常', cleaning: '清扫中', full: '已满', 'fully charged': '已充满',
};
export function fieldTitle(f: HomeField, all: HomeField[], t: Translate) {
  const label = Object.hasOwn(labels, f.name) ? t(...labels[f.name]) : f.name;
  const title = f.name === 'fan-level' && f.choices.length ? t('风速档位', 'Fan level')
    : f.name === 'temperature' && all.some(x => x.name === 'target-temperature') ? t('当前温度', 'Current temperature') : label;
  const peers = all.filter(x => x.name === f.name && !!x.choices.length === !!f.choices.length);
  return peers.length < 2 ? title : title + ' ' + (peers.findIndex(x => x.id === f.id) + 1);
}
export function unitText(f: HomeField) {
  return Object.hasOwn(units, f.unit) ? units[f.unit] : f.unit;
}
export function colorHex(value: number) { return '#' + value.toString(16).padStart(6, '0'); }
export function fieldValue(f: HomeField, t: Translate, v = f.value): string {
  if (f.action) return t('执行', 'Run');
  if (v == null) return '—';
  if (typeof v === 'boolean') return v ? t('开启', 'On') : t('关闭', 'Off');
  const option = f.choices.find(([n]) => n === v)?.[1];
  if (option) {
    const key = option.toLowerCase().trim();
    const rank = /^level\s*(\d+)$/.exec(key);
    const zh = rank ? rank[1] + ' 档' : Object.hasOwn(translated, key) ? translated[key] : option;
    return t(zh, option);
  }
  if (f.name === 'fault' && v === 0) return t('正常', 'Normal');
  if (f.name === 'color' && f.unit === 'rgb' && v >= 0 && v <= 0xffffff) return colorHex(v);
  const unit = unitText(f);
  return String(v) + (unit && unit !== '%' ? ' ' : '') + unit;
}
export function fieldValid(f: HomeField, v: number | boolean) {
  if (!f.writable || f.value === v) return false;
  if (f.action) return v === true;
  if (typeof f.value === 'boolean') return typeof v === 'boolean';
  if (!Number.isFinite(v) || typeof v !== 'number') return false;
  if (f.choices.length) return f.choices.some(([n]) => n === v);
  if (!f.range) return false;
  const [lo, hi, step] = f.range;
  const pos = (v - lo) / step;
  return lo <= v && v <= hi && Math.abs(pos - Math.round(pos)) < 1e-6;
}
export function headlineField(d: Appliance) {
  const fields = d.generic?.fields ?? [];
  for (const name of ['temperature', 'pm2.5-density', 'brightness', 'target-temperature', 'relative-humidity',
    'volume', 'playing-state', 'fan-level', 'current-position', 'battery-level', 'status', 'mode']) {
    const found = fields.find(f => f.name === name);
    if (found) return found;
  }
}
