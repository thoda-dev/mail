<script setup lang="ts">
const mail = useMailStore()
const paletteOpen = ref(false)
const aboutOpen = ref(false)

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
        <MailList v-if="inTauri" />
        <p
          v-else
          class="m-auto max-w-md text-center text-muted"
        >
          Cette page tourne dans un navigateur, sans le backend Rust.
          Lance l’appli avec <code class="font-mono">pnpm tauri dev</code>.
        </p>
      </div>
    </div>
    <CommandPalette
      v-model:open="paletteOpen"
      @about="aboutOpen = true"
    />
    <AboutDialog v-model:open="aboutOpen" />
  </UApp>
</template>
