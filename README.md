# Thoda Mail

[![CI](https://github.com/thoda-dev/mail/actions/workflows/ci.yml/badge.svg)](https://github.com/thoda-dev/mail/actions/workflows/ci.yml) [![License: GPL v3](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)

> One list, one drawer, your keyboard.

A clean, keyboard-first desktop mail client. Open source, for macOS, Linux and Windows.

- **Uncluttered.** A single list, two filters and a reading drawer. Everything else goes through the command palette (`⌘K` / `Ctrl+K`).
- **Next to no setup.** Sign in with Google or Microsoft, or enter an address and a password; the app works out the rest.
- **Private by default.** Sanitized HTML, remote images blocked, a plain-text mode.
- **Local-first.** Everything is cached locally in SQLite: the app opens instantly and search works offline.

Built with [Tauri 2](https://tauri.app), [Nuxt 4](https://nuxt.com) and [Nuxt UI](https://ui.nuxt.com). The interface is in French and English: it follows the system language, and the command palette (⌘K) can set another one.

> **Status: milestone 5 (filters and navigation).** Sign in to a Gmail or Outlook account in your browser, or add any IMAP account from its address and password; the app finds the server settings and keeps your mail in sync (IDLE, CONDSTORE). Read whole conversations, with quoted history folded away, and reply in the thread or write a new message in a visual editor (headings, lists, links, tables, alignment, resizable images) or straight in Markdown, with attachments, images pasted into the text and a signature per account. Forward a message, archive or delete a thread or a single message, mark it unread to come back to it later, report spam and block senders. New mail in the Inbox shows a system notification, which you can turn off from the command palette. Search every account from the command palette, with `de:`, `dans:` and `compte:` to narrow it down, group your accounts and switch between groups with `1`–`9`, and move through the list with `j` / `k` (`?` lists every shortcut). Recipients are suggested as you type, from your contacts and the people you have written to, and an account can send from its other addresses (aliases, a custom domain). What you write is saved to the server's Drafts folder as you go, and drafts from any client can be picked up again. See [ROADMAP.md](ROADMAP.md).

---

## Install

Download the latest version from the [Releases](https://github.com/thoda-dev/mail/releases) page.

| System | File | Auto-update |
|---|---|---|
| macOS (Apple Silicon and Intel) | `.dmg` | yes |
| Windows | `-setup.exe` (NSIS) or `.msi` | yes (NSIS) |
| Linux | `.AppImage` | yes |
| Linux | `.deb`, `.rpm` | no: through your package manager |

The macOS app is signed and notarized by Apple. The Windows installer is not signed yet: SmartScreen shows "Windows protected your PC", click *More info*, then *Run anyway*.

On Linux, make the AppImage executable (`chmod +x Thoda.Mail_*.AppImage`), then run it.

Updates are checked at launch and every hour. Once downloaded, the app offers to restart, and the status bar keeps offering it; otherwise the update installs when you quit the app. The command palette also offers to check for updates now and to switch to the beta channel.

## Development

See [CONTRIBUTING.md](CONTRIBUTING.md) for the setup, the checks and the commit conventions. In short:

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
crates/thoda-imap/       IMAP provider and automatic configuration
```

Sync runs in Rust and writes to SQLite. The front end never polls: it receives a `mailChanged` event and reads the cache again.

## Releasing

`pnpm release <patch|minor|major|x.y.z|x.y.z-beta.n>` — see [CONTRIBUTING.md](CONTRIBUTING.md#releases).

### Update signing keys (once)

Updates are signed: the app refuses an update whose signature doesn't match.

```sh
pnpm tauri signer generate -w ~/.tauri/thoda-mail.key
```

1. Copy the public key it prints (or the contents of `~/.tauri/thoda-mail.key.pub`) into `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`.
2. In the repository's GitHub secrets (*Settings → Secrets and variables → Actions*), create `TAURI_SIGNING_PRIVATE_KEY` (the contents of `~/.tauri/thoda-mail.key`) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
3. Keep the private key out of the repository and back it up: if it is lost, installed copies can no longer be updated.

### macOS signing and notarization

Same secrets as Pairwise, in this repository's GitHub secrets: `CSC_LINK` (the Developer ID Application certificate, `.p12` in base64), `CSC_KEY_PASSWORD`, `APPLE_API_KEY` (the content of the App Store Connect `.p8` key), `APPLE_API_KEY_ID` and `APPLE_API_ISSUER`. Without them, the release still builds, unsigned.

### Google and Microsoft sign-in

`THODA_GOOGLE_CLIENT_ID`, `THODA_GOOGLE_CLIENT_SECRET` and `THODA_MICROSOFT_CLIENT_ID`, in this repository's GitHub secrets, are compiled into the app. How to create them: [CONTRIBUTING.md](CONTRIBUTING.md#google-and-microsoft-sign-in). Without them, the release still builds, without the matching button, and accounts already signed in that way stop syncing: don't remove them once a version has shipped with them.

## License

[GNU GPL version 3 or later](LICENSE), with an attribution term (section 7(b), see [NOTICE](NOTICE)): any modified or redistributed version must keep "Based on Thoda Mail", with the link to this repository, in its About window.
