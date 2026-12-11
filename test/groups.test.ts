import { describe, expect, it } from 'vitest'
import { hotkeySelection, moveItem } from '../app/utils/accountSelection'

const accounts = [
  { id: 1, groupId: 10 },
  { id: 2, groupId: 20 },
  { id: 3, groupId: 10 },
  { id: 4, groupId: null },
]
const groups = [
  { id: 10, hotkey: 1 },
  { id: 20, hotkey: 2 },
  { id: 30, hotkey: 3 },
]

describe('raccourcis des groupes', () => {
  it('une touche montre les comptes de son groupe, 0 les montre tous', () => {
    expect(hotkeySelection(1, groups, accounts)).toEqual([1, 3])
    expect(hotkeySelection(2, groups, accounts)).toEqual([2])
    expect(hotkeySelection(0, groups, accounts)).toBeNull()
  })

  it('une touche sans groupe, ou un groupe vide, ne change rien', () => {
    expect(hotkeySelection(5, groups, accounts)).toBeUndefined()
    expect(hotkeySelection(3, groups, accounts)).toBeUndefined()
  })

  it('un groupe qui contient tous les comptes revient à « tous »', () => {
    expect(hotkeySelection(1, groups, [{ id: 1, groupId: 10 }])).toBeNull()
  })
})

describe('ordre des groupes', () => {
  it('monte ou descend un élément, sans sortir de la liste', () => {
    expect(moveItem([1, 2, 3], 1, -1)).toEqual([2, 1, 3])
    expect(moveItem([1, 2, 3], 1, 1)).toEqual([1, 3, 2])
    expect(moveItem([1, 2, 3], 0, -1)).toEqual([1, 2, 3])
    expect(moveItem([1, 2, 3], 2, 1)).toEqual([1, 2, 3])
  })
})
