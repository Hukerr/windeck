# QuietShift Auto in WinDeck

The vendored code is [QuietShift Auto v1.0.0](https://github.com/Hukerr/QuietShift/tree/v1.0.0/auto/quietshift-auto) at commit `61f3905d5c3d5ed1277aeb6b1a4177b7600259a9`, under the upstream [MIT license](LICENSE). Preserve the upstream bytes on Windows. This directory includes 83 matching upstream files and omits the sample diagnostic popup launcher. WinDeck keeps this note and Git attributes locally. The upstream version now supports `deliverVerified(transport, tag, payload, project)` directly. Keep the signing workspace, the reviewed binaries and the Git upload directory distinct.

Read the [AI guide](AGENTS.md), [native instructions](https://github.com/Hukerr/QuietShift/blob/v1.0.0/auto/native/README.md) and [component contract](https://github.com/Hukerr/QuietShift/blob/v1.0.0/auto/native/components.md). Keep local changes in the [Rust integration](../../src-tauri/src/quietshift/), [installed session adapter](../../scripts/quietshift-session.cjs) and [release adapter](../../scripts/quietshift-components.cjs). The three Rust modules under `native/` there are based on the tagged Auto examples. WinDeck adds a private pipe, process lifetime limits, capability checks and Windows-specific trust enforcement. A metadata change alone cannot install a new supervisor.

## Two independent schedules

The user owns application checks. The developer controls compatible SDK refresh. The Rust supervisor reads `native --sdk-plan` from the verified installation and schedules `sdk check` on startup, after reconnection and one hour after completion by default. It also consumes `checks plan` for WinDeck. Both jobs share one background execution slot. Application checks use local SDK files. Disabling application checks preserves the existing SDK consent. Revoking automatic updates stops both channels.

The SDK has a separate [signing authority](bootstrap/trust.json). The official signed channel can replace the compatible user runtime. Changes to Node.js, the pinned bootstrap, component manager, native entry, SDK authority or authorization gate require a trusted installer. A confirmed SDK can additionally verify a component envelope. Only the pinned manager controls component selection and authorization.

## Maintaining the integration

- Never run `init` on the existing project. Preserve the application ID, project key, certificate, SDK trust root, target, public feed and business handover.
- Keep [the legacy descriptor](../../quietshift.project.json) for existing launchers and [the component descriptor](../../quietshift.components.json) for current installations. The first bridge stays on `latest.qsu`. Future groups move through `components.qsu`.
- [The bundle hook](../../scripts/quietshift-bridge.cjs) packages Auto, the session adapter, a pinned Windows x64 Node.js binary and licenses. Review code and official digests before changing the [hash lock](../../scripts/quietshift-bridge.lock.json). The signing workstation adds the installation baseline, protected worker, pinned gate and signed binding.
- Run `node vendor/quietshift-auto doctor` from the project root. Repeat with `--installed <extracted-qs-bridge> --expect components` on the signed installer. Follow the [WinDeck deployment guide](../../docs/quietshift.md) and [acceptance matrix](../../docs/quietshift-validation.md) for configuration, tests, migration, release and rollback.
