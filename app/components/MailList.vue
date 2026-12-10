<script setup lang="ts">
const mail = useMailStore()
const loadingDemo = ref(false)

async function loadDemo() {
  loadingDemo.value = true
  try {
    await mail.loadDemo()
  }
  finally {
    loadingDemo.value = false
  }
}
</script>

<template>
  <main class="min-w-0 flex-1 overflow-y-auto">
    <div
      v-if="mail.error"
      class="m-5 rounded-md bg-(--thoda-warn-bg) px-3 py-2 text-xs text-warning"
    >
      {{ mail.error }}
    </div>

    <template v-if="mail.rows.length">
      <MailRow
        v-for="row in mail.rows"
        :key="row.messageId ?? row.threadId"
        :row="row"
      />
    </template>

    <div
      v-else-if="mail.ready && !mail.hasAccounts"
      class="mx-auto mt-24 flex max-w-sm flex-col items-center gap-3 text-center"
    >
      <UIcon
        name="i-lucide-inbox"
        class="size-8 text-muted"
      />
      <p class="text-base font-semibold">
        Aucun compte pour l’instant
      </p>
      <p class="text-muted">
        L’ajout de comptes IMAP arrive au jalon 2. En attendant, tu peux charger les fils de la maquette pour voir l’interface.
      </p>
      <UButton
        label="Charger les données de démonstration"
        color="neutral"
        variant="outline"
        :loading="loadingDemo"
        @click="loadDemo"
      />
    </div>

    <p
      v-else-if="mail.ready && mail.prefs.unreadOnly"
      class="mx-5 my-16 text-center text-muted"
    >
      Rien de non lu dans les comptes affichés.
    </p>

    <p
      v-else-if="mail.ready"
      class="mx-5 my-16 text-center text-muted"
    >
      Aucun message dans les comptes affichés.
    </p>
  </main>
</template>
