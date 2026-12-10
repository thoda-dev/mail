/** Sélection du filtre des comptes : `null` pour tous. */
export type AccountSelection = number[] | null

export function isSelected(selection: AccountSelection, id: number) {
  return selection === null || selection.includes(id)
}

/** Remet dans l'ordre de `all`, oublie les comptes disparus, et revient à `null` quand tout est coché. */
function normalize(all: number[], chosen: Set<number>): AccountSelection {
  const ids = all.filter(id => chosen.has(id))
  return ids.length === all.length ? null : ids
}

function chosen(selection: AccountSelection, all: number[]) {
  return new Set(selection ?? all)
}

export function toggleAccount(selection: AccountSelection, all: number[], id: number): AccountSelection {
  const set = chosen(selection, all)
  if (set.has(id)) set.delete(id)
  else set.add(id)
  return normalize(all, set)
}

/** Coche tout le groupe s'il ne l'était pas entièrement, sinon le décoche. */
export function toggleGroup(selection: AccountSelection, all: number[], group: number[]): AccountSelection {
  const set = chosen(selection, all)
  const complete = group.every(id => set.has(id))
  for (const id of group) {
    if (complete) set.delete(id)
    else set.add(id)
  }
  return normalize(all, set)
}

export function onlyAccounts(all: number[], ids: number[]): AccountSelection {
  return normalize(all, new Set(ids))
}
