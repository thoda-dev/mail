interface RowRef { threadId: number, messageId: number | null }

/** Ligne voisine de celle ouverte (`delta` : 1 suivante, -1 précédente). Sans fil ouvert, ou hors de la liste : la première. En mode Lignes, la ligne ouverte est celle du message affiché, sinon la première du fil. */
export function neighbourRow<T extends RowRef>(rows: T[], open: { threadId: number, messageId: number | null } | null, delta: 1 | -1): T | undefined {
  const exact = open ? rows.findIndex(r => r.threadId === open.threadId && (r.messageId === null || r.messageId === open.messageId)) : -1
  const index = exact >= 0 || !open ? exact : rows.findIndex(r => r.threadId === open.threadId)
  if (index < 0) return rows[0]
  return rows[index + delta]
}

/** Filtre Brouillons : la position du brouillon en cours de rédaction (`draftId`, son `Message-ID`), pour passer à ses voisins. `null` s'il n'est pas dans la liste. */
export function draftPosition<T extends RowRef & { draftId?: string | null }>(rows: T[], draftId: string | null): { threadId: number, messageId: number | null } | null {
  const row = draftId === null ? undefined : rows.find(r => r.draftId === draftId)
  return row ? { threadId: row.threadId, messageId: row.messageId } : null
}

/** Ce que montre la lecture : un fil (`thread`, avec son message affiché) ou, dans les Brouillons, le brouillon en rédaction (`draft`, son `Message-ID`, `null` s'il n'est pas encore rangé sur le serveur). */
export interface Shown { thread: { threadId: number, messageId: number | null } | null, draft?: string | null }

/** La ligne est celle affichée (`open`) ; `exact` quand c'est sa ligne précise, celle du message affiché en mode Lignes. */
export function shownRow(row: RowRef & { draftId?: string | null }, shown: Shown): { open: boolean, exact: boolean } {
  if (shown.draft !== undefined) {
    const open = shown.draft !== null && row.draftId === shown.draft
    return { open, exact: open }
  }
  const open = row.threadId === shown.thread?.threadId
  return { open, exact: open && (row.messageId === null || row.messageId === shown.thread?.messageId) }
}

/** Position de ce qui est affiché, pour passer à ses voisins. */
export function shownPosition<T extends RowRef & { draftId?: string | null }>(rows: T[], shown: Shown): { threadId: number, messageId: number | null } | null {
  return shown.draft !== undefined ? draftPosition(rows, shown.draft) : shown.thread
}

/** Ce que montre la lecture, d'après le fil ouvert et le brouillon en rédaction (`editing` : nouveau message ou réponse affichée, avec son `Message-ID` s'il est rangé). Dans les Brouillons, la ligne est celle du brouillon, aucune tant qu'il n'est pas rangé. */
export function shownOf(view: { drafts: boolean, thread: Shown['thread'], editing: { draft: string | null } | null }): Shown {
  return view.drafts && view.editing ? { thread: view.thread, draft: view.editing.draft } : { thread: view.thread }
}
