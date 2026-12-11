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

/** Sélection donnée par une touche : 0 pour tous les comptes, 1 à 9 pour le groupe qui a ce raccourci. `undefined` : rien à changer (touche libre, groupe vide). */
export function hotkeySelection(
  key: number,
  groups: { id: number, hotkey: number | null }[],
  accounts: { id: number, groupId: number | null }[],
): AccountSelection | undefined {
  if (key === 0) return null
  const group = groups.find(g => g.hotkey === key)
  if (!group) return undefined
  const ids = accounts.filter(a => a.groupId === group.id).map(a => a.id)
  if (ids.length === 0) return undefined
  return onlyAccounts(accounts.map(a => a.id), ids)
}

/** `list` avec l'élément `index` décalé d'un cran (`delta` : -1 ou 1), s'il peut l'être. */
export function moveItem<T>(list: T[], index: number, delta: -1 | 1): T[] {
  const target = index + delta
  const moved = [...list]
  if (target < 0 || target >= list.length) return moved
  ;[moved[index], moved[target]] = [moved[target]!, moved[index]!]
  return moved
}
