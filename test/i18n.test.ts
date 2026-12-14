import { afterEach, describe, expect, it, vi } from 'vitest'
import en from '../app/i18n/en'
import fr from '../app/i18n/fr'
import { i18n, setLang } from '../app/i18n'

/** Chemins de tous les textes d'une langue. */
function keys(messages: object, prefix = ''): string[] {
  return Object.entries(messages).flatMap(([key, value]) =>
    typeof value === 'string' ? [`${prefix}${key}`] : keys(value as object, `${prefix}${key}.`),
  )
}

describe('traductions', () => {
  afterEach(() => setLang('fr'))

  it('l’anglais a les mêmes textes que le français', () => {
    expect(keys(en).sort()).toEqual(keys(fr).sort())
  })

  it.each(['fr', 'en'] as const)('chaque texte se compile en %s, sans renvoi ni accolade laissés tels quels', (lang) => {
    setLang(lang)
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    const broken = keys(fr).filter((key) => {
      let text: string
      try {
        text = i18n.global.t(key, { n: 2, count: 2, name: 'Julien', email: 'julien@example.com', version: '1.0.0' }, 2)
      }
      catch {
        return true
      }
      return text === key || text.includes('@:')
    })
    expect(broken).toEqual([])
    expect([...warn.mock.calls, ...error.mock.calls].map(c => String(c[0]))).toEqual([])
    warn.mockRestore()
    error.mockRestore()
  })
})
