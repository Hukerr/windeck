# WinDeck 的 QuietShift 维护约定

先读 [项目接入指南](docs/quietshift.md)、[验收记录](docs/quietshift-validation.md)、[上游手册](vendor/quietshift-auto/AGENTS.md)和[本地差异](vendor/quietshift-auto/WINDECK.md)。本项目已完成初始化。保留现有应用身份、签名材料、项目证书、SDK 信任根、应用地址和授权。不要运行 QuietShift 的 `init`。不要将本地交接资料、签名密钥、临时信任域或运行中的用户资料纳入提交和制品。

## 常规构建与发版

- `quietshift.tools.json` 与 `quietshift.auto.json` 中的两项 `compatible` 分别控制构建工具和客户端运行时。正常构建和正式发布会选择兼容工具。无需随每个 QuietShift 版本手动替换 `vendor/quietshift-auto` 或改摘要。SDK 周期由开发者配置，不进入普通用户界面，保留 WinDeck 的应用间隔和授权选择。
- 在仓库根使用 `pnpm tauri build --bundles nsis --ci`。单独调用 Cargo 前用 `node scripts/quietshift-build.cjs prepare` 查询新版。CI、签名站、原生代码和桥接模板必须绑定同一份已验证选择。出现摘要、签名、版本或 SDK 结论冲突时停下核对，禁止以修改回执、关闭验证或直接信任缓存的方式继续。
- `latest.qsu` 与 `legacyBridge` 永久保留 v0.2.15 的 `migration-host.exe` 和旧分块。只前移 `components.qsu`，继续提供当版迁移安装包。不要启用 `portable.sameImage`。Worker 内容变化必须升版。新增必需能力时同步提高最低依赖并检查 `streaming` 探针。保留 UAC、拒绝后手动重试、受保护目录和整组回退。
- 变更后运行维护指南里的测试和 Doctor。自动构建更新用 `node tests/quietshift-tools-build.cjs` 在隔离目录编译两次验证。涉及主版本、固定 Node、Gate、CLI、Doctor、信任根或 ABI 的变化须重新审查。发布与安装另需明确授权。
