import type { QuoteKind } from '~/bindings'

type Quote = { kind: QuoteKind, inThread: number }

/** Libellé de la pastille d'une citation : sa nature, et si le fil contient déjà ce qu'elle reprend. */
export function quoteLabel({ kind, inThread }: Quote) {
  if (kind === 'forward') return `Message transféré · ${inThread ? 'déjà dans le fil' : 'absent de ce fil'}`
  if (!inThread) return 'Historique cité · absent de ce fil'
  return `Historique cité · ${inThread} message${inThread > 1 ? 's' : ''} déjà dans le fil`
}

/** Une citation est repliée si le fil contient déjà ce qu'elle reprend ; un transfert ou un message absent du cache reste visible. */
export function quoteOpenByDefault({ inThread }: Quote) {
  return inThread === 0
}

/** Citation chargée avec le compte à jour du fil relu : le contenu d'un message n'est pas rechargé quand le fil change, son résumé si. */
export function liveQuote<T extends Quote>(quote: T | null, inThread: number | null) {
  if (!quote) return null
  return inThread === null ? quote : { ...quote, inThread }
}
