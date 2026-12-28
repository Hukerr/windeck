# QuietShift Auto in WinDeck

These are the Node publishing modules from the MIT-licensed QuietShift Auto 1.0.0-rc.2 kit. Its SHA-256 is `9497786ab0dffaeb49497263fe65cc45893c1476c9dd1f10550028db7bbf39b3`. The Tauri 0.7.1 reference adapter archive has SHA-256 `b283381d55c930933fc087254d00b6b0f34aaf9d79a1408138a66750c781636a`.

This copy intentionally omits the CLI, starters, template workflows, Electron runtime and unrelated development tools. Use the original kit for init or bundle. The sole publisher adaptation in github.cjs exports deliverVerified(root,tag,payload) so a verified WinDeck binary can be loaded from a clean input directory without fabricating a GitHub event. Git operations still use the source repository. The application uses a composable Rust desktop host in src-tauri/src/quietshift and does not ship Node. See docs/quietshift.md.
