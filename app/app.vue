<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { commands, events } from '~/bindings'
import type { Account_Serialize } from '~/bindings'
import { en as uiEn, fr as uiFr } from '@nuxt/ui/locale'
import { unsavedWarning } from '~/stores/composer'

const mail = useMailStore()
const reader = useReaderStore()
const composer = useComposerStore()
const signaturesOpen = ref(false)
const blockedOpen = ref(false)
const groupsOpen = ref(false)
const shortcutsOpen = ref(false)
const contactsOpen = ref(false)
const sendingAddressesOpen = ref(false)
const paletteOpen = ref(false)
const aboutOpen = ref(false)
const addAccountOpen = ref(false)
const removing = ref<Account_Serialize | null>(null)
const removeOpen = ref(false)

function askRemove(account: Account_Serialize) {
  removing.value = account
  removeOpen.value = true
}

useNativeTheme()
useUpdates()
useDockBadge(() => mail.unreadByAccount)

const overlays = useOverlay().overlays
/** Une fenêtre ouverte (confirmations comprises) garde ses touches : Échap la ferme sans fermer la lecture. */
const dialogOpen = computed(() => paletteOpen.value || aboutOpen.value || addAccountOpen.value || removeOpen.value || signaturesOpen.value || blockedOpen.value || groupsOpen.value || shortcutsOpen.value || contactsOpen.value || sendingAddressesOpen.value || overlays.some(o => o.isOpen))

const filing = useFiling()
const forwarding = useForward()
const openRow = useOpenRow()
const shown = useShown()
const confirm = useConfirm()
const { locale, t } = useI18n()
/** Textes internes de Nuxt UI (fermer, rechercher…) dans la langue de l'appli. */
const uiLocale = computed(() => (locale.value === 'en' ? uiEn : uiFr))

/** Fil suivant ou précédent de la liste, ouvert à la place de l'actuel. */
function openNeighbour(delta: 1 | -1) {
  const row = neighbourRow(mail.rows, shownPosition(mail.rows, shown.value), delta)
  if (row) void openRow(row)
}

function showGroup(key: number) {
  const selection = hotkeySelection(key, mail.groups, mail.accounts)
  if (selection !== undefined) void mail.setAccounts(selection)
}

/** Touches de la liste et de la lecture : sans effet quand une fenêtre est ouverte. */
function whenFree(action: () => unknown) {
  return () => {
    if (!dialogOpen.value) action()
  }
}

function deleteShown() {
  const thread = reader.shownThread
  if (thread && deletable(thread)) void filing.deleteThread(thread)
}

defineShortcuts({
  'meta_k': () => { paletteOpen.value = !paletteOpen.value },
  '/': whenFree(() => { paletteOpen.value = true }),
  '?': whenFree(() => { shortcutsOpen.value = true }),
  'c': whenFree(() => {
    if (mail.hasAccounts) composer.openNew()
  }),
  'r': whenFree(() => {
    if (reader.shownThread) composer.replyRequests++
  }),
  'e': whenFree(() => {
    const thread = reader.shownThread
    if (thread?.inInbox && !thread.archived) void filing.archiveThread(thread)
  }),
  '#': whenFree(deleteShown),
  'delete': whenFree(deleteShown),
  'backspace': whenFree(deleteShown),
  'f': whenFree(() => {
    const message = forwarding.shown()
    if (message !== null) void forwarding.forward(message)
  }),
  'u': whenFree(() => {
    const thread = reader.shownThread
    if (thread) void reader.setUnread(null, !thread.messages.some(m => m.unread))
  }),
  'j': whenFree(() => openNeighbour(1)),
  'k': whenFree(() => openNeighbour(-1)),
  ...Object.fromEntries(Array.from({ length: 10 }, (_, key) => [String(key), whenFree(() => showGroup(key))])),
})

// Hors de defineShortcuts, qui annule l'événement : un menu ou une fenêtre ouverte doit pouvoir le recevoir et se fermer seul.
useEventListener(window, 'keydown', (event: KeyboardEvent) => {
  if (dialogOpen.value || !escapeClosesReading(event)) return
  if (composer.composingNew) composer.closeNew()
  else if (reader.thread) void reader.close()
})

onMounted(async () => {
  if (!inTauri) return
  await mail.init()
  await reader.init()
  // Pour proposer d'enregistrer les inconnus d'un message ; sans le carnet, rien n'est perdu.
  void useContactsStore().load().catch(() => {})
  // L'appli se ferme : ce qui attend son enregistrement automatique est rangé d'abord.
  await events.flushDrafts.listen(async () => {
    const unsaved = await composer.flushDrafts().catch(() => 1)
    if (unsaved) {
      // L'utilisateur décide : la fermeture n'attend plus son délai.
      await commands.cancelQuit()
      const leave = await confirm({ title: t('app.quit.title'), description: unsavedWarning(unsaved), confirmLabel: t('app.quit.confirm'), color: 'error' })
      if (!leave) return
    }
    await commands.draftsFlushed()
  })
})
onBeforeUnmount(() => {
  reader.dispose()
  mail.dispose()
})
</script>

<template>
  <UApp
    :toaster="{ position: 'bottom-right' }"
    :locale="uiLocale"
  >
    <div class="flex h-screen min-h-[560px] flex-col">
      <AppHeader
        @open-palette="paletteOpen = true"
        @compose="composer.openNew()"
      />
      <FilterBar />
      <div class="relative flex min-h-0 flex-1">
        <template v-if="inTauri">
          <MailList @add-account="addAccountOpen = true" />
          <ReadingDrawer v-if="reader.thread || composer.composingNew" />
        </template>
        <p
          v-else
          class="m-auto max-w-md text-center text-muted"
        >
          <i18n-t
            keypath="app.browserOnly"
            tag="span"
          >
            <template #command>
              <code class="font-mono">pnpm tauri dev</code>
            </template>
          </i18n-t>
        </p>
      </div>
      <StatusBar v-if="inTauri" />
    </div>
    <CommandPalette
      v-model:open="paletteOpen"
      @about="aboutOpen = true"
      @add-account="addAccountOpen = true"
      @remove-account="askRemove"
      @signatures="signaturesOpen = true"
      @blocked="blockedOpen = true"
      @groups="groupsOpen = true"
      @shortcuts="shortcutsOpen = true"
      @contacts="contactsOpen = true"
      @sending-addresses="sendingAddressesOpen = true"
    />
    <SignatureDialog v-model:open="signaturesOpen" />
    <BlockedSendersDialog v-model:open="blockedOpen" />
    <GroupsDialog v-model:open="groupsOpen" />
    <ShortcutsDialog v-model:open="shortcutsOpen" />
    <ContactsDialog v-model:open="contactsOpen" />
    <SendingAddressesDialog v-model:open="sendingAddressesOpen" />
    <AboutDialog v-model:open="aboutOpen" />
    <AddAccountDialog v-model:open="addAccountOpen" />
    <RemoveAccountDialog
      v-model:open="removeOpen"
      :account="removing"
    />
  </UApp>
</template>
