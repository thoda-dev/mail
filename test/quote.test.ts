import { describe, expect, it } from 'vitest'
import { liveQuote, quoteLabel, quoteOpenByDefault } from '../app/utils/quote'

describe('quoteLabel', () => {
  it('dit combien de messages du fil l’historique reprend', () => {
    expect(quoteLabel({ kind: 'reply', inThread: 2 })).toBe('Historique cité · 2 messages déjà dans le fil')
    expect(quoteLabel({ kind: 'reply', inThread: 1 })).toBe('Historique cité · 1 message déjà dans le fil')
    expect(quoteLabel({ kind: 'reply', inThread: 0 })).toBe('Historique cité · absent de ce fil')
  })

  it('distingue un message transféré', () => {
    expect(quoteLabel({ kind: 'forward', inThread: 0 })).toBe('Message transféré · absent de ce fil')
    expect(quoteLabel({ kind: 'forward', inThread: 1 })).toBe('Message transféré · déjà dans le fil')
  })
})

describe('quoteOpenByDefault', () => {
  it('replie l’historique cité, même absent du fil', () => {
    expect(quoteOpenByDefault({ kind: 'reply', inThread: 1 })).toBe(false)
    expect(quoteOpenByDefault({ kind: 'reply', inThread: 0 })).toBe(false)
  })

  it('montre un transfert absent du fil, replie celui déjà dans le fil', () => {
    expect(quoteOpenByDefault({ kind: 'forward', inThread: 0 })).toBe(true)
    expect(quoteOpenByDefault({ kind: 'forward', inThread: 1 })).toBe(false)
  })
})

describe('liveQuote', () => {
  it('prend le compte du fil relu, qui suit l’arrivée ou le départ des originaux', () => {
    const loaded = { kind: 'reply' as const, inThread: 1, text: 'cité' }
    expect(liveQuote(loaded, 0)).toEqual({ ...loaded, inThread: 0 })
    expect(liveQuote(loaded, null)).toEqual(loaded)
    expect(liveQuote(null, 2)).toBeNull()
  })
})
