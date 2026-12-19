# Changelog

Notable changes per release. Versions follow [semver](https://semver.org); a version with a suffix (`0.2.0-beta.1`) is a beta and only reaches the beta update channel. See [scripts/release.mjs](scripts/release.mjs) for how a release is cut.

## v0.3.5

[compare changes](https://github.com/thoda-dev/mail/compare/v0.3.4...v0.3.5)

### 🚀 Enhancements

- **list:** Page the mail list by date and fold quoted history ([#40](https://github.com/thoda-dev/mail/pull/40))

### ❤️ Contributors

- Thomas ([@thoda-dev](https://github.com/thoda-dev))

## v0.3.4

[compare changes](https://github.com/thoda-dev/mail/compare/v0.3.3...v0.3.4)

### 🚀 Enhancements

- **accounts:** Manage accounts and detect Proton Bridge ports ([#38](https://github.com/thoda-dev/mail/pull/38))

### ❤️ Contributors

- Thomas ([@thoda-dev](https://github.com/thoda-dev))

## v0.3.3

[compare changes](https://github.com/thoda-dev/mail/compare/v0.3.2...v0.3.3)

### 🚀 Enhancements

- **compose:** Add a visual editor with pasted images and alignment ([#36](https://github.com/thoda-dev/mail/pull/36))

### ❤️ Contributors

- Thomas ([@thoda-dev](https://github.com/thoda-dev))

## v0.3.2

[compare changes](https://github.com/thoda-dev/mail/compare/v0.3.1...v0.3.2)

### 🚀 Enhancements

- **mail:** Forward, delete, mark unread and notify new mail ([#34](https://github.com/thoda-dev/mail/pull/34))

### ❤️ Contributors

- Thomas ([@thoda-dev](https://github.com/thoda-dev))

## v0.3.1

[compare changes](https://github.com/thoda-dev/mail/compare/v0.3.0...v0.3.1)

### 🩹 Fixes

- **drafts:** Read the HTML body when the text part is empty ([#33](https://github.com/thoda-dev/mail/pull/33))

### ❤️ Contributors

- Thomas ([@thoda-dev](https://github.com/thoda-dev))

## v0.3.0

[compare changes](https://github.com/thoda-dev/mail/compare/v0.2.2...v0.3.0)

### 🚀 Enhancements

- **i18n:** Add English next to French, following the system language ([#26](https://github.com/thoda-dev/mail/pull/26))

### ❤️ Contributors

- Thomas ([@thoda-dev](https://github.com/thoda-dev))

## v0.2.2

[compare changes](https://github.com/thoda-dev/mail/compare/v0.2.1...v0.2.2)

### 🚀 Enhancements

- Add server drafts, unread-first list, Dock badge and hourly update check ([#25](https://github.com/thoda-dev/mail/pull/25))

### ❤️ Contributors

- Thomas ([@thoda-dev](https://github.com/thoda-dev))

## v0.2.1

[compare changes](https://github.com/thoda-dev/mail/compare/v0.2.0...v0.2.1)

### 🚀 Enhancements

- **contacts:** Add contacts, recipient suggestions and sending addresses ([#19](https://github.com/thoda-dev/mail/pull/19))

### ❤️ Contributors

- Thomas ([@thoda-dev](https://github.com/thoda-dev))

## v0.2.0

[compare changes](https://github.com/thoda-dev/mail/compare/v0.1.0...v0.2.0)

### 🚀 Enhancements

- **navigation:** Add palette search, account groups and keyboard shortcuts ([#17](https://github.com/thoda-dev/mail/pull/17))

### 🤖 CI

- **release:** Require Apple signing and publish once builds pass ([#15](https://github.com/thoda-dev/mail/pull/15))

### ❤️ Contributors

- Thomas ([@thoda-dev](https://github.com/thoda-dev))

## v0.1.0


### 🚀 Enhancements

- Scaffold the app with local cache, sync engine and auto-updates ([3d34159](https://github.com/thoda-dev/mail/commit/3d34159))
- **imap:** Add IMAP accounts with discovery, push sync and status bar ([#7](https://github.com/thoda-dev/mail/pull/7))
- **reader:** Add reading drawer with quote folding and safe HTML ([#10](https://github.com/thoda-dev/mail/pull/10))
- **compose:** Add Markdown composer with SMTP sending and attachments ([#11](https://github.com/thoda-dev/mail/pull/11))
- **filing:** Add archiving, spam reporting and sender blocking ([#13](https://github.com/thoda-dev/mail/pull/13))

### 🩹 Fixes

- **accounts:** Clean up sync state and credentials on removal and shutdown ([#9](https://github.com/thoda-dev/mail/pull/9))

### ❤️ Contributors

- Thomas ([@thoda-dev](https://github.com/thoda-dev))
