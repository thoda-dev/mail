import { describe, expect, it } from 'vitest'
import { externalUrl } from '../app/utils/externalUrl'

describe('externalUrl', () => {
  it('ouvre les liens web et mailto tels quels', () => {
    expect(externalUrl('https://exemple.fr/a')).toBe('https://exemple.fr/a')
    expect(externalUrl('HTTP://exemple.fr')).toBe('HTTP://exemple.fr')
    expect(externalUrl(' mailto:a@b.fr')).toBe('mailto:a@b.fr')
  })

  it('complète en HTTPS un lien sans protocole', () => {
    expect(externalUrl('//exemple.fr/page')).toBe('https://exemple.fr/page')
  })

  it('n’ouvre rien d’autre', () => {
    expect(externalUrl('#ancre')).toBeNull()
    expect(externalUrl('cid:logo')).toBeNull()
    expect(externalUrl('page.html')).toBeNull()
  })
})
