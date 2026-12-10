const DAY = 24 * 3600 * 1000

function startOfDay(d: Date): number {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()
}

function capitalize(s: string): string {
  return s.charAt(0).toUpperCase() + s.slice(1)
}

/**
 * Date courte de la liste, comme dans la maquette :
 * « 09:14 » aujourd'hui, « Hier », « Lun. » dans la semaine, « 8 déc. » cette année, sinon « 8 déc. 2025 ».
 */
export function formatListDate(unixSeconds: number, now: Date = new Date()): string {
  const date = new Date(unixSeconds * 1000)
  const days = Math.round((startOfDay(now) - startOfDay(date)) / DAY)

  if (days <= 0) {
    return date.toLocaleTimeString('fr-FR', { hour: '2-digit', minute: '2-digit' })
  }
  if (days === 1) {
    return 'Hier'
  }
  if (days < 7) {
    return capitalize(date.toLocaleDateString('fr-FR', { weekday: 'short' }))
  }
  if (date.getFullYear() === now.getFullYear()) {
    return date.toLocaleDateString('fr-FR', { day: 'numeric', month: 'short' })
  }
  return date.toLocaleDateString('fr-FR', { day: 'numeric', month: 'short', year: 'numeric' })
}
