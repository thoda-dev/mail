<script setup lang="ts">
import type { Account_Serialize } from '~/bindings'

const open = defineModel<boolean>('open', { default: false })
const props = defineProps<{ account: Account_Serialize | null }>()

const mail = useMailStore()
const toast = useToast()
const busy = ref(false)

async function confirm() {
  if (!props.account) return
  busy.value = true
  try {
    await mail.removeAccount(props.account.id)
    open.value = false
  }
  catch (e) {
    toast.add({ title: 'Impossible de retirer le compte', description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
  }
  finally {
    busy.value = false
  }
}
</script>

<template>
  <UModal
    v-model:open="open"
    :title="account ? `Retirer ${account.label} ?` : 'Retirer le compte ?'"
    :ui="{ content: 'sm:max-w-md' }"
  >
    <template #body>
      <p
        v-if="account"
        class="text-sm"
      >
        {{ account.email }} et sa copie locale des messages quittent Thoda Mail, ainsi que son mot de passe enregistré dans le trousseau. <strong>Rien n’est supprimé sur le serveur</strong> : tu peux ajouter le compte de nouveau à tout moment.
      </p>
    </template>
    <template #footer>
      <div class="flex w-full justify-end gap-2">
        <UButton
          label="Annuler"
          color="neutral"
          variant="ghost"
          @click="open = false"
        />
        <UButton
          label="Retirer le compte"
          color="error"
          :loading="busy"
          @click="confirm"
        />
      </div>
    </template>
  </UModal>
</template>
