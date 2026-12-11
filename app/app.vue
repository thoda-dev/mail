<script setup lang="ts">
import type { Account_Serialize } from '~/bindings'

const mail = useMailStore()
const reader = useReaderStore()
const composer = useComposerStore()
const signaturesOpen = ref(false)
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

const dialogOpen = computed(() => paletteOpen.value || aboutOpen.value || addAccountOpen.value || removeOpen.value || signaturesOpen.value)

defineShortcuts({
  meta_k: () => { paletteOpen.value = !paletteOpen.value },
  escape: () => {
    if (dialogOpen.value) return
    if (composer.composingNew) composer.closeNew()
    else if (reader.thread) void reader.close()
  },
  c: () => {
    if (!dialogOpen.value && mail.hasAccounts) composer.openNew()
  },
  r: () => {
    if (!dialogOpen.value && reader.thread && !composer.composingNew) composer.replyRequests++
  },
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
    />
    <SignatureDialog v-model:open="signaturesOpen" />
    <AboutDialog v-model:open="aboutOpen" />
    <AddAccountDialog v-model:open="addAccountOpen" />
    <RemoveAccountDialog
      v-model:open="removeOpen"
      :account="removing"
    />
  </UApp>
</template>
