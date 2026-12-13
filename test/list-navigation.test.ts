import { describe, expect, it } from 'vitest'
import { draftPosition, neighbourRow, shownOf, shownRow } from '../app/utils/listNavigation'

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

describe('brouillon voisin', () => {
  const drafts = [
    { threadId: 1, messageId: 10, draftId: 'a@exemple.fr' },
    { threadId: 2, messageId: 20, draftId: 'b@exemple.fr' },
    { threadId: 3, messageId: 30, draftId: 'c@exemple.fr' },
  ]

  it('part du brouillon en cours de rédaction', () => {
    const open = draftPosition(drafts, 'b@exemple.fr')
    expect(neighbourRow(drafts, open, 1)).toEqual(drafts[2])
    expect(neighbourRow(drafts, open, -1)).toEqual(drafts[0])
  })

  it('sans brouillon en cours, ou absent de la liste : aucune position', () => {
    expect(draftPosition(drafts, null)).toBeNull()
    expect(draftPosition(drafts, 'z@exemple.fr')).toBeNull()
  })
})

describe('position dans les brouillons', () => {
  it('le brouillon affiché, nouveau message ou réponse, donne la position', () => {
    const drafts = [
      { threadId: 5, messageId: 50, draftId: 'a@exemple.fr' },
      { threadId: 5, messageId: 51, draftId: 'b@exemple.fr' },
      { threadId: 6, messageId: 60, draftId: 'c@exemple.fr' },
    ]
    // Deux réponses en brouillon du même fil : celle affichée, pas la première du fil.
    expect(neighbourRow(drafts, draftPosition(drafts, 'b@exemple.fr'), 1)).toEqual(drafts[2])
  })
})

describe('ligne affichée', () => {
  const drafts = [
    { threadId: 5, messageId: 50, draftId: 'a@exemple.fr' },
    { threadId: 5, messageId: 51, draftId: 'b@exemple.fr' },
  ]

  it('dans les Brouillons, celle du brouillon en rédaction, même sans fil ouvert', () => {
    const shown = { thread: null, draft: 'b@exemple.fr' }
    expect(drafts.map(r => shownRow(r, shown))).toEqual([{ open: false, exact: false }, { open: true, exact: true }])
  })

  it('un nouveau message pas encore rangé ne sélectionne aucune ligne, pas même le fil ouvert avant', () => {
    const shown = { thread: { threadId: 5, messageId: 50 }, draft: null }
    expect(drafts.map(r => shownRow(r, shown).open)).toEqual([false, false])
  })

  it('sinon, le fil ouvert, et en mode Lignes son message affiché', () => {
    const shown = { thread: { threadId: 1, messageId: 10 } }
    expect(lines.map(r => shownRow(r, shown))).toEqual([{ open: true, exact: false }, { open: true, exact: true }, { open: false, exact: false }])
    expect(shownRow(threads[0]!, shown)).toEqual({ open: true, exact: true })
  })
})

describe('ce que montre la lecture', () => {
  const thread = { threadId: 5, messageId: 50 }

  it('dans les Brouillons, une réponse pas encore rangée ne sélectionne aucune ligne, pas le fil ouvert', () => {
    expect(shownOf({ drafts: true, thread, editing: { draft: null } })).toEqual({ thread, draft: null })
    expect(shownOf({ drafts: true, thread, editing: { draft: 'b@exemple.fr' } })).toEqual({ thread, draft: 'b@exemple.fr' })
  })

  it('ailleurs, c’est le fil ouvert', () => {
    expect(shownOf({ drafts: false, thread, editing: { draft: 'b@exemple.fr' } })).toEqual({ thread })
    expect(shownOf({ drafts: true, thread, editing: null })).toEqual({ thread })
  })
})
