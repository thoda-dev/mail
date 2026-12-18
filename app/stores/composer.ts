import { ref, watch } from 'vue'
import { defineStore } from 'pinia'
import { commands } from '~/bindings'
import type { PickedFile, ResumedDraft_Serialize, ThreadDraft } from '~/bindings'
import { formatAddress } from '~/utils/address'
import { formatSize } from '~/utils/attachment'
import { MAX_INLINE_IMAGE, fitImage, keptAttachments, markPasted, pastedIn, removeImage, swapImage, toBase64 } from '~/utils/pastedImages'
import { t } from '~/i18n'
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
  /** `pasted` : image collée dans le texte, qui ne part que si le texte l'affiche. */
  attachments: DraftFile[]
  /** Images en cours de collage : l'envoi attend qu'elles soient prêtes. */
  pasting: number
  /** Contenus repris du serveur à la place du précédent : l'éditeur repart à chaque fois, sans l'historique d'annulation de l'ancien texte. */
  loads: number
  /** Brouillon rangé sur le serveur (son `Message-ID`) : remplacé à chaque enregistrement, retiré à l'envoi. */
  draftId: string | null
  /** Compte où ce brouillon est rangé : changer de compte d'envoi l'y laisse jusqu'au prochain enregistrement. */
  draftAccount: number | null
  /** Dernier enregistrement réussi sur le serveur (ms). */
  savedAt: number | null
  saveError: string | null
}

/** Début du message d'une copie restée sur le serveur (compte quitté, réponse fusionnée). */
const leftBehindMessage = () => t('composer.store.leftBehind')
/** Le message d'erreur a pu être écrit dans l'autre langue avant un changement de langue : son début se reconnaît dans les deux. */
function isLeftBehindMessage(message: string | null): boolean {
  return message !== null && (['fr', 'en'] as const).some(locale => message.startsWith(t('composer.store.leftBehind', {}, { locale })))
}
/** Brouillon envoyé ou abandonné dont la copie est encore listée. */
const alreadyGoneMessage = () => t('composer.store.alreadyGone')
/** Copie d'un brouillon parti, retirée en le rouvrant. */
const copyRemovedMessage = () => t('composer.store.copyRemoved')
/** Brouillon passé sur un compte qui ne garde pas de brouillons. */
const notKeptMessage = () => t('composer.store.notKept')

/** Au-delà, la plupart des serveurs refusent le message. */
export const MAX_ATTACHMENTS = 25 * 1024 * 1024

/** Pièce jointe d'un brouillon. */
export type DraftFile = PickedFile & { pasted?: boolean }

export function emptyDraft(accountId: number | null): ComposeDraft {
  return { accountId, from: null, to: [], cc: [], bcc: [], subject: '', body: '', replyTo: null, replyToHeader: null, ready: true, attachments: [], pasting: 0, loads: 0, thread: [], draftId: null, draftAccount: null, savedAt: null, saveError: null }
}

/** Brouillon relu sur le serveur, en rédaction. */
function fromResumed(d: ResumedDraft_Serialize): ComposeDraft {
  return { ...emptyDraft(d.accountId), from: d.from, to: d.to, cc: d.cc, bcc: d.bcc, subject: d.subject, body: d.body, replyTo: d.replyTo, replyToHeader: d.replyToHeader, attachments: markPasted(d.body, d.attachments), draftId: d.draftId, draftAccount: d.accountId }
}

/** Quelque chose mérite d'être gardé. */
function hasContent(d: ComposeDraft): boolean {
  return d.body.trim() !== '' || d.subject.trim() !== '' || d.to.length + d.cc.length + d.bcc.length > 0 || keptAttachments(d.body, d.attachments).length > 0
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
    attachments: keptAttachments(draft.body, draft.attachments).map(a => a.path),
    draftId: draft.draftId,
  }
}

/** Contenu d'un brouillon, pour savoir s'il a changé depuis son dernier enregistrement. */
function contentOf(draft: ComposeDraft, accountId: number): string {
  return JSON.stringify({ ...toSend(draft, accountId), draftId: undefined })
}

/** Fil tel que la rédaction le voit : son compte et ses messages, avec leur `Message-ID`. */
export type ReplyThread = { accountId: number, messages: { id: number, messageId: string }[] }

/** Rédaction : la réponse de chaque fil et le nouveau message. Les brouillons se rangent aussi sur le serveur ([`saveDraft`]), d'où ils se reprennent. */
/** Avertissement avant de quitter ou de redémarrer avec `count` brouillons qui n'ont pas pu être rangés. */
export function unsavedWarning(count: number): string {
  return t('composer.store.unsaved', { n: count }, count)
}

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
    resumes++
    composingNew.value = true
  }

  function closeNew() {
    // Une reprise de brouillon encore en lecture ne doit pas rouvrir la rédaction ensuite.
    resumes++
    composingNew.value = false
  }

  /** Nouveau message abandonné : retiré d'ici et du serveur. Une reprise de brouillon encore en lecture ne rouvre pas la rédaction ensuite. */
  async function discardNew() {
    const draft = fresh.value
    resumes++
    dropNew()
    if (draft) await discard(draft)
  }

  /** Retiré d'ici seulement : parti, ou son compte n'existe plus. */
  function dropNew() {
    if (fresh.value) finished.add(fresh.value)
    fresh.value = null
    composingNew.value = false
  }

  /** Réponse abandonnée : la zone de réponse se vide, son brouillon quitte le serveur. */
  async function discardReply(key: string) {
    const draft = replies.value[key]
    if (!draft) return
    replies.value[key] = { ...emptyDraft(draft.accountId), ready: false, thread: draft.thread }
    await discard(draft)
  }

  /** Retire le brouillon du serveur, avec ses copies restées sur les comptes quittés : une copie qui y reste se signale par une erreur. */
  async function discard(draft: ComposeDraft) {
    finished.add(draft)
    await inFlight.get(draft)
    try {
      if (draft.draftId && draft.draftAccount !== null) {
        // Noté parti seulement une fois retiré : sinon, toujours dans la liste, il doit pouvoir être repris.
        await commands.discardDraft(draft.draftAccount, draft.draftId)
        goneDrafts.add(draft.draftId)
      }
    }
    finally {
      leaveUncertain(draft)
      await retireLeftBehind(draft)
    }
    const left = leftWarning(draft)
    orphan(draft)
    if (left) throw new Error(left)
  }

  /** Brouillons envoyés ou abandonnés : le cache peut les montrer encore un moment, ils ne sont pas repris. */
  const goneDrafts = new Set<string>()
  /** Copies de brouillons envoyés ou abandonnés restées sur le serveur, faute d'avoir pu les retirer (identifiant → compte) : la rouvrir réessaie. */
  const orphans = new Map<string, number>()

  /** Le brouillon est parti : ses copies encore sur le serveur ne se reprennent plus, et se retirent quand on les rouvre. */
  function orphan(draft: ComposeDraft) {
    for (const copy of leftBehind.get(draft) ?? []) {
      orphans.set(copy.id, copy.account)
      goneDrafts.add(copy.id)
    }
    leftBehind.delete(draft)
  }

  /** Brouillon parti, rouvert depuis la liste : sa copie restée sur le serveur est retirée au lieu d'être reprise. Rejette toujours, avec ce qu'il en est. */
  async function refuseGone(id: string): Promise<never> {
    const account = orphans.get(id)
    if (account === undefined) throw new Error(alreadyGoneMessage())
    try {
      await commands.discardDraft(account, id)
    }
    catch (e) {
      throw new Error(t('composer.store.alreadyGoneFailed', { error: String(e) }), { cause: e })
    }
    orphans.delete(id)
    throw new Error(copyRemovedMessage())
  }

  /** Contenu du dernier enregistrement de chaque brouillon. */
  const lastSaved = new WeakMap<ComposeDraft, string>()
  /** Enregistrement en cours de chaque brouillon : le suivant l'attend, pour reprendre son identifiant. */
  const inFlight = new WeakMap<ComposeDraft, Promise<void>>()
  /** Envoyés ou abandonnés : un enregistrement en retard ne doit pas les remettre sur le serveur. */
  const finished = new WeakSet<ComposeDraft>()

  /** Range le brouillon sur le serveur s'il a changé depuis son dernier enregistrement. Un échec reste noté sur le brouillon ; le suivant réessaie. */
  function saveDraft(draft: ComposeDraft): Promise<void> {
    if (finished.has(draft) || sendingDrafts.has(draft)) return Promise.resolve()
    // Un collage en cours : sans l'attendre, le serveur garderait sa place réservée, sans l'image.
    const next = (inFlight.get(draft) ?? Promise.resolve()).then(() => pastesDone(draft)).then(() => persist(draft))
    inFlight.set(draft, next)
    void next.finally(() => {
      if (inFlight.get(draft) === next) inFlight.delete(draft)
    })
    return next
  }

  async function persist(draft: ComposeDraft) {
    const accountId = draft.accountId
    // Une réponse sans ses destinataires partirait comme un nouveau message.
    if (accountId === null || !draft.ready || finished.has(draft)) return
    const uncertain = uncertainCopies.get(draft)
    if (uncertain && uncertain.account !== accountId) {
      // Compte de nouveau changé : la copie peut-être rangée sur celui quitté est à retirer.
      leaveBehind(draft, uncertain)
      uncertainCopies.delete(draft)
    }
    if (!draft.draftId && !written(draft)) return
    const content = contentOf(draft, accountId)
    // Rangé sur un autre compte (compte d'envoi changé) : un nouveau brouillon ici, l'ancien retiré de là-bas.
    const moved = draft.draftId !== null && draft.draftAccount !== null && draft.draftAccount !== accountId
      ? { account: draft.draftAccount, id: draft.draftId }
      : null
    // Le contenu comprend le compte : en changer suffit à réenregistrer. Revenu à la version déjà sur le serveur, un échec d'entre-temps (sur un autre compte) n'est plus à signaler, et les copies restées se retirent.
    if (lastSaved.get(draft) === content) {
      if (keptOnServer(draft)) {
        await retireLeftBehind(draft)
        draft.saveError = leftWarning(draft)
      }
      return
    }
    try {
      const saved = await commands.saveDraft({ ...toSend(draft, accountId), draftId: moved ? uncertainCopies.get(draft)?.id ?? null : draft.draftId })
      const id = saved.draftId
      if (moved && saved.failure) {
        // La copie a pu être rangée ici : son identifiant sert au prochain essai, qui la remplace. L'ancienne reste là-bas d'ici là.
        if (id) uncertainCopies.set(draft, { account: accountId, id })
        draft.saveError = saved.failure
        return
      }
      uncertainCopies.delete(draft)
      if (moved && !id) {
        // Le nouveau compte ne garde pas de brouillons (démonstration) : la copie reste sur l'ancien, seule à survivre à un redémarrage. La version courante n'est rangée nulle part.
        draft.savedAt = null
        draft.saveError = leftWarning(draft) ?? notKeptMessage()
        lastSaved.set(draft, content)
        return
      }
      // Sans identifiant, le compte ne garde pas de brouillons sur le serveur (démonstration) : rien à signaler.
      draft.draftId = id ?? draft.draftId
      draft.draftAccount = draft.draftId ? accountId : null
      if (saved.failure) {
        // La copie a pu être rangée : l'identifiant est gardé, et le prochain essai la remplace. La version confirmée avant n'est peut-être plus celle du serveur : le prochain essai a lieu même pour revenir à elle.
        draft.saveError = saved.failure
        lastSaved.delete(draft)
        return
      }
      if (id) draft.savedAt = Date.now()
      draft.saveError = leftWarning(draft)
      lastSaved.set(draft, content)
    }
    catch (e) {
      draft.saveError = String(e)
      return
    }
    if (moved) leaveBehind(draft, moved)
    // Les autres copies (compte quitté, réponse fusionnée) ne se retirent qu'une fois la version courante rangée : jusque-là, elles gardent ce qu'elle reprend.
    await retireLeftBehind(draft)
  }

  /** Réponse fusionnée dans `kept` : ses copies sur le serveur, celle de son enregistrement en cours comprise, sont retirées avec `kept` (envoi, abandon), ou une fois la réponse fusionnée rangée sur le serveur. */
  function absorb(kept: ComposeDraft, absorbed: ComposeDraft) {
    finished.add(absorbed)
    const transfer = (inFlight.get(absorbed) ?? Promise.resolve()).catch(() => {}).then(() => {
      if (absorbed.draftId && absorbed.draftAccount !== null) leaveBehind(kept, { account: absorbed.draftAccount, id: absorbed.draftId })
      leaveUncertain(absorbed)
      for (const copy of leftBehind.get(absorbed) ?? []) leaveBehind(kept, copy)
    })
    // Ce qui attend `kept` (enregistrement, envoi, abandon) attend aussi le transfert.
    const next = Promise.all([inFlight.get(kept), transfer]).then(() => {})
    inFlight.set(kept, next)
    void next.finally(() => {
      if (inFlight.get(kept) === next) inFlight.delete(kept)
    })
  }

  /** Copie d'un enregistrement au résultat incertain sur un autre compte que celle du brouillon : peut-être rangée, jamais confirmée. */
  const uncertainCopies = new WeakMap<ComposeDraft, { account: number, id: string }>()

  function leaveBehind(draft: ComposeDraft, copy: { account: number, id: string }) {
    leftBehind.set(draft, [...(leftBehind.get(draft) ?? []), copy])
  }

  /** Le brouillon part (envoyé ou abandonné) : sa copie incertaine est à retirer avec les autres. */
  function leaveUncertain(draft: ComposeDraft) {
    const uncertain = uncertainCopies.get(draft)
    if (uncertain) leaveBehind(draft, uncertain)
    uncertainCopies.delete(draft)
  }

  /** Copies à retirer du serveur (compte quitté, réponse fusionnée), retirées une fois la version courante rangée : réessayées à chaque enregistrement, contenu changé ou non. */
  const leftBehind = new WeakMap<ComposeDraft, { account: number, id: string }[]>()
  /** Dernier échec du retrait de ces copies. */
  const leftErrors = new WeakMap<ComposeDraft, string>()

  /** L'avertissement des copies restées, tant qu'il en reste : un enregistrement réussi ne l'efface pas. */
  function leftWarning(draft: ComposeDraft): string | null {
    return leftBehind.get(draft)?.length ? leftErrors.get(draft) ?? leftBehindMessage() : null
  }

  async function retireLeftBehind(draft: ComposeDraft) {
    const left = leftBehind.get(draft) ?? []
    if (!left.length) return
    const failed: { account: number, id: string }[] = []
    let error: unknown = null
    for (const copy of left) {
      try {
        await commands.discardDraft(copy.account, copy.id)
        goneDrafts.add(copy.id)
      }
      catch (e) {
        failed.push(copy)
        error = e
      }
    }
    leftBehind.set(draft, [...failed, ...(leftBehind.get(draft) ?? []).filter(c => !left.includes(c))])
    if (failed.length) leftErrors.set(draft, t('composer.store.leftBehindFailed', { error: String(error) }))
    const warning = leftWarning(draft)
    if (warning) draft.saveError = warning
    else if (isLeftBehindMessage(draft.saveError)) draft.saveError = null
  }

  /** Rangé partout, flush compris : à la fermeture de l'appli, ce qui attend encore son enregistrement automatique. Renvoie le nombre de brouillons qui n'ont pas pu être rangés. */
  async function flushDrafts(): Promise<number> {
    const drafts = [fresh.value, ...Object.values(replies.value)].filter((d): d is ComposeDraft => d !== null)
    await Promise.all(drafts.map(async (d) => {
      await pastesDone(d)
      await saveDraft(d)
    }))
    // Ceux qui n'ont pas pu l'être : leur version courante n'est pas sur le serveur.
    return drafts.filter(d => d.saveError !== null && !keptOnServer(d)).length
  }

  /** Quelque chose a été écrit, au-delà de ce que la réponse a préparé d'office. */
  function written(draft: ComposeDraft): boolean {
    if (draft.body.trim() !== '' || keptAttachments(draft.body, draft.attachments).length > 0 || draft.bcc.length > 0) return true
    return hasContent(draft) && preparedFields.get(draft) !== preparedOf(draft)
  }

  /** Le brouillon est sur le serveur tel qu'il est ici : le remplacer ne perd rien. */
  function keptOnServer(draft: ComposeDraft): boolean {
    return draft.draftId !== null && draft.accountId !== null && draft.draftAccount === draft.accountId && lastSaved.get(draft) === contentOf(draft, draft.accountId)
  }

  /** Collages en cours, par brouillon : un enregistrement avant de le quitter (fermeture, autre brouillon) les attend, sinon il ne garderait que la place réservée. */
  const pastes = new WeakMap<ComposeDraft, Set<Promise<unknown>>>()
  function pendingPastes(draft: ComposeDraft): Set<Promise<unknown>> {
    const pending = pastes.get(draft) ?? new Set()
    pastes.set(draft, pending)
    return pending
  }
  /** Jusqu'au dernier : un collage commencé pendant l'attente est attendu aussi. */
  async function pastesDone(draft: ComposeDraft) {
    const awaited = new Set<Promise<unknown>>()
    for (;;) {
      const pending = [...(pastes.get(followed(draft)) ?? []), ...(pastes.get(draft) ?? [])].filter(p => !awaited.has(p))
      if (!pending.length) return
      pending.forEach(p => awaited.add(p))
      await Promise.allSettled(pending)
    }
  }

  /** Réponse réunie à une autre : le brouillon qui l'a absorbée. */
  const absorbedInto = new WeakMap<ComposeDraft, ComposeDraft>()
  function followed(draft: ComposeDraft): ComposeDraft {
    let current = draft
    while (absorbedInto.has(current)) current = absorbedInto.get(current)!
    return current
  }

  /** Les collages en cours de la réponse absorbée finissent dans celle qui la garde, et son envoi les attend. */
  function followPastes(kept: ComposeDraft, absorbed: ComposeDraft) {
    absorbedInto.set(absorbed, kept)
    kept.pasting += absorbed.pasting
    for (const work of pastes.get(absorbed) ?? []) pendingPastes(kept).add(work)
  }

  /** Range le brouillon avant de le remplacer par un autre ; s'il n'a pas pu l'être, il reste. */
  async function keepBeforeReplacing(draft: ComposeDraft) {
    await pastesDone(draft)
    if (!written(draft) && draft.draftId === null) return
    await saveDraft(draft)
    if (!keptOnServer(draft)) throw new Error(draft.saveError ? t('composer.store.notSavedOpenWhy', { reason: draft.saveError }) : t('composer.store.notSavedOpen'))
  }

  /** Brouillon tel que relu : rien à réenregistrer tant qu'il ne change pas. */
  function remember(draft: ComposeDraft) {
    if (draft.accountId !== null) lastSaved.set(draft, contentOf(draft, draft.accountId))
  }

  /** Reprend un nouveau message en brouillon sur le serveur (`draftId`, son `Message-ID`). Le message en cours, s'il est ce brouillon, reste tel qu'il est : le serveur n'a peut-être pas encore sa dernière version. Sinon, il est rangé sur le serveur d'abord, y compris ce qui s'écrit pendant la lecture, et reste ouvert si ça échoue. */
  async function resumeNew(message: number, draftId: string | null) {
    // Seule la dernière reprise demandée s'applique, quel que soit l'ordre des réponses du serveur.
    const ticket = ++resumes
    // Envoyé ou abandonné, sa copie restée sur le serveur (suppression ratée) ne repart pas une seconde fois.
    if (draftId !== null && goneDrafts.has(draftId)) await refuseGone(draftId)
    const current = fresh.value
    if (current && draftId !== null && current.draftId === draftId) {
      composingNew.value = true
      return
    }
    if (current) await keepBeforeReplacing(current)
    // Les identifiants de compte se réutilisent : le brouillon lu doit être celui d'un compte toujours là, le même.
    const accounts = identities
    const resumed = await commands.openDraft(message)
    if (ticket !== resumes) return
    if (!accounts.has(resumed.accountId) || accounts.get(resumed.accountId) !== identities.get(resumed.accountId)) return
    if (goneDrafts.has(resumed.draftId)) await refuseGone(resumed.draftId)
    // Ce qui s'est écrit pendant la lecture est rangé aussi.
    if (fresh.value) await keepBeforeReplacing(fresh.value)
    if (ticket !== resumes) return
    fresh.value = fromResumed(resumed)
    remember(fresh.value)
    composingNew.value = true
  }

  /** Transfère un message : un nouveau message avec son en-tête, son texte cité et ses pièces jointes, destinataires à choisir. Le message en cours est rangé sur le serveur d'abord, comme pour une reprise. */
  async function forward(message: number) {
    const ticket = ++resumes
    if (fresh.value) await keepBeforeReplacing(fresh.value)
    const accounts = identities
    const prepared = await commands.forwardDraft(message)
    if (ticket !== resumes) return
    if (!accounts.has(prepared.accountId) || accounts.get(prepared.accountId) !== identities.get(prepared.accountId)) return
    if (fresh.value) await keepBeforeReplacing(fresh.value)
    if (ticket !== resumes) return
    fresh.value = { ...emptyDraft(prepared.accountId), subject: prepared.subject, body: prepared.body, attachments: prepared.attachments }
    composingNew.value = true
  }

  /** Numéro de la dernière reprise de nouveau message demandée. */
  let resumes = 0

  /** Numéro de la dernière reprise demandée pour chaque réponse. */
  const replyLoads = new Map<string, number>()
  /** Brouillon choisi dans la liste en cours de lecture, pour chaque réponse (le numéro de sa reprise). */
  const choosing = new Map<string, number>()

  /** Brouillons du serveur repris : une fois repris, ils ne se rechargent pas à chaque rechargement du fil. */
  const asked = new Set<string>()

  /**
   * La réponse du fil reprend un brouillon du serveur. D'office (à l'ouverture du fil), seulement si rien n'y est encore écrit. Choisi dans la liste (`replace`), il remplace la réponse en cours, rangée d'abord sur le serveur ; si elle n'a pas pu l'être, elle reste. Un échec de lecture remonte, et le brouillon pourra être redemandé.
   */
  async function loadReplyDraft(key: string, wanted: ThreadDraft, options: { replace?: boolean } = {}) {
    const draft = replies.value[key]
    if (!draft) return
    // Seule la dernière demande pour cette réponse s'applique, quel que soit l'ordre des réponses du serveur. Un choix dans la liste annule la reprise précédente, même s'il désigne le brouillon déjà affiché.
    const bump = () => {
      const ticket = (replyLoads.get(key) ?? 0) + 1
      replyLoads.set(key, ticket)
      return ticket
    }
    // Une reprise d'office (fil rechargé) ne supplante pas un choix dans la liste encore en lecture.
    if (!options.replace && choosing.has(key)) return
    const chosen = options.replace ? bump() : null
    // Envoyée ou abandonnée : choisie dans la liste, sa copie restée sur le serveur est retirée et l'utilisateur prévenu ; d'office, rien ne se passe.
    if (goneDrafts.has(wanted.draftId)) {
      if (options.replace) await refuseGone(wanted.draftId)
      return
    }
    if (draft.draftId === wanted.draftId) return
    // Intacte : rien d'écrit au-delà de ce que la réponse a préparé d'office (destinataires, objet).
    const untouched = (d: ComposeDraft) => d.draftId === null && !written(d)
    if (!options.replace && (asked.has(wanted.draftId) || !untouched(draft))) return
    const ticket = chosen ?? bump()
    if (options.replace && !untouched(draft)) await keepBeforeReplacing(draft)
    asked.add(wanted.draftId)
    if (chosen !== null) choosing.set(key, chosen)
    let resumed
    try {
      resumed = await commands.openDraft(wanted.message)
    }
    catch (e) {
      asked.delete(wanted.draftId)
      throw e
    }
    finally {
      if (chosen !== null && choosing.get(key) === chosen) choosing.delete(key)
    }
    const current = replies.value[key]
    if (replyLoads.get(key) !== ticket) return
    if (current !== draft || (options.replace ? !untouched(current) && !keptOnServer(current) : !untouched(current))) return
    const target = current.thread.find(m => m.messageId === resumed.replyToHeader)
    Object.assign(current, {
      loads: current.loads + 1,
      draftId: resumed.draftId,
      draftAccount: resumed.accountId,
      from: resumed.from,
      to: resumed.to,
      cc: resumed.cc,
      bcc: resumed.bcc,
      subject: resumed.subject,
      body: resumed.body,
      attachments: markPasted(resumed.body, resumed.attachments),
      // Le message auquel il répondait a disparu : plus de cible, les destinataires se prépareront de nouveau.
      ...(target ? { replyTo: target.id, replyToHeader: target.messageId, ready: true } : { replyTo: null, replyToHeader: null, ready: false }),
    })
    remember(current)
  }

  /** Réponse affichée dans la lecture (sa clé) : sa position dans la liste Brouillons. */
  const shownReply = ref<string | null>(null)

  /** Réponse en brouillon choisie dans la liste : le fil `threadId`, qui s'ouvre, la reprend plutôt que la plus récente. */
  const chosenReply = ref<{ threadId: number, draft: ThreadDraft } | null>(null)

  function accountKey(accountId: number): string | null {
    const account = mail.accounts.find(a => a.id === accountId)
    return account ? mail.mailboxKey(account) : null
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
        if (d !== kept) {
          followPastes(kept, d)
          absorb(kept, d)
        }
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

  /** Destinataires et objet préparés d'office pour chaque réponse : tant qu'ils sont tels quels et que rien n'est écrit, il n'y a rien à ranger sur le serveur. */
  const preparedFields = new WeakMap<ComposeDraft, string>()
  const preparedOf = (d: ComposeDraft) => JSON.stringify([d.from, d.to, d.cc, d.subject])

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
    preparedFields.set(current, preparedOf(current))
  }

  /** Ajoute les fichiers choisis dans le sélecteur, sans doublon. */
  async function attach(draft: ComposeDraft) {
    const picked = await commands.pickAttachments()
    for (const file of picked) {
      if (!draft.attachments.some(a => a.path === file.path)) draft.attachments.push(file)
    }
  }

  /** Retire une pièce jointe ; une image collée part d'abord du texte. Si le texte la cite encore autrement (un lien…), elle reste jointe plutôt que d'arriver cassée : renvoie `false`. Une image collée garde son fichier au brouillon, sans qu'il parte (`keptAttachments`) : une annulation la ramène entière. */
  function detach(draft: ComposeDraft, path: string): boolean {
    const file = draft.attachments.find(a => a.path === path)
    if (!file) return true
    if (pastedIn(draft.body, file.name)) draft.body = removeImage(draft.body, file.name)
    if (pastedIn(draft.body, file.name)) return false
    if (!file.pasted) draft.attachments = draft.attachments.filter(a => a.path !== path)
    return true
  }

  /** Image collée dans le texte : jointe au brouillon sous un nom unique, qui remplace dans le texte la place réservée au collage (`placeholder`). L'envoi attend la fin du collage ; un échec retire la place réservée. */
  /** Colle une image à la place réservée `placeholder`. `settle` : l'éditeur qui affiche le brouillon y place lui-même l'image (`name`), ou la retire (`null`), avant que le texte ne soit repris ici. */
  async function pasteImage(draft: ComposeDraft, image: Blob, placeholder: string, alt: string, settle?: Settle) {
    const work = paste(draft, image, placeholder, alt, settle)
    pendingPastes(draft).add(work)
    try {
      return await work
    }
    finally {
      pendingPastes(followed(draft)).delete(work)
    }
  }

  /** `image` : le fichier tel qu'il part (allégé par `fitImage`), pour l'aperçu. */
  type Settle = (target: ComposeDraft, placeholder: string, name: string | null, image?: Blob) => void

  /** Le collage s'applique au brouillon tel qu'il est à sa fin : celui qui a absorbé le sien, s'il a été réuni à un autre entre-temps. */
  async function paste(draft: ComposeDraft, image: Blob, placeholder: string, alt: string, settle?: Settle) {
    draft.pasting++
    try {
      // Trop lourde pour être affichée par le lecteur d'un destinataire, elle est allégée ; l'envoi l'attend, comme le reste du collage.
      const fitted = await fitImage(image)
      // Trop lourde malgré tout (GIF animé) : le lecteur d'un destinataire ne l'afficherait pas.
      if (fitted.size > MAX_INLINE_IMAGE) throw new Error(t('composer.store.imageTooBig', { size: formatSize(fitted.size), max: formatSize(MAX_INLINE_IMAGE) }))
      const file = await commands.pasteImage(toBase64(new Uint8Array(await fitted.arrayBuffer())), fitted.type)
      const target = followed(draft)
      target.attachments.push({ ...file, pasted: true })
      settle?.(target, placeholder, file.name, fitted)
      const swapped = swapImage(target.body, placeholder, alt, file.name)
      if (swapped) target.body = swapped.body
      return { file, swapped }
    }
    catch (e) {
      const target = followed(draft)
      settle?.(target, placeholder, null)
      target.body = removeImage(target.body, placeholder)
      throw e
    }
    finally {
      followed(draft).pasting--
    }
  }

  /** Envoie le brouillon. Il disparaît une fois parti, sauf s'il a changé pendant l'envoi : ce qui n'est pas parti reste. En cas d'échec, il reste tel quel et l'erreur remonte. */
  /** Envoie le brouillon. Renvoie ce qu'il faut signaler malgré l'envoi réussi (copie non rangée dans Envoyés…). */
  async function send(draft: ComposeDraft): Promise<string | null> {
    if (draft.pasting > 0) throw new Error(t('composer.pastingImage'))
    const accountId = draft.accountId
    if (sending.value || accountId === null) return null
    sending.value = true
    sendingDrafts.add(draft)
    try {
      // Le message part tel qu'il est maintenant. Son brouillon est celui de l'enregistrement en cours, attendu : il est retiré du serveur une fois le message parti.
      const payload = toSend(draft, accountId)
      const sent = contentOf(draft, accountId)
      await inFlight.get(draft)
      const owner = draft.draftAccount
      const draftId = draft.draftId
      const sentWarning = await commands.sendMessage({ ...payload, draftId: null })
      if (draftId && owner !== null) {
        goneDrafts.add(draftId)
        leaveBehind(draft, { account: owner, id: draftId })
      }
      leaveUncertain(draft)
      // Le brouillon et ses copies partent avec le message ; celles qui restent se signalent avec lui, et se retirent quand on les rouvre.
      await retireLeftBehind(draft)
      const warning = [sentWarning, leftWarning(draft)].filter(Boolean).join(' ') || null
      if (contentOf(draft, accountId) !== sent) {
        // Ce qui a changé pendant l'envoi reste à rédiger, sous un nouveau brouillon : l'ancien est parti du serveur.
        draft.draftId = null
        draft.draftAccount = null
        lastSaved.delete(draft)
        return warning
      }
      finished.add(draft)
      orphan(draft)
      if (draft === fresh.value) dropNew()
      // La réponse partie laisse place à une nouvelle, vide.
      for (const [key, d] of Object.entries(replies.value)) {
        if (d === draft) replies.value[key] = { ...emptyDraft(accountId), ready: false, thread: draft.thread }
      }
      return warning
    }
    finally {
      sending.value = false
      sendingDrafts.delete(draft)
      // Pas parti (échec), ou changé pendant l'envoi : l'enregistrement écarté pendant l'envoi est fait maintenant.
      if (!finished.has(draft)) void saveDraft(draft)
    }
  }

  /** Brouillons en cours d'envoi : rien ne les enregistre entre-temps. */
  const sendingDrafts = new WeakSet<ComposeDraft>()

  // Les identifiants SQLite se réutilisent : un compte retiré, ou dont la boîte est remplacée, emporte ses brouillons, avant qu'un autre compte ou la nouvelle boîte reprenne ses identifiants de fils et de messages. Leur copie sur le serveur n'est pas touchée.
  let identities = new Map<number, string>()
  watch([() => mail.accounts, () => mail.replacedMailboxes], ([accounts]) => {
    const current = new Map(accounts.map(a => [a.id, mail.mailboxKey(a)]))
    const gone = (id: number | null) => id !== null && identities.has(id) && identities.get(id) !== current.get(id)
    replies.value = Object.fromEntries(Object.entries(replies.value).filter(([, draft]) => !gone(draft.accountId)))
    if (fresh.value && gone(fresh.value.accountId)) dropNew()
    identities = current
  }, { immediate: true })

  // Une adresse d'envoi retirée du compte n'est plus acceptée à l'envoi : ses brouillons repartent de la principale.
  watch(() => mail.addresses, (addresses) => {
    const known = new Set(addresses.map(a => `${a.accountId}|${a.email.toLowerCase()}`))
    for (const draft of [fresh.value, ...Object.values(replies.value)]) {
      if (draft?.from && !known.has(`${draft.accountId}|${draft.from.toLowerCase()}`)) draft.from = null
    }
  })

  return { composingNew, fresh, replies, sending, replyRequests, openNew, closeNew, discardNew, discardReply, reply, prepareReply, attach, detach, pasteImage, send, forward, saveDraft, flushDrafts, resumeNew, loadReplyDraft, chosenReply, shownReply }
})
