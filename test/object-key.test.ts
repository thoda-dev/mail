import { describe, expect, it } from 'vitest'
import { objectKey } from '~/utils/objectKey'

describe('objectKey', () => {
  it('donne une clé par objet, la même tant que c’est le même objet', () => {
    const a = { body: 'envoyé' }
    const b = { body: '' }
    expect(objectKey(a)).toBe(objectKey(a))
    expect(objectKey(b)).not.toBe(objectKey(a))
    expect(objectKey({ ...a })).not.toBe(objectKey(a))
  })
})
