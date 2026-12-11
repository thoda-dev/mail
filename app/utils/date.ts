const DAY = 24 * 3600 * 1000

function startOfDay(d: Date): number {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()
}

function capitalize(s: string): string {
  return s.charAt(0).toUpperCase() + s.slice(1)
}

/** Date courte de la liste : « 09:14 », « Hier », « Lun. », « 8 déc. » ou « 8 déc. 2025 ». */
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

/** Date d'un message dans le drawer : « 09:14 », « lun. 7 déc., 18:05 » ou « ven. 3 janv. 2025, 08:00 ». */
export function formatMessageDate(unixSeconds: number, now: Date = new Date()): string {
  const date = new Date(unixSeconds * 1000)
  const time = date.toLocaleTimeString('fr-FR', { hour: '2-digit', minute: '2-digit' })
  if (startOfDay(date) === startOfDay(now)) return time
  const day = date.toLocaleDateString('fr-FR', {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    year: date.getFullYear() === now.getFullYear() ? undefined : 'numeric',
  })
  return `${day}, ${time}`
}
