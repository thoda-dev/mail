<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { CommandPaletteGroup, CommandPaletteItem } from '@nuxt/ui'
import type { Account_Serialize } from '~/bindings'

const open = defineModel<boolean>('open', { default: false })
const emit = defineEmits<{ about: [], addAccount: [], removeAccount: [account: Account_Serialize], signatures: [], blocked: [], groups: [], shortcuts: [], contacts: [], sendingAddresses: [] }>()

const { t } = useI18n()
const mail = useMailStore()
const composer = useComposerStore()
const reader = useReaderStore()
const forwarding = useForward()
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
    label: hit.subject || t('app.palette.noSubject'),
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

/** Actions sur le fil ouvert dans le drawer, s'il est visible. */
const threadItems = computed<CommandPaletteItem[]>(() => {
  const thread = reader.shownThread
  if (!thread) return []
  const senders = [...new Set(thread.messages.filter(m => !m.fromMe).map(m => m.from.email))]
  // Hors de la boîte de réception et des archives (mes envois seuls, un dossier personnel), il n'y a rien à archiver.
  const archiving = thread.archived
    ? [{ label: t('app.palette.restoreThread'), icon: 'i-lucide-inbox', onSelect: run(() => filing.restoreThread(thread)) }]
    : thread.inInbox
      ? [{ label: t('app.palette.archiveThread'), icon: 'i-lucide-archive', kbds: ['E'], onSelect: run(() => filing.archiveThread(thread)) }]
      : []
  const unread = thread.messages.some(m => m.unread)
  return [
    ...archiving,
    ...(forwarding.shown() === null ? [] : [{ label: t('app.palette.forward'), icon: 'i-lucide-forward', kbds: ['F'], onSelect: run(() => forwarding.forward(forwarding.shown()!)) }]),
    ...(deletable(thread) ? [{ label: t('app.palette.deleteThread'), icon: 'i-lucide-trash-2', kbds: ['#'], onSelect: run(() => filing.deleteThread(thread)) }] : []),
    unread
      ? { label: t('app.palette.markThreadRead'), icon: 'i-lucide-mail-open', kbds: ['U'], onSelect: run(() => reader.setUnread(null, false)) }
      : { label: t('app.palette.markThreadUnread'), icon: 'i-lucide-mail', kbds: ['U'], onSelect: run(() => reader.setUnread(null, true)) },
    ...(senders.length ? [{ label: t('app.palette.spamThread'), icon: 'i-lucide-shield-alert', onSelect: run(() => filing.spamThread(thread)) }] : []),
    ...senders.map(address => ({ label: t('app.palette.blockSender', { address }), icon: 'i-lucide-ban', onSelect: run(() => filing.blockSender(address)) })),
  ]
})

const groups = computed<CommandPaletteGroup<CommandPaletteItem>[]>(() => [
  {
    id: 'mails',
    label: t('app.palette.groups.mails'),
    // Déjà filtrés par la recherche plein texte.
    ignoreFilter: true,
    items: mailItems.value,
  },
  {
    id: 'actions',
    label: t('app.palette.groups.actions'),
    items: mail.hasAccounts ? [{ label: t('app.palette.newMessage'), icon: 'i-lucide-square-pen', kbds: ['C'], onSelect: run(composer.openNew) }] : [],
  },
  {
    id: 'thread',
    label: t('app.palette.groups.thread'),
    items: threadItems.value,
  },
  {
    id: 'accounts',
    label: t('app.palette.groups.accounts'),
    items: [
      ...(mail.hasAccounts ? [{ label: t('app.palette.syncNow'), icon: 'i-lucide-refresh-cw', onSelect: run(() => mail.syncNow()) }] : []),
      { label: t('app.palette.addAccount'), icon: 'i-lucide-user-plus', onSelect: run(() => emit('addAccount')) },
      { label: t('app.palette.contacts'), icon: 'i-lucide-contact', onSelect: run(() => emit('contacts')) },
      ...(mail.hasAccounts ? [{ label: t('app.palette.sendingAddresses'), icon: 'i-lucide-at-sign', onSelect: run(() => emit('sendingAddresses')) }] : []),
      ...(mail.hasAccounts ? [{ label: t('app.palette.accountGroups'), icon: 'i-lucide-folders', onSelect: run(() => emit('groups')) }] : []),
      ...(mail.hasAccounts ? [{ label: t('app.palette.signatures'), icon: 'i-lucide-signature', onSelect: run(() => emit('signatures')) }] : []),
      ...(mail.hasAccounts ? [{ label: t('app.palette.blockedSenders'), icon: 'i-lucide-ban', onSelect: run(() => emit('blocked')) }] : []),
      ...mail.accounts
        .filter(account => account.kind !== 'demo')
        .map(account => ({
          label: t('app.palette.removeAccount', { label: account.label }),
          suffix: account.email,
          icon: 'i-lucide-user-minus',
          onSelect: run(() => emit('removeAccount', account)),
        })),
    ],
  },
  {
    id: 'theme',
    label: t('app.palette.groups.theme'),
    items: [
      { label: t('app.palette.themeLight'), icon: 'i-lucide-sun', onSelect: run(() => { colorMode.preference = 'light' }) },
      { label: t('app.palette.themeDark'), icon: 'i-lucide-moon', onSelect: run(() => { colorMode.preference = 'dark' }) },
      { label: t('app.palette.themeSystem'), icon: 'i-lucide-monitor', onSelect: run(() => { colorMode.preference = 'system' }) },
    ],
  },
  {
    id: 'language',
    label: t('app.palette.groups.language'),
    items: [
      { label: t('app.palette.languageSystem'), icon: 'i-lucide-monitor', onSelect: run(() => mail.savePrefs({ language: 'system' })) },
      // Le nom de chaque langue reste écrit dans cette langue : on retrouve la sienne même sans lire l'autre.
      { label: t('app.palette.languageNamed', { name: 'Français' }), icon: 'i-lucide-languages', onSelect: run(() => mail.savePrefs({ language: 'fr' })) },
      { label: t('app.palette.languageNamed', { name: 'English' }), icon: 'i-lucide-languages', onSelect: run(() => mail.savePrefs({ language: 'en' })) },
    ],
  },
  {
    id: 'app',
    label: t('app.palette.groups.app'),
    items: [
      { label: t('app.palette.shortcuts'), icon: 'i-lucide-keyboard', kbds: ['?'], onSelect: run(() => emit('shortcuts')) },
      { label: t('app.palette.checkUpdates'), icon: 'i-lucide-refresh-cw', onSelect: run(updates.check) },
      { label: t('app.palette.about'), icon: 'i-lucide-info', onSelect: run(() => emit('about')) },
      mail.prefs.updateChannel === 'stable'
        ? { label: t('app.palette.betaChannel'), icon: 'i-lucide-flask-conical', onSelect: run(() => mail.savePrefs({ updateChannel: 'beta' })) }
        : { label: t('app.palette.stableChannel'), icon: 'i-lucide-shield-check', onSelect: run(() => mail.savePrefs({ updateChannel: 'stable' })) },
      mail.prefs.notifications
        ? { label: t('app.palette.notificationsOff'), icon: 'i-lucide-bell-off', onSelect: run(() => mail.savePrefs({ notifications: false })) }
        : { label: t('app.palette.notificationsOn'), icon: 'i-lucide-bell', onSelect: run(() => mail.savePrefs({ notifications: true })) },
    ],
  },
  {
    id: 'demo',
    label: t('app.palette.groups.demo'),
    items: mail.hasDemo
      ? [{ label: t('app.palette.clearDemo'), icon: 'i-lucide-trash', onSelect: run(mail.clearDemo) }]
      : [{ label: t('app.palette.loadDemo'), icon: 'i-lucide-sparkles', onSelect: run(mail.loadDemo) }],
  },
])
</script>

<template>
  <UModal
    v-model:open="open"
    :ui="{ content: 'top-24 translate-y-0 sm:max-w-[560px]' }"
    :title="t('app.palette.title')"
    :description="t('app.palette.description')"
  >
    <template #content>
      <UCommandPalette
        v-model:search-term="searchTerm"
        :groups="groups"
        :loading="search.loading"
        preserve-group-order
        :placeholder="t('app.palette.placeholder')"
        class="max-h-[520px]"
        @update:open="open = $event"
      >
        <template #empty>
          <div class="flex flex-col gap-1 px-4 py-6 text-center text-sm text-muted">
            <span>{{ search.loading ? t('app.palette.searching') : t('app.palette.noResult') }}</span>
            <i18n-t
              keypath="app.palette.refine"
              tag="span"
              class="text-xs"
            >
              <template #from>
                <code>{{ t('app.palette.operators.from') }}</code>
              </template>
              <template #in>
                <code>{{ t('app.palette.operators.in') }}</code>
              </template>
              <template #account>
                <code>{{ t('app.palette.operators.account') }}</code>
              </template>
            </i18n-t>
          </div>
        </template>
      </UCommandPalette>
    </template>
  </UModal>
</template>
