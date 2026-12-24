/**
 * Lightweight bounded LRU + TTL snapshot cache with in-flight request deduplication.
 * - Eliminates redundant PowerShell/CLI subprocess spikes on rapid tab switching (0 ms revisits).
 * - Automatically invalidated when any mutating `executeAction` or `rollbackAudit` succeeds.
 * - Strict max entry cap (`MAX_ENTRIES`) prevents unbounded JS heap growth.
 */

interface CacheEntry<T> {
  value: T;
  expiresAt: number;
}

const MAX_ENTRIES = 16;

const store = new Map<string, CacheEntry<unknown>>();
const inflight = new Map<string, Promise<unknown>>();

function touchLru(key: string, entry: CacheEntry<unknown>) {
  store.delete(key);
  store.set(key, entry);
  while (store.size > MAX_ENTRIES) {
    const oldest = store.keys().next().value;
    if (oldest === undefined) break;
    store.delete(oldest);
  }
}

export function cachedInvoke<T>(
  key: string,
  ttlMs: number,
  fetcher: () => Promise<T>,
  force = false,
): Promise<T> {
  const now = Date.now();
  if (!force) {
    const hit = store.get(key);
    if (hit && hit.expiresAt > now) {
      touchLru(key, hit);
      return Promise.resolve(hit.value as T);
    }
    const pending = inflight.get(key);
    if (pending) {
      return pending as Promise<T>;
    }
  } else {
    store.delete(key);
  }

  const p = fetcher()
    .then((val) => {
      touchLru(key, { value: val, expiresAt: Date.now() + ttlMs });
      return val;
    })
    .finally(() => {
      if (inflight.get(key) === p) {
        inflight.delete(key);
      }
    });

  inflight.set(key, p);
  return p;
}

export function invalidateCachePrefix(...prefixes: string[]) {
  if (prefixes.length === 0) return;
  for (const k of [...store.keys()]) {
    if (prefixes.some((p) => k.startsWith(p))) {
      store.delete(k);
    }
  }
  for (const k of [...inflight.keys()]) {
    if (prefixes.some((p) => k.startsWith(p))) {
      inflight.delete(k);
    }
  }
}

export function clearAllCache() {
  store.clear();
  inflight.clear();
}

/**
 * Invalidates strictly the snapshot buckets impacted by an executed `ActionHandler` ID.
 */
export function invalidateForAction(actionId: string) {
  const id = actionId.toLowerCase();
  if (
    id.startsWith('profile.') ||
    id.startsWith('config.') ||
    id.startsWith('settings.config.') ||
    id.startsWith('system.repair') ||
    id.startsWith('restore.')
  ) {
    clearAllCache();
    return;
  }
  const prefixes = new Set<string>(['overview', 'dashboard']);
  if (id === 'software.desktop.clean' || id === 'software.desktop.uninstall') {
    prefixes.add('caches:');
    prefixes.add('disk:');
  }
  if (id.startsWith('startup.')) prefixes.add('startup:');
  else if (id.startsWith('power.ecoqos.') || id.startsWith('ecoqos.')) {
    prefixes.add('ecoqos:');
    prefixes.add('power:');
  } else if (id.startsWith('power.')) prefixes.add('power:');
  else if (id.startsWith('schedule.ntp.') || id.startsWith('ntp.') || id.startsWith('timesync.')) {
    prefixes.add('timesync:');
    prefixes.add('schedule:');
  } else if (id.startsWith('schedule.') || id.startsWith('instant.')) prefixes.add('schedule:');
  else if (id.startsWith('service.') || id.startsWith('services.') || id.startsWith('task.')) {
    prefixes.add('services:');
    prefixes.add('startup:');
    prefixes.add('schedule:');
  } else if (id.startsWith('net.') || id.startsWith('network.')) {
    prefixes.add('network:');
    prefixes.add('net_route');
  } else if (id.startsWith('display.') || id.startsWith('audio.')) {
    prefixes.add('display:');
  } else if (id.startsWith('tweaks.') || id.startsWith('env.') || id.startsWith('context_menu.')) {
    prefixes.add('tweaks:');
    prefixes.add('env:');
    prefixes.add('ctx_menu:');
  } else if (id.startsWith('security.') || id.startsWith('cert.')) {
    prefixes.add('security:');
    prefixes.add('certs:');
  } else if (
    id.startsWith('software.') ||
    id.startsWith('winget.') ||
    id.startsWith('driver.') ||
    id.startsWith('feature.') ||
    id.startsWith('uwp.')
  ) {
    prefixes.add('software:');
    prefixes.add('uwp:');
    prefixes.add('drivers:');
    prefixes.add('features:');
    prefixes.add('winget:');
  } else if (id.startsWith('hardware.') || id.startsWith('disk.') || id.startsWith('cache.') || id.startsWith('memory.')) {
    prefixes.add('disk:');
    prefixes.add('caches:');
  } else if (id.startsWith('toolbox.') || id.startsWith('window.') || id.startsWith('ext_tool.')) {
    prefixes.add('windows:');
  } else {
    clearAllCache();
    return;
  }
  invalidateCachePrefix(...prefixes);
}
