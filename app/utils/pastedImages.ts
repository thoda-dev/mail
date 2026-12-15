/** Images collées dans le texte d'un message : `![texte](cid:nom)`, où `nom` est celui de la pièce jointe qui l'accompagne. */

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')

/** Entités nommées qu'un nom de fichier peut contenir. */
const NAMED_ENTITIES: Record<string, string[]> = { '&': ['amp'], '.': ['period'], '_': ['lowbar'], ':': ['colon'], '/': ['sol'], '#': ['num'], '@': ['commat'] }

const hexPattern = (code: number) => [...code.toString(16)].map(d => (/[a-f]/.test(d) ? `[${d}${d.toUpperCase()}]` : d)).join('')

/** Le texte (`cid:nom`) tel que le message peut l'écrire : chaque caractère tel quel, en entité (`&#46;`, `&#x2E;`, `&period;`) ou, en Markdown (`markdown`), échappé s'il est une ponctuation (`image-1\.png`). */
const writtenPattern = (name: string, markdown = true) => [...name].map((c) => {
  const code = c.codePointAt(0)!
  const entities = [`&#0*${code};`, `&#[xX]0*${hexPattern(code)};`, ...(NAMED_ENTITIES[c] ?? []).map(n => `&${n};`)]
  return `(?:${markdown && /[!-/:-@[-`{-~]/.test(c) ? '\\\\?' : ''}${escapeRegExp(c)}|${entities.join('|')})`
}).join('')

/** Valeur d'un attribut HTML entre guillemets, sur une ligne. */
export const encodeAttribute = (value: string) => value.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/\s+/g, ' ')

/** Insère l'image à la place de la sélection (`start` à `end`), seule sur sa ligne. `cursor` : juste après elle. */
export function insertImage(body: string, start: number, end: number, alt: string, name: string): { body: string, cursor: number } {
  const before = body.slice(0, start)
  const after = body.slice(end)
  const tag = `${before === '' || before.endsWith('\n') ? '' : '\n'}![${alt}](cid:${name})${after.startsWith('\n') ? '' : '\n'}`
  return { body: before + tag + after, cursor: before.length + tag.length }
}

/** Le texte cite l'image `name` (`cid:name`), sous quelque forme Markdown que ce soit : titre, chevrons, référence, échappements, entités. Au pire une mention qui n'affiche rien la fait partir en pièce jointe ; jamais une image affichée ne part sans son fichier. */
export function pastedIn(body: string, name: string): boolean {
  const cited = new RegExp(`${writtenPattern(`cid:${name}`)}(?![\\w.-])`)
  return cited.test(body)
}

const width = (indent: string) => indent.replace(/\t/g, '    ').length

const LIST_ITEM = /^((?:[ \t]*(?:[-+*]|\d{1,9}[.)])[ \t]+)+)/

const BLOCK_TAGS = 'address|article|aside|base|basefont|blockquote|body|caption|center|col|colgroup|dd|details|dialog|dir|div|dl|dt|fieldset|figcaption|figure|footer|form|frame|frameset|h[1-6]|head|header|hr|html|iframe|legend|li|link|main|menu|menuitem|nav|noframes|ol|optgroup|option|p|param|search|section|summary|table|tbody|td|tfoot|th|thead|title|tr|track|ul'

/** Débuts de blocs HTML (CommonMark), avec leur fin : un motif, ou `null` pour la première ligne vide. */
const HTML_BLOCKS: [RegExp, RegExp | null][] = [
  [/^<(?:pre|script|style|textarea)(?:[\s>]|$)/i, /<\/(?:pre|script|style|textarea)>/i],
  [/^<!--/, /-->/],
  [/^<\?/, /\?>/],
  [/^<![A-Za-z]/, />/],
  [/^<!\[CDATA\[/, /\]\]>/],
  [new RegExp(`^</?(?:${BLOCK_TAGS})(?:[\\s>]|/>|$)`, 'i'), null],
]

/** Balise seule sur sa ligne : un bloc HTML, sauf au milieu d'un paragraphe. */
const LONE_TAG = /^(?:<[A-Za-z][A-Za-z0-9-]*(?:\s+[A-Za-z_:][\w.:-]*(?:\s*=\s*(?:[^"'=<>`\s]+|'[^']*'|"[^"]*"))?)*\s*\/?>|<\/[A-Za-z][A-Za-z0-9-]*\s*>)[ \t]*$/

/** Ligne qui interrompt un paragraphe : titre, règle ou soulignement, puce, bloc HTML, ou repère d'un bloc de code ou d'une citation (voir `masked`). */
const PARAGRAPH_BREAK = `[ \\t]*(?:#{1,6}(?:[ \\t]|$)|(?:[-*_][ \\t]*){3,}$|(?:=+|-+)[ \\t]*$|[-+*][ \\t]+\\S|1[.)][ \\t]+\\S|\uE000|${HTML_BLOCKS.map(([pattern]) => pattern.source.slice(1)).join('|')})`

/** Fin d'un lien ou d'une image en ligne (`](destination "titre")`), ou définition de référence : leurs accents graves ne sont pas du code. */
const LINK_TARGET = `(?<=\\[[^[\\]\\n]*)\\]\\([ \\t]*(?:<[^<>\\n]*>|[^\\s()<]*(?:\\([^\\s()]*\\)[^\\s()]*)*)(?:\\s+(?:"(?:[^"\\\\]|\\\\.)*"|'(?:[^'\\\\]|\\\\.)*'|\\((?:[^()\\\\]|\\\\.)*\\)))?[ \\t]*\\)|^ {0,3}\\[[^\\]\\n]+\\]:[^\\n]*`

/** Code dans une ligne : ouvert par des accents graves qu'un antislash n'échappe pas, refermé dans le même paragraphe. Une destination ou un titre (`LINK_TARGET`) qui commence avant lui l'emporte : il reste tel quel. */
const INLINE_CODE = new RegExp(`${LINK_TARGET}|(?<!(?<!\\\\)(?:\\\\\\\\)*\\\\)(\`+)(?!\`)(?:(?!\\n(?:[ \\t]*\\n|${PARAGRAPH_BREAK}))[\\s\\S])*?(?<!\`)\\1(?!\`)`, 'gim')

/** Plages des blocs de code (```, ~~~) de `body`, dans une liste comme ailleurs : refermés par le même caractère seul sur sa ligne, au moins autant qu'à l'ouverture et pas plus de trois espaces plus loin, par la fin de l'élément de liste qui les contient, ou par la fin du texte. Ceux d'un bloc HTML n'en sont pas. */
function fences(body: string): [number, number][] {
  const ranges: [number, number][] = []
  let open: { char: string, length: number, indent: number, start: number, container: number } | null = null
  let html: { end: RegExp | null, container: number } | null = null
  // Retrait du contenu de l'élément de liste en cours, 0 hors liste.
  let list = 0
  let paragraph = false
  let at = 0
  let previousEnd = 0
  for (const line of body.split('\n')) {
    const blank = line.trim() === ''
    const lead = width(/^[ \t]*/.exec(line)![0])
    const item = LIST_ITEM.exec(line)
    if (open && !blank && lead < open.container) {
      // Sortie de l'élément de liste (nouvel élément ou fin de liste) : le bloc s'arrête à la ligne précédente.
      ranges.push([open.start, previousEnd])
      open = null
      list = 0
    }
    if (html && !blank && lead < html.container) {
      html = null
      list = 0
    }
    if (html) {
      if (html.end ? html.end.test(line) : blank) html = null
      paragraph = false
    }
    else if (open) {
      const close = /^([ \t]*)(`+|~+)[ \t]*$/.exec(line)
      if (close && close[2]![0] === open.char && close[2]!.length >= open.length && width(close[1]!) <= open.indent + 3) {
        ranges.push([open.start, at + line.length])
        open = null
      }
    }
    else {
      if (item) list = width(item[1]!)
      else if (!blank && lead < list) list = 0
      const start = /^((?:[ \t]*(?:[-+*]|\d{1,9}[.)])[ \t]+)*)([ \t]*)/.exec(line)!
      const indent = width(start[1]! + start[2]!)
      const rest = line.slice(start[0].length)
      // Après des puces de liste (`- `, `1. `), dans un élément de liste, ou en retrait de trois espaces au plus.
      const block = Boolean(start[1]) || indent <= 3 || (list > 0 && indent - list <= 3)
      const fence = block ? /^(`{3,}(?!.*`)|~{3,})/.exec(rest) : null
      const lone: [RegExp, null] | undefined = !(paragraph && !item) && LONE_TAG.test(rest) ? [LONE_TAG, null] : undefined
      const tag: [RegExp, RegExp | null] | undefined = block && !fence ? HTML_BLOCKS.find(([pattern]) => pattern.test(rest)) ?? lone : undefined
      if (fence) {
        open = { char: fence[1]![0]!, length: fence[1]!.length, indent, start: at, container: list }
      }
      else if (tag) {
        const [pattern, end] = tag
        // Une fin sur la ligne d'ouverture referme le bloc aussitôt.
        if (!(end && end.test(rest.slice(pattern.exec(rest)![0].length)))) html = { end, container: list }
      }
      paragraph = !blank && !fence && !tag
    }
    previousEnd = at + line.length
    at += line.length + 1
  }
  if (open) ranges.push([open.start, body.length])
  return ranges
}

/** Le texte sans ce que le message montre tel qu'écrit (blocs de code, citations, code dans une ligne), remplacé par des repères : `restore` le remet. */
function masked(body: string): { text: string, restore: (text: string) => string } {
  const kept: string[] = []
  const hide = (part: string) => `\uE000${kept.push(part) - 1}\uE000`
  const code = fences(body).reduceRight((text, [start, end]) => text.slice(0, start) + hide(body.slice(start, end)) + text.slice(end), body)
  const quoted = code.replace(/^ {0,3}>[^\n]*/gm, hide)
  // Identifiants de référence (définition, `][c]`, `![c]`, `![c][]`) : leurs accents graves en font partie, l'image et sa définition s'y reconnaissent.
  const labels = [...quoted.matchAll(/^( {0,3}\[)[^[\]\n]*\]:|(\]\[)[^[\]\n]*\]|(!\[)[^[\]\n]*\](?!\(|\[(?!\]))/gm)]
    .map((m) => {
      const open = (m[1] ?? m[2] ?? m[3])!.length
      return [m.index + open, m.index + m[0].indexOf(']', open)] as const
    })
  const text = quoted
    .replace(INLINE_CODE, (span: string, ticks: string | undefined, at: number) =>
      !ticks || labels.some(([start, end]) => start <= at && at + span.length <= end) ? span : hide(span))
  // Un repère peut en contenir un autre (citation dans du code) : chacun est remis à son tour.
  const restore = (masked: string): string => masked.replace(/\uE000(\d+)\uE000/g, (_, i: string) => restore(kept[Number(i)]!))
  return { text, restore }
}

/** Retire l'image `name` du texte, avec sa ligne si elle y était seule : écrite en ligne (destination entre chevrons et titre compris), à sa largeur (`<img src="cid:name" … width>`, avec le `\` qui la suit) ou par référence (`![texte][c]`, `![c][]`, `![c]`, avec sa définition `[c]: cid:name`). Un lien, une simple mention, du code ou une citation restent : le fichier, toujours cité, reste joint. */
export function removeImage(source: string, name: string): string {
  const { text: body, restore } = masked(source)
  const destination = `<?${writtenPattern(`cid:${name}`)}>?(?:\\s+(?:"(?:[^"\\\\\\n]|\\\\.)*"|'(?:[^'\\\\\\n]|\\\\.)*'|\\((?:[^)\\\\\\n]|\\\\.)*\\)))?`
  // Texte de l'image, ses `]` échappés compris.
  const shown = `!\\[(?:[^\\]\\\\\\n]|\\\\.)*\\]`
  const definition = `^ {0,3}\\[([^\\]\\n]+)\\]:[ \\t]*${destination}[ \\t]*(?:\\n|$)`
  const labels = [...body.matchAll(new RegExp(definition, 'gim'))].map(m => escapeRegExp(m[1]!))
  const forms = [
    `${shown}\\(${destination}\\)`,
    // Avec le `\\` écrit pour elle en tête de paragraphe : un retour à la ligne qui n'a plus de raison d'être.
    `<img\\s+src="${writtenPattern(`cid:${name}`, false)}"[^>\\n]*>(?:\\\\(?=\\n))?`,
    ...labels.flatMap(label => [`${shown}\\[${label}\\]`, `!\\[${label}\\]\\[\\]`, `!\\[${label}\\](?![[(:])`]),
  ]
  let text = body
  for (const tag of forms) text = text.replace(new RegExp(`^${tag}\\n`, 'gim'), '').replace(new RegExp(tag, 'gi'), '')
  // Une définition qu'un lien utilise encore reste : le fichier, toujours cité, reste joint.
  return restore(text.replace(new RegExp(definition, 'gim'), (line: string, label: string) => {
    const l = escapeRegExp(label)
    return new RegExp(`\\[[^\\]\\n]*\\]\\[${l}\\]|\\[${l}\\]\\[\\]|\\[${l}\\](?![[(:])`, 'i').test(text) ? line : ''
  }))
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
