# Roadmap

Anything not listed here is either done or deliberately out of scope (see the bottom of this file).

## Milestones

1. ~~**Foundation**~~ — Tauri 2 and Nuxt 4, the SQLite schema, the `MailProvider` abstraction, the light / dark / system theme, CI and signed auto-updates.
2. ~~**IMAP**~~ — adding an account from an address and a password, with automatic configuration (autoconfig, Thunderbird's ISPDB, DNS SRV records, then `imap.` / `mail.` guesses, then a manual form); initial and incremental sync (IDLE, CONDSTORE); the unified list and threading. Still to come: QRESYNC, for faster expunge detection on very large folders.
3. ~~**Reading**~~ — the drawer (overlay, pinning, resizing), the conversation view, the three display modes (plain text, sanitized HTML, full HTML), and detection of quoted history so that what is already in the thread folds away.
4. ~~**Writing**~~ — Markdown to HTML and plain text, written in a visual editor (with tables, alignment and resizable images) or as Markdown, per-account HTML signatures, SMTP, replying in the thread with correct `In-Reply-To` and `References`, attachments (opening and saving received ones, attaching files to a message, pasting images into the text), and a copy in Sent when the server doesn't save one. Archiving or deleting a thread or a message (with confirmation, and an Archived filter), forwarding, marking as unread, reporting spam and blocking senders came with it, then drafts saved on the server as you write, with a Drafts filter to pick them up again.
5. ~~**Filters and navigation**~~ — the account filter with groups and its management window, All / Unread / Sent, Threads / Lines, the command palette with full-text search (`de:`, `dans:`, `compte:` operators), keyboard shortcuts.
6. **Resend** — a Resend account: receiving by polling the inbound API, reading, sending.

## Later

- **Proton**, through Proton Bridge's local IMAP/SMTP first; a direct integration after that.
- **Gmail and Microsoft over OAuth**, then **JMAP**. Outlook and Hotmail only accept OAuth: until then, the app recognises them and says so instead of asking for a password.
- **A webhook mode for Resend**, through a small self-hosted relay, instead of polling.
- **A signed Windows installer**, so SmartScreen doesn't warn on first launch.

## Deliberately out of scope

Nothing yet. Requests that get evaluated and rejected will be listed here, with the reason, so that the same discussion doesn't have to happen twice.
