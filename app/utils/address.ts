import type { Address_Serialize } from '~/bindings'

/** Adresse telle qu'on la saisit : « Julien <julien@exemple.fr> », entre guillemets si le nom contient une virgule. */
export function formatAddress(address: Address_Serialize): string {
  const name = address.name?.trim()
  if (!name) return address.email
  return /[,;<>"]/.test(name) ? `"${name.replaceAll('"', '')}" <${address.email}>` : `${name} <${address.email}>`
}

/** Nom court d'un destinataire, pour le résumé d'une réponse. */
export function shortName(address: Address_Serialize): string {
  return address.name?.trim() || address.email
}

/** Plausible comme adresse : de quoi signaler une faute de frappe avant l'envoi, le backend vérifiant à nouveau. */
export function looksLikeAddress(input: string): boolean {
  const email = input.match(/<([^<>]*)>\s*$/)?.[1] ?? input
  return /^[^\s@<>,;]+@[^\s@<>,;]+\.[^\s@<>,;.]+$/.test(email.trim())
}

/** Adresse seule d'une saisie, en minuscules : « Julien <Julien@exemple.fr> » donne « julien@exemple.fr ». */
export function emailOf(input: string): string {
  return (input.match(/<([^<>]*)>\s*$/)?.[1] ?? input).trim().toLowerCase()
}

/** Positions des virgules et points-virgules qui séparent des adresses : hors guillemets et hors chevrons. */
function separators(text: string): number[] {
  const out: number[] = []
  let quoted = false
  let angle = false
  for (let i = 0; i < text.length; i++) {
    const c = text[i]
    if (c === '"') quoted = !quoted
    else if (!quoted && c === '<') angle = true
    else if (!quoted && c === '>') angle = false
    else if (!quoted && !angle && (c === ',' || c === ';')) out.push(i)
  }
  return out
}

/** Destinataires d'une saisie ou d'un collage : « "Martin, Marie" <marie@exemple.fr>, julien@exemple.fr » en donne deux. */
export function splitAddresses(text: string): string[] {
  const parts: string[] = []
  let from = 0
  for (const at of [...separators(text), text.length]) {
    const part = text.slice(from, at).trim()
    if (part) parts.push(part)
    from = at + 1
  }
  return parts
}

/** La saisie se termine par un séparateur d'adresses (et non par une virgule dans un nom entre guillemets). */
export function endsWithSeparator(text: string): boolean {
  return separators(text).at(-1) === text.length - 1
}
