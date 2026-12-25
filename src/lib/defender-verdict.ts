import type { FileDefenderScanResult, FileInspectReport, InspectorFinding } from './types';

// A local rescan must not clear a previous threat or other independent warnings.
export function withDefenderResult(
  report: FileInspectReport,
  scan: FileDefenderScanResult,
): FileInspectReport {
  const threat = scan.status === 'threat';
  const clean = scan.status === 'clean';
  const findings = report.findings.filter(
    (item) => item.source !== 'defender' || (!threat && item.severity === 'danger'),
  );
  const finding: InspectorFinding = {
    source: 'defender',
    severity: threat ? 'danger' : clean ? 'ok' : 'warn',
    title: threat ? 'Defender 报告了威胁' : clean ? '本次扫描未发现威胁' : '未能确认 Defender 扫描结果',
    detail: scan.message,
  };
  const result = { ...report, defender: scan, findings: [finding, ...findings] };
  if (threat) {
    return {
      ...result,
      verdict: 'danger',
      verdictTitle: 'Defender 报告了威胁',
      verdictSummary: scan.message,
      adviceZh: '请勿运行或解除隔离，请在 Windows 安全中心核对保护历史记录。',
    };
  }
  if (report.verdict === 'danger' || findings.some((item) => item.severity === 'danger')) {
    return { ...result, verdict: 'danger' };
  }
  if (!clean) {
    return {
      ...result,
      verdict: 'warn',
      verdictTitle: '未能确认 Defender 扫描结果',
      verdictSummary: scan.message,
      adviceZh: '请在 Windows 安全中心核对保护历史记录，确认前请勿打开文件。',
    };
  }
  const warning = findings.find((item) => item.severity === 'warn');
  if (warning) {
    return {
      ...result,
      verdict: 'warn',
      verdictTitle: '仍有其他风险提示',
      verdictSummary: warning.title,
      adviceZh: '请核实风险提示和文件来源，确认前请勿打开文件。',
    };
  }
  return {
    ...result,
    verdict: 'safe',
    verdictTitle: '本次扫描未发现威胁',
    verdictSummary: scan.message,
    adviceZh: '扫描未发现威胁也不能保证文件安全，请核实来源。',
  };
}
