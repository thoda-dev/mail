import { describe, expect, it } from 'vitest'
import { formatListDate } from '../app/utils/date'

const now = new Date(2026, 11, 10, 15, 0) // jeudi 10 décembre 2026, 15:00
const at = (y: number, m: number, d: number, h = 9, min = 14) => new Date(y, m, d, h, min).getTime() / 1000

describe('formatListDate', () => {
  it('affiche l’heure pour aujourd’hui', () => {
    expect(formatListDate(at(2026, 11, 10), now)).toBe('09:14')
  })

  it('affiche « Hier » pour la veille', () => {
    expect(formatListDate(at(2026, 11, 9, 23, 59), now)).toBe('Hier')
  })

  it('affiche le jour de la semaine dans les 7 derniers jours', () => {
    expect(formatListDate(at(2026, 11, 7), now)).toBe('Lun.')
  })

  it('affiche le jour et le mois cette année', () => {
    expect(formatListDate(at(2026, 10, 2), now)).toBe('2 nov.')
  })

  it('ajoute l’année au-delà', () => {
    expect(formatListDate(at(2025, 11, 8), now)).toBe('8 déc. 2025')
  })
})
