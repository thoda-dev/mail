<script setup lang="ts">
/** Signature HTML de chaque compte, avec son aperçu. Enregistrée au fil de la saisie. */
const open = defineModel<boolean>('open', { default: false })

const mail = useMailStore()
const accountId = ref<number>()
const { html, preview, error, ready, loadError, edit, load, commit } = useSignatureEditor()

const accountItems = computed(() => mail.accounts.map(a => ({ label: `${a.label} — ${a.email}`, value: a.id })))

watch(open, (isOpen) => {
  if (!isOpen) {
    void commit()
  }
  else if (!mail.accounts.some(a => a.id === accountId.value)) {
    // Le changement de compte charge sa signature.
    accountId.value = mail.selectedAccounts[0]?.id ?? mail.accounts[0]?.id
  }
  else {
    void load(accountId.value)
  }
})
watch(accountId, (id) => {
  if (open.value) void load(id)
})
</script>

<template>
  <UModal
    v-model:open="open"
    title="Signatures des comptes"
    description="Ajoutée à la fin des messages envoyés depuis ce compte."
    :ui="{ content: 'sm:max-w-2xl' }"
  >
    <template #body>
      <div class="flex flex-col gap-3">
        <USelect
          v-model="accountId"
          :items="accountItems"
          aria-label="Compte"
          class="w-full"
        />
        <UTextarea
          :model-value="html"
          :disabled="!ready"
          :rows="6"
          autoresize
          :maxrows="14"
          placeholder="<p><b>Thomas</b><br>thoda.dev</p>"
          aria-label="Signature en HTML"
          class="w-full"
          :ui="{ base: 'font-mono text-[13px]' }"
          @update:model-value="edit"
        />
        <div
          v-if="loadError"
          class="flex items-center gap-2 text-xs text-error"
        >
          <span class="flex-1">{{ loadError }} Rien n’est modifiable tant qu’elle n’a pas pu être lue.</span>
          <UButton
            label="Réessayer"
            color="neutral"
            variant="outline"
            size="xs"
            @click="load(accountId)"
          />
        </div>
        <p
          v-if="error"
          class="text-xs text-error"
        >
          {{ error }}
        </p>
        <div
          v-if="!loadError"
          class="flex flex-col gap-1.5"
        >
          <span class="text-xs font-semibold text-muted">Aperçu</span>
          <MessageFrame
            v-if="preview"
            :html="preview"
          />
          <p
            v-else
            class="rounded-md border border-dashed border-default p-4 text-center text-sm text-muted"
          >
            Pas de signature pour ce compte.
          </p>
        </div>
      </div>
    </template>
  </UModal>
</template>
