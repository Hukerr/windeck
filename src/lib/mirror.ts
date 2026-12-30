export interface Probe {
  receiver: boolean;
  adapter: string;
  elevated: boolean;
}

export interface Viewer {
  phase: string;
  name: string;
  computer: string;
  english: boolean;
  live: boolean;
  pin: string | null;
  ble: {
    phase: string; name: string; mask: number; epoch: number; armed: boolean;
    phones: { key: string; name: string }[];
    reconnect: 'idle' | 'connecting' | 'linked' | 'timedOut' | 'noInput' | 'unavailable' | 'stale';
    seconds: number;
  };
}

export type Report =
  | { type: 'touch'; x: number; y: number; down: boolean }
  | { type: 'mouse'; dx: number; dy: number; wheel: number; buttons: number }
  | { type: 'keys'; shift: boolean; control: boolean; alt: boolean; keys: number[] }
  | { type: 'home'; down: boolean };

export type PointerMode = 'touch' | 'mouse';
export const supports = (mask: number, mode: PointerMode) => Boolean(mask & (mode === 'touch' ? 2 : 1));
export const boundedDelta = (delta: number) => Math.max(-127, Math.min(127, Math.round(delta)));

// Geometry is supplied by the sender. Only use a crop when it fits the
// decoded frame (or the same frame at another resolution). Some senders
// report physical screen dimensions together with an already cropped frame.
export function pictureBounds(width: number, height: number, geometry: readonly number[]) {
  const full = { x: 0, y: 0, width, height };
  const [sourceW, sourceH, x, y, w, h] = geometry;
  if (geometry.length !== 6 || !geometry.every(Number.isFinite) || x < 0 || y < 0 || w < 16 || h < 16 || (!x && !y)) return full;
  for (const [sw, sh] of [[sourceW, sourceH], [width, height], [w + 2 * x, h + 2 * y]]) {
    if (x + w > sw || y + h > sh || Math.abs(sw / sh * height / width - 1) > 0.015) continue;
    if (Math.abs(2 * x + w - sw) > 8 || Math.abs(2 * y + h - sh) > 8) continue;
    return { x: Math.round(x * width / sw), y: Math.round(y * height / sh), width: Math.round(w * width / sw), height: Math.round(h * height / sh) };
  }
  return full;
}

export type Point = { x: number; y: number };
// The canvas uses object-fit: contain. Never accept a new contact in a bar.
export function screenPoint(
  rect: Pick<DOMRect, 'left' | 'top' | 'width' | 'height'>,
  aspect: number, clientX: number, clientY: number, dragging = false,
): Point | null {
  if (aspect <= 0 || rect.width <= 0 || rect.height <= 0 || !Number.isFinite(aspect)) return null;
  const width = Math.min(rect.width, rect.height * aspect);
  const height = width / aspect;
  const x = (clientX - rect.left - (rect.width - width) / 2) / width;
  const y = (clientY - rect.top - (rect.height - height) / 2) / height;
  if (!Number.isFinite(x + y) || (!dragging && (x < 0 || x > 1 || y < 0 || y > 1))) return null;
  const axis = (n: number) => Math.round(10000 * Math.max(0, Math.min(1, n)));
  return { x: axis(x), y: axis(y) };
}

const specialKeys: Record<string, number> = {
  Enter: 40, Backspace: 42, Tab: 43, Space: 44, Minus: 45, Equal: 46, BracketLeft: 47,
  BracketRight: 48, Backslash: 49, Semicolon: 51, Quote: 52, Backquote: 53, Comma: 54,
  Period: 55, Slash: 56, Home: 74, PageUp: 75, Delete: 76, End: 77, PageDown: 78,
  ArrowRight: 79, ArrowLeft: 80, ArrowDown: 81, ArrowUp: 82,
};

// Physical USB HID usages. No text interception, composition or clipboard access.
export function usage(code: string): number | undefined {
  if (/^Key[A-Z]$/.test(code)) return code.charCodeAt(3) - 65 + 4;
  if (/^Digit[0-9]$/.test(code)) return code === 'Digit0' ? 39 : 29 + Number(code[5]);
  return Object.hasOwn(specialKeys, code) ? specialKeys[code] : undefined;
}

export function receiverMessage(code: string, en: boolean) {
  const messages: Record<string, [string, string]> = {
    elevated: ['请用普通权限启动 WinDeck 后再投屏。', 'Run WinDeck without administrator privileges to mirror your screen.'],
    missing: ['此版本未配备接收器。请使用含 receiver 文件夹的完整镜像体验版。', 'This build needs the complete preview package with its receiver folder.'],
    integrity: ['接收器文件不完整或已改变。请重新获取完整体验版。', 'Receiver integrity check failed. Restore the complete preview package.'],
    launch: ['接收器启动失败。请检查组件是否齐全、局域网和防火墙设置是否允许连接。', 'Could not start the receiver. Check the package, local network and firewall permissions.'],
    window: ['镜像窗口操作失败，请关闭后重试。', 'Window operation failed. Close the viewer and try again.'],
    timeout: ['5 分钟内未连接，接收已停止。', 'No connection in 5 minutes. The receiver has stopped.'],
    interrupted: ['视频连接中断，接收已停止。', 'The video session was interrupted and has stopped.'],
    ended: ['投屏已结束，蓝牙控制已关闭。', 'Mirroring ended and Bluetooth control stopped.'],
    busy: ['正在准备，请稍候。', 'Getting ready. Please wait.'],
    closed: ['镜像窗口已关闭。', 'The viewer is closed.'],
    decode: ['正在等待完整画面。持续无画面时，请结束并选择「兼容」重连。', 'Waiting for a key frame. If the screen stays blank, stop and reconnect in Compatible mode.'],
    notReady: ['请先点一下镜像窗口，让它保持在前台，再试一次。', 'Bring the viewer to the front and try again.'],
    probe: ['检测失败，请重新检测。', 'Could not check this PC. Try again.'],
    stalePhone: ['配对记录有变化，请重新选择手机。', 'The paired device changed. Choose your phone again.'],
  };
  return messages[code]?.[en ? 1 : 0] ?? (en ? 'Operation unavailable. Check the session and try again.' : '当前操作不可用，请检查连接后重试。');
}

export function bluetoothFailed(phase: string) {
  return ['unavailable', 'unsupported', 'radioOff', 'bleError', 'bleService', 'bleBusy', 'bleDenied', 'bleBroadcast', 'bleInterrupted'].includes(phase);
}

// A Windows connection or an old bond is only a setup hint. Control
// requires the native worker's paired subscriber, name and report mask.
export function bluetoothDiscovery(phase: string) {
  return ['pairing', 'bonded', 'classicConnected', 'leConnected'].includes(phase);
}

export function canRebroadcast(phase: string) {
  return bluetoothDiscovery(phase) || ['verifyFailed', 'unverified', 'unknown', 'suspended', 'different'].includes(phase);
}

export function connectionHint(ble: Viewer['ble'] | undefined, en: boolean) {
  const phase = ble?.phase ?? 'off';
  const eligible = ['bonded', 'classicConnected', 'leConnected'].includes(phase);
  const attempt = bluetoothDiscovery(phase) ? ble?.reconnect : undefined;
  const pending = attempt === 'connecting' || attempt === 'linked';
  const phones = eligible && !pending && !ble?.armed && !ble?.mask ? (ble?.phones ?? []) : [];
  const messages: Record<string, [string, string]> = {
    connecting: ['正在连接低功耗蓝牙', 'Connecting Bluetooth LE'],
    linked: ['低功耗蓝牙已连接，等待键鼠接入', 'Bluetooth LE connected · Waiting for input'],
    timedOut: ['低功耗蓝牙连接超时', 'Bluetooth LE connection timed out'],
    noInput: ['蓝牙已响应，iPhone 未接入键鼠', 'Bluetooth LE responded but input did not connect'],
    unavailable: ['Windows 未能主动连接，请从手机连接', 'Windows could not reconnect. Connect from iPhone.'],
    stale: ['配对记录已变化，请重新选择', 'Pairing changed. Choose your phone again.'],
  };
  const seconds = pending && ble?.seconds ? (en ? ` · ${ble.seconds}s` : ` · ${ble.seconds} 秒`) : '';
  const text = attempt && messages[attempt] ? messages[attempt][en ? 1 : 0] : bluetoothMessage(phase, en);
  return { pending, phones, text: text + seconds, failed: !!attempt && attempt !== 'idle' && !pending };
}

export function bluetoothMessage(phase: string, en: boolean) {
  const messages: Record<string, [string, string]> = {
    supported: ['支持蓝牙外设模式', 'Bluetooth peripheral mode supported'],
    unsupported: ['此适配器不支持蓝牙外设模式', 'Bluetooth peripheral mode is unavailable'],
    unavailable: ['未检测到可用的蓝牙适配器', 'No Bluetooth adapter detected'],
    radioOff: ['请先打开电脑蓝牙', 'Turn on Bluetooth on this PC'],
    off: ['未开启蓝牙控制', 'Bluetooth control is off'],
    starting: ['正在启动蓝牙服务…', 'Starting Bluetooth…'],
    rebroadcasting: ['正在重新广播键鼠服务…', 'Restarting input discovery…'],
    pairing: ['键鼠服务已开启，等待手机接入', 'Input service ready · Waiting for a phone'],
    bonded: ['已有配对记录，键鼠未连接', 'Previously paired · Input disconnected'],
    classicConnected: ['普通蓝牙已连接，键鼠未接通', 'Classic Bluetooth connected · Input not connected'],
    leConnected: ['低功耗蓝牙已连接，键鼠未接通', 'Bluetooth LE connected · Input not connected'],
    unverified: ['已收到键鼠连接，请在两端确认配对。', 'Input detected. Confirm pairing on both devices.'],
    verifyFailed: ['已收到键鼠连接，Windows 暂时无法核实配对。', 'Input detected. Windows cannot verify pairing yet.'],
    multiple: ['有多台设备连接，请只保留这台 iPhone。', 'Multiple devices connected. Leave only this iPhone connected.'],
    different: ['接入键鼠的设备与所选手机不符，控制已阻止。', 'Another device connected to input. Control is blocked.'],
    suspended: ['手机已暂停输入，请唤醒手机并重新连接。', 'Input suspended. Wake the phone and reconnect.'],
    unknown: ['已收到键鼠连接，暂时读不到设备名。', 'Input detected. Device name unavailable.'],
    paired: ['输入服务已接通', 'Input connected'],
    bleError: ['无法启动蓝牙控制，请重试。', 'Could not start Bluetooth control. Try again.'],
    bleService: ['无法创建蓝牙键鼠服务。请关闭其他蓝牙反控工具后重试。', 'Could not create the Bluetooth input service. Close other Bluetooth control tools and try again.'],
    bleBusy: ['蓝牙广播正被占用。请关闭其他蓝牙反控工具后重试。', 'Bluetooth advertising is busy. Close other Bluetooth control tools and try again.'],
    bleDenied: ['Windows 限制了蓝牙广播，请检查蓝牙权限。', 'Windows blocked Bluetooth advertising. Check Bluetooth permissions.'],
    bleBroadcast: ['电脑未能开始蓝牙广播。请检查电脑蓝牙是否开启，然后重试。', 'Bluetooth advertising failed to start. Check Bluetooth on this PC and try again.'],
    bleInterrupted: ['蓝牙连接已中断。请检查电脑和手机蓝牙，然后重试。', 'Bluetooth stopped. Check Bluetooth on both devices and try again.'],
  };
  return messages[phase]?.[en ? 1 : 0] ?? (en ? 'Checking Bluetooth…' : '正在检测蓝牙…');
}
