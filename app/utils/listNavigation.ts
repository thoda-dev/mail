interface RowRef { threadId: number, messageId: number | null }

/** Ligne voisine de celle ouverte (`delta` : 1 suivante, -1 précédente). Sans fil ouvert, ou hors de la liste : la première. En mode Lignes, la ligne ouverte est celle du message affiché, sinon la première du fil. */
export function neighbourRow<T extends RowRef>(rows: T[], open: { threadId: number, messageId: number | null } | null, delta: 1 | -1): T | undefined {
  const exact = open ? rows.findIndex(r => r.threadId === open.threadId && (r.messageId === null || r.messageId === open.messageId)) : -1
  const index = exact >= 0 || !open ? exact : rows.findIndex(r => r.threadId === open.threadId)
  if (index < 0) return rows[0]
  return rows[index + delta]
}
