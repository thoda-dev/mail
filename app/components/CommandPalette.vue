<script setup lang="ts">
import type { CommandPaletteGroup, CommandPaletteItem } from '@nuxt/ui'
import type { Account_Serialize } from '~/bindings'

const open = defineModel<boolean>('open', { default: false })
const emit = defineEmits<{ about: [], addAccount: [], removeAccount: [account: Account_Serialize], signatures: [], blocked: [], groups: [], shortcuts: [], contacts: [], sendingAddresses: [] }>()

const mail = useMailStore()
const composer = useComposerStore()
const reader = useReaderStore()
const filing = useFiling()
const colorMode = useColorMode()
const updates = useUpdates()
const search = useSearchStore()
const searchTerm = ref('')

watch(searchTerm, term => search.setTerm(term))
// Rouverte, la palette repart d'une saisie vide.
watch(open, (isOpen) => {
  if (!isOpen) searchTerm.value = ''
})

/** Mails trouvés : le fil s'ouvre sur le message qui correspond. */
const mailItems = computed<CommandPaletteItem[]>(() => {
  const severalAccounts = mail.accounts.length > 1
  return search.hits.map(hit => ({
    label: hit.subject || '(sans objet)',
    suffix: [hit.sender, severalAccounts ? hit.accountLabel : null, formatListDate(hit.date)].filter(Boolean).join(' · '),
    icon: hit.unread ? 'i-lucide-mail' : 'i-lucide-mail-open',
    onSelect: run(() => reader.open(hit.threadId, hit.messageId)),
  }))
})

function run(action: () => unknown) {
  return () => {
    open.value = false
    action()
  }
}

/** Actions sur le fil ouvert dans le drawer. */
const threadItems = computed<CommandPaletteItem[]>(() => {
  const thread = reader.thread
  if (!thread) return []
  const senders = [...new Set(thread.messages.filter(m => !m.fromMe).map(m => m.from.email))]
  // Hors de la boîte de réception et des archives (mes envois seuls, un dossier personnel), il n'y a rien à archiver.
  const archiving = thread.archived
    ? [{ label: 'Remettre le fil dans la boîte de réception', icon: 'i-lucide-inbox', onSelect: run(() => filing.restoreThread(thread)) }]
    : thread.inInbox
      ? [{ label: 'Archiver le fil', icon: 'i-lucide-archive', kbds: ['E'], onSelect: run(() => filing.archiveThread(thread)) }]
      : []
  return [
    ...archiving,
    ...(senders.length ? [{ label: 'Signaler le fil comme spam', icon: 'i-lucide-shield-alert', onSelect: run(() => filing.spamThread(thread)) }] : []),
    ...senders.map(address => ({ label: `Bloquer ${address}`, icon: 'i-lucide-ban', onSelect: run(() => filing.blockSender(address)) })),
  ]
})

const groups = computed<CommandPaletteGroup<CommandPaletteItem>[]>(() => [
  {
    id: 'mails',
    label: 'Mails',
    // Déjà filtrés par la recherche plein texte.
    ignoreFilter: true,
    items: mailItems.value,
  },
  {
    id: 'actions',
    label: 'Actions',
    items: mail.hasAccounts ? [{ label: 'Nouveau message', icon: 'i-lucide-square-pen', kbds: ['C'], onSelect: run(composer.openNew) }] : [],
  },
  {
    id: 'thread',
    label: 'Fil ouvert',
    items: threadItems.value,
  },
  {
    id: 'accounts',
    label: 'Comptes',
    items: [
      ...(mail.hasAccounts ? [{ label: 'Synchroniser maintenant', icon: 'i-lucide-refresh-cw', onSelect: run(() => mail.syncNow()) }] : []),
      { label: 'Ajouter un compte', icon: 'i-lucide-user-plus', onSelect: run(() => emit('addAccount')) },
      { label: 'Contacts', icon: 'i-lucide-contact', onSelect: run(() => emit('contacts')) },
      ...(mail.hasAccounts ? [{ label: 'Adresses d’envoi des comptes', icon: 'i-lucide-at-sign', onSelect: run(() => emit('sendingAddresses')) }] : []),
      ...(mail.hasAccounts ? [{ label: 'Groupes de comptes', icon: 'i-lucide-folders', onSelect: run(() => emit('groups')) }] : []),
      ...(mail.hasAccounts ? [{ label: 'Signatures des comptes', icon: 'i-lucide-signature', onSelect: run(() => emit('signatures')) }] : []),
      ...(mail.hasAccounts ? [{ label: 'Expéditeurs bloqués', icon: 'i-lucide-ban', onSelect: run(() => emit('blocked')) }] : []),
      ...mail.accounts
        .filter(account => account.kind !== 'demo')
        .map(account => ({
          label: `Retirer le compte ${account.label}`,
          suffix: account.email,
          icon: 'i-lucide-user-minus',
          onSelect: run(() => emit('removeAccount', account)),
        })),
    ],
  },
  {
    id: 'theme',
    label: 'Thème',
    items: [
      { label: 'Thème : clair', icon: 'i-lucide-sun', onSelect: run(() => { colorMode.preference = 'light' }) },
      { label: 'Thème : sombre', icon: 'i-lucide-moon', onSelect: run(() => { colorMode.preference = 'dark' }) },
      { label: 'Thème : système', icon: 'i-lucide-monitor', onSelect: run(() => { colorMode.preference = 'system' }) },
    ],
  },
  {
    id: 'app',
    label: 'Application',
    items: [
      { label: 'Raccourcis clavier', icon: 'i-lucide-keyboard', kbds: ['?'], onSelect: run(() => emit('shortcuts')) },
      { label: 'Rechercher des mises à jour', icon: 'i-lucide-refresh-cw', onSelect: run(updates.check) },
      { label: 'À propos de Thoda Mail', icon: 'i-lucide-info', onSelect: run(() => emit('about')) },
      mail.prefs.updateChannel === 'stable'
        ? { label: 'Recevoir les versions bêta', icon: 'i-lucide-flask-conical', onSelect: run(() => mail.savePrefs({ updateChannel: 'beta' })) }
        : { label: 'Revenir aux versions stables', icon: 'i-lucide-shield-check', onSelect: run(() => mail.savePrefs({ updateChannel: 'stable' })) },
    ],
  },
  {
    id: 'demo',
    label: 'Démonstration',
    items: mail.hasDemo
      ? [{ label: 'Retirer les données de démonstration', icon: 'i-lucide-trash', onSelect: run(mail.clearDemo) }]
      : [{ label: 'Charger les données de démonstration', icon: 'i-lucide-sparkles', onSelect: run(mail.loadDemo) }],
  },
])
</script>

<template>
  <UModal
    v-model:open="open"
    :ui="{ content: 'top-24 translate-y-0 sm:max-w-[560px]' }"
    title="Palette de commandes"
    description="Rechercher un mail ou une commande"
  >
    <template #content>
      <UCommandPalette
        v-model:search-term="searchTerm"
        :groups="groups"
        :loading="search.loading"
        preserve-group-order
        placeholder="Rechercher un mail ou une commande…"
        class="max-h-[520px]"
        @update:open="open = $event"
      >
        <template #empty>
          <div class="flex flex-col gap-1 px-4 py-6 text-center text-sm text-muted">
            <span>{{ search.loading ? 'Recherche…' : 'Aucun résultat.' }}</span>
            <span class="text-xs">Affine avec <code>de:</code>, <code>dans:</code> (réception, archives, envoyés, spam…) ou <code>compte:</code>.</span>
          </div>
        </template>
      </UCommandPalette>
    </template>
  </UModal>
</template>
