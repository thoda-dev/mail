// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest'
import { relayKeys } from '../app/utils/relayKeys'

describe('relayKeys', () => {
  it('relaie les touches du message vers l’appli, modificateurs compris', () => {
    const message = document.implementation.createHTMLDocument('message')
    const received: string[] = []
    document.addEventListener('keydown', (e) => {
      received.push(`${e.metaKey ? 'meta+' : ''}${e.key}`)
      if (e.key === 'k') e.preventDefault()
    })
    relayKeys(message, document)

    message.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    const shortcut = new KeyboardEvent('keydown', { key: 'k', metaKey: true, bubbles: true, cancelable: true })
    message.dispatchEvent(shortcut)

    expect(received).toEqual(['Escape', 'meta+k'])
    expect(shortcut.defaultPrevented, 'un raccourci traité par l’appli ne fait rien d’autre dans le message').toBe(true)
  })
})
