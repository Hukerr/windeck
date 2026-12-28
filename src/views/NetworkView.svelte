<script lang="ts">
  import { onMount } from 'svelte';
  import {
    Activity,
    Bluetooth,
    Copy,
    FileText,
    Gauge,
    Globe,
    KeyRound,
    Network,
    Plus,
    RefreshCw,
    Route,
    Save,
    Search,
    Send,
    Shield,
    ShieldAlert,
    Trash2,
    Wifi,
  } from 'lucide-svelte';
  import ModeToggle from '../components/ModeToggle.svelte';
  import CodexPanel from '../components/panels/CodexPanel.svelte';
  import IpMonitorPanel from '../components/panels/IpMonitorPanel.svelte';
  import NetworkExtraPanels from '../components/panels/NetworkExtraPanels.svelte';
  import PingMonitorPanel from '../components/panels/PingMonitorPanel.svelte';
  import ProxyTrafficPanel from '../components/panels/ProxyTrafficPanel.svelte';
  import { api, formatApiError } from '../lib/api';
  import { appStore } from '../lib/stores/app.svelte';
  import type { HostsGroup, NetAdapterInfo, NetworkSnapshot, PortEntry } from '../lib/types';

  let netData = $state<NetworkSnapshot | null>(null);
  let loading = $state(false);
  let activeTab = $state<'basic' | 'ip' | 'wifi' | 'diag' | 'ping' | 'traffic' | 'codex' | 'remote' | 'hosts' | 'ports'>('basic');
  let diagnostic = $state<'speed' | 'diag-dns' | 'diag-ip' | 'diag-repair'>('speed');
  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  $effect(() => {
    void appStore.tabRequestNonce;
    const req = appStore.consumeTabFor('network');
    if (req === 'speed' || req === 'diag' || req === 'diag-dns' || req === 'diag-ip' || req === 'diag-repair') {
      diagnostic = req === 'diag' ? 'speed' : req;
      activeTab = 'diag';
    } else if (
      req === 'basic' ||
      req === 'ip' ||
      req === 'wifi' ||
      req === 'ping' ||
      req === 'traffic' ||
      req === 'codex' ||
      req === 'remote' ||
      req === 'hosts' ||
      req === 'ports'
    ) {
      activeTab = req;
    }
  });

  // DNS modal/inline state
  let customDnsAlias = $state<string | null>(null);
  let customDnsText = $state('');

  // Proxy draft
  let proxyEnabled = $state(false);
  let proxyServer = $state('');
  let proxyOverride = $state('');

  // Hosts draft
  let hostsGroups = $state<HostsGroup[]>([]);
  let hostsRaw = $state('');
  let newGroupName = $state('常用开发');
  let newHostIp = $state('127.0.0.1');
  let newHostDomain = $state('');
  let newHostComment = $state('');

  // Ports search & kill confirm
  let portSearch = $state('');
  let confirmKillPid = $state<number | null>(null);

  // Guard modal for risky TUN/VPN or default-route adapter changes
  let pendingNetConfirm = $state<{
    title: string;
    detail: string;
    onConfirm: () => Promise<void>;
  } | null>(null);

  // Firewall rule form
  let fwPort = $state(8080);
  let fwProto = $state<'TCP' | 'UDP'>('TCP');
  let fwName = $state('');

  // WOL sender form
  let wolName = $state('');
  let wolMac = $state('');
  let wolBroadcast = $state('255.255.255.255');
  let wolPort = $state(9);
  let wolSave = $state(true);

  const dnsPresets = [
    { id: 'dhcp', label: '自动获取（推荐）', desc: '使用路由器默认 DNS', mode: 'dhcp', servers: [] as string[] },
    { id: 'ali', label: '阿里 DNS', desc: '国内速度快、稳定', mode: 'static', servers: ['223.5.5.5', '223.6.6.6'] },
    { id: 'tencent', label: '腾讯 DNSPod', desc: '游戏/微信生态优化', mode: 'static', servers: ['119.29.29.29', '182.254.116.116'] },
    { id: '114', label: '114 DNS', desc: '老牌国内公共 DNS', mode: 'static', servers: ['114.114.114.114', '114.114.115.115'] },
    { id: 'cf', label: 'Cloudflare', desc: '海外访问 / 隐私友好', mode: 'static', servers: ['1.1.1.1', '1.0.0.1'] },
    { id: 'google', label: 'Google DNS', desc: '国际通用公共 DNS', mode: 'static', servers: ['8.8.8.8', '8.8.4.4'] },
  ];

  async function refresh() {
    if (!appStore.inTauri) return;
    loading = true;
    try {
      const snap = await api.getNetworkSnapshot(true);
      netData = snap;
      proxyEnabled = snap.proxy.enabled;
      proxyServer = snap.proxy.server;
      proxyOverride = snap.proxy.overrideList;
      hostsGroups = structuredClone(snap.hosts.groups);
      hostsRaw = snap.hosts.rawContent;
      confirmKillPid = null;
    } catch (err) {
      appStore.pushToast('error', `读取网络状态失败：${formatApiError(err)}`);
    } finally {
      loading = false;
    }
  }

  function isVirtualOrTunAdapter(a: NetAdapterInfo): boolean {
    if (a.friendlyType === '虚拟网卡') return true;
    const hay = `${a.name} ${a.description}`.toLowerCase();
    return ['wintun', 'wireguard', 'clash', 'mihomo', 'sing-box', 'singbox', 'tun', 'tap', 'vpn', 'tailscale', 'zerotier'].some((k) => hay.includes(k));
  }

  async function runToggleAdapter(a: NetAdapterInfo, allowVirtual = false) {
    appStore.busyLabel = `${a.enabled ? '正在禁用' : '正在启用'}网卡「${a.name}」…`;
    try {
      const res = await api.executeAction('network.adapter.toggle', {
        name: a.name,
        enabled: !a.enabled,
        currentEnabled: a.enabled,
        allowVirtual,
      });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function toggleAdapter(a: NetAdapterInfo) {
    if (a.enabled && isVirtualOrTunAdapter(a)) {
      pendingNetConfirm = {
        title: `确认禁用虚拟 / TUN 网卡「${a.name}」？`,
        detail: '该网卡疑似为代理软件（Clash/Mihomo/Sing-box/VPN）或虚拟化隧道。直接禁用可能导致代理断网或 Fake-IP 异常，建议先在对应软件中断开。确定仍要禁用吗？',
        onConfirm: () => runToggleAdapter(a, true),
      };
      return;
    }
    if (a.enabled && a.gateway.length > 0) {
      pendingNetConfirm = {
        title: `确认禁用当前默认上网网卡「${a.name}」？`,
        detail: `该网卡当前承载默认网关 (${a.gateway.join(', ')})，禁用后本机将立即断开网络连接（可随后点击启用或回滚恢复）。`,
        onConfirm: () => runToggleAdapter(a, false),
      };
      return;
    }
    await runToggleAdapter(a, false);
  }

  async function runApplyDns(a: NetAdapterInfo, mode: string, servers: string[], allowVirtual = false) {
    appStore.busyLabel = `正在切换「${a.name}」DNS…`;
    try {
      const res = await api.executeAction('network.dns.set', {
        interfaceAlias: a.name,
        mode,
        servers,
        prevIsDhcp: a.dnsIsDhcp,
        prevServers: a.dnsServers,
        allowVirtual,
      });
      customDnsAlias = null;
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function applyDns(a: NetAdapterInfo, mode: string, servers: string[]) {
    if (a.enabled && isVirtualOrTunAdapter(a)) {
      pendingNetConfirm = {
        title: `确认修改虚拟 / TUN 网卡「${a.name}」的 DNS？`,
        detail: '直接修改活跃 TUN/VPN 网卡的 DNS 往往会破坏代理 Fake-IP 分流或导致无法解析域名；通常只需修改物理网卡 DNS。确定仍要覆盖吗？',
        onConfirm: () => runApplyDns(a, mode, servers, true),
      };
      return;
    }
    await runApplyDns(a, mode, servers, false);
  }

  async function flushDns() {
    appStore.busyLabel = '正在刷新本机 DNS 缓存…';
    try {
      const res = await api.executeAction('network.dns.flush', {});
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function saveProxy() {
    appStore.busyLabel = '正在更新系统代理设置…';
    try {
      const res = await api.executeAction('network.proxy.set', {
        enabled: proxyEnabled,
        server: proxyServer,
        overrideList: proxyOverride,
      });
      await refresh();
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  function addHostsRule() {
    const ip = newHostIp.trim();
    const host = newHostDomain.trim();
    const gname = newGroupName.trim() || '默认规则';
    if (!ip || !host) {
      appStore.pushToast('warn', '请填写 IP 地址和域名');
      return;
    }
    const existing = hostsGroups.find((g) => g.name === gname);
    const rule = { ip, host, comment: newHostComment.trim(), enabled: true };
    if (existing) {
      existing.rules = [...existing.rules, rule];
    } else {
      hostsGroups = [...hostsGroups, { name: gname, rules: [rule] }];
    }
    newHostDomain = '';
    newHostComment = '';
  }

  async function saveHosts(useRaw: boolean) {
    appStore.busyLabel = '正在备份原 Hosts 并保存新规则…';
    try {
      const payload = useRaw ? { rawContent: hostsRaw } : { groups: hostsGroups };
      const res = await api.executeAction('network.hosts.save', payload);
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function killPort(p: PortEntry) {
    confirmKillPid = null;
    appStore.busyLabel = `正在结束进程「${p.processName}」…`;
    try {
      const res = await api.executeAction('network.port.kill', {
        pid: p.pid,
        processName: p.processName,
      });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function toggleRdp(next: boolean) {
    appStore.busyLabel = `${next ? '正在开启' : '正在关闭'} Windows 远程桌面…`;
    try {
      const res = await api.executeAction('network.rdp.set', { enabled: next });
      await Promise.all([refresh(), appStore.refreshElevation(), appStore.refreshOverview()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function addFwRule() {
    appStore.busyLabel = `正在放行 ${fwProto} 端口 ${fwPort}…`;
    try {
      const res = await api.executeAction('network.firewall.rule', {
        action: 'allow',
        port: Number(fwPort),
        protocol: fwProto,
        name: fwName.trim(),
      });
      fwName = '';
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function removeFwRule(name: string) {
    appStore.busyLabel = `正在移除防火墙规则「${name}」…`;
    try {
      const res = await api.executeAction('network.firewall.rule', { action: 'remove', name });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function setNicWolProp(alias: string, keyword: string, enabled: boolean) {
    appStore.busyLabel = `正在调整「${alias}」远程唤醒属性…`;
    try {
      const res = await api.executeAction('network.wol.nic_prop', {
        interfaceAlias: alias,
        keyword,
        enabled,
      });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function sendWol(mac: string, broadcast = '255.255.255.255', port = 9, save = false, name = '') {
    if (!mac.trim()) {
      appStore.pushToast('warn', '请输入目标电脑的 MAC 地址');
      return;
    }
    appStore.busyLabel = '正在发送局域网远程开机唤醒包…';
    try {
      const res = await api.executeAction('network.wol.send', {
        mac: mac.trim(),
        broadcast: broadcast.trim() || '255.255.255.255',
        port: Number(port) || 9,
        save,
        name: name.trim(),
      });
      await refresh();
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function deleteWolTarget(id: string) {
    try {
      await api.executeAction('network.wol.target_delete', { id });
      await refresh();
      appStore.pushToast('ok', '已移除该设备');
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function copyText(t: string, label: string) {
    try {
      await navigator.clipboard.writeText(t);
      appStore.pushToast('info', `已复制${label}：${t}`);
    } catch {
      appStore.pushToast('warn', '复制失败');
    }
  }

  function isPropOn(val: string | null): boolean {
    if (!val) return false;
    const l = val.toLowerCase();
    return l.includes('启用') || l.includes('enable') || l === 'on' || l === '1';
  }

  function dnsFriendlyName(a: NetAdapterInfo): string {
    if (a.dnsIsDhcp) return '自动获取（路由器默认）';
    const first = a.dnsServers[0] ?? '';
    if (first === '223.5.5.5') return '阿里 DNS';
    if (first === '119.29.29.29') return '腾讯 DNSPod';
    if (first === '114.114.114.114') return '114 DNS';
    if (first === '1.1.1.1') return 'Cloudflare';
    if (first === '8.8.8.8') return 'Google DNS';
    return first ? `自定义 (${a.dnsServers.join(', ')})` : '自动';
  }

  let visibleAdapters = $derived.by(() => {
    if (!netData) return [];
    return isSimple
      ? netData.adapters.filter((a) => a.friendlyType === '有线网卡' || a.friendlyType === '无线网卡' || a.status.toLowerCase() === 'up')
      : netData.adapters;
  });

  let filteredPorts = $derived.by(() => {
    if (!netData) return [];
    const q = portSearch.trim().toLowerCase();
    return netData.ports.filter((p) => {
      if (isSimple && p.isProtected && !q) return false;
      if (!q) return true;
      return (
        String(p.localPort).includes(q) ||
        p.processName.toLowerCase().includes(q) ||
        String(p.pid).includes(q)
      );
    });
  });

  onMount(() => {
    void refresh();
  });
  $effect(() => {
    appStore.visibleTab = activeTab === 'diag' ? diagnostic : activeTab;
    return () => { appStore.visibleTab = null; };
  });
</script>

<div class="mx-auto {isSimple ? 'max-w-5xl space-y-4' : 'max-w-6xl space-y-5'}" data-qs-busy={pendingNetConfirm || confirmKillPid !== null || customDnsAlias ? true : undefined}>
  <!-- Header (hidden on self-contained focused panels to eliminate redundant chrome) -->
  {#if !appStore.isFocusedDetail || activeTab === 'basic' || activeTab === 'remote' || activeTab === 'hosts' || activeTab === 'ports'}
    <section class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel px-5 py-3.5">
      <div class="space-y-0.5">
        {#if appStore.isFocusedDetail}
          <h2 class="text-[14.5px] font-semibold text-ink">
            {#if activeTab === 'basic'}网卡、DNS 与系统代理
            {:else if activeTab === 'remote'}远程桌面与局域网唤醒 (RDP / WOL)
            {:else if activeTab === 'hosts'}网址跳转 (Hosts 分组编辑)
            {:else}端口占用排查（{netData?.ports.length ?? 0} 个监听端口）{/if}
          </h2>
          <p class="text-[12px] text-ink-subtle">
            修改 Hosts、DNS 与代理前均自动生成备份快照，可随时在「审计与回滚」一键撤销。
          </p>
        {:else if isSimple}
          <h2 class="text-[16px] font-semibold text-ink">
            网络与远程连接 · 改 DNS、清缓存、远程开机一页搞定
          </h2>
          <p class="text-[12.5px] text-ink-subtle">
            网页打不开时点一下「刷新网络缓存」或换个公共 DNS 往往就能解决；修改 Hosts 与 DNS 前都会自动备份可撤销。
          </p>
        {:else}
          <h2 class="text-[15.5px] font-semibold text-ink">网络与远程连接 · 专业模式（NIC / DNS / Hosts / 端口 / 防火墙 / WOL）</h2>
          <p class="text-[12px] text-ink-subtle">
            显示全部物理/虚拟网卡、MAC、网关、ifIndex、Hosts 原文编辑、全量监听端口 PID 与网卡高级 WOL 属性。
          </p>
        {/if}
      </div>
      <div class="flex flex-wrap items-center gap-2">
        {#if !appStore.isFocusedDetail}
          <ModeToggle />
        {/if}
        <button
          type="button"
          onclick={() => void flushDns()}
          disabled={!appStore.inTauri || !!appStore.busyLabel}
          class="rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 hover:text-accent cursor-pointer"
        >
          {isSimple ? '刷新网络缓存' : 'Flush DNS'}
        </button>
        <button
          type="button"
          onclick={() => { api.invalidateCache('network:'); void refresh(); }}
          disabled={loading || !appStore.inTauri}
          class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-[12px] font-medium text-ink-muted hover:text-ink cursor-pointer"
        >
          <RefreshCw size={13.5} class={loading ? 'animate-spin' : ''} />
          <span>刷新</span>
        </button>
      </div>
    </section>
  {/if}

  <!-- Sub-tabs (hidden in focused Hub drill-down mode) -->
  {#if !appStore.isFocusedDetail}
  <section class="flex flex-wrap gap-2">
    {#each [
      { id: 'basic', label: isSimple ? '网卡、DNS 与代理' : '网卡 / DNS / 代理', icon: 'wifi' },
      { id: 'ip', label: isSimple ? 'IP 变更监控' : 'IP 实时监控与历史', icon: 'globe' },
      { id: 'traffic', label: isSimple ? '梯子流量统计' : '梯子流量与软件排行', icon: 'act' },
      { id: 'codex', label: 'Codex 断联诊断', icon: 'act' },
      { id: 'wifi', label: 'Wi-Fi 密码', icon: 'key' },
      { id: 'diag', label: isSimple ? '宽带 / DNS 测速与修复' : '宽带测速 / DNS / IP / 修复', icon: 'gauge' },
      { id: 'ping', label: isSimple ? 'Ping / 路由抖动' : '连续 Ping / Traceroute', icon: 'route' },
      { id: 'remote', label: isSimple ? '远程桌面与远程开机' : 'RDP / 防火墙 / WOL', icon: 'shield' },
      { id: 'hosts', label: isSimple ? '网址跳转 (Hosts)' : 'Hosts 分组编辑', icon: 'file' },
      { id: 'ports', label: isSimple ? '查哪个软件占了端口' : `端口占用 (${netData?.ports.length ?? 0})`, icon: 'net' },
    ] as tab}
      <button
        type="button"
        onclick={() => (activeTab = tab.id as typeof activeTab)}
        class="flex items-center gap-1.5 rounded-xl border px-3.5 py-2 text-[12.5px] font-medium transition-colors cursor-pointer {activeTab === tab.id
          ? 'border-accent bg-accent-soft text-ink'
          : 'border-border bg-panel text-ink-muted hover:text-ink'}"
      >
        {#if tab.icon === 'wifi'}<Wifi size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else if tab.icon === 'globe'}<Globe size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else if tab.icon === 'key'}<KeyRound size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else if tab.icon === 'gauge'}<Gauge size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else if tab.icon === 'route'}<Route size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else if tab.icon === 'act'}<Activity size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else if tab.icon === 'shield'}<Shield size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else if tab.icon === 'file'}<FileText size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else}<Network size={14} class={activeTab === tab.id ? 'text-accent' : ''} />{/if}
        <span>{tab.label}</span>
        {#if tab.id === 'ip' && (appStore.ipTick?.snapshot.unreadChanges ?? 0) > 0}
          <span class="rounded-full bg-danger px-1.5 py-0.5 font-mono text-[9.5px] font-bold leading-none text-white tabular-nums">
            {appStore.ipTick?.snapshot.unreadChanges}
          </span>
        {:else if tab.id === 'traffic' && appStore.proxyTrafficTick?.running}
          <span class="inline-block h-1.5 w-1.5 rounded-full bg-ok"></span>
        {/if}
      </button>
    {/each}
  </section>
  {/if}

  {#if activeTab === 'ip'}
    <IpMonitorPanel {isSimple} />
  {:else if activeTab === 'wifi'}
    <NetworkExtraPanels mode="wifi" />
  {:else if activeTab === 'diag'}
    <NetworkExtraPanels
      mode="diag"
      bind:diagnostic
      adapters={netData?.adapters ?? []}
      onApplyDns={async (alias, servers) => {
        const found = netData?.adapters.find((x) => x.name === alias);
        if (found) await applyDns(found, 'static', servers);
      }}
    />
  {:else if activeTab === 'ping'}
    <PingMonitorPanel {isSimple} adapters={netData?.adapters ?? []} />
  {:else if activeTab === 'traffic'}
    <ProxyTrafficPanel {isSimple} />
  {:else if activeTab === 'codex'}
    <CodexPanel />
  {:else if !netData}
    <div class="rounded-xl border border-border bg-panel py-14 text-center text-[13px] text-ink-subtle">正在读取本机网络信息…</div>

  <!-- TAB 1: ADAPTERS, DNS & PROXY -->
  {:else if activeTab === 'basic'}
    <div class="space-y-4">
      {#each visibleAdapters as a (a.name)}
        {@const isUp = a.status.toLowerCase() === 'up'}
        <section class="rounded-xl border border-border bg-panel p-5 space-y-3.5">
          <div class="flex flex-wrap items-start justify-between gap-3">
            <div class="space-y-1">
              <div class="flex flex-wrap items-center gap-2">
                <span class="inline-flex h-2 w-2 rounded-full {isUp ? 'bg-ok' : 'bg-border-strong'}"></span>
                <span class="text-[14.5px] font-semibold text-ink">{a.name}</span>
                <span class="rounded-full bg-surface px-2 py-0.5 text-[10.5px] text-ink-muted ring-1 ring-border">{a.friendlyType}</span>
                <span class="rounded-full px-2 py-0.5 text-[10.5px] font-medium {isUp ? 'bg-ok/15 text-ok' : 'bg-surface text-ink-subtle'}">
                  {isUp ? `已连接 · ${a.linkSpeed}` : a.enabled ? '未插网线 / 未连接' : '已禁用'}
                </span>
              </div>
              <div class="text-[12px] text-ink-subtle">
                {#if isSimple}
                  当前 DNS：<strong class="text-ink">{dnsFriendlyName(a)}</strong>
                  {#if a.ipv4.length > 0} · 本机局域网 IP：<span class="font-mono text-ink-muted">{a.ipv4[0]}</span>{/if}
                {:else}
                  {a.description} · ifIndex {a.ifIndex} · MAC
                  <button type="button" onclick={() => void copyText(a.macAddress, 'MAC')} class="inline-flex items-center gap-0.5 font-mono text-ink hover:text-accent cursor-pointer">
                    {a.macAddress} <Copy size={10.5} />
                  </button>
                  {#if a.ipv4.length > 0} · IPv4 <span class="font-mono text-ink">{a.ipv4.join(', ')}</span>{/if}
                  {#if a.gateway.length > 0} · GW <span class="font-mono">{a.gateway.join(', ')}</span>{/if}
                {/if}
              </div>
            </div>

            <div class="flex items-center gap-2">
              <span class="text-[11.5px] {a.enabled ? 'text-accent' : 'text-ink-subtle'}">{a.enabled ? '已启用' : '已禁用'}</span>
              <button
                type="button"
                role="switch"
                aria-checked={a.enabled}
                aria-label={`开关网卡 ${a.name}`}
                disabled={!!appStore.busyLabel}
                onclick={() => void toggleAdapter(a)}
                class="relative inline-flex h-5.5 w-10 items-center rounded-full transition-colors cursor-pointer {a.enabled ? 'bg-accent' : 'bg-border-strong'}"
              >
                <span class="inline-block h-4 w-4 transform rounded-full bg-white shadow-xs transition-transform {a.enabled ? 'translate-x-5' : 'translate-x-0.5'}"></span>
              </button>
            </div>
          </div>

          {#if a.enabled}
            <div class="border-t border-border pt-3 space-y-2">
              <div class="text-[11.5px] text-ink-subtle">
                一键切换 DNS（解析网址用的服务器，切换后自动刷新缓存）：
              </div>
              <div class="grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-6">
                {#each dnsPresets as preset}
                  {@const matched = preset.mode === 'dhcp' ? a.dnsIsDhcp : !a.dnsIsDhcp && a.dnsServers[0] === preset.servers[0]}
                  <button
                    type="button"
                    onclick={() => void applyDns(a, preset.mode, preset.servers)}
                    disabled={!!appStore.busyLabel}
                    class="rounded-lg border px-2.5 py-2 text-left transition-colors cursor-pointer {matched
                      ? 'border-accent bg-accent-soft text-ink'
                      : 'border-border bg-panel-alt text-ink-muted hover:border-border-strong hover:text-ink'}"
                  >
                    <div class="truncate text-[12px] font-semibold text-ink">{preset.label}</div>
                    <div class="truncate text-[10px] text-ink-subtle">{isSimple ? preset.desc : preset.servers[0] || 'DHCP'}</div>
                  </button>
                {/each}
              </div>

              {#if !isSimple}
                {#if customDnsAlias === a.name}
                  <div class="flex flex-wrap items-center gap-2 pt-1">
                    <input bind:value={customDnsText} placeholder="输入 IPv4 DNS，多个用逗号分隔，如 223.5.5.5, 1.1.1.1" class="min-w-64 flex-1 rounded-lg border border-border bg-surface px-3 py-1 font-mono text-[12px] text-ink outline-none focus:border-accent" />
                    <button
                      type="button"
                      onclick={() => void applyDns(a, 'static', customDnsText.split(/[,，\s]+/).filter(Boolean))}
                      class="rounded-lg bg-accent px-3 py-1 text-[12px] font-medium text-accent-ink cursor-pointer"
                    >
                      应用 DNS
                    </button>
                    <button type="button" onclick={() => (customDnsAlias = null)} class="rounded-lg border border-border bg-panel px-2.5 py-1 text-[12px] text-ink-subtle cursor-pointer">取消</button>
                  </div>
                {:else}
                  <button
                    type="button"
                    onclick={() => { customDnsAlias = a.name; customDnsText = a.dnsServers.join(', '); }}
                    class="text-[11.5px] font-medium text-accent hover:underline cursor-pointer"
                  >
                    + 自定义 IPv4 DNS 地址…
                  </button>
                {/if}
              {/if}
            </div>
          {/if}
        </section>
      {/each}

      <!-- System Proxy & Bluetooth -->
      <div class="grid grid-cols-1 gap-4 lg:grid-cols-3">
        <section class="rounded-xl border border-border bg-panel p-5 space-y-3 lg:col-span-2">
          <div class="flex items-center justify-between gap-2">
            <div>
              <div class="flex items-center gap-2">
                <Globe size={16} class="text-accent" />
                <h3 class="text-[14px] font-semibold text-ink">系统网络代理</h3>
              </div>
              <p class="text-[11.5px] text-ink-subtle">有时候代理软件异常退出会导致所有网页打不开，把这里关掉就能立刻恢复上网。</p>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={proxyEnabled}
              aria-label="开关系统代理"
              onclick={() => (proxyEnabled = !proxyEnabled)}
              class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer {proxyEnabled ? 'bg-accent' : 'bg-border-strong'}"
            >
              <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {proxyEnabled ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
            </button>
          </div>

          <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2 text-[12px]">
            <div>
              <label class="mb-1 block text-ink-muted" for="px-srv">代理服务器地址 (IP:端口)</label>
              <input id="px-srv" bind:value={proxyServer} placeholder="如 127.0.0.1:7890" class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-ink outline-none focus:border-accent" />
            </div>
            {#if !isSimple}
              <div>
                <label class="mb-1 block text-ink-muted" for="px-ovr">绕过列表 (ProxyOverride)</label>
                <input id="px-ovr" bind:value={proxyOverride} placeholder="localhost;127.*;<local>" class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-ink outline-none focus:border-accent" />
              </div>
            {/if}
          </div>
          <div class="flex justify-end">
            <button type="button" onclick={() => void saveProxy()} disabled={!!appStore.busyLabel} class="flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12px] font-medium text-accent-ink hover:opacity-90 cursor-pointer">
              <Save size={13.5} /><span>保存代理设置</span>
            </button>
          </div>
        </section>

        <section class="flex flex-col justify-between rounded-xl border border-border bg-panel p-5 space-y-3">
          <div class="space-y-1.5">
            <div class="flex items-center gap-2">
              <Bluetooth size={16} class="text-accent" />
              <h3 class="text-[14px] font-semibold text-ink">蓝牙状态</h3>
            </div>
            <p class="text-[12.5px] font-medium text-ink">{netData.bluetoothStatus}</p>
            <p class="text-[11.5px] text-ink-subtle">配对新耳机、手柄或键盘可直接打开系统蓝牙面板。</p>
          </div>
          <button
            type="button"
            onclick={() => void appStore.openNativeTool('bluetooth_settings', '蓝牙与设备')}
            class="w-full rounded-lg border border-border bg-panel-alt px-3 py-2 text-[12px] font-medium text-ink hover:border-accent/50 cursor-pointer"
          >
            打开 Windows 蓝牙设置
          </button>
        </section>
      </div>
    </div>

  <!-- TAB 2: RDP, FIREWALL & WOL -->
  {:else if activeTab === 'remote'}
    <div class="space-y-4">
      <!-- RDP Card -->
      <section class="flex flex-wrap items-center justify-between gap-4 rounded-xl border border-border bg-panel p-5">
        <div class="space-y-0.5">
          <div class="flex items-center gap-2">
            <Shield size={16} class="text-accent" />
            <h3 class="text-[14.5px] font-semibold text-ink">Windows 自带远程桌面 (RDP)</h3>
            <span class="rounded-full px-2 py-0.5 text-[10.5px] font-medium {netData.rdpEnabled ? 'bg-ok/15 text-ok' : 'bg-surface text-ink-subtle ring-1 ring-border'}">
              {netData.rdpEnabled ? '已开启' : '已关闭'}
            </span>
          </div>
          <p class="text-[12px] text-ink-subtle">
            {isSimple
              ? '开启后可用同一局域网的手机/电脑自带远程桌面连接本机；平时只用 UU 远程或向日葵的话保持关闭更安全。'
              : `同步写入 fDenyTSConnections 并放行系统 Remote Desktop 防火墙规则组（当前端口 ${netData.rdpPort}）。`}
          </p>
        </div>
        <button
          type="button"
          role="switch"
          aria-checked={netData.rdpEnabled}
          aria-label="开关远程桌面"
          disabled={!!appStore.busyLabel}
          onclick={() => void toggleRdp(!netData!.rdpEnabled)}
          class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer {netData.rdpEnabled ? 'bg-accent' : 'bg-border-strong'}"
        >
          <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {netData.rdpEnabled ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
        </button>
      </section>

      <!-- LAN WOL Magic Packet Sender -->
      <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
        <div class="space-y-0.5">
          <div class="flex items-center gap-2">
            <Send size={15.5} class="text-accent" />
            <h3 class="text-[14.5px] font-semibold text-ink">局域网一键远程开机（发送 WOL 唤醒包）</h3>
          </div>
          <p class="text-[12px] text-ink-subtle">输入同局域网另一台电脑或 NAS 的网卡 MAC 地址，点击发送即可远程唤醒它开机。</p>
        </div>

        <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-4 text-[12px]">
          <input bind:value={wolName} placeholder="设备备注（如：客厅 NAS）" class="rounded-lg border border-border bg-surface px-3 py-1.5 text-ink outline-none focus:border-accent" />
          <input bind:value={wolMac} placeholder="MAC 地址（如 00-11-22-33-44-55）" class="rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-ink outline-none focus:border-accent" />
          {#if !isSimple}
            <input bind:value={wolBroadcast} placeholder="广播 IP (255.255.255.255)" class="rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-ink outline-none focus:border-accent" />
            <input bind:value={wolPort} type="number" min="1" max="65535" placeholder="端口 9" class="rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-ink outline-none focus:border-accent" />
          {/if}
        </div>
        <div class="flex flex-wrap items-center justify-between gap-2">
          <label class="flex items-center gap-1.5 text-[12px] text-ink-muted cursor-pointer">
            <input type="checkbox" bind:checked={wolSave} class="h-3.5 w-3.5 accent-accent cursor-pointer" />
            <span>顺便保存到常用设备列表</span>
          </label>
          <button
            type="button"
            onclick={() => void sendWol(wolMac, wolBroadcast, wolPort, wolSave, wolName)}
            disabled={!!appStore.busyLabel}
            class="flex items-center gap-1.5 rounded-lg bg-accent px-4 py-1.5 text-[12.5px] font-medium text-accent-ink hover:opacity-90 cursor-pointer"
          >
            <Send size={13.5} /><span>发送唤醒包</span>
          </button>
        </div>

        {#if netData.wolTargets.length > 0}
          <div class="grid grid-cols-1 gap-2 border-t border-border pt-3 sm:grid-cols-2 lg:grid-cols-3">
            {#each netData.wolTargets as t (t.id)}
              <div class="flex items-center justify-between gap-2 rounded-lg border border-border bg-panel-alt px-3 py-2">
                <div class="min-w-0">
                  <div class="truncate text-[12.5px] font-semibold text-ink">{t.name}</div>
                  <div class="font-mono text-[10.5px] text-ink-subtle">{t.mac}</div>
                </div>
                <div class="flex shrink-0 items-center gap-1">
                  <button type="button" onclick={() => void sendWol(t.mac, t.broadcast, t.port)} class="rounded-md bg-accent px-2.5 py-1 text-[11px] font-medium text-accent-ink cursor-pointer">唤醒</button>
                  <button type="button" onclick={() => void deleteWolTarget(t.id)} class="rounded-md border border-border bg-panel p-1 text-ink-subtle hover:text-danger cursor-pointer"><Trash2 size={12} /></button>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </section>

      <!-- Firewall Quick Port Allow & NIC WOL Advanced -->
      <section class="rounded-xl border border-border bg-panel p-5 space-y-3.5">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h3 class="text-[14px] font-semibold text-ink">Windows 防火墙快捷放行端口</h3>
            <p class="text-[11.5px] text-ink-subtle">局域网联机、本地服务被防火墙拦住时，可在此一键放行（仅管理本软件创建的规则）。</p>
          </div>
          <div class="flex gap-1.5 text-[11px]">
            <span class="rounded bg-surface px-2 py-0.5 ring-1 ring-border {netData.firewall.privateEnabled ? 'text-ok' : 'text-warn'}">专用：{netData.firewall.privateEnabled ? '开' : '关'}</span>
            <span class="rounded bg-surface px-2 py-0.5 ring-1 ring-border {netData.firewall.publicEnabled ? 'text-ok' : 'text-warn'}">公用：{netData.firewall.publicEnabled ? '开' : '关'}</span>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-2 text-[12px]">
          <input bind:value={fwName} placeholder="备注名（可选，如 web）" class="w-40 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none focus:border-accent" />
          <select bind:value={fwProto} class="rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none">
            <option value="TCP">TCP</option>
            <option value="UDP">UDP</option>
          </select>
          <input bind:value={fwPort} type="number" min="1" max="65535" placeholder="端口号" class="w-28 rounded-lg border border-border bg-surface px-2.5 py-1.5 font-mono text-ink outline-none focus:border-accent" />
          <button type="button" onclick={() => void addFwRule()} disabled={!!appStore.busyLabel} class="flex items-center gap-1 rounded-lg bg-accent px-3.5 py-1.5 font-medium text-accent-ink cursor-pointer">
            <Plus size={13.5} /><span>放行入站端口</span>
          </button>
        </div>

        {#if netData.firewall.managedRules.length > 0}
          <div class="divide-y divide-border rounded-lg border border-border">
            {#each netData.firewall.managedRules as r (r.name)}
              <div class="flex items-center justify-between gap-2 px-3.5 py-2 text-[12px]">
                <div>
                  <span class="font-medium text-ink">{r.displayName}</span>
                  <span class="ml-2 font-mono text-[11px] text-ink-subtle">{r.protocol} :{r.localPort}</span>
                </div>
                <button type="button" onclick={() => void removeFwRule(r.name)} class="rounded border border-border bg-panel px-2 py-0.5 text-[11px] text-danger hover:bg-danger/10 cursor-pointer">移除</button>
              </div>
            {/each}
          </div>
        {/if}
      </section>

      {#if !isSimple}
        <section class="rounded-xl border border-border bg-panel p-5 space-y-3">
          <h3 class="text-[14px] font-semibold text-ink">本机物理网卡 WOL / EEE 高级寄存器开关</h3>
          {#each netData.adapters.filter((x) => x.magicPacket || x.magicPacketS5 || x.eee) as nic (nic.name)}
            <div class="rounded-lg border border-border bg-panel-alt p-3.5 space-y-2">
              <div class="font-medium text-[13px] text-ink">{nic.name} <span class="text-[11px] text-ink-subtle font-normal">({nic.description})</span></div>
              <div class="flex flex-wrap gap-2 text-[11.5px]">
                {#each [
                  { kw: '*WakeOnMagicPacket', lbl: '魔包唤醒', val: nic.magicPacket },
                  { kw: 'WakeOnMagicPacketFromS5', lbl: 'S5 关机唤醒', val: nic.magicPacketS5 },
                  { kw: '*WakeOnPattern', lbl: '模式匹配唤醒', val: nic.wakeOnPattern },
                  { kw: '*EEE', lbl: '节能以太网 (EEE)', val: nic.eee },
                ].filter((p) => p.val !== null) as prop}
                  {@const on = isPropOn(prop.val)}
                  <button
                    type="button"
                    onclick={() => void setNicWolProp(nic.name, prop.kw, !on)}
                    disabled={!!appStore.busyLabel}
                    class="rounded-md border px-2.5 py-1 cursor-pointer {on ? 'border-ok/40 bg-ok/10 text-ok' : 'border-border bg-panel text-ink-subtle'}"
                  >
                    {prop.lbl}：{prop.val}
                  </button>
                {/each}
              </div>
            </div>
          {/each}
        </section>
      {/if}
    </div>

  <!-- TAB 3: HOSTS -->
  {:else if activeTab === 'hosts'}
    <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 class="text-[14.5px] font-semibold text-ink">{isSimple ? '网址跳转规则 (Hosts)' : 'Hosts 分组与原文编辑器'}</h3>
          <p class="text-[12px] text-ink-subtle">
            {isSimple
              ? '可以把某个域名直接指向指定 IP（例如加速本地开发或屏蔽广告域名），自动保留 Docker/WSL 与原注释，保存前无损备份旧文件。'
              : `路径：${netData.hosts.path}（保存时按原始字节无损备份旧文件，兼容 UTF-8/GBK，并自动执行 ipconfig /flushdns）`}
          </p>
        </div>
        <button type="button" onclick={() => void saveHosts(!isSimple)} disabled={!!appStore.busyLabel} class="flex items-center gap-1.5 rounded-lg bg-accent px-4 py-1.5 text-[12.5px] font-medium text-accent-ink cursor-pointer">
          <Save size={14} /><span>保存 Hosts（自动备份）</span>
        </button>
      </div>

      {#if isSimple}
        <div class="flex flex-wrap items-center gap-2 rounded-xl border border-border bg-surface/70 p-3 text-[12px]">
          <input bind:value={newGroupName} placeholder="分组名" class="w-28 rounded-lg border border-border bg-panel px-2.5 py-1.5 text-ink outline-none" />
          <input bind:value={newHostIp} placeholder="IP (如 127.0.0.1)" class="w-36 rounded-lg border border-border bg-panel px-2.5 py-1.5 font-mono text-ink outline-none" />
          <input bind:value={newHostDomain} placeholder="域名（如 api.local）" class="min-w-44 flex-1 rounded-lg border border-border bg-panel px-2.5 py-1.5 font-mono text-ink outline-none" />
          <input bind:value={newHostComment} placeholder="备注（可选）" class="w-32 rounded-lg border border-border bg-panel px-2.5 py-1.5 text-ink outline-none" />
          <button type="button" onclick={addHostsRule} class="rounded-lg border border-accent bg-accent-soft px-3 py-1.5 font-medium text-accent cursor-pointer">+ 添加</button>
        </div>

        {#if hostsGroups.length === 0}
          <div class="py-10 text-center text-[13px] text-ink-subtle">当前 Hosts 文件里还没有自定义跳转规则。</div>
        {:else}
          <div class="space-y-3">
            {#each hostsGroups as grp, gi (grp.name + gi)}
              <div class="overflow-hidden rounded-xl border border-border">
                <div class="flex items-center justify-between bg-panel-alt px-4 py-2 text-[12.5px] font-semibold text-ink">
                  <span>{grp.name} ({grp.rules.length})</span>
                </div>
                <div class="divide-y divide-border">
                  {#each grp.rules as rule, ri}
                    <div class="flex items-center justify-between gap-3 px-4 py-2.5 text-[12.5px]">
                      <div class="flex min-w-0 items-center gap-3">
                        <input type="checkbox" bind:checked={rule.enabled} class="h-4 w-4 accent-accent cursor-pointer" />
                        <span class="font-mono text-ink-muted {rule.enabled ? '' : 'line-through opacity-60'}">{rule.ip}</span>
                        <span class="truncate font-mono font-medium text-ink {rule.enabled ? '' : 'line-through opacity-60'}">{rule.host}</span>
                        {#if rule.comment}<span class="truncate text-[11.5px] text-ink-subtle">{rule.comment}</span>{/if}
                      </div>
                      <button
                        type="button"
                        onclick={() => { grp.rules = grp.rules.filter((_, idx) => idx !== ri); }}
                        class="text-ink-subtle hover:text-danger cursor-pointer"
                      >
                        <Trash2 size={13} />
                      </button>
                    </div>
                  {/each}
                </div>
              </div>
            {/each}
          </div>
        {/if}
      {:else}
        <textarea
          bind:value={hostsRaw}
          rows="16"
          spellcheck="false"
          class="w-full rounded-lg border border-border bg-surface p-3 font-mono text-[12px] text-ink outline-none focus:border-accent"
        ></textarea>
      {/if}
    </section>

  <!-- TAB 4: PORTS -->
  {:else}
    <section class="overflow-hidden rounded-xl border border-border bg-panel">
      <div class="flex flex-wrap items-center justify-between gap-3 border-b border-border px-5 py-3.5">
        <div>
          <h3 class="text-[14px] font-semibold text-ink">本地端口占用排查（共 {filteredPorts.length} 项）</h3>
          <p class="text-[11.5px] text-ink-subtle">提示：系统核心进程已自动锁定保护，避免误杀导致蓝屏或桌面卡死。</p>
        </div>
        <div class="relative">
          <Search size={13.5} class="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-ink-subtle" />
          <input bind:value={portSearch} placeholder="输入端口号或软件名（如 8080 / node）…" class="w-64 rounded-lg border border-border bg-surface py-1.5 pr-3 pl-8 text-[12.5px] text-ink outline-none focus:border-accent" />
        </div>
      </div>

      <div class="max-h-[60vh] overflow-y-auto divide-y divide-border">
        {#each filteredPorts as p (`${p.protocol}-${p.localPort}-${p.pid}`)}
          <div class="flex flex-wrap items-center justify-between gap-3 px-5 py-2.5 text-[12.5px] hover:bg-panel-alt/60">
            <div class="flex min-w-0 items-center gap-3">
              <span class="w-12 rounded bg-surface px-1.5 py-0.5 text-center font-mono text-[10.5px] text-ink-muted ring-1 ring-border">{p.protocol}</span>
              <span class="w-16 font-mono font-semibold text-accent">:{p.localPort}</span>
              <div class="min-w-0">
                <div class="truncate font-medium text-ink">
                  {p.processName}
                  {#if !isSimple}<span class="ml-1.5 font-mono text-[11px] text-ink-subtle">PID {p.pid} · {p.localAddr}</span>{/if}
                </div>
                {#if !isSimple && p.exePath}
                  <div class="truncate font-mono text-[10.5px] text-ink-subtle">{p.exePath}</div>
                {/if}
              </div>
            </div>

            {#if p.isProtected}
              <span class="inline-flex items-center gap-1 text-[11px] text-ink-subtle"><ShieldAlert size={12} /> 系统保护</span>
            {:else if confirmKillPid === p.pid}
              <div class="flex items-center gap-1.5">
                <button type="button" onclick={() => void killPort(p)} class="rounded bg-danger px-2.5 py-1 text-[11px] font-medium text-white cursor-pointer">确认结束</button>
                <button type="button" onclick={() => (confirmKillPid = null)} class="rounded border border-border bg-panel px-2 py-1 text-[11px] text-ink-subtle cursor-pointer">取消</button>
              </div>
            {:else}
              <button type="button" onclick={() => (confirmKillPid = p.pid)} class="rounded-lg border border-border bg-panel px-2.5 py-1 text-[11.5px] text-ink-muted hover:border-danger/50 hover:text-danger cursor-pointer">结束进程</button>
            {/if}
          </div>
        {/each}
      </div>
    </section>
  {/if}

  {#if isSimple && ['basic', 'hosts', 'ports', 'remote'].includes(activeTab)}
    <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-dashed border-border bg-surface/50 px-4 py-3 text-[12px] text-ink-subtle">
      <span>专业模式可查看网络参数和更多配置。</span>
      <button type="button" onclick={() => void appStore.setUiMode('expert')} class="shrink-0 font-medium text-accent hover:underline cursor-pointer">
        需要时点此切换到专业模式 →
      </button>
    </div>
  {/if}
</div>

{#if pendingNetConfirm}
  <div role="dialog" aria-modal="true" class="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4 backdrop-blur-[2px]">
    <div class="w-full max-w-md rounded-xl border border-warn/40 bg-panel p-5 shadow-2xl space-y-3">
      <div class="flex items-center gap-2 text-warn">
        <ShieldAlert size={18} />
        <h4 class="text-[15px] font-semibold text-ink">{pendingNetConfirm.title}</h4>
      </div>
      <p class="text-[12.5px] leading-relaxed text-ink-muted">{pendingNetConfirm.detail}</p>
      <div class="flex justify-end gap-2 pt-2">
        <button
          type="button"
          onclick={() => (pendingNetConfirm = null)}
          class="rounded-lg border border-border bg-surface px-3.5 py-1.5 text-[12.5px] text-ink hover:border-accent/50 cursor-pointer"
        >
          取消
        </button>
        <button
          type="button"
          onclick={() => {
            const fn = pendingNetConfirm?.onConfirm;
            pendingNetConfirm = null;
            if (fn) void fn();
          }}
          class="rounded-lg bg-warn px-4 py-1.5 text-[12.5px] font-semibold text-white hover:brightness-110 cursor-pointer"
        >
          我已知晓风险，继续执行
        </button>
      </div>
    </div>
  </div>
{/if}
