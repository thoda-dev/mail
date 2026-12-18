import { describe, expect, it } from 'vitest'
import { sameMailbox } from '../app/utils/server'

const server = { host: 'imap.exemple.fr', port: 993, username: 'moi@exemple.fr' }

describe('sameMailbox', () => {
  it('reconnaît la même boîte malgré la casse, les espaces, ou le passage de TLS à STARTTLS', () => {
    expect(sameMailbox(server, { ...server, host: ' IMAP.exemple.fr ' })).toBe(true)
    expect(sameMailbox(server, { ...server, port: 143 })).toBe(true)
    expect(sameMailbox({ ...server, port: 143 }, server)).toBe(true)
  })

  it('voit une autre boîte derrière un autre hôte, un autre identifiant ou un autre port', () => {
    expect(sameMailbox(server, { ...server, host: 'imap.autre.fr' })).toBe(false)
    expect(sameMailbox(server, { ...server, username: 'autre@exemple.fr' })).toBe(false)
    const bridge = { host: '127.0.0.1', port: 1143, username: 'moi@pm.me' }
    expect(sameMailbox(bridge, { ...bridge, port: 1144 })).toBe(false)
  })
})
