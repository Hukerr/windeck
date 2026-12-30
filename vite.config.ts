import fs from 'node:fs';
import path from 'node:path';
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';

const host = process.env.TAURI_DEV_HOST;

function emptyDirCompat(dir: string) {
  if (!fs.existsSync(dir)) return;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      emptyDirCompat(full);
      try {
        fs.rmdirSync(full);
      } catch {
        // Ignore locked empty folder races; files inside are already unlinked.
      }
    } else {
      fs.unlinkSync(full);
    }
  }
}

// Node 24's fs.rmSync(recursive) can silently no-op under this Windows setup, causing Vite 8's emptyOutDir
// to accumulate old hashed chunks in dist/ (which Tauri then embeds into windeck.exe).
function cleanOutDirPlugin() {
  let outDir = '';
  return {
    name: 'windeck-clean-outdir',
    apply: 'build' as const,
    configResolved(cfg: { root: string; build: { outDir: string } }) {
      outDir = path.resolve(cfg.root, cfg.build.outDir);
    },
    buildStart() {
      if (outDir && path.basename(outDir) === 'dist') {
        emptyDirCompat(outDir);
      }
    },
  };
}

export default defineConfig({
  plugins: [cleanOutDirPlugin(), tailwindcss(), svelte()],
  // Only the dedicated preview bundles a matching AirPlay receiver.
  define: { __WINDECK_MIRROR__: /^[0-9a-f]{64}$/.test(process.env.WINDECK_RECEIVER_SHA256 ?? '') },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || '127.0.0.1',
    hmr: host
      ? {
          protocol: 'ws',
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ['**/src-tauri/**'],
    },
  },
  build: {
    target: 'es2022',
    emptyOutDir: true,
    cssMinify: 'lightningcss',
    rollupOptions: {
      output: {
        manualChunks: undefined,
      },
    },
  },
});
