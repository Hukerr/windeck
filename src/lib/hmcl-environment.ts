type JavaArch = 'x86' | 'x64' | 'arm64';

export interface JavaRuntime {
  path: string;
  arch: JavaArch;
  major: number | null;
  version: string | null;
  gui: boolean;
  pinned: boolean;
}

export interface HmclEnvironment {
  windows: string;
  arch: 'x64' | 'arm64';
  memory: number | null;
  downloadFree: number | null;
  exclamationInPath: boolean;
  hasOverride: boolean;
  runtimes: JavaRuntime[];
}

// Mojang version manifests specify a particular Java major, not simply a
// minimum. Mods may have other requirements. Keep the checked ranges explicit.
export const vanillaJava = [
  ['26.1 – 26.4.1', 25],
  ['1.20.5 – 1.21.11', 21],
  ['1.18 – 1.20.4', 17],
  ['1.17 – 1.17.1', 16],
  ['1.12.2 – 1.16.5', 8],
] as const;

function compatible(env: HmclEnvironment, runtime: JavaRuntime) {
  // The WinDeck x64 build itself requires x64 emulation on ARM64 hosts.
  return runtime.arch !== 'arm64' || env.arch === 'arm64';
}

export function gameJavaPresent(env: HmclEnvironment, major: number) {
  return env.runtimes.some(r => r.major === major && compatible(env, r) && (major < 21 || r.arch !== 'x86'));
}

// HMCL 3.17.3 HMCLBoot requires Java 17+. HMCL_JAVA_HOME overrides discovery.
export function launcherJava(env: HmclEnvironment) {
  const candidates = env.runtimes.filter(r => !env.hasOverride || r.pinned);
  const usable = candidates.filter(r => r.gui && compatible(env, r) && (r.major ?? 0) >= 17);
  const native = usable.find(r => r.arch === env.arch);
  const selected = native ?? usable.find(r => r.arch !== 'x86') ?? usable[0];
  if (selected) return { state: selected.arch === 'x86' ? 'x86' : 'found', selected } as const;
  if (env.hasOverride) return { state: 'override' } as const;
  if (!candidates.length) return { state: 'missing' } as const;
  if (candidates.every(r => r.major !== null && r.major < 17)) return { state: 'old' } as const;
  if (candidates.some(r => r.major === null)) return { state: 'unknown' } as const;
  return { state: 'incompatible' } as const;
}
