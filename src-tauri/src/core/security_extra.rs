use std::path::Path;

use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::store::Store;
use crate::core::types::{
    ActionPreview, ActionSpec, DisallowedCertInfo, ElevatedCommand, FileCertPreview, RiskLevel,
};
use crate::core::win_util;

const WINDECK_BLOCKED_CERTS_KV_KEY: &str = "windeck_blocked_cert_thumbprints";

/// Quote-aware X.500 Distinguished Name parser that extracts `CN=...` even when the CN contains
/// commas inside double quotes (e.g. `CN="Acme, Inc.", O=Acme, C=US`).
pub fn extract_cn(subject: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = subject.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            '"' => {
                in_quotes = !in_quotes;
                cur.push('"');
            }
            ',' if !in_quotes => {
                parts.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }

    for part in parts {
        let t = part.trim();
        if t.len() >= 3 && t[..3].eq_ignore_ascii_case("cn=") {
            let val = t[3..].trim();
            let unquoted = val
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(val)
                .replace("\"\"", "\"");
            if !unquoted.is_empty() {
                return unquoted;
            }
        }
    }
    subject.trim().to_string()
}

/// Strictly validates a 40-character hexadecimal SHA-1 certificate thumbprint (the exact format
/// accepted by .NET `X509FindType.FindByThumbprint`).
pub fn validate_thumbprint(tp: &str) -> AppResult<String> {
    let clean: String = tp
        .trim()
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':')
        .collect::<String>()
        .to_ascii_uppercase();
    if clean.len() != 40 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(AppError::InvalidInput(
            "证书指纹格式无效（必须为 40 位 SHA-1 十六进制字符串）".into(),
        ));
    }
    Ok(clean)
}

pub fn validate_cert_base64(b64: &str) -> AppResult<String> {
    let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() < 64 || clean.len() > 65536 {
        return Err(AppError::InvalidInput("证书 DER Base64 长度无效".into()));
    }
    if !clean
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
    {
        return Err(AppError::InvalidInput("证书 Base64 包含非法字符".into()));
    }
    Ok(clean)
}

/// Unified Microsoft / WHQL / Windows kernel-driver certificate subject protection blocklist.
/// Used identically across `inspect_file_cert` and `cert_disallowed_op_direct("add")`.
pub fn is_protected_system_cert_subject(subject: &str) -> bool {
    let low = subject.to_ascii_lowercase();
    [
        "microsoft",
        "windows hardware compatibility",
        "windows phone",
        "windows third party application component",
        "windows driver",
    ]
    .iter()
    .any(|kw| low.contains(kw))
}

/// Shared safety validator rejecting CA certs, self-signed roots without Code Signing EKU
/// (`1.3.6.1.5.5.7.3.3`), non-code-signing EKU certs, and protected Microsoft/WHQL certs.
pub fn validate_cert_block_eligibility(
    subject: &str,
    issuer: &str,
    is_ca: bool,
    has_any_eku: bool,
    has_code_signing_eku: bool,
) -> AppResult<()> {
    if is_ca {
        return Err(AppError::InvalidInput(
            "安全拦截：禁止拉黑根证书或中间 CA 证书（BasicConstraints.CA = true），否则会导致 HTTPS 网页、驱动签名与系统组件大面积失效！".into(),
        ));
    }
    let is_self_signed = !subject.trim().is_empty()
        && subject
            .trim()
            .eq_ignore_ascii_case(issuer.trim());
    if is_self_signed && !has_code_signing_eku {
        return Err(AppError::InvalidInput(
            "安全拦截：禁止拉黑不含代码签名用途（Code Signing EKU 1.3.6.1.5.5.7.3.3）的自签名根证书！".into(),
        ));
    }
    if has_any_eku && !has_code_signing_eku {
        return Err(AppError::InvalidInput(
            "安全拦截：该证书不包含代码签名用途（Code Signing EKU 1.3.6.1.5.5.7.3.3），仅允许拦截可执行程序的代码签名证书！".into(),
        ));
    }
    if is_protected_system_cert_subject(subject) {
        return Err(AppError::InvalidInput(
            "安全拦截：禁止拉黑 Microsoft / WHQL / Windows 官方系统及内核驱动签名证书！".into(),
        ));
    }
    Ok(())
}

/// Returns uppercase SHA-1 thumbprints of certificates explicitly blocked via WinDeck (stored in SQLite `kv_store`).
pub fn list_windeck_tracked_cert_thumbprints(store: &Store) -> Vec<String> {
    match store.get_kv(WINDECK_BLOCKED_CERTS_KV_KEY) {
        Ok(Some(raw)) => serde_json::from_str::<Vec<String>>(&raw)
            .unwrap_or_default()
            .into_iter()
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| s.len() == 40)
            .collect(),
        _ => Vec::new(),
    }
}

pub fn is_windeck_tracked_cert(store: &Store, thumbprint: &str) -> bool {
    let target = thumbprint.trim().to_ascii_uppercase();
    list_windeck_tracked_cert_thumbprints(store)
        .iter()
        .any(|t| t == &target)
}

fn record_windeck_tracked_cert(store: &Store, thumbprint: &str) -> AppResult<()> {
    let tp = validate_thumbprint(thumbprint)?;
    let mut list = list_windeck_tracked_cert_thumbprints(store);
    if !list.iter().any(|t| t == &tp) {
        list.push(tp);
    }
    let json = serde_json::to_string(&list)?;
    store.set_kv(WINDECK_BLOCKED_CERTS_KV_KEY, &json)
}

fn remove_windeck_tracked_cert(store: &Store, thumbprint: &str) -> AppResult<()> {
    let tp = validate_thumbprint(thumbprint)?;
    let mut list = list_windeck_tracked_cert_thumbprints(store);
    list.retain(|t| t != &tp);
    let json = serde_json::to_string(&list)?;
    store.set_kv(WINDECK_BLOCKED_CERTS_KV_KEY, &json)
}

pub fn list_disallowed_certs() -> AppResult<Vec<DisallowedCertInfo>> {
    let script = r#"
$list = @()
foreach ($pair in @(@('machine','Cert:\LocalMachine\Disallowed'), @('user','Cert:\CurrentUser\Disallowed'))) {
  $scope = $pair[0]; $path = $pair[1]
  if (Test-Path $path) {
    Get-ChildItem $path -ErrorAction SilentlyContinue | ForEach-Object {
      $list += [PSCustomObject]@{
        thumbprint = [string]$_.Thumbprint
        subject = [string]$_.Subject
        issuer = [string]$_.Issuer
        notAfter = $_.NotAfter.ToString('yyyy-MM-dd')
        scope = $scope
        certBase64 = [Convert]::ToBase64String($_.RawData)
      }
    }
  }
}
@($list) | ConvertTo-Json -Compress
"#;
    let out = win_util::run_powershell_utf8(script)?;
    let trimmed = out.stdout.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let vals: Vec<Value> = match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::Array(a)) => a,
        Ok(v @ Value::Object(_)) => vec![v],
        _ => Vec::new(),
    };
    let mut certs = Vec::new();
    for v in vals {
        let subject = v
            .get("subject")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        certs.push(DisallowedCertInfo {
            thumbprint: v
                .get("thumbprint")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_uppercase(),
            friendly_publisher: extract_cn(&subject),
            subject,
            issuer: v
                .get("issuer")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            not_after: v
                .get("notAfter")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            scope: v
                .get("scope")
                .and_then(Value::as_str)
                .unwrap_or("machine")
                .to_string(),
            cert_base64: v
                .get("certBase64")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        });
    }
    Ok(certs)
}

pub fn inspect_file_cert(raw_path: &str) -> AppResult<FileCertPreview> {
    let clean = raw_path.trim().trim_matches('"');
    let expanded = win_util::expand_env_vars(clean);
    let p = Path::new(&expanded);
    if !p.is_file() {
        return Err(AppError::InvalidInput(format!("文件不存在: {expanded}")));
    }
    let lower = expanded.to_ascii_lowercase();
    let is_cert_file =
        lower.ends_with(".cer") || lower.ends_with(".crt") || lower.ends_with(".der");
    let path_expr = win_util::ps_utf8_expr(&expanded);

    // Extract BasicConstraints.CertificateAuthority and Code Signing EKU (1.3.6.1.5.5.7.3.3)
    // alongside certificate metadata. Path is passed via UTF-8 Base64 + `-LiteralPath` (zero injection).
    let ps_cert_props = r#"
  $isCa = $false
  $hasAnyEku = $false
  $hasCodeSigningEku = $false
  foreach ($ext in $c.Extensions) {
    if ($ext -is [System.Security.Cryptography.X509Certificates.X509BasicConstraintsExtension]) {
      if ($ext.CertificateAuthority) { $isCa = $true }
    }
    if ($ext -is [System.Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension]) {
      $hasAnyEku = $true
      foreach ($oid in $ext.EnhancedKeyUsages) {
        if ($oid.Value -eq '1.3.6.1.5.5.7.3.3') { $hasCodeSigningEku = $true }
      }
    }
  }
"#;

    let script = if is_cert_file {
        format!(
            r#"
$fp = {path_expr}
$raw = [System.IO.File]::ReadAllBytes($fp)
$c = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2(,$raw)
{ps_cert_props}
[PSCustomObject]@{{
  signed = $true
  status = 'CertificateFile'
  subject = [string]$c.Subject
  issuer = [string]$c.Issuer
  thumbprint = [string]$c.Thumbprint
  notAfter = $c.NotAfter.ToString('yyyy-MM-dd')
  certBase64 = [Convert]::ToBase64String($c.RawData)
  isCa = $isCa
  hasAnyEku = $hasAnyEku
  hasCodeSigningEku = $hasCodeSigningEku
}} | ConvertTo-Json -Compress
"#
        )
    } else {
        format!(
            r#"
$fp = {path_expr}
Import-Module "$PSHOME\Modules\Microsoft.PowerShell.Security\Microsoft.PowerShell.Security.psd1" -ErrorAction Stop
$sig = Get-AuthenticodeSignature -LiteralPath $fp
if ($null -eq $sig -or $null -eq $sig.SignerCertificate) {{
  $st = if ($null -ne $sig) {{ [string]$sig.Status }} else {{ 'UnknownError' }}
  [PSCustomObject]@{{
    signed = $false
    status = $st
    subject = ''
    issuer = ''
    thumbprint = ''
    notAfter = ''
    certBase64 = ''
    isCa = $false
    hasAnyEku = $false
    hasCodeSigningEku = $false
  }} | ConvertTo-Json -Compress
}} else {{
  $c = $sig.SignerCertificate
{ps_cert_props}
  [PSCustomObject]@{{
    signed = $true
    status = [string]$sig.Status
    subject = [string]$c.Subject
    issuer = [string]$c.Issuer
    thumbprint = [string]$c.Thumbprint
    notAfter = $c.NotAfter.ToString('yyyy-MM-dd')
    certBase64 = [Convert]::ToBase64String($c.RawData)
    isCa = $isCa
    hasAnyEku = $hasAnyEku
    hasCodeSigningEku = $hasCodeSigningEku
  }} | ConvertTo-Json -Compress
}}
"#
        )
    };

    let out = win_util::run_powershell_utf8(&script)?;
    if out.code != 0 {
        return Err(AppError::System(format!(
            "读取数字签名失败: {}",
            out.stderr.trim()
        )));
    }
    let v: Value = serde_json::from_str(out.stdout.trim())
        .map_err(|e| AppError::System(format!("解析签名信息失败: {e}")))?;
    let signed = v.get("signed").and_then(Value::as_bool).unwrap_or(false);
    let subject = v
        .get("subject")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let issuer = v
        .get("issuer")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let thumbprint = v
        .get("thumbprint")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_uppercase();
    let is_ca = v.get("isCa").and_then(Value::as_bool).unwrap_or(false);
    let has_any_eku = v.get("hasAnyEku").and_then(Value::as_bool).unwrap_or(false);
    let has_code_signing_eku = v
        .get("hasCodeSigningEku")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    // Reject CA certs, self-signed roots without Code Signing EKU, and non-Code-Signing EKU certs
    // upfront during inspect (Microsoft/WHQL certs return with `is_microsoft_warning: true` so UI displays the red lock badge).
    if signed {
        if let Err(err) = validate_cert_block_eligibility(
            &subject,
            &issuer,
            is_ca,
            has_any_eku,
            has_code_signing_eku,
        ) {
            if !is_protected_system_cert_subject(&subject) || is_ca {
                return Err(err);
            }
        }
    }

    let publisher = extract_cn(&subject);
    let is_ms = is_protected_system_cert_subject(&subject);
    let existing = list_disallowed_certs().unwrap_or_default();
    let already_blocked = !thumbprint.is_empty()
        && existing
            .iter()
            .any(|c| c.thumbprint.eq_ignore_ascii_case(&thumbprint));

    Ok(FileCertPreview {
        path: expanded,
        signed,
        status: v
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        subject,
        friendly_publisher: publisher,
        issuer,
        thumbprint,
        not_after: v
            .get("notAfter")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        cert_base64: v
            .get("certBase64")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        is_microsoft_warning: is_ms,
        already_blocked,
    })
}

pub fn cert_disallowed_op_direct(
    op: &str,
    thumbprint: Option<&str>,
    cert_base64: Option<&str>,
    scope: &str,
) -> AppResult<Value> {
    let store_loc = if scope == "user" {
        "CurrentUser"
    } else {
        "LocalMachine"
    };
    match op {
        "add" => {
            let b64 = validate_cert_base64(
                cert_base64.ok_or_else(|| AppError::InvalidInput("缺少证书 DER 数据".into()))?,
            )?;
            let expected_tp = match thumbprint.map(str::trim).filter(|s| !s.is_empty()) {
                Some(tp) => Some(validate_thumbprint(tp)?),
                None => None,
            };
            let b64_expr = win_util::ps_utf8_expr(&b64);
            let expected_tp_ps = expected_tp.as_deref().unwrap_or("");
            let script = format!(
                r#"
$b64 = {b64_expr}
$bytes = [Convert]::FromBase64String($b64)
$cert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2(,$bytes)
$actualTp = ([string]$cert.Thumbprint).Trim().ToUpperInvariant()
if ($actualTp.Length -ne 40) {{
  throw '安全拦截：无法解析有效的 40 位 SHA-1 证书指纹'
}}
$expectedTp = '{expected_tp_ps}'
if ($expectedTp -and $actualTp -ne $expectedTp) {{
  throw "安全拦截：传入的指纹 ($expectedTp) 与 DER 证书实际 SHA-1 指纹 ($actualTp) 不一致，已拒绝写入！"
}}
$isCa = $false
$hasAnyEku = $false
$hasCodeSigningEku = $false
foreach ($ext in $cert.Extensions) {{
  if ($ext -is [System.Security.Cryptography.X509Certificates.X509BasicConstraintsExtension]) {{
    if ($ext.CertificateAuthority) {{ $isCa = $true }}
  }}
  if ($ext -is [System.Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension]) {{
    $hasAnyEku = $true
    foreach ($oid in $ext.EnhancedKeyUsages) {{
      if ($oid.Value -eq '1.3.6.1.5.5.7.3.3') {{ $hasCodeSigningEku = $true }}
    }}
  }}
}}
if ($isCa) {{
  throw '安全拦截：禁止拉黑根证书或中间 CA 证书（BasicConstraints.CA = true），否则会导致 HTTPS、驱动与系统组件失效！'
}}
$isSelfSigned = ([string]$cert.Subject).Trim().Equals(([string]$cert.Issuer).Trim(), [System.StringComparison]::OrdinalIgnoreCase)
if ($isSelfSigned -and -not $hasCodeSigningEku) {{
  throw '安全拦截：禁止拉黑不含代码签名用途（Code Signing EKU 1.3.6.1.5.5.7.3.3）的自签名根证书！'
}}
if ($hasAnyEku -and -not $hasCodeSigningEku) {{
  throw '安全拦截：该证书不包含代码签名用途（Code Signing EKU 1.3.6.1.5.5.7.3.3），禁止拉黑！'
}}
$sub = ([string]$cert.Subject).ToLowerInvariant()
if ($sub.Contains('microsoft') -or $sub.Contains('windows hardware compatibility') -or $sub.Contains('windows phone') -or $sub.Contains('windows third party application component') -or $sub.Contains('windows driver')) {{
  throw '安全拦截：禁止拉黑 Microsoft / WHQL / Windows 官方系统及驱动签名证书！'
}}
$store = New-Object System.Security.Cryptography.X509Certificates.X509Store('Disallowed', '{store_loc}')
$store.Open('ReadWrite')
try {{
  $existing = $store.Certificates.Find('FindByThumbprint', $actualTp, $false)
  if ($existing.Count -gt 0) {{
    throw "证书 $actualTp 已存在于 {store_loc}\Disallowed 列表中"
  }}
  $store.Add($cert)
}} finally {{ $store.Close() }}
[PSCustomObject]@{{ thumbprint = $actualTp; subject = [string]$cert.Subject }} | ConvertTo-Json -Compress
"#
            );
            let out = win_util::run_powershell_utf8(&script)?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "拉黑证书失败: {}",
                    out.stderr.trim()
                )));
            }
            let parsed: Value = serde_json::from_str(out.stdout.trim())
                .map_err(|e| AppError::System(format!("解析拉黑证书返回结果失败: {e}")))?;
            Ok(parsed)
        }
        // Rollback-only restore path for re-inserting a previously snapshotted Disallowed cert
        // (including Windows-revoked CA / non-CodeSigning / Microsoft certs that were unblocked
        // with explicit confirmation). Strictly requires BOTH `cert_base64` AND matching 40-hex
        // SHA-1 `thumbprint`; `"add"` stays hard-locked against CA/non-CS/Microsoft certs.
        "restore" => {
            let b64 = validate_cert_base64(
                cert_base64.ok_or_else(|| AppError::InvalidInput("缺少原始证书 DER 数据".into()))?,
            )?;
            let expected_tp = validate_thumbprint(
                thumbprint
                    .ok_or_else(|| AppError::InvalidInput("恢复证书必须提供 40 位 SHA-1 指纹".into()))?,
            )?;
            let b64_expr = win_util::ps_utf8_expr(&b64);
            let script = format!(
                r#"
$b64 = {b64_expr}
$bytes = [Convert]::FromBase64String($b64)
$cert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2(,$bytes)
$actualTp = ([string]$cert.Thumbprint).Trim().ToUpperInvariant()
if ($actualTp.Length -ne 40 -or $actualTp -ne '{expected_tp}') {{
  throw "安全拦截：快照指纹 ({expected_tp}) 与 DER 证书实际 SHA-1 指纹 ($actualTp) 不一致，已拒绝恢复！"
}}
$store = New-Object System.Security.Cryptography.X509Certificates.X509Store('Disallowed', '{store_loc}')
$store.Open('ReadWrite')
try {{
  $existing = $store.Certificates.Find('FindByThumbprint', $actualTp, $false)
  if ($existing.Count -eq 0) {{
    $store.Add($cert)
  }}
}} finally {{ $store.Close() }}
[PSCustomObject]@{{ thumbprint = $actualTp; subject = [string]$cert.Subject; restored = $true }} | ConvertTo-Json -Compress
"#
            );
            let out = win_util::run_powershell_utf8(&script)?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "恢复拦截证书失败: {}",
                    out.stderr.trim()
                )));
            }
            let parsed: Value = serde_json::from_str(out.stdout.trim())
                .map_err(|e| AppError::System(format!("解析恢复证书返回结果失败: {e}")))?;
            Ok(parsed)
        }
        "remove" => {
            let tp = validate_thumbprint(
                thumbprint
                    .ok_or_else(|| AppError::InvalidInput("缺少证书指纹 thumbprint".into()))?,
            )?;
            let script = format!(
                r#"
$store = New-Object System.Security.Cryptography.X509Certificates.X509Store('Disallowed', '{store_loc}')
$store.Open('ReadWrite')
try {{
  $found = $store.Certificates.Find('FindByThumbprint', '{tp}', $false)
  if ($found.Count -eq 0) {{
    throw "未在 {store_loc}\Disallowed 中找到指纹为 {tp} 的证书"
  }}
  foreach ($c in $found) {{ $store.Remove($c) }}
  [PSCustomObject]@{{ removed = $found.Count; thumbprint = '{tp}' }} | ConvertTo-Json -Compress
}} finally {{ $store.Close() }}
"#
            );
            let out = win_util::run_powershell_utf8(&script)?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "移除拦截证书失败: {}",
                    out.stderr.trim()
                )));
            }
            let parsed: Value = serde_json::from_str(out.stdout.trim())
                .map_err(|e| AppError::System(format!("解析移除证书返回结果失败: {e}")))?;
            let removed = parsed.get("removed").and_then(Value::as_u64).unwrap_or(0);
            if removed == 0 {
                return Err(AppError::NotFound(format!(
                    "未在 {store_loc}\\Disallowed 中找到指纹为 {tp} 的证书"
                )));
            }
            Ok(parsed)
        }
        _ => Err(AppError::InvalidInput(format!("不支持的证书操作: {op}"))),
    }
}

pub struct CertBlockAction;

impl ActionHandler for CertBlockAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "security.cert.block".into(),
            module: "security".into(),
            title: "拉黑软件签名证书（流氓拦截）".into(),
            description: "将指定发布者代码签名证书加入系统「不受信任的证书」存储（禁止拉黑 CA / 微软官方证书，支持一键回滚）".into(),
            risk: RiskLevel::High,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let b64 = validate_cert_base64(
            input
                .get("certBase64")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少证书 certBase64".into()))?,
        )?;
        let tp = validate_thumbprint(
            input
                .get("thumbprint")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少证书 thumbprint".into()))?,
        )?;
        let publisher = input
            .get("publisher")
            .and_then(Value::as_str)
            .unwrap_or("未知发布者");
        if is_protected_system_cert_subject(publisher) {
            return Err(AppError::InvalidInput(
                "安全拦截：禁止拉黑 Microsoft / WHQL 官方系统签名证书！".into(),
            ));
        }
        let scope = if input.get("scope").and_then(Value::as_str) == Some("user") {
            "user"
        } else {
            "machine"
        };
        let existing = list_disallowed_certs().unwrap_or_default();
        let already_blocked = existing
            .iter()
            .any(|c| c.thumbprint.eq_ignore_ascii_case(&tp) && c.scope == scope);

        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("将发布者「{publisher}」的签名证书加入不信任列表"),
            requires_elevation: scope == "machine",
            risk: RiskLevel::High,
            before: json!({
                "thumbprint": tp,
                "scope": scope,
                "publisher": publisher,
                "blocked": already_blocked
            }),
            after: json!({
                "thumbprint": tp,
                "scope": scope,
                "len": b64.len(),
                "blocked": true
            }),
            changed: !already_blocked,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let b64 = validate_cert_base64(
            input
                .get("certBase64")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少证书 certBase64".into()))?,
        )?;
        let tp = validate_thumbprint(
            input
                .get("thumbprint")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少证书 thumbprint".into()))?,
        )?;
        let publisher = input
            .get("publisher")
            .and_then(Value::as_str)
            .unwrap_or("未知发布者");
        let scope = if input.get("scope").and_then(Value::as_str) == Some("user") {
            "user"
        } else {
            "machine"
        };
        let (res, used_elev) = if scope == "machine" {
            let r = ctx.elevated.execute(ElevatedCommand::CertDisallowedOp {
                op: "add".into(),
                thumbprint: Some(tp.clone()),
                cert_base64: Some(b64),
            })?;
            (r, true)
        } else {
            let r = cert_disallowed_op_direct("add", Some(&tp), Some(&b64), "user")?;
            (r, false)
        };
        let actual_tp = res
            .get("thumbprint")
            .and_then(Value::as_str)
            .and_then(|s| validate_thumbprint(s).ok())
            .unwrap_or(tp);
        let _ = record_windeck_tracked_cert(ctx.store, &actual_tp);
        Ok((
            format!("已拦截发布者「{publisher}」的签名证书（可随时在列表或审计页一键撤销）"),
            json!({ "thumbprint": actual_tp, "scope": scope, "publisher": publisher }),
            used_elev,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let tp = validate_thumbprint(
            snapshot
                .get("thumbprint")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 thumbprint".into()))?,
        )?;
        let scope = snapshot
            .get("scope")
            .and_then(Value::as_str)
            .unwrap_or("machine");
        let used_elev = if scope == "machine" {
            ctx.elevated.execute(ElevatedCommand::CertDisallowedOp {
                op: "remove".into(),
                thumbprint: Some(tp.clone()),
                cert_base64: None,
            })?;
            true
        } else {
            cert_disallowed_op_direct("remove", Some(&tp), None, "user")?;
            false
        };
        let _ = remove_windeck_tracked_cert(ctx.store, &tp);
        Ok((
            format!("已撤销对证书 {tp} 的拦截"),
            json!({ "thumbprint": tp, "removed": true }),
            used_elev,
        ))
    }
}

pub struct CertUnblockAction;

impl ActionHandler for CertUnblockAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "security.cert.unblock".into(),
            module: "security".into(),
            title: "解除证书拦截".into(),
            description: "从「不受信任的证书」存储移除该证书（系统内置吊销证书需显式二次确认，自动备份原始证书数据以便回滚）".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let tp = validate_thumbprint(
            input
                .get("thumbprint")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 thumbprint".into()))?,
        )?;
        let scope = if input.get("scope").and_then(Value::as_str) == Some("user") {
            "user"
        } else {
            "machine"
        };
        let is_windeck_tracked = is_windeck_tracked_cert(ctx.store, &tp);
        let confirm_system_revoked = input
            .get("confirmSystemRevoked")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !is_windeck_tracked && !confirm_system_revoked {
            return Err(AppError::InvalidInput(
                "安全拦截：该证书并非由 WinDeck 拉黑，极可能是 Windows 系统内置吊销的恶意软件或受损 CA 证书！请先在界面确认高风险提示后再解除拦截。".into(),
            ));
        }

        let cur = list_disallowed_certs().unwrap_or_default();
        let found = cur
            .into_iter()
            .find(|c| c.thumbprint.eq_ignore_ascii_case(&tp) && c.scope == scope);
        let publisher = found
            .as_ref()
            .map(|c| c.friendly_publisher.clone())
            .unwrap_or_else(|| tp.clone());
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: if is_windeck_tracked {
                format!("解除对发布者「{publisher}」证书的拦截")
            } else {
                format!("解除系统内置吊销证书「{publisher}」（已二次确认）")
            },
            requires_elevation: scope == "machine",
            risk: if is_windeck_tracked {
                RiskLevel::Elevated
            } else {
                RiskLevel::High
            },
            before: json!({
                "thumbprint": tp,
                "scope": scope,
                "publisher": publisher,
                "wasWindeckTracked": is_windeck_tracked,
                "certBase64": found.as_ref().map(|c| c.cert_base64.clone()).unwrap_or_default(),
            }),
            after: json!({ "thumbprint": tp, "removed": true }),
            changed: found.is_some(),
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let tp = validate_thumbprint(
            input
                .get("thumbprint")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 thumbprint".into()))?,
        )?;
        let scope = if input.get("scope").and_then(Value::as_str) == Some("user") {
            "user"
        } else {
            "machine"
        };
        let is_windeck_tracked = is_windeck_tracked_cert(ctx.store, &tp);
        let confirm_system_revoked = input
            .get("confirmSystemRevoked")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !is_windeck_tracked && !confirm_system_revoked {
            return Err(AppError::InvalidInput(
                "安全拦截：该证书并非由 WinDeck 拉黑，解除系统内置吊销证书需要显式确认（confirmSystemRevoked = true）".into(),
            ));
        }

        let used_elev = if scope == "machine" {
            ctx.elevated.execute(ElevatedCommand::CertDisallowedOp {
                op: "remove".into(),
                thumbprint: Some(tp.clone()),
                cert_base64: None,
            })?;
            true
        } else {
            cert_disallowed_op_direct("remove", Some(&tp), None, "user")?;
            false
        };
        let _ = remove_windeck_tracked_cert(ctx.store, &tp);
        Ok((
            format!("已解除证书 {tp} 的拦截"),
            json!({ "thumbprint": tp, "scope": scope }),
            used_elev,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let b64 = snapshot
            .get("certBase64")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::RollbackUnavailable("快照未保存原始证书数据".into()))?;
        let tp = snapshot
            .get("thumbprint")
            .and_then(Value::as_str)
            .and_then(|s| validate_thumbprint(s).ok())
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少有效的 40 位证书指纹".into()))?;
        let scope = snapshot
            .get("scope")
            .and_then(Value::as_str)
            .unwrap_or("machine");
        let used_elev = if scope == "machine" {
            ctx.elevated.execute(ElevatedCommand::CertDisallowedOp {
                op: "restore".into(),
                thumbprint: Some(tp.clone()),
                cert_base64: Some(b64.to_string()),
            })?;
            true
        } else {
            cert_disallowed_op_direct("restore", Some(&tp), Some(b64), "user")?;
            false
        };
        if snapshot
            .get("wasWindeckTracked")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            let _ = record_windeck_tracked_cert(ctx.store, &tp);
        }
        Ok(("已重新加回被解除的拦截证书".into(), snapshot.clone(), used_elev))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_strict_sha1_thumbprint_and_quoted_cn() {
        assert_eq!(
            validate_thumbprint("aa:bb:cc:dd:ee:00:11:22:33:44:55:66:77:88:99:aa:bb:cc:dd:ee")
                .unwrap(),
            "AABBCCDDEE00112233445566778899AABBCCDDEE"
        );
        // Reject 64-char SHA-256 and malformed thumbprints
        assert!(validate_thumbprint(&"a".repeat(64)).is_err());
        assert!(validate_thumbprint("too_short").is_err());
        assert!(validate_thumbprint(&"g".repeat(40)).is_err());

        assert_eq!(
            extract_cn("CN=\"Example Soft Ltd.\", O=Example, C=CN"),
            "Example Soft Ltd."
        );
        assert_eq!(
            extract_cn("O=Acme, CN=\"Acme, Inc.\", L=Shanghai, C=CN"),
            "Acme, Inc."
        );
    }

    #[test]
    fn cert_block_eligibility_rejects_ca_self_signed_non_codesign_and_microsoft() {
        // CA certificate must ALWAYS be rejected
        assert!(validate_cert_block_eligibility(
            "CN=DigiCert Global Root G2",
            "CN=DigiCert Global Root G2",
            true,
            false,
            false,
        )
        .is_err());
        assert!(validate_cert_block_eligibility(
            "CN=Intermediate CA",
            "CN=Root CA",
            true,
            true,
            true,
        )
        .is_err());

        // Self-signed without Code Signing EKU must be rejected
        assert!(validate_cert_block_eligibility(
            "CN=Custom Root",
            "CN=Custom Root",
            false,
            false,
            false,
        )
        .is_err());

        // Cert with non-Code-Signing EKU (e.g. TLS) must be rejected
        assert!(validate_cert_block_eligibility(
            "CN=example.com",
            "CN=Let's Encrypt",
            false,
            true,
            false,
        )
        .is_err());

        // Microsoft / WHQL / Windows Phone subjects must be rejected
        for ms_sub in [
            "CN=Microsoft Windows, O=Microsoft Corporation",
            "CN=Microsoft Root Authority",
            "CN=Microsoft Code Verification Root",
            "CN=Microsoft Windows Hardware Compatibility Publisher",
            "CN=Windows Phone Intermediate PCA",
            "CN=Microsoft Time-Stamp PCA 2010",
        ] {
            assert!(is_protected_system_cert_subject(ms_sub), "should protect {ms_sub}");
            assert!(validate_cert_block_eligibility(ms_sub, "CN=Root", false, true, true).is_err());
        }

        // Regular third-party code signing leaf cert is allowed
        assert!(validate_cert_block_eligibility(
            "CN=Adware Corp, O=Adware Corp, C=CN",
            "CN=DigiCert Trusted G4 Code Signing RSA4096 SHA384 2021 CA1",
            false,
            true,
            true,
        )
        .is_ok());
    }

    #[test]
    fn kv_store_tracks_windeck_blocked_cert_thumbprints() {
        let store = Store::open_in_memory().unwrap();
        let tp = "AABBCCDDEE00112233445566778899AABBCCDDEE";
        assert!(!is_windeck_tracked_cert(&store, tp));

        record_windeck_tracked_cert(&store, tp).unwrap();
        assert!(is_windeck_tracked_cert(&store, tp));
        assert_eq!(list_windeck_tracked_cert_thumbprints(&store), vec![tp.to_string()]);

        remove_windeck_tracked_cert(&store, tp).unwrap();
        assert!(!is_windeck_tracked_cert(&store, tp));
    }

    #[test]
    fn cert_unblock_rollback_uses_restore_op_with_mandatory_thumbprint() {
        use parking_lot::{Mutex, RwLock};
        use crate::core::actions::ElevatedExecutor;
        use crate::core::types::KeepAwakeMode;

        // `restore` MUST reject missing or invalid thumbprints before invoking PowerShell.
        assert!(cert_disallowed_op_direct("restore", None, Some("AQID"), "user").is_err());
        assert!(cert_disallowed_op_direct("restore", Some("not-a-sha1"), Some("AQID"), "user").is_err());
        assert!(cert_disallowed_op_direct("restore", Some("AABBCCDDEE00112233445566778899AABBCCDDEE"), None, "user").is_err());

        struct RecordingElevated(Mutex<Vec<ElevatedCommand>>);
        impl ElevatedExecutor for RecordingElevated {
            fn execute(&self, cmd: ElevatedCommand) -> AppResult<Value> {
                self.0.lock().push(cmd);
                Ok(json!({ "restored": true }))
            }
        }

        let store = Store::open_in_memory().unwrap();
        let rec = RecordingElevated(Mutex::new(Vec::new()));
        let keep_awake = RwLock::new(KeepAwakeMode::Off);
        let pending_power = RwLock::new(None);
        let ctx = ExecutionContext {
            store: &store,
            elevated: &rec,
            keep_awake: &keep_awake,
            pending_power: &pending_power,
        };
        let tp = "AABBCCDDEE00112233445566778899AABBCCDDEE";
        let snap = json!({
            "thumbprint": tp,
            "scope": "machine",
            "certBase64": "AQIDBA==",
            "wasWindeckTracked": false,
        });

        let (_, _, used_elev) = CertUnblockAction.rollback(&snap, &ctx).unwrap();
        assert!(used_elev);
        // System-revoked cert stays NOT marked as WinDeck-tracked after rollback.
        assert!(!is_windeck_tracked_cert(&store, tp));
        let calls = rec.0.lock();
        assert_eq!(calls.len(), 1);
        match &calls[0] {
            ElevatedCommand::CertDisallowedOp {
                op,
                thumbprint,
                cert_base64,
            } => {
                assert_eq!(op, "restore");
                assert_eq!(thumbprint.as_deref(), Some(tp));
                assert_eq!(cert_base64.as_deref(), Some("AQIDBA=="));
            }
            other => panic!("unexpected elevated command: {other:?}"),
        }
    }
}
