import type { UpdateDownloadStatus } from './types';

// "Ready" means the package was verified. Only the native process can decide
// if the current session may install it. Never infer that from the UAC worker.
export function readyAction(download: UpdateDownloadStatus | null | undefined) {
  if (download?.phase !== 'ready' || !download.sha256Verified) return 'none';
  if (download.access === 'direct' && download.canApply) return 'install';
  if (download.access === 'switchToStandard') return 'switch';
  return 'manual';
}
