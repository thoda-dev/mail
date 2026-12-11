import { describe, expect, it } from 'vitest'
import { endsWithSeparator, formatAddress, looksLikeAddress, shortName, splitAddresses } from '../app/utils/address'

describe('adresses', () => {
  it('s’écrivent comme on les saisit', () => {
    expect(formatAddress({ name: 'Julien', email: 'julien@exemple.fr' })).toBe('Julien <julien@exemple.fr>')
    expect(formatAddress({ name: null, email: 'julien@exemple.fr' })).toBe('julien@exemple.fr')
    expect(formatAddress({ name: ' ', email: 'julien@exemple.fr' })).toBe('julien@exemple.fr')
    expect(formatAddress({ name: 'Martin, Julien', email: 'j@exemple.fr' })).toBe('"Martin, Julien" <j@exemple.fr>')
  })

  it('ont un nom court', () => {
    expect(shortName({ name: 'Julien', email: 'julien@exemple.fr' })).toBe('Julien')
    expect(shortName({ name: null, email: 'julien@exemple.fr' })).toBe('julien@exemple.fr')
  })

  it('repèrent une faute de frappe', () => {
    expect(looksLikeAddress('julien@exemple.fr')).toBe(true)
    expect(looksLikeAddress('Julien <julien@exemple.fr>')).toBe(true)
    expect(looksLikeAddress('"Martin, Julien" <julien@exemple.fr>')).toBe(true)
    for (const bad of ['julien', 'julien@exemple', 'julien@exemple.', 'julien @exemple.fr', 'Julien <julien>']) {
      expect(looksLikeAddress(bad), bad).toBe(false)
    }
  })
})

describe('découpage des destinataires', () => {
  it('coupe aux virgules et points-virgules hors des guillemets', () => {
    expect(splitAddresses('"Martin, Marie" <marie@exemple.fr>, julien@exemple.fr; Paul <paul@exemple.fr>')).toEqual([
      '"Martin, Marie" <marie@exemple.fr>',
      'julien@exemple.fr',
      'Paul <paul@exemple.fr>',
    ])
  })

  it('ignore les morceaux vides', () => {
    expect(splitAddresses(' , julien@exemple.fr,, ')).toEqual(['julien@exemple.fr'])
  })

  it('sait si une saisie est finie par un séparateur', () => {
    expect(endsWithSeparator('julien@exemple.fr,')).toBe(true)
    expect(endsWithSeparator('"Martin,')).toBe(false)
    expect(endsWithSeparator('"Martin, Marie" <m@exemple.fr>;')).toBe(true)
    expect(endsWithSeparator('julien')).toBe(false)
  })
})
