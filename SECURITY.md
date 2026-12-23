# Security & Privacy Policy

## Supported Versions

Security fixes and signed releases are provided for the latest release on the `main` branch (`v0.1.x`).

## Privacy & Local-First Guarantee

- **Zero Telemetry & Zero Analytics**: WinDeck does not collect usage statistics, crash telemetry, or advertising identifiers.
- **No Unsolicited Network Access**: All background monitors default to disabled (`Condvar` idle). Optional network features (update checks, public IP monitor, dual-cloud URL/file inspector) only communicate over HTTPS-443 with strict domain allowlists when explicitly configured or triggered by the user.
- **Pixel Weather** starts offline. Submitting a city search sends the query to `geocoding-api.open-meteo.com`. Selecting a city saves its name, region and coordinates with the local dashboard layout. The dashboard card and floating window request hourly data from `api.open-meteo.com` using those coordinates, normally refreshing every 30 minutes while visible. A pinned weather window can stay active when WinDeck is in the tray. Its open state and position are saved locally. No device geolocation is requested. Clear the city or remove the widget to stop requests.
- **Local Encrypted Secrets**: Optional third-party API keys (e.g., user-supplied `urlscan.io` / `VirusTotal` keys) are encrypted at rest via Windows DPAPI (`CryptProtectData`), stored only in the local SQLite database, and excluded from configuration exports.
- **Auditable & Reversible Mutations**: System changes execute exclusively through allowlisted typed actions with before/after snapshots stored locally in SQLite WAL for one-click rollback.

## Code Signing Policy

- Official binary releases built on GitHub-hosted runners are intended to be signed through SignPath Foundation.
- **Committers, Reviewers, and Approvers**: Repository maintainer [@Hukerr](https://github.com/Hukerr).
- No third-party proprietary binaries or kernel drivers (such as WinRing0) are bundled or signed.

## Reporting a Vulnerability

If you discover a security vulnerability, please report it responsibly via [GitHub Security Advisories](https://github.com/Hukerr/windeck/security/advisories/new) or open a minimal issue requesting private contact without publishing exploit details. Reports will be acknowledged and addressed promptly.
