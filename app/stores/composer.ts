import { ref, watch } from 'vue'
import { defineStore } from 'pinia'
import { commands } from '~/bindings'
import type { PickedFile } from '~/bindings'
import { formatAddress } from '~/utils/address'
import { useMailStore } from './mail'

/** Message en cours de rédaction. Les adresses sont telles que saisies, le corps en Markdown. */
export type ComposeDraft = {
  accountId: number | null
  /** Adresse d'envoi choisie parmi celles du compte ; `null` : sa principale. */
  from: string | null
  to: string[]
  cc: string[]
  bcc: string[]
  subject: string
  body: string
  /** Message auquel on répond. */
  replyTo: number | null
  /** Son `Message-ID` : `replyTo` est revérifié avec, l'identifiant SQLite pouvant désigner un autre message après une suppression. */
  replyToHeader: string | null
  /** Destinataires de la réponse connus (chargés à la première saisie). */
  ready: boolean
  /** Réponse : messages de son fil, vus à son dernier affichage. Elle est retrouvée par leur `Message-ID`, pas par l'identifiant SQLite du fil. */
  thread: { id: number, messageId: string }[]
  attachments: PickedFile[]
}

/** Au-delà, la plupart des serveurs refusent le message. */
export const MAX_ATTACHMENTS = 25 * 1024 * 1024

export function emptyDraft(accountId: number | null): ComposeDraft {
  return { accountId, from: null, to: [], cc: [], bcc: [], subject: '', body: '', replyTo: null, replyToHeader: null, ready: true, attachments: [], thread: [] }
}

/** Ce que le backend reçoit d'un brouillon, copié : il ne bouge plus pendant l'envoi. */
function toSend(draft: ComposeDraft, accountId: number) {
  return {
    accountId,
    from: draft.from,
    to: [...draft.to],
    cc: [...draft.cc],
    bcc: [...draft.bcc],
    subject: draft.subject,
    body: draft.body,
    replyTo: draft.replyTo,
    replyToHeader: draft.replyToHeader,
    attachments: draft.attachments.map(a => a.path),
  }
}

/** Fil tel que la rédaction le voit : son compte et ses messages, avec leur `Message-ID`. */
export type ReplyThread = { accountId: number, messages: { id: number, messageId: string }[] }

/** Rédaction : la réponse de chaque fil et le nouveau message. Les brouillons restent en mémoire tant que l'appli est ouverte. */
export const useComposerStore = defineStore('composer', () => {
  const mail = useMailStore()
  /** Le drawer montre le nouveau message plutôt qu'un fil. */
  const composingNew = ref(false)
  const fresh = ref<ComposeDraft | null>(null)
  /** Réponses en cours, rangées sous le compte et le `Message-ID` d'un message de leur fil : deux identités stables, contrairement aux identifiants SQLite des fils, réattribués après une suppression ou une fusion. */
  const replies = ref<Record<string, ComposeDraft>>({})
  const sending = ref(false)
  /** Augmente à chaque demande de répondre (touche `r`) : la zone de réponse prend le focus. */
  const replyRequests = ref(0)

  function openNew() {
    if (!fresh.value || !mail.accounts.some(a => a.id === fresh.value?.accountId)) {
      fresh.value = emptyDraft(mail.selectedAccounts[0]?.id ?? mail.accounts[0]?.id ?? null)
    }
    composingNew.value = true
  }

  function closeNew() {
    composingNew.value = false
  }

  function discardNew() {
    fresh.value = null
    composingNew.value = false
  }

  function accountKey(accountId: number): string | null {
    const account = mail.accounts.find(a => a.id === accountId)
    return account ? `${account.kind}:${account.email}` : null
  }

  /**
   * Clé de la réponse en cours dans ce fil : celle dont un message est dans le fil, sinon une nouvelle. Une réponse suit ainsi ses messages dans un fil réuni à un autre, affiché ou non, survit à la suppression de l'un d'eux, et un fil qui reprend l'identifiant SQLite d'un autre ne la retrouve pas. Des réponses réunies par une fusion sont mises bout à bout.
   */
  function reply(thread: ReplyThread): string | null {
    const account = accountKey(thread.accountId)
    const last = thread.messages.at(-1)
    if (!account || !last) return null
    const headers = new Set(thread.messages.map(m => m.messageId))
    const prefix = `${account}\n`
    const found = Object.keys(replies.value).filter(k => k.startsWith(prefix) && replies.value[k]!.thread.some(m => headers.has(m.messageId)))
    const key = found[0] ?? `${prefix}${last.messageId}`
    if (found.length > 1) {
      const drafts = found.map(k => replies.value[k]!)
      const kept = replies.value[key]!
      kept.body = drafts.map(d => d.body.trim()).filter(Boolean).join('\n\n')
      for (const d of drafts) {
        kept.attachments.push(...d.attachments.filter(a => !kept.attachments.some(k => k.path === a.path)))
      }
      replies.value = Object.fromEntries(Object.entries(replies.value).filter(([k]) => k === key || !found.includes(k)))
    }
    replies.value[key] ??= { ...emptyDraft(thread.accountId), ready: false }
    const draft = replies.value[key]
    draft.accountId = thread.accountId
    draft.thread = thread.messages.map(m => ({ id: m.id, messageId: m.messageId }))
    // Le message auquel on répond est retrouvé par son Message-ID ; disparu, les destinataires sont à préparer de nouveau.
    if (draft.ready && draft.replyToHeader !== null) {
      const target = thread.messages.find(m => m.messageId === draft.replyToHeader)
      if (target) {
        draft.replyTo = target.id
      }
      else {
        draft.ready = false
        draft.replyTo = null
        draft.replyToHeader = null
      }
    }
    return key
  }

  /** Brouillons dont les destinataires sont en cours de chargement. */
  const preparing = new Set<ComposeDraft>()

  /** Destinataires et objet de la réponse au message `message`, chargés une fois par brouillon : ce que l'utilisateur a saisi depuis reste. */
  async function prepareReply(key: string, message: { id: number, messageId: string }) {
    const draft = replies.value[key]
    if (!draft || draft.ready || preparing.has(draft)) return
    preparing.add(draft)
    let prepared
    try {
      prepared = await commands.replyDraft(message.id)
    }
    finally {
      preparing.delete(draft)
    }
    const current = replies.value[key]
    if (!current || current !== draft || current.ready) return
    // Le fil a pu changer pendant la préparation : le message doit y être encore, sous le même identifiant, sans quoi la réponse obtenue serait celle d'un autre message.
    const still = current.thread.find(m => m.messageId === message.messageId)
    if (still?.id !== message.id) return
    Object.assign(current, {
      accountId: prepared.accountId,
      from: prepared.from,
      to: prepared.to.map(formatAddress),
      cc: prepared.cc.map(formatAddress),
      subject: prepared.subject,
      replyTo: message.id,
      replyToHeader: message.messageId,
      ready: true,
    })
  }

  /** Ajoute les fichiers choisis dans le sélecteur, sans doublon. */
  async function attach(draft: ComposeDraft) {
    const picked = await commands.pickAttachments()
    for (const file of picked) {
      if (!draft.attachments.some(a => a.path === file.path)) draft.attachments.push(file)
    }
  }

  /** Envoie le brouillon. Il disparaît une fois parti, sauf s'il a changé pendant l'envoi : ce qui n'est pas parti reste. En cas d'échec, il reste tel quel et l'erreur remonte. */
  /** Envoie le brouillon. Renvoie ce qu'il faut signaler malgré l'envoi réussi (copie non rangée dans Envoyés…). */
  async function send(draft: ComposeDraft): Promise<string | null> {
    const accountId = draft.accountId
    if (sending.value || accountId === null) return null
    sending.value = true
    const payload = toSend(draft, accountId)
    const sent = JSON.stringify(payload)
    try {
      const warning = await commands.sendMessage(payload)
      if (JSON.stringify(toSend(draft, accountId)) !== sent) return warning
      if (draft === fresh.value) discardNew()
      // La réponse partie laisse place à une nouvelle, vide.
      for (const [key, d] of Object.entries(replies.value)) {
        if (d === draft) replies.value[key] = { ...emptyDraft(accountId), ready: false, thread: draft.thread }
      }
      return warning
    }
    finally {
      sending.value = false
    }
  }

  // Les identifiants SQLite se réutilisent : un compte retiré emporte ses brouillons, avant qu'un autre compte reprenne son identifiant et ses fils.
  let identities = new Map<number, string>()
  watch(() => mail.accounts, (accounts) => {
    const current = new Map(accounts.map(a => [a.id, `${a.kind}:${a.email}`]))
    const gone = (id: number | null) => id !== null && identities.has(id) && identities.get(id) !== current.get(id)
    replies.value = Object.fromEntries(Object.entries(replies.value).filter(([, draft]) => !gone(draft.accountId)))
    if (fresh.value && gone(fresh.value.accountId)) discardNew()
    identities = current
  }, { immediate: true })

  // Une adresse d'envoi retirée du compte n'est plus acceptée à l'envoi : ses brouillons repartent de la principale.
  watch(() => mail.addresses, (addresses) => {
    const known = new Set(addresses.map(a => `${a.accountId}|${a.email.toLowerCase()}`))
    for (const draft of [fresh.value, ...Object.values(replies.value)]) {
      if (draft?.from && !known.has(`${draft.accountId}|${draft.from.toLowerCase()}`)) draft.from = null
    }
  })

  return { composingNew, fresh, replies, sending, replyRequests, openNew, closeNew, discardNew, reply, prepareReply, attach, send }
})
