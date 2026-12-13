<script setup lang="ts">
import { commands, events } from '~/bindings'
import type { Account_Serialize } from '~/bindings'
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
const openRow = useOpenRow()
const shown = useShown()
const confirm = useConfirm()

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

defineShortcuts({
  'meta_k': () => { paletteOpen.value = !paletteOpen.value },
  '/': whenFree(() => { paletteOpen.value = true }),
  '?': whenFree(() => { shortcutsOpen.value = true }),
  'c': whenFree(() => {
    if (mail.hasAccounts) composer.openNew()
  }),
  'r': whenFree(() => {
    if (reader.thread && !composer.composingNew) composer.replyRequests++
  }),
  'e': whenFree(() => {
    if (reader.thread?.inInbox && !reader.thread.archived) void filing.archiveThread(reader.thread)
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
      const leave = await confirm({ title: 'Quitter sans enregistrer ?', description: unsavedWarning(unsaved), confirmLabel: 'Quitter quand même', color: 'error' })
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
  <UApp :toaster="{ position: 'bottom-right' }">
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
          Cette page tourne dans un navigateur, sans le backend Rust. Lance l’appli avec <code class="font-mono">pnpm tauri dev</code>.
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
