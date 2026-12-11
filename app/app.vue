<script setup lang="ts">
import type { Account_Serialize } from '~/bindings'

const mail = useMailStore()
const reader = useReaderStore()
const composer = useComposerStore()
const signaturesOpen = ref(false)
const blockedOpen = ref(false)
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

const overlays = useOverlay().overlays
/** Une fenêtre ouverte (confirmations comprises) garde ses touches : Échap la ferme sans fermer la lecture. */
const dialogOpen = computed(() => paletteOpen.value || aboutOpen.value || addAccountOpen.value || removeOpen.value || signaturesOpen.value || blockedOpen.value || overlays.some(o => o.isOpen))

defineShortcuts({
  meta_k: () => { paletteOpen.value = !paletteOpen.value },
  c: () => {
    if (!dialogOpen.value && mail.hasAccounts) composer.openNew()
  },
  r: () => {
    if (!dialogOpen.value && reader.thread && !composer.composingNew) composer.replyRequests++
  },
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
    />
    <SignatureDialog v-model:open="signaturesOpen" />
    <BlockedSendersDialog v-model:open="blockedOpen" />
    <AboutDialog v-model:open="aboutOpen" />
    <AddAccountDialog v-model:open="addAccountOpen" />
    <RemoveAccountDialog
      v-model:open="removeOpen"
      :account="removing"
    />
  </UApp>
</template>
