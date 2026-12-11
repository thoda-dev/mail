<script setup lang="ts">
import type { CommandPaletteGroup, CommandPaletteItem } from '@nuxt/ui'
import type { Account_Serialize } from '~/bindings'

const open = defineModel<boolean>('open', { default: false })
const emit = defineEmits<{ about: [], addAccount: [], removeAccount: [account: Account_Serialize], signatures: [], blocked: [] }>()

const mail = useMailStore()
const composer = useComposerStore()
const reader = useReaderStore()
const filing = useFiling()
const colorMode = useColorMode()
const updates = useUpdates()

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
      ? [{ label: 'Archiver le fil', icon: 'i-lucide-archive', onSelect: run(() => filing.archiveThread(thread)) }]
      : []
  return [
    ...archiving,
    ...(senders.length ? [{ label: 'Signaler le fil comme spam', icon: 'i-lucide-shield-alert', onSelect: run(() => filing.spamThread(thread)) }] : []),
    ...senders.map(address => ({ label: `Bloquer ${address}`, icon: 'i-lucide-ban', onSelect: run(() => filing.blockSender(address)) })),
  ]
})

// La recherche de mails (FTS5, opérateurs de:, dans:, compte:) arrive au jalon 5.
const groups = computed<CommandPaletteGroup<CommandPaletteItem>[]>(() => [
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
    description="Rechercher une commande"
  >
    <template #content>
      <UCommandPalette
        :groups="groups"
        placeholder="Rechercher une commande…"
        class="max-h-[520px]"
        @update:open="open = $event"
      />
    </template>
  </UModal>
</template>
