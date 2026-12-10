<script setup lang="ts">
import type { Account_Serialize } from '~/bindings'

const mail = useMailStore()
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

defineShortcuts({
  meta_k: () => { paletteOpen.value = !paletteOpen.value },
})

onMounted(async () => {
  if (inTauri) await mail.init()
})
onBeforeUnmount(() => mail.dispose())
</script>

<template>
  <UApp :toaster="{ position: 'bottom-right' }">
    <div class="flex h-screen min-h-[560px] flex-col">
      <AppHeader @open-palette="paletteOpen = true" />
      <FilterBar />
      <div class="relative flex min-h-0 flex-1">
        <MailList
          v-if="inTauri"
          @add-account="addAccountOpen = true"
        />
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
    />
    <AboutDialog v-model:open="aboutOpen" />
    <AddAccountDialog v-model:open="addAccountOpen" />
    <RemoveAccountDialog
      v-model:open="removeOpen"
      :account="removing"
    />
  </UApp>
</template>
