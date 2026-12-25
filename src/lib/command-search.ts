// Common requests map to destinations. Searching itself never runs a system action.
const aliases: Record<string, string[]> = {
  'feat:net-diag': ['网慢', '网络慢', '网络卡', '网速卡', '测网速', '网速测试', '网络测速', '网速太慢', '网速很慢', 'speed test', 'slow internet'],
  'feat:diag-dns': ['dns慢', 'dns测速', '测dns', 'dns延迟', '域名解析', 'dns benchmark'],
  'feat:diag-ip': ['我的ip', '查ip', '外网ip', '公网ip', 'public ip'],
  'feat:diag-repair': ['没网', '断网', '断网修复', '网络重置', '无法上网', '上不了网', '网页打不开', '打不开网页', '修复网络', '网络修复', '代理残留', 'winsock', 'network reset'],
  'feat:context-menu': ['右键太多', '右键清理', '关闭右键菜单', '精简右键', '恢复右键菜单', '右键管理', 'right click', 'context menu'],
  'feat:app-caches': ['哪些能删', '怎么清理', '哪些可以删', '清缓存', '缓存清理', '清理垃圾', '清垃圾', '清理缓存', 'cache cleanup'],
  'feat:disk-space': ['空间去哪了', '空间都去哪了', '谁占空间', '什么占空间', '磁盘占用', '磁盘满了', 'c盘满了', 'c盘爆红', 'c盘空间不足', '找大文件', 'disk full'],
  'feat:app-cleanup': ['删软件', '删除软件', '移除应用', '卸载程序', '卸载', '应用管理', 'uninstall'],
  'feat:net-wifi': ['无线密码', 'wifi密码', '无线网密码', '忘记wifi密码', 'wifi password'],
  'feat:display-main': ['屏幕亮度', '切换声音', '切换麦克风', '没声音', '没有声音', '没声', '无声', 'microphone', 'no sound'],
  'feat:startup': ['开机慢', '开机自启', '禁用自启', '开机启动', 'startup'],
  'feat:mem-guard': ['内存不够', '内存满了', '内存占用高', '释放内存'],
  'feat:bt-battery': ['耳机电量', '鼠标电量', '键盘电量', '蓝牙电量'],
};

interface SearchItem {
  id: string;
  category: string;
  title: string;
  subtitle: string;
  keywords: string[];
}

const normalize = (value: string) => value.normalize('NFKC').toLowerCase().replace(/[\s-]+/g, '');

export function searchCommands<T extends SearchItem>(items: T[], query: string): T[] {
  if (!query.trim()) return items;
  const tokens = query.trim().split(/\s+/).map(normalize).filter(Boolean);
  const phrase = tokens.join('');
  if (!phrase) return [];
  const matches = [];
  for (const item of items) {
    const title = normalize(item.title);
    const terms = (aliases[item.id] ?? []).map(normalize);
    const keywords = item.keywords.map(normalize);
    const fields = [title, ...terms, ...keywords, normalize(item.subtitle), normalize(item.category)];
    if (!tokens.every(t => fields.some(field => field.includes(t)))) continue;

    const priority = item.category === '功能直达' ? 2 : item.category === '功能分类' ? 0 : 1;
    const strength = title === phrase || terms.includes(phrase) ? 5
      : title.startsWith(phrase) ? 4
      : title.includes(phrase) || keywords.includes(phrase) ? 3
      : terms.some(t => t.includes(phrase)) ? 2 : 1;
    matches.push({ item, score: strength * 3 + priority });
  }
  return matches.sort((a, b) => b.score - a.score).map(entry => entry.item);
}
