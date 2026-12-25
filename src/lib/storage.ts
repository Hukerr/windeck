import type { AppCacheItem, SpaceKind } from './types';

export type CacheTier = 'low' | 'review' | 'keep';

export function cacheTier(item: AppCacheItem): CacheTier {
  if (!item.canClean || !item.exists) return 'keep';
  if (item.id === 'recycle_bin' || item.needsElevation || item.partial || !item.safeDefault) return 'review';
  return 'low';
}

export function cacheGroups(items: AppCacheItem[]) {
  const groups: Record<CacheTier, AppCacheItem[]> = { low: [], review: [], keep: [] };
  for (const item of items) {
    if (item.exists && item.sizeBytes > 0) groups[cacheTier(item)].push(item);
  }
  for (const group of Object.values(groups)) group.sort((a, b) => b.sizeBytes - a.sizeBytes);
  return groups;
}

export function selectedItems(items: AppCacheItem[], checked: Record<string, boolean>) {
  return items.filter(item => checked[item.id] && item.sizeBytes > 0 && cacheTier(item) !== 'keep');
}

export function sumBytes(items: { sizeBytes: number }[]) {
  return items.reduce((sum, item) => sum + item.sizeBytes, 0);
}

export function driveOf(path: string) {
  return /^([a-z]):(?:[\\/]|$)/i.exec(path.trim().replace(/^"|"$/g, ''))?.[1].toUpperCase().concat(':') ?? '';
}

export function parentPath(path: string) {
  const clean = path.replaceAll('/', '\\').replace(/\\+$/, '');
  const i = clean.lastIndexOf('\\');
  if (!driveOf(clean) || i < 2) return '';
  return clean.slice(0, i === 2 ? 3 : i);
}

export function percentage(bytes: number, total: number) {
  if (bytes <= 0 || total <= 0) return '0%';
  const pct = 100 * bytes / total;
  return pct < 0.1 ? '<0.1%' : `${Number(pct.toFixed(1))}%`;
}

// A classification helps people find data. It never grants permission to delete it.
const kinds: Record<SpaceKind, [string, string, string, string, string]> = {
  system: ['Windows 与系统文件', 'System files', '#8693ac', '保留系统目录、虚拟内存和休眠文件。临时数据可在 Windows 存储设置中查看。', 'Keep system folders, paging and hibernation files. Review temporary data in Windows Storage settings.'],
  apps: ['已安装的应用', 'Installed apps', '#679bfa', '从应用管理中卸载不用的软件。直接删安装目录可能导致卸载或更新失败。', 'Uninstall unused apps through the app manager. Deleting program folders can break updates.'],
  games: ['游戏与游戏库', 'Games & libraries', '#a68af9', '通过游戏平台移动或卸载不玩的游戏。先确认存档已备份。', 'Move or uninstall games in their launcher. Back up saves first.'],
  downloads: ['下载与压缩包', 'Downloads & archives', '#46b9ce', '先检查已用过的安装包、镜像和压缩包，确认已有副本后再处理。', 'Review old installers, images and archives. Check that you have another copy before removing anything.'],
  media: ['照片、音乐与视频', 'Photos, music & videos', '#ed96bc', '优先查看大视频。先备份或移动到其他盘，核对副本后再处理原件。', 'Start with large videos. Back up or move them, then verify the copies.'],
  builds: ['项目构建产物', 'Project build output', '#efad57', '根据项目配置识别的编译和打包目录。先保留交付文件，确认可以重新构建，再用项目工具清理。', 'Output folders identified by nearby project manifests. Preserve deliverables and verify you can rebuild before using project cleanup tools.'],
  packages: ['开发工具下载缓存', 'Package caches', '#37bc9b', '通常可以重新下载。先确认不需要离线安装，再到缓存清理页检查支持的目录。', 'Packages can usually be downloaded again. If offline installation is unnecessary, review supported caches.'],
  projects: ['项目依赖与版本记录', 'Project dependencies & history', '#be94ee', '可能包含版本历史、本地环境和依赖。由项目工具管理，保留未提交的工作和本地仓库。', 'May include local history and environments. Use project tools and preserve local repositories and uncommitted work.'],
  chats: ['聊天与接收的文件', 'Messages & attachments', '#3bbaa0', '在聊天软件的存储管理中筛选大附件，先备份重要记录。', 'Review attachments in the messaging app. Back up important conversations first.'],
  virtual: ['虚拟磁盘', 'Virtual disks', '#7e94e6', '可能保存了整个虚拟机、WSL 或容器的数据。请在对应软件内管理，勿直接删除。', 'A disk may hold an entire VM, WSL or container environment. Manage it inside its app.'],
  models: ['本地模型', 'Local models', '#c79766', '用模型管理器核对名称和来源，保留自己的训练成果和无法重新下载的模型。', 'Use the model manager. Preserve your own checkpoints and anything unavailable for download.'],
  personal: ['个人文件', 'Personal files', '#5da7ea', '先检查大型文档和工作文件。备份后再迁移，留意云盘的同步删除。', 'Check documents and project files. Back up before moving. Cloud services may sync deletions.'],
  data: ['应用数据与设置', 'App data & settings', '#4ab4be', '这里混有缓存、账号、数据库和设置。只清理已识别的缓存，保留整个数据目录。', 'Caches share folders with accounts, databases and settings. Review recognized caches only.'],
  trash: ['回收站目录', 'Recycle Bin folders', '#d2a15b', '可能含其他账户的文件。只在确认不需要恢复时清空自己账户的回收站。', 'May include files belonging to other users. Review your own Recycle Bin before emptying it.'],
  other: ['其他文件', 'Other files', '#8d9aab', '暂时无法判断用途。进入目录查看来源，无法确认的文件建议保留。', 'Check the folder and file origin. Keep anything you cannot identify.'],
};

export function kindInfo(kind: SpaceKind, en: boolean) {
  const [zh, english, color, guide, hint] = kinds[kind] ?? kinds.other;
  return { label: en ? english : zh, color, guide: en ? hint : guide };
}

const web = ['下次打开会重新加载图片和脚本，保留书签、密码和登录数据。', 'Pages reload images and scripts. Bookmarks, passwords and sign-ins stay.'];
const renderer = ['建议先退出应用。下次启动可能稍慢，保留设置与个人文件。', 'Close the app first. The next start may be slower. Settings and personal files stay.'];
const packages = ['下次装包需重新下载。近期要离线开发或正在安装时请保留。', 'Future installs will download packages again. Keep if installing or working offline.'];
const shaders = ['驱动会重新编译。游戏或渲染首次加载可能卡顿，运行正常时可保留。', 'Shaders will recompile. Games or renders may stutter on the next start.'];
const reports = ['清后无法再用这些报告排查崩溃。正在排查故障时请保留。', 'These reports help diagnose crashes. Keep them while troubleshooting.'];
const temp = ['可能含安装中间文件和待恢复数据。先保存工作、关闭应用并检查目录。', 'May contain recovery or installer files. Save your work, close apps and inspect the folder first.'];
const cacheHints: Record<string, string[]> = {
  chrome_cache: ['Chrome 网页缓存', 'Chrome web cache', ...web],
  edge_cache: ['Edge 网页缓存', 'Edge web cache', ...web],
  steam_cache: ['Steam 商店网页缓存', 'Steam store cache', '商店页面会重新加载，保留游戏、下载、登录信息和存档。', 'Store pages reload. Games, downloads, sign-ins and saves stay.'],
  vscode_cache: ['VS Code 界面与扩展包缓存', 'VS Code UI & extension cache', '下次启动会重建缓存。保留项目、已安装的扩展、设置和本地历史。', 'Rebuilds on launch. Projects, installed extensions, settings and local history stay.'],
  cursor_cache: ['Cursor 界面缓存', 'Cursor UI cache', ...renderer],
  claude_cache: ['Claude 界面缓存', 'Claude UI cache', ...renderer],
  feishu_cache: ['飞书界面缓存', 'Lark UI cache', ...renderer],
  dingtalk_cache: ['钉钉界面缓存', 'DingTalk UI cache', ...renderer],
  wechat_logs: ['微信运行日志', 'WeChat logs', '只清理日志，保留聊天记录和收发文件。排查故障时请保留日志。', 'Logs only. Messages and attachments stay. Keep logs when troubleshooting.'],
  npm_cache: ['npm 下载缓存', 'npm downloads', '只清理 _cacache。保留项目依赖和 npx 环境，下次装包需要联网。', 'Only _cacache. Project dependencies and npx environments stay. Future installs need a connection.'],
  pip_cache: ['Python pip 下载缓存', 'pip downloads', ...packages],
  cargo_cache: ['Rust Cargo 下载缓存', 'Cargo downloads', ...packages],
  nvidia_shader: ['NVIDIA 着色器缓存', 'NVIDIA shader cache', ...shaders],
  dx_shader: ['DirectX 着色器缓存', 'DirectX shader cache', ...shaders],
  user_temp: ['用户临时文件', 'User temporary files', ...temp],
  windows_temp: ['系统临时文件', 'System temporary files', ...temp],
  netease_cache: ['网易云音乐试听缓存', 'NetEase streaming cache', '再次试听需要联网加载歌曲。', 'Streaming these songs again will need a connection.'],
  win_crash_user: ['应用崩溃报告', 'App crash reports', ...reports],
  wer_programdata: ['系统错误报告', 'Windows error reports', ...reports],
  wu_cache: ['Windows 更新下载缓存', 'Windows Update downloads', '会暂时停止更新服务，可能需要重新下载。更新或等待重启时请保留。', 'Temporarily stops Windows Update. Keep during updates or pending restarts. Downloads may repeat.'],
  delivery_opt: ['Windows 传递优化缓存', 'Delivery Optimization', '系统更新和商店下载的共享分片，需要时会重新下载。', 'Windows and Store downloads may fetch shared data again.'],
  recycle_bin: ['回收站', 'Recycle Bin', '清空后无法还原。先在回收站中检查这块盘上误删的文件。', 'Emptying this drive’s bin cannot be undone. Review deleted files first.'],
  wsl_vhdx: ['WSL / Docker 虚拟磁盘', 'WSL / Docker virtual disk', kinds.virtual[3], kinds.virtual[4]],
  pagefile: ['Windows 虚拟内存', 'Windows paging file', '系统用它缓解内存压力，建议保持系统管理。', 'Helps with memory pressure. Leave it managed by Windows.'],
  hiberfil: ['Windows 休眠文件', 'Windows hibernation file', '休眠和快速启动需要它，请保留。', 'Needed for hibernation and Fast Startup. Keep it.'],
  ollama_models: ['Ollama 模型', 'Ollama models', kinds.models[3], kinds.models[4]],
  lmstudio_models: ['LM Studio 模型', 'LM Studio models', kinds.models[3], kinds.models[4]],
  antigravity_data: ['Antigravity 本地数据', 'Antigravity data', '包含会话、插件和项目数据，请在应用内核对。', 'Contains conversations, plugins and project data. Review inside the app.'],
  qq_files: ['QQ 聊天记录与文件', 'QQ messages & files', kinds.chats[3], kinds.chats[4]],
  wechat_files: ['微信聊天记录与文件', 'WeChat messages & files', kinds.chats[3], kinds.chats[4]],
};

export function cacheInfo(item: AppCacheItem, en: boolean) {
  const row = cacheHints[item.id];
  return { name: row?.[en ? 1 : 0] ?? item.label, hint: row?.[en ? 3 : 2] ?? item.friendlyDesc };
}
