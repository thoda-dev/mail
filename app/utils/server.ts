import type { OauthProvider, ServerConfig } from '~/bindings'

/** `hôte:port · chiffrement`, pour résumer un serveur sur une ligne. */
export function describeServer(server: ServerConfig, noneLabel: string) {
  const security = server.security === 'tls' ? 'TLS' : server.security === 'starttls' ? 'STARTTLS' : noneLabel
  return `${server.host}:${server.port} · ${security}`
}

type Mailbox = Pick<ServerConfig, 'host' | 'port' | 'username'>

/** Même règle que `ServerConfig::same_mailbox` côté Rust : même hôte, même port (ou 143 et 993, STARTTLS et TLS d'un même serveur) et même identifiant. Sinon, la copie locale du compte repart de zéro. */
export function sameMailbox(a: Mailbox, b: Mailbox) {
  const ports = [a.port, b.port].sort((x, y) => x - y).join('/')
  const sameServer = a.port === b.port || ports === '143/993'
  return sameServer && a.host.trim().toLowerCase() === b.host.trim().toLowerCase() && a.username.trim() === b.username.trim()
}

/** Même règle que `OauthProvider::for_host` côté Rust : le fournisseur derrière un serveur de réception, y compris pour un domaine perso. */
export function oauthProviderOf(host: string): OauthProvider | null {
  switch (host.trim().toLowerCase()) {
    case 'imap.gmail.com':
    case 'imap.googlemail.com':
      return 'google'
    case 'outlook.office365.com':
    case 'outlook.office.com':
    case 'imap-mail.outlook.com':
      return 'microsoft'
    default:
      return null
  }
}

export function oauthName(provider: OauthProvider) {
  return provider === 'google' ? 'Google' : 'Microsoft'
}
