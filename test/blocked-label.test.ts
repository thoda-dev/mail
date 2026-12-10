import { describe, expect, it } from 'vitest'
import { blockedLabel } from '../app/utils/blockedLabel'

describe('blockedLabel', () => {
  it('compte les images bloquées', () => {
    expect(blockedLabel(1, 0)).toBe('1 image distante bloquée — aucun pixel de suivi chargé')
    expect(blockedLabel(3, 0)).toBe('3 images distantes bloquées — aucun pixel de suivi chargé')
  })

  it('compte à part les fonds', () => {
    expect(blockedLabel(2, 1)).toBe('2 images et 1 fond distants bloqués — aucun pixel de suivi chargé')
    expect(blockedLabel(0, 2)).toBe('2 fonds distants bloqués — aucun pixel de suivi chargé')
    expect(blockedLabel(0, 1)).toBe('1 fond distant bloqué — aucun pixel de suivi chargé')
  })
})
