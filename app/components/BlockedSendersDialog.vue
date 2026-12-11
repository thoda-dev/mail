<script setup lang="ts">
/** Expéditeurs bloqués, à débloquer. Leurs messages déjà rangés restent dans le spam. */
const open = defineModel<boolean>('open', { default: false })

const filing = useFilingStore()
const toast = useToast()
const loading = ref(false)

watch(open, async (isOpen) => {
  if (!isOpen) return
  loading.value = true
  try {
    await filing.loadBlocked()
  }
  catch (e) {
    toast.add({ title: 'Liste indisponible', description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
  }
  finally {
    loading.value = false
  }
}, { immediate: true })

async function unblock(address: string) {
  try {
    await filing.unblock(address)
  }
  catch (e) {
    toast.add({ title: 'Déblocage impossible', description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
  }
}
</script>

<template>
  <UModal
    v-model:open="open"
    title="Expéditeurs bloqués"
    description="Leurs messages partent dans le spam de tous tes comptes. Débloquer ne ressort pas ceux déjà rangés."
    :ui="{ content: 'sm:max-w-md' }"
  >
    <template #body>
      <p
        v-if="!loading && filing.blocked.length === 0"
        class="text-sm text-muted"
      >
        Aucun expéditeur bloqué. Pour en bloquer un, ouvre un de ses messages et choisis « Bloquer » dans son menu.
      </p>
      <ul
        v-else
        class="divide-y divide-default"
      >
        <li
          v-for="address in filing.blocked"
          :key="address"
          class="flex items-center gap-3 py-2"
        >
          <span class="selectable min-w-0 flex-1 truncate text-sm">{{ address }}</span>
          <UButton
            label="Débloquer"
            color="neutral"
            variant="outline"
            size="xs"
            @click="unblock(address)"
          />
        </li>
      </ul>
    </template>
  </UModal>
</template>
