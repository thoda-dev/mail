// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest'
import { escapeClosesReading } from '../app/utils/escape'

const escape = (target: EventTarget) => {
  let result: boolean | undefined
  target.addEventListener('keydown', (e) => {
    result = escapeClosesReading(e as KeyboardEvent)
  }, { once: true })
  target.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
  return result
}

describe('escapeClosesReading', () => {
  it('ferme la lecture, même relayée depuis un message HTML (cible : le document)', () => {
    expect(escape(document)).toBe(true)
    expect(escape(document.body)).toBe(true)
  })

  it('laisse Échap aux champs, fenêtres et menus', () => {
    for (const html of ['<textarea></textarea>', '<div role="dialog"><button></button></div>', '<div role="menu"><span></span></div>']) {
      document.body.innerHTML = html
      const target = document.body.querySelector('textarea, button, span')!
      expect(escape(target)).toBe(false)
    }
  })

  it('ignore les autres touches et un Échap déjà pris', () => {
    let result: boolean | undefined
    document.addEventListener('keydown', (e) => {
      result = escapeClosesReading(e)
    }, { once: true })
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'a' }))
    expect(result).toBe(false)
    document.body.addEventListener('keydown', e => e.preventDefault(), { once: true })
    expect(escape(document.body)).toBe(false)
  })
})
