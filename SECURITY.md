# Security model

Thoda Mail is at milestone 2: IMAP accounts sync into the local cache; reading a message in full and writing are still to come. Each section below says what is in place today and what is designed but not built, so that nothing here describes a protection the code doesn't have.

## Where your mail lives

Everything is cached locally, in a SQLite database in the app's data directory (`~/Library/Application Support/dev.thoda.mail/` on macOS, `%APPDATA%\dev.thoda.mail\` on Windows, `~/.local/share/dev.thoda.mail/` on Linux). There is no Thoda Mail server: the app talks to your mail provider directly, and to GitHub to check for updates. No telemetry, no analytics.

- **The cache is not encrypted by Thoda Mail.** Anyone who can read your user account's files can read your cached mail. Use full-disk encryption (FileVault, BitLocker, LUKS) if your threat model needs it.
- **Passwords and API keys never touch the database.** They are stored in the operating system's keychain (Keychain, Credential Manager, Secret Service), and never written to the logs. Removing an account removes its password too.
- **Google and Microsoft accounts have no password here.** You sign in on the provider's page, in your own browser; the app only receives an authorization, kept in the keychain like a password. Signing in uses PKCE and a random `state`, and the app listens for the answer on this computer only, for as long as the sign-in lasts. Access tokens stay in memory and are only sent to the provider's own servers. Removing an account deletes the authorization from this computer but does not revoke it at the provider, since other computers may share it: do that from your [Google](https://myaccount.google.com/connections) or [Microsoft](https://account.live.com/consent/Manage) account.

## Connections

- **IMAP over TLS**, or STARTTLS, with certificates checked against the operating system's trust store — a certificate your company installed is accepted, a self-signed one is not. The manual settings also offer an unencrypted connection, meant for a server on your own machine (Proton Bridge, tests); nothing picks it automatically.
- **Finding the server settings** when you add an account: the app asks your mail domain for its published configuration (this request includes your address, as in Thunderbird), then Mozilla's public ISPDB and the DNS — those only see the domain name — and finally tries the usual host names.

## Displaying mail

A mail is untrusted HTML written by a stranger. *Designed, arrives with the reading pane in milestone 3:*

- HTML is sanitized before display and rendered in a sandboxed frame with no script execution, under a strict content security policy.
- Remote images are blocked by default — they are how a sender learns that, when and where a mail was opened. A banner offers to load them for that one message.
- A plain-text mode shows the text part only, or the HTML converted to text.

*In place today:* the app window itself runs under a content security policy that only allows its own bundled code, styles and fonts; nothing is fetched from a CDN at runtime.

## Updates

*In place today, effective from the first published release.* Updates are signed with a key held in the repository's GitHub secrets and checked against the public key compiled into the app: an update whose signature does not match is refused, whoever serves it. The manifests come from this repository's GitHub releases over HTTPS, and only move when a maintainer publishes a release by hand.

The macOS app is signed with a Developer ID certificate and notarized by Apple. The Windows installer is not signed yet, which is why Windows warns on first launch.

## Known limits

- **The local cache is readable by anything running as you**, as above.
- **No end-to-end encryption** (PGP, S/MIME) yet. Mail is as private as your provider and the transport between you.
- **Opening a link from a mail leaves the app**: it goes to your default browser, with whatever tracking the link itself carries.

## Reporting a vulnerability

Open a [private security advisory](https://github.com/thoda-dev/mail/security/advisories/new) rather than a public issue.

Include a reproducible proof of concept — a sample mail, the steps, and what you got. A report that only describes a plausible-sounding weakness cannot be triaged and will be closed. If you used an AI tool to find or write up the issue, say so; it is not held against you, but an unverified model claim reviewed as though it were a confirmed finding wastes everyone's time.
