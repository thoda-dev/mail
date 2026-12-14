import { describe, expect, it } from 'vitest'
import { deletable } from '../app/utils/trash'

describe('supprimer un fil', () => {
  it('seulement s’il lui reste un message hors de la corbeille', () => {
    expect(deletable({ messages: [{ inTrash: true }, { inTrash: false }] })).toBe(true)
    expect(deletable({ messages: [{ inTrash: true }] })).toBe(false)
    expect(deletable({ messages: [] })).toBe(false)
  })
})
