# QuietShift Auto · 开发者接入

日常操作只有一个。像平时一样在 GitHub 发布正式的 **Release**。以下准备工作只在首次接入时完成。

## 1　把应用接上

使用 Git 和 Node.js 24.5+。将本文件所在的整个 `quietshift-auto` 目录放入项目根目录，在根目录执行命令。工具内含 SDK，不需要 npm 安装或 Studio。

| 项目 | 初始化命令 |
| --- | --- |
| 已有 QuietShift 的 `quietshift.project.json` 或 `quietshift/config.json`，包括 Assist 生成项目 | `node quietshift-auto init` |
| Electron 单窗口应用 | `node quietshift-auto init` |
| 已适配 Python/Tk 入口 | `node quietshift-auto init --kind python --entry main.py` |
| 已适配 Tauri 程序，以 Windows 为例 | `node quietshift-auto init --kind tauri --entry app.exe` |

工具读取本地 `origin`，支持 GitHub 标准 HTTPS 和 SSH 地址。也可以显式指定 `node quietshift-auto init owner/repo`。默认使用一个公开仓库、一个应用、一个目标平台。平台按接入机器确定，Electron 的纯 JS 文件共用一个通道。可用 `--id com.example.app` 固定应用 ID。原生程序用重复的 `--file 文件名` 补充资源。已有项目以原清单为准。

先核对 `quietshift.project.json` 的资源。只允许具体的相对文件路径，最多 256 个，合计不超过 2 GiB。发布分支内容公开，请检查其中没有凭据、工作区资料或客户数据。编译型项目请先在本地构建入口，并在生成的工作流里把相同的受信构建步骤放在签名前。例子中的 `app.exe` 指应用本体。发布附件和安装器不会被自动解包。

### 窗口如何接手

- **Electron** 使用 CommonJS 入口，在 `package.json` 的 `files` 明列脚本、样式和唯一 HTML。主进程导出同步 `createWindow({show, preload})`，按参数创建单个隐藏的 BrowserWindow，启用 sandbox 和 contextIsolation，禁用 nodeIntegration，加载本地页面并返回窗口。避免在模块被导入时自行启动。生成的 `quietshift-hooks.source.js` 默认交接一个 textarea。按需修改 `capture`、`restore`、`isBusy`、`healthCheck`。将需要的业务依赖打包进文件清单。
- **Python/Tk** 入口调用 `quietshift_tk.run`，实现窗口快照、恢复、忙碌和健康检查。安装端内置适配器。已有 Assist 项目复用生成的连接代码。Windows 请传真实解释器路径，避免启动后转交其他进程的 venv 转发器。
- **Tauri 2** 使用 QuietShift Tauri 适配器构建，例如 `quietshift_tauri::builder(...)` 配合页面的 `window.quietshift.registerState(...)`。源码包提供晴笺示例和 0.7.1 适配器。默认工作流为 Windows x64、Linux x64、macOS arm64 选择对应构建机，实机界面测试限 Windows x64。

应用应提供可序列化的草稿、选区等状态，在写数据库、支付或处理独占操作时报告忙碌，并在恢复失败时拒绝接管。已提交的数据、数据库迁移和长任务归业务程序管理。只把运行时依赖放在安装端，勿把私钥交给客户端。

## 2　配置一次签名

`init` 只写本地文件。它会输出 `keyFile` 的路径，默认在用户主目录的 `.quietshift/auto-signing/<应用ID>.pem`。备份这个 Ed25519 私钥，妥善限制访问。可用 `--key` 指定仓库外的同一密钥文件。`quietshift.auto.json` 里只有公钥和分发配置。

在仓库 Settings → Secrets and variables → Actions 添加仓库密钥 `QUIETSHIFT_SIGNING_KEY`，内容为 `keyFile` 中完整的多行 PEM。提交以下文件并合并到默认分支，确保以后发布所用标签内有它们。

- `quietshift-auto/`、`quietshift.auto.json`、`quietshift.project.json`
- `.github/workflows/quietshift.yml`、窗口状态代码和应用构建所需的文件

保护主分支、正式标签、工作流及发布权限。签名步骤会运行标签中的代码，仅向经过审查的发布任务提供密钥。需要允许 Actions 创建并写入 `quietshift-updates` 分支，保留该分支给自动更新使用。签名密钥和仓库身份在首包中固定，移库或换钥前需安排新的信任配置。

## 3　把首版交给用户

```sh
node quietshift-auto bundle v1.0.0 ../my-app
```

把生成的目录和受信的 Node 运行时放入你原有的安装包，修改原有的启动入口来运行 `node <安装目录>/start.cjs`。用户继续使用自己的软件图标。Tauri 无需额外命令参数。Python 或 Electron 随包附带对应的受信运行时，分别放在 `python/python.exe` 或 `electron/electron.exe`，也可以在 `start.cjs` 后传可执行程序的绝对路径。安装器的系统代码签名仍由开发者负责。发布第一个正式 Release 后，更新地址才开始提供内容。

## 日常发布

在 GitHub Releases 发布稳定标签，如 `v1.0.1`。工作流选择该标签对应的源码，构建清单和资源、签名并更新独立分支。客户端从 `https://raw.githubusercontent.com/owner/repo/quietshift-updates/latest.qsu` 检查版本，复用本地内容，验签和校验数据，在用户空闲时交接。默认启动即检查，以后每 15 分钟检查。出错时重试。试运行期崩溃会恢复旧窗口和最后收到的状态，隔离该失败版本。需要回退整个发布时，把修复内容用更高版本发布。

- 正式标签为三段十进制数字，可选前缀 `v`，禁止前导零。版本序号为 `1 + major × 10¹² + minor × 10⁶ + patch`，主版本最多四位，其余各六位，结果须为 JS 安全整数。重复发布相同内容可重跑。相同版本不同内容会报错。旧版本不会覆盖新版。
- 工作流监听 `release.published`，忽略草稿和预发布。只推 Git 标签、编辑已有 Release 或替换附件都不会更新。用仓库默认 `GITHUB_TOKEN` 触发的发布通常不会触发另一个工作流。此类流水线应将签发并入原任务，或使用有权触发事件的 GitHub App 令牌。详见 [GitHub 事件规则](https://docs.github.com/actions/using-workflows/triggering-a-workflow)。
- 更新分支保留历史资源块。GitHub Raw 有缓存和用量限制。大型程序、频繁发版或多目标分发建议使用自己的 HTTPS 服务。

## 现有发布流水线或其他托管平台

首次就使用自己的地址，替换步骤 1 的仓库参数。例如 `node quietshift-auto init https://updates.example.org/editor/latest.qsu --kind python --entry main.py`。不生成 GitHub 工作流。把下列命令加入原有发布任务，版本来自该任务，签名私钥从 CI 的受保护环境变量 `QUIETSHIFT_SIGNING_KEY` 读取。

```sh
node quietshift-auto release v1.0.1 ../feed
```

沿用受控、持久的 `feed` 目录，串行部署。先同步 `blocks/`，最后原子替换 `latest.qsu`，只分发这两项。保留仍在使用的历史块。服务器需提供直接 HTTPS 下载，不使用重定向，支持原样响应。客户端不携带 GitHub 或 Studio 密钥。

本工具采用 [MIT](LICENSE)。首包必须通过可信渠道安装，更新签名保护后续版本。
