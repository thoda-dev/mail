import { describe, expect, it } from 'vitest'
import { neighbourRow } from '../app/utils/listNavigation'

const threads = [
  { threadId: 1, messageId: null },
  { threadId: 2, messageId: null },
  { threadId: 3, messageId: null },
]
const lines = [
  { threadId: 1, messageId: 11 },
  { threadId: 1, messageId: 10 },
  { threadId: 2, messageId: 20 },
]

describe('fil voisin', () => {
  it('passe au fil suivant ou précédent, sans sortir de la liste', () => {
    expect(neighbourRow(threads, { threadId: 2, messageId: 20 }, 1)).toEqual(threads[2])
    expect(neighbourRow(threads, { threadId: 2, messageId: 20 }, -1)).toEqual(threads[0])
    expect(neighbourRow(threads, { threadId: 3, messageId: null }, 1)).toBeUndefined()
    expect(neighbourRow(threads, { threadId: 1, messageId: null }, -1)).toBeUndefined()
  })

  it('sans fil ouvert, ou ouvert hors de la liste, part du premier', () => {
    expect(neighbourRow(threads, null, 1)).toEqual(threads[0])
    expect(neighbourRow(threads, null, -1)).toEqual(threads[0])
    expect(neighbourRow(threads, { threadId: 9, messageId: null }, 1)).toEqual(threads[0])
    expect(neighbourRow([], null, 1)).toBeUndefined()
  })

  it('en mode Lignes, part du message affiché', () => {
    expect(neighbourRow(lines, { threadId: 1, messageId: 10 }, 1)).toEqual(lines[2])
    expect(neighbourRow(lines, { threadId: 1, messageId: 10 }, -1)).toEqual(lines[0])
    expect(neighbourRow(lines, { threadId: 1, messageId: 99 }, 1)).toEqual(lines[1], 'message absent : première ligne du fil')
  })
})
