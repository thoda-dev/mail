import { beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { unsavedWarning, useComposerStore } from '../app/stores/composer'
import { useMailStore } from '../app/stores/mail'
import { useReaderStore } from '../app/stores/reader'

const backend = vi.hoisted(() => ({
  sent: [] as unknown[],
  /** Retient l'envoi jusqu'à sa résolution. */
  gate: null as Promise<void> | null,
  failure: null as string | null,
  /** Avertissement renvoyé par un envoi réussi. */
  warning: null as string | null,
  replyDrafts: 0,
  /** Brouillons rangés sur le serveur, dans l'ordre. */
  saved: [] as { draftId: string | null, body: string, to: string[], accountId?: number }[],
  /** Retient la lecture d'un brouillon jusqu'à sa résolution. */
  openGate: null as Promise<void> | null,
  /** Retient la lecture d'un brouillon précis. */
  openGates: {} as Record<number, Promise<void>>,
  /** Retient l'enregistrement d'un brouillon jusqu'à sa résolution. */
  saveGate: null as Promise<void> | null,
  /** Réponse de l'enregistrement : un identifiant, ou null (compte sans brouillons sur le serveur). */
  savedId: 'd1@exemple.fr' as string | null,
  /** Échec au résultat incertain : l'identifiant revient quand même. */
  saveFailure: null as string | null,
  discarded: [] as [number, string][],
  /** Images collées jusqu'ici, et collage retenu jusqu'à sa résolution. */
  pastes: 0,
  pasteGate: null as Promise<void> | null,
  /** La suppression d'un brouillon échoue (hors connexion) : partout, ou sur ce compte seulement. */
  discardFails: false as boolean | number,
  /** Brouillons du serveur, par identifiant SQLite du message. */
  serverDrafts: {} as Record<number, unknown>,
  opened: [] as number[],
  /** Image allégée par `fitImage`, à la place de l'originale. */
  fitted: null as Blob | null,
}))

vi.mock('~/utils/pastedImages', async original => ({
  ...await original<typeof import('~/utils/pastedImages')>(),
  fitImage: async (image: Blob) => backend.fitted ?? image,
}))

vi.mock('~/bindings', () => ({
  commands: {
    replyDraft: async (message: number) => {
      backend.replyDrafts++
      await new Promise(resolve => setTimeout(resolve, 0))
      return {
        accountId: 2,
        from: 'hello@alex.example',
        to: [{ name: 'Julien', email: 'julien@exemple.fr' }],
        cc: [{ name: 'Martin, Marie', email: 'marie@exemple.fr' }],
        subject: `Re: message ${message}`,
      }
    },
    saveDraft: async (draft: { draftId: string | null, body: string, to: string[], accountId: number }) => {
      await backend.saveGate
      backend.saved.push({ draftId: draft.draftId, body: draft.body, to: [...draft.to], ...(draft.accountId === 1 ? { accountId: 1 } : {}) })
      return { draftId: backend.savedId, failure: backend.saveFailure }
    },
    discardDraft: async (account: number, id: string) => {
      if (backend.discardFails === true || backend.discardFails === account) throw new Error('hors ligne')
      backend.discarded.push([account, id])
      return null
    },
    openDraft: async (id: number) => {
      backend.opened.push(id)
      await backend.openGate
      await backend.openGates[id]
      const found = backend.serverDrafts[id]
      if (!found) throw new Error('Ce brouillon n’est plus sur le serveur.')
      return found
    },
    forwardDraft: async (message: number) => ({ accountId: 1, subject: `Tr : message ${message}`, body: '\n\n---------- Message transféré ----------\n> Bonjour', attachments: [{ path: '/cache/devis.pdf', name: 'devis.pdf', size: 1200 }] }),
    pickAttachments: async () => [{ path: '/Users/moi/devis.pdf', name: 'devis.pdf', size: 1200 }],
    pasteImage: async (_data: string, mime: string) => {
      await backend.pasteGate
      const n = ++backend.pastes
      return { path: `/cache/${n}`, name: `image-00000000000${n}.${mime.split('/')[1]}`, size: 4 }
    },
    sendMessage: async (draft: unknown) => {
      await backend.gate
      if (backend.failure) throw backend.failure
      backend.sent.push(draft)
      return backend.warning
    },
    openThread: async (id: number) => ({ id, accountId: 2, subject: 'Fil', messages: [{ id: 7, unread: false }] }),
    markThreadRead: async () => null,
  },
  events: {},
}))

const message = (id: number) => ({ id, messageId: `m${id}@exemple.fr` })
const thread = (accountId: number, ...ids: number[]) => ({ accountId, messages: ids.map(message) })

describe('useComposerStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    backend.sent = []
    backend.fitted = null
    backend.failure = null
    backend.warning = null
    backend.replyDrafts = 0
    backend.gate = null
    backend.saved = []
    backend.saveGate = null
    backend.savedId = 'd1@exemple.fr'
    backend.saveFailure = null
    backend.discarded = []
    backend.pastes = 0
    backend.pasteGate = null
    backend.discardFails = false
    backend.serverDrafts = {}
    backend.opened = []
    backend.openGate = null
    backend.openGates = {}
    const mail = useMailStore()
    mail.accounts = [{ id: 1, kind: 'imap', email: 'moi@perso.fr', label: 'Perso' }, { id: 2, kind: 'imap', email: 'moi@travail.fr', label: 'Travail' }] as never
    mail.prefs.accounts = [2]
  })

  it('un nouveau message part du premier compte affiché, et son brouillon reste à la réouverture', () => {
    const composer = useComposerStore()
    composer.openNew()
    expect(composer.composingNew).toBe(true)
    expect(composer.fresh?.accountId).toBe(2)

    composer.fresh!.body = 'Bonjour'
    composer.closeNew()
    composer.openNew()
    expect(composer.fresh?.body).toBe('Bonjour')

    composer.discardNew()
    expect(composer.fresh).toBeNull()
    expect(composer.composingNew).toBe(false)
  })

  it('un brouillon dont le compte a disparu repart de zéro', () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    useMailStore().accounts = [{ id: 1, kind: 'imap', email: 'moi@perso.fr', label: 'Perso' }] as never
    useMailStore().prefs.accounts = null
    composer.openNew()
    expect(composer.fresh).toMatchObject({ accountId: 1, body: '' })
  })

  it('la boîte d’un compte remplacée emporte ses réponses et son nouveau message, sans toucher au serveur', async () => {
    const composer = useComposerStore()
    const mail = useMailStore()
    const kept = composer.reply(thread(1, 3))!
    const dropped = composer.reply(thread(2, 6, 7))!
    composer.replies[dropped]!.body = 'Oui'
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    expect(composer.fresh!.accountId).toBe(2)

    mail.replacedMailboxes = { 2: 1 }
    await nextTick()
    expect(Object.keys(composer.replies)).toEqual([kept])
    expect(composer.fresh).toBeNull()
    expect(backend.discarded).toEqual([])
    // Un fil de la nouvelle boîte, même avec les mêmes Message-ID, ne retrouve pas l'ancienne réponse.
    const fresh = composer.reply(thread(2, 6, 7))!
    expect(fresh).not.toBe(dropped)
    expect(composer.replies[fresh]!.body).toBe('')
  })

  it('un brouillon lu pendant le remplacement de la boîte de son compte ne se rouvre pas', async () => {
    backend.serverDrafts[41] = { draftId: 'y@exemple.fr', accountId: 2, from: null, to: [], cc: [], bcc: [], subject: 'Lent', body: 'Lent', replyTo: null, replyToHeader: null, attachments: [] }
    let release!: () => void
    backend.openGates[41] = new Promise(resolve => (release = resolve))
    const composer = useComposerStore()
    const resuming = composer.resumeNew(41, 'y@exemple.fr')
    await new Promise(resolve => setTimeout(resolve, 0))
    useMailStore().replacedMailboxes = { 2: 1 }
    await nextTick()
    release()
    await resuming
    expect(composer.fresh).toBeNull()
  })

  it('la réponse reçoit ses destinataires une fois, sans perdre ce qui est déjà écrit', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    composer.replies[key]!.body = 'Oui'
    expect(composer.replies[key]!.ready).toBe(false)

    await composer.prepareReply(key, message(7))
    expect(composer.replies[key]).toMatchObject({
      accountId: 2,
      from: 'hello@alex.example',
      to: ['Julien <julien@exemple.fr>'],
      cc: ['"Martin, Marie" <marie@exemple.fr>'],
      subject: 'Re: message 7',
      replyTo: 7,
      replyToHeader: 'm7@exemple.fr',
      body: 'Oui',
      ready: true,
    })

    composer.replies[key]!.to = ['autre@exemple.fr']
    await composer.prepareReply(key, message(8))
    expect(composer.replies[key]!.to).toEqual(['autre@exemple.fr'])
    expect(backend.replyDrafts).toBe(1)
  })

  it('le message part de l\'adresse choisie : la principale par défaut', async () => {
    const composer = useComposerStore()
    composer.openNew()
    expect(composer.fresh!.from).toBeNull()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour', from: 'hello@alex.example' })
    await composer.send(composer.fresh!)
    expect(backend.sent).toMatchObject([{ accountId: 2, from: 'hello@alex.example' }])
  })

  it('une adresse d\'envoi retirée du compte laisse ses brouillons repartir de la principale', async () => {
    const composer = useComposerStore()
    const mail = useMailStore()
    mail.addresses = [{ id: 7, accountId: 2, email: 'hello@alex.example', displayName: null }, { id: 8, accountId: 2, email: 'contact@alex.example', displayName: null }]
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    composer.openNew()
    composer.fresh!.from = 'contact@alex.example'
    mail.addresses = [{ id: 8, accountId: 2, email: 'contact@alex.example', displayName: null }]
    await nextTick()
    expect(composer.replies[key]!.from).toBeNull()
    expect(composer.fresh!.from).toBe('contact@alex.example')
  })

  it('un brouillon se range sur le serveur sous un identifiant gardé, sans doublon ni brouillon vide', async () => {
    const composer = useComposerStore()
    composer.openNew()
    await composer.saveDraft(composer.fresh!)
    expect(backend.saved, 'rien à garder').toEqual([])

    composer.fresh!.body = 'Bonjour'
    await composer.saveDraft(composer.fresh!)
    expect(composer.fresh!.draftId).toBe('d1@exemple.fr')
    expect(composer.fresh!.savedAt).not.toBeNull()
    await composer.saveDraft(composer.fresh!)
    expect(backend.saved, 'rien de changé').toHaveLength(1)

    composer.fresh!.to = ['julien@exemple.fr']
    await composer.saveDraft(composer.fresh!)
    expect(backend.saved.map(s => s.draftId)).toEqual([null, 'd1@exemple.fr'])
  })

  it('deux enregistrements ne se croisent pas : le second attend le premier, avec son identifiant', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Un'
    let release!: () => void
    backend.saveGate = new Promise((resolve) => {
      release = resolve
    })
    const first = composer.saveDraft(composer.fresh!)
    await new Promise(resolve => setTimeout(resolve, 0))
    composer.fresh!.body = 'Deux'
    const second = composer.saveDraft(composer.fresh!)
    await new Promise(resolve => setTimeout(resolve, 0))
    expect(backend.saved).toHaveLength(0)
    release()
    await Promise.all([first, second])
    expect(backend.saved).toEqual([{ draftId: null, body: 'Un', to: [] }, { draftId: 'd1@exemple.fr', body: 'Deux', to: [] }])
  })

  it('un enregistrement au résultat incertain garde son identifiant : le suivant remplace la copie au lieu d’en ajouter une', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    backend.saveFailure = 'Brouillon non enregistré sur le serveur : réseau coupé'
    await composer.saveDraft(composer.fresh!)
    expect(composer.fresh).toMatchObject({ saveError: backend.saveFailure, savedAt: null })

    backend.saveFailure = null
    await composer.saveDraft(composer.fresh!)
    expect(backend.saved.map(s => s.draftId)).toEqual([null, 'd1@exemple.fr'])
    expect(composer.fresh!.saveError).toBeNull()
    await composer.discardNew()
    expect(backend.discarded).toEqual([[2, 'd1@exemple.fr']])
  })

  it('après un enregistrement incertain, revenir à la version d’avant la réenregistre', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Version 1'
    await composer.saveDraft(composer.fresh!)
    composer.fresh!.body = 'Version 2'
    backend.saveFailure = 'Brouillon non enregistré sur le serveur : réseau coupé'
    await composer.saveDraft(composer.fresh!)

    // La version 2 a pu arriver sur le serveur : la 1 n'y est plus forcément.
    backend.saveFailure = null
    composer.fresh!.body = 'Version 1'
    await composer.saveDraft(composer.fresh!)
    expect(backend.saved.map(s => s.body)).toEqual(['Version 1', 'Version 2', 'Version 1'])
    expect(composer.fresh!.saveError).toBeNull()
  })

  it('un compte retiré pendant la lecture d’un de ses brouillons ne le rouvre pas', async () => {
    backend.serverDrafts[40] = { draftId: 'x@exemple.fr', accountId: 2, from: null, to: [], cc: [], bcc: [], subject: 'Lent', body: 'Lent', replyTo: null, replyToHeader: null, attachments: [] }
    let release!: () => void
    backend.openGates[40] = new Promise(resolve => (release = resolve))
    const composer = useComposerStore()
    const resuming = composer.resumeNew(40, 'x@exemple.fr')
    await new Promise(resolve => setTimeout(resolve, 0))
    // Compte 2 retiré, puis un autre compte reprend son identifiant.
    const mail = useMailStore()
    mail.accounts = [mail.accounts[0]!, { id: 2, kind: 'imap', email: 'autre@exemple.fr', label: 'Autre' }] as never
    await nextTick()
    release()
    await resuming
    expect(composer.fresh).toBeNull()
    expect(composer.composingNew).toBe(false)
  })

  it('changé de compte, un enregistrement incertain garde l’ancienne copie et réutilise le nouvel identifiant', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    await composer.saveDraft(composer.fresh!)
    composer.fresh!.accountId = 1
    backend.savedId = 'd2@exemple.fr'
    backend.saveFailure = 'Brouillon non enregistré sur le serveur : réseau coupé'
    await composer.saveDraft(composer.fresh!)
    expect(backend.discarded).toEqual([])
    expect(composer.fresh).toMatchObject({ draftId: 'd1@exemple.fr', draftAccount: 2 })

    backend.saveFailure = null
    await composer.saveDraft(composer.fresh!)
    expect(backend.saved.at(-1)).toEqual({ draftId: 'd2@exemple.fr', body: 'Bonjour', to: [], accountId: 1 })
    expect(backend.discarded).toEqual([[2, 'd1@exemple.fr']])
  })

  it('la copie incertaine d’un compte quitté ensuite est retirée, à l’enregistrement comme à l’abandon', async () => {
    const back = useComposerStore()
    back.openNew()
    back.fresh!.body = 'Bonjour'
    await back.saveDraft(back.fresh!)
    back.fresh!.accountId = 1
    backend.savedId = 'd2@exemple.fr'
    backend.saveFailure = 'Brouillon non enregistré sur le serveur : réseau coupé'
    await back.saveDraft(back.fresh!)
    backend.saveFailure = null
    back.fresh!.accountId = 2
    backend.savedId = 'd1@exemple.fr'
    await back.saveDraft(back.fresh!)
    expect(backend.discarded).toEqual([[1, 'd2@exemple.fr']])
    expect(back.fresh).toMatchObject({ draftId: 'd1@exemple.fr', draftAccount: 2, saveError: null })

    backend.discarded = []
    back.fresh!.accountId = 1
    backend.savedId = 'd3@exemple.fr'
    backend.saveFailure = 'Brouillon non enregistré sur le serveur : réseau coupé'
    await back.saveDraft(back.fresh!)
    await back.discardNew()
    expect(backend.discarded).toEqual([[2, 'd1@exemple.fr'], [1, 'd3@exemple.fr']])
  })

  it('un enregistrement refusé se signale sur le brouillon, et le suivant réessaie', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    backend.saveGate = Promise.reject(new Error('hors ligne'))
    backend.saveGate.catch(() => {})
    await composer.saveDraft(composer.fresh!)
    expect(composer.fresh!.saveError).toContain('hors ligne')
    backend.saveGate = null
    await composer.saveDraft(composer.fresh!)
    expect(composer.fresh!.saveError).toBeNull()
    expect(backend.saved).toHaveLength(1)
  })

  it('l’envoi attend l’enregistrement en cours, puis retire le brouillon', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour' })
    let release!: () => void
    backend.saveGate = new Promise((resolve) => {
      release = resolve
    })
    const saving = composer.saveDraft(composer.fresh!)
    const sending = composer.send(composer.fresh!)
    await new Promise(resolve => setTimeout(resolve, 0))
    expect(backend.sent).toHaveLength(0)
    release()
    await Promise.all([saving, sending])
    expect(backend.sent).toHaveLength(1)
    expect(backend.discarded).toEqual([[2, 'd1@exemple.fr']])
    expect(composer.fresh).toBeNull()
  })

  it('un brouillon envoyé dont la copie n’a pas pu être retirée ne se rouvre pas : la rouvrir la retire', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour' })
    await composer.saveDraft(composer.fresh!)
    backend.discardFails = true
    await expect(composer.send(composer.fresh!)).resolves.toContain('ancienne copie')
    backend.serverDrafts[40] = { draftId: 'd1@exemple.fr', accountId: 2, from: null, to: ['julien@exemple.fr'], cc: [], bcc: [], subject: '', body: 'Bonjour', replyTo: null, replyToHeader: null, attachments: [] }

    await expect(composer.resumeNew(40, 'd1@exemple.fr')).rejects.toThrow(/hors ligne/)
    backend.discardFails = false
    await expect(composer.resumeNew(40, 'd1@exemple.fr')).rejects.toThrow(/vient d’être retirée/)
    expect(backend.discarded).toEqual([[2, 'd1@exemple.fr']])
    expect(composer.fresh).toBeNull()
  })

  it('une réponse envoyée dont la copie n’a pas pu être retirée se retire quand on la choisit dans la liste', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    composer.replies[key]!.body = 'Oui'
    await composer.saveDraft(composer.replies[key]!)
    backend.discardFails = true
    await expect(composer.send(composer.replies[key]!)).resolves.toContain('ancienne copie')
    backend.serverDrafts[41] = { draftId: 'd1@exemple.fr', accountId: 2, from: null, to: ['julien@exemple.fr'], cc: [], bcc: [], subject: 'Re: message 7', body: 'Oui', replyTo: 7, replyToHeader: 'm7@exemple.fr', attachments: [] }

    // Reprise d'office à l'ouverture du fil : rien ne se passe.
    await composer.loadReplyDraft(key, { message: 41, draftId: 'd1@exemple.fr' })
    expect(composer.replies[key]!.body).toBe('')
    await expect(composer.loadReplyDraft(key, { message: 41, draftId: 'd1@exemple.fr' }, { replace: true })).rejects.toThrow(/hors ligne/)
    backend.discardFails = false
    await expect(composer.loadReplyDraft(key, { message: 41, draftId: 'd1@exemple.fr' }, { replace: true })).rejects.toThrow(/vient d’être retirée/)
    expect(backend.discarded).toEqual([[2, 'd1@exemple.fr']])
    expect(composer.replies[key]!.body).toBe('')
  })

  it('le rangement avant fermeture compte les brouillons qui n’ont pas pu être rangés', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    backend.saveGate = Promise.reject(new Error('hors ligne'))
    backend.saveGate.catch(() => {})
    await expect(composer.flushDrafts()).resolves.toBe(1)
    backend.saveGate = null
    await expect(composer.flushDrafts()).resolves.toBe(0)
  })

  it('l’avertissement compte les brouillons perdus', () => {
    expect(unsavedWarning(1)).toMatch(/^Un brouillon n’a pas pu/)
    expect(unsavedWarning(2)).toMatch(/^2 brouillons n’ont pas pu/)
  })

  it('supprimer le nouveau message retire aussi son brouillon du serveur', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    await composer.saveDraft(composer.fresh!)
    await composer.discardNew()
    expect(backend.discarded).toEqual([[2, 'd1@exemple.fr']])
    expect(composer.fresh).toBeNull()
  })

  it('un brouillon du serveur reprend comme nouveau message', async () => {
    backend.serverDrafts[40] = { draftId: 'x@exemple.fr', accountId: 1, from: null, to: ['Julien <julien@exemple.fr>'], cc: [], bcc: [], subject: 'Projet', body: 'Bonjour', replyTo: null, replyToHeader: null, attachments: [] }
    const composer = useComposerStore()
    await composer.resumeNew(40, 'x@exemple.fr')
    expect(composer.composingNew).toBe(true)
    expect(composer.fresh).toMatchObject({ draftId: 'x@exemple.fr', accountId: 1, to: ['Julien <julien@exemple.fr>'], subject: 'Projet', body: 'Bonjour', ready: true })
    await composer.saveDraft(composer.fresh!)
    expect(backend.saved, 'tel que relu : rien à réenregistrer').toEqual([])
  })

  it('reprendre un autre brouillon garde le message en cours tant qu’il n’est pas sur le serveur', async () => {
    backend.serverDrafts[40] = { draftId: 'x@exemple.fr', accountId: 1, from: null, to: [], cc: [], bcc: [], subject: 'Autre', body: 'Autre', replyTo: null, replyToHeader: null, attachments: [] }
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'En cours'
    backend.saveGate = Promise.reject(new Error('hors ligne'))
    backend.saveGate.catch(() => {})
    await expect(composer.resumeNew(40, 'x@exemple.fr')).rejects.toThrow(/hors ligne/)
    expect(composer.fresh!.body).toBe('En cours')
    expect(backend.opened).toEqual([])

    backend.saveGate = null
    await composer.resumeNew(40, 'x@exemple.fr')
    expect(composer.fresh!.body).toBe('Autre')
    expect(backend.saved.map(s => s.body), 'rangé avant d’être remplacé').toEqual(['En cours'])
  })

  it('rouvrir le brouillon en cours garde sa version la plus récente', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Première version'
    await composer.saveDraft(composer.fresh!)
    composer.fresh!.body = 'Version tapée depuis'
    composer.closeNew()
    await composer.resumeNew(40, 'd1@exemple.fr')
    expect(composer.composingNew).toBe(true)
    expect(composer.fresh!.body).toBe('Version tapée depuis')
    expect(backend.opened, 'rien de relu sur le serveur').toEqual([])
  })

  it('la réponse en brouillon d’un fil reprend dans sa zone de réponse, une seule fois', async () => {
    backend.serverDrafts[41] = { draftId: 'r@exemple.fr', accountId: 2, from: 'hello@alex.example', to: ['julien@exemple.fr'], cc: [], bcc: [], subject: 'Re: Fil', body: 'Je regarde', replyTo: 7, replyToHeader: 'm7@exemple.fr', attachments: [] }
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.loadReplyDraft(key, { message: 41, draftId: 'r@exemple.fr' })
    expect(composer.replies[key]).toMatchObject({ draftId: 'r@exemple.fr', from: 'hello@alex.example', body: 'Je regarde', replyTo: 7, ready: true })

    composer.replies[key]!.body = 'Je regarde, réponse demain'
    await composer.loadReplyDraft(key, { message: 41, draftId: 'r@exemple.fr' })
    expect(composer.replies[key]!.body, 'ce qui est écrit reste').toBe('Je regarde, réponse demain')
    expect(backend.opened).toEqual([41])
  })

  it('un brouillon repris dans une réponse déjà affichée compte comme un nouveau contenu : la rédaction repart sans l’historique du précédent', async () => {
    backend.serverDrafts[41] = { draftId: 'r@exemple.fr', accountId: 2, from: null, to: ['julien@exemple.fr'], cc: [], bcc: [], subject: 'Re: Fil', body: 'Je regarde', replyTo: 7, replyToHeader: 'm7@exemple.fr', attachments: [] }
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    const draft = composer.replies[key]!
    expect(draft.loads).toBe(0)
    await composer.loadReplyDraft(key, { message: 41, draftId: 'r@exemple.fr' })
    expect(composer.replies[key]).toBe(draft)
    expect(draft.loads).toBe(1)
  })

  it('un brouillon illisible un moment se redemande ensuite, et l’échec remonte', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 8))!
    await expect(composer.loadReplyDraft(key, { message: 42, draftId: 'x@exemple.fr' })).rejects.toThrow(/plus sur le serveur/)
    backend.serverDrafts[42] = { draftId: 'x@exemple.fr', accountId: 2, from: null, to: [], cc: [], bcc: [], subject: 'Re: Fil', body: 'Retrouvé', replyTo: 8, replyToHeader: 'm8@exemple.fr', attachments: [] }
    await composer.loadReplyDraft(key, { message: 42, draftId: 'x@exemple.fr' })
    expect(composer.replies[key]!.body).toBe('Retrouvé')
  })

  it('le brouillon d’une réponse envoyée n’est pas repris dans la suivante', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    composer.replies[key]!.body = 'Oui'
    await composer.saveDraft(composer.replies[key]!)
    await composer.send(composer.replies[key]!)
    // Le cache montre encore le brouillon, le temps que la synchro passe.
    await composer.loadReplyDraft(key, { message: 50, draftId: 'd1@exemple.fr' })
    expect(backend.opened).toEqual([])
  })

  it('une réponse en brouillon choisie dans la liste remplace celle reprise d’office, sans rien perdre', async () => {
    backend.serverDrafts[41] = { draftId: 'r@exemple.fr', accountId: 2, from: null, to: ['julien@exemple.fr'], cc: [], bcc: [], subject: 'Re: Fil', body: 'Récent', replyTo: 7, replyToHeader: 'm7@exemple.fr', attachments: [] }
    backend.serverDrafts[43] = { draftId: 'old@exemple.fr', accountId: 2, from: null, to: ['julien@exemple.fr'], cc: [], bcc: [], subject: 'Re: Fil', body: 'Ancien', replyTo: 7, replyToHeader: 'm7@exemple.fr', attachments: [] }
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.loadReplyDraft(key, { message: 41, draftId: 'r@exemple.fr' })
    composer.replies[key]!.body = 'Récent, modifié'
    backend.saveGate = Promise.reject(new Error('hors ligne'))
    backend.saveGate.catch(() => {})
    await expect(composer.loadReplyDraft(key, { message: 43, draftId: 'old@exemple.fr' }, { replace: true })).rejects.toThrow(/hors ligne/)
    expect(composer.replies[key]!.body).toBe('Récent, modifié')

    backend.saveGate = null
    await composer.loadReplyDraft(key, { message: 43, draftId: 'old@exemple.fr' }, { replace: true })
    expect(composer.replies[key]).toMatchObject({ draftId: 'old@exemple.fr', body: 'Ancien' })
    expect(backend.saved.map(s => s.body), 'la réponse quittée est rangée').toEqual(['Récent, modifié'])
  })

  it('des destinataires modifiés à la main comptent comme écrits : ni reprise d’office, ni remplacement sans les ranger', async () => {
    backend.serverDrafts[43] = { draftId: 'old@exemple.fr', accountId: 2, from: null, to: ['julien@exemple.fr'], cc: [], bcc: [], subject: 'Re: Fil', body: 'Ancien', replyTo: 7, replyToHeader: 'm7@exemple.fr', attachments: [] }
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    composer.replies[key]!.cc = []
    await composer.loadReplyDraft(key, { message: 43, draftId: 'old@exemple.fr' })
    expect(composer.replies[key]!.body, 'pas de reprise d’office').toBe('')

    backend.saveGate = Promise.reject(new Error('hors ligne'))
    backend.saveGate.catch(() => {})
    await expect(composer.loadReplyDraft(key, { message: 43, draftId: 'old@exemple.fr' }, { replace: true })).rejects.toThrow(/hors ligne/)
    expect(composer.replies[key]!.cc).toEqual([])
  })

  it('de deux brouillons choisis coup sur coup, le dernier l’emporte, quel que soit l’ordre des réponses', async () => {
    const draft = (id: string, body: string) => ({ draftId: id, accountId: 2, from: null, to: [], cc: [], bcc: [], subject: 'Re: Fil', body, replyTo: 7, replyToHeader: 'm7@exemple.fr', attachments: [] })
    backend.serverDrafts[43] = draft('a@exemple.fr', 'Premier choisi')
    backend.serverDrafts[44] = draft('b@exemple.fr', 'Dernier choisi')
    let releaseFirst!: () => void
    backend.openGates[43] = new Promise((resolve) => {
      releaseFirst = resolve
    })
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    const first = composer.loadReplyDraft(key, { message: 43, draftId: 'a@exemple.fr' }, { replace: true })
    await new Promise(resolve => setTimeout(resolve, 0))
    await composer.loadReplyDraft(key, { message: 44, draftId: 'b@exemple.fr' }, { replace: true })
    releaseFirst()
    await first
    expect(composer.replies[key]!.body).toBe('Dernier choisi')
  })

  it('revenir au brouillon affiché pendant la reprise d’un autre annule celle-ci', async () => {
    const draft = (id: string, body: string) => ({ draftId: id, accountId: 2, from: null, to: [], cc: [], bcc: [], subject: 'Re: Fil', body, replyTo: 7, replyToHeader: 'm7@exemple.fr', attachments: [] })
    backend.serverDrafts[43] = draft('a@exemple.fr', 'Affiché')
    backend.serverDrafts[44] = draft('b@exemple.fr', 'Lent')
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.loadReplyDraft(key, { message: 43, draftId: 'a@exemple.fr' }, { replace: true })
    let release!: () => void
    backend.openGates[44] = new Promise(resolve => (release = resolve))
    const slow = composer.loadReplyDraft(key, { message: 44, draftId: 'b@exemple.fr' }, { replace: true })
    await new Promise(resolve => setTimeout(resolve, 0))
    await composer.loadReplyDraft(key, { message: 43, draftId: 'a@exemple.fr' }, { replace: true })
    release()
    await slow
    expect(composer.replies[key]!.body).toBe('Affiché')
  })

  it('un rechargement du fil pendant la reprise d’un brouillon choisi ne le remplace pas par le plus récent', async () => {
    const draft = (id: string, body: string) => ({ draftId: id, accountId: 2, from: null, to: [], cc: [], bcc: [], subject: 'Re: Fil', body, replyTo: 7, replyToHeader: 'm7@exemple.fr', attachments: [] })
    backend.serverDrafts[43] = draft('a@exemple.fr', 'Choisi')
    backend.serverDrafts[44] = draft('b@exemple.fr', 'Plus récent')
    let release!: () => void
    backend.openGates[43] = new Promise(resolve => (release = resolve))
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    const chosen = composer.loadReplyDraft(key, { message: 43, draftId: 'a@exemple.fr' }, { replace: true })
    await new Promise(resolve => setTimeout(resolve, 0))
    // Le fil rechargé par la synchro redemande d'office son brouillon le plus récent.
    await composer.loadReplyDraft(key, { message: 44, draftId: 'b@exemple.fr' })
    release()
    await chosen
    expect(composer.replies[key]!.body).toBe('Choisi')
  })

  it('un nouveau message déjà envoyé ne se reprend pas depuis sa copie restée sur le serveur', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour' })
    await composer.saveDraft(composer.fresh!)
    await composer.send(composer.fresh!)
    backend.serverDrafts[40] = { draftId: 'd1@exemple.fr', accountId: 2, from: null, to: ['julien@exemple.fr'], cc: [], bcc: [], subject: '', body: 'Bonjour', replyTo: null, replyToHeader: null, attachments: [] }

    await expect(composer.resumeNew(40, 'd1@exemple.fr')).rejects.toThrow(/déjà été envoyé/)
    // Sans identifiant dans la liste, c'est la lecture qui le révèle.
    await expect(composer.resumeNew(40, null)).rejects.toThrow(/déjà été envoyé/)
    expect(composer.fresh).toBeNull()
    expect(composer.composingNew).toBe(false)
  })

  it('l’enregistrement demandé pendant un envoi qui échoue est fait ensuite', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour' })
    let release!: () => void
    backend.gate = new Promise(resolve => (release = resolve))
    backend.failure = 'serveur injoignable'
    const sending = composer.send(composer.fresh!)
    await composer.saveDraft(composer.fresh!)
    expect(backend.saved, 'pas pendant l’envoi').toEqual([])
    release()
    await expect(sending).rejects.toBe('serveur injoignable')
    await vi.waitFor(() => expect(backend.saved.map(s => s.body)).toEqual(['Bonjour']))
  })

  it('de deux nouveaux messages repris coup sur coup, le dernier l’emporte, quel que soit l’ordre des réponses', async () => {
    const draft = (id: string, body: string) => ({ draftId: id, accountId: 2, from: null, to: [], cc: [], bcc: [], subject: 'Projet', body, replyTo: null, replyToHeader: null, attachments: [] })
    backend.serverDrafts[40] = draft('a@exemple.fr', 'Premier choisi')
    backend.serverDrafts[41] = draft('b@exemple.fr', 'Dernier choisi')
    let releaseFirst!: () => void
    let releaseLast!: () => void
    backend.openGates[40] = new Promise(resolve => (releaseFirst = resolve))
    backend.openGates[41] = new Promise(resolve => (releaseLast = resolve))
    const composer = useComposerStore()
    const first = composer.resumeNew(40, 'a@exemple.fr')
    const last = composer.resumeNew(41, 'b@exemple.fr')
    releaseFirst()
    await first
    releaseLast()
    await last
    expect(composer.fresh!.body).toBe('Dernier choisi')

    // Dans l'autre ordre aussi.
    backend.serverDrafts[42] = draft('c@exemple.fr', 'Encore un')
    backend.openGates[42] = new Promise(resolve => (releaseFirst = resolve))
    backend.openGates[40] = Promise.resolve()
    const slow = composer.resumeNew(42, 'c@exemple.fr')
    await composer.resumeNew(40, 'a@exemple.fr')
    releaseFirst()
    await slow
    expect(composer.fresh!.body).toBe('Premier choisi')
  })

  it('un brouillon repris dont le message d’origine a disparu prépare de nouveau sa réponse', async () => {
    backend.serverDrafts[45] = { draftId: 'o@exemple.fr', accountId: 2, from: null, to: ['julien@exemple.fr'], cc: [], bcc: [], subject: 'Re: Fil', body: 'Orphelin', replyTo: null, replyToHeader: null, attachments: [] }
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    await composer.loadReplyDraft(key, { message: 45, draftId: 'o@exemple.fr' }, { replace: true })
    expect(composer.replies[key]).toMatchObject({ body: 'Orphelin', replyTo: null, replyToHeader: null, ready: false })
  })

  it('à la fermeture, tout ce qui attend son enregistrement automatique est rangé', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Nouveau'
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    composer.replies[key]!.body = 'Réponse'
    await composer.flushDrafts()
    expect(backend.saved.map(s => s.body).sort()).toEqual(['Nouveau', 'Réponse'])
  })

  it('l’ancienne copie d’un brouillon changé de compte se retire au prochain essai, sans bloquer la suite', async () => {
    backend.serverDrafts[40] = { draftId: 'x@exemple.fr', accountId: 1, from: null, to: [], cc: [], bcc: [], subject: 'Autre', body: 'Autre', replyTo: null, replyToHeader: null, attachments: [] }
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    await composer.saveDraft(composer.fresh!)
    composer.fresh!.accountId = 1
    backend.savedId = 'd2@exemple.fr'
    backend.discardFails = true
    await composer.saveDraft(composer.fresh!)
    expect(composer.fresh!.saveError).toContain('ancienne copie')

    backend.discardFails = false
    await composer.saveDraft(composer.fresh!)
    expect(backend.discarded).toEqual([[2, 'd1@exemple.fr']])
    expect(composer.fresh!.saveError).toBeNull()

    // Le contenu est rangé sur le nouveau compte : un reste sur l'ancien n'empêche pas d'ouvrir un autre brouillon.
    composer.fresh!.accountId = 2
    backend.savedId = 'd3@exemple.fr'
    backend.discardFails = true
    await composer.saveDraft(composer.fresh!)
    await composer.resumeNew(40, 'x@exemple.fr')
    expect(composer.fresh!.body).toBe('Autre')
  })

  it('ouvrir autre chose pendant la reprise d’un brouillon l’annule', async () => {
    backend.serverDrafts[40] = { draftId: 'x@exemple.fr', accountId: 2, from: null, to: [], cc: [], bcc: [], subject: 'Lent', body: 'Lent', replyTo: null, replyToHeader: null, attachments: [] }
    let release!: () => void
    backend.openGates[40] = new Promise(resolve => (release = resolve))
    const composer = useComposerStore()
    const resuming = composer.resumeNew(40, 'x@exemple.fr')
    await new Promise(resolve => setTimeout(resolve, 0))
    // La lecture d'un message ferme la rédaction.
    composer.closeNew()
    release()
    await resuming
    expect(composer.composingNew).toBe(false)
    expect(composer.fresh).toBeNull()
  })

  it('supprimer le message affiché pendant la reprise d’un autre brouillon annule la reprise', async () => {
    backend.serverDrafts[40] = { draftId: 'x@exemple.fr', accountId: 2, from: null, to: [], cc: [], bcc: [], subject: 'Lent', body: 'Lent', replyTo: null, replyToHeader: null, attachments: [] }
    let release!: () => void
    backend.openGates[40] = new Promise(resolve => (release = resolve))
    const composer = useComposerStore()
    composer.openNew()
    const resuming = composer.resumeNew(40, 'x@exemple.fr')
    await new Promise(resolve => setTimeout(resolve, 0))
    await composer.discardNew()
    release()
    await resuming
    expect(composer.composingNew).toBe(false)
    expect(composer.fresh).toBeNull()
  })

  it('les copies restées sur plusieurs comptes quittés sont toutes réessayées', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    await composer.saveDraft(composer.fresh!)
    backend.discardFails = true
    composer.fresh!.accountId = 1
    backend.savedId = 'd2@exemple.fr'
    await composer.saveDraft(composer.fresh!)
    composer.fresh!.accountId = 3
    backend.savedId = 'd3@exemple.fr'
    await composer.saveDraft(composer.fresh!)

    backend.discardFails = false
    await composer.saveDraft(composer.fresh!)
    expect(backend.discarded.map(([account, id]) => `${account}:${id}`).sort()).toEqual(['1:d2@exemple.fr', '2:d1@exemple.fr'])
  })

  /** Nouveau message rangé sur le compte 2, passé sur le compte 1 sans pouvoir retirer la copie du 2. */
  async function movedWithCopyLeft() {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour' })
    await composer.saveDraft(composer.fresh!)
    backend.discardFails = true
    composer.fresh!.accountId = 1
    backend.savedId = 'd2@exemple.fr'
    await composer.saveDraft(composer.fresh!)
    return composer
  }

  it('l’avertissement de la copie restée tient tant qu’elle n’est pas retirée', async () => {
    const composer = await movedWithCopyLeft()
    composer.fresh!.body = 'Bonjour, Julien'
    await composer.saveDraft(composer.fresh!)
    expect(composer.fresh!.saveError).toContain('ancienne copie')

    backend.discardFails = false
    composer.fresh!.body = 'Bonjour Julien'
    await composer.saveDraft(composer.fresh!)
    expect(composer.fresh!.saveError).toBeNull()
  })

  it('abandonner le brouillon retire aussi les copies restées sur les comptes quittés', async () => {
    const composer = await movedWithCopyLeft()
    backend.discardFails = false
    await composer.discardNew()
    expect(backend.discarded).toEqual([[1, 'd2@exemple.fr'], [2, 'd1@exemple.fr']])
  })

  it('abandonner le brouillon signale une copie restée qui ne peut toujours pas être retirée', async () => {
    const composer = await movedWithCopyLeft()
    backend.discardFails = 2
    await expect(composer.discardNew()).rejects.toThrow(/ancienne copie.*hors ligne/)
    expect(backend.discarded).toEqual([[1, 'd2@exemple.fr']])
    expect(composer.fresh).toBeNull()
  })

  it('envoyer retire aussi les copies restées, et signale celles qui restent', async () => {
    const sent = await movedWithCopyLeft()
    backend.discardFails = false
    await expect(sent.send(sent.fresh!)).resolves.toBeNull()
    expect(backend.discarded).toEqual([[2, 'd1@exemple.fr'], [1, 'd2@exemple.fr']])

    setActivePinia(createPinia())
    useMailStore().accounts = [{ id: 1, kind: 'imap', email: 'moi@perso.fr', label: 'Perso' }, { id: 2, kind: 'imap', email: 'moi@travail.fr', label: 'Travail' }] as never
    useMailStore().prefs.accounts = [2]
    backend.discarded = []
    backend.savedId = 'd1@exemple.fr'
    const kept = await movedWithCopyLeft()
    await expect(kept.send(kept.fresh!)).resolves.toContain('ancienne copie')
    expect(kept.fresh).toBeNull()
  })

  it('un brouillon suit son compte : changer de compte le range sur le nouveau et le retire de l’ancien', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    await composer.saveDraft(composer.fresh!)
    composer.fresh!.accountId = 1
    backend.savedId = 'd2@exemple.fr'
    await composer.saveDraft(composer.fresh!)
    expect(backend.saved.at(-1)).toEqual({ draftId: null, body: 'Bonjour', to: [], accountId: 1 })
    expect(backend.discarded).toEqual([[2, 'd1@exemple.fr']])
    await composer.discardNew()
    expect(backend.discarded.at(-1)).toEqual([1, 'd2@exemple.fr'])
  })

  it('passé sur un compte qui ne garde pas de brouillons, il reste sur l’ancien', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    await composer.saveDraft(composer.fresh!)
    composer.fresh!.accountId = 1
    backend.savedId = null
    await composer.saveDraft(composer.fresh!)
    expect(backend.discarded).toEqual([])
    expect(composer.fresh).toMatchObject({ draftId: 'd1@exemple.fr', draftAccount: 2 })
    // Ce qui s'écrit ensuite n'est rangé nulle part : la rédaction ne l'annonce pas comme enregistré.
    composer.fresh!.body = 'Bonjour, Julien'
    await composer.saveDraft(composer.fresh!)
    expect(composer.fresh).toMatchObject({ savedAt: null, saveError: expect.stringContaining('ne garde pas de brouillons') })

    // Revenu sur l'ancien compte : la version courante y est rangée.
    composer.fresh!.accountId = 2
    backend.savedId = 'd1@exemple.fr'
    await composer.saveDraft(composer.fresh!)
    expect(composer.fresh!.saveError).toBeNull()
    expect(composer.fresh!.savedAt).not.toBeNull()
  })

  it('une réponse dont la suppression a échoué peut être reprise', async () => {
    backend.serverDrafts[41] = { draftId: 'd1@exemple.fr', accountId: 2, from: null, to: ['julien@exemple.fr'], cc: [], bcc: [], subject: 'Re: message 7', body: 'Oui', replyTo: 7, replyToHeader: 'm7@exemple.fr', attachments: [] }
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    composer.replies[key]!.body = 'Oui'
    await composer.saveDraft(composer.replies[key]!)
    backend.discardFails = true
    await expect(composer.discardReply(key)).rejects.toThrow(/hors ligne/)
    await composer.loadReplyDraft(key, { message: 41, draftId: 'd1@exemple.fr' }, { replace: true })
    expect(composer.replies[key]!.body).toBe('Oui')
  })

  it('une réponse seulement préparée (destinataires, objet) ne se range pas sur le serveur', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    await composer.saveDraft(composer.replies[key]!)
    expect(backend.saved).toEqual([])
    composer.replies[key]!.body = 'Oui'
    await composer.saveDraft(composer.replies[key]!)
    expect(backend.saved.map(s => s.body)).toEqual(['Oui'])
  })

  it('ce qui est tapé pendant la préparation de la réponse se range', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    const preparing = composer.prepareReply(key, message(7))
    composer.replies[key]!.body = 'Oui'
    await preparing
    await composer.saveDraft(composer.replies[key]!)
    expect(backend.saved.map(s => s.body)).toEqual(['Oui'])
  })

  it('changer de compte puis envoyer retire le brouillon resté sur l’ancien', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour' })
    await composer.saveDraft(composer.fresh!)
    composer.fresh!.accountId = 1
    await composer.send(composer.fresh!)
    expect(backend.sent).toMatchObject([{ accountId: 1, draftId: null }])
    expect(backend.discarded).toEqual([[2, 'd1@exemple.fr']])
  })

  it('ce qui change pendant la reprise d’un autre brouillon est rangé avant le remplacement', async () => {
    backend.serverDrafts[40] = { draftId: 'x@exemple.fr', accountId: 2, from: null, to: [], cc: [], bcc: [], subject: 'Autre', body: 'Autre', replyTo: null, replyToHeader: null, attachments: [] }
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Un'
    let release!: () => void
    backend.openGate = new Promise((resolve) => {
      release = resolve
    })
    const resuming = composer.resumeNew(40, 'x@exemple.fr')
    await new Promise(resolve => setTimeout(resolve, 0))
    composer.fresh!.body = 'Un, puis deux'
    release()
    await resuming
    expect(backend.saved.map(s => s.body)).toEqual(['Un', 'Un, puis deux'])
    expect(composer.fresh!.body).toBe('Autre')
  })

  it('supprimer une réponse la vide et retire son brouillon', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    composer.replies[key]!.body = 'Oui'
    await composer.saveDraft(composer.replies[key]!)
    await composer.discardReply(key)
    expect(backend.discarded).toEqual([[2, 'd1@exemple.fr']])
    expect(composer.replies[key]).toMatchObject({ body: '', draftId: null, ready: false })
  })

  it('une réponse envoyée laisse place à une nouvelle, vide', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    composer.replies[key]!.body = 'Oui, **jeudi**.'
    await composer.send(composer.replies[key]!)
    expect(backend.sent).toEqual([{
      accountId: 2,
      from: 'hello@alex.example',
      to: ['Julien <julien@exemple.fr>'],
      cc: ['"Martin, Marie" <marie@exemple.fr>'],
      bcc: [],
      subject: 'Re: message 7',
      body: 'Oui, **jeudi**.',
      replyTo: 7,
      replyToHeader: 'm7@exemple.fr',
      attachments: [],
      draftId: null,
    }])
    expect(composer.replies[key]).toMatchObject({ body: '', ready: false })
    expect(composer.sending).toBe(false)
  })

  it('joint les fichiers choisis une fois chacun, et les envoie par leur chemin', async () => {
    const composer = useComposerStore()
    composer.openNew()
    await composer.attach(composer.fresh!)
    await composer.attach(composer.fresh!)
    expect(composer.fresh!.attachments.map(a => a.name)).toEqual(['devis.pdf'])
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'] })
    await composer.send(composer.fresh!)
    expect(backend.sent).toMatchObject([{ body: '', attachments: ['/Users/moi/devis.pdf'] }])
  })

  it('une image collée prend la place réservée au collage, et ne part que si le texte l’affiche encore', async () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    const png = () => new Blob([new Uint8Array([0x89, 0x50])], { type: 'image/png' })
    draft.body = 'Voici\n![…](cid:pasting-1)\n![…](cid:pasting-2)\nMerci'
    await composer.pasteImage(draft, png(), 'pasting-1', 'capture')
    await composer.pasteImage(draft, png(), 'pasting-2', 'capture')
    expect(draft.body).toBe('Voici\n![capture](cid:image-000000000001.png)\n![capture](cid:image-000000000002.png)\nMerci')
    expect(draft.attachments.map(a => [a.name, a.pasted])).toEqual([['image-000000000001.png', true], ['image-000000000002.png', true]])
    draft.body = 'Voici\n![capture](cid:image-000000000001.png)\nMerci'
    Object.assign(draft, { to: ['julien@exemple.fr'] })
    await composer.send(draft)
    expect(backend.sent).toMatchObject([{ attachments: ['/cache/1'] }])
  })

  it('un fichier choisi part toujours, même nommé comme une image collée', async () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    draft.attachments.push({ path: '/Users/moi/image-0123456789ab.png', name: 'image-0123456789ab.png', size: 4 })
    Object.assign(draft, { to: ['julien@exemple.fr'], body: 'Ci-joint' })
    await composer.send(draft)
    expect(backend.sent).toMatchObject([{ attachments: ['/Users/moi/image-0123456789ab.png'] }])
  })

  it('pendant un collage, l’envoi attend : il partirait sans l’image', async () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    Object.assign(draft, { to: ['julien@exemple.fr'], body: 'Voici\n![…](cid:pasting-1)\n' })
    let release!: () => void
    backend.pasteGate = new Promise(resolve => (release = resolve))
    const pasting = composer.pasteImage(draft, new Blob([new Uint8Array([1])], { type: 'image/png' }), 'pasting-1', 'capture')
    await Promise.resolve()
    expect(draft.pasting).toBe(1)
    await expect(composer.send(draft)).rejects.toThrow()
    expect(backend.sent).toEqual([])
    release()
    await pasting
    expect(draft.pasting).toBe(0)
  })

  it('quitter ou reprendre un autre brouillon attend la fin des collages : l’image est enregistrée', async () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    draft.body = 'Voici\n![…](cid:pasting-1)\n'
    let release!: () => void
    backend.pasteGate = new Promise(resolve => (release = resolve))
    const pasting = composer.pasteImage(draft, new Blob([new Uint8Array([1])], { type: 'image/png' }), 'pasting-1', 'capture')
    const flushing = composer.flushDrafts()
    await Promise.resolve()
    release()
    await pasting
    await flushing
    expect(backend.saved.at(-1)?.body).toBe('Voici\n![capture](cid:image-000000000001.png)\n')

    backend.serverDrafts[40] = { draftId: 'x@exemple.fr', accountId: 1, from: null, to: [], cc: [], bcc: [], subject: 'Autre', body: 'Autre', replyTo: null, replyToHeader: null, attachments: [] }
    draft.body += 'Et encore\n![…](cid:pasting-2)\n'
    backend.pasteGate = new Promise(resolve => (release = resolve))
    const second = composer.pasteImage(draft, new Blob([new Uint8Array([1])], { type: 'image/png' }), 'pasting-2', 'capture')
    const resuming = composer.resumeNew(40, 'x@exemple.fr')
    await Promise.resolve()
    release()
    await second
    await resuming
    expect(backend.saved.at(-1)?.body).toContain('![capture](cid:image-000000000002.png)')
  })

  it('un enregistrement demandé pendant un collage (rédaction fermée, autre fil) attend l’image', async () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    Object.assign(draft, { to: ['julien@exemple.fr'], body: 'Voici\n![…](cid:pasting-1)\n' })
    let release!: () => void
    backend.pasteGate = new Promise(resolve => (release = resolve))
    const pasting = composer.pasteImage(draft, new Blob([new Uint8Array([1])], { type: 'image/png' }), 'pasting-1', 'capture')
    const saving = composer.saveDraft(draft)
    await Promise.resolve()
    release()
    await pasting
    await saving
    expect(backend.saved.map(d => d.body)).toEqual(['Voici\n![capture](cid:image-000000000001.png)\n'])
  })

  it('une réponse réunie à une autre pendant un collage reçoit l’image', async () => {
    const composer = useComposerStore()
    const a = composer.replies[composer.reply(thread(2, 3))!]!
    a.body = 'Réponse au fil A'
    const b = composer.replies[composer.reply(thread(2, 5))!]!
    b.body = 'Réponse au fil B\n![…](cid:pasting-1)'
    let release!: () => void
    backend.pasteGate = new Promise(resolve => (release = resolve))
    const pasting = composer.pasteImage(b, new Blob([new Uint8Array([1])], { type: 'image/png' }), 'pasting-1', 'capture')
    await Promise.resolve()

    const kept = composer.replies[composer.reply(thread(2, 3, 5, 8))!]!
    expect(kept.pasting, 'l’envoi attend toujours').toBe(1)
    release()
    await pasting
    expect(kept.body).toBe('Réponse au fil A\n\nRéponse au fil B\n![capture](cid:image-000000000001.png)')
    expect(kept.attachments.map(f => f.name)).toEqual(['image-000000000001.png'])
    expect(kept.pasting).toBe(0)
  })

  it('retirer une image collée l’enlève du texte, sous toutes ses formes, puis du message ; encore citée, elle reste', () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    draft.attachments.push({ path: '/cache/1', name: 'image-000000000001.png', size: 4, pasted: true })
    draft.body = 'Voici ![capture][c]\n\n[c]: cid:image-000000000001.png\n'
    expect(composer.detach(draft, '/cache/1')).toBe(true)
    expect(draft.body).toBe('Voici \n\n')
    // Le fichier reste au brouillon, sans partir : une annulation peut ramener l'image dans le texte.
    expect(draft.attachments.map(f => f.path)).toEqual(['/cache/1'])

    draft.attachments.push({ path: '/cache/2', name: 'image-000000000002.png', size: 4, pasted: true })
    draft.body = 'Voir [le lien](cid:image-000000000002.png)'
    expect(composer.detach(draft, '/cache/2')).toBe(false)
    expect(draft.attachments.map(f => f.path)).toEqual(['/cache/1', '/cache/2'])
  })

  it('une image retirée puis ramenée par une annulation repart avec son fichier', async () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    const body = 'Voici\n![capture](cid:image-000000000001.png)\n'
    draft.attachments.push({ path: '/cache/1', name: 'image-000000000001.png', size: 4, pasted: true })
    Object.assign(draft, { to: ['julien@exemple.fr'], body })
    composer.detach(draft, '/cache/1')
    expect(draft.body).toBe('Voici\n')
    draft.body = body
    await composer.send(draft)
    expect(backend.sent).toMatchObject([{ attachments: ['/cache/1'] }])
  })

  it('une image collée puis retirée ne laisse rien à garder', async () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    draft.body = '![…](cid:pasting-1)\n'
    await composer.pasteImage(draft, new Blob([new Uint8Array([1])], { type: 'image/png' }), 'pasting-1', 'capture')
    composer.detach(draft, draft.attachments[0]!.path)
    expect(draft.body.trim()).toBe('')
    await composer.flushDrafts()
    expect(backend.saved).toEqual([])
  })

  it('un enregistrement attend aussi un collage commencé pendant qu’il attendait', async () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    const ticks = () => new Promise(resolve => setTimeout(resolve, 0))
    Object.assign(draft, { to: ['julien@exemple.fr'], body: 'Voici\n![…](cid:pasting-1)\n' })
    let first!: () => void
    backend.pasteGate = new Promise(resolve => (first = resolve))
    const pasting = composer.pasteImage(draft, new Blob([new Uint8Array([1])], { type: 'image/png' }), 'pasting-1', 'capture')
    await ticks()
    const saving = composer.saveDraft(draft)
    await ticks()
    let second!: () => void
    backend.pasteGate = new Promise(resolve => (second = resolve))
    draft.body += '![…](cid:pasting-2)\n'
    const again = composer.pasteImage(draft, new Blob([new Uint8Array([1])], { type: 'image/png' }), 'pasting-2', 'capture')
    await ticks()
    first()
    await pasting
    await ticks()
    expect(backend.saved, 'pas sans la seconde image').toEqual([])
    second()
    await again
    await saving
    expect(backend.saved.map(d => d.body)).toEqual(['Voici\n![capture](cid:image-000000000001.png)\n![capture](cid:image-000000000002.png)\n'])
  })

  it('l’éditeur reçoit l’image telle qu’elle part, allégée s’il le faut, pour son aperçu', async () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    draft.body = '![…](cid:pasting-1)'
    backend.fitted = new Blob([new Uint8Array([0xFF, 0xD8])], { type: 'image/jpeg' })
    const shown: unknown[] = []
    await composer.pasteImage(draft, new Blob([new Uint8Array([0x89, 0x50])], { type: 'image/png' }), 'pasting-1', 'capture', (_target, _place, name, image) => shown.push([name, image]))
    expect(shown).toEqual([['image-000000000001.jpeg', backend.fitted]])
  })

  it('une image trop lourde pour être affichée (GIF animé) n’est pas collée, et le dit', async () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    draft.body = 'Voici\n![…](cid:pasting-1)\nMerci'
    backend.fitted = new Blob([new Uint8Array(3 * 1024 * 1024)], { type: 'image/gif' })
    await expect(composer.pasteImage(draft, backend.fitted, 'pasting-1', 'capture')).rejects.toThrow(/3 Mo/)
    expect(draft.body).toBe('Voici\nMerci')
    expect(draft.attachments).toEqual([])
    expect(backend.pastes).toBe(0)
  })

  it('un collage qui échoue retire sa place réservée', async () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    draft.body = 'Voici\n![…](cid:pasting-1)\nMerci'
    backend.pasteGate = Promise.reject(new Error('Image illisible'))
    await expect(composer.pasteImage(draft, new Blob([new Uint8Array([1])], { type: 'image/png' }), 'pasting-1', 'capture')).rejects.toThrow(/illisible/)
    expect(draft.body).toBe('Voici\nMerci')
    expect(draft.attachments).toEqual([])
    expect(draft.pasting).toBe(0)
  })

  it('l’éditeur qui affiche le brouillon règle la place réservée avant le texte, réussite comme échec', async () => {
    const composer = useComposerStore()
    composer.openNew()
    const draft = composer.fresh!
    draft.body = '![…](cid:pasting-1)\n![…](cid:pasting-2)'
    const settled: unknown[] = []
    // L'éditeur fait lui-même le remplacement : le texte qu'il renvoie est déjà à jour.
    const settle = (target: typeof draft, place: string, name: string | null) => {
      settled.push([target === draft, place, name, target.attachments.length])
      target.body = target.body.replace(`![…](cid:${place})`, name ? `![capture](cid:${name})` : '')
    }
    await composer.pasteImage(draft, new Blob([new Uint8Array([1])], { type: 'image/png' }), 'pasting-1', 'capture', settle)
    backend.pasteGate = Promise.reject(new Error('Image illisible'))
    await expect(composer.pasteImage(draft, new Blob([new Uint8Array([1])], { type: 'image/png' }), 'pasting-2', 'capture', settle)).rejects.toThrow(/illisible/)
    expect(settled).toEqual([[true, 'pasting-1', 'image-000000000001.png', 1], [true, 'pasting-2', null, 1]])
    expect(draft.body).toBe('![capture](cid:image-000000000001.png)\n')
  })

  it('un brouillon repris reconnaît ses images collées à leur place dans le texte', async () => {
    backend.serverDrafts[40] = { draftId: 'x@exemple.fr', accountId: 1, from: null, to: [], cc: [], bcc: [], subject: 'Projet', body: 'Voici\n![capture](cid:image-0123456789ab.png)', replyTo: null, replyToHeader: null, attachments: [{ path: '/cache/a/image-0123456789ab.png', name: 'image-0123456789ab.png', size: 4 }, { path: '/cache/a/devis.pdf', name: 'devis.pdf', size: 4 }] }
    const composer = useComposerStore()
    await composer.resumeNew(40, 'x@exemple.fr')
    expect(composer.fresh!.attachments.map(a => [a.name, a.pasted ?? false])).toEqual([['image-0123456789ab.png', true], ['devis.pdf', false]])
  })

  it('ce qui change pendant l’envoi n’est pas effacé avec le message parti', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour' })
    let release!: () => void
    backend.gate = new Promise(resolve => (release = resolve))
    const sending = composer.send(composer.fresh!)
    composer.fresh!.body = 'Bonjour, et la suite'
    release()
    await sending
    expect(backend.sent).toMatchObject([{ body: 'Bonjour' }])
    expect(composer.fresh?.body).toBe('Bonjour, et la suite')
  })

  it('la réponse suivante se prépare d’elle-même, une seule fois à la fois', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    composer.replies[key]!.body = 'Oui'
    await composer.send(composer.replies[key]!)
    expect(composer.replies[key]!.ready).toBe(false)

    await Promise.all([composer.prepareReply(key, message(7)), composer.prepareReply(key, message(7))])
    expect(composer.replies[key]!.ready).toBe(true)
    expect(backend.replyDrafts).toBe(2)
  })

  it('le retrait d’un compte emporte ses brouillons, même si son identifiant revient', async () => {
    const composer = useComposerStore()
    const mail = useMailStore()
    const work = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(work, message(7))
    composer.replies[work]!.body = 'Réponse du compte Travail'
    const perso = composer.reply(thread(1, 3))!
    composer.replies[perso]!.body = 'Réponse du compte Perso'
    composer.openNew()
    composer.fresh!.body = 'Nouveau depuis Travail'

    // Compte 2 retiré, puis un autre compte reçoit le même identifiant, et ses fils les mêmes messages.
    mail.accounts = [{ id: 1, kind: 'imap', email: 'moi@perso.fr', label: 'Perso' }, { id: 2, kind: 'imap', email: 'autre@exemple.fr', label: 'Autre' }] as never
    await nextTick()
    expect(composer.replies[work]).toBeUndefined()
    expect(composer.replies[composer.reply(thread(2, 6, 7))!]).toMatchObject({ body: '', ready: false })
    expect(composer.replies[perso]?.body).toBe('Réponse du compte Perso')
    expect(composer.fresh).toBeNull()
  })

  it('une préparation en cours pendant le retrait ne ressuscite pas le brouillon', async () => {
    const composer = useComposerStore()
    const mail = useMailStore()
    const key = composer.reply(thread(2, 6, 7))!
    const preparing = composer.prepareReply(key, message(7))
    mail.accounts = [{ id: 1, kind: 'imap', email: 'moi@perso.fr', label: 'Perso' }] as never
    await nextTick()
    await preparing
    expect(composer.replies[key]).toBeUndefined()
  })

  it('un fil qui reprend l’identifiant d’un autre ne retrouve pas sa réponse', async () => {
    const composer = useComposerStore()
    const key = composer.reply({ accountId: 2, messages: [message(6), message(7)] })!
    await composer.prepareReply(key, message(7))
    composer.replies[key]!.body = 'Pour Julien'

    // Même identifiants SQLite, autres messages.
    const reused = { accountId: 2, messages: [{ id: 6, messageId: 'autre-6@x' }, { id: 7, messageId: 'autre-7@x' }] }
    expect(composer.replies[composer.reply(reused)!]).toMatchObject({ body: '', ready: false, to: [] })
  })

  it('le message auquel on répond est revérifié par son Message-ID', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))

    // Le message 7 a disparu du fil : la réponse se prépare de nouveau, l'identifiant 7 désignant peut-être un autre message.
    expect(composer.reply(thread(2, 6, 9))).toBe(key)
    expect(composer.replies[key]).toMatchObject({ ready: false, replyTo: null })

    // Il a changé d'identifiant SQLite : on le suit.
    await composer.prepareReply(key, message(9))
    expect(composer.reply({ accountId: 2, messages: [message(6), { id: 42, messageId: 'm9@exemple.fr' }] })).toBe(key)
    expect(composer.replies[key]!.replyTo).toBe(42)
  })

  it('une préparation dont le message a disparu entre-temps n’est pas appliquée', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    const preparing = composer.prepareReply(key, message(7))
    // La synchro retire le message 7 pendant la préparation.
    composer.reply(thread(2, 6))
    await preparing
    expect(composer.replies[key]).toMatchObject({ ready: false, replyTo: null, to: [] })
  })

  it('une préparation dont le message a changé d’identifiant est refaite', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    const preparing = composer.prepareReply(key, message(7))
    // Même message, autre identifiant : l'ancien peut désigner un autre message.
    composer.reply({ accountId: 2, messages: [message(6), { id: 42, messageId: 'm7@exemple.fr' }] })
    await preparing
    expect(composer.replies[key]!.ready).toBe(false)

    await composer.prepareReply(key, { id: 42, messageId: 'm7@exemple.fr' })
    expect(composer.replies[key]).toMatchObject({ ready: true, replyTo: 42 })
  })

  it('la réponse suit son message dans le fil qui absorbe le sien, affiché ou non', () => {
    const composer = useComposerStore()
    composer.replies[composer.reply(thread(2, 3))!]!.body = 'Réponse au fil A'
    composer.replies[composer.reply(thread(2, 5))!]!.body = 'Réponse au fil B'

    // A et B réunis : les deux réponses n'en font plus qu'une, rien n'est perdu.
    const merged = composer.reply(thread(2, 3, 5, 8))!
    expect(composer.replies[merged]?.body).toBe('Réponse au fil A\n\nRéponse au fil B')
    expect(Object.keys(composer.replies)).toEqual([merged])
  })

  /** Deux fils ayant chacun sa réponse rangée sur le serveur (d1, puis d2 dont l'enregistrement reste en cours), réunis. */
  async function mergedReplies() {
    const composer = useComposerStore()
    const first = composer.reply(thread(2, 3))!
    await composer.prepareReply(first, message(3))
    composer.replies[first]!.body = 'Réponse au fil A'
    await composer.saveDraft(composer.replies[first]!)
    const second = composer.reply(thread(2, 5))!
    await composer.prepareReply(second, message(5))
    composer.replies[second]!.body = 'Réponse au fil B'
    let release!: () => void
    backend.saveGate = new Promise(resolve => (release = resolve))
    backend.savedId = 'd2@exemple.fr'
    void composer.saveDraft(composer.replies[second]!)
    // L'enregistrement de B est parti vers le serveur.
    await new Promise(resolve => setTimeout(resolve, 0))
    const merged = composer.reply(thread(2, 3, 5, 8))!
    backend.saveGate = null
    release()
    return { composer, merged }
  }

  it('deux réponses rangées puis réunies : l’envoi retire les deux brouillons', async () => {
    const { composer, merged } = await mergedReplies()
    Object.assign(composer.replies[merged]!, { ready: true })
    await composer.send(composer.replies[merged]!)
    expect(backend.sent).toHaveLength(1)
    expect(backend.discarded).toEqual([[2, 'd2@exemple.fr'], [2, 'd1@exemple.fr']])
  })

  it('deux réponses réunies : le brouillon absorbé reste tant que la réponse fusionnée n’est pas rangée', async () => {
    const { composer, merged } = await mergedReplies()
    backend.saveGate = Promise.reject(new Error('hors ligne'))
    backend.saveGate.catch(() => {})
    await composer.saveDraft(composer.replies[merged]!)
    expect(backend.discarded).toEqual([])

    backend.saveGate = null
    backend.savedId = 'd1@exemple.fr'
    await composer.saveDraft(composer.replies[merged]!)
    expect(backend.saved.at(-1)).toMatchObject({ draftId: 'd1@exemple.fr', body: 'Réponse au fil A\n\nRéponse au fil B' })
    expect(backend.discarded).toEqual([[2, 'd2@exemple.fr']])
  })

  it('deux réponses rangées puis réunies : l’abandon retire les deux brouillons', async () => {
    const { composer, merged } = await mergedReplies()
    await composer.discardReply(merged)
    expect(backend.discarded).toEqual(expect.arrayContaining([[2, 'd1@exemple.fr'], [2, 'd2@exemple.fr']]))
    expect(backend.discarded).toHaveLength(2)
  })

  it('transférer ouvre un nouveau message avec l’original et ses pièces jointes, après avoir rangé celui en cours', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'En cours'
    composer.closeNew()
    await composer.forward(7)
    expect(backend.saved.map(s => s.body)).toEqual(['En cours'])
    expect(composer.composingNew).toBe(true)
    expect(composer.fresh).toMatchObject({ accountId: 1, to: [], subject: 'Tr : message 7', draftId: null, attachments: [{ name: 'devis.pdf' }] })
    expect(composer.fresh!.body).toContain('> Bonjour')
  })

  it('un nouveau message envoyé ferme la rédaction', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], subject: 'Salut', body: 'Bonjour' })
    await composer.send(composer.fresh!)
    expect(backend.sent).toHaveLength(1)
    expect(composer.fresh).toBeNull()
    expect(composer.composingNew).toBe(false)
  })

  it('un envoi réussi transmet ce qu’il faut quand même signaler', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour' })
    backend.warning = 'Le message est parti, mais sa copie n’a pas pu être rangée dans Envoyés.'
    await expect(composer.send(composer.fresh!)).resolves.toBe(backend.warning)
    expect(composer.fresh).toBeNull()
  })

  it('un envoi refusé garde le brouillon', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour' })
    backend.failure = 'Envoi impossible : authentification refusée'
    await expect(composer.send(composer.fresh!)).rejects.toBe(backend.failure)
    expect(composer.fresh?.body).toBe('Bonjour')
    expect(composer.composingNew).toBe(true)
    expect(composer.sending).toBe(false)
  })

  it('ouvrir un fil referme le nouveau message, sans le perdre', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    await useReaderStore().open(3)
    expect(composer.composingNew).toBe(false)
    expect(composer.fresh?.body).toBe('Bonjour')
  })
})
