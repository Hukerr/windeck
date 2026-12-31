import type { RouteId } from './types';
import type { PrimaryHubId } from './navigation';

export interface QuietPolicy {
  available: boolean;
  choice: boolean | null;
  lastCheck?: number | null;
  authorized: boolean;
  enabled: boolean;
  managed: boolean;
  seconds: number;
  supportsSeconds: boolean;
  retryRequired?: boolean;
  portableInstall?: boolean;
  phase: 'checking' | 'waiting' | 'observing' | 'rolledBack' | 'offline' | 'scheduleError' | 'declined' | 'idle';
}

export interface PaletteState {
  query: string;
  index: number;
  start: number;
  end: number;
  direction: 'forward' | 'backward' | 'none';
  scroll: number;
  focused: boolean;
}

export interface Session {
  schema: 1;
  route: RouteId;
  hub: PrimaryHubId | null;
  previous: PrimaryHubId | null;
  detail: string | null;
  tab: string | null;
  expanded: boolean;
  drive: string;
  scroll: number;
  palette: PaletteState | null;
}

// Only the dedicated command search may carry text. Never include form state,
// action IDs, command arguments, admin leases, monitor payloads or clipboard.
export function safeQuery(query: string) {
  return query.length <= 256 && !/[\x00-\x1f]|[a-z0-9_-]{28,}|(?:token|password|secret|bearer|api[_-]?key|密钥|密码)\s*[:= ]|:\/\//i.test(query);
}

function onlyKeys(value: object, allowed: string[]) {
  return Object.keys(value).every(key => allowed.includes(key));
}

export function validSession(s: Session, routes: string[], hubs: string[]): boolean {
  if (!s || s.schema !== 1 || !routes.includes(s.route) || !onlyKeys(s, [
    'schema', 'route', 'hub', 'previous', 'detail', 'tab', 'expanded', 'drive', 'scroll', 'palette',
  ])) return false;
  const small = (n: number) => Number.isSafeInteger(n) && n >= 0 && n <= 1e7;
  const p = s.palette;
  return [s.hub, s.previous].every(h => h === null || hubs.includes(h)) &&
    [s.detail, s.tab].every(t => t === null || (typeof t === 'string' && /^[\w-]{1,48}$/.test(t))) &&
    typeof s.expanded === 'boolean' && typeof s.drive === 'string' && /^(?:[A-Z]:)?$/i.test(s.drive) &&
    small(s.scroll) && (p === null || (!!p && onlyKeys(p, ['query', 'index', 'start', 'end', 'direction', 'scroll', 'focused']) &&
      typeof p.query === 'string' && safeQuery(p.query) &&
      small(p.index) && small(p.start) && small(p.end) && p.start <= p.end && p.end <= p.query.length &&
      small(p.scroll) && ['forward', 'backward', 'none'].includes(p.direction) && typeof p.focused === 'boolean'));
}
