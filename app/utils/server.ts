import type { ServerConfig } from '~/bindings'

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
