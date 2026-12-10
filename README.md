# Thoda Mail

[![CI](https://github.com/thoda-dev/mail/actions/workflows/ci.yml/badge.svg)](https://github.com/thoda-dev/mail/actions/workflows/ci.yml)
[![License: GPL v3](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)

> One list, one drawer, your keyboard.

A clean, keyboard-first desktop mail client. Open source, for macOS, Linux and Windows.

- **Uncluttered.** A single list, two filters and a reading drawer. Everything else goes through the
  command palette (`⌘K` / `Ctrl+K`).
- **Next to no setup.** An address and a password; the app works out the rest.
- **Private by default.** Sanitized HTML, remote images blocked, a plain-text mode.
- **Local-first.** Everything is cached locally in SQLite: the app opens instantly and search works
  offline.

Built with [Tauri 2](https://tauri.app), [Nuxt 4](https://nuxt.com) and [Nuxt UI](https://ui.nuxt.com).
The interface is in French for now.

> **Status: milestone 1 (foundation).** The interface, the local cache, the sync engine and signed
> auto-updates are in place. Adding IMAP accounts comes with milestone 2: until then, the command
> palette can load demo data. See [ROADMAP.md](ROADMAP.md).

---

## Install

Download the latest version from the [Releases](https://github.com/thoda-dev/mail/releases) page.

| System | File | Auto-update |
|---|---|---|
| macOS (Apple Silicon and Intel) | `.dmg` | yes |
| Windows | `-setup.exe` (NSIS) or `.msi` | yes (NSIS) |
| Linux | `.AppImage` | yes |
| Linux | `.deb`, `.rpm` | no: through your package manager |

The binaries are not signed by Apple or Microsoft yet:

- **macOS**: on first launch, macOS says the app can't be opened. Open *System Settings → Privacy &
  Security* and click *Open Anyway*. Or, in a terminal:
  ```sh
  xattr -dr com.apple.quarantine "/Applications/Thoda Mail.app"
  ```
- **Windows**: SmartScreen shows "Windows protected your PC". Click *More info*, then *Run anyway*.
- **Linux (AppImage)**: `chmod +x Thoda.Mail_*.AppImage`, then run the file.

Updates are checked at launch and every 6 hours, and install when you quit the app. The command
palette also offers to check for updates now and to switch to the beta channel.

## Development

See [CONTRIBUTING.md](CONTRIBUTING.md) for the setup, the checks and the commit conventions. In
short:

```sh
pnpm install
pnpm tauri dev                 # the app, Nuxt and Rust together
THODA_DEMO=1 pnpm tauri dev    # same, with the demo accounts loaded
```

### Layout

```
app/                     Nuxt 4 front end (SPA) with Nuxt UI
src-tauri/               Tauri application: commands, events, updates
crates/thoda-core/       Model, MailProvider trait, threading, demo provider
crates/thoda-store/      SQLite cache (sqlx): schema, queries, FTS5 search
crates/thoda-sync/       Sync engine: one task per account, events to the front end
```

Sync runs in Rust and writes to SQLite. The front end never polls: it receives a `mailChanged`
event and reads the cache again.

## Releasing

`pnpm release <patch|minor|major|x.y.z|x.y.z-beta.n>` — see [CONTRIBUTING.md](CONTRIBUTING.md#releases).

### Update signing keys (once)

Updates are signed: the app refuses an update whose signature doesn't match.

```sh
pnpm tauri signer generate -w ~/.tauri/thoda-mail.key
```

1. Copy the public key it prints (or the contents of `~/.tauri/thoda-mail.key.pub`) into
   `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`.
2. In the repository's GitHub secrets (*Settings → Secrets and variables → Actions*), create
   `TAURI_SIGNING_PRIVATE_KEY` (the contents of `~/.tauri/thoda-mail.key`) and
   `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
3. Keep the private key out of the repository and back it up: if it is lost, installed copies can
   no longer be updated.

## License

[GNU GPL version 3 or later](LICENSE), with an attribution term (section 7(b), see
[NOTICE](NOTICE)): any modified or redistributed version must keep "Based on Thoda Mail", with the
link to this repository, in its About window.
