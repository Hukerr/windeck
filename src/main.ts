import { mount } from 'svelte';
import './app.css';
import { getCurrentWindow } from '@tauri-apps/api/window';

// Apply cached or OS color scheme, glass tint & backdrop synchronously before first mount
// (CSP-safe, zero inline script, prevents bright startup flash).
if (typeof window !== 'undefined') {
  const readKey = (key: string) => {
    try {
      return window.localStorage.getItem(key);
    } catch {
      return null;
    }
  };
  const cachedTheme = readKey('windeck_theme');
  const resolved =
    cachedTheme === 'dark' || cachedTheme === 'light'
      ? cachedTheme
      : window.matchMedia?.('(prefers-color-scheme: dark)').matches
        ? 'dark'
        : 'light';
  const cachedTint = readKey('windeck_glass_tint');
  const tint =
    cachedTint === 'titanium' || cachedTint === 'warm' || cachedTint === 'dusk'
      ? cachedTint
      : 'dusk';
  const cachedBg = readKey('windeck_backdrop');
  const backdrop =
    cachedBg === 'mica' || cachedBg === 'solid' || cachedBg === 'acrylic'
      ? cachedBg
      : 'acrylic';

  const el = document.documentElement;
  el.setAttribute('data-theme', resolved);
  el.setAttribute('data-glass-tint', tint);
  el.setAttribute('data-backdrop', backdrop);
  el.setAttribute('data-backdrop-native', '0');
}

const target = document.getElementById('app')!;
const floating = '__TAURI_INTERNALS__' in window
  ? getCurrentWindow().label === 'weather'
  : import.meta.env.DEV && new URLSearchParams(location.search).has('weather');

// The weather window doesn't start the dashboard or its system monitors.
if (floating) {
  void import('./WeatherWindow.svelte').then(({ default: WeatherWindow }) => mount(WeatherWindow, { target }));
} else {
  void import('./App.svelte').then(({ default: App }) => mount(App, { target }));
}
