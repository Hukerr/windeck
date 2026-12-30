import type { Component } from 'svelte';
import type { RouteId } from './types';

type ViewModule = { default: Component };
type ViewLoader = () => Promise<ViewModule>;

const LOADERS: Record<RouteId, ViewLoader> = {
  overview: () => import('../views/OverviewView.svelte'),
  startup: () => import('../views/StartupView.svelte'),
  power: () => import('../views/PowerView.svelte'),
  schedule: () => import('../views/ScheduleView.svelte'),
  services: () => import('../views/ServicesView.svelte'),
  network: () => import('../views/NetworkView.svelte'),
  streaming: () => import('../views/StreamingView.svelte'),
  display: () => import('../views/DisplayView.svelte'),
  software: () => import('../views/SoftwareView.svelte'),
  hardware: () => import('../views/HardwareView.svelte'),
  toolbox: () => import('../views/ToolboxView.svelte'),
  system: () => import('../views/TweaksView.svelte'),
  security: () => import('../views/SecurityView.svelte'),
  audit: () => import('../views/AuditView.svelte'),
  settings: () => import('../views/SettingsView.svelte'),
};

const resolvedCache = new Map<RouteId, Component>();
const loadingCache = new Map<RouteId, Promise<Component>>();

export function getCachedView(route: RouteId): Component | null {
  return resolvedCache.get(route) ?? null;
}

export function loadView(route: RouteId): Promise<Component> {
  const hit = resolvedCache.get(route);
  if (hit) return Promise.resolve(hit);
  const inflight = loadingCache.get(route);
  if (inflight) return inflight;
  const loader = LOADERS[route] ?? LOADERS.overview;
  const promise = loader()
    .then((m) => {
      resolvedCache.set(route, m.default);
      return m.default;
    })
    .finally(() => {
      loadingCache.delete(route);
    });
  loadingCache.set(route, promise);
  return promise;
}

/** Silently preloads a view chunk on sidebar hover/focus so click navigation is 0 ms instant. */
export function prefetchView(route: RouteId) {
  if (resolvedCache.has(route) || loadingCache.has(route)) return;
  void loadView(route).catch(() => {});
}
