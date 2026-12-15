/** Images collées dans le texte d'un message : `![texte](cid:nom)`, où `nom` est celui de la pièce jointe qui l'accompagne. */

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')

/** Le nom tel que le Markdown peut l'écrire : chaque ponctuation éventuellement échappée (`image-1\.png`). */
const namePattern = (name: string) => [...name].map(c => (/[!-/:-@[-`{-~]/.test(c) ? `\\\\?${escapeRegExp(c)}` : escapeRegExp(c))).join('')

/** Valeur d'un attribut HTML entre guillemets, sur une ligne. */
export const encodeAttribute = (value: string) => value.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/\s+/g, ' ')

/** Insère l'image à la place de la sélection (`start` à `end`), seule sur sa ligne. `cursor` : juste après elle. */
export function insertImage(body: string, start: number, end: number, alt: string, name: string): { body: string, cursor: number } {
  const before = body.slice(0, start)
  const after = body.slice(end)
  const tag = `${before === '' || before.endsWith('\n') ? '' : '\n'}![${alt}](cid:${name})${after.startsWith('\n') ? '' : '\n'}`
  return { body: before + tag + after, cursor: before.length + tag.length }
}

/** Le texte cite l'image `name` (`cid:name`), sous quelque forme Markdown que ce soit : titre, chevrons, référence. Au pire une mention qui n'affiche rien la fait partir en pièce jointe ; jamais une image affichée ne part sans son fichier. */
export function pastedIn(body: string, name: string): boolean {
  return new RegExp(`cid:${namePattern(name)}(?![\\w.-])`).test(body)
}

/** Retire l'image `name` du texte, avec sa ligne si elle y était seule : écrite en ligne (destination entre chevrons et titre compris), à sa largeur (`<img src="cid:name" … width>`, avec le `\` qui la suit) ou par référence (`![texte][c]`, `![c][]`, `![c]`, avec sa définition `[c]: cid:name`). Un lien ou une simple mention reste : le fichier, toujours cité, reste joint. */
export function removeImage(body: string, name: string): string {
  const destination = `<?cid:${namePattern(name)}>?(?:\\s+(?:"(?:[^"\\\\\\n]|\\\\.)*"|'(?:[^'\\\\\\n]|\\\\.)*'|\\((?:[^)\\\\\\n]|\\\\.)*\\)))?`
  // Texte de l'image, ses `]` échappés compris.
  const shown = `!\\[(?:[^\\]\\\\\\n]|\\\\.)*\\]`
  const definition = `^ {0,3}\\[([^\\]\\n]+)\\]:[ \\t]*${destination}[ \\t]*(?:\\n|$)`
  const labels = [...body.matchAll(new RegExp(definition, 'gim'))].map(m => escapeRegExp(m[1]!))
  const forms = [
    `${shown}\\(${destination}\\)`,
    // Avec le `\\` écrit pour elle en tête de paragraphe : un retour à la ligne qui n'a plus de raison d'être.
    `<img\\s+src="cid:${escapeRegExp(name)}"[^>\\n]*>(?:\\\\(?=\\n))?`,
    ...labels.flatMap(label => [`${shown}\\[${label}\\]`, `!\\[${label}\\]\\[\\]`, `!\\[${label}\\](?![[(:])`]),
  ]
  let text = body
  for (const tag of forms) text = text.replace(new RegExp(`^${tag}\\n`, 'gim'), '').replace(new RegExp(tag, 'gi'), '')
  // Une définition qu'un lien utilise encore reste : le fichier, toujours cité, reste joint.
  return text.replace(new RegExp(definition, 'gim'), (line: string, label: string) => {
    const l = escapeRegExp(label)
    return new RegExp(`\\[[^\\]\\n]*\\]\\[${l}\\]|\\[${l}\\]\\[\\]|\\[${l}\\](?![[(:])`, 'i').test(text) ? line : ''
  })
}

/** Octets en base64, par morceaux : un gros tableau dépasserait le nombre d'arguments d'un appel. */
export function toBase64(bytes: Uint8Array): string {
  let binary = ''
  for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  return btoa(binary)
}

/** Les pièces jointes qui partent : une image collée (`pasted`) seulement si le texte l'affiche encore. Retirée du texte, elle reste dans le brouillon, et revient avec une annulation. */
export function keptAttachments<T extends { name: string, pasted?: boolean }>(body: string, files: T[]): T[] {
  return files.filter(f => !f.pasted || pastedIn(body, f.name))
}

/** Brouillon repris : les pièces jointes que son texte affiche sont des images collées. */
export function markPasted<T extends { name: string, pasted?: boolean }>(body: string, files: T[]): T[] {
  return files.map(f => (pastedIn(body, f.name) ? { ...f, pasted: true } : f))
}

/** Au-delà, le lecteur n'affiche pas une image intégrée (`MAX_INLINE_IMAGE`, côté Rust) : le destinataire qui lit avec Thoda la verrait cassée. */
export const MAX_INLINE_IMAGE = 2 * 1024 * 1024

/** Image collée ramenée sous `max` : en JPEG sur fond blanc, réduite s'il le faut. Plus légère, ou animée (GIF), elle reste telle quelle. */
export async function fitImage(image: Blob, max = MAX_INLINE_IMAGE): Promise<Blob> {
  if (image.size <= max || image.type === 'image/gif') return image
  const bitmap = await createImageBitmap(image)
  let smallest = image
  let scale = 1
  try {
    for (let attempt = 0; attempt < 6; attempt++) {
      const canvas = document.createElement('canvas')
      canvas.width = Math.max(1, Math.round(bitmap.width * scale))
      canvas.height = Math.max(1, Math.round(bitmap.height * scale))
      const context = canvas.getContext('2d')
      if (!context) break
      context.fillStyle = '#fff'
      context.fillRect(0, 0, canvas.width, canvas.height)
      context.drawImage(bitmap, 0, 0, canvas.width, canvas.height)
      const blob = await new Promise<Blob | null>(resolve => canvas.toBlob(resolve, 'image/jpeg', 0.9))
      if (!blob) break
      if (blob.size < smallest.size) smallest = blob
      if (blob.size <= max) break
      scale *= Math.max(0.5, Math.sqrt(max / blob.size) * 0.95)
    }
  }
  finally {
    bitmap.close()
  }
  return smallest
}

let pending = 0
/** Nom provisoire de la place réservée à une image en cours de collage. */
export function pendingImage(): string {
  return `pasting-${++pending}`
}

/** Remplace l'image `from` (la place réservée) par `to`, où que la saisie l'ait déplacée. `at` : sa position, `delta` : la différence de longueur, pour garder le curseur. `null` si la place a été effacée. */
export function swapImage(body: string, from: string, alt: string, to: string): { body: string, at: number, delta: number } | null {
  const match = new RegExp(`!\\[[^\\]\\n]*\\]\\(cid:${escapeRegExp(from)}\\)`).exec(body)
    // Redimensionnée pendant le collage (éditeur visuel) : elle garde sa largeur.
    ?? new RegExp(`<img src="cid:${escapeRegExp(from)}" alt="[^"<>]*" width="([1-9][0-9]{0,3})">`).exec(body)
  if (!match) return null
  const tag = match[1] ? `<img src="cid:${to}" alt="${encodeAttribute(alt)}" width="${match[1]}">` : `![${alt}](cid:${to})`
  return { body: body.slice(0, match.index) + tag + body.slice(match.index + match[0].length), at: match.index, delta: tag.length - match[0].length }
}
