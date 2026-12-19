import type { QuoteKind } from '~/bindings'
import { t } from '~/i18n'

type Quote = { kind: QuoteKind, inThread: number }

/** Libellé de la pastille d'une citation : sa nature, et si le fil contient déjà ce qu'elle reprend. */
export function quoteLabel({ kind, inThread }: Quote) {
  if (kind === 'forward') return t(inThread ? 'reader.quote.forwardInThread' : 'reader.quote.forwardMissing')
  if (!inThread) return t('reader.quote.replyMissing')
  return t('reader.quote.replyInThread', { n: inThread }, inThread)
}

/** Un historique cité est replié, comme une signature. Seul un transfert absent du fil reste visible : c'est souvent tout le contenu du message. */
export function quoteOpenByDefault({ kind, inThread }: Quote) {
  return kind === 'forward' && inThread === 0
}

/** Citation chargée avec le compte à jour du fil relu : le contenu d'un message n'est pas rechargé quand le fil change, son résumé si. */
export function liveQuote<T extends Quote>(quote: T | null, inThread: number | null) {
  if (!quote) return null
  return inThread === null ? quote : { ...quote, inThread }
}
