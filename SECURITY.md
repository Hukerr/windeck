# Security & Privacy Policy

## Supported Versions

Security fixes and signed releases are provided for the latest release on the `main` branch (`v0.1.x`).

## Privacy & Local-First Guarantee

- **Zero Telemetry & Zero Analytics**: WinDeck does not collect usage statistics, crash telemetry, or advertising identifiers.
- **No Unsolicited Network Access**: All background monitors default to disabled (`Condvar` idle). Optional network features (update checks, public IP monitor, dual-cloud URL/file inspector) only communicate over HTTPS-443 with strict domain allowlists when explicitly configured or triggered by the user.
- **Weather city lookup** runs only when you choose **Add & locate**, **Locate my city** or **Locate again**. The first-run invitation and **Add offline** make no location request. A lookup connects to `myip.ipip.net/json` over HTTPS, then to `api-ipv4.ip.sb/geoip` if the first result is unusable. Each contacted provider sees your public IP. The native weather command discards the IP and passes only city, region, country and optional approximate coordinates to the widget. There is no periodic location tracking.
- **Pixel Weather** draws city scenes locally. Typing matches a local city index. Submitting a search sends the query to `geocoding-api.open-meteo.com`. The dashboard layout stores up to eight cities locally, including names, regions, coordinates and the active selection. The dashboard card and floating window request current estimates and hourly forecasts from `api.open-meteo.com` using the selected city’s coordinates, normally refreshing every 15 minutes while visible. Each window caches recently viewed forecasts in memory. A pinned weather window can stay active when WinDeck is in the tray. Its open state and position are saved locally. No device geolocation is requested. Clear all cities or remove the widget to stop requests.
- **Local Encrypted Secrets**: Optional third-party API keys (e.g., user-supplied `urlscan.io` / `VirusTotal` keys) are encrypted at rest via Windows DPAPI (`CryptProtectData`), stored only in the local SQLite database, and excluded from configuration exports.
- **Desktop app management** reads local uninstall registrations and estimates sizes for recognized caches and logs. Cleanup rechecks selected folders against built-in rules and skips reparse points. Uninstall rechecks the selected registration and runs WinGet with the exact product code and scope. WinGet may contact its package source and launch the vendor's uninstaller.
- **Action history and rollback** use local SQLite storage. The app records selected paths or installation details for cleanup and uninstall. These operations require separate confirmations and cannot be rolled back. Reversible actions retain snapshots for rollback.

## Code Signing Policy

- Official binary releases built on GitHub-hosted runners are intended to be signed through SignPath Foundation.
- **Committers, Reviewers, and Approvers**: Repository maintainer [@Hukerr](https://github.com/Hukerr).
- No third-party proprietary binaries or kernel drivers (such as WinRing0) are bundled or signed.

## Reporting a Vulnerability

If you discover a security vulnerability, please report it responsibly via [GitHub Security Advisories](https://github.com/Hukerr/windeck/security/advisories/new) or open a minimal issue requesting private contact without publishing exploit details. Reports will be acknowledged and addressed promptly.
