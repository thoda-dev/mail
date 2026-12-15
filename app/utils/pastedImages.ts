/** Images collées dans le texte d'un message : `![texte](cid:nom)`, où `nom` est celui de la pièce jointe qui l'accompagne. */

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')

/** Insère l'image à la place de la sélection (`start` à `end`), seule sur sa ligne. `cursor` : juste après elle. */
export function insertImage(body: string, start: number, end: number, alt: string, name: string): { body: string, cursor: number } {
  const before = body.slice(0, start)
  const after = body.slice(end)
  const tag = `${before === '' || before.endsWith('\n') ? '' : '\n'}![${alt}](cid:${name})${after.startsWith('\n') ? '' : '\n'}`
  return { body: before + tag + after, cursor: before.length + tag.length }
}

/** Le texte cite l'image `name` (`cid:name`), sous quelque forme Markdown que ce soit : titre, chevrons, référence. Au pire une mention qui n'affiche rien la fait partir en pièce jointe ; jamais une image affichée ne part sans son fichier. */
export function pastedIn(body: string, name: string): boolean {
  return new RegExp(`cid:${escapeRegExp(name)}(?![\\w.-])`).test(body)
}

/** Retire l'image `name` du texte, avec sa ligne si elle y était seule : écrite en ligne (destination entre chevrons et titre compris), à sa largeur (`<img src="cid:name" … width>`, avec le `\` qui la suit) ou par référence (`![texte][c]`, `![c][]`, `![c]`, avec sa définition `[c]: cid:name`). Un lien ou une simple mention reste : le fichier, toujours cité, reste joint. */
export function removeImage(body: string, name: string): string {
  const destination = `<?cid:${escapeRegExp(name)}>?(?:\\s+(?:"[^"\\n]*"|'[^'\\n]*'|\\([^)\\n]*\\)))?`
  const definition = `^ {0,3}\\[([^\\]\\n]+)\\]:[ \\t]*${destination}[ \\t]*(?:\\n|$)`
  const labels = [...body.matchAll(new RegExp(definition, 'gim'))].map(m => escapeRegExp(m[1]!))
  const forms = [
    `!\\[[^\\]\\n]*\\]\\(${destination}\\)`,
    // Avec le `\\` écrit pour elle en tête de paragraphe : un retour à la ligne qui n'a plus de raison d'être.
    `<img\\s+src="cid:${escapeRegExp(name)}"[^>\\n]*>(?:\\\\(?=\\n))?`,
    ...labels.flatMap(label => [`!\\[[^\\]\\n]*\\]\\[${label}\\]`, `!\\[${label}\\]\\[\\]`, `!\\[${label}\\](?![[(:])`]),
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

let pending = 0
/** Nom provisoire de la place réservée à une image en cours de collage. */
export function pendingImage(): string {
  return `pasting-${++pending}`
}

/** Remplace l'image `from` (la place réservée) par `to`, où que la saisie l'ait déplacée. `at` : sa position, `delta` : la différence de longueur, pour garder le curseur. `null` si la place a été effacée. */
export function swapImage(body: string, from: string, alt: string, to: string): { body: string, at: number, delta: number } | null {
  const match = new RegExp(`!\\[[^\\]\\n]*\\]\\(cid:${escapeRegExp(from)}\\)`).exec(body)
  if (!match) return null
  const tag = `![${alt}](cid:${to})`
  return { body: body.slice(0, match.index) + tag + body.slice(match.index + match[0].length), at: match.index, delta: tag.length - match[0].length }
}
