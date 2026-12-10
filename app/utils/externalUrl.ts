/** Adresse à ouvrir dans le navigateur pour un lien de message, ou `null` s'il ne mène nulle part d'utile. */
export function externalUrl(href: string): string | null {
  const url = href.trim()
  if (url.startsWith('//')) return `https:${url}`
  return /^(https?:|mailto:)/i.test(url) ? url : null
}
