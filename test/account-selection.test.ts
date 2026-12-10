import { describe, expect, it } from 'vitest'
import { isSelected, onlyAccounts, toggleAccount, toggleGroup } from '../app/utils/accountSelection'

const all = [1, 2, 3, 4]

describe('sélection des comptes', () => {
  it('null veut dire tous', () => {
    expect(isSelected(null, 3)).toBe(true)
    expect(isSelected([1], 3)).toBe(false)
  })

  it('décocher un compte depuis « tous » garde les autres, recocher revient à « tous »', () => {
    const without2 = toggleAccount(null, all, 2)
    expect(without2).toEqual([1, 3, 4])
    expect(toggleAccount(without2, all, 2)).toBeNull()
  })

  it('peut tout décocher', () => {
    expect(toggleAccount([3], all, 3)).toEqual([])
  })

  it('un groupe se coche en entier s’il ne l’était pas, sinon se décoche', () => {
    expect(toggleGroup([1], all, [2, 3])).toEqual([1, 2, 3])
    expect(toggleGroup(null, all, [2, 3])).toEqual([1, 4])
    expect(toggleGroup([1, 2], all, [2, 3])).toEqual([1, 2, 3])
  })

  it('« Seul » ne garde que ces comptes', () => {
    expect(onlyAccounts(all, [2])).toEqual([2])
    expect(onlyAccounts(all, all)).toBeNull()
  })

  it('ignore les comptes qui n’existent plus', () => {
    expect(toggleAccount([1, 9], all, 2)).toEqual([1, 2])
  })
})
