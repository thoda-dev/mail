# Security model

Thoda Mail is at milestone 1: the shell of the app, its local cache and its update channel exist,
mail accounts do not yet. Each section below says what is in place today and what is designed but
not built, so that nothing here describes a protection the code doesn't have.

## Where your mail lives

Everything is cached locally, in a SQLite database in the app's data directory
(`~/Library/Application Support/dev.thoda.mail/` on macOS, `%APPDATA%\dev.thoda.mail\` on Windows,
`~/.local/share/dev.thoda.mail/` on Linux). There is no Thoda Mail server: the app talks to your
mail provider directly, and to GitHub to check for updates. No telemetry, no analytics.

- **The cache is not encrypted by Thoda Mail.** Anyone who can read your user account's files can
  read your cached mail. Use full-disk encryption (FileVault, BitLocker, LUKS) if your threat model
  needs it.
- **Passwords and API keys never touch the database.** They are stored in the operating system's
  keychain (Keychain, Credential Manager, Secret Service). *Designed, arrives with IMAP accounts in
  milestone 2.*

## Displaying mail

A mail is untrusted HTML written by a stranger. *Designed, arrives with the reading pane in
milestone 3:*

- HTML is sanitized before display and rendered in a sandboxed frame with no script execution, under
  a strict content security policy.
- Remote images are blocked by default — they are how a sender learns that, when and where a mail
  was opened. A banner offers to load them for that one message.
- A plain-text mode shows the text part only, or the HTML converted to text.

*In place today:* the app window itself runs under a content security policy that only allows its
own bundled code, styles and fonts; nothing is fetched from a CDN at runtime.

## Updates

*In place today, effective from the first published release.* Updates are signed with a key held in
the repository's GitHub secrets and checked against the public key compiled into the app: an update
whose signature does not match is refused, whoever serves it. The manifests come from this
repository's GitHub releases over HTTPS, and only move when a maintainer publishes a release by
hand.

The binaries themselves are not yet signed by Apple or Microsoft, which is why macOS and Windows
warn on first launch — see the README.

## Known limits

- **The local cache is readable by anything running as you**, as above.
- **No end-to-end encryption** (PGP, S/MIME) yet. Mail is as private as your provider and the
  transport between you.
- **Opening a link from a mail leaves the app**: it goes to your default browser, with whatever
  tracking the link itself carries.

## Reporting a vulnerability

Open a [private security advisory](https://github.com/thoda-dev/mail/security/advisories/new) rather
than a public issue.

Include a reproducible proof of concept — a sample mail, the steps, and what you got. A report that
only describes a plausible-sounding weakness cannot be triaged and will be closed. If you used an AI
tool to find or write up the issue, say so; it is not held against you, but an unverified model
claim reviewed as though it were a confirmed finding wastes everyone's time.
