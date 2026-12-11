import { describe, expect, it } from 'vitest'
import { canDock, drawerWidth, LIST_MIN_DOCKED } from '../app/utils/drawerWidth'

describe('drawerWidth', () => {
  it('garde la largeur choisie quand elle tient', () => {
    expect(drawerWidth(560, 1400)).toBe(560)
  })

  it('laisse au moins 320 px à la liste dans une fenêtre plus étroite', () => {
    expect(drawerWidth(900, 1000)).toBe(680)
  })

  it('ne descend pas sous 380 px', () => {
    expect(drawerWidth(200, 1400)).toBe(380)
    expect(drawerWidth(560, 500)).toBe(380)
  })

  it('laisse à la liste de quoi lire les objets quand le panneau est épinglé à côté', () => {
    expect(drawerWidth(900, 1200, LIST_MIN_DOCKED)).toBe(680)
  })
})

describe('canDock', () => {
  it('n’épingle à côté de la liste que si elle garde de quoi lire les objets', () => {
    expect(canDock(760)).toBe(false)
    expect(canDock(899)).toBe(false)
    expect(canDock(900)).toBe(true)
  })
})
